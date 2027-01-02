//! Zephon, who cannot leave his nest, and his four legs, which are monsters of
//! their own (`docs/notes/zephon.md`): what the function tables of their two
//! kinds do instead of the common states of [`MonsterBrain`].

use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::{MonsterAct, chance};
use crate::engine::monster_hurt::{DEAD, DYING, Blow, REELING};
use crate::engine::perception::{self, Prey, Sensed};
use crate::engine::player_physics::{TIME_MULT_PER_TICK, approach};
use crate::engine::realm::{Plane, Realm};
use crate::monster_moves::MonsterClip;
use crate::object::{ObjectModel, STRIKES};
use crate::sra::SraAnimation;

/// The model flags of his kind and of that of his legs.
pub const BODY: u32 = 0x10102;
pub const LEG: u32 = 0x410002;
pub const NAME: &str = "walboss";
/// The names of the egg that he lays and of the sting that comes out of the floor.
pub const EGG: &str = "walbose";
pub const STING: &str = "walbosc";
/// The fire that lights an egg near it.
pub const FIRE: &str = "walfire";
/// The texture attribute of the faces that the sting comes out of.
pub const TEXTURE_STINGS: u16 = 0x100;

const STANDING: i32 = 2;
const ATTACKING: i32 = 6;
const FIGHTING: i32 = 13;
const NOTICING: i32 = 25;

/// What the two kinds understand (`0x1000017`).
pub mod said {
    /// Of the body: to die, to lay an egg, that a fire burnt it, that it lost a leg.
    pub const DIE: i32 = 0;
    pub const LAY: i32 = 1;
    pub const BURNT: i32 = 2;
    pub const MAIMED: i32 = 3;
    /// Of a leg: to draw back, and to go on.
    pub const DRAW_BACK: i32 = 1;
    pub const GO_ON: i32 = 2;
}

/// The actions of both that this file asks for.
const IDLE: usize = 2;
const READY: usize = 10;
const NOTICES: usize = 0x1D;

/// The places in [`BodyTraits::clips`].
const LAYS: usize = 0;
const LAYS_ON: usize = 1;
const HURT: usize = 2;
const HURT_LAST: usize = 3;
/// How long he suffers for a leg, in ms.
const MAIMED_MS: i64 = 1485;
pub(super) const TURN: i64 = 0x1000;
const HALF: i64 = 0x800;
/// How wide Raziel is for a blow of theirs.
const GIRTH: i64 = 100;

/// So many counts of 33 ms, in ticks.
pub fn span(count: i64) -> u64 {
    milliseconds(count * 33)
}

pub fn milliseconds(ms: i64) -> u64 {
    ms.max(0) as u64 * 60 / 1000
}

pub(super) fn wrapped(angle: i64) -> i64 {
    let angle = angle & (TURN - 1);
    if angle > HALF { angle - TURN } else { angle }
}

/// The distance the original estimates between two points.
pub fn far(from: [i32; 3], to: [i32; 3]) -> i64 {
    let mut parts = [0, 1, 2].map(|axis| (i64::from(from[axis]) - i64::from(to[axis])).abs());
    parts.sort_unstable();
    (parts[2] * 30 + parts[1] * 12 + parts[0] * 9) / 32
}

/// A sphere of a body, or one of its bones, at every key of each of its clips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Point {
    pub bone: usize,
    pub strikes: bool,
    pub radius: i32,
    /// It goes with the bone that bends.
    bends: bool,
    keys: Vec<Vec<[i32; 3]>>,
}

/// Where the parts of a body that matter are as it moves.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Posed {
    pub points: Vec<Point>,
    /// The bone that bends, by itself.
    pivot: Vec<Vec<[i32; 3]>>,
}

impl Posed {
    /// The spheres of `model` in each of `clips`, and the bone `also`.
    /// `bends` is the bone that turns with all that hangs from it.
    pub fn read(bytes: &[u8], model: &ObjectModel, animation: &SraAnimation, clips: &[Option<usize>], bends: usize, also: Option<usize>) -> Self {
        let keys: Vec<_> = clips.iter().map(|clip| clip.and_then(|clip| crate::player_moves::bone_keys(model, animation, clip, None)).unwrap_or_default()).collect();
        let path = |bone: usize, centre: [i32; 3]| -> Vec<Vec<[i32; 3]>> {
            let at = |bones: &Vec<crate::pose::PoseMatrix>| {
                bones.get(bone).map_or([0; 3], |bone| {
                    [0, 1, 2].map(|row| (bone.translation[row] + (0..3).map(|axis| bone.rotation[row][axis] * centre[axis] as f32).sum::<f32>()).round() as i32)
                })
            };
            keys.iter().map(|keys| keys.iter().map(at).collect()).collect()
        };
        let hangs = |mut bone: usize| {
            for _ in 0..model.bones.len() {
                if bone == bends {
                    return true;
                }
                match model.bones.get(bone).map(|bone| usize::from(bone.parent)) {
                    Some(parent) if parent != bone => bone = parent,
                    _ => return false,
                }
            }
            false
        };
        let spheres = crate::object::spheres(bytes).into_iter().map(|sphere| (sphere.bone, sphere.id == STRIKES, sphere.centre, sphere.radius));
        let points = spheres.chain(also.map(|bone| (bone, false, [0; 3], 0)));
        let points = points.map(|(bone, strikes, centre, radius)| Point { bone, strikes, radius, bends: hangs(bone), keys: path(bone, centre) }).collect();
        Self { points, pivot: path(bends, [0; 3]) }
    }

    pub(super) fn along(keys: &[Vec<[i32; 3]>], anim: usize, clip: &MonsterClip, time: i64) -> [i32; 3] {
        let Some((keys, last)) = keys.get(anim).and_then(|keys| Some((keys, keys.len().checked_sub(1)?))) else { return [0; 3] };
        let (key, step) = (usize::try_from(time / clip.key_time.max(1)).unwrap_or(0).min(last), clip.key_time.max(1));
        let (from, to) = (keys[key], keys[(key + 1).min(last)]);
        let part = (time - key as i64 * step).clamp(0, step);
        [0, 1, 2].map(|axis| (i64::from(from[axis]) + i64::from(to[axis] - from[axis]) * part / step) as i32)
    }

    /// Where one of the points is in the frame of the body, which is bent
    /// `about` one of its axes by an angle.
    pub fn at(&self, point: &Point, anim: usize, clip: &MonsterClip, time: i64, (about, angle): (usize, i64)) -> [i32; 3] {
        let at = Self::along(&point.keys, anim, clip, time);
        if !point.bends || angle == 0 {
            return at;
        }
        let pivot = Self::along(&self.pivot, anim, clip, time);
        let (sin, cos) = (angle as f64 / TURN as f64 * std::f64::consts::TAU).sin_cos();
        let (one, other) = ((about + 1) % 3, (about + 2) % 3);
        let off = [0, 1, 2].map(|axis| f64::from(at[axis] - pivot[axis]));
        let mut bent = at;
        bent[one] = pivot[one] + (off[one] * cos - off[other] * sin).round() as i32;
        bent[other] = pivot[other] + (off[one] * sin + off[other] * cos).round() as i32;
        bent
    }
}

/// The attack fits a victim this much farther than its own distance, at most
/// and at least, with this much health left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub most: i64,
    pub least: i64,
    pub health: i64,
}

/// What his model says about the fight. Times are in counts of 33 ms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyTraits {
    /// The bone the egg hangs from, and the frames it comes out and falls.
    pub egg_bone: usize,
    pub egg_out: i64,
    pub egg_falls: i64,
    /// The fires that kill him.
    pub lives: i32,
    /// How far the body above the bone `bends` turns, and how long he burns.
    pub side: i64,
    pub burns: i64,
    pub bends: usize,
    /// The time between two stings, and that from when one aims to when it comes.
    pub sting_every: i64,
    pub sting_after: i64,
    pub egg: EggTraits,
    /// With his victim within this of ahead he uses the first `ahead` attacks,
    /// and beyond it the others.
    pub narrow: i64,
    pub ahead: usize,
    pub windows: Vec<Window>,
    pub clips: [i8; 6],
    pub posed: Posed,
}

/// The life of an egg: it lies, hatches and holds the one who has it in his hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EggTraits {
    pub rests: i64,
    pub hatches: i64,
    pub holds: i64,
    /// A fire this near lights it.
    pub lights: i64,
}

/// What the model of a leg says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegTraits {
    /// How far it turns from where it was placed, and how far it leans.
    pub side: i64,
    pub tilt: i64,
    /// Before the blow of the first attack, after it has aimed, and before that
    /// of the second one; and how long the second one stays stuck.
    pub winds: i64,
    pub stuck: i64,
    pub slams: i64,
    pub strikes: i64,
    /// The legs leave the blow to a nearer one this many times in all.
    pub skips: i32,
    pub windows: Vec<Window>,
    pub posed: Posed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Traits {
    Body(BodyTraits),
    Leg(LegTraits),
}

/// The attacks of each kind.
const BODY_ATTACKS: usize = 7;
const LEG_ATTACKS: usize = 2;

impl Traits {
    /// Read them behind the monster record at `record`. `clips` has the clip of
    /// each animation record.
    pub fn read(data: &[u8], record: usize, bytes: &[u8], model: Option<&ObjectModel>, animation: Option<&SraAnimation>, clips: &[Option<usize>]) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        let kind = word(record + 0x10).filter(|kind| matches!(*kind, BODY | LEG))?;
        let (tune, list) = (word(record + 4)? as usize, word(record + 8)? as usize);
        let half = |at: usize| Some(i64::from(i16::from_le_bytes(data.get(tune + at..tune + at + 2)?.try_into().ok()?)));
        let byte = |at: usize| data.get(tune + at).copied();
        let posed = |bends: usize, also: Option<usize>| model.zip(animation).map(|(model, animation)| Posed::read(bytes, model, animation, clips, bends, also)).unwrap_or_default();
        if kind == LEG {
            let windows = (0..LEG_ATTACKS).map(|index| Some(Window { most: half(0x10 + 4 * index)?, least: half(0x12 + 4 * index)?, health: 0 }));
            return Some(Self::Leg(LegTraits {
                side: half(0)?,
                tilt: half(2)?,
                winds: half(4)?,
                stuck: half(6)?,
                slams: half(8)?,
                strikes: half(0xA)?,
                skips: half(0xC)? as i32,
                windows: windows.collect::<Option<_>>()?,
                posed: posed(0, None),
            }));
        }
        let windows = (0..BODY_ATTACKS).map(|index| Some(Window { most: half(0x1C + 6 * index)?, least: half(0x1E + 6 * index)?, health: half(0x20 + 6 * index)? }));
        let names: [u8; 6] = data.get(list..list + 6)?.try_into().ok()?;
        let (egg_bone, bends) = (usize::from(byte(0)?), usize::try_from(half(8)?).ok()?);
        Some(Self::Body(BodyTraits {
            egg_bone,
            egg_out: byte(1)?.into(),
            egg_falls: byte(2)?.into(),
            lives: byte(3)?.into(),
            side: half(4)?,
            burns: half(6)?,
            bends,
            sting_every: half(0xA)?,
            sting_after: half(0xC)?,
            egg: EggTraits { rests: half(0xE)?, hatches: half(0x10)?, holds: half(0x12)?, lights: half(0x14)? },
            narrow: half(0x16)?,
            ahead: usize::try_from(half(0x18)?).ok()?,
            windows: windows.collect::<Option<_>>()?,
            clips: names.map(|clip| clip as i8),
            posed: posed(bends, Some(egg_bone)),
        }))
    }
}

/// What one of them wants of the others and of the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Say {
    /// `0x1000017` to the body, or to all the legs.
    Body(i32),
    Legs(i32),
    /// An egg comes out, and it falls there.
    Egg,
    EggFalls([i32; 3]),
    /// The legs forget how often they left a blow to another.
    Forget,
    /// He cries out as he is hurt, and a leg as it strikes.
    Cries,
    Slams,
}

/// What each of them has to know about the others before it thinks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kin {
    /// A leg is alive.
    pub legs: bool,
    /// There is an egg.
    pub egg: bool,
    /// How often the legs left their blow to another, and whether one is nearer
    /// to the victim than this one.
    pub skips: i32,
    pub nearer: bool,
}

/// What he does besides fighting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Mood {
    #[default]
    Well,
    /// He lays an egg: the first clip or the second.
    Lays,
    LaysOn,
    /// Until a time.
    Burns(u64),
    Maimed(u64),
}

/// What he remembers of the fight; a leg uses less of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zephon {
    traits: std::sync::Arc<Traits>,
    pub kin: Kin,
    says: Vec<Say>,
    lives: i32,
    /// How far his upper body is turned, or the leg leans.
    bent: i64,
    mood: Mood,
    /// What waits for his next state 2: a burn, an egg, a lost leg.
    waits: [bool; 3],
    until: u64,
    chain: usize,
    /// The spheres of the attack strike now.
    open: bool,
    /// The clip and its time at the last tick, for what happens at a frame.
    seen: (u64, i64),
    /// A leg that keeps away.
    back: bool,
    skipped: i32,
    /// Where a leg that is stuck can be faced.
    stuck_at: Option<[i32; 3]>,
    /// The world is not all in the material realm, or it has not shown itself
    /// to the end: it does nothing.
    away: bool,
    settled: bool,
}

const BURN: usize = 0;
const LAY: usize = 1;
const MAIM: usize = 2;

/// Whether a sphere at `at` touches Raziel.
pub(super) fn strikes(at: [i32; 3], radius: i32, prey: &Prey) -> bool {
    if let Some(body) = prey.body {
        return body.iter().any(|(centre, girth)| {
            let gap: i64 = (0..3).map(|axis| i64::from(at[axis] - centre[axis]).pow(2)).sum();
            gap < i64::from(radius + girth).pow(2)
        });
    }
    // Without his model, he is as tall as his sight is high.
    let (feet, head) = (prey.position, prey.sight_point);
    let level = at[2].clamp(feet[2].min(head[2]), feet[2].max(head[2]));
    let gap = [at[0] - feet[0], at[1] - feet[1], at[2] - level].map(i64::from);
    gap.iter().map(|side| side * side).sum::<i64>() < (i64::from(radius) + GIRTH).pow(2)
}

impl Zephon {
    pub fn new(traits: std::sync::Arc<Traits>) -> Self {
        let lives = if let Traits::Body(body) = &*traits { body.lives } else { 0 };
        Self {
            traits,
            kin: Kin::default(),
            says: Vec::new(),
            lives,
            bent: 0,
            mood: Mood::Well,
            waits: [false; 3],
            until: 0,
            chain: 0,
            open: false,
            seen: (0, -1),
            back: false,
            skipped: 0,
            stuck_at: None,
            away: false,
            settled: true,
        }
    }

    fn posed(&self) -> &Posed {
        match &*self.traits {
            Traits::Body(body) => &body.posed,
            Traits::Leg(leg) => &leg.posed,
        }
    }

    /// The bone that bends, the axis and how much.
    fn bend(&self) -> (usize, usize, i64) {
        match &*self.traits {
            Traits::Body(body) => (body.bends, 2, wrapped(self.bent) * 600 / 1024),
            Traits::Leg(_) => (0, 0, wrapped(self.bent)),
        }
    }
}

impl MonsterBrain {
    /// Zephon or one of his legs.
    pub(super) fn becomes_zephon(&mut self) {
        let traits = self.setup.moves.as_ref().and_then(|moves| moves.zephon.clone());
        self.zephon = traits.map(|traits| Box::new(Zephon::new(traits)));
        if self.zephon.is_some() {
            self.keep_body();
            self.switch(STANDING);
        }
    }

    fn body_traits(&self) -> Option<&BodyTraits> {
        match &*self.zephon.as_ref()?.traits {
            Traits::Body(body) => Some(body),
            Traits::Leg(_) => None,
        }
    }

    fn leg_traits(&self) -> Option<&LegTraits> {
        match &*self.zephon.as_ref()?.traits {
            Traits::Leg(leg) => Some(leg),
            Traits::Body(_) => None,
        }
    }

    pub fn is_zephon(&self) -> bool {
        self.body_traits().is_some()
    }

    pub fn is_leg(&self) -> bool {
        self.leg_traits().is_some()
    }

    /// The life of his eggs, and how often he stings.
    pub fn nest(&self) -> Option<(EggTraits, [i64; 2], usize)> {
        self.body_traits().map(|body| (body.egg, [body.sting_every, body.sting_after], body.egg_bone))
    }

    /// He stands without a victim in reach: then the floor stings.
    pub fn stings(&self) -> bool {
        self.is_zephon() && self.state() == STANDING && !self.entry_pending()
    }

    /// As a change of realm begins they drop what they do. A lost leg still counts.
    pub(super) fn zephon_sees(&mut self, realm: &Realm) {
        let showing = self.peek.busy();
        let over = matches!(self.state(), DYING | DEAD);
        let Some(part) = &mut self.zephon else { return };
        let settled = realm.settled();
        part.away = showing || settled != Some(Plane::Material);
        let begins = std::mem::replace(&mut part.settled, settled.is_some()) && settled.is_none();
        if begins && !over {
            (part.waits[BURN], part.waits[LAY]) = (false, false);
            if !matches!(part.mood, Mood::Maimed(_)) {
                part.mood = Mood::Well;
            }
            self.switch(STANDING);
        }
    }

    /// A scene takes them: they stand as they were placed.
    pub(super) fn zephon_held(&mut self) {
        let (leg, state) = (self.is_leg(), self.state());
        let Some(part) = self.zephon.as_mut().filter(|_| !matches!(state, DYING | DEAD)) else { return };
        part.bent = 0;
        if leg {
            self.face(self.setup.facing);
        }
        if state != STANDING {
            self.switch(STANDING);
        }
    }

    /// Whether Raziel can face it, and where if that is not where it is: a leg only
    /// where it is stuck in the floor.
    pub fn faced(&self, position: [i32; 3]) -> Option<[i32; 3]> {
        if self.is_leg() { self.zephon.as_ref()?.stuck_at } else { Some(position) }
    }

    /// How far its victim is, while the leg can strike.
    pub fn leg_reach(&self) -> Option<i64> {
        if !self.is_leg() || matches!(self.state(), DYING | DEAD) {
            return None;
        }
        Some(self.sensed()?.distance)
    }

    pub fn leg_skips(&self) -> i32 {
        self.zephon.as_ref().map_or(0, |leg| leg.skipped)
    }

    /// Tell it about the others.
    pub fn knows(&mut self, kin: Kin) {
        if let Some(part) = &mut self.zephon {
            part.kin = kin;
        }
    }

    pub fn forgets(&mut self) {
        if let Some(leg) = &mut self.zephon {
            leg.skipped = 0;
        }
    }

    /// What it has said since the last time.
    pub fn takes_says(&mut self) -> Vec<Say> {
        self.zephon.as_mut().map(|part| std::mem::take(&mut part.says)).unwrap_or_default()
    }

    /// The bones of its model that bend, the axis they do it about, and how much:
    /// what hangs from another comes after it.
    pub fn bends(&self) -> Vec<(usize, usize, i64)> {
        let zephon = self.zephon.as_ref().map(|part| part.bend()).filter(|(.., angle)| *angle != 0);
        zephon.into_iter().chain(self.rahab_bends()).chain(self.cling_bend()).chain(self.head_bends()).collect()
    }

    /// Where its spheres, or its bones, that `which` picks are now.
    fn points(&self, position: [i32; 3], which: impl Fn(&Point) -> bool) -> Vec<([i32; 3], i32)> {
        let found = || {
            let (part, play) = (self.zephon.as_ref()?, self.fight.play?);
            let clip = self.setup.moves.as_ref()?.clip(play.anim)?;
            let (posed, (_, about, angle)) = (part.posed(), part.bend());
            let sized = |side: i32| side * i32::from(self.setup.variant.scale) >> 12;
            let place = |point: &Point| {
                let at = posed.at(point, play.anim, clip, play.time(), (about, angle)).map(sized);
                (perception::body_point(position, at, self.facing()), sized(point.radius))
            };
            Some(posed.points.iter().filter(|point| which(point)).map(place).collect())
        };
        found().unwrap_or_default()
    }

    /// Where the body is that takes blows, when it is one of these.
    pub fn posed_body(&self, position: [i32; 3]) -> Option<Vec<([i32; 3], i32)>> {
        if self.zephon.is_none() {
            return self.rahab_body(position);
        }
        Some(self.points(position, |point| !point.strikes && point.radius > 0))
    }

    /// Where a bone of his is.
    pub fn posed_bone(&self, position: [i32; 3], bone: usize) -> Option<[i32; 3]> {
        self.points(position, |point| point.bone == bone && point.radius == 0).first().map(|(at, _)| *at)
    }

    /// What scripts see of him: 1 once he has no life left.
    pub(super) fn zephon_tells(&self) -> Option<i32> {
        self.body_traits()?;
        self.zephon.as_ref().map(|boss| i32::from(boss.lives <= 0))
    }

    /// `0x1000017`.
    pub(super) fn zephon_told(&mut self, what: i32) {
        let state = self.state();
        let leg = self.is_leg();
        let Some(part) = &mut self.zephon else { return };
        if matches!(state, DYING | DEAD) {
            return;
        }
        if leg {
            match what {
                said::DIE => self.switch(DEAD),
                said::DRAW_BACK => {
                    part.back = true;
                    self.switch(REELING);
                }
                said::GO_ON => {
                    part.back = false;
                    self.switch(FIGHTING);
                }
                _ => {}
            }
            return;
        }
        match what {
            said::DIE => {
                part.says.push(Say::Legs(said::DIE));
                return self.switch(DEAD);
            }
            said::LAY if part.kin.egg => return,
            said::LAY => part.waits[LAY] = true,
            said::BURNT => {
                part.waits[BURN] = true;
                part.says.push(Say::Legs(said::DRAW_BACK));
            }
            said::MAIMED if part.mood == Mood::Well && !part.waits[BURN] && !part.waits[LAY] => {
                part.waits[MAIM] = true;
                part.says.push(Say::Legs(said::DRAW_BACK));
            }
            _ => return,
        }
        self.switch(STANDING);
    }

    /// A blow. `None` when it is neither of them.
    pub(super) fn zephon_struck(&mut self, blow: Blow) -> Option<bool> {
        self.zephon.as_ref()?;
        if matches!(self.state(), DYING | DEAD) {
            return Some(false);
        }
        let left = self.wounds(blow);
        self.switch(if left <= 0 && self.is_leg() { DYING } else { REELING });
        Some(true)
    }

    /// Its tick. `false` for others.
    pub(super) fn zephon_thinks(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) -> bool {
        if self.zephon.is_none() {
            return false;
        }
        // Neither goes anywhere.
        act.step = [0; 2];
        self.heal();
        let enters = self.take_entry();
        if self.is_leg() {
            if enters {
                self.leg_enters(position, prey);
            }
            if !self.entry_pending() {
                self.leg_acts(position, prey, enemy, act);
            }
        } else {
            if enters {
                self.body_enters(position, prey);
            }
            // What its way in asked for comes first.
            if !self.entry_pending() {
                self.body_acts(position, prey, enemy, act);
            }
        }
        if let (Some(part), Some(play)) = (&mut self.zephon, self.fight.play) {
            part.seen = (play.serial(), play.time());
        }
        true
    }

    /// Its clip is over.
    fn played(&self) -> bool {
        self.fight.play.is_none_or(|play| play.ended)
    }

    /// Go on with the clip of an action, or begin it.
    fn keeps(&mut self, action: usize) {
        if self.fight.play.map(|play| play.anim) != self.action(action) || self.fight.play.is_some_and(|play| !play.looping) {
            self.play_action(action, true);
        }
    }

    /// The clip that plays has just come to a frame.
    fn comes_to(&self, frame: i64) -> bool {
        self.zephon.as_ref().is_some_and(|part| self.passes(part.seen, frame))
    }

    /// The clip that plays has come to a frame since it was `seen` at a time.
    pub(super) fn passes(&self, seen: (u64, i64), frame: i64) -> bool {
        let Some(play) = self.fight.play else { return false };
        let tail = self.setup.moves.as_ref().and_then(|moves| moves.clip(play.anim)).map_or(100, |clip| clip.tail);
        let time = play.time();
        // Another clip, or the same from its start again.
        let before = if seen.0 == play.serial() && seen.1 <= time { seen.1 } else { -1 };
        frame == 0 || before < frame * tail && frame * tail <= time
    }

    fn nearest_attack(&self, distance: i64, from: usize, to: usize) -> Option<usize> {
        let moves = self.setup.moves.as_ref()?;
        let combat = moves.variants.get(self.setup.variant_index)?.combat.as_ref()?;
        let traits = &self.zephon.as_ref()?.traits;
        let windows = match &**traits {
            Traits::Body(body) => &body.windows,
            Traits::Leg(leg) => &leg.windows,
        };
        let gap = |index: &usize| {
            let own = i64::from(moves.attacks[combat.attacks[*index]].distance) * i64::from(self.setup.variant.scale) >> 12;
            (own - distance).abs()
        };
        let index = (from..to.min(combat.attacks.len()).min(windows.len())).filter(|&index| windows[index].health <= self.health()).min_by_key(gap)?;
        // What it is thrown from counts without the scale here.
        let (number, window) = (combat.attacks[index], windows[index]);
        let attack = &moves.attacks[number];
        let off = distance - i64::from(attack.distance);
        let willing = self.fight.roll < chance(self.fight.doing, &attack.chances);
        (willing && (window.least..=window.most).contains(&off)).then_some(number)
    }

    /// Open and close the attack by the frames of its record, and strike once.
    fn strikes(&mut self, position: [i32; 3], prey: &Prey, bone: Option<usize>, act: &mut MonsterAct) {
        let moves = self.setup.moves.clone();
        let Some(attack) = self.fight.attack.zip(moves.as_ref()).and_then(|(attack, moves)| moves.attacks.get(attack)) else { return };
        let anim = self.fight.play.map(|play| play.anim);
        let comes = |(step, frame): (usize, i64)| anim == attack.chain.get(step).copied() && self.comes_to(frame);
        let (opens, closes) = (comes(attack.opens), comes(attack.closes));
        if let Some(part) = &mut self.zephon {
            part.open = opens || part.open && !closes;
            if !part.open {
                return;
            }
        }
        let which = |point: &Point| point.strikes && bone.is_none_or(|bone| point.bone == bone);
        let spheres = self.points(position, which);
        // A leg strikes with the first of its spheres.
        let hits = spheres.iter().take(if bone.is_some() { usize::MAX } else { 1 }).any(|(at, radius)| strikes(*at, *radius, prey));
        if hits && let Some(part) = &mut self.zephon {
            part.open = false;
            act.damage = Some(attack.damage);
        }
    }

    fn known(&mut self) -> bool {
        self.sensed_mut().is_some_and(|record| std::mem::take(&mut record.fresh))
    }

    // The body.

    fn body_plays(&mut self, clip: usize, looping: bool) {
        let clip = self.body_traits().and_then(|body| usize::try_from(body.clips[clip]).ok());
        if !self.play(clip, looping) {
            self.stand();
        }
    }

    /// Another clip to rest with, each time that the one that plays comes to its end.
    fn idles(&mut self) {
        if self.fight.play.as_mut().is_none_or(|play| play.laps()) {
            self.rest();
        }
    }

    fn body_enters(&mut self, position: [i32; 3], prey: &Prey) {
        let clock = self.clock();
        let (burns, state) = (self.body_traits().map_or(0, |body| body.burns), self.state());
        let Some(boss) = &mut self.zephon else { return };
        match state {
            STANDING if boss.waits[BURN] => {
                (boss.waits[BURN], boss.waits[LAY]) = (false, false);
                boss.lives -= 1;
                let left = boss.lives;
                boss.mood = Mood::Burns(if left > 0 { clock + span(burns) } else { clock });
                if left > 0 {
                    boss.says.push(Say::Cries);
                    self.body_plays(if left < 2 { HURT_LAST } else { HURT }, true);
                }
            }
            STANDING if boss.waits[LAY] => {
                boss.waits[LAY] = false;
                boss.mood = Mood::Lays;
                self.body_plays(LAYS, false);
            }
            STANDING if boss.waits[MAIM] => {
                boss.waits[MAIM] = false;
                boss.mood = Mood::Maimed(clock + milliseconds(MAIMED_MS));
                boss.says.push(Say::Cries);
                self.body_plays(HURT, true);
            }
            ATTACKING => {
                (boss.chain, boss.open) = (0, false);
                let first = self.link(0);
                if !self.play(first, false) {
                    self.switch(FIGHTING);
                }
            }
            NOTICING if boss.mood == Mood::Well && !boss.away => {
                if !self.play_action(NOTICES, false) {
                    self.stand();
                }
            }
            NOTICING => self.switch(STANDING),
            REELING if boss.mood != Mood::Well || boss.away => self.switch(STANDING),
            REELING if boss.kin.legs => {
                let behind = wrapped(self.facing() - perception::facing_toward(position, prey.position)).abs() > 0x400;
                self.play_action(usize::from(behind), false);
            }
            REELING => {
                self.stand();
                self.zephon_told(said::LAY);
            }
            _ => {}
        }
    }

    /// A clip of the attack.
    fn link(&self, step: usize) -> Option<usize> {
        self.setup.moves.as_ref()?.attacks.get(self.fight.attack?)?.chain.get(step).copied()
    }

    /// Turn the upper body toward a point, or back to rest.
    fn leans_to(&mut self, goal: i64) {
        let step = (i64::from(self.setup.variant.turn_rate) * TIME_MULT_PER_TICK) >> 12;
        if let Some(part) = &mut self.zephon {
            part.bent = approach(part.bent, goal & (TURN - 1), step);
        }
    }

    fn follows(&mut self, position: [i32; 3], prey: &Prey) {
        let side = self.body_traits().map_or(0, |body| body.side);
        let off = wrapped(perception::facing_toward(position, prey.position) - self.facing());
        self.leans_to(off.clamp(-side, side));
    }

    fn body_acts(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) {
        match self.state() {
            DEAD => {}
            STANDING => self.body_stands(position, prey, enemy),
            FIGHTING => {
                let Some(enemy) = enemy else { return self.switch(STANDING) };
                self.follows(position, prey);
                if enemy.distance >= self.reach() {
                    return self.switch(STANDING);
                }
                let Some(body) = self.body_traits() else { return };
                let all = body.windows.len();
                let ahead = self.zephon.as_ref().is_some_and(|boss| wrapped(boss.bent).abs() <= body.narrow);
                let (from, to) = if ahead { (0, body.ahead) } else { (body.ahead, all) };
                self.fight.attack = self.nearest_attack(enemy.distance, from, to);
                if self.fight.attack.is_some() {
                    self.fight.doing = 0;
                    self.switch(ATTACKING);
                } else {
                    self.keeps(READY);
                }
            }
            ATTACKING => {
                if enemy.is_some() {
                    self.follows(position, prey);
                } else if let Some(boss) = &mut self.zephon {
                    boss.bent = 0;
                }
                self.strikes(position, prey, self.striking_bone(), act);
                if self.played() {
                    let step = self.zephon.as_ref().map_or(0, |boss| boss.chain + 1);
                    let next = self.link(step);
                    if let Some(boss) = &mut self.zephon {
                        boss.chain = step;
                    }
                    if !self.play(next, false) {
                        self.switch(FIGHTING);
                    }
                }
            }
            NOTICING => {
                self.follows(position, prey);
                if self.played() {
                    self.switch(FIGHTING);
                }
            }
            REELING => {
                if self.played() {
                    self.switch(FIGHTING);
                }
            }
            _ => self.switch(STANDING),
        }
    }

    fn body_stands(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>) {
        self.leans_to(0);
        let clock = self.clock();
        let Some(boss) = &mut self.zephon else { return };
        match boss.mood {
            _ if boss.away => {}
            Mood::Maimed(until) if clock > until => {
                boss.mood = Mood::Well;
                boss.says.push(Say::Legs(said::GO_ON));
                self.zephon_told(said::LAY);
            }
            Mood::Burns(until) if clock > until => {
                boss.mood = Mood::Well;
                boss.says.push(Say::Legs(said::GO_ON));
            }
            Mood::Maimed(_) | Mood::Burns(_) => {}
            Mood::Lays | Mood::LaysOn => self.lays(position),
            Mood::Well => {
                if let Some(enemy) = enemy {
                    if self.known() {
                        self.switch(NOTICING);
                    } else if enemy.distance < self.reach() {
                        self.follows(position, prey);
                        self.switch(FIGHTING);
                        return self.keeps(READY);
                    }
                }
                self.idles();
            }
        }
    }

    /// The egg comes out in his second clip, and then it falls.
    fn lays(&mut self, position: [i32; 3]) {
        let played = self.played();
        let Some((bone, out, falls)) = self.body_traits().map(|body| (body.egg_bone, body.egg_out, body.egg_falls)) else { return };
        let (comes, falls) = (self.comes_to(out), self.comes_to(falls));
        let place = self.posed_bone(position, bone);
        let Some(boss) = &mut self.zephon else { return };
        if boss.mood == Mood::Lays {
            if played {
                boss.mood = Mood::LaysOn;
                self.body_plays(LAYS_ON, false);
            }
        } else {
            boss.says.extend(comes.then_some(Say::Egg));
            boss.says.extend(place.filter(|_| falls).map(Say::EggFalls));
            if played {
                boss.mood = Mood::Well;
            }
        }
    }

    // A leg.

    /// Turn to its victim, or with its back to it, as far as it goes. Returns
    /// whether it is there, and whether it faces its victim.
    fn leg_turns(&mut self, position: [i32; 3], prey: &Prey) -> (bool, bool) {
        let (home, side) = (self.setup.facing, self.leg_traits().map_or(0, |leg| leg.side));
        let toward = perception::facing_toward(position, prey.position);
        let (back, front) = (wrapped(toward - home - HALF), wrapped(toward - home));
        let (off, ahead) = if back.abs() <= side { (back, false) } else if front.abs() <= side { (front, true) } else { (0, false) };
        (self.turn_to(home + off), ahead)
    }

    /// Lean over its victim, to one side or the other.
    fn leg_leans(&mut self, position: [i32; 3], prey: &Prey, ahead: bool) {
        let tilt = self.leg_traits().map_or(0, |leg| leg.tilt);
        let [x, y, down] = [0, 1, 2].map(|axis| f64::from(position[axis] - prey.position[axis]));
        let slope = (down.atan2(x.hypot(y)) / std::f64::consts::TAU * TURN as f64) as i64;
        let goal = if ahead { slope - 0x400 } else { 0x400 - slope } + 0x80;
        self.leans_to(goal.clamp(-tilt, tilt));
    }

    fn leg_enters(&mut self, position: [i32; 3], prey: &Prey) {
        let (clock, state) = (self.clock(), self.state());
        let times = self.leg_traits().map(|leg| (leg.winds, leg.slams));
        let Some((leg, (winds, slams))) = self.zephon.as_mut().zip(times) else { return };
        if matches!(state, FIGHTING | REELING) {
            leg.stuck_at = None;
        }
        match state {
            STANDING | FIGHTING => self.keeps(IDLE),
            ATTACKING => {
                (leg.chain, leg.open) = (0, false);
                let links = self.setup.moves.as_ref().and_then(|moves| Some(moves.attacks.get(self.fight.attack?)?.chain.len()));
                let slow = links == Some(4);
                leg.until = clock + span(if slow { slams } else { winds });
                if slow {
                    leg.says.push(Say::Slams);
                }
                let first = self.link(0);
                if !self.play(first, true) {
                    self.switch(FIGHTING);
                }
            }
            REELING if leg.back => {
                self.play_action(0, true);
            }
            REELING if leg.away => self.switch(STANDING),
            REELING => {
                leg.says.push(Say::Body(said::LAY));
                let behind = wrapped(self.facing() - perception::facing_toward(position, prey.position)).abs() > 0x400;
                self.play_action(usize::from(behind), false);
            }
            DYING => leg.says.push(Say::Body(said::MAIMED)),
            _ => {}
        }
    }

    fn leg_acts(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) {
        match self.state() {
            DEAD => {}
            // It breaks.
            DYING => {
                self.tears();
                self.switch(DEAD);
            }
            STANDING => {
                self.turn_to(self.setup.facing);
                self.leans_to(0);
                let away = self.zephon.as_ref().is_some_and(|leg| leg.away);
                if !away && enemy.is_some_and(|enemy| enemy.distance < self.reach()) {
                    self.switch(FIGHTING);
                }
            }
            FIGHTING => {
                let Some(enemy) = enemy else { return self.switch(STANDING) };
                let (aimed, _) = self.leg_turns(position, prey);
                self.leans_to(0);
                if enemy.distance >= self.reach() {
                    return self.switch(STANDING);
                }
                self.fight.attack = self.nearest_attack(enemy.distance, 0, usize::MAX);
                let nearer = self.zephon.as_ref().is_some_and(|leg| leg.kin.nearer);
                if self.fight.attack.is_some() && aimed && !nearer {
                    self.fight.doing = 0;
                    self.switch(ATTACKING);
                }
            }
            ATTACKING => self.leg_strikes(position, prey, enemy, act),
            REELING => {
                if self.zephon.as_ref().is_some_and(|leg| !leg.back) && self.played() {
                    self.switch(FIGHTING);
                }
            }
            _ => self.switch(STANDING),
        }
    }

    fn leg_strikes(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) {
        if enemy.is_none() {
            return self.switch(FIGHTING);
        }
        self.strikes(position, prey, None, act);
        let clock = self.clock();
        let links = self.setup.moves.as_ref().and_then(|moves| Some(moves.attacks.get(self.fight.attack?)?.chain.len())).unwrap_or(0);
        let Some((stuck, strikes, most)) = self.leg_traits().map(|leg| (leg.stuck, leg.strikes, leg.skips)) else { return };
        let Some(leg) = &self.zephon else { return };
        let (over, step, kin) = (clock >= leg.until, leg.chain, leg.kin);
        // Where it is once it stops aiming: the first attack waits a little
        // more, and the second one stays stuck after its blow.
        let (mut next, mut wait) = (None, None);
        match (links, step) {
            (_, 0) => {
                let aims = links != 2 || !over;
                if aims {
                    let (_, ahead) = self.leg_turns(position, prey);
                    self.leg_leans(position, prey, ahead);
                }
                if over {
                    if let Some(leg) = &mut self.zephon {
                        leg.says.push(Say::Forget);
                    }
                    if links == 2 {
                        wait = Some(strikes);
                    } else {
                        next = Some(false);
                    }
                } else if kin.skips < most && kin.nearer {
                    if let Some(leg) = &mut self.zephon {
                        leg.skipped += 1;
                    }
                    return self.switch(STANDING);
                }
            }
            (2, 1) => {
                if over {
                    next = Some(false);
                }
            }
            (2, _) | (_, 3) => {
                if self.played() {
                    return self.switch(FIGHTING);
                }
            }
            (_, 1) => {
                if self.played() {
                    (next, wait) = (Some(true), Some(stuck));
                }
            }
            _ => {
                if over {
                    next = Some(false);
                }
            }
        }
        if wait.is_none() && next.is_none() {
            return;
        }
        // Stuck in the floor, and for as long as that, he can face it.
        let stuck = wait.filter(|_| links != 2).and_then(|_| {
            let body = self.points(position, |point| !point.strikes && point.radius > 0);
            body.into_iter().map(|(at, _)| at).min_by_key(|at| far(*at, prey.position))
        });
        if let Some(leg) = &mut self.zephon {
            leg.stuck_at = stuck;
            leg.chain += 1;
            leg.until = wait.map_or(leg.until, |wait| clock + span(wait));
        }
        if let Some(looping) = next {
            // The first attack has two clips for its three parts.
            let clip = self.link(if links == 2 { 1 } else { step + 1 });
            if !self.play(clip, looping) {
                self.switch(FIGHTING);
            }
        }
    }
}

/// The sting that comes out of the floor once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sting {
    clip: MonsterClip,
    posed: Posed,
    pub damage: i64,
}

impl Sting {
    /// Of the object `bytes`, with its file of clips beside the archive.
    pub fn load(dat: &std::path::Path, bytes: &[u8], model: &ObjectModel, damage: i64) -> Option<Self> {
        let file = dat.with_file_name("OBJECT").join(format!("{}.SRA", model.name.trim_end_matches('_').to_uppercase()));
        let animation = SraAnimation::load_beside(&file, std::fs::read(&file).ok()?, model.bones.len()).ok()?.with_rest(model);
        let clip = MonsterClip::read(&animation, 0, TURN, 0, 0)?;
        Some(Self { clip, posed: Posed::read(bytes, model, &animation, &[Some(0)], usize::MAX, None), damage })
    }

    /// How long its clip is, in time units.
    pub fn lasts(&self) -> i64 {
        self.clip.duration()
    }

    /// Whether it touches Raziel, that long after it came out at `at`.
    pub fn hits(&self, at: [i32; 3], yaw: i64, time: i64, prey: &Prey) -> bool {
        let mut points = self.posed.points.iter().filter(|point| point.strikes);
        points.any(|point| strikes(perception::body_point(at, self.posed.at(point, 0, &self.clip, time, (0, 0)), yaw), point.radius, prey))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster::{Footing, MonsterSetup};
    use crate::monster_data::{MonsterAttributes, tests::synthetic_monster};
    use crate::monster_moves::{MonsterMoves, tests::clip};
    use std::sync::Arc;

    const NEST: [i32; 3] = [0; 3];
    const EGG_LIFE: EggTraits = EggTraits { rests: 30, hatches: 30, holds: 60, lights: 640 };

    fn windows(count: usize, health: i64) -> Vec<Window> {
        vec![Window { most: 5000, least: -5000, health }; count]
    }

    fn body() -> Traits {
        let clips = [0, 0, 0, 0, 0, 0];
        Traits::Body(BodyTraits {
            egg_bone: 1,
            egg_out: 1,
            egg_falls: 2,
            lives: 3,
            side: 1024,
            burns: 60,
            bends: 1,
            sting_every: 60,
            sting_after: 30,
            egg: EGG_LIFE,
            narrow: 768,
            ahead: 6,
            windows: windows(BODY_ATTACKS, 0),
            clips,
            posed: Posed { points: vec![still([0, 0, 500], 1, false, 0), still([0, -500, 100], 1, true, 100)], pivot: vec![vec![[0; 3]]] },
        })
    }

    fn leg() -> Traits {
        let posed = Posed { points: vec![still([0, -300, 100], 0, true, 100)], pivot: vec![vec![[0; 3]]] };
        Traits::Leg(LegTraits { side: 1024, tilt: 512, winds: 60, stuck: 90, slams: 60, strikes: 30, skips: 4, windows: windows(LEG_ATTACKS, 0), posed })
    }

    fn still(at: [i32; 3], bone: usize, strikes: bool, radius: i32) -> Point {
        Point { bone, strikes, radius, bends: true, keys: vec![vec![at]] }
    }

    pub(crate) fn part_setup(leg_of_it: bool) -> MonsterSetup {
        let bytes = synthetic_monster(0, &[(640, 240, 2, 2, false)]);
        let attributes = MonsterAttributes::parse(&bytes).expect("monster");
        let mut moves = MonsterMoves::parse(&bytes, None).expect("moves");
        for attack in &mut moves.attacks {
            attack.chain = vec![0; if leg_of_it { 4 } else { 1 }];
        }
        moves.clips = vec![Some(MonsterClip { key_time: 300, tail: 300, ..clip() })];
        moves.variants[0].combat.as_mut().expect("combat").health = 0x1000;
        moves.zephon = Some(Arc::new(if leg_of_it { leg() } else { body() }));
        MonsterSetup { moves: Some(Arc::new(moves)), ..MonsterSetup::new(&attributes, &[]).expect("setup") }
    }

    /// It strikes in the first key of its clip, right where it comes out.
    pub(crate) fn sting() -> Sting {
        let keys = vec![vec![[0, 0, 100]; 3]];
        let points = vec![Point { bone: 0, strikes: true, radius: 200, bends: false, keys }];
        Sting { clip: MonsterClip { key_time: 300, tail: 300, ..clip() }, posed: Posed { points, pivot: vec![] }, damage: 0x2000 }
    }

    fn part(leg_of_it: bool) -> MonsterBrain {
        let mut brain = MonsterBrain::new(part_setup(leg_of_it));
        brain.create(Footing::Nothing);
        brain.lair(&[], true);
        brain
    }

    fn prey(at: [i32; 3]) -> Prey {
        Prey { position: at, sight_point: [at[0], at[1], at[2] + 317], silent: false, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() }
    }

    /// So many ticks with nobody known, and all that it says in them.
    fn ticks(brain: &mut MonsterBrain, count: u64) -> Vec<Say> {
        let act = |brain: &mut MonsterBrain| {
            assert_eq!(brain.think(NEST, &prey([0, -90000, 0]), None, &CollisionMesh::default()).step, [0; 2], "it never leaves its place");
            assert!(brain.is_rooted());
            brain.takes_says()
        };
        (0..count).flat_map(|_| act(brain)).collect()
    }

    fn blow() -> Blow {
        Blow { from: [0; 3], damage: 0x100, push_distance: 100, push_frames: 4, fire: false }
    }

    #[test]
    fn times_and_distances_are_those_of_the_original() {
        assert_eq!((span(250), span(30), milliseconds(3960)), (495, 59, 237));
        assert_eq!(far([0; 3], [0, 640, 0]), 600, "along one axis a little less");
        assert_eq!((wrapped(0x801), wrapped(-1), wrapped(0x800)), (-0x7FF, -1, 0x800));
    }

    #[test]
    fn he_lays_an_egg_that_comes_out_and_falls() {
        let mut boss = part(false);
        ticks(&mut boss, 5);
        assert!(boss.stings(), "nobody is in reach");
        boss.told(said::LAY, NEST);
        let says = ticks(&mut boss, 60);
        assert_eq!(says, [Say::Egg, Say::EggFalls([0, 0, 500])], "one, from its bone");
        boss.knows(Kin { egg: true, ..Kin::default() });
        boss.told(said::LAY, NEST);
        assert_eq!(ticks(&mut boss, 60), [], "there is one already");
    }

    #[test]
    fn three_fires_kill_him_and_they_come_before_all_else() {
        let mut boss = part(false);
        for burn in 1..=3 {
            boss.told(said::LAY, NEST);
            boss.told(said::BURNT, NEST);
            let says = ticks(&mut boss, 4);
            assert_eq!(says.contains(&Say::Cries), burn < 3, "burn {burn}: {says:?}");
            assert_eq!(boss.zephon_tells(), Some(i32::from(burn == 3)));
            let says = ticks(&mut boss, span(60) + 2);
            assert!(!says.contains(&Say::Egg), "the egg is forgotten");
        }
        boss.told(said::DIE, NEST);
        assert_eq!((boss.takes_says(), boss.state()), (vec![Say::Legs(said::DIE)], DEAD));
        boss.told(said::LAY, NEST);
        assert_eq!(ticks(&mut boss, 60), [], "dead he lays none");
    }

    #[test]
    fn he_suffers_for_a_lost_leg_and_then_lays() {
        let mut boss = part(false);
        boss.told(said::MAIMED, NEST);
        assert_eq!(ticks(&mut boss, 80), [Say::Legs(said::DRAW_BACK), Say::Cries]);
        let says = ticks(&mut boss, 80);
        assert_eq!(says[..2], [Say::Legs(said::GO_ON), Say::Egg]);
    }

    #[test]
    fn a_blow_on_a_leg_makes_him_lay_and_the_last_one_maims_him() {
        let mut leg = part(true);
        ticks(&mut leg, 3);
        assert!(leg.take_blow(NEST, blow()));
        assert_eq!(ticks(&mut leg, 3), [Say::Body(said::LAY)]);
        for _ in 0..200 {
            leg.take_blow(NEST, blow());
        }
        assert_eq!(ticks(&mut leg, 3), [Say::Body(said::MAIMED)]);
        assert!(leg.breaks() && !leg.take_blow(NEST, blow()), "it is in pieces");
        // With his legs alive a blow does nothing to him but a flinch.
        let mut boss = part(false);
        boss.knows(Kin { legs: true, ..Kin::default() });
        boss.take_blow(NEST, blow());
        assert_eq!(ticks(&mut boss, 60), []);
        boss.knows(Kin::default());
        boss.take_blow(NEST, blow());
        assert!(ticks(&mut boss, 60).contains(&Say::Egg), "with none he lays");
    }

    #[test]
    fn a_leg_draws_back_until_it_is_told_to_go_on() {
        let mut leg = part(true);
        leg.told(said::DRAW_BACK, NEST);
        ticks(&mut leg, 300);
        assert_eq!(leg.state(), REELING);
        leg.told(said::GO_ON, NEST);
        ticks(&mut leg, 3);
        assert_eq!(leg.state(), STANDING, "nobody is there");
    }

    /// One that attacks Raziel as soon as he is near.
    fn armed(leg_of_it: bool) -> MonsterBrain {
        let mut brain = part(leg_of_it);
        let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.attacks.iter_mut().for_each(|attack| attack.chances = [100; 12]);
        moves.variants[0].combat.as_mut().expect("combat").reach = 2000;
        brain
    }

    /// So many ticks with Raziel before it in that realm.
    fn fights(brain: &mut MonsterBrain, realm: &Realm, count: u64, done: impl Fn(&MonsterBrain) -> bool) -> bool {
        (0..count).any(|tick| {
            brain.fades_on(realm, tick % 2 == 0);
            let (him, walls) = (prey([0, -900, 0]), CollisionMesh::default());
            brain.refresh_senses(NEST, &him, &walls);
            brain.picks_enemy();
            brain.think(NEST, &him, None, &walls);
            done(brain)
        })
    }

    #[test]
    fn a_change_of_realm_makes_them_drop_what_they_do_until_they_have_shown_themselves() {
        let attacks = |brain: &MonsterBrain| brain.state() == ATTACKING;
        for of_it in [true, false] {
            let mut brain = armed(of_it);
            let material = Realm::default();
            assert!(fights(&mut brain, &material, 600, attacks), "leg {of_it}");
            let mut shifting = Realm::default();
            shifting.request_shift();
            let _ = shifting.step(crate::engine::realm::TICK_TIME_MULT);
            brain.fades_on(&shifting, true);
            assert_eq!(brain.state(), STANDING);
            let spectral = Realm::settled_spectral();
            assert!(!fights(&mut brain, &spectral, 200, |brain| brain.state() != STANDING), "he is no prey there");
            assert!(brain.is_in(true) && brain.haze(&spectral) < 0x1000, "it shows itself");
            brain.take_blow(NEST, blow());
            assert!(!fights(&mut brain, &spectral, 20, |brain| !brain.entry_pending() && brain.state() == REELING));
            // Back in the material realm it first shows itself to the end.
            assert!(!fights(&mut brain, &material, 120, attacks));
            assert!(fights(&mut brain, &material, 900, attacks));
        }
    }

    #[test]
    fn a_change_of_realm_ends_his_burn_but_not_the_pain_for_a_leg() {
        let after = |what: i32| {
            let mut boss = part(false);
            boss.told(what, NEST);
            ticks(&mut boss, 3);
            let mut shifting = Realm::default();
            shifting.request_shift();
            boss.fades_on(&shifting, true);
            boss.fades_on(&Realm::default(), true);
            ticks(&mut boss, 200)
        };
        assert_eq!(after(said::BURNT), [], "his legs are never told to go on");
        assert_eq!(after(said::MAIMED)[..2], [Say::Legs(said::GO_ON), Say::Egg]);
    }

    #[test]
    fn a_leg_can_be_faced_only_where_it_is_stuck() {
        let mut leg = armed(true);
        let Traits::Leg(mut traits) = super::tests::leg() else { unreachable!() };
        traits.posed.points.push(still([0, -900, 50], 0, false, 90));
        leg.zephon = Some(Box::new(Zephon::new(Arc::new(Traits::Leg(traits)))));
        let material = Realm::default();
        assert_eq!(leg.faced(NEST), None);
        assert!(fights(&mut leg, &material, 1200, |leg| leg.faced(NEST).is_some()));
        assert_ne!(leg.faced(NEST), Some(NEST));
        let gone = (0..400).find(|_| fights(&mut leg, &material, 1, |leg| leg.faced(NEST).is_none())).expect("it gets loose");
        assert!((170..190).contains(&gone), "after its 90 counts: {gone}");
        assert_eq!(part(false).faced([1, 2, 3]), Some([1, 2, 3]));
    }

    #[test]
    fn a_scene_makes_them_stand_as_they_were_placed() {
        for of_it in [true, false] {
            let mut brain = armed(of_it);
            assert!(fights(&mut brain, &Realm::default(), 600, |brain| brain.state() == ATTACKING));
            brain.held_by_scene();
            assert!(brain.state() == STANDING && brain.bends().is_empty());
            assert!(!of_it || brain.facing() == brain.setup.facing);
        }
    }

    #[test]
    fn what_hangs_from_the_bone_that_bends_goes_round_it() {
        let point = still([100, 0, 50], 1, false, 0);
        let posed = Posed { points: vec![], pivot: vec![vec![[0, 0, 50]]] };
        assert_eq!(posed.at(&point, 0, &clip(), 0, (2, 0x400)), [0, 100, 50]);
        assert_eq!(posed.at(&point, 0, &clip(), 0, (0, 0x400)), [100, 0, 50], "about its own axis");
        let fixed = Point { bends: false, ..point };
        assert_eq!(posed.at(&fixed, 0, &clip(), 0, (2, 0x400)), [100, 0, 50]);
    }

    #[test]
    fn a_sphere_touches_him_from_his_feet_to_his_head() {
        let victim = prey(NEST);
        assert!(strikes([150, 0, 317], 100, &victim) && !strikes([201, 0, 100], 100, &victim));
        assert!(strikes([0, 0, 500], 100, &victim) && !strikes([0, 0, 520], 100, &victim));
    }
}
