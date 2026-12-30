//! The pad (`docs/notes/pad.md`): what is pressed on it and where its sticks
//! are, as the original reads them through XInput.

/// Pads that Windows tells apart.
const PADS: u32 = 4;
/// Polls until one that was not there is looked for again: it takes long.
const PATIENCE: u32 = 60;
/// A trigger counts as pressed over this.
const TRIGGER: u8 = 0x1E;
/// The middle of a stick that counts as nothing, in tenths of its half.
const DEAD_TENTHS: i32 = 3;
/// A direction of the stick in the menus begins here.
const TILTED: i16 = 0x38;

/// A button of the pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PadButton {
    Up,
    Down,
    Left,
    Right,
    Menu,
    View,
    LeftStick,
    RightStick,
    LeftBumper,
    RightBumper,
    LeftTrigger,
    RightTrigger,
    A,
    B,
    X,
    Y,
}

/// In the order of the bits that Windows gives; the triggers have none.
const BUTTONS: [PadButton; 16] = [
    PadButton::Up,
    PadButton::Down,
    PadButton::Left,
    PadButton::Right,
    PadButton::Menu,
    PadButton::View,
    PadButton::LeftStick,
    PadButton::RightStick,
    PadButton::LeftBumper,
    PadButton::RightBumper,
    PadButton::LeftTrigger,
    PadButton::RightTrigger,
    PadButton::A,
    PadButton::B,
    PadButton::X,
    PadButton::Y,
];

/// What Windows says about a pad.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Raw {
    packet: u32,
    buttons: u16,
    triggers: [u8; 2],
    /// Across and up, of the left stick and of the right one.
    sticks: [[i16; 2]; 2],
}

/// A pad at one moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    pressed: u16,
    /// Right and forward, up to `0x80`.
    pub left: [i16; 2],
    /// Right and up.
    pub right: [i16; 2],
}

impl State {
    fn of(raw: &Raw) -> Self {
        let mut pressed = raw.buttons & !0x0C00;
        for (side, _) in raw.triggers.iter().enumerate().filter(|(_, pull)| **pull > TRIGGER) {
            pressed |= 0x0400 << side;
        }
        let [left, right] = raw.sticks.map(|stick| stick.map(axis));
        // The original's own way to turn it round: up is a full 0x80.
        let forward = if left[1] == 0 { 0 } else { left[1] + 1 };
        Self { pressed, left: [left[0], forward], right }
    }

    fn is_still(&self) -> bool {
        *self == Self::default()
    }

    /// Up and down, for a menu.
    pub fn up_and_down(&self) -> [bool; 2] {
        [0, 1].map(|bit| self.directions() >> bit & 1 != 0)
    }

    /// The buttons, and the left stick as if it were the cross.
    fn directions(&self) -> u16 {
        let [across, up] = self.left;
        let far = [up >= TILTED, up <= -TILTED, across <= -TILTED, across >= TILTED];
        far.iter().enumerate().fold(self.pressed, |all, (bit, far)| all | u16::from(*far) << bit)
    }
}

/// An axis from Windows' 16 bits to `-0x80..=0x7F`, without its dead middle.
fn axis(raw: i16) -> i16 {
    let value = ((f32::from(raw >> 8) * 1.1) as i32).clamp(-0x80, 0x7F);
    let end = if value < 0 { 0x80 } else { 0x7F };
    let dead = end / 2 * DEAD_TENTHS / 10;
    if value.abs() <= dead {
        return 0;
    }
    ((value.abs() - dead) * end / (end - dead) * value.signum()) as i16
}

/// How far the right stick turns the camera in 1/30 s, across and down, with a
/// sensitivity from 1 to 10.
pub fn camera_turn(right: [i16; 2], sensitivity: u8) -> [f32; 2] {
    let pushed = right.map(|axis| (i32::from(axis) * 2 * i32::from(sensitivity) / 10) as f32 / 128.0);
    [(pushed[0] * 2.0).clamp(-8.0, 8.0) * 32.0, pushed[1].clamp(-4.0, 4.0) * -16.0]
}

/// The same while he looks around by hand.
pub fn look_turn(right: [i16; 2], sensitivity: u8) -> [f32; 2] {
    let pushed = right.map(|axis| (i32::from(axis) * 2 * i32::from(sensitivity) / 10) as f32);
    [pushed[0] / 3.0, pushed[1] / -4.0]
}

/// The pad that the player holds: the last one that was touched.
#[derive(Debug, Default)]
pub struct Pad {
    used: u32,
    /// Polls left until each one is looked for again.
    away: [u32; PADS as usize],
    now: State,
    before: State,
    /// How hard its motors turn.
    shaken: [u16; 2],
}

impl Pad {
    /// Look at the pads.
    pub fn poll(&mut self) {
        let mut seen = [None; PADS as usize];
        for (number, seen) in (0..PADS).zip(&mut seen) {
            let away = &mut self.away[number as usize];
            if *away > 0 {
                *away -= 1;
                continue;
            }
            *seen = windows_pad(number).map(|raw| State::of(&raw));
            if seen.is_none() {
                *away = PATIENCE;
            }
        }
        self.follow(seen);
    }

    /// Nobody plays: everything is let go.
    pub fn rest(&mut self) {
        self.follow([None; PADS as usize]);
    }

    fn follow(&mut self, seen: [Option<State>; PADS as usize]) {
        self.before = self.now;
        if let Some(touched) = seen.iter().position(|state| state.is_some_and(|state| !state.is_still())) {
            if self.used != touched as u32 {
                self.shake([0; 2]);
            }
            self.used = touched as u32;
        }
        self.now = seen[self.used as usize].unwrap_or_default();
    }

    /// Turn the big and the small motor of the one that plays, of `0xFFFF`.
    pub fn shake(&mut self, motors: [u16; 2]) {
        if motors != self.shaken {
            self.shaken = motors;
            shake_windows_pad(self.used, motors);
        }
    }

    /// Whether something of it is pressed or tilted.
    pub fn is_used(&self) -> bool {
        !self.now.is_still()
    }

    pub fn state(&self) -> State {
        self.now
    }

    /// The buttons that went down or up since the last time.
    pub fn changes(&self) -> impl Iterator<Item = (PadButton, bool)> + use<> {
        changes(self.before.pressed, self.now.pressed)
    }

    /// What went down for a menu, where the left stick is the cross too.
    pub fn menu_presses(&self) -> impl Iterator<Item = PadButton> + use<> {
        changes(self.before.directions(), self.now.directions()).filter(|change| change.1).map(|change| change.0)
    }
}

/// Nothing stops the motors when the game ends.
impl Drop for Pad {
    fn drop(&mut self) {
        self.shake([0; 2]);
    }
}

fn changes(before: u16, now: u16) -> impl Iterator<Item = (PadButton, bool)> {
    let changed = before ^ now;
    BUTTONS.into_iter().enumerate().filter(move |(bit, _)| changed >> bit & 1 != 0).map(move |(bit, button)| (button, now >> bit & 1 != 0))
}

/// The state of a pad, or `None` when it is not there.
#[cfg(windows)]
fn windows_pad(number: u32) -> Option<Raw> {
    #[link(name = "xinput9_1_0", kind = "raw-dylib")]
    unsafe extern "system" {
        fn XInputGetState(number: u32, state: *mut Raw) -> u32;
    }
    let mut raw = Raw::default();
    // SAFETY: `Raw` has the layout of `XINPUT_STATE` and outlives the call.
    (unsafe { XInputGetState(number, &mut raw) } == 0).then_some(raw)
}

#[cfg(windows)]
fn shake_windows_pad(number: u32, mut motors: [u16; 2]) {
    #[link(name = "xinput9_1_0", kind = "raw-dylib")]
    unsafe extern "system" {
        fn XInputSetState(number: u32, motors: *mut [u16; 2]) -> u32;
    }
    // SAFETY: two words are the layout of `XINPUT_VIBRATION`, and they outlive
    // the call. A pad that is not there only gives an error.
    unsafe { XInputSetState(number, &mut motors) };
}

#[cfg(not(windows))]
fn shake_windows_pad(_: u32, _: [u16; 2]) {}

#[cfg(not(windows))]
fn windows_pad(_: u32) -> Option<Raw> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stick_has_a_dead_middle_and_ends_before_its_edge() {
        assert_eq!((axis(0), axis(4000), axis(-4400)), (0, 0, 0));
        assert_eq!((axis(i16::MAX), axis(i16::MIN), axis(30_000)), (0x7F, -0x80, 0x7F));
        assert!((1..10).contains(&axis(5000)), "{}", axis(5000));
        let up = State::of(&Raw { sticks: [[0, i16::MAX], [0, i16::MAX]], ..Raw::default() });
        assert_eq!((up.left, up.right), ([0, 0x80], [0, 0x7F]));
        let down = State::of(&Raw { sticks: [[0, i16::MIN]; 2], ..Raw::default() });
        assert_eq!((down.left, down.right), ([0, -0x7F], [0, -0x80]));
        assert_eq!(std::mem::size_of::<Raw>(), 16);
    }

    #[test]
    fn buttons_and_triggers_change_once_and_the_last_pad_touched_is_the_one() {
        let state = |buttons, trigger, across| Some(State::of(&Raw { buttons, triggers: [trigger, 0], sticks: [[across, 0], [0; 2]], ..Raw::default() }));
        let mut pad = Pad::default();
        pad.follow([state(0, 0x1E, 0), state(0x1000, 0x1F, 0), None, None]);
        assert_eq!(pad.changes().collect::<Vec<_>>(), [(PadButton::LeftTrigger, true), (PadButton::A, true)]);
        pad.follow([state(0, 0, 0), state(0, 0x1F, 30_000), None, None]);
        assert_eq!(pad.changes().collect::<Vec<_>>(), [(PadButton::A, false)]);
        assert_eq!(pad.menu_presses().collect::<Vec<_>>(), [PadButton::Right]);
        pad.rest();
        assert_eq!(pad.changes().collect::<Vec<_>>(), [(PadButton::LeftTrigger, false)]);
        assert_eq!((pad.state(), pad.menu_presses().count()), (State::default(), 0));
    }

    #[test]
    fn the_right_stick_turns_the_camera_by_the_sensitivity() {
        let [across, down] = camera_turn([0x7F, 0x7F], 5);
        assert!((across - 63.5).abs() < 0.1 && (down + 15.9).abs() < 0.1, "{across} {down}");
        assert_eq!(camera_turn([0x7F, 0], 10)[0], 127.0);
        assert_eq!(camera_turn([0, 0], 10), [0.0, -0.0]);
    }
}
