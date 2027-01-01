//! What a `sluagh` and a `vwraith` do with souls (`docs/notes/monster-combat.md` §8h):
//! they suck them in as Raziel does, and get their health.

use crate::engine::frame::afar::Who;
use crate::engine::live::LiveId;
use crate::engine::monster::MonsterBrain;
use crate::engine::perception::{Prey, Sensed};

/// The type of a soul.
pub const SOUL: u32 = 4;
/// Its clip while it sucks.
const SUCKS: usize = 0x1E;
/// It begins when its attack would be this near to right.
const ABOUT: i64 = 1000;

/// A monster that sucks a soul in: where it flies to, and the body that it has to touch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sucker {
    pub soul: LiveId,
    pub monster: Who,
    pub at: [i32; 3],
    /// Its middle, where the line that looks for walls begins.
    pub waist: [i32; 3],
    pub body: Vec<([i32; 3], i32)>,
}

impl MonsterBrain {
    /// Its enemy is one to eat.
    pub(super) fn hunts_food(&self) -> bool {
        let rival = self.rival.and_then(|who| self.rivals.iter().find(|rival| rival.who == who));
        rival.is_some_and(|rival| rival.food)
    }

    /// Without health it goes for whoever is nearest, not for Raziel first.
    pub(super) fn starves(&self) -> bool {
        self.combat().is_some_and(|combat| combat.health != 0) && self.health() == 0
    }

    /// Whether a soul is near enough to begin, with the attack whose distance is `distance`.
    pub(super) fn can_eat(&self, distance: i64, record: Sensed) -> bool {
        (distance - record.distance).abs() < ABOUT
    }

    /// The entry of state 6 with a soul for its enemy.
    pub(super) fn starts_to_eat(&mut self) -> bool {
        self.ghost.eats = self.hunts_food() && self.play_action(SUCKS, false);
        self.ghost.eats
    }

    /// State 6 then, until the clip ends. Whether it sucks.
    pub(super) fn eats(&mut self) -> bool {
        if self.fight.play.is_none_or(|play| play.ended) {
            self.switch(13);
        }
        self.state() == 6
    }

    /// A soul has reached it.
    pub fn eats_up(&mut self, juice: i16) {
        let weak = self.weak();
        // So much health is two ticks of a frame.
        self.gains(i64::from(juice) * 2);
        if weak && !self.weak() {
            self.setup.behaviour = self.setup.triggered_behaviour;
        }
        if self.state() == 6 && self.ghost.eats {
            self.switch(2);
        }
    }
}

/// A soul, as the monsters sense it.
pub fn as_prey(position: [i32; 3], moving: bool) -> Prey {
    Prey { position, sight_point: position, silent: !moving, moving, attacking: false, facing: 0, body: None, guard: Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::live::{LiveArena, LiveObject};
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_ghost::SLUAGH;
    use crate::engine::monster_hurt::{tests::wounded, Blow};

    fn a_soul() -> Who {
        let mut arena = LiveArena::new();
        Who { unit: 1, id: arena.spawn(LiveObject { class: crate::engine::class::RenderClass::Unclassified, name: "soul".to_string(), position: [0; 3], rotation: [0; 3], visible: true, slot: None, anim_index: 0, form: Default::default(), actor: None }) }
    }

    fn sluagh() -> MonsterBrain {
        let mut brain = wounded(SLUAGH);
        (brain.setup.variant.enemies, brain.setup.variant.food) = (1, SOUL);
        brain
    }

    /// So many ticks with a soul at `y`. Whether it sucked in any.
    fn hunts(brain: &mut MonsterBrain, soul: Who, y: i32, ticks: usize) -> bool {
        let mut sucks = false;
        for _ in 0..ticks {
            brain.forgets_rivals();
            brain.senses_rival([0; 3], soul, SOUL, false, &as_prey([0, y, 200], false));
            brain.picks_enemy();
            sucks |= brain.think([0; 3], &as_prey([0, y, 200], false), None, &CollisionMesh::default()).eats;
        }
        sucks
    }

    #[test]
    fn it_sucks_in_a_soul_that_it_knows_of_and_gains_its_health() {
        let (mut brain, soul) = (sluagh(), a_soul());
        assert!(hunts(&mut brain, soul, -600, 200), "state {}", brain.state());
        brain.switch(6);
        brain.run_pending_entry();
        assert!(brain.ghost.eats);
        brain.eats_up(0x2000);
        assert_eq!((brain.state(), brain.health()), (2, 0x4000), "more than it had");
        brain.eats_up(0x7000);
        assert_eq!(brain.health(), 0x6000, "and no more than that");
    }

    #[test]
    fn without_health_the_nearer_soul_comes_before_him_and_heals_it() {
        let (mut brain, soul) = (sluagh(), a_soul());
        brain.refresh_senses([0; 3], &prey(-900), &CollisionMesh::default());
        hunts(&mut brain, soul, -400, 1);
        assert_eq!(brain.rival(), None, "he comes first");
        assert!(brain.take_blow([0; 3], Blow { from: [0, -900, 0], damage: 0x2000, push_distance: 0, push_frames: 0, fire: false }));
        brain.setup.behaviour = crate::engine::monster_ghost::TIMID;
        brain.picks_enemy();
        assert!(brain.weak() && brain.rival() == Some(soul));
        assert!(!brain.scared(400), "it does not run from a soul");
        brain.eats_up(0x1000);
        assert!(!brain.weak());
        assert_eq!((brain.health(), brain.setup.behaviour), (0x1000, brain.setup.triggered_behaviour));
        brain.picks_enemy();
        assert_eq!(brain.rival(), None);
    }
}
