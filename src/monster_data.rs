//! A monster model's attribute record and its per-variant sub-records.
//!
//! The record sits behind the object container's `+0x1C` pointer and starts
//! with the monster signature. The file keeps the original 32-bit layout; the
//! loader widens every pointer to 8 bytes, so a runtime offset maps back to the
//! file by subtracting 4 per preceding pointer (`docs/notes/monster-params.md`
//! §6). Read-only; fields and small values only.

use crate::monster_moves::MonsterMoves;
use crate::object;

pub const MONSTER_SIGNATURE: u32 = 0xACE0_0065;
/// Most variants one record may list; the shipped maximum is 3.
const MAX_VARIANTS: usize = 16;

/// The model's attribute record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterAttributes {
    /// `+0x10`: model flags. `0x10000` marks the bosses.
    pub flags: u32,
    /// `+0x16`: the variant used when the placed list has no command 6.
    pub default_variant: u8,
    /// `+0x19`: the bone the monster looks from.
    pub eye_bone: u8,
    /// `+0x22` and `+0x1A`: the bones of its neck and of its head, which turn to look.
    pub neck: [u8; 2],
    /// That bone's rest position in each variant; zero until [`Self::with_eye`].
    pub eye: Vec<[i32; 3]>,
    /// The variant sub-records (count at `+0x28`, pointer array at `+0x30`).
    pub variants: Vec<MonsterVariant>,
    /// The attacks and clips of each variant, once [`Self::with_moves`] has read them.
    pub moves: Vec<Option<std::sync::Arc<MonsterMoves>>>,
}

/// A variant's senses: the block behind its second pointer. Angles are half
/// cones `[horizontal, vertical]`, 4096 units per turn. A negative range never
/// limits (one boss).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonsterSenses {
    /// `+0x00` and `+0x04`.
    pub sight_cone: [i16; 2],
    /// `+0x02`.
    pub sight_range: i16,
    /// `+0x06` and `+0x0A`.
    pub hearing_cone: [i16; 2],
    /// `+0x08`.
    pub hearing_range: i16,
    /// `+0x0C`: anything closer is noticed whatever the direction.
    pub near_range: i16,
}

/// One variant sub-record. Offsets are file offsets; the runtime adds `0x14`
/// for the five leading pointers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonsterVariant {
    /// `+0x14`: model scale, `0x1000` = 1.
    pub scale: i16,
    /// `+0x18`: default sense radius (placed command 22 overrides it).
    pub sense_radius: i16,
    /// `+0x1A`: the close range the pursue state compares the target with.
    pub close_range: i16,
    /// `+0x1C`: turn rate toward the target, per time unit `0x1000`.
    pub turn_rate: i16,
    /// `+0x26`: which model of its object it is, with its own body and spheres.
    pub model: u8,
    /// `+0x30`: default for placed command 4.
    pub distance_a: i16,
    /// `+0x32`: default for placed command 5.
    pub distance_b: i16,
    /// `+0x34`: default initial behaviour.
    pub initial_behaviour: u8,
    /// `+0x35`: default triggered behaviour.
    pub triggered_behaviour: u8,
    /// `+0x37`: non-zero for a spectral-realm monster.
    pub spectral: bool,
    /// `+0x4E`: extra height added to the creation ground probe (0, or 300
    /// and 320 on two bosses).
    pub probe_height: i16,
    pub senses: MonsterSenses,
    /// Third pointer, `+0x0C`: an enemy noticed closer than this starts state
    /// 24 instead of 25. `None` without the block (the soul).
    pub notice_range: Option<i16>,
    /// Third pointer, `+0x06`: how long state 24 lasts, in milliseconds.
    pub alert_ms: i16,
    /// Fourth pointer, `+0x00`: the object types it treats as enemies.
    pub enemies: u32,
    /// The same pointer, `+0x04`: those it calls when it notices an enemy.
    pub allies: u32,
    /// The same pointer, `+0x08`: those it eats, which are enemies too.
    pub food: u32,
    /// Second pointer, `+0x0E`: how far from the enemy its call is heard, and
    /// `+0x10`, how far it knows of its allies.
    pub call_range: i16,
    pub ally_range: i16,
    /// `+0x24`: seconds an enemy is remembered without being sensed.
    pub memory_seconds: i16,
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at.checked_add(4)?).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_i16(bytes: &[u8], at: usize) -> Option<i16> {
    bytes.get(at..at.checked_add(2)?).map(|s| i16::from_le_bytes([s[0], s[1]]))
}

impl MonsterVariant {
    fn parse(data: &[u8], at: usize) -> Option<Self> {
        let byte = |offset: usize| data.get(at + offset).copied();
        let block = |index: usize| read_u32(data, at + 4 * index).map(|offset| offset as usize);
        let (senses, combat, masks) = (block(1)?, block(2)?, block(3)?);
        let sense = |offset: usize| read_i16(data, senses + offset);
        Some(Self {
            scale: read_i16(data, at + 0x14)?,
            sense_radius: read_i16(data, at + 0x18)?,
            close_range: read_i16(data, at + 0x1A)?,
            turn_rate: read_i16(data, at + 0x1C)?,
            model: byte(0x26)?,
            distance_a: read_i16(data, at + 0x30)?,
            distance_b: read_i16(data, at + 0x32)?,
            initial_behaviour: byte(0x34)?,
            triggered_behaviour: byte(0x35)?,
            spectral: byte(0x37)? != 0,
            probe_height: read_i16(data, at + 0x4E)?,
            senses: MonsterSenses {
                sight_cone: [sense(0)?, sense(4)?],
                sight_range: sense(2)?,
                hearing_cone: [sense(6)?, sense(0xA)?],
                hearing_range: sense(8)?,
                near_range: sense(0xC)?,
            },
            notice_range: if combat == 0 { None } else { Some(read_i16(data, combat + 0xC)?) },
            alert_ms: if combat == 0 { 0 } else { read_i16(data, combat + 6)? },
            enemies: if masks == 0 { 0 } else { read_u32(data, masks)? },
            allies: if masks == 0 { 0 } else { read_u32(data, masks + 4)? },
            food: if masks == 0 { 0 } else { read_u32(data, masks + 8)? },
            call_range: sense(0xE)?,
            ally_range: sense(0x10)?,
            memory_seconds: read_i16(data, at + 0x24)?,
        })
    }
}

impl MonsterAttributes {
    /// Parse a model container. `None` for a non-monster or a record whose
    /// pointers leave the data.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let (data, _) = object::object_view(bytes)?;
        let at = read_u32(data, 0x1C)? as usize;
        if at == 0 || read_u32(data, at)? != MONSTER_SIGNATURE {
            return None;
        }
        let count = usize::from(*data.get(at + 0x28)?);
        if count == 0 || count > MAX_VARIANTS {
            return None;
        }
        let array = read_u32(data, at + 0x30)? as usize;
        let variants = (0..count)
            .map(|index| {
                let variant = read_u32(data, array + 4 * index)? as usize;
                MonsterVariant::parse(data, variant)
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self { flags: read_u32(data, at + 0x10)?, default_variant: *data.get(at + 0x16)?, eye_bone: *data.get(at + 0x19)?, neck: [*data.get(at + 0x22)?, *data.get(at + 0x1A)?], eye: Vec::new(), variants, moves: Vec::new() })
    }

    /// What `read` makes of each variant: of the bytes with its model in the first
    /// place and of its size. It reads only once those that are the same.
    fn of_variants<T: Clone>(&self, bytes: &[u8], read: impl Fn(Vec<u8>, i16) -> Option<T>) -> Vec<Option<T>> {
        let mut known: Vec<((u8, i16), Option<T>)> = Vec::new();
        let one = |variant: &MonsterVariant| {
            let form = (variant.model, variant.scale);
            if let Some((_, read)) = known.iter().find(|(other, _)| *other == form) {
                return read.clone();
            }
            let found = object::with_model(bytes, variant.model.into()).and_then(|bytes| read(bytes, variant.scale));
            known.push((form, found.clone()));
            found
        };
        self.variants.iter().map(one).collect()
    }

    /// Fill [`Self::eye`] from the bones of each variant.
    pub fn with_eye(mut self, bytes: &[u8]) -> Self {
        let eye = |bytes: Vec<u8>, scale: i16| {
            let at = object::bone_rest_position(&object::parse_object(&bytes).ok()?, usize::from(self.eye_bone))?;
            Some(at.map(|axis| axis * i32::from(scale) >> 12))
        };
        self.eye = self.of_variants(bytes, eye).into_iter().map(Option::unwrap_or_default).collect();
        self
    }

    /// Read the attacks, and the clips from the `.SRA` that ships beside the
    /// archive as `OBJECT/<NAME>.SRA`. Without that file the monster has no
    /// clip data and never moves.
    pub fn with_moves(mut self, dat: &std::path::Path, bytes: &[u8], model: &object::ObjectModel) -> Self {
        let file = dat.with_file_name("OBJECT").join(format!("{}.SRA", model.name.to_uppercase()));
        let clips = std::fs::read(&file)
            .ok()
            .and_then(|sra| crate::sra::SraAnimation::load_beside(&file, sra, model.bones.len()).ok());
        let read = |bytes: Vec<u8>, scale: i16| {
            let clips = clips.clone().zip(object::parse_object(&bytes).ok()).map(|(clips, model)| clips.with_rest(&model));
            MonsterMoves::parse(&bytes, clips.as_ref()).map(|moves| std::sync::Arc::new(moves.sized(scale)))
        };
        self.moves = self.of_variants(bytes, read);
        self
    }

    /// The census line for one model.
    pub fn lines(&self, name: &str) -> Vec<String> {
        let eye = self.eye.first().copied().unwrap_or_default();
        let mut lines = vec![format!(
            "monster {name} flags=0x{:x} default_variant={} variants={} eye={},{},{}",
            self.flags,
            self.default_variant,
            self.variants.len(),
            eye[0],
            eye[1],
            eye[2]
        )];
        lines.extend(self.variants.iter().enumerate().map(|(index, v)| {
            format!(
                "  variant {index} scale={} sense={} close={} turn={} distance_a={} distance_b={} behaviour={},{} spectral={} model={}",
                v.scale,
                v.sense_radius,
                v.close_range,
                v.turn_rate,
                v.distance_a,
                v.distance_b,
                v.initial_behaviour,
                v.triggered_behaviour,
                u8::from(v.spectral),
                v.model
            ) + &format!(
                " sight={}/{},{} hearing={}/{},{} near={} notice={} alert_ms={} memory={} enemies=0x{:x}",
                v.senses.sight_range,
                v.senses.sight_cone[0],
                v.senses.sight_cone[1],
                v.senses.hearing_range,
                v.senses.hearing_cone[0],
                v.senses.hearing_cone[1],
                v.senses.near_range,
                v.notice_range.map_or_else(|| "-".to_string(), |range| range.to_string()),
                v.alert_ms,
                v.memory_seconds,
                v.enemies
            )
        }));
        if let Some(Some(moves)) = self.moves.first() {
            lines.extend(moves.lines(name));
        }
        lines
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A synthetic container with one monster record and `variants` sub-records
    /// built from `(sense, turn, initial, triggered, spectral)`.
    pub(crate) fn synthetic_monster(default_variant: u8, variants: &[(i16, i16, u8, u8, bool)]) -> Vec<u8> {
        let mut bytes = crate::object::synthetic_model();
        let base = crate::level::data_base(1);
        let record = 0x2000usize;
        let array = record + 0x40;
        let first = array + 0x40;
        let senses = first + 0x80 * variants.len();
        let combat = senses + 0x20;
        let masks = combat + 0x40;
        let enums = masks + 0x20;
        let attack = enums + 0x40;
        bytes.resize(base + attack + 0x40, 0);
        let data = &mut bytes[base..];
        data[0x1C..0x20].copy_from_slice(&(record as u32).to_le_bytes());
        data[record..record + 4].copy_from_slice(&MONSTER_SIGNATURE.to_le_bytes());
        data[record + 0x10..record + 0x14].copy_from_slice(&0x10000u32.to_le_bytes());
        data[record + 0x16] = default_variant;
        data[record + 0x28] = variants.len() as u8;
        data[record + 0x30..record + 0x34].copy_from_slice(&(array as u32).to_le_bytes());
        for (index, value) in [796i16, 5000, 398, 2048, 4000, 1024, 300].iter().enumerate() {
            data[senses + 2 * index..senses + 2 * index + 2].copy_from_slice(&value.to_le_bytes());
        }
        data[combat + 6..combat + 8].copy_from_slice(&500i16.to_le_bytes());
        data[combat + 12..combat + 14].copy_from_slice(&1920i16.to_le_bytes());
        // One attack: thrown from 400, hits between frames 2 and 7.
        data[combat + 0x14..combat + 0x16].copy_from_slice(&500i16.to_le_bytes());
        data[combat + 0x1D] = 1;
        data[combat + 0x25] = 100;
        data[record + 0x38..record + 0x3C].copy_from_slice(&(attack as u32).to_le_bytes());
        data[attack..attack + 2].copy_from_slice(&400i16.to_le_bytes());
        data[attack + 2..attack + 4].copy_from_slice(&300i16.to_le_bytes());
        data[attack + 7..attack + 16].copy_from_slice(&[5, 18, 2, 0, 7, 0, 3, 1, 0]);
        data[attack + 0x12] = 70;
        data[attack + 0x1B] = 1;
        for number in 0..0x30u8 {
            data[enums + usize::from(number)] = number + 1;
        }
        data[masks] = 1;
        for (index, &(sense, turn, initial, triggered, spectral)) in variants.iter().enumerate() {
            let at = first + 0x80 * index;
            for (slot, block) in [(0, enums), (1, senses), (2, combat), (3, masks)] {
                data[at + 4 * slot..at + 4 * slot + 4].copy_from_slice(&(block as u32).to_le_bytes());
            }
            data[at + 0x24..at + 0x26].copy_from_slice(&5i16.to_le_bytes());
            data[array + 4 * index..array + 4 * index + 4].copy_from_slice(&(at as u32).to_le_bytes());
            data[at + 0x14..at + 0x16].copy_from_slice(&0x1000i16.to_le_bytes());
            data[at + 0x18..at + 0x1A].copy_from_slice(&sense.to_le_bytes());
            data[at + 0x1A..at + 0x1C].copy_from_slice(&3840i16.to_le_bytes());
            data[at + 0x1C..at + 0x1E].copy_from_slice(&turn.to_le_bytes());
            data[at + 0x30..at + 0x32].copy_from_slice(&1000i16.to_le_bytes());
            data[at + 0x32..at + 0x34].copy_from_slice(&500i16.to_le_bytes());
            data[at + 0x34] = initial;
            data[at + 0x35] = triggered;
            data[at + 0x37] = u8::from(spectral);
        }
        bytes
    }

    #[test]
    fn the_record_and_its_variants_parse_from_the_widened_offsets() {
        let bytes = synthetic_monster(1, &[(640, 240, 2, 6, true), (900, 128, 1, 11, false)]);
        let attributes = MonsterAttributes::parse(&bytes).expect("monster record");
        assert_eq!(attributes.flags, 0x10000);
        assert_eq!(attributes.default_variant, 1);
        assert_eq!(attributes.variants.len(), 2);
        let first = attributes.variants[0];
        assert_eq!((first.scale, first.sense_radius, first.close_range, first.turn_rate), (4096, 640, 3840, 240));
        assert_eq!((first.distance_a, first.distance_b), (1000, 500));
        assert_eq!((first.initial_behaviour, first.triggered_behaviour, first.spectral), (2, 6, true));
        assert_eq!(attributes.variants[1].sense_radius, 900);
        assert_eq!(
            attributes.lines("probe")[1],
            "  variant 0 scale=4096 sense=640 close=3840 turn=240 distance_a=1000 distance_b=500 behaviour=2,6 spectral=1 model=0 sight=5000/796,398 hearing=4000/2048,1024 near=300 notice=1920 alert_ms=500 memory=5 enemies=0x1"
        );
    }

    #[test]
    fn a_model_without_the_signature_is_not_a_monster() {
        assert_eq!(MonsterAttributes::parse(&crate::object::synthetic_model()), None);
    }
}
