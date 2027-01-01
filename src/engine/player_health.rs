//! Raziel's health (soul energy) and how it gates the realm shift
//! (`docs/notes/player-health.md`).
//!
//! One integer holds both realms' bars:
//! - spectral: `0..=100_000`;
//! - material: `100_000..=(upgrades + 1) * 100_000`, so the material bar is
//!   `value - 100_000`.
//!
//! Material health drains and spectral health regenerates every frame, at
//! rates from Raziel's player data block. Material health dropping below
//! `100_000` forces the shift to the spectral realm. Returning to material
//! needs full spectral health.

use crate::engine::memory::Hero;
use crate::engine::player_physics::TIME_MULT_PER_TICK;
use crate::engine::realm::Plane;
use crate::engine::spiral::Bar;

/// One full bar.
pub const BAR: i64 = 100_000;

/// The health-upgrade count a new game starts with (one material bar).
pub const START_UPGRADES: i64 = 1;

/// Five pieces make a bar, and there are three bars to find.
const MOST_PIECES: i64 = 15;

/// Spectral health after a shift from a material bar that was not full.
pub const SPECTRAL_AFTER_PARTIAL: i64 = 0x14586;

/// Material change per 1/30 s frame (player data block runtime `+0x4C`,
/// `RAZIEL` file offset `+0x30`).
pub const MATERIAL_RATE_PER_FRAME: i64 = -5;

/// Spectral change per frame (runtime `+0x4E`).
pub const SPECTRAL_RATE_PER_FRAME: i64 = 10;

/// Below this the spectral rate turns into a drain (the dying range).
pub const SPECTRAL_DYING_BELOW: i64 = 0x20E;

/// The pause after a forced shift: runtime `+0x52` (2) times `0x1E000`
/// time units, counted down by the time multiplier (120 ticks at 60 Hz).
pub const FORCED_SHIFT_PAUSE: i64 = 2 * 0x1E000;

/// The health value units named `under*` hold: their health never updates.
pub const UNDER_HEALTH: i64 = 100;

/// The objects whose class-flags word (file `+0x2C`, runtime `+0x48`) carries
/// the planar-portal bit `0x1000000`: a census of every object container in
/// `BIGFILE.DAT` finds exactly these two.
pub const PLANAR_PORTALS: [&str; 2] = ["portal", "wportal"];

/// A portal counts while its approximate horizontal distance is below this.
pub const PORTAL_REACH: i64 = 0x1C2;

/// ... and its height difference lies in `-63..=63`.
pub const PORTAL_HEIGHT: i64 = 0x3F;

/// The engine's approximate horizontal length: `(30 * max + 12 * min) >> 5`
/// of the absolute components, rounded toward zero.
pub fn approx_distance(dx: i64, dy: i64) -> i64 {
    let (a, b) = (dx.abs(), dy.abs());
    let (max, min) = if a < b { (b, a) } else { (a, b) };
    (max * 30 + min * 12) >> 5
}

/// Whether a planar portal at `portal` lets the player at `player` return to
/// material: the contact query's distance and height tests.
pub fn at_portal(player: [i32; 3], portal: [i32; 3]) -> bool {
    let dx = i64::from(portal[0]) - i64::from(player[0]);
    let dy = i64::from(portal[1]) - i64::from(player[1]);
    let dz = i64::from(portal[2]) - i64::from(player[2]);
    approx_distance(dx, dy) < PORTAL_REACH && dz.abs() <= PORTAL_HEIGHT
}

/// Health one hit of damage `0x1000` removes (the hit record's `+0x14` is
/// fixed point, `0x1000` per unit).
pub const HIT_HEALTH_PER_UNIT: i64 = 20_000;

/// The pause (invulnerability) after a hit: runtime `+0x50` (1) times
/// `0x1E000` time units, 60 ticks at 60 Hz.
pub const HIT_PAUSE: i64 = 0x1E000;

/// Spectral health below this enters the dying state, which sets it here.
pub const DYING_AT: i64 = 0x20D;

/// Health after a spectral death.
pub const RESPAWN_HEALTH: i64 = 50_000;

/// Below this his heart is felt: half a bar over the one of the spectral realm.
const WEAK: i64 = BAR + 50_000;

/// What the time to the next beat loses in a frame, and its least. A beat takes
/// as long as he has health left.
const BEAT_RATE_PER_FRAME: i64 = -1000;
const SHORTEST_BEAT: i64 = 18_750;

/// What one health update decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthEvent {
    None,
    /// Material health ran out: the shift to spectral is forced.
    ForcedShift,
    /// Spectral health dropped below [`DYING_AT`]: the dying state starts.
    Dying,
    /// Spectral health dropped below zero: death; health is reset to
    /// [`RESPAWN_HEALTH`].
    Died,
    /// His heart beats, with less than half a bar in material.
    Beat,
}

/// `value * mult >> 12` with C truncation toward zero.
fn scale12(value: i64, mult: i64) -> i64 {
    let product = value * mult;
    let magnitude = product.abs() >> 12;
    if product < 0 { -magnitude } else { magnitude }
}

/// `rate * t >> 12` with C truncation toward zero, as the update scales it.
fn per_tick(rate: i64) -> i64 {
    let product = rate * TIME_MULT_PER_TICK;
    let magnitude = product.abs() >> 12;
    if product < 0 { -magnitude } else { magnitude }
}

/// Raziel's health state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Health {
    value: i64,
    upgrades: i64,
    /// The pieces of further bars that he found.
    pieces: i64,
    /// Remaining pause in time units; the update is skipped while non-zero.
    pause: i64,
    /// `false` until his first soul when the game starts in an `under*` unit:
    /// health is frozen.
    enabled: bool,
    /// He ran out of spectral health at least once.
    perished: bool,
    /// In the dying state (a player-flag bit in the original).
    dying: bool,
    /// Time to the next beat of his heart.
    beat: i64,
    /// The Soul Reaver keeps a full bar of the material realm full.
    pub kept: bool,
}

impl Health {
    /// Health for a unit: full for the plane, or frozen at
    /// [`UNDER_HEALTH`] in a unit whose name starts with `under`.
    pub fn for_unit(unit: &str, plane: Plane) -> Self {
        let enabled = !crate::engine::realm::Realm::is_underworld_unit(unit);
        let mut health =
            Self { value: 0, upgrades: START_UPGRADES, pieces: 0, pause: 0, enabled, perished: false, dying: false, beat: 0, kept: false };
        health.value = if !enabled {
            UNDER_HEALTH
        } else {
            health.full(plane)
        };
        health
    }

    /// What a saved game keeps of it.
    pub fn note(&self) -> Hero {
        Hero { bars: self.upgrades, pieces: self.pieces, fed: self.enabled, perished: self.perished, ..Hero::default() }
    }

    /// As it was, and full. Before his first soul it stays as it starts.
    pub fn recall(&mut self, hero: &Hero, plane: Plane) {
        (self.upgrades, self.pieces) = (hero.bars, hero.pieces);
        (self.enabled, self.perished) = (hero.fed, hero.perished);
        if self.enabled {
            self.fill(plane);
        }
    }

    /// Whether he ate a soul, or did not start in an `under*` unit.
    pub fn fed(&self) -> bool {
        self.enabled
    }

    pub fn perished(&self) -> bool {
        self.perished
    }

    /// Whether the bar of `plane` is full.
    pub fn is_full(&self, plane: Plane) -> bool {
        self.value == self.full(plane)
    }

    pub fn value(&self) -> i64 {
        self.value
    }

    /// The full value for a plane: one bar in spectral, `upgrades + 1` bars
    /// in material.
    pub fn full(&self, plane: Plane) -> i64 {
        match plane {
            Plane::Spectral => BAR,
            Plane::Material => (self.upgrades + 1) * BAR,
        }
    }

    /// The bar that the screen shows in `plane`.
    pub fn bar(&self, plane: Plane) -> Bar {
        match plane {
            Plane::Spectral => Bar { bars: 0, value: self.value, full: BAR },
            Plane::Material => Bar { bars: self.upgrades as i32, value: self.value - BAR, full: self.upgrades * BAR },
        }
    }

    /// In the dying state (entered once below [`DYING_AT`]).
    pub fn dying(&self) -> bool {
        self.dying
    }

    /// He dies, whatever health he has.
    pub fn perish(&mut self) {
        (self.dying, self.perished, self.value) = (false, true, RESPAWN_HEALTH);
    }

    /// He was hit, or sent to the spectral realm, a moment ago.
    pub fn spared(&self) -> bool {
        self.pause != 0
    }

    /// Whether a hit is taken now: not during the pause after the last hit
    /// or a forced shift, and not at or below [`DYING_AT`].
    pub fn can_be_hit(&self) -> bool {
        self.enabled && self.pause == 0 && self.value > DYING_AT
    }

    /// One tick of the per-frame update.
    pub fn tick(&mut self, plane: Plane) -> HealthEvent {
        if self.pause != 0 || !self.enabled {
            self.pause = (self.pause - TIME_MULT_PER_TICK).max(0);
            return HealthEvent::None;
        }
        match plane {
            Plane::Spectral => {
                if self.value < SPECTRAL_DYING_BELOW {
                    self.value -= per_tick(SPECTRAL_RATE_PER_FRAME);
                } else if self.value < BAR {
                    self.value += per_tick(SPECTRAL_RATE_PER_FRAME);
                } else {
                    self.value = BAR;
                }
                if !self.dying && self.value < DYING_AT {
                    self.dying = true;
                    self.value = DYING_AT;
                    HealthEvent::Dying
                } else if self.value < 0 {
                    self.perish();
                    HealthEvent::Died
                } else {
                    HealthEvent::None
                }
            }
            Plane::Material => {
                if !(self.kept && self.is_full(plane)) {
                    self.value += per_tick(MATERIAL_RATE_PER_FRAME);
                }
                if self.value < BAR {
                    self.pause = FORCED_SHIFT_PAUSE;
                    HealthEvent::ForcedShift
                } else if self.value < WEAK && self.beats() {
                    HealthEvent::Beat
                } else {
                    HealthEvent::None
                }
            }
        }
    }

    fn beats(&mut self) -> bool {
        self.beat += per_tick(BEAT_RATE_PER_FRAME);
        let beats = self.beat < 0;
        if beats {
            self.beat = (self.value - BAR).max(SHORTEST_BEAT);
        }
        beats
    }

    /// How long the light of this beat goes down him, in milliseconds.
    pub fn beat_shows(&self) -> i32 {
        (((self.beat - 50_000) * 300 / 31_250 + 750) * 1000 / 1200) as i32
    }

    /// A hit of `damage` (fixed point, `0x1000` per unit): removes
    /// `damage * 20000 >> 12` and starts the [`HIT_PAUSE`]. Ignored during a
    /// pause and at or below [`DYING_AT`]. Returns whether it applied.
    pub fn hit(&mut self, damage: i64) -> bool {
        if !self.can_be_hit() {
            return false;
        }
        let lost = scale12(damage, HIT_HEALTH_PER_UNIT);
        self.value -= lost;
        self.beat -= lost;
        self.pause = HIT_PAUSE;
        true
    }

    /// Environmental damage `amount` (fixed point): scales the realm's rate,
    /// draining material faster, or spectral (outside the pause and the
    /// dying range). Dumah drains him so.
    pub fn environment(&mut self, plane: Plane, amount: i64) {
        let units = scale12(amount, 1);
        match plane {
            Plane::Material => {
                self.value += scale12(MATERIAL_RATE_PER_FRAME * TIME_MULT_PER_TICK, units);
            }
            Plane::Spectral if self.pause == 0 && self.value > DYING_AT => {
                self.value -= scale12(SPECTRAL_RATE_PER_FRAME * TIME_MULT_PER_TICK, units);
            }
            Plane::Spectral => {}
        }
    }

    /// A soul reached him (the soul suck state's `0x1000016`): `juice *
    /// 20000 >> 12` more. In material it stops at full health. The first one
    /// ends the frozen health of the start.
    pub fn devour(&mut self, plane: Plane, juice: i16) {
        self.enabled = true;
        self.value += scale12(i64::from(juice), HIT_HEALTH_PER_UNIT);
        if plane == Plane::Material {
            self.value = self.value.min(self.full(plane));
        }
    }

    /// He found a piece of another material bar. Every fifth adds the bar and
    /// fills him.
    pub fn piece(&mut self, plane: Plane) {
        self.pieces = (self.pieces + 1).min(MOST_PIECES);
        if self.upgrades < self.pieces / 5 + 1 {
            self.upgrades += 1;
            self.fill(plane);
        }
    }

    pub fn fill(&mut self, plane: Plane) {
        self.value = self.full(plane);
    }

    /// Deep water in material without the swim ability: health is set to
    /// one bar, so the next update forces the shift (`docs/notes/water.md`).
    pub fn drown(&mut self) {
        if self.enabled {
            self.value = BAR;
        }
    }

    /// Whether the player may shift away from `plane`: always from material;
    /// from spectral only at full spectral health while at a planar portal.
    pub fn can_shift_from(&self, plane: Plane, at_portal: bool) -> bool {
        match plane {
            Plane::Material => true,
            Plane::Spectral => self.value == BAR && at_portal,
        }
    }

    /// Apply a shift away from `from`. From material: a full material bar
    /// becomes full spectral health, anything else [`SPECTRAL_AFTER_PARTIAL`].
    /// From spectral: full material health.
    pub fn shifted_from(&mut self, from: Plane) {
        if !self.enabled {
            return;
        }
        self.value = match from {
            Plane::Material if self.value == self.full(Plane::Material) => BAR,
            Plane::Material => SPECTRAL_AFTER_PARTIAL,
            Plane::Spectral => self.full(Plane::Material),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_scale_to_ticks_with_c_truncation() {
        assert_eq!(per_tick(MATERIAL_RATE_PER_FRAME), -2, "-2.5 truncates toward zero");
        assert_eq!(per_tick(SPECTRAL_RATE_PER_FRAME), 5);
    }

    #[test]
    fn material_health_drains_until_the_forced_shift() {
        let mut health = Health::for_unit("cathy28", Plane::Material);
        assert_eq!(health.value(), 200_000, "one upgrade: two bars in material");
        let mut ticks = 0;
        while health.tick(Plane::Material) != HealthEvent::ForcedShift {
            ticks += 1;
        }
        assert_eq!(ticks, 50_000, "100 000 units at 2 per tick, forced on the next");
        health.shifted_from(Plane::Material);
        assert_eq!(health.value(), SPECTRAL_AFTER_PARTIAL);
        for _ in 0..119 {
            health.tick(Plane::Spectral);
        }
        assert_eq!(health.value(), SPECTRAL_AFTER_PARTIAL, "paused for 120 ticks");
        health.tick(Plane::Spectral);
        health.tick(Plane::Spectral);
        assert_eq!(health.value(), SPECTRAL_AFTER_PARTIAL + 5, "then regenerates 5 per tick");
    }

    #[test]
    fn returning_to_material_needs_full_spectral_health() {
        let mut health = Health::for_unit("cathy28", Plane::Material);
        health.tick(Plane::Material);
        assert!(health.can_shift_from(Plane::Material, false));
        health.shifted_from(Plane::Material);
        assert_eq!(health.value(), SPECTRAL_AFTER_PARTIAL, "the bar was no longer full");
        assert!(!health.can_shift_from(Plane::Spectral, true));
        let mut ticks = 0;
        while health.value() < BAR {
            health.tick(Plane::Spectral);
            ticks += 1;
        }
        assert_eq!(ticks, 3_334, "16 666 units at 5 per tick");
        assert_eq!(health.value(), 100_004, "the last step overshoots by 4");
        assert!(!health.can_shift_from(Plane::Spectral, true), "not exactly full yet");
        health.tick(Plane::Spectral);
        assert!(health.can_shift_from(Plane::Spectral, true), "the next tick clamps to full");
        health.shifted_from(Plane::Spectral);
        assert_eq!(health.value(), 200_000, "full material health");
        health.shifted_from(Plane::Material);
        assert_eq!(health.value(), BAR, "a full material bar keeps full spectral health");
    }

    #[test]
    fn his_heart_beats_faster_with_less_health() {
        let mut health = Health::for_unit("cathy28", Plane::Material);
        let ticks_to_beat = |health: &mut Health| (1..200).find(|_| health.tick(Plane::Material) == HealthEvent::Beat);
        assert_eq!(ticks_to_beat(&mut health), None);
        health.value = BAR + 45_000;
        assert_eq!(ticks_to_beat(&mut health), Some(1));
        assert_eq!(health.beat_shows(), 585);
        assert_eq!(ticks_to_beat(&mut health), Some(90), "45 frames");
        health.value = BAR + 10_000;
        ticks_to_beat(&mut health);
        assert_eq!(health.beat_shows(), 375);
        assert_eq!(ticks_to_beat(&mut health), Some(38), "never faster");
    }

    #[test]
    fn the_portal_test_uses_the_approximate_distance_and_height() {
        assert_eq!(approx_distance(300, 400), (400 * 30 + 300 * 12) >> 5);
        assert!(at_portal([0, 0, 0], [0, 449, 0]));
        assert!(!at_portal([0, 0, 0], [0, 480, 0]), "30*480/32 = 450 is not below 450");
        assert!(at_portal([0, 0, 0], [300, 300, 63]));
        assert!(!at_portal([0, 0, 0], [0, 0, 64]), "too far above");
        assert!(!Health::for_unit("cathy28", Plane::Spectral).can_shift_from(Plane::Spectral, false));
        assert!(Health::for_unit("cathy28", Plane::Spectral).can_shift_from(Plane::Spectral, true));
    }

    #[test]
    fn a_hit_removes_20000_per_unit_then_pauses_60_ticks() {
        let mut health = Health::for_unit("cathy28", Plane::Spectral);
        assert!(health.hit(0x1000));
        assert_eq!(health.value(), 80_000);
        assert!(!health.can_be_hit());
        assert!(!health.hit(0x1000), "invulnerable during the pause");
        for _ in 0..60 {
            assert_eq!(health.tick(Plane::Spectral), HealthEvent::None);
        }
        assert!(health.can_be_hit(), "the pause is 60 ticks");
        assert_eq!(health.value(), 80_000, "no regeneration during the pause");
        assert!(health.hit(0x800));
        assert_eq!(health.value(), 70_000, "half a unit");
    }

    #[test]
    fn spectral_health_runs_out_through_dying_to_death() {
        let mut health = Health::for_unit("cathy28", Plane::Spectral);
        assert!(health.hit(0x5000));
        assert_eq!(health.value(), 0);
        for _ in 0..60 {
            health.tick(Plane::Spectral);
        }
        assert_eq!(health.tick(Plane::Spectral), HealthEvent::Dying);
        assert_eq!(health.value(), DYING_AT);
        assert!(health.dying());
        assert!(!health.can_be_hit(), "no hit at or below the dying value");
        let mut ticks = 1;
        while health.tick(Plane::Spectral) != HealthEvent::Died {
            ticks += 1;
        }
        assert_eq!(ticks, 106, "525 drains at 5 per tick below zero");
        assert_eq!(health.value(), RESPAWN_HEALTH);
        assert!(health.can_be_hit());
        assert!(!health.dying());
    }

    #[test]
    fn environment_damage_scales_the_realm_rate() {
        let mut health = Health::for_unit("cathy28", Plane::Material);
        health.environment(Plane::Material, 0xA000);
        assert_eq!(health.value(), 200_000 - 25, "-5 * t * 10 >> 12");
        let mut spectral = Health::for_unit("cathy28", Plane::Spectral);
        spectral.environment(Plane::Spectral, 0x1000);
        assert_eq!(spectral.value(), 100_000 - 5);
    }

    #[test]
    fn under_units_freeze_health() {
        let mut health = Health::for_unit("under1", Plane::Material);
        assert_eq!(health.value(), UNDER_HEALTH);
        assert_eq!(health.tick(Plane::Material), HealthEvent::None);
        health.shifted_from(Plane::Material);
        assert_eq!(health.value(), UNDER_HEALTH);
        assert!(!health.can_shift_from(Plane::Spectral, true), "no return to material there");
        assert!(!health.fed());
        health.devour(Plane::Spectral, 0x1000);
        assert_eq!((health.value(), health.fed()), (UNDER_HEALTH + 20_000, true), "his first soul");
        health.tick(Plane::Spectral);
        assert!(health.value() > UNDER_HEALTH + 20_000, "from then on it grows");
    }
}
