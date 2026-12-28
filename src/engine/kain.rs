//! Kain at the Pillars, with the Soul Reaver in his hand (`docs/notes/kain.md`):
//! what the function table of his kind does instead of the common states of
//! [`MonsterBrain`].

use crate::engine::fading::ALL;
use crate::engine::glows::Shape;
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::MonsterAct;
use crate::engine::perception::{self, Prey};
use crate::engine::player_health::approx_distance;

/// The model flags of his kind.
pub const KIND: u32 = 0x10002;
/// The weapon that makes this his first fight.
pub const WEAPON: &str = "matsrevr";

/// The bones his weapon hangs from: at first, and once he has drawn it.
const SHEATH: usize = 14;
const DRAWN: usize = 0x24;

const VANISHING: i32 = 1;
const STANDING: i32 = 2;
const FIRING: i32 = 6;
const STRUCK: i32 = 8;
const CHARGING: i32 = 13;

/// Two ticks make a frame of 1/30 s.
const FRAME: u64 = 2;
/// How long the light takes to reach a victim it cannot miss, in frames.
const STRIKES: i16 = 5;
/// Faster than this in a frame, he does not get away from the light.
const RUNS: i64 = 10;
/// The light burns him within this of a point of his body.
const BURNS: i64 = 300;

/// Places in [`Traits::clips`], and of the clips of the blows that count.
const IDLE: usize = 1;
const HURT: usize = 4;
const CLIPS: usize = 10;

/// His attacks: the three lights from near, the one from afar and the one that a
/// scene asks for.
const NEAR: usize = 0;
pub const FAR: usize = 1;
const ASKED: usize = 4;
const CHARGES: usize = 6;

/// What his model says about the fight. Times are in frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Traits {
    /// The blows that end it.
    pub blows: usize,
    /// He fades away, is gone and fades in.
    pub fades_out: i16,
    pub gone: i16,
    pub fades_in: i16,
    /// How long he fires, and how long the light from afar flies.
    pub fires: i16,
    pub flies: i16,
    /// Nearer than this he uses three lights.
    pub near: i64,
    /// With his victim farther than this from the middle, he goes there.
    pub far: i64,
    /// How long the light from afar is.
    pub length: i64,
    /// How long he charges after each blow, here and in his last fight.
    pub charges: [i16; CHARGES],
    pub clips: [i8; CLIPS],
    /// The bone of the hand with the weapon, and where it is as he fires afar.
    pub drawn: usize,
    pub hand: [i32; 3],
}

impl Traits {
    /// Read them behind the monster record at `record`.
    pub fn read(data: &[u8], record: usize) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        if word(record + 0x10)? != KIND {
            return None;
        }
        let (tune, clips) = (word(record + 4)? as usize, word(record + 8)? as usize);
        let half = |at: usize| Some(i16::from_le_bytes(data.get(tune + 2 * at..tune + 2 * at + 2)?.try_into().ok()?));
        let mut charges = [0; CHARGES];
        for (at, charge) in charges.iter_mut().enumerate() {
            *charge = half(9 + at)?;
        }
        let list: [u8; CLIPS] = data.get(clips..clips + CLIPS)?.try_into().ok()?;
        Some(Self {
            blows: usize::try_from(half(0)?).ok()?,
            fades_out: half(1)?,
            gone: half(2)?,
            fades_in: half(3)?,
            fires: half(4)?,
            flies: half(5)?,
            near: half(6)?.into(),
            far: half(7)?.into(),
            length: half(8)?.into(),
            charges,
            clips: list.map(|clip| clip as i8),
            drawn: usize::from(*data.get(record + DRAWN)?),
            hand: [0; 3],
        })
    }
}

/// How far he is with leaving one place for another.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Leap {
    #[default]
    Leaves,
    FadesOut,
    Gone,
    FadesIn,
    There,
}

/// How far he is with the light he throws.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Shot {
    #[default]
    Aims,
    Flies,
    Lands,
    Holds,
}

/// The light from his weapon now: its bone, where it ends and which of the
/// effects of his model it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rays {
    pub bone: usize,
    pub ends: Vec<[i32; 3]>,
    pub effect: u8,
}

/// The light around his hand with `left` of 4096 of the time to go.
pub fn halo(at: [i32; 3], left: i64) -> Shape {
    let left = left as f32 / 4096.0;
    Shape::Halo { at: at.map(|side| side as f32), radii: [128.0 * left, 64.0 + 960.0 * left], colour: [0x1F, 0x1F, 0xBF] }
}

/// What he remembers of the fight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kain {
    traits: Traits,
    /// The marks of the level of the fight, while his victim is in it.
    marks: Vec<([i32; 3], u16)>,
    /// The blows that counted.
    hurt: usize,
    beaten: bool,
    leap: Leap,
    /// The time of what he is doing is over.
    until: u64,
    goal: [i32; 3],
    shot: Shot,
    /// His victim cannot miss the light: three from near, or on the run.
    near: bool,
    running: bool,
    /// Where the light from afar goes.
    aim: [i32; 3],
    rays: Option<Rays>,
    /// Where his victim was in the last two ticks.
    was: [[i32; 3]; 2],
    /// What a scene asked: to fire until it says so, and to go for good.
    asked: bool,
    leaves: bool,
    drawn: bool,
    left: bool,
}

/// The distance the original estimates between two points.
fn far(from: [i32; 3], to: [i32; 3]) -> i64 {
    let mut parts = [0, 1, 2].map(|axis| (i64::from(from[axis]) - i64::from(to[axis])).abs());
    parts.sort_unstable();
    (parts[2] * 30 + parts[1] * 12 + parts[0] * 9) / 32
}

fn flat(from: [i32; 3], to: [i32; 3]) -> i64 {
    approx_distance(i64::from(from[0]) - i64::from(to[0]), i64::from(from[1]) - i64::from(to[1]))
}

fn frames(count: i16) -> u64 {
    u64::try_from(count).unwrap_or(0) * FRAME
}

/// The point `part` of `whole` along the way between two others.
fn between(from: [i32; 3], to: [i32; 3], part: i64, whole: i64) -> [i32; 3] {
    [0, 1, 2].map(|axis| from[axis] + ((i64::from(to[axis]) - i64::from(from[axis])) * part / whole.max(1)) as i32)
}

/// The point of a line that is nearest to `point`.
fn nearest(from: [i32; 3], to: [i32; 3], point: [i32; 3]) -> [i32; 3] {
    let way = [0, 1, 2].map(|axis| i64::from(to[axis]) - i64::from(from[axis]));
    let off = [0, 1, 2].map(|axis| i64::from(point[axis]) - i64::from(from[axis]));
    let dot = |a: [i64; 3], b: [i64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let whole = dot(way, way).max(1);
    let part = dot(way, off).clamp(0, whole) * 0x1000 / whole;
    between(from, to, part, 0x1000)
}

impl Kain {
    pub fn new(traits: &Traits) -> Self {
        Self {
            traits: traits.clone(),
            marks: Vec::new(),
            hurt: 0,
            beaten: false,
            leap: Leap::There,
            until: 0,
            goal: [0; 3],
            shot: Shot::Aims,
            near: false,
            running: false,
            aim: [0; 3],
            rays: None,
            was: [[0; 3]; 2],
            asked: false,
            leaves: false,
            drawn: false,
            left: false,
        }
    }

    /// The place he goes to: the first mark when his victim is far from it, or
    /// else the one of the first four that is farthest from his victim.
    fn place_far_from(&self, prey: [i32; 3]) -> Option<[i32; 3]> {
        let of = |number: u16| self.marks.iter().find(|(_, mark)| *mark == number).map(|(at, _)| *at);
        if let Some(middle) = of(1).filter(|middle| flat(*middle, prey) >= self.traits.far) {
            return Some(middle);
        }
        let four = self.marks.iter().filter(|(_, mark)| (1..=4).contains(mark)).map(|(at, _)| *at);
        four.fold(None, |best: Option<[i32; 3]>, at| if best.is_none_or(|best| flat(at, prey) > flat(best, prey)) { Some(at) } else { best })
    }

    fn hand(&self, position: [i32; 3], facing: i64) -> [i32; 3] {
        perception::body_point(position, self.traits.hand, facing)
    }

    /// The bone his weapon hangs from.
    pub fn grip(&self) -> usize {
        if self.drawn { self.traits.drawn } else { SHEATH }
    }

    /// How far the light in the air still has to go, of how much.
    fn to_go(&self, clock: u64) -> (i64, i64) {
        let whole = frames(if self.near { STRIKES } else { self.traits.flies }) as i64;
        let ends = self.until as i64 - frames(self.traits.fires) as i64;
        ((ends - clock as i64 + whole).clamp(0, whole), whole)
    }

    /// The light of this tick. `true` when it reaches his victim.
    fn shines(&mut self, clock: u64, position: [i32; 3], facing: i64, bone: usize, prey: &Prey) -> bool {
        let hand = self.hand(position, facing);
        let (left, whole) = self.to_go(clock);
        let effect = u8::from(!self.near);
        if self.near || self.running {
            let body = |part: i32| [0, 1, 2].map(|axis| prey.position[axis] + (prey.sight_point[axis] - prey.position[axis]) * part / 3);
            let parts = if self.near { 1..=3 } else { 3..=3 };
            let ends = parts.map(|part| between(body(part), hand, left, whole)).collect();
            self.rays = Some(Rays { bone, ends, effect });
            return left < 1;
        }
        let way = [0, 1, 2].map(|axis| i64::from(self.aim[axis]) - i64::from(hand[axis]));
        let long = way.iter().map(|side| side * side).sum::<i64>().isqrt().max(1);
        let reach = self.traits.length * (whole - left) / whole;
        let tip = [0, 1, 2].map(|axis| hand[axis] + (way[axis] * reach / long) as i32);
        let hits = far(nearest(hand, tip, prey.position), prey.sight_point) < BURNS;
        if hits {
            self.running = true;
            self.until = clock + frames(self.traits.fires) - frames(self.traits.flies);
        }
        self.rays = Some(Rays { bone, ends: vec![if hits { prey.sight_point } else { tip }], effect });
        hits
    }
}

impl MonsterBrain {
    /// Kain when his weapon is there: his last fight has other rules.
    pub(super) fn becomes_kain(&mut self, armed: bool) {
        let traits = self.setup.moves.as_ref().and_then(|moves| moves.kain.as_ref()).filter(|_| armed);
        self.kain = traits.map(|traits| Box::new(Kain::new(traits)));
        if self.kain.is_some() {
            self.stand();
            self.switch(STANDING);
        }
    }

    /// Kain as he is, for what shows him.
    pub fn kain(&self) -> Option<&Kain> {
        self.kain.as_deref()
    }

    /// The marks of the level where the fight is, while his victim is there.
    pub fn sees_marks(&mut self, marks: impl FnOnce() -> Vec<([i32; 3], u16)>) {
        if let Some(boss) = &mut self.kain {
            boss.marks = marks();
        }
    }

    /// What scripts see of him: 1 once he is beaten.
    pub(super) fn kain_tells(&self) -> Option<i32> {
        self.kain.as_ref().map(|boss| i32::from(boss.beaten))
    }

    /// `0x1000017`: what scripts tell him. 0 he goes for good, 2 he draws his
    /// weapon, 3 he fires at Raziel until 4.
    pub(super) fn kain_told(&mut self, what: i32) {
        let Some(boss) = &mut self.kain else { return };
        match what {
            0 => {
                boss.leaves = true;
                self.switch(STANDING);
            }
            2 => boss.drawn = true,
            3 => {
                boss.asked = true;
                self.switch(FIRING);
            }
            4 if boss.asked => {
                (boss.asked, boss.rays) = (false, None);
                self.switch(STANDING);
            }
            _ => {}
        }
    }

    /// He does what a scene asked, though it holds him.
    pub fn obeys(&self) -> bool {
        self.kain.as_ref().is_some_and(|boss| boss.asked || boss.leaves)
    }

    /// He cannot be seen: he is between two places.
    pub fn vanished(&self) -> bool {
        self.kain.as_ref().is_some_and(|boss| boss.left || boss.leap == Leap::Gone)
    }

    /// He has gone for good.
    pub fn has_left(&self) -> bool {
        self.kain.as_ref().is_some_and(|boss| boss.left)
    }

    /// The light of his weapon.
    pub fn rays(&self) -> Option<&Rays> {
        self.kain.as_ref()?.rays.as_ref()
    }

    /// The light that closes around his hand as he charges: the bone, and how
    /// much of the time is left, 4096 for all.
    pub fn charge(&self) -> Option<(usize, i64)> {
        let boss = self.kain.as_ref().filter(|_| self.state() == CHARGING && !self.entry_pending())?;
        let bone = usize::from(self.setup.moves.as_ref()?.attacks.get(NEAR)?.bone);
        let whole = frames(*boss.traits.charges.get(boss.hurt)?).max(1);
        Some((bone, (boss.until.saturating_sub(self.clock()) * 0x1000 / whole) as i64))
    }

    /// A blow. `None` when it is not him. It only counts while he charges or
    /// fires: he flinches, and the third one beats him.
    pub(super) fn kain_struck(&mut self) -> Option<bool> {
        self.kain.as_ref()?;
        let open = matches!(self.state(), CHARGING | FIRING) && !self.obeys();
        if open {
            self.switch(STRUCK);
        }
        Some(open)
    }

    /// His tick. `false` for others.
    pub(super) fn kain_thinks(&mut self, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) -> bool {
        if self.kain.is_none() {
            return false;
        }
        if self.take_entry() {
            self.kain_enters(position, prey);
        }
        act.step = [0; 2];
        match self.state() {
            VANISHING => self.leaps(position, prey, act),
            STANDING => self.stands_by(position, prey, act),
            CHARGING => self.charges_up(position, prey),
            FIRING => self.fires(position, prey, act),
            STRUCK => self.recovers(),
            // Whatever else took him ends here.
            _ => self.switch(STANDING),
        }
        if let Some(boss) = &mut self.kain {
            boss.was = [prey.position, boss.was[0]];
        }
        true
    }

    fn kain_plays(&mut self, clip: usize, looping: bool) {
        let clip = self.kain.as_ref().and_then(|boss| usize::try_from(*boss.traits.clips.get(clip)?).ok());
        if !self.play(clip, looping) {
            self.stand();
        }
    }

    fn kain_attack(&self) -> usize {
        self.kain.as_ref().map_or(FAR, |boss| if boss.asked { ASKED } else if boss.near { NEAR } else { FAR })
    }

    fn kain_enters(&mut self, position: [i32; 3], prey: &Prey) {
        let (clock, state) = (self.clock(), self.state());
        let Some(boss) = &mut self.kain else { return };
        if state != FIRING {
            boss.rays = None;
        }
        self.fading.set(0);
        match state {
            VANISHING => {
                boss.leap = Leap::Leaves;
                self.kain_plays(IDLE, true);
            }
            STANDING => {
                boss.leap = if boss.leaves { Leap::Leaves } else { Leap::There };
                self.kain_plays(IDLE, true);
            }
            CHARGING => boss.until = clock + frames(boss.traits.charges.get(boss.hurt).copied().unwrap_or(0)),
            FIRING => {
                boss.shot = Shot::Aims;
                boss.near = boss.asked || flat(position, prey.position) < boss.traits.near;
                boss.running = !boss.near && flat(prey.position, boss.was[1]) > RUNS;
                let attack = self.setup.moves.as_ref().and_then(|moves| moves.attacks.get(self.kain_attack()).cloned());
                let (first, winds) = attack.map_or((None, 0), |attack| (attack.chain.first().copied(), attack.opens.1));
                if let Some(boss) = &mut self.kain {
                    boss.until = clock + winds.max(0) as u64 * FRAME;
                }
                if !self.play(first, false) {
                    self.stand();
                }
            }
            STRUCK => {
                boss.hurt += 1;
                let clip = HURT + (boss.hurt - 1).min(boss.traits.blows);
                self.kain_plays(clip, false);
            }
            _ => {}
        }
    }

    /// State 1: he fades away and comes back far from his victim.
    fn leaps(&mut self, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) {
        let clock = self.clock();
        let Some(boss) = &mut self.kain else { return };
        match boss.leap {
            Leap::Leaves => {
                (boss.leap, boss.until) = (Leap::FadesOut, clock + frames(boss.traits.fades_out + 1));
                self.fading.to(ALL, boss.traits.fades_out.into());
            }
            _ if clock < boss.until => {}
            Leap::FadesOut if boss.leaves => (boss.left, boss.leap) = (true, Leap::Gone),
            Leap::FadesOut => (boss.leap, boss.until) = (Leap::Gone, clock + frames(boss.traits.gone)),
            Leap::Gone => {
                boss.goal = boss.place_far_from(prey.position).unwrap_or(position);
                (boss.leap, boss.until) = (Leap::FadesIn, clock + frames(boss.traits.fades_in + 1));
                self.fading.to(0, boss.traits.fades_in.into());
                let goal = boss.goal;
                act.place = Some(goal);
                self.face(perception::facing_toward(goal, prey.position));
            }
            Leap::FadesIn => boss.leap = Leap::There,
            Leap::There => {
                let here = !boss.marks.is_empty();
                self.switch(if here { CHARGING } else { STANDING });
            }
        }
    }

    /// State 2: nothing, unless his victim is in the level and he is not beaten.
    fn stands_by(&mut self, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) {
        let Some(boss) = &self.kain else { return };
        if boss.leaves {
            self.leaps(position, prey, act);
        } else if !boss.beaten && !boss.marks.is_empty() {
            self.switch(VANISHING);
        }
    }

    /// State 13: he charges, and then turns to his victim.
    fn charges_up(&mut self, position: [i32; 3], prey: &Prey) {
        if self.kain.as_ref().is_some_and(|boss| self.clock() < boss.until) {
            return;
        }
        self.turn_toward(position, prey.position);
        if self.facing() == perception::facing_toward(position, prey.position) & 0xfff {
            self.switch(FIRING);
        }
    }

    /// State 6: the light leaves his weapon after the first clip has begun. It
    /// holds his victim until it ends, and then he vanishes.
    fn fires(&mut self, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) {
        self.face(perception::facing_toward(position, prey.position));
        let (clock, facing, number) = (self.clock(), self.facing(), self.kain_attack());
        let Some(moves) = self.setup.moves.clone() else { return };
        let Some(attack) = moves.attacks.get(number) else { return self.switch(VANISHING) };
        let bone = usize::from(attack.bone);
        let Some(boss) = &mut self.kain else { return };
        let mut over = false;
        match boss.shot {
            Shot::Aims if clock < boss.until => {}
            Shot::Aims => {
                boss.aim = prey.sight_point;
                (boss.shot, boss.until) = (Shot::Flies, clock + frames(boss.traits.fires));
            }
            Shot::Flies => {
                let hits = boss.shines(clock, position, facing, bone, prey);
                if boss.asked {
                    // Only the scene ends it.
                } else if hits {
                    boss.shot = Shot::Lands;
                    act.holds = Some(boss.until.saturating_sub(clock));
                } else {
                    over = clock >= boss.until;
                }
            }
            Shot::Lands | Shot::Holds => {
                if boss.shot == Shot::Lands {
                    // Twice what the same number is for others.
                    act.damage = Some(2 * attack.damage);
                    boss.shot = Shot::Holds;
                }
                boss.shines(clock, position, facing, bone, prey);
                over = clock >= boss.until;
            }
        }
        if self.fight.play.is_some_and(|play| play.ended && !play.looping) {
            self.play(attack.chain.get(1).copied(), true);
        }
        if over {
            self.switch(VANISHING);
        }
    }

    /// State 8: the clip of the blow, and then he vanishes or is beaten.
    fn recovers(&mut self) {
        if self.fight.play.is_some_and(|play| !play.ended) {
            return;
        }
        let Some(boss) = &mut self.kain else { return };
        boss.beaten |= boss.hurt >= boss.traits.blows;
        let beaten = boss.beaten;
        self.switch(if beaten { STANDING } else { VANISHING });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster::{Footing, MonsterSetup};
    use crate::engine::monster_hurt::Blow;
    use crate::monster_data::{MonsterAttributes, tests::synthetic_monster};
    use crate::monster_moves::{MonsterMoves, tests::clip};
    use std::sync::Arc;

    const MARKS: [([i32; 3], u16); 5] = [([0, 0, 0], 1), ([-4000, 0, 0], 2), ([4000, 0, 0], 3), ([0, -6000, 0], 4), ([0, 9000, 0], 6)];

    fn traits() -> Traits {
        let clips = [0; CLIPS];
        Traits { blows: 3, fades_out: 2, gone: 3, fades_in: 2, fires: 60, flies: 30, near: 1280, far: 6400, length: 12000, charges: [12, 9, 6, 4, 12, 18], clips, drawn: 26, hand: [0, 0, 400] }
    }

    fn kain() -> MonsterBrain {
        let bytes = synthetic_monster(0, &[(640, 240, 2, 2, false)]);
        let attributes = MonsterAttributes::parse(&bytes).expect("monster");
        let mut moves = MonsterMoves::parse(&bytes, None).expect("moves");
        let mut attack = moves.attacks[0].clone();
        (attack.chain, attack.opens, attack.damage) = (vec![0, 0], (0, 10), 0x3100);
        moves.attacks = vec![attack; 5];
        moves.clips = vec![Some(clip())];
        moves.kain = Some(traits());
        let setup = MonsterSetup { moves: Some(Arc::new(moves)), ..MonsterSetup::new(&attributes, &[]).expect("setup") };
        let mut brain = MonsterBrain::new(setup);
        brain.create(Footing::Nothing);
        brain.lair(&[], true);
        brain
    }

    fn prey(at: [i32; 3]) -> Prey {
        Prey { position: at, sight_point: [at[0], at[1], at[2] + 317], silent: false, moving: false, attacking: false, facing: 0, body: None }
    }

    /// What happens until `done` says so, and in how many ticks.
    fn until(brain: &mut MonsterBrain, at: &mut [i32; 3], prey: &Prey, done: impl Fn(&MonsterBrain) -> bool) -> (Vec<i64>, u64, u64) {
        let (mut damage, mut holds) = (Vec::new(), 0);
        for tick in 1..2000 {
            brain.fades_on(&crate::engine::realm::Realm::default(), tick % 2 == 0);
            let act = brain.think(*at, prey, None, &CollisionMesh::default());
            *at = act.place.unwrap_or(*at);
            damage.extend(act.damage);
            holds = holds.max(act.holds.unwrap_or(0));
            if done(brain) {
                return (damage, holds, tick);
            }
        }
        panic!("it never comes: state {}", brain.state());
    }

    fn state(state: i32) -> impl Fn(&MonsterBrain) -> bool {
        move |brain| brain.state() == state && !brain.entry_pending()
    }

    fn blow() -> Blow {
        Blow { from: [0; 3], damage: 0x1000, push_distance: 0, push_frames: 0, fire: false }
    }

    #[test]
    fn he_waits_for_his_victim_and_goes_to_the_farthest_mark() {
        let (mut brain, mut at) = (kain(), [5, 5, 5]);
        let victim = prey([0, -1000, 0]);
        for _ in 0..50 {
            brain.think(at, &victim, None, &CollisionMesh::default());
        }
        assert_eq!((brain.state(), brain.vanished()), (STANDING, false), "nobody is in the level");
        brain.sees_marks(|| MARKS.to_vec());
        until(&mut brain, &mut at, &victim, |brain| brain.faint() == ALL / 2);
        until(&mut brain, &mut at, &victim, MonsterBrain::vanished);
        assert_eq!(brain.faint(), ALL);
        until(&mut brain, &mut at, &victim, |brain| !brain.vanished());
        assert_eq!((at, brain.facing()), ([0, -6000, 0], 0x800), "he looks at him from there");
        until(&mut brain, &mut at, &victim, state(CHARGING));
        assert_eq!(brain.faint(), 0);
        assert_eq!(brain.charge(), Some((usize::from(brain.setup.moves.as_ref().unwrap().attacks[0].bone), 0x1000)));
        // From the way in, the middle is far enough.
        let mut far = Kain::new(&traits());
        far.marks = MARKS.to_vec();
        assert_eq!(far.place_far_from([0, -7000, 0]), Some([0; 3]));
    }

    #[test]
    fn the_light_goes_where_he_stood_unless_he_ran() {
        let shoot = |before: [i32; 3], after: [i32; 3]| {
            let (mut brain, mut at) = (kain(), [0; 3]);
            brain.sees_marks(|| MARKS.to_vec());
            let start = prey([0, -4000, 0]);
            brain.kain.as_mut().unwrap().was = [before; 2];
            brain.switch(FIRING);
            until(&mut brain, &mut at, &start, |brain| brain.rays().is_some());
            until(&mut brain, &mut at, &prey(after), state(VANISHING))
        };
        let (damage, holds, _) = shoot([0, -4000, 0], [0, -4000, 0]);
        assert_eq!(damage, [0x6200], "twice the number of the attack, once");
        assert!((60..=62).contains(&holds), "he is held while it burns: {holds}");
        assert_eq!(shoot([0, -4000, 0], [1500, -4000, 0]).0, [], "he stepped aside");
        assert_eq!(shoot([0, -3900, 0], [1500, -4000, 0]).0, [0x6200], "he was running");
    }

    #[test]
    fn from_near_three_lights_find_him() {
        let (mut brain, mut at) = (kain(), [0; 3]);
        brain.sees_marks(|| MARKS.to_vec());
        brain.switch(FIRING);
        let victim = prey([0, -900, 0]);
        until(&mut brain, &mut at, &victim, |brain| brain.rays().is_some());
        assert_eq!(brain.rays().map(|rays| (rays.ends.len(), rays.effect)), Some((3, 0)));
        assert_eq!(until(&mut brain, &mut at, &victim, state(VANISHING)).0, [0x6200]);
    }

    #[test]
    fn only_blows_while_he_charges_or_fires_count_and_three_beat_him() {
        let (mut brain, mut at) = (kain(), [0; 3]);
        let victim = prey([0, -1000, 0]);
        brain.sees_marks(|| MARKS.to_vec());
        assert!(!brain.take_blow(at, blow()));
        for left in [2, 1, 0] {
            until(&mut brain, &mut at, &victim, state(CHARGING));
            assert_eq!(brain.tells(at), Some([0; 2]));
            assert!(brain.take_blow(at, blow()));
            brain.think(at, &victim, None, &CollisionMesh::default());
            assert!(!brain.take_blow(at, blow()), "{left} to go");
        }
        until(&mut brain, &mut at, &victim, state(STANDING));
        assert_eq!(brain.tells(at), Some([1; 2]));
        for _ in 0..200 {
            brain.think(at, &victim, None, &CollisionMesh::default());
        }
        assert_eq!(brain.state(), STANDING, "he is beaten");
    }

    #[test]
    fn a_scene_makes_him_fire_without_harm_and_leave() {
        let (mut brain, mut at) = (kain(), [0; 3]);
        let victim = prey([0, -4000, 0]);
        brain.told(3, at);
        assert!(brain.obeys());
        for _ in 0..400 {
            assert_eq!(brain.think(at, &victim, None, &CollisionMesh::default()).damage, None);
        }
        assert_eq!((brain.state(), brain.rays().map(|rays| rays.ends.len())), (FIRING, Some(3)));
        brain.told(4, at);
        assert!(!brain.obeys() && brain.rays().is_none());
        brain.told(0, at);
        until(&mut brain, &mut at, &victim, MonsterBrain::gone);
        assert!(brain.vanished());
    }

    #[test]
    fn without_his_sword_he_is_a_monster_like_others() {
        let mut brain = kain();
        brain.lair(&MARKS, false);
        assert!(brain.kain().is_none() && brain.tells([0; 3]).is_none());
    }
}
