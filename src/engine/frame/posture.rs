//! Where the clip of Raziel's legs has his body: his collision spheres hang from
//! bone 1, so blows and the bodies of the monsters meet him where he is drawn
//! (`docs/notes/monster-combat.md` §8f).

use super::{FALL_CLIP, FrameState, IDLE_CLIP, PlayerClip};
use crate::engine::perception;

/// The two spheres of his body, in the model's frame or in the world.
pub type Spheres = [([i32; 3], i32); 2];

/// Time units of a clip in one tick, and in a 1/30 s frame of its blend.
const TICK: u64 = 50;
const FRAME: u64 = 100;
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
