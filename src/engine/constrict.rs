//! Running in circles around something (`docs/notes/constrict.md`). With the
//! ability, two laps around a dial turn it, and two around a monster stun it.

use std::collections::BTreeMap;

use crate::engine::live::LiveId;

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

fn square(a: Place, b: Place) -> i64 {
    (a[0] - b[0]).pow(2) + (a[1] - b[1]).pow(2)
}

/// Positive when `b` lies to the left of `a`, seen from `from`.
fn side(from: Place, a: Place, b: Place) -> i64 {
    (a[0] - from[0]) * (b[1] - from[1]) - (a[1] - from[1]) * (b[0] - from[0])
}

/// The places of a whole window, oldest first, and whether they close.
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
    laps: BTreeMap<LiveId, i32>,
}

impl Circling {
    /// Whether he has gone once around something.
    pub fn once(&self) -> bool {
        self.laps.values().any(|laps| *laps != 0)
    }

    /// One more place. What he has gone around twice, and the way of the second
    /// lap as [`Lap::way_around`] has it; then all begins again.
    pub fn step(&mut self, at: [i32; 3], things: impl Iterator<Item = (LiveId, [i32; 3])>) -> Vec<(LiveId, i32)> {
        let flat = |place: [i32; 3]| [i64::from(place[0]), i64::from(place[1])];
        if self.places.len() == PLACES {
            self.places.remove(0);
        }
        self.places.push(flat(at));
        self.since += 1;
        if self.since < PLACES {
            return Vec::new();
        }
        let lap = Lap::new(self.places.clone());
        // The laps are looked at once every window.
        let whole = self.since % PLACES == 0;
        if lap.closed {
            self.since = 0;
        }
        if !whole {
            return Vec::new();
        }
        let mut done = Vec::new();
        for (id, place) in things.filter(|(_, place)| square(flat(*place), lap.middle) < AROUND) {
            let way = lap.way_around(flat(place));
            let laps = self.laps.entry(id).or_default();
            *laps = match way {
                0 => 0,
                way if laps.signum() == -way => way,
                way => *laps + way,
            };
            if laps.abs() > 1 {
                done.push((id, way));
            }
        }
        if !done.is_empty() {
            *self = Self::default();
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Things gone around twice while running `steps` places of a circle.
    fn run(radius: f64, steps: usize, against: bool, thing: [i32; 3]) -> Vec<(usize, i32)> {
        let id = LiveId { index: 1, generation: 0 };
        let mut circling = Circling::default();
        let turn = std::f64::consts::TAU / 30.0 * if against { 1.0 } else { -1.0 };
        (0..steps)
            .flat_map(|index| {
                let angle = index as f64 * turn;
                let at = [(radius * angle.cos()) as i32, (radius * angle.sin()) as i32, 0];
                circling.step(at, std::iter::once((id, thing))).into_iter().map(move |(_, way)| (index + 1, way)).collect::<Vec<_>>()
            })
            .collect()
    }

    #[test]
    fn two_laps_around_something_turn_it() {
        assert_eq!(run(300.0, 70, true, [20, 10, 0]), [(64, 1)]);
        assert_eq!(run(300.0, 130, false, [20, 10, 0]), [(64, -1), (128, -1)], "and again");
    }

    #[test]
    fn what_is_outside_is_not_gone_around() {
        assert_eq!(run(300.0, 200, true, [500, 0, 0]), []);
        assert_eq!(run(950.0, 200, true, [0, 0, 0]), [], "too wide");
        assert_eq!(run(0.0, 200, true, [0, 0, 0]), [], "he stands");
    }
}
