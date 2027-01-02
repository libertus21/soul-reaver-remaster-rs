//! Running in circles around something (`docs/notes/constrict.md`). With the
//! ability, two laps around a dial turn it. One around a vampire already stuns it.

use std::collections::BTreeMap;

use crate::engine::frame::afar::Who;

/// The ability bit: `player.6F = 5`.
pub const CONSTRICT: u32 = 0x20;
/// What two laps do to a monster, as damage.
pub const BLOW: i64 = 0x3000;

/// A lap is his last 32 places, one every 1/30 s.
const PLACES: usize = 32;
/// Squares: how far from their middle each may be, how near the last must come to
/// the first, and how near the middle must be to what he goes around.
const WIDEST: i64 = 0xC_8000;
const GAP: i64 = 0x15_F901;
const AROUND: i64 = 0x6_4000;

type Place = [i64; 2];

fn flat(place: [i32; 3]) -> Place {
    [i64::from(place[0]), i64::from(place[1])]
}

fn square(a: Place, b: Place) -> i64 {
    (a[0] - b[0]).pow(2) + (a[1] - b[1]).pow(2)
}

/// Positive when `b` lies to the left of `a`, seen from `from`.
fn side(from: Place, a: Place, b: Place) -> i64 {
    (a[0] - from[0]) * (b[1] - from[1]) - (a[1] - from[1]) * (b[0] - from[0])
}

/// The places of a whole window, oldest first, and whether they close.
#[derive(Debug, Clone)]
struct Lap {
    places: Vec<Place>,
    middle: Place,
    closed: bool,
}

impl Lap {
    fn new(places: Vec<Place>) -> Self {
        let middle = [0, 1].map(|axis| places.iter().map(|place| place[axis]).sum::<i64>() >> 5);
        let round = places.iter().all(|place| (1..WIDEST).contains(&square(*place, middle)));
        let closed = round && square(places[0], places[PLACES - 1]) < GAP;
        Self { places, middle, closed }
    }

    /// Which way he went around `at`: 1 against the clock, −1 with it, 0 when he
    /// did not.
    fn way_around(&self, at: Place) -> i32 {
        let parts = || (0..PLACES).map(|index| (self.places[index], self.places[(index + 1) % PLACES]));
        let inside = parts().any(|(a, b)| {
            let sides = [side(self.middle, a, at), side(a, b, at), side(b, self.middle, at)];
            sides.iter().all(|side| *side >= 0) || sides.iter().all(|side| *side <= 0)
        });
        let left: i32 = parts().map(|(a, b)| if side(self.middle, a, b) > 0 { 1 } else { -1 }).sum();
        if self.closed && inside { left.signum() } else { 0 }
    }
}

/// His last places and the laps he has made around each thing.
#[derive(Debug, Clone, Default)]
pub struct Circling {
    places: Vec<Place>,
    /// Places since the last lap, or since he began.
    since: usize,
    laps: BTreeMap<Who, i32>,
    /// The window that is full now, until it has gone around something.
    lap: Option<Lap>,
    /// His last places do not close any more.
    broken: bool,
}

/// What a lap has gone around, its place, and its way as [`Lap::way_around`] has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rounded<T> {
    pub thing: T,
    pub place: [i32; 3],
    pub way: i32,
    /// It is the second lap that way.
    pub twice: bool,
}

impl Circling {
    /// Whether he has gone once around something.
    pub fn once(&self) -> bool {
        !self.broken && self.laps.values().any(|laps| *laps != 0)
    }

    /// He goes into a unit that lies `shift` away.
    pub fn travels(&mut self, shift: [i32; 3]) {
        let lap = self.lap.iter_mut().flat_map(|lap| lap.places.iter_mut().chain([&mut lap.middle]));
        for place in self.places.iter_mut().chain(lap) {
            *place = [0, 1].map(|axis| place[axis] + i64::from(shift[axis]));
        }
    }

    /// The window of the tick before is looked at no more.
    pub fn forget_lap(&mut self) {
        self.lap = None;
    }

    /// One more place.
    pub fn step(&mut self, at: [i32; 3]) {
        (self.lap, self.broken) = (None, false);
        if self.places.len() == PLACES {
            self.places.remove(0);
        }
        self.places.push(flat(at));
        self.since += 1;
        if self.since < PLACES {
            return;
        }
        let lap = Lap::new(self.places.clone());
        // The laps are looked at once every window.
        let whole = self.since % PLACES == 0;
        if lap.closed {
            self.since = 0;
        }
        self.broken = !lap.closed;
        self.lap = Some(lap).filter(|_| whole);
    }

    /// The first of these things that the lap has gone around. After two around the same
    /// one all begins again.
    pub fn rounds(&mut self, things: impl Iterator<Item = (Who, [i32; 3])>) -> Option<Rounded<Who>> {
        let lap = self.lap.take()?;
        for (thing, place) in things.filter(|(_, place)| square(flat(*place), lap.middle) < AROUND) {
            let way = lap.way_around(flat(place));
            let laps = self.laps.entry(thing).or_default();
            *laps = match way {
                0 => 0,
                way if laps.signum() == -way => way,
                way => *laps + way,
            };
            if way != 0 {
                let twice = laps.abs() > 1;
                if twice {
                    *self = Self::default();
                }
                return Some(Rounded { thing, place, way, twice });
            }
        }
        self.lap = Some(lap);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::live::LiveId;

    const ONE: Who = Who { unit: 1, id: LiveId { index: 1, generation: 0 } };

    /// Things gone around twice while running `steps` places of a circle.
    fn run(radius: f64, steps: usize, against: bool, thing: [i32; 3]) -> Vec<(usize, i32)> {
        let mut circling = Circling::default();
        let turn = std::f64::consts::TAU / 30.0 * if against { 1.0 } else { -1.0 };
        (0..steps)
            .flat_map(|index| {
                let angle = index as f64 * turn;
                let at = [(radius * angle.cos()) as i32, (radius * angle.sin()) as i32, 0];
                circling.step(at);
                circling.rounds(std::iter::once((ONE, thing))).filter(|lap| lap.twice).map(|lap| (index + 1, lap.way))
            })
            .collect()
    }

    #[test]
    fn two_laps_around_something_turn_it() {
        assert_eq!(run(300.0, 70, true, [20, 10, 0]), [(64, 1)]);
        assert_eq!(run(300.0, 130, false, [20, 10, 0]), [(64, -1), (128, -1)], "and again");
    }

    #[test]
    fn a_lap_counts_for_one_thing_and_goes_on_through_a_doorway() {
        let other = Who { unit: 2, ..ONE };
        let mut circling = Circling::default();
        let mut laps = Vec::new();
        for index in 0..64 {
            let angle = index as f64 * std::f64::consts::TAU / 30.0;
            // After 40 places he is in a unit that lies 5000 on.
            let off = if index < 40 { 0 } else { 5000 };
            if index == 40 {
                circling.travels([5000, 0, 0]);
            }
            circling.step([(300.0 * angle.cos()) as i32 + off, (300.0 * angle.sin()) as i32, 0]);
            assert!(circling.rounds(std::iter::empty()).is_none());
            laps.extend(circling.rounds([(ONE, [off, 0, 0]), (other, [off + 10, 0, 0])].into_iter()));
            assert!(circling.rounds(std::iter::once((other, [off, 0, 0]))).is_none(), "the lap is spent");
        }
        let lap = |place, twice| Rounded { thing: ONE, place, way: 1, twice };
        assert_eq!(laps, [lap([0; 3], false), lap([5000, 0, 0], true)]);
    }

    #[test]
    fn what_is_outside_is_not_gone_around() {
        assert_eq!(run(300.0, 200, true, [500, 0, 0]), []);
        assert_eq!(run(950.0, 200, true, [0, 0, 0]), [], "too wide");
        assert_eq!(run(0.0, 200, true, [0, 0, 0]), [], "he stands");
    }
}
