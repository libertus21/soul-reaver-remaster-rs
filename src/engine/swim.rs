//! Raziel swimming (`docs/notes/swimming.md`).
//!
//! With the swim ability, in material, deep water does not drive him out.
//! He sinks while the water damps his fall, floats, and kicks his way
//! along his body under water. Near the surface he treads water and swims
//! along it, and where the floor comes near the surface he stands up.
//!
//! Positions here are his bone 1 (the pelvis), in 1/4096 units, because
//! the original measures the water against that bone.

use crate::engine::collision::CollisionMesh;
use crate::engine::monster_fight::Play;
use crate::monster_moves::MonsterClip;
use crate::engine::climb;
use crate::player_moves::{Gait, SwimTuning, Swims};

/// Bone 1 deeper than this under the water: he swims (or drowns).
pub const SWIM_DEPTH: i32 = 256;
/// The floor less than this under the water: he can stand.
pub const WADE_DEPTH: i32 = 416;
/// Bone 1 less than this under the water: he is at the surface.
pub const TREAD_DEPTH: i32 = 112;
/// At the surface the tread holds bone 1 this far under the water.
pub const SURFACE_DEPTH: i32 = 96;
/// The height of the water in a unit that has none.
pub const NO_WATER: i32 = -0x7FFF;
/// His tilt as he reaches the surface (`ExtraRot.x`).
const SURFACE_TILT: i64 = 128;
/// A 60 Hz tick is half a 1/30 s frame.
const T: i64 = 0x800;
const MAX_SPEED: i64 = 256;
/// The stick turns him 32 and tilts him 48 per 1/30 s frame.
const TURN: i64 = 32;
const TILT: i64 = 48;
const MAX_TILT: i64 = 0x800;
/// Aiming, straight down or up.
const MOST_AIMED: i64 = 0x400;
/// The kick's alarm: 1500 clip time units, after its 5 blend frames.
const KICK_ALARM_TICKS: u64 = (500 + 1500) / 50;
/// The dart's alarm: 300 clip time units, after its 3 blend frames.
const DART_ALARM_TICKS: u64 = (300 + 300) / 50;
/// The dive sinks him 16 a 1/30 s frame, and from clip time 200 to 1200
/// (its event bits 0 and 1) tilts him `0x30` a frame; after 1200 only
/// with forward held.
const DIVE_SINK: i64 = 16;
const DIVE_TILT: i64 = 0x30;
const DIVE_TILT_FROM: i64 = 200;
const DIVE_TILT_UNTIL: i64 = 1200;
/// The surface kick's push: clip 66's event bit 1, from time 500 to 600.
const SURF_PUSH: std::ops::Range<i64> = 500..600;
/// From this depth on the water rocks him no more than here.
const DEEPEST: i64 = 0xC00;
/// A coil or a dart waits for its clip's second frame.
const SECOND_FRAME: i64 = 200;
/// The leap out of the water from a dart: forward 21, up 195.
pub const LEAP: [i64; 2] = [21, 195];
/// The spheres of his body: how far along it from bone 1, and how wide.
const BODY: [i64; 2] = [3, 90];
const WIDTH: i32 = 108;
/// How often the walls around him are asked in a tick.
const PASSES: usize = 4;

/// Where he is in the water.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The water damps the fall that brought him in.
    Sink,
    Under,
    Surface,
    /// Diving from the surface (clip 64).
    Dive,
    /// Coiled under water, and darting out of it.
    Coil,
}

/// The swim clip playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stroke {
    Float,
    FloatAfterKick,
    Kick,
    Stroke,
    Tread,
    SurfKick,
    SurfStroke,
    Dive,
    Coil,
    Dart,
}

impl Stroke {
    pub fn gait(self, swims: &Swims) -> &Gait {
        match self {
            Self::Float => &swims.float,
            Self::FloatAfterKick => &swims.float_after_kick,
            Self::Kick => &swims.kick,
            Self::Stroke => &swims.stroke,
            Self::Tread => &swims.tread,
            Self::SurfKick => &swims.surf_kick,
            Self::SurfStroke => &swims.surf_stroke,
            Self::Dive => &swims.dive,
            Self::Coil => &swims.coil,
            Self::Dart => &swims.dart,
        }
    }
}

/// One tick of the player's buttons.
#[derive(Debug, Clone, Copy, Default)]
pub struct Buttons {
    /// The move keys, `[right, forward]`.
    pub stick: [i32; 2],
    pub jump_pressed: bool,
    pub jump_held: bool,
    pub crouch_pressed: bool,
    pub crouch_held: bool,
    pub sneak_pressed: bool,
    pub sneak_held: bool,
}

/// The pace of his clips when nothing slows them.
const FULL: i64 = 0x1000;

/// The bubbles that some of his bones leave in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Breath {
    pub bones: &'static [usize],
    /// Pairs of bubbles of each bone.
    pub pairs: u8,
    /// They rise by themselves; otherwise they go with the bone.
    pub rise: bool,
}

/// His forearms and his shins.
const LIMBS: [usize; 4] = [0x20, 0x2A, 8, 0xC];
const SHINS: [usize; 2] = [8, 0xC];

impl Breath {
    /// His feet go under the surface as he falls.
    pub const FEET_IN: Self = Self { bones: &[9, 0xD], pairs: 4, rise: true };
    /// He begins to swim.
    pub const PLUNGE: Self = Self { bones: &[9, 0xD, 0x1F, 0x29], pairs: 1, rise: true };
}

/// He leaves bubbles as he sinks faster than this, per 1/30 s frame.
const SINKS_FAST: i32 = 0x60;
/// He does for this many ticks as he coils.
const COIL_BREATH: u64 = 10;
/// When the clips have him leave bubbles, by their events: the kick (twice as
/// many from the second time), the surface kick, the dive and the dart.
const KICK_BREATH: [i64; 3] = [300, 1100, 3000];
const SURF_BREATH: std::ops::Range<i64> = 100..800;
const DIVE_BREATH: std::ops::Range<i64> = 1200..2400;
const DART_BREATH: std::ops::Range<i64> = 100..1300;

/// What the water does with him this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Out {
    Swims,
    /// He came out of the water rising (the fall state, with this upward
    /// speed).
    Falls(i64),
    /// The floor is near the surface: he stands up.
    Stands,
    /// A dart took him out of the water: he leaps ([`LEAP`]).
    Leaps,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Swim {
    pub phase: Phase,
    /// Bone 1, in 1/4096 units.
    pub pelvis: [i64; 3],
    /// His tilt: `0` upright, `0x400` level, `0x800` head down.
    pub pitch: i64,
    /// The same before he aimed something.
    was_tilted: i64,
    pub facing: i64,
    /// His speed along his body (1/4096 units per 1/30 s frame), its
    /// acceleration (units per frame) and the speed it stops at (units).
    speed: i64,
    accel: i64,
    target: i64,
    /// While sinking: the fall's velocity (forward along `facing`, up; in
    /// 1/4096) and the damping.
    sink: [i64; 2],
    sink_accel: [i64; 2],
    pub stroke: Stroke,
    pub play: Play,
    plays: u64,
    /// Time since the clip started, in 1/4096 ticks of the full pace.
    gone: u64,
    /// How fast his clips and he go: slower with the sneak button, of 4096.
    pace: i64,
    /// A kick asked for while kicking, or held at a dive's end.
    queued: bool,
    /// A coil asked for before the clip's second frame.
    coil_asked: bool,
    /// Where in its circle the rocking of the water is, in half steps of a
    /// binary angle.
    rocks: i64,
}

/// `instance->Accl = damp(Vel, damping)` (`SetDampingPhysics`).
fn damp(velocity: i64, damping: i64) -> i64 {
    let mut temp = velocity * damping;
    if temp < 0 {
        temp += 0xFFF;
    }
    match -(temp >> 12) {
        // A fall of half a frame is slower than any there, and would never end.
        0 => -velocity.signum(),
        accel => accel,
    }
}

/// One `PhysicsMove` step of a velocity (kept in 1/4096 so the half
/// frames add up), then `PHYSICS_StopIfCloseToTarget`. Returns the travel
/// in 1/4096 units.
fn integrate(speed: &mut i64, accel: &mut i64, target: i64) -> i64 {
    let gained = *accel * T;
    let travel = *speed * T / 4096 + gained * T / 8192;
    *speed = (*speed + gained).clamp(-MAX_SPEED << 12, MAX_SPEED << 12);
    if (*accel < 0 && *speed <= target << 12) || (*accel > 0 && *speed >= target << 12) {
        *accel = 0;
        *speed = target << 12;
    }
    travel
}

/// A forward travel along `facing`, in the world, both in 1/4096 units.
fn ahead(facing: i64, travel: i64) -> [i64; 2] {
    let (sin, cos) = sin_cos(facing + 0x400);
    // His forward is his model's `-y`.
    [travel * sin / 4096, -travel * cos / 4096]
}

/// `rsin`/`rcos` of a binary angle, in 1/4096.
fn sin_cos(angle: i64) -> (i64, i64) {
    let radians = angle as f64 / 4096.0 * std::f64::consts::TAU;
    ((radians.sin() * 4096.0).round() as i64, (radians.cos() * 4096.0).round() as i64)
}

impl Swim {
    /// He goes under with the fall's velocity: forward `speed` along
    /// `facing` and `rise` up (units per 1/30 s frame).
    pub fn sink(swims: &Swims, pelvis: [i32; 3], facing: i64, speed: i64, rise: i64) -> Self {
        let damping = swims.tuning.fall_damping;
        let mut swim = Self {
            phase: Phase::Sink,
            pelvis: pelvis.map(|part| i64::from(part) << 12),
            pitch: 0,
            was_tilted: 0,
            facing,
            speed: 0,
            accel: 0,
            target: 0,
            sink: [speed << 12, rise << 12],
            sink_accel: [damp(speed, damping), damp(rise, damping)],
            stroke: Stroke::Float,
            play: Play::new(0, &swims.float.motion, true, 0),
            plays: 0,
            gone: 0,
            pace: FULL,
            queued: false,
            coil_asked: false,
            rocks: 0,
        };
        swim.switch(swims, Stroke::Float);
        swim
    }

    /// His speed along his body, in units per 1/30 s frame.
    #[cfg(test)]
    pub fn speed(&self) -> i64 {
        self.speed >> 12
    }

    pub fn pelvis(&self) -> [i32; 3] {
        self.pelvis.map(|part| (part >> 12) as i32)
    }

    /// He goes into a unit that lies `shift` away.
    pub fn travels(&mut self, shift: [i32; 3]) {
        self.pelvis = std::array::from_fn(|axis| self.pelvis[axis] + (i64::from(shift[axis]) << 12));
    }

    /// His root, for a body tilted about bone 1 `pelvis` high.
    pub fn root(&self, pelvis: i32) -> [i32; 3] {
        let (sin, cos) = sin_cos(self.pitch);
        let local = [0, (i64::from(pelvis) * sin >> 12) as i32, -(i64::from(pelvis) * cos >> 12) as i32];
        climb::point(self.pelvis(), self.facing, local)
    }

    /// The bubbles he leaves now, when he went up by `rise` in the last frame.
    pub fn breath(&self, rise: i32) -> Option<Breath> {
        let time = self.play.time();
        let leaves = |bones, pairs, rise| Some(Breath { bones, pairs, rise });
        match self.phase {
            Phase::Sink | Phase::Under if rise < -SINKS_FAST => leaves(&LIMBS, 3, true),
            Phase::Under if self.stroke == Stroke::Kick && (KICK_BREATH[0]..KICK_BREATH[2]).contains(&time) => {
                leaves(&SHINS, 1 + u8::from(time >= KICK_BREATH[1]), false)
            }
            Phase::Surface if self.stroke == Stroke::SurfKick && SURF_BREATH.contains(&time) => leaves(&LIMBS, 1, false),
            Phase::Dive if DIVE_BREATH.contains(&time) => leaves(&LIMBS, 1, false),
            Phase::Coil if self.stroke == Stroke::Dart && DART_BREATH.contains(&time) => leaves(&LIMBS, 6, true),
            Phase::Coil if self.stroke == Stroke::Coil && self.gone < COIL_BREATH << 12 => leaves(&LIMBS, 3, true),
            _ => None,
        }
    }

    fn switch(&mut self, swims: &Swims, stroke: Stroke) {
        self.plays += 1;
        self.stroke = stroke;
        self.gone = 0;
        let gait = stroke.gait(swims);
        self.play = Play::new(gait.clips[0], &gait.motion, gait.looping, self.plays);
    }

    /// `razSetSwimVelocity`.
    fn set_velocity(&mut self, target: i64, accel: i64) {
        self.target = target * self.pace >> 12;
        self.accel = if target << 12 < self.speed { -accel } else { accel };
    }

    /// He aims something, lying as his camera looks: `down` from level. He hangs where he is.
    pub fn aims(&mut self, swims: &Swims, down: i64) {
        self.start_under(swims);
        self.was_tilted = std::mem::replace(&mut self.pitch, down.clamp(-MOST_AIMED, MOST_AIMED));
    }

    /// He has thrown it, or not.
    pub fn aimed(&mut self, swims: &Swims) {
        self.pitch = self.was_tilted;
        self.start_under(swims);
    }

    /// He is free in the water: neither diving nor coiled.
    pub fn is_free(&self) -> bool {
        self.floats() || self.phase == Phase::Surface
    }

    /// He is under it, and can use his hands.
    pub fn floats(&self) -> bool {
        matches!(self.phase, Phase::Sink | Phase::Under)
    }

    pub fn start_under(&mut self, swims: &Swims) {
        self.phase = Phase::Under;
        self.rocks = 0;
        self.pace = FULL;
        self.set_velocity(0, swims.tuning.under_deceleration);
        self.switch(swims, Stroke::Float);
    }

    fn start_surface(&mut self, swims: &Swims) {
        self.phase = Phase::Surface;
        self.pitch = SURFACE_TILT;
        self.set_velocity(0, swims.tuning.surf_acceleration_out);
        self.switch(swims, Stroke::Tread);
    }

    /// `SteerSwim`: the stick's direction turns and tilts him.
    fn steer(&mut self, stick: [i32; 2]) {
        let Some(angle) = crate::engine::player_physics::direction_angle(stick) else { return };
        // The original's stick angle is ours plus a quarter turn.
        let (sin, cos) = sin_cos(angle);
        self.facing = (self.facing - (TURN * T / 4096) * cos / 4096) & 0xFFF;
        self.pitch = (self.pitch + (TILT * T / 4096) * sin / 4096).clamp(0, MAX_TILT);
    }

    /// The two spheres of his body, along it from bone 1 (`docs/notes/player-physics.md` §7).
    fn body(&self) -> [([i32; 3], i32); 2] {
        let (sin, cos) = sin_cos(self.pitch);
        BODY.map(|up| {
            let local = [0, -(up * sin >> 12) as i32, (up * cos >> 12) as i32];
            (climb::point(self.pelvis(), self.facing, local), WIDTH)
        })
    }

    /// What his body ran into since it was at `was` pushes him back.
    fn pushed(&mut self, was: [([i32; 3], i32); 2], from: [i64; 3], walls: &[&CollisionMesh]) {
        for _ in 0..PASSES {
            let mut stopped = false;
            for wall in walls {
                if let Some(bump) = wall.bumped_player(&was, &self.body(), true).filter(|bump| bump.by != [0; 3]) {
                    (0..3).for_each(|axis| self.pelvis[axis] += i64::from(bump.by[axis]) << 12);
                    stopped = true;
                }
            }
            if !stopped {
                return;
            }
        }
        // They do not agree, in a corner narrower than he is.
        self.pelvis = from;
    }

    /// One tick in `water` (its level). The first of `walls` is the level itself.
    pub fn tick(&mut self, swims: &Swims, buttons: Buttons, water: i32, walls: &[&CollisionMesh]) -> Out {
        let tuning = &swims.tuning;
        let (was, from) = (self.body(), self.pelvis);
        match self.phase {
            Phase::Sink => {
                let mut travel = [0; 2];
                for axis in 0..2 {
                    travel[axis] = integrate(&mut self.sink[axis], &mut self.sink_accel[axis], 0);
                }
                let step = ahead(self.facing, travel[0]);
                self.pelvis[0] += step[0];
                self.pelvis[1] += step[1];
                self.pelvis[2] += travel[1];
                if self.sink[1] == 0 {
                    self.start_under(swims);
                }
            }
            _ => {
                if buttons.stick != [0; 2] {
                    self.steer(buttons.stick);
                }
                if self.phase == Phase::Surface {
                    self.pitch = self.pitch.clamp(tuning.surf_min_rotation, tuning.surf_max_rotation);
                }
                self.press(tuning, swims, buttons);
                let moving = self.accel != 0;
                let travel = integrate(&mut self.speed, &mut self.accel, self.target);
                if moving && self.accel == 0 {
                    self.reached(tuning);
                }
                let (sin, cos) = sin_cos(self.pitch);
                let step = ahead(self.facing, travel * sin / 4096);
                self.pelvis[0] += step[0];
                self.pelvis[1] += step[1];
                // At the surface, and diving until he is past level, his
                // speed does not move him up or down (physics mode 6).
                let level = self.phase == Phase::Surface || (self.phase == Phase::Dive && self.pitch <= 0x400);
                if !level {
                    self.pelvis[2] += travel * cos / 4096;
                }
                if self.phase == Phase::Dive {
                    self.pelvis[2] -= DIVE_SINK * T;
                }
                let depth = self.pelvis()[2] - water;
                if self.phase == Phase::Under && depth < 0 {
                    self.rock(tuning, depth);
                }
                self.play_on(tuning, swims, buttons, -TREAD_DEPTH < depth && depth < 0);
            }
        }
        self.pushed(was, from, walls);
        walls.first().map_or(Out::Swims, |world| self.water(swims, water, world))
    }

    /// Under water it rocks him up and down, more the deeper he is. Both parts
    /// are whole units, as in the original: near the surface nothing is left.
    fn rock(&mut self, tuning: &SwimTuning, depth: i32) {
        self.rocks = (self.rocks + tuning.water_frequency) % (2 * 0x1000);
        let far = i64::from(-depth).min(DEEPEST) * tuning.water_amplitude / DEEPEST;
        self.pelvis[2] += sin_cos(self.rocks / 2).1 * far / 0x1000 * T;
    }

    /// The buttons: a kick (or one more after this one), the coil and the
    /// dart, and the dive.
    fn press(&mut self, tuning: &SwimTuning, swims: &Swims, buttons: Buttons) {
        match self.phase {
            Phase::Under => {
                if buttons.sneak_pressed {
                    self.pace = tuning.stealth;
                } else if !buttons.sneak_held {
                    self.pace = FULL;
                }
                self.coil_asked |= buttons.crouch_pressed;
                if self.coil_asked && self.play.time() >= SECOND_FRAME {
                    self.coil_asked = false;
                    self.phase = Phase::Coil;
                    self.set_velocity(tuning.coil_velocity, tuning.coil_deceleration_in);
                    self.switch(swims, Stroke::Coil);
                    return;
                }
                if buttons.jump_pressed {
                    self.kick(swims, Stroke::Kick, tuning.under_kick_velocity, tuning.under_kick_accel);
                }
            }
            Phase::Surface => {
                if buttons.jump_pressed {
                    self.kick(swims, Stroke::SurfKick, tuning.surf_velocity, tuning.surf_acceleration_in);
                }
                // Forward with the button held dives.
                if buttons.jump_held && buttons.stick[1] > 0 {
                    self.phase = Phase::Dive;
                    self.set_velocity(tuning.surf_kick_velocity, tuning.surf_kick_accel);
                    self.switch(swims, Stroke::Dive);
                }
            }
            Phase::Coil => {
                if buttons.jump_pressed && self.stroke != Stroke::Dart {
                    self.switch(swims, Stroke::Dart);
                } else if !buttons.crouch_held && self.stroke != Stroke::Dart && self.play.time() >= SECOND_FRAME {
                    self.uncoil(swims, tuning, false);
                }
            }
            Phase::Sink | Phase::Dive => {}
        }
    }

    fn kick(&mut self, swims: &Swims, kick: Stroke, speed: i64, accel: i64) {
        if self.stroke == kick {
            self.queued = true;
        } else {
            self.set_velocity(speed, accel);
            self.switch(swims, kick);
        }
    }

    /// The speed has come to its target: the coil and the dart slow down.
    fn reached(&mut self, tuning: &SwimTuning) {
        if self.target == tuning.coil_velocity * self.pace >> 12 {
            self.set_velocity(0, tuning.coil_deceleration_out);
        } else if self.target == tuning.shot_velocity * self.pace >> 12 {
            self.set_velocity(0, tuning.shot_acceleration_out);
        }
    }

    /// Out of the coil: treading at the surface, otherwise floating.
    fn uncoil(&mut self, swims: &Swims, tuning: &SwimTuning, at_surface: bool) {
        self.phase = if at_surface { Phase::Surface } else { Phase::Under };
        self.switch(swims, if at_surface { Stroke::Tread } else { Stroke::Float });
        self.set_velocity(0, tuning.shot_acceleration_out);
    }

    /// One tick of his clip.
    pub fn goes_on(&mut self, swims: &Swims) {
        let motion = &self.stroke.gait(swims).motion;
        if self.pace == FULL {
            self.play.advance(motion);
        } else {
            self.play.advance(&MonsterClip { speed: motion.speed * self.pace >> 12, ..motion.clone() });
        }
        self.gone += self.pace as u64;
    }

    /// How long the clip has gone, its blend with it, in its own time units.
    pub fn clock(&self) -> u64 {
        self.gone * 50 >> 12
    }

    /// Whether it has just gone so many ticks.
    fn alarm(&self, ticks: u64) -> bool {
        (self.gone - self.pace as u64..self.gone).contains(&((ticks << 12) - 1))
    }

    /// The clip's tick, its alarm and its loop's end.
    fn play_on(&mut self, tuning: &SwimTuning, swims: &Swims, buttons: Buttons, at_surface: bool) {
        self.goes_on(swims);
        if self.stroke == Stroke::Dart && self.alarm(DART_ALARM_TICKS) {
            self.set_velocity(tuning.shot_velocity, tuning.shot_acceleration_in);
        }
        if self.stroke == Stroke::SurfKick && SURF_PUSH.contains(&self.play.time()) {
            self.set_velocity(tuning.surf_kick_velocity, tuning.surf_kick_accel);
        }
        if self.stroke == Stroke::Dive {
            let time = self.play.time();
            if time >= DIVE_TILT_FROM && (time < DIVE_TILT_UNTIL || buttons.stick[1] > 0) {
                self.pitch = (self.pitch + DIVE_TILT * T / 4096).min(MAX_TILT);
            }
        }
        if self.stroke == Stroke::Kick && self.alarm(KICK_ALARM_TICKS) {
            if buttons.jump_held {
                self.set_velocity(tuning.under_velocity, tuning.under_kick_decel);
            } else {
                self.set_velocity(0, tuning.under_deceleration);
            }
        }
        if !self.play.ended {
            return;
        }
        self.play.ended = false;
        match self.stroke {
            Stroke::Kick if self.queued => {
                self.queued = false;
                self.set_velocity(tuning.under_kick_velocity, tuning.under_kick_accel);
            }
            Stroke::Kick if buttons.jump_held => self.switch(swims, Stroke::Stroke),
            Stroke::Kick => {
                self.set_velocity(0, tuning.under_deceleration);
                self.switch(swims, Stroke::FloatAfterKick);
            }
            Stroke::Stroke if !buttons.jump_held => {
                self.set_velocity(0, tuning.under_deceleration);
                self.switch(swims, Stroke::Float);
            }
            Stroke::SurfKick if self.queued => {
                self.queued = false;
                self.set_velocity(tuning.surf_velocity, tuning.surf_acceleration_in);
            }
            Stroke::SurfKick if buttons.jump_held => self.switch(swims, Stroke::SurfStroke),
            Stroke::SurfKick => {
                self.set_velocity(0, tuning.surf_kick_decel);
                self.switch(swims, Stroke::Tread);
            }
            Stroke::SurfStroke if !buttons.jump_held => {
                self.set_velocity(0, tuning.surf_acceleration_out);
                self.switch(swims, Stroke::Tread);
            }
            // The dive's end: back at the surface, or swimming, kicking at
            // once with the button held.
            Stroke::Dive if at_surface => {
                self.phase = Phase::Surface;
                self.switch(swims, Stroke::Tread);
            }
            Stroke::Dive => {
                self.start_under(swims);
                if buttons.jump_held {
                    self.kick(swims, Stroke::Kick, tuning.under_kick_velocity, tuning.under_kick_accel);
                }
            }
            Stroke::Dart => self.uncoil(swims, tuning, at_surface),
            _ => {}
        }
    }

    /// `PhysicsDefaultCheckSwimResponse` for the swim states.
    fn water(&mut self, swims: &Swims, water: i32, world: &CollisionMesh) -> Out {
        let pelvis = self.pelvis();
        let depth = pelvis[2] - water;
        match self.phase {
            // At a surface he came to from the side of a dry unit.
            Phase::Sink | Phase::Dive | Phase::Surface if water == NO_WATER => Out::Falls(0),
            Phase::Sink => Out::Swims,
            Phase::Under => {
                let rising = self.speed * sin_cos(self.pitch).1 > 0;
                if depth > 0 {
                    Out::Falls((self.speed * sin_cos(self.pitch).1 / 4096) >> 12)
                } else if -TREAD_DEPTH < depth && rising {
                    self.start_surface(swims);
                    self.water(swims, water, world)
                } else {
                    Out::Swims
                }
            }
            // Out of the water from a coil or a dart, he leaps.
            Phase::Coil if depth > 0 => Out::Leaps,
            Phase::Coil => Out::Swims,
            Phase::Dive if self.can_stand(water, world) => Out::Stands,
            Phase::Dive => Out::Swims,
            Phase::Surface => {
                self.pelvis[2] = i64::from(water - SURFACE_DEPTH) << 12;
                if self.can_stand(water, world) {
                    Out::Stands
                } else {
                    Out::Swims
                }
            }
        }
    }
}

impl Swim {
    /// The floor, on a line from just above bone 1 to four wade depths
    /// under it, is within the wade depth of the surface.
    fn can_stand(&self, water: i32, world: &CollisionMesh) -> bool {
        let pelvis = self.pelvis();
        let top = [pelvis[0], pelvis[1], pelvis[2] + TREAD_DEPTH];
        let bottom = [pelvis[0], pelvis[1], pelvis[2] - 4 * WADE_DEPTH];
        let floor = match world.line_face(top, bottom) {
            Some((at, _)) => f64::from(top[2]) + at * f64::from(bottom[2] - top[2]),
            None => f64::from(bottom[2]),
        };
        floor - f64::from(water) > -f64::from(WADE_DEPTH)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn swims() -> Swims {
        let gait = |clip: usize| Gait {
            clips: [clip; 3],
            blend: 0,
            looping: true,
            motion: MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 41] },
        };
        Swims {
            tuning: SwimTuning {
                fall_damping: 320,
                water_frequency: 24,
                water_amplitude: 8,
                under_deceleration: 2,
                under_kick_velocity: 48,
                under_kick_accel: 8,
                under_velocity: 36,
                under_kick_decel: 3,
                coil_velocity: -65,
                coil_deceleration_in: 24,
                coil_deceleration_out: 5,
                shot_velocity: 150,
                shot_acceleration_in: 40,
                shot_acceleration_out: 3,
                surf_velocity: 24,
                surf_acceleration_in: 8,
                surf_acceleration_out: 2,
                surf_kick_velocity: 54,
                surf_kick_accel: 24,
                surf_min_rotation: 256,
                surf_max_rotation: 512,
                surf_kick_decel: 3,
                stealth: 2560,
            },
            float: gait(63),
            float_after_kick: gait(63),
            kick: gait(68),
            stroke: gait(60),
            tread: gait(61),
            surf_kick: gait(66),
            surf_stroke: gait(62),
            dive: Gait { looping: false, ..gait(64) },
            coil: gait(65),
            dart: Gait { looping: false, ..gait(67) },
        }
    }

    fn open_water() -> CollisionMesh {
        CollisionMesh::default()
    }

    #[test]
    fn the_water_damps_his_fall_then_he_floats() {
        let swims = swims();
        let mut swim = Swim::sink(&swims, [0, 0, -1000], 1024, 0, -100);
        let mut ticks = 0;
        while swim.phase == Phase::Sink {
            assert_eq!(swim.tick(&swims, Buttons::default(), 0, &[&open_water()]), Out::Swims);
            ticks += 1;
        }
        // The damping is 7 a frame (3.5 a tick): 100 is gone in 29 ticks.
        assert_eq!(ticks, 29);
        assert_eq!(swim.stroke, Stroke::Float);
        assert!(swim.pelvis()[2] < -1000);
    }

    #[test]
    fn a_kick_takes_him_along_his_body() {
        let swims = swims();
        let mut swim = Swim::sink(&swims, [0, 0, -2000], 1024, 0, 0);
        swim.tick(&swims, Buttons::default(), 0, &[&open_water()]);
        assert_eq!(swim.phase, Phase::Under);
        // Upright, a kick takes him up.
        let kick = Buttons { jump_pressed: true, jump_held: true, ..Buttons::default() };
        swim.tick(&swims, kick, 0, &[&open_water()]);
        assert_eq!(swim.stroke, Stroke::Kick);
        let held = Buttons { jump_held: true, ..Buttons::default() };
        for _ in 0..KICK_ALARM_TICKS + 10 {
            swim.tick(&swims, held, 0, &[&open_water()]);
        }
        assert_eq!(swim.speed(), 36, "past the alarm, held, he slows to the swim speed");
        assert!(swim.pelvis()[2] > -2000);
        assert_eq!(swim.pelvis()[..2], [0, 0]);
    }

    #[test]
    fn forward_tilts_him_head_down_and_right_turns_him() {
        let swims = swims();
        let mut swim = Swim::sink(&swims, [0, 0, -2000], 1024, 0, 0);
        swim.tick(&swims, Buttons::default(), 0, &[&open_water()]);
        let forward = Buttons { stick: [0, 1], ..Buttons::default() };
        for _ in 0..200 {
            swim.tick(&swims, forward, 0, &[&open_water()]);
        }
        assert_eq!(swim.pitch, MAX_TILT);
        let right = Buttons { stick: [1, 0], ..Buttons::default() };
        swim.tick(&swims, right, 0, &[&open_water()]);
        assert_eq!(swim.facing, 1024 - 16);
    }

    #[test]
    fn in_a_unit_without_water_he_falls_or_leaps() {
        let swims = swims();
        for phase in [Phase::Sink, Phase::Under, Phase::Surface, Phase::Dive, Phase::Coil] {
            let mut swim = Swim::sink(&swims, [0, 0, -5000], 0, 0, -40);
            swim.phase = phase;
            let out = swim.tick(&swims, Buttons::default(), NO_WATER, &[&CollisionMesh::default()]);
            assert_eq!(matches!(out, Out::Leaps), phase == Phase::Coil, "{phase:?}");
            assert!(matches!(out, Out::Leaps | Out::Falls(_)), "{phase:?}");
            assert_eq!(swim.pelvis()[0], 0);
        }
    }

    #[test]
    fn however_slowly_he_falls_in_he_comes_to_a_stop() {
        let swims = swims();
        for rise in [-200, -16, -8, -1, 0] {
            let mut swim = Swim::sink(&swims, [0, 0, -500], 0, 0, rise);
            assert!((0..60).any(|_| {
                swim.tick(&swims, Buttons::default(), 0, &[]);
                swim.phase == Phase::Under
            }), "{rise}");
        }
    }

    #[test]
    fn rising_near_the_surface_he_treads_and_over_a_shallow_floor_he_stands() {
        let swims = swims();
        let mut swim = Swim::sink(&swims, [0, 0, -150], 1024, 0, 0);
        swim.tick(&swims, Buttons::default(), 0, &[&open_water()]);
        let kick = Buttons { jump_pressed: true, jump_held: true, ..Buttons::default() };
        let mut out = Out::Swims;
        for _ in 0..20 {
            out = swim.tick(&swims, kick, 0, &[&open_water()]);
            if swim.phase == Phase::Surface {
                break;
            }
        }
        assert_eq!((out, swim.phase, swim.stroke), (Out::Swims, Phase::Surface, Stroke::Tread));
        assert_eq!(swim.pelvis()[2], -SURFACE_DEPTH);
        assert_eq!(swim.pitch, SURFACE_TILT);
        let floor = CollisionMesh::from_room_triangles(&[[-5000, -5000, -300], [5000, -5000, -300], [0, 5000, -300]], &[[0, 1, 2]]);
        assert_eq!(swim.tick(&swims, Buttons::default(), 0, &[&floor]), Out::Stands);
    }

    /// Floating deep under the surface of water at `0`, after one tick.
    fn floating(depth: i32) -> (Swims, Swim) {
        let swims = swims();
        let mut swim = Swim::sink(&swims, [0, 0, -depth], 1024, 0, 0);
        swim.tick(&swims, Buttons::default(), 0, &[&open_water()]);
        (swims, swim)
    }

    #[test]
    fn with_the_sneak_button_he_swims_slower() {
        let after_a_kick = |sneaks: bool| {
            let swims = swims();
            let mut swim = Swim::sink(&swims, [0, 0, -2000], 1024, 0, 0);
            swim.tick(&swims, Buttons::default(), 0, &[&open_water()]);
            let held = Buttons { sneak_held: sneaks, jump_held: true, ..Buttons::default() };
            swim.tick(&swims, Buttons { sneak_pressed: sneaks, jump_pressed: true, ..held }, 0, &[&open_water()]);
            (0..20).for_each(|_| drop(swim.tick(&swims, held, 0, &[&open_water()])));
            (swim.speed(), swim.clock())
        };
        assert_eq!((after_a_kick(false), after_a_kick(true)), ((48, 1050), (30, 656)));
    }

    #[test]
    fn forward_with_the_button_held_dives_from_the_surface() {
        let (swims, mut swim) = floating(150);
        let kick = Buttons { jump_pressed: true, jump_held: true, ..Buttons::default() };
        while swim.phase != Phase::Surface {
            swim.tick(&swims, kick, 0, &[&open_water()]);
        }
        let dive = Buttons { stick: [0, 1], jump_held: true, ..Buttons::default() };
        swim.tick(&swims, dive, 0, &[&open_water()]);
        assert_eq!((swim.phase, swim.stroke), (Phase::Dive, Stroke::Dive));
        let mut ticks = 0;
        while swim.phase == Phase::Dive {
            swim.tick(&swims, dive, 0, &[&open_water()]);
            ticks += 1;
            if ticks == 21 {
                // From clip time 200 the dive tilts him 24 a tick, and the
                // stick 24 more.
                assert_eq!(swim.pitch, 256 + 24 + 21 * 24 + 18 * 24);
            }
        }
        assert_eq!(swim.pitch, MAX_TILT);
        assert!(swim.pelvis()[2] < -SURFACE_DEPTH - 8 * ticks, "he sinks, and past level swims down");
        assert_eq!((swim.phase, swim.stroke), (Phase::Under, Stroke::Kick), "held, he kicks at once");
    }

    #[test]
    fn the_water_rocks_him_more_the_deeper_he_floats() {
        let sway = |depth: i64| {
            let swims = swims();
            let mut swim = Swim::sink(&swims, [0, 0, 0], 1024, 0, 0);
            swim.tick(&swims, Buttons::default(), 5000, &[&open_water()]);
            assert_eq!(swim.phase, Phase::Under);
            swim.pelvis[2] = -depth << 12;
            // Once around: 4096 / 24 frames of two ticks.
            let heights: Vec<i32> = (0..342).map(|_| {
                swim.tick(&swims, Buttons::default(), 0, &[&open_water()]);
                swim.pelvis()[2]
            }).collect();
            assert!((heights[341] + depth as i32).abs() <= 8, "he is back: {}", heights[341]);
            heights.iter().max().unwrap() - heights.iter().min().unwrap()
        };
        assert_eq!(sway(380), 0);
        let [shallow, deep, deepest] = [1000, 3100, 9000].map(sway);
        assert!(0 < shallow && shallow < 100, "{shallow}");
        // From 3072 on it grows no more; over that he sways a little less.
        assert!(350 < deep && deep <= deepest && deepest < 440, "{deep} {deepest}");
    }

    #[test]
    fn a_coil_and_a_dart_shoot_him_along_his_body() {
        let (swims, mut swim) = floating(3000);
        let coil = Buttons { crouch_pressed: true, crouch_held: true, ..Buttons::default() };
        swim.tick(&swims, coil, 0, &[&open_water()]);
        let held = Buttons { crouch_held: true, ..Buttons::default() };
        while swim.phase != Phase::Coil {
            swim.tick(&swims, held, 0, &[&open_water()]);
        }
        for _ in 0..30 {
            swim.tick(&swims, held, 0, &[&open_water()]);
        }
        assert!(swim.pelvis()[2] < -3000, "the coil draws him back, down his body");
        let dart = Buttons { jump_pressed: true, crouch_held: true, ..Buttons::default() };
        swim.tick(&swims, dart, 0, &[&open_water()]);
        assert_eq!(swim.stroke, Stroke::Dart);
        let mut fastest = 0;
        for _ in 0..DART_ALARM_TICKS + 10 {
            swim.tick(&swims, held, 0, &[&open_water()]);
            fastest = fastest.max(swim.speed());
        }
        assert_eq!(fastest, 150);
    }

    #[test]
    fn he_leaves_bubbles_when_his_clips_say() {
        let (swims, mut swim) = floating(3000);
        assert_eq!(swim.breath(0), None, "he floats");
        assert_eq!(swim.breath(-100), Some(Breath { bones: &LIMBS, pairs: 3, rise: true }), "he sinks fast");
        let held = Buttons { crouch_held: true, ..Buttons::default() };
        swim.tick(&swims, Buttons { crouch_pressed: true, ..held }, 0, &[&open_water()]);
        while swim.phase != Phase::Coil {
            swim.tick(&swims, held, 0, &[&open_water()]);
        }
        assert_eq!(swim.breath(0).map(|breath| breath.pairs), Some(3), "he coils");
        for _ in 0..COIL_BREATH {
            swim.tick(&swims, held, 0, &[&open_water()]);
        }
        assert_eq!(swim.breath(0), None);
        swim.tick(&swims, Buttons { jump_pressed: true, ..held }, 0, &[&open_water()]);
        let leaves = (0..40).filter(|_| {
            swim.tick(&swims, held, 0, &[&open_water()]);
            swim.stroke == Stroke::Dart && swim.breath(0).is_some_and(|breath| breath.pairs == 6)
        });
        assert_eq!(leaves.count(), 24, "from 100 to 1300 of the dart, 50 a tick");
    }

    #[test]
    fn a_dart_out_of_the_water_is_a_leap() {
        let (swims, mut swim) = floating(400);
        let coil = Buttons { crouch_pressed: true, crouch_held: true, ..Buttons::default() };
        swim.tick(&swims, coil, 0, &[&open_water()]);
        let held = Buttons { crouch_held: true, ..Buttons::default() };
        while swim.phase != Phase::Coil {
            swim.tick(&swims, held, 0, &[&open_water()]);
        }
        let dart = Buttons { jump_pressed: true, crouch_held: true, ..Buttons::default() };
        let mut out = swim.tick(&swims, dart, 0, &[&open_water()]);
        for _ in 0..60 {
            if out != Out::Swims {
                break;
            }
            out = swim.tick(&swims, held, 0, &[&open_water()]);
        }
        assert_eq!(out, Out::Leaps);
    }

    #[test]
    fn a_wall_keeps_his_body_off_and_he_swims_along_it() {
        // It looks along -x, across his way.
        let wall = CollisionMesh::from_room_triangles(&[[500, -9000, -4000], [500, -9000, 4000], [500, 9000, 4000], [500, 9000, -4000]], &[[0, 1, 2], [0, 2, 3]]);
        let swims = swims();
        let ends = [&[&open_water()][..], &[&open_water(), &wall]].map(|walls| {
            let mut swim = Swim::sink(&swims, [0, 0, -SURFACE_DEPTH], 0x200, 0, 0);
            swim.start_surface(&swims);
            swim.tick(&swims, Buttons { jump_pressed: true, jump_held: true, ..Buttons::default() }, 0, walls);
            for _ in 0..600 {
                swim.tick(&swims, Buttons { jump_held: true, ..Buttons::default() }, 0, walls);
            }
            swim.pelvis()
        });
        assert!(ends[0][0] > 700, "{ends:?}");
        assert!((300..=500 - WIDTH).contains(&ends[1][0]), "{ends:?}");
        assert!((ends[0][1] - ends[1][1]).abs() < 100, "{ends:?}");
    }

    #[test]
    fn the_surface_kick_pushes_at_its_event() {
        let (swims, mut swim) = floating(150);
        let kick = Buttons { jump_pressed: true, jump_held: true, ..Buttons::default() };
        while swim.phase != Phase::Surface {
            swim.tick(&swims, kick, 0, &[&open_water()]);
        }
        swim.tick(&swims, kick, 0, &[&open_water()]);
        assert_eq!(swim.stroke, Stroke::SurfKick);
        let held = Buttons { jump_held: true, ..Buttons::default() };
        let mut fastest = 0;
        for _ in 0..20 {
            swim.tick(&swims, held, 0, &[&open_water()]);
            fastest = fastest.max(swim.speed());
        }
        assert_eq!(fastest, 54);
    }
}
