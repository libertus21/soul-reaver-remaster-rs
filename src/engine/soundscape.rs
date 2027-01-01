//! Gathers what sounds around the player and gives it to the speakers: the
//! objects and places of the units near, what their scripts ask of them, and
//! the steps and blows of the clips (`docs/notes/sounds.md`); and the music of
//! the level (`docs/notes/music.md`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::engine::frame::FrameState;
use crate::engine::hum::Hum;
use crate::engine::kain;
use crate::engine::live::LiveId;
use crate::engine::noises::{Change, Ears, Heard, Listener, Noises, Source};
use crate::engine::realm::Plane;
use crate::engine::region::Region;
use crate::engine::scene::ActorPose;
use crate::engine::score::{Player, SENSE_REACH, Score, Tune};
use crate::engine::speakers::Speakers;
use crate::level;
use crate::object::{self, ModelResolver};
use crate::sfx::{self, Noise, Spot};
use crate::sra::AnimEvent;

/// The sounds are counted in frames of the original, two ticks each.
const TICKS: u64 = 2;
/// The most frames caught up at once.
const CATCH_UP: u64 = 4;
/// An object that is only heard in its own realm.
const ONE_REALM: u32 = 0x200_0000;
/// An object of the spectral realm.
const SPECTRAL: u32 = 8;
/// The event of a clip that makes a sound.
const CLIP_SOUND: u8 = 0;
/// The event of Raziel's clips that is a command.
const CLIP_COMMAND: u8 = 2;
/// The sound of a splash.
const WATER: u16 = 1;
/// What every key of the menus plays.
const MENU_SOUND: u16 = 5;
const MENU_VOLUME: i32 = 0x5A;

/// A volume from here on is for those who carry something or stand in water.
const ONLY_WITH: i16 = 1000;
/// Raziel's clips name this one for the burning thing he holds.
const TORCH: u16 = 45;

/// What makes a sound in a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Maker {
    Player,
    /// A placed record.
    Placed(usize),
    /// A place with sounds, by its id.
    Spot(u32),
    /// A weapon that he brought from another unit.
    Brought(LiveId),
}

/// What a script asks: whose sound, which one and what of it.
pub type SoundOrder = (Maker, usize, Change);

/// A sound that the original plays from its code, not from data: a number,
/// pitch, volume and reach, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cue {
    pub sound: u16,
    pub pitch: i32,
    pub volume: i32,
    pub reach: u16,
    pub at: [i32; 3],
    /// Not while the same one still sounds.
    pub alone: bool,
}

impl Cue {
    const fn new(sound: u16, pitch: i32, volume: i32, reach: u16, at: [i32; 3]) -> Self {
        Self { sound, pitch, volume, reach, at, alone: false }
    }

    /// Somebody splashes. It sounds at Raziel.
    pub const fn splash(at: [i32; 3]) -> Self {
        Self { alone: true, ..Self::new(WATER, 0, 75, 3500, at) }
    }

    /// A monster goes under the water.
    pub const fn sinks(at: [i32; 3]) -> Self {
        Self::new(WATER, -200, 120, 10000, at)
    }

    /// A monster takes a blow.
    pub const fn hit(at: [i32; 3]) -> Self {
        Self::new(0x15, 650, 80, 15500, at)
    }

    /// A bolt of the Soul Reaver or of his bare hands ends, as the clip of its
    /// kind says.
    pub const fn burst(kind: Option<u8>, at: [i32; 3]) -> [Self; 2] {
        match kind {
            Some(1) => [Self::new(0x0D, 100, 118, 25000, at), Self::new(0x0D, -200, 126, 25000, at)],
            Some(6) => [Self::new(0x1A2, -120, 124, 25000, at), Self::new(0x0D, 0, 124, 25000, at)],
            // The others have one, so their second is silent.
            Some(_) => [Self::new(0x0D, -120, 124, 25000, at), Self::new(0x0D, 0, 0, 0, at)],
            None => [Self::new(0x0D, 0, 124, 25000, at), Self::new(0x0D, 0, 0, 0, at)],
        }
    }

    /// Kain goes or comes, or a blow does nothing to him.
    pub const fn of_kain(heard: kain::Heard, at: [i32; 3]) -> [Self; 2] {
        let silent = Self::new(0x15, 0, 0, 0, at);
        match heard {
            kain::Heard::Goes => [Self::new(0x196, 0, 90, 32000, at), silent],
            kain::Heard::Comes => [Self::new(0x195, 0, 90, 32000, at), silent],
            kain::Heard::Shrugs => [Self::new(0x193, 0, 100, 15500, at), Self::new(0x15, 650, 70, 15500, at)],
        }
    }

    /// A soul or a ghost reaches whoever sucks it in.
    pub const fn swallowed(at: [i32; 3]) -> Self {
        Self::new(8, -450, 80, 3500, at)
    }

    /// A villager cowers.
    pub const fn screams(other_voice: bool, at: [i32; 3]) -> Self {
        if other_voice { Self::new(0x1CB, 0, 88, 3500, at) } else { Self::new(0x1CA, -100, 92, 3500, at) }
    }

    /// Zephon burns or loses a leg.
    pub const fn cries(at: [i32; 3]) -> Self {
        Self::new(0x172, 0, 90, 15500, at)
    }

    /// Something that flew hits Rahab.
    pub const fn wails(at: [i32; 3]) -> Self {
        Self::new(0x181, 0, 90, 15500, at)
    }

    /// One of Zephon's legs comes down.
    pub const fn slams(at: [i32; 3]) -> Self {
        Self::new(0x179, -200, 90, 15500, at)
    }

    /// Raziel has gone around something twice.
    pub const fn rounds(at: [i32; 3]) -> Self {
        Self::new(0x30, 100, 100, 3500, at)
    }

    /// Raziel shifts between the realms: heard everywhere.
    pub const fn shift(at: [i32; 3]) -> Self {
        Self::new(0x1d9, 0, 127, 32767, at)
    }

    /// The ring of the glyphs opens, closes, turns, and refuses. All of them
    /// are heard everywhere.
    pub const fn ring_opens(at: [i32; 3]) -> Self {
        Self::new(0x11, 0, 0x7F, 32767, at)
    }

    pub const fn ring_closes(at: [i32; 3]) -> Self {
        Self::new(0x0F, 0, 0x7F, 32767, at)
    }

    pub const fn ring_turns(at: [i32; 3]) -> Self {
        Self::new(0x12, 0, 100, 32767, at)
    }

    pub const fn ring_refuses(at: [i32; 3]) -> Self {
        Self::new(0x10, 0, 100, 32767, at)
    }

    /// He looks through a warp gate, turns to another room, and lets go.
    pub const fn gate_entered(at: [i32; 3]) -> Self {
        Self::new(0x16f, -200, 0x70, 32767, at)
    }

    pub const fn gate_turned(at: [i32; 3]) -> Self {
        Self::new(0x183, -250, 0x75, 32767, at)
    }

    pub const fn gate_left(at: [i32; 3]) -> Self {
        Self::new(0x182, -200, 0x70, 32767, at)
    }

    /// He dies.
    pub const fn dies(at: [i32; 3]) -> [Self; 4] {
        [
            Self::new(0x1d9, 50, 120, 3500, at),
            Self::new(0x1d9, 25, 120, 3500, at),
            Self::new(0x12, -220, 120, 3500, at),
            Self::new(0x1d9, 50, 120, 3500, at),
        ]
    }
}

/// What an object's file says of its sounds.
#[derive(Debug, Default)]
struct Voice {
    noises: Vec<Noise>,
    one_realm: bool,
    spectral: bool,
}

/// What makes sounds in a unit.
#[derive(Debug)]
struct Unit {
    number: usize,
    objects: Vec<(usize, Arc<Voice>)>,
    spots: Vec<Spot>,
}

pub struct Soundscape {
    bigfile: PathBuf,
    speakers: Speakers,
    noises: Noises<(usize, Maker)>,
    hum: Hum,
    objects: Option<ModelResolver>,
    voices: HashMap<String, Arc<Voice>>,
    units: HashMap<String, Unit>,
    /// What broke and was heard, by the number of its unit.
    broken: HashSet<(usize, LiveId)>,
    /// The voice of the last splash.
    splash: Option<u32>,
    /// The sounds of monsters that last as long as they do something, and those of the
    /// tick before.
    drones: HashMap<(usize, LiveId), (u16, Option<u32>)>,
    droned: HashMap<(usize, LiveId), (u16, Option<u32>)>,
    listener: Listener,
    frames: u64,
    score: Score,
}

/// What a clip plays: a sound, its volume, its pitch and from how far. `unlit`:
/// it is Raziel's, with no burning torch in his hand.
fn clip_sound(event: &AnimEvent, unlit: bool) -> Option<(u16, i32, i32, u16)> {
    let half = |at: usize| event.data.get(at..at + 2).map(|pair| i16::from_le_bytes([pair[0], pair[1]]));
    let (sound, volume, pitch, reach) = (half(0)? as u16, half(2)?, half(4)?, half(6)?);
    let silent = unlit && sound == TORCH;
    (event.kind == CLIP_SOUND && volume < ONLY_WITH && !silent).then_some((sound, volume.into(), pitch.into(), reach as u16))
}

impl Soundscape {
    /// The sounds of an archive, and why none is heard.
    pub fn open(bigfile: &Path) -> (Self, Option<String>) {
        let tune = Arc::new(Mutex::new(Tune::default()));
        let (speakers, reason) = Speakers::open(bigfile, tune.clone());
        let scape = Self {
            bigfile: bigfile.to_path_buf(),
            speakers,
            noises: Noises::default(),
            hum: Hum::default(),
            objects: ModelResolver::load(bigfile).ok(),
            voices: HashMap::new(),
            units: HashMap::new(),
            broken: HashSet::new(),
            splash: None,
            drones: HashMap::new(),
            droned: HashMap::new(),
            listener: Listener::default(),
            frames: 0,
            score: Score::open(bigfile, tune),
        };
        (scape, reason)
    }

    /// The sound of the menus.
    pub fn menu(&mut self) {
        self.speakers.play_menu(MENU_SOUND, Heard { volume: MENU_VOLUME, side: 64, pitch: 0 });
    }

    /// How loud the sounds and the music are, and whether the game is held. The
    /// music goes on.
    pub fn set_level(&mut self, sound: f32, music: f32, held: bool) {
        self.speakers.set_level(sound, held);
        self.score.set_gain(music);
    }

    /// Note once what makes sounds in the unit of `frame`.
    fn learn(&mut self, name: &str, frame: &FrameState) {
        if self.units.contains_key(name) {
            return;
        }
        let objects = frame.world().placed.records_for_boot().iter().enumerate();
        let objects = objects.map(|(slot, record)| (slot, self.voice(&record.name))).filter(|(_, voice)| !voice.noises.is_empty());
        let objects = objects.collect();
        let bytes = frame.world().level.source.bytes(&self.bigfile).ok();
        let spots = bytes.as_deref().and_then(level::unit_region).map_or_else(Vec::new, sfx::spots);
        self.units.insert(name.to_string(), Unit { number: self.units.len(), objects, spots });
    }

    fn voice(&mut self, object: &str) -> Arc<Voice> {
        let objects = &self.objects;
        let voice = self.voices.entry(object.to_ascii_lowercase()).or_insert_with(|| {
            let bytes = objects.as_ref().and_then(|objects| objects.read_bytes(object)).unwrap_or_default();
            Arc::new(Voice {
                noises: sfx::object_noises(&bytes),
                one_realm: object::class_flags(&bytes) & ONE_REALM != 0,
                spectral: object::header_flags(&bytes) & SPECTRAL != 0,
            })
        });
        voice.clone()
    }

    /// Follow the units around the player as they are now.
    pub fn tick(&mut self, main: &mut FrameState, region: &mut Region, listener: Listener) {
        self.listener = listener;
        let name = main.world().level.name.to_ascii_lowercase();
        let places: Vec<(String, [i32; 3])> = region.places().iter().map(|place| (place.name.clone(), place.shift)).collect();
        let frames = main.ticks() / TICKS;
        let due = frames.saturating_sub(self.frames).min(CATCH_UP);
        self.frames = frames;
        self.droned = std::mem::take(&mut self.drones);
        let lord = |frame: &FrameState| frame.monsters().any(|(_, brain)| brain.is_a_lord());
        let mut lords = lord(main);
        self.unit(&name, main, [0; 3], due);
        let mut done = vec![name];
        for (name, shift) in places {
            // The nearest of the places of a unit is the one that sounds.
            if !done.contains(&name)
                && let Some(frame) = region.unit_mut(&name)
            {
                lords |= lord(frame);
                self.unit(&name, frame, shift, due);
                done.push(name);
            }
        }
        self.droned.drain().filter_map(|(_, (_, voice))| voice).for_each(|voice| self.speakers.stop(voice));
        if due > 0 {
            self.noises.settle(&mut self.speakers);
        }
        let start = main.take_hum();
        match main.player_position() {
            Some(at) => {
                self.hum.hold(main.sounding(), at, &self.listener, &mut self.speakers);
                if let Some(start) = start {
                    self.hum.begin(start);
                }
                (0..due).for_each(|_| self.hum.tick(at, &self.listener, &mut self.speakers));
            }
            None => self.hum.silence(&mut self.speakers),
        }
        if self.speakers.sounding() {
            let unit = main.world().level.name.to_ascii_lowercase();
            let bigfile = &self.bigfile;
            let (track, flags) = self.score.unit_of(&unit, || main.world().level.source.bytes(bigfile).ok());
            let player = Player::sensing(main.monster_within(SENSE_REACH), main.player_health(), self.listener.spectral);
            for _ in 0..due {
                self.score.follow(flags, player);
                self.score.lords(lords);
                self.score.tick(track.as_deref(), self.listener.spectral);
            }
        }
    }

    fn unit(&mut self, name: &str, frame: &mut FrameState, shift: [i32; 3], due: u64) {
        self.learn(name, frame);
        let raziel = self.voice("raziel");
        let brought = frame.brought_weapons().into_iter().map(|(id, name)| (id, self.voice(&name))).collect::<Vec<_>>();
        let wrecks = frame.wrecks().iter().map(|wreck| (wreck.id, wreck.object.position, self.voice(&wreck.object.name))).collect::<Vec<_>>();
        let Some(unit) = self.units.get(name) else { return };
        for (id, at, voice) in wrecks {
            if self.broken.insert((unit.number, id)) {
                let at = std::array::from_fn(|axis| at[axis] + shift[axis]);
                let source = Source { noises: &voice.noises, at, realm: None, drawn: true, burns: false };
                self.noises.breaks(&source, &self.listener, &mut self.speakers);
            }
        }
        for cue in frame.take_sound_cues() {
            let at = std::array::from_fn(|axis| cue.at[axis] + shift[axis]);
            if cue.alone && self.splash.is_some_and(|voice| self.speakers.playing(voice)) {
                continue;
            }
            if let Some(heard) = self.listener.hears(at, cue.reach, cue.volume, cue.pitch) {
                let voice = self.speakers.play(cue.sound, heard);
                if cue.sound == WATER {
                    self.splash = voice;
                }
            }
        }
        for (id, brain) in frame.monsters() {
            let Some(drone) = brain.drone() else { continue };
            let Ok(object) = frame.live().get(*id) else { continue };
            let at = std::array::from_fn(|axis| object.position[axis] + shift[axis]);
            let heard = self.listener.hears(at, drone.reach, drone.volume, drone.pitch);
            let key = (unit.number, *id);
            let mut voice = match self.droned.remove(&key) {
                Some((sound, voice)) if sound == drone.sound => {
                    let plays = voice.filter(|voice| self.speakers.playing(*voice));
                    match (plays, heard) {
                        (Some(voice), Some(heard)) if drone.grows => self.speakers.change(voice, heard),
                        _ => {}
                    }
                    if drone.grows && plays.is_none() { None } else { Some(voice) }
                }
                other => {
                    if let Some(voice) = other.and_then(|(_, voice)| voice) {
                        self.speakers.stop(voice);
                    }
                    None
                }
            };
            let voice = *voice.get_or_insert_with(|| heard.and_then(|heard| self.speakers.play(drone.sound, heard)));
            self.drones.insert(key, (drone.sound, voice));
        }
        for (maker, number, change) in frame.take_sound_orders() {
            self.noises.ask((unit.number, maker), number, change, &mut self.speakers);
        }
        for (id, what) in frame.take_happenings() {
            let placed = unit.objects.iter().find(|(slot, _)| frame.cast().who(*slot) == Some(id));
            let placed = placed.map(|(slot, voice)| (Maker::Placed(*slot), voice));
            let own = placed.or_else(|| brought.iter().find(|(other, _)| *other == id).map(|(_, voice)| (Maker::Brought(id), voice)));
            if let Some((maker, voice)) = own {
                self.noises.happens((unit.number, maker), &voice.noises, what, &mut self.speakers);
            }
        }
        for (modifier, on) in frame.take_music_orders() {
            self.score.modifier(modifier, on);
        }
        let moved = |at: [i32; 3]| std::array::from_fn(|axis| at[axis] + shift[axis]);
        let live = |id: LiveId| {
            let object = frame.live().get(id).ok()?;
            let spectral = frame.monsters().any(|(monster, brain)| *monster == id && brain.setup.spectral);
            Some((object.position, object.visible && !frame.cast().undrawn(id), spectral, frame.burns(id)))
        };
        let mut sources = Vec::new();
        let placed = unit.objects.iter().filter_map(|(slot, voice)| Some((Maker::Placed(*slot), frame.cast().who(*slot)?, voice)));
        for (maker, id, voice) in placed.chain(brought.iter().map(|(id, voice)| (Maker::Brought(*id), *id, voice))) {
            if let Some((at, drawn, spectral, burns)) = live(id) {
                let realm = voice.one_realm.then_some(spectral || voice.spectral);
                sources.push((maker, Source { noises: &voice.noises, at: moved(at), realm, drawn, burns }));
            }
        }
        for spot in &unit.spots {
            let realm = spot.one_realm.then_some(spot.spectral);
            sources.push((Maker::Spot(spot.id), Source { noises: &spot.noises, at: moved(spot.position), realm, drawn: true, burns: false }));
        }
        if let Some(at) = frame.player_position() {
            sources.push((Maker::Player, Source { noises: &raziel.noises, at: moved(at), realm: None, drawn: true, burns: false }));
        }
        for _ in 0..due {
            for (maker, source) in &sources {
                self.noises.tick((unit.number, *maker), source, &self.listener, &mut self.speakers);
            }
        }
    }

    /// Play what the clips of a unit crossed in this picture.
    pub fn clips(&mut self, frame: &FrameState, shift: [i32; 3], poses: &[ActorPose]) {
        for pose in poses.iter().filter(|pose| !pose.events.is_empty()) {
            let Ok(object) = frame.live().get(pose.actor) else { continue };
            let at = pose.position.unwrap_or(object.position);
            let at = std::array::from_fn(|axis| at[axis] + shift[axis]);
            let his = frame.player() == Some(pose.actor);
            let unlit = his && !frame.torch_in_hand();
            for event in pose.events.iter().filter(|event| his && event.kind == CLIP_COMMAND) {
                self.hum.command(&event.data, frame.blade(), at, &self.listener, &mut self.speakers);
            }
            for (sound, volume, pitch, reach) in pose.events.iter().filter_map(|event| clip_sound(event, unlit)) {
                if let Some(heard) = self.listener.hears(at, reach, volume, pitch) {
                    self.speakers.play(sound, heard);
                }
            }
        }
    }
}

/// Whether the player is in the spectral realm.
pub fn spectral(frame: &FrameState) -> bool {
    frame.realm().player_plane() == Plane::Spectral
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_names_a_sound_its_volume_pitch_and_reach() {
        let event = |kind: u8, words: [i16; 4]| AnimEvent {
            section: 0,
            kind,
            key: 0,
            time: 0,
            data: words.iter().flat_map(|word| word.to_le_bytes()).collect(),
        };
        assert_eq!(clip_sound(&event(0, [64, 99, -20, 13000]), true), Some((64, 99, -20, 13000)));
        assert_eq!(clip_sound(&event(1, [64, 99, 0, 13000]), true), None, "another kind of event");
        assert_eq!(clip_sound(&event(0, [64, 1099, 0, 13000]), true), None, "only for who carries something");
        assert_eq!(clip_sound(&event(0, [45, 99, 0, 13000]), true), None);
        assert!(clip_sound(&event(0, [45, 99, 0, 13000]), false).is_some());
    }
}
