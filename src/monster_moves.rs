//! How a monster model moves and attacks (`docs/notes/monster-combat.md`).
//!
//! The model lists its attacks once; each variant picks some of them and adds
//! its combat distances. Nothing in the files says how fast a monster walks:
//! the bodies move by the root bone's travel in the clip they play, so the
//! clips are read from the model's `.SRA` file.

use std::collections::BTreeMap;

use crate::engine::shatter::Splinters;
use crate::object;
use crate::pose::PoseMatrix;
use crate::sra::SraAnimation;

const ATTACK_LIST: usize = 0x38;
const RANGED_LIST: usize = 0x3C;
const RANGED_STRIDE: usize = 0x10;
const ANIM_LIST: usize = 0x40;
/// The bones of its right and left hand.
const HANDS: usize = 0x23;
/// The two bones that its shadow lies between, and the flag of an object that has one.
const FEET: usize = 0x20;
const HAS_SHADOW: usize = 0x200;
/// The kind of a `hunter`, and where its record has what is its own: how long it throws
/// flames, in frames of 33 ms.
pub const HUNTER: u32 = 0x4008;
/// The kind of a `wrshp`.
pub const WORSHIPPER: u32 = 0x2008;
const OWN: usize = 0x04;
/// Its own clips: a list of animation records.
pub const OWN_CLIPS: usize = 0x08;
/// What it plays in his grip: caught, struggling, breaking free.
const GRIP_ACTIONS: [usize; 3] = [4, 14, 15];
const VARIANT_LIST: usize = 0x30;
const SPLINTERS: usize = 0x4C;
/// In a variant: its sun, fire, water and impaling bytes.
const VULNS: usize = 0x38;
const IDLE_MAP: usize = 0x10;
/// The behaviours that a monster can have.
const BEHAVIOURS: usize = 17;
/// In a variant: its spike aim (six `i16`).
const SPIKES: usize = 0x42;
const MARK: usize = 0x3F;
const ATTACK_STRIDE: usize = 0x20;
const ANIM_STRIDE: usize = 0x10;
/// Enum entries read from a variant's map; the largest one used is `0x2D`.
const ENUM_SPAN: usize = 0x30;
/// Clips the attack record can chain.
const MAX_CHAIN: usize = 5;

/// `(clip of the chain, frame)`. A frame is the clip's tail in time units,
/// usually 1/30 s.
pub type ClipFrame = (usize, i64);

/// One 32-byte attack record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterAttack {
    /// `+0x00`: the distance it is thrown from, before the variant's scale.
    pub distance: i16,
    /// `+0x02`: the height above the monster it aims at.
    pub height: i16,
    /// `+0x04` and `+0x06`: how far it pushes, and in how many frames.
    pub push: [i64; 2],
    /// `+0x07`, `0x100` per count: the damage in `0x1000` units.
    pub damage: i64,
    /// `+0x08`: the bone whose sphere hits.
    pub bone: u8,
    /// When the hit starts (`+0x0A`, `+0x09`) and ends (`+0x0C`, `+0x0B`).
    pub opens: ClipFrame,
    pub closes: ClipFrame,
    /// `+0x0D`, frames: after so long it no longer turns to one in the stance.
    pub follows: i64,
    /// `+0x0F`: percent chance per thing the enemy is doing.
    pub chances: [i8; 12],
    /// `+0x1B`, count at `+0x0E`: the animation records it plays in a row.
    pub chain: Vec<usize>,
}

/// One 16-byte record of a strike from far (`docs/notes/monster-combat.md` §8c).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranged {
    /// `+0x00`, in a frame of 1/30 s.
    pub speed: i64,
    /// `+0x02`: its enemy is nearer than this.
    pub farthest: i64,
    /// When it is thrown (`+0x05`, `+0x04`).
    pub opens: ClipFrame,
    /// `+0x06`: the bone it leaves.
    pub bone: u8,
    /// `+0x07`, `0x100` per count: of flames only.
    pub damage: i64,
    /// `+0x08` and `+0x09`.
    pub what: crate::engine::thrown::Missile,
    /// `+0x0B`.
    pub once: bool,
    /// `+0x0C`: percent chance.
    pub chance: i8,
    /// `+0x0E`, count at `+0x0D`: the animation records it plays in a row.
    pub chain: Vec<usize>,
    /// Where the bone is when it is thrown, in the model's frame.
    pub leaves: [i32; 3],
}

/// A hand at a key of a clip, in the model's frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hand {
    pub at: [i32; 3],
    /// The first two of the first and of the second row of its turn, of 4096.
    pub turn: [i32; 4],
}

impl Hand {
    /// The way a weapon in it points, with the body facing `yaw`: also a monster's facing.
    pub fn points(&self, yaw: i64) -> i64 {
        let (sin, cos) = (yaw as f64 / 4096.0 * std::f64::consts::TAU).sin_cos();
        let [xx, xy, yx, yy] = self.turn.map(f64::from);
        // The second row of the two turns, which is not the way of an axis: the original
        // reads it so.
        let way = [sin * xx + cos * yx, -(sin * xy + cos * yy)];
        crate::engine::perception::facing_toward([0; 3], [way[0] as i32, way[1] as i32, 0])
    }
}

/// How a vampire drinks from Raziel.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Drink {
    /// 16 for each time as much as he loses by himself.
    pub rate: i16,
    /// It does so from this near, and for so long.
    pub within: i16,
    pub lasts_ms: i16,
}

/// The combat block of a variant (its third pointer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterCombat {
    /// `+0x1C`, `0x100` per count: the health, in the units of the damage.
    pub health: i64,
    /// `+0x00` and `+0x02`, ms: how long it is stunned without health, and how
    /// long it does not heal after that blow.
    pub stun_ms: i16,
    pub weak_ms: i16,
    /// `+0x04`: the health it gets back per 1/30 s.
    pub regain: i16,
    /// `+0x08`, ms: how long it hangs in his grip before it breaks free.
    pub hold_ms: i16,
    /// `+0x10` and `+0x12`: how near Raziel's attack has to be to worry it,
    /// when he stands and when he runs.
    pub threat: [i16; 2],
    /// `+0x0A`: closer than this it fights, farther it chases. Stored as `0` it
    /// becomes the longest attack distance plus 200.
    pub reach: i16,
    /// `+0x0E`: an ally closer than this is near.
    pub ally_apart: i16,
    /// `+0x14`: closer than this it steps back when it has no attack.
    pub crowded: i16,
    /// `+0x16`, `+0x18` and `+0x1A`: how it drinks from Raziel.
    pub drink: Drink,
    /// `+0x20`: percent chance of a dodge per thing the enemy is doing.
    pub dodge: [i8; 12],
    /// `+0x2C`, count at `+0x1D`: the attacks it chooses from.
    pub attacks: Vec<usize>,
    /// `+0x1E`: what it strikes with from far.
    pub ranged: Option<usize>,
    /// `+0x1F`: the attack it springs from its hiding place with.
    pub spring: Option<usize>,
}

/// What the world does to a variant, from `+0x38` (sun), `+0x39` (fire),
/// `+0x3A` (water) and `+0x3B` (impaling): 0 nothing, 1 hurts, 2 and 3 kill
/// (`docs/notes/vampire-deaths.md`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Vulns {
    pub sun: u8,
    pub fire: u8,
    pub water: u8,
    pub impale: u8,
    /// `+0x3C`: the glyph of sound takes its health.
    pub sound: u8,
}

/// How a throw is aimed at an impaling marker, from `+0x42`: the nearest and
/// farthest it reaches, the widest it turns, the slowest and fastest it flies
/// across and the fastest up (`docs/notes/vampire-deaths.md` §6).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Spikes {
    pub min_range: i16,
    pub max_range: i16,
    pub max_angle: i16,
    pub min_speed: i16,
    pub max_speed: i16,
    pub max_lift: i16,
}

/// One variant: the turn rates while walking (`+0x1E`) and running (`+0x20`),
/// the animation of every action, the combat block and what kills it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantMoves {
    pub walk_turn: i16,
    pub run_turn: i16,
    /// `+0x22`: running away.
    pub flee_turn: i16,
    /// `+0x16`: how far down it goes over an edge.
    pub deepest: i16,
    pub enums: Vec<i8>,
    pub combat: Option<MonsterCombat>,
    pub vulns: Vulns,
    pub spikes: Spikes,
    /// The colour that a blow takes its skin to.
    pub mark: [u8; 3],
    /// `+0x10`: by behaviour, the animations it rests with and the weight of each.
    pub idles: Vec<Vec<(usize, u8)>>,
}

/// One animation record with the timing and root travel of its first clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterClip {
    /// Play speed, `0x1000` = 100 time units per 1/30 s.
    pub speed: i64,
    /// Blend-in length in 1/30 s; the clip's time stands still meanwhile.
    pub blend: i64,
    /// Clip time it starts at, in time units.
    pub start: i64,
    /// Time units between keys, and after the last one.
    pub key_time: i64,
    pub tail: i64,
    /// The root's travel up to every key and up to the end, in the model's
    /// frame: one entry more than the clip has keys.
    pub root: Vec<[i32; 3]>,
}

impl MonsterClip {
    /// Read a clip's timing and root travel.
    pub fn read(animation: &SraAnimation, clip: usize, speed: i64, blend: i64, start: i64) -> Option<Self> {
        let keys = animation.frame_count_of(clip).ok()?;
        // A root key holds the travel of the interval it opens, not a position.
        let mut travelled = [0.0f32; 3];
        let mut root = vec![[0; 3]];
        for key in 0..keys {
            let lanes = *animation.decode_clip_lanes(clip, key).ok()?.first()?;
            for (axis, sum) in travelled.iter_mut().enumerate() {
                *sum += lanes[8 + axis];
            }
            root.push(travelled.map(|sum| sum as i32));
        }
        let key_time = i64::from(animation.divisor_of(clip).ok()?);
        let tail = animation.tail_of(clip).unwrap_or(100);
        Some(Self { speed, blend, start, key_time, tail, root })
    }

    /// The frame that a time is in, as the clip counts them: its tail is one.
    pub fn frame_at(&self, time: i64) -> i64 {
        time / self.tail.max(1)
    }

    pub fn duration(&self) -> i64 {
        self.keys() as i64 * self.key_time - self.key_time + self.tail
    }

    fn keys(&self) -> usize {
        self.root.len().saturating_sub(1)
    }

    /// Where the root has got to at a clip time, at an even pace inside each
    /// interval.
    pub fn root_at(&self, time: i64) -> [i32; 3] {
        let time = time.clamp(0, self.duration().max(0));
        let Some(last) = self.keys().checked_sub(1) else {
            return [0; 3];
        };
        let key = usize::try_from(time / self.key_time.max(1)).unwrap_or(0).min(last);
        let length = if key == last { self.tail } else { self.key_time }.max(1);
        let part = time - key as i64 * self.key_time;
        [0, 1, 2].map(|axis| {
            let (from, to) = (i64::from(self.root[key][axis]), i64::from(self.root[key + 1][axis]));
            (from + (to - from) * part / length) as i32
        })
    }

    /// How far one pass moves the body, along the floor.
    pub fn travel(&self) -> i64 {
        let end = self.root_at(self.duration());
        let start = self.root_at(0);
        let part = |axis: usize| f64::from(end[axis]) - f64::from(start[axis]);
        part(0).hypot(part(1)) as i64
    }

    /// The ground speed the original derives at load, per 1/30 s.
    pub fn ground_speed(&self) -> i64 {
        (self.speed * self.travel() * 100) / (self.duration().max(1) << 12)
    }
}

/// What strikes in one clip of an attack.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Strike {
    /// The spheres of its bone, in the bone's frame.
    pub spheres: Vec<([i32; 3], i32)>,
    /// The bone at every key.
    pub keys: Vec<[[i32; 4]; 3]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MonsterMoves {
    pub attacks: Vec<MonsterAttack>,
    /// The clip of each of its animation records.
    pub numbers: Vec<Option<usize>>,
    /// Of each attack, for the clips of its chain; empty without the model's clips.
    pub strikes: Vec<Vec<Strike>>,
    pub variants: Vec<VariantMoves>,
    pub ranged: Vec<Ranged>,
    /// `+0x23` and `+0x24`: the bones of its right and left hand, and where they are at rest.
    pub hands: [(usize, [i32; 3]); 2],
    /// Those bones at every key of each animation record, of the humans that are made with weapons.
    pub grips: Vec<[Vec<[[i32; 4]; 3]>; 2]>,
    /// `+0x17`: which of the objects of a level it can hide in.
    pub den: Option<usize>,
    /// What only the model of a hunter has.
    pub thrower: Option<crate::engine::flame_thrower::Thrower>,
    /// Indexed by animation record; `None` without a readable clip.
    pub clips: Vec<Option<MonsterClip>>,
    /// By animation record: how far it goes ahead in a frame, if its clip does not move it.
    pub glides: Vec<i32>,
    /// What only the models of humans have.
    pub manners: Option<crate::engine::monster_manners::Manners>,
    /// What only the model of a `vwraith` has.
    pub swoop: Option<crate::engine::swoop::Swoop>,
    /// The spheres that can be hit, where they are in the resting model.
    pub body: Vec<([i32; 3], i32)>,
    /// Where those spheres are at every key of each clip, by animation record;
    /// empty without a readable clip.
    pub postures: Vec<Vec<Vec<[i32; 3]>>>,
    /// The same of its bone 3.
    pub spines: Vec<Vec<[i32; 3]>>,
    /// The same of its bone 1.
    pub hips: Vec<Vec<[i32; 3]>>,
    /// The record of the clip it stands with.
    pub stands: Option<usize>,
    /// How high its bone 1 is above its root at rest: the water check's point.
    pub pelvis: i32,
    /// Its bone 3 at rest: the point an impaling marker holds.
    pub impaled_at: [i32; 3],
    /// Where its bone 3 is, seen from its bone 2, at every key of the clips it
    /// plays in his grip, by animation record: the point he holds.
    pub hung: BTreeMap<usize, Vec<[i32; 3]>>,
    /// `+0x18` and `+0x22`: the bone a dead body bleeds from, and the one that
    /// wounds without a striking body are at.
    pub bleeds: [usize; 2],
    /// `+0x20` and `+0x21`: the bones that its shadow lies between, if it has one.
    pub feet: Option<[usize; 2]>,
    /// `+0x25`: the bone that blood comes out of while a weapon goes through it, and
    /// `+0x26` and `+0x27`: the frames of that clip at which it bursts out and at which it runs.
    pub pierced: (usize, [i64; 2]),
    /// Where it burns.
    pub burns: BurningBones,
    /// How its body breaks when the Soul Reaver finishes it.
    pub splinters: Option<Splinters>,
    /// The glow of a creature of the spectral realm.
    pub aura: Option<crate::engine::glows::Glow>,
    /// What only the model of Melchiah has.
    pub melchiah: Option<crate::engine::melchiah::Traits>,
    /// What only the model of Kain has.
    pub kain: Option<crate::engine::kain::Traits>,
    /// What only the models of Zephon and of his legs have.
    pub zephon: Option<std::sync::Arc<crate::engine::zephon::Traits>>,
    /// What only the model of a vampire that swims has.
    pub swims: Option<std::sync::Arc<crate::engine::monster_swim::SwimTraits>>,
    /// What only the model of Rahab has.
    pub rahab: Option<std::sync::Arc<crate::engine::rahab::Traits>>,
    /// What only the model of Dumah has.
    pub dumah: Option<crate::engine::dumah::Traits>,
}

/// The bones of a burning body: `+0x1B`..`+0x1F` throw the flames, and a glow
/// goes from one bone to another along the back, the arms and the legs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BurningBones {
    pub flames: [usize; 5],
    /// `+0x1D` to `+0x20` and `+0x21`, `+0x1B` to `+0x23`, `+0x1C` to `+0x24`
    /// and `+0x19` to `+0x1D`.
    pub glows: [[usize; 2]; 5],
}

impl BurningBones {
    /// `+0x19` and `+0x21`: a dead body burns away from the one to the other.
    pub fn ends(&self) -> [usize; 2] {
        [self.glows[4][0], self.glows[1][1]]
    }

    fn read(data: &[u8], record: usize) -> Option<Self> {
        let bones = data.get(record..record + 0x28)?;
        let bone = |at: usize| usize::from(bones[at]);
        let glows = [[0x1D, 0x20], [0x1D, 0x21], [0x1B, 0x23], [0x1C, 0x24], [0x19, 0x1D]];
        Some(Self { flames: [0x1B, 0x1C, 0x1D, 0x1E, 0x1F].map(bone), glows: glows.map(|pair| pair.map(bone)) })
    }
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

fn i16_at(data: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(data.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn signed<const N: usize>(data: &[u8], at: usize) -> Option<[i8; N]> {
    let bytes: [u8; N] = data.get(at..at.checked_add(N)?)?.try_into().ok()?;
    Some(bytes.map(|byte| byte as i8))
}

impl MonsterAttack {
    fn parse(data: &[u8], at: usize) -> Option<Self> {
        let byte = |offset: usize| data.get(at + offset).copied();
        let count = usize::from(byte(0x0E)?).min(MAX_CHAIN);
        let chain = signed::<MAX_CHAIN>(data, at + 0x1B)?;
        Some(Self {
            distance: i16_at(data, at)?,
            height: i16_at(data, at + 2)?,
            push: [i16_at(data, at + 4)?.into(), byte(6)?.into()],
            damage: i64::from(byte(7)? as i8) << 8,
            bone: byte(8)?,
            opens: (usize::from(byte(0x0A)?), i64::from(byte(9)?)),
            closes: (usize::from(byte(0x0C)?), i64::from(byte(0x0B)?)),
            follows: i64::from(byte(0x0D)? as i8),
            chances: signed(data, at + 0x0F)?,
            chain: chain[..count].iter().filter_map(|&anim| usize::try_from(anim).ok()).collect(),
        })
    }
}

impl Ranged {
    fn parse(data: &[u8], at: usize) -> Option<Self> {
        let record = data.get(at..at + RANGED_STRIDE)?;
        let count = usize::from(record[0x0D]).min(RANGED_STRIDE - 0x0E);
        Some(Self {
            speed: i64::from(i16::from_le_bytes([record[0], record[1]])),
            farthest: i64::from(u16::from_le_bytes([record[2], record[3]])),
            opens: (usize::from(record[5]), i64::from(record[4])),
            bone: record[6],
            damage: i64::from(record[7]) << 8,
            what: crate::engine::thrown::Missile::of(record[8], record[9]),
            once: record[0x0B] != 0,
            chance: record[0x0C] as i8,
            chain: record[0x0E..][..count].iter().map(|&anim| usize::from(anim)).collect(),
            leaves: [0; 3],
        })
    }
}

/// The rests of every behaviour. The map at `map`, if there is one, names the
/// list of each; without one, or where it names none, it is the first. Behaviour
/// 0 keeps to the first of its list.
fn idles(data: &[u8], map: usize, table: &crate::monster_anim::MonsterAnimTable) -> Vec<Vec<(usize, u8)>> {
    let list = |behaviour: usize| match data.get(map + behaviour) {
        Some(&list) if map != 0 => usize::try_from(list as i8).unwrap_or(0),
        _ => 0,
    };
    let all = |behaviour: usize| table.idles_of(list(behaviour));
    (0..BEHAVIOURS).map(|behaviour| all(behaviour).into_iter().take(if behaviour == 0 { 1 } else { usize::MAX }).collect()).collect()
}

impl MonsterMoves {
    /// The body of a variant of this size, 4096 for that of the model. Its blows
    /// ([`Strike`]) and its steps stay as they are in the model.
    pub fn sized(mut self, scale: i16) -> Self {
        let sized = |side: i32| side * i32::from(scale) >> 12;
        for (centre, radius) in &mut self.body {
            (*centre, *radius) = (centre.map(sized), sized(*radius));
        }
        self.postures.iter_mut().flatten().chain(&mut self.spines).chain(&mut self.hips).flatten().for_each(|at| *at = at.map(sized));
        self.pelvis = sized(self.pelvis);
        self.impaled_at = self.impaled_at.map(sized);
        self.hung.values_mut().flatten().for_each(|at| *at = at.map(sized));
        self
    }

    /// Parse a monster model. `clips` is the model's `.SRA`; without it every
    /// clip is `None` and the monster stays where it is.
    pub fn parse(bytes: &[u8], clips: Option<&SraAnimation>) -> Option<Self> {
        let (data, _) = object::object_view(bytes)?;
        let record = u32_at(data, 0x1C)?;
        if record == 0 || u32_at(data, record)? != crate::monster_data::MONSTER_SIGNATURE as usize {
            return None;
        }
        let array = u32_at(data, record + VARIANT_LIST)?;
        let table = crate::monster_anim::MonsterAnimTable::parse(bytes);
        let variants = (0..usize::from(*data.get(record + 0x28)?))
            .map(|index| {
                let at = u32_at(data, array + 4 * index)?;
                let (map, combat) = (u32_at(data, at)?, u32_at(data, at + 8)?);
                let end = (map + ENUM_SPAN).min(data.len());
                let combat = if combat == 0 { None } else { Some(parse_combat(data, combat)?) };
                Some(VariantMoves {
                    walk_turn: i16_at(data, at + 0x1E)?,
                    run_turn: i16_at(data, at + 0x20)?,
                    flee_turn: i16_at(data, at + 0x22)?,
                    deepest: i16_at(data, at + 0x16)?,
                    enums: data.get(map..end)?.iter().map(|&byte| byte as i8).collect(),
                    combat,
                    vulns: match data.get(at + VULNS..at + VULNS + 5)? {
                        &[sun, fire, water, impale, sound] => Vulns { sun, fire, water, impale, sound },
                        _ => return None,
                    },
                    mark: data.get(at + MARK..at + MARK + 3)?.try_into().ok()?,
                    idles: table.as_ref().map_or_else(Vec::new, |table| idles(data, u32_at(data, at + IDLE_MAP).unwrap_or(0), table)),
                    spikes: Spikes {
                        min_range: i16_at(data, at + SPIKES)?,
                        max_range: i16_at(data, at + SPIKES + 2)?,
                        max_angle: i16_at(data, at + SPIKES + 4)?,
                        min_speed: i16_at(data, at + SPIKES + 6)?,
                        max_speed: i16_at(data, at + SPIKES + 8)?,
                        max_lift: i16_at(data, at + SPIKES + 10)?,
                    },
                })
            })
            .collect::<Option<Vec<_>>>()?;
        // The record has no attack count of its own in use here: read as many
        // as the variants name.
        let swoop = (u32_at(data, record + 0x10)? == crate::engine::monster_ghost::WRAITH as usize)
            .then(|| crate::engine::swoop::Swoop::read(data, u32_at(data, record + OWN)?, u32_at(data, record + OWN_CLIPS)?))
            .flatten();
        let listed = variants.iter().filter_map(|variant| variant.combat.as_ref());
        let count = listed.flat_map(|combat| combat.attacks.iter().chain(&combat.spring)).chain(swoop.as_ref().map(|swoop| &swoop.attack)).max().map_or(0, |last| last + 1);
        let list = u32_at(data, record + ATTACK_LIST)?;
        let attacks = (0..count)
            .map(|index| MonsterAttack::parse(data, list + index * ATTACK_STRIDE))
            .collect::<Option<Vec<_>>>()?;
        let list = u32_at(data, record + RANGED_LIST)?;
        let count = variants.iter().filter_map(|variant| variant.combat.as_ref()?.ranged).max().filter(|_| list != 0).map_or(0, |last| last + 1);
        let mut ranged: Vec<_> = (0..count).map_while(|index| Ranged::parse(data, list + index * RANGED_STRIDE)).collect();
        let list_of_clips = u32_at(data, record + ANIM_LIST)?;
        let animation = clips;
        let numbers: Vec<_> = (0..usize::from(*data.get(record + 0x2C)?)).map(|index| usize::try_from(*data.get(list_of_clips + index * ANIM_STRIDE + 0x0C)? as i8).ok()).collect();
        let variants = fill_reach(variants, &attacks);
        let clips: Vec<_> = (0..usize::from(*data.get(record + 0x2C)?))
            .map(|index| parse_clip(data.get(list_of_clips + index * ANIM_STRIDE..)?.get(..ANIM_STRIDE)?, clips?))
            .collect();
        let glides = clips.iter().enumerate().map(|(index, clip)| {
            let still = clip.as_ref().is_some_and(|clip| clip.travel() == 0);
            i16_at(data, list_of_clips + index * ANIM_STRIDE).filter(|_| still).map_or(0, i32::from)
        });
        let glides = glides.collect();
        let model = object::parse_object(bytes).ok();
        let bone = |index: usize| model.as_ref().and_then(|model| object::bone_rest_position(model, index)).unwrap_or_default();
        let (pelvis, impaled_at) = (bone(1)[2], bone(3));
        let gripped = variants.iter().flat_map(|variant| GRIP_ACTIONS.map(|action| variant.enums.get(action).copied()));
        let hung = gripped
            .filter_map(|anim| {
                let anim = usize::try_from(anim?).ok()?;
                let clip = usize::try_from(*data.get(list_of_clips + anim * ANIM_STRIDE + 0x0C)? as i8).ok()?;
                let keys = crate::player_moves::bone_keys(model.as_ref()?, animation?, clip, None)?;
                Some((anim, keys.iter().filter_map(|bones| hung_from(bones)).map(|at| at.map(|axis| axis.round() as i32)).collect()))
            })
            .collect();
        let spheres = object::spheres(bytes);
        let mut posed = BTreeMap::new();
        let strikes = attacks.iter().map(|attack| {
            let bone = usize::from(attack.bone);
            let spheres: Vec<_> = spheres.iter().filter(|sphere| sphere.id == object::STRIKES && sphere.bone == bone).map(|sphere| (sphere.centre, sphere.radius)).collect();
            let strike = |anim: &usize| {
                let clip = (*numbers.get(*anim)?)?;
                let keys = posed.entry(clip).or_insert_with(|| crate::player_moves::bone_keys(model.as_ref()?, animation?, clip, None));
                let keys = keys.as_ref()?.iter().map(|bones| Some(crate::player_moves::rows(bones.get(bone)?))).collect::<Option<_>>()?;
                Some(Strike { spheres: spheres.clone(), keys })
            };
            attack.chain.iter().map(strike).map(Option::unwrap_or_default).collect()
        });
        let strikes = strikes.collect();
        let flesh: Vec<_> = spheres.iter().filter(|sphere| sphere.id == object::BODY_SPHERE).collect();
        let mut posture = |clip: &Option<usize>| {
            let clip = (*clip).filter(|_| !flesh.is_empty())?;
            let keys = posed.entry(clip).or_insert_with(|| crate::player_moves::bone_keys(model.as_ref()?, animation?, clip, None));
            let place = |bones: &Vec<PoseMatrix>, sphere: &&object::Sphere| crate::player_moves::held_at(&[crate::player_moves::rows(bones.get(sphere.bone)?)], 1, sphere.centre, 0);
            keys.as_ref()?.iter().map(|bones| flesh.iter().map(|sphere| place(bones, sphere)).collect()).collect::<Option<Vec<_>>>()
        };
        let postures = numbers.iter().map(|clip| posture(clip).unwrap_or_default()).collect();
        let path = |clip: &Option<usize>, bone: usize| {
            let keys = posed.get(&(*clip)?)?.as_ref()?;
            keys.iter().map(|bones| Some(bones.get(bone)?.translation.map(|axis| axis.round() as i32))).collect::<Option<Vec<_>>>()
        };
        let [hips, spines] = [1, 3].map(|bone| numbers.iter().map(|clip| path(clip, bone).unwrap_or_default()).collect());
        let stands = table.and_then(|table| table.idle_anim());
        let hands = [HANDS, HANDS + 1].map(|at| data.get(record + at).map_or(0, |&hand| usize::from(hand))).map(|hand| (hand, bone(hand)));
        let armed = u32_at(data, record + 0x10).is_some_and(|flags| [HUNTER as usize, WORSHIPPER as usize].contains(&flags));
        let grip = |clip: &Option<usize>| {
            let keys = posed.get(&(*clip).filter(|_| armed)?)?.as_ref()?;
            Some(hands.map(|(hand, _)| keys.iter().filter_map(|bones| bones.get(hand).map(crate::player_moves::rows)).collect::<Vec<_>>()))
        };
        let grips = numbers.iter().map(|clip| grip(clip).unwrap_or_default()).collect();
        for throw in &mut ranged {
            let bone_then = || {
                let clip = (*numbers.get(*throw.chain.get(throw.opens.0)?)?)?;
                let keys = crate::player_moves::bone_keys(model.as_ref()?, animation?, clip, None)?;
                let bones = keys.get(usize::try_from(throw.opens.1).ok()?).or(keys.last())?;
                Some(bones.get(usize::from(throw.bone))?.translation.map(|axis| axis.round() as i32))
            };
            throw.leaves = bone_then().unwrap_or_else(|| bone(usize::from(throw.bone)));
        }
        let hunter = u32_at(data, record + 0x10).is_some_and(|flags| flags == HUNTER as usize);
        let thrower = ranged.get(1).filter(|_| hunter).and_then(|flames| {
            let own = u32_at(data, record + OWN).filter(|&own| own != 0)?;
            let clip = *numbers.get(*flames.chain.get(flames.opens.0)?)?;
            let keys = crate::player_moves::bone_keys(model.as_ref()?, animation?, clip?, None)?;
            let hand = |bones: &Vec<PoseMatrix>| {
                let hand = bones.get(hands[0].0)?;
                let [[xx, xy, _], [yx, yy, _], _] = hand.rotation;
                Some(Hand { at: hand.translation.map(|axis| axis.round() as i32), turn: [xx, xy, yx, yy].map(|part| (part * 4096.0).round() as i32) })
            };
            Some(crate::engine::flame_thrower::Thrower {
                lasts: u32_at(data, own)? as u64 * 33 * 60 / 1000,
                hands: keys.iter().filter_map(hand).collect(),
                key_time: i64::from(animation?.divisor_of(clip?).ok()?),
            })
        });
        let bleeds = [usize::from(*data.get(record + 0x18)?), usize::from(*data.get(record + 0x22)?)];
        let feet = [usize::from(*data.get(record + FEET)?), usize::from(*data.get(record + FEET + 1)?)];
        let feet = u32_at(data, 0).is_some_and(|flags| flags & HAS_SHADOW != 0).then_some(feet);
        let splinters = u32_at(data, record + SPLINTERS).filter(|&at| at != 0).and_then(|at| Splinters::read(data, at));
        let melchiah = crate::engine::melchiah::Traits::read(data, record);
        let mut kain = crate::engine::kain::Traits::read(data, record);
        for (fight, number) in crate::engine::kain::FROM_AFAR.into_iter().enumerate() {
            let (Some(kain), Some(attack)) = (&mut kain, attacks.get(number)) else { break };
            // Where the bone that fires is in the clips of the attack.
            let moves = |&anim: &usize| {
                let clip = usize::try_from(*data.get(list_of_clips + anim * ANIM_STRIDE + 0x0C)? as i8).ok()?;
                let keys = crate::player_moves::bone_keys(model.as_ref()?, animation?, clip, None)?;
                let at = keys.iter().filter_map(|bones| Some(bones.get(usize::from(attack.bone))?.translation.map(|axis| axis.round() as i32))).collect();
                Some(crate::engine::kain::Hand { anim, key_time: i64::from(animation?.divisor_of(clip).ok()?), at })
            };
            kain.hands[fight] = attack.chain.iter().filter_map(moves).collect();
            if kain.hands[fight].is_empty() {
                kain.hands[fight].push(crate::engine::kain::Hand { anim: 0, key_time: 1, at: vec![bone(usize::from(attack.bone))] });
            }
        }
        let zephon = crate::engine::zephon::Traits::read(data, record, bytes, model.as_ref(), animation, &numbers).map(std::sync::Arc::new);
        // In the water it bites with the first bone that strikes at all.
        let swims = crate::engine::monster_swim::SwimTraits::read(data, record).map(|mut swims| {
            let jaws = || {
                let sphere = spheres.iter().find(|sphere| sphere.id == object::STRIKES)?;
                let keys = crate::player_moves::bone_keys(model.as_ref()?, animation?, (*numbers.get(swims.bites_with()?)?)?, None)?;
                let keys = keys.iter().map(|bones| Some(crate::player_moves::rows(bones.get(sphere.bone)?))).collect::<Option<_>>()?;
                Some(Strike { spheres: vec![(sphere.centre, sphere.radius)], keys })
            };
            swims.jaws = jaws().unwrap_or_default();
            std::sync::Arc::new(swims)
        });
        let rahab = crate::engine::rahab::Traits::read(data, record, bytes, model.as_ref(), animation, &numbers).map(std::sync::Arc::new);
        let dumah = crate::engine::dumah::Traits::read(data, record);
        let pierced = (usize::from(*data.get(record + 0x25)?), [i64::from(*data.get(record + 0x26)?), i64::from(*data.get(record + 0x27)?)]);
        let aura = crate::engine::monster_ghost::aura(data, record);
        let manners = crate::engine::monster_manners::Manners::read(data, record);
        let den = usize::try_from(*data.get(record + 0x17)? as i8).ok();
        Some(Self { numbers, manners, den, postures, spines, hips, stands, ranged, hands, grips, thrower, aura, melchiah, kain, zephon, swims, rahab, dumah, splinters, attacks, strikes, variants, clips, glides, swoop, body: object::body_spheres(bytes), pelvis, impaled_at, hung, bleeds, feet, pierced, burns: BurningBones::read(data, record)? })
    }

    pub fn clip(&self, anim: usize) -> Option<&MonsterClip> {
        self.clips.get(anim)?.as_ref()
    }

    /// Its body spheres at a time of the clip of record `anim`, in the model's frame.
    pub fn body_at(&self, anim: usize, time: i64) -> Option<Vec<([i32; 3], i32)>> {
        let (from, to, between) = self.keys_at(&self.postures, anim, time)?;
        Some(from.iter().zip(to).map(|(from, to)| between(from, to)).zip(&self.body).map(|(at, &(_, radius))| (at, radius)).collect())
    }

    /// Its bone 3 at a time of that clip, in the model's frame.
    pub fn spine_at(&self, anim: usize, time: i64) -> Option<[i32; 3]> {
        let (from, to, between) = self.keys_at(&self.spines, anim, time)?;
        Some(between(from, to))
    }

    /// The same of its bone 1.
    pub fn hip_at(&self, anim: usize, time: i64) -> Option<[i32; 3]> {
        let (from, to, between) = self.keys_at(&self.hips, anim, time)?;
        Some(between(from, to))
    }

    /// Its right or left hand in a clip of its own.
    pub fn grip_at(&self, anim: usize, time: i64, hand: usize) -> Option<[[i32; 4]; 3]> {
        let keys = &self.grips.get(anim)?[hand];
        let key = usize::try_from(time / self.clip(anim)?.key_time.max(1)).ok()?;
        keys.get(key).or(keys.last()).copied()
    }

    /// The keys of a clip before and after `time`, and what is between two of their points then.
    fn keys_at<'a, T>(&self, clips: &'a [Vec<T>], anim: usize, time: i64) -> Option<(&'a T, &'a T, impl Fn(&[i32; 3], &[i32; 3]) -> [i32; 3] + use<T>)> {
        let (keys, step) = (clips.get(anim)?, self.clip(anim)?.key_time.max(1));
        let key = usize::try_from(time / step).ok()?.min(keys.len().checked_sub(1)?);
        let part = (time - key as i64 * step).min(step);
        let between = move |from: &[i32; 3], to: &[i32; 3]| [0, 1, 2].map(|axis| from[axis] + (i64::from(to[axis] - from[axis]) * part / step) as i32);
        Some((&keys[key], keys.get(key + 1).unwrap_or(&keys[key]), between))
    }

    /// The `--monster-moves` report of one model.
    pub fn lines(&self, name: &str) -> Vec<String> {
        let mut lines = vec![format!("moves {name} attacks={} clips={}", self.attacks.len(), self.clips.iter().flatten().count())];
        let (bone, [bursts, runs]) = self.pierced;
        lines.push(format!("  pierced bone={bone} bursts={bursts} runs={runs}"));
        for (index, variant) in self.variants.iter().enumerate() {
            // The clips of a weapon going in, once it is in, and of a thrown one.
            let ways = [0x0D, 0x16, 0x19].map(|number| {
                let anim = variant.enums.get(number).and_then(|&anim| usize::try_from(anim).ok());
                anim.and_then(|anim| Some((anim, self.clip(anim)?))).map_or("-".to_string(), |(anim, clip)| format!("{anim}:{}", clip.frame_at(clip.duration())))
            });
            lines.push(format!("  variant {index} pierced clips={}", ways.join(",")));
            let gait = |number: usize| {
                let anim = variant.enums.get(number).and_then(|&anim| usize::try_from(anim).ok());
                anim.and_then(|anim| self.clip(anim)).map_or(0, MonsterClip::ground_speed)
            };
            let combat = variant.combat.as_ref().map_or_else(
                || "-".to_string(),
                |combat| format!("reach={} crowded={} hold={} attacks={:?}", combat.reach, combat.crowded, combat.hold_ms, combat.attacks),
            );
            let vulns = variant.vulns;
            lines.push(format!(
                "  variant {index} walk={}/{} run={}/{} {combat} vulns=sun{}/fire{}/water{}/impale{}",
                gait(2), variant.walk_turn, gait(3), variant.run_turn, vulns.sun, vulns.fire, vulns.water, vulns.impale
            ));
        }
        for (index, attack) in self.attacks.iter().enumerate() {
            let chain = attack.chain.iter().filter_map(|&anim| self.clip(anim));
            let (time, travel) = chain.fold((0, 0), |(time, travel), clip| {
                (time + clip.duration() * 0x1000 / clip.speed.max(1), travel + clip.travel())
            });
            lines.push(format!(
                "  attack {index} distance={} height={} damage=0x{:x} bone={} hit={:?}..{:?} ms={} travel={travel}",
                attack.distance, attack.height, attack.damage, attack.bone, attack.opens, attack.closes, time / 3
            ));
        }
        for (index, ranged) in self.ranged.iter().enumerate() {
            lines.push(format!(
                "  ranged {index} farthest={} damage=0x{:x} bone={} thrown={:?} chance={} clips={:?} what={:?} once={} leaves={:?}",
                ranged.farthest, ranged.damage, ranged.bone, ranged.opens, ranged.chance, ranged.chain, ranged.what, ranged.once, ranged.leaves
            ));
        }
        if let Some(thrower) = &self.thrower {
            let ways: Vec<_> = thrower.hands.iter().map(|hand| (hand.at, (hand.points(0) + 0x800 & 0xFFF) - 0x800)).collect();
            lines.push(format!("  flames ticks={} hand={} ways={ways:?}", thrower.lasts, self.hands[0].0));
        }
        lines
    }
}

/// Where a body's bone 3 is, seen from its bone 2. He holds it by the first
/// one, with the second turned as his hand is.
pub fn hung_from(bones: &[PoseMatrix]) -> Option<[f32; 3]> {
    let (turn, at) = (bones.get(2)?.rotation, bones.get(3)?.translation);
    Some([0, 1, 2].map(|row| (0..3).map(|axis| turn[axis][row] * at[axis]).sum()))
}

fn fill_reach(mut variants: Vec<VariantMoves>, attacks: &[MonsterAttack]) -> Vec<VariantMoves> {
    for combat in variants.iter_mut().filter_map(|variant| variant.combat.as_mut()) {
        if combat.reach == 0 {
            let longest = combat.attacks.iter().map(|&index| attacks[index].distance).max();
            combat.reach = longest.unwrap_or(0).max(0).saturating_add(200);
        }
    }
    variants
}

fn parse_combat(data: &[u8], at: usize) -> Option<MonsterCombat> {
    let count = usize::from(*data.get(at + 0x1D)?);
    let attacks = data.get(at + 0x2C..at + 0x2C + count)?;
    Some(MonsterCombat {
        health: i64::from(*data.get(at + 0x1C)? as i8) << 8,
        stun_ms: i16_at(data, at)?,
        weak_ms: i16_at(data, at + 2)?,
        regain: i16_at(data, at + 4)?,
        hold_ms: i16_at(data, at + 8)?,
        threat: [i16_at(data, at + 0x10)?, i16_at(data, at + 0x12)?],
        reach: i16_at(data, at + 0x0A)?,
        ally_apart: i16_at(data, at + 0x0E)?,
        crowded: i16_at(data, at + 0x14)?,
        drink: Drink { rate: i16_at(data, at + 0x16)?, within: i16_at(data, at + 0x18)?, lasts_ms: i16_at(data, at + 0x1A)? },
        dodge: signed(data, at + 0x20)?,
        attacks: attacks.iter().map(|&index| usize::from(index)).collect(),
        ranged: usize::try_from(*data.get(at + 0x1E)? as i8).ok(),
        spring: usize::try_from(*data.get(at + 0x1F)? as i8).ok(),
    })
}

fn parse_clip(record: &[u8], animation: &SraAnimation) -> Option<MonsterClip> {
    let clip = usize::try_from(record[0x0C] as i8).ok()?;
    let speed = i64::from(u16::from_le_bytes([record[4], record[5]]));
    MonsterClip::read(animation, clip, speed, i64::from(record[6]), i64::from(record[7]))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A clip of two intervals of 100 units that moves 30 and then 10 ahead.
    pub(crate) fn clip() -> MonsterClip {
        let root = vec![[0, 0, 0], [0, -30, 0], [0, -40, 0]];
        MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 50, root }
    }

    #[test]
    fn the_root_moves_evenly_inside_each_interval_and_the_tail_is_shorter() {
        let clip = clip();
        assert_eq!(clip.duration(), 150);
        assert_eq!(clip.root_at(50), [0, -15, 0]);
        assert_eq!(clip.root_at(125), [0, -35, 0]);
        assert_eq!(clip.root_at(900), [0, -40, 0], "it stays at the end");
        assert_eq!(clip.travel(), 40);
        assert_eq!(clip.ground_speed(), 26);
    }

    #[test]
    fn attacks_and_combat_distances_parse_from_the_model() {
        let bytes = crate::monster_data::tests::synthetic_monster(0, &[(640, 240, 2, 6, false)]);
        let moves = MonsterMoves::parse(&bytes, None).expect("moves");
        let combat = moves.variants[0].combat.as_ref().expect("combat");
        assert_eq!((combat.reach, combat.crowded), (600, 500), "a stored 0 reaches past the longest attack");
        assert_eq!((combat.attacks.as_slice(), combat.dodge[5]), ([0].as_slice(), 100));
        let attack = &moves.attacks[0];
        assert_eq!((attack.distance, attack.height, attack.damage, attack.bone), (400, 300, 0x500, 18));
        assert_eq!((attack.opens, attack.closes), ((0, 2), (0, 7)));
        assert_eq!((attack.chances[3], attack.chain.as_slice()), (70, [1].as_slice()));
        assert_eq!(moves.variants[0].enums[3], 4);
        let record: Vec<u8> = (0..0x28).collect();
        let burns = BurningBones::read(&record, 0).expect("bones");
        assert_eq!((burns.flames, burns.glows[2]), ([0x1B, 0x1C, 0x1D, 0x1E, 0x1F], [0x1B, 0x23]));
    }

    #[test]
    fn a_bigger_variant_has_a_bigger_body() {
        let hung = [(4, vec![[0, 0, 700]])].into();
        let postures = vec![vec![vec![[0, 0, 200]]]];
        let moves = MonsterMoves { body: vec![([100, 0, -400], 80)], postures, spines: vec![vec![[0, 0, 400]]], pelvis: 300, impaled_at: [0, 20, 500], hung, ..MonsterMoves::default() };
        assert_eq!(moves.clone().sized(0x1000), moves);
        let big = moves.sized(0x1800);
        assert_eq!((big.body, big.pelvis, big.impaled_at), (vec![([150, 0, -600], 120)], 450, [0, 30, 750]));
        assert_eq!((&big.hung[&4], &big.postures[0][0], big.spines[0][0]), (&vec![[0, 0, 1050]], &vec![[0, 0, 300]], [0, 0, 600]));
    }
}
