//! A vampire with a wraith in its body drinks from Raziel (`docs/notes/monster-combat.md` §8d): state 27
//! of [`MonsterBrain`]. Once its blow has landed it stands before him and takes his
//! life, and gets some of it as its own health.

use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::MonsterAct;
use crate::engine::monster_hurt::VAMPIRE;
use crate::engine::perception::{Prey, SEEN, Sensed};

pub const DRINKING: i32 = 27;

/// The variant that drinks: the body of a vampire that a wraith has taken.
pub(super) const POSSESSED: usize = 2;
/// The action it plays.
const DRINKS: usize = 0x1E;

impl MonsterBrain {
    /// A wraith gets into its dead body, which stays that way.
    pub(super) fn possess(&mut self) {
        if let Some((index, variant)) = self.setup.possessed {
            (self.setup.variant_index, self.setup.variant) = (index, variant);
        }
    }

    /// Its blow has landed on him.
    pub(super) fn tastes(&mut self) {
        self.thirsty = self.setup.variant_index == POSSESSED && self.setup.model_flags & VAMPIRE != 0;
    }

    pub(super) fn is_thirsty(&self) -> bool {
        self.thirsty
    }

    /// State 27's entry.
    pub(super) fn starts_to_drink(&mut self) {
        let lasts = self.combat().map_or(0, |combat| combat.drink.lasts_ms);
        self.drinks_until = self.clock() + u64::try_from(lasts).unwrap_or(0) * crate::engine::monster::TICKS_PER_SECOND / 1000;
        if !self.play_action(DRINKS, true) {
            self.stand();
        }
    }

    /// State 27: while it sees him near enough, until its time is over.
    pub(super) fn drink(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) {
        let Some(enemy) = enemy else { return self.switch(2) };
        let Some(drink) = self.combat().map(|combat| combat.drink) else { return self.switch(13) };
        if enemy.distance > drink.within.into() || enemy.senses & SEEN == 0 || self.clock() > self.drinks_until {
            return self.switch(13);
        }
        act.drains = Some(i64::from(drink.rate) << 8);
        self.gains(i64::from(drink.rate) / 8);
        self.turn_toward(position, prey.position);
    }

    /// The bone to which the life goes that it drinks now.
    pub fn drinks_with(&self) -> Option<usize> {
        self.dumah_drinks_with().or_else(|| (self.state() == DRINKING && !self.entry_pending() && !self.mortal()).then_some(self.setup.eye_bone))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster_fight::tests::fighter;
    use crate::engine::monster_hurt::{Blow, REELING};
    use crate::monster_moves::Drink;
    use std::sync::Arc;

    const HIM: [i32; 3] = [0, -300, 0];

    fn prey(position: [i32; 3]) -> Prey {
        Prey { position, sight_point: position, silent: false, moving: false, attacking: false, facing: 0x800, body: None, guard: Default::default() }
    }

    /// A vampire that has just hit him, with 0x2000 of health.
    fn fed(variant: usize) -> MonsterBrain {
        let mut brain = fighter(2);
        let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        let combat = moves.variants[0].combat.as_mut().expect("combat");
        (combat.health, combat.regain) = (0x2000, 0);
        combat.drink = Drink { within: 2560, rate: 800, lasts_ms: 3000 };
        moves.variants = vec![moves.variants[0].clone(); 3];
        (brain.setup.variant_index, brain.setup.model_flags) = (variant, VAMPIRE);
        think(&mut brain, HIM);
        brain.switch(13);
        brain.run_pending_entry();
        brain.tastes();
        brain
    }

    fn think(brain: &mut MonsterBrain, him: [i32; 3]) -> MonsterAct {
        brain.refresh_senses([0; 3], &prey(him), &CollisionMesh::default());
        brain.think([0; 3], &prey(him), None, &CollisionMesh::default())
    }

    #[test]
    fn a_possessed_vampire_drinks_for_three_seconds_after_its_blow() {
        let mut brain = fed(2);
        think(&mut brain, HIM);
        assert_eq!((brain.state(), brain.drinks_with()), (DRINKING, Some(brain.setup.eye_bone)));
        let mut drunk = 0;
        while brain.state() == DRINKING && drunk < 1000 {
            drunk += u64::from(think(&mut brain, HIM).drains == Some(800 << 8));
        }
        assert_eq!((drunk, brain.state()), (180, 13));
        assert_eq!(brain.health(), 0x2000 + 90 * 100, "more than it had");
        brain.gains(0x5000);
        assert_eq!(brain.health(), 0x6000, "up to a limit");
        assert_eq!(brain.drinks_with(), None);
        (0..30).for_each(|_| drop(think(&mut brain, HIM)));
        assert_ne!(brain.state(), DRINKING, "not again without another blow");
    }

    #[test]
    fn the_others_do_not_drink() {
        let mut brain = fed(1);
        think(&mut brain, HIM);
        assert_ne!(brain.state(), DRINKING);
    }

    #[test]
    fn it_stops_when_he_is_too_far_or_hits_it() {
        let mut brain = fed(2);
        think(&mut brain, HIM);
        (0..30).for_each(|_| drop(think(&mut brain, [0, -2900, 0])));
        assert_ne!(brain.state(), DRINKING);

        let mut brain = fed(2);
        think(&mut brain, HIM);
        assert!(brain.take_blow([0; 3], Blow { from: HIM, damage: 0x100, push_distance: 0, push_frames: 4, fire: false }));
        assert_eq!((brain.state(), brain.thirsty), (REELING, false));
    }
}
