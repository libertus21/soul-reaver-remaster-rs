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

#[cfg(test)]
mod tests {
    use super::*;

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
