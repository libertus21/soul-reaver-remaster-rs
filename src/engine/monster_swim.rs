//! Vampires that swim (`docs/notes/monster-swim.md`).

use crate::engine::collision::CollisionMesh;
use crate::engine::drinking::DRINKING;
use crate::engine::flame_thrower::FIRING;
use crate::engine::live::LiveId;
use crate::engine::monster::{MonsterBrain, SWIMMER};
use crate::engine::monster_ambush::HIDING;
use crate::engine::monster_fight::{angle_off, MonsterAct, Shot};
use crate::engine::monster_hurt::{DYING, FALLING, GRABBED, REELING, STUNNED, SWIMMING};
use crate::engine::monster_lurk::LURKING;
use crate::engine::monster_wander::WANDERING;
use crate::engine::perception::{self, Prey, Sensed, NEAR, SEEN, SENSE_LIMIT};
use crate::engine::planner::{Lead, Underfoot};
use crate::engine::zephon::far;

/// A frame of the original is two ticks.
const T: f64 = 0.5;
/// Of its own clips: treads, sets off, swims, bites.
const FLOATS: usize = 0;
const PADDLES: usize = 1;
const SWIMS: usize = 2;
const BITES: usize = 3;
pub(super) const LEAPS_OUT: usize = 4;
const PLUNGES: usize = 5;
pub(super) const LEAPS_IN: usize = 6;
const DAZED: usize = 7;
const COMES_TO: usize = 8;
const SPITS: usize = 9;
const TREADS: usize = 10;
const SMARTS: usize = 11;
const FEEDS: usize = 12;
const BURNS: usize = 13;
const DIES: usize = 14;
/// Its middle is this high, of a young one and of the others.
const MIDDLE: [i32; 2] = [400, 450];
/// Its whole body is level at this angle, and it goes up and down by at most that one.
const LEVEL: f64 = 1024.0;
const STEEPEST: f64 = 682.0;
/// How fast it lies down as it plunges, per frame, how fast it sinks then and what it
/// gains of that.
const LIES_DOWN: f64 = 103.0;
const SINKS: f64 = -20.0;
const WEIGHS: f64 = 16.0;
/// It looks this far ahead for walls.
const FEELS: f64 = 400.0;
/// A new place to go when it is this near to the last one.
const ARRIVED: f64 = 640.0;
/// It goes round him at this angle, and stays this far from what is in between.
const ROUND: i64 = 0x199;
const FROM_WALLS: [f64; 2] = [640.0, 320.0];
/// Of 0x8000 in a frame: it turns round, or ends wandering.
const WHIM: i64 = 0xA3;
/// An eighth of a turn; a sixth of a sixth where it spits.
const BESIDE: i64 = 0x200;
const STRAIGHT: f64 = 0.984;
/// It spits this many ticks before its patience ends.
const SPITS_BEFORE: u64 = 297;
/// It turns away from one of its kind that comes nearer than this.
const APART: i64 = 0x280;
/// What a bolt does to it in the water.
pub const BOLT_DAMAGE: i64 = 0x4000;

/// What only the model of a swimmer has: the numbers at `+4` and the clips at `+8`.
#[derive(Debug, Clone, PartialEq)]
pub struct SwimTraits {
    clips: [i8; 15],
    /// In ticks.
    patience: u64,
    /// Per frame, near him, far from him and as it bites.
    speeds: [f64; 3],
    yaws: [f64; 4],
    pitches: [f64; 4],
    /// How deep it stays at night and by day.
    depths: [f64; 2],
    far: f64,
    round: f64,
    roams: i64,
    bites_from: f64,
    above: f64,
    lies: f64,
    gains: [f64; 3],
    spits: u64,
    /// How long its clip goes on before it leaps off the shore, in ticks.
    springs: u64,
    /// It feels who is this near in the water.
    feels: i64,
    /// What it bites with, empty without its clips.
    pub jaws: crate::monster_moves::Strike,
}

// No number of theirs is ever not a number.
impl Eq for SwimTraits {}
impl Eq for Swim {}

impl SwimTraits {
    pub fn read(data: &[u8], record: usize) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        if word(record + 0x10)? != SWIMMER {
            return None;
        }
        let (tune, list) = (word(record + 4)? as usize, word(record + 8)? as usize);
        let own = |at: usize| Some(f64::from(i16::from_le_bytes(data.get(tune + at..tune + at + 2)?.try_into().ok()?)));
        let clips: [u8; 15] = data.get(list..list + 15)?.try_into().ok()?;
        Some(Self {
            clips: clips.map(|clip| clip as i8),
            patience: (own(0)? * 0.99 * 60.0) as u64,
            speeds: [own(2)?, own(4)?, own(6)?],
            yaws: [own(0x1E)?, own(0x20)?, own(0x22)?, own(0x24)?],
            pitches: [own(0x26)?, own(0x28)?, own(0x2A)?, own(0x2C)?],
            depths: [own(8)?, own(0x34)?],
            far: own(0xA)?,
            round: own(0xC)?,
            roams: own(0xE)? as i64,
            bites_from: own(0x12)?,
            above: own(0x14)?,
            lies: own(0x16)?,
            gains: [own(0x18)?, own(0x1A)?, own(0x1C)?],
            spits: 2 * u64::from(*data.get(tune + 0x32)?),
            springs: 2 * u64::from(*data.get(tune + 0x33)?),
            feels: 4 * own(0x36)? as i64,
            jaws: Default::default(),
        })
    }

    /// The clip in which it bites.
    pub fn bites_with(&self) -> Option<usize> {
        self.clip(BITES)
    }

    pub(super) fn clip(&self, which: usize) -> Option<usize> {
        usize::try_from(*self.clips.get(which)?).ok()
    }

    pub(super) fn springs(&self) -> u64 {
        self.springs
    }
}

/// How it swims now.
#[derive(Debug, Clone, PartialEq)]
pub struct Swim {
    /// How high its middle is over its place.
    middle: i32,
    /// The deepest water it stays under.
    top: f64,
    /// It is day, and the sun comes in.
    day: bool,
    /// It is over that.
    over: bool,
    /// Where between a unit it was left by the last tick, and between two angles.
    rest: [f64; 3],
    rest_turn: f64,
    speed: f64,
    /// How far it lies down, and which way it goes from there: down, or up below 0.
    lies: f64,
    pitch: f64,
    /// How fast each of them changes, per frame.
    lies_by: f64,
    turns: [f64; 2],
    /// The fastest that it wants to go, turn aside, and up and down.
    wants: [f64; 3],
    goal: [f64; 3],
    clip: Option<usize>,
    phase: u8,
    until: u64,
    patience: u64,
    landed: bool,
    round: bool,
    /// Those of its kind that are near, and how near.
    kin: Vec<(LiveId, i64)>,
    /// Another of them has come nearer.
    crowded: bool,
}

impl Swim {
    /// How far its body is turned about its side.
    fn leans(&self) -> f64 {
        self.lies + self.pitch
    }

    fn centre(&self, position: [i32; 3]) -> [f64; 3] {
        [0, 1, 2].map(|axis| f64::from(position[axis] + if axis == 2 { self.middle } else { 0 }) + self.rest[axis])
    }

    pub(super) fn middle_at(&self, position: [i32; 3]) -> [i32; 3] {
        [position[0], position[1], position[2] + self.middle]
    }

    fn ahead(&self, facing: i64) -> [f64; 3] {
        let (sin, cos) = radians(facing as f64).sin_cos();
        let (up, flat) = radians(-self.pitch).sin_cos();
        [sin * flat, -cos * flat, up]
    }

    fn wants(&mut self, traits: &SwimTraits, speed: f64, which: usize) {
        self.wants = [speed, traits.yaws[which], traits.pitches[which]];
    }
}

fn radians(angle: f64) -> f64 {
    angle / 4096.0 * std::f64::consts::TAU
}

fn away(one: [f64; 3], two: [f64; 3]) -> f64 {
    (0..3).map(|axis| (two[axis] - one[axis]).powi(2)).sum::<f64>().sqrt()
}

fn whole(at: [f64; 3]) -> [i32; 3] {
    at.map(|part| part.round() as i32)
}

/// One tick of a turn that has `off` left, at `rate` a frame.
fn steers(rate: f64, off: f64, most: f64, gain: f64) -> f64 {
    let most = (off.abs() / 8.0).floor().min(most);
    let next = rate + (off.abs() / 2.0).floor().max(1.0).min(gain).copysign(off) * T;
    if off > 0.0 { next.min(most) } else { next.max(-most) }
}

fn signed(angle: f64) -> f64 {
    (angle + 2048.0).rem_euclid(4096.0) - 2048.0
}

impl MonsterBrain {
    pub fn swims(&self) -> bool {
        self.swim.is_some() && !self.duty()
    }

    /// The water of the unit it is in, how much of the day there is, 0 to 1, if its light
    /// comes in there, and whether it is day. Returns how high above its feet the middle
    /// was about which it swam, if it is out of the water now.
    pub fn is_in_water(&mut self, position: [i32; 3], water: Option<i32>, sun: Option<f64>, day: bool) -> Option<i32> {
        let traits = self.swim_traits().filter(|_| self.setup.model_flags == SWIMMER)?;
        let middle = MIDDLE[self.setup.variant_index.min(1)];
        let Some(water) = water.filter(|water| position[2] + middle <= *water) else {
            self.vault.meets_water(false, 0);
            self.swim.take()?;
            self.vault.ends();
            if !self.is_struck() {
                self.switch(FALLING);
            }
            return Some(middle);
        };
        let light = sun.unwrap_or(0.0);
        let top = f64::from(water) - traits.depths[0] - (traits.depths[1] - traits.depths[0]) * light;
        if let Some(swim) = &mut self.swim {
            (swim.top, swim.day) = (top, day && sun.is_some());
            swim.over = f64::from(position[2] + middle) > top;
            return None;
        }
        let leapt = self.vault.flies() && self.state() == 1;
        if leapt && !self.vault.meets_water(true, self.clock()) {
            return None;
        }
        self.vault.ends();
        // In his hand, thrown or hidden it does not swim.
        if matches!(self.state(), GRABBED..=12 | 14 | HIDING | LURKING) {
            return None;
        }
        self.swim = Some(Swim {
            middle,
            top,
            day: day && sun.is_some(),
            over: f64::from(position[2] + middle) > top,
            rest: [0.0; 3],
            rest_turn: 0.0,
            speed: if leapt { SINKS } else { 0.0 },
            lies: 0.0,
            pitch: 0.0,
            lies_by: 0.0,
            turns: [0.0; 2],
            wants: [0.0; 3],
            goal: position.map(f64::from),
            clip: None,
            phase: 0,
            until: 0,
            patience: 0,
            landed: false,
            round: false,
            kin: Vec::new(),
            crowded: false,
        });
        self.wander.goal = None;
        if !self.is_struck() || self.state() == FALLING {
            let state = match self.state() {
                FALLING | SWIMMING => SWIMMING,
                _ if leapt => SWIMMING,
                kept @ (1 | 2 | WANDERING) => kept,
                _ => 1,
            };
            self.switch(state);
        }
        None
    }

    fn is_struck(&self) -> bool {
        matches!(self.state(), 3 | 4 | 7..=12 | 14..=17 | 23 | 29)
    }

    pub(super) fn swim_traits(&self) -> Option<std::sync::Arc<SwimTraits>> {
        self.setup.moves.as_ref()?.swims.clone()
    }

    /// The sun does not reach it in the water, but by full day near the surface.
    pub(super) fn is_shaded_by_water(&self) -> bool {
        self.swim.as_ref().is_some_and(|swim| !(swim.day && swim.over))
    }

    /// In the water it feels who is around, also behind it and behind walls.
    pub fn feels_in_water(&mut self, position: [i32; 3], prey: &Prey) {
        let Some(traits) = self.swim_traits().filter(|_| self.swims()) else { return };
        let (distance, local) = perception::relative(position, self.facing(), prey.position);
        if distance < traits.feels.min(SENSE_LIMIT) {
            self.takes_notice(distance, local, NEAR);
        }
    }

    /// Where the others that swim are, once a frame.
    pub fn minds_its_kind(&mut self, me: LiveId, position: [i32; 3], shoal: &[(LiveId, [i32; 3])]) {
        let Some(swim) = &mut self.swim else { return };
        let near = shoal.iter().filter(|(id, _)| *id != me).map(|&(id, at)| (id, far(position, at)));
        let near: Vec<_> = near.filter(|&(_, now)| now < APART).collect();
        swim.crowded = near.iter().any(|(id, now)| swim.kin.iter().find(|(other, _)| other == id).is_none_or(|(_, before)| now < before));
        swim.kin = near;
    }

    /// A blow moves it in the water. `false` on land.
    pub(super) fn drifts(&mut self, position: [i32; 3], walls: &CollisionMesh, act: &mut MonsterAct) -> bool {
        if self.state() != REELING || self.swim.is_none() {
            return false;
        }
        let push = self.pushed_in_water();
        let Some(mut swim) = self.swim.take() else { return false };
        if push != [0.0; 2] {
            let at = swim.centre(position);
            self.goes_to(&mut swim, position, [at[0] + push[0], at[1] + push[1], at[2]], walls, act);
        }
        self.swim = Some(swim);
        true
    }

    /// It swims there as far as the ground and the walls let it.
    fn goes_to(&self, swim: &mut Swim, position: [i32; 3], mut to: [f64; 3], walls: &CollisionMesh, act: &mut MonsterAct) {
        let feet = whole([to[0], to[1], to[2] - f64::from(swim.middle)]);
        if let Some(bump) = walls.bumped_player(&self.body(position), &self.body(feet), true) {
            to = [0, 1, 2].map(|axis| to[axis] + f64::from(bump.by[axis]));
        }
        self.swims_to(swim, to, act);
    }

    /// Where a point of its model is, turned as it stands or swims.
    pub(super) fn placed(&self, position: [i32; 3], [x, y, z]: [i32; 3]) -> [i32; 3] {
        if let Some(point) = self.clung(position, [x, y, z]) {
            return point;
        }
        let Some(swim) = &self.swim else { return perception::body_point(position, [x, y, z], self.facing()) };
        let (sin, cos) = radians(swim.leans()).sin_cos();
        let (y, z) = (f64::from(y), f64::from(z - swim.middle));
        let turned = [x, (y * cos - z * sin).round() as i32, (y * sin + z * cos).round() as i32 + swim.middle];
        perception::body_point(position, turned, self.facing())
    }

    /// Where its model stands and how it is turned, if it swims or holds on to a wall.
    pub fn floats_at(&self, position: [i32; 3]) -> Option<([i32; 3], [i16; 3])> {
        if let Some(turned) = self.clings_at() {
            return Some((self.placed(position, [0; 3]), turned));
        }
        let swim = self.swim.as_ref()?;
        let turn = crate::pose::rotation_from_binary_angles(swim.leans() as f32, 0.0, self.facing() as f32);
        Some((self.placed(position, [0; 3]), crate::pose::placed_angles(turn)))
    }

    fn swims_with(&mut self, swim: &mut Swim, which: usize, looping: bool) -> bool {
        let clip = self.swim_traits().and_then(|traits| traits.clip(which));
        swim.clip = Some(which);
        self.play(clip, looping)
    }

    /// The clips of what happens to it are others in the water.
    pub(super) fn hurts_in_water(&mut self) {
        let Some(mut swim) = self.swim.clone() else { return };
        let (which, looping) = match self.state() {
            REELING => (SMARTS, false),
            STUNNED => (DAZED, true),
            DYING if self.is_burning() => (BURNS, true),
            DYING => (DIES, false),
            _ => return,
        };
        self.swims_with(&mut swim, which, looping);
        self.swim = Some(swim);
    }

    /// Its tick in the water. `false` out of it, or while something happens to it.
    pub(super) fn swim_thinks(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, walls: &CollisionMesh, act: &mut MonsterAct) -> bool {
        let Some((mut swim, traits)) = self.swim.clone().zip(self.swim_traits()) else { return false };
        act.step = [0; 2];
        if self.is_struck() {
            return false;
        }
        self.heal();
        if let Some(record) = self.sensed_mut() {
            record.fresh = false;
        }
        if self.take_entry() {
            self.swim_enters(&mut swim, &traits, position, walls);
        }
        let at = swim.centre(position);
        let him = prey.position.map(f64::from);
        let over = self.fight.play.is_none_or(|play| play.ended);
        let frame = self.clock() % 2 == 0;
        let now = self.clock();
        let mut glides = true;
        match self.state() {
            SWIMMING => {
                glides = false;
                self.plunges(&mut swim, position, walls, act);
            }
            2 => {
                if enemy.is_some() {
                    self.switch(1);
                } else if over {
                    if self.fight.random() < 0x2AAA {
                        self.switch(WANDERING);
                    } else {
                        self.swims_with(&mut swim, FLOATS, false);
                    }
                }
            }
            WANDERING => {
                if enemy.is_some() {
                    self.switch(1);
                } else if frame && self.fight.random() < WHIM {
                    self.switch(2);
                }
                if away(at, swim.goal) < ARRIVED {
                    self.roams(&mut swim, &traits, at, walls);
                }
                self.strokes(&mut swim, &traits, false);
            }
            1 if let Some(to) = self.vault.readies() => {
                swim.goal = to.map(f64::from);
                swim.wants(&traits, 0.0, 0);
                if swim.lies > 0.0 || swim.speed > 0.0 {
                    self.strokes(&mut swim, &traits, true);
                } else {
                    glides = false;
                    self.turns_as_it_runs(position, to);
                    let levels = swim.wants[2] * T;
                    swim.pitch -= swim.pitch.clamp(-levels, levels);
                    swim.turns = [0.0; 2];
                    if swim.pitch == 0.0 && self.facing() == perception::facing_toward(position, to) {
                        self.swim = None;
                        self.leaps_out(position, to);
                        return true;
                    }
                }
            }
            1 => match enemy {
                None => self.switch(2),
                Some(enemy) => {
                    self.swims_after(&mut swim, &traits, position, prey, enemy, walls);
                    self.strokes(&mut swim, &traits, false);
                }
            },
            6 => {
                swim.goal = [him[0], him[1], him[2] + traits.above];
                if enemy.is_none() || swim.goal[2] >= swim.top {
                    self.switch(2);
                } else {
                    self.bites(&mut swim, &traits, position, prey, act);
                }
                self.strokes(&mut swim, &traits, false);
            }
            FIRING => {
                swim.goal = [him[0], him[1], him[2] + traits.above];
                match (swim.phase, enemy) {
                    (_, None) => self.switch(2),
                    (0, _) => {
                        let ahead = swim.ahead(self.facing());
                        let gap = [him[0] - at[0], him[1] - at[1]];
                        let along = ahead[0] * gap[0] + ahead[1] * gap[1];
                        if swim.lies <= 0.0 && along > STRAIGHT * ahead[0].hypot(ahead[1]) * gap[0].hypot(gap[1]) {
                            self.swims_with(&mut swim, SPITS, false);
                            (swim.phase, swim.until) = (1, now + traits.spits);
                        }
                    }
                    (1, _) if now >= swim.until => {
                        act.shot = self.ranged().map(|ranged| (ranged.leaves, ranged.speed, ranged.what)).map(|(from, speed, what)| Shot { from: self.placed(position, from), at: prey.position, speed, what });
                        swim.phase = 2;
                    }
                    (2, _) if over => {
                        swim.clip = None;
                        self.switch(1);
                    }
                    _ => {}
                }
                self.strokes(&mut swim, &traits, true);
            }
            DRINKING => {
                if swim.clip != Some(FEEDS) {
                    if swim.speed <= 0.0 {
                        self.swims_with(&mut swim, FEEDS, true);
                    } else {
                        self.strokes(&mut swim, &traits, false);
                    }
                } else {
                    glides = false;
                    self.drink(position, prey, enemy, act);
                }
            }
            // The end of its daze has a clip of its own.
            13 if swim.clip == Some(DAZED) => _ = self.swims_with(&mut swim, COMES_TO, false),
            13 if swim.clip == Some(COMES_TO) && !over => {}
            _ => self.switch(1),
        }
        if glides {
            self.glides(&mut swim, &traits, position, walls, act);
        }
        self.swim = Some(swim);
        true
    }

    fn swim_enters(&mut self, swim: &mut Swim, traits: &SwimTraits, position: [i32; 3], walls: &CollisionMesh) {
        (swim.phase, swim.landed) = (0, false);
        match self.state() {
            SWIMMING => {
                swim.speed = if self.previous() == FALLING { SINKS } else { swim.speed };
                (swim.lies, swim.lies_by, swim.turns, swim.pitch) = (0.0, LIES_DOWN, [0.0; 2], 0.0);
                self.swims_with(swim, PLUNGES, false);
            }
            2 => {
                swim.wants = [0.0; 3];
                self.swims_with(swim, FLOATS, false);
            }
            WANDERING => {
                swim.wants(traits, traits.speeds[0], 0);
                self.roams(swim, traits, swim.centre(position), walls);
                swim.clip = None;
            }
            1 => {
                swim.clip = None;
                swim.patience = self.clock() + traits.patience;
            }
            6 => {
                swim.wants(traits, traits.speeds[2], 2);
                let combat = self.combat().and_then(|combat| combat.attacks.last().copied());
                (self.fight.attack, self.fight.chain_step) = (combat, 0);
                if combat.is_none() {
                    self.switch(1);
                }
            }
            FIRING => swim.wants(traits, 0.0, 3),
            DRINKING => {
                swim.wants(traits, 0.0, 0);
                self.starts_to_drink();
                swim.clip = None;
            }
            _ => {}
        }
    }

    /// Under the surface it lies down, and then it looks about.
    fn plunges(&mut self, swim: &mut Swim, position: [i32; 3], walls: &CollisionMesh, act: &mut MonsterAct) {
        let at = swim.centre(position);
        swim.speed = (swim.speed - WEIGHS * T).max(SINKS);
        swim.lies = (swim.lies + swim.lies_by * T).min(LEVEL);
        let to = [at[0], at[1], at[2] + swim.speed * T];
        let feet = |at: [f64; 3]| whole([at[0], at[1], at[2] - f64::from(swim.middle)]);
        let falls = walls.line_clear(whole(at), feet(to));
        if swim.lies >= LEVEL && (at[2] <= swim.top || !falls) {
            (swim.speed, swim.lies_by) = (0.0, 0.0);
            self.switch(1);
        }
        if falls {
            self.swims_to(swim, to, act);
        }
    }

    fn swims_to(&self, swim: &mut Swim, to: [f64; 3], act: &mut MonsterAct) {
        let place = whole(to);
        swim.rest = [0, 1, 2].map(|axis| to[axis] - f64::from(place[axis]));
        act.swims = Some([place[0], place[1], place[2] - swim.middle]);
    }

    /// Another place about its first one, under water.
    fn roams(&mut self, swim: &mut Swim, traits: &SwimTraits, from: [f64; 3], walls: &CollisionMesh) {
        let far = match i64::from(self.setup.distance_a) {
            0 => traits.roams,
            far => far,
        };
        let home = self.home().map(f64::from);
        for _ in 0..8 {
            let [reach, about, up] = [(); 3].map(|()| self.fight.random());
            let (reach, about, up) = ((reach % far) as f64, radians(about as f64), radians(up as f64));
            let mut goal = [home[0] + reach * up.sin() * about.cos(), home[1] + reach * up.sin() * about.sin(), home[2] - reach * up.cos()];
            if goal[2] > swim.top {
                goal[2] = 2.0 * swim.top - goal[2];
            }
            swim.goal = goal;
            if walls.line_clear(whole(from), whole(goal)) {
                break;
            }
        }
    }

    fn swims_after(&mut self, swim: &mut Swim, traits: &SwimTraits, position: [i32; 3], prey: &Prey, enemy: Sensed, walls: &CollisionMesh) {
        let (at, him) = (swim.centre(position), prey.position.map(f64::from));
        let young = self.setup.variant_index == 0;
        let (far, dry) = (away(at, him) > traits.far, him[2] > swim.top);
        swim.goal = him;
        if far || !young && dry && !swim.day {
            let lead = self.lead();
            if let Some(Lead::Goes(place)) = lead {
                swim.goal = place.map(f64::from);
            }
            let straight = match lead {
                Some(Lead::Goes(place)) => place == prey.position,
                Some(Lead::Looks) => false,
                Some(Lead::None) | None => true,
            };
            if far || !straight {
                swim.wants(traits, traits.speeds[1], 1);
                self.may_leap(swim, young);
                return;
            }
        }
        swim.wants(traits, traits.speeds[0], 0);
        if self.may_leap(swim, young) {
            return;
        }
        let seen = enemy.senses & SEEN != 0;
        let patient = self.clock() < swim.patience;
        // A young one spits at who is out of the water.
        if young && dry && !swim.day {
            if (!patient || self.fires_at(&enemy)) && self.clock() + SPITS_BEFORE >= swim.patience && self.ranged().is_some() {
                self.switch(FIRING);
            }
            return;
        }
        let goal = [him[0], him[1], him[2] + traits.above];
        if seen && goal[2] <= swim.top {
            let (ahead, gap) = (swim.ahead(self.facing()), [0, 1, 2].map(|axis| goal[axis] - at[axis]));
            let along: f64 = (0..3).map(|axis| ahead[axis] * gap[axis]).sum();
            if along > std::f64::consts::FRAC_1_SQRT_2 * away(at, goal) && (!patient || angle_off(position, prey) < BESIDE) {
                return self.switch(6);
            }
        }
        self.goes_round(swim, traits, at, goal, walls);
    }

    /// Where its way goes on along the shore, a grown one leaps out, but not by day.
    fn may_leap(&mut self, swim: &Swim, young: bool) -> bool {
        let to = self.path_stop().filter(|(_, on)| !young && !swim.day && *on == Underfoot::Floor);
        to.into_iter().for_each(|(to, _)| self.vault.starts(to));
        to.is_some()
    }

    /// Round him, and not into a wall.
    fn goes_round(&mut self, swim: &mut Swim, traits: &SwimTraits, at: [f64; 3], him: [f64; 3], walls: &CollisionMesh) {
        if self.clock() % 2 == 0 && (self.fight.random() < WHIM || swim.crowded) {
            swim.round = !swim.round;
        }
        let aside = if swim.round { -ROUND } else { ROUND };
        let about = perception::facing_toward(whole(him), whole(at)) + aside;
        let (sin, cos) = radians(about as f64).sin_cos();
        swim.goal = [him[0] + sin * traits.round, him[1] - cos * traits.round, him[2]];
        for (from, short) in [him, at].into_iter().zip(FROM_WALLS) {
            if walls.line_clear(whole(from), whole(swim.goal)) {
                break;
            }
            let length = away(from, swim.goal).max(1.0);
            swim.goal = [0, 1, 2].map(|axis| from[axis] + (swim.goal[axis] - from[axis]) * (length - short) / length);
        }
        swim.goal[2] = swim.goal[2].min(swim.top);
    }

    fn bites(&mut self, swim: &mut Swim, traits: &SwimTraits, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) {
        let Some(attack) = self.fight.attack.and_then(|own| self.setup.moves.as_ref()?.attacks.get(own).cloned()) else { return self.switch(1) };
        let jaws = self.swim_traits().map(|traits| traits.jaws.clone()).filter(|jaws| !jaws.keys.is_empty());
        let now = self.clock();
        let frames = |count: i64| 2 * u64::try_from(count).unwrap_or(0);
        match swim.phase {
            0 if away(swim.centre(position), swim.goal) < traits.bites_from => {
                self.swims_with(swim, BITES, false);
                (swim.phase, swim.until) = (1, now + frames(attack.opens.1));
            }
            1 if now >= swim.until => (swim.phase, swim.until) = (2, now + frames(attack.closes.1)),
            2 => {
                if !swim.landed && jaws.map_or_else(|| self.touches(&attack, position, prey), |jaws| self.meets(&jaws, position, prey)) {
                    swim.landed = true;
                    act.damage = Some(attack.damage);
                    self.tastes();
                }
                if now >= swim.until {
                    swim.phase = 3;
                }
            }
            3 if self.fight.play.is_none_or(|play| play.ended) => {
                swim.clip = None;
                self.switch(if self.is_thirsty() { DRINKING } else { 1 });
            }
            _ => {}
        }
    }

    /// The clip for how fast it goes, and it lies down for it. Slow, it may tread water.
    fn strokes(&mut self, swim: &mut Swim, traits: &SwimTraits, treads: bool) {
        if matches!(swim.clip, Some(BITES | SPITS)) {
            return;
        }
        let which = if treads && swim.speed < traits.speeds[0] {
            TREADS
        } else if swim.speed < traits.speeds[1] {
            PADDLES
        } else {
            SWIMS
        };
        if swim.clip != Some(which) {
            self.swims_with(swim, which, true);
            swim.lies_by = if which == TREADS { -traits.lies } else { traits.lies };
        }
    }

    /// It turns to its goal and goes on.
    fn glides(&mut self, swim: &mut Swim, traits: &SwimTraits, position: [i32; 3], walls: &CollisionMesh, act: &mut MonsterAct) {
        let at = swim.centre(position);
        let ahead = swim.ahead(self.facing());
        let nose = [0, 1, 2].map(|axis| at[axis] + ahead[axis] * FEELS);
        if !walls.line_clear(whole(at), whole(nose)) && self.clock() % 2 == 0 && !self.entry_pending() {
            if self.state() != WANDERING {
                self.switch(WANDERING);
            } else if !walls.line_clear(whole(at), whole(swim.goal)) {
                self.roams(swim, traits, at, walls);
            }
        }
        let gap = [0, 1, 2].map(|axis| swim.goal[axis] - at[axis]);
        let up = gap[2].atan2(gap[0].hypot(gap[1])) / std::f64::consts::TAU * 4096.0;
        let aside = signed((perception::facing_toward(whole(at), whole(swim.goal)) - self.facing()) as f64);
        let off = [aside, signed(-up - swim.pitch)];
        let gain = if swim.speed <= swim.wants[0] { traits.gains[2] } else { -traits.gains[2] };
        swim.speed = if gain > 0.0 { (swim.speed + gain * T).min(swim.wants[0]) } else { (swim.speed + gain * T).max(swim.wants[0]) };
        let mut to = [0, 1, 2].map(|axis| at[axis] + ahead[axis] * swim.speed * T);
        to[2] = to[2].min(swim.top);
        self.goes_to(swim, position, to, walls, act);
        let turn = swim.rest_turn + swim.turns[0] * T;
        swim.rest_turn = turn - turn.round();
        self.face(self.facing() + turn.round() as i64);
        swim.pitch = (swim.pitch + swim.turns[1] * T).clamp(-STEEPEST, STEEPEST).max(to[2] - swim.top);
        swim.lies = (swim.lies + swim.lies_by * T).clamp(0.0, LEVEL);
        swim.turns = [steers(swim.turns[0], off[0], swim.wants[1], traits.gains[0]), steers(swim.turns[1], off[1], swim.wants[2], traits.gains[1])];
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_hurt::tests::wounded;
    use std::sync::Arc;

    pub(crate) fn swimmer(variant: usize) -> MonsterBrain {
        let mut brain = wounded(10);
        let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        let clip = moves.clips[0].clone();
        moves.clips.resize(15, clip);
        moves.swims = Some(Arc::new(SwimTraits {
            clips: std::array::from_fn(|index| index as i8),
            patience: 1782,
            speeds: [30.0, 53.0, 20.0],
            yaws: [40.0, 137.0, 40.0, 40.0],
            pitches: [20.0, 68.0, 20.0, 20.0],
            depths: [50.0, 1280.0],
            far: 1920.0,
            round: 1500.0,
            roams: 2000,
            bites_from: 400.0,
            above: 300.0,
            lies: 256.0,
            gains: [8.0, 8.0, 5.0],
            spits: 14,
            springs: 22,
            feels: 12_000,
            jaws: Default::default(),
        }));
        moves.variants = vec![moves.variants[0].clone(); 2];
        (brain.setup.model_flags, brain.setup.variant_index) = (SWIMMER, variant);
        brain
    }

    /// Goes on for `ticks`, with him at `him` if it knows of him. Returns where it is.
    fn lives(brain: &mut MonsterBrain, mut at: [i32; 3], him: Option<[i32; 3]>, water: i32, ticks: usize) -> [i32; 3] {
        let walls = CollisionMesh::default();
        for _ in 0..ticks {
            let mut other = prey(-60000);
            if let Some(him) = him {
                (other.position, other.sight_point) = (him, him);
                brain.remember(Sensed { distance: 1000, local: [0, -1000, 0], senses: SEEN, fresh: false, expires: u64::MAX });
            }
            brain.is_in_water(at, Some(water), None, false);
            let act = brain.think(at, &other, None, &walls);
            at = act.swims.unwrap_or(at);
        }
        at
    }

    #[test]
    fn it_plunges_lies_down_and_stays_under_water() {
        let mut brain = swimmer(1);
        brain.switch(SWIMMING);
        let start = [0, 0, -455];
        lives(&mut brain, start, None, 0, 1);
        assert_eq!((brain.state(), brain.swims()), (SWIMMING, true));
        let mut at = lives(&mut brain, start, None, 0, 60);
        assert!(brain.state() != SWIMMING && brain.swim.as_ref().expect("swims").lies == LEVEL);
        for _ in 0..40 {
            at = lives(&mut brain, at, None, 0, 60);
            assert!(at[2] + 450 <= -50 && brain.swims(), "{at:?}");
        }
        assert!(at != start, "it swims about");
    }

    #[test]
    fn it_swims_after_him_and_bites() {
        let mut brain = swimmer(1);
        brain.switch(2);
        let him = [0, -4000, -3000];
        let at = lives(&mut brain, [0, 0, -3000], Some(him), 0, 60);
        assert!(at[1] < -500 && brain.swim.as_ref().expect("swims").speed > 50.0, "{at:?}");
        let mut bit = false;
        let mut at = at;
        for _ in 0..6000 {
            at = lives(&mut brain, at, Some(him), 0, 1);
            bit |= brain.state() == 6;
        }
        assert!(bit, "it bites him once it is before him");
        assert!(away(at.map(f64::from), him.map(f64::from)) < 4000.0);
    }

    #[test]
    fn a_young_one_spits_at_who_is_out_of_the_water() {
        let spits = |variant: usize| {
            let mut brain = swimmer(variant);
            let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
            moves.variants[variant].combat.as_mut().expect("combat").ranged = Some(0);
            let what = crate::engine::thrown::Missile::Bolt(None);
            moves.ranged = vec![crate::monster_moves::Ranged { speed: 100, farthest: 4000, opens: (0, 1), bone: 3, damage: 0x700, what, once: false, chance: 100, chain: vec![0], leaves: [0, -50, 300] }];
            brain.switch(2);
            let (mut at, mut shots, him) = ([0, 0, -1000], 0, [0, -1000, 500]);
            let mut other = prey(-60000);
            (other.position, other.sight_point) = (him, him);
            for _ in 0..4000 {
                brain.remember(Sensed { distance: 1000, local: [0, -1000, 0], senses: SEEN, fresh: false, expires: u64::MAX });
                brain.is_in_water(at, Some(0), None, false);
                let act = brain.think(at, &other, None, &CollisionMesh::default());
                at = act.swims.unwrap_or(at);
                shots += usize::from(act.shot.is_some_and(|shot| shot.at == him));
            }
            shots
        };
        assert!((1..4).contains(&spits(0)), "it takes its time");
        assert_eq!(spits(1), 0);
    }

    #[test]
    fn a_blow_in_the_water_has_its_own_clip_and_it_goes_on() {
        let mut brain = swimmer(1);
        brain.switch(2);
        let at = lives(&mut brain, [0, 0, -3000], None, 0, 30);
        brain.switch(REELING);
        lives(&mut brain, at, None, 0, 1);
        assert_eq!(brain.swim.as_ref().expect("swims").clip, Some(SMARTS));
        lives(&mut brain, at, None, 0, 400);
        assert!(brain.swims() && [1, 2, WANDERING].contains(&brain.state()), "{}", brain.state());
    }

    #[test]
    fn it_only_leaves_the_water_when_that_goes() {
        let mut brain = swimmer(0);
        brain.switch(2);
        lives(&mut brain, [0, 0, -1000], None, 0, 5);
        assert!(brain.swims());
        brain.is_in_water([0, 0, -1000], Some(-2000), None, false);
        assert!(!brain.swims() && brain.state() == FALLING);
    }

    #[test]
    fn by_day_it_stays_deeper() {
        let mut brain = swimmer(1);
        brain.switch(2);
        brain.is_in_water([0, 0, -3000], Some(0), Some(0.0), false);
        assert_eq!(brain.swim.as_ref().expect("swims").top, -50.0);
        brain.is_in_water([0, 0, -3000], Some(0), Some(1.0), true);
        assert_eq!(brain.swim.as_ref().expect("swims").top, -1280.0);
    }

    #[test]
    fn a_blow_pushes_it_less_in_the_water_and_it_rocks_back() {
        let mut brain = swimmer(1);
        brain.switch(2);
        let at = lives(&mut brain, [0, 0, -3000], None, 0, 30);
        let blow = crate::engine::monster_hurt::Blow { from: [0, -900, -3000], damage: 0, push_distance: 300, push_frames: 10, fire: false };
        assert!(brain.take_blow(at, blow));
        let far: Vec<i32> = (0..20).scan(at, |now, _| {
            *now = lives(&mut brain, *now, None, 0, 1);
            Some(now[1] - at[1])
        }).collect();
        let most = far.iter().copied().max().expect("steps");
        assert!((70..110).contains(&most) && far[19] < most - 20, "{far:?}");
    }

    #[test]
    fn in_the_water_it_feels_him_behind_it_and_the_sun_does_not_reach_it() {
        let mut brain = swimmer(1);
        brain.switch(2);
        let him = prey(9000);
        brain.feels_in_water([0; 3], &him);
        assert!(brain.sensed().is_none(), "on land it does not");
        brain.is_in_water([0, 0, -3000], Some(0), Some(1.0), true);
        brain.feels_in_water([0, 0, -3000], &him);
        assert!(brain.sensed().is_some_and(|record| record.senses == NEAR));
        assert!(brain.is_shaded_by_water());
        brain.is_in_water([0, 0, -1000], Some(0), Some(1.0), true);
        assert!(!brain.is_shaded_by_water(), "near the surface it does");
    }

    #[test]
    fn out_of_the_water_it_says_once_where_its_middle_was() {
        let mut brain = swimmer(1);
        brain.switch(2);
        assert_eq!(brain.is_in_water([0, 0, -3000], Some(0), None, false), None);
        assert_eq!(brain.is_in_water([0, 0, -3000], None, None, false), Some(450));
        assert!(!brain.swims() && brain.state() == FALLING);
        assert_eq!(brain.is_in_water([0, 0, -3000], None, None, false), None);
    }

    #[test]
    fn it_turns_away_from_one_of_its_kind_that_comes_near() {
        let mut brain = swimmer(1);
        brain.switch(2);
        brain.is_in_water([0, 0, -3000], Some(0), None, false);
        let [me, other] = [1, 2].map(|index| LiveId { index, generation: 0 });
        let mut crowded = |x: i32| {
            brain.minds_its_kind(me, [0; 3], &[(me, [0; 3]), (other, [x, 0, 0])]);
            brain.swim.as_ref().expect("swims").crowded
        };
        assert_eq!([900, 600, 500, 550].map(&mut crowded), [false, true, true, false]);
    }

    #[test]
    fn its_body_lies_about_its_middle() {
        let mut brain = swimmer(1);
        brain.switch(2);
        brain.is_in_water([0, 0, -3000], Some(0), None, false);
        brain.face(0);
        if let Some(swim) = &mut brain.swim {
            swim.lies = LEVEL;
        }
        assert_eq!(brain.placed([0, 0, -3000], [0, 0, 450]), [0, 0, -2550]);
        assert_eq!(brain.placed([0, 0, -3000], [0, 0, 1450]), [0, -1000, -2550], "its head goes first");
    }
}
