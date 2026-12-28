//! What a saved game keeps (`docs/notes/saved-games.md`), and its text.
//! [`crate::engine::frame`] takes it from a unit and gives it back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::engine::pickups::Energy;

const HEAD: &str = "soul-reaver-save 1";
/// How many games can be kept.
pub const SLOTS: usize = 32;

/// Where the games are kept: beside the player's options. Each experience has
/// its own, for its levels are others.
#[derive(Debug, Clone, Default)]
pub struct Shelf {
    folder: PathBuf,
    experience: String,
}

/// What is in a slot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Slot {
    #[default]
    Empty,
    /// How long the game was played, in ticks.
    Used(u64),
    /// There is a file that is not a saved game.
    Broken,
}

impl Shelf {
    pub fn new(folder: &Path, experience: &str) -> Self {
        let experience = experience.chars().filter(char::is_ascii_alphanumeric).collect::<String>();
        let experience = if experience.is_empty() { experience } else { format!("{}_", experience.to_ascii_lowercase()) };
        Self { folder: folder.into(), experience }
    }

    /// The file of a slot, from 0.
    pub fn file(&self, slot: usize) -> PathBuf {
        self.folder.join(format!(".sr1_save_{}{:02}.txt", self.experience, slot + 1))
    }

    pub fn slots(&self) -> [Slot; SLOTS] {
        std::array::from_fn(|slot| {
            let file = self.file(slot);
            match Memory::load(&file) {
                Some(memory) => Slot::Used(memory.ticks),
                None if file.exists() => Slot::Broken,
                None => Slot::Empty,
            }
        })
    }
}

/// What Raziel is and has done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hero {
    pub abilities: u32,
    pub deeds: u32,
    /// Bars of health, and pieces of the next.
    pub bars: i64,
    pub pieces: i64,
    pub fed: bool,
    pub perished: bool,
    /// For the glyphs.
    pub energy: Energy,
    /// What humans think of him: under 0 they are his enemies.
    pub goodwill: i16,
}

/// How a monster is: the health it lost, and whether it is a dead body and has
/// given its soul.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wounds {
    pub lost: i64,
    pub dead: bool,
    pub souled: bool,
    /// Dumah: nothing binds him any more.
    pub freed: bool,
    /// A wraith is in its body.
    pub possessed: bool,
    /// It lies dead as its level places it.
    pub as_placed: bool,
}

/// How an object of a record is, by the number of the record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Thing {
    pub at: [i32; 3],
    pub turned: [i16; 3],
    pub undrawn: bool,
    /// Neither drawn nor in the way.
    pub away: bool,
    /// Of a door or a switch: its state and its clip.
    pub switch: Option<[i64; 2]>,
    /// Of what moves along a path ([`crate::engine::movers::Mover::note`]).
    pub path: Option<[i64; 8]>,
    pub wounds: Option<Wounds>,
    /// The other unit where it is, which `at` is a place of.
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnitMemory {
    /// The variables of the events that are not as the unit has them.
    pub vars: BTreeMap<usize, [i16; 5]>,
    /// The flags of the terrain groups that changed.
    pub groups: BTreeMap<i16, u16>,
    /// How far scripts raised some of them, and whether the water with them.
    pub lifts: BTreeMap<i16, (i32, bool)>,
    /// The records whose object is dead, broken or taken.
    pub gone: BTreeSet<usize>,
    pub things: BTreeMap<usize, Thing>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Memory {
    /// How long it was played, in ticks.
    pub ticks: u64,
    /// The time of day, in ticks since the hour at which a game begins.
    pub day: u32,
    pub hero: Hero,
    /// The variables of events by the numbers of their unit and their own, for
    /// what other units ask of one that is not loaded.
    pub far: crate::engine::event_runtime::abroad::Far,
    /// By name, in small letters.
    pub units: BTreeMap<String, UnitMemory>,
}

impl Memory {
    pub fn load(file: &Path) -> Option<Self> {
        Self::parse(&std::fs::read_to_string(file).ok()?)
    }

    /// The file is whole or stays as it was.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let new = file.with_extension("new");
        std::fs::write(&new, self.text())?;
        std::fs::rename(&new, file)
    }

    /// One fact in a line: a word and its numbers.
    pub fn text(&self) -> String {
        let mut text = format!("{HEAD}\n");
        let mut line = |word: &str, numbers: &[i64]| {
            text.push_str(word);
            numbers.iter().for_each(|number| text.push_str(&format!(" {number}")));
            text.push('\n');
        };
        let hero = &self.hero;
        line("time", &[self.ticks as i64]);
        line("day", &[self.day.into()]);
        line("raziel", &[hero.abilities.into(), hero.deeds.into(), hero.bars, hero.pieces, hero.fed.into(), hero.perished.into()]);
        line("energy", &[hero.energy.now, hero.energy.most]);
        if hero.goodwill != 0 {
            line("goodwill", &[hero.goodwill.into()]);
        }
        for ((unit, event), vars) in &self.far {
            line("far", &[&[(*unit).into(), (*event).into()][..], &vars.map(i64::from)].concat());
        }
        for (name, unit) in &self.units {
            line(&format!("unit {name}"), &[]);
            for (event, vars) in &unit.vars {
                line("event", &[&[*event as i64][..], &vars.map(i64::from)].concat());
            }
            for (group, flags) in &unit.groups {
                line("group", &[i64::from(*group), i64::from(*flags)]);
            }
            for (group, (height, wet)) in &unit.lifts {
                line("lift", &[i64::from(*group), i64::from(*height), i64::from(*wet)]);
            }
            for slot in &unit.gone {
                line("gone", &[*slot as i64]);
            }
            for (slot, thing) in &unit.things {
                let slot = [*slot as i64];
                let hidden = [thing.undrawn.into(), thing.away.into()];
                line("thing", &[&slot[..], &thing.at.map(i64::from), &thing.turned.map(i64::from), &hidden].concat());
                if let Some(switch) = &thing.switch {
                    line("switch", &[&slot[..], switch].concat());
                }
                if let Some(path) = &thing.path {
                    line("path", &[&slot[..], path].concat());
                }
                if let Some(wounds) = &thing.wounds {
                    line("monster", &[slot[0], wounds.lost, wounds.dead.into(), wounds.souled.into()]);
                    if wounds.freed {
                        line("free", &slot);
                    }
                    if wounds.possessed {
                        line("possessed", &slot);
                    }
                    if wounds.as_placed {
                        line("placed", &slot);
                    }
                }
                if let Some(unit) = &thing.unit {
                    line(&format!("in {} {unit}", slot[0]), &[]);
                }
            }
        }
        text
    }

    /// `None` when anything in it is not as [`Memory::text`] writes it.
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        lines.next().filter(|head| *head == HEAD)?;
        let mut memory = Self::default();
        let mut unit: Option<&mut UnitMemory> = None;
        let mut whole = [false; 2];
        for line in lines {
            let (word, rest) = line.split_once(' ')?;
            if word == "unit" {
                unit = Some(memory.units.entry(rest.to_string()).or_default());
                continue;
            }
            if word == "in" {
                let (slot, name) = rest.split_once(' ')?;
                unit.as_deref_mut()?.things.get_mut(&slot.parse().ok()?)?.unit = Some(name.to_string());
                continue;
            }
            let numbers = rest.split(' ').map(|number| number.parse().ok()).collect::<Option<Vec<i64>>>()?;
            match (word, unit.as_deref_mut()) {
                ("time", None) => (memory.ticks, whole[0]) = (all::<1, u64>(&numbers)?[0], true),
                // Older games do not have it.
                ("day", None) => [memory.day] = all(&numbers)?,
                ("raziel", None) => {
                    let [abilities, deeds, bars, pieces, fed, perished] = all(&numbers)?;
                    let (abilities, deeds) = (u32::try_from(abilities).ok()?, u32::try_from(deeds).ok()?);
                    memory.hero = Hero { abilities, deeds, bars, pieces, fed: fed != 0, perished: perished != 0, energy: memory.hero.energy, goodwill: memory.hero.goodwill };
                    whole[1] = true;
                }
                ("energy", None) => {
                    let [now, most] = all(&numbers)?;
                    memory.hero.energy = Energy { now, most };
                }
                ("goodwill", None) => [memory.hero.goodwill] = all(&numbers)?,
                ("far", None) => {
                    let [unit, event, vars @ ..] = all::<7, i16>(&numbers)?;
                    memory.far.insert((unit, event), vars);
                }
                (word, Some(unit)) => unit.read(word, &numbers)?,
                _ => return None,
            }
        }
        (whole == [true; 2]).then_some(memory)
    }
}

/// `numbers`, when there are as many as it takes and each one fits.
fn all<const N: usize, T: TryFrom<i64>>(numbers: &[i64]) -> Option<[T; N]> {
    let numbers = numbers.iter().map(|number| T::try_from(*number).ok()).collect::<Option<Vec<T>>>()?;
    numbers.try_into().ok()
}

impl UnitMemory {
    fn read(&mut self, word: &str, numbers: &[i64]) -> Option<()> {
        let (first, rest) = numbers.split_first()?;
        if word == "group" {
            self.groups.insert(i16::try_from(*first).ok()?, all::<1, _>(rest)?[0]);
            return Some(());
        }
        if word == "lift" {
            let [height, wet] = all::<2, i32>(rest)?;
            self.lifts.insert(i16::try_from(*first).ok()?, (height, wet != 0));
            return Some(());
        }
        let slot = usize::try_from(*first).ok()?;
        let things = &mut self.things;
        match word {
            "event" => drop(self.vars.insert(slot, all(rest)?)),
            "gone" if rest.is_empty() => drop(self.gone.insert(slot)),
            "thing" => {
                let (at, turned) = (all(rest.get(..3)?)?, all(rest.get(3..6)?)?);
                let [undrawn, away] = all::<2, i64>(rest.get(6..)?)?.map(|flag| flag != 0);
                things.insert(slot, Thing { at, turned, undrawn, away, ..Thing::default() });
            }
            "switch" => things.get_mut(&slot)?.switch = Some(all(rest)?),
            "path" => things.get_mut(&slot)?.path = Some(all(rest)?),
            "monster" => {
                let [lost, dead, souled] = all(rest)?;
                things.get_mut(&slot)?.wounds = Some(Wounds { lost, dead: dead != 0, souled: souled != 0, ..Wounds::default() });
            }
            "free" if rest.is_empty() => things.get_mut(&slot)?.wounds.as_mut()?.freed = true,
            "possessed" if rest.is_empty() => things.get_mut(&slot)?.wounds.as_mut()?.possessed = true,
            "placed" if rest.is_empty() => things.get_mut(&slot)?.wounds.as_mut()?.as_placed = true,
            _ => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_experience_has_its_own_slots() {
        let shelf = |experience: &str| Shelf::new(Path::new("home"), experience).file(0);
        assert_eq!(shelf(""), Path::new("home").join(".sr1_save_01.txt"));
        assert_eq!(shelf("Soul Reaver: Plus"), Path::new("home").join(".sr1_save_soulreaverplus_01.txt"));
    }

    fn memory() -> Memory {
        let thing = Thing { at: [-5, 6, 7], turned: [0, -1, 2048], undrawn: true, ..Thing::default() };
        let wounds = Some(Wounds { lost: 8192, dead: true, souled: false, freed: true, possessed: true, as_placed: true });
        let things = [
            (3, Thing { switch: Some([5, 2]), ..thing.clone() }),
            (4, Thing { path: Some([1, 2, 3, 4, 5, 6, 7, -1]), ..thing.clone() }),
            (9, Thing { wounds, away: true, ..thing }),
        ];
        let unit = UnitMemory {
            vars: BTreeMap::from([(2, [1, 0, -300, 0, 0])]),
            groups: BTreeMap::from([(-1, 3), (7, 0)]),
            lifts: BTreeMap::from([(4, (-1900, true))]),
            gone: BTreeSet::from([1, 12]),
            things: things.into(),
        };
        let hero = Hero { abilities: 0x48, deeds: 1 << 13, bars: 2, pieces: 7, fed: true, perished: false, energy: Energy { now: 5, most: 12 }, goodwill: -41 };
        Memory { ticks: 90_000, day: 4321, hero, far: BTreeMap::from([((-9231, 1), [0, 0, 1, -2, 0])]), units: BTreeMap::from([("under1".into(), unit), ("train1".into(), UnitMemory::default())]) }
    }

    #[test]
    fn a_text_gives_back_what_it_was_written_from() {
        let memory = memory();
        assert_eq!(Memory::parse(&memory.text().replace("day 4321\n", "")).map(|old| old.day), Some(0));
        assert_eq!(Memory::parse(&memory.text().replace("energy 5 12\n", "")).map(|old| old.hero.energy), Some(Energy::default()));
        assert_eq!(Memory::parse(&memory.text()), Some(memory));
    }

    #[test]
    fn a_text_that_is_cut_or_changed_is_not_read() {
        let text = memory().text();
        assert_eq!(Memory::parse(""), None);
        assert_eq!(Memory::parse(&text.replace("save 1", "save 2")), None);
        assert_eq!(Memory::parse(&text.replace("gone 12", "gone")), None);
        assert_eq!(Memory::parse(&text.replace("time 90000\n", "")), None);
        assert_eq!(Memory::parse(&text.replace("event 2 1", "event 2 70000")), None, "it does not fit");
        assert_eq!(Memory::parse(&text.replace("unit train1", "unti train1")), None);
    }
}
