//! A monster model's attribute record and its per-variant sub-records.
//!
//! The record sits behind the object container's `+0x1C` pointer and starts
//! with the monster signature. The file keeps the original 32-bit layout; the
//! loader widens every pointer to 8 bytes, so a runtime offset maps back to the
//! file by subtracting 4 per preceding pointer (`docs/notes/monster-params.md`
//! §6). Read-only; fields and small values only.

use crate::object;

const MONSTER_SIGNATURE: u32 = 0xACE0_0065;
/// Most variants one record may list; the shipped maximum is 3.
const MAX_VARIANTS: usize = 16;

/// The model's attribute record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterAttributes {
    /// `+0x10`: model flags. `0x10000` marks the bosses.
    pub flags: u32,
    /// `+0x16`: the variant used when the placed list has no command 6.
    pub default_variant: u8,
    /// The variant sub-records (count at `+0x28`, pointer array at `+0x30`).
    pub variants: Vec<MonsterVariant>,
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
    /// `+0x26`: collision set index.
    pub collision_set: u8,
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
        Some(Self {
            scale: read_i16(data, at + 0x14)?,
            sense_radius: read_i16(data, at + 0x18)?,
            close_range: read_i16(data, at + 0x1A)?,
            turn_rate: read_i16(data, at + 0x1C)?,
            collision_set: byte(0x26)?,
            distance_a: read_i16(data, at + 0x30)?,
            distance_b: read_i16(data, at + 0x32)?,
            initial_behaviour: byte(0x34)?,
            triggered_behaviour: byte(0x35)?,
            spectral: byte(0x37)? != 0,
            probe_height: read_i16(data, at + 0x4E)?,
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
        Some(Self { flags: read_u32(data, at + 0x10)?, default_variant: *data.get(at + 0x16)?, variants })
    }

    /// The census line for one model.
    pub fn lines(&self, name: &str) -> Vec<String> {
        let mut lines = vec![format!(
            "monster {name} flags=0x{:x} default_variant={} variants={}",
            self.flags,
            self.default_variant,
            self.variants.len()
        )];
        lines.extend(self.variants.iter().enumerate().map(|(index, v)| {
            format!(
                "  variant {index} scale={} sense={} close={} turn={} distance_a={} distance_b={} behaviour={},{} spectral={} collision={}",
                v.scale,
                v.sense_radius,
                v.close_range,
                v.turn_rate,
                v.distance_a,
                v.distance_b,
                v.initial_behaviour,
                v.triggered_behaviour,
                u8::from(v.spectral),
                v.collision_set
            )
        }));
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
        bytes.resize(base + first + 0x40 * variants.len() + 0x40, 0);
        let data = &mut bytes[base..];
        data[0x1C..0x20].copy_from_slice(&(record as u32).to_le_bytes());
        data[record..record + 4].copy_from_slice(&MONSTER_SIGNATURE.to_le_bytes());
        data[record + 0x10..record + 0x14].copy_from_slice(&0x10000u32.to_le_bytes());
        data[record + 0x16] = default_variant;
        data[record + 0x28] = variants.len() as u8;
        data[record + 0x30..record + 0x34].copy_from_slice(&(array as u32).to_le_bytes());
        for (index, &(sense, turn, initial, triggered, spectral)) in variants.iter().enumerate() {
            let at = first + 0x40 * index;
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
            "  variant 0 scale=4096 sense=640 close=3840 turn=240 distance_a=1000 distance_b=500 behaviour=2,6 spectral=1 collision=0"
        );
    }

    #[test]
    fn a_model_without_the_signature_is_not_a_monster() {
        assert_eq!(MonsterAttributes::parse(&crate::object::synthetic_model()), None);
    }
}
