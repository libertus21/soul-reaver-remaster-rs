//! Where the clip of Raziel's legs has his body: his collision spheres hang from
//! bone 1, so blows and the bodies of the monsters meet him where he is drawn
//! (`docs/notes/monster-combat.md` §8f).

use super::{FALL_CLIP, FrameState, IDLE_CLIP, PlayerClip};
use crate::engine::collision::CollisionMesh;
use crate::engine::movers::Ride;
use crate::engine::perception;

/// The two spheres of his body, in the model's frame or in the world.
pub type Spheres = [([i32; 3], i32); 2];

/// Time units of a clip in one tick, and in a 1/30 s frame of its blend.
const TICK: u64 = 50;
const FRAME: u64 = 100;
/// Ours: he steps over what is this high, and this wide are his feet for walls that are
/// nearly slopes (`docs/notes/player-physics.md` section 7).
const FEET: (i32, i32) = (212, 108);
/// How often the walls around him are asked in a step.
const PASSES: usize = 4;
/// Interpolation frames into standing.
const IDLE_BLEND: u8 = 3;

/// What his legs play, and what that makes of his body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Posture {
    /// Clip and serial: with either of them new, it begins again.
    playing: Option<(usize, u64)>,
    clock: u64,
    /// Where the clip before left him, and the time it takes to leave that.
    from: Option<(Spheres, u64)>,
    leave: u8,
    shown: Option<Spheres>,
    /// Where his body was around his feet in the tick before.
    was: Option<Spheres>,
}

impl FrameState {
    /// The clip of his legs: a clip of the torso alone leaves them to what they do.
    fn legs_clip(&self) -> PlayerClip {
        match self.player_clip() {
            Some(clip) if !clip.torso => PlayerClip { clip: clip.sections.map_or(clip.clip, |[legs, ..]| legs), ..clip },
            _ if !self.player_grounded => FALL_CLIP,
            _ => PlayerClip::looped(IDLE_CLIP, IDLE_BLEND),
        }
    }

    /// One tick of that clip, at the pace that the window draws it.
    pub(super) fn tick_posture(&mut self) {
        let clip = self.legs_clip();
        let mut posture = self.player_posture;
        posture.was = self.body_now([0; 3]);
        if posture.playing == Some((clip.clip, clip.serial)) {
            posture.clock += TICK;
        } else {
            let frames = if posture.leave != 0 { posture.leave } else { clip.interp_frames };
            posture.from = posture.shown.filter(|_| frames > 0).map(|from| (from, u64::from(frames) * FRAME));
            (posture.playing, posture.clock, posture.leave) = (Some((clip.clip, clip.serial)), 0, clip.leave_frames);
        }
        let gone = clip.paced.map_or(posture.clock, |paced| paced.clock);
        let blend = posture.from.map_or(0, |(_, blend)| blend);
        let time = clip.paced.map_or(0, |paced| u64::from(paced.first)) + gone.saturating_sub(blend);
        let body = self.player_moves.bodies.get(clip.clip).and_then(|body| body.at(time, clip.looping));
        posture.shown = match (body, posture.from) {
            (Some(body), Some((from, blend))) if gone < blend => Some(between(&from, &body, gone, blend)),
            _ => body,
        };
        self.player_posture = posture;
    }

    /// The spheres of his body as his clip poses them, `position` being his place.
    pub(super) fn body_now(&self, position: [i32; 3]) -> Option<Spheres> {
        let body = self.player_posture.shown?;
        let facing = self.body_facing().unwrap_or(1024) + 0x400;
        Some(body.map(|(centre, radius)| (perception::body_point(position, centre, facing), radius)))
    }

    /// How far his body reaches over his feet: what the ceilings stop.
    pub(super) fn top(&self) -> i32 {
        let body = self.player_posture.shown;
        body.map_or(self.player_body.to, |body| body.map(|(centre, radius)| centre[2] + radius).into_iter().max().unwrap_or_default())
    }

    /// Whether his clip or his turn moved his body around his feet.
    pub(super) fn sways(&self) -> bool {
        self.player_posture.was.is_some_and(|was| self.body_now([0; 3]).is_some_and(|now| now != was))
    }

    /// The spheres of things near `at` that he cannot go through.
    fn rounds_near(&self, at: [i32; 3]) -> impl Iterator<Item = ([i32; 3], i32)> + '_ {
        let things = self.touches.iter().filter(|(id, touch)| !touch.rounds.is_empty() && !self.cast.away(**id));
        let rounds = things.filter_map(|(id, touch)| Some((touch, self.live.get(*id).ok()?)));
        let rounds = rounds.flat_map(|(touch, object)| {
            let ride = Ride::new(([0; 3], [0; 3]), (object.position, object.rotation));
            touch.rounds.iter().map(move |&(centre, radius)| (ride.place(centre), radius))
        });
        rounds.filter(move |(centre, radius)| (0..2).all(|axis| (centre[axis] - at[axis]).abs() < radius + super::carries::THING_REACH))
    }

    /// Where a step takes him: what his spheres run into on the way, from where the clip
    /// had them before it, pushes him back; in the air also up or down. `None` when it is not known where they are.
    pub(super) fn body_swept(&self, walls: &CollisionMesh, before: [i32; 3], delta: [i32; 3]) -> Option<[i32; 3]> {
        let moved = |at: [i32; 3], by: [i32; 3]| -> [i32; 3] { std::array::from_fn(|axis| at[axis] + by[axis]) };
        let mut after = moved(before, delta);
        let mut now = self.body_now(after)?;
        // How far he fell since is part of the way.
        let (air, from) = (!self.player_grounded, moved(before, [0, 0, -self.player_fell]));
        let was = self.player_posture.was.map_or_else(|| self.body_now(from), |was| Some(was.map(|(at, radius)| (moved(from, at), radius))))?;
        let solids = self.solids.iter().filter(|(id, _)| !self.cast.away(**id)).map(|(_, solid)| solid.as_ref());
        let meshes: Vec<_> = [walls, &self.walls_beyond].into_iter().chain(solids).collect();
        // What one wall gives back may be in the way of another.
        for _ in 0..PASSES {
            let mut stopped = false;
            for mesh in &meshes {
                let bump = mesh.bumped_player(&was, &now, air);
                let by = bump.map_or([0; 3], |bump| [bump.by[0], bump.by[1], if air { bump.by[2] } else { 0 }]);
                // The original finds these with its search for the ground.
                let feet = |at| (moved(at, [0, 0, FEET.1 + 2]), FEET.1);
                let slope = mesh.bumped_feet(feet(from), feet(moved(after, by)), after[2] + FEET.0);
                let by = slope.map_or(by, |bump| moved(by, [bump.by[0], bump.by[1], 0]));
                if by == [0; 3] {
                    continue;
                }
                now = now.map(|(at, radius)| (moved(at, by), radius));
                (after, stopped) = (moved(after, by), true);
            }
            for (centre, wide) in self.rounds_near(after) {
                let Some(by) = out_of(&now, centre, wide) else { continue };
                now = now.map(|(at, radius)| (moved(at, by), radius));
                (after, stopped) = (moved(after, by), true);
            }
            if !stopped {
                return Some(after);
            }
        }
        // In a narrow corner they do not agree: he stays rather than go through one.
        Some(before)
    }
}

#[cfg(test)]
impl Posture {
    /// A body that stands like this and does not move.
    pub(super) fn still(body: Spheres) -> Self {
        Self { shown: Some(body), ..Self::default() }
    }
}

/// How far across a body has to go to be out of a sphere.
fn out_of(body: &Spheres, centre: [i32; 3], wide: i32) -> Option<[i32; 3]> {
    body.iter().find_map(|&(at, radius)| {
        let away = [0, 1, 2].map(|axis| f64::from(at[axis] - centre[axis]));
        let (far, reach) = (away.iter().map(|axis| axis * axis).sum::<f64>().sqrt(), f64::from(radius + wide));
        let out = |axis: usize| (away[axis] * (reach - far) / far).round() as i32;
        (far > 0.0 && far < reach).then(|| [out(0), out(1), 0]).filter(|by| *by != [0; 3])
    })
}

/// Part of the way from one pose of the body to another.
pub fn between(from: &Spheres, to: &Spheres, part: u64, whole: u64) -> Spheres {
    [0, 1].map(|index| {
        let ((from, _), (to, radius)) = (from[index], to[index]);
        ([0, 1, 2].map(|axis| from[axis] + (i64::from(to[axis] - from[axis]) * part as i64 / whole.max(1) as i64) as i32), radius)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::frame::tests::attack_run;
    use crate::player_moves::BodyKeys;

    #[test]
    fn a_wall_stops_his_body_where_his_clip_has_it() {
        let mut frame = attack_run(None, 1000, 2).1;
        // It looks along -x, with its foot at 0.
        let faces = [[0, 1, 2], [0, 2, 3]];
        let wall = CollisionMesh::from_room_triangles(&[[1000, -900, 0], [1000, -900, 900], [1000, 900, 900], [1000, 900, 0]], &faces);
        let posed = |x: i32| Some([([x, 0, 300], 100); 2]);
        frame.player_facing = Some(0);
        frame.player_grounded = true;
        let mut step = |was, now, from: i32, by: i32| {
            frame.player_posture = Posture { shown: was, ..Posture::default() };
            let was = frame.body_now([0; 3]);
            frame.player_posture = Posture { shown: now, was, ..Posture::default() };
            let lean = frame.body_now([0; 3]).expect("body")[0].0[0];
            (frame.body_swept(&wall, [from, 0, 0], [by, 0, 0]).expect("body")[0], lean)
        };
        assert_eq!(step(posed(0), posed(0), 700, 50).0, 750);
        assert_eq!(step(posed(0), posed(0), 880, 50).0, 900, "its radius away");
        // Leaning toward it or away from it moves him, or lets him nearer.
        let near = [100, -100].map(|y| [([0, y, 300], 100); 2]);
        let leans: Vec<_> = near.iter().map(|body| step(posed(0), Some(*body), 890, 0)).collect();
        assert!(leans.contains(&(890 - 90, 100)) && leans.contains(&(890, -100)), "{leans:?}");
    }

    #[test]
    fn his_body_goes_with_the_clip_of_his_legs() {
        let body = |x: i32| [([x, 0, 300], 100); 2];
        let mut frame = attack_run(None, 1000, 2).1;
        let mut moves = (*frame.player_moves).clone();
        moves.bodies = vec![BodyKeys::default(); 40];
        moves.bodies[IDLE_CLIP] = BodyKeys { keys: vec![body(0), body(100)], key_time: 100 };
        moves.bodies[FALL_CLIP.clip] = BodyKeys { keys: vec![body(400)], key_time: 100 };
        frame.player_moves = moves.into();
        (frame.player_posture, frame.player_swing, frame.player_grounded) = (Posture::default(), None, true);
        let mut steps = |frame: &mut FrameState, ticks: usize| -> Vec<i32> {
            (0..ticks).map(|_| {
                frame.tick_posture();
                frame.player_posture.shown.expect("body")[0].0[0]
            }).collect()
        };
        assert_eq!(steps(&mut frame, 6), [0, 50, 100, 50, 0, 50], "it repeats");
        frame.player_grounded = false;
        // Four frames of blend from where he was, and then the clip.
        assert_eq!(steps(&mut frame, 10), [50, 93, 137, 181, 225, 268, 312, 356, 400, 400]);
    }
}
