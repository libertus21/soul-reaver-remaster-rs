//! The Soul Reaver on Raziel's arm (`docs/notes/soul-reaver.md`).

use crate::engine::glows::Shape;
use crate::engine::realm::Plane;
use crate::engine::rumble::{self, Shock};
use crate::engine::spells::{self, Bolt, Place, Ring};
use crate::engine::weapons;
use crate::object;

/// The ability bit that gives it, and what comes with it: its two first kinds.
pub const REAVER: u32 = 0x8;
pub const GIVES: u32 = REAVER | 0xC00;
/// Its kinds. Kind `n` is ability bit `9 + n`.
pub const SPECTRAL: u8 = 1;
pub const MATERIAL: u8 = 2;
pub const FIRE: u8 = 6;
const KINDS: usize = 8;

/// The object whose tuning has its colours, and the bone of his that it is on.
pub const OBJECT: &str = "sreavr";
pub const BONE: usize = 41;

/// What it adds to the number of a combo.
pub const COMBO: usize = 3;

/// It is whole after 32 ticks.
const WHOLE: i32 = 0x1000;
const GROWS: i32 = 0x80;

/// How long it is beside that, and how fast that changes: shorter while he stands
/// idle with it, and nothing of it on a wall or with something in his hand.
const LONG: i32 = 0x1000;
const RESTS: i32 = 0xAF0;
const LENGTHENS: i32 = 0x40;

/// He aims its bolt: how hard the pad shakes, from the first frame to the last
/// that it still rises in.
const SHAKES: [i32; 2] = [50, 110];
const SHAKE_FRAMES: i32 = 5;

/// How it winds, `0x1000` a turn: each 1/30 s this much and up to 31 more.
const TURNS: i32 = 0x100;
const TURNS_MORE: u32 = 0x1F;
pub const SWAY: f32 = 32.0;

/// Its three lights: his bone, how far along it, the parts, and half of the
/// width of the wide light and of the narrow one.
const LIGHTS: [(usize, f32, usize, [f32; 2]); 3] = [(BONE - 1, -128.0, 16, [30.0, 6.0]), (BONE - 2, -96.0, 16, [30.0, 6.0]), (BONE, -380.0, 4, [0.0, 18.0])];
/// The narrow light of the blade of the spectral realm.
const PALE: [u8; 3] = [0xD3, 0xFF, 0xFC];

/// The blade: how many squares, half of the first, and how much smaller each is.
const SQUARES: i32 = 39;
const HALF: i32 = 78;
const SMALLER: i32 = 2;

/// The ring that closes as it changes: its radius, from where on it is whole, and
/// its heights. They count from its own first bone, 344 down his [`BONE`].
const CHANGES: (f32, f32, [f32; 3]) = (320.0, 240.0, [-344.0, -184.0, -24.0]);
/// The one while he aims a bolt, and how often it comes.
const CHARGES: (f32, f32, [f32; 3]) = (360.0, 0.0, [-120.0, -72.0, -24.0]);
const CHARGE_TICKS: u32 = 30;

/// Where a bolt leaves it, up along his bone [`BONE`]: 400 from that same bone.
pub const LEAVES: i32 = 56;

/// The colours of each kind: the blade, and its narrow and its wide light.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Colours([[[u8; 3]; 3]; KINDS]);

impl Colours {
    /// From the data of [`OBJECT`].
    pub fn read(data: &[u8]) -> Option<Self> {
        let at = crate::engine::flames::word(data, 0x1C).filter(|at| *at != 0)?;
        let table = data.get(at..at.checked_add(4 * 3 * KINDS)?)?;
        Some(Self(std::array::from_fn(|kind| [0, 1, 2].map(|part| spells::colour(table, 4 * (kind + part * KINDS))))))
    }

    /// The colour of the blade of a kind.
    pub fn blade(&self, kind: u8) -> [u8; 3] {
        self.of(kind)[0]
    }

    fn of(&self, kind: u8) -> [[u8; 3]; 3] {
        self.0[usize::from(kind).clamp(1, KINDS) - 1]
    }
}

/// What his blows with it take: from a monster of the spectral realm, from one of
/// the material realm, and from any while it burns.
pub fn damage(kind: u8, spectral: bool) -> i64 {
    match (kind, spectral) {
        (FIRE, _) => 0x6000,
        (_, true) => 0x2000,
        (_, false) => 0x3000,
    }
}

/// The blade of [`OBJECT`] as it hangs from his bone [`BONE`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blade {
    /// What strikes: centre and radius.
    pub spheres: Vec<([i32; 3], i32)>,
    /// Its own bones.
    pub bones: Vec<[i32; 3]>,
}

impl Blade {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let model = object::parse_object(bytes).ok()?;
        let grip = weapons::grip(&model);
        let seen = |point: [i32; 3]| [0, 1, 2].map(|axis| point[axis] - grip[axis]);
        let bones: Vec<_> = (0..model.bones.len()).map(|bone| seen(object::bone_rest_position(&model, bone).unwrap_or_default())).collect();
        // The clips turn on those of its first bone.
        let spheres = object::spheres(bytes).into_iter().filter(|sphere| sphere.id == object::STRIKES && sphere.bone == 0);
        let spheres = spheres.map(|sphere| ([0, 1, 2].map(|axis| sphere.centre[axis] + bones[0][axis]), sphere.radius)).collect();
        Some(Self { spheres, bones })
    }
}

/// How it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reaver {
    kind: u8,
    out: bool,
    size: i32,
    long: i32,
    turn: i32,
    /// Ticks since it last changed.
    since: u32,
    /// Ticks that he has aimed a bolt.
    charge: Option<u32>,
    chance: u32,
}

/// What he does with the arm that it is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arm {
    /// He stands idle.
    Rests,
    /// He climbs, or has something in his hand.
    Busy,
    Free,
}

/// The natural kind for a realm.
fn natural(plane: Plane) -> u8 {
    if plane == Plane::Spectral { SPECTRAL } else { MATERIAL }
}

impl Reaver {
    pub fn new(plane: Plane) -> Self {
        Self { kind: natural(plane), out: false, size: 0, long: LONG, turn: 0, since: 0, charge: None, chance: 0 }
    }

    pub fn kind(&self) -> u8 {
        self.kind
    }

    pub fn out(&self) -> bool {
        self.out
    }

    /// It becomes another kind, or shows its ring again.
    pub fn turn_into(&mut self, kind: u8) {
        (self.kind, self.since) = (kind, 0);
    }

    /// He aims a bolt with it in this tick, or not.
    pub fn charge(&mut self, aims: bool) {
        self.charge = aims.then(|| self.charge.map_or(0, |ticks| ticks + 1));
    }

    /// The shake of the pad while he aims its bolt, once a frame.
    pub fn shake(&self) -> Option<Shock> {
        let ticks = self.charge.filter(|ticks| ticks.is_multiple_of(2))?;
        let [first, last] = SHAKES;
        Some(Shock::heavy(first.saturating_add_unsigned(ticks / 2).min(last), SHAKE_FRAMES * rumble::FRAME))
    }

    /// It grows longer or shorter with what he does.
    pub fn on(&mut self, arm: Arm) {
        let goal = match arm {
            Arm::Rests => RESTS,
            Arm::Busy => 0,
            Arm::Free => LONG,
        };
        self.long += (goal - self.long).clamp(-LENGTHENS, LENGTHENS);
    }

    /// Something of it can be seen.
    fn seen(&self) -> bool {
        self.out && self.long > 0
    }

    /// How much of its whole length it has, of `0x1000`.
    fn length(&self) -> i32 {
        self.size * self.long / LONG
    }

    /// One tick. `out` is whether it can be out, `wet` whether it is under water.
    pub fn tick(&mut self, out: bool, plane: Plane, wet: bool) {
        self.since = self.since.saturating_add(1);
        self.out = out;
        self.size = (self.size + if out { GROWS } else { -GROWS }).clamp(0, WHOLE);
        self.chance = self.chance.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        self.turn = (self.turn + (TURNS + (self.chance >> 16 & TURNS_MORE) as i32) / 2) & 0xFFF;
        let becomes = match (plane, self.kind) {
            (Plane::Spectral, kind) if out && kind != SPECTRAL => Some(SPECTRAL),
            (Plane::Material, SPECTRAL) if out => Some(MATERIAL),
            (_, FIRE) if wet => Some(MATERIAL),
            _ => None,
        };
        if let Some(kind) = becomes {
            self.turn_into(kind);
        }
    }

    /// Its light, with the bones of his body.
    pub fn shapes(&self, bones: &[Place], colours: &Colours, tick: u64) -> Vec<Shape> {
        let [blade, narrow, wide] = colours.of(self.kind);
        let closing = |(radius, fades, heights): (f32, f32, [f32; 3]), ticks: u32| {
            let ring = Ring::closing(BONE, radius, fades, heights, blade);
            let frames = ticks as f32 / 2.0;
            ring.lasts.filter(|lasts| frames < *lasts as f32).and_then(|_| ring.shape(bones, frames, tick / 2))
        };
        let charges = (0..self.charge.unwrap_or(0) / CHARGE_TICKS).filter_map(|part| closing(CHARGES, self.charge? % CHARGE_TICKS + part * CHARGE_TICKS));
        let mut shapes: Vec<_> = closing(CHANGES, self.since).into_iter().chain(charges.take(2)).collect();
        if !self.seen() {
            return shapes;
        }
        let (frame, way) = (tick / 2, if tick.is_multiple_of(2) { 0.5 } else { 1.0 });
        for (index, (bone, length, steps, [outer, inner])) in LIGHTS.into_iter().enumerate() {
            let on_blade = bone == BONE;
            let length = if on_blade { length * self.length() as f32 / WHOLE as f32 } else { length };
            let narrow = if on_blade && self.kind == SPECTRAL { PALE } else { narrow };
            let bolt = Bolt::winding(bone, length, steps, -self.turn, [(outer, wide), (inner, narrow)]);
            let chance = |frame: u64| (frame as u32).wrapping_mul(0x9E37_79B1).wrapping_add(index as u32 * 0x2_4C7B) >> 8;
            shapes.extend(bolt.shapes(bones, 0, way, [frame.saturating_sub(1), frame].map(chance)));
        }
        shapes
    }

    /// The squares of the blade: the middle, half of the side and the colour.
    pub fn squares(&self, bones: &[Place], colours: &Colours) -> Vec<([f32; 3], f32, [u8; 3])> {
        let Some(bone) = bones.get(BONE).filter(|_| self.seen()) else { return Vec::new() };
        let ([colour, ..], mut along) = (colours.of(self.kind), 0);
        let square = |index: i32| {
            let half = (HALF - SMALLER * index) * self.length() / WHOLE;
            // It winds less and less, and at his hand it begins in the middle.
            let mut wide = (SQUARES - index) as f32 / 40.0;
            if index < 7 {
                wide *= (index + 1) as f32 / 8.0;
            }
            let (sin, cos) = ((self.turn + TURNS * (index + 1)) as f32 / 4096.0 * std::f32::consts::TAU).sin_cos();
            let at = bone.point([cos * SWAY * wide, sin * SWAY * wide, along as f32]);
            along -= half / 4;
            (at, half as f32, colour)
        };
        (0..SQUARES).map(square).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bones() -> Vec<Place> {
        vec![Place { at: [0, 0, 500], turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] }; BONE + 1]
    }

    fn colours() -> Colours {
        Colours(std::array::from_fn(|kind| [[kind as u8 + 1; 3], [100; 3], [50; 3]]))
    }

    #[test]
    fn it_grows_from_his_hand_and_goes_at_once() {
        let mut one = Reaver::new(Plane::Material);
        one.tick(true, Plane::Material, false);
        let tip = |one: &Reaver| one.squares(&bones(), &colours()).last().map_or(500.0, |(at, ..)| at[2]);
        assert!(tip(&one) > 480.0);
        (0..40).for_each(|_| one.tick(true, Plane::Material, false));
        assert_eq!((one.size, one.squares(&bones(), &colours()).len()), (WHOLE, 39));
        assert!((100.0..140.0).contains(&tip(&one)), "{}", tip(&one));
        // Two lights on each of two bones of his arm in 16 parts, and one of 4.
        assert_eq!(one.shapes(&bones(), &colours(), 100).len(), 4 * 16 + 4);
        one.tick(false, Plane::Material, false);
        assert!(one.squares(&bones(), &colours()).is_empty() && one.shapes(&bones(), &colours(), 100).is_empty());
    }

    #[test]
    fn it_is_shorter_while_he_rests_and_gone_on_a_wall() {
        let mut one = Reaver::new(Plane::Material);
        (0..40).for_each(|_| one.tick(true, Plane::Material, false));
        let long = |one: &Reaver| one.squares(&bones(), &colours()).last().map(|(at, ..)| 500 - at[2] as i32);
        let whole = long(&one).expect("out");
        one.on(Arm::Rests);
        assert_eq!(one.length(), 0x1000 - 0x40);
        (0..60).for_each(|_| one.on(Arm::Rests));
        assert_eq!(one.length(), 0xAF0);
        assert!((60..75).contains(&(long(&one).expect("out") * 100 / whole)));
        (0..44).for_each(|_| one.on(Arm::Busy));
        assert!(long(&one).is_none() && one.shapes(&bones(), &colours(), 100).is_empty());
        (0..64).for_each(|_| one.on(Arm::Free));
        assert_eq!(long(&one), Some(whole));
    }

    #[test]
    fn the_pad_shakes_harder_and_harder_while_he_aims() {
        let mut one = Reaver::new(Plane::Material);
        assert_eq!(one.shake(), None);
        let shakes: Vec<_> = (0..140).map(|_| (one.charge(true), one.shake()).1).collect();
        let heavy = |strength| Some(Shock::heavy(strength, 5 * rumble::FRAME));
        assert_eq!([0, 1, 2, 120, 138].map(|at| shakes[at]), [heavy(50), None, heavy(51), heavy(110), heavy(110)]);
        one.charge(false);
        assert_eq!(one.shake(), None);
    }

    #[test]
    fn it_changes_with_the_realm_and_shows_a_ring() {
        let mut one = Reaver::new(Plane::Material);
        (0..50).for_each(|_| one.tick(true, Plane::Material, false));
        one.tick(true, Plane::Spectral, false);
        assert_eq!(one.kind(), SPECTRAL);
        assert!(matches!(one.shapes(&bones(), &colours(), 0)[0], Shape::Ring { colour: [0, 0, 0], .. }), "it comes out of the dark");
        (0..10).for_each(|_| one.tick(true, Plane::Spectral, false));
        assert!(matches!(one.shapes(&bones(), &colours(), 0)[0], Shape::Ring { colour: [1, 1, 1], radii: [240.0, 240.0, 240.0], .. }));
        one.tick(true, Plane::Material, false);
        assert_eq!(one.kind(), MATERIAL);
        one.turn_into(FIRE);
        one.tick(true, Plane::Material, false);
        assert_eq!(one.kind(), FIRE);
        one.tick(true, Plane::Material, true);
        assert_eq!(one.kind(), MATERIAL, "water puts it out");
    }

    #[test]
    fn rings_close_around_it_while_he_aims() {
        let mut one = Reaver::new(Plane::Material);
        (0..50).for_each(|_| one.tick(true, Plane::Material, false));
        let rings = |one: &Reaver| one.shapes(&bones(), &colours(), 0).iter().filter(|shape| matches!(shape, Shape::Ring { .. })).count();
        let mut seen = Vec::new();
        for _ in 0..90 {
            one.charge(true);
            seen.push(rings(&one));
        }
        assert_eq!([0, 29, 30, 59, 60, 73, 74].map(|at| seen[at]), [0, 0, 1, 1, 2, 2, 1]);
        one.charge(false);
        assert_eq!(rings(&one), 0);
    }

    #[test]
    fn its_colours_come_from_its_object() {
        let mut data = vec![0; 0x100];
        data[0x1C] = 0x40;
        data[0x40..0x44].copy_from_slice(&[1, 2, 3, 0]);
        data[0x40 + 4 * 8] = 4;
        data[0x40 + 4 * 16 + 4] = 5;
        let read = Colours::read(&data).expect("a table");
        assert_eq!((read.of(1), read.of(2)[2]), ([[1, 2, 3], [4, 0, 0], [0; 3]], [5, 0, 0]));
        assert_eq!(Colours::read(&[]), None);
    }
}
