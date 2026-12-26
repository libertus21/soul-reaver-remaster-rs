//! Rings, bolts and flashes of the whole screen, from the tables of the
//! `particle` object (`docs/notes/particles.md` §6 to §8).

use std::f32::consts::{PI, TAU};

use crate::engine::flames::{half, word, DATA};
use crate::engine::glows::Shape;

/// Effect types.
const BOLT: u8 = 14;
const ASKED_RING: u8 = 15;
const FLASH: u8 = 16;
const RING: u8 = 18;
/// Their tables, by number, and how long an entry is.
const BOLTS: (usize, usize) = (3, 0x28);
const RINGS: (usize, usize) = (4, 0x30);
const TRAILS: (usize, usize) = (1, 0x14);
const GLOWS: (usize, usize) = (2, 0x18);
const FLASHES: (usize, usize) = (5, 0x0C);
/// The life of a ring that does not end with its size.
const STAYS: i32 = -99;
/// A ring that does not end in this many frames has no end.
const LONG: i32 = 0x4000;

/// Where a bone is and how it is turned: the rows of its matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub at: [i32; 3],
    pub turn: [[f32; 3]; 3],
}

impl Place {
    pub const fn level(at: [i32; 3]) -> Self {
        Self { at, turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] }
    }

    pub fn point(&self, point: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|row| self.at[row] as f32 + (0..3).map(|axis| self.turn[row][axis] * point[axis]).sum::<f32>())
    }
}

pub fn record(common: &[u8], (table, size): (usize, usize), entry: u8) -> Option<&[u8]> {
    let at = word(common, word(common, DATA)? + 4 * table)? + usize::from(entry) * size;
    common.get(at..at + size)
}

pub fn colour(record: &[u8], at: usize) -> [u8; 3] {
    [record[at], record[at + 1], record[at + 2]]
}

/// Whether an effect of the tables is on what its object carries, and not on itself.
pub fn on_carried(common: &[u8], [kind, entry, ..]: [u8; 4]) -> bool {
    let (table, at) = match kind {
        5 => ((0, 0x30), 0x1F),
        6 => (TRAILS, 5),
        7 => (GLOWS, 5),
        BOLT => (BOLTS, 1),
        ASKED_RING | RING => (RINGS, 1),
        _ => return false,
    };
    record(common, table, entry).is_some_and(|record| record[at] != 0)
}

fn named(asked: u8, record: u8) -> usize {
    usize::from(if asked == 0 { record } else { asked })
}

/// A circle of light that grows or shrinks.
#[derive(Debug, Clone, PartialEq)]
pub struct Ring {
    /// The bone it goes with. Without one it stays where `bone` was.
    follows: Option<usize>,
    bone: usize,
    offset: [i32; 3],
    started: Option<[i32; 3]>,
    radius: f32,
    /// The middle and the outer circle, from the inner one.
    widths: [f32; 2],
    heights: [f32; 3],
    end: f32,
    fades: f32,
    speed: f32,
    gain: f32,
    /// How much taller it gets in a frame, up and down.
    swells: f32,
    colours: [[u8; 3]; 2],
    flickers: bool,
    pub lasts: Option<i32>,
}

/// The ring of an effect. With `asked`, also one that does not work from the start.
pub fn ring(common: &[u8], [kind, entry, bone, follows]: [u8; 4], asked: bool) -> Option<Ring> {
    if kind != RING && (kind != ASKED_RING || !asked) {
        return None;
    }
    let record = record(common, RINGS, entry)?;
    let half = |at| half(record, at).unwrap_or_default();
    let real = |at| half(at) as f32;
    let fixed = |at| word(record, at).unwrap_or_default() as u32 as i32 as f32;
    let follows = if follows == 0 { half(0x0A) } else { i32::from(follows) };
    let mut ring = Ring {
        follows: usize::try_from(follows).ok(),
        bone: named(bone, record[0x0C]),
        offset: [half(0x04), half(0x06), half(0x08) + 11],
        started: None,
        radius: real(0x0E),
        widths: [real(0x10), real(0x12)],
        heights: [0x20, 0x22, 0x24].map(real),
        end: real(0x14),
        fades: real(0x16),
        speed: fixed(0x18),
        gain: fixed(0x1C) / 4096.0,
        swells: 0.0,
        colours: [colour(record, 0x28), colour(record, 0x2C)],
        flickers: record[0x26] != 0,
        lasts: None,
    };
    let life = half(0x02);
    let last = if life > 0 { life } else { LONG };
    ring.lasts = match life {
        STAYS => None,
        _ => (1..last).find(|frame| ring.done(*frame as f32)).or((life > 0).then_some(life)),
    };
    Some(ring)
}

impl Ring {
    /// One that closes around a bone at 16 a frame, and is black outside.
    pub fn closing(bone: usize, radius: f32, fades: f32, heights: [f32; 3], colour: [u8; 3]) -> Self {
        Self {
            follows: Some(bone),
            bone,
            offset: [0; 3],
            started: None,
            radius,
            widths: [0.0; 2],
            heights,
            end: 0.0,
            fades,
            speed: -16.0,
            gain: 0.0,
            swells: 0.0,
            colours: [colour, [0; 3]],
            flickers: false,
            lasts: Some((radius / 16.0) as i32),
        }
    }

    /// One that stays where it begins and grows, slower and slower. `sizes` are
    /// those it begins with, fades from and ends at.
    pub fn growing(sizes: [f32; 3], widths: [f32; 2], heights: [f32; 3], (speed, swells): (f32, f32), colour: [u8; 3], flickers: bool) -> Self {
        let [radius, fades, end] = sizes;
        Self { follows: None, bone: 0, offset: [0; 3], started: None, radius, widths, heights, end, fades, speed, gain: -0.5, swells, colours: [colour, [0; 3]], flickers, lasts: None }
    }

    /// Its size after this many frames, and how fast it changes then.
    pub fn size(&self, frames: f32) -> (f32, f32) {
        (self.radius + self.speed * frames + self.gain * frames * (frames - 1.0) / 2.0, self.speed + self.gain * frames)
    }

    pub fn done(&self, frames: f32) -> bool {
        let (size, speed) = self.size(frames);
        speed > 0.0 && size > self.end || speed < 0.0 && size < self.end
    }

    /// Keep where its bone is when it starts.
    pub fn start(&mut self, bones: &[Place]) {
        if self.started.is_none() {
            self.started = bones.get(self.bone).map(|bone| bone.at);
        }
    }

    pub fn shape(&self, bones: &[Place], frames: f32, frame: u64) -> Option<Shape> {
        let place = match self.follows {
            Some(bone) => *bones.get(bone)?,
            None => {
                let at = self.started.or_else(|| bones.get(self.bone).map(|bone| bone.at))?;
                Place::level([0, 1, 2].map(|axis| at[axis] + self.offset[axis]))
            }
        };
        let (size, speed) = self.size(frames);
        let [first, second] = self.colours;
        let mut colour = first.map(f32::from);
        if size > self.fades {
            // Towards the end when it grows, and from the start when it shrinks.
            let whole = if speed < 0.0 { self.radius } else { self.end } - self.fades;
            let way = if whole == 0.0 { 1.0 } else { (size - self.fades) / whole };
            colour = [0, 1, 2].map(|part| if way < 1.0 { f32::from(first[part]) * (1.0 - way) + f32::from(second[part]) * way } else { 0.0 });
        }
        let [mut middle, outer] = self.widths;
        let mut heights = self.heights;
        heights[0] -= self.swells * frames;
        heights[2] += self.swells * frames;
        if self.flickers {
            (middle, heights[1]) = (outer, heights[2]);
            let sway = |turn: u64| {
                let step = (frame * turn >> 4 & 0xFF) as f32;
                (if step < 128.0 { step + 64.0 } else { 319.0 - step }) / 512.0
            };
            colour = [colour[0] * sway(11), colour[1] * sway(7), colour[2] * sway(5)];
        }
        Some(Shape::Ring { at: place.at.map(|side| side as f32), turn: place.turn, radii: [size, size + middle, size + outer], heights, colour: colour.map(|part| part as u8) })
    }
}

/// A bolt between two bones.
#[derive(Debug, Clone, PartialEq)]
pub struct Bolt {
    ends: [(usize, [f32; 3]); 2],
    /// The bone in whose space it winds, if it does.
    winds: Option<usize>,
    steps: usize,
    phase: i32,
    turns: i32,
    sway: f32,
    jitter: i32,
    /// The wide light and the narrow one: half of their width and their colour.
    lights: [(f32, [u8; 3]); 2],
    /// Red and blue change places with the Soul Reaver of fire.
    fiery: bool,
    pub lasts: Option<i32>,
}

pub fn bolt(common: &[u8], [kind, entry, from, to]: [u8; 4]) -> Option<Bolt> {
    let record = record(common, BOLTS, entry).filter(|_| kind == BOLT)?;
    let half = |at| half(record, at).unwrap_or_default();
    let real = |at| half(at) as f32;
    // One without life or without a line.
    if half(0x02) == 0 || record[0x17] == 0 {
        return None;
    }
    Some(Bolt {
        ends: [(named(from, record[0x0E]), [0x08, 0x0A, 0x0C].map(real)), (named(to, record[0x0F]), [0x10, 0x12, 0x14].map(real))],
        winds: usize::try_from(record[0x16] as i8).ok(),
        steps: usize::from(record[0x17]),
        phase: half(0x04),
        turns: half(0x06),
        sway: real(0x1C),
        jitter: half(0x1E),
        lights: [(real(0x18), colour(record, 0x24)), (real(0x1A), colour(record, 0x20))],
        fiery: record[0] == 1,
        lasts: (half(0x02) > 0).then_some(half(0x02)),
    })
}

impl Bolt {
    /// The same when the Soul Reaver is that of fire.
    pub fn in_fire(mut self) -> Self {
        if self.fiery {
            self.lights.iter_mut().for_each(|(_, colour)| colour.swap(0, 2));
        }
        self
    }

    /// The same between two places of its own: the first two it is given.
    pub fn joining(self) -> Self {
        Self { ends: [(0, [0.0; 3]), (1, [0.0; 3])], winds: None, ..self }
    }

    /// The band between one that drinks a life and its victim, in a slow wave.
    pub fn drain() -> Self {
        let light = (96.0, [0x60, 0x60, 0xD0]);
        Self { ends: [(0, [0.0; 3]), (1, [0.0; 3])], winds: None, steps: 24, phase: 0, turns: 0x50, sway: 80.0, jitter: 1, lights: [(0.0, [0; 3]), light], fiery: false, lasts: None }
    }

    /// One that winds along a bone from where it is, with these lights.
    pub fn winding(bone: usize, length: f32, steps: usize, phase: i32, lights: [(f32, [u8; 3]); 2]) -> Self {
        let ends = [(bone, [0.0; 3]), (bone, [0.0, 0.0, length])];
        Self { ends, winds: Some(bone), steps, phase, turns: 0, sway: crate::engine::reaver::SWAY, jitter: 0, lights, fiery: false, lasts: None }
    }

    /// Its light after `age` frames, `way` from what `chance` made of it in the
    /// last frame to what it makes of it in this one.
    pub fn shapes(&self, bones: &[Place], age: i32, way: f32, chance: [u32; 2]) -> Vec<Shape> {
        let [was, now] = chance.map(|chance| self.path(bones, age, chance as u16));
        let (Some(was), Some(now)) = (was, now) else { return Vec::new() };
        let mut path: Vec<_> = was.iter().zip(now).map(|(was, now)| [0, 1, 2].map(|axis| was[axis] + (now[axis] - was[axis]) * way)).collect();
        path.dedup();
        let steps: Vec<_> = path.windows(2).map(|ends| unit([0, 1, 2].map(|axis| ends[1][axis] - ends[0][axis]))).collect();
        // At a corner it is turned halfway.
        let turned = |corner: usize| match (corner.checked_sub(1).and_then(|step| steps.get(step)), steps.get(corner)) {
            (Some(a), Some(b)) => [0, 1, 2].map(|axis| a[axis] + b[axis]),
            (a, b) => *a.or(b).expect("a bolt of two points has a step"),
        };
        let mut shapes = Vec::new();
        for (half, colour) in self.lights.into_iter().filter(|(half, _)| *half != 0.0) {
            for step in 0..steps.len() {
                // It starts as a point without light.
                let (from, first) = if step == 0 { (0.0, [0; 3]) } else { (half, colour) };
                shapes.push(Shape::Ribbon { ends: [path[step], path[step + 1]], ways: [turned(step), turned(step + 1)], halves: [from, half], colours: [first, colour], fog: false });
            }
        }
        shapes
    }

    fn path(&self, bones: &[Place], age: i32, mut chance: u16) -> Option<Vec<[f32; 3]>> {
        let mut roll = || {
            chance = chance.wrapping_mul(0x6FF).wrapping_add(0x167D);
            i32::from(chance)
        };
        let angle = |turns: i32| (turns & 0xFFF) as f32 / 4096.0 * TAU;
        let phase = self.phase + self.turns * age;
        let along = |step: usize| step as f32 / self.steps as f32;
        let between = |from: [f32; 3], to: [f32; 3], way: f32| [0, 1, 2].map(|axis| from[axis] * (1.0 - way) + to[axis] * way);
        let [(from, start), (to, end)] = self.ends;
        if let Some(bone) = self.winds {
            let bone = bones.get(bone)?;
            let wind = |step: usize| {
                let (sin, cos) = angle(phase + 0x200 * (self.steps - step) as i32).sin_cos();
                let bow = (along(step) * PI).sin();
                let [x, y, z] = [0; 3].map(|_| (roll() & 7) as f32);
                bone.point([(cos * self.sway + x) * bow, (sin * self.sway + y) * bow, between(start, end, along(step))[2] + z])
            };
            return Some((0..=self.steps).map(wind).collect());
        }
        let (start, end) = (bones.get(from)?.point(start), bones.get(to)?.point(end));
        let strike = |step: usize| {
            let way = along(step);
            let mut at = between(start, end, way);
            if self.jitter > 0 {
                let aside = (way * 4.0 * TAU).sin();
                let [x, y, z] = [0; 3].map(|_| (roll() % self.jitter - self.jitter / 2) as f32);
                at[0] += x * aside;
                at[1] += y * aside;
                at[2] += z + (angle(phase) + way * TAU).sin() * self.sway * (way * PI).sin();
            }
            at
        };
        Some((0..=self.steps).map(strike).collect())
    }
}

fn unit(way: [f32; 3]) -> [f32; 3] {
    let length = way.iter().map(|side| side * side).sum::<f32>().sqrt().max(f32::EPSILON);
    way.map(|side| side / length)
}

/// Light over the whole screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Flash {
    /// How long it comes, stays and goes.
    frames: [i32; 3],
    /// What it adds at its strongest; 1 is white.
    light: [f32; 3],
}

pub fn flash(common: &[u8], [kind, entry, ..]: [u8; 4], asked: bool) -> Option<Flash> {
    let record = record(common, FLASHES, entry).filter(|_| kind == FLASH && asked)?;
    let strong = if record[7] & 1 != 0 { 2.0 } else { 1.0 };
    Some(Flash {
        frames: [0x02, 0x08, 0x0A].map(|at| half(record, at).unwrap_or_default()),
        light: colour(record, 0x04).map(|part| f32::from(part) / 255.0 * strong),
    })
}

impl Flash {
    pub fn lasts(&self) -> i32 {
        self.frames.iter().sum()
    }

    pub fn light(&self, frames: f32) -> [f32; 3] {
        let [comes, stays, goes] = self.frames.map(|frames| frames as f32);
        let gone = frames - comes - stays;
        let strength = if frames < comes {
            frames / comes
        } else if gone <= 0.0 {
            1.0
        } else {
            (1.0 - gone / goes.max(f32::EPSILON)).max(0.0)
        };
        self.light.map(|part| part * strength)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `particle` object whose only table is `table`, with `entry` as its second.
    fn common((table, size): (usize, usize), entry: &[(usize, i16)]) -> Vec<u8> {
        let mut data = vec![0; 0x200];
        data[DATA] = 0x40;
        data[0x40 + 4 * table] = 0x80;
        for (at, value) in entry {
            data[0x80 + size + at..][..2].copy_from_slice(&value.to_le_bytes());
        }
        data
    }

    fn bones() -> Vec<Place> {
        vec![Place::level([100, 0, 0]), Place { at: [0, 0, 50], turn: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]] }]
    }

    #[test]
    fn a_ring_grows_until_its_end_and_fades_on_the_way() {
        let entry = [(0x02, -1), (0x04, 5), (0x0A, -1), (0x0E, 100), (0x10, 10), (0x12, 30), (0x14, 200), (0x16, 150), (0x18, 20), (0x22, 7), (0x28, 0x64C8), (0x2C, 0)];
        let data = common(RINGS, &entry);
        assert_eq!(ring(&data, [ASKED_RING, 1, 0, 0], false), None);
        let mut one = ring(&data, [ASKED_RING, 1, 1, 0], true).unwrap();
        assert_eq!((one.lasts, one.follows, one.bone), (Some(6), None, 1));
        one.start(&bones());
        one.start(&[Place::level([9; 3]); 2]);
        let look = |ring: &Ring, frames| match ring.shape(&bones(), frames, 0) {
            Some(Shape::Ring { at, radii, colour, .. }) => (at, radii, colour),
            other => panic!("{other:?}"),
        };
        assert_eq!(look(&one, 2.0), ([5.0, 0.0, 61.0], [140.0, 150.0, 170.0], [200, 100, 0]));
        assert_eq!((look(&one, 3.75).2, look(&one, 5.0).2), ([100, 50, 0], [0; 3]));
        let along = ring(&data, [RING, 1, 0, 1], false).unwrap();
        assert_eq!(look(&along, 0.0).0, [0.0, 0.0, 50.0]);
    }

    #[test]
    fn a_ring_may_shrink_or_stay_and_ends_with_its_life() {
        let ring = |entry: &[(usize, i16)]| ring(&common(RINGS, entry), [RING, 1, 0, 0], false).unwrap();
        let shrinks = [(0x0E, 100), (0x14, 10), (0x16, 1000), (0x18, -5), (0x1A, -1), (0x1C, -4096), (0x1E, -1)];
        // 95, 89, 82, 74, 65, 55, 44, 32, 19, 5.
        assert_eq!((ring(&shrinks).lasts, ring(&shrinks).size(3.0)), (Some(10), (82.0, -8.0)));
        assert_eq!(ring(&[&shrinks[..], &[(0x02, 4)]].concat()).lasts, Some(4));
        assert_eq!(ring(&[&shrinks[..], &[(0x02, -99)]].concat()).lasts, None);
        assert_eq!(ring(&[(0x02, -1), (0x0E, 100)]).lasts, None);
    }

    #[test]
    fn a_bolt_joins_two_bones_and_ends_where_they_are() {
        let entry = [(0x02, 3), (0x08, 10), (0x0E, 0x0100), (0x10, 20), (0x16, 0x04FF), (0x18, 8), (0x1A, 3), (0x1C, 50), (0x1E, 30), (0x20, 1), (0x24, 2)];
        let data = common(BOLTS, &entry);
        let one = bolt(&data, [BOLT, 1, 0, 0]).unwrap();
        assert_eq!((one.lasts, one.ends[0].0, one.ends[1].0, one.winds), (Some(3), 0, 1, None));
        let shapes = one.shapes(&bones(), 1, 1.0, [1, 2]);
        assert_eq!(shapes.len(), 8, "four steps of each light");
        let Shape::Ribbon { ends, halves, colours, .. } = shapes[0] else { panic!() };
        assert_eq!((ends[0][0], ends[0][1], halves, colours), (110.0, 0.0, [0.0, 8.0], [[0; 3], [2, 0, 0]]));
        let Shape::Ribbon { ends, halves, colours, .. } = shapes[7] else { panic!() };
        // The second bone is turned, so its offset is along y.
        assert!(ends[1][0].abs() < 0.1 && (ends[1][1] - 20.0).abs() < 0.1 && (ends[1][2] - 50.0).abs() <= 15.1, "{ends:?}");
        assert_eq!((halves, colours), ([3.0; 2], [[1, 0, 0]; 2]));
        assert_eq!(one.path(&bones(), 1, 5), one.path(&bones(), 1, 5));
        assert_eq!(bolt(&data, [BOLT, 1, 1, 0]).unwrap().ends[0].0, 1);
        assert!(one.shapes(&bones()[..1], 1, 1.0, [1, 2]).is_empty());
        let winds = bolt(&common(BOLTS, &[&entry[..], &[(0x14, 80), (0x16, 0x0401)]].concat()), [BOLT, 1, 0, 0]).unwrap();
        let path = winds.path(&bones(), 1, 5).unwrap();
        assert!((path[4][2] - 130.0).abs() < 8.0 && path[2][0].hypot(path[2][1]) > 40.0, "{path:?}");
        assert_eq!(bolt(&common(BOLTS, &[(0x16, 0x04FF)]), [BOLT, 1, 0, 0]), None, "no life");
    }

    #[test]
    fn a_bolt_on_what_he_carries_changes_with_its_fire() {
        let entry = [(0x02, 3), (0x16, 0x04FF), (0x18, 8), (0x24, 2)];
        let bolt = |first: i16| {
            let data = common(BOLTS, &[&entry[..], &[(0x00, first)]].concat());
            let effect = [BOLT, 1, 2, 8];
            (on_carried(&data, effect), bolt(&data, effect).unwrap().in_fire().lights[0].1)
        };
        assert_eq!(bolt(0), (false, [2, 0, 0]));
        assert_eq!(bolt(0x0100), (true, [2, 0, 0]), "always of its colour");
        assert_eq!(bolt(0x0101), (true, [0, 0, 2]));
        assert!(on_carried(&common(GLOWS, &[(0x04, 0x0100)]), [7, 1, 0, 0]));
        assert!(!on_carried(&common(GLOWS, &[(0x04, 0x0100)]), [1, 1, 0, 0]), "a torch is not of a table");
    }

    #[test]
    fn a_flash_comes_stays_and_goes() {
        let entry = [(0x02, 2), (0x04, 0xFF), (0x06, 0), (0x08, 3), (0x0A, 4)];
        let one = flash(&common(FLASHES, &entry), [FLASH, 1, 0, 0], true).unwrap();
        assert_eq!((one.lasts(), [0.0, 1.0, 2.0, 5.0, 6.0, 9.0].map(|frames| one.light(frames)[0])), (9, [0.0, 0.5, 1.0, 1.0, 0.75, 0.0]));
        let strong = flash(&common(FLASHES, &[&entry[..], &[(0x06, 0x100), (0x0A, 0)]].concat()), [FLASH, 1, 0, 0], true).unwrap();
        assert_eq!((strong.light(3.0), strong.light(5.5)), ([2.0, 0.0, 0.0], [0.0; 3]));
        assert_eq!(flash(&common(FLASHES, &entry), [FLASH, 1, 0, 0], false), None);
    }
}
