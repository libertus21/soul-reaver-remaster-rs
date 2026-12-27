//! Raziel's two voices: sounds that change while they last, or that go on as long as
//! he does something (`docs/notes/sounds.md` §5).

use crate::engine::glyphs::{FORCE, SOUND};
use crate::engine::noises::{Ears, Listener};
use crate::engine::reaver;

const REACH: u16 = 3500;
const BOLT_REACH: u16 = 10000;
/// The command of a clip that starts a sound of [`FADING`] or [`CUTS`].
const SOUNDS: u16 = 0x0B;

/// What makes his voices sound once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// He begins to use the power of this slot.
    Power(usize),
    /// Dumah stamps, and he cannot move.
    Stamp,
}

/// What makes one sound for as long as it lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// He gathers and throws a force bolt with his bare hands.
    Force,
    /// The same with the Soul Reaver.
    Reaver,
    /// He slides down a slope.
    Slide,
}

/// A sound on one of his two voices. Pitch and volume go from the first number to
/// the second in `frames`; with 0 it stays as it began, wherever he goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tone {
    voice: usize,
    sound: u16,
    pitch: [i32; 2],
    volume: [i32; 2],
    frames: i32,
    reach: u16,
    /// It silences what the voice had. Without it, that goes on as this one.
    anew: bool,
}

impl Tone {
    const fn slides(voice: usize, sound: u16, pitch: [i32; 2], volume: [i32; 2], frames: i32) -> Self {
        Self { voice, sound, pitch, volume, frames, reach: REACH, anew: false }
    }

    const fn echo(voice: usize, pitch: i32, volume: i32) -> Self {
        Self { voice, sound: 0x0D, pitch: [pitch; 2], volume: [volume; 2], frames: 1, reach: REACH, anew: true }
    }

    const fn gathers(volume: [i32; 2]) -> Self {
        Self { reach: BOLT_REACH, ..Self::slides(0, 0x0C, [-100, 0], volume, 45) }
    }

    /// Its pitch and volume after `time` frames.
    fn at(&self, time: i32) -> (i32, i32) {
        let time = time.clamp(0, self.frames);
        let between = |[from, to]: [i32; 2]| from + (to - from) * time / self.frames.max(1);
        (between(self.pitch), between(self.volume))
    }
}

/// Sounds that begin one after another, and the frame when all are cut.
#[derive(Debug)]
struct Row {
    tones: &'static [(u32, Tone)],
    cut: Option<u32>,
}

/// A hum that ends in a clap with five echoes.
const FORCE_HUM: Row = Row { cut: Some(127), tones: &[
    (0, Tone::slides(0, 0x0C, [0, 125], [80, 80], 77)),
    (77, Tone::echo(0, 0, 100)),
    (87, Tone::echo(1, 50, 95)),
    (94, Tone::echo(0, -20, 80)),
    (102, Tone::echo(1, 100, 75)),
    (112, Tone::echo(0, -100, 65)),
    (117, Tone::echo(1, 30, 60)),
] };
/// It grows, two sound together, and both go.
const SOUND_HUM: Row = Row { cut: None, tones: &[
    (0, Tone::slides(0, 0x13, [600, 750], [60, 120], 50)),
    (50, Tone::slides(0, 0x13, [1000, 1000], [120, 120], 1)),
    (50, Tone::slides(1, 0x14, [1030, 1030], [120, 120], 1)),
    (80, Tone::slides(0, 0x13, [1000, 1000], [120, 0], 60)),
    (80, Tone::slides(1, 0x14, [1030, 1030], [120, 0], 60)),
] };
const STAMP: Row = Row { cut: Some(60), tones: &[(0, Tone::slides(0, 0x33, [-200, -200], [120, 120], 0))] };
/// What the clips of stone and of sunlight ask for, by its number.
const FADING: [Tone; 2] = [Tone::slides(0, 51, [-100, -100], [120, 0], 90), Tone::slides(0, 353, [0, 0], [80, 0], 90)];
/// The next two numbers are for blows with the Soul Reaver of a kind: they sound once.
const CUTS: [(u8, Tone); 2] = [
    (reaver::SPECTRAL, Tone::slides(0, 8, [-260, -260], [90, 90], 0)),
    (reaver::FIRE, Tone::slides(0, 418, [-200, -200], [95, 95], 0)),
];

#[derive(Debug, Clone, Copy)]
struct Voice {
    name: u32,
    tone: Tone,
    time: i32,
}

#[derive(Debug, Default)]
pub struct Hum {
    /// The sounds that follow one another, and the frames since they began.
    row: Option<(&'static Row, u32)>,
    held: Option<Held>,
    voices: [Option<Voice>; 2],
}

impl Hum {
    pub fn begin(&mut self, start: Start) {
        self.row = match start {
            Start::Power(FORCE) => Some((&FORCE_HUM, 0)),
            Start::Power(SOUND) => Some((&SOUND_HUM, 0)),
            Start::Stamp => Some((&STAMP, 0)),
            Start::Power(_) => self.row,
        }
    }

    /// What he does now. Its sound begins with it and is cut when it ends.
    pub fn hold(&mut self, now: Option<Held>, at: [i32; 3], listener: &Listener, ears: &mut impl Ears) {
        if now == self.held {
            return;
        }
        if self.held.is_some()
            && let Some(voice) = self.voices[0].take()
        {
            ears.stop(voice.name);
        }
        self.held = now;
        let tone = match now {
            None => return,
            Some(Held::Force) => Tone::gathers([40, 90]),
            Some(Held::Reaver) => Tone::gathers([50, 85]),
            Some(Held::Slide) => Tone { anew: true, ..Tone::slides(0, 0x1E, [0, 0], [60, 60], 0) },
        };
        self.row = None;
        self.start(tone, at, listener, ears);
    }

    /// A command of his clips, with its number. `blade` is the kind of the Soul Reaver
    /// that he strikes with.
    pub fn command(&mut self, data: &[u8], blade: Option<u8>, at: [i32; 3], listener: &Listener, ears: &mut impl Ears) {
        let word = |at: usize| data.get(at..at + 2).map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
        let Some(number) = word(0).filter(|&command| command == SOUNDS).and(word(2)).map(usize::from) else { return };
        if let Some(tone) = FADING.get(number) {
            self.start(*tone, at, listener, ears);
        } else if let Some((_, tone)) = CUTS.get(number - FADING.len()).filter(|(kind, _)| blade == Some(*kind)) {
            // The voice lets go of it, and of what it had.
            if self.voices[0].is_none() {
                self.start(*tone, at, listener, ears);
            }
            self.voices[0] = None;
        }
    }

    /// One frame, with Raziel at `at`.
    pub fn tick(&mut self, at: [i32; 3], listener: &Listener, ears: &mut impl Ears) {
        if let Some((row, frame)) = self.row {
            for (_, tone) in row.tones.iter().filter(|(when, _)| *when == frame) {
                self.start(*tone, at, listener, ears);
            }
            if row.cut == Some(frame) {
                self.silence(ears);
            }
            let last = row.cut.or(row.tones.last().map(|(when, _)| *when));
            self.row = last.is_some_and(|last| frame < last).then_some((row, frame + 1));
        }
        for held in &mut self.voices {
            let Some(voice) = held else { continue };
            if voice.tone.frames == 0 {
                *held = held.filter(|voice| ears.playing(voice.name));
                continue;
            }
            voice.time += 1;
            let (pitch, volume) = voice.tone.at(voice.time);
            match listener.hears(at, voice.tone.reach, volume, pitch).filter(|_| ears.playing(voice.name)) {
                Some(heard) => ears.change(voice.name, heard),
                None => {
                    ears.stop(voice.name);
                    *held = None;
                }
            }
        }
    }

    pub fn silence(&mut self, ears: &mut impl Ears) {
        self.row = None;
        for voice in self.voices.iter_mut().filter_map(Option::take) {
            ears.stop(voice.name);
        }
    }

    fn start(&mut self, tone: Tone, at: [i32; 3], listener: &Listener, ears: &mut impl Ears) {
        let held = &mut self.voices[tone.voice];
        if tone.anew
            && let Some(voice) = held.take()
        {
            ears.stop(voice.name);
        }
        let name = held.map(|voice| voice.name).or_else(|| {
            let (pitch, volume) = tone.at(0);
            listener.hears(at, tone.reach, volume, pitch).and_then(|heard| ears.play(tone.sound, heard))
        });
        *held = name.map(|name| Voice { name, tone, time: 0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::glyphs::STONE;
    use crate::engine::noises::Heard;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Heeds {
        played: Vec<(u16, Heard)>,
        on: BTreeMap<u32, Heard>,
    }

    impl Ears for Heeds {
        fn play(&mut self, sound: u16, heard: Heard) -> Option<u32> {
            self.played.push((sound, heard));
            self.on.insert(self.played.len() as u32, heard);
            Some(self.played.len() as u32)
        }
        fn change(&mut self, voice: u32, heard: Heard) {
            self.on.insert(voice, heard);
        }
        fn stop(&mut self, voice: u32) {
            self.on.remove(&voice);
        }
        fn playing(&self, voice: u32) -> bool {
            self.on.contains_key(&voice)
        }
    }

    /// After so many frames, with the rounding of `Listener::hears`: how many sounds began, and pitch and volume of those that go on.
    fn after(hum: &mut Hum, ears: &mut Heeds, frames: u32) -> (usize, Vec<(i32, i32)>) {
        (0..frames).for_each(|_| hum.tick([0; 3], &Listener::default(), ears));
        (ears.played.len(), ears.on.values().map(|heard| (heard.pitch, heard.volume)).collect())
    }

    #[test]
    fn force_hums_higher_and_higher_and_ends_in_echoes() {
        let (mut hum, mut ears) = (Hum::default(), Heeds::default());
        hum.begin(Start::Power(FORCE));
        assert_eq!(after(&mut hum, &mut ears, 77), (1, vec![(125, 81)]));
        assert_eq!(after(&mut hum, &mut ears, 1), (2, vec![(0, 100)]), "the clap takes the place of the hum");
        assert_eq!(after(&mut hum, &mut ears, 10), (3, vec![(0, 100), (50, 97)]));
        assert_eq!(after(&mut hum, &mut ears, 39).0, 7);
        assert_eq!(after(&mut hum, &mut ears, 1), (7, vec![]));
        assert_eq!(ears.played.iter().map(|(sound, _)| *sound).collect::<Vec<_>>(), [0x0C, 0x0D, 0x0D, 0x0D, 0x0D, 0x0D, 0x0D]);
    }

    #[test]
    fn sound_grows_on_one_voice_and_goes_on_two() {
        let (mut hum, mut ears) = (Hum::default(), Heeds::default());
        hum.begin(Start::Power(SOUND));
        assert_eq!(after(&mut hum, &mut ears, 25), (1, vec![(675, 92)]));
        assert_eq!(after(&mut hum, &mut ears, 26), (2, vec![(1000, 120), (1030, 120)]), "the first goes on");
        assert_eq!(after(&mut hum, &mut ears, 59), (2, vec![(1000, 60), (1030, 60)]));
        assert_eq!(after(&mut hum, &mut ears, 30), (2, vec![]));
    }

    #[test]
    fn a_clip_starts_a_sound_that_fades_and_the_other_powers_have_no_hum() {
        let (mut hum, mut ears) = (Hum::default(), Heeds::default());
        hum.begin(Start::Power(STONE));
        assert_eq!(after(&mut hum, &mut ears, 5), (0, vec![]));
        for (data, count) in [([0x0B, 0, 2, 0], 0), ([8, 0, 0, 0], 0), ([0x0B, 0, 0, 0], 1)] {
            hum.command(&data, None, [0; 3], &Listener::default(), &mut ears);
            assert_eq!(ears.played.len(), count);
        }
        assert_eq!(after(&mut hum, &mut ears, 45), (1, vec![(-100, 60)]));
        assert_eq!(after(&mut hum, &mut ears, 45), (1, vec![]));
    }

    #[test]
    fn what_he_does_sounds_until_it_ends() {
        let (mut hum, mut ears) = (Hum::default(), Heeds::default());
        let mut hold = |hum: &mut Hum, ears: &mut Heeds, now| hum.hold(now, [0; 3], &Listener::default(), ears);
        hold(&mut hum, &mut ears, Some(Held::Force));
        assert_eq!(after(&mut hum, &mut ears, 45), (1, vec![(0, 90)]));
        hold(&mut hum, &mut ears, Some(Held::Force));
        assert_eq!(after(&mut hum, &mut ears, 100), (1, vec![(0, 90)]), "it stays while he aims");
        hold(&mut hum, &mut ears, None);
        assert_eq!(after(&mut hum, &mut ears, 1), (1, vec![]));
        hold(&mut hum, &mut ears, Some(Held::Slide));
        hum.tick([9000, 0, 0], &Listener::default(), &mut ears);
        assert_eq!(after(&mut hum, &mut ears, 9), (2, vec![(0, 60)]), "it does not follow him");
        hum.begin(Start::Power(FORCE));
        hold(&mut hum, &mut ears, Some(Held::Reaver));
        assert_eq!(after(&mut hum, &mut ears, 200).0, 3, "no clap comes");
        assert_eq!(ears.played.iter().map(|(sound, _)| *sound).collect::<Vec<_>>(), [0x0C, 0x1E, 0x0C]);
    }

    #[test]
    fn a_stamp_sounds_for_two_seconds() {
        let (mut hum, mut ears) = (Hum::default(), Heeds::default());
        hum.begin(Start::Stamp);
        assert_eq!(after(&mut hum, &mut ears, 60), (1, vec![(-200, 120)]));
        assert_eq!(after(&mut hum, &mut ears, 1), (1, vec![]));
    }

    #[test]
    fn each_kind_of_the_soul_reaver_cuts_with_its_own_sound() {
        let (mut hum, mut ears) = (Hum::default(), Heeds::default());
        for blade in [None, Some(reaver::MATERIAL), Some(reaver::SPECTRAL), Some(reaver::FIRE)] {
            for number in [2, 3, 4] {
                hum.command(&[0x0B, 0, number, 0], blade, [0; 3], &Listener::default(), &mut ears);
            }
        }
        assert_eq!(ears.played.iter().map(|(sound, _)| *sound).collect::<Vec<_>>(), [8, 418]);
        hum.hold(None, [0; 3], &Listener::default(), &mut ears);
        assert_eq!(ears.on.len(), 2, "they play to their end");
    }

    #[test]
    fn far_away_it_is_not_heard() {
        let (mut hum, mut ears) = (Hum::default(), Heeds::default());
        hum.begin(Start::Power(FORCE));
        hum.tick([0; 3], &Listener::default(), &mut ears);
        hum.tick([4000, 0, 0], &Listener::default(), &mut ears);
        assert_eq!((ears.played.len(), ears.on.len()), (1, 0));
    }
}
