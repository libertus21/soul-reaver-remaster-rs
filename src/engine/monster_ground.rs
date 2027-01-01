//! Where a monster may set its feet (`docs/notes/monster-wander.md` §4): on a floor
//! that is not too far down and does nothing to it.

use std::sync::Arc;

use crate::engine::axis::{HORIZONTAL_A, HORIZONTAL_B, UP};
use crate::engine::collision::CollisionMesh;
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_ghost::FLEEING;
use crate::engine::monster_hurt::{Exposure, FALLING};
use crate::engine::monster_wander::WANDERING;
use crate::engine::planner::Near;

/// A floor counts from this high over a place.
const OVER: i32 = 25;
/// While it wanders it goes no farther down than this at once.
const DEEPEST_CALM: i32 = 0x140;
/// It looks this many steps ahead, at least so far.
const LOOKS_AHEAD: i64 = 8;
const LOOKS_AT_LEAST: i64 = 100;
/// It leaves an edge ahead and up at this speed, per frame.
pub const HOP: i64 = 0x28;

/// What the ground is like now, in its unit and in those around.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Soil {
    /// Whether the unit lies in the sun; `None` at night.
    pub sun: Option<bool>,
    pub water: Option<i32>,
    pub near: Arc<Vec<Near>>,
    /// The water does nothing in the spectral realm.
    pub spectral: bool,
}

impl MonsterBrain {
    pub fn knows_ground(&mut self, soil: Soil) {
        self.soil = soil;
    }

    /// How far down it goes over an edge.
    fn deepest(&self) -> i32 {
        if self.state() == WANDERING { DEEPEST_CALM } else { self.drops_to() }
    }

    /// And at most, by its kind.
    pub(super) fn drops_to(&self) -> i32 {
        let variant = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index));
        variant.map_or(0, |variant| variant.deepest.into())
    }

    /// The height of the floor under `at` if it may go there. The floors of its own
    /// unit come first.
    pub(super) fn may_stand(&self, walls: &CollisionMesh, at: [i32; 3], depth: i32) -> Option<i32> {
        if !walls.has_ground() {
            return Some(at[UP]);
        }
        let under = |floors: &CollisionMesh, shift: [i32; 3]| {
            let floor = floors.ground(at[HORIZONTAL_A] - shift[HORIZONTAL_A], at[HORIZONTAL_B] - shift[HORIZONTAL_B], at[UP] - shift[UP] + OVER);
            floor.map(|(height, flags)| (height + shift[UP], flags)).filter(|(height, _)| *height >= at[UP] - depth)
        };
        let own = under(walls, [0; 3]).map(|(height, flags)| (height, flags, self.soil.sun, self.soil.water));
        let found = own.or_else(|| {
            self.soil.near.iter().find_map(|near| {
                let (height, flags) = under(&near.floors, near.shift)?;
                Some((height, flags, self.soil.sun.map(|_| near.sunny), near.water.map(|water| water + near.shift[UP])))
            })
        });
        let Some((height, flags, sun, water)) = found else { return self.flies().then_some(at[UP]) };
        let drowns = !self.soil.spectral && self.fears(Exposure::Water) != 0 && water.is_some_and(|water| height < water - 1);
        let hurts = Exposure::of_ground(flags, sun).any(|what| self.fears(what) != 0);
        (!drowns && !hurts).then_some(height)
    }

    /// Whether it may go to the floor under a place, as far down as it goes now.
    pub fn goes_down_to(&self, walls: &CollisionMesh, at: [i32; 3]) -> bool {
        self.may_stand(walls, at, self.deepest()).is_some()
    }

    /// Whether it can go on the way it faces, at this speed.
    pub(super) fn way_goes_on(&self, position: [i32; 3], speed: i64, walls: &CollisionMesh) -> bool {
        let far = (speed * LOOKS_AHEAD).max(LOOKS_AT_LEAST) as i32;
        let mut there = crate::engine::monster_fight::ahead(position, self.facing(), far);
        there[UP] = position[UP] + far / 2;
        self.may_stand(walls, there, self.deepest() + far / 2).is_some()
    }

    /// It goes over an edge. Returns its speed ahead and up, per frame.
    pub fn steps_off(&mut self) -> i64 {
        let hops = matches!(self.state(), 1 | WANDERING | 13 | FLEEING);
        self.switch(FALLING);
        if hops { HOP } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_hurt::tests::wounded;
    use crate::level::TerrainGroup;
    use crate::monster_moves::Vulns;

    /// A floor at 0 before `edge`, seen from y 0 towards -y, and one at `low` with
    /// these flags behind it.
    fn ground(edge: i32, low: i32, flags: u16) -> CollisionMesh {
        let flat = |from: i32, to: i32, up: i32| [[-5000, from, up], [5000, from, up], [5000, to, up], [-5000, to, up]];
        let points: Vec<_> = flat(edge, 5000, 0).into_iter().chain(flat(-9000, edge, low)).collect();
        CollisionMesh::of_room(&points, &[[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]], &[TerrainGroup::OPEN, TerrainGroup::OPEN, flags, flags])
    }

    fn vampire() -> MonsterBrain {
        let mut brain = wounded(0x42);
        let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.variants[0].vulns = Vulns { sun: 2, fire: 2, water: 3, impale: 2, sound: 0 };
        moves.variants[0].deepest = 1200;
        brain
    }

    #[test]
    fn it_stands_where_the_ground_does_nothing_to_it() {
        let mut brain = vampire();
        let there = |brain: &MonsterBrain, low, flags| brain.may_stand(&ground(-500, low, flags), [0, -1000, 0], 1200);
        assert_eq!(there(&brain, -600, TerrainGroup::OPEN), Some(-600));
        assert_eq!(there(&brain, -1300, TerrainGroup::OPEN), None, "too far down");
        for flags in [TerrainGroup::WATER, TerrainGroup::FIRE] {
            assert_eq!(there(&brain, -600, flags), None);
        }
        assert_eq!(there(&brain, 0, TerrainGroup::SUN), Some(0), "at night");
        brain.knows_ground(Soil { sun: Some(false), ..Soil::default() });
        assert_eq!(there(&brain, 0, TerrainGroup::SUN), None);
        brain.knows_ground(Soil { water: Some(-100), ..Soil::default() });
        assert_eq!(there(&brain, -600, TerrainGroup::OPEN), None, "under water");
        brain.knows_ground(Soil { water: Some(-100), spectral: true, ..Soil::default() });
        assert_eq!(there(&brain, -600, TerrainGroup::OPEN), Some(-600));
    }

    #[test]
    fn the_floors_of_the_units_around_count_too() {
        let mut brain = vampire();
        let own = ground(-500, -5000, TerrainGroup::OPEN);
        assert_eq!(brain.may_stand(&own, [0, -1000, 0], 320), None);
        let near = Near { shift: [0, -3000, 50], floors: Arc::new(ground(0, 0, TerrainGroup::OPEN)), sunny: true, ..Near::default() };
        brain.knows_ground(Soil { near: Arc::new(vec![near]), ..Soil::default() });
        assert_eq!(brain.may_stand(&own, [0, -1000, 50], 320), Some(50));
        brain.soil.sun = Some(false);
        assert_eq!(brain.may_stand(&own, [0, -1000, 50], 320), None, "that one lies in the sun");
    }

    /// It chases him, who is at `y`, for some time. Where it gets to.
    fn chases(brain: &mut MonsterBrain, walls: &CollisionMesh, him: i32, ticks: usize) -> i32 {
        let (him, mut at) = (prey(him), [0; 3]);
        for _ in 0..ticks {
            brain.refresh_senses(at, &him, walls);
            let act = brain.think(at, &him, None, walls);
            at = [at[0] + act.step[0], at[1] + act.step[1], 0];
        }
        at[1]
    }

    #[test]
    fn it_does_not_follow_him_onto_ground_that_kills_it() {
        let edge = -1500;
        let safe = ground(edge, 0, TerrainGroup::OPEN);
        assert!(chases(&mut vampire(), &safe, -4000, 900) < edge, "nothing stops it here");
        let wet = ground(edge, 0, TerrainGroup::WATER);
        let mut brain = vampire();
        assert!(chases(&mut brain, &wet, -4000, 900) > -100, "it waits");
        assert!(brain.barred && brain.seeks([0; 3], &prey(-4000)).is_none());
        assert!(chases(&mut brain, &safe, -4000, 900) < edge, "and goes on when it can");
    }

    #[test]
    fn it_stops_before_an_edge_that_is_too_deep_and_goes_down_others() {
        let stops = |low| {
            let mut points = ground(-1500, low, TerrainGroup::OPEN);
            // He is on a floor of the same height behind the gap.
            points.take_surfaces(&ground(-3000, 0, TerrainGroup::OPEN), [0, -7900, 0], [0, -5000, 0], 100);
            chases(&mut vampire(), &points, -4000, 900) > -1500
        };
        assert!(stops(-1300));
        assert!(!stops(-1100));
    }
}
