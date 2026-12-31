//! What the scripts of all units have in common: the one camera, and the voice
//! that speaks (`docs/notes/event-runtime.md`, "Other units").

use super::{Abroad, EventRuntime, between};
use crate::engine::weather::Air;
use crate::engine::scenes::{Roll, SceneView, Shot, Track, middle};

/// How slowly the camera leaves the one behind the player for a shot.
const FOLLOW_SLOWNESS: i32 = 8;

/// The unit whose script started a shot, and where the zero of it is for the
/// player's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Home {
    pub name: String,
    pub origin: [i32; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Stage {
    pub mode: i32,
    pub(super) saved: Vec<i32>,
    pub(super) slowness: i32,
    pub(super) tilt: i32,
    pub(super) roll_to: i32,
    pub(super) distance: i32,
    /// What the next shot stands at and looks at.
    pub(super) focus: [Option<Track>; 2],
    /// The one that is on, in the coordinates of its home.
    pub(super) shot: Option<Shot>,
    home: Home,
    /// The object a shot without a place to look at watches, by its unit, its
    /// place there at first and its number. Without one it is the player.
    pub(super) watched: Option<(Option<i16>, [i32; 3], u32)>,
    pub(super) roll: Roll,
    /// The camera behind the player, where a shot may start from.
    behind: SceneView,
    /// The snow, the rain and the fog.
    pub air: Air,
    clock: u64,
    /// When the line that plays is over.
    pub(super) voice_end: u64,
}

fn seen_from(point: [f32; 3], from: [i32; 3], to: [i32; 3]) -> [f32; 3] {
    std::array::from_fn(|axis| point[axis] + (from[axis] - to[axis]) as f32)
}

fn view_from(view: SceneView, from: [i32; 3], to: [i32; 3]) -> SceneView {
    SceneView { eye: seen_from(view.eye, from, to), target: seen_from(view.target, from, to), ..view }
}

impl Stage {
    /// The camera a script holds, while it holds one, for the player's unit.
    pub fn view(&self) -> Option<SceneView> {
        Some(view_from(self.shot.as_ref()?.view(self.roll.now), self.home.origin, [0; 3]))
    }

    /// The unit that the eye of that camera is in.
    pub fn eye_in(&self) -> Option<&str> {
        Some(self.shot.as_ref()?.eye_in().unwrap_or(&self.home.name))
    }

    /// How long the line that plays goes on.
    pub(super) fn speaks_for(&self) -> Option<u64> {
        self.voice_end.checked_sub(self.clock).filter(|left| *left > 0)
    }

    pub(super) fn speak(&mut self, ticks: u64) {
        self.voice_end = self.clock + ticks;
    }

    /// One tick, with the point that a shot watches.
    pub fn tick(&mut self, behind: Option<SceneView>, watched: [f32; 3]) {
        self.clock += 1;
        self.roll.tick();
        self.behind = behind.unwrap_or(self.behind);
        let watched = seen_from(watched, [0; 3], self.home.origin);
        if let Some(shot) = &mut self.shot {
            shot.tick(watched);
        }
    }

    /// The player's unit is another one: its zero is `shift` away.
    pub(super) fn shift(&mut self, shift: [i32; 3]) {
        self.home.origin = std::array::from_fn(|axis| self.home.origin[axis] + shift[axis]);
        self.behind = view_from(self.behind, shift, [0; 3]);
    }

    /// Change the camera. The fixed one starts again each time; the others keep
    /// the mode they replace for the script that gives it back.
    pub(super) fn set(&mut self, mode: i32, home: Home, watched: [f32; 3]) {
        if mode != self.mode {
            if self.saved.len() == 3 {
                self.saved.remove(0);
            }
            self.saved.push(self.mode);
        }
        self.mode = mode;
        let from = view_from(self.view().unwrap_or(self.behind), [0; 3], home.origin);
        self.shot = None;
        if matches!(mode, 12 | 13 | 16) {
            self.slowness = FOLLOW_SLOWNESS;
        }
        if mode == 5 {
            let [eye, look] = std::mem::take(&mut self.focus);
            let watched = seen_from(watched, [0; 3], home.origin);
            self.shot = eye.map(|eye| Shot::new(eye, look, watched, from, self.slowness));
            self.home = home;
        }
    }

    /// Back to the camera before the shots.
    pub(super) fn restore(&mut self) {
        self.mode = self.saved.pop().unwrap_or(13);
        (self.shot, self.watched) = (None, None);
    }
}

impl Abroad {
    /// The point that a shot without a place to look at watches, for the
    /// player's unit. `own` are the scripts that run, `player` is where he is.
    pub fn watched(&self, own: Option<&EventRuntime>, player: [i32; 3]) -> [f32; 3] {
        let Some((unit, home, id)) = self.stage.watched else { return middle(player, true) };
        let its = own.filter(|own| own.unit == unit).or_else(|| self.unit(unit?));
        let at = its.and_then(|its| its.here.get(&id).copied()).unwrap_or(home);
        middle(between(at, its.map_or([0; 3], |its| its.origin), [0; 3]), false)
    }
}
