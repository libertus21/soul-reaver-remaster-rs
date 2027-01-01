//! How a dead body burns away (`docs/notes/particles.md` §14): a plane goes
//! through it from one bone to another, and leaves nothing behind but sparks.
//! And the ring of light that goes down Raziel as his heart beats (§15).

use crate::engine::scene::MeshData;

type Point = [f32; 3];

/// What a dead body has gone through of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dissolving {
    /// The bones the plane goes from and to.
    pub ends: [usize; 2],
    /// How far it is, up to `0x1000`.
    pub time: i32,
}

/// The ring of light of a heartbeat, on its way down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pulse {
    /// The time it has and what is left of it, in halves of a millisecond.
    whole: i32,
    left: i32,
    /// Where its tilt points to at first, in milliseconds of its turn.
    turn: i32,
}

impl Pulse {
    /// It starts this high over his feet.
    const TOP: f32 = 512.0;
    /// How far it leans, of 4096 in a turn.
    const LEAN: f32 = 200.0;
    /// It turns once in this many milliseconds.
    const TURN: i32 = 1000;
    /// A frame counts 33 milliseconds, and has two ticks.
    const TICK: i32 = 33;
    const COLOUR: [u8; 3] = [0x10, 0x80, 0xFF];

    pub fn new(milliseconds: i32, turn: i32) -> Self {
        Self { whole: 2 * milliseconds, left: 2 * milliseconds, turn }
    }

    /// One tick later. It is gone at his feet.
    pub fn later(self) -> Option<Self> {
        let left = self.left - Self::TICK;
        (left > 0).then_some(Self { left, ..self })
    }

    fn plane(&self) -> Cut {
        let circle = std::f32::consts::TAU;
        let turned = (self.turn + (self.whole - self.left) / 2) % Self::TURN;
        let (sin, cos) = (turned as f32 / Self::TURN as f32 * circle).sin_cos();
        let (lean, up) = (Self::LEAN / 4096.0 * circle).sin_cos();
        Cut { normal: [sin * lean, -cos * lean, up], at: Self::TOP * self.left as f32 / self.whole as f32 * up }
    }

    /// The same `mesh`, with the ring on it.
    pub fn shows(&self, mesh: &MeshData) -> MeshData {
        self.plane().ringed(mesh, Self::COLOUR)
    }
}

/// The bars that a body goes through, in its level: a point of them, and the way that
/// they face, 4096 long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sieve {
    pub normal: [i32; 3],
    pub at: [i32; 3],
}

impl Sieve {
    /// Of the ring where they cut the body, and of its sparks.
    pub const COLOUR: [u8; 3] = [0x40, 0xFF, 0x20];

    /// The plane through `at` with this normal of any length.
    pub fn facing(normal: [i64; 3], at: [i32; 3]) -> Option<Self> {
        let long = normal.iter().map(|&side| (side as f64).powi(2)).sum::<f64>().sqrt();
        (long > 0.0).then(|| Self { normal: normal.map(|side| (side as f64 / long * 4096.0).round() as i32), at })
    }

    /// The same plane for a body that stands at `place`.
    pub fn cut(&self, place: [i32; 3]) -> Cut {
        let normal = self.normal.map(|side| side as f32 / 4096.0);
        Cut { normal, at: (0..3).map(|axis| normal[axis] * (self.at[axis] - place[axis]) as f32).sum() }
    }

    /// The body with the ring on it.
    pub fn shows(&self, mesh: &MeshData, place: [i32; 3]) -> MeshData {
        self.cut(place).ringed(mesh, Self::COLOUR)
    }
}

impl Cut {
    /// Half as wide as a ring.
    const HALF: f32 = 1.0;

    /// The same `mesh`, with a ring where the plane cuts it.
    fn ringed(&self, mesh: &MeshData, colour: [u8; 3]) -> MeshData {
        let mut rest = MeshData { lit: mesh.lit, marks: mesh.marks.clone(), ..MeshData::default() };
        let mut ring = MeshData::default();
        for face in mesh.indices.chunks_exact(3) {
            let corners: Vec<Corner> = face.iter().map(|&corner| Corner::of(mesh, corner as usize, self)).collect();
            let material = mesh.material_indices.get(face[0] as usize).copied().unwrap_or(1);
            add(&mut rest, &half(&corners, Self::HALF, true), material);
            add(&mut rest, &half(&corners, -Self::HALF, false), material);
            add(&mut ring, &half(&half(&corners, Self::HALF, false), -Self::HALF, true), material);
        }
        rest.with_plain(ring, colour)
    }
}

/// The edge that burns.
const COLOUR: [u8; 3] = [0xFF, 0x80, 0];
const EDGE: f32 = 4.0;

/// The sparks: their size and the frames they live, in the colour of the edge.
pub mod spark {
    pub const SIZE: i32 = 10;
    pub const LIVES: i32 = 7;
    pub const COLOUR: [u8; 3] = super::COLOUR;
    pub const FALLS: [i32; 3] = [0, 0, -1];

    /// How far from its place it starts and how fast it goes, by this chance.
    /// Three of eight faces throw none.
    pub fn thrown(chance: u32) -> Option<([i32; 3], [i32; 3])> {
        let part = |bit: u32, mask: u32| (chance >> bit & mask) as i32;
        (part(0, 0x3F) > 0x17).then(|| ([6, 8, 10].map(|bit| part(bit, 3) - 1), [part(12, 0x1F) - 0xF, part(17, 0x1F) - 0xF, part(22, 0xF)]))
    }
}

/// The plane: what is under it is gone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cut {
    normal: Point,
    at: f32,
}

impl Cut {
    /// Through the way between two points at `time`. It starts an eighth of the way
    /// before the first and ends as much after the second.
    pub fn between(from: Point, to: Point, time: i32) -> Option<Self> {
        let way = [0, 1, 2].map(|axis| to[axis] - from[axis]);
        let long = way.iter().map(|side| side * side).sum::<f32>().sqrt();
        let normal = way.map(|side| side / long);
        let done = time as f32 / 4096.0 * 1.25 - 0.125;
        let at = (0..3).map(|axis| normal[axis] * (from[axis] + way[axis] * done)).sum();
        (long > 0.0).then_some(Self { normal, at })
    }

    fn over(&self, point: Point) -> f32 {
        (0..3).map(|axis| self.normal[axis] * point[axis]).sum::<f32>() - self.at
    }

    /// A point of the edge on every face that the plane goes through.
    pub fn crossings<'a>(&'a self, positions: &'a [Point], indices: &'a [u32]) -> impl Iterator<Item = Point> + 'a {
        indices.chunks_exact(3).filter_map(|face| {
            let corners = [0, 1, 2].map(|corner| positions[face[corner] as usize]);
            let over = corners.map(|corner| self.over(corner));
            let side = (0..3).find(|&side| over[side] >= 0.0 && over[(side + 1) % 3] < 0.0)?;
            let (from, to) = (corners[side], corners[(side + 1) % 3]);
            let part = over[side] / (over[side] - over[(side + 1) % 3]);
            Some([0, 1, 2].map(|axis| from[axis] + (to[axis] - from[axis]) * part))
        })
    }

    /// The part of `mesh` that is over the plane, as it was.
    pub fn over_it(&self, mesh: &MeshData) -> MeshData {
        let mut kept = MeshData { lit: mesh.lit, marks: mesh.marks.clone(), ..MeshData::default() };
        for face in mesh.indices.chunks_exact(3) {
            let corners: Vec<Corner> = face.iter().map(|&corner| Corner::of(mesh, corner as usize, self)).collect();
            let material = mesh.material_indices.get(face[0] as usize).copied().unwrap_or(1);
            add(&mut kept, &half(&corners, 0.0, true), material);
        }
        kept
    }

    /// What is left of `mesh`, with the edge in its own colour.
    pub fn leaves(&self, mesh: &MeshData) -> MeshData {
        let mut left = MeshData { lit: mesh.lit, marks: mesh.marks.clone(), ..MeshData::default() };
        let mut edge = MeshData::default();
        for face in mesh.indices.chunks_exact(3) {
            let corners: Vec<Corner> = face.iter().map(|&corner| Corner::of(mesh, corner as usize, self)).collect();
            if corners.iter().all(|corner| corner.over < 0.0) {
                continue;
            }
            let material = mesh.material_indices.get(face[0] as usize).copied().unwrap_or(1);
            add(&mut left, &half(&corners, EDGE, true), material);
            add(&mut edge, &half(&half(&corners, 0.0, true), EDGE, false), material);
        }
        left.with_plain(edge, COLOUR)
    }
}

impl MeshData {
    /// With the faces of `plain` in one colour, after all the others.
    fn with_plain(mut self, plain: MeshData, colour: [u8; 3]) -> Self {
        let first = self.positions.len() as u32;
        self.plain_from = Some(first as usize);
        self.indices.extend(plain.indices.iter().map(|corner| first + corner));
        self.colors.extend(plain.positions.iter().map(|_| colour));
        self.positions.extend(plain.positions);
        self.uvs.extend(plain.uvs);
        self.rest.extend(plain.rest);
        self.material_indices.extend(plain.material_indices);
        self
    }
}

#[derive(Debug, Clone, Copy)]
struct Corner {
    at: Point,
    rest: Point,
    uv: [f32; 2],
    colour: Point,
    over: f32,
}

impl Corner {
    fn of(mesh: &MeshData, corner: usize, cut: &Cut) -> Self {
        let at = mesh.positions[corner];
        let colour = mesh.colors.get(corner).copied().unwrap_or([255; 3]).map(f32::from);
        Self { at, rest: mesh.rest.get(corner).copied().unwrap_or_default(), uv: mesh.uvs.get(corner).copied().unwrap_or_default().map(f32::from), colour, over: cut.over(at) }
    }

    fn toward(&self, to: &Self, part: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * part;
        Self {
            at: [0, 1, 2].map(|axis| mix(self.at[axis], to.at[axis])),
            rest: [0, 1, 2].map(|axis| mix(self.rest[axis], to.rest[axis])),
            uv: [0, 1].map(|axis| mix(self.uv[axis], to.uv[axis])),
            colour: [0, 1, 2].map(|part| mix(self.colour[part], to.colour[part])),
            over: mix(self.over, to.over),
        }
    }
}

/// The part of a face over this height of the plane, or under it.
fn half(corners: &[Corner], height: f32, over: bool) -> Vec<Corner> {
    let depth = |corner: &Corner| if over { corner.over - height } else { height - corner.over };
    let mut kept = Vec::with_capacity(corners.len() + 1);
    for (index, corner) in corners.iter().enumerate() {
        let next = &corners[(index + 1) % corners.len()];
        let (here, there) = (depth(corner), depth(next));
        if here >= 0.0 {
            kept.push(*corner);
        }
        if (here >= 0.0) != (there >= 0.0) {
            kept.push(corner.toward(next, here / (here - there)));
        }
    }
    kept
}

/// Add a face of any number of corners.
fn add(mesh: &mut MeshData, corners: &[Corner], material: u16) {
    if corners.len() < 3 {
        return;
    }
    let first = mesh.positions.len() as u32;
    for corner in corners {
        mesh.positions.push(corner.at);
        mesh.rest.push(corner.rest);
        mesh.uvs.push(corner.uv.map(|side| side.round() as u8));
        mesh.colors.push(corner.colour.map(|part| part.round() as u8));
        mesh.material_indices.push(material);
    }
    for corner in 1..corners.len() as u32 - 1 {
        mesh.indices.extend([first, first + corner, first + corner + 1]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of 100 by 100 that stands on the floor.
    fn body() -> MeshData {
        MeshData {
            positions: vec![[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 0.0, 100.0], [0.0, 0.0, 100.0]],
            uvs: vec![[0, 0], [200, 0], [200, 200], [0, 200]],
            indices: vec![0, 1, 2, 0, 2, 3],
            material_indices: vec![3; 4],
            colors: vec![[90; 3]; 4],
            lit: true,
            ..MeshData::default()
        }
    }

    fn area(mesh: &MeshData, faces: impl Fn(usize) -> bool) -> f32 {
        let faces = mesh.indices.chunks_exact(3).filter(|face| faces(face[0] as usize));
        faces.map(|face| {
            let [a, b, c] = [0, 1, 2].map(|corner| mesh.positions[face[corner] as usize]);
            ((b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2])).abs() / 2.0
        })
        .sum()
    }

    #[test]
    fn of_one_in_the_ground_only_what_is_over_it_is_left() {
        let ground = Sieve::facing([0, 0, 7], [900, 900, 530]).unwrap();
        let left = ground.cut([0, 0, 500]).over_it(&body());
        assert!((area(&left, |_| true) - 7_000.0).abs() < 1.0);
        assert!(left.positions.iter().all(|at| at[2] >= 30.0) && left.lit && left.plain_from.is_none());
        assert!(ground.cut([0, 0, 400]).over_it(&body()).indices.is_empty(), "all of it is under");
    }

    #[test]
    fn the_plane_eats_the_body_from_one_end_to_the_other() {
        let cut = |time| Cut::between([50.0, 0.0, 100.0], [50.0, 0.0, 0.0], time).unwrap();
        let left = |time| cut(time).leaves(&body());
        assert!((area(&left(0), |_| true) - 10_000.0).abs() < 1.0, "it starts before the body");
        let half = left(0x800);
        let edge = half.plain_from.unwrap();
        assert!((area(&half, |corner| corner < edge) - 4_600.0).abs() < 1.0);
        assert!((area(&half, |corner| corner >= edge) - 400.0).abs() < 1.0, "4 of it burn");
        assert!(half.colors[edge..].iter().all(|colour| *colour == [0xFF, 0x80, 0]));
        assert!(half.positions.iter().all(|at| at[2] <= 50.0));
        assert!(half.material_indices.iter().all(|&material| material == 3));
        assert!(left(0x1000).indices.is_empty(), "nothing is left");
        assert!(Cut::between([1.0; 3], [1.0; 3], 5).is_none());
    }

    #[test]
    fn the_ring_goes_down_the_body_and_takes_nothing_away() {
        let mut pulse = Pulse::new(375, 0);
        let mut seen = 0;
        let mut last = f32::INFINITY;
        for _ in 1..23 {
            pulse = pulse.later().expect("22 ticks and a part");
            let shown = pulse.shows(&body());
            assert!((area(&shown, |_| true) - 10_000.0).abs() < 1.0, "nothing is cut away");
            let first = shown.plain_from.unwrap();
            let ring = &shown.positions[first..];
            if ring.is_empty() {
                continue;
            }
            seen += 1;
            assert!(shown.colors[first..].iter().all(|colour| *colour == [0x10, 0x80, 0xFF]));
            let middle = ring.iter().map(|at| at[2]).sum::<f32>() / ring.len() as f32;
            assert!(middle < last, "it goes down");
            last = middle;
            assert!(area(&shown, |corner| corner >= first) < 100.0 * 2.0 * 1.2, "2 wide");
        }
        assert!(seen > 3);
        assert_eq!(pulse.later(), None);
    }

    #[test]
    fn each_face_on_the_edge_throws_from_it() {
        let (body, cut) = (body(), Cut::between([0.0, 0.0, 100.0], [0.0; 3], 0x800).unwrap());
        let points: Vec<_> = cut.crossings(&body.positions, &body.indices).collect();
        assert_eq!(points.len(), 2);
        assert!(points.iter().all(|point| (point[2] - 50.0).abs() < 0.01));
        assert_eq!(spark::thrown(0x17), None);
        let (off, speed) = spark::thrown(u32::MAX).unwrap();
        assert_eq!((off, speed), ([2; 3], [16, 16, 15]));
    }
}
