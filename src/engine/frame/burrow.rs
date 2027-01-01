//! The soft ground that monsters go under (`docs/notes/monster-burrow.md`).

use super::{FrameState, HORIZONTAL_A, HORIZONTAL_B, UP};
use crate::engine::dissolve::Sieve;
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_burrow::Ground;
use crate::engine::perception::Prey;
use crate::engine::world::World;

/// How far above and below him the ground may be.
const NEAR: i32 = 0x155;
/// The same for the ground under its feet.
const STEP: i32 = 0x40;

/// The height of the soft floor at `at`, if the first floor there is one.
fn soft_floor(world: &World, at: [i32; 3], near: i32) -> Option<i32> {
    let height = |mesh: &crate::engine::collision::CollisionMesh| mesh.highest_floor(at[HORIZONTAL_A], at[HORIZONTAL_B], at[UP].saturating_add(near));
    let soft = height(world.soft.as_ref()?)?;
    (soft >= at[UP] - near && height(world.monster_walls()).is_none_or(|floor| floor <= soft)).then_some(soft)
}

impl FrameState {
    /// What the ground is like where it stands, and where it would come up.
    pub(super) fn feels_ground(world: &World, brain: &mut MonsterBrain, at: [i32; 3], prey: &Prey) {
        brain.burrow.ground.soft = soft_floor(world, at, STEP).is_some();
        let dry = |floor: &i32| world.level.water.is_none_or(|water| *floor > water);
        let place = brain.seeks_place(prey).and_then(|place| Some([place[0], place[1], soft_floor(world, place, NEAR).filter(dry)?]));
        let floor = world.monster_walls().highest_normal(at[HORIZONTAL_A], at[HORIZONTAL_B], at[UP] + STEP);
        let plane = floor.and_then(|(height, normal)| Sieve::facing(normal.map(i64::from), [at[HORIZONTAL_A], at[HORIZONTAL_B], height]));
        brain.burrow.ground = Ground { place, plane, ..brain.burrow.ground };
    }

    /// Whether something can touch it, for all else that it is.
    pub(super) fn reachable(&self, brain: &MonsterBrain) -> bool {
        self.awake(brain) && !brain.is_untouchable()
    }
}
