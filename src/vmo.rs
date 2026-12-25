//! Room VMO table reader: the level object table behind `vmo_active`.
//!
//! Header slot `0x02` (byte `0x08`) is the record count and slot `0x03`
//! (byte `0x0C`) points to the `0x3C`-byte records; each record names a VMO
//! object (11-byte C string at dword 14) with its kind at dword 7 and its
//! program/blob pointer at dword 9. See `docs/notes/vmo-table.md`.

use std::fmt;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VmoEntry {
    pub name: String,
    /// 2 stopped, 4 its vertices change colour, 8 they move, 0x80 its tables are
    /// for the times of the day.
    pub flags: u16,
    /// The table it begins with, its frame, and how many frames each table has.
    pub table: u16,
    pub frame: i32,
    pub lengths: Vec<u32>,
    /// The tables it takes in the material and in the spectral realm, when it changes
    /// with them.
    pub realms: Option<[usize; 2]>,
    /// How many tables it has.
    pub kind: u32,
    pub blob_offset: u32,
    pub parameter: u32,
    pub record_offset: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VmoTable {
    pub entries: Vec<VmoEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmoError {
    HeaderTruncated,
    CountBound(u32),
    RecordsOutOfRange { count: u32, offset: u32 },
    NameOutOfRange { offset: u32 },
}

impl fmt::Display for VmoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HeaderTruncated => f.write_str("VMO header slots 0x02/0x03 are out of range"),
            Self::CountBound(count) => write!(f, "VMO record count {count} exceeds reader bound"),
            Self::RecordsOutOfRange { count, offset } => {
                write!(f, "VMO table count {count} at offset 0x{offset:X} is out of range")
            }
            Self::NameOutOfRange { offset } => write!(f, "VMO name pointer 0x{offset:X} is out of range"),
        }
    }
}

impl std::error::Error for VmoError {}

const MAX_ENTRIES: u32 = 4096;
const RECORD_SIZE: usize = 0x3C;

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at.checked_add(4)?).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn c_string(data: &[u8], at: usize) -> Option<String> {
    let bytes = data.get(at..)?;
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len()).min(32);
    Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

/// Parse the unit's VMO table from its base-relative data slice.
pub fn parse(data: &[u8]) -> Result<VmoTable, VmoError> {
    let count = u32_at(data, 0x08).ok_or(VmoError::HeaderTruncated)?;
    let offset = u32_at(data, 0x0C).ok_or(VmoError::HeaderTruncated)?;
    if count == 0 {
        return Ok(VmoTable::default());
    }
    if count > MAX_ENTRIES {
        return Err(VmoError::CountBound(count));
    }
    let start = offset as usize;
    let end = start.checked_add(count as usize * RECORD_SIZE).ok_or(VmoError::RecordsOutOfRange { count, offset })?;
    if offset == 0 || end > data.len() {
        return Err(VmoError::RecordsOutOfRange { count, offset });
    }
    let mut entries = Vec::with_capacity(count as usize);
    for index in 0..count as usize {
        let record = start + index * RECORD_SIZE;
        let name_offset = u32_at(data, record + 0x38).unwrap_or(0);
        let Some(name) = c_string(data, name_offset as usize) else {
            return Err(VmoError::NameOutOfRange { offset: name_offset });
        };
        let kind = u32_at(data, record + 0x1C).unwrap_or(0);
        let tables = u32_at(data, record + 0x20).unwrap_or(0) as usize;
        let length = |table: usize| u32_at(data, u32_at(data, tables.checked_add(table * 4)?)? as usize);
        entries.push(VmoEntry {
            name,
            flags: u32_at(data, record).unwrap_or(0) as u16,
            realms: realms(data, record),
            table: u32_at(data, record + 8).unwrap_or(0) as u16,
            frame: u32_at(data, record + 0x0C).unwrap_or(0) as i32,
            lengths: (0..kind.min(MAX_ENTRIES) as usize).map_while(length).collect(),
            kind,
            blob_offset: u32_at(data, record + 0x24).unwrap_or(0),
            parameter: u32_at(data, record + 0x28).unwrap_or(0),
            record_offset: record as u32,
        });
    }
    Ok(VmoTable { entries })
}

/// The tables of a record for the realms: one that has the same for both and does not
/// turn blue keeps the one it uses.
fn realms(data: &[u8], record: usize) -> Option<[usize; 2]> {
    let (flags, tables) = (u32_at(data, record)? as u16, u32_at(data, record + 4)?);
    let tables = [tables as u16, (tables >> 16) as u16];
    (tables[0] != tables[1] || flags & TURNS_BLUE != 0).then_some(tables.map(usize::from))
}

/// The flags of a record: its vertices change colour, only those under the water, and
/// red and blue change places in the spectral realm.
pub const COLOURS: u16 = 4;
pub const MOVES: u16 = 8;
pub const UNDER_WATER: u16 = 0x10;
pub const TURNS_BLUE: u16 = 0x100;

/// A vertex of a [`Motion`]: where it is at rest, when it moves, and how many
/// frames it is ahead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Corner {
    pub vertex: u16,
    pub rest: [i16; 3],
    pub ahead: i16,
}

/// What a vertex object does to the vertices of its unit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Motion {
    pub flags: u16,
    /// The terrain group it goes with.
    pub group: usize,
    /// As in [`VmoEntry::realms`].
    pub realms: Option<[usize; 2]>,
    /// What each frame of each table adds to a colour or a place.
    pub tables: Vec<Vec<[i16; 3]>>,
    pub corners: Vec<Corner>,
    /// Vertices between two others, and how far from the first, of `0x1000`.
    pub between: Vec<([u16; 3], i32)>,
}

/// The table and the frame a vertex object is at, and how far it has come from the
/// frame before, of `0x1000`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Moment {
    pub table: usize,
    pub frame: i32,
    pub part: i32,
}

/// What the realm and the hour make of the tables: how far the realm shift is, while
/// there is one, and the light of the hour. Both of `0x1000`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Air {
    pub shifting: Option<i32>,
    pub light: [i32; 3],
}

impl Motion {
    fn read(data: &[u8], record: usize) -> Option<Self> {
        let half = |at: usize| data.get(at..at.checked_add(2)?).map(|word| i16::from_le_bytes([word[0], word[1]]));
        let list = |field: usize, size: usize| {
            let (count, first) = (u32_at(data, record + field)? as usize, u32_at(data, record + field + 4)? as usize);
            (count.checked_mul(size)?.checked_add(first)? <= data.len()).then(|| (first..first + count * size).step_by(size))
        };
        let flags = half(record)? as u16;
        let colours = flags & COLOURS != 0;
        let table = |pointer: usize| {
            let at = u32_at(data, pointer)? as usize;
            let (count, size) = (u32_at(data, at)? as usize, if colours { 3 } else { 6 });
            if count == 0 || count.checked_mul(size)?.checked_add(at + 4)? > data.len() {
                return None;
            }
            let part = |at: usize, axis: usize| if colours { data.get(at + axis).map(|byte| i16::from(*byte as i8)) } else { half(at + 2 * axis) };
            (0..count).map(|frame| at + 4 + size * frame).map(|at| Some([part(at, 0)?, part(at, 1)?, part(at, 2)?])).collect()
        };
        let corner = |at: usize| {
            let vertex = half(at)? as u16;
            Some(if colours {
                Corner { vertex, rest: [0; 3], ahead: half(at + 2)? }
            } else {
                Corner { vertex, rest: [half(at + 2)?, half(at + 4)?, half(at + 6)?], ahead: half(at + 8)? }
            })
        };
        let between = |at: usize| Some(([half(at)? as u16, half(at + 2)? as u16, half(at + 4)? as u16], half(at + 6)?.into()));
        Some(Self {
            flags,
            group: half(record + 2)?.max(0) as usize,
            realms: realms(data, record),
            tables: list(0x1C, 4)?.map(table).collect::<Option<_>>()?,
            corners: list(0x28, if colours { 4 } else { 10 })?.map(corner).collect::<Option<_>>()?,
            between: list(0x30, 8)?.map(between).collect::<Option<_>>()?,
        })
    }

    /// What it adds to the corners that are `ahead` of it, with `part` of the way
    /// from the frame before.
    pub fn at(&self, moment: Moment, ahead: i16, air: &Air) -> [i32; 3] {
        let Some(length) = self.tables.get(moment.table).map(|table| table.len() as i32).filter(|length| *length > 0) else { return [0; 3] };
        let now = (i32::from(ahead) + moment.frame).rem_euclid(length);
        let [before, now] = [(now + length - 1) % length, now].map(|frame| self.entry(moment.table, frame as usize, air));
        [0, 1, 2].map(|axis| (before[axis] * (0x1000 - moment.part) + now[axis] * moment.part) / 0x1000)
    }

    fn entry(&self, table: usize, frame: usize, air: &Air) -> [i32; 3] {
        let value = |table: usize| self.tables.get(table).and_then(|table| table.get(frame)).copied().unwrap_or_default().map(i32::from);
        let colours = self.flags & COLOURS != 0;
        if let (Some(far), Some(realms)) = (air.shifting, self.realms) {
            let [from, mut to] = realms.map(value);
            if colours && self.flags & TURNS_BLUE != 0 {
                to.swap(0, 2);
            }
            return [0, 1, 2].map(|part| from[part] + ((to[part] - from[part]) * far >> 12));
        }
        let value = value(table);
        // The hour dims it as it does the room; the result is kept in a signed byte.
        if colours { [0, 1, 2].map(|part| i32::from((value[part] * air.light[part] >> 12) as i8)) } else { value }
    }
}

/// What the vertex objects of a unit do, in the order of [`parse`]. One that does not
/// read does nothing.
pub fn motions(data: &[u8]) -> Vec<Motion> {
    let table = parse(data).unwrap_or_default();
    table.entries.iter().map(|entry| Motion::read(data, entry.record_offset as usize).unwrap_or_default()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_motion_goes_from_frame_to_frame_and_round() {
        let mut data = vec![0u8; 0x200];
        put_u32(&mut data, 0x08, 1);
        put_u32(&mut data, 0x0C, 0x100);
        // One table with two frames of a colour, and a vertex one frame ahead.
        for (field, value) in [(0, 4), (0x1C, 1), (0x20, 0x150), (0x28, 1), (0x2C, 0x170), (0x38, 0x1A0)] {
            put_u32(&mut data, 0x100 + field, value);
        }
        put_u32(&mut data, 0x150, 0x160);
        put_u32(&mut data, 0x160, 2);
        data[0x164..0x16A].copy_from_slice(&[10, 0, 0xEC, 30, 0, 0]);
        data[0x170..0x174].copy_from_slice(&[7, 0, 1, 0]);
        let [motion] = &motions(&data)[..] else { panic!("one motion") };
        assert_eq!(motion.corners, [Corner { vertex: 7, rest: [0; 3], ahead: 1 }]);
        let air = Air { shifting: None, light: [0x1000; 3] };
        let at = |frame, part| motion.at(Moment { table: 0, frame, part }, 1, &air);
        assert_eq!((at(0, 0x1000), at(1, 0x1000)), ([30, 0, 0], [10, 0, -20]));
        assert_eq!(at(1, 0x800), [20, 0, -10], "half way");
        assert_eq!(motion.at(Moment { table: 3, frame: 0, part: 0 }, 0, &air), [0; 3]);
        // The second table is for the material realm and the first for the spectral one.
        let motion = Motion { flags: COLOURS, realms: Some([1, 0]), tables: vec![vec![[0, 0, 40]], vec![[80, 0, 0]]], ..Motion::default() };
        let at = |shifting, table| motion.at(Moment { table, frame: 0, part: 0x1000 }, 0, &Air { shifting, light: [0x800; 3] });
        assert_eq!((at(None, 1), at(Some(0x400), 1), at(None, 0)), ([40, 0, 0], [60, 0, 10], [0, 0, 20]));
        let blue = Motion { flags: COLOURS | TURNS_BLUE, realms: Some([0, 0]), tables: vec![vec![[80, 0, 0]]], ..Motion::default() };
        let half = Air { shifting: Some(0x800), light: [0x1000; 3] };
        assert_eq!(blue.at(Moment { table: 0, frame: 0, part: 0x1000 }, 0, &half), [40, 0, 40]);
        put_u32(&mut data, 0x128, 9000);
        assert_eq!(motions(&data), [Motion::default()], "its vertices are outside of the file");
    }

    fn put_u32(data: &mut [u8], at: usize, value: u32) {
        data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    fn parses_named_records_from_the_header_table() {
        let mut data = vec![0u8; 0x200];
        put_u32(&mut data, 0x08, 2);
        put_u32(&mut data, 0x0C, 0x100);
        let first = 0x100usize;
        let second = first + RECORD_SIZE;
        put_u32(&mut data, first + 0x1C, 1);
        put_u32(&mut data, first, 0x10004);
        put_u32(&mut data, first + 0x20, 0x178);
        put_u32(&mut data, 0x178, 0x180);
        put_u32(&mut data, 0x180, 60);
        put_u32(&mut data, first + 0x24, 0x180);
        put_u32(&mut data, first + 0x28, 0x15);
        put_u32(&mut data, first + 0x38, 0x1A0);
        data[0x1A0..0x1AB].copy_from_slice(b"vmounder04\0");
        put_u32(&mut data, second + 0x1C, 2);
        put_u32(&mut data, second + 0x38, 0x1B0);
        data[0x1B0..0x1B9].copy_from_slice(b"vmolight\0");
        let table = parse(&data).expect("VMO table");
        assert_eq!(table.entries.len(), 2);
        assert_eq!(table.entries[0].name, "vmounder04");
        assert_eq!(table.entries[0].kind, 1);
        assert_eq!((table.entries[0].flags, table.entries[0].lengths.as_slice()), (4, &[60][..]));
        assert_eq!(table.entries[0].record_offset, 0x100);
        assert_eq!(table.entries[1].name, "vmolight");
        assert_eq!(table.entries[1].kind, 2);
    }

    #[test]
    fn rejects_out_of_range_tables_and_names() {
        let data = vec![0u8; 8];
        assert_eq!(parse(&data), Err(VmoError::HeaderTruncated));
        let mut data = vec![0u8; 0x100];
        put_u32(&mut data, 0x08, 1);
        put_u32(&mut data, 0x0C, 0xF0);
        assert!(matches!(parse(&data), Err(VmoError::RecordsOutOfRange { .. })));
        let mut data = vec![0u8; 0x200];
        put_u32(&mut data, 0x08, 1);
        put_u32(&mut data, 0x0C, 0x100);
        put_u32(&mut data, 0x100 + 0x38, 0x300);
        assert!(matches!(parse(&data), Err(VmoError::NameOutOfRange { .. })));
    }
}
