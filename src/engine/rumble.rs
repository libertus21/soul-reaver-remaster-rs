//! What makes the pad vibrate, and how its two motors rise and fall
//! (`docs/notes/pad.md` §5).

/// A motor never goes over this, an eighth of what it can do.
const TOP: i32 = 0x1000;
/// Steps at the top before it falls.
const HOLD: i32 = 2;
const STEPS_A_SECOND: f32 = 30.0;
/// What a long pause of the program is worth at most.
const MOST_STEPS: f32 = 10.0;
/// A frame of the original, in the times of a shock.
pub const FRAME: i32 = 0x1000;
/// Types of the effects of clips and objects that shake the pad.
const LIGHT: u8 = 19;
const HEAVY: u8 = 20;
const FAR: u8 = 21;
/// From here on, a [`FAR`] one is not felt.
const REACH: i32 = 8000;

/// One request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shock {
    heavy: bool,
    /// How fast the motor rises. The top is the same for all.
    rise: i32,
    /// How long it takes to fall from the top.
    time: i32,
}

impl Shock {
    /// A blow lands on Raziel.
    pub const HURT: Self = Self::light(1, 9000);
    /// His heart, with little health left.
    pub const HEART: Self = Self::heavy(0x80, 5 * FRAME);
    /// Something that he sucked in is his.
    pub const SWALLOW: Self = Self::heavy(0x80, 5 * FRAME);
    /// He sucks at a human that is alive.
    pub const fn sip(strength: i32) -> Self {
        Self::heavy(strength, 15 * FRAME)
    }

    /// The world goes from one realm to the other.
    pub const SHIFT: Self = Self::heavy(0x40, 15 * FRAME);

    /// A monster breaks out of the ground.
    pub const BURST: Self = Self::heavy(0x40, 30 * FRAME);

    /// The small motor.
    pub const fn light(strength: i32, time: i32) -> Self {
        Self { heavy: false, rise: strength * 0x1000, time }
    }

    /// The big one.
    pub const fn heavy(strength: i32, time: i32) -> Self {
        Self { heavy: true, rise: strength * 8, time }
    }

    /// The camera shakes for some frames, with a strength in percent.
    pub fn quake(frames: i32, percent: i32) -> Self {
        Self::heavy((percent * 0x1000 / 100 / 2).min(0xFF), (frames * FRAME).max(4 * FRAME))
    }

    /// An effect of a clip or an object, `distance` away from the eye.
    pub fn of([kind, strength, frames, _]: [u8; 4], distance: i32) -> Option<Self> {
        let (strength, time) = (i32::from(strength), i32::from(frames) * FRAME);
        match kind {
            LIGHT => Some(Self::light(strength, time)),
            HEAVY => Some(Self::heavy(strength, time)),
            FAR => {
                let left = (REACH - distance) * strength / REACH;
                (left > 0).then(|| Self::heavy(strength.min(left + 0x32), time))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Rest,
    Rises(i32),
    Holds(i32),
    Falls,
}

#[derive(Debug, Clone, Copy, Default)]
struct Motor {
    level: i32,
    phase: Phase,
    fall: i32,
}

impl Motor {
    /// A new request goes on from where the motor is.
    fn take(&mut self, shock: Shock) {
        (self.phase, self.fall) = if shock.rise == 0 {
            (Phase::Falls, 0xFF00)
        } else {
            (Phase::Rises(shock.rise), if shock.time == 0 { 0x800 } else { 0x100_0000 / shock.time })
        };
    }

    fn step(&mut self) {
        match &mut self.phase {
            Phase::Rest => {}
            Phase::Rises(rise) => {
                self.level = (self.level + *rise).min(TOP);
                if self.level == TOP {
                    self.phase = Phase::Holds(HOLD);
                }
            }
            Phase::Holds(left) => {
                *left -= 1;
                if *left <= 0 {
                    self.phase = Phase::Falls;
                }
            }
            Phase::Falls => {
                self.level -= self.fall;
                if self.level <= 0 {
                    (self.level, self.phase) = (0, Phase::Rest);
                }
            }
        }
    }
}

/// The two motors of a pad.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rumble {
    light: Motor,
    heavy: Motor,
    /// The part of a step that is left.
    rest: f32,
}

impl Rumble {
    pub fn take(&mut self, shock: Shock) {
        if shock.heavy { self.heavy.take(shock) } else { self.light.take(shock) }
    }

    pub fn advance(&mut self, seconds: f32) {
        self.rest = (self.rest + seconds * STEPS_A_SECOND).min(MOST_STEPS);
        while self.rest >= 1.0 {
            self.rest -= 1.0;
            self.light.step();
            self.heavy.step();
        }
    }

    /// How hard the big and the small motor turn, of `0xFFFF`.
    pub fn levels(&self) -> [u16; 2] {
        [self.heavy, self.light].map(|motor| (motor.level * 2) as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The levels of a motor, step by step until it rests.
    fn course(shock: Shock) -> Vec<u16> {
        let mut rumble = Rumble::default();
        rumble.take(shock);
        let motor = usize::from(!shock.heavy);
        let mut course = Vec::new();
        loop {
            rumble.advance(1.0 / STEPS_A_SECOND + 1e-6);
            assert_eq!(rumble.levels()[1 - motor], 0, "only its own motor");
            match rumble.levels()[motor] {
                0 => return course,
                level => course.push(level),
            }
        }
    }

    #[test]
    fn a_motor_rises_holds_and_falls() {
        assert_eq!(course(Shock::HURT), [0x2000, 0x2000, 0x2000, 4464, 736]);
        let heart = course(Shock::HEART);
        assert_eq!((heart.len(), &heart[..6]), (11, &[0x800, 0x1000, 0x1800, 0x2000, 0x2000, 0x2000][..]));
        assert_eq!(course(Shock::light(1, 0)), [0x2000, 0x2000, 0x2000, 0x1000]);
    }

    #[test]
    fn a_new_one_goes_on_from_the_present_level() {
        let mut rumble = Rumble::default();
        for _ in 0..40 {
            rumble.take(Shock::SHIFT);
            rumble.advance(1.0 / STEPS_A_SECOND);
        }
        assert_eq!(rumble.levels(), [0x2000, 0], "all the shift long");
        rumble.take(Shock::heavy(0, 0));
        rumble.advance(1.0);
        assert_eq!(rumble.levels(), [0, 0]);
    }

    #[test]
    fn the_effects_that_shake_it() {
        assert_eq!(Shock::of([19, 1, 5, 0], 0), Some(Shock::light(1, 5 * FRAME)));
        assert_eq!(Shock::of([20, 70, 30, 0], 99_999), Some(Shock::heavy(70, 30 * FRAME)));
        assert_eq!(Shock::of([21, 200, 10, 0], 0), Some(Shock::heavy(200, 10 * FRAME)));
        assert_eq!(Shock::of([21, 200, 10, 0], 6000), Some(Shock::heavy(100, 10 * FRAME)));
        assert_eq!((Shock::of([21, 200, 10, 0], 8000), Shock::of([5, 1, 1, 0], 0)), (None, None));
        assert_eq!(Shock::quake(2, 50), Shock::heavy(0xFF, 4 * FRAME));
        assert_eq!(Shock::quake(20, 5), Shock::heavy(102, 20 * FRAME));
    }
}
