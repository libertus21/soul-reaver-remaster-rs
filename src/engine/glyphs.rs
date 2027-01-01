//! The powers of the glyphs: the ring he chooses one from, what he does to use
//! it, and the wave that goes out from him (`docs/notes/glyphs.md`).

use crate::engine::glows::Shape;
use crate::engine::frame::afar::Who;
use crate::engine::live::LiveId;
use crate::engine::monster_fight::Play;
use crate::engine::player_physics::TIME_MULT_PER_TICK;
use crate::engine::spells::{Place, Ring as Light};
use crate::player_moves::Gait;

/// The places of the ring, from 1 as in the original. The last is the shift
/// between the realms, which has no wave.
pub const FORCE: usize = 1;
pub const STONE: usize = 2;
pub const SOUND: usize = 3;
pub const WATER: usize = 4;
pub const FIRE: usize = 5;
pub const SUNLIGHT: usize = 6;
pub const SHIFT: usize = 7;

/// The ability bit of a power.
pub const fn ability(slot: usize) -> u32 {
    1 << (17 + slot)
}

/// What a power costs, how far its wave goes, and how it looks.
struct Power {
    cost: i64,
    size: i32,
    from: f32,
    /// Units per 1/30 s.
    speed: f32,
    /// The middle and the outer circle, from the inner one.
    widths: [f32; 2],
    heights: [f32; 3],
    /// How much taller it gets in every frame.
    swells: f32,
    colour: [u8; 3],
    flickers: bool,
}

const WIDE: [f32; 2] = [640.0, 832.0];
const TALL: [f32; 3] = [-512.0, 0.0, 512.0];

const fn plain(cost: i64, size: i32, colour: [u8; 3]) -> Power {
    Power { cost, size, from: 1.0, speed: 256.0, widths: WIDE, heights: TALL, swells: 0.0, colour, flickers: false }
}

const POWERS: [Power; 6] = [
    Power { speed: 512.0, widths: [-640.0, 0.0], heights: [-256.0, 256.0, 768.0], ..plain(1, 5120, [0xC0; 3]) },
    Power { from: 640.0, speed: 320.0, heights: [0.0; 3], ..plain(2, 6400, [0xA0; 3]) },
    Power { heights: [0.0, 64.0, 128.0], flickers: true, ..plain(4, 5120, [0xFF; 3]) },
    plain(6, 6400, [0, 0, 0xFF]),
    Power { swells: 60.0, ..plain(8, 5120, [0xFF, 0, 0]) },
    plain(10, 9600, [0xFF; 3]),
];

/// The light on what the water makes writhe, and on what the sun burns. The other
/// waves leave none.
pub const fn light_on(slot: usize) -> Option<[u8; 3]> {
    match slot {
        WATER => Some([0, 0, 0xFF]),
        SUNLIGHT => Some([0xFF; 3]),
        _ => None,
    }
}

/// The room for energy that the six glyphs give together.
pub const ENERGY_OF_ALL: i64 = 32;

pub fn cost(slot: usize) -> i64 {
    POWERS.get(slot.wrapping_sub(1)).map_or(0, |power| power.cost)
}

/// The wave of stone shakes the camera: frames, and percent.
pub const STONE_SHAKE: (i32, i32) = (60, 50);

/// The turn from one place of the ring to the next.
const APART: i64 = 0x249;
/// It turns and grows this much in a tick.
const TURNS: i64 = 0x20;
const GROWS: i64 = 0x100;
const FULL: i64 = 0x1000;
/// Nearer than this to its place, it can be turned on.
const SETTLED: i64 = 0x40;

/// The ring while it is open: the world stands still.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ring {
    pub slot: usize,
    /// How it is turned, where it turns to, and which way.
    pub turn: i64,
    aim: i64,
    way: i64,
    /// From 0 to `0x1000`.
    pub grown: i64,
}

const fn place(slot: usize) -> i64 {
    (slot as i64 - 1) * APART
}

impl Ring {
    pub fn open() -> Self {
        Self { slot: SHIFT, turn: place(SHIFT), aim: place(SHIFT), way: 1, grown: 0 }
    }

    pub fn tick(&mut self) {
        self.grown = (self.grown + GROWS).min(FULL);
        let left = ((self.aim - self.turn) * self.way).rem_euclid(FULL);
        self.turn = (self.turn + self.way * left.min(TURNS)).rem_euclid(FULL);
    }

    /// On to the next power that he has, forth (1) or back (-1). Returns whether
    /// it turns.
    pub fn go(&mut self, way: i64, has: impl Fn(usize) -> bool) -> bool {
        let off = (self.aim - self.turn).rem_euclid(FULL);
        if off.min(FULL - off) >= SETTLED {
            return false;
        }
        let was = self.slot;
        for _ in 0..SHIFT {
            self.slot = (self.slot as i64 - 1 + way).rem_euclid(SHIFT as i64) as usize + 1;
            if has(self.slot) {
                break;
            }
        }
        (self.aim, self.way) = (place(self.slot), way);
        self.slot != was
    }
}

/// One clip of what he does to use a power.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiteStep {
    pub gait: Gait,
    /// How many ticks it lasts, if not as long as its clip.
    pub lasts: Option<u64>,
    /// When in its clip the wave goes out.
    pub wave: Option<i64>,
}

/// Raziel uses a power: the clips one after another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rite {
    pub slot: usize,
    step: usize,
    play: Play,
    ticks: u64,
}

impl Rite {
    pub fn start(slot: usize, steps: &[RiteStep], serial: u64) -> Option<Self> {
        let gait = &steps.first()?.gait;
        Some(Self { slot, step: 0, play: Play::new(gait.clips[0], &gait.motion, gait.looping, serial), ticks: 0 })
    }

    pub fn gait<'a>(&self, steps: &'a [RiteStep]) -> Option<&'a Gait> {
        steps.get(self.step).map(|step| &step.gait)
    }

    pub fn serial(&self) -> u64 {
        self.play.serial()
    }

    /// How much of its clip has gone, with the blend into it: the clips do not
    /// all go at the same speed.
    pub fn clock(&self, gait: &Gait) -> u64 {
        (self.ticks as i64 * 100 * gait.motion.speed * TIME_MULT_PER_TICK >> 24) as u64
    }

    /// One tick: whether the wave goes out now, and whether he is done.
    pub fn tick(&mut self, steps: &[RiteStep]) -> (bool, bool) {
        let Some(step) = steps.get(self.step) else { return (false, true) };
        let before = if self.ticks == 0 { -1 } else { self.play.time() };
        self.play.advance(&step.gait.motion);
        self.ticks += 1;
        let wave = step.wave.is_some_and(|at| before < at && (self.play.time() >= at || self.play.ended));
        if step.lasts.map_or(self.play.ended, |lasts| self.ticks >= lasts) {
            (self.step, self.ticks) = (self.step + 1, 0);
            let Some(next) = steps.get(self.step) else { return (wave, true) };
            self.play = Play::new(next.gait.clips[0], &next.gait.motion, next.gait.looping, self.play.serial() + 1);
        }
        (wave, false)
    }
}

/// A monster that the wave of water or of sunlight lit up, the bones that its light
/// goes along and its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Touched {
    pub id: LiveId,
    pub along: [[usize; 2]; 5],
    pub colour: [u8; 3],
}

/// The wave of a power, which goes out from where he used it.
#[derive(Debug, Clone, PartialEq)]
pub struct Wave {
    pub slot: usize,
    pub at: [i32; 3],
    pub ticks: u64,
    light: Light,
    /// What it has reached: it does its work once.
    reached: Vec<Who>,
}

impl Wave {
    pub fn of(slot: usize, at: [i32; 3]) -> Option<Self> {
        let power = POWERS.get(slot.checked_sub(1)?)?;
        let end = power.size as f32;
        let light = Light::growing([power.from, end * 0.75, end], power.widths, power.heights, (power.speed, power.swells), power.colour, power.flickers);
        Some(Self { slot, at, ticks: 0, light, reached: Vec::new() })
    }

    fn frames(&self) -> f32 {
        self.ticks as f32 / 2.0
    }

    /// One tick.
    pub fn tick(&mut self) {
        self.ticks += 1;
    }

    /// Whether it has come to its end.
    pub fn over(&self) -> bool {
        self.light.done(self.frames())
    }

    /// The same as seen from a unit that is `shift` away.
    pub fn travels(&mut self, shift: [i32; 3]) {
        self.at = std::array::from_fn(|axis| self.at[axis] + shift[axis]);
    }

    /// Whether it comes to `id` at `place` now. It is lower than it is wide.
    pub fn reaches(&mut self, id: Who, place: [i32; 3]) -> bool {
        let gap = [0, 1, 2].map(|axis| i64::from(place[axis] - self.at[axis]));
        let away = crate::engine::player_health::approx_distance(gap[0], gap[1]);
        let near = away <= self.light.size(self.frames()).0 as i64;
        if !near || self.reached.contains(&id) {
            return false;
        }
        self.reached.push(id);
        gap[2].abs() < i64::from(POWERS[self.slot - 1].size) * 7 / 8
    }

    pub fn shape(&self) -> Option<Shape> {
        if self.over() {
            return None;
        }
        self.light.shape(&[Place::level(self.at)], self.frames(), self.ticks / 2)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::monster_moves::MonsterClip;

    /// Two clips: the first lasts 10 frames, the wave goes out in the second.
    pub fn rite() -> Vec<RiteStep> {
        let motion = MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 11] };
        let step = |clip: usize, lasts, wave| RiteStep { gait: Gait { clips: [clip; 3], blend: 0, looping: false, motion: motion.clone() }, lasts, wave };
        vec![step(112, Some(20), None), step(195, None, Some(300))]
    }

    #[test]
    fn the_ring_goes_only_to_the_powers_he_has() {
        let has = |slot: usize| matches!(slot, STONE | FIRE | SHIFT);
        let mut ring = Ring::open();
        let mut seen = Vec::new();
        for _ in 0..3 {
            assert!(ring.go(1, has));
            assert!(!ring.go(1, has), "it still turns");
            seen.push(ring.slot);
            (0..128).for_each(|_| ring.tick());
        }
        assert_eq!((seen, ring.grown), (vec![STONE, FIRE, SHIFT], FULL));
        assert!(ring.go(-1, has) && ring.slot == FIRE);
        (0..37).for_each(|_| ring.tick());
        assert_eq!(ring.turn, place(FIRE), "back the short way");
        assert!(!Ring::open().go(1, |slot| slot == SHIFT), "there is no other");
    }

    #[test]
    fn the_wave_goes_out_in_its_clip_and_then_he_is_done() {
        let steps = rite();
        let mut rite = Rite::start(STONE, &steps, 5).expect("steps");
        let mut wave = None;
        for tick in 1..100 {
            let (goes, over) = rite.tick(&steps);
            wave = wave.or(goes.then_some((tick, rite.serial())));
            if over {
                assert_eq!((wave, tick), (Some((26, 6)), 40));
                return;
            }
        }
        panic!("he never ends");
    }

    #[test]
    fn a_wave_reaches_each_thing_once_and_not_far_above() {
        let mut wave = Wave::of(FORCE, [0; 3]).expect("wave");
        let ids: Vec<_> = (1..4).map(|index| Who { unit: 1, id: LiveId { index, generation: 1 } }).collect();
        let places = [[2000, 0, 0], [0, 2000, 4600], [0, 7000, 0]];
        let mut seen = Vec::new();
        while !wave.over() {
            wave.tick();
            let now = wave.ticks;
            seen.extend((0..3).filter(|&index| wave.reaches(ids[index], places[index])).map(|index| (index, now)));
        }
        // 1875 as the game measures it, at 512 a frame.
        assert_eq!((seen, wave.ticks), (vec![(0, 8)], 21));
        assert!(wave.shape().is_none());
        assert!(Wave::of(SHIFT, [0; 3]).is_none());
    }
}
