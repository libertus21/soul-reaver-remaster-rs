//! Which monsters know of one another (`docs/notes/monster-combat.md` §8e).

use super::afar::{Afar, Call, Who, hunted};
use super::{Around, FrameState, body_step, monster_step};
use crate::engine::collision::Body;
use crate::engine::live::LiveId;
use crate::engine::monster_allies::way_out;
use crate::engine::perception::Prey;

/// The state of a monster in its attack.
pub(super) const ATTACKING: i32 = 6;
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
            let afar = self.afar.iter().filter(|afar| afar.kind & allies != 0 && !afar.down).map(|afar| (afar.at, afar.attacks));
            brain.sees_allies(at, kin.map(|&(_, place, _, attacks, _)| (place, attacks)).chain(afar));
        }
    }

    /// Two monsters that ran into each other come apart. One that stood still
    /// since `stood` stays: only who moves gives way.
    pub(super) fn part_bodies(&mut self, stood: &[(LiveId, [i32; 3])]) {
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
                    if moved {
                        self.shove_monster(id, at, way);
                    }
                }
            }
        }
    }

    /// One that a scene leads goes where it is sent.
    pub(super) fn shove_monster(&mut self, id: LiveId, at: [i32; 3], way: [i32; 2]) {
        let brain = &self.monsters[&id];
        if brain.duty() {
            return;
        }
        let things = super::carries::things_near(self.solids.iter(), |thing| self.cast.away(thing), at);
        let around = Around { beyond: self.grounds.get(&id).map(|ground| &ground.mesh), things: &things };
        let walls = self.world.monster_walls();
        let was = brain.body(at);
        let to = if was.is_empty() {
            let body = brain.setup.moves.as_ref().and_then(|moves| Body::of(&moves.body)).unwrap_or_default();
            monster_step(walls, around, at, way, body)
        } else {
            body_step(walls, around, brain, &was, at, way)
        };
        // Only its own steps take it through a doorway.
        let pelvis = brain.setup.moves.as_ref().map_or(0, |moves| moves.pelvis);
        if brain.goes_anywhere() && Self::walks_out(&self.world.doorways, id, at, to, pelvis).is_some() {
            return;
        }
        if let Ok(object) = self.live.get_mut(id) {
            object.position = to;
        }
    }

    /// The monsters push him out of their bodies, even if he stands still. He
    /// pushes back those that moved, but not a boss.
    pub(super) fn part_from_player(&mut self, stood: &[(LiveId, [i32; 3])], prey: &Prey) {
        let Some(body) = prey.body else { return };
        let mut away = [0; 2];
        for &(id, was) in stood {
            let (Some(brain), Ok(object)) = (self.monsters.get(&id), self.live.get(id)) else { continue };
            let at = object.position;
            if !brain.is_solid() || brain.is_leg() {
                continue;
            }
            let shoved = !brain.setup.boss && at != was;
            let Some(way) = way_out(&body, &brain.body(at)) else { continue };
            away = [0, 1].map(|axis| away[axis] + way[axis]);
            if shoved {
                self.shove_monster(id, at, way.map(|part| -part));
            }
        }
        if self.guest.is_some() {
            self.guest_push = away;
        } else {
            self.push_him(away);
        }
    }

    /// What he does keeps him where he is: bodies do not push him.
    pub(super) fn is_bound(&self) -> bool {
        self.puppet.is_some()
            || self.player_use.is_some()
            || self.player_rite.is_some()
            || self.player_stab.is_some()
            || self.player_devour.is_some()
            || self.player_grip.is_some()
            || self.player_hold.is_some()
            || self.player_climb.is_some()
            || self.player_ledge.is_some()
    }

    /// The `calls` of this tick reach the monsters of the kinds that they name.
    pub(super) fn carry_calls(&mut self, calls: &[(LiveId, Call)], awake: &[LiveId], prey: &Prey, others: &[Afar]) {
        self.calls = calls.iter().map(|(_, call)| *call).collect();
        let unit = self.unit_number();
        for (caller, Call { kinds, foe }) in calls {
            let Some(prey) = hunted(others, *foe, prey) else { continue };
            for id in awake.iter().filter(|id| *id != caller && *foe != Some(Who { unit, id: **id })) {
                let Some((brain, object)) = self.monsters.get_mut(id).zip(self.live.get(*id).ok()) else { continue };
                if brain.setup.model_flags & kinds != 0 {
                    brain.hears_call(object.position, &prey, *foe);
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
            frame.part_bodies(&stood);
            ids.map(|id| frame.live.get(id).expect("live").position[0])
        };
        assert_eq!(gap([false, false], false), [0, 160]);
        assert_eq!(gap([false, true], false), [0, 213]);
        assert_eq!(gap([true, true], false), [-53, 213]);
        assert_eq!(gap([true, true], true), [0, 160], "a scene leads them");
    }

    #[test]
    fn a_sluagh_eats_the_soul_near_it() {
        use crate::engine::monster_ghost::SLUAGH;
        let mut frame = crate::engine::frame::tests::attack_run(None, 9000, 2).1;
        frame.realm = crate::engine::realm::Realm::settled_spectral();
        let mut setup: MonsterSetup = wounded(SLUAGH).setup.clone();
        std::sync::Arc::make_mut(setup.moves.as_mut().expect("moves")).body = vec![([0, 0, 200], 100)];
        (setup.variant.food, setup.variant.enemies, setup.spectral) = (crate::engine::soul_eater::SOUL, 1, true);
        let at = frame.player_position().map(|at| [at[0] + 20_000, at[1], at[2]].map(|axis| axis as i16)).expect("he");
        frame.queue_spawn_monster("sluagh", None, at, [0; 3], None, Some(setup));
        frame.queue_spawn_soul(crate::engine::soul::Soul::placed([at[0], at[1] - 600, at[2] + 200].map(i32::from)));
        frame.stage_post_frame_changes().expect("they appear");
        crate::engine::frame::tests::tick(&mut frame, 0);
        let id = *frame.monsters().next().expect("monster").0;
        frame.monsters.get_mut(&id).expect("brain").switch(2);
        let health = frame.monsters[&id].health();
        assert_eq!(frame.souls.len(), 1);
        for index in 1..900 {
            crate::engine::frame::tests::tick(&mut frame, index);
            if frame.souls.is_empty() {
                break;
            }
        }
        assert!(frame.souls.is_empty(), "state {}", frame.monsters[&id].state());
        assert_eq!(frame.monsters[&id].health(), health + 0x2000);
    }

    #[test]
    fn a_body_pushes_raziel_even_if_he_stands() {
        let after = |moved: bool, holds: bool| {
            let mut frame = crate::engine::frame::tests::attack_run(None, 1000, 2).1;
            let mut setup: MonsterSetup = wounded(0x42).setup.clone();
            std::sync::Arc::make_mut(setup.moves.as_mut().expect("moves")).body = vec![([0, 0, 300], 100)];
            assert!(frame.place_player([0; 3]));
            frame.queue_spawn_monster("skinner", None, [160, 0, 0], [0; 3], None, Some(setup));
            frame.stage_post_frame_changes().expect("it appears");
            let id = *frame.monsters().next().expect("monster").0;
            frame.monsters.get_mut(&id).expect("brain").switch(2);
            if holds {
                frame.player_hold = Some(crate::engine::blocks::Hold::new(id, [0, 1]));
            }
            let mut prey = frame.prey().expect("prey");
            prey.body = Some([([0, 0, 300], 100); 2]);
            frame.part_from_player(&[(id, [160, i32::from(moved), 0])], &prey);
            (frame.player_position().expect("he")[0], frame.live.get(id).expect("live").position[0])
        };
        assert_eq!(after(false, false), (-53, 160));
        assert_eq!(after(true, false), (-53, 213));
        assert_eq!(after(true, true), (0, 213), "he holds a block");
    }
}
