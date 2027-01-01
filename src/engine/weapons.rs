//! Weapons lying in the world that Raziel picks up and carries
//! (`docs/notes/weapons.md`).

use crate::engine::torchlight::{self, Light};
use crate::engine::live::LiveId;
use crate::engine::monster_fight::Play;
use crate::object;
use crate::pose::{self, PoseMatrix};
use crate::engine::shatter::Splinters;
use crate::engine::player_physics::TIME_MULT_PER_TICK as T;
use crate::player_moves::{Gait, PlayerMoves, TossMoves};

/// The physical-object record: its pointer in the object data, the marker of
/// a physical object and the weapon family.
const TUNING: usize = 0x1C;
const PHYSICAL: u16 = 0xB00B;
const WEAPON_FAMILY: u16 = 0;
/// A type bit: Raziel can pick it up.
pub const LIFTABLE: u16 = 1;
/// A type bit: thrown, it sticks in walls.
const STICKS: u16 = 0x200;
/// A type bit: thrown, it breaks on whatever it meets.
const BREAKS: u16 = 0x1000;
/// His senses engage a liftable weapon, or a human whose soul he can suck,
/// nearer than this, from this far below
/// his feet to this far above them.
pub const REACH: i64 = 0x200;
pub const BELOW: i32 = -0x63;
pub const ABOVE: i32 = 0x280;
/// A monster placed dead (initial behaviour 13) by a weapon has the nearest one
/// within this distance in it.
pub const PLACED_DEAD: u8 = 13;
pub const CORPSE_REACH: i64 = 1000;
/// The class too heavy to run a vampire through, and the bone a weapon that
/// does hangs from.
pub const HEAVY: u8 = 3;
pub const SKEWER_BONE: usize = 3;
/// He runs through a vampire nearer than this, in front of him and from this
/// far below his feet to this far above. They end this far apart.
pub const STAB_REACH: i64 = 960;
pub const STAB_BELOW: i32 = -0xFF;
pub const STAB_ABOVE: i32 = 0x100;
pub const STAB_APART: i64 = 520;
/// The ticks his clip blends in, after which the vampire is taken, and the
/// clip time the staff leaves his hand for the body.
const STAB_BLEND: u32 = 6;
const STAB_IN: i64 = 4500;
/// The same with a burning torch: how far apart they are, the ticks in which
/// he gets there (20 frames) and the clip time the fire takes.
pub const TORCH_APART: i64 = 486;
const TORCH_BLEND: u32 = 40;
const TORCH_IN: i64 = 900;
/// The clip time at which the Soul Reaver tears it.
const REAVER_IN: i64 = 3500;

/// A type bit: it can burn; unlit it strikes with its other damage.
pub const BURNS: u16 = 0x20;
/// The bits of an attack's hand mask, and what each turns on of a held
/// weapon: its right-hand, left-hand and throw segment.
pub const RIGHT: u16 = 1;
pub const LEFT: u16 = 2;
pub const THROWN: u16 = 4;

/// A sphere that strikes, in the weapon's model frame, and the hand bit that
/// turns its segment on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub hands: u16,
    pub bone: usize,
    pub centre: [i32; 3],
    pub radius: i32,
}

/// Places of a weapon at rest, in its model's frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shape {
    /// Its bone [`MIDDLE`], and the one of the segment that flies first.
    pub middle: [i32; 3],
    pub end: [i32; 3],
    /// The bones with a sphere, beside the first bone: with that one they lie on the floor.
    pub feet: Vec<[i32; 3]>,
}

const MIDDLE: usize = 2;

/// A weapon's record (`PhysObWeaponProperties`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Weapon {
    /// The type bits (`+0x06`).
    pub kind: u16,
    /// Its damage and its other damage (`+0x08`, `+0x0C`).
    pub damage: i64,
    pub alt_damage: i64,
    /// 1 a staff or spear, 2 a torch or other one-hand weapon, 3 something
    /// heavy (`+0x14`).
    pub class: u8,
    /// How far a throw pushes what it hits, and in how many frames
    /// (`+0x10`, `+0x12`).
    pub push: [i64; 2],
    /// It burns. One that carries a light (`+0x18`) starts so: a torch.
    pub lit: bool,
    /// The light it can throw, and how much of it, of 4096. It throws none until
    /// Raziel takes it.
    pub light: Option<Light>,
    pub glow: i32,
    /// The segments of its throw, left-hand and right-hand spheres
    /// (`+0x15`..`+0x17`).
    pub segments: [i8; 3],
    /// How it breaks when it is thrown (`+0x20`), if it does.
    pub splinters: Option<Splinters>,
    /// Its bone [`GRIP`] at rest: the point that is in his hand.
    pub grip: [i32; 3],
    pub shape: Shape,
    /// Its striking spheres, once its model is read, seen from the grip.
    pub edges: Vec<Edge>,
}

impl Weapon {
    /// It can run a vampire through: neither heavy nor a thing that burns.
    pub fn pierces(&self) -> bool {
        self.class != HEAVY && self.kind & BURNS == 0
    }

    /// A torch that burns sets fire to a vampire.
    pub fn sets_fire(&self) -> bool {
        self.class != HEAVY && self.kind & BURNS != 0 && self.lit
    }

    /// One tick of its light: it grows while the torch burns and shrinks when it
    /// goes out.
    pub fn smoulder(&mut self) {
        self.glow = match self.lit {
            true if self.glow > 0 => (self.glow + torchlight::FADE).min(0x1000),
            true => 0,
            false => (self.glow - torchlight::FADE).max(0),
        };
    }

    /// A torch that burns.
    pub fn burns(&self) -> bool {
        self.kind & BURNS != 0 && self.lit
    }

    /// A torch that went out.
    pub fn spent(&self) -> bool {
        self.kind & BURNS != 0 && !self.lit
    }

    /// A light torch that went out: it still looks like a try, and always fails.
    pub fn spent_torch(&self) -> bool {
        self.class != HEAVY && self.spent()
    }

    /// A staff: thrown, it stays in a wall or in a body.
    pub fn sticks(&self) -> bool {
        self.kind & STICKS != 0
    }

    /// It lies on its side; the heavy ones stand.
    pub fn lies(&self) -> bool {
        self.class != HEAVY
    }

    pub fn liftable(&self) -> bool {
        self.kind & LIFTABLE != 0
    }

    /// Fill in the striking spheres from the model: each sphere of a segment
    /// the record names, moved to the segment's place at rest.
    pub fn with_edges(mut self, model: &object::ObjectModel, spheres: &[object::Sphere]) -> Self {
        self.grip = grip(model);
        let [thrown, left, right] = self.segments;
        let rest = |bone: usize| object::bone_rest_position(model, bone).unwrap_or_default();
        let bones: std::collections::BTreeSet<usize> = spheres.iter().map(|sphere| sphere.bone).filter(|&bone| bone != 0).collect();
        self.shape = Shape { middle: rest(MIDDLE), end: usize::try_from(thrown).map_or([0; 3], rest), feet: bones.into_iter().map(rest).collect() };
        for sphere in spheres.iter().filter(|sphere| sphere.id == object::STRIKES) {
            let hands = [(right, RIGHT), (left, LEFT), (thrown, THROWN)]
                .iter()
                .filter(|&&(segment, _)| usize::try_from(segment).is_ok_and(|segment| segment == sphere.bone))
                .fold(0, |hands, &(_, bit)| hands | bit);
            if hands == 0 {
                continue;
            }
            let rest = object::bone_rest_position(model, sphere.bone).unwrap_or_default();
            let centre = [0, 1, 2].map(|axis| rest[axis] + sphere.centre[axis] - self.grip[axis]);
            self.edges.push(Edge { hands, bone: sphere.bone, centre, radius: sphere.radius });
        }
        self
    }

    /// The attack combo with it in hand: the bare-hand one plus 1, 2 or 4 for
    /// class 1, 2 or 3.
    pub fn combo(&self, bare: usize) -> usize {
        bare + match self.class {
            1 => 1,
            2 => 2,
            3 => 4,
            _ => 0,
        }
    }

    /// The damage of a blow with it: its damage (the other one while a
    /// burning weapon is unlit) scaled by the attack's (`0x1000` = 1).
    pub fn damage(&self, attack: i64) -> i64 {
        let own = if self.kind & BURNS != 0 && !self.lit { self.alt_damage } else { self.damage };
        own * attack >> 12
    }
}

/// The bone that what hangs from another object hangs by.
const GRIP: usize = 3;

/// The point of an object that is in the hand that holds it.
pub fn grip(model: &object::ObjectModel) -> [i32; 3] {
    object::bone_rest_position(model, GRIP).unwrap_or_default()
}

/// Read the weapon record of an object, if it is a weapon.
pub fn weapon_of(bytes: &[u8]) -> Option<Weapon> {
    weapon_in(object::object_view(bytes)?.0)
}

fn weapon_in(data: &[u8]) -> Option<Weapon> {
    let at = record_of(data, WEAPON_FAMILY)?;
    read_weapon(data, half(data, at + 6)?, at + 8)
}

/// The weapon of the fixture at `at`, once it is out of its wall: its type
/// (`+0x18`) and, behind a pointer (`+0x28`), the rest of a weapon's record.
pub fn stuck_weapon(data: &[u8], at: usize) -> Option<Weapon> {
    read_weapon(data, half(data, at + 0x18)?, word(data, at + 0x28).filter(|&rest| rest != 0)? as usize)
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn half(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

/// The record of a physical object of this family.
fn record_of(data: &[u8], family: u16) -> Option<usize> {
    let at = word(data, TUNING)? as usize;
    (at != 0 && half(data, at + 4)? == PHYSICAL && half(data, at + 2)? == family).then_some(at)
}

/// A weapon of type `kind` from the part of its record after the type.
fn read_weapon(data: &[u8], kind: u16, at: usize) -> Option<Weapon> {
    let light = word(data, at + 0x10).filter(|&light| light != 0);
    Some(Weapon {
        kind,
        damage: i64::from(word(data, at)? as i32),
        alt_damage: i64::from(word(data, at + 4)? as i32),
        class: *data.get(at + 0xC)?,
        push: [i64::from(half(data, at + 8)? as i16), i64::from(*data.get(at + 0xA)?)],
        lit: light.is_some(),
        light: light.and_then(|light| Light::read(data, light as usize)),
        glow: 0,
        segments: [0xD, 0xE, 0xF].map(|field| data.get(at + field).map_or(-1, |&byte| byte as i8)),
        splinters: word(data, at + 0x18).filter(|&splinters| splinters != 0 && kind & BREAKS != 0).and_then(|splinters| Splinters::read(data, splinters as usize)),
        grip: [0; 3],
        shape: Shape::default(),
        edges: Vec::new(),
    })
}

/// What his hands do with a weapon that lies or goes to the floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hands {
    Take,
    /// He is crouched, and stays so.
    Lay,
    /// He was walking crouched. He stops, and stands up with it.
    Put,
}

/// His pick-up or put-down: the clip of the weapon's class.
#[derive(Debug, Clone, PartialEq)]
pub struct Lift {
    pub play: Play,
    pub gait: Gait,
    /// The weapon leaves his hand at the end, unless he takes it.
    pub hands: Hands,
}

impl Lift {
    /// The clip for a weapon of `class`, if he has one.
    pub fn start(moves: &PlayerMoves, class: u8, hands: Hands, serial: u64) -> Option<Self> {
        let class = usize::from(class);
        let gait = match hands {
            Hands::Take => moves.lifts.get(class),
            // Any class past the third takes the last row.
            Hands::Lay => moves.lays.get(class.min(4)),
            Hands::Put => moves.drops.get(class),
        };
        let gait = gait?.clone()?;
        Some(Self { play: Play::new(gait.clips[1], &gait.motion, false, serial), gait, hands })
    }

    /// One tick; `true` once the clip is over.
    pub fn tick(&mut self) -> bool {
        self.play.advance(&self.gait.motion);
        self.play.ended
    }
}

/// What he finishes one with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Means {
    Staff,
    /// A burning torch.
    Torch,
    /// The Soul Reaver (`docs/notes/soul-reaver.md` §5).
    Reaver,
}

impl Means {
    /// How far from it he ends up.
    pub fn apart(self) -> i64 {
        if self == Self::Staff { STAB_APART } else { TORCH_APART }
    }
}

/// Raziel running a vampire through.
#[derive(Debug, Clone, PartialEq)]
pub struct Stab {
    pub play: Play,
    pub monster: LiveId,
    /// Where he starts and where he ends up while his clip blends in.
    pub path: [[i32; 3]; 2],
    pub means: Means,
    /// The monster was well: nothing comes of it.
    pub fails: bool,
    ticks: u32,
}

/// What happens in one tick of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StabTick {
    pub at: [i32; 3],
    /// The vampire is taken; the staff goes in, the fire takes or the Soul Reaver
    /// tears it; his clip is over.
    pub takes: bool,
    pub goes_in: bool,
    pub over: bool,
}

impl Stab {
    pub fn start(gait: &Gait, monster: LiveId, path: [[i32; 3]; 2], means: Means, serial: u64) -> Self {
        Self { play: Play::new(gait.clips[0], &gait.motion, false, serial), monster, path, means, fails: false, ticks: 0 }
    }

    /// Both are in another unit now, `shift` away, where the monster is `now`.
    pub fn travels(&mut self, shift: [i32; 3], now: LiveId) {
        self.monster = now;
        self.path = self.path.map(|at| [0, 1, 2].map(|axis| at[axis] + shift[axis]));
    }

    /// A try at a monster that is well.
    pub fn failing(self) -> Self {
        Self { fails: true, ..self }
    }

    pub fn tick(&mut self, gait: &Gait) -> StabTick {
        let before = self.play.time();
        self.play.advance(&gait.motion);
        self.ticks += 1;
        let [from, to] = self.path;
        let (blend, sinks) = match self.means {
            Means::Staff => (STAB_BLEND, STAB_IN),
            Means::Torch => (TORCH_BLEND, TORCH_IN),
            Means::Reaver => (TORCH_BLEND, REAVER_IN),
        };
        let part = self.ticks.min(blend) as i32;
        StabTick {
            at: [0, 1, 2].map(|axis| from[axis] + (to[axis] - from[axis]) * part / blend as i32),
            takes: !self.fails && self.means == Means::Staff && self.ticks == STAB_BLEND,
            goes_in: !self.fails && before < sinks && self.play.time() >= sinks,
            over: self.play.ended,
        }
    }
}

/// A throw finds a monster farther than this, this much at most to each side
/// and up or down.
pub const AIM_FROM: i64 = 640;
pub const AIM_ARC: i64 = 0x2AA;
/// A thrown weapon is gone after this many ticks (150 frames) in the air.
const FLIGHT_TICKS: u32 = 300;
/// A face is a wall for a staff while its normal's height is under this part
/// of 4096.
pub const STEEP: i64 = 0xB50;
/// What a dropped weapon gains each frame.
const FALL: i64 = -10;

/// Raziel aiming a weapon, then throwing it.
#[derive(Debug, Clone, PartialEq)]
pub struct Toss {
    pub play: Play,
    pub stage: TossStage,
    /// The moves of the weapon's class.
    pub moves: std::sync::Arc<TossMoves>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TossStage {
    Lift,
    Aim,
    Throw,
}

impl Toss {
    pub fn start(moves: TossMoves, serial: u64) -> Self {
        let stage = if moves.lift.is_some() { TossStage::Lift } else { TossStage::Aim };
        let gait = moves.lift.as_ref().unwrap_or(&moves.aim);
        Self { play: Play::new(gait.clips[0], &gait.motion, false, serial), stage, moves: std::sync::Arc::new(moves) }
    }

    pub fn gait(&self) -> &Gait {
        match self.stage {
            TossStage::Lift => self.moves.lift.as_ref().unwrap_or(&self.moves.aim),
            TossStage::Aim => &self.moves.aim,
            TossStage::Throw => &self.moves.throw,
        }
    }

    fn enter(&mut self, stage: TossStage) {
        self.stage = stage;
        self.play = Play::new(self.gait().clips[0], &self.gait().motion, false, self.play.serial() + 1);
    }

    /// One tick with the button still `held` or not: whether the weapon
    /// leaves his hand now, and whether he is done.
    pub fn tick(&mut self, held: bool) -> (bool, bool) {
        if self.stage == TossStage::Lift && self.play.ended {
            self.enter(TossStage::Aim);
        }
        if self.stage == TossStage::Aim && !held {
            self.enter(TossStage::Throw);
        }
        // One may leave as the clip begins.
        let before = if self.play.time() == 0 { -1 } else { self.play.time() };
        let moves = std::sync::Arc::clone(&self.moves);
        self.play.advance(match self.stage {
            TossStage::Lift => &moves.lift.as_ref().unwrap_or(&moves.aim).motion,
            TossStage::Aim => &moves.aim.motion,
            TossStage::Throw => &moves.throw.motion,
        });
        let throwing = self.stage == TossStage::Throw;
        let leaves = throwing && before < moves.release && (self.play.time() >= moves.release || self.play.ended);
        (leaves, throwing && self.play.ended)
    }
}

/// A weapon in the air.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Missile {
    /// Per 1/30 s frame, in 1/4096 units.
    velocity: [i64; 3],
    rest: [i64; 3],
    /// It hit something, or was let go: it only falls.
    pub falls: bool,
    /// What it gains each frame as it falls.
    pull: i64,
    /// It points the way that it falls.
    pub turns: bool,
    /// It is on the floor and turns to lie on it, for this many ticks more.
    lies_in: Option<u32>,
    age: u32,
}

/// A weapon on the floor turns for 10 frames at most, and so far in a tick.
const SETTLES: u32 = 20;
const TILT: f64 = 100.0;

impl Missile {
    /// Thrown from `from` at `speed`: at `target` if there is one, else
    /// level along `facing`. Nothing pulls it down.
    pub fn thrown(from: [i32; 3], facing: i64, target: Option<[i32; 3]>, speed: i64) -> Self {
        let gap = target.map_or([0.0; 3], |target| [0, 1, 2].map(|axis| f64::from(target[axis] - from[axis])));
        let across = gap[0].hypot(gap[1]);
        let ahead = if across < 1.0 {
            let radians = facing as f64 * std::f64::consts::TAU / 4096.0;
            [radians.cos(), radians.sin(), 0.0]
        } else {
            gap.map(|part| part / across)
        };
        Self { velocity: ahead.map(|part| (part * speed as f64 * 4096.0).round() as i64), rest: [0; 3], falls: false, pull: FALL, turns: false, lies_in: None, age: 0 }
    }

    /// Thrown the way that he looks.
    pub fn aimed(way: [f64; 3], speed: i64) -> Self {
        Self { velocity: way.map(|part| (part * speed as f64 * 4096.0).round() as i64), rest: [0; 3], falls: false, pull: FALL, turns: false, lies_in: None, age: 0 }
    }

    /// It leaves something that looks along `facing`, 0 along `-y`: so fast
    /// ahead and up in a frame, and then it falls, this much faster each frame.
    pub fn tossed(facing: i64, [ahead, up, pull]: [i64; 3]) -> Self {
        let [x, y] = crate::engine::perception::turned([0, -(ahead as i32), 0], facing);
        Self { velocity: [x, y, up << 12], pull, turns: true, ..Self::dropped() }
    }

    pub fn dropped() -> Self {
        Self { velocity: [0; 3], rest: [0; 3], falls: true, pull: FALL, turns: false, lies_in: None, age: 0 }
    }

    pub fn landed() -> Self {
        Self { lies_in: Some(SETTLES), ..Self::dropped() }
    }

    /// It has reached the floor.
    pub fn is_down(&self) -> bool {
        self.lies_in.is_some()
    }

    /// One tick more on the floor. Returns whether it has turned for long enough.
    pub fn settled(&mut self) -> bool {
        self.lies_in = self.lies_in.map(|left| left.saturating_sub(1));
        self.lies_in == Some(0)
    }

    /// The angles of a thing that looks where it flies.
    pub fn looks(&self) -> [i16; 3] {
        let [x, y, z] = self.velocity.map(|part| part as f64);
        let turn = |up: f64, across: f64| (up.atan2(across) / std::f64::consts::TAU * 4096.0).round() as i16;
        [-turn(z, x.hypot(y)), 0, turn(y, x) + 0x400]
    }

    /// The axis that it goes along, unless it goes too far across both.
    pub fn way(&self) -> Option<[i32; 2]> {
        let [x, y] = [self.velocity[0], self.velocity[1]];
        let (long, short) = (x.abs().max(y.abs()), x.abs().min(y.abs()));
        (long / 2 > short).then(|| if x.abs() > y.abs() { [x.signum() as i32, 0] } else { [0, y.signum() as i32] })
    }

    /// One tick: its travel, or `None` once its time in the air is over.
    pub fn step(&mut self) -> Option<[i32; 3]> {
        self.age += 1;
        if self.age > FLIGHT_TICKS {
            return None;
        }
        let gained = if self.falls { self.pull * T } else { 0 };
        let travel = [0, 1, 2].map(|axis| {
            let extra = if axis == 2 { gained * T / 8192 } else { 0 };
            let total = self.velocity[axis] * T / 4096 + extra + self.rest[axis];
            self.rest[axis] = total.rem_euclid(4096);
            total.div_euclid(4096) as i32
        });
        self.velocity[2] += gained;
        Some(travel)
    }
}

/// The angles of a staff lying on the floor along `facing`.
pub fn lying(facing: i64) -> [i16; 3] {
    pose::placed_angles(pose::rotation_from_binary_angles(0x400 as f32, 0.0, (facing + 0x400) as f32))
}

/// A point of a weapon turned by its angles.
pub fn turned_point(at: [i32; 3], rotation: [i16; 3], point: [i32; 3]) -> [i32; 3] {
    let turn = pose::placed_turn(rotation);
    [0, 1, 2].map(|row| at[row] + (0..3).map(|axis| turn[row][axis] * point[axis] as f32).sum::<f32>().round() as i32)
}

/// The turn about what is across two ways, from one toward the other, `most` at once.
fn turn_between(from: [f64; 3], to: [f64; 3], most: f64) -> pose::Mat3 {
    let size = |way: [f64; 3]| way.iter().map(|part| part * part).sum::<f64>().sqrt();
    let [a, b] = [from, to].map(|way| way.map(|part| part / size(way).max(1e-9)));
    let cross = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let sin = size(cross);
    let angle = sin.atan2((0..3).map(|axis| a[axis] * b[axis]).sum()).min(most * std::f64::consts::TAU / 4096.0);
    let axis = if sin < 1e-9 { [0.0; 3] } else { cross.map(|part| part / sin) };
    let (sin, cos) = if sin < 1e-9 { (0.0, 1.0) } else { angle.sin_cos() };
    let [x, y, z] = axis;
    let skew = [[0.0, -z, y], [z, 0.0, -x], [-y, x, 0.0]];
    [0, 1, 2].map(|row| [0, 1, 2].map(|col| (f64::from(u8::from(row == col)) * cos + skew[row][col] * sin + axis[row] * axis[col] * (1.0 - cos)) as f32))
}

/// The angles of a weapon whose ends are `from` each other, one tick nearer to `to`.
pub fn turned_toward(rotation: [i16; 3], from: [i32; 3], to: [i32; 3]) -> [i16; 3] {
    pose::placed_angles(pose::mat3_mul(turn_between(from.map(f64::from), to.map(f64::from), TILT), pose::placed_turn(rotation)))
}

/// The same with its `middle` right above its foot, but for so little that it knows
/// which way to tip.
pub fn stood_up(rotation: [i16; 3], middle: [i32; 3]) -> [i16; 3] {
    let from = turned_point([0; 3], rotation, middle).map(f64::from);
    pose::placed_angles(pose::mat3_mul(turn_between(from, [10.0, 0.0, 4096.0], 2048.0), pose::placed_turn(rotation)))
}

/// Where a weapon is whose `grip` is at `hand`.
pub fn hung(hand: [i32; 3], rotation: [i16; 3], grip: [i32; 3]) -> ([i32; 3], [i16; 3]) {
    (turned_point(hand, rotation, grip.map(|part| -part)), rotation)
}

/// Bone 49's matrix from its whole numbers (`TossMoves::hand`).
pub fn hand_matrix(rows: &[[i32; 4]; 3]) -> PoseMatrix {
    PoseMatrix {
        rotation: rows.map(|row| [row[0], row[1], row[2]].map(|value| value as f32 / 4096.0)),
        translation: rows.map(|row| row[3] as f32),
        ..PoseMatrix::identity()
    }
}

/// Where a weapon in his hand is: his hand node at rest, turned with his
/// model (which looks along -y while his angle 0 is +x).
pub fn in_hand(feet: [i32; 3], facing: i64, hand: [i32; 3]) -> [i32; 3] {
    let radians = (facing + 0x400) as f64 * std::f64::consts::TAU / 4096.0;
    let (sin, cos) = radians.sin_cos();
    let [x, y, z] = hand.map(f64::from);
    [feet[0] + (x * cos - y * sin).round() as i32, feet[1] + (x * sin + y * cos).round() as i32, feet[2] + z as i32]
}

/// Where a weapon hanging from a bone is drawn, and its angles: its `grip` in
/// the bone's place and turned as it is, with the body at `at` turned by `yaw`.
pub fn grasped(at: [i32; 3], yaw: f32, bone: &PoseMatrix, grip: [i32; 3]) -> ([i32; 3], [i16; 3]) {
    let stand = PoseMatrix {
        rotation: pose::rotation_from_binary_angles(0.0, 0.0, yaw),
        translation: at.map(|axis| axis as f32),
        ..PoseMatrix::identity()
    };
    let back = PoseMatrix { translation: grip.map(|axis| -axis as f32), ..PoseMatrix::identity() };
    let there = stand.then(bone).then(&back);
    (there.translation.map(|axis| axis.round() as i32), pose::placed_angles(there.rotation))
}

/// Where a body he holds is drawn, and its angles: its bone 3 in his hand and
/// its bone 2 turned as the hand is (`docs/notes/vampire-grab.md` §2).
pub fn clutched(at: [i32; 3], yaw: f32, hand: &PoseMatrix, body: &[PoseMatrix]) -> Option<([i32; 3], [i16; 3])> {
    let stand = PoseMatrix {
        rotation: pose::rotation_from_binary_angles(0.0, 0.0, yaw),
        translation: at.map(|axis| axis as f32),
        ..PoseMatrix::identity()
    };
    let there = stand.then(hand);
    let back = crate::monster_moves::hung_from(body)?.map(|axis| -axis);
    let place = there.then(&PoseMatrix { translation: back, ..PoseMatrix::identity() });
    let straight = [0, 1, 2].map(|row| [0, 1, 2].map(|column| body[2].rotation[column][row]));
    Some((place.translation.map(|axis| axis.round() as i32), pose::placed_angles(pose::mat3_mul(there.rotation, straight))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_in_his_hand_turns_with_it_and_hangs_by_its_bone_3() {
        let node = |angles: [f32; 3], translation: [f32; 3]| PoseMatrix {
            rotation: pose::rotation_from_binary_angles(angles[0], angles[1], angles[2]),
            translation,
            ..PoseMatrix::identity()
        };
        let hand = node([300.0, 900.0, 200.0], [40.0, -250.0, 700.0]);
        let body = [PoseMatrix::identity(), PoseMatrix::identity(), node([100.0, 50.0, 700.0], [0.0, 10.0, 400.0]), node([0.0; 3], [5.0, 30.0, 650.0])];
        let (at, turn) = clutched([1000, 2000, 30], 512.0, &hand, &body).expect("bones");
        let stand = node([0.0, 0.0, 512.0], [1000.0, 2000.0, 30.0]).then(&hand);
        let near = |a: [i32; 3], b: [f32; 3]| (0..3).all(|axis| (a[axis] as f32 - b[axis]).abs() < 3.0);
        assert!(near(turned_point(at, turn, [5, 30, 650]), stand.translation));
        let turned = pose::mat3_mul(pose::placed_turn(turn), body[2].rotation);
        assert!((0..9).all(|cell| (turned[cell / 3][cell % 3] - stand.rotation[cell / 3][cell % 3]).abs() < 0.01), "{turned:?}");
        // The game's own place for it is the same.
        let point = crate::monster_moves::hung_from(&body).expect("bones").map(|axis| -axis);
        let hung = hand.then(&node([0.0; 3], point)).translation.map(|axis| axis.round() as i32);
        assert!(near(in_hand([1000, 2000, 30], 512 - 0x400, hung), at.map(|axis| axis as f32)));
        assert!(clutched([0; 3], 0.0, &hand, &body[..3]).is_none());
    }

    #[test]
    fn only_a_physical_object_of_the_weapon_family_is_a_weapon() {
        let mut data = vec![0u8; 0x60];
        data[TUNING..TUNING + 4].copy_from_slice(&0x30u32.to_le_bytes());
        let record = [0xE5, 0x2F, 0, 0, 0x0B, 0xB0, 0x01, 0x02, 0, 0x20, 0, 0, 0, 0x10, 0, 0, 0xC8, 0, 4, 0, 1, 0, 0, 2];
        data[0x30..0x30 + record.len()].copy_from_slice(&record);
        let weapon = weapon_in(&data).expect("a staff");
        assert_eq!((weapon.kind, weapon.damage, weapon.class, weapon.lit), (0x201, 0x2000, 1, false));
        assert!(weapon.liftable());
        data[0x32] = 3;
        assert_eq!(weapon_in(&data), None, "family 3 is an interactive object");
    }

    #[test]
    fn a_weapon_picks_its_combo_and_damage() {
        let staff = Weapon { kind: 0x201, damage: 0x2000, alt_damage: 0x1000, class: 1, push: [200, 4], lit: false, light: None, glow: 0, segments: [0, 0, 2], splinters: None, grip: [0; 3], shape: Default::default(), edges: Vec::new() };
        assert_eq!((staff.combo(0), staff.combo(10)), (1, 11));
        assert_eq!(staff.damage(0x9C4), 0x1388);
        let torch = Weapon { kind: 0x21, class: 2, ..staff.clone() };
        assert_eq!((torch.combo(0), torch.damage(0x1000)), (2, 0x1000), "an unlit torch strikes with its other damage");
        assert_eq!((torch.sets_fire(), torch.spent()), (false, true));
        let burning = Weapon { lit: true, ..torch };
        assert_eq!((burning.sets_fire(), burning.damage(0x1000)), (true, 0x2000));
        let urn = Weapon { class: 3, ..staff };
        assert_eq!(urn.combo(10), 14);
    }

    #[test]
    fn a_held_weapon_takes_the_place_and_turn_of_the_hand() {
        let tilt = pose::rotation_from_binary_angles(0x200 as f32, 0.0, 0.0);
        let hand = PoseMatrix { rotation: tilt, translation: [0.0, -50.0, 30.0], ..PoseMatrix::identity() };
        let (at, turn) = grasped([100, 0, 0], 1024.0, &hand, [0; 3]);
        // Turned a quarter, what leaned about x leans about y.
        assert_eq!((at, turn), ([150, 0, 30], [0, 0x200, 0x400]));
        // Its grip is in the hand, not its foot.
        let (foot, _) = grasped([100, 0, 0], 1024.0, &hand, [0, 0, 100]);
        assert_eq!(turned_point(foot, turn, [0, 0, 100]), at);
    }

    #[test]
    fn a_throw_flies_straight_at_its_target_and_a_dropped_one_falls() {
        let fly = |mut missile: Missile, ticks: u32| (0..ticks).try_fold([0i32; 3], |at, _| missile.step().map(|step| [0, 1, 2].map(|axis| at[axis] + step[axis])));
        let level = Missile::thrown([0; 3], 0x400, None, 344);
        assert_eq!(fly(level, 10), Some([0, 1720, 0]), "344 a frame");
        let way = |facing| Missile::thrown([0; 3], facing, None, 344).way();
        assert_eq!([way(0), way(3072), way(2048 + 250), way(512)], [Some([1, 0]), Some([0, -1]), Some([-1, 0]), None]);
        let aimed = Missile::thrown([0; 3], 0, Some([0, -3440, 344]), 344);
        assert!(matches!(fly(aimed, 20), Some([0, -3440..=-3438, 342..=344])));
        assert_eq!(fly(aimed, 301), None, "gone after five seconds");
        assert!(matches!(fly(Missile::dropped(), 60), Some([0, 0, -4600..=-4400])));
    }

    #[test]
    fn a_staff_on_the_floor_lies_along_its_facing() {
        assert_eq!(turned_point([0; 3], lying(0), [0, 0, 100]), [100, 0, 0]);
        assert_eq!(turned_point([0; 3], lying(0x400), [0, 0, 100]), [0, 100, 0]);
    }

    #[test]
    fn the_hand_turns_with_him() {
        // Facing +x his model is turned a quarter: its -y points along +x.
        assert_eq!(in_hand([100, 0, 0], 0, [0, -50, 30]), [150, 0, 30]);
        assert_eq!(in_hand([0; 3], 0x400, [0, -50, 0]), [0, 50, 0]);
    }
}
