//! How a dead body burns away (`docs/notes/particles.md` §14): a plane goes
//! through it from one bone to another, and leaves nothing behind but sparks.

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

    /// What is left of `mesh`, with the edge in its own colour.
    pub fn leaves(&self, mesh: &MeshData) -> MeshData {
        let mut left = MeshData { lit: mesh.lit, ..MeshData::default() };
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
        // The corners of the edge come after all the others.
        let first = left.positions.len() as u32;
        left.plain_from = Some(first as usize);
        left.indices.extend(edge.indices.iter().map(|corner| first + corner));
        left.positions.extend(edge.positions);
        left.uvs.extend(edge.uvs);
        left.colors.extend(edge.colors.iter().map(|_| COLOUR));
        left.material_indices.extend(edge.material_indices);
        left
    }
}

#[derive(Debug, Clone, Copy)]
struct Corner {
    at: Point,
    uv: [f32; 2],
    colour: Point,
    over: f32,
}

impl Corner {
    fn of(mesh: &MeshData, corner: usize, cut: &Cut) -> Self {
        let at = mesh.positions[corner];
        let colour = mesh.colors.get(corner).copied().unwrap_or([255; 3]).map(f32::from);
        Self { at, uv: mesh.uvs.get(corner).copied().unwrap_or_default().map(f32::from), colour, over: cut.over(at) }
    }

    fn toward(&self, to: &Self, part: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * part;
        Self {
            at: [0, 1, 2].map(|axis| mix(self.at[axis], to.at[axis])),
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
            plain_from: None,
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
