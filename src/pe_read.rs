//! A read-only reader for a PE image (the game's module) by virtual address:
//! map a VA to its file offset through the section table and print 8-byte
//! words. Used to read pointer tables (such as the monster state table) that
//! a decompiler shows only as a base symbol. See `docs/tools/reverse-engineering.md`.
//!
//! Nothing is written; addresses are given on the command line and are never
//! stored in the repository.

/// The image base and sections `(virtual address, virtual size, raw offset,
/// raw size)`, relative to the base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeImage {
    pub base: u64,
    sections: Vec<(u64, u64, u64, u64)>,
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at.checked_add(2)?).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at.checked_add(4)?).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    let slice = bytes.get(at..at.checked_add(8)?)?;
    Some(u64::from_le_bytes(slice.try_into().ok()?))
}

impl PeImage {
    /// Parse the headers of a PE32+ image. `None` when they are malformed.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let pe = read_u32(bytes, 0x3C)? as usize;
        if bytes.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let sections = usize::from(read_u16(bytes, pe + 6)?);
        let optional = usize::from(read_u16(bytes, pe + 20)?);
        let base = read_u64(bytes, pe + 24 + 24)?;
        let table = pe + 24 + optional;
        let sections = (0..sections)
            .map(|index| {
                let at = table + 40 * index;
                Some((
                    u64::from(read_u32(bytes, at + 12)?),
                    u64::from(read_u32(bytes, at + 8)?),
                    u64::from(read_u32(bytes, at + 20)?),
                    u64::from(read_u32(bytes, at + 16)?),
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self { base, sections })
    }

    /// The file offset holding virtual address `va`, if a section maps it.
    pub fn offset(&self, va: u64) -> Option<usize> {
        let relative = va.checked_sub(self.base)?;
        self.sections.iter().find_map(|&(virtual_address, virtual_size, raw, raw_size)| {
            let inside = relative >= virtual_address
                && relative - virtual_address < virtual_size.max(raw_size)
                && relative - virtual_address < raw_size;
            inside.then(|| (raw + relative - virtual_address) as usize)
        })
    }

    /// `count` 8-byte words from `va`, one `va word` line each.
    pub fn words(&self, bytes: &[u8], va: u64, count: usize) -> Vec<String> {
        (0..count as u64)
            .map(|index| {
                let at = va + 8 * index;
                let word = self.offset(at).and_then(|offset| read_u64(bytes, offset));
                word.map_or_else(|| format!("{at:#x} unmapped"), |word| format!("{at:#x} {word:#x}"))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::PeImage;

    /// A minimal PE32+ image: base 0x1_4000_0000, one section at RVA 0x1000
    /// stored at file offset 0x200 with 0x20 raw bytes.
    fn image() -> Vec<u8> {
        let mut bytes = vec![0u8; 0x220];
        bytes[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
        bytes[0x46..0x48].copy_from_slice(&1u16.to_le_bytes());
        bytes[0x54..0x56].copy_from_slice(&0xF0u16.to_le_bytes());
        bytes[0x70..0x78].copy_from_slice(&0x1_4000_0000u64.to_le_bytes());
        let table = 0x40 + 24 + 0xF0;
        bytes[table + 8..table + 12].copy_from_slice(&0x20u32.to_le_bytes());
        bytes[table + 12..table + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes[table + 16..table + 20].copy_from_slice(&0x20u32.to_le_bytes());
        bytes[table + 20..table + 24].copy_from_slice(&0x200u32.to_le_bytes());
        bytes[0x208..0x210].copy_from_slice(&0x1_4000_1234u64.to_le_bytes());
        bytes
    }

    #[test]
    fn virtual_addresses_map_through_the_section_table() {
        let bytes = image();
        let pe = PeImage::parse(&bytes).expect("pe image");
        assert_eq!(pe.base, 0x1_4000_0000);
        assert_eq!(pe.offset(0x1_4000_1008), Some(0x208));
        assert_eq!(pe.offset(0x1_4000_2000), None, "outside every section");
        assert_eq!(
            pe.words(&bytes, 0x1_4000_1008, 4),
            vec![
                "0x140001008 0x140001234".to_string(),
                "0x140001010 0x0".to_string(),
                "0x140001018 0x0".to_string(),
                "0x140001020 unmapped".to_string(),
            ]
        );
    }

    #[test]
    fn a_file_without_the_pe_signature_is_rejected() {
        assert_eq!(PeImage::parse(&[0u8; 0x100]), None);
    }
}
