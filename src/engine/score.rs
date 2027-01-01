//! Chooses and changes the music as the original does (`docs/notes/music.md`
//! §7): every 30 frames it reads the level's track, adds `ma` or `sp` for the
//! realm, and when the track changes asks the piece to end, bridges with the
//! transition track and starts the new one. A realm shift fades the music out
//! and starts the other realm's version. Every frame it also sets the
//! variables that the pieces branch on, from the level's flags, the player and
//! the scripts (the music modifiers, §8).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use crate::music::{Music, Song};
use crate::spu;

/// Frames between two looks at the level's track.
const LOOK_EVERY: u32 = 30;
/// The header pointer to the level's two-letter track.
const TRACK_AT: usize = 0xF4;
/// The track that bridges two others.
const BRIDGE: &str = "uwtr";
/// The variable that asks a conductor to end its piece.
const END_PIECE: usize = 0x7F;
/// The level header's flags, the original's `unitFlags`.
const FLAGS_AT: usize = 0xCC;
/// Raziel's mode bits that turn modifiers 5 and 3 on.
pub const MODE_MODIFIER_5: u32 = 0x40000;
pub const MODE_MODIFIER_3: u32 = 0x2000000;
/// Level flags that turn a modifier on and off as the player comes and goes,
/// in the original's order.
const LEVEL_MODIFIERS: [(u32, u8); 5] = [(0x2, 6), (0x200, 9), (0x100, 10), (0x400, 11), (0x4000, 14)];
/// The modifiers that set variable 0 to one of five values, their flags in
/// the original's order of precedence; none of them gives modifier 0.
const MOOD_FLAGS: [(u32, u8); 4] = [(0x10, 3), (0x8, 2), (0x4, 1), (0x20, 4)];
const MOOD_BITS: u16 = 0x1E;

/// The variable and value that turning a modifier on sets, by modifier.
/// Modifiers 7, 8 and 12 set nothing.
const MODIFIER_ON: [Option<(usize, u8)>; 16] = [
    Some((0, 0)),
    Some((0, 1)),
    Some((0, 3)),
    Some((0, 4)),
    Some((0, 2)),
    Some((1, 1)),
    Some((2, 1)),
    None,
    None,
    Some((0x7D, 1)),
    Some((0x7E, 1)),
    Some((0x7C, 1)),
    None,
    Some((0x78, 1)),
    Some((3, 1)),
    Some((0x77, 1)),
];

/// How near a monster sets Raziel's senses' flag `0x20`.
pub const SENSE_REACH: i64 = 0x1E00;
/// The health below which his senses do not look, in each realm.
const SENSE_HEALTH: (i64, i64) = (0x18704, 100);

/// What of the player the music hears.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Player {
    /// Raziel's mode bits (`MODE_MODIFIER_5`, `MODE_MODIFIER_3`).
    pub mode: u32,
    /// His senses' flag `0x20`: an enemy close by.
    pub sensed: bool,
}

impl Player {
    /// His senses as the original sets them each frame: a monster within
    /// [`SENSE_REACH`], looked for only while his health is at least the
    /// realm's floor.
    pub fn sensing(monster_near: bool, health: i64, spectral: bool) -> Self {
        let floor = if spectral { SENSE_HEALTH.1 } else { SENSE_HEALTH.0 };
        Self { mode: 0, sensed: monster_near && health >= floor }
    }
}

/// Realm shifts waiting at most.
const SHIFTS: usize = 3;
const AREA_BANK: usize = 0;
const BRIDGE_BANK: usize = 1;

/// The music as the speakers take it: the driver, and the samples on both
/// sides of the device's next one.
pub struct Tune {
    pub music: Music,
    /// How loud the options have it.
    pub gain: f32,
    at: f64,
    before: [i16; 2],
    after: [i16; 2],
}

impl Default for Tune {
    fn default() -> Self {
        Self { music: Music::default(), gain: 1.0, at: 1.0, before: [0; 2], after: [0; 2] }
    }
}

impl Tune {
    /// Add the music to `out`, `channels` interleaved samples at `rate`.
    pub fn add_to(&mut self, out: &mut [f32], channels: usize, rate: u32) {
        let step = f64::from(spu::RATE) / f64::from(rate.max(1));
        for frame in out.chunks_exact_mut(channels.max(1)) {
            while self.at >= 1.0 {
                (self.before, self.after) = (self.after, self.music.next());
                self.at -= 1.0;
            }
            let [left, right] = [0, 1].map(|side| {
                let (before, after) = (f64::from(self.before[side]), f64::from(self.after[side]));
                ((before + (after - before) * self.at) / 32768.0) as f32 * self.gain
            });
            if let [first, second, ..] = frame {
                *first += left;
                *second += right;
            } else {
                frame[0] += (left + right) / 2.0;
            }
            self.at += step;
        }
    }
}

/// The level header's flags.
pub fn level_flags(level: &[u8]) -> u32 {
    level.get(FLAGS_AT..FLAGS_AT + 4).map_or(0, |bytes| u32::from_le_bytes(bytes.try_into().unwrap_or_default()))
}

/// The level's two-letter track, lower case.
pub fn level_track(level: &[u8]) -> Option<String> {
    let at = u32::from_le_bytes(level.get(TRACK_AT..TRACK_AT + 4)?.try_into().ok()?) as usize;
    let name = level.get(at..at + 3)?;
    (at > 0 && name[..2].iter().all(u8::is_ascii_alphabetic) && name[2] == 0).then(|| String::from_utf8_lossy(&name[..2]).to_ascii_lowercase())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum After {
    /// Stop and empty everything: the level has no track.
    Silence,
    /// Stop and empty everything, then start the other realm's version.
    Realm,
    /// The old piece ended and the bridge plays: load the new track.
    Bridge(String),
    /// The bridge ended and the new track plays: drop the bridge.
    Settle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    Idle,
    Fading(After),
    Ending(After),
}

type Loader = Box<dyn Fn(&str) -> Option<Arc<Song>> + Send>;

pub struct Score {
    tune: Arc<Mutex<Tune>>,
    load: Loader,
    stage: Stage,
    wait: u32,
    /// The track loaded in the area bank, with its realm letters.
    loaded: Option<String>,
    /// The realm the music is for; the first look takes the player's.
    realm: Option<bool>,
    seen: Option<bool>,
    shifts: VecDeque<bool>,
    next_bank: usize,
    units: HashMap<String, (Option<String>, u32)>,
    /// The modifiers on, one bit each, as the original keeps them.
    modifiers: u16,
}

impl Score {
    /// Music from the `MUSIC` folder next to the archive.
    pub fn open(bigfile: &Path, tune: Arc<Mutex<Tune>>) -> Self {
        let folder: PathBuf = bigfile.parent().unwrap_or(Path::new(".")).join("MUSIC");
        let load = move |name: &str| {
            let name = name.to_ascii_uppercase();
            let base = folder.join(&name).join(&name);
            let snd = std::fs::read(base.with_extension("SND")).ok()?;
            let smp = std::fs::read(base.with_extension("SMP")).ok()?;
            Song::parse(snd, &smp).ok().map(Arc::new)
        };
        Self::with_loader(tune, Box::new(load))
    }

    fn with_loader(tune: Arc<Mutex<Tune>>, load: Loader) -> Self {
        Self {
            tune,
            load,
            stage: Stage::Idle,
            wait: 0,
            loaded: None,
            realm: None,
            seen: None,
            shifts: VecDeque::new(),
            next_bank: AREA_BANK,
            units: HashMap::new(),
            modifiers: 0,
        }
    }

    pub fn set_gain(&mut self, gain: f32) {
        self.tune.lock().unwrap_or_else(PoisonError::into_inner).gain = gain;
    }

    /// The track and the flags of a unit, read once.
    pub fn unit_of(&mut self, unit: &str, level: impl FnOnce() -> Option<Vec<u8>>) -> (Option<String>, u32) {
        self.units
            .entry(unit.to_string())
            .or_insert_with(|| level().map_or((None, 0), |bytes| (level_track(&bytes), level_flags(&bytes))))
            .clone()
    }

    /// Turn a modifier on or off: the scripts' `game.87` and `game.88`.
    pub fn modifier(&mut self, modifier: usize, on: bool) {
        if let Some(Some((variable, value))) = MODIFIER_ON.get(modifier) {
            let value = if on { *value } else { 0 };
            self.with_music(|music| music.variables[*variable] = value);
        }
    }

    /// Turn a modifier on or off when it changes.
    fn turn(&mut self, modifier: u8, on: bool) {
        let bit = 1 << modifier;
        if on != (self.modifiers & bit != 0) {
            self.modifier(usize::from(modifier), on);
        }
        self.modifiers = if on { self.modifiers | bit } else { self.modifiers & !bit };
    }

    /// Whether one of the bosses is in the level or beside it.
    pub fn lords(&mut self, there: bool) {
        self.turn(15, there);
    }

    /// One frame of the player in a level with these flags: the original's
    /// interactive music. The modifiers without variables are left out.
    pub fn follow(&mut self, flags: u32, player: Player) {
        for (flag, modifier) in LEVEL_MODIFIERS {
            self.turn(modifier, flags & flag != 0);
        }
        self.turn(5, player.mode & MODE_MODIFIER_5 != 0);
        let asked = [player.mode & MODE_MODIFIER_3 != 0, player.sensed, false, false];
        let mood = MOOD_FLAGS.iter().zip(asked).find(|((flag, _), asked)| flags & flag != 0 || *asked).map_or(0, |((_, modifier), _)| *modifier);
        self.modifiers &= !MOOD_BITS;
        self.modifier(usize::from(mood), true);
        if mood != 0 {
            self.modifiers |= 1 << mood;
        }
    }

    fn with_music<T>(&self, work: impl FnOnce(&mut Music) -> T) -> T {
        work(&mut self.tune.lock().unwrap_or_else(PoisonError::into_inner).music)
    }

    /// Load a track into a bank; false when it is not there.
    fn load_bank(&self, bank: usize, name: &str) -> bool {
        let Some(song) = (self.load)(name) else { return false };
        self.with_music(|music| music.load(bank, song));
        true
    }

    /// Start sequence 0 of a bank in slot 0.
    fn begin(&self, bank: usize) -> bool {
        self.with_music(|music| {
            let started = music.start(bank, 0, 0);
            if started {
                music.play(0);
            }
            started
        })
    }

    /// One frame: the level's track now, and the realm the player is in.
    pub fn tick(&mut self, track: Option<&str>, spectral: bool) {
        if self.seen.is_some_and(|seen| seen != spectral) && self.shifts.len() < SHIFTS {
            self.shifts.push_back(spectral);
        }
        self.seen = Some(spectral);
        match self.stage.clone() {
            Stage::Idle => self.look(track, spectral),
            Stage::Fading(after) => {
                if self.with_music(Music::take_faded) {
                    self.with_music(|music| {
                        music.stop_all();
                        music.unload(AREA_BANK);
                        music.fade(127, 1);
                    });
                    if after == After::Realm {
                        // The bank is empty: the next look loads the other realm's version.
                        (self.loaded, self.wait) = (None, 0);
                    }
                    self.stage = Stage::Idle;
                }
            }
            Stage::Ending(after) => {
                if self.with_music(Music::take_ended) & 1 == 0 {
                    return;
                }
                if !self.begin(self.next_bank) {
                    self.stage = Stage::Idle;
                    return;
                }
                self.stage = match after {
                    After::Bridge(name) => {
                        self.load_bank(AREA_BANK, &name);
                        self.next_bank = AREA_BANK;
                        self.with_music(|music| music.variables[END_PIECE] = 1);
                        Stage::Ending(After::Settle)
                    }
                    _ => {
                        self.with_music(|music| music.unload(BRIDGE_BANK));
                        Stage::Idle
                    }
                };
            }
        }
    }

    fn look(&mut self, track: Option<&str>, spectral: bool) {
        if let Some(realm) = self.shifts.pop_front() {
            self.realm = Some(realm);
            self.with_music(|music| music.fade(0, -3));
            self.stage = Stage::Fading(After::Realm);
            return;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        self.wait = LOOK_EVERY;
        let Some(track) = track else {
            if self.loaded.take().is_some() {
                self.with_music(|music| music.fade(0, -1));
                self.stage = Stage::Fading(After::Silence);
            }
            return;
        };
        let realm = *self.realm.get_or_insert(spectral);
        let name = format!("{track}{}", if realm { "sp" } else { "ma" });
        if self.loaded.as_deref() == Some(name.as_str()) {
            return;
        }
        if self.loaded.is_none() {
            if self.load_bank(AREA_BANK, &name) && self.begin(AREA_BANK) {
                self.loaded = Some(name);
            }
            return;
        }
        if self.load_bank(BRIDGE_BANK, BRIDGE) {
            self.loaded = Some(name.clone());
            self.next_bank = BRIDGE_BANK;
            self.with_music(|music| music.variables[END_PIECE] = 1);
            self.stage = Stage::Ending(After::Bridge(name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music::testing::{sequence, song};
    use std::sync::Mutex as StdMutex;

    /// A conductor that plays a note, then waits until asked to end, clears
    /// the ask and ends. Label 0 is the check, label 1 the end.
    fn conductor(key: u8) -> Vec<u8> {
        let mut track = vec![0, 0xC0, 0, 0, 0x90, key, 100];
        // Label 0, at 7: if var[0x7F] != 0 jump to label 1; wait 10 ticks; jump to label 0.
        track.extend_from_slice(&[0, 0xFF, 0x3A, 3, 0x7F, 0, 1, 10, 0xFF, 0x32, 1, 0]);
        // Label 1, at 19: var[0x7F] = 0, end.
        track.extend_from_slice(&[0, 0xFF, 0x33, 2, 0, 0x7F, 0, 0xFF, 0x44, 0]);
        sequence(&track)
    }

    fn score(log: Arc<StdMutex<Vec<String>>>) -> (Score, Arc<Mutex<Tune>>) {
        let tune = Arc::new(Mutex::new(Tune::default()));
        let load = move |name: &str| {
            log.lock().unwrap().push(name.to_string());
            let key = 40 + name.len() as u8;
            Some(song(&[conductor(key)], &[7, 19]))
        };
        (Score::with_loader(tune.clone(), Box::new(load)), tune)
    }

    /// Frames of the window with the music played between them.
    fn frames(score: &mut Score, tune: &Arc<Mutex<Tune>>, track: Option<&str>, spectral: bool, count: u32) {
        for _ in 0..count {
            score.tick(track, spectral);
            let mut out = vec![0.0; 2 * 735];
            tune.lock().unwrap().add_to(&mut out, 2, 44_100);
        }
    }

    fn variables(tune: &Arc<Mutex<Tune>>, which: &[usize]) -> Vec<u8> {
        let tune = tune.lock().unwrap();
        which.iter().map(|&variable| tune.music.variables[variable]).collect()
    }

    #[test]
    fn the_level_flags_and_the_player_set_the_mood_by_precedence() {
        let (mut score, tune) = score(Arc::new(StdMutex::new(Vec::new())));
        for (flags, player, mood) in [
            (0, Player::default(), 0),
            (0x20, Player::default(), 2),
            (0x24, Player::default(), 1),
            (0x2C, Player::default(), 3),
            (0x20, Player { sensed: true, ..Player::default() }, 3),
            (0x08, Player { mode: MODE_MODIFIER_3, sensed: false }, 4),
            (0x3C, Player::default(), 4),
            (0, Player::default(), 0),
        ] {
            score.follow(flags, player);
            assert_eq!(variables(&tune, &[0]), [mood], "flags {flags:#x} {player:?}");
        }
    }

    #[test]
    fn level_modifiers_change_their_variable_only_when_they_change() {
        let (mut score, tune) = score(Arc::new(StdMutex::new(Vec::new())));
        let all = [1, 2, 3, 0x7C, 0x7D, 0x7E];
        score.follow(0x4702, Player { mode: MODE_MODIFIER_5, sensed: false });
        assert_eq!(variables(&tune, &all), [1, 1, 1, 1, 1, 1]);
        // The scripts turn one off; while the flag stays, the original leaves it off.
        score.modifier(11, false);
        score.follow(0x4702, Player { mode: MODE_MODIFIER_5, sensed: false });
        assert_eq!(variables(&tune, &[0x7C]), [0]);
        score.follow(0, Player::default());
        assert_eq!(variables(&tune, &all), [0; 6]);
        // A modifier the level never touches stays as the scripts left it.
        score.modifier(13, true);
        score.follow(0, Player::default());
        assert_eq!(variables(&tune, &[0x78]), [1]);
        score.modifier(13, false);
        score.modifier(7, true);
        score.modifier(99, true);
        assert_eq!(variables(&tune, &[0x78]), [0]);
    }

    #[test]
    fn his_senses_look_only_above_the_realm_floor_of_health() {
        assert!(Player::sensing(true, 0x18704, false).sensed);
        assert!(!Player::sensing(true, 0x18703, false).sensed);
        assert!(Player::sensing(true, 100, true).sensed);
        assert!(!Player::sensing(true, 99, true).sensed);
        assert!(!Player::sensing(false, 200_000, false).sensed);
    }

    #[test]
    fn the_flags_are_read_from_the_level_header() {
        let mut level = vec![0u8; 0x100];
        level[FLAGS_AT..FLAGS_AT + 4].copy_from_slice(&0x4402u32.to_le_bytes());
        assert_eq!(level_flags(&level), 0x4402);
        assert_eq!(level_flags(&[0; 8]), 0);
        let (mut score, _) = score(Arc::new(StdMutex::new(Vec::new())));
        assert_eq!(score.unit_of("x", || Some(level.clone())), (None, 0x4402));
        assert_eq!(score.unit_of("x", || panic!("read once")), (None, 0x4402));
    }

    #[test]
    fn the_track_is_read_from_the_level_header() {
        let mut level = vec![0u8; 0x200];
        level[TRACK_AT..TRACK_AT + 4].copy_from_slice(&0x100u32.to_le_bytes());
        level[0x100..0x103].copy_from_slice(b"UW\0");
        assert_eq!(level_track(&level).as_deref(), Some("uw"));
        level[0x102] = b'x';
        assert_eq!(level_track(&level), None);
        assert_eq!(level_track(&[0; 8]), None);
    }

    #[test]
    fn the_first_look_loads_the_track_of_the_realm_and_plays_it() {
        let log = Arc::new(StdMutex::new(Vec::new()));
        let (mut score, tune) = score(log.clone());
        frames(&mut score, &tune, Some("uw"), true, 1);
        assert_eq!(*log.lock().unwrap(), ["uwsp"]);
        assert!(tune.lock().unwrap().music.playing(0));
    }

    #[test]
    fn a_new_track_ends_the_piece_bridges_and_starts() {
        let log = Arc::new(StdMutex::new(Vec::new()));
        let (mut score, tune) = score(log.clone());
        frames(&mut score, &tune, Some("al"), false, 1);
        frames(&mut score, &tune, Some("sk"), false, 40);
        assert_eq!(*log.lock().unwrap(), ["alma", "uwtr", "skma"]);
        assert_eq!(score.stage, Stage::Idle);
        let music = &tune.lock().unwrap().music;
        assert!(music.playing(0));
        assert_eq!(music.variables[END_PIECE], 0);
    }

    #[test]
    fn a_realm_shift_fades_out_and_starts_the_other_version() {
        let log = Arc::new(StdMutex::new(Vec::new()));
        let (mut score, tune) = score(log.clone());
        frames(&mut score, &tune, Some("al"), false, 1);
        frames(&mut score, &tune, Some("al"), true, 200);
        assert_eq!(*log.lock().unwrap(), ["alma", "alsp"]);
        assert!(tune.lock().unwrap().music.playing(0));
    }

    #[test]
    fn a_level_without_a_track_fades_the_music_away() {
        let log = Arc::new(StdMutex::new(Vec::new()));
        let (mut score, tune) = score(log);
        frames(&mut score, &tune, Some("al"), false, 1);
        frames(&mut score, &tune, None, false, 400);
        let music = &tune.lock().unwrap().music;
        assert!(!music.playing(0));
        assert_eq!(score.loaded, None);
    }
}
