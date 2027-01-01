//! The hunter that throws flames: state 28 of a `hunter` with an `fthrow` in its hand
//! (`docs/notes/monster-combat.md` §8c).
//!
//! The jet is a row of slots. Each one keeps the way that the weapon pointed when it
//! left, and is one step farther from it in every frame.

use std::collections::VecDeque;

use crate::engine::monster::MonsterBrain;
use crate::engine::perception::{self, Prey, Sensed, SEEN};
use crate::engine::player_health::approx_distance;
use crate::monster_moves::{Hand, Ranged};

/// The state of a monster that strikes from far.
pub const FIRING: i32 = 28;
/// Behaviour: it does not come nearer.
const STANDS_OFF: u8 = 10;

/// How long a slot is, and how many the jet has.
pub const STEP: i64 = 75;
const SLOTS: usize = 15;
/// It goes on while its enemy is this near, and burns them up to there.
const NEAR: i64 = 1200;
/// How far beside the way of a slot, of 4096, and over or under the weapon it burns.
const BESIDE: i64 = 0x50;
pub const LEVEL: i32 = 200;

/// How large a flame is at least, and the part of its way that it is large.
const SMALLEST: i64 = 37;
const GROWS: i64 = 6;
/// The colour of its flames, and the frames that each lasts.
pub const COLOUR: [u8; 3] = [0xE4, 0x93, 0];
pub const LASTS: i32 = 3;

/// What a hunter that throws flames has of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thrower {
    /// How long it throws them, in ticks.
    pub lasts: u64,
    /// Where its hand is, at every key of the clip in which it does.
    pub hands: Vec<Hand>,
    pub key_time: i64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// It raises the weapon.
    #[default]
    Aims,
    Throws,
    /// The last flames still fly.
    Ebbs,
}

/// The jet of one hunter.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Jet {
    stage: Stage,
    /// The clip of its chain.
    clip: usize,
    /// Until when it throws.
    until: u64,
    since: u64,
    /// The way of each slot, as a monster's facing, the newest first; `None` is a gap.
    slots: VecDeque<Option<i64>>,
}

impl Jet {
    /// One frame. `false` once nothing of it is left.
    fn step(&mut self, way: Option<i64>) -> bool {
        self.slots.push_front(way);
        if self.slots.len() > SLOTS {
            return self.slots.pop_back().flatten().is_some();
        }
        true
    }

    /// Whether it burns who is `far` away in the direction `way`.
    fn burns(&self, far: i64, way: i64) -> bool {
        let slot = usize::try_from(far / STEP).ok().and_then(|slot| *self.slots.get(slot)?);
        far < NEAR && slot.is_some_and(|slot| perception::between(slot, way) <= BESIDE)
    }
}

/// The flames of a jet: how far each is from the weapon, the way it went and how large it is.
pub fn flames(slots: impl Iterator<Item = Option<i64>>) -> impl Iterator<Item = (i64, i64, i64)> {
    // A gap does not take a place: the next flames close up to it.
    let mut at = 0;
    slots.enumerate().flat_map(move |(slot, way)| {
        let near = slot as i64 * STEP;
        let apart = (near / 8).max(18) / 2;
        let mut row = Vec::new();
        while let Some(way) = way.filter(|_| at < near + STEP) {
            row.push((at, way, (at / GROWS).max(SMALLEST)));
            at += apart;
        }
        row
    })
}

impl MonsterBrain {
    pub(super) fn ranged(&self) -> Option<&Ranged> {
        let moves = self.setup.moves.as_ref()?;
        moves.ranged.get(moves.variants.get(self.setup.variant_index)?.combat.as_ref()?.ranged?)
    }

    fn thrower(&self) -> Option<&Thrower> {
        self.setup.moves.as_ref()?.thrower.as_ref().filter(|_| self.setup.variant_index != 0)
    }

    pub(super) fn throws_flames(&self) -> bool {
        self.thrower().is_some()
    }

    /// Whether it strikes its enemy from here (`docs/notes/monster-combat.md` §8c).
    pub(super) fn fires_at(&self, enemy: &Sensed) -> bool {
        let Some(ranged) = self.ranged().filter(|_| !self.is_empty_handed()) else { return false };
        enemy.senses & SEEN != 0 && self.fight.roll < i64::from(ranged.chance) && enemy.distance < ranged.farthest && !self.line_is_taken(enemy)
    }

    /// Whether it does so while it stands and fights, too.
    pub(super) fn stands_off(&self) -> bool {
        self.setup.behaviour == STANDS_OFF
    }

    /// State 28's entry, with flames.
    pub(super) fn start_firing(&mut self) {
        (self.jet, self.fight.attack) = (Jet::default(), None);
        if !self.play_firing(0) {
            self.stand();
        }
    }

    /// Start clip `index` of the chain. The one that throws goes on and on.
    fn play_firing(&mut self, index: usize) -> bool {
        let Some((anim, throws)) = self.ranged().and_then(|ranged| Some((*ranged.chain.get(index)?, ranged.opens.0 == index))) else {
            return false;
        };
        self.jet.clip = index;
        self.play(Some(anim), throws)
    }

    /// State 28 with flames. Returns how high its weapon is and the damage, if the jet reaches its enemy.
    pub(super) fn fire(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>) -> Option<(i32, i64)> {
        let ranged = self.ranged().zip(self.thrower()).map(|(ranged, thrower)| (ranged.opens, ranged.damage, thrower.lasts));
        let (Some((opens, damage, lasts)), Some(play)) = (ranged, self.fight.play) else {
            self.switch(13);
            return None;
        };
        let clock = self.clock();
        if self.jet.stage == Stage::Aims {
            let frame = self.setup.moves.as_ref().and_then(|moves| moves.clip(play.anim)).map_or(0, |clip| clip.frame_at(play.time()));
            if enemy.is_none() {
                self.switch(13);
            } else if self.jet.clip == opens.0 && frame >= opens.1 {
                (self.jet.stage, self.jet.until, self.jet.since) = (Stage::Throws, clock + lasts, clock);
            } else if play.ended && !play.looping && !self.play_firing(self.jet.clip + 1) {
                self.switch(13);
            }
            return None;
        }
        if enemy.is_some() {
            self.turn_toward(position, prey.position);
        }
        if !(clock - self.jet.since).is_multiple_of(2) {
            return None;
        }
        let (nozzle, way) = self.nozzle(position)?;
        let far = |from: [i32; 3]| approx_distance(i64::from(prey.position[0] - from[0]), i64::from(prey.position[1] - from[1]));
        let throws = self.jet.stage == Stage::Throws;
        if !self.jet.step(throws.then_some(way)) {
            if !self.play_firing(self.jet.clip + 1) {
                self.switch(13);
            }
            return None;
        }
        if throws && !(enemy.is_some() && (clock <= self.jet.until || far(position) < NEAR)) {
            self.jet.stage = Stage::Ebbs;
        }
        let burns = enemy.is_some() && self.jet.burns(far(nozzle), perception::facing_toward(position, prey.position));
        burns.then_some((nozzle[2], damage))
    }

    /// Where the weapon in its hand is, and the way it points.
    fn nozzle(&self, position: [i32; 3]) -> Option<([i32; 3], i64)> {
        let thrower = self.thrower()?;
        let key = usize::try_from(self.fight.play?.time() / thrower.key_time.max(1)).unwrap_or(0);
        let hand = thrower.hands.get(key.min(thrower.hands.len().checked_sub(1)?))?;
        Some((perception::body_point(position, hand.at, self.facing()), hand.points(self.facing())))
    }

    /// The slots of the jet it throws, the newest first.
    pub fn jet(&self) -> impl Iterator<Item = Option<i64>> + '_ {
        self.jet.slots.iter().copied().take(if self.state() == FIRING { SLOTS } else { 0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster_fight::tests::fighter;
    use std::sync::Arc;

    /// A hunter that aims in one clip and throws flames in another, from its middle.
    fn hunter(behaviour: u8) -> MonsterBrain {
        let mut brain = fighter(behaviour);
        let mut moves = moves_of(&brain);
        moves.variants.push(moves.variants[0].clone());
        let combat = moves.variants[1].combat.as_mut().expect("combat");
        (combat.reach, combat.ranged) = (200, Some(0));
        combat.attacks.clear();
        moves.ranged = vec![Ranged { speed: 100, farthest: 4000, opens: (1, 1), bone: 3, damage: 0xA00, what: crate::engine::thrown::Missile::Bolt(None), once: false, chance: 100, chain: vec![0, 1], leaves: [0; 3] }];
        moves.thrower = Some(Thrower { lasts: 178, hands: vec![Hand { at: [0, 0, 300], turn: [4096, 0, 0, 4096] }], key_time: 100 });
        (brain.setup.moves, brain.setup.variant_index) = (Some(Arc::new(moves)), 1);
        brain
    }

    fn moves_of(brain: &MonsterBrain) -> crate::monster_moves::MonsterMoves {
        brain.setup.moves.as_deref().expect("moves").clone()
    }

    fn prey(at: [i32; 3]) -> Prey {
        Prey { position: at, sight_point: [at[0], at[1], at[2] + 317], silent: false, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() }
    }

    /// Ticks in state 28, and in which of them the flames reached who stands at `at`.
    fn burn(brain: &mut MonsterBrain, at: [i32; 3], ticks: usize) -> Vec<usize> {
        let walls = CollisionMesh::default();
        let hits = (0..ticks).filter(|_| {
            brain.refresh_senses([0; 3], &prey(at), &walls);
            brain.think([0; 3], &prey(at), None, &walls).scorches.is_some()
        });
        hits.collect()
    }

    #[test]
    fn the_jet_grows_and_leaves_with_its_last_flame() {
        let mut jet = Jet::default();
        (0..20).for_each(|_| assert!(jet.step(Some(0))));
        assert_eq!(jet.slots.len(), SLOTS);
        assert!(jet.burns(1100, 0x50) && !jet.burns(1100, 0x51) && jet.burns(300, 0xFC0) && !jet.burns(1125, 0));
        // The gap goes outward from the weapon.
        assert!(jet.step(None) && !jet.burns(74, 0) && jet.burns(75, 0));
        assert_eq!((0..40).take_while(|_| jet.step(None)).count(), SLOTS - 1);
    }

    #[test]
    fn its_flames_are_larger_and_farther_apart_the_farther_they_are() {
        let all: Vec<_> = flames([Some(5); 15].into_iter()).collect();
        assert_eq!((all[0], all[1]), ((0, 5, 37), (9, 5, 37)));
        let [.., before, last] = all[..] else { panic!("flames") };
        assert!(last.0 < 1125 && last.0 - before.0 > 60 && last.2 == last.0 / 6);
        assert_eq!(flames([None, Some(5)].into_iter()).next(), Some((0, 5, 37)), "the others close up to the gap");
        assert_eq!(flames([None; 3].into_iter()).count(), 0);
    }

    #[test]
    fn it_throws_flames_from_the_chase() {
        let mut brain = hunter(2);
        brain.face(perception::facing_toward([0; 3], [0, -900, 0]));
        assert_eq!(burn(&mut brain, [0, -900, 0], 1).len(), 0);
        let hits = burn(&mut brain, [0, -900, 0], 400);
        assert!(brain.state() == FIRING, "he is near: it goes on, and stands");
        assert!(hits[0] > 20 && hits.len() > 100, "{hits:?}");
        assert!(hits.windows(2).all(|pair| pair[1] - pair[0] == 2), "in every frame");
    }

    #[test]
    fn who_is_far_is_not_reached_and_it_stops() {
        let mut brain = hunter(2);
        brain.face(perception::facing_toward([0; 3], [0, -2500, 0]));
        assert!(burn(&mut brain, [0, -2500, 0], 150).is_empty());
        assert!(brain.state() == FIRING && brain.jet().flatten().count() == SLOTS);
        let mut brain_ends = |ticks: usize| (0..ticks).any(|_| { burn(&mut brain, [0, -2500, 0], 1); brain.state() != FIRING });
        assert!(brain_ends(200), "after 2970 ms and the last flames");
    }

    #[test]
    fn the_first_variant_throws_none() {
        let mut brain = hunter(2);
        brain.setup.variant_index = 0;
        assert!(burn(&mut brain, [0, -2500, 0], 300).is_empty() && brain.jet().flatten().count() == 0);
    }
}
