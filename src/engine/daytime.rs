//! The time of day (`docs/notes/daytime.md`). Four hours of the day matter:
//! night, dawn, day and dusk. Some levels have their own light, back colour and
//! fog for each one.

use crate::engine::realm::ONE;
use crate::level::Hours;

/// Ten minutes of a day are one minute of ours.
const TICKS_OF_MINUTE: u32 = 6 * crate::engine::clock::TICK_HZ;
const DAY: u32 = 24 * 60;
/// A game begins at seven.
const START: u32 = 7 * 60;
/// Without days it is always 7:25.
const STILL: u32 = START + 25;
/// The hours at which the dawn and the dusk begin. Each is an hour long.
const DAWN: u32 = 6 * 60;
const DUSK: u32 = 18 * 60;
/// The whole night is lighter than what the dusk ends in.
const NIGHT_LIGHT: f32 = 1.7;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    Night,
    Dawn,
    #[default]
    Day,
    Dusk,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Daytime {
    /// Since the game began.
    ticks: u32,
    still: bool,
}

/// How a level looks at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// Of the red, green and blue of its corners, [`ONE`] for all.
    pub scale: [i32; 3],
    /// The same for the places where the sun comes in.
    pub sun: i32,
    /// Its back colour and its fog, `[far, near]`, when it has some for each hour.
    pub air: Option<([u8; 3], [u16; 2])>,
}

impl Daytime {
    /// `ticks` after a game began.
    pub fn after(ticks: u32) -> Self {
        Self { ticks: ticks % (DAY * TICKS_OF_MINUTE), still: false }
    }

    /// At an hour and a minute.
    pub fn at(hour: u32, minute: u32) -> Self {
        Self::after((60 * hour + minute + DAY - START) % DAY * TICKS_OF_MINUTE)
    }

    pub fn ticks(&self) -> u32 {
        self.ticks
    }

    /// Whether the days go by. The clock goes on without them.
    pub fn set_days(&mut self, days: bool) {
        self.still = !days;
    }

    pub fn tick(&mut self) {
        self.ticks = (self.ticks + 1) % (DAY * TICKS_OF_MINUTE);
    }

    /// Minutes since midnight.
    fn minute(&self) -> u32 {
        if self.still { STILL } else { (START + self.ticks / TICKS_OF_MINUTE) % DAY }
    }

    pub fn phase(&self) -> Phase {
        match self.minute() {
            // Six o'clock is night for one minute more.
            now if now > DAWN && now < DAWN + 60 => Phase::Dawn,
            now if now >= DAWN + 60 && now < DUSK => Phase::Day,
            now if now >= DUSK && now < DUSK + 60 => Phase::Dusk,
            _ => Phase::Night,
        }
    }

    /// How much of the sun there is, 0 to 1.
    pub fn sun(&self) -> f64 {
        f64::from(self.look(None).sun) / f64::from(ONE)
    }

    pub fn look(&self, hours: Option<&Hours>) -> Look {
        let (minute, phase) = (self.minute() as i32 % 60, self.phase());
        let sun = match phase {
            Phase::Night => 0,
            Phase::Dawn => ONE - (60 - minute) * ONE / 60,
            Phase::Day => ONE,
            Phase::Dusk => ONE - minute * ONE / 60,
        };
        let Some(hours) = hours else { return Look { scale: [ONE; 3], sun, air: None } };
        // The first half of an hour comes from the one before, the other goes to the next.
        let half = usize::from(minute >= 30);
        let (from, part) = match phase {
            Phase::Dawn => (half, minute % 30 * ONE / 30),
            Phase::Dusk => (2 + half, minute % 30 * ONE / 30),
            Phase::Day => (2, 0),
            Phase::Night => (0, 0),
        };
        let to = (from + 1) % 4;
        let mix = |a: i32, b: i32| a + ((b - a) * part >> 12);
        let mut scale = [0, 1, 2].map(|i| mix(hours.light[from][i].into(), hours.light[to][i].into()));
        if phase == Phase::Night {
            scale = scale.map(|part| (part as f32 * NIGHT_LIGHT) as i32);
        }
        let back = [0, 1, 2].map(|i| mix(hours.back[from][i].into(), hours.back[to][i].into()) as u8);
        let fog = [0, 1].map(|i| mix(hours.fog[from][i].into(), hours.fog[to][i].into()) as u16);
        Look { scale, sun, air: Some((back, fog)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOURS: Hours = Hours {
        light: [[1365; 3], [4096, 3072, 2048], [4096; 3], [2048, 1365, 4096]],
        back: [[3, 7, 20], [54, 50, 30], [80, 80, 60], [19, 36, 35]],
        fog: [[1000, 900], [2000, 1800], [3000, 2700], [2000, 1800]],
    };

    #[test]
    fn the_clock_goes_round_and_can_stand_still() {
        let phases = [(5, 59), (6, 0), (6, 1), (6, 59), (7, 0), (17, 59), (18, 0), (18, 59), (19, 0), (0, 0)];
        let phases = phases.map(|(hour, minute)| Daytime::at(hour, minute).phase());
        use Phase::{Dawn, Day, Dusk, Night};
        assert_eq!(phases, [Night, Night, Dawn, Dawn, Day, Day, Dusk, Dusk, Night, Night]);
        assert_eq!(Daytime::default(), Daytime::at(7, 0), "a game begins in the morning");
        let mut now = Daytime::at(18, 59);
        (0..TICKS_OF_MINUTE - 1).for_each(|_| now.tick());
        assert_eq!(now.phase(), Dusk);
        now.tick();
        assert_eq!(now.phase(), Night);
        now.set_days(false);
        assert_eq!(now.phase(), Day);
        now.set_days(true);
        assert_eq!(now.phase(), Night, "the clock went on");
        assert_eq!(Daytime::after(now.ticks()), now);
        let mut last = Daytime::after(DAY * TICKS_OF_MINUTE - 1);
        last.tick();
        assert_eq!(last, Daytime::default());
    }

    #[test]
    fn the_light_goes_from_one_hour_to_the_next() {
        let look = |hour, minute| Daytime::at(hour, minute).look(Some(&HOURS));
        assert_eq!(look(12, 0), Look { scale: [ONE; 3], sun: ONE, air: Some(([80, 80, 60], [3000, 2700])) });
        assert_eq!(look(1, 0).scale, [2320; 3], "lighter than the table");
        assert_eq!((look(1, 0).sun, look(1, 0).air), (0, Some(([3, 7, 20], [1000, 900]))));
        assert_eq!(look(6, 15).scale, [2730, 2218, 1706]);
        assert_eq!((look(6, 30).scale, look(6, 30).sun), ([4096, 3072, 2048], ONE / 2));
        assert_eq!(look(18, 0).scale, [ONE; 3]);
        assert_eq!(look(18, 30).scale, [2048, 1365, 4096]);
        assert_eq!(look(18, 45).air, Some(([11, 21, 27], [1500, 1350])));
        let plain = Daytime::at(18, 15).look(None);
        assert_eq!(plain, Look { scale: [ONE; 3], sun: 3 * ONE / 4, air: None });
    }
}
