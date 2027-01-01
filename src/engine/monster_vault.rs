//! Vampires that leap out of the water and into it (`docs/notes/monster-swim.md` §5).

use crate::engine::monster::{MonsterBrain, SWIMMER};
use crate::engine::monster_fight::MonsterAct;
use crate::engine::monster_swim::{LEAPS_IN, LEAPS_OUT};
use crate::engine::perception::{self, Sensed};
use crate::engine::planner::Underfoot;

/// It rises this much over the higher end of its leap.
const OVER: i32 = 640;
/// What it loses of its speed in a frame, and in how many it falls [`OVER`].
const WEIGHT: f64 = 16.0;
const FALLS: f64 = 8.944_271_909_999_16;

/// How far it is with its leap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// It gets ready and turns to where it leaps.
    Readies([i32; 3]),
    /// On the shore its clip comes first.
    Waits(u64, [i64; 3]),
    Flies {
        /// From the shore, or it has been out of the water.
        dry: bool,
        /// Its clock when it begins to fall.
        falls: u64,
    },
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Vault {
    stage: Option<Stage>,
    launch: Option<[i64; 3]>,
}

impl Vault {
    /// Its speed as it leaves, per frame, once.
    pub fn takes_launch(&mut self) -> Option<[i64; 3]> {
        self.launch.take()
    }

    pub(super) fn flies(&self) -> bool {
        matches!(self.stage, Some(Stage::Flies { .. }))
    }

    /// Where it leaps to, while it gets ready.
    pub(super) fn readies(&self) -> Option<[i32; 3]> {
        if let Some(Stage::Readies(to)) = self.stage { Some(to) } else { None }
    }

    pub(super) fn starts(&mut self, to: [i32; 3]) {
        self.stage = Some(Stage::Readies(to));
    }

    pub(super) fn ends(&mut self) {
        *self = Self::default();
    }

    pub(super) fn travels(&mut self, shift: [i32; 3]) {
        if let Some(Stage::Readies(to)) = &mut self.stage {
            (0..3).for_each(|axis| to[axis] += shift[axis]);
        }
    }

    /// It is in the water, or not, in the air. Whether it goes under now.
    pub(super) fn meets_water(&mut self, wet: bool, now: u64) -> bool {
        let Some(Stage::Flies { dry, falls }) = &mut self.stage else { return false };
        *dry |= !wet;
        wet && (*dry || now >= *falls)
    }
}

/// How fast it has to go up to rise by `height`, per frame. Below 0 it is what the
/// original's square root makes of it.
fn rises(height: i32) -> f64 {
    if height < 0 { 512.0 } else { (2.0 * WEIGHT * f64::from(height)).sqrt() }
}

/// The speed of a leap `from` one place `to` another, per frame.
fn leap(from: [i32; 3], to: [i32; 3], out: bool) -> [i64; 3] {
    let higher = if out { to[2] - from[2] } else { from[2] - to[2] };
    let over = rises(higher + OVER);
    let frames = (over / WEIGHT + FALLS) as i32;
    let up = if out { over } else { WEIGHT * FALLS };
    [((to[0] - from[0]) / frames).into(), ((to[1] - from[1]) / frames).into(), up as i64]
}

impl MonsterBrain {
    pub(super) fn vault_clip(&mut self, which: usize) {
        let clip = self.swim_traits().and_then(|traits| traits.clip(which));
        self.play(clip, false);
    }

    /// It is upright, and it leaves the water.
    pub(super) fn leaps_out(&mut self, position: [i32; 3], to: [i32; 3]) {
        self.vault_clip(LEAPS_OUT);
        self.flies_off(leap(position, to, true), false);
    }

    fn flies_off(&mut self, speed: [i64; 3], dry: bool) {
        let falls = self.clock() + 2 * speed[2] as u64 / WEIGHT as u64;
        self.vault = Vault { stage: Some(Stage::Flies { dry, falls }), launch: Some(speed) };
    }

    /// A tick of one that leaps, out of the water. `false` if it does not.
    pub(super) fn vaults(&mut self, position: [i32; 3], enemy: Option<Sensed>, act: &mut MonsterAct) -> bool {
        if self.setup.model_flags != SWIMMER || self.swim.is_some() || self.duty() {
            return false;
        }
        if self.state() != 1 || self.entry_pending() {
            self.vault.ends();
            return false;
        }
        match self.vault.stage {
            // Its way goes on in the water.
            None => match self.path_stop() {
                Some((place, Underfoot::Water)) if enemy.is_some() => {
                    self.vault.starts(place);
                    self.vault_clip(LEAPS_IN);
                }
                _ => return false,
            },
            Some(Stage::Readies(to)) => {
                self.turns_as_it_runs(position, to);
                if self.facing() == perception::facing_toward(position, to) {
                    self.vault_clip(LEAPS_IN);
                    let waits = self.swim_traits().map_or(0, |traits| traits.springs());
                    self.vault.stage = Some(Stage::Waits(self.clock() + waits, leap(position, to, false)));
                }
            }
            Some(Stage::Waits(until, speed)) if self.clock() >= until => self.flies_off(speed, true),
            Some(Stage::Waits(..) | Stage::Flies { .. }) => {}
        }
        act.step = [0; 2];
        self.heal();
        true
    }

    /// It touches the ground after a leap. `false` if it did not leap.
    pub(super) fn ends_vault(&mut self) -> bool {
        let flew = self.vault.flies();
        self.vault.ends();
        flew
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::grip::Flight;
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_hurt::{LANDING, SWIMMING};
    use crate::engine::monster_swim::tests::swimmer;
    use crate::engine::perception::SEEN;
    use crate::engine::planner::{Around, Near, Planner, Ways};
    use std::sync::Arc;

    /// A shore at 0 where y is below 0, and beyond it water up to -100 over a ground at -2000.
    fn shore() -> Around {
        let level = |from: i32, z: i32| [[-4000, from, z], [4000, from, z], [4000, from + 4000, z], [-4000, from + 4000, z]];
        let points: Vec<[i32; 3]> = level(-4000, 0).into_iter().chain(level(0, -2000)).collect();
        let ways = Ways::new(&points, &[[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]]);
        Around { units: vec![Near { unit: 1, ways: Arc::new(ways), water: Some(-100), ..Near::default() }], spectral: false, zero: 0 }
    }

    /// It hunts him at `him` for at most ten seconds. Returns its states once it flew, and where it came down.
    fn hunts(brain: &mut MonsterBrain, mut at: [i32; 3], him: [i32; 3], day: bool) -> Option<[i32; 3]> {
        let (around, mut planner, mut flight) = (shore(), Planner::default(), None::<Flight>);
        let mut other = prey(-60000);
        (other.position, other.sight_point) = (him, him);
        for tick in 0..600 {
            brain.remember(Sensed { distance: 1000, local: [0, -1000, 0], senses: SEEN, fresh: false, expires: u64::MAX });
            if tick % 2 == 0 {
                if let Some(target) = brain.seeks(at, &other) {
                    brain.plan(&mut planner, &around, at, target);
                }
                planner.step(&around, him);
            }
            brain.is_in_water(at, Some(-100), Some(f64::from(u8::from(day))), day);
            at = brain.think(at, &other, None, &CollisionMesh::default()).swims.unwrap_or(at);
            flight = brain.vault.takes_launch().map(Flight::vault).or(flight);
            if let Some(flight) = &mut flight {
                if brain.state() == SWIMMING {
                    return Some(at);
                }
                flight.wades(at[2] <= -100);
                let step = flight.step();
                at = [0, 1, 2].map(|axis| at[axis] + step[axis]);
                if at[1] < 0 && at[2] <= 0 && step[2] < 0 {
                    brain.land(-200);
                    return Some(at);
                }
            }
        }
        None
    }

    #[test]
    fn a_grown_one_leaps_out_of_the_water_at_him_but_not_by_day() {
        let (from, him) = ([0, 1500, -1400], [0, -1200, 0]);
        let mut brain = swimmer(1);
        brain.switch(1);
        let down = hunts(&mut brain, from, him, false).expect("it leaps");
        assert!((down[1] - him[1]).abs() < 200, "{down:?}");
        assert!(brain.state() == LANDING && !brain.swims() && brain.vault == Vault::default());
        for (variant, day) in [(0, false), (1, true)] {
            let mut brain = swimmer(variant);
            brain.switch(1);
            assert_eq!(hunts(&mut brain, from, him, day), None, "{variant} {day}");
        }
    }

    #[test]
    fn it_leaps_into_the_water_after_him() {
        let mut brain = swimmer(1);
        brain.switch(1);
        brain.face(0x800);
        let down = hunts(&mut brain, [0, -1200, 0], [0, 1500, -300], false).expect("it leaps");
        assert!(down[1] > 500 && down[2] < -500, "{down:?}");
        assert!(brain.swims());
    }

    /// Where a leap comes down, and the highest place on its way.
    fn flies(from: [i32; 3], to: [i32; 3], out: bool) -> ([i32; 3], i32) {
        let mut flight = Flight::vault(leap(from, to, out));
        let (mut at, mut top) = (from, from[2]);
        loop {
            let step = flight.step();
            at = [0, 1, 2].map(|axis| at[axis] + step[axis]);
            top = top.max(at[2]);
            if step[2] < 0 && at[2] <= to[2] {
                return (at, top);
            }
        }
    }

    #[test]
    fn a_leap_comes_down_where_it_goes() {
        for (from, to, out) in [([0, 0, -700], [1500, -900, 300], true), ([0, 0, 300], [-2000, 400, -700], false)] {
            let (at, top) = flies(from, to, out);
            let off = f64::from(at[0] - to[0]).hypot(f64::from(at[1] - to[1]));
            assert!(off < 130.0, "{at:?} for {to:?}");
            assert!((top - 300 - OVER).abs() < 20, "{top}");
        }
    }
}
