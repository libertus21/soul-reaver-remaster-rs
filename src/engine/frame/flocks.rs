//! Which monsters know of one another (`docs/notes/monster-combat.md` §8e).

use super::{FrameState, monster_step};
use crate::engine::collision::Body;
use crate::engine::live::LiveId;
use crate::engine::monster_allies::way_out;
use crate::engine::perception::Prey;

/// The state of a monster in its attack.
const ATTACKING: i32 = 6;
/// Bodies farther apart than this do not touch.
const BODIES_WITHIN: i32 = 1000;

impl FrameState {
    /// Each monster with allies looks where the nearest is and what it does.
    pub(super) fn gather_flocks(&mut self, awake: &[LiveId]) {
        let places = awake.iter().filter_map(|&id| Some((id, self.live.get(id).ok()?.position, &self.monsters[&id])));
        let here: Vec<_> = places.map(|(id, at, brain)| (id, at, brain.setup.model_flags, brain.state() == ATTACKING, brain.defeated())).collect();
        for &(id, at, ..) in &here {
            let Some(brain) = self.monsters.get_mut(&id).filter(|brain| brain.setup.variant.allies != 0) else { continue };
            let allies = brain.setup.variant.allies;
            let kin = here.iter().filter(|(other, _, kind, _, down)| *other != id && kind & allies != 0 && !down);
            brain.sees_allies(at, kin.map(|&(_, place, _, attacks, _)| (place, attacks)));
        }
    }

    /// Two monsters that ran into each other come apart. One that stood still
    /// since `stood` stays: only who moves gives way.
    pub(super) fn part_bodies(&mut self, stood: &[(LiveId, [i32; 3])], prey: &Prey) {
        let solid = |&&(id, _): &&(LiveId, [i32; 3])| self.monsters.get(&id).is_some_and(|brain| brain.is_solid() && !brain.setup.boss && !brain.is_leg());
        let solid: Vec<_> = stood.iter().filter(solid).copied().collect();
        for (index, &(one, was)) in solid.iter().enumerate() {
            for &(two, other_was) in &solid[index + 1..] {
                let places = [one, two].map(|id| self.live.get(id).map(|object| object.position));
                let [Ok(at), Ok(other_at)] = places else { continue };
                if (at, other_at) == (was, other_was) || (0..3).any(|axis| (at[axis] - other_at[axis]).abs() > BODIES_WITHIN) {
                    continue;
                }
                let [body, other] = [(one, at), (two, other_at)].map(|(id, at)| self.monsters[&id].body(at));
                let Some(way) = way_out(&body, &other) else { continue };
                for (id, at, moved, way) in [(one, at, at != was, way), (two, other_at, other_at != other_was, way.map(|part| -part))] {
                    // One that a scene leads goes where it is sent.
                    let brain = &self.monsters[&id];
                    if !moved || brain.duty() {
                        continue;
                    }
                    let body = brain.setup.moves.as_ref().and_then(|moves| Body::of(&moves.body)).unwrap_or_default();
                    let beyond = brain.is_free().then_some(&self.roamer_ground);
                    let to = monster_step(self.world.monster_walls(), beyond, at, way, prey.position, body);
                    if let Ok(object) = self.live.get_mut(id) {
                        object.position = to;
                    }
                }
            }
        }
    }

    /// The `calls` of this tick reach the monsters of the kinds that they name.
    pub(super) fn carry_calls(&mut self, calls: &[(LiveId, u32)], awake: &[LiveId], prey: &Prey) {
        for (caller, kinds) in calls {
            for id in awake.iter().filter(|id| *id != caller) {
                let Some((brain, object)) = self.monsters.get_mut(id).zip(self.live.get(*id).ok()) else { continue };
                if brain.setup.model_flags & kinds != 0 {
                    brain.hears_call(object.position, prey);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::monster::MonsterSetup;
    use crate::engine::monster_hurt::tests::wounded;
    use crate::engine::world::World;

    #[test]
    fn only_the_one_that_moved_gives_way() {
        let gap = |moved: [bool; 2], duty: bool| {
            let mut frame = FrameState::without_player(World::default());
            let mut setup: MonsterSetup = wounded(0x42).setup.clone();
            std::sync::Arc::make_mut(setup.moves.as_mut().expect("moves")).body = vec![([0, 0, 300], 100)];
            for x in [0, 160] {
                frame.queue_spawn_monster("skinner", None, [x, 0, 0], [0; 3], None, Some(setup.clone()));
            }
            frame.stage_post_frame_changes().expect("they appear");
            let mut stood: Vec<_> = frame.monsters().map(|(id, _)| (*id, frame.live.get(*id).expect("live").position)).collect();
            stood.sort_by_key(|(_, at)| at[0]);
            let ids = [stood[0].0, stood[1].0];
            for id in ids {
                let brain = frame.monsters.get_mut(&id).expect("brain");
                brain.switch(2);
                brain.duty = duty.then_some(crate::engine::monster::Duty::Turn(0));
            }
            for ((_, was), moved) in stood.iter_mut().zip(moved) {
                was[1] += i32::from(moved);
            }
            let far = [30000, 0, 0];
            frame.part_bodies(&stood, &Prey { position: far, sight_point: far, silent: true, moving: false, attacking: false, facing: 0, body: None });
            ids.map(|id| frame.live.get(id).expect("live").position[0])
        };
        assert_eq!(gap([false, false], false), [0, 160]);
        assert_eq!(gap([false, true], false), [0, 213]);
        assert_eq!(gap([true, true], false), [-53, 213]);
        assert_eq!(gap([true, true], true), [0, 160], "a scene leads them");
    }
}
