//! The hum of Raziel's powers: sounds that change while they last, and that his
//! code starts one after another (`docs/notes/sounds.md` §5).

use crate::engine::glyphs::{FORCE, SOUND};
use crate::engine::noises::{Ears, Listener};

const REACH: u16 = 3500;
/// The command of a clip that starts a sound which fades out.
const FADES: u16 = 0x0B;

/// A sound on one of his two voices. Pitch and volume go from the first number to
/// the second in `frames`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tone {
    voice: usize,
    sound: u16,
    pitch: [i32; 2],
    volume: [i32; 2],
    frames: i32,
    /// It silences what the voice had. Without it, that goes on as this one.
    anew: bool,
}

impl Tone {
    const fn slides(voice: usize, sound: u16, pitch: [i32; 2], volume: [i32; 2], frames: i32) -> Self {
        Self { voice, sound, pitch, volume, frames, anew: false }
    }

    const fn echo(voice: usize, pitch: i32, volume: i32) -> Self {
        Self { voice, sound: 0x0D, pitch: [pitch; 2], volume: [volume; 2], frames: 1, anew: true }
    }

    /// Its pitch and volume after `time` frames.
    fn at(&self, time: i32) -> (i32, i32) {
        let time = time.clamp(0, self.frames);
        let between = |[from, to]: [i32; 2]| from + (to - from) * time / self.frames;
        (between(self.pitch), between(self.volume))
    }
}

/// A hum that ends in a clap with five echoes.
const FORCE_HUM: [(u32, Tone); 7] = [
    (0, Tone::slides(0, 0x0C, [0, 125], [80, 80], 77)),
    (77, Tone::echo(0, 0, 100)),
    (87, Tone::echo(1, 50, 95)),
    (94, Tone::echo(0, -20, 80)),
    (102, Tone::echo(1, 100, 75)),
    (112, Tone::echo(0, -100, 65)),
    (117, Tone::echo(1, 30, 60)),
];
/// It grows, two sound together, and both go.
const SOUND_HUM: [(u32, Tone); 5] = [
    (0, Tone::slides(0, 0x13, [600, 750], [60, 120], 50)),
    (50, Tone::slides(0, 0x13, [1000, 1000], [120, 120], 1)),
    (50, Tone::slides(1, 0x14, [1030, 1030], [120, 120], 1)),
    (80, Tone::slides(0, 0x13, [1000, 1000], [120, 0], 60)),
    (80, Tone::slides(1, 0x14, [1030, 1030], [120, 0], 60)),
];
/// The frame when the last echo is cut.
const FORCE_ENDS: u32 = 127;
/// What the clips of stone and of sunlight ask for, by its number.
const FADING: [Tone; 2] = [Tone::slides(0, 51, [-100, -100], [120, 0], 90), Tone::slides(0, 353, [0, 0], [80, 0], 90)];

#[derive(Debug, Clone, Copy)]
struct Voice {
    name: u32,
    tone: Tone,
    time: i32,
}

#[derive(Debug, Default)]
pub struct Hum {
    /// The power whose sounds follow one another, and the frames since it began.
    power: Option<(usize, u32)>,
    voices: [Option<Voice>; 2],
}

impl Hum {
    /// He begins to use a power.
    pub fn begin(&mut self, slot: usize) {
        if matches!(slot, FORCE | SOUND) {
            self.power = Some((slot, 0));
        }
    }

    /// A command of his clips, with its number.
    pub fn command(&mut self, data: &[u8], at: [i32; 3], listener: &Listener, ears: &mut impl Ears) {
        let word = |at: usize| data.get(at..at + 2).map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
        let fading = word(0).filter(|&command| command == FADES).and(word(2));
        if let Some(tone) = fading.and_then(|number| FADING.get(usize::from(number))) {
            self.start(*tone, at, listener, ears);
        }
    }

    /// One frame, with Raziel at `at`.
    pub fn tick(&mut self, at: [i32; 3], listener: &Listener, ears: &mut impl Ears) {
        if let Some((slot, frame)) = self.power {
            let tones = if slot == FORCE { &FORCE_HUM[..] } else { &SOUND_HUM[..] };
            for (_, tone) in tones.iter().filter(|(when, _)| *when == frame) {
                self.start(*tone, at, listener, ears);
            }
            let ends = if slot == FORCE { FORCE_ENDS } else { SOUND_HUM[4].0 };
            if slot == FORCE && frame == ends {
                self.silence(ears);
            }
            self.power = (frame < ends).then_some((slot, frame + 1));
        }
        for held in &mut self.voices {
            let Some(voice) = held else { continue };
            voice.time += 1;
            let (pitch, volume) = voice.tone.at(voice.time);
            match listener.hears(at, REACH, volume, pitch).filter(|_| ears.playing(voice.name)) {
                Some(heard) => ears.change(voice.name, heard),
                None => {
                    ears.stop(voice.name);
                    *held = None;
                }
            }
        }
    }

    pub fn silence(&mut self, ears: &mut impl Ears) {
        self.power = None;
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
            listener.hears(at, REACH, volume, pitch).and_then(|heard| ears.play(tone.sound, heard))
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
        hum.begin(FORCE);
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
        hum.begin(SOUND);
        assert_eq!(after(&mut hum, &mut ears, 25), (1, vec![(675, 92)]));
        assert_eq!(after(&mut hum, &mut ears, 26), (2, vec![(1000, 120), (1030, 120)]), "the first goes on");
        assert_eq!(after(&mut hum, &mut ears, 59), (2, vec![(1000, 60), (1030, 60)]));
        assert_eq!(after(&mut hum, &mut ears, 30), (2, vec![]));
    }

    #[test]
    fn a_clip_starts_a_sound_that_fades_and_the_other_powers_have_no_hum() {
        let (mut hum, mut ears) = (Hum::default(), Heeds::default());
        hum.begin(STONE);
        assert_eq!(after(&mut hum, &mut ears, 5), (0, vec![]));
        for (data, count) in [([0x0B, 0, 2, 0], 0), ([8, 0, 0, 0], 0), ([0x0B, 0, 0, 0], 1)] {
            hum.command(&data, [0; 3], &Listener::default(), &mut ears);
            assert_eq!(ears.played.len(), count);
        }
        assert_eq!(after(&mut hum, &mut ears, 45), (1, vec![(-100, 60)]));
        assert_eq!(after(&mut hum, &mut ears, 45), (1, vec![]));
    }

    #[test]
    fn far_away_it_is_not_heard() {
        let (mut hum, mut ears) = (Hum::default(), Heeds::default());
        hum.begin(FORCE);
        hum.tick([0; 3], &Listener::default(), &mut ears);
        hum.tick([4000, 0, 0], &Listener::default(), &mut ears);
        assert_eq!((ears.played.len(), ears.on.len()), (1, 0));
    }
}
