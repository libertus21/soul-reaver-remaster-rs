//! The big skinners go under soft ground, wait there unseen, and come out by
//! their enemy (`docs/notes/monster-burrow.md`).

use crate::engine::monster::MonsterBrain;
use crate::engine::monster_ambush::{HIDING, SPRINGING, SPRINGS, WAITS};
use crate::engine::dissolve::Sieve;
use crate::engine::monster::TICKS_PER_SECOND;
use crate::engine::monster_wander::WANDERING;
use crate::engine::perception::{Prey, Sensed};

/// The kind that does it; its first variant does not.
pub const SKINNER: u32 = 0x42;
/// Its clip that goes down.
const SINKS: usize = 23;
/// How far he has to be for it to go under, and how far to go on under it.
const GOES_UNDER: std::ops::Range<i64> = 0x801..0x2800;
const GOES_ON: std::ops::Range<i64> = 0xCD..0x2800;
/// It comes up this far from him at least, and at most this much farther.
const NEAREST: i64 = 0x80;
const WIDTH: i64 = 0x4C;
/// How far it goes under the ground in a second.
const SPEED: i64 = 0xA00;
const FULL_TURN: i64 = 0x2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// It goes down. From under the ground it does the same unseen.
    Sinks { seen: bool },
    Under,
    Rises,
}

/// What it feels around it, each tick.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Ground {
    /// It stands on soft ground.
    pub soft: bool,
    /// The place it asked for, on its soft floor.
    pub place: Option<[i32; 3]>,
    /// The plane of the floor that it stands on.
    pub plane: Option<Sieve>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Burrow {
    phase: Option<Phase>,
    /// It begins to wait: it goes under if it can.
    begins: bool,
    /// When it gets to where it goes, and where that is.
    until: u64,
    place: [i32; 3],
    /// What is under this is not drawn, as it goes down or comes out.
    cut: Option<Sieve>,
    pub ground: Ground,
    bursts: bool,
}

impl Burrow {
    /// Only waiting and springing go on under the ground.
    pub(super) fn switches(&mut self, state: i32) {
        self.begins = false;
        if !matches!(state, HIDING | SPRINGING) {
            self.phase = None;
        }
    }
}

impl MonsterBrain {
    pub fn digs(&self) -> bool {
        self.setup.model_flags == SKINNER && self.setup.variant_index != 0
    }

    /// Nothing can touch it from when it goes down until its spring is over.
    pub fn is_untouchable(&self) -> bool {
        self.burrow.phase.is_some() || self.lurk.is_hidden()
    }

    /// It is under the ground, or in an object.
    pub fn is_unseen(&self) -> bool {
        matches!(self.burrow.phase, Some(Phase::Under | Phase::Sinks { seen: false })) || self.lurk.is_hidden()
    }

    /// The plane that hides what is under it, as it goes down and comes out.
    pub fn sunk_in(&self) -> Option<Sieve> {
        self.burrow.cut.filter(|_| matches!(self.burrow.phase, Some(Phase::Sinks { seen: true } | Phase::Rises)))
    }

    /// It has broken out of the ground since the last call.
    pub fn takes_burst(&mut self) -> bool {
        std::mem::take(&mut self.burrow.bursts)
    }

    /// A place next to him where it would come up, if it wants one now.
    pub fn seeks_place(&mut self, prey: &Prey) -> Option<[i32; 3]> {
        let distance = self.enemy().filter(|_| self.digs() && self.state() == 1)?.distance;
        let wants = match self.burrow.phase {
            None => self.burrow.ground.soft && GOES_UNDER.contains(&distance),
            Some(Phase::Under) => self.clock() > self.burrow.until && GOES_ON.contains(&distance),
            Some(_) => false,
        };
        if !wants {
            return None;
        }
        let away = (self.fight.random() * WIDTH >> 15) + NEAREST;
        let angle = self.fight.random() as f64 / 32768.0 * std::f64::consts::TAU;
        let [x, y, z] = prey.position;
        Some([x + (angle.cos() * away as f64) as i32, y + (angle.sin() * away as f64) as i32, z])
    }

    fn sinks(&mut self) {
        let seen = !self.is_unseen();
        self.burrow.phase = Some(Phase::Sinks { seen });
        self.burrow.cut = self.burrow.ground.plane;
        self.play(Some(SINKS), false);
    }

    fn has_sunk(&self) -> bool {
        self.fight.play.is_none_or(|play| play.ended)
    }

    /// Part of state 1: he is far, so it goes to him under the ground. `false`
    /// when it runs as others do. `place` is where it comes to.
    pub(super) fn tunnels(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, place: &mut Option<[i32; 3]>) -> bool {
        if !self.digs() || enemy.is_none() {
            return false;
        }
        let found = self.burrow.ground.place.take();
        match self.burrow.phase {
            None => {
                let Some(found) = found.filter(|_| self.burrow.ground.soft) else { return false };
                self.burrow.place = found;
                self.sinks();
            }
            Some(Phase::Sinks { .. }) if self.has_sunk() => {
                self.burrow.phase = Some(Phase::Under);
                *place = Some(self.goes_under(position, prey));
            }
            Some(Phase::Under) if self.clock() > self.burrow.until => match found {
                Some(found) => {
                    self.burrow.place = found;
                    *place = Some(self.goes_under(position, prey));
                }
                None => self.switch(SPRINGING),
            },
            Some(_) => {}
        }
        true
    }

    /// It is there at once, but takes its time to come out.
    fn goes_under(&mut self, from: [i32; 3], prey: &Prey) -> [i32; 3] {
        let to = self.burrow.place;
        let far: i64 = [0, 1].map(|axis| i64::from((to[axis] - from[axis]).abs())).iter().sum();
        self.burrow.until = self.clock() + far.unsigned_abs() * TICKS_PER_SECOND / SPEED.unsigned_abs();
        self.turn_at(to, prey.position, FULL_TURN);
        to
    }

    /// It is under the ground without having gone down.
    pub(super) fn lies_under(&mut self) {
        self.burrow.phase = Some(Phase::Under);
    }

    /// State 20 begins.
    pub(super) fn starts_under(&mut self) {
        self.burrow.begins = true;
    }

    /// State 20: it waits under the ground. Where that is hard it walks about.
    pub(super) fn hides_under(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>) {
        if std::mem::take(&mut self.burrow.begins) && self.burrow.ground.soft {
            return self.sinks();
        }
        match self.burrow.phase {
            Some(Phase::Sinks { .. }) => {
                if self.has_sunk() {
                    self.burrow.phase = Some(Phase::Under);
                }
            }
            // What others it knows of does not bring it out.
            Some(_) if self.sensed().is_none() => {}
            Some(_) => match (self.setup.behaviour, enemy) {
                (WAITS, Some(_)) => self.takes_up(self.setup.triggered_behaviour),
                (SPRINGS, Some(record)) => {
                    self.turn_toward(position, prey.position);
                    if record.distance < i64::from(self.setup.sense_radius) {
                        self.switch(SPRINGING);
                    }
                }
                _ => {}
            },
            None => self.switch(WANDERING),
        }
    }

    /// State 21 begins: out of the ground, if it was there.
    pub(super) fn breaks_out(&mut self) {
        if self.burrow.phase.is_some() {
            self.burrow.phase = Some(Phase::Rises);
            self.burrow.cut = self.burrow.ground.plane;
            self.burrow.bursts = true;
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

    fn skinner(soft: bool) -> MonsterBrain {
        let mut brain = wounded(10);
        let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.variants[0].combat.as_mut().expect("combat").spring = Some(0);
        let (variant, clip) = (moves.variants[0].clone(), moves.clips[0].clone());
        moves.variants.push(variant);
        moves.clips.resize(SINKS + 1, clip);
        let setup = &mut brain.setup;
        (setup.model_flags, setup.variant_index, setup.sense_radius) = (SKINNER, 1, 1000);
        (setup.behaviour, setup.initial_behaviour, setup.triggered_behaviour) = (WAITS, WAITS, SPRINGS);
        brain.burrow.ground.soft = soft;
        brain.burrow.ground.plane = Sieve::facing([0, 0, 1], [0; 3]);
        brain
    }

    /// One tick with him at `y`, all of the ground being soft or not.
    fn tick(brain: &mut MonsterBrain, at: &mut [i32; 3], y: i32) {
        let him = prey(y);
        brain.refresh_senses(*at, &him, &CollisionMesh::default());
        brain.burrow.ground.place = brain.seeks_place(&him);
        let act = brain.think(*at, &him, None, &CollisionMesh::default());
        *at = act.place.unwrap_or(*at);
    }

    #[test]
    fn it_waits_under_the_ground_until_he_is_near() {
        let (mut brain, mut at) = (skinner(true), [0; 3]);
        brain.create(Footing::Ground);
        assert!(!brain.is_untouchable());
        tick(&mut brain, &mut at, -1500);
        assert!(brain.is_untouchable() && !brain.is_unseen(), "it goes down");
        assert!(brain.sunk_in().is_some());
        (0..300).for_each(|_| tick(&mut brain, &mut at, -1500));
        assert!(brain.is_unseen() && brain.state() == HIDING && brain.setup.behaviour == SPRINGS);
        assert!(!brain.is_solid());
        for _ in 0..5 {
            tick(&mut brain, &mut at, -900);
        }
        assert_eq!(brain.state(), SPRINGING);
        assert!(!brain.is_unseen() && brain.is_untouchable() && brain.sunk_in().is_some());
        assert!(brain.takes_burst() && !brain.takes_burst());
        (0..200).for_each(|_| tick(&mut brain, &mut at, -900));
        assert!(!brain.is_untouchable() && brain.sunk_in().is_none(), "its spring is over");
    }

    #[test]
    fn under_the_ground_only_raziel_brings_it_out() {
        let (mut brain, mut at) = (skinner(true), [0; 3]);
        brain.create(Footing::Ground);
        (0..300).for_each(|_| tick(&mut brain, &mut at, -60000));
        assert!(brain.is_unseen() && brain.sensed().is_none());
        let villager = Sensed { distance: 300, local: [0, -300, 0], senses: 1, fresh: false, expires: u64::MAX };
        brain.hides_under(at, &prey(-300), Some(villager));
        assert_eq!((brain.state(), brain.setup.behaviour), (HIDING, WAITS));
        tick(&mut brain, &mut at, -900);
        assert_eq!(brain.setup.behaviour, SPRINGS, "it knows of him");
    }

    #[test]
    fn on_hard_ground_it_walks_about() {
        let (mut brain, mut at) = (skinner(false), [0; 3]);
        brain.setup.sense_radius = 0;
        brain.setup.triggered_behaviour = WAITS;
        brain.create(Footing::Ground);
        tick(&mut brain, &mut at, -30000);
        assert_eq!(brain.state(), WANDERING);
    }

    #[test]
    fn it_goes_to_him_under_the_ground() {
        let (mut brain, mut at) = (skinner(true), [0; 3]);
        (brain.setup.behaviour, brain.setup.triggered_behaviour) = (1, 11);
        brain.create(Footing::Ground);
        let mut states = Vec::new();
        for _ in 0..600 {
            tick(&mut brain, &mut at, -4000);
            states.push((brain.state(), brain.is_unseen()));
        }
        states.dedup();
        assert!(states.contains(&(1, true)) && states.contains(&(SPRINGING, false)), "{states:?}");
        let gap = [at[0], at[1] + 4000].map(f64::from);
        assert!(gap[0].hypot(gap[1]) < 0xCD as f64 + 200.0, "{at:?}");
    }

    #[test]
    fn the_first_variant_does_not() {
        let mut brain = skinner(true);
        brain.setup.variant_index = 0;
        brain.create(Footing::Ground);
        let mut at = [0; 3];
        (0..300).for_each(|_| tick(&mut brain, &mut at, -1500));
        assert!(!brain.is_untouchable() && brain.state() == HIDING);
    }
}
