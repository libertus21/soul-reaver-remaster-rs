//! Raziel holding a stunned monster, and the monster's flight when he
//! throws it (`docs/notes/vampire-grab.md`).

use crate::engine::live::LiveId;
use crate::engine::monster_fight::Play;
use crate::engine::perception::facing_toward;
use crate::engine::player_physics::TIME_MULT_PER_TICK as T;
use crate::monster_moves::Spikes;
use crate::player_moves::Grips;

/// He takes a stunned monster this near, within this height and in front of
/// him (his senses' grab check: 640, 256 and up to this much to each side).
pub const REACH: i64 = 640;
pub const HEIGHT: i64 = 256;
pub const ARC: i64 = 0x555;
/// Where he holds a monster that has no bones to hang by: in front of him
/// (ours). Any other hangs from his hand.
pub const HELD_AHEAD: i64 = 200;
/// The throw: across at the power, up at 50, falling by 8 a frame. A blow
/// that makes him let go drops it at power 10.
pub const THROW_POWER: i64 = 100;
pub const DROP_POWER: i64 = 10;
pub const THROW_LIFT: i64 = 50;
const GRAVITY: i64 = -8;
/// An impaling marker takes a thrown body within three radii of its widest
/// body sphere.
pub const IMPALE_RADII: i32 = 3;

/// An impaling marker: where it is and how it is turned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Impaler {
    pub position: [i32; 3],
    pub rotation: [i16; 3],
}

/// How long `gap` is, as the original reckons it without a root: up to 8% off.
pub fn about(gap: [i32; 3]) -> i32 {
    let mut parts = gap.map(i32::abs);
    parts.sort_unstable();
    (parts[2] * 30 + parts[1] * 12 + parts[0] * 9) >> 5
}

/// Fold a binary angle into `-0x7FF..=0x800`.
fn fold(angle: i64) -> i64 {
    let angle = angle & 0xfff;
    if angle <= 0x800 { angle } else { angle - 0x1000 }
}

/// Whether a marker stands up: its tilt is within `0x80` of a quarter turn
/// back. Such a marker is fallen on, slowly; another is thrown against.
pub fn upright(rotation: [i16; 3]) -> bool {
    fold(i64::from(rotation[0]) + 0x400).abs() < 0x80
}

/// The aim at a marker (the original's spike aim): from the body sphere at
/// `from`, thrown along the monster angle `throw`, at `marker`. Returns the
/// angle the body flies along (monster convention), the one it then faces,
/// and its flight; `None` when the marker is out of reach, too far aside or
/// would need too steep a throw.
pub fn aim(spikes: &Spikes, from: [i32; 3], throw: i64, marker: &Impaler) -> Option<(i64, i64, Flight)> {
    let toward = facing_toward(from, marker.position);
    let (speed, facing) = if upright(marker.rotation) {
        (i64::from(spikes.min_speed), 0)
    } else {
        let back = (toward - 0x800) & 0xfff;
        if fold(i64::from(marker.rotation[2]) - back).abs() >= i64::from(spikes.max_angle) {
            return None;
        }
        let tilt = fold(i64::from(marker.rotation[0]));
        let fast = i64::from(spikes.max_speed);
        (if tilt < 1 { fast + (fast - i64::from(spikes.min_speed)) * tilt / 0x380 } else { fast }, back)
    };
    Some((toward, facing, reach(spikes, from, throw, marker.position, speed)?))
}

/// The same aim at a fire, a ray of sun or falling water at `target`: it flies
/// there slowly and goes on facing where it was thrown from.
pub fn aim_at(spikes: &Spikes, from: [i32; 3], throw: i64, target: [i32; 3]) -> Option<Flight> {
    reach(spikes, from, throw, target, i64::from(spikes.min_speed))
}

/// The flight from `from` to `target` at `speed` or less, if it is in reach.
fn reach(spikes: &Spikes, from: [i32; 3], throw: i64, target: [i32; 3], mut speed: i64) -> Option<Flight> {
    let gap = [0, 1, 2].map(|axis| i64::from(target[axis]) - i64::from(from[axis]));
    let squared: i64 = gap.iter().map(|part| part * part).sum();
    let range = |limit: i16| i64::from(limit).pow(2);
    if squared >= range(spikes.max_range) || squared <= range(spikes.min_range) {
        return None;
    }
    let toward = facing_toward(from, target);
    if fold(throw - toward).abs() >= i64::from(spikes.max_angle) {
        return None;
    }
    let rise = gap[2];
    if rise != 0 {
        let reach = (GRAVITY * squared / (rise * 2)).abs();
        if reach < speed * speed {
            speed = reach.isqrt();
        }
    }
    let distance = squared.isqrt().max(1);
    let speed = speed.max(1);
    let lift = speed * rise / distance - distance * GRAVITY / (speed * 2);
    if lift.abs() >= i64::from(spikes.max_lift) {
        return None;
    }
    Some(Flight::along(toward - 0x400, speed + 1, lift))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Grab,
    Hold,
}

/// His grab state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grip {
    pub monster: LiveId,
    pub stage: Stage,
    pub play: Play,
    plays: u64,
}

impl Grip {
    pub fn start(grips: &Grips, monster: LiveId, serial: u64) -> Self {
        let gait = &grips.grab;
        Self { monster, stage: Stage::Grab, play: Play::new(gait.clips[0], &gait.motion, false, serial), plays: serial }
    }

    pub fn gait(&self, grips: &Grips) -> crate::player_moves::Gait {
        match self.stage {
            Stage::Grab => grips.grab.clone(),
            Stage::Hold => grips.hold.clone(),
        }
    }

    /// One tick: the grab clip, then the hold.
    pub fn tick(&mut self, grips: &Grips) {
        self.play.advance(&self.gait(grips).motion);
        if self.stage == Stage::Grab && self.play.ended {
            self.plays += 1;
            self.stage = Stage::Hold;
            self.play = Play::new(grips.hold.clips[0], &grips.hold.motion, true, self.plays);
        }
    }
}

/// A body in the air has landed when the floor is this near under it, or as
/// near as it moves across in a tick.
const NEAR_FLOOR: i32 = 100;

/// The fastest that a monster goes along each axis, per frame: in the air and in the water.
const MOST: i64 = 400;
const MOST_IN_WATER: i64 = 20;

/// A thrown monster's velocity, per 1/30 s frame in 1/4096 units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flight {
    pub velocity: [i64; 3],
    gravity: i64,
    /// It has been higher than [`NEAR_FLOOR`]: a body let go lower than that
    /// does not land at once (ours).
    clear: bool,
    /// It is in the water, which takes its way across.
    wet: bool,
    /// It leapt: it goes on to the ground whatever happens to it.
    pub leaps: bool,
    /// It goes as fast as it likes.
    free: bool,
}

impl Flight {
    /// Thrown along `angle` (Raziel's facing) at `power`.
    pub fn thrown(angle: i64, power: i64) -> Self {
        Self::along(angle, power, THROW_LIFT)
    }

    /// Across along `angle` (0 along +x) at `speed`, up at `lift`, per frame.
    pub fn along(angle: i64, speed: i64, lift: i64) -> Self {
        let radians = angle as f64 * std::f64::consts::TAU / 4096.0;
        let across = |part: f64| (speed as f64 * part * 4096.0).round() as i64;
        Self { velocity: [across(radians.cos()), across(radians.sin()), lift << 12], gravity: GRAVITY, clear: false, wet: false, leaps: false, free: false }
    }

    /// It drops from where it is, after a wall or his grip.
    pub fn dropped() -> Self {
        Self { velocity: [0; 3], gravity: 2 * GRAVITY, clear: true, wet: false, leaps: false, free: false }
    }

    /// It goes over an edge along `angle`, with this speed across and up.
    pub fn hop(angle: i64, speed: i64) -> Self {
        Self { gravity: 2 * GRAVITY, ..Self::along(angle, speed, speed) }
    }

    /// It drops, and goes along `angle` at `speed` meanwhile.
    pub fn drifts(angle: i64, speed: i64) -> Self {
        Self { clear: true, gravity: 2 * GRAVITY, ..Self::along(angle, speed, 0) }
    }

    /// It leaves a wall with this speed, per frame.
    pub fn leap(speed: [i64; 3]) -> Self {
        Self { velocity: speed.map(|part| part << 12), leaps: true, ..Self::dropped() }
    }

    /// It leaps out of the water or into it, whatever its speed.
    pub fn vault(speed: [i64; 3]) -> Self {
        Self { free: true, ..Self::leap(speed) }
    }

    /// Whether it lands `above` the floor after moving by `travel`.
    pub fn lands(&mut self, above: i32, travel: [i32; 3]) -> bool {
        let near = NEAR_FLOOR.max(f64::from(travel[0]).hypot(f64::from(travel[1])) as i32);
        self.clear |= above > near;
        travel[2] < 0 && above <= if self.clear { near } else { 0 }
    }

    /// One tick of the fall: the travel in whole units.
    pub fn step(&mut self) -> [i32; 3] {
        let gained = self.gravity * T;
        let travel = [0, 1, 2].map(|axis| {
            let extra = if axis == 2 { gained * T / 8192 } else { 0 };
            ((self.velocity[axis] * T / 4096 + extra) >> 12) as i32
        });
        self.velocity[2] += gained;
        let most = if self.wet { MOST_IN_WATER } else { MOST } << 12;
        if !self.free {
            self.velocity = self.velocity.map(|speed| speed.clamp(-most, most));
        }
        travel
    }

    /// Whether it is in the water now. That does not stop one that leaps out of it.
    pub fn wades(&mut self, wet: bool) {
        let wet = wet && !self.free;
        if wet && !self.wet {
            self.stop();
        }
        self.wet = wet;
    }

    /// Its vertical speed, per frame.
    pub fn fall(&self) -> i64 {
        self.velocity[2] >> 12
    }

    /// It hit a wall: it drops straight down.
    pub fn stop(&mut self) {
        (self.velocity[0], self.velocity[1]) = (0, 0);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_throw_flies_about_twelve_hundred_across() {
        let mut flight = Flight::thrown(0, THROW_POWER);
        let (mut at, mut ticks) = ([0i32; 3], 0);
        while at[2] >= 0 && ticks < 200 {
            let step = flight.step();
            at = [0, 1, 2].map(|axis| at[axis] + step[axis]);
            ticks += 1;
        }
        assert!((1100..1400).contains(&at[0]), "{at:?} after {ticks} ticks");
        assert_eq!(at[1], 0);
        assert!(flight.fall() < -40);
    }

    pub(crate) fn spikes() -> Spikes {
        Spikes { min_range: 640, max_range: 3200, max_angle: 300, min_speed: 90, max_speed: 500, max_lift: 200 }
    }

    /// Where a flight from `from` crosses the height `z` coming down.
    fn lands(from: [i32; 3], mut flight: Flight, z: i32) -> [i32; 3] {
        let mut at = from;
        for _ in 0..600 {
            let step = flight.step();
            let next = [0, 1, 2].map(|axis| at[axis] + step[axis]);
            if step[2] < 0 && next[2] <= z {
                return next;
            }
            at = next;
        }
        at
    }

    #[test]
    fn a_body_lands_a_little_above_the_floor_once_it_left_it() {
        let down = [40, 0, -20];
        let mut flight = Flight::thrown(0, THROW_POWER);
        assert!(!flight.lands(50, [45, 0, 25]) && !flight.lands(50, down), "it has only just left his hands");
        assert!(!flight.lands(101, down) && flight.lands(100, down));
        assert!(!flight.lands(100, [45, 0, 25]), "not on the way up");
        assert!(flight.lands(240, [240, 0, -20]), "a fast one lands from higher");
        let mut dropped = Flight::dropped();
        let fallen: i32 = (0..60).map(|_| dropped.step()[2]).sum();
        assert!((-7300..-7000).contains(&fallen) && dropped.lands(90, [0, 0, -4]), "{fallen}");
    }

    #[test]
    fn in_the_water_it_goes_straight_down_and_slowly() {
        let mut flight = Flight::thrown(0, THROW_POWER);
        (0..60).for_each(|_| _ = flight.step());
        flight.wades(true);
        flight.step();
        let fallen = (0..60).map(|_| flight.step()).fold([0; 3], |sum, step| [0, 1, 2].map(|axis| sum[axis] + step[axis]));
        assert_eq!((fallen[0], fallen[1]), (0, 0));
        assert!((-660..=-600).contains(&fallen[2]), "{fallen:?}");
        flight.wades(false);
        (0..400).for_each(|_| _ = flight.step());
        assert_eq!(flight.fall(), -400, "and not faster than this in the air");
    }

    #[test]
    fn a_distance_is_reckoned_without_a_root() {
        assert_eq!([[0, -320, 0], [300, 0, 400], [100, -100, 100]].map(about), [300, 487, 159]);
    }

    #[test]
    fn a_throw_toward_a_spike_is_aimed_to_fall_on_it() {
        // A marker 1500 along +x (monster angle 0x400), 200 below.
        let marker = Impaler { position: [1500, 0, -200], rotation: [0xC00, 0, 0] };
        let (toward, facing, flight) = aim(&spikes(), [0; 3], 0x400 + 100, &marker).expect("in reach");
        assert_eq!((toward, facing), (0x400, 0));
        let at = lands([0; 3], flight, -200);
        assert!((at[0] - 1500).abs() < 120 && at[1].abs() < 5, "{at:?}");
    }

    #[test]
    fn a_spike_too_near_far_or_aside_is_not_aimed_at() {
        let marker = |x: i32, y: i32| Impaler { position: [x, y, 0], rotation: [0xC00, 0, 0] };
        assert!(aim(&spikes(), [0; 3], 0x400, &marker(500, 0)).is_none(), "nearer than 640");
        assert!(aim(&spikes(), [0; 3], 0x400, &marker(3300, 0)).is_none(), "farther than 3200");
        assert!(aim(&spikes(), [0; 3], 0x400, &marker(0, 1500)).is_none(), "a quarter turn aside");
        assert!(aim(&spikes(), [0; 3], 0x400, &marker(1500, 0)).is_some());
    }
}
