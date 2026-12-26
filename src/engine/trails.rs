//! The light that a blow leaves behind it, and the cones of light between two
//! bones (`docs/notes/particles.md` §9 and §10).

use crate::engine::flames::{half, ONE};
use crate::engine::glows::Shape;
use crate::engine::spells::{colour, record};
use crate::player_moves::TrailRecord;

/// Effect types, the table of the trails and the one of the colours.
const TRAIL: u8 = 6;
const CONE: u8 = 13;
const TRAILS: (usize, usize) = (1, 0x14);
const COLOURS: (usize, usize) = (6, 4);
/// A cone has this many parts. Half of its width, and what its length adds at
/// the far end.
const PARTS: usize = 32;
const WIDTH: f32 = 96.0;
const WIDENS: f32 = 1056.0 / 8192.0;

/// A trail, with where its bones were in the last frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Trail {
    record: TrailRecord,
    was: Option<[[f32; 3]; 2]>,
}

/// The trail of an effect. With `asked`, also one that does not work from the start.
pub fn trail(common: &[u8], [kind, entry, ..]: [u8; 4], asked: bool) -> Option<Trail> {
    let record = record(common, TRAILS, entry).filter(|record| kind == TRAIL && (asked || record[1] != 0))?;
    let half = |at| half(record, at).unwrap_or_default();
    Trail::of(TrailRecord {
        bones: [usize::from(record[2]), usize::from(record[3])],
        lasts: (half(6) > 0).then_some(half(6)),
        stays: half(8),
        gone: half(10),
        colours: [colour(record, 12), colour(record, 16)],
    })
}

impl Trail {
    /// The second bone has to come after the first, or there is none.
    pub fn of(record: TrailRecord) -> Option<Self> {
        (record.bones[0] < record.bones[1] && record.stays > 0).then_some(Self { record, was: None })
    }

    pub fn lasts(&self) -> Option<i32> {
        self.record.lasts
    }

    /// One frame: what its bones swept since the last one.
    pub fn step(&mut self, bones: &[[i32; 3]]) -> Option<Sweep> {
        let [from, to] = self.record.bones.map(|bone| bones.get(bone).map(|at| at.map(|side| side as f32)));
        let now = [from?, to?];
        let was = self.was.replace(now)?;
        Some(Sweep { sweeps: [now, was], record: self.record, age: 0 })
    }
}

/// What a trail left in one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Sweep {
    sweeps: [[[f32; 3]; 2]; 2],
    record: TrailRecord,
    age: i32,
}

impl Sweep {
    /// One frame; `false` once it is gone.
    pub fn step(&mut self) -> bool {
        self.age += 1;
        self.age < self.record.stays
    }

    /// Its light in the picture of `tick`. Two ticks make a frame.
    pub fn shape(&self, tick: u64) -> Shape {
        let TrailRecord { stays, gone, colours: [first, second], .. } = self.record;
        let age = (self.age as f32 - if tick % 2 == 0 { 0.5 } else { 0.0 }).max(0.0);
        let turned = (age * (ONE / stays) as f32 / ONE as f32).min(1.0);
        let fades = ((ONE - gone) / stays) as f32;
        // Its older edge is one frame ahead.
        let colours = [0.0, 1.0].map(|ahead| {
            let left = (1.0 - (gone as f32 + fades * (age + ahead)) / ONE as f32).clamp(0.0, 1.0);
            [0, 1, 2].map(|part| ((f32::from(first[part]) * (1.0 - turned) + f32::from(second[part]) * turned) * left) as u8)
        });
        Shape::Sheet { sweeps: self.sweeps, colours }
    }
}

/// A cone of light from one bone to another.
#[derive(Debug, Clone, PartialEq)]
pub struct Cone {
    bones: [usize; 2],
    colour: [u8; 3],
}

pub fn cone(common: &[u8], [kind, from, to, entry]: [u8; 4]) -> Option<Cone> {
    let colours = record(common, COLOURS, entry).filter(|_| kind == CONE)?;
    Some(Cone { bones: [usize::from(from), usize::from(to)], colour: colour(colours, 0) })
}

impl Cone {
    /// Its light grows to its middle and goes again.
    pub fn shapes(&self, bones: &[[i32; 3]]) -> Vec<Shape> {
        let [Some(from), Some(to)] = self.bones.map(|bone| bones.get(bone).map(|at| at.map(|side| side as f32))) else { return Vec::new() };
        let way = [0, 1, 2].map(|axis| to[axis] - from[axis]);
        let long = way.iter().map(|side| side * side).sum::<f32>().sqrt();
        let at = |part: usize| part as f32 / PARTS as f32;
        let point = |part: usize| [0, 1, 2].map(|axis| from[axis] + way[axis] * at(part));
        let half = |part: usize| WIDTH + long * WIDENS * at(part);
        let shine = |part: usize| self.colour.map(|colour| (f32::from(colour) * (1.0 - (1.0 - 2.0 * at(part)).abs())) as u8);
        let piece = |part: usize| Shape::Ribbon {
            ends: [part, part + 1].map(point),
            ways: [way; 2],
            halves: [part, part + 1].map(half),
            colours: [part, part + 1].map(shine),
            fog: true,
        };
        (0..PARTS).map(piece).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::flames::DATA;

    fn common((table, size): (usize, usize), entry: &[u8]) -> Vec<u8> {
        let mut data = vec![0; 0x200];
        data[DATA] = 0x40;
        data[0x40 + 4 * table] = 0x80;
        data[0x80 + size..][..entry.len()].copy_from_slice(entry);
        data
    }

    #[test]
    fn a_trail_leaves_what_its_bones_swept() {
        let entry = [0, 0, 0, 1, 0, 0, 2, 0, 4, 0, 0, 8, 200, 100, 0, 0, 0, 100, 0, 0];
        let data = common(TRAILS, &entry);
        assert_eq!(trail(&data, [TRAIL, 1, 0, 0], false), None, "it waits to be asked");
        let mut one = trail(&data, [TRAIL, 1, 0, 0], true).unwrap();
        assert_eq!(one.lasts(), Some(2));
        assert_eq!(one.step(&[[0; 3], [0, 0, 9]]), None);
        assert_eq!(one.step(&[[5, 0, 0]]), None, "a bone is missing");
        let mut sweep = one.step(&[[5, 0, 0], [5, 0, 9]]).unwrap();
        let sweeps = [[[5.0, 0.0, 0.0], [5.0, 0.0, 9.0]], [[0.0; 3], [0.0, 0.0, 9.0]]];
        // Half of its light is gone from the start, and an eighth each frame.
        assert_eq!(sweep.shape(1), Shape::Sheet { sweeps, colours: [[100, 50, 0], [75, 37, 0]] });
        assert!(sweep.step() && sweep.step());
        assert_eq!(sweep.shape(1), Shape::Sheet { sweeps, colours: [[25, 25, 0], [12, 12, 0]] });
        assert!(sweep.step() && !sweep.step());
        // Bones the wrong way round leave nothing.
        assert_eq!(Trail::of(TrailRecord { bones: [3, 0], stays: 4, ..TrailRecord::default() }), None);
    }

    #[test]
    fn a_cone_is_brightest_in_its_middle() {
        let data = common(COLOURS, &[80, 40, 0, 0]);
        let shapes = cone(&data, [CONE, 0, 1, 1]).unwrap().shapes(&[[0; 3], [0, 0, 1024]]);
        let part = |at: usize| match shapes[at] {
            Shape::Ribbon { ends, halves, colours, fog: true, .. } => (ends[1][2], halves[1], colours[1]),
            ref other => panic!("{other:?}"),
        };
        assert_eq!((shapes.len(), part(15), part(31)), (32, (512.0, 162.0, [80, 40, 0]), (1024.0, 228.0, [0; 3])));
        assert!(cone(&data, [CONE, 0, 9, 1]).unwrap().shapes(&[[0; 3]]).is_empty());
    }
}
