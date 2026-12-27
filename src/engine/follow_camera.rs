//! The camera that follows Raziel (`docs/notes/follow-camera.md`).
//!
//! It is part of the simulation: his stick is read in the camera's axes, so
//! where it looks decides where he goes. It does not hang from his back. When
//! he runs it is dragged along, as if tied to him, and it only goes round
//! behind him when he has stood still for a while.

use crate::engine::camera_feelers::{self as feelers, Felt};
use crate::engine::collision::CollisionMesh;
use crate::engine::player_physics::{TIME_MULT_PER_TICK, angle_diff, approach};
use crate::engine::scenes::{CameraOrder, SceneView};

/// From the point it looks at to the eye.
pub const DISTANCE: i32 = 1600;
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
/// player has turned it himself, or it has gone round something, not any more
/// until he moves.
const PATIENCE: i64 = 10 * 30 * 0x1000;
const HELD_PATIENCE: i64 = 60 * 60 * 30 * 0x1000;
/// With less room than this and no way out it looks for another side, unless
/// he pushes against something: then it waits a little.
const TIGHT: i32 = 400;
const PUSHING: i16 = 10;
/// It tries every side in these steps, and turns there this fast.
const TRY_STEP: i64 = 0x80;
const TURN_AWAY: i64 = 0x70;
/// How long it remembers that something was in the way, in ticks.
const WARY: i32 = 30;
/// How far out it feels to the side that it turns to.
const LEAN: i32 = 0x48;
/// Over or under him in the water it stays this much nearer.
const WATER_ROOM: i32 = 150;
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
    /// The stick is held away from the camera.
    pub pushing: bool,
    pub swimming: Option<Swimming>,
}

/// How it keeps off what is between it and him.
#[derive(Debug, Clone, Default, PartialEq)]
struct Keeping {
    /// The room there is for it.
    room: i32,
    rooms: [i32; 4],
    met: bool,
    /// The lines over and under it are tried by turns.
    turn: bool,
    /// Where it is going round to because it had no room.
    away: Option<i64>,
    /// Ticks since something was in the way, down from [`WARY`].
    wary: i32,
    /// How far it slides round something, and to which side.
    veer: i64,
    side: u8,
    /// Ticks in a row with too little room, one after the other.
    pushed: i32,
    pushes: bool,
    squeezed: i16,
    /// Where the eye was, and whether it stays there.
    eye: [i32; 3],
    settled: bool,
    /// The player turns it, now and a tick ago, and to which side.
    held: bool,
    was_held: bool,
    turned: bool,
    lean: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FollowCamera {
    focus: [i32; 3],
    /// Where it looks, as a movement angle.
    yaw: i64,
    wanted: i64,
    /// Where it turns now on its way there.
    going: i64,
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
    keeping: Keeping,
}

impl FollowCamera {
    /// Right behind him.
    pub fn behind(who: Followed, reach: i32, tilt: i32) -> Self {
        let focus = focus_of(who);
        Self {
            focus,
            yaw: who.facing & 0xfff,
            wanted: who.facing & 0xfff,
            going: who.facing & 0xfff,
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
            keeping: Keeping { room: reach, rooms: [reach; 4], lean: LEAN, ..Keeping::default() },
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
        (self.wanted, self.going, self.keeping.away) = (self.yaw, self.yaw, None);
        if yaw != 0 {
            self.keeping.lean = if yaw > 0 { -LEAN } else { LEAN };
        }
        (self.keeping.held, self.keeping.turned) = (true, true);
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
                (self.going, self.keeping.away) = (self.wanted, None);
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
        self.keeping.eye = [0, 1, 2].map(|axis| self.keeping.eye[axis] + by[axis]);
    }

    /// A scene has the camera. Afterwards it goes on from there.
    pub fn lend(&mut self, view: SceneView, who: Followed) {
        let way: [f32; 3] = [0, 1, 2].map(|axis| view.target[axis] - view.eye[axis]);
        if way[0] != 0.0 || way[1] != 0.0 {
            self.yaw = angle_of(way[0], way[1]);
        }
        (self.wanted, self.going) = (self.yaw, self.yaw);
        self.keeping = Keeping { room: self.reach, rooms: [self.reach; 4], lean: self.keeping.lean, ..Keeping::default() };
        self.focus = view.target.map(|axis| axis as i32);
        self.distance = way.iter().map(|part| part * part).sum::<f32>().sqrt() as i32;
        self.before = who;
        (self.still, self.ahead, self.ran) = (-PATIENCE, 0, 0);
    }

    /// From where it is, it turns behind him.
    pub fn go_behind(&mut self, facing: i64) {
        self.wanted = facing & 0xfff;
        self.going = self.wanted;
    }

    /// `walls` are those of his unit and then those of the next ones.
    pub fn tick(&mut self, who: Followed, walls: &[&CollisionMesh]) {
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
        if speed > 0 && self.keeping.away.is_none() {
            let eye = self.eye();
            let seen = angle_of((target[0] - eye[0]) as f32, (target[1] - eye[1]) as f32);
            self.wanted = (self.yaw + angle_diff(self.yaw, seen) * 0xc00 / 0x1000) & 0xfff;
        }
        if who.feet != was.feet || who.facing != was.facing {
            self.still = -PATIENCE;
        } else {
            self.still += TIME_MULT_PER_TICK;
        }
        if speed > 0 && !self.keeping.turned {
            self.keeping.held = false;
        }
        if self.still > 0 && who.swimming.is_none() {
            [self.wanted, self.going] = [self.wanted, self.going].map(|angle| approach(angle, who.facing, 0x20 * TIME_MULT_PER_TICK >> 12));
            self.keeping.held = true;
        }
        if let Some(swimming) = who.swimming {
            // It turns behind him, and tilts with him (`CAMERA_FollowPlayerTilt`).
            self.wanted = approach(self.yaw, who.facing, WATER_TURN * TIME_MULT_PER_TICK >> 12);
            self.wanted_tilt = self.water_tilt(swimming);
        }

        self.keep_off(who, speed, walls);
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
        let left = angle_diff(self.yaw, self.going);
        let (near, most) = match self.keeping.away {
            Some(_) => (left >> 2, TURN_AWAY),
            None if self.still > 0 => (left >> 2, 0x20),
            None => (left >> 1, 0xa0),
        };
        self.yaw = (self.yaw + if near == 0 { left } else { limited(near, most) }) & 0xfff;
        if self.keeping.away.is_some_and(|to| angle_diff(self.yaw, to).abs() < 4) {
            self.keeping.away = None;
        }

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
            self.settle(who);
            return;
        }
        let drop = gap[2] < 0;
        let most = if drop && (!who.in_the_air || target[2] < self.stood) { gap[2].abs() * 2 } else { gap[2].abs() / 6 };
        let step = limited(i64::from(gap[2] >> 2), i64::from(most)) as i32;
        self.focus[2] = if step == 0 { target[2] } else { self.focus[2] + step };

        self.look_ahead(who, speed);
        self.settle(who);
    }

    fn settle(&mut self, who: Followed) {
        self.before = who;
        let eye = self.eye();
        self.keeping.settled = eye == self.keeping.eye;
        self.keeping.eye = eye;
        (self.keeping.was_held, self.keeping.turned) = (self.keeping.held, false);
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

    /// Feel for walls as if it stood there, all the way out.
    fn feel(&mut self, who: Followed, yaw: i64, walls: &[&CollisionMesh]) -> Felt {
        let eye = Self { yaw, ..self.clone() }.eye_at(self.reach);
        let mut from = focus_of(who);
        let under = who.swimming.is_some_and(|swimming| !swimming.at_surface);
        if under {
            from = [0, 1, 2].map(|axis| from[axis] + ((eye[axis] - from[axis]) >> 5));
        }
        let keeping = &mut self.keeping;
        let up_or_down = if keeping.turn { feelers::OVER } else { feelers::UNDER };
        keeping.turn = !keeping.turn;
        let lines = if keeping.met { feelers::ALL } else { feelers::SIDES | up_or_down };
        let lean = match keeping.away {
            _ if keeping.held => keeping.lean,
            Some(to) => if angle_diff(to, self.yaw) < 0 { LEAN } else { -LEAN },
            None => 0,
        };
        let moved = [0, 1, 2].map(|axis| who.feet[axis] - self.before.feet[axis]);
        let felt = feelers::feel(from, eye, lines, moved, (!under).then_some(lean), keeping.rooms, walls);
        keeping.rooms = felt.rooms;
        felt
    }

    /// Something between it and him brings the eye nearer at once, and it goes
    /// back out slowly. It slides round an edge, and with no room at all it looks
    /// for another side.
    fn keep_off(&mut self, who: Followed, speed: i32, walls: &[&CollisionMesh]) {
        if !std::mem::take(&mut self.keeping.pushes) {
            self.keeping.pushed = 0;
        }
        let felt = self.feel(who, self.yaw, walls);
        self.keeping.met = felt.worst.is_some();
        let free = self.keeping.away.is_none() && !self.keeping.held && who.swimming.is_none();
        if free && speed == 0 && felt.met > 0 && (felt.met == 4 || self.keeping.settled) && felt.room < TIGHT {
            self.keeping.squeezed = self.keeping.squeezed.wrapping_add(1);
            if self.keeping.squeezed > if who.pushing { PUSHING } else { 1 } {
                self.look_for_room(who, felt.room, walls);
            }
        } else {
            self.keeping.squeezed = 0;
        }
        self.keeping.wary = (self.keeping.wary - 1).max(0);
        let slowly = 0x40 * TIME_MULT_PER_TICK >> 12;
        if let Some(swimming) = who.swimming {
            self.keeping.room = if !self.keeping.met {
                self.reach
            } else if swimming.at_surface {
                felt.room
            } else {
                (felt.room - WATER_ROOM).max(TIGHT)
            };
            self.going = self.wanted;
        } else if self.keeping.away.is_some() {
            self.keeping.room = if self.keeping.met { felt.room } else { self.reach };
            self.going = approach(self.going, self.wanted, slowly);
        } else if self.keeping.met {
            if self.keeping.held || self.keeping.was_held {
                self.keeping.room = felt.room;
            } else if self.go_round(who, felt) {
                self.still = -HELD_PATIENCE;
            }
            (self.wanted, self.keeping.wary) = (self.going, WARY);
        } else {
            self.slide(0);
            let [now, then] = [self.going, self.wanted].map(|angle| angle_diff(self.yaw, angle));
            if speed > 0 {
                if now.abs() < 5 {
                    self.going = self.wanted;
                    if self.keeping.wary == 0 {
                        self.keeping.side = 0;
                    }
                } else if now * then > 0 && now.abs() < then.abs() {
                    self.going = self.wanted;
                }
            } else if self.keeping.wary == 0 {
                self.going = approach(self.going, self.wanted, slowly);
                self.keeping.side = 0;
            }
            self.keeping.room = self.reach;
        }
        self.keeping.room = self.keeping.room.min(self.reach);

        let left = i64::from(self.keeping.room - self.distance);
        let step = match left {
            ..0 if self.reach > self.keeping.room => limited(left >> 1, 0x200),
            ..0 => limited(left >> 2, 0x80),
            _ => limited(left >> 3, 0x40),
        };
        self.distance = if step == 0 { self.keeping.room } else { self.distance + step as i32 };
    }

    /// Come nearer, when it is not only for a moment.
    fn come_nearer(&mut self, room: i32) {
        self.keeping.pushes = true;
        self.keeping.pushed += 1;
        if self.keeping.pushed > 2 {
            self.keeping.room = room;
        }
    }

    /// How fast it slides to a side grows and ends little by little.
    fn slide(&mut self, wanted: i64) -> i64 {
        let left = angle_diff(self.keeping.veer & 0xfff, wanted & 0xfff);
        let near = left >> 2;
        let veer = if near == 0 { wanted } else { self.keeping.veer + limited(near, 0x400) };
        self.keeping.veer = if veer.abs() < 0x20 && wanted.abs() >= 0x20 { 0x20 * wanted.signum() } else { veer };
        self.keeping.veer
    }

    /// Slide round what is in the way of one side, or come nearer when it is in
    /// the way of both. Returns whether it did something about it.
    fn go_round(&mut self, who: Followed, mut felt: Felt) -> bool {
        let still = who.feet == self.before.feet && who.facing == self.before.facing;
        if let Some(worst @ 0..2) = felt.worst.filter(|_| felt.met > 1) {
            let [right, left, ..] = felt.rooms;
            if felt.lines & feelers::SIDES == feelers::SIDES && right > 120 && left > 120 && (left - right).abs() < 600 {
                self.come_nearer(felt.room);
                self.slide(0);
                if felt.across.abs() > 10 {
                    self.going = self.wanted;
                }
                return true;
            }
            let others = (0..4).filter(|line| *line != worst).map(|line| felt.rooms[line]);
            if let Some(room) = others.min().filter(|room| *room >= 800) {
                (felt.met, felt.lines) = (1, 1 << worst);
                self.come_nearer(if felt.room <= 800 { room } else { felt.room });
            } else if felt.met == 4 && self.keeping.side != 0 && felt.room < TIGHT {
                (felt.met, felt.lines) = (1, self.keeping.side);
            }
        }
        if felt.met == 4 {
            self.keeping.room = felt.room;
            self.going = self.wanted;
            self.slide(0);
            return true;
        }
        // Standing still it does not go back to the side it has come from.
        let open = |side: u8, other: u8| felt.lines & side != 0 && !(still && self.keeping.side == other);
        let side = if open(feelers::RIGHT, feelers::LEFT) {
            feelers::RIGHT
        } else if open(feelers::LEFT, feelers::RIGHT) {
            feelers::LEFT
        } else {
            let above = felt.lines & (feelers::OVER | feelers::UNDER) != 0;
            if above {
                self.come_nearer(felt.room);
            }
            self.slide(0);
            return above;
        };
        if felt.lines & feelers::SIDES == feelers::SIDES {
            self.come_nearer(felt.room);
            return true;
        }
        self.keeping.side = side;
        // To its left when something is at its right.
        let way = if side == feelers::RIGHT { -1 } else { 1 };
        if i64::from(felt.across) * way > 10 {
            self.going = self.wanted;
            self.come_nearer(felt.room);
            return true;
        }
        let moved = [0, 1, 2].map(|axis| who.feet[axis] - self.before.feet[axis]);
        let round = felt.way_round(usize::from(side == feelers::LEFT), moved);
        let veer = self.slide(round);
        if felt.across.abs() < 6 {
            if veer * way > 0x3f {
                self.going = (self.going + 0x40 * way) & 0xfff;
                return true;
            }
        } else if veer * way < 0 {
            return true;
        }
        self.going = (self.yaw + veer + 4 * way) & 0xfff;
        true
    }

    /// Try to both sides, farther and farther round, until three places on one
    /// side are free, and go to the best.
    fn look_for_room(&mut self, who: Followed, now: i32, walls: &[&CollisionMesh]) {
        let (mut best, mut to) = (now, self.yaw);
        let mut free = [0; 2];
        'tried: for step in 0..0x800 / TRY_STEP {
            for (side, turn) in [step * TRY_STEP, -step * TRY_STEP].into_iter().enumerate() {
                let yaw = (self.yaw + turn) & 0xfff;
                let felt = self.feel(who, yaw, walls);
                if felt.met == 0 || best < felt.room {
                    (best, to) = (felt.room, yaw);
                }
                if felt.met == 0 {
                    free[side] += 1;
                    if free[side] > 2 {
                        break 'tried;
                    }
                }
            }
        }
        if best == now {
            // There is none: it does not try again until something changes.
            self.keeping.squeezed = i16::MIN + 1;
        } else {
            (self.wanted, self.going, self.keeping.away) = (to, to, Some(to));
        }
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

    const START: Followed = Followed { feet: [0; 3], facing: 1024, in_the_air: false, slow: false, pushing: false, swimming: None };

    fn open() -> CollisionMesh {
        CollisionMesh::from_room_triangles(&[], &[])
    }

    #[test]
    fn it_starts_behind_him_and_a_little_above() {
        let camera = FollowCamera::behind(START, DISTANCE, TILT);
        let eye = camera.eye();
        assert_eq!(eye[0], 0);
        assert!((-1600..-1580).contains(&eye[1]), "{eye:?}");
        assert!((440..520).contains(&eye[2]), "{eye:?}");
    }

    #[test]
    fn running_across_drags_it_and_does_not_make_it_spin() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        let walls = open();
        let mut who = START;
        // The stick to the right, as the camera sees it, for a second.
        for _ in 0..60 {
            who.facing = (camera.yaw() - 1024) & 0xfff;
            let (sin, cos) = radians(who.facing).sin_cos();
            who.feet[0] += (30.0 * cos).round() as i32;
            who.feet[1] += (30.0 * sin).round() as i32;
            camera.tick(who, &[&walls]);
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
            camera.tick(turned, &[&walls]);
        }
        assert_eq!(camera.yaw(), 1024);
        for _ in 0..300 {
            camera.tick(turned, &[&walls]);
        }
        assert_eq!(camera.yaw(), 0);
        camera.turn(700, 0);
        for _ in 0..2000 {
            camera.tick(turned, &[&walls]);
        }
        assert_eq!(camera.yaw(), 700, "the player wants it there");
    }

    #[test]
    fn a_script_moves_it_at_once_or_little_by_little() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        camera.obey(CameraOrder::Distance(1300), true);
        camera.obey(CameraOrder::Tilt(5), true);
        assert_eq!((camera.distance, camera.tilt), (1300, 56), "5 degrees is what it always looks down");
        camera.obey(CameraOrder::Tilt(30), false);
        camera.obey(CameraOrder::Distance(9000), false);
        camera.tick(START, &[&open()]);
        assert!((56..100).contains(&camera.tilt) && (1300..1400).contains(&camera.distance));
        for _ in 0..300 {
            camera.tick(START, &[&open()]);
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
            camera.tick(START, &[&walls]);
        }
        assert!((-1000..-700).contains(&camera.eye()[1]), "{:?}", camera.eye());
    }

    #[test]
    fn with_no_room_behind_him_it_goes_to_another_side() {
        let wall = [[-3000, -300, -500], [3000, -300, -500], [3000, -300, 3000], [-3000, -300, 3000]];
        let walls = CollisionMesh::from_room_triangles(&wall, &[[0, 2, 1], [0, 3, 2]]);
        // The same when the wall is of the next unit.
        let nothing = open();
        let [mut own, mut beyond] = [(); 2].map(|_| FollowCamera::behind(START, DISTANCE, TILT));
        for tick in 0..240 {
            own.tick(START, &[&walls]);
            beyond.tick(START, &[&nothing, &walls]);
            assert!(tick < 30 || own.eye()[1] > -300, "{tick}: {:?}", own.eye());
        }
        assert_eq!(own, beyond);
        assert!(own.distance == DISTANCE && own.keeping.away.is_none(), "{own:?}");
        assert!(angle_diff(1024, own.yaw()).abs() > 700, "{}", own.yaw());
        // Unless the player holds it there.
        let mut held = FollowCamera::behind(START, DISTANCE, TILT);
        held.turn(1, 0);
        for _ in 0..240 {
            held.tick(START, &[&walls]);
        }
        assert_eq!(held.yaw(), 1025);
        assert!(held.distance <= 260 && held.eye()[1] > -300, "{:?}", held.eye());
    }

    #[test]
    fn it_slides_round_a_corner_that_comes_between() {
        // He runs past the end of a wall, and it is at his right.
        let wall = [[100, -900, -500], [2000, -900, -500], [2000, -900, 3000], [100, -900, 3000]];
        let walls = CollisionMesh::from_room_triangles(&wall, &[[0, 1, 2], [0, 2, 3]]);
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        for _ in 0..60 {
            camera.tick(START, &[&walls]);
        }
        assert!(angle_diff(1024, camera.yaw()) < -30, "it goes to his left: {}", camera.yaw());
        assert!(camera.eye()[0] < 0 && camera.distance > 1200, "{:?}", camera.eye());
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
            camera.tick(swimming(0x400, false), &[&walls]);
        }
        assert_eq!(camera.distance, WATER_DISTANCE);
        assert_eq!(camera.focus, [0, 0, -3000], "it looks at his pelvis");
        assert!((0x70..=0x80).contains(&camera.tilt), "{}", camera.tilt);
        // Diving, it looks down along him.
        for _ in 0..600 {
            camera.tick(swimming(0x600, false), &[&walls]);
        }
        assert!((0x270..=0x280).contains(&camera.tilt), "{}", camera.tilt);
        // Out of the water it goes back.
        for _ in 0..600 {
            camera.tick(START, &[&walls]);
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
            camera.tick(near(0x7FF), &[&walls]);
        }
        assert!(camera.eye()[2] <= -UNDER_THE_SURFACE + 1, "{:?}", camera.eye());
        for _ in 0..600 {
            camera.tick(swimming(0x400, true), &[&walls]);
        }
        assert!((SURFACE_TILT - 15..=SURFACE_TILT).contains(&camera.tilt), "at the surface it looks down: {}", camera.tilt);
    }
}
