//! Raziel's head, which follows what a scene makes him look at
//! (`docs/notes/live-scenes.md`). It only changes the pose that is drawn.

use crate::engine::actors::slerp_pose;
use crate::pose::{self, Mat3, PoseMatrix, SlotPose};

/// The bone of his head.
pub const HEAD: usize = 17;
/// He sees this far, and this much to each side, up and down, 4096 per turn.
const SIGHT: f32 = 3200.0;
const CONE: f32 = 967.0;
/// How far his neck turns: to a side or down, and up.
const NECK: f32 = 512.0;
const NECK_UP: f32 = 658.0;
/// Each frame the head goes this part of the way, and it comes back in so many.
const STEP: f32 = 1.0 / 3.0;
const BACK: u32 = 9;
/// A frame of the original, in ticks.
const TICKS: u64 = 2;
/// The most frames caught up at once.
const CATCH_UP: u64 = 10;

/// What a script makes Raziel look at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Gaze {
    #[default]
    Free,
    At([i32; 3]),
    /// His head stays as it is until the scene gives him back.
    Kept,
}

#[derive(Debug, Default)]
pub struct Head {
    /// Where the head points in the world, while it is not where his clip has it.
    shown: Option<SlotPose>,
    /// Frames since it goes back.
    back: Option<u32>,
    tick: u64,
}

fn rotation_of(pose: &SlotPose) -> Mat3 {
    [0, 3, 6].map(|row| [pose[row], pose[row + 1], pose[row + 2]])
}

fn with_rotation(pose: &SlotPose, turn: Mat3) -> SlotPose {
    let mut pose = *pose;
    turn.iter().flatten().zip(&mut pose).for_each(|(from, to)| *to = *from);
    pose
}

fn turned(turn: Mat3, point: [f32; 3]) -> [f32; 3] {
    turn.map(|row| row[0] * point[0] + row[1] * point[1] + row[2] * point[2])
}

fn transposed(turn: Mat3) -> Mat3 {
    [0, 1, 2].map(|row| [0, 1, 2].map(|col| turn[col][row]))
}

/// The bone of his chest.
pub const CHEST: usize = 14;

/// The bones that bend when he looks around by hand, and how much of it each
/// one takes. When he aims, his chest takes it all.
pub fn bends(aims: bool) -> &'static [(usize, f32)] {
    if aims { &[(CHEST, 1.0)] } else { &[(CHEST, 0.5), (16, 0.3), (HEAD, 0.2)] }
}

/// How his whole body is turned, as he climbs or swims, beside where he faces.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tilt {
    /// Forward and to the left, 4096 per turn.
    pub lean: f32,
    pub aside: f32,
    /// His chest back, where the wall bends over his head.
    pub bend: f32,
    /// Ticks until he is upright again.
    left: u8,
}

impl Tilt {
    /// Three frames.
    const RIGHTS: u8 = 6;

    pub fn forward(lean: i64) -> Self {
        Self { lean: lean as f32, ..Self::default() }
    }

    /// On a wall. His chest goes a third of the way in each frame.
    pub fn holds(&mut self, lean: i64, bend: Option<i64>) {
        let part = 1.0 - (1.0 - STEP).powf(1.0 / TICKS as f32);
        let bend = bend.map_or(self.bend, |bend| self.bend + (bend as f32 - self.bend) * part);
        *self = Self { bend, ..Self::forward(lean) };
    }

    /// He leaves it, turned `aside` from where he faces now.
    pub fn leave(&mut self, aside: f32) {
        (self.aside, self.left) = (aside, Self::RIGHTS);
    }

    /// One tick back to how he stands.
    pub fn rights(&mut self) {
        if self.left > 0 {
            self.left -= 1;
            let part = f32::from(self.left) / f32::from(self.left + 1);
            [&mut self.lean, &mut self.aside, &mut self.bend].into_iter().for_each(|angle| *angle *= part);
        }
    }
}

/// Bend one bone of a pose to the left and up. `bones` is where the pose puts
/// them, as he stands.
pub fn bend(bones: &[PoseMatrix], [parent, bone]: [usize; 2], [left, up]: [f32; 2], poses: &mut [SlotPose]) {
    let (Some(from), Some(parent), Some(slot)) = (bones.get(bone), bones.get(parent), poses.get_mut(bone)) else { return };
    let turned = pose::mat3_mul(pose::rotation_from_binary_angles(-up, 0.0, left), from.rotation);
    *slot = with_rotation(slot, pose::mat3_mul(transposed(parent.rotation), turned));
}

/// Turn one bone of a pose, and all that hangs from it, about the axes of the
/// body. The root has no parent.
pub fn turn_about(bones: &[PoseMatrix], parent: Option<usize>, bone: usize, [x, y, z]: [f32; 3], poses: &mut [SlotPose]) {
    let (Some(from), Some(slot)) = (bones.get(bone), poses.get_mut(bone)) else { return };
    let turned = pose::mat3_mul(pose::rotation_from_binary_angles(x, y, z), from.rotation);
    let parent = parent.and_then(|parent| bones.get(parent)).map(|parent| transposed(parent.rotation));
    *slot = with_rotation(slot, parent.map_or(turned, |parent| pose::mat3_mul(parent, turned)));
}

fn angle(y: f32, x: f32) -> f32 {
    pose::binary_angle_from_radians(y.atan2(x))
}

/// Whether something at `there`, as he stands, is in his sight. He looks along `-Y`.
fn sees([x, y, z]: [f32; 3]) -> bool {
    let flat = x.hypot(y);
    flat.hypot(z) < SIGHT && angle(x.abs(), -y) < CONE && angle(z.abs(), flat) < CONE
}

/// How the head at `head` turns to look at `there`, as far as the neck lets it.
fn look(head: [f32; 3], there: [f32; 3]) -> Mat3 {
    let [x, y, z] = [0, 1, 2].map(|axis| there[axis] - head[axis]);
    let side = angle(x, -y).clamp(-NECK, NECK);
    let up = angle(z, x.hypot(y)).clamp(-NECK, NECK_UP);
    pose::rotation_from_binary_angles(-up, 0.0, side)
}

impl Head {
    /// Turn the head of a pose. `at` and `yaw` are his place and the way he
    /// is drawn, and `bones` where the pose puts each bone, before that yaw.
    pub fn turn(&mut self, gaze: Gaze, tick: u64, at: [i32; 3], yaw: f32, parent: usize, bones: &[PoseMatrix], poses: &mut [SlotPose]) {
        let frames = (tick / TICKS).saturating_sub(self.tick / TICKS).min(CATCH_UP);
        self.tick = tick;
        let (Some(bone), Some(neck), Some(slot)) = (bones.get(HEAD), bones.get(parent), poses.get_mut(HEAD)) else { return };
        let stand = pose::rotation_from_binary_angles(0.0, 0.0, yaw);
        let clip = with_rotation(slot, pose::mat3_mul(stand, bone.rotation));
        let there = match gaze {
            Gaze::At(there) => Some(turned(transposed(stand), [0, 1, 2].map(|axis| (there[axis] - at[axis]) as f32))),
            _ => None,
        };
        if let Some(there) = there.filter(|there| sees(*there)) {
            let aim = with_rotation(slot, pose::mat3_mul(stand, look(bone.translation, there)));
            let from = self.shown.unwrap_or(clip);
            self.shown = Some((0..frames).fold(from, |shown, _| slerp_pose(&shown, &aim, STEP)));
            self.back = None;
        } else if gaze != Gaze::Kept && self.shown.is_some() {
            let back = self.back.map_or(0, |back| back + frames as u32);
            self.back = Some(back);
            if back >= BACK {
                (self.shown, self.back) = (None, None);
            }
        }
        let Some(shown) = self.shown else { return };
        let shown = self.back.map_or(shown, |back| slerp_pose(&shown, &clip, back as f32 / BACK as f32));
        let neck = pose::mat3_mul(stand, neck.rotation);
        *slot = with_rotation(slot, pose::mat3_mul(transposed(neck), rotation_of(&shown)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STILL: SlotPose = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0];

    /// Where the head looks, in the world, after `frames` more.
    fn after(head: &mut Head, gaze: Gaze, yaw: f32, frames: u64) -> [f32; 3] {
        let neck = PoseMatrix { rotation: pose::rotation_from_binary_angles(0.0, 0.0, 300.0), ..PoseMatrix::identity() };
        let bones = vec![neck; HEAD + 1];
        let mut poses = vec![STILL; HEAD + 1];
        let tick = head.tick + frames * TICKS;
        head.turn(gaze, tick, [100, 0, 0], yaw, 0, &bones, &mut poses);
        let stand = pose::rotation_from_binary_angles(0.0, 0.0, yaw);
        let world = pose::mat3_mul(pose::mat3_mul(stand, neck.rotation), rotation_of(&poses[HEAD]));
        turned(world, [0.0, -1.0, 0.0])
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02)
    }

    #[test]
    fn the_head_goes_to_what_he_looks_at_and_comes_back() {
        let mut head = Head::default();
        let ahead = Gaze::At([100 + 500, -1000, 500]);
        let long = 1500f32.sqrt() * 1000f32.sqrt();
        let aim = [500.0 / long, -1000.0 / long, 500.0 / long];
        assert!(!close(after(&mut head, ahead, 0.0, 1), aim), "not at once");
        assert!(close(after(&mut head, ahead, 0.0, 10), aim), "he looks along -Y, and up");
        assert!(close(after(&mut head, Gaze::Kept, 0.0, 30), aim), "it stays");
        after(&mut head, Gaze::Free, 0.0, 1);
        after(&mut head, Gaze::Free, 0.0, BACK.into());
        assert!(head.shown.is_none(), "back to his clip");
    }

    #[test]
    fn a_bone_bends_to_his_left_and_up_whatever_it_hangs_from() {
        let turned_by = |angle| PoseMatrix { rotation: pose::rotation_from_binary_angles(0.0, 0.0, angle), ..PoseMatrix::identity() };
        // It looks ahead, though what it hangs from is turned.
        let mut poses = [STILL; 2];
        poses[1] = with_rotation(&STILL, transposed(turned_by(300.0).rotation));
        bend(&[turned_by(300.0), PoseMatrix::identity()], [0, 1], [512.0, 0.0], &mut poses);
        let ahead = |poses: &[SlotPose; 2]| turned(pose::mat3_mul(turned_by(300.0).rotation, rotation_of(&poses[1])), [0.0, -1.0, 0.0]);
        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert!(close(ahead(&poses), [half, -half, 0.0]), "{:?}", ahead(&poses));
        bend(&[turned_by(300.0), PoseMatrix::identity()], [0, 1], [0.0, 512.0], &mut poses);
        assert!(close(ahead(&poses), [0.0, -half, half]), "{:?}", ahead(&poses));
    }

    #[test]
    fn the_neck_has_a_limit_and_he_does_not_see_behind() {
        let mut head = Head::default();
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let side = Gaze::At([1100, -100, 0]);
        after(&mut head, side, 0.0, 10);
        assert!(close(after(&mut head, side, 0.0, 10), [half, -half, 0.0]), "an eighth of a turn at most");
        // Turned half a turn, he has it behind.
        after(&mut head, side, 2048.0, 1);
        after(&mut head, side, 2048.0, 10);
        assert!(head.shown.is_none());
        after(&mut head, Gaze::At([100, -4000, 0]), 0.0, 5);
        assert!(head.shown.is_none(), "too far away");
    }
}
