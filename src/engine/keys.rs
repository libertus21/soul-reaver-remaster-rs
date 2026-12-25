//! The keys, mouse buttons and buttons of a pad that move Raziel, as the player
//! chose them (`docs/notes/menus.md` §7).

use winit::event::MouseButton;
use winit::keyboard::{Key, NamedKey};

use crate::engine::input::InputButton;
use crate::engine::pad::PadButton;

/// A key, a button of the mouse or one of a pad. The keys have the number they
/// have in the original's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyId(u8);

const FUNCTIONS: u8 = 62;
/// The first button of a pad.
const PAD: u8 = 95;
const NAMES: [&str; 111] = [
    "Left", "Right", "Up", "Down", "Space", "Tab", "Enter", "Esc", "Shift", "Ctrl", "Alt", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
    "Num 0", "Num 1", "Num 2", "Num 3", "Num 4", "Num 5", "Num 6", "Num 7", "Num 8", "Num 9", "Num +", "Num -", "Num *", "Num /", "Num .",
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    "-", "+", "[", "]", "/", "\\", ",", ".", "~", ":", "'", "PgUp", "PgDn", "Home", "End", "Del", "Ins", "Backspace",
    "Mouse L", "Mouse R", "Mouse M",
    "joy-a", "joy-b", "joy-x", "joy-y", "joy-lb", "joy-rb", "joy-lt", "joy-rt", "joy-view",
    "joy-menu", "joy-lstick", "joy-rstick", "joy-dpad-up", "joy-dpad-down", "joy-dpad-left", "joy-dpad-right",
];
/// The first of the pad that the game keeps for itself, and all after it.
const PAD_KEPT: u8 = PAD + 9;

impl KeyId {
    pub const ESCAPE: Self = Self(7);

    /// The one with that name.
    fn named(name: &str) -> Option<Self> {
        NAMES.iter().position(|known| *known == name).map(|at| Self(at as u8))
    }

    /// A key as it is without Shift and the like. `pad` for the block of numbers.
    pub fn of(key: &Key, pad: bool) -> Option<Self> {
        let name = match key {
            Key::Character(text) => {
                let letter = text.chars().next().filter(|_| text.chars().count() == 1)?.to_ascii_uppercase();
                let name = match letter {
                    '=' => "+".to_string(),
                    '`' => "~".to_string(),
                    ';' => ":".to_string(),
                    letter => letter.to_string(),
                };
                if pad { format!("Num {name}") } else { name }
            }
            Key::Named(key) => match key {
                NamedKey::ArrowLeft => "Left",
                NamedKey::ArrowRight => "Right",
                NamedKey::ArrowUp => "Up",
                NamedKey::ArrowDown => "Down",
                NamedKey::Space => "Space",
                NamedKey::Tab => "Tab",
                NamedKey::Enter => "Enter",
                NamedKey::Escape => "Esc",
                NamedKey::Shift => "Shift",
                NamedKey::Control => "Ctrl",
                NamedKey::Alt => "Alt",
                NamedKey::PageUp => "PgUp",
                NamedKey::PageDown => "PgDn",
                NamedKey::Home => "Home",
                NamedKey::End => "End",
                NamedKey::Delete => "Del",
                NamedKey::Insert => "Ins",
                NamedKey::Backspace => "Backspace",
                NamedKey::F1 => "F1",
                NamedKey::F2 => "F2",
                NamedKey::F3 => "F3",
                NamedKey::F4 => "F4",
                NamedKey::F5 => "F5",
                NamedKey::F6 => "F6",
                NamedKey::F7 => "F7",
                NamedKey::F8 => "F8",
                NamedKey::F9 => "F9",
                NamedKey::F10 => "F10",
                NamedKey::F11 => "F11",
                NamedKey::F12 => "F12",
                _ => return None,
            }
            .to_string(),
            _ => return None,
        };
        Self::named(&name)
    }

    pub fn of_mouse(button: MouseButton) -> Option<Self> {
        Self::named(match button {
            MouseButton::Left => "Mouse L",
            MouseButton::Right => "Mouse R",
            MouseButton::Middle => "Mouse M",
            _ => return None,
        })
    }

    pub fn of_pad(button: PadButton) -> Option<Self> {
        Self::named(match button {
            PadButton::A => "joy-a",
            PadButton::B => "joy-b",
            PadButton::X => "joy-x",
            PadButton::Y => "joy-y",
            PadButton::LeftBumper => "joy-lb",
            PadButton::RightBumper => "joy-rb",
            PadButton::LeftTrigger => "joy-lt",
            PadButton::RightTrigger => "joy-rt",
            PadButton::View => "joy-view",
            PadButton::Menu => "joy-menu",
            PadButton::LeftStick => "joy-lstick",
            PadButton::RightStick => "joy-rstick",
            PadButton::Up => "joy-dpad-up",
            PadButton::Down => "joy-dpad-down",
            PadButton::Left => "joy-dpad-left",
            PadButton::Right => "joy-dpad-right",
        })
    }

    pub fn name(self) -> &'static str {
        NAMES[self.0 as usize]
    }

    fn is_pad(self) -> bool {
        self.0 >= PAD
    }

    /// How a text has it: `[E]`, or `<joy-a>`, which the letters show as the
    /// button.
    pub fn label(self) -> String {
        if self.is_pad() { format!("<{}>", self.name()) } else { format!("[{}]", self.name()) }
    }

    /// Whether an action can have it: Enter, Esc and the F keys are the game's,
    /// and so are the cross, the sticks and the menu button.
    fn free(self) -> bool {
        self.0 < PAD_KEPT && !matches!(self.0, 6 | 7) && !(FUNCTIONS..FUNCTIONS + 12).contains(&self.0)
    }
}

/// What a key does. The numbers are the original's; the texts of the advice use
/// them too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Action {
    Forward,
    Left,
    Back,
    Right,
    Jump,
    Act,
    Devour,
    Aim,
    Map,
    Crouch,
    Look,
    Sneak,
    Glyphs,
}

pub const ACTIONS: [Action; 13] = [
    Action::Forward,
    Action::Left,
    Action::Back,
    Action::Right,
    Action::Jump,
    Action::Act,
    Action::Devour,
    Action::Aim,
    Action::Map,
    Action::Crouch,
    Action::Look,
    Action::Sneak,
    Action::Glyphs,
];

impl Action {
    /// `None` for what the engine cannot do yet. The menu of the glyphs is not
    /// there: its key shifts realm, which is one of them.
    pub fn button(self) -> Option<InputButton> {
        Some(match self {
            Self::Forward => InputButton::Forward,
            Self::Left => InputButton::Left,
            Self::Back => InputButton::Back,
            Self::Right => InputButton::Right,
            Self::Jump => InputButton::Jump,
            Self::Act => InputButton::Action,
            Self::Devour => InputButton::Devour,
            Self::Aim => InputButton::Throw,
            Self::Crouch => InputButton::Crouch,
            Self::Glyphs => InputButton::Glyphs,
            Self::Sneak => InputButton::Sneak,
            Self::Look => InputButton::Look,
            Self::Map => return None,
        })
    }
}

/// The key of each action. No key is for two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keys([KeyId; 13]);

impl Default for Keys {
    /// The original's own.
    fn default() -> Self {
        let names = ["W", "A", "S", "D", "Space", "Mouse L", "E", "Q", "C", "Ctrl", "Mouse R", "Shift", "Tab"];
        Self(names.map(|name| KeyId::named(name).unwrap_or(KeyId::ESCAPE)))
    }
}

impl Keys {
    /// The buttons of the pad, as the original has them.
    pub fn pad() -> Self {
        let names = [
            "joy-dpad-up", "joy-dpad-left", "joy-dpad-down", "joy-dpad-right", "joy-a", "joy-x", "joy-b", "joy-y", "joy-lb", "joy-lt",
            "joy-rt", "joy-rb", "joy-view",
        ];
        Self(names.map(|name| KeyId::named(name).unwrap_or(KeyId::ESCAPE)))
    }

    /// Whether they are the pad's.
    fn is_pad(&self) -> bool {
        self.0[0].is_pad()
    }

    pub fn of(&self, action: Action) -> KeyId {
        self.0[action as usize]
    }

    /// What `key` does, if the engine can do it.
    pub fn button(&self, key: KeyId) -> Option<InputButton> {
        ACTIONS.into_iter().find(|action| self.of(*action) == key)?.button()
    }

    /// Give a key to an action. The one that had it takes the old key.
    /// Returns whether it can be given.
    pub fn assign(&mut self, action: Action, key: KeyId) -> bool {
        if !key.free() || key.is_pad() != self.is_pad() {
            return false;
        }
        let old = std::mem::replace(&mut self.0[action as usize], key);
        for other in ACTIONS.into_iter().filter(|other| *other != action) {
            if self.of(other) == key {
                self.0[other as usize] = old;
            }
        }
        true
    }

    /// A line of the options' file: the number of the action and its key.
    pub fn read(&mut self, action: &str, key: &str) {
        let action = action.parse().ok().and_then(|number: usize| ACTIONS.get(number));
        if let (Some(action), Some(key)) = (action, KeyId::named(key)) {
            self.assign(*action, key);
        }
    }

    /// The lines of [`Self::read`], which begin with `name`.
    pub fn text(&self, name: &str) -> String {
        ACTIONS.iter().map(|action| format!("{name}_{}={}\n", *action as u8, self.of(*action).name())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_has_its_name_in_the_original() {
        let letter = |text: &str, pad: bool| KeyId::of(&Key::Character(text.into()), pad).map(KeyId::name);
        assert_eq!((letter("w", false), letter("7", true), letter("7", false)), (Some("W"), Some("Num 7"), Some("7")));
        assert_eq!((letter("=", false), letter("ñ", false)), (Some("+"), None));
        let known = |name: &str| KeyId::named(name).expect("a key").0;
        assert_eq!((known("0"), known("A"), known("Num 0"), known("F1"), known("Backspace")), (11, 21, 47, FUNCTIONS, 91));
        assert_eq!(KeyId::of(&Key::Named(NamedKey::Escape), false), Some(KeyId::ESCAPE));
    }

    #[test]
    fn the_pad_has_its_own_and_keeps_the_cross() {
        let mut pad = Keys::pad();
        let id = |button| KeyId::of_pad(button).expect("a button");
        assert_eq!(pad.button(id(PadButton::X)), Some(InputButton::Action));
        assert_eq!((pad.button(id(PadButton::Up)), pad.button(id(PadButton::LeftBumper))), (Some(InputButton::Forward), None));
        assert!(pad.assign(Action::Jump, id(PadButton::B)));
        assert_eq!((pad.of(Action::Devour).label(), pad.of(Action::Jump).label()), ("<joy-a>".to_string(), "<joy-b>".to_string()));
        for kept in [PadButton::Menu, PadButton::LeftStick, PadButton::RightStick, PadButton::Up, PadButton::Right] {
            assert!(!pad.assign(Action::Jump, id(kept)), "{kept:?}");
        }
        assert!(pad.assign(Action::Jump, id(PadButton::View)));
        let key = KeyId::named("E").expect("a key");
        assert_eq!(key.label(), "[E]");
        assert!(!pad.assign(Action::Jump, key) && !Keys::default().assign(Action::Jump, id(PadButton::A)));
    }

    #[test]
    fn no_key_is_for_two_actions_and_some_are_for_none() {
        let mut keys = Keys::default();
        let named = |name: &str| KeyId::named(name).expect("a key");
        assert_eq!(keys.button(named("Mouse L")), Some(InputButton::Action));
        assert_eq!((keys.button(named("Shift")), keys.button(named("C"))), (Some(InputButton::Sneak), None), "there is no map yet");
        assert!(keys.assign(Action::Jump, named("E")));
        assert_eq!((keys.of(Action::Jump).name(), keys.of(Action::Devour).name()), ("E", "Space"));
        assert!(!keys.assign(Action::Jump, KeyId::ESCAPE) && !keys.assign(Action::Jump, named("F5")));
        assert!(keys.assign(Action::Forward, named("Up")));
        assert_eq!(keys.button(named("W")), None);

        let mut back = Keys::default();
        for line in keys.text("key").lines() {
            let (action, key) = line.strip_prefix("key_").and_then(|line| line.split_once('=')).expect("a line");
            back.read(action, key);
        }
        assert_eq!(back, keys);
        back.read("99", "W");
        back.read("1", "nothing");
        assert_eq!(back, keys);
    }
}
