//! Raziel's walk by how far the stick is pushed: three gaits, each a looping
//! clip at its own speed (`docs/notes/player-physics.md` §5). He changes from
//! one to another when a foot comes down, and the new clip goes on from the
//! same foot.

use crate::engine::cutscene::TICKS_PER_SECOND;
use crate::engine::player_physics::{GAITS, KEYBOARD_MAGNITUDE, gait_index, gait_speed};
use crate::player_moves::Gaits;

/// Clip time units of one tick at full speed: 3000 in a second.
const PER_TICK: i64 = 3000 / TICKS_PER_SECOND as i64;
/// A blend frame is 100 units of clip time.
const BLEND: i64 = 100;
/// Blend frames of a change of gait with the stick not at its end.
const CHANGE_BLEND: u8 = 3;
/// The key where a gait's clip goes on, by the foot that has just come down.
const GOES_ON: [[u16; 4]; 3] = [[20, 32, 0, 12], [13, 20, 25, 7], [23, 17, 11, 5]];

/// Where he is in his walk. Times are in 1/4096 units of clip time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    gait: usize,
    pub blend: u8,
    /// The clip's time where it began.
    pub first: u16,
    played: i64,
    /// The last foot that came down in this gait.
    foot: Option<usize>,
    pub serial: u64,
    /// Deep water holds his legs back: his clip goes at half its speed, and he as far.
    pub drags: bool,
}

impl Pace {
    pub fn new(magnitude: i64, blend: u8, serial: u64) -> Self {
        Self { gait: gait_index(magnitude), blend, first: 0, played: 0, foot: None, serial, drags: false }
    }

    pub fn clip(&self) -> usize {
        GAITS[self.gait].clip
    }

    /// The fastest gait: only that one ends with a clip of its own.
    pub fn is_full(&self) -> bool {
        self.gait == GAITS.len() - 1
    }

    /// Whole units played since the clip began, its blend with them.
    pub fn clock(&self) -> u64 {
        (self.played >> 12) as u64
    }

    fn time(&self) -> i64 {
        i64::from(self.first) + ((self.played >> 12) - i64::from(self.blend) * BLEND).max(0)
    }

    /// One tick with the stick at `magnitude`. Returns how far he goes forward
    /// in a 1/30 s frame.
    pub fn tick(&mut self, magnitude: i64, gaits: &Gaits, serials: &mut u64) -> i64 {
        let wanted = gait_index(magnitude);
        if let Some(foot) = self.foot.filter(|_| wanted != self.gait) {
            *serials += 1;
            let blend = if magnitude < KEYBOARD_MAGNITUDE { CHANGE_BLEND } else { 0 };
            let first = GOES_ON[wanted][foot] * BLEND as u16;
            *self = Self { gait: wanted, first, drags: self.drags, ..Self::new(magnitude, blend, *serials) };
        }
        let gait = GAITS[self.gait];
        let speed = gait_speed(gait, magnitude);
        let before = self.time();
        self.played += PER_TICK * speed >> u8::from(self.drags);
        self.foot = gaits.steps[self.gait].crossed(before, self.time()).or(self.foot);
        (speed * gait.forward) >> 12
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player_moves::Steps;

    fn gaits() -> Gaits {
        let steps = |length, feet: [i64; 4]| Steps { length, feet: feet.iter().copied().zip(0..).collect() };
        Gaits {
            steps: [steps(4100, [1200, 2000, 3200, 0]), steps(2704, [700, 1300, 2000, 2500]), steps(2508, [500, 1100, 1700, 2300])],
            ..Gaits::still()
        }
    }

    #[test]
    fn he_waits_for_a_foot_to_change_his_gait() {
        let (gaits, mut serials) = (gaits(), 0);
        let mut pace = Pace::new(0x1000, 0, 0);
        assert_eq!((pace.clip(), pace.tick(0x1000, &gaits, &mut serials)), (2, 60));
        // The first foot of the run comes down at 500: ten ticks at full speed.
        let mut ticks = 0;
        while pace.is_full() {
            pace.tick(0x900, &gaits, &mut serials);
            ticks += 1;
        }
        assert_eq!((pace.clip(), pace.first, pace.blend, pace.serial), (123, 2000, 3, 1));
        assert!((9..=13).contains(&ticks), "{ticks}");
        // And from there he needs another one.
        pace.tick(0x1000, &gaits, &mut serials);
        assert!(!pace.is_full());
    }

    #[test]
    fn in_deep_water_only_his_legs_are_slow() {
        let mut pace = Pace { drags: true, ..Pace::new(0x1000, 0, 0) };
        assert_eq!((pace.tick(0x1000, &gaits(), &mut 0), pace.clock()), (60, 25));
    }

    #[test]
    fn a_little_stick_is_slow_and_the_clip_follows_it() {
        let (gaits, mut serials) = (gaits(), 0);
        let mut slow = Pace::new(0x700, 3, 0);
        assert_eq!(slow.tick(0x700, &gaits, &mut serials), 16);
        assert_eq!(slow.clock(), 50);
        let mut faster = Pace::new(0xAD0, 3, 0);
        assert!(faster.tick(0xAD0, &gaits, &mut serials) > 16 && faster.clock() > 50);
        assert_eq!(slow.time(), 0, "it blends first");
    }

    #[test]
    fn a_loop_passes_its_feet_every_time() {
        let steps = &gaits().steps[2];
        assert_eq!((steps.crossed(2400, 2500), steps.crossed(2500, 2508 + 500)), (None, Some(0)));
        assert_eq!((steps.crossed(2508 + 1000, 2508 + 1100), steps.crossed(0, 0)), (Some(1), None));
        assert_eq!(gaits().steps[0].crossed(4050, 4150), Some(3), "one is at the very start");
    }
}
