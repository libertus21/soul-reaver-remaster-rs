//! Read-only runtime resolver for the remaster voice-name table.
//! Clean-room, shapes only; see `docs/notes/voice-table.md`. The table is the
//! longest 8-byte-aligned run of absolute pointers to short ASCII names in the
//! PE image, located by scanning at runtime. Tests use synthetic bytes only.

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceTable {
    names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub enum VoiceTableError {
    Io(String),
    NotPe,
    Truncated,
    NoSections,
    NoTable,
    StemCount { found: usize, expected: usize },
    StemMismatch { missing: Vec<String>, extra: Vec<String> },
}

impl fmt::Display for VoiceTableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(f, "cannot read executable: {message}"),
            Self::NotPe => f.write_str("file is not a PE image (missing MZ/PE signature)"),
            Self::Truncated => f.write_str("PE headers are truncated"),
            Self::NoSections => f.write_str("PE image has no sections"),
            Self::NoTable => f.write_str("no voice-name pointer table found (need at least 2 unique names)"),
            Self::StemCount { found, expected } => write!(f, "voice table has {found} entries, expected {expected} stems"),
            Self::StemMismatch { missing, extra } => write!(f, "voice names differ from TRACKS stems: missing [{}] extra [{}]", list(missing), list(extra)),
        }
    }
}

fn list(names: &[String]) -> String {
    let shown: Vec<&str> = names.iter().take(5).map(String::as_str).collect();
    let more = names.len().saturating_sub(5);
    if more > 0 { format!("{} and {more} more", shown.join(", ")) } else { shown.join(", ") }
}

impl std::error::Error for VoiceTableError {}
impl VoiceTableError {
    pub fn exit_code(&self) -> u8 { 1 }
}

struct Section { va: u64, raw_size: u64, raw: u64 }
struct Pe { base: u64, max_rva: u64, sections: Vec<Section> }

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at.checked_add(2)?).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at.checked_add(4)?).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

impl Pe {
    fn parse(bytes: &[u8]) -> Result<Self, VoiceTableError> {
        if bytes.get(..2) != Some(b"MZ") {
            return Err(VoiceTableError::NotPe);
        }
        let lfanew = u32_at(bytes, 0x3C).ok_or(VoiceTableError::Truncated)? as usize;
        let signature = bytes
            .get(lfanew..lfanew.checked_add(4).ok_or(VoiceTableError::Truncated)?)
            .ok_or(VoiceTableError::Truncated)?;
        if signature != b"PE\0\0" {
            return Err(VoiceTableError::NotPe);
        }
        let pe = lfanew;
        let count = usize::from(u16_at(bytes, pe + 6).ok_or(VoiceTableError::Truncated)?);
        let optional_size = usize::from(u16_at(bytes, pe + 20).ok_or(VoiceTableError::Truncated)?);
        let optional = pe + 24;
        let magic = u16_at(bytes, optional).ok_or(VoiceTableError::Truncated)?;
        let base = match magic {
            0x20B => u64_at(bytes, optional + 24).ok_or(VoiceTableError::Truncated)?,
            0x10B => u64::from(u32_at(bytes, optional + 28).ok_or(VoiceTableError::Truncated)?),
            _ => return Err(VoiceTableError::NotPe),
        };
        if count == 0 {
            return Err(VoiceTableError::NoSections);
        }
        let table = optional.checked_add(optional_size).ok_or(VoiceTableError::Truncated)?;
        let end = table.checked_add(40 * count).ok_or(VoiceTableError::Truncated)?;
        if end > bytes.len() {
            return Err(VoiceTableError::Truncated);
        }
        let mut sections = Vec::with_capacity(count);
        for index in 0..count {
            let at = table + 40 * index;
            let va = u64::from(u32_at(bytes, at + 12).expect("section header bounds were checked"));
            let raw_size = u64::from(u32_at(bytes, at + 16).expect("section header bounds were checked"));
            let raw = u64::from(u32_at(bytes, at + 20).expect("section header bounds were checked"));
            sections.push(Section { va, raw_size, raw });
        }
        let max_rva = sections.iter().map(|s| s.va.saturating_add(s.raw_size)).max().unwrap_or(0);
        Ok(Self { base, max_rva, sections })
    }

    fn offset(&self, bytes: &[u8], va: u64) -> Option<usize> {
        let rva = va.checked_sub(self.base)?;
        self.sections.iter().find_map(|section| {
            let delta = rva.checked_sub(section.va)?;
            if delta >= section.raw_size { return None; }
            let offset = section.raw.checked_add(delta)?;
            usize::try_from(offset).ok().filter(|&offset| offset < bytes.len())
        })
    }
}

fn name_at(bytes: &[u8], pe: &Pe, va: u64) -> Option<String> {
    let at = pe.offset(bytes, va)?;
    let tail = bytes.get(at..)?;
    let window = &tail[..tail.len().min(17)];
    let end = window.iter().position(|&byte| byte == 0)?;
    if !(2..=16).contains(&end) { return None; }
    let cell = &window[..end];
    if !cell.iter().all(|&byte| (0x21..=0x7E).contains(&byte)) { return None; }
    Some(String::from_utf8(cell.to_vec()).expect("printable ASCII is valid UTF-8"))
}

/// The longest text of a list, in bytes.
const LONGEST: usize = 127;

fn text_at(bytes: &[u8], pe: &Pe, va: u64) -> Option<String> {
    let tail = bytes.get(pe.offset(bytes, va)?..)?;
    let end = tail.iter().take(LONGEST + 1).position(|&byte| byte == 0)?;
    let text = std::str::from_utf8(&tail[..end]).ok()?;
    (!text.contains(char::is_control)).then(|| text.to_string())
}

/// The longest list of texts, one pointer after another, that `is_it` takes.
pub fn texts_between(bytes: &[u8], is_it: impl Fn(&[String]) -> bool) -> Option<Vec<String>> {
    let pe = Pe::parse(bytes).ok()?;
    let mut best: Option<Vec<String>> = None;
    let mut run = Vec::new();
    for at in (0..=bytes.len()).step_by(8) {
        let text = u64_at(bytes, at).and_then(|va| text_at(bytes, &pe, va));
        let Some(text) = text else {
            if run.len() > best.as_ref().map_or(0, Vec::len) && is_it(&run) {
                best = Some(std::mem::take(&mut run));
            }
            run.clear();
            continue;
        };
        run.push(text);
    }
    best
}

#[allow(dead_code)]
impl VoiceTable {
    pub fn from_dll_bytes(bytes: &[u8]) -> Result<VoiceTable, VoiceTableError> {
        let pe = Pe::parse(bytes)?;
        let upper = pe.base.saturating_add(pe.max_rva);
        let mut best: Vec<String> = Vec::new();
        let mut run: Vec<String> = Vec::new();
        let mut at = 0usize;
        while at + 8 <= bytes.len() {
            let value = u64_at(bytes, at).expect("bounds were checked");
            let name = (value >= pe.base && value < upper).then(|| name_at(bytes, &pe, value)).flatten();
            match name {
                Some(name) if !run.contains(&name) => run.push(name),
                Some(name) => {
                    if run.len() > best.len() { best = std::mem::take(&mut run); } else { run.clear(); }
                    run.push(name);
                }
                None => {
                    if run.len() > best.len() { best = std::mem::take(&mut run); } else { run.clear(); }
                }
            }
            at += 8;
        }
        if run.len() > best.len() { best = run; }
        if best.len() < 2 { return Err(VoiceTableError::NoTable); }
        Ok(VoiceTable { names: best })
    }

    pub fn from_dll(path: &Path) -> Result<VoiceTable, VoiceTableError> {
        let bytes = std::fs::read(path).map_err(|error| VoiceTableError::Io(error.to_string()))?;
        Self::from_dll_bytes(&bytes)
    }

    pub fn len(&self) -> usize { self.names.len() }
    pub fn is_empty(&self) -> bool { self.names.is_empty() }
    pub fn names(&self) -> &[String] { &self.names }
    pub fn name(&self, id: i64) -> Option<&str> {
        self.names.get(usize::try_from(id).ok()?).map(String::as_str)
    }
    pub fn file_name(&self, id: i64) -> Option<String> {
        self.name(id).map(|name| format!("{}.OGG", name.to_ascii_uppercase()))
    }

    pub fn verify_stems(&self, stems: &[String]) -> Result<(), VoiceTableError> {
        let names: BTreeSet<String> = self.names.iter().map(|name| name.to_ascii_uppercase()).collect();
        let expected: BTreeSet<String> = stems.iter().map(|stem| stem.to_ascii_uppercase()).collect();
        if self.names.len() != stems.len() {
            return Err(VoiceTableError::StemCount { found: self.names.len(), expected: stems.len() });
        }
        if names != expected {
            let missing = expected.difference(&names).cloned().collect();
            let extra = names.difference(&expected).cloned().collect();
            return Err(VoiceTableError::StemMismatch { missing, extra });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_pe(names: &[&str]) -> Vec<u8> {
        let (base, raw, rva) = (0x1_8000_0000u64, 0x200usize, 0x1000u64);
        let size = 0x400usize;
        let mut bytes = vec![0u8; raw + size];
        bytes[0..2].copy_from_slice(b"MZ");
        bytes[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
        bytes[0x46..0x48].copy_from_slice(&1u16.to_le_bytes());
        bytes[0x54..0x56].copy_from_slice(&240u16.to_le_bytes());
        bytes[0x58..0x5A].copy_from_slice(&0x20Bu16.to_le_bytes());
        bytes[0x70..0x78].copy_from_slice(&base.to_le_bytes());
        let table = 0x40 + 24 + 0xF0;
        bytes[table + 8..table + 12].copy_from_slice(&(size as u32).to_le_bytes());
        bytes[table + 12..table + 16].copy_from_slice(&(rva as u32).to_le_bytes());
        bytes[table + 16..table + 20].copy_from_slice(&(size as u32).to_le_bytes());
        bytes[table + 20..table + 24].copy_from_slice(&(raw as u32).to_le_bytes());
        let mut name_rva = 0x1100u64;
        for (index, name) in names.iter().enumerate() {
            let cell = raw + (name_rva as usize - rva as usize);
            bytes[cell..cell + name.len()].copy_from_slice(name.as_bytes());
            let pointer = base + name_rva;
            let slot = raw + index * 8;
            bytes[slot..slot + 8].copy_from_slice(&pointer.to_le_bytes());
            name_rva += 0x20;
        }
        bytes
    }

    #[test]
    fn parses_names_in_order_and_resolves_ids_and_file_names() {
        let bytes = synthetic_pe(&["ALPHA1", "BETA22", "GAMMA3", "DELTA44"]);
        let table = VoiceTable::from_dll_bytes(&bytes).expect("synthetic table must parse");
        assert_eq!(table.names(), ["ALPHA1", "BETA22", "GAMMA3", "DELTA44"]);
        assert_eq!((table.len(), table.is_empty()), (4, false));
        assert_eq!(table.name(1), Some("BETA22"));
        assert_eq!(table.file_name(1).as_deref(), Some("BETA22.OGG"));
        assert_eq!(table.name(-1), None);
        assert_eq!(table.name(999), None);
        assert_eq!(table.file_name(-1), None);
    }

    #[test]
    fn a_list_of_texts_is_found_by_what_it_has() {
        let bytes = synthetic_pe(&["#Head", "Two words", "?", "?"]);
        let list = texts_between(&bytes, |list| list.iter().any(|text| text == "?"));
        assert_eq!(list.expect("the list"), ["#Head", "Two words", "?", "?"]);
        assert_eq!(texts_between(&bytes, |list| list.iter().any(|text| text == "@")), None);
        assert_eq!(texts_between(b"other", |_| true), None);
    }

    #[test]
    fn duplicate_name_stops_the_run_before_it() {
        let bytes = synthetic_pe(&["ALPHA1", "BETA22", "ALPHA1", "GAMMA3"]);
        let table = VoiceTable::from_dll_bytes(&bytes).expect("synthetic table must parse");
        assert_eq!(table.len(), 2);
        assert_eq!(table.names(), ["ALPHA1", "BETA22"]);
    }

    #[test]
    fn single_pointer_is_no_table() {
        let bytes = synthetic_pe(&["ALPHA1"]);
        assert_eq!(VoiceTable::from_dll_bytes(&bytes).unwrap_err(), VoiceTableError::NoTable);
    }

    #[test]
    fn malformed_pe_headers_are_refused() {
        assert_eq!(VoiceTable::from_dll_bytes(b"not a pe image").unwrap_err(), VoiceTableError::NotPe);
        assert_eq!(VoiceTable::from_dll_bytes(&[0u8; 0x100]).unwrap_err(), VoiceTableError::NotPe);
        let full = synthetic_pe(&["ALPHA1", "BETA22"]);
        assert_eq!(VoiceTable::from_dll_bytes(&full[..0x20]).unwrap_err(), VoiceTableError::Truncated);
        assert_eq!(VoiceTable::from_dll_bytes(&full[..0x50]).unwrap_err(), VoiceTableError::Truncated);
        let mut no_sections = full.clone();
        no_sections[0x46..0x48].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(VoiceTable::from_dll_bytes(&no_sections).unwrap_err(), VoiceTableError::NoSections);
    }

    #[test]
    fn verify_stems_checks_count_and_case_insensitive_set() {
        let table = VoiceTable::from_dll_bytes(&synthetic_pe(&["ALPHA1", "BETA22"])).expect("table");
        let ok = vec!["beta22".to_string(), "alpha1".to_string()];
        assert_eq!(table.verify_stems(&ok), Ok(()));
        let short = vec!["alpha1".to_string()];
        assert_eq!(table.verify_stems(&short).unwrap_err(), VoiceTableError::StemCount { found: 2, expected: 1 });
        let wrong = vec!["alpha1".to_string(), "gamma3".to_string()];
        let error = table.verify_stems(&wrong).unwrap_err();
        assert_eq!(error, VoiceTableError::StemMismatch { missing: vec!["GAMMA3".to_string()], extra: vec!["BETA22".to_string()] });
        assert!(error.to_string().contains("GAMMA3"), "got: {error}");
    }
}
