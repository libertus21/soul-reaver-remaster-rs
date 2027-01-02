//! SR1 archived object-model containers: relocation directory, object header,
//! bone table, vertex/polygon arrays and the 16-byte material records they
//! reference. Vertices are bone-local; [`rest_positions`] resolves them to the
//! rest pose. In-memory decode only: no rendering, textures or world transform.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::bigfile;
use crate::bone_hierarchy::BoneHierarchy;
use crate::level;
use crate::pose;

pub const VERTEX_STRIDE: usize = 8;
pub const POLYGON_STRIDE: usize = 12;
pub const MATERIAL_STRIDE: usize = 16;
pub const BONE_STRIDE: usize = 24;
const MAX_RELOCATIONS: u32 = 1 << 20;
pub const USAGE: &str = "expected --object-info --bigfile <DAT> --entry <INDEX>";
/// `([x, y, z], normal id)`; the position is **bone-local**, not model-space.
pub type Vertex = ([i16; 3], u16);
/// `([v1, v2, v3], normal, flags, material offset or colour)`.
pub type Polygon = ([u16; 3], u8, u8, u32);

/// Low 11 bits of the texture word are the bank page. Of the upper five, the
/// three highest say how the face is drawn ([`Paint`]).
pub const TEXTURE_PAGE_MASK: u16 = 0x07FF;

/// The texture has holes: texels without the alpha bit are not drawn.
pub const HOLES: u16 = 0x2000;
const ADDED: u16 = 0x4000;
const HALF: u16 = 0x8000;

/// How a face goes into the picture (`docs/notes/transparent-faces.md`). In the
/// order they are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Paint {
    Solid,
    /// Half of it and half of what is behind.
    Half,
    /// Its light is added to what is behind.
    Added,
    /// The same with half its light.
    HalfAdded,
}

impl Paint {
    /// What an entry of a page list says. Such an entry is a page, [`HOLES`] if it
    /// has them, and the two highest bits for this.
    pub fn of(entry: u16) -> Self {
        match entry & (ADDED | HALF) {
            0 => Self::Solid,
            HALF => Self::Half,
            ADDED => Self::Added,
            _ => Self::HalfAdded,
        }
    }

    fn entry(self, word: u16) -> u16 {
        let bits = match self {
            Self::Solid => 0,
            Self::Half => HALF,
            Self::Added => ADDED,
            Self::HalfAdded => ADDED | HALF,
        };
        word & (TEXTURE_PAGE_MASK | HOLES) | bits
    }
}

/// The page list entry of a room's face, out of its texture word.
pub fn room_paint(word: u16) -> u16 {
    let paint = match word {
        _ if word & ADDED != 0 => Paint::HalfAdded,
        _ if word & HALF != 0 => Paint::Half,
        _ => Paint::Solid,
    };
    paint.entry(word)
}

/// Decoded PC `TextureFT3` face record. The attribute words and colour stay
/// raw and uninterpreted; only the UVs and the masked page are used.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TextureRef {
    pub uvs: [[u8; 2]; 3],
    pub texture_word: u16,
    pub page: u16,
    pub attributes_a: u16,
    pub attributes: u16,
    pub colour: u32,
}

impl TextureRef {
    fn from_record(record: &[u8; MATERIAL_STRIDE]) -> Self {
        let word = u16::from_le_bytes([record[2], record[3]]);
        Self {
            uvs: [[record[0], record[1]], [record[4], record[5]], [record[8], record[9]]],
            texture_word: word,
            page: word & TEXTURE_PAGE_MASK,
            attributes_a: u16::from_le_bytes([record[6], record[7]]),
            attributes: u16::from_le_bytes([record[10], record[11]]),
            colour: u32::from_le_bytes([record[12], record[13], record[14], record[15]]),
        }
    }

    /// The page list entry of an object's face. One with holes adds its light
    /// when the lowest bits of its last byte are 1.
    fn paint(&self) -> u16 {
        let word = self.texture_word;
        let paint = match word {
            _ if word & ADDED != 0 || (word & HOLES != 0 && self.colour >> 24 & 3 == 1) => Paint::Added,
            _ if word & HALF != 0 => Paint::Half,
            _ => Paint::Solid,
        };
        paint.entry(word)
    }
}

/// A face whose texture moves. Every `speed` frames of 1/30 s it shows the next
/// of its records, and after the last the first again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovingFace {
    /// Its place in the list of faces.
    pub face: usize,
    pub frames: Arc<Vec<FaceFrame>>,
    pub speed: u32,
}

/// What a face shows: the corners in the page, and its page list entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceFrame {
    pub uvs: [[u8; 2]; 3],
    pub entry: u16,
}

impl MovingFace {
    /// What it shows `count` frames after the game began.
    pub fn at(&self, count: u32) -> Option<FaceFrame> {
        self.frames.get((count / self.speed.max(1)) as usize % self.frames.len().max(1)).copied()
    }
}

/// The faces that move in the model at `model`. Each row of its table names the
/// record of a face, and what the face shows comes after that record.
fn moving_faces(data: &[u8], model: usize, polygons: &[Polygon], textures: &[Option<TextureRef>]) -> Vec<MovingFace> {
    let Some(table) = read_u32(data, model + MOVING_AT).filter(|&at| at != 0) else { return Vec::new() };
    let table = table as usize;
    let rows = read_u32(data, table).unwrap_or(0).min(MAX_MOVING) as usize;
    let mut moving = Vec::new();
    for row in (0..rows).map(|row| table + 4 + row * MOVING_STRIDE) {
        let (Some(shown), Some(count), Some(speed)) = (read_u32(data, row), read_u32(data, row + 4), read_u32(data, row + 8)) else { break };
        let first = shown as usize + MATERIAL_STRIDE;
        let records = (count as usize).checked_mul(MATERIAL_STRIDE).and_then(|size| data.get(first..first.checked_add(size)?));
        let Some(records) = records.filter(|records| !records.is_empty()) else { continue };
        let frames = records.as_chunks().0.iter().map(TextureRef::from_record).map(|record| FaceFrame { uvs: record.uvs, entry: record.paint() });
        let frames = Arc::new(frames.collect::<Vec<_>>());
        let faces = polygons.iter().zip(textures).enumerate().filter(|(_, (polygon, texture))| texture.is_some() && polygon.3 == shown);
        moving.extend(faces.map(|(face, _)| MovingFace { face, frames: frames.clone(), speed }));
    }
    moving
}

const MOVING_AT: usize = 0x20;
const MOVING_STRIDE: usize = 12;
const MAX_MOVING: u32 = 4096;

/// One 24-byte bone record. Vertex positions stay in this bone's local frame
/// until [`rest_positions`] adds the accumulated chain of `local` translations.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Bone {
    pub first_vertex: u16, pub last_vertex: u16,
    pub local: [i16; 3], pub parent: u16,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts { pub vertices: u32, pub polygons: u32, pub materials: u32 }

/// Validation numbers for the printed boundaries and index scan.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ObjectReport {
    pub vertex_start: usize, pub vertex_count: u32, pub vertex_end: usize,
    pub polygon_start: usize, pub polygon_count: u32, pub polygon_end: usize,
    pub end_of_polygons: usize, pub out_of_range: u32,
}

/// One parsed model. `materials` holds the distinct 16-byte records that
/// textured polygons reference, in ascending offset order. `bones` is the raw
/// bone table; `vertices` keep their on-disk bone-local coordinates.
///
/// `prototype` is the padded model name as stored in the container, which is the
/// exact string the six-row class table compares. `name` is the same field with
/// trailing `_` padding removed, used for placement lookup. `class_flags` is the
/// class-flags word captured from the header at load-complete, before actor
/// initialisation reuses that slot as the parameter-program pointer.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ObjectModel {
    pub name: String, pub prototype: String, pub class_flags: u32,
    pub vertices: Vec<Vertex>, pub polygons: Vec<Polygon>,
    /// One entry per polygon: the decoded record for a textured face, else
    /// `None`. `materials` still holds the distinct raw records.
    pub textures: Vec<Option<TextureRef>>,
    pub materials: Vec<[u8; MATERIAL_STRIDE]>, pub bones: Vec<Bone>,
    pub moving: Arc<Vec<MovingFace>>,
    pub counts: Counts, pub report: ObjectReport,
}

/// Every way an object container can be refused. Each variant has its own text.
#[derive(Debug, PartialEq, Eq)]
pub enum ObjectError {
    Usage(&'static str), TruncatedDirectory, CountOutOfRange(u32), DirectoryPastEof,
    PaddingTruncated, HeaderTruncated, NotObjectContainer, TableOutOfRange, MultiPart,
    ModelHeaderOutOfRange, PolygonArrayOutOfRange, BoneTableOutOfRange,
    VertexBoundary { vertex_start: usize, vertex_count: u32, polygon_start: usize },
    PolygonBoundary { polygon_start: usize, polygon_count: u32, end_of_polygons: usize },
    MaterialOffsetInvalid { polygon: u32, offset: u32 },
    IndexOutOfRange { polygons: u32, vertex_count: u32 },
    ArchiveUnreadable(String), EntryIndexOutOfRange { index: usize, entries: usize },
    EntryOutsideFile(String),
}

impl fmt::Display for ObjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(text) => f.write_str(text),
            Self::TruncatedDirectory => f.write_str("object container has no relocation count"),
            Self::CountOutOfRange(n) => write!(f, "relocation count {n} is outside the supported range"),
            Self::DirectoryPastEof => f.write_str("relocation directory runs past the entry"),
            Self::PaddingTruncated => f.write_str("relocation-directory padding is missing"),
            Self::HeaderTruncated => f.write_str("object header is truncated"),
            Self::NotObjectContainer => f.write_str("entry does not carry an object-container name"),
            Self::TableOutOfRange => f.write_str("object table lies outside the payload"),
            Self::MultiPart => f.write_str("UNKNOWN multi-part object: table[0] == 0"),
            Self::ModelHeaderOutOfRange => f.write_str("model header lies outside the payload"),
            Self::VertexBoundary { vertex_start, vertex_count, polygon_start } => write!(f, "vertex boundary violated: vertexStart {vertex_start} + vertexCount {vertex_count}*8 != polygonStart {polygon_start}"),
            Self::PolygonBoundary { polygon_start, polygon_count, end_of_polygons } => write!(f, "polygon boundary violated: polygonStart {polygon_start} + polygonCount {polygon_count}*12 != endOfPolygons {end_of_polygons}"),
            Self::PolygonArrayOutOfRange => f.write_str("polygon array runs outside the payload"),
            Self::BoneTableOutOfRange => f.write_str("bone table runs outside the payload"),
            Self::MaterialOffsetInvalid { polygon, offset } => write!(f, "polygon {polygon} material offset {offset} is not a 16-byte record after the material start"),
            Self::IndexOutOfRange { polygons, vertex_count } => write!(f, "{polygons} polygons address vertices past the {vertex_count} loaded vertices"),
            Self::ArchiveUnreadable(detail) => write!(f, "cannot read the archive: {detail}"),
            Self::EntryIndexOutOfRange { index, entries } => write!(f, "entry index {index} is out of range (archive has {entries} entries)"),
            Self::EntryOutsideFile(detail) => write!(f, "entry slice lies outside the archive file: {detail}"),
        }
    }
}

impl ObjectError {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) | Self::ArchiveUnreadable(_)
            | Self::EntryIndexOutOfRange { .. } | Self::EntryOutsideFile(_) => 1,
            _ => 2,
        }
    }
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at.checked_add(4)?).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at.checked_add(2)?).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

/// First 12-byte object name, terminated by NUL or the `0xCD` filler.
///
/// Returns the padded **prototype** exactly as stored and the display name with
/// trailing `_` removed. The prototype is what the class table compares; the
/// display name is what placement lookup uses.
fn object_name_parts(header: &[u8]) -> Option<(String, String)> {
    let field = header.get(0x4C..0x58)?;
    let end = field.iter().position(|&byte| byte == 0 || byte == 0xCD)?;
    let prototype = std::str::from_utf8(&field[..end]).ok()?;
    let name = prototype.trim_end_matches('_');
    let valid = !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    valid.then(|| (prototype.to_string(), name.to_string()))
}

/// The class-flags word lives in the object header; it is only valid before the
/// slot is reused as the actor parameter-program pointer.
const CLASS_FLAGS_AT: usize = 0x2C;

/// First 12-byte object name, terminated by NUL or the `0xCD` filler.
fn object_name(header: &[u8]) -> Option<String> {
    object_name_parts(header).map(|(_, name)| name)
}

/// Parse one single-model object container. `N` inflates the relocation
/// directory, not a record count; `level::data_base` is reused for the same
/// `4 * roundup512(N)` base as the level containers.
pub fn parse_object(bytes: &[u8]) -> Result<ObjectModel, ObjectError> {
    let records = read_u32(bytes, 0).ok_or(ObjectError::TruncatedDirectory)?;
    if !(1..=MAX_RELOCATIONS).contains(&records) {
        return Err(ObjectError::CountOutOfRange(records));
    }
    if 4 + 4 * records as usize > bytes.len() {
        return Err(ObjectError::DirectoryPastEof);
    }
    let base = level::data_base(records);
    if base > bytes.len() {
        return Err(ObjectError::PaddingTruncated);
    }
    let data = &bytes[base..];
    let header = data.get(..0x64).ok_or(ObjectError::HeaderTruncated)?;
    let (prototype, name) = object_name_parts(header).ok_or(ObjectError::NotObjectContainer)?;
    let class_flags = read_u32(header, CLASS_FLAGS_AT).ok_or(ObjectError::HeaderTruncated)?;
    let table_at = read_u32(header, 0x0C).ok_or(ObjectError::HeaderTruncated)? as usize;
    let table_len = usize::from(read_u16(header, 0x0A).ok_or(ObjectError::HeaderTruncated)?) + 1;
    let table_end = table_at.checked_add(4 * table_len).ok_or(ObjectError::TableOutOfRange)?;
    let table = data.get(table_at..table_end).ok_or(ObjectError::TableOutOfRange)?;
    let model_at = read_u32(table, 0).ok_or(ObjectError::TableOutOfRange)? as usize;
    if model_at == 0 {
        return Err(ObjectError::MultiPart);
    }
    let model_end = model_at.checked_add(0x34).ok_or(ObjectError::ModelHeaderOutOfRange)?;
    let model = data.get(model_at..model_end).ok_or(ObjectError::ModelHeaderOutOfRange)?;
    let vertex_count = read_u32(model, 0x00).unwrap_or(0);
    let vertex_start = read_u32(model, 0x04).unwrap_or(0) as usize;
    let end_of_polygons = read_u32(model, 0x0C).unwrap_or(0) as usize;
    let polygon_count = read_u32(model, 0x10).unwrap_or(0);
    let polygon_start = read_u32(model, 0x14).unwrap_or(0) as usize;
    let bone_count = read_u32(model, 0x18).unwrap_or(0) as usize;
    let bone_start = read_u32(model, 0x1C).unwrap_or(0) as usize;
    let material_start = read_u32(model, 0x30).unwrap_or(0) as usize;
    let vertex_end = vertex_start + vertex_count as usize * VERTEX_STRIDE;
    if vertex_end != polygon_start {
        return Err(ObjectError::VertexBoundary { vertex_start, vertex_count, polygon_start });
    }
    let polygon_end = polygon_start + polygon_count as usize * POLYGON_STRIDE;
    if polygon_end != end_of_polygons {
        return Err(ObjectError::PolygonBoundary { polygon_start, polygon_count, end_of_polygons });
    }
    if polygon_end > data.len() {
        return Err(ObjectError::PolygonArrayOutOfRange);
    }
    let bone_end = bone_start.saturating_add(bone_count.saturating_mul(BONE_STRIDE));
    if bone_count > 0 && (bone_start == 0 || bone_end > data.len()) {
        return Err(ObjectError::BoneTableOutOfRange);
    }
    let vertices = data[vertex_start..vertex_end].chunks_exact(VERTEX_STRIDE).map(|v| {
        let position = [i16::from_le_bytes([v[0], v[1]]), i16::from_le_bytes([v[2], v[3]]), i16::from_le_bytes([v[4], v[5]])];
        (position, u16::from_le_bytes([v[6], v[7]]))
    }).collect();
    let bones = (0..bone_count).map(|index| {
        let record = &data[bone_start + index * BONE_STRIDE..bone_start + (index + 1) * BONE_STRIDE];
        Bone {
            first_vertex: u16::from_le_bytes([record[8], record[9]]),
            last_vertex: u16::from_le_bytes([record[10], record[11]]),
            local: [
                i16::from_le_bytes([record[12], record[13]]),
                i16::from_le_bytes([record[14], record[15]]),
                i16::from_le_bytes([record[16], record[17]]),
            ],
            parent: u16::from_le_bytes([record[18], record[19]]),
        }
    }).collect();
    let mut offsets = BTreeSet::new();
    let mut polygons = Vec::with_capacity(polygon_count as usize);
    let mut textures = Vec::with_capacity(polygon_count as usize);
    let mut out_of_range = 0;
    for (index, p) in data[polygon_start..polygon_end].chunks_exact(POLYGON_STRIDE).enumerate() {
        let indices = [u16::from_le_bytes([p[0], p[1]]), u16::from_le_bytes([p[2], p[3]]), u16::from_le_bytes([p[4], p[5]])];
        let material = read_u32(p, 8).unwrap_or(0);
        if indices.iter().any(|&vertex| vertex as usize >= vertex_count as usize) {
            out_of_range += 1;
        }
        let texture = if p[7] & 0x02 != 0 {
            let offset = material as usize;
            let aligned = offset >= material_start && (offset - material_start) % MATERIAL_STRIDE == 0;
            if !aligned || offset + MATERIAL_STRIDE > data.len() {
                return Err(ObjectError::MaterialOffsetInvalid { polygon: index as u32, offset: material });
            }
            offsets.insert(material);
            let mut record = [0u8; MATERIAL_STRIDE];
            record.copy_from_slice(&data[offset..offset + MATERIAL_STRIDE]);
            Some(TextureRef::from_record(&record))
        } else {
            None
        };
        textures.push(texture);
        polygons.push((indices, p[6], p[7], material));
    }
    if out_of_range > 0 {
        return Err(ObjectError::IndexOutOfRange { polygons: out_of_range, vertex_count });
    }
    let materials = offsets.iter().map(|&offset| {
        let at = offset as usize;
        let mut record = [0u8; MATERIAL_STRIDE];
        record.copy_from_slice(&data[at..at + MATERIAL_STRIDE]);
        record
    }).collect();
    let moving = Arc::new(moving_faces(data, model_at, &polygons, &textures));
    Ok(ObjectModel {
        moving, name, prototype, class_flags, vertices, polygons, textures, bones, materials,
        counts: Counts { vertices: vertex_count, polygons: polygon_count, materials: offsets.len() as u32 },
        report: ObjectReport {
            vertex_start, vertex_count, vertex_end, polygon_start, polygon_count,
            polygon_end, end_of_polygons, out_of_range,
        },
    })
}

/// The id of a sphere that strikes.
pub const STRIKES: u8 = 9;

/// A collision sphere of a bone, in the bone's frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sphere {
    pub bone: usize,
    /// `8` = the body that gets hit, `9` = what hits.
    pub id: u8,
    pub centre: [i32; 3],
    pub radius: i32,
    /// Raziel cannot go through it.
    pub stops: bool,
}

/// The collision spheres of every bone (`docs/notes/player-combat.md` section 4).
pub fn spheres(bytes: &[u8]) -> Vec<Sphere> {
    let mut found = Vec::new();
    let Some((data, _)) = object_view(bytes) else { return found };
    let word = |at: usize| read_u32(data, at).map(|word| word as usize);
    let half = |at: usize| data.get(at..at + 2).map(|half| i32::from(i16::from_le_bytes([half[0], half[1]])));
    let table = word(0x0C).and_then(word).and_then(|model| word(model + 0x18).zip(word(model + 0x1C)));
    let Some((bones, start)) = table else { return found };
    for bone in 0..bones.min(MAX_SPHERE_BONES) {
        let Some(shapes) = word(start + bone * BONE_STRIDE + 0x14).filter(|&shapes| shapes != 0) else {
            continue;
        };
        let Some((count, list)) = word(shapes + 8).zip(word(shapes + 12)) else { continue };
        for at in (0..count.min(MAX_BONE_SPHERES)).map(|index| list + index * SPHERE_STRIDE) {
            let fields = (half(at + 8), half(at + 10), half(at + 12), half(at + 14));
            if let ((Some(x), Some(y), Some(z), Some(radius)), Some(&id)) = (fields, data.get(at + 4)) {
                let stops = header_flags(bytes) & SOLID != 0 && word(at).is_some_and(|flags| flags & STOPS != 0);
                found.push(Sphere { bone, id, centre: [x, y, z], radius, stops });
            }
        }
    }
    found
}

/// The same object with its model `index` in the first place.
pub fn with_model(bytes: &[u8], index: usize) -> Option<Vec<u8>> {
    let base = level::data_base(read_u32(bytes, 0)?);
    let table = base + read_u32(object_view(bytes)?.0, 0x0C)? as usize;
    let model: [u8; 4] = bytes.get(table + 4 * index..)?.first_chunk().copied()?;
    let mut changed = bytes.to_vec();
    changed.get_mut(table..table + 4)?.copy_from_slice(&model);
    Some(changed)
}

/// The spheres of the body in the resting model: `(centre, radius)`.
pub fn body_spheres(bytes: &[u8]) -> Vec<([i32; 3], i32)> {
    let Ok(model) = parse_object(bytes) else { return Vec::new() };
    let place = |sphere: &Sphere| {
        let bone = bone_rest_position(&model, sphere.bone)?;
        Some(([0, 1, 2].map(|axis| bone[axis] + sphere.centre[axis]), sphere.radius))
    };
    spheres(bytes).iter().filter(|sphere| sphere.id == BODY_SPHERE).filter_map(place).collect()
}

/// The flags at the start of an object's header.
pub fn header_flags(bytes: &[u8]) -> u32 {
    object_view(bytes).and_then(|(data, _)| read_u32(data, 0)).unwrap_or(0)
}

/// How far the first model of an object reaches from its place.
fn model_radius(bytes: &[u8]) -> Option<i16> {
    let (data, _) = object_view(bytes)?;
    let model = read_u32(data, read_u32(data, 0x0C)? as usize)? as usize;
    Some(i16::from_le_bytes(data.get(model + 0x24..model + 0x26)?.try_into().ok()?))
}

/// The class flag of an object that is kept on the floor.
const ON_FLOOR: u32 = 0x200;
/// The class flags of an object that is not drawn until a script shows it, and
/// of one whose clips are only for others.
pub const UNDRAWN: u32 = 0x80;
pub const UNANIMATED: u32 = 0x4000_0000;
/// The one of an object that feels Raziel run in circles around it.
pub const CIRCLED: u32 = 0x400_0000;
/// The one of an object that is only there in its realm, and the header flag of one
/// whose realm is the spectral one.
pub const ONE_REALM: u32 = 0x200_0000;
pub const SPECTRAL: u32 = 8;

pub fn class_flags(bytes: &[u8]) -> u32 {
    object_view(bytes).and_then(|(data, _)| read_u32(data, CLASS_FLAGS_AT)).unwrap_or(0)
}

/// The clip that a thing of its physical record plays by itself, over and over
/// (`docs/notes/physical-objects.md`).
pub fn loops(bytes: &[u8]) -> Option<usize> {
    let (data, _) = object_view(bytes)?;
    let record = read_u32(data, 0x1C).filter(|&at| at != 0)? as usize;
    if read_u16(data, record + 4)? != PHYSICAL {
        return None;
    }
    let own = || (read_u16(data, record + 6)? & MOVES_BY_ITSELF != 0).then_some(0);
    if read_u16(data, record + 2)? == PICKUP
        && let Some(clip) = data.get(record + 0x10).filter(|&&clip| clip != 0xFF)
    {
        return Some(usize::from(*clip));
    }
    own()
}

/// The mark of a physical record, its class of things to take, and the flags of
/// those that move without an order.
const PHYSICAL: u16 = 0xB00B;
const PICKUP: u16 = 5;
const MOVES_BY_ITSELF: u16 = 0x8040;

/// The triangles an object is solid with at rest: the faces of its bones' own
/// shapes and the sides of their boxes (`docs/notes/object-paths.md`).
pub fn solid_triangles(bytes: &[u8]) -> Vec<[[i32; 3]; 3]> {
    solid_in(bytes, None)
}

/// The same with its bones where `poses` have them. Always as many triangles, in
/// the same order.
pub fn posed_solid_triangles(bytes: &[u8], poses: &[pose::SlotPose]) -> Vec<[[i32; 3]; 3]> {
    solid_in(bytes, Some(poses))
}

/// Whether it is solid with a box: what comes down with one crushes monsters.
pub fn has_solid_box(bytes: &[u8]) -> bool {
    let Some((data, _)) = object_view(bytes).filter(|_| header_flags(bytes) & SOLID != 0) else { return false };
    let word = |at: usize| read_u32(data, at).map(|word| word as usize);
    let Some((bones, table)) = word(0x0C).and_then(word).and_then(|model| word(model + 0x18).zip(word(model + 0x1C))) else { return false };
    let shapes = |bone: usize| word(table + bone * BONE_STRIDE + 0x14).filter(|&shapes| shapes != 0);
    (0..bones.min(MAX_SPHERE_BONES)).filter_map(shapes).any(|shapes| word(shapes + 16).is_some_and(|count| count > 0))
}

fn solid_in(bytes: &[u8], poses: Option<&[pose::SlotPose]>) -> Vec<[[i32; 3]; 3]> {
    let (Some((data, _)), Ok(model)) = (object_view(bytes), parse_object(bytes)) else { return Vec::new() };
    if header_flags(bytes) & SOLID == 0 || model.class_flags & PORTAL != 0 {
        return Vec::new();
    }
    let word = |at: usize| read_u32(data, at).map(|word| word as usize);
    let half = |at: usize| data.get(at..at + 2).map(|half| i32::from(i16::from_le_bytes([half[0], half[1]])));
    let hierarchy = BoneHierarchy::from_parents(bone_parents(&model.bones));
    let posed = poses.and_then(|poses| {
        let rest: Vec<[f32; 3]> = model.bones.iter().map(|bone| bone.local.map(f32::from)).collect();
        let points = pose::skin_positions_hierarchical(&model, &hierarchy, poses).ok()?;
        Some((points, pose::compose_with_locals(&hierarchy, poses, &rest)))
    });
    let (points, bones) = posed.unwrap_or_else(|| (rest_positions(&model), Vec::new()));
    let points: Vec<[i32; 3]> = points.iter().map(|point| point.map(|axis| axis.round() as i32)).collect();
    let mut found = Vec::new();
    let table = word(0x0C).and_then(word).and_then(|model| word(model + 0x1C));
    for bone in 0..model.bones.len().min(MAX_SPHERE_BONES) {
        let shapes = table.and_then(|table| word(table + bone * BONE_STRIDE + 0x14)).filter(|&shapes| shapes != 0);
        let (Some(shapes), Some(origin)) = (shapes, bone_rest_position(&model, bone)) else { continue };
        let list = |at: usize, size: usize| {
            let (count, start) = (word(shapes + at).unwrap_or(0), word(shapes + at + 4).unwrap_or(0));
            (0..count.min(MAX_BONE_SOLIDS)).map(move |index| start + index * size)
        };
        for at in list(0, SOLID_FACE) {
            let corner = |slot: usize| points.get(half(at + 2 * slot)? as usize).copied();
            if let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) {
                found.push([a, b, c]);
            }
        }
        for at in list(16, SOLID_BOX) {
            let side = |slot: usize| half(at + 4 + 2 * slot);
            if let (Some(a), Some(b), Some(c), Some(d), Some(e), Some(f)) = (side(0), side(1), side(2), side(3), side(4), side(5)) {
                let place = |point: [i32; 3]| match bones.get(bone) {
                    Some(matrix) => matrix.place(point.map(|axis| axis as f32)).map(|axis| axis.round() as i32),
                    None => [0, 1, 2].map(|axis| point[axis] + origin[axis]),
                };
                found.extend(box_triangles([a, b, c], [d, e, f]).map(|face| face.map(place)));
            }
        }
    }
    found
}

/// The header flags of an object that stops others, and the class flag of a
/// warp gate, whose shape only tells who goes through.
const SOLID: u32 = 0x50;
const PORTAL: u32 = 0x0100_0000;
/// The flag of a sphere that stops Raziel.
const STOPS: usize = 0x2000;
const MAX_BONE_SOLIDS: usize = 256;
const SOLID_FACE: usize = 12;
const SOLID_BOX: usize = 28;

/// The twelve triangles of a box, seen from outside.
pub(crate) fn box_triangles(low: [i32; 3], high: [i32; 3]) -> [[[i32; 3]; 3]; 12] {
    let corner = |bits: usize| std::array::from_fn(|axis| if bits >> axis & 1 == 0 { low[axis] } else { high[axis] });
    [[0, 4, 6], [0, 6, 2], [1, 3, 7], [1, 7, 5], [0, 1, 5], [0, 5, 4], [2, 6, 7], [2, 7, 3], [0, 2, 3], [0, 3, 1], [4, 5, 7], [4, 7, 6]]
        .map(|face| face.map(corner))
}

pub const BODY_SPHERE: u8 = 8;
const MAX_SPHERE_BONES: usize = 256;
const MAX_BONE_SPHERES: usize = 16;
const SPHERE_STRIDE: usize = 0x14;

/// The object header and data region, without decoding the model arrays.
/// `None` means the entry is not an object container (levels, textures, ...).
pub(crate) fn object_view(bytes: &[u8]) -> Option<(&[u8], String)> {
    let records = read_u32(bytes, 0)?;
    if !(1..=MAX_RELOCATIONS).contains(&records) || 4 + 4 * records as usize > bytes.len() {
        return None;
    }
    let base = level::data_base(records);
    let data = bytes.get(base..)?;
    let name = object_name(data.get(..0x64)?)?;
    Some((data, name))
}

/// Read one archive entry's raw bytes. Nothing is extracted or written.
pub(crate) fn read_entry_bytes(path: &Path, index: usize) -> Result<Vec<u8>, ObjectError> {
    let entries = bigfile::load_index(path)
        .map_err(|error| ObjectError::ArchiveUnreadable(error.to_string()))?;
    let entry = entries.get(index)
        .ok_or(ObjectError::EntryIndexOutOfRange { index, entries: entries.len() })?;
    bigfile::read_entry(path, entry).map_err(|error| match error {
        error @ bigfile::BigfileError::BadEntry(_) => ObjectError::EntryOutsideFile(error.to_string()),
        error => ObjectError::ArchiveUnreadable(error.to_string()),
    })
}

/// Read and parse one archive entry. The bytes stay in memory; nothing is
/// extracted or written.
pub fn read_entry(path: &Path, index: usize) -> Result<ObjectModel, ObjectError> {
    parse_object(&read_entry_bytes(path, index)?)
}

/// Accumulated bone translation for each bone: its own `local` offset plus
/// every ancestor's, exactly once. A bone that lists itself as parent ends the
/// chain; `0xFFFF` marks an unparented (root) bone.
///
/// Shared with [`crate::pose::skin_positions`], which re-adds this rest
/// translation after a pose rotates the bone-local vertices.
pub(crate) fn bone_world_offsets(bones: &[Bone]) -> Vec<[i32; 3]> {
    bones.iter().enumerate().map(|(index, _)| {
        let mut offset = [0i32; 3];
        let mut cursor = index;
        for _ in 0..bones.len() {
            let Some(bone) = bones.get(cursor) else { break };
            for axis in 0..3 {
                offset[axis] += i32::from(bone.local[axis]);
            }
            if bone.parent == u16::MAX || bone.parent as usize == cursor {
                break;
            }
            cursor = bone.parent as usize;
        }
        offset
    }).collect()
}

/// One bone's rest position in model space.
pub fn bone_rest_position(model: &ObjectModel, bone: usize) -> Option<[i32; 3]> {
    bone_world_offsets(&model.bones).get(bone).copied()
}

/// Rest-pose model-space positions: the on-disk values are bone-local, so each
/// vertex in a bone's `first_vertex..=last_vertex` range is translated by that
/// bone's accumulated translation. Skipping this leaves every body part at its
/// bone origin, which is the "triangle jumble" symptom.
pub fn rest_positions(model: &ObjectModel) -> Vec<[f32; 3]> {
    let mut positions: Vec<[i32; 3]> = model.vertices.iter().map(|(p, _)| p.map(i32::from)).collect();
    if positions.is_empty() {
        return Vec::new();
    }
    let offsets = bone_world_offsets(&model.bones);
    for (bone, offset) in model.bones.iter().zip(&offsets) {
        if bone.first_vertex == u16::MAX || bone.last_vertex == u16::MAX {
            continue;
        }
        let first = bone.first_vertex as usize;
        let last = (bone.last_vertex as usize).min(positions.len() - 1);
        if first > last {
            continue;
        }
        for position in &mut positions[first..=last] {
            for axis in 0..3 {
                position[axis] += offset[axis];
            }
        }
    }
    positions.into_iter().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect()
}

/// Triangle indices in polygon order: every polygon contributes its three
/// `u16` corners as one triangle. Shared by the rest-pose and posed viewers so
/// a pose can never change topology.
pub fn polygon_indices(model: &ObjectModel) -> Vec<u32> {
    model
        .polygons
        .iter()
        .flat_map(|(corners, _, _, _)| corners.iter().map(|&corner| u32::from(corner)))
        .collect()
}

/// Rest-pose model-space triangle mesh: bone-local `i16` positions are
/// translated by the bone table and widened 1:1, and every polygon contributes
/// its three `u16` indices as one triangle. Double-sided faces stay as two
/// opposite-winding triangles; both are real draw calls.
pub fn triangle_mesh(model: &ObjectModel) -> (Vec<[f32; 3]>, Vec<u32>) {
    (rest_positions(model), polygon_indices(model))
}

/// Rest-pose triangle mesh with per-face UVs: every polygon contributes three
/// unique vertices so a face's three UVs never fight a shared corner. Material
/// 1 is the flat fallback (untextured face); used pages start at material 2 in
/// `pages` first-use order.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TexturedMesh {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[u8; 2]>,
    pub indices: Vec<u32>,
    pub material_indices: Vec<u8>,
    /// Pages and how their faces are drawn ([`Paint::of`]).
    pub pages: Vec<u16>,
    pub moving: Arc<Vec<MovingFace>>,
    /// How each vertex takes the light; empty when the normals are not known.
    pub corners: Vec<Corner>,
}

/// How a corner of a face takes the light (`docs/notes/object-lighting.md`).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Corner {
    /// Of length 4096, turned with its bone.
    pub normal: [f32; 3],
    /// The colour of the face, when it has one.
    pub colour: Option<[u8; 3]>,
    /// The face has that colour in any light.
    pub own: bool,
}

/// How many normals the program has for the models, and their length.
const NORMALS: usize = 244;
const NORMAL_LENGTH: i32 = 4096;
/// The bits of a face: its corners have a normal each, it has a texture, and
/// it takes no light.
const SMOOTH: u8 = 1;
const TEXTURED: u8 = 2;
const UNLIT: u8 = 8;

/// The table of normals in the bytes of `sr1.dll`: vectors of one length, the
/// first of them straight up.
fn normals_in(program: &[u8]) -> Option<Vec<[i16; 3]>> {
    let rows: Vec<[i16; 4]> = program.as_chunks::<8>().0.iter().map(|row| std::array::from_fn(|part| i16::from_le_bytes([row[2 * part], row[2 * part + 1]]))).collect();
    let is_normal = |row: &[i16; 4]| {
        let length: f64 = row.iter().map(|&part| f64::from(part).powi(2)).sum::<f64>().sqrt();
        row[3] == 0 && (length - f64::from(NORMAL_LENGTH)).abs() < 8.0
    };
    let table = rows.windows(NORMALS).find(|table| table[0] == [0, 0, NORMAL_LENGTH as i16, 0] && table.iter().all(is_normal))?;
    Some(table.iter().map(|&[x, y, z, _]| [x, y, z]).collect())
}

/// How every corner of every face takes the light, when `turns` are the turns of the bones.
fn light_corners(model: &ObjectModel, normals: &[[i16; 3]], turns: &[pose::Mat3]) -> Vec<Corner> {
    if normals.is_empty() {
        return Vec::new();
    }
    let turned = |id: u16, bone: usize| {
        let normal = normals.get(usize::from(id)).copied().unwrap_or_default().map(f32::from);
        turns.get(bone).map_or(normal, |turn| turn.map(|row| row.iter().zip(normal).map(|(a, b)| a * b).sum()))
    };
    let mut own = vec![[0.0; 3]; model.vertices.len()];
    for (index, bone) in model.bones.iter().enumerate().filter(|(_, bone)| bone.first_vertex != u16::MAX && bone.last_vertex != u16::MAX) {
        for vertex in usize::from(bone.first_vertex)..=usize::from(bone.last_vertex) {
            if let (Some(own), Some((_, id))) = (own.get_mut(vertex), model.vertices.get(vertex)) {
                *own = turned(*id, index);
            }
        }
    }
    let face = |(&(corners, normal, flags, word), texture): (&Polygon, &Option<TextureRef>)| {
        let unlit = flags & UNLIT != 0;
        let colour = if flags & TEXTURED == 0 { Some(word) } else { texture.filter(|_| unlit).map(|texture| texture.colour) };
        let colour = colour.map(|colour| [colour as u8, (colour >> 8) as u8, (colour >> 16) as u8]);
        corners.map(|vertex| Corner {
            normal: if flags & SMOOTH != 0 { own.get(usize::from(vertex)).copied().unwrap_or_default() } else { turned(normal.into(), 0) },
            colour,
            own: unlit && colour.is_some(),
        })
    };
    model.polygons.iter().zip(&model.textures).flat_map(face).collect()
}

/// 1-based material index for `page`: flat is 1, then a stable page list.
pub(crate) fn page_material(pages: &mut Vec<u16>, page: u16) -> u8 {
    match pages.iter().position(|&known| known == page) {
        Some(index) => index as u8 + 2,
        None => {
            pages.push(page);
            pages.len() as u8 + 1
        }
    }
}

/// Per-face textured mesh in rest pose. Untextured faces stay as flat
/// material 1 so no geometry is dropped.
pub fn textured_mesh(model: &ObjectModel) -> TexturedMesh {
    textured_mesh_with_positions(model, &rest_positions(model))
}

/// Per-face textured mesh built from caller-supplied model-space positions.
///
/// UVs, material indices, pages and topology come from `model`; only the
/// position of each polygon corner is taken from `positions` (indexed like
/// [`ObjectModel::vertices`]). The skinning path uses this so a produced pose
/// reaches the exact vertices the renderer draws, including the per-face
/// duplication.
pub fn textured_mesh_with_positions(
    model: &ObjectModel,
    positions: &[[f32; 3]],
) -> TexturedMesh {
    let mut out = TexturedMesh { moving: model.moving.clone(), ..TexturedMesh::default() };
    for ((corners, _, _, _), texture) in model.polygons.iter().zip(&model.textures) {
        let base = out.positions.len() as u32;
        let material = texture.map_or(1, |record| page_material(&mut out.pages, record.paint()));
        for (corner, &vertex) in corners.iter().enumerate() {
            out.positions.push(positions[vertex as usize]);
            out.uvs.push(texture.map_or([0, 0], |record| record.uvs[corner]));
            out.material_indices.push(material);
        }
        out.indices.extend([base, base + 1, base + 2]);
    }
    out
}

/// The index dword echoes the last four characters of an asset name,
/// uppercased; `None` for names shorter than four characters.
fn suffix_key(name: &str) -> Option<[u8; 4]> {
    let bytes = name.as_bytes();
    let mut key = [0u8; 4];
    key.copy_from_slice(bytes.get(bytes.len().checked_sub(4)?..)?);
    key.make_ascii_uppercase();
    Some(key)
}

/// What comes between the name of an object and the number of one of its models.
const MODEL: char = '#';

/// The name of model `index` of the object `name`.
pub fn model_name(name: &str, index: usize) -> String {
    if index == 0 { name.to_string() } else { format!("{name}{MODEL}{index}") }
}

/// Resolve placed-object names to archived models through the index suffix.
/// The index is loaded once; resolved meshes are cached per placed name.
pub struct ModelResolver {
    path: PathBuf,
    entries: Vec<bigfile::BigfileEntry>,
    by_suffix: HashMap<[u8; 4], Vec<usize>>,
    cache: HashMap<String, Option<(Vec<[f32; 3]>, Vec<u32>)>>,
    textured_cache: HashMap<String, Option<TexturedMesh>>,
    model_cache: HashMap<String, Option<ObjectModel>>,
    monster_cache: HashMap<String, Option<crate::monster_anim::MonsterAnimTable>>,
    /// Those that the models name by number; empty without the game's program.
    normals: Vec<[i16; 3]>,
}

impl ModelResolver {
    pub fn load(path: &Path) -> Result<Self, ObjectError> {
        let entries = bigfile::load_index(path)
            .map_err(|error| ObjectError::ArchiveUnreadable(error.to_string()))?;
        let mut by_suffix: HashMap<[u8; 4], Vec<usize>> = HashMap::new();
        for (index, entry) in entries.iter().enumerate() {
            by_suffix.entry(entry.suffix).or_default().push(index);
        }
        Ok(Self {
            path: path.to_path_buf(),
            entries,
            by_suffix,
            cache: HashMap::new(),
            textured_cache: HashMap::new(),
            model_cache: HashMap::new(),
            monster_cache: HashMap::new(),
            normals: std::fs::read(path.with_file_name("sr1.dll")).ok().and_then(|program| normals_in(&program)).unwrap_or_default(),
        })
    }

    /// Model-space mesh for `name`, or `None` when no container matches.
    pub fn mesh(&mut self, name: &str) -> Option<(Vec<[f32; 3]>, Vec<u32>)> {
        if !self.cache.contains_key(name) {
            let mesh = self.model(name).map(triangle_mesh);
            self.cache.insert(name.to_string(), mesh);
        }
        self.cache.get(name).cloned().flatten()
    }

    /// Per-face textured mesh for `name`, cached separately from the flat mesh.
    pub fn textured(&mut self, name: &str) -> Option<TexturedMesh> {
        if !self.textured_cache.contains_key(name) {
            let normals = std::mem::take(&mut self.normals);
            let mesh = self.model(name).map(|model| TexturedMesh { corners: light_corners(model, &normals, &[]), ..textured_mesh(model) });
            self.normals = normals;
            self.textured_cache.insert(name.to_string(), mesh);
        }
        self.textured_cache.get(name).cloned().flatten()
    }

    /// The corners of `name` for the marks on its skin: which each bone has, where
    /// they are from it, and where on the model at rest in the order of its faces.
    pub fn skin(&mut self, name: &str) -> Option<crate::engine::marks::Body> {
        let model = self.model(name)?;
        let part = |bone: &Bone| (bone.last_vertex != u16::MAX && bone.first_vertex <= bone.last_vertex).then(|| (usize::from(bone.first_vertex), usize::from(bone.last_vertex)));
        Some(crate::engine::marks::Body {
            bones: Vec::new(),
            parts: model.bones.iter().map(part).collect(),
            corners: model.vertices.iter().map(|(at, _)| at.map(i32::from)).collect(),
            rest: rest_positions(model).into_iter().map(|at| at.map(|side| side as f32)).collect(),
        })
    }

    /// How big the model of `name` says it is, whether its place is on the floor,
    /// and the bone of each of its faces: the first of those of its corners.
    pub fn seams(&mut self, name: &str) -> Option<crate::engine::shatter::Seams> {
        let bytes = self.read_bytes(name)?;
        let model = self.model(name)?;
        let bone_of = |corner: u16| model.bones.iter().position(|bone| bone.last_vertex != u16::MAX && (bone.first_vertex..=bone.last_vertex).contains(&corner));
        let faces = model.polygons.iter().map(|(corners, ..)| corners.iter().filter_map(|&corner| bone_of(corner)).min().unwrap_or_default());
        Some(crate::engine::shatter::Seams { bones: Vec::new(), faces: faces.collect(), radius: model_radius(&bytes).unwrap_or_default().into(), stands: header_flags(&bytes) & ON_FLOOR != 0 })
    }

    /// Bone count of `name`'s archived model, or `None` when it does not resolve.
    ///
    /// The animation slot count is the model's bone count, not an `.SRA` field
    /// (`docs/notes/sra-slot-pose.md`).
    pub fn bone_count(&mut self, name: &str) -> Option<usize> {
        self.model(name).map(|model| model.bones.len())
    }

    /// `animation` for the body of `name`.
    pub fn fitted(&mut self, animation: crate::sra::SraAnimation, name: &str) -> crate::sra::SraAnimation {
        match self.model(name) {
            Some(model) => animation.with_rest(model),
            None => animation,
        }
    }

    /// Where `poses` put every bone of `name`, and the bone that `bone` hangs from.
    pub fn bones_of(&mut self, name: &str, poses: &[crate::pose::SlotPose], bone: usize) -> Option<(Vec<crate::pose::PoseMatrix>, usize)> {
        let model = self.model(name)?;
        let parent = usize::from(model.bones.get(bone)?.parent);
        let hierarchy = BoneHierarchy::from_parents(bone_parents(&model.bones));
        let rest: Vec<[f32; 3]> = model.bones.iter().map(|bone| bone.local.map(f32::from)).collect();
        Some((crate::pose::compose_with_locals(&hierarchy, poses, &rest), parent))
    }

    /// Per-face textured mesh for `name` with every vertex skinned by one root
    /// yaw plus an optional decoded animation pose list.
    ///
    /// Without `animation` the root pose is produced with
    /// [`pose::pose_from_yaw`] and applied through
    /// [`pose::skin_positions_hierarchical`], the same path the hierarchy viewer
    /// uses. The tree comes from each bone's `+18` parent word; that record
    /// block is the array `slot_descriptor::locate_descriptor_array` resolves
    /// from the model header's bone-table base.
    ///
    /// When `animation` is present, the produced root yaw is pre-multiplied onto
    /// slot `0` ([`pose::compose_root_yaw`]) so the movement facing still turns
    /// the animated body. Missing slots stay at rest, exactly like a short pose
    /// file; extra slots are ignored.
    ///
    /// Only the player consumes this today. Level-placed objects carry no
    /// rotation field in the authored record, so they keep the rest mesh.
    pub fn posed_textured_with_poses(
        &mut self,
        name: &str,
        yaw_binary: f32,
        animation: Option<&[pose::SlotPose]>,
    ) -> Option<TexturedMesh> {
        self.model(name)?;
        let model = self.model_cache.get(name)?.as_ref()?;
        let hierarchy = BoneHierarchy::from_parents(bone_parents(&model.bones));
        let mut poses = match animation {
            Some(poses) => poses.to_vec(),
            None => pose::pose_from_yaw(model.bones.len(), yaw_binary, [0.0; 3]),
        };
        if animation.is_some() {
            if let Some(root) = poses.first_mut() {
                pose::compose_root_yaw(root, yaw_binary);
            }
        }
        let positions = pose::skin_positions_hierarchical(model, &hierarchy, &poses).ok()?;
        let turns: Vec<_> = pose::compose_with_locals(&hierarchy, &poses, &[]).iter().map(|bone| bone.rotation).collect();
        Some(TexturedMesh { corners: light_corners(model, &self.normals, &turns), ..textured_mesh_with_positions(model, &positions) })
    }

    fn model(&mut self, name: &str) -> Option<&ObjectModel> {
        if !self.model_cache.contains_key(name) {
            let model = self.read_model(name);
            self.model_cache.insert(name.to_string(), model);
        }
        self.model_cache.get(name).and_then(Option::as_ref)
    }

    /// The original's monster animation tables for `name`, when it is a monster.
    pub fn monster_anims(&mut self, name: &str) -> Option<&crate::monster_anim::MonsterAnimTable> {
        if !self.monster_cache.contains_key(name) {
            let table = self.read_bytes(name).and_then(|bytes| crate::monster_anim::MonsterAnimTable::parse(&bytes));
            self.monster_cache.insert(name.to_string(), table);
        }
        self.monster_cache.get(name).and_then(Option::as_ref)
    }

    /// The archived container called `name`, or the loose one. One of
    /// [`model_name`] has that model in the first place.
    pub fn read_bytes(&self, name: &str) -> Option<Vec<u8>> {
        if let Some((name, model)) = name.split_once(MODEL) {
            return with_model(&self.read_bytes(name)?, model.parse().ok()?);
        }
        self.archived_bytes(name).or_else(|| crate::loose::object_bytes(&self.path, name))
    }

    fn archived_bytes(&self, name: &str) -> Option<Vec<u8>> {
        for &index in self.by_suffix.get(&suffix_key(name)?)? {
            let Some(entry) = self.entries.get(index) else { continue };
            let Ok(bytes) = bigfile::read_entry(&self.path, entry) else { continue };
            if parse_object(&bytes).is_ok_and(|model| model.name.eq_ignore_ascii_case(name)) {
                return Some(bytes);
            }
        }
        None
    }

    fn read_model(&self, name: &str) -> Option<ObjectModel> {
        parse_object(&self.read_bytes(name)?).ok()
    }
}

/// The parent word of every bone as [`BoneHierarchy::from_parents`] expects it:
/// `0xFFFF` (no parent) becomes `-1`, every other index is kept.
fn bone_parents(bones: &[Bone]) -> Vec<i16> {
    bones
        .iter()
        .map(|bone| {
            if bone.parent == u16::MAX {
                -1
            } else {
                bone.parent as i16
            }
        })
        .collect()
}

/// Lines for `--object-info`: counts, both boundary identities and the index
/// scan. A violated boundary or a non-zero index count never reaches this call.
pub fn info_lines(model: &ObjectModel) -> Vec<String> {
    let r = &model.report;
    let ranged = model.bones.iter()
        .filter(|bone| bone.first_vertex != u16::MAX && bone.last_vertex != u16::MAX)
        .count();
    vec![
        format!("object {} vertices={} polygons={} materials={} bones={}", model.name, model.counts.vertices, model.counts.polygons, model.counts.materials, model.bones.len()),
        format!("  vertex boundary: vertexStart {} + vertexCount {}*8 = {} == polygonStart {} (satisfied)", r.vertex_start, r.vertex_count, r.vertex_end, r.polygon_start),
        format!("  polygon boundary: polygonStart {} + polygonCount {}*12 = {} == endOfPolygons {} (satisfied)", r.polygon_start, r.polygon_count, r.polygon_end, r.end_of_polygons),
        format!("  indices out_of_range={} (must be 0)", r.out_of_range),
        format!("  rest pose: {ranged}/{} bones displace their vertex ranges; vertices are bone-local until applied", model.bones.len()),
    ]
}

/// Synthetic single-model container shared with the CLI tests: 3 vertices,
/// 2 polygons, 1 material.
#[cfg(test)]
pub(crate) fn synthetic_model() -> Vec<u8> {
    let mut bytes = 1u32.to_le_bytes().to_vec();
    bytes.extend_from_slice(&12u32.to_le_bytes());
    bytes.resize(level::data_base(1), 0);
    let mut data = vec![0u8; 0x100];
    data[0x0C..0x10].copy_from_slice(&100u32.to_le_bytes());
    data[0x4C..0x54].copy_from_slice(b"raziel__");
    data[100..104].copy_from_slice(&120u32.to_le_bytes());
    data[120..124].copy_from_slice(&3u32.to_le_bytes());
    data[124..128].copy_from_slice(&176u32.to_le_bytes());
    data[132..136].copy_from_slice(&224u32.to_le_bytes());
    data[136..140].copy_from_slice(&2u32.to_le_bytes());
    data[140..144].copy_from_slice(&200u32.to_le_bytes());
    data[168..172].copy_from_slice(&228u32.to_le_bytes());
    for (i, vertex) in [[1i16, 2, 3], [4, 5, 6], [7, 8, 9]].iter().enumerate() {
        let at = 176 + i * 8;
        for (j, value) in vertex.iter().enumerate() {
            data[at + 2 * j..at + 2 * j + 2].copy_from_slice(&value.to_le_bytes());
        }
        data[at + 6..at + 8].copy_from_slice(&(7 + i as u16).to_le_bytes());
    }
    data[200..206].copy_from_slice(&[0, 0, 1, 0, 2, 0]);
    data[206] = 5;
    data[207] = 0x02;
    data[208..212].copy_from_slice(&228u32.to_le_bytes());
    data[212..218].copy_from_slice(&[0, 0, 2, 0, 1, 0]);
    data[220..224].copy_from_slice(&0x0011_2233u32.to_le_bytes());
    data[228..244].copy_from_slice(&[0xAB; 16]);
    bytes.extend_from_slice(&data);
    bytes
}

/// Synthetic two-bone container: a tetrahedron whose two upper vertices are
/// stored in a bone-local frame 10 units below their rest position, plus one
/// opposite-winding duplicate face (a double-sided quad-less triangle).
#[cfg(test)]
pub(crate) fn synthetic_bone_model() -> Vec<u8> {
    let mut bytes = 1u32.to_le_bytes().to_vec();
    bytes.extend_from_slice(&12u32.to_le_bytes());
    bytes.resize(level::data_base(1), 0);
    let mut data = vec![0u8; 0x200];
    data[0x0C..0x10].copy_from_slice(&100u32.to_le_bytes());
    data[0x4C..0x54].copy_from_slice(b"raziel__");
    data[100..104].copy_from_slice(&120u32.to_le_bytes());
    for (offset, value) in [(0x00, 4u32), (0x04, 220), (0x0C, 312), (0x10, 5), (0x14, 252), (0x18, 2), (0x1C, 172), (0x30, 312)] {
        data[120 + offset..124 + offset].copy_from_slice(&value.to_le_bytes());
    }
    data[180..182].copy_from_slice(&0u16.to_le_bytes());
    data[182..184].copy_from_slice(&1u16.to_le_bytes());
    data[190..192].copy_from_slice(&0u16.to_le_bytes());
    data[204..206].copy_from_slice(&2u16.to_le_bytes());
    data[206..208].copy_from_slice(&3u16.to_le_bytes());
    data[212..214].copy_from_slice(&10i16.to_le_bytes());
    data[214..216].copy_from_slice(&0u16.to_le_bytes());
    for (index, vertex) in [[0i16, 0, 0], [10, 0, 0], [0, 10, -10], [0, 0, 0]].iter().enumerate() {
        let at = 220 + index * 8;
        for (axis, value) in vertex.iter().enumerate() {
            data[at + 2 * axis..at + 2 * axis + 2].copy_from_slice(&value.to_le_bytes());
        }
    }
    for (index, corners) in [[0u16, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3], [0, 1, 2]].iter().enumerate() {
        let at = 252 + index * POLYGON_STRIDE;
        for (axis, value) in corners.iter().enumerate() {
            data[at + 2 * axis..at + 2 * axis + 2].copy_from_slice(&value.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&data);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> Vec<u8> {
        synthetic_model()
    }

    #[test]
    fn the_normals_are_a_run_of_vectors_of_one_length() {
        let mut program = vec![0u8; 24];
        let up = [0i16, 0, 4096, 0].map(i16::to_le_bytes).concat();
        program.extend(up.repeat(NORMALS - 1));
        assert_eq!(normals_in(&program), None, "one is missing");
        program.extend([4096i16, 0, 0, 0].map(i16::to_le_bytes).concat());
        program.extend([7u8; 16]);
        let normals = normals_in(&program).expect("the table");
        assert_eq!((normals.len(), normals[0], normals[NORMALS - 1]), (NORMALS, [0, 0, 4096], [4096, 0, 0]));
    }

    #[test]
    fn a_face_takes_the_light_as_a_whole_or_by_its_corners() {
        let bone = Bone { first_vertex: 0, last_vertex: 2, ..Bone::default() };
        let texture = Some(TextureRef { colour: 0x0030_2010, ..TextureRef::default() });
        let model = ObjectModel {
            vertices: vec![([0; 3], 1), ([0; 3], 1), ([0; 3], 0)],
            polygons: [SMOOTH | TEXTURED, TEXTURED, TEXTURED | UNLIT, 0].map(|flags| ([0, 1, 2], 0, flags, 0x0000_0040)).to_vec(),
            textures: vec![texture, texture, texture, None],
            bones: vec![bone],
            ..ObjectModel::default()
        };
        let (up, ahead) = ([0, 0, 4096], [4096, 0, 0]);
        let quarter = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let corners = light_corners(&model, &[up, ahead], &[quarter]);
        assert_eq!(corners.len(), 12);
        assert_eq!([corners[0].normal, corners[2].normal], [[0.0, 4096.0, 0.0], [0.0, 0.0, 4096.0]], "smooth, turned with the bone");
        assert_eq!((corners[3].normal, corners[3].colour), ([0.0, 0.0, 4096.0], None), "flat");
        assert_eq!((corners[6].colour, corners[6].own), (Some([0x10, 0x20, 0x30]), true), "in no light");
        assert_eq!((corners[9].colour, corners[9].own), (Some([0x40, 0, 0]), false), "without a texture");
        assert!(light_corners(&model, &[], &[quarter]).is_empty(), "without the table");
    }

    #[test]
    fn parses_counts_arrays_and_both_boundaries() {
        let parsed = parse_object(&model()).expect("synthetic object must parse");
        assert_eq!(parsed.name, "raziel");
        assert_eq!(parsed.counts, Counts { vertices: 3, polygons: 2, materials: 1 });
        assert_eq!(parsed.vertices[0], ([1, 2, 3], 7));
        assert_eq!(parsed.polygons[0], ([0, 1, 2], 5, 0x02, 228));
        assert_eq!(parsed.materials[0], [0xAB; 16]);
        assert_eq!((parsed.report.vertex_end, parsed.report.polygon_end), (200, 224));
        assert_eq!(parsed.report.out_of_range, 0);
    }

    #[test]
    fn exposes_the_padded_prototype_and_the_load_time_class_flags() {
        let mut bytes = model();
        let base = level::data_base(1);
        bytes[base + 0x2C..base + 0x30].copy_from_slice(&0x0004_0000u32.to_le_bytes());
        let parsed = parse_object(&bytes).expect("synthetic object must parse");
        assert_eq!(parsed.prototype, "raziel__", "the padded field, not the trimmed name");
        assert_eq!(parsed.name, "raziel");
        assert_eq!(parsed.class_flags, 0x0004_0000);
    }

    #[test]
    fn refuses_multipart_and_non_object_headers() {
        let mut bytes = model();
        let table = level::data_base(1) + 100;
        bytes[table..table + 4].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(parse_object(&bytes), Err(ObjectError::MultiPart));
        let mut bytes = model();
        bytes[level::data_base(1) + 0x4C] = 0xFF;
        assert_eq!(parse_object(&bytes), Err(ObjectError::NotObjectContainer));
    }

    #[test]
    fn rejects_bad_indices_boundaries_and_material_offsets() {
        let polygon = level::data_base(1) + 200;
        let model_at = level::data_base(1) + 120;
        let mut bytes = model();
        bytes[polygon + 4..polygon + 6].copy_from_slice(&3u16.to_le_bytes());
        assert!(matches!(
            parse_object(&bytes),
            Err(ObjectError::IndexOutOfRange { polygons: 1, vertex_count: 3 })
        ));
        let mut bytes = model();
        bytes[model_at + 0x0C..model_at + 0x10].copy_from_slice(&0u32.to_le_bytes());
        assert!(matches!(parse_object(&bytes), Err(ObjectError::PolygonBoundary { .. })));
        let mut bytes = model();
        bytes[polygon + 8..polygon + 12].copy_from_slice(&229u32.to_le_bytes());
        assert!(matches!(parse_object(&bytes), Err(ObjectError::MaterialOffsetInvalid { .. })));
    }

    #[test]
    fn rejects_truncated_directories_and_headers() {
        let bytes = model();
        assert_eq!(parse_object(&[]), Err(ObjectError::TruncatedDirectory));
        assert_eq!(parse_object(&bytes[..4]), Err(ObjectError::DirectoryPastEof));
        assert_eq!(
            parse_object(&bytes[..level::data_base(1) - 1]),
            Err(ObjectError::PaddingTruncated)
        );
        assert_eq!(
            parse_object(&bytes[..level::data_base(1) + 0x20]),
            Err(ObjectError::HeaderTruncated)
        );
        assert_eq!(
            parse_object(&bytes[..level::data_base(1) + 100]),
            Err(ObjectError::TableOutOfRange)
        );
    }

    /// Minimal archive whose index entry carries `suffix` in its 4th dword.
    fn archive(suffix: [u8; 4], payload: Vec<u8>) -> Vec<u8> {
        let mut bytes = 1u32.to_le_bytes().to_vec();
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&20u32.to_le_bytes());
        bytes.extend_from_slice(&suffix);
        bytes.extend_from_slice(&payload);
        bytes
    }

    #[test]
    fn triangle_mesh_widens_positions_and_keeps_each_first_triangle() {
        let parsed = parse_object(&model()).expect("synthetic object must parse");
        let (positions, indices) = triangle_mesh(&parsed);
        assert_eq!(positions, vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]]);
        assert_eq!(indices, vec![0, 1, 2, 0, 2, 1]);
    }

    /// Unique vertices, unique faces and unique undirected edges after welding
    /// coincident positions and collapsing double-sided duplicates.
    fn welded_topology(positions: &[[f32; 3]], indices: &[u32]) -> (usize, usize, usize, usize) {
        let mut welded = Vec::with_capacity(positions.len());
        let mut seen: HashMap<[i32; 3], usize> = HashMap::new();
        for position in positions {
            let key = [position[0] as i32, position[1] as i32, position[2] as i32];
            let next = seen.len();
            welded.push(*seen.entry(key).or_insert(next));
        }
        let mut faces: BTreeSet<[usize; 3]> = BTreeSet::new();
        let mut edges: HashMap<(usize, usize), u32> = HashMap::new();
        let mut used: BTreeSet<usize> = BTreeSet::new();
        for triangle in indices.chunks_exact(3) {
            let mut corners = [
                welded[triangle[0] as usize],
                welded[triangle[1] as usize],
                welded[triangle[2] as usize],
            ];
            corners.sort_unstable();
            if corners[0] == corners[1] || corners[1] == corners[2] || !faces.insert(corners) {
                continue;
            }
            used.extend(corners);
            for (a, b) in [(corners[0], corners[1]), (corners[1], corners[2]), (corners[0], corners[2])] {
                *edges.entry((a, b)).or_insert(0) += 1;
            }
        }
        let nonmanifold = edges.values().filter(|&&count| count > 2).count();
        (used.len(), edges.len(), faces.len(), nonmanifold)
    }

    #[test]
    fn rest_pose_applies_bone_offsets_and_is_a_closed_euler_two_mesh() {
        let parsed = parse_object(&synthetic_bone_model()).expect("bone model must parse");
        assert_eq!(parsed.bones.len(), 2);
        assert_eq!(parsed.bones[1].local, [0, 0, 10]);
        let (positions, indices) = triangle_mesh(&parsed);
        assert_eq!(
            positions,
            vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 10.0]]
        );
        assert_eq!(indices, vec![0, 2, 1, 0, 1, 3, 1, 2, 3, 2, 0, 3, 0, 1, 2]);
        let (vertices, edges, faces, nonmanifold) = welded_topology(&positions, &indices);
        assert_eq!((vertices, edges, faces), (4, 6, 4), "double-sided duplicate counts once");
        assert_eq!(
            vertices as isize - edges as isize + faces as isize,
            2,
            "a closed rest-pose mesh has Euler characteristic 2"
        );
        assert_eq!(nonmanifold, 0);
    }

    #[test]
    fn rejects_a_bone_table_outside_the_payload() {
        let mut bytes = synthetic_bone_model();
        let model_at = level::data_base(1) + 120;
        bytes[model_at + 0x18..model_at + 0x1C].copy_from_slice(&20u32.to_le_bytes());
        assert_eq!(parse_object(&bytes), Err(ObjectError::BoneTableOutOfRange));
    }

    #[test]
    fn resolver_keys_on_the_uppercase_suffix_then_verifies_the_name() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let path = tmp.path().join("BIGFILE.DAT");
        std::fs::write(&path, archive(*b"ZIEL", model())).expect("synthetic archive");
        let mut resolver = ModelResolver::load(&path).expect("index must load");
        assert_eq!(resolver.mesh("raziel").map(|(v, i)| (v.len(), i.len())), Some((3, 6)));
        assert_eq!(resolver.mesh("raziel").map(|(v, _)| v.len()), Some(3), "cached");
        assert!(resolver.mesh("campath").is_none(), "suffix LOCK does not match ZIEL");
        assert!(resolver.mesh("raz").is_none(), "names shorter than four characters do not map");
    }

    #[test]
    fn posed_textured_rotates_the_rendered_vertices_by_the_root_yaw() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let path = tmp.path().join("BIGFILE.DAT");
        std::fs::write(&path, archive(*b"ZIEL", synthetic_bone_model()))
            .expect("synthetic archive");
        let mut resolver = ModelResolver::load(&path).expect("index must load");

        let rest = resolver.textured("raziel").expect("rest textured mesh");
        let zero = resolver
            .posed_textured_with_poses("raziel", 0.0, None)
            .expect("zero yaw textured mesh");
        assert_eq!(zero, rest, "a zero yaw must reproduce the rendered rest mesh");

        let quarter = resolver
            .posed_textured_with_poses("raziel", pose::BINARY_ANGLE_UNITS_PER_TURN / 4.0, None)
            .expect("quarter-turn textured mesh");
        assert_eq!(
            quarter.indices, rest.indices,
            "a produced pose never changes rendered topology"
        );
        assert_ne!(quarter.positions, rest.positions, "the root yaw must move vertices");
        assert!(
            !quarter.positions.iter().any(|p| *p == [10.0, 0.0, 0.0]),
            "the rest vertex at +10 X must have rotated away"
        );
        assert!(
            quarter
                .positions
                .iter()
                .any(|p| p[0].abs() < 1e-4 && (p[1] - 10.0).abs() < 1e-4 && p[2].abs() < 1e-4),
            "+10 X must land on +10 Y for a quarter turn"
        );
    }

    #[test]
    fn posed_textured_with_poses_applies_animation_slots() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let path = tmp.path().join("BIGFILE.DAT");
        std::fs::write(&path, archive(*b"ZIEL", synthetic_bone_model()))
            .expect("synthetic archive");
        let mut resolver = ModelResolver::load(&path).expect("index must load");

        let rest = resolver.textured("raziel").expect("rest textured mesh");
        let rotation = pose::rotation_from_binary_angles(1024.0, 0.0, 0.0);
        let mut animated_root = [0.0f32; 13];
        for row in 0..3 {
            for col in 0..3 {
                animated_root[row * 3 + col] = rotation[row][col];
            }
        }
        animated_root[9] = 1.0;
        let identity = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0];
        let animated = resolver
            .posed_textured_with_poses("raziel", 0.0, Some(&[animated_root, identity]))
            .expect("animated textured mesh");

        assert_eq!(animated.indices, rest.indices, "animation never changes topology");
        assert_ne!(
            animated.positions, rest.positions,
            "the decoded root slot must reach the rendered vertices"
        );
    }

    #[test]
    fn exposes_face_records_and_masks_the_page() {
        let mut bytes = model();
        let record = level::data_base(1) + 228;
        let raw = [40, 134, 0x04, 0x08, 22, 134, 0x08, 0x01, 41, 128, 0, 0, 0x80, 0x80, 0x80, 0x34];
        bytes[record..record + 16].copy_from_slice(&raw);
        let parsed = parse_object(&bytes).expect("synthetic object must parse");
        let texture = parsed.textures[0].expect("first face is textured");
        assert_eq!(texture.uvs, [[40, 134], [22, 134], [41, 128]]);
        assert_eq!(texture.texture_word, 0x0804, "the raw word keeps its flags");
        assert_eq!(texture.page, 4, "the page is the low 11 bits only");
        assert_eq!(
            (texture.attributes_a, texture.attributes, texture.colour),
            (0x0108, 0x0000, 0x3480_8080)
        );
        assert_eq!(parsed.textures[1], None, "the untextured face has no record");
        assert_eq!(&parsed.materials[0][0..4], &raw[0..4], "raw records stay exposed");
    }

    #[test]
    fn a_face_that_moves_shows_the_records_after_its_own_in_turn() {
        let mut bytes = model();
        let base = level::data_base(1);
        let own = parse_object(&bytes).expect("model").polygons[0].3;
        let table = bytes.len() - base;
        bytes[base + 120 + MOVING_AT..][..4].copy_from_slice(&(table as u32).to_le_bytes());
        let shown = table as u32 + 28;
        for word in [2, own, 0, 1, shown, 2, 3] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for page in [7u8, 8, 9] {
            bytes.extend_from_slice(&[page, 1, page, 0x08, 2, 2, 0, 0, 3, 3, 0, 0, 0x80, 0x80, 0x80, 0x34]);
        }
        assert!(parse_object(&bytes).expect("no face has it").moving.is_empty(), "a row without frames and one without a face");
        let first = parse_object(&bytes).expect("model").report.polygon_start;
        bytes[base + first + 8..][..4].copy_from_slice(&shown.to_le_bytes());
        // Its records are in the list of the materials.
        bytes[base + 120 + 0x30..][..4].copy_from_slice(&shown.to_le_bytes());
        let parsed = parse_object(&bytes).expect("model");
        assert_eq!(parsed.moving.len(), 1);
        let page = |count| parsed.moving[0].at(count).expect("a record").entry & TEXTURE_PAGE_MASK;
        assert_eq!([0, 2, 3, 5, 6, 9].map(page), [8, 8, 9, 9, 8, 9]);
        assert_eq!(textured_mesh(&parsed).moving, parsed.moving);
    }

    #[test]
    fn a_texture_word_says_how_its_faces_are_drawn() {
        let object = |texture_word, last: u32| TextureRef { texture_word, colour: last << 24, ..TextureRef::default() }.paint();
        let shown = |entry: u16| (entry & TEXTURE_PAGE_MASK, entry & HOLES != 0, Paint::of(entry));
        assert_eq!(shown(object(0x1807, 0x34)), (7, false, Paint::Solid), "other bits do not count");
        assert_eq!(shown(object(0x2007, 0x34)), (7, true, Paint::Solid));
        assert_eq!(shown(object(0x2007, 0x35)), (7, true, Paint::Added));
        assert_eq!(shown(object(0x0007, 0x35)), (7, false, Paint::Solid));
        assert_eq!(shown(object(0x6007, 0x26)), (7, true, Paint::Added));
        assert_eq!(shown(object(0xA007, 0x26)), (7, true, Paint::Half));
        assert_eq!(shown(room_paint(0x4007)), (7, false, Paint::HalfAdded));
        assert_eq!(shown(room_paint(0xA007)), (7, true, Paint::Half));
        assert_eq!(shown(room_paint(0x2007)), (7, true, Paint::Solid));
    }

    #[test]
    fn textured_mesh_expands_faces_and_keeps_flat_fallback() {
        let mut bytes = model();
        let record = level::data_base(1) + 228;
        bytes[record + 2..record + 4].copy_from_slice(&4u16.to_le_bytes());
        let parsed = parse_object(&bytes).expect("synthetic object must parse");
        let mesh = textured_mesh(&parsed);
        assert_eq!(mesh.pages, vec![4]);
        assert_eq!(mesh.positions.len(), 6);
        assert_eq!(mesh.indices, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(mesh.material_indices, vec![2, 2, 2, 1, 1, 1]);
        assert_eq!(&mesh.uvs[..3], &[[0xAB, 0xAB]; 3]);
        assert_eq!(&mesh.uvs[3..], &[[0, 0]; 3], "the untextured face samples flat");
        assert_eq!(mesh.positions[3], [1.0, 2.0, 3.0]);
        assert_eq!(mesh.positions[5], [4.0, 5.0, 6.0]);
    }

    /// Index of the longest bounding-box axis of `positions`.
    fn tallest_axis(positions: &[[f32; 3]]) -> usize {
        let mut minimum = [f32::INFINITY; 3];
        let mut maximum = [f32::NEG_INFINITY; 3];
        for position in positions {
            for axis in 0..3 {
                minimum[axis] = minimum[axis].min(position[axis]);
                maximum[axis] = maximum[axis].max(position[axis]);
            }
        }
        let mut tallest = 0;
        for axis in 1..3 {
            if maximum[axis] - minimum[axis] > maximum[tallest] - minimum[tallest] {
                tallest = axis;
            }
        }
        tallest
    }

    #[test]
    fn a_humanoid_fixture_is_tallest_along_the_object_local_up_axis() {
        // A synthetic standing figure: narrower in both horizontal axes than it
        // is tall, exactly the shape the Phase-1 corpus measured on the real
        // humanoids (`docs/notes/object-up-axis.md`).
        let positions = [
            [-2.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, 12.0],
        ];
        assert_eq!(
            tallest_axis(&positions),
            crate::engine::axis::OBJECT_UP,
            "a standing humanoid is tallest along the object-local up axis"
        );
    }
}
