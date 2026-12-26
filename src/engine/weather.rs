//! Snow and rain, and the fog that scripts set (`docs/notes/weather.md`).
//!
//! [`Air`] is what the scripts ask for and part of the simulation. [`Weather`]
//! is what falls: only the picture has it, so its chance does not touch the
//! determinism.

use std::collections::BTreeMap;

use crate::engine::glows::Shape;
use crate::engine::realm::{ONE, Plane, Realm};
use crate::engine::backend_wgpu::camera_axes;
use crate::engine::scene::{RenderScene, SceneTransform, Sprite};

/// How far a distance of the fog moves in a frame.
const FOG_STEP: i32 = 500;
/// The frames after which any fog is back.
const FOG_BACK: i32 = 0x1_0000 / FOG_STEP;

/// `[far, near]`, each only when a script set it, and the frames since the fog
/// began to go back.
type Fog = ([Option<i32>; 2], i32);

/// What the scripts of all units ask for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Air {
    /// How much falls, in percent. It may be more than 100.
    pub snow: i32,
    pub rain: i32,
    /// By the number of the unit.
    fogs: BTreeMap<i16, Fog>,
}

impl Air {
    pub fn set_fog(&mut self, unit: i16, near: bool, distance: i32) {
        let fog = self.fogs.entry(unit).or_default();
        fog.0[usize::from(near)] = Some(distance);
        fog.1 = 0;
    }

    /// One frame. The fog of a script stays in the spectral realm. In the
    /// material one, or when he shifts, it goes back to the unit's own.
    pub fn tick(&mut self, plane: Option<Plane>) {
        if plane != Some(Plane::Spectral) {
            self.fogs.retain(|_, fog| {
                fog.1 += 1;
                fog.1 < FOG_BACK
            });
        }
    }

    /// The fog of a unit that has `own`.
    pub fn fog(&self, unit: Option<i16>, own: [u16; 2]) -> [u16; 2] {
        let Some((set, frames)) = unit.and_then(|unit| self.fogs.get(&unit)) else { return own };
        let step = frames * FOG_STEP;
        [0, 1].map(|end| {
            let own = i32::from(own[end]);
            set[end].map_or(own, |set| own.clamp(set - step, set + step)).clamp(0, 0xFFFF) as u16
        })
    }
}

/// The camera: where it is, and its unit axes right, up and ahead.
#[derive(Debug, Clone, Copy)]
pub struct Eye {
    pub at: [f32; 3],
    pub axes: [[f32; 3]; 3],
    /// The picture, in pixels.
    pub size: [u32; 2],
}

impl Eye {
    /// The camera of a scene, in level units.
    pub fn of(scene: &RenderScene, size: [u32; 2]) -> Option<Self> {
        let axes = camera_axes(scene);
        // The three rows are 0 there, and each points along its axis.
        let mut at = [0.0; 3];
        for (axis, row) in axes.iter().zip([0, 1, 3]) {
            let [x, y, z, rest] = [0, 1, 2, 3].map(|column: usize| scene.camera.mvp[column][row]);
            let way = -rest / (x * x + y * y + z * z).sqrt();
            at = [0, 1, 2].map(|side| at[side] + axis[side] * way);
        }
        let SceneTransform { center, scale } = scene.transform;
        let at = [0, 1, 2].map(|side| at[side] / scale + center[side]);
        at.iter().all(|side| side.is_finite()).then_some(Self { at, axes, size })
    }
}

/// The depth of the box before the camera where all of it is.
const DEPTH: i32 = 0xFFF;
/// The width that the amounts are for.
const WIDTH: f32 = 512.0;
const DROP_LIFE: i32 = 20;
const DROP: [u8; 3] = [0x40; 3];
const FLAKE_LIFE: i32 = 150;
/// Half of the side of a flake.
const FLAKE: f32 = 5.0;
/// What the rain gains in a frame until all of it falls.
const RAIN_GAIN: i32 = 32;
/// More frames than these at once are not made up for.
const MOST_STEPS: u64 = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Falling {
    at: [i32; 3],
    was: [i32; 3],
    speed: [i32; 3],
    life: i32,
}

impl Falling {
    fn moved(&mut self, by: [i32; 3]) {
        self.was = self.at;
        self.at = add(self.at, by);
        self.life -= 1;
    }

    fn shown(&self, tick: u64) -> [f32; 3] {
        let way = if tick % 2 == 0 { 0.5 } else { 1.0 };
        [0, 1, 2].map(|axis| self.was[axis] as f32 + (self.at[axis] - self.was[axis]) as f32 * way)
    }
}

fn add(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [0, 1, 2].map(|axis| a[axis] + b[axis])
}

#[derive(Debug)]
pub struct Weather {
    drops: Vec<Falling>,
    flakes: Vec<Falling>,
    /// How much of the rain falls yet, up to [`ONE`].
    gained: i32,
    /// The strength of the wind, and where it goes: 4096 is all around.
    wind: [i32; 2],
    frame: u64,
    chance: u32,
}

impl Default for Weather {
    fn default() -> Self {
        Self { drops: Vec::new(), flakes: Vec::new(), gained: 0, wind: [20, 1024], frame: 0, chance: 1 }
    }
}

impl Weather {
    /// 15 bits of chance.
    fn roll(&mut self) -> i32 {
        self.chance = self.chance.wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039);
        (self.chance >> 16 & 0x7FFF) as i32
    }

    /// All that falls is `by` further: the player's unit is another one.
    pub fn shift(&mut self, by: [i32; 3]) {
        for one in self.drops.iter_mut().chain(&mut self.flakes) {
            (one.at, one.was) = (add(one.at, by), add(one.was, by));
        }
    }

    pub fn clear(&mut self) {
        (self.drops, self.flakes) = (Vec::new(), Vec::new());
    }

    /// Go on until `tick`. No rain falls below `water`.
    pub fn follow(&mut self, air: &Air, realm: &Realm, eye: &Eye, water: Option<i32>, tick: u64) {
        let frame = tick / 2;
        let steps = frame.saturating_sub(self.frame).min(MOST_STEPS);
        self.frame = frame;
        for _ in 0..steps {
            self.step(air, realm, eye, water.unwrap_or(i32::MIN));
        }
    }

    fn step(&mut self, air: &Air, realm: &Realm, eye: &Eye, water: i32) {
        let blown = self.blown();
        for index in 0..self.flakes.len() {
            let [x, y] = blown.map(|wind| wind * ((self.roll() & 0x7FF) + 0x800) >> 12);
            let fall = self.flakes[index].speed[2];
            self.flakes[index].moved([x, y, fall]);
        }
        self.flakes.retain(|flake| flake.life > 0);
        self.drops.retain_mut(|drop| {
            drop.moved(drop.speed);
            drop.life > 0 && drop.at[2] + drop.speed[2] > water
        });
        let wide = eye.size[0] as f32 / WIDTH;
        // None begins in the spectral realm, nor on the way there.
        let snow = air.snow * 0x300 / 100;
        if snow > 0 && realm.world_plane() == Plane::Material && (self.roll() & 0x7FF) as f32 <= (snow * 2) as f32 * wide {
            let speed = [blown[0], blown[1], -13 - (self.roll() & 3)];
            let at = self.start(eye, speed);
            self.flakes.push(Falling { at, was: at, speed, life: FLAKE_LIFE });
        }
        let rain = (air.rain << 10) / 100;
        if rain == 0 {
            self.gained = 0;
        } else if realm.settled() != Some(Plane::Spectral) {
            if realm.settled().is_some() {
                self.gained = (self.gained + RAIN_GAIN).min(ONE);
            }
            let part = self.gained * realm.material_weight() >> 12;
            for _ in 0..wide.ceil() as i32 {
                if self.roll() & 0x3FF <= part * rain >> 12 {
                    self.drip(eye, blown, water);
                }
            }
        }
        self.turn_wind();
    }

    fn drip(&mut self, eye: &Eye, blown: [i32; 2], water: i32) {
        let [x, y] = blown.map(|wind| wind * ((self.roll() & 0x3FF) + 0xC00) >> 12);
        let speed = [x, y, (-14 - (self.roll() & 3)) * 8];
        let mut at = self.start(eye, speed);
        if at[2] + speed[2] < water {
            at = self.start(eye, speed);
        }
        if at[2] + speed[2] >= water {
            self.drops.push(Falling { at, was: at, speed, life: DROP_LIFE });
        }
    }

    /// How far the wind blows in a frame, to `x` and to `y`.
    fn blown(&self) -> [i32; 2] {
        let [strength, way] = self.wind;
        let (sin, cos) = (way as f32 / 4096.0 * std::f32::consts::TAU).sin_cos();
        [cos, sin].map(|part| (part * strength as f32) as i32)
    }

    fn turn_wind(&mut self) {
        for (part, (most, [low, high])) in [(3, [40, 80]), (7, [0x300, 0x500])].into_iter().enumerate() {
            let by = self.roll() & most;
            let by = if self.roll() & 1 == 0 { by } else { -by };
            self.wind[part] = (self.wind[part] + by).clamp(low, high);
        }
    }

    /// Where something begins that goes through a place by chance before the
    /// camera: back along its way, to the first side of the box that holds the
    /// two far corners of what the camera sees.
    fn start(&mut self, eye: &Eye, speed: [i32; 3]) -> [i32; 3] {
        let [wide, high] = eye.size.map(|side| side.max(1) as i32);
        let place = [self.roll() % (2 * wide) - wide, self.roll() % high - high / 2, self.roll() % DEPTH];
        let world = |[x, y, z]: [i32; 3]| {
            let [right, up, ahead] = eye.axes;
            [0, 1, 2].map(|axis| eye.at[axis] + right[axis] * x as f32 - up[axis] * y as f32 + ahead[axis] * z as f32)
        };
        let place = world(place);
        let corners = [world([-wide / 2, -high / 2, 0]), world([wide / 2, high / 2, DEPTH + 1])];
        let speed = speed.map(|way| way as f32);
        let ways = corners.iter().flat_map(|corner| [0, 1, 2].map(|axis| (place[axis] - corner[axis]) / speed[axis]));
        let back = ways.filter(|way| way.is_finite() && *way > 0.0).reduce(f32::min).unwrap_or(0.0);
        [0, 1, 2].map(|axis| (place[axis] - speed[axis] * back) as i32)
    }

    /// The rain: each drop bright where it goes and dark behind.
    pub fn drops(&self, tick: u64) -> impl Iterator<Item = Shape> + '_ {
        self.drops.iter().map(move |drop| {
            let from = drop.shown(tick);
            let to = [0, 1, 2].map(|axis| from[axis] + drop.speed[axis] as f32);
            Shape::Line { ends: [from, to], colours: [[0; 3], DROP] }
        })
    }

    /// The snow, each flake as `flake` is.
    pub fn flakes(&self, tick: u64, flake: Sprite) -> impl Iterator<Item = Sprite> + '_ {
        self.flakes.iter().map(move |one| Sprite { at: one.shown(tick), half: FLAKE, ..flake })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYE: Eye = Eye { at: [100.0, 200.0, 300.0], axes: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]], size: [1024, 768] };

    fn after(air: &Air, realm: &Realm, water: Option<i32>, frames: u64) -> Weather {
        let mut weather = Weather::default();
        (1..=frames).for_each(|frame| weather.follow(air, realm, &EYE, water, 2 * frame));
        weather
    }

    #[test]
    fn a_fog_stays_in_the_spectral_realm_and_goes_back_in_the_material_one() {
        let mut air = Air::default();
        let own = [12000, 9000];
        assert_eq!(air.fog(Some(3), own), own);
        air.set_fog(3, false, 9000);
        air.set_fog(3, true, 10000);
        air.tick(Some(Plane::Spectral));
        assert_eq!((air.fog(Some(3), own), air.fog(Some(4), own), air.fog(None, own)), ([9000, 10000], own, own));
        air.tick(Some(Plane::Material));
        assert_eq!(air.fog(Some(3), own), [9500, 9500]);
        air.tick(None);
        assert_eq!(air.fog(Some(3), own), [10000, 9000], "it stops at its own");
        (0..200).for_each(|_| air.tick(None));
        assert!(air.fogs.is_empty());
    }

    #[test]
    fn snow_falls_slowly_and_only_begins_in_the_material_realm() {
        let air = Air { snow: 200, ..Air::default() };
        let weather = after(&air, &Realm::default(), None, 400);
        assert_eq!(weather.flakes.len(), 150, "one a frame, each for 150");
        assert!(weather.drops.is_empty() && weather.flakes.iter().all(|flake| (-16..=-13).contains(&flake.speed[2])));
        assert!(after(&air, &Realm::settled_spectral(), None, 400).flakes.is_empty());
        let few = after(&Air { snow: 40, ..Air::default() }, &Realm::default(), None, 2000);
        assert!((70..=115).contains(&few.flakes.len()), "{}", few.flakes.len());
    }

    #[test]
    fn rain_begins_little_by_little_and_ends_at_the_water() {
        let air = Air { rain: 200, ..Air::default() };
        let [few, all] = [16, 400].map(|frames| after(&air, &Realm::default(), None, frames).drops.len());
        assert!(few < 12 && (30..=40).contains(&all), "{few} {all}");
        let weather = after(&air, &Realm::default(), Some(300), 400);
        assert!(!weather.drops.is_empty() && weather.drops.iter().all(|drop| drop.at[2] + drop.speed[2] >= 300));
        assert!(after(&air, &Realm::settled_spectral(), None, 400).drops.is_empty());
    }

    #[test]
    fn the_eye_is_where_the_camera_stands() {
        // At 3, 4, 5 of a scene of half the size about 100, looking to y.
        let mvp = [[2.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0], [0.0, 2.0, 0.0, 0.0], [-6.0, -10.0, -4.1, -4.0]];
        let transform = SceneTransform { center: [100.0; 3], scale: 0.5 };
        let scene = RenderScene { camera: crate::engine::scene::CameraView { mvp }, transform, ..RenderScene::default() };
        let eye = Eye::of(&scene, [640, 480]).expect("an eye");
        assert_eq!((eye.at, eye.axes), ([106.0, 108.0, 110.0], EYE.axes));
    }

    #[test]
    fn a_drop_goes_through_what_the_camera_sees() {
        let mut weather = Weather::default();
        for _ in 0..500 {
            let at = weather.start(&EYE, [0, 0, -100]);
            assert!((at[2] - 684).abs() <= 1, "it begins at the top of the box");
            assert!((at[1] - 200) as u32 <= DEPTH as u32 && (at[0] - 100).abs() <= 1024);
        }
    }

    #[test]
    fn what_falls_moves_with_the_unit_and_every_tick() {
        let mut weather = after(&Air { rain: 200, ..Air::default() }, &Realm::default(), None, 300);
        let (one, was) = (weather.drops[0], weather.drops(601).next());
        weather.shift([10, 0, 0]);
        assert_eq!(weather.drops[0].at, add(one.at, [10, 0, 0]));
        assert_ne!(weather.drops(601).next(), was);
        let half = one.shown(600);
        assert_eq!(half[2], one.at[2] as f32 - one.speed[2] as f32 / 2.0);
    }
}
