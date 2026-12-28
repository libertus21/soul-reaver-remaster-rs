//! What is thrown and breaks: its faces fly apart (`docs/notes/weapons.md` §10).
//!
//! The pieces are a function of the wreck and its age, so nothing of them has
//! to be kept.

use crate::engine::lighting::Shine;
use crate::engine::live::{LiveId, LiveObject};
use crate::engine::next_rooms::ScreenPart;
use crate::engine::scene::{ActorPose, MeshData};

/// Ticks of ours in a frame of the original.
const TICKS: u64 = 2;
/// Frames that a piece stays where it fell.
const RESTS: u64 = 6;
/// With fewer bones than this it does not break between them.
const FEWEST: usize = 4;
/// Those of a bone fall this far under the floor.
const UNDER: f32 = 50.0;
/// Entries of `MeshData::material_indices` for a face.
const MATERIALS: usize = 3;

/// How something breaks: the record its tuning points at with `+0x20`. Speeds
/// are per frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Splinters {
    /// `+0x04`, `+0x06`: the speed of the four groups away from its middle, and up.
    pub speed: i32,
    pub rise: i32,
    /// `+0x08`, `+0x0A`: what chance adds to or takes from that for a whole
    /// group, and for one face.
    pub spread: i32,
    pub scatter: i32,
    /// `+0x0C`: frames they last.
    pub life: u64,
    /// `+0x10`: the most they turn, 4096 for a whole turn.
    pub turn: i32,
    /// `+0x12`.
    pub fall: i32,
    /// `+0x00`, bit `0x20`: four groups of faces and not one for each bone.
    pub whole: bool,
    /// Without its bit `0x10` the floor stops them.
    pub lands: bool,
}

/// Where a body can come apart: the bones it has now, from its own place, and
/// that of each face.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seams {
    pub bones: Vec<[f32; 3]>,
    pub faces: Vec<usize>,
    /// How big its model says it is.
    pub radius: f32,
    /// Its place is on the floor.
    pub stands: bool,
}

/// The speeds of one with bones that does not say how it breaks.
const PLAIN_BONES: Splinters = Splinters { speed: 30, rise: 50, ..Splinters::PLAIN };

impl Splinters {
    /// Of something whose record does not say how it breaks.
    pub const PLAIN: Self = Self { speed: 15, rise: 100, spread: 4, scatter: 4, life: 32, turn: 4, fall: -8, whole: false, lands: true };

    pub fn read(data: &[u8], at: usize) -> Option<Self> {
        let half = |field: usize| Some(i32::from(i16::from_le_bytes(data.get(at + field..at + field + 2)?.try_into().ok()?)));
        Some(Self {
            speed: half(4)?,
            rise: half(6)?,
            spread: half(8)?,
            scatter: half(0xA)?,
            life: half(0xC)?.max(0) as u64,
            turn: half(0x10)?,
            fall: half(0x12)?,
            whole: half(0)? & 0x20 != 0,
            lands: half(0)? & 0x10 == 0,
        })
    }
}

/// Something that broke, as it was then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wreck {
    pub id: LiveId,
    pub object: LiveObject,
    pub splinters: Splinters,
    /// Ticks since then. Each unit has its own clock, so no moment is kept.
    pub age: u64,
}

/// A wreck to draw: in which unit it is, if that is not the player's, where
/// that unit lies and the part of the screen it shows in.
#[derive(Debug, Clone)]
pub struct Debris {
    pub wreck: Wreck,
    pub unit: Option<String>,
    pub shift: [i32; 3],
    pub part: Option<ScreenPart>,
    /// How a body was posed when it broke.
    pub pose: Option<ActorPose>,
    /// How it is lit.
    pub shine: Shine,
}

struct Chance(u32);

impl Chance {
    /// From `-side` up to `side`, without it.
    fn about(&mut self, side: i32) -> i32 {
        self.0 = self.0.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        if side <= 0 { 0 } else { (self.0 >> 16 & 0x7FFF) as i32 % (2 * side) - side }
    }
}

impl Wreck {
    /// Whether its pieces are still there.
    pub fn lasts(&self) -> bool {
        let rests = if self.splinters.lands { RESTS } else { 0 };
        self.age < (self.splinters.life + rests) * TICKS
    }

    /// Its mesh, whole and about its own place, as the pieces it is now. With its
    /// bones it breaks between them, unless it says that it does not.
    pub fn pieces(&self, mesh: &MeshData, seams: Option<&Seams>) -> MeshData {
        let of = self.splinters;
        let mut chance = Chance(self.id.index.wrapping_mul(0x9E37_79B9) ^ self.object.position.iter().sum::<i32>() as u32);
        // They fly from the middle of the box it fills.
        let centre = [0, 1, 2].map(|axis| {
            let sides = mesh.positions.iter().map(|at| at[axis]);
            (sides.clone().fold(f32::MAX, f32::min) + sides.fold(f32::MIN, f32::max)) / 2.0
        });
        let by_bones = seams.filter(|seams| !of.whole && seams.bones.len() >= FEWEST);
        let groups: Vec<Group> = match by_bones {
            Some(seams) => {
                let of = if of == Splinters::PLAIN { PLAIN_BONES } else { of };
                seams.bones.iter().map(|&hub| Group::of_bone(hub, centre, of, seams.stands, &mut chance)).collect()
            }
            // Four groups fly off, along x and y both ways. A piece turns about a
            // point of its group, four frames ahead.
            None => [[1, 0], [-1, 0], [0, 1], [0, -1]]
                .map(|way: [i32; 2]| {
                    let speed = of.speed + chance.about(of.spread);
                    let speed = [way[0] * speed, way[1] * speed, of.rise + chance.about(of.spread)];
                    let hub = [centre[0] + speed[0] as f32 * 4.0, centre[1] + speed[1] as f32 * 4.0, centre[2]];
                    Group { hub, speed, floor: seams.map(|seams| -seams.radius) }
                })
                .into(),
        };
        let scatter = if by_bones.is_some() && of == Splinters::PLAIN { 0 } else { of.scatter };
        let age = self.age as f32 / TICKS as f32;
        let mut pieces = MeshData { lit: mesh.lit, both_sides: true, ..MeshData::default() };
        for (face, corners) in mesh.indices.chunks_exact(3).enumerate() {
            let corners = [corners[0], corners[1], corners[2]].map(|corner| corner as usize);
            let group = match by_bones {
                Some(seams) => seams.faces.get(face).copied().unwrap_or_default().min(groups.len() - 1),
                None => {
                    let middle = [0, 1].map(|axis| corners.iter().map(|&corner| mesh.positions[corner][axis]).sum::<f32>() / 3.0 - centre[axis]);
                    match middle[0].abs() > middle[1].abs() {
                        true => usize::from(middle[0] < 1.0),
                        false => 2 + usize::from(middle[1] < 1.0),
                    }
                }
            };
            let Group { hub, speed, floor } = groups[group];
            let speed = speed.map(|speed| (speed + chance.about(scatter)) as f32);
            let turn = chance.about(of.turn) as f32;
            let floor = floor.filter(|_| of.lands).map(|floor| floor - hub[2]);
            let Some((time, sinks)) = flight(speed[2], of.fall as f32, floor, age, of.life as f32) else { continue };
            let (sin, cos) = (turn * time * std::f32::consts::TAU / 4096.0).sin_cos();
            for corner in corners {
                let [x, y, z] = [0, 1, 2].map(|axis| mesh.positions[corner][axis] - hub[axis]);
                let turned = [x, y * cos - z * sin, y * sin + z * cos];
                let gone = [speed[0] * time, speed[1] * time, sinks];
                pieces.indices.push(pieces.positions.len() as u32);
                pieces.positions.push([0, 1, 2].map(|axis| hub[axis] + turned[axis] + gone[axis]));
                pieces.uvs.extend(mesh.uvs.get(corner));
                pieces.colors.extend(mesh.colors.get(corner));
            }
            pieces.material_indices.extend(mesh.material_indices.get(MATERIALS * face..MATERIALS * (face + 1)).into_iter().flatten());
        }
        pieces
    }
}

/// Some faces that fly together: about which point they turn, how fast they go
/// and where they stop.
#[derive(Clone, Copy)]
struct Group {
    hub: [f32; 3],
    speed: [i32; 3],
    floor: Option<f32>,
}

impl Group {
    /// Those of a bone go away from the middle, and never down at first.
    fn of_bone(hub: [f32; 3], centre: [f32; 3], of: Splinters, stands: bool, chance: &mut Chance) -> Self {
        let way = [0, 1, 2].map(|axis| hub[axis] - centre[axis]);
        let long = way.iter().map(|side| side * side).sum::<f32>().sqrt().max(1.0);
        let fast = [of.speed, of.speed, of.rise].map(|speed| (speed + chance.about(of.spread)) as f32);
        let mut speed = [0, 1, 2].map(|axis| (way[axis] / long * fast[axis]).floor() as i32);
        speed[2] = speed[2].max(0);
        let floor = if stands && hub[2] >= -UNDER { -UNDER } else { hub[2] - UNDER };
        Self { hub, speed, floor: Some(floor) }
    }
}

/// How long a piece has flown after `age` frames, and how far up it is then. It
/// stops at the floor and is gone a little later.
fn flight(rise: f32, fall: f32, floor: Option<f32>, age: f32, life: f32) -> Option<(f32, f32)> {
    let (mut speed, mut high) = (rise, 0.0);
    for frame in 1..=age.ceil() as u64 {
        // A frame first adds the fall to the speed and then the speed to the place.
        speed += fall;
        let next = high + speed;
        let ends = frame as f32;
        if ends > life {
            return None;
        }
        let lands = floor.filter(|floor| next < *floor);
        let there = lands.unwrap_or(next);
        if ends > age {
            // Between two frames they are on the way.
            return Some((age, high + (there - high) * (age + 1.0 - ends)));
        }
        high = there;
        if lands.is_some() {
            return (age < ends + RESTS as f32).then_some((ends, high));
        }
    }
    (age < life).then_some((age, high))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engine::class::RenderClass;

    pub(crate) const URN: Splinters = Splinters { speed: 30, rise: 0, spread: 4, scatter: 10, life: 40, turn: 4, fall: -8, whole: true, lands: false };

    #[test]
    fn a_record_says_how_an_urn_breaks() {
        let record = [0x30, 0, 0, 0, 30, 0, 0, 0, 4, 0, 10, 0, 40, 0, 0xE8, 3, 4, 0, 0xF8, 0xFF];
        assert_eq!(Splinters::read(&record, 0), Some(URN));
        assert_eq!(Splinters::read(&record[..19], 0), None);
    }

    #[test]
    fn its_faces_fly_to_their_side_and_fall() {
        let object = LiveObject {
            name: "urnz".to_string(),
            class: RenderClass::Unclassified,
            position: [0; 3],
            rotation: [0; 3],
            visible: true,
            slot: None,
            anim_index: 0,
            form: Default::default(),
            actor: None,
        };
        let mut wreck = Wreck { id: LiveId { index: 3, generation: 1 }, object, splinters: URN, age: 0 };
        let side = |x: f32, y: f32| [[x, y, 0.0], [x, y, 30.0], [x + 1.0, y, 0.0]];
        let mesh = MeshData {
            positions: [side(50.0, 0.0), side(-50.0, 0.0), side(0.0, 50.0), side(0.0, -50.0)].concat(),
            uvs: vec![[1, 2]; 12],
            indices: (0..12).collect(),
            material_indices: vec![1; 12],
            ..MeshData::default()
        };
        let first = wreck.pieces(&mesh, None);
        assert!(first.positions.iter().zip(&mesh.positions).all(|(now, was)| (0..3).all(|axis| (now[axis] - was[axis]).abs() < 0.01)), "whole at first");
        wreck.age = 20;
        let later = wreck.pieces(&mesh, None);
        assert_eq!((later.indices.len(), later.uvs.len(), later.material_indices.len()), (12, 12, 12));
        for (face, (axis, way)) in [(0, 1.0), (0, -1.0), (1, 1.0), (1, -1.0)].into_iter().enumerate() {
            let [was, now] = [&mesh, &later].map(|mesh| mesh.positions[3 * face]);
            let gone = (now[axis] - was[axis]) * way;
            assert!((150.0..450.0).contains(&gone), "{gone} in ten frames");
            // Ten frames of falling, 8 + 16 + ... + 80, and up to 14 a frame by chance.
            assert!((now[2] - was[2] + 440.0).abs() <= 145.0, "{now:?}");
        }
        let lasts = |age| Wreck { age, ..wreck.clone() }.lasts();
        assert!(lasts(79) && !lasts(80));
    }

    #[test]
    fn one_with_bones_breaks_between_them() {
        let object = LiveObject {
            name: "skgate".to_string(),
            class: RenderClass::Unclassified,
            position: [0; 3],
            rotation: [0; 3],
            visible: true,
            slot: None,
            anim_index: 0,
            form: Default::default(),
            actor: None,
        };
        let gate = Splinters { speed: 30, rise: 50, spread: 0, scatter: 0, life: 60, turn: 0, fall: -4, whole: false, lands: false };
        let mut wreck = Wreck { id: LiveId { index: 3, generation: 1 }, object, splinters: gate, age: 20 };
        let bones = vec![[300.0, 0.0, 0.0], [-300.0, 0.0, 0.0], [0.0, 0.0, 300.0], [0.0, 0.0, -300.0]];
        let seams = Seams { bones: bones.clone(), faces: vec![0, 1, 2, 3], radius: 400.0, stands: false };
        let mesh = MeshData {
            positions: bones.iter().flat_map(|&bone| [bone; 3]).collect(),
            uvs: vec![[0; 2]; 12],
            indices: (0..12).collect(),
            material_indices: vec![1; 12],
            ..MeshData::default()
        };
        let gone = |wreck: &Wreck| -> Vec<_> {
            let now = wreck.pieces(&mesh, Some(&seams));
            now.positions.chunks(3).zip(&bones).map(|(now, was)| [0, 1, 2].map(|axis| now[0][axis] - was[axis])).collect()
        };
        // Ten frames of falling are 4 + 8 + ... + 40. The lowest does not start downwards.
        assert_eq!(gone(&wreck), [[300.0, 0.0, -220.0], [-300.0, 0.0, -220.0], [0.0, 0.0, 280.0], [0.0, 0.0, -220.0]]);
        // The floor stops those, and they are gone 6 frames later.
        wreck.splinters.lands = true;
        wreck.age = 12;
        assert_eq!(gone(&wreck)[0], [150.0, 0.0, -50.0], "it fell in the fifth");
        assert_eq!(wreck.pieces(&mesh, Some(&seams)).indices.len(), 12);
        wreck.age = 22;
        assert_eq!(wreck.pieces(&mesh, Some(&seams)).indices, [0, 1, 2], "only the upper one flies");
    }
}
