//! Rahab in his drowned chapel (`docs/notes/rahab.md`): what the function table
//! of his kind does instead of the common states of [`MonsterBrain`].

use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::{MonsterAct, Shot};
use crate::engine::monster_hurt::{DEAD, DYING, REELING};
use crate::engine::perception::{self, Prey, Sensed};
use crate::engine::player_health::approx_distance;
use crate::engine::realm::Realm;
use crate::engine::thrown::Missile;
use crate::engine::zephon::{milliseconds, span, strikes, wrapped, Posed, TURN};
use crate::monster_moves::MonsterClip;
use crate::object::ObjectModel;
use crate::sra::SraAnimation;

/// The model flags of his kind.
pub const KIND: u32 = 0x10082;

const STANDING: i32 = 2;
const ATTACKING: i32 = 6;
const CIRCLING: i32 = 13;
const SHOOTING: i32 = 28;

/// The action of a body at rest.
const RESTS: usize = 10;
/// The bones that turn from the waist: half of it each. The upper one hangs from
/// the lower.
const LOWER: usize = 6;
const UPPER: usize = 8;
/// The bone that tells where on his circle he is.
const ROOT: usize = 1;
/// How far the body and the waist turn in a tick, and the waist from the body.
const TURNS: i64 = 0x30 / 2;
const WAIST_TURNS: i64 = 0x60 / 2;
const WAIST: i64 = 400;
/// He keeps his side to his victim: he leaps a quarter of a turn from where he
/// looks.
const SIDE: i64 = 0x400;
/// He strikes after a whole turn, this near to the place he goes for.
const NEAR: i64 = 0x500;
/// He cries once in this time, in ms.
const CRIES_MS: i64 = 0x1356;
/// The marks of the level that his victim can stand on.
const PERCH: u16 = 0x1000;

/// The places in [`Traits::clips`].
const COILS: usize = 0;
const SETS_OFF: usize = 1;
const SWIMS: usize = 2;
const COMES_BACK: usize = 3;

/// The paths of something along the keys of each clip.
type Paths = Vec<Vec<[i32; 3]>>;

/// A sphere of his body, or a bone, with the bones that turn it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub bone: usize,
    pub strikes: bool,
    pub radius: i32,
    /// It goes with the lower bone, and with the upper one.
    turns: [bool; 2],
    keys: Paths,
}

/// What his model says about the fight. Times are in counts of 33 ms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Traits {
    /// He is aimed when his waist is less than this off.
    pub aimed: i64,
    /// How fast he circles: at first, once he swims, and at most, a frame.
    pub speeds: [i64; 3],
    pub gains: i64,
    /// His victim stands on a mark within this.
    pub perch: i64,
    /// How long he lets it stand there, and how long he aims before he shoots.
    pub stays: i64,
    pub aims: i64,
    pub clips: [i8; 4],
    /// The shot: its speed, the clip, the frame it leaves at and from which bone.
    pub shot_speed: i64,
    pub shoots: i8,
    pub leaves: i64,
    pub hand: usize,
    parts: Vec<Part>,
    /// The two bones that turn.
    pivots: [Paths; 2],
    /// Where the root bone looks at each key, from where his body does.
    root_looks: Vec<Vec<i64>>,
}

impl Traits {
    /// Read them behind the monster record at `record`. `clips` are the numbers
    /// of the clips of its animation records.
    pub fn read(data: &[u8], record: usize, bytes: &[u8], model: Option<&ObjectModel>, animation: Option<&SraAnimation>, clips: &[Option<usize>]) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        if word(record + 0x10)? != KIND {
            return None;
        }
        let (tune, list, shot) = (word(record + 4)? as usize, word(record + 8)? as usize, word(record + 0x3C)? as usize);
        let half = |at: usize| Some(i64::from(i16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?)));
        let own = |index: usize| half(tune + 2 * index);
        let names: [u8; 4] = data.get(list..list + 4)?.try_into().ok()?;
        let hand = usize::from(*data.get(shot + 6)?);
        let mut traits = Self {
            aimed: own(0)?,
            speeds: [own(1)?, own(2)?, own(3)?],
            gains: own(4)?,
            perch: own(5)?,
            stays: own(6)?,
            aims: own(7)?,
            clips: names.map(|clip| clip as i8),
            shot_speed: half(shot)?,
            shoots: *data.get(shot + 0xE)? as i8,
            leaves: i64::from(*data.get(shot + 4)?),
            hand,
            parts: Vec::new(),
            pivots: Default::default(),
            root_looks: Vec::new(),
        };
        if let Some((model, animation)) = model.zip(animation) {
            traits.pose(bytes, model, animation, clips);
        }
        Some(traits)
    }

    /// Follow his spheres and bones through every clip.
    fn pose(&mut self, bytes: &[u8], model: &ObjectModel, animation: &SraAnimation, clips: &[Option<usize>]) {
        let keys: Vec<_> = clips.iter().map(|clip| clip.and_then(|clip| crate::player_moves::bone_keys(model, animation, clip, None)).unwrap_or_default()).collect();
        let path = |bone: usize, centre: [i32; 3]| -> Paths {
            let at = |bones: &Vec<crate::pose::PoseMatrix>| {
                bones.get(bone).map_or([0; 3], |bone| {
                    [0, 1, 2].map(|row| (bone.translation[row] + (0..3).map(|axis| bone.rotation[row][axis] * centre[axis] as f32).sum::<f32>()).round() as i32)
                })
            };
            keys.iter().map(|keys| keys.iter().map(at).collect()).collect()
        };
        let hangs = |bone: usize, from: usize| {
            let up = |bone: &usize| model.bones.get(*bone).map(|bone| usize::from(bone.parent)).filter(|parent| parent < bone);
            std::iter::successors(Some(bone), up).any(|bone| bone == from)
        };
        let spheres = crate::object::spheres(bytes).into_iter().map(|sphere| (sphere.bone, sphere.id == crate::object::STRIKES, sphere.centre, sphere.radius));
        let bones = [ROOT, self.hand].map(|bone| (bone, false, [0; 3], 0));
        let part = |(bone, strikes, centre, radius)| Part { bone, strikes, radius, turns: [hangs(bone, LOWER), hangs(bone, UPPER)], keys: path(bone, centre) };
        self.parts = spheres.chain(bones).map(part).collect();
        self.pivots = [path(LOWER, [0; 3]), path(UPPER, [0; 3])];
        // Models look along -y.
        let looks = |bones: &Vec<crate::pose::PoseMatrix>| bones.get(ROOT).map_or(0.0, |bone| (-bone.rotation[0][1]).atan2(bone.rotation[1][1]));
        let angle = |radians: f32| (f64::from(radians) / std::f64::consts::TAU * TURN as f64).round() as i64;
        self.root_looks = keys.iter().map(|keys| keys.iter().map(|bones| angle(looks(bones))).collect()).collect();
    }

    /// Where a part is in the frame of his body, turned from the waist.
    fn at(&self, part: &Part, anim: usize, clip: &MonsterClip, time: i64, waist: i64) -> [i32; 3] {
        let mut at = Posed::along(&part.keys, anim, clip, time);
        for bone in [1, 0] {
            if part.turns[bone] {
                let pivot = Posed::along(&self.pivots[bone], anim, clip, time);
                let turned = perception::turned([at[0] - pivot[0], at[1] - pivot[1], 0], halves(waist)[bone]);
                (at[0], at[1]) = (pivot[0] + (turned[0] >> 12) as i32, pivot[1] + (turned[1] >> 12) as i32);
            }
        }
        at
    }
}

/// What the lower and the upper bone turn of it.
fn halves(waist: i64) -> [i64; 2] {
    [waist - waist / 2, waist / 2]
}

/// `from` turned toward `to`, at most by `step`.
fn toward(from: i64, to: i64, step: i64) -> i64 {
    (from + wrapped(to - from).clamp(-step, step)) & (TURN - 1)
}

/// How far he is with the circle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Circle {
    #[default]
    Not,
    Coils,
    Swims,
    /// He has struck.
    Struck,
    ComesBack,
}

/// What he remembers of the fight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rahab {
    traits: std::sync::Arc<Traits>,
    /// The marks where his victim can stand, and how high the water is.
    perches: Vec<[i32; 3]>,
    water: i32,
    /// Where his waist looks, and how far it is turned from his body.
    looks: i64,
    waist: i64,
    aimed: bool,
    circle: Circle,
    /// The mark that his victim is nearest to, and since when.
    perch: Option<[i32; 2]>,
    stood: u64,
    /// Since when he aims.
    aimed_since: u64,
    /// How fast he circles, what is left of the last step, how far he has come
    /// and where on the circle he is.
    speed: i64,
    rest: i64,
    swept: i64,
    angle: i64,
    cries_at: u64,
    cries: bool,
    open: bool,
    seen: (u64, i64),
    /// The world is not changing realm.
    settled: bool,
}

impl Rahab {
    pub fn new(traits: std::sync::Arc<Traits>, marks: &[([i32; 3], u16)], facing: i64) -> Self {
        Self {
            traits,
            perches: marks.iter().filter(|(_, mark)| mark & PERCH != 0).map(|(at, _)| *at).collect(),
            water: 0,
            looks: facing,
            waist: 0,
            aimed: false,
            circle: Circle::Not,
            perch: None,
            stood: 0,
            aimed_since: 0,
            speed: 0,
            rest: 0,
            swept: 0,
            angle: 0,
            cries_at: 0,
            cries: false,
            open: false,
            seen: (0, 0),
            settled: true,
        }
    }

    /// How long the victim has stood on the same mark, out of the water.
    fn stood(&mut self, clock: u64, victim: [i32; 3]) -> u64 {
        let gap = |mark: &[i32; 3]| approx_distance(i64::from(victim[0] - mark[0]), i64::from(victim[1] - mark[1]));
        let Some(mark) = self.perches.iter().min_by_key(|mark| gap(mark)).copied() else { return 0 };
        let place = Some([mark[0], mark[1]]);
        if self.perch == place && gap(&mark) < self.traits.perch && self.water < victim[2] {
            return clock - self.stood;
        }
        (self.perch, self.stood) = (place, clock);
        0
    }
}

impl MonsterBrain {
    pub(super) fn becomes_rahab(&mut self, marks: &[([i32; 3], u16)]) {
        let traits = self.setup.moves.as_ref().and_then(|moves| moves.rahab.clone());
        self.rahab = traits.map(|traits| Box::new(Rahab::new(traits, marks, self.facing())));
        if self.rahab.is_some() {
            self.keep_body();
            self.switch(STANDING);
        }
    }

    pub fn is_rahab(&self) -> bool {
        self.rahab.is_some()
    }

    /// How high the water of his unit is.
    pub fn sees_water(&mut self, level: Option<i32>) {
        if let Some(boss) = &mut self.rahab {
            boss.water = level.unwrap_or(0);
        }
    }

    /// Whether he cried out since the last time.
    pub fn takes_cry(&mut self) -> bool {
        self.rahab.as_mut().is_some_and(|boss| std::mem::take(&mut boss.cries))
    }

    /// How far aside of his body he looks: with the root bone, as every monster
    /// does, but only of him it turns so much.
    pub(super) fn looks_aside(&self) -> i64 {
        let found = || {
            let (boss, play) = (self.rahab.as_ref()?, self.fight.play?);
            let step = self.setup.moves.as_ref()?.clip(play.anim)?.key_time.max(1);
            let keys = boss.traits.root_looks.get(play.anim)?;
            keys.get(usize::try_from(play.time() / step).ok()?.min(keys.len().checked_sub(1)?)).copied()
        };
        found().unwrap_or(0)
    }

    /// The bones of his that turn, about which axis and how much.
    pub(super) fn rahab_bends(&self) -> Vec<(usize, usize, i64)> {
        let Some(boss) = &self.rahab else { return Vec::new() };
        let turns = halves(boss.waist);
        [LOWER, UPPER].into_iter().zip(turns).filter(|(_, angle)| *angle != 0).map(|(bone, angle)| (bone, 2, angle)).collect()
    }

    fn parts(&self, position: [i32; 3], which: impl Fn(&Part) -> bool) -> Vec<([i32; 3], i32)> {
        let found = || {
            let (boss, play) = (self.rahab.as_ref()?, self.fight.play?);
            let clip = self.setup.moves.as_ref()?.clip(play.anim)?;
            let place = |part: &Part| (perception::body_point(position, boss.traits.at(part, play.anim, clip, play.time(), boss.waist), self.facing()), part.radius);
            Some(boss.traits.parts.iter().filter(|part| which(part)).map(place).collect())
        };
        found().unwrap_or_default()
    }

    /// The spheres that take blows, as he moves.
    pub(super) fn rahab_body(&self, position: [i32; 3]) -> Option<Vec<([i32; 3], i32)>> {
        self.rahab.as_ref()?;
        Some(self.parts(position, |part| !part.strikes && part.radius > 0))
    }

    fn bone_at(&self, position: [i32; 3], bone: usize) -> [i32; 3] {
        self.parts(position, |part| part.bone == bone && part.radius == 0).first().map_or(position, |(at, _)| *at)
    }

    /// `0x1000017`: 0 kills him, and leaves him black.
    pub(super) fn rahab_told(&mut self, what: i32) {
        if self.rahab.is_some() && what == 0 && !matches!(self.state(), DYING | DEAD) {
            self.burn_to_death();
        }
    }

    /// Weapons do not hurt him. A blow stops what he does for a moment, and one
    /// from afar makes him cry.
    pub(super) fn rahab_struck(&mut self) -> Option<bool> {
        self.rahab.as_ref()?;
        if matches!(self.state(), DYING | DEAD) {
            return Some(false);
        }
        if self.state() != REELING {
            self.switch(REELING);
        }
        Some(true)
    }

    /// Something that flew hit him.
    pub fn hit_from_afar(&mut self) {
        let clock = self.clock();
        if let Some(boss) = self.rahab.as_mut().filter(|boss| boss.cries_at <= clock) {
            (boss.cries, boss.cries_at) = (true, clock + milliseconds(CRIES_MS));
        }
    }

    /// He does not aim while the world changes realm.
    pub(super) fn rahab_sees(&mut self, realm: &Realm) {
        if let Some(boss) = &mut self.rahab {
            boss.settled = realm.settled().is_some();
        }
    }

    /// He swims round him: a scene does not stop him before he is back.
    pub fn rounds(&self) -> bool {
        self.state() == CIRCLING && self.rahab.as_ref().is_some_and(|boss| boss.circle != Circle::Not)
    }

    /// A scene holds him: he begins anew after it. A circle he ends, but he does not strike.
    pub fn held_by_scene(&mut self) {
        self.kain_held();
        self.zephon_held();
        self.dumah_held();
        if self.rounds() {
            return;
        }
        let clock = self.clock();
        let Some(boss) = &mut self.rahab else { return };
        (boss.stood, boss.aimed_since, boss.circle) = (clock, clock, Circle::Not);
        if !matches!(self.state(), STANDING | DYING | DEAD) {
            self.switch(STANDING);
        }
    }

    /// Turn to an angle, the waist first. `true` once both look the same way.
    fn aims_at(&mut self, goal: i64) -> bool {
        self.face(toward(self.facing(), goal, TURNS));
        let facing = self.facing();
        let Some(boss) = &mut self.rahab else { return false };
        boss.waist = wrapped(toward(boss.looks, goal, WAIST_TURNS) - facing).clamp(-WAIST, WAIST);
        boss.looks = (facing + boss.waist) & (TURN - 1);
        boss.aimed = wrapped(goal - boss.looks).abs() < boss.traits.aimed;
        boss.waist == 0
    }

    /// His tick. `false` for others, and once he is dying.
    pub(super) fn rahab_thinks(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) -> bool {
        if self.rahab.is_none() || matches!(self.state(), DYING | DEAD) {
            return false;
        }
        // He never leaves his place.
        act.step = [0; 2];
        if self.take_entry() {
            self.rahab_enters();
        }
        match self.state() {
            STANDING => self.rahab_stands(position, prey, enemy),
            CIRCLING => self.circles(position),
            ATTACKING => self.lashes(position, prey, act),
            SHOOTING => self.shoots(position, prey, enemy, act),
            _ => {
                let back = if matches!(self.previous(), STANDING | CIRCLING | ATTACKING | SHOOTING) { self.previous() } else { STANDING };
                self.switch(back);
            }
        }
        if let (Some(boss), Some(play)) = (&mut self.rahab, self.fight.play) {
            boss.seen = (play.serial(), play.time());
        }
        true
    }

    fn rahab_enters(&mut self) {
        match self.state() {
            STANDING => self.rests(),
            ATTACKING => {
                let moves = self.setup.moves.clone();
                let own = moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index)?.combat.as_ref()?.attacks.first().copied());
                self.fight.attack = own;
                if let Some(boss) = &mut self.rahab {
                    boss.open = false;
                }
                let clip = own.zip(moves.as_ref()).and_then(|(own, moves)| moves.attacks.get(own)?.chain.first().copied());
                if !self.play(clip, false) {
                    self.switch(CIRCLING);
                }
            }
            SHOOTING => {
                let clip = self.rahab.as_ref().and_then(|boss| usize::try_from(boss.traits.shoots).ok());
                if !self.play(clip, false) {
                    self.switch(STANDING);
                }
            }
            _ => {}
        }
    }

    fn rests(&mut self) {
        let clip = self.action(RESTS);
        if self.fight.play.map(|play| (play.anim, play.looping)) != clip.map(|clip| (clip, true)) && !self.play(clip, true) {
            self.stand();
        }
    }

    fn rahab_plays(&mut self, which: usize, looping: bool) {
        let clip = self.rahab.as_ref().and_then(|boss| usize::try_from(boss.traits.clips[which]).ok());
        if !looping || self.fight.play.map(|play| play.anim) != clip {
            self.play(clip, looping);
        }
    }

    fn rahab_stands(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>) {
        let clock = self.clock();
        let goal = enemy.map_or(self.facing(), |_| perception::facing_toward(position, prey.position) - SIDE);
        let straight = self.aims_at(goal);
        let Some(boss) = &mut self.rahab else { return };
        if enemy.is_none() {
            boss.aimed_since = clock;
            return;
        }
        if boss.aimed && !boss.settled {
            boss.aimed_since = clock;
        }
        if straight && boss.stood(clock, prey.position) > span(boss.traits.stays) {
            boss.circle = Circle::Coils;
            self.switch(CIRCLING);
            self.rahab_plays(COILS, false);
        } else if boss.aimed && clock - boss.aimed_since > span(boss.traits.aims) {
            self.switch(SHOOTING);
        }
    }

    /// He swims once round, faster and faster, and strikes at the mark.
    fn circles(&mut self, position: [i32; 3]) {
        let (clock, over) = (self.clock(), self.fight.play.is_none_or(|play| play.ended));
        let angle = perception::facing_toward(position, self.bone_at(position, ROOT));
        let facing = self.facing();
        let Some(boss) = &mut self.rahab else { return };
        match boss.circle {
            Circle::Coils if over => {
                (boss.speed, boss.rest, boss.swept, boss.angle, boss.circle) = (boss.traits.speeds[0], 0, 0, angle, Circle::Swims);
                self.rahab_plays(SETS_OFF, true);
            }
            Circle::Swims => {
                boss.swept += wrapped(angle - boss.angle).abs();
                boss.angle = angle;
                if let Some([x, y]) = boss.perch
                    && boss.swept > TURN
                    && wrapped(angle - perception::facing_toward(position, [x, y, 0]) + SIDE).abs() < NEAR
                {
                    boss.circle = Circle::Struck;
                    self.switch(ATTACKING);
                    return;
                }
                let step = boss.speed + boss.rest;
                boss.rest = step % 2;
                // It grows by this much in a frame, which is two ticks.
                boss.speed = (boss.speed + boss.traits.gains / 2).min(boss.traits.speeds[2]);
                let swims = boss.speed >= boss.traits.speeds[1];
                self.face(facing + step / 2);
                if swims {
                    self.rahab_plays(SWIMS, true);
                }
            }
            Circle::Struck => {
                boss.circle = Circle::ComesBack;
                self.rahab_plays(COMES_BACK, false);
            }
            Circle::ComesBack if over => {
                (boss.stood, boss.aimed_since, boss.circle) = (clock, clock, Circle::Not);
                self.switch(STANDING);
            }
            Circle::Not => self.switch(STANDING),
            _ => {}
        }
    }

    fn lashes(&mut self, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) {
        let moves = self.setup.moves.clone();
        let Some(attack) = self.fight.attack.zip(moves.as_ref()).and_then(|(attack, moves)| moves.attacks.get(attack)) else { return self.switch(CIRCLING) };
        let seen = self.rahab.as_ref().map_or((0, 0), |boss| boss.seen);
        let (opens, closes) = (self.passes(seen, attack.opens.1), self.passes(seen, attack.closes.1));
        let spheres = self.parts(position, |part| part.strikes && part.bone == usize::from(attack.bone));
        if let Some(boss) = &mut self.rahab {
            boss.open = opens || boss.open && !closes;
            if boss.open && spheres.iter().any(|(at, radius)| strikes(*at, *radius, prey)) {
                boss.open = false;
                act.damage = Some(attack.damage);
            }
        }
        if self.fight.play.is_none_or(|play| play.ended) {
            self.switch(CIRCLING);
        }
    }

    fn shoots(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) {
        let clock = self.clock();
        let Some((traits, seen)) = self.rahab.as_ref().map(|boss| (boss.traits.clone(), boss.seen)) else { return };
        if enemy.is_none() || self.fight.play.is_none_or(|play| play.ended) {
            if let Some(boss) = &mut self.rahab {
                boss.aimed_since = clock;
            }
            self.switch(STANDING);
        } else if self.passes(seen, traits.leaves) {
            act.shot = Some(Shot { from: self.bone_at(position, traits.hand), at: prey.position, speed: traits.shot_speed, what: Missile::Bolt(Some(8)) });
        }
        // Meanwhile his waist goes back to where his body looks.
        self.aims_at(self.facing());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster::{Footing, MonsterSetup};
    use crate::engine::monster_hurt::Blow;
    use crate::monster_data::{tests::synthetic_monster, MonsterAttributes};
    use crate::monster_moves::{tests::clip, MonsterMoves};
    use std::sync::Arc;

    const HOME: [i32; 3] = [0, 0, -500];
    /// Two marks around him: one ahead of him, along -y, and one behind.
    const MARKS: [([i32; 3], u16); 3] = [([0, -2000, 300], 0x1001), ([0, 2000, 300], 0x1002), ([0, -500, 300], 3)];

    fn traits() -> Traits {
        let still = |at: [i32; 3]| vec![vec![at]; 7];
        let part = |bone, strikes, radius, turns, at| Part { bone, strikes, radius, turns, keys: still(at) };
        let parts = vec![
            part(ROOT, false, 0, [false; 2], [0, -1000, 0]),
            part(30, false, 0, [true; 2], [0, -400, 900]),
            // To his side, where his victim is.
            part(30, true, 260, [true; 2], [1900, 0, 800]),
            part(2, false, 264, [false; 2], [0, 0, 300]),
        ];
        Traits { aimed: 56, speeds: [17, 34, 68], gains: 2, perch: 1000, stays: 500, aims: 240, clips: [5, 1, 0, 3], shot_speed: 100, shoots: 6, leaves: 3, hand: 30, parts, pivots: [still([0; 3]), still([0; 3])], root_looks: vec![vec![SIDE]; 7] }
    }

    fn rahab() -> MonsterBrain {
        let bytes = synthetic_monster(0, &[(640, 240, 2, 2, false)]);
        let attributes = MonsterAttributes::parse(&bytes).expect("monster");
        let mut moves = MonsterMoves::parse(&bytes, None).expect("moves");
        moves.variants[0].enums = vec![4; 0x30];
        moves.attacks[0].chain = vec![2];
        (moves.attacks[0].opens, moves.attacks[0].closes, moves.attacks[0].bone) = ((0, 1), (0, 5), 30);
        moves.clips = vec![Some(MonsterClip { key_time: 1000, tail: 100, blend: 0, start: 0, ..clip() }); 7];
        moves.rahab = Some(Arc::new(traits()));
        let mut brain = MonsterBrain::new(MonsterSetup { moves: Some(Arc::new(moves)), ..MonsterSetup::new(&attributes, &[]).expect("setup") });
        brain.create(Footing::Nothing);
        brain.lair(&MARKS, true);
        brain.sees_water(Some(0));
        brain
    }

    fn prey(at: [i32; 3]) -> Prey {
        Prey { position: at, sight_point: [at[0], at[1], at[2] + 317], silent: false, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() }
    }

    /// One tick with his victim known.
    fn tick(brain: &mut MonsterBrain, at: [i32; 3]) -> MonsterAct {
        brain.remember(Sensed { distance: 2000, local: [0; 3], senses: perception::SEEN, fresh: false, expires: u64::MAX });
        let act = brain.think(HOME, &prey(at), None, &CollisionMesh::default());
        assert_eq!(act.step, [0; 2], "he never leaves his place");
        act
    }

    /// The states he goes through, and the ticks at which each begins.
    fn states(brain: &mut MonsterBrain, at: [i32; 3], ticks: u64) -> Vec<(i32, u64)> {
        let mut found: Vec<(i32, u64)> = Vec::new();
        for count in 0..ticks {
            tick(brain, at);
            if found.last().is_none_or(|(state, _)| *state != brain.state()) {
                found.push((brain.state(), count));
            }
        }
        found
    }

    #[test]
    fn he_turns_from_the_waist_first() {
        let mut brain = rahab();
        let aside = [0, 2000, 300];
        tick(&mut brain, aside);
        assert_eq!(wrapped(brain.facing()).abs(), 24, "a frame is two ticks");
        assert_eq!(brain.bends(), [(6, 2, 12), (8, 2, 12)], "half of the rest each");
        for _ in 0..20 {
            tick(&mut brain, aside);
        }
        assert_eq!(brain.bends().iter().map(|(.., angle)| angle).sum::<i64>(), 400, "no more than this");
        for _ in 0..60 {
            tick(&mut brain, aside);
        }
        assert_eq!((brain.facing(), brain.bends()), (0x400, vec![]));
    }

    #[test]
    fn he_shoots_at_one_in_the_water_every_time_he_has_aimed() {
        let mut brain = rahab();
        let mut shots = Vec::new();
        for count in 0..1200 {
            shots.extend(tick(&mut brain, [0, -1500, -200]).shot.map(|shot| (count, shot)));
        }
        let (first, shot) = shots[0];
        assert!(first > span(240) && first < span(240) + 12, "{first}");
        assert_eq!(shot, Shot { from: [-400, 0, 400], at: [0, -1500, -200], speed: 100, what: Missile::Bolt(Some(8)) });
        assert_eq!(shots.len(), 2);
    }

    #[test]
    fn one_that_stays_on_a_mark_is_struck_after_a_whole_turn() {
        let mut brain = rahab();
        let on = [0, -1700, 300];
        let begun = states(&mut brain, on, 1050);
        assert_eq!(begun.iter().map(|(state, _)| *state).collect::<Vec<_>>(), [STANDING, SHOOTING, STANDING, SHOOTING, STANDING, CIRCLING]);
        let mut hits = Vec::new();
        for count in 0..400 {
            let act = tick(&mut brain, on);
            hits.extend(act.damage.map(|_| (count, brain.state())));
        }
        assert!(matches!(hits[..], [(100.., ATTACKING)]), "once: {hits:?}");
        assert_eq!(brain.state(), STANDING, "then he waits again");
    }

    #[test]
    fn weapons_only_make_him_cry() {
        let mut brain = rahab();
        tick(&mut brain, [0, -1500, -200]);
        for _ in 0..50 {
            assert!(brain.take_blow(HOME, Blow { from: [0; 3], damage: 0x3000, push_distance: 100, push_frames: 4, fire: false }));
            for _ in 0..2 {
                tick(&mut brain, [0, -1500, -200]);
            }
        }
        assert_eq!((brain.state(), brain.takes_cry()), (STANDING, false));
        brain.hit_from_afar();
        assert!(brain.takes_cry());
        brain.hit_from_afar();
        assert!(!brain.takes_cry(), "not so soon");
        for _ in 0..milliseconds(CRIES_MS) {
            tick(&mut brain, [0, -1500, -200]);
        }
        brain.hit_from_afar();
        assert!(brain.takes_cry());
        brain.told(0, HOME);
        assert_eq!(brain.state(), DYING);
    }

    #[test]
    fn a_scene_makes_him_begin_anew() {
        let mut brain = rahab();
        states(&mut brain, [0, -1500, -200], span(240) + 3);
        assert_eq!(brain.state(), SHOOTING);
        brain.held_by_scene();
        assert_eq!(brain.state(), STANDING);
        assert_eq!(states(&mut brain, [0, -1500, -200], span(240)), [(STANDING, 0)]);
    }

    #[test]
    fn a_scene_lets_him_end_his_circle_but_not_strike() {
        let mut brain = rahab();
        let on = [0, -1700, 300];
        while brain.state() != CIRCLING {
            tick(&mut brain, on);
        }
        let (mut found, mut ticks) = (Vec::new(), 0);
        while brain.rounds() || found.is_empty() {
            brain.held_by_scene();
            assert_eq!(tick(&mut brain, on).damage, None);
            found.push(brain.state());
            ticks += 1;
        }
        brain.held_by_scene();
        found.dedup();
        assert!(ticks > 100 && found == [CIRCLING, ATTACKING], "{ticks} {found:?}");
        assert!(brain.state() == STANDING && !brain.rounds());
    }

    #[test]
    fn he_does_not_aim_while_the_world_changes() {
        let mut brain = rahab();
        let mut realm = Realm::default();
        realm.request_shift();
        assert!(realm.settled().is_none());
        for _ in 0..span(240) + 20 {
            brain.rahab_sees(&realm);
            tick(&mut brain, [0, -1500, -200]);
        }
        assert_eq!(brain.state(), STANDING);
        brain.rahab_sees(&Realm::default());
        assert_eq!(states(&mut brain, [0, -1500, -200], span(240) + 3).last().map(|(state, _)| *state), Some(SHOOTING));
    }
}
