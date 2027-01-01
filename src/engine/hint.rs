//! The advice at the foot of the picture, which the scripts show and take away
//! (`docs/notes/advice.md`).

use std::path::Path;

use crate::engine::cutscene;
use crate::engine::keys::{ACTIONS, Action, Keys};

/// 15 frames to come in, and as many to leave.
pub const HINT_TICKS: u32 = 30;

/// The line of `STRINGS.TXT` with the first advice, and how many there are. A
/// number past them gets the last one, which says that it is wrong.
const FIRST_LINE: usize = 0xB5;
const LAST: i32 = 0x36;

/// An advice on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hint {
    pub number: i32,
    /// The unit Raziel was in: it goes when he leaves.
    unit: Option<i16>,
    leaves: bool,
    ticks: u32,
}

impl Hint {
    pub fn new(number: i32, unit: Option<i16>) -> Self {
        Self { number, unit, leaves: false, ticks: HINT_TICKS }
    }

    /// Take it away. One that is still coming in or going already is left alone.
    pub fn leave(&mut self) {
        if !self.leaves && self.ticks == 0 {
            (self.leaves, self.ticks) = (true, HINT_TICKS);
        }
    }

    /// One tick later. `held` is whether a scene has Raziel. `None` once gone.
    pub fn tick(mut self, unit: Option<i16>, held: bool) -> Option<Self> {
        self.ticks = self.ticks.saturating_sub(1);
        if self.leaves && self.ticks == 0 {
            return None;
        }
        if held || unit != self.unit {
            self.leave();
        }
        Some(self)
    }

    /// How far in it is, from `0.0` to `1.0`.
    pub fn risen(&self) -> f32 {
        let left = self.ticks as f32 / HINT_TICKS as f32;
        if self.leaves { left } else { 1.0 - left }
    }
}

/// The texts of the advice in the chosen language.
#[derive(Debug, Default)]
pub struct Advice(Vec<String>);

impl Advice {
    /// From the `TEXT` folder next to the level data. Empty without it.
    pub fn load(bigfile: &Path) -> Self {
        let file = bigfile.with_file_name("TEXT").join(cutscene::language()).join("STRINGS.TXT");
        std::fs::read(file).map(|bytes| Self::parse(&String::from_utf8_lossy(&bytes))).unwrap_or_default()
    }

    fn parse(text: &str) -> Self {
        let line = |line: &str| line.trim_end_matches('\r').replace('|', "\n");
        Self(text.split('\n').skip(FIRST_LINE).take(LAST as usize + 1).map(line).collect())
    }

    /// The text of an advice with the keys, or the buttons of the pad. `None` for one about a
    /// button that the engine does not have.
    pub fn text(&self, number: i32, keys: &Keys) -> Option<String> {
        let known = usize::try_from(number).unwrap_or(usize::MAX).min(LAST as usize);
        let mut parts = self.0.get(known)?.split("@ACT");
        let mut text = parts.next()?.to_string();
        for part in parts {
            let action = part.chars().next()?;
            text.push_str(&key(action, keys)?);
            text.push_str(&part[action.len_utf8()..]);
        }
        Some(text)
    }
}

/// The key of an action by the letter that the texts use: its number in base 16.
/// `D` turns the camera, which no key does.
fn key(action: char, keys: &Keys) -> Option<String> {
    let action = ACTIONS.get(action.to_digit(16)? as usize)?;
    (*action != Action::Map).then(|| keys.of(*action).label())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_advice_comes_in_stays_and_leaves() {
        let mut hint = Hint::new(4, Some(1));
        hint.leave();
        assert_eq!((hint.risen(), hint.leaves), (0.0, false), "it is still coming in");
        for _ in 0..HINT_TICKS {
            hint = hint.tick(Some(1), false).unwrap();
        }
        assert_eq!(hint.risen(), 1.0);
        assert_eq!(hint.tick(Some(1), false), Some(hint), "it stays");
        hint.leave();
        for _ in 1..HINT_TICKS {
            hint = hint.tick(Some(1), false).unwrap();
        }
        assert!(hint.risen() < 0.05);
        assert_eq!(hint.tick(Some(1), false), None);
    }

    #[test]
    fn a_scene_or_another_unit_takes_it_away() {
        let there = |unit, held| (0..=HINT_TICKS * 2).try_fold(Hint::new(4, Some(1)), |hint, _| hint.tick(unit, held));
        assert!(there(Some(1), false).is_some());
        assert_eq!(there(Some(1), true), None);
        assert_eq!(there(Some(2), false), None);
    }

    #[test]
    fn a_text_names_the_keys_that_were_chosen() {
        let mut file = "x\r\n".repeat(FIRST_LINE);
        file.push_str("one @ACT6 two\r\n@ACT9 + @ACT4|three\r\nwith @ACT8\r\n");
        let advice = Advice::parse(&file);
        let keys = Keys::default();
        assert_eq!(advice.text(0, &keys).as_deref(), Some("one [E] two"));
        assert_eq!(advice.text(1, &keys).as_deref(), Some("[Ctrl] + [Space]\nthree"));
        assert_eq!(advice.text(1, &Keys::pad()).as_deref(), Some("<joy-lt> + <joy-a>\nthree"));
        assert_eq!(advice.text(2, &keys), None, "the engine cannot do it");
        assert_eq!(Advice::default().text(0, &keys), None);
    }
}
