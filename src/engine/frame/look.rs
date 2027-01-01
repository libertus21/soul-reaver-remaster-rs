//! He looks around by hand, and aims what he throws (`docs/notes/look.md`).
//!
//! While the button is held the camera stands at his shoulder. The mouse or the
//! right stick turns it, and he stands still. What he throws then flies where it
//! looks.

use super::{FrameState, Stride};
use crate::engine::collision::CollisionMesh;
use crate::engine::input::InputButton;
use crate::engine::scenes::SceneView;
use crate::engine::weapons::TossStage;

/// From the point it looks at to the eye.
const DISTANCE: f64 = 650.0;
/// That point, over his feet. With a weapon ready it is the weapon.
const HEIGHT: i32 = 0x200;
/// How far he looks down and up, and to his right and left.
const REACH: [[i64; 2]; 2] = [[-0x300, 0x200], [-0x400, 0x400]];
/// The eye stays this far from a wall.
const WALL_GAP: f64 = 120.0;
/// Each tick the camera goes this part of the way (INFERRED).
const STEP: f32 = 0.25;

/// Where he looks: how far up, and how far to the left of the way he faces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub up: i64,
    pub left: i64,
    /// How far the way that it goes up and down from is turned down, as he swims.
    down: i64,
    view: SceneView,
}

impl Look {
    fn turn(&mut self, left: i64, up: i64, [ups, lefts]: [[i64; 2]; 2]) {
        self.up = (self.up + up).clamp(ups[0], ups[1]);
        self.left = (self.left + left).clamp(lefts[0], lefts[1]);
    }

    fn way(&self, facing: i64) -> [f64; 3] {
        way(facing + self.left, self.up - self.down)
    }

    pub(super) fn shift(&mut self, by: [i32; 3]) {
        for axis in 0..3 {
            self.view.eye[axis] += by[axis] as f32;
            self.view.target[axis] += by[axis] as f32;
        }
    }

    /// The camera goes on toward its place behind `target`.
    fn follow(&mut self, target: [i32; 3], facing: i64, walls: &CollisionMesh) {
        let way = self.way(facing);
        let behind = |far: f64| [0, 1, 2].map(|axis| (f64::from(target[axis]) - way[axis] * far).round() as i32);
        let free = walls.line_hit(target, behind(DISTANCE + WALL_GAP)).map_or(DISTANCE, |part| ((DISTANCE + WALL_GAP) * part - WALL_GAP).max(0.0));
        let eye = behind(free);
        for axis in 0..3 {
            self.view.eye[axis] += (eye[axis] as f32 - self.view.eye[axis]) * STEP;
            // Beyond the point, so that it has a way to look when it is right there.
            let ahead = target[axis] as f32 + (way[axis] * DISTANCE) as f32;
            self.view.target[axis] += (ahead - self.view.target[axis]) * STEP;
        }
        self.view.roll = 0.0;
    }
}

/// The way that a movement angle and one upward point to.
pub(super) fn way(angle: i64, up: i64) -> [f64; 3] {
    let radians = |angle: i64| angle as f64 * std::f64::consts::TAU / 4096.0;
    let ((sin, cos), (rise, flat)) = (radians(angle).sin_cos(), radians(up).sin_cos());
    [cos * flat, sin * flat, rise]
}

impl FrameState {
    /// He looks around by hand.
    pub fn look(&self) -> Option<Look> {
        self.player_look
    }

    /// He aims or throws what he has.
    pub fn aims(&self) -> bool {
        self.player_toss.is_some()
    }

    /// The player turns his look, to the left and up.
    pub fn turn_look(&mut self, left: i64, up: i64) {
        let reach = self.player_toss.as_ref().map_or(REACH, |toss| toss.moves.reach);
        if let Some(look) = &mut self.player_look {
            look.turn(left, up, reach);
        }
    }

    /// How far down his camera looks, 4096 per turn.
    pub(super) fn view_down(&self) -> i64 {
        let Some(view) = self.camera.as_ref().map(crate::engine::follow_camera::FollowCamera::view) else { return 0 };
        let [x, y, z] = [0, 1, 2].map(|axis| f64::from(view.target[axis] - view.eye[axis]));
        ((-z).atan2(x.hypot(y)) * 4096.0 / std::f64::consts::TAU).round() as i64
    }

    pub(super) fn look_view(&self) -> Option<SceneView> {
        self.player_look.map(|look| look.view)
    }

    /// Where a throw goes that he aims by hand.
    pub(super) fn look_way(&self) -> Option<[f64; 3]> {
        let look = self.player_look?;
        Some(look.way(self.player_facing.unwrap_or(1024)))
    }

    /// He begins to look, or ends. He has to stand still for it, to aim, or to swim: then
    /// he swims on, and what he throws there is always aimed by hand.
    pub(super) fn tick_look(&mut self) {
        let aiming = self.player_toss.is_some();
        let still = self.stride == Stride::Still && !self.player_moving && !self.player_crouching && self.free();
        let swims = self.player_swim.as_ref().filter(|swim| swim.is_free());
        let down = swims.zip(self.player_toss.as_ref()).map(|(swim, toss)| swim.pitch - toss.moves.higher);
        let asks = self.current_input.is_held(InputButton::Look) && (self.player_grounded || swims.is_some());
        let can = (asks || down.is_some()) && self.puppet.is_none() && !self.player_health.dying();
        // What he has begun to throw goes where he aimed it.
        let throwing = self.player_toss.as_ref().is_some_and(|toss| toss.stage == TossStage::Throw);
        if !can || !(aiming || still || swims.is_some()) || throwing && self.player_look.is_none() {
            self.player_look = None;
        } else if self.player_look.is_none() {
            let view = self.camera.as_ref().map(crate::engine::follow_camera::FollowCamera::view).unwrap_or_default();
            self.player_look = Some(Look { up: 0, left: 0, down: down.unwrap_or(0), view });
        }
        // The limits of what he aims with may be nearer.
        self.turn_look(0, 0);
    }

    /// The camera at his shoulder. Returns its eye and the point that it goes round.
    pub(super) fn tick_look_camera(&mut self) -> Option<SceneView> {
        let (mut look, feet) = (self.player_look?, self.player_position()?);
        let ready = self.player_toss.is_some().then(|| self.live.get(self.player_held?).ok().map(|weapon| weapon.position)).flatten();
        // Swimming, over where his feet are when he is upright.
        let feet = self.player_swim.as_ref().map_or(feet, |swim| {
            let [x, y, z] = swim.pelvis();
            [x, y, z - self.player_moves.pelvis]
        });
        let target = ready.unwrap_or([feet[0], feet[1], feet[2] + HEIGHT]);
        look.follow(target, self.player_facing.unwrap_or(1024), self.world.camera_walls());
        self.player_look = Some(look);
        Some(SceneView { target: target.map(|axis| axis as f32), ..look.view })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_angle_up_is_a_way_up() {
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
        assert!(near(way(0, 0), [1.0, 0.0, 0.0]) && near(way(1024, 0), [0.0, 1.0, 0.0]) && near(way(1024, 1024), [0.0, 0.0, 1.0]));
    }
}
