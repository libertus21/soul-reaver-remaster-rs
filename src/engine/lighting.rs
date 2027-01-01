//! How objects are lit: the level's groups of three lights, and the floor
//! under Raziel and the monsters (`docs/notes/object-lighting.md`).

use std::collections::HashMap;

use crate::engine::dissolve::{Dissolving, Pulse, Sieve};
use crate::engine::torchlight::under;
use crate::engine::live::LiveId;

/// One in the fixed point of the lights.
const ONE: i32 = 0x1000;
/// The level's lists of groups, for the material and the spectral realm, and
/// Raziel's own two groups.
const MATERIAL_LIST: usize = 0x04;
const SPECTRAL_LIST: usize = 0x54;
const RAZIEL_GROUPS: [usize; 2] = [0x180, 0x184];
/// A group: three directions, then three colours a light each, 32 bytes apart.
const GROUP_SIZE: usize = 0x40;
const COLOURS_AT: usize = 0x20;
/// The group of an object whose number is the length of the level's list (one
/// further back to the first).
const FALLBACK: LightGroup = LightGroup {
    directions: [[-2075, -1320, 3274], [3363, -1479, 1809], [2579, 2683, 1709]],
    colours: [[2056; 3]; 3],
};
/// The back colour of an object with no floor to take one from.
const NO_FLOOR: u8 = 0x30;
/// How much of the new back colour each frame takes, of 4096.
const FLOOR_RATE: i32 = 0x400;
const NO_FLOOR_RATE: i32 = 0x100;
/// Above this the floor's grey counts half.
const BRIGHT: i32 = 0x44;
/// How far above and below its feet the floor of an actor is looked for.
const ABOVE: f32 = 256.0;
const BELOW: f32 = 1280.0;
/// The brightness of a colour that is a texture as it is.
const NEUTRAL: i32 = 128;

/// Three lights: where each comes from, and its colour, a row each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LightGroup {
    pub directions: [[i16; 3]; 3],
    pub colours: [[i16; 3]; 3],
}

impl LightGroup {
    fn read(data: &[u8], at: usize) -> Option<Self> {
        let words = |from: usize| -> Option<[[i16; 3]; 3]> {
            let mut matrix = [[0; 3]; 3];
            for (index, value) in matrix.iter_mut().flatten().enumerate() {
                let start = at + from + 2 * index;
                *value = i16::from_le_bytes(data.get(start..start + 2)?.try_into().ok()?);
            }
            Some(matrix)
        };
        Some(Self { directions: words(0)?, colours: words(COLOURS_AT)? })
    }

    /// `weight` of 4096 of the way from this group to `to`.
    pub fn toward(&self, to: &Self, weight: i32) -> Self {
        let mix = |a: [[i16; 3]; 3], b: [[i16; 3]; 3]| {
            a.map(|row| row.map(i32::from)).iter().zip(b).map(|(a, b)| {
                [0, 1, 2].map(|axis| (a[axis] + (i32::from(b[axis]) - a[axis]) * weight / ONE) as i16)
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap_or_default()
        };
        Self { directions: mix(self.directions, to.directions), colours: mix(self.colours, to.colours) }
    }

    /// By the light of the hour. The original scales each light by one part of
    /// it, not each colour.
    pub fn dimmed(mut self, scale: [i32; 3]) -> Self {
        for (row, scale) in self.colours.iter_mut().zip(scale) {
            *row = row.map(|part| (i32::from(part) * scale >> 12).clamp(-0x8000, 0x7fff) as i16);
        }
        self
    }

    /// The colour of a vertex whose normal (of length 4096) is `normal`, under
    /// a back colour: 128 draws the texture as it is.
    pub fn shade(&self, normal: [i32; 3], back: [u8; 3]) -> [u8; 3] {
        let facing = self.directions.map(|light| {
            (light.iter().zip(normal).map(|(&a, b)| i32::from(a) * b).sum::<i32>() / ONE).clamp(0, 0x7fff)
        });
        [0, 1, 2].map(|channel| {
            let lit: i32 = (0..3).map(|light| i32::from(self.colours[light][channel]) * facing[light] / ONE).sum();
            (i32::from(back[channel]) + NEUTRAL * lit / ONE).clamp(0, 255) as u8
        })
    }

    /// The colour of a corner of a model's face.
    pub fn colour(&self, corner: &crate::object::Corner, back: [u8; 3]) -> [u8; 3] {
        match corner.colour {
            Some(colour) if corner.own => colour,
            colour => {
                let lit = self.shade(corner.normal.map(|side| side as i32), back);
                colour.map_or(lit, |colour| [0, 1, 2].map(|part| (u16::from(lit[part]) * u16::from(colour[part]) >> 8) as u8))
            }
        }
    }
}

/// The lights of a level.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lights {
    pub material: Vec<LightGroup>,
    pub spectral: Vec<LightGroup>,
    pub raziel: [Option<LightGroup>; 2],
}

impl Lights {
    /// From the data of a unit, after its relocation table.
    pub fn read(data: &[u8]) -> Self {
        let pointer = |at: usize| {
            let value = u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize;
            (value != 0 && value < data.len()).then_some(value)
        };
        let list = |at: usize| -> Vec<LightGroup> {
            let Some(list) = pointer(at) else { return Vec::new() };
            let count = pointer(list + 4).unwrap_or(0).min(256);
            let Some(groups) = pointer(list + 8) else { return Vec::new() };
            (0..count).map_while(|index| LightGroup::read(data, groups + index * GROUP_SIZE)).collect()
        };
        Self {
            material: list(MATERIAL_LIST),
            spectral: list(SPECTRAL_LIST),
            raziel: RAZIEL_GROUPS.map(|at| pointer(at).and_then(|group| LightGroup::read(data, group))),
        }
    }

    /// The group that lights an object of these group numbers, `weight` of 4096
    /// into the spectral realm. Raziel has groups of his own where the level gives them.
    pub fn group(&self, groups: [u8; 2], raziel: bool, weight: i32) -> LightGroup {
        let pick = |list: &[LightGroup], number: u8| {
            let number = usize::from(number);
            let index = if number > list.len() { 0 } else { number };
            list.get(index).copied().unwrap_or(FALLBACK)
        };
        let material = self.raziel[0].filter(|_| raziel).unwrap_or_else(|| pick(&self.material, groups[0]));
        let spectral = match self.raziel[1].filter(|_| raziel) {
            Some(group) => group,
            None if self.spectral.is_empty() => pick(&self.material, groups[0]),
            None => pick(&self.spectral, groups[1]),
        };
        material.toward(&spectral, weight)
    }
}

/// How the scripts have an object lit: its group in each realm, and whether
/// the floor under it colours it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shine {
    pub groups: [u8; 2],
    pub floor: bool,
    /// It is over a floor in the shade.
    pub shaded: bool,
    /// The world killed it: its skin is nearly black.
    pub charred: bool,
    /// How much of it is stone, up to `0x1000`.
    pub stone: u16,
    /// How transparent it is, `0x1000` for all.
    pub faint: u16,
    /// Dead, it burns away.
    pub dissolving: Option<Dissolving>,
    /// The ring of light of a heartbeat on it.
    pub pulse: Option<Pulse>,
    /// The bars that it goes through.
    pub sieve: Option<Sieve>,
    /// What is under this plane is in the ground and is not drawn.
    pub sunk: Option<Sieve>,
}

/// The bit of a texture record (`+0x0A`) that puts a face of a room in the shade.
pub const TEXTURE_SHADED: u16 = 0x4000;

/// What is left of each colour of a charred body, of 255.
const CHARRED: u16 = 0x10;

/// The grey of stone. At its most, half of a colour goes over to it.
const STONE: i32 = 0x70;

/// A colour of a body that is `stone`.
pub fn petrified(colour: [u8; 3], stone: u16) -> [u8; 3] {
    colour.map(|part| (i32::from(part) + (STONE - i32::from(part)) * i32::from(stone) / 0x2000) as u8)
}

/// A colour of a charred body.
pub fn char(colour: [u8; 3]) -> [u8; 3] {
    colour.map(|part| (u16::from(part) * CHARRED / 255) as u8)
}

impl Default for Shine {
    fn default() -> Self {
        Self { groups: [0; 2], floor: true, shaded: false, charred: false, stone: 0, faint: 0, dissolving: None, pulse: None, sieve: None, sunk: None }
    }
}

/// The grey a floor gives at a point, from the colours at its corners.
fn floor_grey(colours: [[u8; 3]; 3], weights: [f32; 3]) -> u8 {
    let [r, g, b] = [0, 1, 2].map(|channel| {
        (0..3).map(|corner| f32::from(colours[corner][channel]) * weights[corner]).sum::<f32>().round() as i32
    });
    let grey = (b * 0x1d3 + g * 0x964 + r * 0x4c8) >> 12;
    (if grey > BRIGHT { (grey - BRIGHT) / 2 + BRIGHT } else { grey }).clamp(0, 255) as u8
}

/// The floor under `at` within reach of the feet: the highest triangle, and
/// where in it the point lies.
pub fn floor_under(positions: &[[f32; 3]], indices: &[u32], at: [i32; 3]) -> Option<([usize; 3], [f32; 3])> {
    let [x, y, z] = at.map(|axis| axis as f32);
    let mut best: Option<(f32, [usize; 3], [f32; 3])> = None;
    for face in indices.chunks_exact(3) {
        let corners = [0, 1, 2].map(|corner| face[corner] as usize);
        let Some(points) = corners.iter().map(|&index| positions.get(index)).collect::<Option<Vec<_>>>() else { continue };
        let [a, b, c] = [points[0], points[1], points[2]];
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        if area.abs() < 1.0 {
            continue;
        }
        let wb = ((x - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (y - a[1])) / area;
        let wc = ((b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1])) / area;
        let weights = [1.0 - wb - wc, wb, wc];
        if weights.iter().any(|&weight| weight < 0.0) {
            continue;
        }
        let height = weights[0] * a[2] + weights[1] * b[2] + weights[2] * c[2];
        if height > z + ABOVE || height < z - BELOW || best.is_some_and(|(top, ..)| top >= height) {
            continue;
        }
        best = Some((height, corners, weights));
    }
    best.map(|(_, corners, weights)| (corners, weights))
}

/// Whose back colour: that of an object of a unit, or Raziel's, who takes it with
/// him from unit to unit.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Whose {
    Raziel,
    Of(String, LiveId),
}

/// The back colours of Raziel and the monsters, which follow the floor under
/// them a little each frame of 1/30 s, and the frame each is of.
#[derive(Debug, Default)]
pub struct Floors {
    shown: HashMap<Whose, ([u8; 3], u32)>,
}

/// After so many frames a back colour has arrived.
const ARRIVES: u32 = 128;

impl Floors {
    /// The back colour in the frame `count`: toward the floor's grey, or toward
    /// a dim grey without a floor (or when a script says the floor does not count).
    /// `shed` is what a torch adds to either. What was never seen begins black, or
    /// as it is after a while when it was `there` before.
    pub fn follow(&mut self, whose: Whose, floor: Option<([[u8; 3]; 3], [f32; 3])>, shed: [i32; 3], count: u32, there: bool) -> [u8; 3] {
        let (target, rate) = match floor {
            Some((colours, weights)) => (floor_grey(colours, weights), FLOOR_RATE),
            None => (NO_FLOOR, NO_FLOOR_RATE),
        };
        let target = under([target; 3], shed);
        let (shown, seen) = self.shown.entry(whose).or_insert_with(|| if there { (target, count) } else { ([0; 3], count.wrapping_sub(1)) });
        for _ in 0..count.wrapping_sub(*seen).min(ARRIVES) {
            *shown = [0, 1, 2].map(|c| ((i32::from(target[c]) * rate + i32::from(shown[c]) * (ONE - rate)) / ONE) as u8);
        }
        *seen = count;
        *shown
    }
}

/// The normal of every vertex of a mesh, of length 4096: the faces around it,
/// with the vertices at one place as one. The two sides of a pane undo each other:
/// there it is that of its own face.
pub fn vertex_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[i32; 3]> {
    let key = |point: &[f32; 3]| point.map(f32::to_bits);
    let mut sums: HashMap<[u32; 3], [f32; 3]> = HashMap::new();
    let mut own = vec![[0.0; 3]; positions.len()];
    for face in indices.chunks_exact(3) {
        let corner = |index: usize| positions.get(face[index] as usize).copied();
        let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else { continue };
        let [u, v] = [[0, 1, 2].map(|axis| b[axis] - a[axis]), [0, 1, 2].map(|axis| c[axis] - a[axis])];
        let normal = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for (point, &corner) in [a, b, c].into_iter().zip(face) {
            own[corner as usize] = normal;
            let sum = sums.entry(key(&point)).or_default();
            *sum = [0, 1, 2].map(|axis| sum[axis] + normal[axis]);
        }
    }
    positions
        .iter()
        .zip(&own)
        .map(|(point, own)| {
            let long = |normal: [f32; 3]| normal.iter().map(|value| value * value).sum::<f32>().sqrt();
            let sum = sums.get(&key(point)).copied().unwrap_or_default();
            let sum = if long(sum) > long(*own) / 1000.0 { sum } else { *own };
            let length = long(sum);
            if length > 0.0 { sum.map(|value| (value / length * ONE as f32) as i32) } else { [0; 3] }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white(light: [i16; 3]) -> LightGroup {
        LightGroup { directions: [light, [0; 3], [0; 3]], colours: [[4096; 3], [0; 3], [0; 3]] }
    }

    #[test]
    fn the_hour_dims_each_light_by_its_part() {
        let group = LightGroup { directions: [[0; 3]; 3], colours: [[4096, 2048, 0], [4096; 3], [0x7000; 3]] };
        let dimmed = group.dimmed([2048, 4096, 8192]);
        assert_eq!(dimmed.colours, [[2048, 1024, 0], [4096; 3], [0x7fff; 3]]);
        assert_eq!(group.dimmed([ONE; 3]), group);
    }

    #[test]
    fn a_light_full_on_draws_the_texture_as_it_is_and_none_from_behind() {
        let group = white([0, 0, 4096]);
        assert_eq!(group.shade([0, 0, 4096], [0; 3]), [128; 3]);
        assert_eq!(group.shade([0, 0, -4096], [0; 3]), [0; 3]);
        assert_eq!(group.shade([0, 0, -4096], [0x30; 3]), [0x30; 3], "the back colour lights every side");
        assert_eq!(group.shade([0, 0, 4096], [255; 3]), [255; 3], "and it saturates");
    }

    #[test]
    fn groups_come_from_the_lists_and_blend_with_the_realm() {
        let lights = Lights { material: vec![white([4096, 0, 0])], spectral: vec![white([0, 4096, 0])], raziel: [None, None] };
        assert_eq!(lights.group([0, 0], false, 0).directions[0], [4096, 0, 0]);
        assert_eq!(lights.group([0, 0], false, ONE).directions[0], [0, 4096, 0]);
        assert_eq!(lights.group([0, 0], false, ONE / 2).directions[0], [2048, 2048, 0]);
        assert_eq!(lights.group([1, 0], false, 0), FALLBACK, "just past the list");
        assert_eq!(lights.group([3, 0], false, 0).directions[0], [4096, 0, 0], "further back to the first");
        let raziel = Lights { raziel: [Some(white([0, 0, 4096])), None], ..lights };
        assert_eq!(raziel.group([0, 0], true, 0).directions[0], [0, 0, 4096]);
    }

    #[test]
    fn the_back_colour_follows_the_floor_a_quarter_each_frame() {
        let mut floors = Floors::default();
        let id = LiveId { index: 1, generation: 0 };
        let floor = Some(([[200; 3]; 3], [1.0, 0.0, 0.0]));
        // White of 200 is a grey of 199 (the weights add up to 4095), which counts
        // as 0x44 and half of the rest.
        assert_eq!(floor_grey([[200; 3]; 3], [1.0, 0.0, 0.0]), 0x44 + (199 - 0x44) / 2);
        let one = Whose::Of("city1".into(), id);
        assert_eq!(floors.follow(one.clone(), floor, [0; 3], 7, false), [33; 3]);
        assert_eq!(floors.follow(one.clone(), floor, [0; 3], 7, false), [33; 3], "drawn twice in a frame");
        assert_eq!(floors.follow(one.clone(), floor, [0; 3], 8, false), [58; 3]);
        assert_eq!(floors.follow(one.clone(), None, [0; 3], 9, false)[0], 57, "a sixteenth toward the dim grey");
        assert_eq!(floors.follow(one, None, [160, 0, 0], 10, false), [66, 56, 56], "a torch colours it");
        let other = Whose::Of("city2".into(), id);
        assert_eq!(floors.follow(other.clone(), None, [16, 0, -8], 10, true), [64, 48, 40], "it was there before it was seen");
        assert_eq!(floors.follow(other, None, [16, 0, -8], 11, true)[0], 64, "and stays, the first of another unit");
        assert_eq!(floors.follow(Whose::Raziel, floor, [0; 3], 5, false), [33; 3]);
        assert_eq!(floors.follow(Whose::Raziel, floor, [0; 3], 7, false), [76; 3], "two frames at once");
    }

    #[test]
    fn the_floor_under_a_point_is_the_highest_within_reach() {
        let positions = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [0.0, 100.0, 0.0], [0.0, 0.0, 400.0], [100.0, 0.0, 400.0], [0.0, 100.0, 400.0]];
        let indices = [0, 1, 2, 3, 4, 5];
        assert_eq!(floor_under(&positions, &indices, [10, 10, 410]).map(|(corners, _)| corners), Some([3, 4, 5]));
        assert_eq!(floor_under(&positions, &indices, [10, 10, 20]).map(|(corners, _)| corners), Some([0, 1, 2]), "the upper one is out of reach");
        assert_eq!(floor_under(&positions, &indices, [10, 10, 2000]), None, "too far below");
        assert_eq!(floor_under(&positions, &indices, [90, 90, 60]), None, "outside");
    }

    #[test]
    fn a_vertex_normal_joins_the_faces_at_its_place() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert_eq!(vertex_normals(&positions, &[0, 1, 2])[0], [0, 0, 4096]);
        // A pane of glass, with a face on each side.
        let pane = [positions.as_slice(), &positions].concat();
        let normals = vertex_normals(&pane, &[0, 1, 2, 3, 5, 4]);
        assert_eq!((normals[0], normals[3]), ([0, 0, 4096], [0, 0, -4096]));
    }
}
