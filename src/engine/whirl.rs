//! The light of one that runs in circles around another, and of one that drinks
//! its life (`docs/notes/particles.md` §12 and §13).

use std::f32::consts::TAU;

use crate::engine::glows::Shape;
use crate::engine::live::LiveId;

type Point = [f32; 3];

/// One who runs around something, and the bones the light goes between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Circle {
    pub by: LiveId,
    pub bones: [usize; 2],
    /// It is closed, and this is its middle.
    pub closed: Option<[i32; 3]>,
}

/// The light of Raziel's laps goes between these bones of his.
pub const OF_RAZIEL: [usize; 2] = [1, 18];

const COLOUR: [f32; 3] = [64.0, 64.0, 232.0];
/// What a piece loses of its light in a frame, of 1, and how long it stays.
const FADES: f32 = 76.0 / 4096.0;
const STAYS: i32 = 40;
/// Closed, its pieces start white this far from the middle, and wind into it.
const WHITE: f32 = 128.0;
const REACH: f32 = 896.0;
const SHRINKS: f32 = 40.0;
const WINDS: f32 = 64.0 / 4096.0 * TAU;
const FADES_CLOSED: f32 = 102.0 / 4096.0;

/// Half of what the bones swept in a frame: from one bone to the middle between
/// them. Its corners are the rim now and before, and the middle now and before.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    was: [Point; 4],
    at: [Point; 4],
    age: i32,
    /// How far it is from the middle and where around it, once the circle closed.
    winds: Option<(Point, f32, f32)>,
}

impl Piece {
    /// The older side is thrice as tall in the middle of the circle, and the newer
    /// one a quarter as tall and far from it.
    fn close(&mut self, middle: Point) {
        let [rim, old_rim, inner, old_inner] = self.at;
        let angle = (rim[1] - middle[1]).atan2(rim[0] - middle[0]);
        self.at = [
            [rim[0], rim[1], inner[2] + (rim[2] - inner[2]) / 4.0],
            [middle[0], middle[1], old_inner[2] + (old_rim[2] - old_inner[2]) * 3.0],
            inner,
            [middle[0], middle[1], old_inner[2]],
        ];
        (self.was, self.age, self.winds) = (self.at, 0, Some((middle, REACH, angle)));
    }

    /// One frame; `false` once it is gone.
    fn step(&mut self) -> bool {
        self.age += 1;
        self.was = self.at;
        if let Some((middle, reach, angle)) = self.winds.as_mut().filter(|(_, reach, _)| *reach > 0.0) {
            (*reach, *angle) = (*reach - SHRINKS, *angle - WINDS);
            for corner in [0, 2] {
                (self.at[corner][0], self.at[corner][1]) = (middle[0] + *reach * angle.cos(), middle[1] + *reach * angle.sin());
            }
        }
        self.age < STAYS
    }

    /// `way` through its frame.
    fn shape(&self, way: f32) -> Shape {
        let age = (self.age as f32 - 1.0 + way).max(0.0);
        let ends = [0, 1, 2, 3].map(|corner: usize| [0, 1, 2].map(|axis| self.was[corner][axis] + (self.at[corner][axis] - self.was[corner][axis]) * way));
        // How much of the light is gone at each corner.
        let (gone, colour) = match self.winds {
            None => ([0.5, 0.5, 0.0, FADES].map(|gone| gone + FADES * age), COLOUR),
            Some(_) => {
                let turned = FADES_CLOSED * age;
                ([1.0, 1.0, turned, turned], COLOUR.map(|part| WHITE + (part - WHITE) * turned))
            }
        };
        Shape::Patch { ends, colours: gone.map(|gone| colour.map(|part| (part * (1.0 - gone).max(0.0)) as u8)) }
    }
}

/// The ticks until all the light of a closed circle is in the middle.
pub const WINDS_IN: u32 = 46;

/// The band of light behind one that runs in circles. When the circle closes, all
/// of it winds into the middle.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Whirl {
    by: Option<LiveId>,
    was: Option<[Point; 2]>,
    closed: bool,
    pieces: Vec<Piece>,
}

impl Whirl {
    /// One frame: who runs, and where the two bones are, if they are seen.
    pub fn step(&mut self, circle: Option<(Circle, Option<[[i32; 3]; 2]>)>) {
        self.pieces.retain_mut(Piece::step);
        let Some((circle, ends)) = circle else {
            (self.by, self.was, self.closed) = (None, None, false);
            return;
        };
        if let Some(middle) = circle.closed {
            if self.by == Some(circle.by) && !self.closed {
                let middle = middle.map(|side| side as f32);
                self.pieces.iter_mut().for_each(|piece| piece.close(middle));
            }
            (self.was, self.closed) = (None, true);
            return;
        }
        if self.by != Some(circle.by) || self.closed {
            (self.by, self.was, self.closed) = (Some(circle.by), None, false);
        }
        let Some(ends) = ends.map(|ends| ends.map(|end| end.map(|side| side as f32))) else { return };
        if let Some(was) = self.was.replace(ends) {
            let middle = |ends: [Point; 2]| [0, 1, 2].map(|axis| (ends[0][axis] + ends[1][axis]) / 2.0);
            self.pieces.extend([0, 1].map(|end| {
                let at = [ends[end], was[end], middle(ends), middle(was)];
                Piece { was: at, at, age: 0, winds: None }
            }));
        }
    }

    /// The light in a picture `way` through a frame.
    pub fn shapes(&self, way: f32) -> impl Iterator<Item = Shape> + '_ {
        self.pieces.iter().map(move |piece| piece.shape(way))
    }
}

/// What flies from a drained body: its bone by chance and its speed. It goes this
/// part of the way in a frame.
pub mod drain {
    const WAY: i32 = 48;
    /// The bones of Raziel that it comes from: not the first ones, nor so many.
    const FIRST: usize = 14;
    const FEWER: usize = 16;
    /// How long it lives, its size and its colour.
    pub const LIVES: i32 = 20;
    pub const SIZE: i32 = 24;
    pub const COLOUR: [u8; 3] = [0x60, 0x60, 0xFF];
    /// The bone where the band of light ends.
    pub const TO: usize = 14;

    pub fn spark(from: &[[i32; 3]], to: [i32; 3], chance: u32) -> Option<([i32; 3], [i32; 3])> {
        let at = *from.get(chance as usize % from.len().checked_sub(FEWER).filter(|count| *count > 0)? + FIRST)?;
        Some((at, [0, 1, 2].map(|axis| (to[axis] - at[axis]) / WAY)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BY: LiveId = LiveId { index: 3, generation: 0 };

    fn open(at: i32) -> Option<(Circle, Option<[[i32; 3]; 2]>)> {
        Some((Circle { by: BY, bones: OF_RAZIEL, closed: None }, Some([[at, 0, 0], [at, 0, 200]])))
    }

    fn patches(whirl: &Whirl) -> Vec<([Point; 4], [[u8; 3]; 4])> {
        let patch = |shape| match shape {
            Shape::Patch { ends, colours } => (ends, colours),
            other => panic!("{other:?}"),
        };
        whirl.shapes(1.0).map(patch).collect()
    }

    #[test]
    fn a_band_of_light_follows_and_fades() {
        let mut whirl = Whirl::default();
        whirl.step(open(0));
        assert!(patches(&whirl).is_empty(), "it has not moved");
        whirl.step(open(10));
        let first = patches(&whirl);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].0, [[10.0, 0.0, 0.0], [0.0; 3], [10.0, 0.0, 100.0], [0.0, 0.0, 100.0]]);
        assert_eq!(first[0].1, [[32, 32, 116], [32, 32, 116], [64, 64, 232], [62, 62, 227]]);
        for _ in 0..39 {
            whirl.step(None);
        }
        let last = patches(&whirl);
        assert_eq!((last.len(), last[0].1[0]), (2, [0; 3]), "the rim goes out first");
        whirl.step(None);
        assert!(patches(&whirl).is_empty());
    }

    #[test]
    fn closed_it_winds_into_the_middle() {
        let mut whirl = Whirl::default();
        (0..3).for_each(|at| whirl.step(open(100 + at)));
        let closed = Some((Circle { by: BY, bones: OF_RAZIEL, closed: Some([0, 0, 7]) }, None));
        whirl.step(closed);
        let one = patches(&whirl)[0];
        assert_eq!((one.0[0], one.0[1], one.0[3]), ([101.0, 0.0, 75.0], [0.0, 0.0, -200.0], [0.0, 0.0, 100.0]));
        assert_eq!(one.1, [[0; 3], [0; 3], [128; 3], [128; 3]]);
        whirl.step(closed);
        let two = patches(&whirl)[0].0;
        assert!((two[0][0].hypot(two[0][1]) - 856.0).abs() < 0.1 && two[0][1] < 0.0, "{two:?}");
        (0..30).for_each(|_| whirl.step(closed));
        let end = patches(&whirl)[0].0;
        assert!(end[0][0].hypot(end[0][1]) < 41.0, "{end:?}");
        whirl.step(open(0));
        whirl.step(open(5));
        assert_eq!(patches(&whirl).len(), 6, "another begins while this one ends");
    }

    #[test]
    fn a_spark_leaves_a_bone_of_his_body() {
        let bones: Vec<_> = (0..20).map(|bone| [bone, 0, 0]).collect();
        assert_eq!(drain::spark(&bones, [496, 96, -48], 2), Some(([16, 0, 0], [10, 2, -1])));
        assert_eq!(drain::spark(&bones, [0; 3], 4).map(|(at, _)| at[0]), Some(14));
        assert_eq!(drain::spark(&bones[..16], [0; 3], 4), None);
    }
}
