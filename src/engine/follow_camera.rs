//! The camera that follows Raziel (`docs/notes/follow-camera.md`).
//!
//! It is part of the simulation: his stick is read in the camera's axes, so
//! where it looks decides where he goes. It does not hang from his back. When
//! he runs it is dragged along, as if tied to him, and it only goes round
//! behind him when he has stood still for a while.

use crate::engine::collision::CollisionMesh;
use crate::engine::player_physics::{TIME_MULT_PER_TICK, angle_diff, approach};
use crate::engine::scenes::{CameraOrder, SceneView};

/// From the point it looks at to the eye.
pub const DISTANCE: i32 = 2250;
/// How far it looks down.
pub const TILT: i32 = 57;
/// The point it looks at, over his feet.
pub const FOCUS_HEIGHT: i32 = 352;
/// How far the player can tilt it, up and down.
const TILT_RANGE: [i32; 2] = [-400, 800];
/// How near and far a script can put it.
const REACH_RANGE: [i32; 2] = [512, 4096];
/// His speed is this at least when he runs and the camera looks ahead.
const RUNNING: i32 = 23;
/// Standing still this long, the camera goes round behind him. After the
/// player has turned it himself, not any more.
const PATIENCE: i64 = 10 * 30 * 0x1000;
const HELD_PATIENCE: i64 = 60 * 60 * 30 * 0x1000;
/// The eye stays this far from a wall, and this near at the closest.
const WALL_GAP: i32 = 120;
const NEAREST: i32 = 400;
/// Farther than this from him it starts again behind him.
const LOST: i32 = 8000;
/// In the water (`CAMERA_ChangeToUnderWater`): its distance, and how fast
/// it turns behind him (`0x40` a frame).
const WATER_DISTANCE: i32 = 1600;
const WATER_TURN: i64 = 0x40;
/// Under water it tilts to `his tilt - 0x380`, by a sixteenth of what is
/// left a frame, at most `0x20`; at the surface it looks down `0xAB`.
const WATER_TILT: i64 = 0x380;
const SURFACE_TILT: i32 = 0xAB;
/// Under water the eye stays this far under the surface.
const UNDER_THE_SURFACE: i32 = 0xA0;

/// Raziel in the water, for the camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swimming {
    /// His bone 1, which it looks at instead of his feet.
    pub pelvis: [i32; 3],
    /// His tilt (`0` upright, `0x400` level).
    pub pitch: i64,
    pub at_surface: bool,
    /// The water's height.
    pub water: i32,
}

/// What it follows, once a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Followed {
    pub feet: [i32; 3],
    /// His movement angle: `0` is world `+X`.
    pub facing: i64,
    pub in_the_air: bool,
    /// He sneaks, swims or stands: the camera does not look ahead.
    pub slow: bool,
    pub swimming: Option<Swimming>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FollowCamera {
    focus: [i32; 3],
    /// Where it looks, as a movement angle.
    yaw: i64,
    wanted: i64,
    distance: i32,
    reach: i32,
    tilt: i32,
    wanted_tilt: i32,
    /// How far the player has tilted it himself.
    leaning: i32,
    /// Limit of the speed of the point it looks at.
    pace: i32,
    still: i64,
    before: Followed,
    /// The height he last stood at.
    stood: i32,
    ahead: i64,
    ran: i64,
    /// Its distance and tilt before he went into the water.
    dry: Option<[i32; 2]>,
}

impl FollowCamera {
    /// Right behind him.
    pub fn behind(who: Followed, reach: i32, tilt: i32) -> Self {
        let focus = focus_of(who);
        Self {
            focus,
            yaw: who.facing & 0xfff,
            wanted: who.facing & 0xfff,
            distance: reach,
            reach,
            tilt,
            wanted_tilt: tilt,
            leaning: 0,
            pace: 200,
            still: -PATIENCE,
            before: who,
            stood: focus[2],
            ahead: 0,
            ran: 0,
            dry: None,
        }
    }

    /// The angle that the stick is read from: pushing it up goes there.
    pub fn yaw(&self) -> i64 {
        self.yaw
    }

    /// When it is too far to go to him, it starts again behind him.
    pub fn keep(&mut self, who: Followed) {
        let target = focus_of(who);
        if length([0, 1, 2].map(|axis| target[axis] - self.focus[axis])) >= LOST {
            *self = Self { leaning: self.leaning, ..Self::behind(who, self.reach, self.wanted_tilt) };
        }
    }

    /// The player turns it himself.
    pub fn turn(&mut self, yaw: i64, tilt: i32) {
        self.yaw = (self.yaw + yaw) & 0xfff;
        self.wanted = self.yaw;
        self.leaning = (self.leaning + tilt).clamp(TILT_RANGE[0], TILT_RANGE[1]);
        self.still = -HELD_PATIENCE;
    }

    /// Do what a script asks, at once or little by little.
    pub fn obey(&mut self, order: CameraOrder, at_once: bool) {
        match order {
            CameraOrder::Distance(distance) => {
                self.reach = distance.clamp(REACH_RANGE[0], REACH_RANGE[1]);
                if at_once {
                    self.distance = self.reach;
                }
            }
            CameraOrder::Tilt(degrees) => {
                self.wanted_tilt = angle_diff(0, units(degrees)) as i32;
                if at_once {
                    self.tilt = self.wanted_tilt;
                }
            }
            CameraOrder::Yaw(degrees) => {
                self.wanted = (1024 - units(degrees)) & 0xfff;
                if at_once {
                    self.yaw = self.wanted;
                }
            }
        }
    }

    /// The same camera in the coordinates of another unit.
    pub fn shift(&mut self, by: [i32; 3]) {
        for axis in 0..3 {
            self.focus[axis] += by[axis];
            self.before.feet[axis] += by[axis];
        }
        self.stood += by[2];
    }

    /// A scene has the camera. Afterwards it goes on from there.
    pub fn lend(&mut self, view: SceneView, who: Followed) {
        let way: [f32; 3] = [0, 1, 2].map(|axis| view.target[axis] - view.eye[axis]);
        if way[0] != 0.0 || way[1] != 0.0 {
            self.yaw = angle_of(way[0], way[1]);
        }
        self.wanted = self.yaw;
        self.focus = view.target.map(|axis| axis as i32);
        self.distance = way.iter().map(|part| part * part).sum::<f32>().sqrt() as i32;
        self.before = who;
        (self.still, self.ahead, self.ran) = (-PATIENCE, 0, 0);
    }

    /// From where it is, it turns behind him.
    pub fn go_behind(&mut self, facing: i64) {
        self.wanted = facing & 0xfff;
    }

    pub fn tick(&mut self, who: Followed, walls: &CollisionMesh) {
        self.water(who.swimming);
        let target = focus_of(who);
        let was = self.before;
        let speed = flat_length([who.feet[0] - was.feet[0], who.feet[1] - was.feet[1]]);
        if !who.in_the_air {
            self.stood = target[2];
        }

        let gap: [i32; 3] = [0, 1, 2].map(|axis| target[axis] - self.focus[axis]);
        let slack = (self.distance / 100).max(20);
        self.pace = (self.pace + ((length(gap) - self.pace + slack) >> 2)).max(1);

        // He drags it along: it turns to where he is seen from the eye.
        if speed > 0 {
            let eye = self.eye();
            let seen = angle_of((target[0] - eye[0]) as f32, (target[1] - eye[1]) as f32);
            self.wanted = (self.yaw + angle_diff(self.yaw, seen) * 0xc00 / 0x1000) & 0xfff;
        }
        if who.feet != was.feet || who.facing != was.facing {
            self.still = if self.still < -PATIENCE { self.still } else { -PATIENCE };
        } else {
            self.still += TIME_MULT_PER_TICK;
        }
        if self.still > 0 && who.swimming.is_none() {
            self.wanted = approach(self.wanted, who.facing, 0x20 * TIME_MULT_PER_TICK >> 12);
        }
        if let Some(swimming) = who.swimming {
            // It turns behind him, and tilts with him (`CAMERA_FollowPlayerTilt`).
            self.wanted = approach(self.yaw, who.facing, WATER_TURN * TIME_MULT_PER_TICK >> 12);
            self.wanted_tilt = self.water_tilt(swimming);
        }

        self.reach_out(walls);
        let left = i64::from(self.wanted_tilt - self.tilt);
        self.tilt = match who.swimming {
            // A sixteenth a frame, at most 0x20, split over its two ticks.
            // Like the original it stops short when less than 16 is left.
            Some(_) => {
                let frame = (left / 16).clamp(-0x20, 0x20);
                self.tilt + if frame.abs() == 1 { frame } else { frame / 2 } as i32
            }
            None if left >> 2 == 0 => self.wanted_tilt,
            None => self.tilt + limited(left >> 2, 0x20) as i32,
        };
        let left = angle_diff(self.yaw, self.wanted);
        let (near, most) = if self.still > 0 { (left >> 2, 0x20) } else { (left >> 1, 0xa0) };
        self.yaw = (self.yaw + if near == 0 { left } else { limited(near, most) }) & 0xfff;

        // Level: as fast as the gap asks, up to the pace.
        let step = [gap[0] >> 2, gap[1] >> 2];
        let long = flat_length(step);
        for axis in 0..2 {
            let part = if long > self.pace { step[axis] * self.pace / long * TIME_MULT_PER_TICK as i32 >> 12 } else { step[axis] };
            self.focus[axis] = if step == [0, 0] { target[axis] } else { self.focus[axis] + part };
        }
        // It goes up slowly, and does not follow a jump down before its end.
        // In the water it follows him up and down as it does across.
        if who.swimming.is_some() {
            let step = gap[2] >> 2;
            let part = if long > self.pace { step * self.pace / long * TIME_MULT_PER_TICK as i32 >> 12 } else { step };
            self.focus[2] = if step == 0 { target[2] } else { self.focus[2] + part };
            self.look_ahead(who, speed);
            self.before = who;
            return;
        }
        let drop = gap[2] < 0;
        let most = if drop && (!who.in_the_air || target[2] < self.stood) { gap[2].abs() * 2 } else { gap[2].abs() / 6 };
        let step = limited(i64::from(gap[2] >> 2), i64::from(most)) as i32;
        self.focus[2] = if step == 0 { target[2] } else { self.focus[2] + step };

        self.look_ahead(who, speed);
        self.before = who;
    }

    /// Into the water it comes nearer; out of it, it goes back to where it
    /// was (`CAMERA_ChangeToUnderWater`, `CAMERA_ChangeToOutOfWater`).
    fn water(&mut self, swimming: Option<Swimming>) {
        match (self.dry, swimming) {
            (None, Some(_)) => {
                self.dry = Some([self.reach, self.wanted_tilt]);
                self.reach = WATER_DISTANCE;
            }
            (Some([reach, tilt]), None) => {
                self.dry = None;
                (self.reach, self.wanted_tilt) = (reach, tilt);
            }
            _ => {}
        }
    }

    /// The tilt it goes to in the water.
    fn water_tilt(&self, swimming: Swimming) -> i32 {
        if swimming.at_surface {
            return SURFACE_TILT;
        }
        let tilt = (swimming.pitch - WATER_TILT).clamp(-0x400, 0x400) as i32;
        // Not so high that the eye would come out of the water.
        let room = swimming.water - UNDER_THE_SURFACE - self.focus[2];
        if room.abs() < self.distance {
            let most = angle_of(((self.distance * self.distance - room * room) as f32).sqrt(), room as f32);
            return tilt.min(angle_diff(0, most) as i32);
        }
        tilt
    }

    /// The eye goes in front of a wall at once, and back out slowly.
    fn reach_out(&mut self, walls: &CollisionMesh) {
        let mut free = self.reach;
        let full = self.eye_at(self.reach);
        let side = [-self.along()[1], self.along()[0]].map(|part| (part * WALL_GAP as f64) as i32);
        for way in [0, -1, 1] {
            let end = [full[0] + side[0] * way, full[1] + side[1] * way, full[2]];
            if let Some(part) = walls.line_hit(self.focus, end) {
                free = free.min(((f64::from(self.reach) * part) as i32 - WALL_GAP).max(NEAREST));
            }
        }
        let left = i64::from(free - self.distance);
        let step = if left < 0 { limited(left >> 1, 0x200) } else { limited(left >> 3, 0x40) };
        self.distance = if step == 0 { free } else { self.distance + step as i32 };
    }

    /// Running across the picture, it looks a little to where he goes.
    fn look_ahead(&mut self, who: Followed, speed: i32) {
        let mut wanted = 0;
        let mut most = 3;
        if speed >= RUNNING && !who.slow {
            self.ran += 1;
            let across = angle_diff(self.yaw + self.ahead, who.facing);
            if (0x191..0x640).contains(&across.abs()) {
                let grown = if self.ran > 35 { self.ran * 3 - 70 } else { self.ran };
                wanted = grown.min(80) * if across < 1 { -1 } else { 1 };
                most = if (wanted - self.ahead).abs() > 80 { 12 } else { 8 };
            }
        } else {
            self.ran = 0;
        }
        let left = wanted - self.ahead;
        self.ahead += if left >> 2 == 0 { left } else { limited(left >> 2, most) };
    }

    fn along(&self) -> [f64; 2] {
        let (sin, cos) = radians(self.yaw).sin_cos();
        [cos, sin]
    }

    fn eye_at(&self, distance: i32) -> [i32; 3] {
        let (sin, cos) = radians(i64::from(self.tilt + self.leaning)).sin_cos();
        let [x, y] = self.along();
        let flat = f64::from(distance) * cos;
        let back = [-x * flat, -y * flat, f64::from(distance) * sin];
        [0, 1, 2].map(|axis| self.focus[axis] + back[axis].round() as i32)
    }

    pub fn eye(&self) -> [i32; 3] {
        self.eye_at(self.distance)
    }

    /// What it shows.
    pub fn view(&self) -> SceneView {
        let eye = self.eye();
        let turned = Self { yaw: self.yaw + self.ahead, ..self.clone() };
        let target = [0, 1, 2].map(|axis| eye[axis] + turned.focus[axis] - turned.eye()[axis]);
        SceneView { eye: eye.map(|axis| axis as f32), target: target.map(|axis| axis as f32), roll: 0.0 }
    }
}

fn focus_of(who: Followed) -> [i32; 3] {
    match who.swimming {
        Some(swimming) => swimming.pelvis,
        None => [who.feet[0], who.feet[1], who.feet[2] + FOCUS_HEIGHT],
    }
}

fn radians(angle: i64) -> f64 {
    angle as f64 * std::f64::consts::TAU / 4096.0
}

fn units(degrees: i32) -> i64 {
    i64::from(degrees.rem_euclid(360)) * 4096 / 360
}

fn angle_of(x: f32, y: f32) -> i64 {
    (f64::from(y).atan2(f64::from(x)) * 4096.0 / std::f64::consts::TAU).round() as i64 & 0xfff
}

/// A step within `most` for each frame of the original's.
fn limited(step: i64, most: i64) -> i64 {
    if step.abs() > most { step.signum() * (most * TIME_MULT_PER_TICK >> 12) } else { step }
}

fn length(way: [i32; 3]) -> i32 {
    way.iter().map(|&part| f64::from(part).powi(2)).sum::<f64>().sqrt() as i32
}

fn flat_length(way: [i32; 2]) -> i32 {
    length([way[0], way[1], 0])
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Followed = Followed { feet: [0; 3], facing: 1024, in_the_air: false, slow: false, swimming: None };

    fn open() -> CollisionMesh {
        CollisionMesh::from_room_triangles(&[], &[])
    }

    #[test]
    fn it_starts_behind_him_and_a_little_above() {
        let camera = FollowCamera::behind(START, DISTANCE, TILT);
        let eye = camera.eye();
        assert_eq!(eye[0], 0);
        assert!((-2250..-2230).contains(&eye[1]), "{eye:?}");
        assert!((500..600).contains(&eye[2]), "{eye:?}");
    }

    #[test]
    fn running_across_drags_it_and_does_not_make_it_spin() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        let walls = open();
        let mut who = START;
        // The stick to the right, as the camera sees it, for two seconds.
        for _ in 0..120 {
            who.facing = (camera.yaw() - 1024) & 0xfff;
            let (sin, cos) = radians(who.facing).sin_cos();
            who.feet[0] += (30.0 * cos).round() as i32;
            who.feet[1] += (30.0 * sin).round() as i32;
            camera.tick(who, &walls);
        }
        let turned = angle_diff(1024, camera.yaw());
        assert!((-1700..-600).contains(&turned), "it turns slowly: {turned}");
    }

    #[test]
    fn standing_still_it_waits_before_it_goes_behind_him() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        let walls = open();
        let turned = Followed { facing: 0, ..START };
        for _ in 0..590 {
            camera.tick(turned, &walls);
        }
        assert_eq!(camera.yaw(), 1024);
        for _ in 0..300 {
            camera.tick(turned, &walls);
        }
        assert_eq!(camera.yaw(), 0);
        camera.turn(700, 0);
        for _ in 0..2000 {
            camera.tick(turned, &walls);
        }
        assert_eq!(camera.yaw(), 700, "the player wants it there");
    }

    #[test]
    fn a_script_moves_it_at_once_or_little_by_little() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        camera.obey(CameraOrder::Distance(1600), true);
        camera.obey(CameraOrder::Tilt(5), true);
        assert_eq!((camera.distance, camera.tilt), (1600, 56), "5 degrees is what it always looks down");
        camera.obey(CameraOrder::Tilt(30), false);
        camera.obey(CameraOrder::Distance(9000), false);
        camera.tick(START, &open());
        assert!((56..100).contains(&camera.tilt) && (1600..1700).contains(&camera.distance));
        for _ in 0..300 {
            camera.tick(START, &open());
        }
        assert_eq!((camera.distance, camera.tilt), (4096, 341));
        camera.obey(CameraOrder::Yaw(270), true);
        assert_eq!(camera.yaw(), 2048);
    }

    #[test]
    fn a_wall_behind_him_brings_the_eye_in_front_of_it() {
        let wall = [[-3000, -1000, -500], [3000, -1000, -500], [3000, -1000, 3000], [-3000, -1000, 3000]];
        let walls = CollisionMesh::from_room_triangles(&wall, &[[0, 1, 2], [0, 2, 3]]);
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        for _ in 0..30 {
            camera.tick(START, &walls);
        }
        assert!((-1000..-700).contains(&camera.eye()[1]), "{:?}", camera.eye());
    }

    fn swimming(pitch: i64, at_surface: bool) -> Followed {
        let swimming = Swimming { pelvis: [0, 0, -3000], pitch, at_surface, water: 0 };
        Followed { feet: [0, 0, -3317], swimming: Some(swimming), slow: true, ..START }
    }

    #[test]
    fn in_the_water_it_comes_nearer_and_tilts_with_him() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        let walls = open();
        // Level, it looks down a little at him.
        for _ in 0..600 {
            camera.tick(swimming(0x400, false), &walls);
        }
        assert_eq!(camera.distance, WATER_DISTANCE);
        assert_eq!(camera.focus, [0, 0, -3000], "it looks at his pelvis");
        assert!((0x70..=0x80).contains(&camera.tilt), "{}", camera.tilt);
        // Diving, it looks down along him.
        for _ in 0..600 {
            camera.tick(swimming(0x600, false), &walls);
        }
        assert!((0x270..=0x280).contains(&camera.tilt), "{}", camera.tilt);
        // Out of the water it goes back.
        for _ in 0..600 {
            camera.tick(START, &walls);
        }
        assert_eq!((camera.distance, camera.tilt), (DISTANCE, TILT));
    }

    #[test]
    fn under_water_the_eye_stays_under_the_surface() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        let walls = open();
        let near = |pitch| {
            let mut who = swimming(pitch, false);
            who.swimming.as_mut().unwrap().pelvis[2] = -500;
            who
        };
        for _ in 0..600 {
            camera.tick(near(0x7FF), &walls);
        }
        assert!(camera.eye()[2] <= -UNDER_THE_SURFACE + 1, "{:?}", camera.eye());
        for _ in 0..600 {
            camera.tick(swimming(0x400, true), &walls);
        }
        assert!((SURFACE_TILT - 15..=SURFACE_TILT).contains(&camera.tilt), "at the surface it looks down: {}", camera.tilt);
    }
}
