//! What monsters know of one another as enemies (`docs/notes/monster-perception.md`
//! §9): hunters and villagers have vampires for enemies, and whoever strikes a
//! monster becomes one.

use crate::engine::collision::CollisionMesh;
use crate::engine::frame::afar::Who;
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_hurt::{DEAD, DYING, IMPALED, SKEWERED, SPEARED};
use crate::engine::perception::{self, Prey, Sensed};

/// A monster remembers so many, Raziel among them.
const MOST: usize = 5;
/// Everyone takes notice of Raziel, of vampires and of humans.
const NOTICED: u32 = 0xB;
/// The sense of one of its allies that is not far.
const KIN: u8 = 0x02;
/// It throws nothing with one behind it that is not this far to its side.
const IN_THE_WAY: i64 = 200;

/// A monster that another one knows of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rival {
    pub(super) who: Who,
    pub(super) record: Sensed,
    pub(super) enemy: bool,
    /// It is one to eat.
    pub(super) food: bool,
    /// It is of a kind that it helps.
    pub(super) ally: bool,
}

/// A blow that is still open: the spheres that strike and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Swipe {
    pub edges: Vec<([i32; 3], i32)>,
    pub damage: i64,
    pub push: [i64; 2],
}

/// Whether two sets of spheres touch.
pub fn meet(one: &[([i32; 3], i32)], other: &[([i32; 3], i32)]) -> bool {
    one.iter().any(|&(at, radius)| {
        other.iter().any(|&(centre, girth)| {
            let gap: i64 = (0..3).map(|axis| i64::from(at[axis] - centre[axis]).pow(2)).sum();
            gap < i64::from(radius + girth).pow(2)
        })
    })
}

impl MonsterBrain {
    /// Dead, not only stunned: nothing touches it any more.
    pub fn is_dead(&self) -> bool {
        matches!(self.state(), DYING | DEAD | IMPALED | SKEWERED | SPEARED)
    }

    /// Its current enemy when that is not Raziel.
    pub fn rival(&self) -> Option<Who> {
        self.rival
    }

    /// What it knows of its current enemy: Raziel if he is one and it has any health, or else
    /// the nearest.
    pub(super) fn enemy(&self) -> Option<Sensed> {
        match self.rival {
            Some(who) => self.rivals.iter().find(|rival| rival.who == who).map(|rival| rival.record),
            None => self.sensed().copied().filter(|_| self.is_enemy()),
        }
    }

    pub(super) fn picks_enemy(&mut self) {
        let him = self.sensed().filter(|_| self.is_enemy()).map(|record| record.distance);
        let nearest = self.rivals.iter().filter(|rival| rival.enemy).min_by_key(|rival| rival.record.distance);
        let first = |rival: &&Rival| him.is_none_or(|him| self.starves() && rival.record.distance < him);
        let rival = nearest.filter(first).map(|rival| rival.who);
        if rival != self.rival {
            self.rival = rival;
            self.fight.forgets();
        }
    }

    /// The start of its turn: it forgets those that it has not sensed for long.
    pub fn forgets_rivals(&mut self) {
        let clock = self.clock();
        self.rivals.retain(|rival| rival.record.senses != 0 || clock <= rival.record.expires);
        self.rivals.iter_mut().for_each(|rival| rival.record.senses = 0);
    }

    /// One that it knows is somebody else in the unit that it has gone into.
    pub fn rival_goes(&mut self, was: Who, is: Who) {
        let known = self.rivals.iter_mut().map(|rival| &mut rival.who).chain(self.rival.as_mut());
        known.filter(|who| **who == was).for_each(|who| *who = is);
    }

    /// It forgets one that is gone.
    pub fn knows_only(&mut self, there: impl Fn(Who) -> bool) {
        self.rivals.retain(|rival| there(rival.who));
    }

    /// On its turn it looks for a monster of this `kind`.
    pub fn senses_rival(&mut self, position: [i32; 3], who: Who, kind: u32, dead: bool, prey: &Prey) {
        let (enemies, allies) = (self.setup.variant.enemies, self.setup.variant.allies);
        let food = kind & self.setup.variant.food != 0;
        if self.setup.boss || kind & (enemies | allies | NOTICED) == 0 && !food {
            return;
        }
        // Only what it sees of Raziel can be hidden by a wall.
        let open = CollisionMesh::default();
        let yaw = self.facing() + self.looks_aside();
        let Some((distance, local, mut bits)) = perception::sense(&self.setup.variant.senses, position, position, yaw, prey, &open) else { return };
        if kind & allies != 0 && distance < i64::from(self.setup.variant.ally_range) {
            bits |= KIN;
        }
        let expires = self.memory_until();
        let room = self.rivals.len() + usize::from(self.sensed().is_some()) < MOST;
        match self.rivals.iter_mut().find(|rival| rival.who == who) {
            Some(Rival { record, .. }) => {
                (record.distance, record.local) = (distance, local);
                record.senses |= bits;
                if bits != 0 {
                    record.expires = expires;
                }
            }
            None if bits != 0 && room => {
                let record = Sensed { distance, local, senses: bits, fresh: true, expires };
                self.rivals.push(Rival { who, record, enemy: kind & enemies != 0 && !dead || food, food, ally: kind & allies != 0 });
            }
            None => return,
        }
        if self.rival == Some(who) {
            self.watches(position, prey, distance, bits & perception::SEEN != 0);
        }
    }

    /// `who` strikes it, or is told to it by one of its kind: an enemy from now on.
    pub(super) fn turns_on(&mut self, who: Who, record: Sensed) {
        if let Some(known) = self.rivals.iter_mut().find(|rival| rival.who == who) {
            known.enemy = true;
            return;
        }
        if self.rivals.len() + usize::from(self.sensed().is_some()) >= MOST && !self.rivals.is_empty() {
            self.rivals.pop();
        }
        self.rivals.push(Rival { who, record, enemy: true, food: false, ally: false });
    }

    pub(super) fn has_met(&self, who: Who) -> bool {
        self.rivals.iter().any(|rival| rival.who == who)
    }

    /// The next blow that it takes is of `who`, and not of Raziel.
    pub fn blames(&mut self, who: Option<Who>) {
        self.blamed = who;
    }

    /// Somebody that it knows of stands nearer than its enemy and behind it. That is what
    /// the original asks, with a side that has a sign: in front of it nobody is in the way.
    pub(super) fn line_is_taken(&self, enemy: &Sensed) -> bool {
        let him = self.sensed().filter(|_| self.rival.is_some());
        let others = self.rivals.iter().filter(|rival| Some(rival.who) != self.rival).map(|rival| &rival.record);
        others.chain(him).any(|record| {
            let [aside, behind, _] = record.local;
            record.distance < enemy.distance && behind > 0 && aside < IN_THE_WAY
        })
    }

    /// The blow that it strikes now, if nothing has stopped it yet.
    pub fn swipe(&self, position: [i32; 3]) -> Option<Swipe> {
        let moves = self.setup.moves.as_ref()?;
        let index = self.fight.attack.filter(|_| self.fight.is_open())?;
        let (attack, strike) = (moves.attacks.get(index)?, moves.strikes.get(index)?.get(self.fight.chain_step)?);
        let edges = self.strike_edges(strike, position);
        (!edges.is_empty()).then_some(Swipe { edges, damage: attack.damage, push: attack.push })
    }

    /// Its blow ends at the first body that it touches.
    pub fn lands(&mut self) {
        self.fight.lands();
    }

    /// How far its blow pushes, and in how many frames.
    pub fn push(&self) -> [i64; 2] {
        let attack = self.setup.moves.as_ref().zip(self.fight.attack).and_then(|(moves, attack)| moves.attacks.get(attack));
        attack.map_or([0, 1], |attack| attack.push)
    }

    /// What another monster senses of it.
    pub fn as_prey(&self, position: [i32; 3]) -> Prey {
        let body = self.body(position);
        // The others see and aim at its bone 1.
        let pelvis = self.setup.moves.as_ref().map_or(0, |moves| moves.pelvis);
        // Whoever stands makes no noise.
        let (silent, moving) = (matches!(self.state(), 2 | 23), matches!(self.state(), 1 | 5 | 19));
        Prey {
            position,
            sight_point: [position[0], position[1], position[2] + pelvis],
            silent,
            moving,
            attacking: self.state() == 6,
            facing: self.facing(),
            body: body.first().map(|&first| [first, body.get(1).copied().unwrap_or(first)]),
            guard: Default::default(),
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::live::{LiveArena, LiveObject};
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_hurt::Blow;
    use crate::engine::monster_hurt::tests::wounded;
    use crate::engine::perception::SEEN;

    const VAMPIRE: u32 = 0x42;

    fn somebody(unit: i32) -> Who {
        let mut arena = LiveArena::new();
        let object = LiveObject {
            class: crate::engine::class::RenderClass::Unclassified,
            name: "skinner".to_string(),
            position: [0; 3],
            rotation: [0; 3],
            visible: true,
            slot: None,
            anim_index: 0,
            form: Default::default(),
            actor: None,
        };
        Who { unit, id: arena.spawn(object) }
    }

    /// A hunter: vampires are its enemies, and Raziel is not.
    fn hunter() -> MonsterBrain {
        let mut brain = wounded(0x4008);
        (brain.setup.variant.enemies, brain.setup.variant.allies) = (0x2002, 0x4008);
        brain
    }

    fn turn(brain: &mut MonsterBrain, seen: &[(Who, u32, bool, i32)]) {
        brain.forgets_rivals();
        for &(who, kind, dead, y) in seen {
            brain.senses_rival([0; 3], who, kind, dead, &prey(y));
        }
        brain.picks_enemy();
    }

    #[test]
    fn a_hunter_goes_for_the_nearest_vampire_that_is_not_dead() {
        let mut brain = hunter();
        let [near, far, dead, kin] = [1, 2, 3, 4].map(somebody);
        turn(&mut brain, &[(far, VAMPIRE, false, -900), (dead, VAMPIRE, true, -300), (kin, 0x4008, false, -200), (near, VAMPIRE, false, -500)]);
        assert_eq!(brain.rival(), Some(near));
        assert_eq!(brain.enemy().map(|record| record.fresh), Some(true));
        brain.switch(2);
        brain.run_pending_entry();
        let before = brain.setup.behaviour;
        brain.setup.triggered_behaviour = before + 1;
        brain.think([0; 3], &prey(-500), None, &CollisionMesh::default());
        assert!(matches!(brain.state(), 24 | 25), "it notices it: {}", brain.state());
        assert_eq!(brain.setup.behaviour, before, "only Raziel changes that");
        brain.knows_only(|who| who != near);
        brain.picks_enemy();
        assert_eq!(brain.rival(), Some(far));
    }

    #[test]
    fn raziel_comes_first_once_he_is_an_enemy() {
        let mut brain = hunter();
        let vampire = somebody(1);
        brain.refresh_senses([0; 3], &prey(-800), &CollisionMesh::default());
        turn(&mut brain, &[(vampire, VAMPIRE, false, -500)]);
        assert_eq!(brain.rival(), Some(vampire), "it sees him, but he is no enemy");
        brain.turns_on_him();
        brain.picks_enemy();
        assert_eq!((brain.rival(), brain.enemy()), (None, brain.sensed().copied()));
    }

    #[test]
    fn who_strikes_it_becomes_its_enemy_and_raziel_does_not() {
        let mut brain = wounded(VAMPIRE);
        brain.setup.variant.enemies = 0;
        let man = somebody(1);
        turn(&mut brain, &[(man, 0x4008, false, -500)]);
        assert_eq!(brain.rival(), None);
        brain.blames(Some(man));
        assert!(brain.take_blow([0; 3], Blow { from: [0, -500, 0], damage: 0x100, push_distance: 0, push_frames: 1, fire: false }));
        brain.picks_enemy();
        assert_eq!((brain.rival(), brain.is_enemy()), (Some(man), false));
    }

    #[test]
    fn it_still_goes_for_one_that_went_into_another_unit() {
        let mut brain = hunter();
        let [here, there] = [1, 2].map(somebody);
        turn(&mut brain, &[(here, VAMPIRE, false, -500)]);
        brain.rival_goes(here, there);
        brain.knows_only(|who| who == there);
        brain.picks_enemy();
        assert_eq!(brain.rival(), Some(there));
    }

    #[test]
    fn it_remembers_five_at_most() {
        let mut brain = hunter();
        let crowd: Vec<_> = (0..8).map(|unit| (somebody(unit), VAMPIRE, false, -500 - 10 * unit)).collect();
        turn(&mut brain, &crowd);
        assert_eq!(brain.rivals.len(), 5);
    }

    #[test]
    fn a_nearer_one_behind_it_keeps_it_from_throwing() {
        let record = |aside: i64, ahead: i64| Sensed { distance: ahead.abs(), local: [aside, -ahead, 0], senses: SEEN, fresh: false, expires: 0 };
        for (aside, ahead, taken) in [(0, 500, false), (0, -500, true), (250, -500, false), (-250, -500, true), (0, -1500, false)] {
            let mut brain = hunter();
            let [enemy, other] = [1, 2].map(somebody);
            brain.rivals = vec![Rival { who: enemy, record: record(0, 1000), enemy: true, food: false, ally: false }, Rival { who: other, record: record(aside, ahead), enemy: false, food: false, ally: false }];
            brain.rival = Some(enemy);
            assert_eq!(brain.line_is_taken(&record(0, 1000)), taken, "{aside} {ahead}");
        }
    }
}
