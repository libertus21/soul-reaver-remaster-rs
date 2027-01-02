//! What the scripts of a scene ask of the player, the camera and the voices
//! (`docs/notes/live-scenes.md`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::campath::Campath;
use crate::engine::cutscene;
use crate::engine::player_physics::{approach, step_along};
use crate::engine::realm::Plane;
use crate::engine::script_voice;
use crate::pose;
use crate::voice_table::VoiceTable;

/// What a script asks of Raziel.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerOrder {
    /// Take him from the buttons, and give him back.
    Take,
    Release,
    /// Put him there, or turn him, at once.
    Place([i32; 3]),
    Face(i64),
    /// Turn him a step each frame.
    Turn(i64),
    TurnTo([i32; 3]),
    /// Walk to a place, or go there as he already moves.
    Walk([i32; 3]),
    Go([i32; 3]),
    Stand,
    /// Push with both hands at what is before him.
    Push,
    /// Let go of what he has in his hands.
    LetGo,
    /// His health is over.
    Faint,
    /// Take him to this realm, whatever keeps him from it.
    Shift(Plane),
    /// The buttons do nothing for him, without a scene that holds him.
    Still(bool),
    /// Light him with another group of the level's lights, or let the floor
    /// under him colour him or not.
    Light(u8),
    SpectralLight(u8),
    Floor(bool),
    /// Turn his head to a place, or stop following it.
    Look([i32; 3]),
    LookAway,
    Clip(SceneClip),
    /// It is this hour of the day now.
    Hour(u32),
    /// Stop every monster, or let them go on.
    Freeze(bool),
    /// Give him an ability: its bit (`docs/notes/abilities.md`).
    Ability(u8),
    /// The steepest floor that he stands on, in degrees. Without a number it is
    /// the usual one.
    Steepest(Option<i32>),
    /// He dies.
    Perish,
    /// Fade the picture: the kind, and frames (below 0, to black).
    Fade(i32, i32),
    /// Shake the camera: frames, and how much of a full shake in percent.
    Shake(i32, i32),
    /// Make the pad vibrate: strength and frames of the small motor and of the
    /// big one.
    Rumble([i16; 4]),
    Voice(PathBuf),
    /// The game is over: he won.
    End,
    /// Move the camera that follows him, at once or little by little.
    Camera(CameraOrder, bool),
}

impl PlayerOrder {
    /// The same order in the coordinates of another unit.
    pub fn moved(self, shift: [i32; 3]) -> Self {
        let moved = |place: [i32; 3]| std::array::from_fn(|axis| place[axis].saturating_add(shift[axis]));
        match self {
            Self::Place(place) => Self::Place(moved(place)),
            Self::TurnTo(place) => Self::TurnTo(moved(place)),
            Self::Walk(place) => Self::Walk(moved(place)),
            Self::Go(place) => Self::Go(moved(place)),
            Self::Look(place) => Self::Look(moved(place)),
            order => order,
        }
    }
}

/// What a script changes of the camera that follows Raziel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraOrder {
    Distance(i32),
    /// Degrees: how far it looks down, and the way it looks, `0` along world
    /// `+Y`.
    Tilt(i32),
    Yaw(i32),
}

/// A clip for someone. With a host it is one of that object's clips.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SceneClip {
    pub host: Option<String>,
    pub clip: usize,
    /// Frames into it.
    pub blend: u8,
    /// Where it begins, 100 to a frame of most clips.
    pub start: u16,
    pub looping: bool,
    /// It stays at the start.
    pub still: bool,
    /// His head and the bones of his cape have a clip of their own.
    pub head: Option<usize>,
}

/// What the window shows and plays for a scene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SceneCue {
    Clip(SceneClip),
    /// The player has his own clips back.
    Release,
    Voice(PathBuf),
}

/// How far he goes in a frame with each of his own clips.
const PACES: [(usize, i64); 3] = [(2, 60), (124, 35), (WALK, 16)];
const WALK: usize = 123;
const WALK_CLIP: SceneClip = SceneClip { host: None, clip: WALK, blend: 4, start: 0, looping: true, still: false, head: None };
const STAND_CLIP: SceneClip = SceneClip { host: None, clip: 0, blend: 3, start: 0, looping: true, still: false, head: None };
const PUSH_CLIP: SceneClip = SceneClip { host: None, clip: 23, blend: 3, start: 0, looping: false, still: false, head: Some(0) };
/// How far over the feet a camera looks at the player and at other objects.
const PLAYER_MIDDLE: i32 = 352;
const OBJECT_MIDDLE: i32 = 512;
/// Units a frame of a camera that goes to its shot, over its slowness.
const FULL_SPEED: f32 = 4096.0;
/// How far he turns in a tick, 4096 units per turn.
const TURN: i64 = 0x80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Turning {
    To(i64),
    Toward([i32; 3]),
}

/// Raziel while a script holds him.
#[derive(Debug, Clone, Default)]
pub struct Puppet {
    goal: Option<[i32; 3]>,
    turning: Option<Turning>,
    pace: i64,
}

fn toward(from: [i32; 3], to: [i32; 3]) -> Option<i64> {
    let [x, y] = [0, 1].map(|axis| (to[axis] - from[axis]) as f32);
    pose::binary_yaw_from_direction(x, y).map(|yaw| yaw.round() as i64 & 0xfff)
}

impl Puppet {
    /// Take an order. Returns the clip it starts.
    pub fn obey(&mut self, order: &PlayerOrder) -> Option<SceneClip> {
        match order {
            PlayerOrder::Turn(yaw) => self.turning = Some(Turning::To(*yaw)),
            PlayerOrder::TurnTo(place) => self.turning = Some(Turning::Toward(*place)),
            PlayerOrder::Go(place) => self.goal = Some(*place),
            PlayerOrder::Walk(place) => {
                self.goal = Some(*place);
                return Some(self.play(WALK_CLIP));
            }
            PlayerOrder::Stand => {
                self.goal = None;
                return Some(self.play(STAND_CLIP));
            }
            PlayerOrder::Push => return Some(self.play(PUSH_CLIP)),
            PlayerOrder::Clip(clip) => return Some(self.play(clip.clone())),
            _ => {}
        }
        None
    }

    /// He is in the next unit now, whose coordinates are `shift` away.
    pub fn shift(&mut self, shift: [i32; 3]) {
        let moved = |place: [i32; 3]| std::array::from_fn(|axis| place[axis] + shift[axis]);
        self.goal = self.goal.map(moved);
        if let Some(Turning::Toward(place)) = &mut self.turning {
            *place = moved(*place);
        }
    }

    fn play(&mut self, clip: SceneClip) -> SceneClip {
        let pace = PACES.iter().find(|(own, _)| clip.host.is_none() && *own == clip.clip);
        self.pace = pace.map_or(0, |(_, pace)| *pace);
        clip
    }

    /// One tick: the step he takes, where he looks, and the clip that starts
    /// when he arrives.
    pub fn tick(&mut self, at: [i32; 3], mut facing: i64) -> ([i32; 2], i64, Option<SceneClip>) {
        if let Some(turning) = self.turning {
            let to = match turning {
                Turning::To(yaw) => yaw,
                Turning::Toward(place) => toward(at, place).unwrap_or(facing),
            };
            facing = approach(facing, to, TURN);
            if facing == to & 0xfff {
                self.turning = None;
            }
        }
        let Some(goal) = self.goal else { return ([0; 2], facing, None) };
        let away = [0, 1].map(|axis| i64::from(goal[axis] - at[axis]));
        // He is there within two frames of it.
        if away[0] * away[0] + away[1] * away[1] < (2 * self.pace) * (2 * self.pace) {
            return ([0; 2], facing, self.obey(&PlayerOrder::Stand));
        }
        let facing = toward(at, goal).unwrap_or(facing);
        (step_along(self.pace, facing), facing, None)
    }
}

/// A place a camera stands at or looks at: along the object's path when it has
/// one.
#[derive(Debug, Clone)]
pub struct Track {
    pub path: Option<Campath>,
    pub home: [i32; 3],
    /// The next level, when it lies there, and what to add to the path to get
    /// this level's coordinates.
    pub behind: Option<(String, [i32; 3])>,
}

impl Track {
    fn at(&self, ticks: u64) -> [f32; 3] {
        let frame = u32::try_from(ticks / 2).unwrap_or(u32::MAX);
        let on_path = self.path.as_ref().and_then(|path| path.position_at(frame));
        let shift = self.behind.as_ref().map_or([0; 3], |(_, shift)| *shift);
        on_path.map_or(self.home.map(|value| value as f32), |at| [0, 1, 2].map(|axis| at[axis] + shift[axis] as f32))
    }

    fn over(&self, ticks: u64) -> bool {
        self.path.as_ref().is_none_or(|path| ticks / 2 >= u64::from(path.duration()))
    }
}

/// A camera that a script holds. Every order for it starts both paths again.
#[derive(Debug, Clone)]
pub struct Shot {
    eye: Track,
    look: Option<Track>,
    ticks: u64,
    looked: [f32; 3],
    travel: Option<Travel>,
}

/// A camera on its way to a shot: where the eye and the look are, how fast they
/// go, and where they were a frame before.
#[derive(Debug, Clone)]
struct Travel {
    at: [[f32; 3]; 2],
    speed: [[f32; 3]; 2],
    before: [[f32; 3]; 2],
    most: f32,
    ticks: u32,
}

/// How near to the start of its paths a shot begins.
const ARRIVED: f32 = 8.0;

fn length(v: [f32; 3]) -> f32 {
    v.iter().map(|value| value * value).sum::<f32>().sqrt()
}

impl Travel {
    /// One tick, two to a frame. Whether both are there.
    fn tick(&mut self, goals: [[f32; 3]; 2]) -> bool {
        self.ticks += 1;
        if self.ticks % 2 != 1 {
            return false;
        }
        self.before = self.at;
        for (point, goal) in goals.into_iter().enumerate() {
            let away: [f32; 3] = std::array::from_fn(|axis| goal[axis] - self.at[point][axis]);
            // It gains speed at once and never brakes toward the place.
            let mut speed: [f32; 3] = std::array::from_fn(|axis| {
                let (now, gain) = (self.speed[point][axis], away[axis] / 4.0 - self.speed[point][axis]);
                if away[axis] * gain >= 0.0 { now + gain } else { now }
            });
            let fast = length(speed);
            if length(away) < fast {
                self.at[point] = goal;
            } else {
                if fast > self.most {
                    speed = speed.map(|value| value * self.most / fast);
                }
                self.at[point] = std::array::from_fn(|axis| self.at[point][axis] + speed[axis]);
            }
            self.speed[point] = speed;
        }
        let near = |point: usize| (0..3).all(|axis| (goals[point][axis] - self.at[point][axis]).abs() <= ARRIVED);
        near(0) && near(1)
    }

    /// Between two frames it is halfway.
    fn now(&self) -> [[f32; 3]; 2] {
        if self.ticks % 2 == 0 {
            return self.at;
        }
        std::array::from_fn(|point| std::array::from_fn(|axis| (self.before[point][axis] + self.at[point][axis]) / 2.0))
    }
}

/// The point of an object that a camera watches.
pub fn middle(at: [i32; 3], player: bool) -> [f32; 3] {
    let up = if player { PLAYER_MIDDLE } else { OBJECT_MIDDLE };
    [at[0], at[1], at[2].saturating_add(up)].map(|value| value as f32)
}

/// Where a scene's camera stands, what it looks at, and its roll in degrees.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SceneView {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub roll: f32,
}

impl Shot {
    /// Without a place to look at it looks at `watched`. With a slowness the
    /// camera first goes there from where it is; with 0 it cuts.
    pub fn new(eye: Track, look: Option<Track>, watched: [f32; 3], from: SceneView, slowness: i32) -> Self {
        let looked = look.as_ref().map_or(watched, |look| look.at(0));
        let at = [from.eye, from.target];
        let travel = (slowness > 0).then(|| Travel { at, speed: [[0.0; 3]; 2], before: at, most: FULL_SPEED / slowness as f32, ticks: 0 });
        Self { eye, look, ticks: 0, looked, travel }
    }

    /// The eye is on its path; the look goes an eighth of the way each tick.
    pub fn tick(&mut self, watched: [f32; 3]) {
        if let Some(travel) = &mut self.travel {
            let look = self.look.as_ref().map_or(watched, |look| look.at(0));
            if travel.tick([self.eye.at(0), look]) {
                self.looked = travel.at[1];
                self.travel = None;
            }
            return;
        }
        self.ticks += 1;
        let wanted = self.look.as_ref().map_or(watched, |look| look.at(self.ticks));
        self.looked = std::array::from_fn(|axis| self.looked[axis] + (wanted[axis] - self.looked[axis]) / 8.0);
    }

    /// Whether it is at the end of its paths.
    pub fn over(&self) -> bool {
        self.travel.is_none() && self.eye.over(self.ticks) && self.look.as_ref().is_none_or(|look| look.over(self.ticks))
    }

    /// The next level, when its eye is in there already.
    pub fn eye_in(&self) -> Option<&str> {
        self.eye.behind.as_ref().filter(|_| self.travel.is_none()).map(|(name, _)| name.as_str())
    }

    pub fn view(&self, roll: f32) -> SceneView {
        let [eye, target] = self.travel.as_ref().map_or_else(|| [self.eye.at(self.ticks), self.looked], Travel::now);
        SceneView { eye, target, roll }
    }
}

/// The camera's roll, which a script sets at once or over some ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Roll {
    pub now: f32,
    to: f32,
    left: u32,
}

impl Roll {
    pub fn set(&mut self, degrees: i32, ticks: u32) {
        // The short way round.
        let way = (degrees as f32 - self.now + 180.0).rem_euclid(360.0) - 180.0;
        (self.to, self.left) = (self.now + way, ticks);
        if ticks == 0 {
            self.now = degrees as f32;
        }
    }

    pub fn tick(&mut self) {
        if self.left > 0 {
            self.now += (self.to - self.now) / self.left as f32;
            self.left -= 1;
        }
    }
}

/// The voice files by the number scripts give them, in the chosen language.
#[derive(Clone, Debug, Default)]
pub struct Voices {
    language: &'static str,
    files: Option<(VoiceTable, BTreeMap<String, PathBuf>)>,
}

impl Voices {
    /// Find the files beside the archive. Without them every line is silent.
    pub fn beside(bigfile: &Path) -> Self {
        let root = bigfile.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let table = VoiceTable::from_dll(&root.join("sr1.dll")).ok();
        // Chinese has texts and no voices of its own.
        let language = cutscene::voice_language();
        let spoken = [language, cutscene::DEFAULT_LANG].map(|lang| root.join("TRACKS").join(lang));
        let files = spoken.iter().find(|folder| folder.is_dir()).and_then(|folder| script_voice::voice_files(folder).ok());
        Self { language, files: table.zip(files) }
    }

    /// Whether the options chose another language since.
    pub fn outdated(&self) -> bool {
        self.files.is_some() && self.language != cutscene::voice_language()
    }

    /// The file of a line and how many ticks it lasts.
    pub fn line(&self, id: i32) -> Option<(PathBuf, u64)> {
        let (table, files) = self.files.as_ref()?;
        let path = files.get(&table.name(i64::from(id))?.to_ascii_lowercase())?;
        let length = cutscene::ogg_duration_ms(&std::fs::read(path).ok()?)?;
        Some((path.clone(), length.saturating_mul(60).div_ceil(1000)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn he_walks_to_a_place_and_stands_there() {
        let mut puppet = Puppet::default();
        assert_eq!(puppet.obey(&PlayerOrder::Walk([100, 0, 0])), Some(WALK_CLIP));
        let (mut at, mut facing, mut ticks) = ([0, 0, 0], 1024, 0);
        let clip = loop {
            let (step, turned, clip) = puppet.tick(at, facing);
            facing = turned;
            (at[0], at[1]) = (at[0] + step[0], at[1] + step[1]);
            if clip.is_some() {
                break clip;
            }
            ticks += 1;
        };
        assert_eq!((clip, facing, at, ticks), (Some(STAND_CLIP), 0, [72, 0, 0], 9), "8 a tick until within 32");
        assert_eq!(puppet.tick(at, facing), ([0; 2], 0, None));
        assert_eq!(PlayerOrder::Go([1, 2, 3]).moved([10, 0, -1]), PlayerOrder::Go([11, 2, 2]));
        puppet.obey(&PlayerOrder::Go([1000, 0, 0]));
        assert_eq!(puppet.tick(at, facing).0, [0; 2], "his legs do not go");
        puppet.obey(&PlayerOrder::Clip(SceneClip { clip: 2, ..SceneClip::default() }));
        assert_eq!(puppet.tick(at, facing).0, [30, 0], "he runs");
    }

    #[test]
    fn he_turns_a_step_each_tick() {
        let mut puppet = Puppet::default();
        puppet.obey(&PlayerOrder::Turn(200));
        assert_eq!(puppet.tick([0; 3], 0).1, 128);
        assert_eq!(puppet.tick([0; 3], 128).1, 200);
        assert_eq!(puppet.tick([0; 3], 64).1, 64, "the order is over");
        puppet.obey(&PlayerOrder::TurnTo([0, 50, 0]));
        assert_eq!(puppet.tick([0; 3], 1000).1, 1024);
    }

    #[test]
    fn the_camera_follows_what_it_watches_by_an_eighth_each_tick() {
        let still = Track { path: None, home: [8, 0, 0], behind: None };
        let mut shot = Shot::new(still, None, [8.0, 0.0, 0.0], AT_START, 0);
        shot.tick([16.0, 0.0, 0.0]);
        assert_eq!(shot.view(3.0), SceneView { eye: [8.0, 0.0, 0.0], target: [9.0, 0.0, 0.0], roll: 3.0 });
    }

    const AT_START: SceneView = SceneView { eye: [0.0; 3], target: [0.0; 3], roll: 0.0 };

    #[test]
    fn a_camera_goes_to_its_shot_before_the_paths_start() {
        let far = Track { path: None, home: [4000, 0, 0], behind: None };
        let mut shot = Shot::new(far, None, [0.0; 3], AT_START, 40);
        shot.tick([0.0; 3]);
        shot.tick([0.0; 3]);
        assert!((shot.view(0.0).eye[0] - 102.4).abs() < 0.01, "4096 over 40 in a frame");
        assert!(!shot.over());
        let frames = (1..).find(|_| {
            shot.tick([0.0; 3]);
            shot.tick([0.0; 3]);
            shot.over()
        });
        assert!(frames.is_some_and(|frames| (35..60).contains(&frames)), "{frames:?}");
        assert_eq!(shot.view(0.0).eye, [4000.0, 0.0, 0.0]);
    }

    #[test]
    fn the_roll_goes_the_short_way() {
        let mut roll = Roll::default();
        roll.set(350, 2);
        roll.tick();
        assert_eq!(roll.now, -5.0);
        roll.tick();
        roll.tick();
        assert_eq!(roll.now, -10.0);
        roll.set(20, 0);
        assert_eq!(roll.now, 20.0);
    }
}
