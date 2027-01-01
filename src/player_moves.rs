//! Raziel's attacks and the clips they play (`docs/notes/player-combat.md`).
//!
//! The player model lists combos: rows of attack records that follow each other
//! while the button is pressed in time. What moves him and when his hands can
//! hit is in the clips of `RAZIEL.SRA`, not in the records.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::bone_hierarchy::BoneHierarchy;
use crate::engine::frame::posture::{Spheres, between};
use crate::engine::glyphs::RiteStep;
use crate::engine::reaver::Blade;
use crate::engine::weapons::Means;
use crate::monster_moves::MonsterClip;
use crate::object::{self, ObjectModel};
use crate::pose;
use crate::sra::SraAnimation;

const COMBO_LIST: usize = 0x10;
const COMBO_LIST_END: usize = 0x14;
/// Records read from one combo; the shipped ones have up to three.
const MAX_STEPS: usize = 8;
/// The event type that switches the hands, and its two actions.
const HAND_EVENT: u8 = 2;
const HANDS_ON: u16 = 1;
const HANDS_OFF: u16 = 2;
/// The action of that event that marks a point of the clip.
const MARK: u16 = 5;
/// The clips of the three gaits, slowest first, and each one's first mark.
const STEP_CLIPS: [(usize, u16); 3] = [(123, 0), (124, 4), (2, 8)];
/// The bones of his two hands, in the order of the mask's bits.
pub const HAND_BONES: [usize; 2] = [31, 41];

/// The clips of a blow that he takes, a light one and a strong one.
const FLINCHES: [usize; 2] = [125, 56];
const FLINCH_BLEND: u8 = 2;

/// The combo of bare hands, standing and on the run.
pub const STANDING: usize = 0;
pub const RUNNING: usize = 10;
/// The attack with which he jumps at the enemy that he faces.
pub const LUNGE: usize = 5;

/// `block + 0x1C`: his gait records with nothing in hand
/// (`docs/notes/raziel-animation.md` §3c). Each is 8 bytes: the clip of each
/// of the three sections, the blend-in, the mode (`2` loops), the alpha and
/// a 16-bit start frame. `+0x00` starts a walk, `+0x08` sneaks and `+0x10` ends
/// a walk.
const GAITS: usize = 0x1C;
const START_GAIT: usize = 0x00;
const SNEAK_GAIT: usize = 0x08;
const STOP_GAIT: usize = 0x10;
/// The same table's records of the moves on a wall: up, down, to his left
/// and to his right (`docs/notes/wall-climbing.md`).
/// The record of the finishing blow of the Soul Reaver.
const REAVE_GAIT: usize = 0xC0;
const CLIMB_GAITS: [usize; 4] = [0xC8, 0xD0, 0xD8, 0xE0];
/// The clips of taking hold of a wall, holding still on it and stopping a
/// move there, all with 3 blend frames.
const WALL_GRAB: usize = 75;
const WALL_HOLD: usize = 76;
const WALL_STOP: usize = 106;
const WALL_BLEND: u8 = 3;
/// At a ledge: taking hold (3 blend frames, once), hanging (3, loop; nothing
/// on the third section) and pulling up (2, once) (`docs/notes/ledges.md`).
const LEDGE_GRAB: usize = 7;
const LEDGE_HOLD: usize = 6;
const LEDGE_PULL: usize = 8;
/// The frame of the first where it starts when he was falling.
const LEDGE_GRAB_FALLING: i64 = 4;

/// The swim tuning: the words from `+0x44` of the player data block
/// (`docs/notes/swimming.md`).
const SWIM_TUNING: usize = 0x44;
/// The clips that turn him on the spot, to his left and to his right, with
/// their blend-in.
pub const TURN_CLIPS: [usize; 2] = [53, 54];
const TURN_BLEND: u8 = 2;
/// The clip that walks crouched, and its blend-in.
const CROUCH_WALK: usize = 74;
const CROUCH_WALK_BLEND: u8 = 3;

/// Pushing against a wall, stepping back from it, and going through bars, with
/// their blend-in (`docs/notes/bars.md`).
const SHOVES: [(usize, u8); 3] = [(81, 10), (82, 3), (108, 5)];

/// What he does when he has stood idle for long.
pub const FIDGET_CLIP: usize = 24;
pub const FIDGET_BLEND: i64 = 3;

/// One 36-byte attack record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerAttack {
    /// `+0x00`: the clip, and `+0x01` its blend-in in 1/30 s.
    pub clip: usize,
    pub blend: u8,
    /// `+0x03`: the blend-in of the idle clip after it.
    pub leave: u8,
    /// `+0x04`: the frame a queued next attack starts at.
    pub follow: i64,
    /// `+0x05`: presses from this frame on queue the next attack.
    pub accept: i64,
    /// `+0x0F` and `+0x20`: how long and how far it pushes back.
    pub push_frames: i64,
    pub push_distance: i64,
    /// `+0x22`: the damage in `0x1000` units.
    pub damage: i64,
    /// `+0x08`: the hands that draw blood when it lands, a bit each.
    pub hands: u8,
    /// `+0x0B` to `+0x0E`, `+0x12` to `+0x1B`: the light its blow leaves.
    pub trail: TrailRecord,
}

/// The light that a blow or an effect leaves between two bones
/// (`docs/notes/particles.md` §9). Times are in 1/30 s.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrailRecord {
    pub bones: [usize; 2],
    /// How long it is made, if it ends, and how long each piece stays.
    pub lasts: Option<i32>,
    pub stays: i32,
    /// How much of its light is gone from the start, of `0x1000`.
    pub gone: i32,
    /// What it starts with and what it turns into.
    pub colours: [[u8; 3]; 2],
}

/// What the hands do during a clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttackClip {
    pub motion: MonsterClip,
    /// `(clip time, hands, on)` in time order; a hand is a bit.
    pub switches: Vec<(i64, u16, bool)>,
    /// Where each hand's sphere is at every key, in the model's frame.
    pub hands: [Vec<[i32; 3]>; 2],
    /// Bone 49, which holds a weapon, at every key: its rotation (`0x1000`
    /// = 1) and its place, a row each.
    pub held: Vec<[[i32; 4]; 3]>,
    /// The same for the bone that the Soul Reaver is on.
    pub arm: Vec<[[i32; 4]; 3]>,
}

impl AttackClip {
    /// The hands that can hit at a clip time.
    pub fn open_hands(&self, time: i64) -> u16 {
        let past = self.switches.iter().take_while(|&&(at, _, _)| at <= time);
        past.fold(0, |open, &(_, hands, on)| if on { open | hands } else { open & !hands })
    }

    /// Whether the hands have done their work at a clip time.
    pub fn spent(&self, time: i64) -> bool {
        self.switches.iter().any(|&(at, _, on)| !on && at <= time)
    }

    /// Where a hand's sphere is at a clip time.
    pub fn hand_at(&self, hand: usize, time: i64) -> Option<[i32; 3]> {
        let keys = self.hands.get(hand)?;
        let step = self.motion.key_time.max(1);
        let key = usize::try_from(time / step).ok()?.min(keys.len().checked_sub(1)?);
        let (from, to) = (keys[key], *keys.get(key + 1).unwrap_or(&keys[key]));
        let part = (time - key as i64 * step).min(step);
        Some([0, 1, 2].map(|axis| {
            let (from, to) = (i64::from(from[axis]), i64::from(to[axis]));
            (from + (to - from) * part / step) as i32
        }))
    }

    /// Where a point of a held weapon is at a clip time, in the model's frame.
    pub fn held_at(&self, point: [i32; 3], time: i64) -> Option<[i32; 3]> {
        held_at(&self.held, self.motion.key_time, point, time)
    }

    /// The same for a point of the Soul Reaver.
    pub fn blade_at(&self, point: [i32; 3], time: i64) -> Option<[i32; 3]> {
        held_at(&self.arm, self.motion.key_time, point, time)
    }
}

/// Where a point that hangs from a bone is at a clip time, by the bone's
/// matrices at every key.
pub(crate) fn held_at(keys: &[[[i32; 4]; 3]], key_time: i64, point: [i32; 3], time: i64) -> Option<[i32; 3]> {
    let place = |node: &[[i32; 4]; 3]| {
        node.map(|row| ((0..3).map(|axis| i64::from(row[axis]) * i64::from(point[axis])).sum::<i64>() >> 12) as i32 + row[3])
    };
    let step = key_time.max(1);
    let key = usize::try_from(time / step).ok()?.min(keys.len().checked_sub(1)?);
    let (from, to) = (place(&keys[key]), place(keys.get(key + 1).unwrap_or(&keys[key])));
    let part = (time - key as i64 * step).min(step);
    Some([0, 1, 2].map(|axis| {
        let (from, to) = (i64::from(from[axis]), i64::from(to[axis]));
        (from + (to - from) * part / step) as i32
    }))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlayerMoves {
    pub combos: Vec<Vec<PlayerAttack>>,
    /// The colours of the trail of a weapon that burns (`+0x04`, `+0x08`).
    pub fire_trail: [[u8; 3]; 2],
    pub clips: BTreeMap<usize, AttackClip>,
    /// The radius of each hand's sphere.
    pub hand_radius: [i32; 2],
    /// How long [`FIDGET_CLIP`] takes, in ticks; `0` without it.
    pub fidget_ticks: u64,
    /// How long his clip of taking hold of a block takes, in ticks.
    pub grab_ticks: u64,
    /// The same for leaning on it, and for shoving it.
    pub lean_ticks: u64,
    pub shove_ticks: u64,
    /// How long his clip after a blow rolled a block over takes, in ticks.
    pub flip_ticks: u64,
    /// The same when it tipped the block up a wall.
    pub tip_ticks: u64,
    /// The clips that start, end and turn his walk.
    pub gaits: Option<Gaits>,
    /// The clips of climbing a wall.
    pub climbs: Option<Climbs>,
    /// The clips at a ledge: taking hold, hanging, pulling up, and taking hold in a fall.
    pub ledges: Option<[Gait; 4]>,
    /// Pushing against a wall, stepping back, and going through bars.
    pub shoves: Option<[Gait; 3]>,
    /// The swim clips and tuning.
    pub swims: Option<Swims>,
    /// The clips of the soul suck state.
    pub devours: Option<Devours>,
    /// The clips of the grab state.
    pub grips: Option<Grips>,
    /// The torso clips that pick up and put down a weapon of each class
    /// (`docs/notes/weapons.md` §3); `None` where the class has none.
    pub lifts: Vec<Option<Gait>>,
    pub drops: Vec<Option<Gait>>,
    /// The same from the crouch, where he stays down.
    pub lays: Vec<Option<Gait>>,
    /// Bone 49 at the end of each of `drops` and `lays`, when the weapon leaves it.
    pub opens: [Vec<Option<[[i32; 4]; 3]>>; 2],
    /// Going down to the crouch with each weapon class; the first has bare hands.
    pub sinks: Vec<Option<Gait>>,
    /// Running a vampire through with a staff (`docs/notes/weapons.md` §6).
    pub stab: Option<Gait>,
    /// Setting fire to one with a torch.
    pub torch: Option<Gait>,
    /// The same two on one that is well: they fail.
    pub missed: [Option<Gait>; 2],
    /// The two spheres of his body along each clip.
    pub bodies: Vec<BodyKeys>,
    /// Facing an enemy.
    pub stances: Option<Stances>,
    /// His chest and head with a weapon of class 1, 2 or 3 or with the Soul Reaver.
    pub armed: [Arc<Armed>; 4],
    /// Reeling from a light blow and from a strong one.
    pub flinches: [Option<Gait>; 2],
    /// Finishing a monster with the Soul Reaver, and its blade.
    pub reave: Option<Gait>,
    pub blade: Option<Blade>,
    /// Throwing a weapon of class 1, 2 and 3.
    pub tosses: Vec<Option<TossMoves>>,
    /// Throwing the force bolt.
    pub force: Option<TossMoves>,
    /// Throwing the bolt of the Soul Reaver.
    pub shot: Option<TossMoves>,
    /// What he does for each power of the glyphs, from the first
    /// (`docs/notes/glyphs.md`).
    pub rites: Vec<Vec<RiteStep>>,
    /// His bone 49 at rest: the node a weapon in his hand hangs from.
    pub hand: [i32; 3],
    /// How high the bone that the Soul Reaver is on is at rest: water there puts out
    /// its fire.
    pub wrist: i32,
    /// How high his bone 1 (the pelvis) is above his root at rest; the
    /// water depth is measured there.
    pub pelvis: i32,
}

/// One gait record and the motion of its first section's clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gait {
    pub clips: [usize; 3],
    pub blend: u8,
    /// The record's mode is `2`: the clip loops.
    pub looping: bool,
    pub motion: MonsterClip,
}

impl Gait {
    fn parse(record: &[u8], animation: &SraAnimation) -> Option<Self> {
        let clips = [record[0], record[1], record[2]].map(usize::from);
        Some(Self { looping: *record.get(4)? == 2, ..Self::of(clips, *record.get(3)?, animation)? })
    }

    fn of(clips: [usize; 3], blend: u8, animation: &SraAnimation) -> Option<Self> {
        let motion = MonsterClip::read(animation, clips[0], 0x1000, i64::from(blend), 0)?;
        Some(Self { clips, blend, looping: false, motion })
    }
}

/// Raziel's swim tuning, from his data block (`docs/notes/swimming.md`).
/// Speeds are units per 1/30 s frame, accelerations per frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SwimTuning {
    pub fall_damping: i64,
    /// The water rocks him: how much of a circle in a frame, and how far.
    pub water_frequency: i64,
    pub water_amplitude: i64,
    pub under_deceleration: i64,
    pub under_kick_velocity: i64,
    pub under_kick_accel: i64,
    pub under_velocity: i64,
    pub under_kick_decel: i64,
    pub coil_velocity: i64,
    pub coil_deceleration_in: i64,
    pub coil_deceleration_out: i64,
    pub shot_velocity: i64,
    pub shot_acceleration_in: i64,
    pub shot_acceleration_out: i64,
    pub surf_velocity: i64,
    pub surf_acceleration_in: i64,
    pub surf_acceleration_out: i64,
    pub surf_kick_velocity: i64,
    pub surf_kick_accel: i64,
    pub surf_min_rotation: i64,
    pub surf_max_rotation: i64,
    pub surf_kick_decel: i64,
    /// How fast he goes with the sneak button, of 4096.
    pub stealth: i64,
}

/// The swim clips, each with the blend its state switches it in with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Swims {
    pub tuning: SwimTuning,
    /// Under water: floating (63, the head 61) after a stroke and after a
    /// kick, the kick (68) and the stroke (60).
    pub float: Gait,
    pub float_after_kick: Gait,
    pub kick: Gait,
    pub stroke: Gait,
    /// At the surface: treading (61), the kick (66) and the stroke (62).
    pub tread: Gait,
    pub surf_kick: Gait,
    pub surf_stroke: Gait,
    /// The dive from the surface (64, once), the coil (65) and the dart out
    /// of it (67, once).
    pub dive: Gait,
    pub coil: Gait,
    pub dart: Gait,
}

impl Swims {
    fn strokes(&self) -> [&Gait; 10] {
        [&self.float, &self.float_after_kick, &self.kick, &self.stroke, &self.tread, &self.surf_kick, &self.surf_stroke, &self.dive, &self.coil, &self.dart]
    }
}

fn swims(data: &[u8], block: usize, animation: &SraAnimation) -> Option<Swims> {
    let word = |index: usize| -> Option<i64> {
        let at = block + SWIM_TUNING + 4 * index;
        Some(i64::from(i32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?)))
    };
    let tuning = SwimTuning {
        fall_damping: word(0)?,
        water_frequency: word(1)?,
        water_amplitude: word(2)?,
        under_deceleration: word(3)?,
        under_kick_velocity: word(4)?,
        under_kick_accel: word(5)?,
        under_velocity: word(6)?,
        under_kick_decel: word(7)?,
        coil_velocity: word(9)?,
        coil_deceleration_in: word(10)?,
        coil_deceleration_out: word(11)?,
        shot_velocity: word(12)?,
        shot_acceleration_in: word(13)?,
        shot_acceleration_out: word(14)?,
        surf_velocity: word(15)?,
        surf_acceleration_in: word(16)?,
        surf_acceleration_out: word(17)?,
        surf_kick_velocity: word(18)?,
        surf_kick_accel: word(19)?,
        surf_min_rotation: word(20)?,
        surf_max_rotation: word(21)?,
        surf_kick_decel: word(22)?,
        stealth: word(8)?,
    };
    let gait = |clips: [usize; 3], blend: u8| Some(Gait { looping: true, ..Gait::of(clips, blend, animation)? });
    let once = |clips: [usize; 3], blend: u8| Gait::of(clips, blend, animation);
    Some(Swims {
        tuning,
        float: gait([63, 63, 61], 16)?,
        float_after_kick: gait([63, 63, 61], 8)?,
        kick: gait([68; 3], 5)?,
        stroke: gait([60; 3], 12)?,
        tread: gait([61; 3], 9)?,
        surf_kick: gait([66; 3], 5)?,
        surf_stroke: gait([62; 3], 3)?,
        dive: once([64; 3], 3)?,
        coil: gait([65; 3], 9)?,
        dart: once([67; 3], 3)?,
    })
}

/// He faces an enemy (`docs/notes/facing-an-enemy.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stances {
    pub stand: Gait,
    /// Stepping toward it, to his right, back and to his left.
    pub walks: [Gait; 4],
    /// Jumping to his right, back and to his left.
    pub dodges: [Gait; 3],
}

/// The clip of his legs while he stands facing an enemy.
pub const STANCE: usize = 55;

/// By the clip of his legs, the ones of his chest and his head with something in
/// hand (`docs/notes/raziel-animation.md` §3a).
pub type Armed = BTreeMap<usize, [usize; 2]>;

/// `block + 0x18`: groups of four rows, one of each class. Each is laid out as a
/// gait record.
const ARMED_ROWS: usize = 0x18;
const ARMED_GROUPS: usize = 27;
/// His chest when he stands idle, which is in the code.
const ARMED_IDLE: [usize; 4] = [50, 84, 98, 117];

/// A group for each weapon class, from 1 on. It lasts as long as the clip of his chest.
fn armed_once(group: usize, data: &[u8], block: usize, animation: &SraAnimation) -> Vec<Option<Gait>> {
    let rows = u32_at(data, block + ARMED_ROWS).filter(|&rows| rows != 0);
    let gait = |class: usize| {
        let row = data.get(rows? + group + 8 * class..)?.get(..4)?;
        let clips = [row[0], row[1], row[2]].map(usize::from);
        Some(Gait { clips, ..Gait::of([clips[1]; 3], row[3], animation)? })
    };
    std::iter::once(None).chain((0..4).map(gait)).collect()
}

fn armed(data: &[u8], block: usize) -> [Arc<Armed>; 4] {
    let rows = u32_at(data, block + ARMED_ROWS).filter(|&rows| rows != 0);
    [0, 1, 2, 3].map(|class| {
        let mut clips = Armed::from([(0, [ARMED_IDLE[class], 0])]);
        for group in 0..ARMED_GROUPS {
            if let Some(row) = rows.and_then(|rows| data.get(rows + 0x20 * group + 8 * class..)?.get(..3)) {
                // The crouch comes before what he plays when he lays a thing down.
                clips.entry(usize::from(row[0])).or_insert([row[1], row[2]].map(usize::from));
            }
        }
        Arc::new(clips)
    })
}

/// Where the two spheres of his body are at every key of a clip, in the model's
/// frame, and the time between keys.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BodyKeys {
    pub keys: Vec<Spheres>,
    pub key_time: u64,
}

impl BodyKeys {
    pub fn at(&self, time: u64, looping: bool) -> Option<Spheres> {
        let (count, step) = (self.keys.len(), self.key_time.max(1));
        let key = usize::try_from(time / step).ok()?;
        let (key, next, part) = match looping {
            _ if count == 0 => return None,
            true => (key % count, (key + 1) % count, time % step),
            false if key + 1 >= count => (count - 1, count - 1, 0),
            false => (key, key + 1, time % step),
        };
        Some(between(&self.keys[key], &self.keys[next], part, step))
    }
}

fn body_in(model: &ObjectModel, animation: &SraAnimation, spheres: &[object::Sphere], clip: usize) -> Option<BodyKeys> {
    let body: Vec<_> = spheres.iter().filter(|sphere| sphere.id == object::BODY_SPHERE).collect();
    let [first, second] = body[..] else { return None };
    // The parents of a bone come before it: those after the last are not needed.
    let bones = model.bones.get(..=first.bone.max(second.bone))?;
    let hierarchy = BoneHierarchy::from_parents(bones.iter().map(|bone| bone.parent as i16).collect());
    let locals: Vec<[f32; 3]> = bones.iter().map(|bone| bone.local.map(f32::from)).collect();
    let body = |key| {
        let slots = animation.poses(&animation.decode_clip_index(clip, key).ok()?);
        let world = pose::compose_with_locals(&hierarchy, &slots, &locals);
        let place = |sphere: &object::Sphere| Some((held_at(&[rows(world.get(sphere.bone)?)], 1, sphere.centre, 0)?, sphere.radius));
        Some([place(first)?, place(second)?])
    };
    let keys = (0..animation.frame_count_of(clip).ok()?).map(body).collect::<Option<_>>()?;
    Some(BodyKeys { keys, key_time: u64::try_from(animation.divisor_of(clip).ok()?).ok()? })
}

fn stances(animation: &SraAnimation) -> Option<Stances> {
    let gait = |clip: usize, blend: u8, looping: bool| Some(Gait { looping, ..Gait::of([clip; 3], blend, animation)? });
    let walk = |clip: usize| gait(clip, 4, true);
    let dodge = |clip: usize| gait(clip, 0, false);
    Some(Stances { stand: gait(STANCE, 6, true)?, walks: [walk(12)?, walk(15)?, walk(13)?, walk(14)?], dodges: [dodge(93)?, dodge(91)?, dodge(92)?] })
}

/// The soul suck state (`docs/notes/souls.md` §3). His upper body plays
/// them; the other two sections stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Devours {
    /// Raising the hands, and raising them with something in them or with the
    /// Soul Reaver; their events at [`DEVOUR_FROM`] start the suck.
    pub draw: Gait,
    pub armed: Gait,
    pub hold: Gait,
    /// A soul reached him.
    pub gulp: Gait,
    /// The button let go.
    pub close: Gait,
    /// How high his bone 15, which the souls fly to, is at rest.
    pub height: i32,
    pub reach: Reach,
}

/// Where his bone 15 is, while his chest plays one clip and his legs another, in his
/// model's frame.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reach {
    /// His bones 1 and 2 at every key of the clips of his legs, and how long a key is.
    pub hips: BTreeMap<usize, (Vec<[[[i32; 4]; 3]; 2]>, i64)>,
    /// His bone 15 from his bone 1, for the clips of his chest.
    pub chests: BTreeMap<usize, (Vec<[i32; 3]>, i64)>,
}

/// The bones of his hips, and two of his chest: the souls fly to the last.
const WAIST: usize = 1;
const BELT: usize = 2;
const CHEST: usize = 14;
const MOUTH: usize = 15;

impl Reach {
    fn read(model: &ObjectModel, animation: &SraAnimation, legs: &[usize], uppers: &[usize]) -> Option<Self> {
        let key_time = |clip: usize| Some(i64::from(animation.divisor_of(clip).ok()?));
        let hips = |&clip: &usize| {
            let keys = bone_keys(model, animation, clip, None)?;
            let keys = keys.iter().map(|bones| Some([rows(bones.get(WAIST)?), rows(bones.get(BELT)?)])).collect::<Option<_>>()?;
            Some((clip, (keys, key_time(clip)?)))
        };
        let chain = BoneHierarchy::from_parents(vec![-1, 0]);
        let locals = [model.bones.get(CHEST)?, model.bones.get(MOUTH)?].map(|bone| bone.local.map(f32::from));
        let chests = |&clip: &usize| {
            let chest_bone = |key| {
                let slots = animation.poses(&animation.decode_clip_index(clip, key).ok()?);
                let bones = pose::compose_with_locals(&chain, slots.get(CHEST..=MOUTH)?, &locals);
                Some(bones.get(1)?.translation.map(|axis| axis.round() as i32))
            };
            Some((clip, ((0..animation.frame_count_of(clip).ok()?).map(chest_bone).collect::<Option<_>>()?, key_time(clip)?)))
        };
        Some(Self { hips: legs.iter().filter_map(hips).collect(), chests: uppers.iter().filter_map(chests).collect() })
    }

    /// His bones 15 and 2, with his chest and his legs at a time of their clips.
    pub fn at(&self, chest: (usize, i64), legs: (usize, i64)) -> Option<[[i32; 3]; 2]> {
        let ((chests, chest_time), (hips, hip_time)) = (self.chests.get(&chest.0)?, self.hips.get(&legs.0)?);
        let plain = |&[x, y, z]: &[i32; 3]| [[0x1000, 0, 0, x], [0, 0x1000, 0, y], [0, 0, 0x1000, z]];
        let chest_bone = held_at(&chests.iter().map(plain).collect::<Vec<_>>(), *chest_time, [0; 3], chest.1)?;
        let bone = |index: usize| hips.iter().map(|hips| hips[index]).collect::<Vec<_>>();
        Some([held_at(&bone(0), *hip_time, chest_bone, legs.1)?, held_at(&bone(1), *hip_time, [0; 3], legs.1)?])
    }
}

/// The event (type 2, value 3) of clips 78 and 94 that starts the suck.
pub const DEVOUR_FROM: [i64; 2] = [450, 765];

fn devours(model: &ObjectModel, animation: &SraAnimation, swims: Option<&Swims>) -> Option<Devours> {
    let upper = |clip: usize, blend: u8, looping: bool| {
        Some(Gait { clips: [0, clip, 0], looping, ..Gait::of([clip; 3], blend, animation)? })
    };
    let strokes = swims.into_iter().flat_map(Swims::strokes).map(|gait| gait.clips[0]);
    let legs: Vec<usize> = std::iter::once(0).chain(strokes).collect();
    Some(Devours {
        draw: upper(78, 4, false)?,
        armed: upper(94, 4, false)?,
        hold: upper(79, 0, true)?,
        gulp: upper(80, 2, false)?,
        close: upper(47, 3, false)?,
        height: rest_height(model, MOUTH),
        reach: Reach::read(model, animation, &legs, &[78, 94, 79, 80, 47]).unwrap_or_default(),
    })
}

/// The pick-up clip of each weapon class (a table in the game code), its
/// blend, and the bone a held weapon hangs from.
const LIFTS: [usize; 5] = [0, 11, 11, 97, 16];
const DROPS: [usize; 4] = [0, 0x53, 0x69, 99];
/// His legs and his head as he stops to put one down.
const DROP_BODY: [usize; 2] = [3, 69];
/// The groups of [`ARMED_ROWS`] that he plays once: going down to the crouch, and
/// crouched to lay one down.
const SINK_ROWS: usize = 0x240;
const LAY_ROWS: usize = 0x280;
/// Going down to the crouch with bare hands.
const SINK: usize = 3;
const LIFT_BLEND: u8 = 3;
/// The clip that runs a vampire through, from the code.
const STAB: usize = 59;
/// The same with a burning torch; it starts without a blend.
const TORCH: usize = 138;
/// He tries one that is well: with a weapon this clip, with a torch its own.
const MISSED: usize = 72;
pub const HAND: usize = 49;
/// The throw records (`+0x14`); the seventh is the one of a held monster
/// (`docs/notes/vampire-grab.md` §2).
const THROWS: usize = 0x14;
const MONSTER_THROW: usize = 6;
/// The table of the powers of the glyphs, a record that lasts for a time, and the
/// effect of a clip that lets the wave go.
const RITES: usize = 0x20;
const FOR_A_TIME: u16 = 2;
const EFFECT_EVENT: u8 = 1;
const WAVE: u8 = 8;
/// The grab state's hold, from the code.
const GRIP_HOLD: usize = 55;
const GRIP_HOLD_BLEND: u8 = 3;

/// A throw record: aiming a held weapon, then letting it go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TossMoves {
    /// What he plays before aiming, for the heavy ones.
    pub lift: Option<Gait>,
    pub aim: Gait,
    pub throw: Gait,
    /// The throw clip's time when it leaves his hand.
    pub release: i64,
    pub leave_blend: u8,
    /// Its speed, per 1/30 s frame.
    pub speed: i64,
    /// How far he can aim it by hand: down and up, right and left.
    pub reach: [[i64; 2]; 2],
    /// Swimming, his camera looks this much higher than his chest.
    pub higher: i64,
    /// Bone 49, or the one of the Soul Reaver, at that time: its rotation (`0x1000` = 1) and its place.
    pub hand: [[i32; 4]; 3],
}

fn toss(data: &[u8], block: usize, (class, bone): (usize, usize), model: &ObjectModel, animation: &SraAnimation) -> Option<TossMoves> {
    let table = u32_at(data, block + THROWS).filter(|&table| table != 0)?;
    let record = u32_at(data, table + 4 * (class - 1)).filter(|&record| record != 0)?;
    let record = data.get(record..record + 0x1E)?;
    let gait = |clip: u8, blend: u8| Gait::of([usize::from(clip); 3], blend, animation);
    let half = |at: usize| i16::from_le_bytes([record[at], record[at + 1]]);
    let turned = |at: usize| (i64::from(half(at)) + 0x800 & 0xfff) - 0x800;
    let throw = gait(record[6], record[7])?;
    let release = i64::from(record[8]) * 100;
    let key = usize::try_from(release / throw.motion.key_time.max(1)).ok()?;
    let key = key.min(animation.frame_count_of(throw.clips[0]).ok()?.checked_sub(1)?);
    let parents = model.bones.iter().map(|bone| bone.parent as i16).collect();
    let locals: Vec<[f32; 3]> = model.bones.iter().map(|bone| bone.local.map(f32::from)).collect();
    let frame = animation.decode_clip_index(throw.clips[0], key).ok()?;
    let world = pose::compose_with_locals(&BoneHierarchy::from_parents(parents), &animation.poses(&frame), &locals);
    Some(TossMoves {
        lift: if record[0] == 0 { None } else { gait(record[0], record[1]) },
        aim: gait(record[3], record[4])?,
        throw,
        release,
        leave_blend: record[9],
        speed: i64::from(half(0x18)),
        reach: [[turned(0x12), turned(0x10)], [turned(0x16), turned(0x14)]],
        higher: i64::from(half(0x1C)),
        hand: rows(world.get(bone)?),
    })
}

/// Bone 49 as the clips of his legs and his torso end.
fn open_hand(model: &ObjectModel, animation: &SraAnimation, gait: &Gait) -> Option<[[i32; 4]; 3]> {
    let last = |clip: usize| {
        let key = animation.frame_count_of(clip).ok()?.checked_sub(1)?;
        Some(animation.poses(&animation.decode_clip_index(clip, key).ok()?))
    };
    let (legs, mut slots) = (last(gait.clips[0])?, last(gait.clips[1])?);
    let section = crate::engine::actors::RAZIEL_SECTIONS[0].clone();
    slots.get_mut(section.clone())?.copy_from_slice(legs.get(section)?);
    let parents = model.bones.iter().map(|bone| bone.parent as i16).collect();
    let locals: Vec<[f32; 3]> = model.bones.iter().map(|bone| bone.local.map(f32::from)).collect();
    Some(rows(pose::compose_with_locals(&BoneHierarchy::from_parents(parents), &slots, &locals).get(HAND)?))
}

/// The clips of the powers. The table has them in another order: the shift, force,
/// stone, fire, sound, water and sunlight.
fn rites(data: &[u8], block: usize, animation: &SraAnimation) -> Vec<Vec<RiteStep>> {
    let entry = |entry: usize| {
        let mut at = u32_at(data, block + RITES).filter(|&table| table != 0).and_then(|table| u32_at(data, table + 4 * entry));
        let mut steps = Vec::new();
        while let Some(record) = at.filter(|&record| record != 0 && steps.len() < MAX_STEPS).and_then(|record| data.get(record..record + 0x10)) {
            let clips = u32_at(record, 0).and_then(|at| data.get(at..at + 8));
            let Some(mut gait) = clips.and_then(|clips| Gait::parse(clips, animation)) else { break };
            let half = |at: usize| u16::from_le_bytes([record[at], record[at + 1]]);
            gait.motion.speed = i64::from(half(12));
            let events = animation.events_of(gait.clips[0]).iter();
            let wave = events.filter(|event| event.kind == EFFECT_EVENT && event.data.first() == Some(&WAVE)).map(|event| event.time as i64).next();
            steps.push(RiteStep { gait, lasts: (half(8) == FOR_A_TIME).then(|| u64::from(half(10)) * 2), wave });
            at = u32_at(record, 4);
        }
        steps
    };
    [1, 2, 4, 5, 3, 6, 0].map(entry).into()
}

/// A bone's matrix in whole numbers: its rotation (`0x1000` = 1) and place.
pub(crate) fn rows(node: &pose::PoseMatrix) -> [[i32; 4]; 3] {
    let scale = |value: f32| (value * node.scale * 4096.0).round() as i32;
    [0, 1, 2].map(|row| {
        let [a, b, c] = node.rotation[row].map(scale);
        [a, b, c, node.translation[row] as i32]
    })
}

/// Raziel holding a stunned monster: taking hold of it, then holding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grips {
    pub grab: Gait,
    /// His legs stand; his torso stays at the end of the grab.
    pub hold: Gait,
    /// The blend back to the idle state after the throw.
    pub release_blend: u8,
    /// Bone 49, which the monster hangs from, at every key of both clips.
    pub hands: [Vec<[[i32; 4]; 3]>; 2],
}

impl Grips {
    /// Where a point that hangs from his hand is while he holds (or takes) a
    /// monster, in his model's frame.
    pub fn held_at(&self, holding: bool, point: [i32; 3], time: i64) -> Option<[i32; 3]> {
        let gait = if holding { &self.hold } else { &self.grab };
        held_at(&self.hands[usize::from(holding)], gait.motion.key_time, point, time)
    }
}

/// Every bone's matrix at every key of a clip. With `torso`, the bones of
/// Raziel's torso stay at the end of that clip.
pub(crate) fn bone_keys(model: &ObjectModel, animation: &SraAnimation, clip: usize, torso: Option<usize>) -> Option<Vec<Vec<pose::PoseMatrix>>> {
    let hierarchy = BoneHierarchy::from_parents(model.bones.iter().map(|bone| bone.parent as i16).collect());
    let locals: Vec<[f32; 3]> = model.bones.iter().map(|bone| bone.local.map(f32::from)).collect();
    let slots = |clip, key| Some(animation.poses(&animation.decode_clip_index(clip, key).ok()?));
    let kept = match torso {
        Some(torso) => Some(slots(torso, animation.frame_count_of(torso).ok()?.checked_sub(1)?)?),
        None => None,
    };
    let pose = |key| {
        let mut slots = slots(clip, key)?;
        if let Some(kept) = &kept {
            let torso = crate::engine::actors::RAZIEL_SECTIONS[1].clone();
            slots.get_mut(torso.clone())?.copy_from_slice(kept.get(torso)?);
        }
        Some(pose::compose_with_locals(&hierarchy, &slots, &locals))
    };
    (0..animation.frame_count_of(clip).ok()?).map(pose).collect()
}

fn grips(data: &[u8], block: usize, model: &ObjectModel, animation: &SraAnimation) -> Option<Grips> {
    let table = u32_at(data, block + THROWS).filter(|&table| table != 0)?;
    let record = u32_at(data, table + 4 * MONSTER_THROW).filter(|&record| record != 0)?;
    let byte = |at: usize| data.get(record + at).copied();
    let (clip, blend) = (usize::from(byte(0)?), byte(1)?);
    Some(Grips {
        grab: Gait { clips: [clip, clip, 0], ..Gait::of([clip; 3], blend, animation)? },
        hold: Gait { clips: [GRIP_HOLD, clip, 0], looping: true, ..Gait::of([GRIP_HOLD; 3], GRIP_HOLD_BLEND, animation)? },
        release_blend: byte(9)?,
        hands: [(clip, None), (GRIP_HOLD, Some(clip))].map(|(clip, torso)| {
            bone_keys(model, animation, clip, torso).unwrap_or_default().iter().filter_map(|bones| bones.get(HAND).map(rows)).collect()
        }),
    })
}

/// Taking hold of a wall, holding still, stopping, and the moves up, down,
/// to his left and to his right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Climbs {
    pub grab: Gait,
    pub hold: Gait,
    pub stop: Gait,
    pub moves: [Gait; 4],
    /// Letting go of it.
    pub drop: Gait,
}

/// The start of a walk, its end, and the turns on the spot (left, right).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gaits {
    pub start: Gait,
    pub stop: Gait,
    pub turn: [Gait; 2],
    /// Crouching for a jump: standing, running, and the high jump from both.
    pub jump: [Gait; 4],
    /// Walking without a sound, and crouched.
    pub sneak: Gait,
    pub crouch: Gait,
    /// The feet of the three gaits' clips, slowest first.
    pub steps: [Steps; 3],
    /// When a stick that is not at its end cuts the start short.
    pub start_until: i64,
}

/// When each foot comes down in a looping clip.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Steps {
    pub length: i64,
    /// Each time and its foot, from 0 to 3.
    pub feet: Vec<(i64, usize)>,
}

impl Steps {
    fn read(animation: &SraAnimation, clip: usize, first: u16) -> Option<Self> {
        let length = animation.frame_count_of(clip).ok()? as i64 * i64::from(animation.divisor_of(clip).ok()?);
        let feet = marks(animation, clip).filter_map(|(time, mark)| Some((time, usize::from(mark.checked_sub(first)?)))).filter(|foot| foot.1 < 4);
        Some(Self { length, feet: feet.collect() })
    }

    /// The last foot that comes down after `from` and until `to`, times that go
    /// on from one loop to the next.
    pub fn crossed(&self, from: i64, to: i64) -> Option<usize> {
        let since = |time: i64| (to - time).rem_euclid(self.length.max(1));
        let feet = self.feet.iter().filter(|(time, _)| since(*time) < to - from);
        feet.min_by_key(|(time, _)| since(*time)).map(|&(_, foot)| foot)
    }
}

/// The marks that a clip leaves on its way, with their times.
fn marks(animation: &SraAnimation, clip: usize) -> impl Iterator<Item = (i64, u16)> + '_ {
    let word = |data: &[u8], at: usize| data.get(at..at + 2).map(|word| u16::from_le_bytes([word[0], word[1]]));
    let events = animation.events_of(clip).iter().filter(|event| event.kind == HAND_EVENT);
    events.filter_map(move |event| Some((event.time as i64, word(&event.data, 2).filter(|_| word(&event.data, 0) == Some(MARK))?)))
}

#[cfg(test)]
impl Gaits {
    /// Without any motion, for the tests.
    pub fn still() -> Self {
        let gait = || Gait { clips: [0; 3], blend: 0, looping: false, motion: MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 2] } };
        Self { start: gait(), stop: gait(), turn: [gait(), gait()], jump: [gait(), gait(), gait(), gait()], sneak: gait(), crouch: gait(), steps: Default::default(), start_until: i64::MAX }
    }
}

fn climbs(data: &[u8], block: usize, animation: &SraAnimation) -> Option<Climbs> {
    let table = u32_at(data, block + GAITS).filter(|&table| table != 0)?;
    let record = |at: usize| data.get(table + at..table + at + 8);
    let wall = |clip: usize, sections: [usize; 3], looping: bool| {
        Some(Gait { looping, ..Gait::of(sections.map(|section| if section == 0 { 0 } else { clip }), WALL_BLEND, animation)? })
    };
    let moves = CLIMB_GAITS.map(|at| record(at).and_then(|record| Gait::parse(record, animation)));
    let [Some(up), Some(down), Some(left), Some(right)] = moves else { return None };
    Some(Climbs {
        grab: wall(WALL_GRAB, [1; 3], false)?,
        // The hold plays nothing on the third section.
        hold: wall(WALL_HOLD, [1, 1, 0], true)?,
        stop: wall(WALL_STOP, [1; 3], false)?,
        moves: [up, down, left, right],
        drop: Gait::of([crate::engine::climb::DROP_CLIP; 3], 0, animation)?,
    })
}

/// The height of a bone above the root in the rest pose.
fn rest_height(model: &ObjectModel, bone: usize) -> i32 {
    let mut height = 0;
    let mut at = Some(bone);
    for _ in 0..model.bones.len() {
        let Some(bone) = at.and_then(|index| model.bones.get(index)) else { break };
        height += i32::from(bone.local[2]);
        at = Some(usize::from(bone.parent)).filter(|&parent| parent != usize::from(u16::MAX));
    }
    height
}

fn gaits(data: &[u8], block: usize, animation: &SraAnimation) -> Option<Gaits> {
    let table = u32_at(data, block + GAITS).filter(|&table| table != 0)?;
    let record = |at: usize| data.get(table + at..table + at + 8);
    let turn = |side: usize| Gait::of([TURN_CLIPS[side]; 3], TURN_BLEND, animation);
    let jump = |clip: usize, blend: u8| Gait::of([clip; 3], blend, animation);
    let [slow, medium, full] = STEP_CLIPS.map(|(clip, first)| Steps::read(animation, clip, first));
    let start = Gait::parse(record(START_GAIT)?, animation)?;
    let start_until = marks(animation, start.clips[0]).find(|(_, mark)| *mark == 0).map_or(i64::MAX, |(time, _)| time);
    Some(Gaits {
        steps: [slow?, medium?, full?],
        start_until,
        start,
        stop: Gait::parse(record(STOP_GAIT)?, animation)?,
        turn: [turn(0)?, turn(1)?],
        jump: [jump(34, 2)?, jump(26, 0)?, jump(38, 1)?, jump(26, 1)?],
        sneak: Gait::parse(record(SNEAK_GAIT)?, animation)?,
        crouch: Gait { looping: true, ..Gait::of([CROUCH_WALK; 3], CROUCH_WALK_BLEND, animation)? },
    })
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

impl PlayerAttack {
    fn parse(data: &[u8], at: usize) -> Option<Self> {
        let record = data.get(at..at.checked_add(0x24)?)?;
        Some(Self {
            clip: usize::from(record[0]),
            blend: record[1],
            leave: record[3],
            follow: i64::from(record[4]),
            accept: i64::from(record[5]),
            push_frames: i64::from(record[0x0F]),
            push_distance: i64::from(i16::from_le_bytes([record[0x20], record[0x21]])),
            damage: i64::from(u16::from_le_bytes([record[0x22], record[0x23]])),
            hands: record[8],
            trail: TrailRecord {
                bones: [usize::from(record[0x0B]), usize::from(record[0x0C])],
                lasts: Some(i32::from(record[0x0D])),
                stays: i32::from(record[0x0E]),
                gone: i32::from(i16::from_le_bytes([record[0x12], record[0x13]])),
                colours: [0x14, 0x18].map(|at| [record[at], record[at + 1], record[at + 2]]),
            },
        })
    }
}

impl PlayerMoves {
    /// Parse the player's model and his `.SRA`.
    pub fn parse(bytes: &[u8], model: &ObjectModel, animation: &SraAnimation) -> Option<Self> {
        let (data, _) = object::object_view(bytes)?;
        let block = u32_at(data, 0x1C).filter(|&block| block != 0)?;
        let (list, end) = (u32_at(data, block + COMBO_LIST)?, u32_at(data, block + COMBO_LIST_END)?);
        let combos = (0..end.checked_sub(list)? / 4)
            .map(|index| {
                let combo = u32_at(data, list + 4 * index)?;
                let step = |step: usize| u32_at(data, combo + 4 * step).filter(|&at| at != 0);
                let steps = if combo == 0 { 0 } else { MAX_STEPS };
                (0..steps).map_while(step).map(|at| PlayerAttack::parse(data, at)).collect::<Option<Vec<_>>>()
            })
            .collect::<Option<Vec<_>>>()?;
        let fire_trail = [block + 4, block + 8].map(|at| data.get(at..at + 3).map_or([0; 3], |part| [part[0], part[1], part[2]]));
        let spheres = object::spheres(bytes);
        let hands = HAND_BONES.map(|bone| spheres.iter().find(|sphere| sphere.bone == bone).copied());
        let mut clips = BTreeMap::new();
        for attack in combos.iter().flatten() {
            if let Some(clip) = read_clip(attack, model, animation, hands.map(|hand| hand.map_or([0; 3], |hand| hand.centre))) {
                clips.insert(attack.clip, clip);
            }
        }
        let fidget = MonsterClip::read(animation, FIDGET_CLIP, 0x1000, FIDGET_BLEND, 0);
        let fidget_ticks = fidget.map_or(0, |clip| (clip.duration() / 100 + FIDGET_BLEND) as u64 * 2);
        use crate::engine::blocks;
        let [grab_ticks, lean_ticks, shove_ticks] = [(blocks::GRAB_CLIP, blocks::GRAB_BLEND), (blocks::LEAN_CLIP, blocks::LEAN_BLEND), (blocks::EDGE_CLIP, blocks::LEAN_BLEND)]
            .map(|(clip, blend)| (MonsterClip::read(animation, clip, 0x1000, i64::from(blend), 0), i64::from(blend)))
            .map(|(clip, blend)| clip.map_or(0, |clip| (clip.duration() / 100 + blend) as u64 * 2));
        let [flip_ticks, tip_ticks] = [crate::engine::blocks::FLIP_CLIP, crate::engine::blocks::TIP_CLIP]
            .map(|clip| MonsterClip::read(animation, clip, 0x1000, 0, 0).map_or(0, |clip| (clip.duration() / 100) as u64 * 2));
        let hand_radius = hands.map(|hand| hand.map_or(0, |hand| hand.radius));
        let gaits = gaits(data, block, animation);
        let climbs = climbs(data, block, animation);
        let ledge = |clip: usize, sections: [usize; 3], blend: u8, looping: bool| {
            Some(Gait { looping, ..Gait::of(sections.map(|section| if section == 0 { 0 } else { clip }), blend, animation)? })
        };
        let ledges = (|| {
            let mut falling = ledge(LEDGE_GRAB, [1; 3], WALL_BLEND, false)?;
            falling.motion.start = LEDGE_GRAB_FALLING * falling.motion.tail;
            Some([
                ledge(LEDGE_GRAB, [1; 3], WALL_BLEND, false)?,
                ledge(LEDGE_HOLD, [1, 1, 0], WALL_BLEND, true)?,
                ledge(LEDGE_PULL, [1; 3], 2, false)?,
                falling,
            ])
        })();
        let (pelvis, wrist) = (rest_height(model, 1), rest_height(model, crate::engine::reaver::BONE));
        let shove = |index: usize| Gait::of([SHOVES[index].0; 3], SHOVES[index].1, animation);
        let shoves = shove(0).zip(shove(1)).zip(shove(2)).map(|((push, back), through)| [push, back, through]);
        let swims = swims(data, block, animation);
        let devours = devours(model, animation, swims.as_ref());
        let grips = grips(data, block, model, animation);
        let torso = |clips: &[usize]| clips.iter().map(|&clip| (clip != 0).then(|| Gait::of([clip; 3], LIFT_BLEND, animation)).flatten()).collect();
        let lifts: Vec<Option<Gait>> = torso(&LIFTS);
        let drops: Vec<Option<Gait>> = torso(&DROPS).into_iter().map(|gait| gait.map(|gait| Gait { clips: [DROP_BODY[0], gait.clips[1], DROP_BODY[1]], ..gait })).collect();
        let lays = armed_once(LAY_ROWS, data, block, animation);
        let opens = [&drops, &lays].map(|gaits: &Vec<Option<Gait>>| gaits.iter().map(|gait| open_hand(model, animation, gait.as_ref()?)).collect());
        let mut sinks = armed_once(SINK_ROWS, data, block, animation);
        sinks[0] = Gait::of([SINK; 3], LIFT_BLEND, animation);
        let stab = Gait::of([STAB; 3], LIFT_BLEND, animation).map(|gait| Gait { clips: [STAB, STAB, 0], ..gait });
        let torch = Gait::of([TORCH; 3], 0, animation).map(|gait| Gait { clips: [TORCH, TORCH, 0], ..gait });
        let missed = [MISSED, TORCH].map(|clip| Gait::of([clip; 3], LIFT_BLEND, animation));
        let flinches = FLINCHES.map(|clip| Gait::of([clip; 3], FLINCH_BLEND, animation));
        let bodies = (0..animation.clip_count()).map(|clip| body_in(model, animation, &spheres, clip).unwrap_or_default()).collect();
        let (stances, armed) = (stances(animation), armed(data, block));
        let reave = u32_at(data, block + GAITS).filter(|&table| table != 0).and_then(|table| Gait::parse(data.get(table + REAVE_GAIT..table + REAVE_GAIT + 8)?, animation));
        let tosses = (1..=3).map(|class| toss(data, block, (class, HAND), model, animation)).collect();
        let force = toss(data, block, (crate::engine::force::CLASS, HAND), model, animation);
        let shot = toss(data, block, (crate::engine::force::REAVER_CLASS, crate::engine::reaver::BONE), model, animation);
        let rites = rites(data, block, animation);
        let hand = crate::object::bone_rest_position(model, HAND).unwrap_or_default();
        Some(Self { combos, fire_trail, clips, hand_radius, fidget_ticks, grab_ticks, lean_ticks, shove_ticks, flip_ticks, tip_ticks, gaits, climbs, ledges, shoves, swims, devours, grips, lifts, drops, lays, opens, sinks, stab, torch, missed, bodies, stances, armed, flinches, reave, blade: None, tosses, force, shot, rites, hand, wrist, pelvis })
    }

    /// His hand as it lets go of a weapon of `class` on the floor.
    pub fn opens(&self, hands: crate::engine::weapons::Hands, class: u8) -> Option<[[i32; 4]; 3]> {
        use crate::engine::weapons::Hands;
        let class = usize::from(class);
        match hands {
            Hands::Take => None,
            Hands::Put => *self.opens[0].get(class)?,
            Hands::Lay => *self.opens[1].get(class.min(4))?,
        }
    }

    /// Read the player's `.SRA` from the `OBJECT` folder beside the archive.
    pub fn load(dat: &std::path::Path, bytes: &[u8], model: &ObjectModel) -> Option<Self> {
        let file = dat.with_file_name("OBJECT").join(format!("{}.SRA", model.name.to_uppercase()));
        let sra = std::fs::read(&file).ok()?;
        let animation = SraAnimation::load_beside(&file, sra, model.bones.len()).ok()?.with_rest(model);
        Self::parse(bytes, model, &animation)
    }

    /// The clip that finishes a monster.
    pub fn finishes(&self, means: Means) -> Option<&Gait> {
        match means {
            Means::Staff => self.stab.as_ref(),
            Means::Torch => self.torch.as_ref(),
            Means::Reaver => self.reave.as_ref(),
        }
    }

    /// The clip of a try that fails: that of the Soul Reaver is the same.
    pub fn misses(&self, means: Means) -> Option<&Gait> {
        match means {
            Means::Staff => self.missed[0].as_ref(),
            Means::Torch => self.missed[1].as_ref(),
            Means::Reaver => self.reave.as_ref(),
        }
    }

    /// A step of a combo. After the last one it goes on with the second.
    pub fn step(&self, combo: usize, step: usize) -> Option<&PlayerAttack> {
        self.combos.get(combo)?.get(step)
    }
}

fn read_clip(attack: &PlayerAttack, model: &ObjectModel, animation: &SraAnimation, centres: [[i32; 3]; 2]) -> Option<AttackClip> {
    let motion = MonsterClip::read(animation, attack.clip, 0x1000, i64::from(attack.blend), 0)?;
    let parents = model.bones.iter().map(|bone| bone.parent as i16).collect();
    let hierarchy = BoneHierarchy::from_parents(parents);
    let locals: Vec<[f32; 3]> = model.bones.iter().map(|bone| bone.local.map(f32::from)).collect();
    let mut hands = [Vec::new(), Vec::new()];
    let (mut held, mut arm) = (Vec::new(), Vec::new());
    for key in 0..animation.frame_count_of(attack.clip).ok()? {
        let frame = animation.decode_clip_index(attack.clip, key).ok()?;
        let world = pose::compose_with_locals(&hierarchy, &animation.poses(&frame), &locals);
        for (hand, keys) in hands.iter_mut().enumerate() {
            let bone = world.get(HAND_BONES[hand])?;
            let at = pose::PoseMatrix { translation: centres[hand].map(|axis| axis as f32), ..pose::PoseMatrix::identity() };
            keys.push(bone.then(&at).translation.map(|axis| axis as i32));
        }
        if let Some(node) = world.get(HAND) {
            held.push(rows(node));
        }
        if let Some(node) = world.get(crate::engine::reaver::BONE) {
            arm.push(rows(node));
        }
    }
    let word = |data: &[u8], at: usize| data.get(at..at + 2).map(|word| u16::from_le_bytes([word[0], word[1]]));
    let mut switches: Vec<_> = animation
        .events_of(attack.clip)
        .iter()
        .filter(|event| event.kind == HAND_EVENT)
        .filter_map(|event| {
            let (action, hands) = (word(&event.data, 0)?, word(&event.data, 2)?);
            let on = action == HANDS_ON;
            (on || action == HANDS_OFF).then_some((event.time as i64, hands, on))
        })
        .collect();
    switches.sort_by_key(|&(time, _, _)| time);
    Some(AttackClip { motion, switches, hands, held, arm })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_souls_fly_to_follows_his_chest_and_his_legs() {
        let plain = |x: i32, z: i32| [[0x1000, 0, 0, x], [0, 0x1000, 0, 0], [0, 0, 0x1000, z]];
        let hips = (vec![[plain(0, 300), plain(40, 327)], [plain(0, 400), plain(40, 427)]], 100);
        let reach = Reach { hips: [(0, hips)].into(), chests: [(79, (vec![[0, 20, 100], [0, 60, 100]], 100))].into() };
        assert_eq!(reach.at((79, 50), (0, 0)), Some([[0, 40, 400], [40, 0, 327]]));
        assert_eq!(reach.at((79, 0), (0, 50)), Some([[0, 20, 450], [40, 0, 377]]));
        assert_eq!(reach.at((78, 0), (0, 0)), None);
    }
}
