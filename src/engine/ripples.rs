//! What the water shows around who is in it: the light on its surface, the
//! drops and the bubbles (`docs/notes/water.md` §6).
//!
//! Only the picture has them, like the other particles (`flames.rs`).

use crate::engine::flames::ONE;

/// The object with their pictures.
pub const OBJECT: &str = "waterfx";
/// Its models: the ring that a bubble leaves, the light under who stands in the
/// water, and the bubble.
pub const RING: usize = 0;
pub const RIPPLE: usize = 1;
pub const BUBBLE: usize = 2;
/// How many pictures the bubble has.
pub const BUBBLES: u32 = 3;

/// The drops of a splash: how many, how far from the middle they start, their
/// size, life and light, and how they fly up and fall.
pub const DROPS: usize = 8;
const DROPS_REACH: f64 = 32.0;
pub const DROP_SIZE: i32 = 0x18;
pub const DROP_LIVES: i32 = 20;
pub const DROP_COLOUR: [u8; 3] = [0x40; 3];
const DROP_UP: i32 = 0x12;
pub const DROP_FALLS: [i32; 3] = [0, 0, -2];

/// Half of the side of the light under who stands in the water, how long it
/// lasts, and what is left of it after each frame.
const RIPPLE_HALF: f32 = 119.5;
const RIPPLE_LIVES: i32 = 8;
const RIPPLE_LEFT: f32 = 7.0 / 8.0;
/// Half of the side of a bubble's ring at first, how much it grows in a frame,
/// and for how many.
const RING_GROWS: i32 = 8;
const RING_LIVES: i32 = 16;
/// 128 leaves the picture as it is.
const PLAIN: u8 = 0x80;

/// A bubble: half of its side, how long it goes sideways, the least it may be,
/// and what it has to be to leave a ring.
const BUBBLE_SIZE: i32 = 12;
const SIDEWAYS: i32 = 5;
const LEAST: i32 = 0x80;
const LEAVES_RING: i32 = 0x800;

/// Where a drop starts from the middle of the splash and its speed.
pub fn drop(chance: [u32; 2]) -> ([i32; 3], [i32; 3]) {
    let turn = f64::from(chance[0] & 0xFFF) / 4096.0 * std::f64::consts::TAU;
    let speed = f64::from((chance[1] & 3) + 11);
    let way = |far: f64| [(far * turn.sin()) as i32, (far * turn.cos()) as i32];
    let ([x, y], [across, along]) = (way(DROPS_REACH), way(speed));
    ([x, y, 0], [across, along, DROP_UP])
}

/// A light that lies on the water.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Round {
    at: [i32; 3],
    /// It is the ring of a bubble.
    ring: bool,
    age: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bubble {
    at: [i32; 3],
    was: [i32; 3],
    speed: [i32; 3],
    /// What it gains on its way up, and the most it reaches.
    gain: i32,
    most: i32,
    scale: i32,
    shrinks: i32,
    age: i32,
    picture: usize,
}

/// One of them in the picture: its model and picture, where, how big, how much
/// light, and whether it lies on the water.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub model: usize,
    pub picture: usize,
    pub at: [f32; 3],
    pub half: f32,
    pub light: u8,
    pub flat: bool,
}

/// The lights and bubbles of one unit.
#[derive(Debug, Default)]
pub struct Ripples {
    rounds: Vec<Round>,
    bubbles: Vec<Bubble>,
}

impl Ripples {
    pub fn clear(&mut self) {
        self.rounds.clear();
        self.bubbles.clear();
    }

    /// The light under who stands in the water at `at`.
    pub fn stand(&mut self, at: [i32; 3]) {
        self.rounds.push(Round { at, ring: false, age: 0 });
    }

    /// Two bubbles from a bone that went from `was` to `now` in a frame: one from
    /// where it was, one halfway. Those that rise get faster; the others go with
    /// the bone.
    pub fn breathe(&mut self, was: [i32; 3], now: [i32; 3], rises: bool, mut roll: impl FnMut() -> u32) {
        for half in 0..2 {
            let at = [0, 1, 2].map(|axis| (now[axis] - was[axis]) * half / 2 + was[axis]);
            let mut chance = |below: u32| (roll() % below) as i32;
            let [x, y] = [0, 1].map(|axis| at[axis] - was[axis] - 10 + chance(20));
            let (up, gain) = if rises { (6 + chance(20), 1 + chance(4)) } else { ((at[2] - was[2] + chance(10)).max(1), 0) };
            let scale = if rises { 0x1000 + chance(0x800) } else { 0xC00 + chance(0x100) };
            self.bubbles.push(Bubble {
                at,
                was: at,
                speed: [x, y, up],
                gain,
                most: 0x18 + chance(0x18),
                scale,
                shrinks: 0x20 + chance(0x10),
                age: 0,
                picture: chance(BUBBLES) as usize,
            });
        }
    }

    /// One frame, with the surface at `water`.
    pub fn step(&mut self, water: i32) {
        self.rounds.retain_mut(|round| {
            round.age += 1;
            round.age < if round.ring { RING_LIVES } else { RIPPLE_LIVES }
        });
        let rounds = &mut self.rounds;
        self.bubbles.retain_mut(|bubble| {
            let there = bubble.step(water);
            if !there && bubble.at[2] > water && bubble.scale > LEAVES_RING {
                rounds.push(Round { at: bubble.at, ring: true, age: 0 });
            }
            there
        });
    }

    /// How they are at the picture of `tick`; two ticks make a frame.
    pub fn shown(&self, tick: u64) -> impl Iterator<Item = Shown> + '_ {
        let way = if tick.is_multiple_of(2) { 0.5 } else { 1.0 };
        let rounds = self.rounds.iter().map(|round| {
            let (model, half, light) = match round.ring {
                true => (RING, (RING_GROWS * (round.age + 1)) as f32, 0xFF - 0xFF * round.age / RING_LIVES),
                false => (RIPPLE, RIPPLE_HALF * RIPPLE_LEFT.powi(round.age), PLAIN.into()),
            };
            Shown { model, picture: 0, at: round.at.map(|side| side as f32), half, light: light as u8, flat: true }
        });
        let bubbles = self.bubbles.iter().map(move |bubble| Shown {
            model: BUBBLE,
            picture: bubble.picture,
            at: [0, 1, 2].map(|axis| bubble.was[axis] as f32 + (bubble.at[axis] - bubble.was[axis]) as f32 * way),
            half: ((BUBBLE_SIZE + 1) * bubble.scale / ONE) as f32,
            light: PLAIN,
            flat: false,
        });
        rounds.chain(bubbles)
    }
}

impl Bubble {
    /// One frame; `false` once it is gone.
    fn step(&mut self, water: i32) -> bool {
        self.was = self.at;
        if self.speed[2] < self.most {
            self.speed[2] += self.gain;
        }
        if self.age < SIDEWAYS {
            self.at[0] += self.speed[0];
            self.at[1] += self.speed[1];
        }
        self.at[2] += self.speed[2];
        self.age += 1;
        self.scale -= self.shrinks;
        self.scale >= LEAST && self.at[2] <= water
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bubble_rises_and_leaves_a_ring_on_the_surface() {
        let mut ripples = Ripples::default();
        ripples.breathe([0; 3], [40, 0, 0], true, || 7);
        assert_eq!(ripples.bubbles.iter().map(|bubble| bubble.at[0]).collect::<Vec<_>>(), [0, 20], "where it was and halfway");
        let mut frames = 0;
        while !ripples.bubbles.is_empty() {
            ripples.step(100);
            frames += 1;
            assert!(frames < 60, "it never gets there");
        }
        let rings: Vec<_> = ripples.shown(1).collect();
        assert_eq!(rings.len(), 2);
        assert!(rings.iter().all(|ring| (ring.model, ring.flat, ring.light) == (RING, true, 0xFF) && ring.at[2] > 100.0), "{rings:?}");
        for _ in 0..RING_LIVES {
            ripples.step(100);
        }
        assert_eq!(ripples.shown(1).count(), 0);
    }

    #[test]
    fn a_small_bubble_is_gone_before_the_surface() {
        let mut ripples = Ripples::default();
        ripples.breathe([0; 3], [0; 3], false, || 0);
        (0..200).for_each(|_| ripples.step(100_000));
        assert_eq!(ripples.shown(1).count(), 0, "no bubble and no ring");
    }

    #[test]
    fn the_light_under_him_closes_in_eight_frames() {
        let mut ripples = Ripples::default();
        ripples.stand([1, 2, 3]);
        let mut last = f32::MAX;
        for _ in 0..RIPPLE_LIVES {
            let half = ripples.shown(1).next().expect("still there").half;
            assert!(half < last);
            last = half;
            ripples.step(3);
        }
        assert_eq!(ripples.shown(1).count(), 0);
    }

    #[test]
    fn the_drops_fly_out_and_up() {
        for chance in [0, 0x400, 0x800, 0xC00] {
            let (at, speed) = drop([chance, 3]);
            assert_eq!(at.map(i32::abs).iter().sum::<i32>(), 32, "{at:?}");
            assert_eq!((speed[0].abs() + speed[1].abs(), speed[2]), (14, 0x12));
            assert!(at[0] * speed[0] + at[1] * speed[1] > 0, "away from the middle");
        }
    }
}
