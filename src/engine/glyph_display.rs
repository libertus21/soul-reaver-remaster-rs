//! The ring of the glyphs and their energy on the screen
//! (`docs/notes/glyphs.md` §5).

use crate::engine::frame::FrameState;
use crate::engine::glyphs::{self, Ring};
use crate::object;

/// The object whose data has the size and the colours.
pub const OBJECT: &str = "glphicon";
const TUNING: usize = 0x1C;
const COLOURS: usize = 0x1C;

/// Angles go 4096 to a turn. The chosen one is here, nearest to the eye.
const FRONT: i64 = 0xC00;
const APART: i64 = 0x249;
const ONE: i64 = 0x1000;
/// How far to each side it goes, and what part of that up and down.
const RADIUS: i64 = 150;
const FLAT: i64 = 8;
/// The size of one at the back, of `0x1000`.
const SMALLEST: i64 = 0x600;
/// What the ring loses in a frame as it closes.
const CLOSES: i64 = 0x200;
/// The ring's middle: this high over his feet, and in these lines of the screen.
pub const OVER: i32 = 0x1C0;
const LINES: [f32; 2] = [72.0, 168.0];

/// The energy from the left side: out of sight, and in its place. It goes at
/// most so far in a frame.
const AWAY: i32 = -0x40;
const THERE: i32 = 0x18;
const FASTEST: i32 = 12;
/// How many frames it stays when he takes some.
const STAYS: u32 = 30;
/// The compass comes back by this much of 255 in a frame.
const COMES: f32 = 16.0 / 255.0;

/// A dark one: he has it, but cannot use it.
const DARK: [[u8; 3]; 4] = [[0x20; 3]; 4];
/// The colours of a power that he does not have.
const MISSING: usize = 7;
/// The two sheets of the pictures, and where each power is in them.
const SHEETS: [&str; 2] = ["TEX/34002.DDS", "TEX/34003.DDS"];
const PICTURES: [(usize, [f32; 2]); 7] =
    [(1, [127.0, 127.0]), (0, [127.0, 0.0]), (1, [0.0, 0.0]), (0, [0.0, 127.0]), (1, [127.0, 0.0]), (1, [0.0, 127.0]), (0, [0.0, 0.0])];

/// Light over the whole picture while the ring grows: a grey of 255 at its
/// start, which counts twice.
const SHEET: i64 = 0x18;
const SHEET_PARTS: i64 = 4;

/// What the game's data says of the ring: how big one is, how much it grows for
/// each part that the sheet loses, and the colours in the corners of each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skin {
    size: i64,
    clears: i64,
    colours: [[[u8; 3]; 4]; 8],
}

impl Default for Skin {
    fn default() -> Self {
        Self { size: 31, clears: 170, colours: [[[0x80; 3]; 4]; 8] }
    }
}

impl Skin {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let (data, _) = object::object_view(bytes)?;
        let block = u32::from_le_bytes(data.get(TUNING..TUNING + 4)?.try_into().ok()?) as usize;
        let number = |at: usize| Some(i64::from(i16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?)));
        let (size, clears) = (number(block)?, number(block + 2)?.max(1));
        let table = data.get(block + COLOURS..block + COLOURS + 8 * 16)?;
        let colours = std::array::from_fn(|power| {
            std::array::from_fn(|corner| std::array::from_fn(|part| table[16 * power + 4 * corner + part]))
        });
        Some(Self { size, clears, colours })
    }
}

/// One power on the screen: its middle from that of the ring and half its size, in
/// lines, and its picture. Without one it is a round light.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Icon {
    pub at: [f32; 2],
    pub half: f32,
    pub picture: Option<(&'static str, [f32; 2])>,
    /// Upper left, upper right, lower left and lower right.
    pub colours: [[u8; 3]; 4],
}

/// Whether he has a power, and whether he can use it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Has {
    pub it: bool,
    pub ready: bool,
}

fn icons(ring: &Ring, grown: i64, skin: &Skin, has: [Has; 7]) -> Vec<Icon> {
    let scale = grown * grown / ONE;
    let radius = scale * RADIUS / ONE;
    (0..7usize)
        .map(|power| {
            let angle = (ring.turn + FRONT - power as i64 * APART).rem_euclid(ONE);
            let off = (angle - FRONT).rem_euclid(ONE);
            let size = (2 * (ONE / 2 - off.min(ONE - off))).max(SMALLEST);
            let half = skin.size * size * scale >> 25;
            let (sine, cosine) = (angle as f32 / ONE as f32 * std::f32::consts::TAU).sin_cos();
            let at = [cosine * radius as f32, -sine * radius as f32 / FLAT as f32];
            let has = has[power];
            if !has.it {
                return Icon { at, half: (half / 2) as f32, picture: None, colours: skin.colours[MISSING] };
            }
            let (sheet, from) = PICTURES[power];
            let colours = if has.ready { skin.colours[power] } else { DARK };
            Icon { at, half: half as f32, picture: Some((SHEETS[sheet], from)), colours }
        })
        .collect()
}

/// How much light the sheet adds to the picture; 1 is white. A ring that has not
/// grown yet is not drawn.
fn sheet(grown: i64, skin: &Skin) -> f32 {
    if grown == 0 {
        return 0.0;
    }
    ((SHEET - grown / skin.clears) / SHEET_PARTS).max(0) as f32 * 2.0 / 255.0
}

/// The energy: how far from the left side it is, and what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counter {
    pub left: i32,
    pub text: String,
    pub full: bool,
}

/// The ring and the energy as they come and go.
#[derive(Debug, Clone)]
pub struct GlyphDisplay {
    ring: Option<Ring>,
    open: bool,
    grown: i64,
    left: i32,
    stays: u32,
    /// The last time he took energy.
    took: Option<u64>,
    compass: f32,
}

impl Default for GlyphDisplay {
    fn default() -> Self {
        Self { ring: None, open: false, grown: 0, left: AWAY, stays: 0, took: None, compass: 1.0 }
    }
}

impl GlyphDisplay {
    /// One frame of the game, 30 in a second.
    pub fn tick(&mut self, ring: Option<&Ring>, took: Option<u64>) {
        self.open = ring.is_some();
        if let Some(ring) = ring {
            (self.ring, self.grown, self.stays) = (Some(*ring), ring.grown, 0);
        } else {
            self.grown = (self.grown - CLOSES).max(0);
            self.ring = self.ring.filter(|_| self.grown > 0);
        }
        if took.is_some() && took != self.took {
            (self.left, self.stays) = (THERE, STAYS);
        } else if self.stays > 0 {
            self.stays -= 1;
        } else {
            self.slide(if self.open { THERE } else { AWAY });
        }
        self.took = took;
        self.compass = match (self.stays, self.left) {
            (1.., _) => 0.0,
            (_, AWAY) => 1.0,
            _ => (self.compass + COMES).min(1.0),
        };
    }

    /// The same while the game waits under its menu: the energy comes in beside the health.
    pub fn tick_pause(&mut self) {
        self.slide(THERE);
    }

    fn slide(&mut self, to: i32) {
        let step = ((to - self.left) >> 1).clamp(-FASTEST, FASTEST);
        self.left = if step == 0 { to } else { self.left + step };
    }

    /// How much of the compass shows. It makes room for them.
    pub fn compass(&self) -> f32 {
        if self.open { 0.0 } else { self.compass }
    }

    pub fn icons(&self, frame: &FrameState, skin: &Skin) -> Vec<Icon> {
        let has = std::array::from_fn(|power| Has { it: frame.has_power(power + 1), ready: frame.is_ready(power + 1) });
        // It turns with the ticks, not only with the frames.
        let ring = frame.ring().or(self.ring.as_ref());
        ring.map_or(Vec::new(), |ring| icons(ring, frame.ring().map_or(self.grown, |ring| ring.grown), skin, has))
    }

    /// The light over the picture, while the ring is there.
    pub fn sheet(&self, frame: &FrameState, skin: &Skin) -> f32 {
        let grown = frame.ring().map(|ring| ring.grown).or(self.ring.map(|_| self.grown));
        grown.map_or(0.0, |grown| sheet(grown, skin))
    }

    pub fn counter(&self, frame: &FrameState) -> Option<Counter> {
        let energy = frame.energy();
        let cost = self.ring.map(|ring| format!("{}/", glyphs::cost(ring.slot))).unwrap_or_default();
        (self.left > AWAY).then(|| Counter { left: self.left, text: format!("{cost}{}", energy.now), full: energy.now >= energy.most })
    }
}

/// The middle of the ring for a place in the window, from -1 to 1: in lines
/// from the middle of the window and from its top.
pub fn middle([x, y]: [f32; 2], wide: f32) -> [f32; 2] {
    [x * wide / 2.0, (120.0 - y * 120.0).clamp(LINES[0], LINES[1])]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_one_is_in_front_and_the_biggest() {
        let mut has = [Has { it: true, ready: true }; 7];
        (has[0].it, has[1].ready) = (false, false);
        let ring = Ring::open();
        let shown = icons(&ring, ONE, &Skin::default(), has);
        let front = shown[glyphs::SHIFT - 1];
        assert!(front.at[0].abs() < 0.1 && (front.at[1] - 18.75).abs() < 0.1, "{front:?}");
        assert_eq!(front.half, 15.0);
        assert!(shown[..6].iter().all(|icon| icon.half < 15.0 && icon.at[1] < front.at[1]));
        assert_eq!((shown[0].picture, shown[1].colours, shown[2].colours), (None, DARK, [[0x80; 3]; 4]));
        assert!(icons(&ring, 0, &Skin::default(), has).iter().all(|icon| icon.half == 0.0));
    }

    #[test]
    fn the_sheet_is_gone_when_the_ring_is_whole() {
        let greys = [0, 0x200, 0x400, 0x800, 0xC00, ONE].map(|grown| (sheet(grown, &Skin::default()) * 255.0 / 2.0).round() as i32);
        assert_eq!(greys, [0, 5, 4, 3, 1, 0]);
    }

    #[test]
    fn it_opens_and_closes_and_the_compass_makes_room() {
        let mut shown = GlyphDisplay::default();
        let mut ring = Ring::open();
        (0..16).for_each(|_| ring.tick());
        (0..12).for_each(|_| shown.tick(Some(&ring), None));
        assert_eq!((shown.left, shown.compass()), (THERE, 0.0));
        shown.tick(None, None);
        assert!(shown.ring.is_some() && shown.compass() == 1.0);
        (0..12).for_each(|_| shown.tick(None, None));
        assert_eq!((shown.left, shown.ring), (AWAY, None));
    }

    #[test]
    fn a_pause_shows_the_energy_and_its_end_takes_it_away() {
        let mut shown = GlyphDisplay::default();
        shown.tick_pause();
        assert_eq!(shown.left, AWAY + FASTEST);
        (0..12).for_each(|_| shown.tick_pause());
        assert_eq!((shown.left, shown.ring), (THERE, None));
        (0..12).for_each(|_| shown.tick(None, None));
        assert_eq!((shown.left, shown.compass()), (AWAY, 1.0));
    }

    #[test]
    fn energy_that_he_takes_shows_for_a_second() {
        let mut shown = GlyphDisplay::default();
        shown.tick(None, Some(7));
        assert_eq!((shown.left, shown.compass()), (THERE, 0.0));
        (0..30).for_each(|_| shown.tick(None, Some(7)));
        assert_eq!(shown.left, THERE);
        shown.tick(None, Some(7));
        assert!(shown.left < THERE && shown.compass() > 0.0 && shown.compass() < 1.0);
    }

    #[test]
    fn the_ring_keeps_away_from_the_edges() {
        assert_eq!(middle([0.5, 1.0], 400.0), [100.0, 72.0]);
        assert_eq!(middle([0.0, -1.0], 400.0), [0.0, 168.0]);
    }
}
