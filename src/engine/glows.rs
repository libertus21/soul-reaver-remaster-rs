//! Light without a texture: the glows about bones and the lines of streaks
//! (`docs/notes/particles.md` §5).

use crate::engine::flames::{half, word, DATA, ONE};
use crate::engine::next_rooms::ScreenPart;

/// Effect types: glows of fixed sizes about one bone and along a chain, and one
/// of the table.
const TALL: u8 = 2;
const ROUND: u8 = 3;
const GLOW: u8 = 7;
/// One entry of the table, the second pointer after that of the emitters. Its
/// colours are the sixth.
const RECORD: usize = 0x18;
const TABLE: usize = 2 * 4;
const COLOURS: usize = 6 * 4;
/// A frame in milliseconds, as the original counts the time of a glow.
pub const FRAME: i32 = 33;
/// The colours that types 2 and 3 name, from 1, and the one without a name.
const NAMED: [[u8; 3]; 5] = [[16, 200, 16], [16, 16, 200], [160, 0, 24], [228, 147, 0], [16, 16, 160]];
const UNNAMED: [u8; 3] = [0x80, 0x40, 0];
/// The colour of what burns on a body, and the frames that its light takes to
/// fade once the fire is out.
pub const FIRELIGHT: [u8; 3] = [0x60, 0x49, 0];
const AFTERGLOW: i32 = 0x40;
/// In Raziel's hand as he picks up a weapon: the bone, half its size, the colour and
/// the frames.
const HAND: usize = 0x29;
const GRASP: ([i32; 2], [u8; 3], i32) = ([0x4B; 2], [0xFF, 0x54, 0], 10);
/// The sides of an oval and of a ring.
const SIDES: usize = 16;
const RING_SIDES: usize = 32;

/// A glow about one bone or along several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glow {
    bone: usize,
    /// How many bones, and how far it is from each to the next.
    count: usize,
    skip: usize,
    half: [i32; 2],
    colours: Vec<[u8; 3]>,
    /// How long it goes from one colour to the next.
    turn: i32,
    /// How many frames it shines, if it ever ends.
    pub lasts: Option<i32>,
    /// How long it takes to come and to go.
    fades: [i32; 2],
}

/// The glow of an effect. With `asked`, also one that does not work from the start.
pub fn glow(common: &[u8], [kind, a, b, c]: [u8; 4], asked: bool) -> Option<Glow> {
    let fixed = |count: u8, half, colour: u8| Glow {
        bone: usize::from(a),
        count: usize::from(count),
        skip: 1,
        half,
        colours: vec![NAMED.get(usize::from(colour).wrapping_sub(1)).copied().unwrap_or(UNNAMED)],
        turn: 0,
        lasts: None,
        fades: [0; 2],
    };
    match kind {
        TALL => return Some(fixed(1, [0x32, 0x64], b)),
        ROUND => return Some(fixed(b.max(1), [0x41; 2], c)),
        GLOW => {}
        _ => return None,
    }
    let tables = word(common, DATA)?;
    let at = word(common, tables + TABLE)? + usize::from(a) * RECORD;
    let record = common.get(at..at + RECORD)?;
    // One that waits to be asked.
    if record[0] == 0 && !asked {
        return None;
    }
    let half = |at| half(record, at).unwrap_or_default();
    let unnamed = b == 0 && c == 0;
    let (from, to) = if unnamed { (record[1], record[2]) } else { (b, c) };
    let (bone, count, skip) = match record[3] {
        0 | 1 => (if b == 0 { record[1] } else { b }, 1, 1),
        2 => (from.min(to), 2, from.abs_diff(to)),
        count => (from, if unnamed { count } else { to }, 1),
    };
    let lists = word(common, tables + COLOURS)? + 4 * usize::from(record[4]);
    let shades = usize::from(record[6]).max(1);
    let colours = common.get(lists..lists + 4 * shades)?.chunks_exact(4).map(|colour| [colour[0], colour[1], colour[2]]).collect();
    let lasts = half(0x10);
    Some(Glow {
        bone: usize::from(bone),
        count: usize::from(count),
        skip: usize::from(skip),
        half: [half(0x0C), half(if record[3] < 2 { 0x0E } else { 0x0C })],
        colours,
        turn: half(0x08) * FRAME / (shades as i32 - 1).max(1),
        lasts: (lasts > 0).then_some(lasts),
        fades: if lasts > 0 { [half(0x14) * FRAME, half(0x16) * FRAME] } else { [0; 2] },
    })
}

impl Glow {
    /// The light of a fire that goes along two bones until it is put out.
    pub fn along([from, to]: [usize; 2], half: i32) -> Self {
        Self {
            bone: from.min(to),
            count: 2,
            skip: from.abs_diff(to),
            half: [half; 2],
            colours: vec![FIRELIGHT],
            turn: 0,
            lasts: None,
            fades: [0; 2],
        }
    }

    /// The light that a wave leaves along two bones: 70 frames, of which 10 to come
    /// and 20 to go.
    pub fn touching(ends: [usize; 2], half: i32, colour: [u8; 3]) -> Self {
        Self { colours: vec![colour], lasts: Some(70), fades: [10 * FRAME, 20 * FRAME], ..Self::along(ends, half) }
    }

    /// The glow that a creature of the spectral realm has about one bone.
    pub fn about(bone: usize, half: [i32; 2]) -> Self {
        Self { bone, count: 1, half, ..Self::along([0; 2], 0) }
    }

    /// The light in Raziel's hand as he picks up a weapon. It neither comes nor goes
    /// bit by bit.
    pub fn grasp() -> Self {
        let (half, colour, lasts) = GRASP;
        Self { colours: vec![colour], lasts: Some(lasts), ..Self::about(HAND, half) }
    }

    /// The same glow in one colour.
    pub fn tinted(&self, colour: [u8; 3]) -> Self {
        Self { colours: vec![colour], ..self.clone() }
    }

    /// Put out the light of a fire `age` frames old: it fades. Other glows go on.
    pub fn put_out(&mut self, age: i32) {
        if self.lasts.is_none() && self.colours == [FIRELIGHT] {
            self.lasts = Some(age.saturating_add(AFTERGLOW));
            self.fades[1] = AFTERGLOW * FRAME;
        }
    }

    /// What it looks like after `time` milliseconds, with the bones of its object.
    /// `light` is how much of it there is, of 4096, when its object is transparent.
    pub fn shapes(&self, bones: &[[i32; 3]], time: i32, light: Option<i32>) -> Vec<Shape> {
        let light = light.unwrap_or_else(|| self.strength(time));
        let colour = self.colour(time).map(|part| (i32::from(part) * light / ONE) as u8);
        let place = |bone: usize| bones.get(bone).map(|at| at.map(|side| side as f32));
        if self.count == 1 {
            let turn = -std::f32::consts::PI * time as f32 / 1000.0;
            return place(self.bone).map(|at| Shape::Oval { at, half: self.half.map(|half| half as f32), turn, colour }).into_iter().collect();
        }
        (self.bone..self.bone + self.count.max(1) - 1)
            .filter_map(|bone| Some(Shape::Long { from: place(bone)?, to: place(bone + self.skip)?, half: self.half[0] as f32, colour }))
            .collect()
    }

    fn colour(&self, time: i32) -> [u8; 3] {
        let count = self.colours.len() as i32;
        if count < 2 || self.turn < 1 {
            return self.colours[0];
        }
        let time = time % (count * self.turn);
        let (to, way) = ((time / self.turn) as usize, time % self.turn * ONE / self.turn);
        let [from, to] = [(to + self.colours.len() - 1) % self.colours.len(), to].map(|index| self.colours[index]);
        [0, 1, 2].map(|part| ((i32::from(from[part]) * (ONE - way) + i32::from(to[part]) * way) / ONE) as u8)
    }

    fn strength(&self, time: i32) -> i32 {
        let Some(lasts) = self.lasts else { return ONE };
        let left = (lasts * FRAME - time).max(0);
        let [comes, goes] = self.fades;
        if time < comes {
            time * ONE / comes
        } else if left < goes {
            left * ONE / goes
        } else {
            ONE
        }
    }
}

/// A shape of light, in level units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// An oval that faces the camera, bright in the middle and black at the rim.
    Oval { at: [f32; 3], half: [f32; 2], turn: f32, colour: [u8; 3] },
    /// The same, along two points and half as far again past each.
    Long { from: [f32; 3], to: [f32; 3], half: f32, colour: [u8; 3] },
    /// Two bands about a place, bright between them and black at both rims.
    Ring { at: [f32; 3], turn: [[f32; 3]; 3], radii: [f32; 3], heights: [f32; 3], colour: [u8; 3] },
    /// The same facing the camera and flat: both bands go from the inner radius
    /// to the bright outer one, one over the other.
    Halo { at: [f32; 3], radii: [f32; 2], colour: [u8; 3] },
    /// A piece of a band that faces the camera, bright along its middle. `ways`
    /// is where the band goes at each end. It fades in the fog or has twice the
    /// light.
    Ribbon { ends: [[f32; 3]; 2], ways: [[f32; 3]; 2], halves: [f32; 2], colours: [[u8; 3]; 2], fog: bool },
    /// What a line between two points swept from one place to the next, bright
    /// along its middle and black at both points.
    Sheet { sweeps: [[[f32; 3]; 2]; 2], colours: [[u8; 3]; 2] },
    /// Four corners, each with its colour: two and the two beside them.
    Patch { ends: [[f32; 3]; 4], colours: [[u8; 3]; 4] },
    /// A line two units wide, with a colour at each end.
    Line { ends: [[f32; 3]; 2], colours: [[u8; 3]; 2] },
}

/// A shape in the picture, and the part of the screen it is limited to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beam {
    pub shape: Shape,
    pub part: Option<ScreenPart>,
}

/// A corner of a triangle of light. Only some shapes fade in the fog, and some
/// have twice the light of their colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corner {
    pub at: [f32; 3],
    pub colour: [u8; 3],
    pub fog: bool,
    pub twice: bool,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The triangles of an oval, with its rim at each angle.
fn oval(middle: [f32; 3], colour: [u8; 3], fog: bool, rim: impl Fn(f32) -> [f32; 3]) -> Vec<Corner> {
    let rim = |side: usize| Corner { at: rim(side as f32 / SIDES as f32 * std::f32::consts::TAU), colour: [0; 3], fog, twice: false };
    (0..SIDES).flat_map(|side| [Corner { at: middle, colour, fog, twice: false }, rim(side), rim(side + 1)]).collect()
}

impl Shape {
    /// The same ring with this much of its light, of 4096.
    pub fn dimmed(self, light: i32) -> Self {
        match self {
            Shape::Ring { at, turn, radii, heights, colour } => Shape::Ring { at, turn, radii, heights, colour: colour.map(|part| (i32::from(part) * light / ONE) as u8) },
            other => other,
        }
    }

    pub fn moved(self, shift: [i32; 3]) -> Self {
        let moved = |at: [f32; 3]| [0, 1, 2].map(|axis| at[axis] + shift[axis] as f32);
        match self {
            Shape::Oval { at, half, turn, colour } => Shape::Oval { at: moved(at), half, turn, colour },
            Shape::Long { from, to, half, colour } => Shape::Long { from: moved(from), to: moved(to), half, colour },
            Shape::Ring { at, turn, radii, heights, colour } => Shape::Ring { at: moved(at), turn, radii, heights, colour },
            Shape::Halo { at, radii, colour } => Shape::Halo { at: moved(at), radii, colour },
            Shape::Ribbon { ends, ways, halves, colours, fog } => Shape::Ribbon { ends: ends.map(moved), ways, halves, colours, fog },
            Shape::Sheet { sweeps, colours } => Shape::Sheet { sweeps: sweeps.map(|ends| ends.map(moved)), colours },
            Shape::Patch { ends, colours } => Shape::Patch { ends: ends.map(moved), colours },
            Shape::Line { ends, colours } => Shape::Line { ends: ends.map(moved), colours },
        }
    }

    /// Its triangles, for a camera whose unit axes point right, up and ahead.
    pub fn corners(&self, [right, up, ahead]: [[f32; 3]; 3]) -> Vec<Corner> {
        let off = |at: [f32; 3], [x, y]: [f32; 2], z: f32| [0, 1, 2].map(|axis| at[axis] + right[axis] * x + up[axis] * y + ahead[axis] * z);
        match *self {
            Shape::Oval { at, half, turn, colour } => oval(at, colour, true, |angle| {
                let (x, y, (sin, cos)) = (half[0] * angle.cos(), half[1] * angle.sin(), turn.sin_cos());
                off(at, [x * cos - y * sin, x * sin + y * cos], 0.0)
            }),
            Shape::Long { from, to, half, colour } => {
                let way = [0, 1, 2].map(|axis| to[axis] - from[axis]);
                let seen = [dot(way, right), dot(way, up)];
                let long = seen[0].hypot(seen[1]);
                let half = half.min(long);
                let [x, y] = seen.map(|side| side / long.max(f32::EPSILON));
                // All of it lies as near as its nearer end, before its object.
                let middle = off([0, 1, 2].map(|axis| (from[axis] + to[axis]) / 2.0), [0.0; 2], -dot(way, ahead).abs());
                oval(middle, colour, false, |angle| {
                    let (aside, along) = (half * angle.sin(), long * angle.cos());
                    off(middle, [x * along + y * aside, y * along - x * aside], 0.0)
                })
            }
            Shape::Ring { at, turn, radii, heights, colour } => {
                let corner = |circle: usize, side: usize| {
                    let (sin, cos) = (side as f32 / RING_SIDES as f32 * std::f32::consts::TAU).sin_cos();
                    let point = [radii[circle] * cos, radii[circle] * sin, heights[circle]];
                    Corner { at: [0, 1, 2].map(|row| at[row] + dot(turn[row], point)), colour: if circle == 1 { colour } else { [0; 3] }, fog: true, twice: false }
                };
                let band = |inner: usize, side: usize| [(inner, side), (inner, side + 1), (inner + 1, side), (inner + 1, side), (inner, side + 1), (inner + 1, side + 1)];
                (0..RING_SIDES).flat_map(|side| [band(0, side), band(1, side)]).flatten().map(|(circle, side)| corner(circle, side)).collect()
            }
            Shape::Halo { at, radii: [inner, outer], colour } => {
                let turn = [0, 1, 2].map(|row| [right[row], up[row], ahead[row]]);
                Shape::Ring { at, turn, radii: [inner, outer, inner], heights: [0.0; 3], colour }.corners([right, up, ahead])
            }
            Shape::Ribbon { ends, ways, halves, colours, fog } => {
                let corner = |end: usize, side: f32| {
                    let [x, y] = [dot(ways[end], right), dot(ways[end], up)];
                    let wide = halves[end] * side / x.hypot(y).max(f32::EPSILON);
                    Corner { at: off(ends[end], [-y * wide, x * wide], 0.0), colour: if side == 0.0 { colours[end] } else { [0; 3] }, fog, twice: !fog }
                };
                let band = |side: f32| [(0, side), (1, side), (0, 0.0), (0, 0.0), (1, side), (1, 0.0)];
                [band(-1.0), band(1.0)].into_iter().flatten().map(|(end, side)| corner(end, side)).collect()
            }
            Shape::Sheet { sweeps, colours } => {
                let corner = |time: usize, side: usize| {
                    let [from, to] = sweeps[time];
                    let at = [from, [0, 1, 2].map(|axis| (from[axis] + to[axis]) / 2.0), to][side];
                    Corner { at, colour: if side == 1 { colours[time] } else { [0; 3] }, fog: true, twice: false }
                };
                let band = |side: usize| [(0, side), (1, side), (0, side + 1), (0, side + 1), (1, side), (1, side + 1)];
                [band(0), band(1)].into_iter().flatten().map(|(time, side)| corner(time, side)).collect()
            }
            Shape::Patch { ends, colours } => [0, 1, 2, 2, 1, 3].map(|corner| Corner { at: ends[corner], colour: colours[corner], fog: true, twice: false }).to_vec(),
            Shape::Line { ends, colours } => {
                let way = [0, 1, 2].map(|axis| ends[1][axis] - ends[0][axis]);
                let [x, y] = [dot(way, right), dot(way, up)];
                let long = x.hypot(y).max(f32::EPSILON);
                let corner = |end: usize, side: f32| Corner { at: off(ends[end], [-y / long * side, x / long * side], 0.0), colour: colours[end], fog: false, twice: false };
                vec![corner(0, -1.0), corner(1, -1.0), corner(0, 1.0), corner(0, 1.0), corner(1, -1.0), corner(1, 1.0)]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AXES: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]];

    /// Tables with one glow, entry 1, and three colours from the fifth.
    fn common(manner: u8, starts: u8) -> Vec<u8> {
        let mut data = vec![0; 0x200];
        let mut put = |at: usize, bytes: &[u8]| data[at..at + bytes.len()].copy_from_slice(bytes);
        put(DATA, &[0x40, 0]);
        put(0x40 + TABLE, &[0x80, 0]);
        put(0x40 + COLOURS, &[0x00, 1]);
        put(0x80 + RECORD, &[starts, 7, 9, manner, 5, 0, 3, 0, 20, 0, 0, 0, 100, 0, 50, 0, 10, 0, 0, 0, 2, 0, 5, 0]);
        put(0x114, &[200, 0, 0, 0, 0, 100, 0, 0, 0, 0, 40, 0]);
        data
    }

    #[test]
    fn the_light_of_a_fire_stays_until_it_is_put_out_and_then_fades() {
        let mut fire = Glow::along([9, 4], 160);
        let bones = [[0; 3]; 10];
        let colour = |fire: &Glow, frame: i32| match fire.shapes(&bones, frame * FRAME, None)[..] {
            [Shape::Long { half: 160.0, colour, .. }] => colour,
            ref other => panic!("{other:?}"),
        };
        assert_eq!((fire.bone, fire.skip, colour(&fire, 9000)), (4, 5, FIRELIGHT));
        fire.put_out(300);
        fire.put_out(900);
        assert_eq!((fire.lasts, colour(&fire, 300), colour(&fire, 332)), (Some(364), FIRELIGHT, [0x30, 0x24, 0]));
    }

    #[test]
    fn a_glow_comes_from_the_table_and_its_object_may_name_the_bones() {
        let one = glow(&common(1, 1), [GLOW, 1, 0, 0], false).unwrap();
        assert_eq!((one.bone, one.count, one.half, one.lasts, one.fades), (7, 1, [100, 50], Some(10), [66, 165]));
        assert_eq!((one.colours.len(), one.turn), (3, 20 * FRAME / 2));
        assert_eq!(glow(&common(1, 1), [GLOW, 1, 4, 0], false).unwrap().bone, 4);
        let pair = |b, c| glow(&common(2, 1), [GLOW, 1, b, c], false).map(|glow| (glow.bone, glow.count, glow.skip, glow.half)).unwrap();
        assert_eq!((pair(0, 0), pair(12, 4)), ((7, 2, 2, [100; 2]), (4, 2, 8, [100; 2])));
        let chain = |b, c| glow(&common(5, 1), [GLOW, 1, b, c], false).map(|glow| (glow.bone, glow.count, glow.skip)).unwrap();
        assert_eq!((chain(0, 0), chain(3, 4)), ((7, 5, 1), (3, 4, 1)));
        assert_eq!((glow(&common(1, 0), [GLOW, 1, 0, 0], false), glow(&common(1, 0), [GLOW, 1, 0, 0], true)), (None, Some(one)));
        let fixed = |effect| glow(&[], effect, false).map(|glow| (glow.bone, glow.count, glow.half, glow.colours[0])).unwrap();
        assert_eq!((fixed([TALL, 6, 4, 0]), fixed([ROUND, 6, 3, 0])), ((6, 1, [50, 100], [228, 147, 0]), (6, 3, [65; 2], UNNAMED)));
        assert_eq!(glow(&common(1, 1), [5, 1, 0, 0], true), None);
    }

    #[test]
    fn the_light_of_a_wave_comes_stays_and_goes() {
        let glow = Glow::touching([2, 0], 0x80, [0, 0, 200]);
        assert_eq!((glow.bone, glow.skip, glow.lasts), (0, 2, Some(70)));
        assert_eq!([0, 5, 10, 50, 60, 70].map(|frame| glow.strength(frame * FRAME)), [0, 2048, ONE, ONE, 2048, 0]);
    }

    #[test]
    fn the_light_of_a_grasp_is_whole_from_first_to_last() {
        let glow = Glow::grasp();
        assert_eq!((glow.bone, glow.lasts), (41, Some(10)));
        assert_eq!([0, 5, 10].map(|frame| glow.strength(frame * FRAME)), [ONE; 3]);
        let bones = [[10, 20, 30]; 42];
        assert!(matches!(glow.shapes(&bones, 0, None)[..], [Shape::Oval { half: [75.0, 75.0], colour: [0xFF, 0x54, 0], .. }]));
    }

    #[test]
    fn a_glow_goes_from_colour_to_colour_and_comes_and_goes() {
        let one = glow(&common(1, 1), [GLOW, 1, 0, 0], false).unwrap();
        assert_eq!([0, 33, 66, 165, 248, 330].map(|time| one.strength(time)), [0, 2048, ONE, ONE, 82 * ONE / 165, 0]);
        // From the last colour to the first, and on.
        assert_eq!([0, 165, 330, 495, 990].map(|time| one.colour(time)), [[0, 0, 40], [100, 0, 20], [200, 0, 0], [100, 50, 0], [0, 0, 40]]);
        let bones = [[10, 20, 30]; 8];
        let shapes = one.shapes(&bones, 100, None);
        assert!(matches!(shapes[..], [Shape::Oval { at: [10.0, 20.0, 30.0], half: [100.0, 50.0], .. }]));
        assert!(one.shapes(&bones[..7], 100, None).is_empty());
        assert_eq!(glow(&common(5, 1), [GLOW, 1, 2, 4], false).unwrap().shapes(&bones, 100, None).len(), 3);
    }

    #[test]
    fn the_shapes_face_the_camera() {
        let disc = Shape::Oval { at: [1.0, 2.0, 3.0], half: [4.0, 8.0], turn: 0.0, colour: [9; 3] }.corners(AXES);
        assert_eq!((disc.len(), disc[0].at, disc[0].colour, disc[1].at, disc[1].colour), (48, [1.0, 2.0, 3.0], [9; 3], [5.0, 2.0, 3.0], [0; 3]));
        // From 0 to 10 across and 6 deep: 5 past both, and as near as it goes.
        let long = Shape::Long { from: [0.0; 3], to: [10.0, 6.0, 0.0], half: 50.0, colour: [9; 3] }.corners(AXES);
        assert_eq!((long[0].at, long[1].at), ([5.0, -3.0, 0.0], [15.0, -3.0, 0.0]));
        assert!((long[13].at[2].abs() - 10.0).abs() < 0.01, "no wider than long: {:?}", long[13].at);
        let turn = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let ring = Shape::Ring { at: [1.0, 2.0, 3.0], turn, radii: [10.0, 20.0, 30.0], heights: [5.0, 6.0, 7.0], colour: [9; 3] }.corners(AXES);
        assert_eq!((ring.len(), ring[0].at, ring[0].colour, ring[2].at, ring[2].colour), (32 * 12, [1.0, 12.0, 8.0], [0; 3], [1.0, 22.0, 9.0], [9; 3]));
        let halo = Shape::Halo { at: [1.0, 2.0, 3.0], radii: [10.0, 20.0], colour: [9; 3] }.corners(AXES);
        assert_eq!((halo.len(), halo[0].at, halo[0].colour, halo[2].at, halo[2].colour), (32 * 12, [11.0, 2.0, 3.0], [0; 3], [21.0, 2.0, 3.0], [9; 3]));
        assert!(halo.iter().all(|corner| corner.at[1] == 2.0), "it faces the camera");
        let ribbon = Shape::Ribbon { ends: [[0.0; 3], [10.0, 0.0, 0.0]], ways: [[2.0, 0.0, 0.0]; 2], halves: [1.0, 4.0], colours: [[1; 3], [2; 3]], fog: false }.corners(AXES);
        assert_eq!((ribbon.len(), ribbon[1].at, ribbon[1].colour, ribbon[5].at, ribbon[5].colour), (12, [10.0, 0.0, -4.0], [0; 3], [10.0, 0.0, 0.0], [2; 3]));
        let sheet = Shape::Sheet { sweeps: [[[0.0; 3], [10.0, 0.0, 0.0]], [[0.0, 5.0, 0.0], [10.0, 5.0, 0.0]]], colours: [[1; 3], [2; 3]] }.corners(AXES);
        assert_eq!((sheet.len(), sheet[0].colour, sheet[2].at, sheet[2].colour, sheet[5].at, sheet[5].colour), (12, [0; 3], [5.0, 0.0, 0.0], [1; 3], [5.0, 5.0, 0.0], [2; 3]));
        let line = Shape::Line { ends: [[0.0; 3], [10.0, 0.0, 0.0]], colours: [[1; 3], [2; 3]] }.corners(AXES);
        assert_eq!(line.iter().map(|corner| (corner.at[0], corner.at[2], corner.colour[0])).collect::<Vec<_>>()[..3], [(0.0, -1.0, 1), (10.0, -1.0, 2), (0.0, 1.0, 1)]);
        assert_eq!(Shape::Line { ends: [[0.0; 3]; 2], colours: [[1; 3]; 2] }.moved([1, 2, 3]), Shape::Line { ends: [[1.0, 2.0, 3.0]; 2], colours: [[1; 3]; 2] });
    }
}
