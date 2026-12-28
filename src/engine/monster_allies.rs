//! What monsters do with those of their kind (`docs/notes/monster-combat.md`
//! §8e): one that notices Raziel calls the others, and a `sluagh` is only brave
//! in company.

use crate::engine::monster::{MonsterBrain, NO_STATE};
use crate::engine::monster_ghost::SLUAGH;
use crate::engine::perception::{self, Prey, Sensed};

/// The clip of the one that calls.
pub(super) const CALL: usize = 0x2A;
/// An ally that was near is still so this much farther.
const LEEWAY: i64 = 300;

/// The nearest of its kind: where it is, how far, and whether that is near.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ally {
    pub at: [i32; 3],
    pub distance: i64,
    pub near: bool,
}

/// The original's distance between two places.
fn apart(one: [i32; 3], other: [i32; 3]) -> i64 {
    let mut gap = [0, 1, 2].map(|axis| i64::from(one[axis] - other[axis]).abs());
    gap.sort_unstable();
    (gap[2] * 30 + gap[1] * 12 + gap[0] * 9) >> 5
}

impl MonsterBrain {
    /// Whether it calls somebody when it notices an enemy.
    pub(super) fn calls_out(&self) -> bool {
        !self.setup.quiet && self.setup.variant.allies != 0
    }

    /// Whom it has just called.
    pub fn takes_call(&mut self) -> Option<u32> {
        std::mem::take(&mut self.calling).then_some(self.setup.variant.allies)
    }

    /// `0x1000011`: one of its kind has seen Raziel. He is its enemy from now on,
    /// if it did not know of him and he is not too far.
    pub fn hears_call(&mut self, position: [i32; 3], prey: &Prey) {
        let near = apart(position, prey.position) < i64::from(self.setup.variant.call_range);
        if !near || self.sensed().is_some() || self.state() == NO_STATE || self.defeated() || self.petrified() || self.held() {
            return;
        }
        let (distance, local) = perception::relative(position, self.facing(), prey.position);
        let expires = self.memory_until();
        self.remember(Sensed { distance, local, senses: 0, fresh: true, expires });
        (self.wronged, self.called) = (true, true);
    }

    /// A `sluagh`, which looks for company.
    pub fn flocks(&self) -> bool {
        self.setup.model_flags == SLUAGH
    }

    /// Where those of its kind are.
    pub fn sees_allies(&mut self, position: [i32; 3], kin: impl Iterator<Item = [i32; 3]>) {
        let flat = |at: [i32; 3]| crate::engine::player_health::approx_distance(i64::from(at[0] - position[0]), i64::from(at[1] - position[1]));
        let known = kin.map(|at| (flat(at), at)).filter(|(distance, _)| *distance < i64::from(self.setup.variant.ally_range));
        let within = self.combat().map_or(0, |combat| i64::from(combat.ally_apart)) + if self.has_company() { LEEWAY } else { 0 };
        self.ally = known.min().map(|(distance, at)| Ally { at, distance, near: distance < within });
    }

    /// One of its kind is near it.
    pub(super) fn has_company(&self) -> bool {
        self.ally.is_some_and(|ally| ally.near)
    }

    /// The one it joins before it goes for the enemy.
    pub(super) fn joins(&self) -> Option<Ally> {
        self.ally.filter(|ally| self.flocks() && !ally.near)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster_ghost::{tests::prey, FLEEING};
    use crate::engine::monster_hurt::tests::wounded;

    fn kind(flags: u32, allies: u32) -> MonsterBrain {
        let mut brain = wounded(flags);
        (brain.setup.variant.allies, brain.setup.variant.call_range, brain.setup.variant.ally_range) = (allies, 7680, 9600);
        std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).variants[0].combat.as_mut().expect("combat").ally_apart = 3000;
        brain
    }

    #[test]
    fn one_that_notices_him_calls_its_kind_and_only_once() {
        let mut brain = kind(0x42, 0x40);
        brain.switch(25);
        brain.run_pending_entry();
        assert_eq!((brain.takes_call(), brain.takes_call()), (Some(0x40), None));
        for silent in [kind(0x42, 0), { let mut quiet = kind(0x42, 0x40); quiet.setup.quiet = true; quiet }] {
            let mut brain = silent;
            brain.switch(25);
            brain.run_pending_entry();
            assert_eq!(brain.takes_call(), None);
        }
    }

    #[test]
    fn who_hears_the_call_takes_him_for_an_enemy() {
        let hears = |y: i32, knows: bool| {
            let mut brain = kind(0x4008, 0x8000);
            brain.setup.variant.enemies = 2;
            brain.switch(2);
            brain.run_pending_entry();
            if knows {
                brain.remember(Sensed { distance: 400, local: [0; 3], senses: 0, fresh: false, expires: 9000 });
            }
            brain.hears_call([0; 3], &prey(y));
            brain.think([0; 3], &prey(y), None, &CollisionMesh::default());
            (brain.is_enemy(), brain.state())
        };
        assert_eq!(hears(-1000, false), (true, 25), "it does not have to be far for this state");
        assert_eq!(hears(-9000, false), (false, 2), "too far");
        assert_eq!(hears(-1000, true), (false, 2), "it knew him, and he was no enemy");
    }

    #[test]
    fn a_sluagh_alone_keeps_away_and_joins_another_first() {
        let state = |kin: &[[i32; 3]]| {
            let mut brain = kind(SLUAGH, SLUAGH & !2);
            let far = prey(-3000);
            brain.refresh_senses([0; 3], &far, &CollisionMesh::default());
            brain.switch(13);
            brain.sees_allies([0; 3], kin.iter().copied());
            let record = *brain.sensed().expect("seen");
            brain.decide([0; 3], &far, record, &CollisionMesh::default());
            brain.run_pending_entry();
            (brain.state(), brain.seeks([0; 3], &far))
        };
        assert_eq!(state(&[]).0, FLEEING);
        assert_eq!(state(&[[0, 5000, 0]]), (1, Some([0, 5000, 0])));
        assert_eq!(state(&[[0, 1000, 0], [0, 5000, 0]]), (1, Some([0, -3000, 0])));
        assert_eq!(state(&[[0, 12000, 0]]).0, FLEEING, "it does not know of one so far");
    }

    #[test]
    fn a_weak_sluagh_stays_when_it_has_company() {
        let mut brain = kind(SLUAGH, 0x800);
        brain.setup.lost = 0;
        assert!(brain.health() >= 0x2000 && !brain.scared(500));
        brain.hurt = crate::engine::monster_hurt::Hurt::of((brain.health() - 0x1000) << 12);
        assert!(brain.scared(500));
        brain.sees_allies([0; 3], [[0, 2900, 0]].into_iter());
        assert!(!brain.scared(500));
        brain.sees_allies([0; 3], [[0, 3300, 0]].into_iter());
        assert!(!brain.scared(500), "that one is still near");
        brain.sees_allies([0; 3], [[0, 4000, 0]].into_iter());
        assert!(brain.scared(500));
        let mut wraith = kind(crate::engine::monster_ghost::WRAITH, 0);
        wraith.hurt = crate::engine::monster_hurt::Hurt::of((wraith.health() - 0x1000) << 12);
        assert!(!wraith.scared(500), "a wraith fights to the end");
    }
}
