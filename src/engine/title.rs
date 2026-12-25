//! The title, the main menu, the pause and the options (`docs/notes/menus.md`):
//! what is on them and what the keys do. [`crate::engine::title_view`] draws it.

use std::path::{Path, PathBuf};

use crate::engine::cutscene::{self, TICKS_PER_SECOND};
use crate::engine::keys::{Action, KeyId, Keys};
use crate::engine::memory::{SLOTS, Shelf, Slot};
use crate::engine::settings::{LANGUAGES, Setting, Settings};

/// The original's frames in a second.
pub const FRAMES: f32 = 30.0;
/// How long the picture takes to go, and as long to come back.
const FADE: i32 = 20;
/// The lines of a menu that fit in the frame.
const SHOWN: usize = 10;

/// Lines of `STRINGS.TXT`, from 0.
const DONE: usize = 0x0E;
const LOAD: usize = 0x16;
const MUSIC: usize = 0x18;
const NO: usize = 0x1A;
const OPTIONS: usize = 0x1F;
const OVERWRITE: usize = 0x20;
const PAUSED: usize = 0x21;
const PRESS: usize = 0x22;
const SURE: usize = 0x25;
const QUIT: usize = 0x26;
const RESUME: usize = 0x27;
const SAVE: usize = 0x29;
const SOUND: usize = 0x2C;
const START: usize = 0x2E;
const SPEECH: usize = 0x39;
const YES: usize = 0x3C;
const KEYBOARD: usize = 0x5A;
const RESET: usize = 0x4F;
const GAME_OPTIONS: usize = 0x11E;
const SOUND_OPTIONS: usize = 0x11F;
const LANGUAGE_OPTIONS: usize = 0x120;
const CONTROL_OPTIONS: usize = 0x121;
const ON: usize = 0x122;
const OFF: usize = 0x123;
const COMPASS: usize = 0x124;
const HINTS: usize = 0x125;
const NEAR_HINTS: usize = 0x126;
const DAY: usize = 0x127;
const SUBTITLES: usize = 0x12A;
const LANGUAGE: usize = 0x12B;
const SENSITIVITY: usize = 0x133;
const INVERT_UP: usize = 0x134;
const INVERT_ACROSS: usize = 0x135;
const TO_LAUNCHER: usize = 0x199;

/// The lines of the page of the keys: the name of each action.
const KEYS: [(usize, Action); 13] = [
    (0x6B, Action::Forward),
    (0x6C, Action::Back),
    (0x6D, Action::Left),
    (0x6E, Action::Right),
    (0x6F, Action::Jump),
    (0x72, Action::Act),
    (0x71, Action::Aim),
    (0x70, Action::Devour),
    (0x73, Action::Crouch),
    (0x75, Action::Map),
    (0x74, Action::Sneak),
    (0x76, Action::Look),
    (0x78, Action::Glyphs),
];
/// The page of the pad has the same without the four directions.
const FIRST_OF_PAD: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Up,
    Down,
    Left,
    Right,
    Accept,
    Back,
}

/// What the menu asks of the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Start,
    Quit,
    /// Go on with the game that waits.
    Resume,
    /// Leave it for the title.
    ToTitle,
    /// Go on from the game of a slot, or keep this one there.
    Load(usize),
    Save(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Title,
    Main,
    Load,
    Pause,
    Save,
    /// Whether to write over the game of a slot.
    Overwrite(usize),
    Sure,
    Options,
    Game,
    Sound,
    Language,
    Control,
    Keys,
    Pad,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    /// It cannot be chosen.
    Nothing,
    /// It can be chosen, and nothing happens: a slot without a game.
    Empty,
    Open(Page),
    Order(Order),
    Change(Setting),
    /// Wait for the new key of an action.
    Bind(Action),
    /// The keys as they came.
    Reset,
    Leave,
}

/// How a line of a menu looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Heading,
    Chosen,
    Plain,
    /// It is not ready.
    Grey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    Page(Page),
    Order(Order),
}

/// One of the faces of the sculpture: it opens its eyes now and then.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Face {
    /// The picture it shows; below 0, the sculpture's own.
    frame: i32,
    turn: i32,
    clock: f32,
    rest: f32,
}

pub const FACES: usize = 8;
const FACE_LAST: i32 = 13;
const REST: f32 = 6.0;
/// One frame in this many starts a face.
const RARE: u32 = 1500;

pub struct Title {
    folder: PathBuf,
    pub settings: Settings,
    changed: bool,
    lines: Vec<String>,
    /// What `Enter` and `Esc` do, from `COMMON.TXT`.
    keys: [String; 2],
    /// Words of `COMMON.TXT`: the pad's page, its vibration and the languages.
    pad: [String; 2],
    shortcuts: String,
    languages: Vec<String>,
    /// The pages that are open, with the line chosen in each.
    pages: Vec<(Page, usize)>,
    pulse: u32,
    /// Frames left of a fade: below 0 to black, over 0 from black.
    fade: i32,
    after: Option<After>,
    order: Option<Order>,
    /// The action that waits for its new key.
    waiting: Option<Action>,
    /// The pad was used last: the texts show its buttons.
    pub by_pad: bool,
    shelf: Shelf,
    /// What the slots had when their page was opened.
    slots: [Slot; SLOTS],
    can_save: bool,
    faces: [Face; FACES],
    seed: u32,
    time: f32,
}

impl Title {
    /// The menu in the chosen language, from the folder of the level data.
    pub fn open(bigfile: &Path, settings: Settings, shelf: Shelf) -> Self {
        let mut title = Self::new("", "");
        (title.folder, title.settings, title.shelf) = (bigfile.with_file_name("TEXT"), settings, shelf);
        title.read();
        title
    }

    /// The menu over a game that waits. It cannot be kept while a scene runs.
    pub fn pause(bigfile: &Path, settings: Settings, shelf: Shelf, can_save: bool) -> Self {
        let mut title = Self::open(bigfile, settings, shelf);
        (title.pages, title.fade, title.can_save) = (vec![(Page::Pause, 1)], 0, can_save);
        title
    }

    /// The texts in the chosen language.
    fn read(&mut self) {
        let folder = self.folder.join(cutscene::language());
        let text = |file: &str| std::fs::read(folder.join(file)).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
        self.write(&text("STRINGS.TXT"), &text("COMMON.TXT"));
    }

    fn write(&mut self, strings: &str, common: &str) {
        let named = |name: &str| common.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('=')).unwrap_or_default().trim().to_string();
        self.lines = strings.split('\n').map(|line| line.trim_end_matches('\r').replace('|', "\n")).collect();
        self.keys = ["CONFIRM", "BACK"].map(named);
        self.pad = ["CTRL_CONF_CONTROLLER", "CTRL_VIBRATION"].map(named);
        self.shortcuts = named("OPT_SHORTCUTS");
        self.languages = LANGUAGES.iter().map(|language| named(&format!("LANG_{language}"))).collect();
    }

    /// Whether it is over a game that waits.
    pub fn over_game(&self) -> bool {
        self.pages.first().is_some_and(|page| page.0 == Page::Pause)
    }

    /// Whether a setting has changed since the last time.
    pub fn take_change(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    fn new(strings: &str, common: &str) -> Self {
        let face = Face { frame: -1, turn: 0, clock: 0.0, rest: 0.0 };
        let mut title = Self {
            folder: PathBuf::new(),
            settings: Settings::default(),
            changed: false,
            lines: Vec::new(),
            keys: Default::default(),
            pad: Default::default(),
            shortcuts: String::new(),
            waiting: None,
            by_pad: false,
            languages: Vec::new(),
            order: None,
            shelf: Shelf::default(),
            slots: [Slot::Empty; SLOTS],
            can_save: false,
            pages: vec![(Page::Title, 0)],
            pulse: 0,
            fade: FADE,
            after: None,
            faces: [face; FACES],
            seed: 1,
            time: 0.0,
        };
        title.write(strings, common);
        title
    }

    fn line(&self, line: usize) -> String {
        self.lines.get(line).cloned().unwrap_or_default()
    }

    pub fn page(&self) -> Page {
        self.pages.last().map_or(Page::Title, |page| page.0)
    }

    /// The number of a slot, from 1, and how long its game was played.
    fn slot(&self, slot: usize) -> String {
        let Slot::Used(ticks) = self.slots[slot] else { return format!("{}: --:--:--", slot + 1) };
        let seconds = ticks / TICKS_PER_SECOND;
        format!("{}: {:02}:{:02}:{:02}", slot + 1, seconds / 3600, seconds / 60 % 60, seconds % 60)
    }

    fn items(&self) -> Vec<(String, Does)> {
        let line = |line: usize, does: Does| (self.line(line), does);
        let done = || line(DONE, Does::Leave);
        let with = |name: usize, value: String, does: Does| (format!("{} {value}", self.line(name)), does);
        let flag = |on: bool| self.line(if on { ON } else { OFF });
        let answer = |yes: bool| self.line(if yes { YES } else { NO });
        let language = |number: usize| self.languages.get(number).cloned().unwrap_or_default();
        let set = &self.settings;
        match self.page() {
            Page::Title => Vec::new(),
            Page::Main => vec![
                line(START, Does::Order(Order::Start)),
                line(LOAD, Does::Open(Page::Load)),
                line(OPTIONS, Does::Open(Page::Options)),
                line(TO_LAUNCHER, Does::Order(Order::Quit)),
                line(QUIT, Does::Order(Order::Quit)),
            ],
            Page::Load => {
                let does = |slot: usize| match self.slots[slot] {
                    Slot::Used(_) => Does::Order(Order::Load(slot)),
                    _ => Does::Empty,
                };
                let slots = (0..SLOTS).map(|slot| (self.slot(slot), does(slot)));
                std::iter::once(line(LOAD, Does::Nothing)).chain(slots).chain([done()]).collect()
            }
            Page::Save => {
                let does = |slot: usize| match self.slots[slot] {
                    Slot::Empty => Does::Order(Order::Save(slot)),
                    _ => Does::Open(Page::Overwrite(slot)),
                };
                let chosen = self.pages.last().map_or(0, |page| page.1);
                let name = |slot: usize| if slot + 1 == chosen { format!("[{}]", self.slot(slot)) } else { self.slot(slot) };
                let slots = (0..SLOTS).map(|slot| (name(slot), does(slot)));
                std::iter::once(line(SAVE, Does::Nothing)).chain(slots).chain([done()]).collect()
            }
            Page::Overwrite(slot) => {
                vec![line(OVERWRITE, Does::Nothing), line(YES, Does::Order(Order::Save(slot))), line(NO, Does::Leave)]
            }
            Page::Pause => vec![
                line(PAUSED, Does::Nothing),
                line(RESUME, Does::Order(Order::Resume)),
                line(SAVE, if self.can_save { Does::Open(Page::Save) } else { Does::Nothing }),
                line(OPTIONS, Does::Open(Page::Options)),
                line(QUIT, Does::Open(Page::Sure)),
            ],
            Page::Sure => vec![line(SURE, Does::Nothing), line(NO, Does::Leave), line(YES, Does::Order(Order::ToTitle))],
            Page::Options => vec![
                line(OPTIONS, Does::Nothing),
                line(GAME_OPTIONS, Does::Open(Page::Game)),
                line(SOUND_OPTIONS, Does::Open(Page::Sound)),
                line(LANGUAGE_OPTIONS, Does::Open(Page::Language)),
                line(CONTROL_OPTIONS, Does::Open(Page::Control)),
                done(),
            ],
            Page::Game => vec![
                line(GAME_OPTIONS, Does::Nothing),
                with(COMPASS, flag(set.compass), Does::Change(Setting::Compass)),
                with(HINTS, flag(set.hints), Does::Change(Setting::Hints)),
                with(NEAR_HINTS, flag(set.near_hints), Does::Change(Setting::NearHints)),
                with(DAY, flag(set.days), Does::Change(Setting::Days)),
                done(),
            ],
            Page::Sound => vec![
                line(SOUND_OPTIONS, Does::Nothing),
                with(SOUND, set.sound.to_string(), Does::Change(Setting::Sound)),
                with(MUSIC, set.music.to_string(), Does::Change(Setting::Music)),
                with(SPEECH, set.speech.to_string(), Does::Change(Setting::Speech)),
                done(),
            ],
            Page::Language => vec![
                line(LANGUAGE_OPTIONS, Does::Nothing),
                with(LANGUAGE, language(set.texts), Does::Change(Setting::Texts)),
                with(SPEECH, language(set.voices), Does::Change(Setting::Voices)),
                with(SUBTITLES, flag(set.subtitles), Does::Change(Setting::Subtitles)),
                done(),
            ],
            Page::Control => vec![
                line(CONTROL_OPTIONS, Does::Nothing),
                line(KEYBOARD, Does::Open(Page::Keys)),
                (self.pad[0].clone(), Does::Open(Page::Pad)),
                (format!("{}: {}", self.pad[1], flag(set.vibration)), Does::Change(Setting::Vibration)),
                with(SENSITIVITY, set.sensitivity.to_string(), Does::Change(Setting::Sensitivity)),
                with(INVERT_ACROSS, answer(set.invert_across), Does::Change(Setting::InvertAcross)),
                with(INVERT_UP, answer(set.invert_up), Does::Change(Setting::InvertUp)),
                done(),
            ],
            page @ (Page::Keys | Page::Pad) => {
                let does = |action: Action| if action.button().is_some() { Does::Bind(action) } else { Does::Nothing };
                let keys = self.actions().iter().map(|&(name, action)| line(name, does(action)));
                // Its shortcuts are the switch to the older pictures and the photo mode.
                let last = [line(RESET, Does::Reset), (self.shortcuts.clone(), Does::Nothing), done()];
                let heading = if page == Page::Pad { self.pad[0].clone() } else { self.line(KEYBOARD) };
                std::iter::once((heading, Does::Nothing)).chain(keys).chain(last).collect()
            }
        }
    }

    /// The actions of the page of the keys or of the pad.
    fn actions(&self) -> &'static [(usize, Action)] {
        match self.page() {
            Page::Keys => &KEYS,
            Page::Pad => &KEYS[FIRST_OF_PAD..],
            _ => &[],
        }
    }

    /// What that page changes.
    fn bound(&mut self) -> &mut Keys {
        if self.page() == Page::Pad { &mut self.settings.pad } else { &mut self.settings.keys }
    }

    /// The key of a line of that page, or that it waits for one.
    fn key(&self, line: usize) -> Option<String> {
        let (_, action) = self.actions().get(line.checked_sub(1)?)?;
        let keys = if self.page() == Page::Pad { &self.settings.pad } else { &self.settings.keys };
        Some(if self.waiting == Some(*action) { "???".to_string() } else { keys.of(*action).label() })
    }

    /// Whether the next key is for an action, and not for the menu.
    pub fn waits(&self) -> bool {
        self.waiting.is_some()
    }

    /// The new key of the action that waits. True when it takes it: `Esc` leaves
    /// the old one, and it goes on waiting after one that cannot be.
    pub fn take_key(&mut self, key: KeyId) -> bool {
        let Some(action) = self.waiting else { return false };
        let taken = self.bound().assign(action, key);
        if taken || key == KeyId::ESCAPE {
            self.waiting = None;
        }
        self.changed |= taken;
        taken
    }

    /// The keys by the lines of [`Self::shown`].
    pub fn shown_keys(&self) -> Vec<Option<String>> {
        let (first, end) = window(self.items().len(), self.pages.last().map_or(0, |page| page.1));
        (0..end).filter(|&at| at == 0 || at >= first).map(|at| self.key(at)).collect()
    }

    /// The lines on the screen from top to bottom.
    pub fn shown(&self) -> Vec<(String, Look)> {
        let (page, chosen) = self.pages.last().copied().unwrap_or((Page::Title, 0));
        let items = self.items();
        let (first, end) = window(items.len(), chosen);
        let look = |at: usize, does: Does| match does {
            _ if at == 0 && page != Page::Main => Look::Heading,
            _ if at == chosen => Look::Chosen,
            Does::Nothing => Look::Grey,
            _ => Look::Plain,
        };
        let lines = items.into_iter().enumerate();
        let lines = lines.filter(|&(at, _)| (first..end).contains(&at) || (at == 0 && page != Page::Main));
        lines.map(|(at, (text, does))| (text, look(at, does))).collect()
    }

    /// What the title says over the picture: the word and the key under it, or
    /// the button of the pad beside it.
    pub fn press_line(&self) -> Vec<String> {
        let word = self.line(PRESS);
        if self.by_pad { vec![format!("{word} <joy-a>")] } else { vec![word, "[Enter]".to_string()] }
    }

    /// What the keys do, at the foot of a menu.
    pub fn prompt(&self) -> String {
        let [confirm, back] = &self.keys;
        let [accept, leave] = if self.by_pad { ["<joy-a>", "<joy-b>"] } else { ["[Enter]", "[Esc]"] };
        let confirm = format!("{accept} {confirm}");
        if self.page() == Page::Main { confirm } else { format!("{confirm}   {leave} {back}") }
    }

    /// The colour of the title's words: from grey to yellow and back.
    pub fn pulse(&self) -> [u8; 3] {
        let far = match self.pulse {
            0..10 => 0,
            count @ 10..30 => ((count - 10) << 12) / 20,
            30..40 => 0x1000,
            count => ((60 - count) << 12) / 20,
        };
        [0xC0, ((0xD_2000 - 18 * far) >> 12) as u8, ((0xD_2000 - 146 * far) >> 12) as u8]
    }

    /// How much is taken from each colour of the picture.
    pub fn black(&self) -> f32 {
        let left = self.fade.unsigned_abs() as f32 / FADE as f32;
        if self.after.is_some() { 1.0 - left } else { left }
    }

    /// The picture that each face shows over the sculpture, if any. Each one
    /// stays for two frames.
    pub fn faces(&self) -> [Option<usize>; FACES] {
        self.faces.map(|face| (face.frame >= 2).then_some(face.frame as usize / 2))
    }

    /// A key. True when it is heard: every one sounds the same.
    pub fn press(&mut self, press: Press) -> bool {
        if self.after.is_some() || self.order.is_some() || self.waits() {
            return false;
        }
        if self.page() == Page::Title {
            if press == Press::Accept {
                self.leave_for(After::Page(Page::Main));
            }
            return press == Press::Accept;
        }
        let items = self.items();
        let (open, over) = (self.pages.len(), self.over_game());
        let Some((_, chosen)) = self.pages.last_mut() else { return false };
        let step = match press {
            Press::Up => items.len() - 1,
            Press::Down => 1,
            Press::Left | Press::Right => {
                let Does::Change(setting) = items[*chosen].1 else { return false };
                let changed = self.settings.change(setting, press == Press::Right);
                self.changed |= changed;
                if matches!(setting, Setting::Texts | Setting::Voices) {
                    cutscene::choose(self.settings.texts, self.settings.voices);
                    self.read();
                }
                return changed;
            }
            Press::Back if over && open == 1 => {
                self.order = Some(Order::Resume);
                return true;
            }
            Press::Back => {
                if open > 1 {
                    self.pages.pop();
                }
                return open > 1;
            }
            Press::Accept => {
                match items[*chosen].1 {
                    Does::Nothing | Does::Empty | Does::Change(_) => return false,
                    Does::Open(page) => {
                        self.pages.push((page, 0));
                        self.choose_first();
                    }
                    Does::Order(order @ (Order::Resume | Order::ToTitle)) => self.order = Some(order),
                    Does::Order(order @ Order::Save(slot)) => {
                        self.pages.truncate(1);
                        self.keep_slot(slot);
                        self.order = Some(order);
                    }
                    Does::Order(order) => {
                        if let Order::Load(slot) = order {
                            self.keep_slot(slot);
                        }
                        self.leave_for(After::Order(order));
                    }
                    Does::Bind(action) => self.waiting = Some(action),
                    Does::Reset => {
                        *self.bound() = if self.page() == Page::Pad { Keys::pad() } else { Keys::default() };
                        self.changed = true;
                    }
                    Does::Leave => drop(self.pages.pop()),
                }
                return true;
            }
        };
        let before = *chosen;
        for _ in 0..items.len() {
            *chosen = (*chosen + step) % items.len();
            if items[*chosen].1 != Does::Nothing {
                break;
            }
        }
        *chosen != before
    }

    /// The slots open next time on this one.
    fn keep_slot(&mut self, slot: usize) {
        self.changed |= std::mem::replace(&mut self.settings.slot, slot) != slot;
    }

    /// A page begins on its first line that can be chosen, and the slots on the
    /// one used last.
    fn choose_first(&mut self) {
        if let Some(page) = self.pages.last_mut().filter(|page| matches!(page.0, Page::Load | Page::Save)) {
            page.1 = self.settings.slot + 1;
            self.slots = self.shelf.slots();
            return;
        }
        let first = self.items().iter().position(|item| item.1 != Does::Nothing).unwrap_or(0);
        if let Some(page) = self.pages.last_mut() {
            page.1 = first;
        }
    }

    fn leave_for(&mut self, after: After) {
        (self.after, self.fade) = (Some(after), -FADE);
    }

    /// `seconds` later. What the menu asks once its picture is black.
    pub fn tick(&mut self, seconds: f32) -> Option<Order> {
        if self.order.is_some() {
            return self.order.take();
        }
        self.time += seconds;
        while self.time >= 1.0 / FRAMES {
            self.time -= 1.0 / FRAMES;
            if let Some(order) = self.frame() {
                return Some(order);
            }
        }
        None
    }

    fn frame(&mut self) -> Option<Order> {
        self.pulse = (self.pulse + 1) % 60;
        if self.page() != Page::Title {
            self.move_faces();
        }
        self.fade -= self.fade.signum();
        if self.fade != 0 {
            return None;
        }
        match self.after? {
            After::Order(order) => return Some(order),
            After::Page(page) => (self.pages, self.after, self.fade) = (vec![(page, 0)], None, FADE),
        }
        None
    }

    fn move_faces(&mut self) {
        for face in &mut self.faces {
            if face.rest > 0.0 {
                face.rest -= 1.0 / FRAMES;
            } else if face.turn == 0 {
                self.seed = self.seed.wrapping_mul(214_013).wrapping_add(2_531_011);
                if (self.seed >> 16 & 0x7FFF) % RARE == 0 {
                    face.turn = if face.frame < 0 { 1 } else { -1 };
                    face.clock = face.frame.max(0) as f32;
                }
            } else {
                face.clock += face.turn as f32;
                face.frame = (face.clock as i32).clamp(-1, FACE_LAST);
                if face.frame == -1 || face.frame == FACE_LAST {
                    (face.turn, face.rest) = (0, REST);
                }
            }
        }
    }
}

/// The lines of a long menu that show: the chosen one stays in the middle.
fn window(lines: usize, chosen: usize) -> (usize, usize) {
    if lines <= SHOWN {
        return (0, lines);
    }
    let end = chosen + SHOWN / 2;
    match (end > lines, end.checked_sub(SHOWN - 1)) {
        (true, _) => (lines - SHOWN + 1, lines),
        (_, Some(first)) if first > 0 => (first, end),
        _ => (0, SHOWN),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::memory::Memory;

    fn title() -> Title {
        Title::new(&(0..420).map(|line| format!("line {line}\r\n")).collect::<String>(), "CONFIRMED=No\r\nCONFIRM=Yes\r\nBACK=Back\r\n")
    }

    fn main_menu() -> Title {
        let mut title = title();
        assert!(title.press(Press::Accept));
        assert!(!title.press(Press::Accept), "it is leaving");
        for _ in 0..FADE {
            assert_eq!(title.frame(), None);
        }
        title
    }

    #[test]
    fn enter_goes_from_the_title_to_the_menu_through_black() {
        let mut title = title();
        assert!(!title.press(Press::Down));
        title.press(Press::Accept);
        for _ in 0..FADE - 1 {
            title.frame();
        }
        assert_eq!((title.page(), title.black()), (Page::Title, 0.95));
        title.frame();
        assert_eq!((title.page(), title.black()), (Page::Main, 1.0));
        for _ in 0..FADE {
            title.frame();
        }
        assert_eq!(title.black(), 0.0);
    }

    #[test]
    fn the_choice_goes_round_and_leaves_out_what_cannot_be_chosen() {
        let mut title = main_menu();
        let chosen = |title: &Title| title.pages.last().unwrap().1;
        for expected in [1, 2, 3, 4, 0] {
            assert!(title.press(Press::Down));
            assert_eq!(chosen(&title), expected);
        }
        title.press(Press::Up);
        assert_eq!(chosen(&title), 4);
        assert!(!title.press(Press::Back), "the first page stays");
        assert_eq!(title.shown()[2], ("line 31".to_string(), Look::Plain));
    }

    #[test]
    fn starting_a_game_waits_for_the_black() {
        let mut title = main_menu();
        title.press(Press::Accept);
        let orders: Vec<_> = (0..FADE).map(|_| title.frame()).collect();
        assert_eq!(orders.iter().flatten().collect::<Vec<_>>(), [&Order::Start]);
        assert_eq!((orders[FADE as usize - 1], title.black()), (Some(Order::Start), 1.0));
    }

    #[test]
    fn the_slots_roll_under_their_heading() {
        let mut title = main_menu();
        title.press(Press::Down);
        title.press(Press::Accept);
        assert_eq!((title.page(), title.shown().len()), (Page::Load, 10));
        assert_eq!(title.prompt(), "[Enter] Yes   [Esc] Back");
        assert!(!title.press(Press::Accept), "there is no game in it");
        for _ in 0..9 {
            title.press(Press::Down);
        }
        let shown = title.shown();
        assert_eq!((shown[0].1, shown[1].0.as_str(), shown.len()), (Look::Heading, "6: --:--:--", 10));
        assert!(shown.contains(&("10: --:--:--".to_string(), Look::Chosen)));
        assert!(title.press(Press::Back));
        assert_eq!(title.page(), Page::Main);
    }

    fn open(title: &mut Title, page: Page) {
        title.pages.push((page, 0));
        title.choose_first();
    }

    #[test]
    fn the_sides_change_an_option_and_enter_does_not() {
        let mut title = main_menu();
        open(&mut title, Page::Sound);
        assert_eq!(title.shown()[1], ("line 44 10".to_string(), Look::Chosen));
        assert!(!title.press(Press::Accept) && !title.press(Press::Right) && !title.take_change());
        assert!(title.press(Press::Left) && title.take_change() && !title.take_change());
        assert_eq!((title.shown()[1].0.as_str(), title.settings.sound), ("line 44 9", 9));
        title.press(Press::Back);
        open(&mut title, Page::Game);
        assert_eq!((title.shown()[3].1, title.shown()[4].1), (Look::Plain, Look::Plain));
        assert_eq!(title.shown()[1], ("line 292 line 290".to_string(), Look::Chosen));
        title.press(Press::Right);
        assert_eq!(title.shown()[1].0, "line 292 line 291");
    }

    #[test]
    fn a_pause_goes_back_to_the_game_or_asks_before_it_leaves() {
        let paused = || {
            let mut title = title();
            (title.pages, title.fade) = (vec![(Page::Pause, 1)], 0);
            title
        };
        let mut title = paused();
        assert!(title.over_game() && title.press(Press::Back));
        assert_eq!((title.tick(0.0), title.tick(0.0)), (Some(Order::Resume), None));
        let mut title = paused();
        for press in [Press::Up, Press::Accept, Press::Down, Press::Accept] {
            assert!(title.press(press));
        }
        assert_eq!((title.page(), title.tick(0.0)), (Page::Sure, Some(Order::ToTitle)));
        let mut title = paused();
        title.can_save = false;
        for press in [Press::Down, Press::Accept, Press::Back] {
            assert!(title.press(press));
        }
        assert_eq!((title.page(), title.over_game()), (Page::Pause, true), "saving was passed over");
    }

    #[test]
    fn a_game_is_kept_in_a_slot_and_an_older_one_only_after_asking() {
        let folder = std::env::temp_dir().join(format!("sr1_slots_{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let shelf = Shelf::new(&folder, "");
        let played = (3600 + 120 + 3) * TICKS_PER_SECOND;
        Memory { ticks: played, ..Memory::default() }.save(&shelf.file(4)).expect("saved");
        std::fs::write(shelf.file(5), "rubbish").expect("written");

        let paused = |slot: usize| {
            let mut title = title();
            (title.pages, title.fade, title.can_save) = (vec![(Page::Pause, 1)], 0, true);
            (title.shelf, title.settings.slot) = (shelf.clone(), slot);
            assert!(title.press(Press::Down) && title.press(Press::Accept));
            title
        };
        let mut title = paused(3);
        let chosen = |title: &Title| title.shown().into_iter().find(|line| line.1 == Look::Chosen).expect("a line").0;
        assert_eq!((title.page(), chosen(&title)), (Page::Save, "[4: --:--:--]".to_string()));
        assert!(title.press(Press::Accept), "it is empty");
        assert_eq!((title.page(), title.tick(0.0), title.take_change()), (Page::Pause, Some(Order::Save(3)), false));

        let mut title = paused(4);
        assert_eq!(chosen(&title), "[5: 01:02:03]");
        assert!(title.press(Press::Accept));
        assert_eq!((title.page(), chosen(&title)), (Page::Overwrite(4), "line 60".to_string()));
        assert!(title.press(Press::Down) && title.press(Press::Accept));
        assert_eq!((title.page(), title.tick(0.0)), (Page::Save, None), "no");
        assert!(title.press(Press::Down) && title.press(Press::Accept));
        assert_eq!(title.page(), Page::Overwrite(5), "it is not a game, but it asks");
        assert!(title.press(Press::Accept));
        assert_eq!((title.page(), title.tick(0.0), title.take_change()), (Page::Pause, Some(Order::Save(5)), true));

        let mut title = main_menu();
        (title.shelf, title.settings.slot) = (shelf.clone(), 5);
        assert!(title.press(Press::Down) && title.press(Press::Accept));
        assert_eq!(chosen(&title), "6: --:--:--");
        assert!(!title.press(Press::Accept), "it is not a game");
        assert!(title.press(Press::Up) && title.press(Press::Accept));
        let orders: Vec<_> = (0..FADE).filter_map(|_| title.frame()).collect();
        assert_eq!((orders, title.settings.slot), (vec![Order::Load(4)], 4));
        std::fs::remove_dir_all(&folder).expect("removed");
    }

    #[test]
    fn a_key_is_chosen_by_pressing_it() {
        use winit::keyboard::Key;
        let letter = |text: &str| KeyId::of(&Key::Character(text.into()), false).expect("a key");
        let mut title = main_menu();
        open(&mut title, Page::Keys);
        let chosen = |title: &Title| {
            let at = title.shown().iter().position(|line| line.1 == Look::Chosen).expect("a line");
            (title.shown()[at].0.clone(), title.shown_keys()[at].clone())
        };
        let key = |line: &str, key: &str| (line.to_string(), Some(key.to_string()));
        assert_eq!(chosen(&title), key("line 107", "[W]"));
        assert_eq!((title.shown().len(), title.shown_keys().len(), title.shown_keys()[0].clone()), (10, 10, None));
        assert!(title.press(Press::Accept) && title.waits());
        assert_eq!(chosen(&title), key("line 107", "???"));
        assert!(!title.press(Press::Down), "it waits");
        assert!(!title.take_key(KeyId::ESCAPE) && !title.waits() && !title.take_change());
        title.press(Press::Accept);
        assert!(title.take_key(letter("e")) && !title.waits() && title.take_change());
        assert_eq!(chosen(&title), key("line 107", "[E]"));
        for _ in 0..7 {
            title.press(Press::Down);
        }
        assert_eq!(chosen(&title), key("line 112", "[W]"), "the one that had it took the old one");
        for _ in 0..2 {
            title.press(Press::Down);
        }
        assert_eq!(chosen(&title), key("line 116", "[Shift]"), "it passes over what the engine has not");
        for _ in 0..3 {
            title.press(Press::Down);
        }
        assert_eq!(chosen(&title), ("line 79".to_string(), None));
        assert!(title.press(Press::Accept) && title.take_change());
        assert_eq!(title.settings.keys, Keys::default());
    }

    #[test]
    fn the_pad_has_its_page_and_its_buttons_in_the_texts() {
        use crate::engine::pad::PadButton;
        let mut title = title();
        title.by_pad = true;
        assert_eq!(title.press_line(), ["line 34 <joy-a>"]);
        let mut title = main_menu();
        title.by_pad = true;
        open(&mut title, Page::Pad);
        assert_eq!(title.prompt(), "<joy-a> Yes   <joy-b> Back");
        let first = (title.shown()[1].0.clone(), title.shown_keys()[1].clone());
        assert_eq!(first, ("line 111".to_string(), Some("<joy-a>".to_string())), "the directions are not there");
        title.press(Press::Accept);
        assert!(!title.take_key(KeyId::of_pad(PadButton::Menu).expect("a button")) && title.waits());
        assert!(title.take_key(KeyId::of_pad(PadButton::RightTrigger).expect("a button")));
        assert_eq!(title.settings.pad.of(Action::Look), KeyId::of_pad(PadButton::A).expect("a button"));
        assert_eq!(title.settings.keys, Keys::default());
        title.press(Press::Up);
        title.press(Press::Up);
        assert!(title.press(Press::Accept), "the one before the last sets them back");
        assert_eq!(title.settings.pad, Keys::pad());
    }

    #[test]
    fn the_words_of_the_title_go_from_grey_to_yellow() {
        let mut title = title();
        assert_eq!(title.pulse(), [192, 210, 210]);
        title.pulse = 35;
        assert_eq!(title.pulse(), [192, 192, 64]);
    }

    #[test]
    fn a_face_opens_rests_and_closes() {
        let mut title = main_menu();
        title.faces[3].turn = 1;
        (0..16).for_each(|_| title.move_faces());
        assert_eq!((title.faces()[3], title.faces[3].rest > 0.0), (Some(6), true));
        assert_eq!((title.faces()[0], title.faces()[7]), (None, None));
    }
}
