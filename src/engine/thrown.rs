//! What monsters throw at Raziel from far: state 28 of all but the hunters with
//! flames (`docs/notes/monster-combat.md` §8c).

use crate::engine::flame_thrower::FIRING;
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::Shot;
use crate::engine::perception::{self, Prey};
use crate::monster_moves::Ranged;

/// The kind of a record that throws what is in its hand.
const IN_HAND: u8 = 3;
/// The rows of the table of bolts: the one that is like his force bolt, and the arrow.
/// The others are counted as the kinds of the Soul Reaver are, which begin at the third.
const FORCE: u8 = 11;
const ARROW: u8 = 13;
const FIRST: u8 = 2;

/// What flies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missile {
    /// A bolt, by its kind as `crate::engine::force::Bolt` has it.
    Bolt(Option<u8>),
    Arrow,
    /// The knife in its right hand.
    Knife,
}

impl Missile {
    pub fn of(kind: u8, row: u8) -> Self {
        match row {
            _ if kind == IN_HAND => Self::Knife,
            FORCE => Self::Bolt(None),
            ARROW => Self::Arrow,
            _ => Self::Bolt(Some(row.saturating_sub(FIRST))),
        }
    }
}

/// How far it has got with a throw.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Throw {
    /// The clip of its chain, and whether what it throws has left in it.
    clip: usize,
    gone: bool,
    /// It has thrown what it can throw only once.
    empty: bool,
}

impl MonsterBrain {
    /// Whether it has nothing left to throw.
    pub(super) fn is_empty_handed(&self) -> bool {
        self.throw.empty
    }

    /// Near its enemy, it takes another knife. Returns whether it does.
    pub(super) fn draws(&mut self) -> bool {
        std::mem::take(&mut self.throw.empty)
    }

    pub(super) fn start_throw(&mut self) {
        self.throw = Throw { empty: self.throw.empty, ..Throw::default() };
        if !self.play_throw(0) {
            self.stand();
        }
    }

    fn play_throw(&mut self, index: usize) -> bool {
        self.throw.clip = index;
        let anim = self.ranged().and_then(|ranged| ranged.chain.get(index).copied());
        anim.is_some() && self.play(anim, false)
    }

    /// State 28. Returns what leaves it.
    pub(super) fn throws(&mut self, position: [i32; 3], prey: &Prey, enemy: bool) -> Option<Shot> {
        let Some(((opens, from, speed, what, once), play)) = self.ranged().map(|ranged| ranged.release()).zip(self.fight.play).filter(|_| enemy) else {
            self.switch(13);
            return None;
        };
        if play.ended {
            if !self.play_throw(self.throw.clip + 1) {
                self.switch(13);
            }
            return None;
        }
        // What it throws leaves it as it stands, before it turns on.
        let facing = self.facing();
        self.turn_toward(position, prey.position);
        let frame = self.setup.moves.as_ref().and_then(|moves| moves.clip(play.anim)).map_or(0, |clip| clip.frame_at(play.time()));
        if self.throw.gone || self.throw.clip != opens.0 || frame < opens.1 {
            return None;
        }
        (self.throw.gone, self.throw.empty) = (true, once);
        Some(Shot { from: perception::body_point(position, from, facing), at: prey.position, speed, what })
    }

    /// State 28's entry.
    pub(super) fn enter_firing(&mut self) {
        if self.throws_flames() { self.start_firing() } else { self.start_throw() }
        debug_assert_eq!(self.state(), FIRING);
    }
}

impl Ranged {
    fn release(&self) -> (crate::monster_moves::ClipFrame, [i32; 3], i64, Missile, bool) {
        (self.opens, self.leaves, self.speed, self.what, self.once)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster_fight::tests::fighter;

    /// Ticks from the chase on, and what it throws at who is `far` ahead of it.
    fn shots(brain: &mut MonsterBrain, far: i32, ticks: usize) -> Vec<(usize, Shot)> {
        let prey = Prey { position: [0, -far, 0], sight_point: [0, -far, 317], silent: false, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() };
        let walls = CollisionMesh::default();
        let shots = (0..ticks).filter_map(|tick| {
            brain.refresh_senses([0; 3], &prey, &walls);
            Some((tick, brain.think([0; 3], &prey, None, &walls).shot?))
        });
        shots.collect()
    }

    pub fn thrower(once: bool) -> MonsterBrain {
        let mut brain = fighter(2);
        let mut moves = brain.setup.moves.as_deref().expect("moves").clone();
        moves.variants[0].combat.as_mut().expect("combat").ranged = Some(0);
        moves.ranged = vec![Ranged { speed: 100, farthest: 4000, opens: (1, 1), bone: 3, damage: 0x700, what: Missile::Arrow, once, chance: 100, chain: vec![0, 1], leaves: [0, -50, 300] }];
        brain.setup.moves = Some(std::sync::Arc::new(moves));
        brain.face(perception::facing_toward([0; 3], [0, -900, 0]));
        brain
    }

    #[test]
    fn what_it_throws_is_a_row_of_the_table_or_in_its_hand() {
        let all = [(0, 11), (0, 12), (0, 13), (3, 2)].map(|(kind, row)| Missile::of(kind, row));
        assert_eq!(all, [Missile::Bolt(None), Missile::Bolt(Some(10)), Missile::Arrow, Missile::Knife]);
    }

    #[test]
    fn it_throws_once_in_every_turn_of_its_clips() {
        let mut brain = thrower(false);
        let shots = shots(&mut brain, 3000, 600);
        assert!(shots.len() > 1 && shots[0].0 > 5, "{shots:?}");
        assert!(shots.windows(2).all(|pair| pair[1].0 - pair[0].0 > 5));
        assert_eq!((shots[0].1.from, shots[0].1.at, shots[0].1.speed), ([0, -50, 300], [0, -3000, 0], 100));
    }

    #[test]
    fn it_throws_its_knife_once_until_it_draws_another() {
        let mut brain = thrower(true);
        assert_eq!(shots(&mut brain, 3000, 600).len(), 1);
        assert!(brain.is_empty_handed() && brain.draws() && !brain.draws());
        assert_eq!(shots(&mut brain, 3000, 600).len(), 1);
    }

    #[test]
    fn who_is_too_far_is_safe() {
        assert!(shots(&mut thrower(false), 4500, 100).is_empty());
    }
}
