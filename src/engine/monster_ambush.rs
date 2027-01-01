//! How a monster lies in wait and springs (`docs/notes/monster-ambush.md`).

use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::distance;
use crate::engine::monster_ghost::{FLEEING, TIMID};
use crate::engine::monster_wander::WANDERING;
use crate::engine::perception::{in_cone, Prey, Sensed};

pub const HIDING: i32 = 20;
pub const SPRINGING: i32 = 21;
/// Behaviours: it waits to notice somebody, and it springs when he is near.
pub const WAITS: u8 = 4;
pub const SPRINGS: u8 = 8;
const ROAMS: u8 = 2;
/// No behaviour is set.
pub(super) const NONE: u8 = 0xff;
/// The clips it can come out with instead of its attack.
const COMES_OUT: [usize; 2] = [0x28, 0x29];
const FULL_TURN: i64 = 0x2000;

impl MonsterBrain {
    /// Behaviour `behaviour` begins, in the state that it calls for.
    pub(super) fn takes_up(&mut self, behaviour: u8) {
        if behaviour == NONE {
            return;
        }
        self.switch(match behaviour {
            ROAMS => WANDERING,
            WAITS | SPRINGS => HIDING,
            TIMID => FLEEING,
            _ => 1,
        });
        self.setup.behaviour = behaviour;
    }

    pub(super) fn start_hiding(&mut self) {
        self.comes_out = false;
        if self.digs() {
            return self.starts_under();
        }
        self.rest_once();
    }

    /// State 20: it waits. Once it knows of an enemy it does what it was placed
    /// for, or waits on until he is near.
    pub(super) fn hides(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>) {
        if let Some(record) = enemy {
            match self.setup.behaviour {
                WAITS => self.takes_up(self.setup.triggered_behaviour),
                SPRINGS if self.comes_out || !(self.near_its_mark(prey) || self.near_itself(record)) => {}
                SPRINGS => match self.setup.comes_out {
                    0 => {
                        self.turn_at(position, prey.position, FULL_TURN);
                        self.switch(SPRINGING);
                    }
                    clip => {
                        self.comes_out = true;
                        if !self.play_action(COMES_OUT[usize::from(clip != 1)], false) {
                            self.switch(13);
                        }
                    }
                },
                TIMID => self.switch(FLEEING),
                _ => self.switch(1),
            }
        }
        if self.fight.play.is_none_or(|play| play.ended) && !self.entry_pending() {
            if self.comes_out {
                self.switch(13);
            } else {
                self.rest_once();
            }
        }
    }

    /// Whether he is near enough to the mark it watches.
    pub(super) fn near_its_mark(&self, prey: &Prey) -> bool {
        let watched = self.watched.filter(|_| self.setup.watches_all_round());
        watched.is_some_and(|mark| distance(prey.position, mark) < i64::from(self.setup.sense_radius))
    }

    /// Whether he is near enough to itself.
    pub(super) fn near_itself(&self, record: Sensed) -> bool {
        let [across, up] = self.setup.cone.map(i64::from);
        record.distance < i64::from(self.setup.sense_radius) && (self.setup.watches_all_round() || in_cone(record.local, across, up))
    }

    /// The entry of state 21: an attack of its own, and then it fights as others.
    pub(super) fn start_spring(&mut self) {
        let variant = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index));
        self.fight.attack = variant.and_then(|variant| variant.combat.as_ref()?.spring);
        self.start_attack();
        // Its time to follow him has passed from the start.
        self.fight.began = 0;
        self.breaks_out();
        if self.setup.behaviour == SPRINGS {
            self.setup.behaviour = self.setup.after_spring.unwrap_or(self.setup.initial_behaviour);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster::Footing;
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_hurt::tests::wounded;
    use std::sync::Arc;

    fn hidden(comes_out: u8) -> MonsterBrain {
        let mut brain = wounded(10);
        let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.variants[0].combat.as_mut().expect("combat").spring = Some(0);
        moves.variants[0].enums[COMES_OUT[0]] = 0;
        moves.variants[0].idles = vec![vec![(0, 100)]; 17];
        let setup = &mut brain.setup;
        (setup.behaviour, setup.initial_behaviour, setup.triggered_behaviour) = (WAITS, WAITS, SPRINGS);
        (setup.sense_radius, setup.comes_out) = (1000, comes_out);
        brain.create(Footing::Ground);
        brain
    }

    /// The states it goes through while he stands at `y`.
    fn stands_at(brain: &mut MonsterBrain, y: i32, ticks: usize) -> Vec<i32> {
        let (walls, him) = (CollisionMesh::default(), prey(y));
        let mut states = vec![brain.state()];
        for _ in 0..ticks {
            brain.refresh_senses([0; 3], &him, &walls);
            brain.think([0; 3], &him, None, &walls);
            if states.last() != Some(&brain.state()) {
                states.push(brain.state());
            }
        }
        states
    }

    #[test]
    fn it_waits_until_he_is_near_and_springs() {
        let mut brain = hidden(0);
        assert_eq!(stands_at(&mut brain, -1500, 200), [HIDING], "it knows of him, but he is far");
        assert_eq!(brain.setup.behaviour, SPRINGS);
        let states = stands_at(&mut brain, -900, 200);
        assert_eq!(states[..3], [HIDING, SPRINGING, 13]);
        assert_eq!(brain.setup.behaviour, WAITS, "as it was placed");
    }

    #[test]
    fn it_can_come_out_with_a_clip_instead() {
        let mut brain = hidden(1);
        brain.setup.after_spring = Some(7);
        let states = stands_at(&mut brain, -900, 200);
        assert_eq!(states[..2], [HIDING, 13]);
        assert!(!states.contains(&SPRINGING));
        assert_eq!(brain.setup.behaviour, SPRINGS, "only the attack ends it");
    }

    #[test]
    fn it_springs_when_he_is_by_its_mark() {
        let mut brain = hidden(0);
        brain.setup.watches = 3;
        brain.lair(&[([0, -1600, 0], 3)], false);
        assert_eq!(stands_at(&mut brain, -1500, 60)[..2], [HIDING, SPRINGING]);
        let mut brain = hidden(0);
        brain.setup.watches = 3;
        brain.setup.cone[0] = 0x100;
        brain.lair(&[([0, -1600, 0], 3)], false);
        assert_eq!(stands_at(&mut brain, -1500, 60), [HIDING], "with a cone the mark does not count");
    }

    #[test]
    fn others_only_wait_to_notice_him() {
        let mut brain = hidden(0);
        brain.setup.triggered_behaviour = 11;
        assert_eq!(stands_at(&mut brain, -900, 10)[..2], [HIDING, 1]);
    }

    #[test]
    fn it_springs_without_following_one_in_the_stance() {
        let follows = |state: i32| {
            let mut brain = hidden(0);
            Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).attacks[0].follows = 30;
            let (walls, mut aside) = (CollisionMesh::default(), prey(-900));
            brain.refresh_senses([0; 3], &aside, &walls);
            (0..200).for_each(|_| brain.pass_time());
            brain.fight.attack = Some(0);
            brain.switch(state);
            brain.run_pending_entry();
            (aside.position[0], aside.guard.stance) = (900, true);
            brain.think([0; 3], &aside, None, &walls);
            assert_eq!(brain.state(), state);
            brain.facing() != 0
        };
        assert!(follows(6) && !follows(SPRINGING));
    }

    #[test]
    fn only_raziel_calls_up_what_it_was_placed_for() {
        let behaviour = |state: i32, his: bool, triggered: u8| {
            let mut brain = hidden(0);
            (brain.setup.behaviour, brain.setup.triggered_behaviour) = (1, triggered);
            brain.switch(state);
            brain.run_pending_entry();
            brain.refresh_senses([0; 3], &prey(-900), &CollisionMesh::default());
            if !his {
                brain.setup.variant.enemies = 0;
            }
            brain.think([0; 3], &prey(-900), None, &CollisionMesh::default());
            brain.setup.behaviour
        };
        assert_eq!(behaviour(2, true, SPRINGS), SPRINGS);
        assert_eq!(behaviour(13, true, SPRINGS), SPRINGS, "as it fights too");
        assert_eq!(behaviour(2, true, NONE), 1);
        assert_eq!(behaviour(2, false, SPRINGS), 1);
    }

    #[test]
    fn one_in_the_air_falls_first() {
        let mut brain = hidden(0);
        brain.create(Footing::Air);
        assert!(brain.falls());
    }
}
