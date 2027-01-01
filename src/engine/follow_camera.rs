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
/// The tilt of everything together stays within this.
const TILT_LIMIT: i64 = 0x300;
/// The button puts it behind him this fast, until it is this near.
const CENTRE: i64 = 0x90;
const CENTRED: i64 = 8;
/// Held for so many ticks in the air it goes round him by itself, this far a tick.
const ORBIT_WAIT: u32 = 15;
const ORBIT: i64 = 16;
/// The bit of a texture record for ground that tilts it: going up it looks up.
pub const TEXTURE_SLOPE: u16 = 0x8000;
/// Such ground counts when its normal points up by less than this of 4096, and
/// when the camera is nearer than this. In the last `SLOPE_FADE` it counts less.
pub const LEVEL_GROUND: i32 = 0xF6E;
const SLOPE_REACH: i32 = 0xB60;
const SLOPE_FADE: i32 = 0x200;
/// Gliding under where he last stood it looks this much farther down.
const GLIDE_TILT: i64 = 0x180;
/// Rising this fast in a glide he stands, as it were: in a tick.
const LIFTED: i32 = 0x47;
/// It follows him up a ledge this fast at least.
const LEDGE_PACE: i32 = 0x32;
/// Holding a block it goes to the nearest right angle, if it is farther off.
const SQUARE: i64 = 0x80;
/// Facing an enemy: `ALONE` is his own place and `SHARED` the middle between them.
/// The place that it looks at goes there and back by `SHARES` a tick, as his feet
/// are over or under these lines of the picture.
const ALONE: i32 = 0x1000;
const SHARED: i32 = 0x800;
const SHARES: i32 = 0x30;
const FEET_HIGH: f64 = 280.0;
const FEET_LOW: f64 = 320.0;
/// With less room than this it goes back to him faster.
const FOE_ROOM: i32 = 600;
const FOE_CROWDED: i32 = 0x90;
/// It goes away as far as this, and looks down by this at least.
const FOE_REACH: i32 = 3000;
const FOE_TILT: i64 = 0xAA;
/// The picture that the original measures in: its middle and its lens.
const MIDDLE: [f64; 2] = [256.0, 160.0];
const LENS: f64 = 320.0;
/// At a warp gate: higher, farther, and along the axis of the gate.
const GATE_HEIGHT: i32 = 0x100;
const GATE_REACH: i32 = 2000;
const GATE_TILT: i32 = 0x6C;
const GATE_TURN: i64 = 0x200;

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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Followed {
    pub feet: [i32; 3],
    /// His movement angle: `0` is world `+X`.
    pub facing: i64,
    /// He jumps or falls.
    pub in_the_air: bool,
    /// The height of the ground under him then, if there is any.
    pub ground: Option<i32>,
    pub gliding: bool,
    /// He hangs from an edge.
    pub hanging: bool,
    pub sneaking: bool,
    /// He holds a block.
    pub holds: bool,
    /// Where the enemy is that he faces.
    pub foe: Option<[i32; 3]>,
    /// He looks through a warp gate.
    pub gate: bool,
    /// The normal of the ground he stands on, of 4096, where the ground tilts the camera.
    pub slope: Option<[i32; 3]>,
    /// The button to look around is held, and he cannot look.
    pub looks: bool,
    /// The player turns it with a mouse.
    pub mouse: bool,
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
    /// Where that point goes to.
    target: [i32; 3],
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
    /// How far down it looks. The eye hangs by `tilt`, and this goes to where he is.
    gaze: i64,
    /// What the ground or a glide add to the tilt, now and in the end.
    sway: i64,
    swayed: i64,
    /// The button puts it there.
    centring: Option<i64>,
    /// For how many ticks the button is held, and whether it goes round him since:
    /// by itself, until the player turns it.
    waits: u32,
    orbits: Option<bool>,
    /// How much of the place it looks at is his own, of [`ALONE`]. The rest is the enemy's.
    share: i32,
    /// How far it wants to be, and how far down it looks at the least, for the enemy.
    far: i32,
    foe_tilt: i64,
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
            target: focus,
            yaw: who.facing & 0xfff,
            wanted: who.facing & 0xfff,
            going: who.facing & 0xfff,
            distance: reach,
            reach,
            tilt,
            wanted_tilt: tilt,
            leaning: 0,
            gaze: i64::from(tilt),
            sway: 0,
            swayed: 0,
            centring: None,
            waits: 0,
            orbits: None,
            share: ALONE,
            far: reach,
            foe_tilt: 0,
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

    /// The player turns it himself. Not in the water, nor while the button puts it
    /// behind him. With the button held he can only go round him in the air.
    pub fn turn(&mut self, yaw: i64, tilt: i32) {
        if self.dry.is_some() || self.centring.is_some() || self.before.gate || self.waits > 0 && self.orbits.is_none() {
            return;
        }
        let tilt = if self.waits > 0 { 0 } else { tilt };
        if yaw != 0 {
            self.orbits = self.orbits.map(|_| true);
        }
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
                    self.gaze = i64::from(self.tilt);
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
            self.target[axis] += by[axis];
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
        (self.waits, self.orbits, self.centring) = (0, None, None);
        self.gaze = i64::from(self.tilt);
    }

    /// He looks around by hand, with the eye and the point of `view`. Afterwards it
    /// goes from there to its place behind him.
    pub fn lend_to_look(&mut self, view: SceneView, who: Followed) {
        self.lend(view, who);
        let [x, y, z] = [0, 1, 2].map(|axis| view.target[axis] - view.eye[axis]);
        self.tilt = angle_diff(0, angle_of(x.hypot(y), -z)) as i32;
        self.gaze = i64::from(self.tilt);
        self.centre(who);
    }

    /// It turns behind him, or to the nearer side of him when he faces an enemy, and
    /// forgets how the player has tilted it.
    fn centre(&mut self, who: Followed) {
        let to = match who.foe {
            Some(_) => {
                let [one, other] = [who.facing + 0x400, who.facing - 0x400];
                if angle_diff(self.yaw, other).abs() < angle_diff(self.yaw, one).abs() { other } else { one }
            }
            None => who.facing,
        };
        self.centring = Some(to & 0xfff);
        self.leaning = 0;
    }

    /// What the button does that looks around, when he cannot.
    fn button(&mut self, who: Followed) {
        if who.gate {
            return;
        }
        if let Some(to) = self.centring {
            self.yaw = closer_angle(self.yaw, to, 2, CENTRE);
            self.hold();
            if angle_diff(self.yaw, to).abs() < CENTRED {
                self.centring = None;
            }
            if who.foe.is_some() {
                (self.keeping.held, self.keeping.turned) = (false, false);
            }
            return;
        }
        if !who.looks {
            if self.waits > 0 && self.orbits.is_none() && !self.keeping.turned && who.swimming.is_none() {
                self.centre(who);
            }
            (self.waits, self.orbits) = (0, None);
            return;
        }
        self.waits += 1;
        if self.waits >= ORBIT_WAIT && self.orbits.is_none() && (who.in_the_air || who.gliding) {
            self.orbits = Some(false);
        }
        if let Some(turned) = self.orbits {
            if !turned {
                self.yaw = (self.yaw + ORBIT) & 0xfff;
            }
            self.hold();
        }
    }

    /// It stays as it is turned.
    fn hold(&mut self) {
        (self.wanted, self.going, self.keeping.away) = (self.yaw, self.yaw, None);
        (self.keeping.held, self.keeping.turned) = (true, true);
    }

    /// `walls` are those of his unit and then those of the next ones.
    pub fn tick(&mut self, who: Followed, walls: &[&CollisionMesh]) {
        self.water(who.swimming);
        self.button(who);
        if who.foe.is_none() {
            self.share = ALONE;
        }
        let target = self.place(who);
        self.target = target;
        let was = self.before;
        let speed = flat_length([who.feet[0] - was.feet[0], who.feet[1] - was.feet[1]]);
        let rise = who.feet[2] - was.feet[2];
        if !who.in_the_air && (!who.gliding || rise >= LIFTED) {
            self.stood = target[2];
        }

        let gap: [i32; 3] = [0, 1, 2].map(|axis| target[axis] - self.focus[axis]);
        let slack = (self.distance / 100).max(20) * if self.keeping.held { 5 } else { 1 };
        self.pace = (self.pace + ((length(gap) - self.pace + slack) >> 2)).max(1);

        // He drags it along: it turns to where he is seen from the eye.
        let drags = who.foe.is_none() && !who.holds && !who.gliding && !who.gate;
        if speed > 0 && self.keeping.away.is_none() && drags {
            let eye = self.eye();
            let seen = angle_of((target[0] - eye[0]) as f32, (target[1] - eye[1]) as f32);
            let part = if who.sneaking { 0x800 } else { 0xc00 };
            self.wanted = (self.yaw + angle_diff(self.yaw, seen) * part / 0x1000) & 0xfff;
        }
        if who.holds && !was.holds {
            let shown = (self.yaw + self.ahead) & 0xfff;
            let over = shown & 0x3ff;
            let turn = if over > 0x200 { 0x400 - over } else { -over };
            if turn.abs() > SQUARE {
                self.wanted = (shown + turn) & 0xfff;
            }
        }
        if who.feet != was.feet || who.facing != was.facing {
            self.still = -PATIENCE;
        } else {
            self.still += TIME_MULT_PER_TICK;
        }
        if speed > 0 && !self.keeping.turned {
            self.keeping.held = false;
        }
        if self.still > 0 && who.swimming.is_none() && !who.gate {
            [self.wanted, self.going] = [self.wanted, self.going].map(|angle| approach(angle, who.facing, 0x20 * TIME_MULT_PER_TICK >> 12));
            self.keeping.held = true;
        }
        if let Some(swimming) = who.swimming {
            // It turns behind him, and tilts with him (`CAMERA_FollowPlayerTilt`).
            self.wanted = approach(self.wanted, who.facing, WATER_TURN * TIME_MULT_PER_TICK >> 12);
            self.wanted_tilt = self.water_tilt(swimming);
        }

        let tilted = self.tilt;
        let whole = self.whole_tilt(who);
        self.far = self.reach;
        if who.foe.is_some() {
            self.measure(who);
        }
        self.keep_off(who, speed, walls);
        if who.gate {
            self.wanted = if angle_diff(0xc00, who.facing).abs() < 0x400 { 0xc00 } else { 0x400 };
            (self.going, self.keeping.away, self.keeping.held) = (self.wanted, None, false);
        }
        let left = i64::from(self.wanted_tilt - self.tilt);
        self.tilt = match who.swimming {
            // A sixteenth a frame, at most 0x20, split over its two ticks.
            // Like the original it stops short when less than 16 is left.
            Some(_) => {
                let frame = (left / 16).clamp(-0x20, 0x20);
                self.tilt + if frame.abs() == 1 { frame } else { frame / 2 } as i32
            }
            None => closer(i64::from(self.tilt), whole, 2, if who.mouse { 0x80 } else { 0x20 }) as i32,
        };
        let left = angle_diff(self.yaw, self.going);
        let (near, most) = match self.keeping.away {
            _ if who.gate => (left >> 2, GATE_TURN),
            _ if who.swimming.is_some() => (left >> 2, 0x80),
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
            self.gaze = i64::from(self.tilt);
            self.look_ahead(who, speed);
            self.settle(who);
            return;
        }
        let high = gap[2].abs();
        let most = match gap[2] {
            ..0 if !who.in_the_air || target[2] < self.stood => high * 2,
            1.. if who.hanging => (high / 6).max(LEDGE_PACE).min(high),
            _ => high / 6,
        };
        let step = limited(i64::from(gap[2] >> 2), i64::from(most)) as i32;
        self.focus[2] = if step == 0 { target[2] } else { self.focus[2] + step };

        self.look_at_him(who, rise, i64::from(self.tilt - tilted));
        self.look_ahead(who, speed);
        self.settle(who);
    }

    /// The place it looks at: his own, or one between him and the enemy he faces.
    fn place(&self, who: Followed) -> [i32; 3] {
        let mut place = focus_of(who);
        if let Some(foe) = who.foe {
            for axis in 0..3 {
                let way = foe[axis] - who.feet[axis];
                place[axis] += (i64::from(way) * i64::from(ALONE - self.share) >> 12) as i32;
            }
        }
        if who.gate {
            place[2] += GATE_HEIGHT;
        }
        place
    }

    /// The tilt it goes to out of the water: the one a script gave it, what the
    /// player adds, and what the ground or a glide add.
    fn whole_tilt(&mut self, who: Followed) -> i64 {
        let fast = match who.slope.filter(|normal| normal[2] < LEVEL_GROUND && self.reach < SLOPE_REACH) {
            Some(normal) => {
                // Uphill the ground leans toward the camera.
                let [x, y] = self.along();
                let ahead = f64::from(normal[0]) * x + f64::from(normal[1]) * y;
                let down = (angle_diff(0, angle_of(normal[2] as f32, ahead as f32)) * 10 / 16).clamp(-0x100, 0x100);
                self.swayed = down * i64::from((SLOPE_REACH - self.reach).min(SLOPE_FADE)) / i64::from(SLOPE_FADE);
                8
            }
            None if who.gliding && self.target[2] < self.stood => {
                self.swayed = GLIDE_TILT;
                0xC
            }
            None => {
                if !who.in_the_air {
                    self.swayed = 0;
                }
                0x18
            }
        };
        self.sway = closer(self.sway, self.swayed, 2, fast);
        let whole = (i64::from(self.wanted_tilt + self.leaning) + self.sway).clamp(-TILT_LIMIT, TILT_LIMIT);
        match who.foe {
            _ if who.gate => i64::from(GATE_TILT),
            Some(_) => whole.max(self.foe_tilt),
            None => whole,
        }
    }

    /// Where a point is in the picture, and how far from the eye.
    fn in_the_picture(&self, point: [i32; 3]) -> ([f64; 2], f64) {
        let eye = self.eye();
        let [x, y, z] = [0, 1, 2].map(|axis| f64::from(point[axis] - eye[axis]));
        let ((sin, cos), (down, level)) = (radians(self.yaw + self.ahead).sin_cos(), radians(self.gaze).sin_cos());
        let (right, ahead) = (x * sin - y * cos, x * cos + y * sin);
        let (under, away) = (-ahead * down - z * level, (ahead * level - z * down).max(0.0));
        let scale = if away > 0.0 { (LENS / away).min(2.0) } else { 2.0 };
        ([MIDDLE[0] + right * scale, MIDDLE[1] + under * scale], away)
    }

    /// Facing an enemy it goes as far away as it takes to see him, and the place it
    /// looks at goes between them as long as his feet are well in the picture.
    fn measure(&mut self, who: Followed) {
        let Some(foe) = who.foe else { return };
        let ([x, y], away) = self.in_the_picture(who.feet);
        self.far = (((x - MIDDLE[0]).abs() * away / 128.0) as i32).min(FOE_REACH).max(self.reach);
        if y > FEET_LOW {
            self.share = (self.share + SHARES).min(ALONE);
        } else if y < FEET_HIGH {
            self.share = (self.share - SHARES).max(SHARED);
        }
        // The more one of them is over the other in the picture, the farther down.
        let ([foe_x, foe_y], _) = self.in_the_picture(foe);
        let steep = angle_diff(0, angle_of((foe_x - x) as f32, (foe_y - y) as f32)).abs();
        self.foe_tilt = FOE_TILT + steep.min(0x800 - steep) / 8;
    }

    /// The eye hangs from the smoothed place, but it looks at his real height. In a
    /// jump it does not look up after him, and in a fall it looks ahead of him, to the
    /// ground at the farthest.
    fn look_at_him(&mut self, who: Followed, rise: i32, tilted: i64) {
        let eye = self.eye();
        self.gaze += tilted;
        let flat = ((self.target[0] - eye[0]) as f32).hypot((self.target[1] - eye[1]) as f32);
        let down_to = |height: i32| angle_diff(0, angle_of(flat, (eye[2] - height) as f32));
        let wanted = if !who.in_the_air || who.ground == Some(who.feet[2]) {
            down_to(self.target[2])
        } else if rise < 0 {
            let fall = if rise < -0x104 { (-0x208 - rise).min(0) } else { rise };
            let ahead = self.target[2] + fall * 2;
            down_to(who.ground.map_or(ahead, |ground| ahead.max(ground + FOCUS_HEIGHT))).max(self.gaze)
        } else {
            i64::from(self.tilt)
        };
        let up = self.gaze - wanted;
        let most = if who.gliding && up > 0 { ((up - 0x50) / 3).clamp(4, 0x18) } else { 0x18 };
        self.gaze = closer(self.gaze, wanted, 2, most);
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
        let eye = Self { yaw, ..self.clone() }.eye_at(self.far);
        let mut from = self.target;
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
        if who.foe.is_some() && felt.met > 0 && felt.room < FOE_ROOM {
            self.centring = None;
            if (felt.met > 1 || felt.lines & feelers::SIDES == 0) && self.share < ALONE {
                self.share = (self.share + FOE_CROWDED).min(ALONE);
            }
        }
        let free = self.keeping.away.is_none() && !self.keeping.held && who.swimming.is_none() && !who.gate;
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
        if who.swimming.is_some() {
            // Only what is beside it turns it, the rest brings it nearer.
            let beside = self.keeping.met && felt.lines & (feelers::OVER | feelers::UNDER) == 0;
            if !self.keeping.met {
                self.keeping.room = self.reach;
            } else if beside {
                self.go_round(who, felt);
            } else {
                self.keeping.room = (felt.room - WATER_ROOM).max(TIGHT);
            }
            if !beside {
                self.slide(0);
            }
            let left = angle_diff(self.going, self.wanted).abs();
            let most = if left < 0x400 || beside { (left / 16).clamp(8, 0x20) } else { 0x40 };
            self.going = approach(self.going, self.wanted, most * TIME_MULT_PER_TICK >> 12);
        } else if who.gate {
            self.keeping.room = GATE_REACH;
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
            self.keeping.room = self.far;
            if who.foe.is_some() {
                self.keeping.wary = 0;
            }
        }
        if who.foe.is_none() && !who.gate {
            self.keeping.room = self.keeping.room.min(self.reach);
        }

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
        // For an enemy it has given way in another way.
        if self.before.foe.is_some() && room < FOE_ROOM && self.share < ALONE - 0x38 {
            return;
        }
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
        let (sin, cos) = radians(i64::from(self.tilt)).sin_cos();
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
        let ((sin, cos), (down, level)) = (radians(self.yaw + self.ahead).sin_cos(), radians(self.gaze).sin_cos());
        let way = [cos * level, sin * level, -down];
        let target = [0, 1, 2].map(|axis| (f64::from(eye[axis]) + way[axis] * f64::from(self.distance)) as f32);
        SceneView { eye: eye.map(|axis| axis as f32), target, roll: 0.0 }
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

/// From `now` to `to`: a part of what is left, and at most `most` a frame.
fn closer(now: i64, to: i64, shift: u32, most: i64) -> i64 {
    let part = (to - now) >> shift;
    if part == 0 { to } else { now + limited(part, most) }
}

fn closer_angle(now: i64, to: i64, shift: u32, most: i64) -> i64 {
    closer(now, now + angle_diff(now, to), shift, most) & 0xfff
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

    const START: Followed = Followed {
        feet: [0; 3],
        facing: 1024,
        in_the_air: false,
        ground: None,
        gliding: false,
        hanging: false,
        sneaking: false,
        holds: false,
        foe: None,
        gate: false,
        slope: None,
        looks: false,
        mouse: false,
        slow: false,
        pushing: false,
        swimming: None,
    };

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

    fn ticked(camera: &mut FollowCamera, who: Followed, ticks: usize) {
        let walls = open();
        (0..ticks).for_each(|_| camera.tick(who, &[&walls]));
    }

    #[test]
    fn the_button_puts_it_behind_him() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        camera.turn(1500, 200);
        ticked(&mut camera, START, 60);
        assert_eq!((camera.yaw(), camera.tilt), (2524, TILT + 200), "it stays where the player puts it");
        let pressed = Followed { looks: true, ..START };
        ticked(&mut camera, pressed, 3);
        camera.turn(300, 0);
        assert_eq!(camera.yaw(), 2524, "with the button held he does not turn it");
        ticked(&mut camera, START, 2);
        camera.turn(300, 0);
        assert!((2380..2524).contains(&camera.yaw()), "it is on its way: {}", camera.yaw());
        ticked(&mut camera, START, 120);
        assert!(angle_diff(camera.yaw(), 1024).abs() < 8, "{}", camera.yaw());
        assert_eq!((camera.tilt, camera.centring), (TILT, None));
        // Before an enemy it goes to his nearer side.
        camera.turn(300, 0);
        let fights = Followed { foe: Some([0, 1000, 0]), ..START };
        ticked(&mut camera, Followed { looks: true, ..fights }, 3);
        ticked(&mut camera, fights, 120);
        assert!(angle_diff(camera.yaw(), 2048).abs() < 8, "{}", camera.yaw());
    }

    #[test]
    fn in_the_air_the_button_takes_it_round_him() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        let flies = Followed { in_the_air: true, looks: true, ..START };
        ticked(&mut camera, flies, 14);
        assert_eq!(camera.yaw(), 1024);
        ticked(&mut camera, flies, 10);
        assert_eq!(camera.yaw(), 1024 + 160);
        camera.turn(-100, 50);
        ticked(&mut camera, flies, 10);
        assert_eq!((camera.yaw(), camera.leaning), (1084, 0), "now the player turns it, and not down");
        ticked(&mut camera, Followed { looks: false, ..flies }, 30);
        assert_eq!(camera.yaw(), 1084, "it stays there");
    }

    #[test]
    fn what_he_does_says_how_he_drags_it() {
        let turned = |does: Followed| {
            let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
            let walls = open();
            let mut who = does;
            for _ in 0..30 {
                who.feet[0] += 25;
                camera.tick(who, &[&walls]);
            }
            angle_diff(1024, camera.yaw()).abs()
        };
        let [runs, sneaks] = [turned(START), turned(Followed { sneaking: true, ..START })];
        assert!(runs > sneaks && sneaks > 40, "{runs} {sneaks}");
        assert_eq!(turned(Followed { gliding: true, ..START }), 0);
        assert_eq!(turned(Followed { holds: true, ..START }), 0);
    }

    #[test]
    fn with_a_block_in_his_hands_it_goes_to_a_right_angle() {
        for (from, to) in [(1000, 1024), (700, 1024), (400, 0), (1124, 1124)] {
            let mut camera = FollowCamera::behind(Followed { facing: from, ..START }, DISTANCE, TILT);
            ticked(&mut camera, Followed { holds: true, facing: from, ..START }, 90);
            let to = if from == 1000 { 1000 } else { to };
            assert_eq!(camera.yaw(), to, "from {from}");
        }
    }

    #[test]
    fn it_looks_between_him_and_the_enemy_he_faces() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        let fights = Followed { foe: Some([800, 0, 0]), ..START };
        ticked(&mut camera, fights, 240);
        assert_eq!((camera.share, camera.target), (SHARED, [400, 0, FOCUS_HEIGHT]));
        // He is 400 to the left of the middle.
        assert!((990..=1000).contains(&camera.far) || camera.far == DISTANCE, "{}", camera.far);
        assert!(i64::from(camera.tilt) >= FOE_TILT, "{}", camera.tilt);
        ticked(&mut camera, Followed { foe: Some([2400, 0, 0]), ..START }, 240);
        assert!((2800..=3000).contains(&camera.far) && camera.distance == camera.far, "{}", camera.far);
        ticked(&mut camera, START, 400);
        assert_eq!((camera.distance, camera.tilt, camera.target), (DISTANCE, TILT, [0, 0, FOCUS_HEIGHT]));
    }

    #[test]
    fn up_a_slope_it_looks_up() {
        // The ground rises to the way that he faces, by 30 degrees.
        let tilt = |ahead: i32| {
            let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
            ticked(&mut camera, Followed { slope: Some([0, ahead, 3547]), ..START }, 240);
            camera.tilt - TILT
        };
        assert!((-214..=-210).contains(&tilt(-2048)), "{}", tilt(-2048));
        assert!((210..=214).contains(&tilt(2048)), "{}", tilt(2048));
    }

    #[test]
    fn gliding_down_it_looks_farther_down() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        let walls = open();
        let mut who = Followed { gliding: true, ..START };
        for _ in 0..240 {
            who.feet[2] -= 10;
            camera.tick(who, &[&walls]);
        }
        assert_eq!(i64::from(camera.tilt), i64::from(TILT) + GLIDE_TILT);
        assert!(camera.focus[2] < who.feet[2] + FOCUS_HEIGHT + 100, "it goes down with him");
        ticked(&mut camera, Followed { gliding: false, ..who }, 120);
        assert_eq!(camera.tilt, TILT);
    }

    #[test]
    fn in_a_jump_it_looks_down_at_him_and_not_up() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        let walls = open();
        let mut who = Followed { in_the_air: true, ground: Some(0), ..START };
        for _ in 0..20 {
            who.feet[2] += 30;
            camera.tick(who, &[&walls]);
        }
        assert_eq!(camera.gaze, i64::from(TILT), "it does not look up after him");
        // Off an edge: it looks to where he falls.
        who.ground = Some(-3000);
        for _ in 0..30 {
            who.feet[2] -= 60;
            camera.tick(who, &[&walls]);
        }
        let falling = camera.gaze;
        assert!(falling > i64::from(TILT) + 100, "{falling}");
        ticked(&mut camera, Followed { in_the_air: false, ground: None, ..who }, 240);
        assert!((camera.gaze - i64::from(TILT)).abs() < 3, "{}", camera.gaze);
    }

    #[test]
    fn at_a_warp_gate_it_stands_right_before_it() {
        let mut camera = FollowCamera::behind(START, DISTANCE, TILT);
        ticked(&mut camera, Followed { gate: true, facing: 800, ..START }, 240);
        assert_eq!((camera.yaw(), camera.distance, camera.tilt), (0x400, GATE_REACH, GATE_TILT));
        assert_eq!(camera.focus, [0, 0, FOCUS_HEIGHT + GATE_HEIGHT]);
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
