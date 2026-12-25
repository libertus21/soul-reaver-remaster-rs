//! The vertex objects of a unit: parts of the level whose vertices move or
//! change colour, frame by frame. Scripts start and stop them, choose a table
//! and set or ask the frame (`docs/notes/vmo-table.md`).

use super::{EventRuntime, Id, read_i16, read_u32};
use crate::vmo::{self, VmoEntry};

/// Flag of a record: it does not go on by itself.
const STOPPED: u16 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Morph {
    name: String,
    pub stopped: bool,
    /// The table it takes its frames from, and how many each has.
    pub table: usize,
    lengths: Vec<i32>,
    frame: i32,
}

impl Morph {
    fn new(entry: VmoEntry) -> Self {
        let lengths = entry.lengths.iter().map(|length| (*length).clamp(1, 0x7fff) as i32).collect();
        Self { name: entry.name, stopped: entry.flags & STOPPED != 0, table: usize::from(entry.table), lengths, frame: entry.frame }
    }

    fn length(&self) -> i32 {
        self.lengths.get(self.table).copied().unwrap_or(1)
    }

    pub fn frame(&self) -> i32 {
        self.frame % self.length()
    }

    fn step(&mut self) {
        if !self.stopped {
            self.frame = self.frame.wrapping_add(1) % self.length();
        }
    }

    /// `0x0D` it goes on, `0x0E` it is stopped, `0x63` its table, `0x64` its frame.
    pub(super) fn read(&self, attr: u16) -> Option<i32> {
        match attr {
            0x0D => Some(i32::from(!self.stopped)),
            0x0E => Some(i32::from(self.stopped)),
            0x63 => Some(self.table as i32),
            0x64 => Some(self.frame()),
            _ => None,
        }
    }

    pub(super) fn write(&mut self, attr: u16, value: i32) {
        match attr {
            0x0D => self.stopped = value == 0,
            0x0E => self.stopped = value != 0,
            0x63 => if let Some(table) = usize::try_from(value).ok().filter(|table| *table < self.lengths.len()) {
                self.table = table;
            },
            0x64 if value != -1 => self.frame = value,
            _ => {}
        }
    }
}

pub(super) fn of(data: &[u8]) -> Vec<Morph> {
    vmo::parse(data).unwrap_or_default().entries.into_iter().map(Morph::new).collect()
}

impl EventRuntime {
    /// Two ticks make a frame.
    pub(super) fn tick_morphs(&mut self) {
        if self.ticks % 2 == 0 {
            self.morphs.iter_mut().for_each(Morph::step);
        }
    }

    pub fn morphs(&self) -> &[Morph] {
        &self.morphs
    }

    /// The one that a script names. Scripts name only those of their own unit.
    pub(super) fn morph(&self, signal_index: usize, id: Id) -> Option<usize> {
        let Id::Desc(desc) = id else { return None };
        let table = self.script.signals.get(signal_index)?.descriptor_table as usize;
        let entry = read_u32(&self.data, table.checked_add(usize::from(desc) * 4)?).filter(|entry| table != 0 && *entry != 0)? as usize;
        if read_i16(&self.data, entry)? != 7 {
            return None;
        }
        let name = self.data.get(entry.checked_add(8)?..)?.split(|byte| *byte == 0).next()?;
        self.morphs.iter().position(|morph| morph.name.as_bytes().eq_ignore_ascii_case(name))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::runtime;
    use super::super::{Kind, Val};
    use super::*;

    fn morph(lengths: &[u32]) -> Morph {
        Morph::new(VmoEntry { name: "VmoBeam01".into(), flags: 4, lengths: lengths.to_vec(), ..VmoEntry::default() })
    }

    #[test]
    fn a_script_stops_and_sets_a_vertex_object_and_asks_its_frame() {
        let mut events = runtime();
        // Object 3 is the vertex object of that name.
        events.data[0x50..0x52].copy_from_slice(&7i16.to_le_bytes());
        events.data[0x58..0x62].copy_from_slice(b"vmobeam01\0");
        events.morphs = vec![morph(&[180, 1])];
        let attr = |attr| Val::Attr { target: Box::new(Val::Obj(Kind::VmObject, Id::Desc(1))), attr, inline: Vec::new() };
        let read = |events: &EventRuntime, what| events.resolve(&attr(what), 0, 0, [0; 3]);
        assert_eq!(read(&events, 0x0D), Some(Val::Num(1)));
        events.assign_target(&attr(0x64), Val::Num(178), 0, 0, [0; 3]);
        for tick in 1..=6 {
            events.ticks = tick;
            events.tick_morphs();
        }
        assert_eq!(read(&events, 0x64), Some(Val::Num(1)), "three frames, and round");
        events.assign_target(&attr(0x0E), Val::Num(1), 0, 0, [0; 3]);
        events.ticks = 8;
        events.tick_morphs();
        assert_eq!((read(&events, 0x0D), read(&events, 0x64)), (Some(Val::Num(0)), Some(Val::Num(1))));
        events.assign_target(&attr(0x63), Val::Num(2), 0, 0, [0; 3]);
        assert_eq!(read(&events, 0x63), Some(Val::Num(0)), "there is no such table");
        events.assign_target(&attr(0x63), Val::Num(1), 0, 0, [0; 3]);
        assert_eq!((read(&events, 0x63), read(&events, 0x64)), (Some(Val::Num(1)), Some(Val::Num(0))));
    }
}
