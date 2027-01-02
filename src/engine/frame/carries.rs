//! What moves pushes and carries (`docs/notes/object-paths.md`).

use std::sync::Arc;

use super::{Around, Flight, FrameState, UP, over_floor};
use crate::engine::collision::CollisionMesh;
use crate::engine::live::LiveId;
use crate::engine::movers::Ride;
use crate::engine::realm::Plane;

/// How far across from a monster the things around it count.
pub(super) const THING_REACH: i32 = 400;
/// How near to the top of a thing the feet are that stand on it.
const ON_TOP: i32 = 16;
/// How far down something has to press a monster to crush it.
const CRUSHES: i32 = 50;
/// The model flags of monsters that nothing crushes.
const TOUGH: u32 = 0x1_0004;
/// The cause of death of one that is crushed.
const CRUSHED: u8 = 6;

impl FrameState {
    /// Put an object where its path has it. Who rides it goes along, and it pushes the
    /// others out of its way.
    pub(super) fn follow_path(&mut self, id: LiveId) {
        let Some((place, size, takes_along)) = self.movers.get(&id).map(|mover| (mover.place(), mover.stretch(), mover.takes_along())) else { return };
        let Ok(object) = self.live.get_mut(id) else { return };
        let ride = Ride::new((object.position, object.rotation), place);
        (object.position, object.rotation) = place;
        object.form.stretch = size;
        let was = self.solids.get(&id).cloned();
        self.set_solid(id);
        let rides = self.player_rides == Some(id);
        // What he hangs from always takes him along.
        if rides && (takes_along || self.player_ledge.is_some()) {
            self.ride_along(&ride);
        } else if let Some(solid) = self.solids.get(&id).filter(|_| !self.cast.away(id)).cloned() {
            self.push_player(&solid, &ride);
        }
        if let Some((was, now)) = was.zip(self.solids.get(&id).cloned()) {
            self.move_monsters(id, [&was, &now], &ride, takes_along);
        }
    }

    /// Take him along with what he stands on or hangs from.
    fn ride_along(&mut self, ride: &Ride) {
        let Some(at) = self.player_position() else { return };
        let exact = self.player_rests.filter(|has| has.0 == at).map_or(at.map(|axis| axis as f32), |has| has.1);
        let exact = ride.point(exact);
        let goes = exact.map(|axis| axis.round() as i32);
        self.player_rests = Some((goes, exact));
        if let Some(player) = self.player.and_then(|player| self.live.get_mut(player).ok()) {
            player.position = goes;
        }
        self.player_facing = self.player_facing.map(|facing| (facing + ride.yaw()) & 0xfff);
    }

    /// What has moved puts him out of it, as if he had run into it. Nothing crushes him.
    fn push_player(&mut self, solid: &CollisionMesh, ride: &Ride) {
        let Some(at) = self.player_position().filter(|at| !self.is_bound() && solid.is_near(*at, THING_REACH)) else { return };
        let air = !self.player_grounded;
        let mut by = match self.body_now(at) {
            Some(now) => {
                let was = now.map(|(centre, radius)| (ride.place(centre), radius));
                solid.bumped_player(&was, &now, air).map_or([0; 3], |bump| bump.by)
            }
            None => {
                let was = ride.place(at);
                let to = solid.sweep(was, [at[0] - was[0], at[1] - was[1], 0], self.player_body);
                [to[0] - at[0], to[1] - at[1], 0]
            }
        };
        if !air {
            by[UP] = 0;
        }
        if by == [0; 3] {
            return;
        }
        let to = self.swept(at, by);
        if let Some(player) = self.player.and_then(|player| self.live.get_mut(player).ok()) {
            player.position = [to[0], to[1], at[UP] + by[UP]];
        }
    }

    /// The monsters on a thing that went from one place to another ride it, and it
    /// pushes the others away. A box that comes down on one kills it.
    pub(super) fn move_monsters(&mut self, thing: LiveId, [was, now]: [&Arc<CollisionMesh>; 2], ride: &Ride, takes_along: bool) {
        if self.cast.away(thing) {
            return;
        }
        let spectral = self.realm.player_plane() == Plane::Spectral;
        let boxed = self.touches.get(&thing).is_some_and(|touch| touch.boxed);
        let near = self.monsters.iter().filter(|(id, brain)| {
            brain.is_in(spectral) && !self.cast.away(**id) && !self.flights.contains_key(id) && !brain.held() && !brain.duty() && !brain.swims() && !brain.flies() && brain.is_ghost() != Some(true)
        });
        let near = near.filter_map(|(id, _)| Some((*id, self.live.get(*id).ok()?.position)));
        let near: Vec<_> = near.filter(|(_, at)| [was, now].iter().any(|solid| solid.is_near(*at, THING_REACH))).collect();
        for (id, at) in near {
            let top = was.ground_height(at[0], at[1], at[UP] + ON_TOP);
            if top.is_some_and(|top| (top - at[UP]).abs() <= ON_TOP) {
                self.ride_monster(id, at, now, ride, takes_along);
                continue;
            }
            let Some(brain) = self.monsters.get_mut(&id) else { continue };
            let body = brain.body(at);
            let before: Vec<_> = body.iter().map(|&(centre, radius)| (ride.place(centre), radius)).collect();
            let Some(bump) = now.bumped(&before, &body) else { continue };
            if boxed && bump.by[UP] < -CRUSHES && !brain.setup.spectral && brain.setup.model_flags & TOUGH == 0 {
                brain.perish(CRUSHED);
            } else if bump.by[..2] != [0; 2] {
                self.shove_monster(id, at, [bump.by[0], bump.by[1]]);
            }
        }
    }

    /// One that stands on a thing goes up and down with it, or all the way when it
    /// `takes_along`. Where there is nothing under it any more it falls.
    fn ride_monster(&mut self, id: LiveId, at: [i32; 3], now: &CollisionMesh, ride: &Ride, takes_along: bool) {
        let mut to = at;
        if takes_along {
            to = ride.place(at);
            if let Some(brain) = self.monsters.get_mut(&id) {
                brain.face(brain.facing() + ride.yaw());
            }
        } else if let Some(top) = now.ground_height(at[0], at[1], at[UP] + super::MONSTER_STEP_HEIGHT).filter(|top| *top >= at[UP] - super::MONSTER_STEP_HEIGHT) {
            to[UP] = top;
        } else {
            self.flights.insert(id, Flight::hop(0, 0));
        }
        let around = Around { beyond: self.grounds.get(&id).map(|ground| &ground.mesh), things: &[] };
        to[UP] = over_floor(self.world.monster_walls(), around, to);
        if let Ok(object) = self.live.get_mut(id) {
            object.position = to;
        }
    }
}

/// The solid things near a place, for who walks there.
pub(super) fn things_near<'a>(solids: impl Iterator<Item = (&'a LiveId, &'a Arc<CollisionMesh>)>, away: impl Fn(LiveId) -> bool, at: [i32; 3]) -> Vec<&'a CollisionMesh> {
    solids.filter(|(id, solid)| solid.is_near(at, THING_REACH) && !away(**id)).map(|(_, solid)| solid.as_ref()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::frame::tests::{attack_run, floor_mesh};
    use crate::engine::monster_hurt::tests::wounded;
    use crate::engine::movers::solid;
    use crate::engine::world::World;

    /// A box of 400 each way that stands at `at`.
    fn box_at(at: [i32; 3], yaw: i16) -> Arc<CollisionMesh> {
        Arc::new(solid(&crate::object::box_triangles([-200, -200, 0], [200, 200, 400]).into(), at, [0, 0, yaw]))
    }

    fn goes(from: [i32; 3], to: [i32; 3], yaw: i16) -> ([Arc<CollisionMesh>; 2], Ride) {
        ([box_at(from, 0), box_at(to, yaw)], Ride::new((from, [0; 3]), (to, [0, 0, yaw])))
    }

    #[test]
    fn what_moves_puts_him_out_of_it() {
        let pushed = |from: [i32; 3], to: [i32; 3]| {
            let mut frame = attack_run(None, 1000, 30).1;
            frame.player_facing = Some(0);
            frame.player_posture = crate::engine::frame::posture::Posture::still([([0, 0, 300], 100); 2]);
            let at = frame.player_position().expect("he");
            let ([_, now], ride) = goes([0, 1, 2].map(|axis| at[axis] + from[axis]), [0, 1, 2].map(|axis| at[axis] + to[axis]), 0);
            frame.push_player(&now, &ride);
            let there = frame.player_position().expect("he");
            [0, 1, 2].map(|axis| there[axis] - at[axis])
        };
        let near = pushed([400, 0, 0], [250, 0, 0]);
        assert!(near[0] < -20 && near[1..] == [0, 0], "{near:?}");
        // As fast as it may be, he does not end up behind it.
        let fast = pushed([500, 0, 0], [150, 0, 0]);
        assert!(fast[0] <= near[0] - 90, "{fast:?}");
        assert_eq!(pushed([250, 0, 0], [500, 0, 0]), [0; 3], "it goes away from him");
    }

    fn with_monster(at: [i16; 3], flags: u32) -> (FrameState, LiveId, LiveId) {
        let mut frame = FrameState::without_player(World { collision: floor_mesh(&[(0, -5000, 5000, -5000, 5000)]), ..World::default() });
        frame.queue_spawn_monster("skinner", None, at, [0; 3], None, Some(wounded(flags).setup.clone()));
        frame.queue_spawn_with_class("box", None, [0; 3], None);
        frame.furnish_touch(crate::engine::touch::Touch { boxed: true, ..Default::default() });
        frame.stage_post_frame_changes().expect("they appear");
        let id = *frame.monsters().next().expect("monster").0;
        frame.monsters.get_mut(&id).expect("brain").switch(2);
        let thing = *frame.touches.keys().find(|thing| **thing != id).expect("box");
        (frame, id, thing)
    }

    #[test]
    fn a_monster_rides_it_or_gives_way() {
        let after = |at: [i16; 3], ([was, now], ride): ([Arc<CollisionMesh>; 2], Ride), along: bool| {
            let (mut frame, id, thing) = with_monster(at, 0);
            frame.move_monsters(thing, [&was, &now], &ride, along);
            (frame.live.get(id).expect("live").position, frame.flights.contains_key(&id))
        };
        let turns = || goes([0; 3], [0, 0, 30], 1024);
        assert_eq!(after([100, 0, 400], turns(), true), ([0, 100, 430], false));
        assert_eq!(after([100, 0, 400], turns(), false), ([100, 0, 430], false), "it turns under its feet");
        assert!(after([150, 0, 400], goes([0; 3], [-400, 0, 0], 0), false).1, "nothing is under it any more");
        let (at, falls) = after([400, 0, 0], goes([0; 3], [150, 0, 0], 0), false);
        // A little aside too, where the two halves of the side meet.
        assert!(at[0] >= 449 && at[1].abs() < 10 && at[2] == 0 && !falls, "{at:?}");
        assert_eq!(after([900, 0, 0], goes([0; 3], [150, 0, 0], 0), false).0, [900, 0, 0]);
    }

    #[test]
    fn a_box_that_comes_down_on_a_monster_kills_it() {
        let dies = |height: i32, flags: u32| {
            let (mut frame, id, thing) = with_monster([0; 3], flags);
            let ([was, now], ride) = goes([0, 0, 500], [0, 0, height], 0);
            frame.move_monsters(thing, [&was, &now], &ride, false);
            frame.monsters[&id].defeated()
        };
        // The top of its body is 400 over the floor.
        assert_eq!([420, 360, 340].map(|height| dies(height, 0)), [false, false, true]);
        assert!(!dies(340, 4), "not this kind");
    }

    #[test]
    fn a_monster_does_not_walk_into_things_but_over_them() {
        let brain = wounded(0);
        let floor = floor_mesh(&[(0, -5000, 5000, -5000, 5000)]);
        let wall = box_at([400, 0, 0], 0);
        let things = [wall.as_ref()];
        let around = Around { beyond: None, things: &things };
        let from = [60, 0, 0];
        let to = super::super::body_step(&floor, around, &brain, &brain.body(from), from, [80, 0]);
        assert!(to[0] <= 101 && to[2] == 0, "{to:?}");
        let low = box_at([400, 0, -330], 0);
        let to = super::super::floor_at(&floor, Around { beyond: None, things: &[low.as_ref()] }, [300, 0, 0], 100);
        assert_eq!(to, Some(70));
    }
}
