//! The dark oval on the floor under Raziel and the monsters
//! (`docs/notes/shadows.md`).

use crate::engine::next_rooms::ScreenPart;

/// How far above the feet and how far below them the floor is looked for.
pub const ABOVE: i32 = 0x100;
pub const BELOW: i32 = 0x500;
/// A monster this far over the floor falls, and has none.
pub const MONSTER_BELOW: i32 = 0xA0;
/// The bones of Raziel that it lies between.
pub const RAZIEL_FEET: [usize; 2] = [12, 8];
/// How much of the light it takes in its middle, of 255. None at its rim.
pub const DARK: u8 = 0xC0;

const SIDES: usize = 16;
const OVER_THE_FLOOR: i32 = 2;
/// It is at least this long, and at most this wide, from the middle.
const LEAST: f32 = 64.0;
const WIDEST: f32 = 100.0;

/// Which bones of a body its shadow lies between, and how high the floor is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Under {
    pub feet: [usize; 2],
    pub floor: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    middle: [f32; 3],
    /// From the middle to the rim, along the feet and across.
    along: [f32; 2],
    across: [f32; 2],
    pub part: Option<ScreenPart>,
}

impl Shadow {
    /// The shadow of a body whose feet are at these places.
    pub fn new(feet: [[i32; 3]; 2], floor: i32, part: Option<ScreenPart>) -> Self {
        let [one, other] = feet.map(|foot| [foot[0] as f32, foot[1] as f32]);
        let way = [other[0] - one[0], other[1] - one[1]];
        let apart = way[0].hypot(way[1]);
        let way = if apart > 0.0 { way.map(|side| side / apart) } else { [0.0, 1.0] };
        let long = apart.max(LEAST);
        let wide = long.min(WIDEST);
        Self {
            middle: [(one[0] + other[0]) / 2.0, (one[1] + other[1]) / 2.0, (floor + OVER_THE_FLOOR) as f32],
            along: way.map(|side| side * long),
            across: [-way[1] * wide, way[0] * wide],
            part,
        }
    }

    pub fn moved(mut self, shift: [i32; 3]) -> Self {
        (0..3).for_each(|axis| self.middle[axis] += shift[axis] as f32);
        self
    }

    /// The corners of its triangles, and how dark each one is.
    pub fn corners(&self) -> Vec<([f32; 3], u8)> {
        let [x, y, z] = self.middle;
        let rim = |side: usize| {
            let (sin, cos) = (side as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
            ([x + self.along[0] * cos + self.across[0] * sin, y + self.along[1] * cos + self.across[1] * sin, z], 0)
        };
        (0..SIDES).flat_map(|side| [(self.middle, DARK), rim(side), rim(side + 1)]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_an_oval_along_the_feet_and_dark_in_the_middle() {
        let reach = |shadow: Shadow| {
            let corners = shadow.corners();
            assert_eq!(corners.len(), 48);
            assert_eq!(corners[0], (shadow.middle, DARK));
            assert!(corners.iter().all(|(at, dark)| (*at == shadow.middle) == (*dark == DARK)));
            [0, 1].map(|axis| corners.iter().map(|(at, _)| (at[axis] - shadow.middle[axis]).abs()).fold(0.0, f32::max).round() as i32)
        };
        let feet = |apart: i32| Shadow::new([[10, 20, 90], [10 + apart, 20, 60]], 50, None);
        assert_eq!(feet(300).middle, [160.0, 20.0, 52.0]);
        assert_eq!(reach(feet(300)), [300, 100], "as long as the feet are apart, and no wider than 100");
        assert_eq!(reach(feet(80)), [80, 80]);
        assert_eq!(reach(feet(0)), [64, 64], "never smaller");
        assert_eq!(feet(300).moved([1, 2, 3]).middle, [161.0, 22.0, 55.0]);
    }
}
