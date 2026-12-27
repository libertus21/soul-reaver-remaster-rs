//! The green lights that wind in to Raziel while he sucks souls in
//! (`docs/notes/particles.md` §21).
//!
//! Only the picture has them, like the other particles (`flames.rs`).

use std::f64::consts::TAU;

use crate::engine::flames::ONE;

/// The bone of his that they wind around.
pub const BONE: usize = 0x10;
/// How often they may come, in frames, and how many times it is tried then: each
/// section of his body has a try.
const EVERY: u64 = 4;
const TRIES: usize = 3;
/// A try works for this many of 256.
const WORKS: u32 = 0x41;

const SIZE: i32 = 25;
const COLOUR: [i32; 3] = [0x60, 0xFF, 0x60];
/// What a light loses of its size in a frame. It gains as much light.
const SHRINKS: i32 = 0x90;
/// Nearer than this to the bone it is gone.
const NEAREST: i32 = 0x20;
/// How fast it goes to the height of the bone.
const LEVELS: i32 = 0x40;

/// One light. Angles are of 4096.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Light {
    at: [i32; 3],
    was: [i32; 3],
    angle: i32,
    turn: i32,
    /// How far it is from the bone, and how much nearer it comes in a frame.
    far: i32,
    nears: i32,
    /// How far over or under the bone it starts, and the angle that takes it there.
    high: i32,
    level: i32,
    scale: i32,
}

/// The lights of one unit.
#[derive(Debug, Default)]
pub struct Swirl(Vec<Light>);

impl Light {
    /// It ends up on the side to which he looks, `facing`.
    fn start(facing: i32, mut roll: impl FnMut() -> u32) -> Self {
        let mut below = |most: u32| (roll() % most) as i32;
        let (high, far, way) = (below(0x140) - 0xA0, below(0x40) + 0x140, below(0x380) + 0x80);
        let way = if below(2) == 1 { -way } else { way };
        Self { at: [0; 3], was: [0; 3], angle: facing - way, turn: way / 16, far, nears: far / 16, high, level: 0, scale: ONE }
    }

    /// One frame around the bone, which is at `middle`; `false` once it is gone.
    fn step(&mut self, middle: [i32; 3]) -> bool {
        if self.far < NEAREST {
            return false;
        }
        let part = |angle: i32, far: i32| (f64::from(angle & 0xFFF) / 4096.0 * TAU).cos() * f64::from(far);
        self.was = self.at;
        self.angle += self.turn;
        let off = [part(self.angle, self.far), part(self.angle - 0x400, self.far), part(self.level, self.high)];
        self.at = [0, 1, 2].map(|axis| middle[axis] + off[axis] as i32);
        self.far -= self.nears;
        self.level += LEVELS;
        self.scale -= SHRINKS;
        true
    }
}

impl Swirl {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Frame `frame`. `middle` is where his bone is, and `facing` where he looks
    /// while he sucks.
    pub fn step(&mut self, frame: u64, middle: Option<[i32; 3]>, facing: Option<i64>, mut roll: impl FnMut() -> u32) {
        let Some(middle) = middle else { return self.clear() };
        self.0.retain_mut(|light| light.step(middle));
        let Some(facing) = facing.filter(|_| frame.is_multiple_of(EVERY)) else { return };
        for _ in 0..TRIES {
            if roll() & 0xFF < WORKS {
                let mut light = Light::start(facing as i32, &mut roll);
                light.step(middle);
                light.was = light.at;
                self.0.push(light);
            }
        }
    }

    /// Where they are at the picture of `tick`, half of their side and their
    /// colour; two ticks make a frame.
    pub fn shown(&self, tick: u64) -> impl Iterator<Item = ([f32; 3], f32, [u8; 3])> + '_ {
        let way = if tick.is_multiple_of(2) { 0.5 } else { 1.0 };
        self.0.iter().map(move |light| {
            let at = [0, 1, 2].map(|axis| light.was[axis] as f32 + (light.at[axis] - light.was[axis]) as f32 * way);
            (at, ((SIZE + 1) * light.scale >> 12) as f32, COLOUR.map(|part| (part * (ONE - light.scale) >> 12) as u8))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_winds_in_and_brightens() {
        let mut light = Light::start(0x400, || 0x30);
        assert_eq!((light.far, light.high, light.angle, light.turn), (0x170, -0x70, 0x400 - 0xB0, 11));
        light.scale = ONE;
        let (mut frames, mut far) = (0, i32::MAX);
        while light.step([1000, 0, 500]) {
            let gap = (light.at[0] - 1000).abs().max(light.at[1].abs());
            assert!(gap < far, "it comes nearer: {gap} after {far}");
            (frames, far) = (frames + 1, gap);
        }
        assert_eq!(frames, 15);
        assert!(light.at[1] > 0 && (light.at[0] - 1000).abs() < 8, "before him: {:?}", light.at);
        assert!((475..500).contains(&light.at[2]), "near the height of the bone: {}", light.at[2]);
        let (_, half, colour) = Swirl(vec![light]).shown(1).next().unwrap();
        assert_eq!((half, colour), (12.0, [50, 134, 50]));
    }

    #[test]
    fn they_come_only_while_he_sucks() {
        let mut swirl = Swirl::default();
        (0..8).for_each(|frame| swirl.step(frame, Some([0; 3]), None, || 0));
        assert!(swirl.0.is_empty());
        (0..8).for_each(|frame| swirl.step(frame, Some([0; 3]), Some(0), || 0));
        assert_eq!(swirl.0.len(), 2 * TRIES, "in two frames of eight");
        (8..32).for_each(|frame| swirl.step(frame, Some([0; 3]), None, || 0));
        assert!(swirl.0.is_empty(), "those that were out wind in");
        swirl.step(0, Some([0; 3]), Some(0), || WORKS);
        assert!(swirl.0.is_empty(), "chance was against it");
    }
}
