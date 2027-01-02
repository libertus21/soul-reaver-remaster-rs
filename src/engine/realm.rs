//! Material/spectral plane shift: the original morph step, reproduced 1:1.
//!
//! The behaviour is read from the remaster binary and the level files; the
//! evidence, the constants and what stays UNKNOWN are in
//! `docs/notes/realm-morph.md`. The state is the original pair of globals:
//!
//! - `morph_time`, `0..=1000`. `1000` means "settled"; the frame coordinator only
//!   runs the morph step while it is below `1000` (or an instant shift is
//!   pending).
//! - `morph_type`, the realm the **current** morph started from (`0` material,
//!   `1` spectral). It flips only when a morph completes, so while settled it is
//!   the realm on screen.
//!
//! Every formula below keeps the binary's integer and `f32` arithmetic,
//! including truncation, so the same timeline yields the same vertex positions.

use crate::level::MorphVertex;

/// Morph time of a settled realm.
pub const MORPH_DONE: i16 = 1000;
/// Fixed-point one (`0x1000`) used by every blend.
pub const ONE: i32 = 0x1000;
/// The original `timeMult` of one `1/30 s` frame.
pub const FRAME_TIME_MULT: u32 = 0x1000;
/// `timeMult` of one engine tick (`1/60 s`): half a `1/30 s` frame.
pub const TICK_TIME_MULT: u32 =
    FRAME_TIME_MULT * 30 / crate::engine::clock::TICK_HZ;
/// The step divides `timeMult * 1000` by this, so a full morph takes 50 frames
/// of `1/30 s` (1.667 s), i.e. 100 engine ticks.
const MORPH_RATE_DIVISOR: u32 = 0x32000;

/// One of the two planes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plane {
    Material,
    Spectral,
}

/// The realm state: the morph globals plus the player's own plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Realm {
    morph_time: i16,
    morph_type: u16,
    player: Plane,
    instant: bool,
}

impl Default for Realm {
    /// A fresh game is settled in the material realm.
    fn default() -> Self {
        Self { morph_time: MORPH_DONE, morph_type: 0, player: Plane::Material, instant: false }
    }
}

impl Realm {
    /// Settled in the spectral realm, player and world alike: the state of a
    /// unit named `under*` (`player-health.md` §4).
    pub fn settled_spectral() -> Self {
        Self { morph_time: MORPH_DONE, morph_type: 1, player: Plane::Spectral, instant: false }
    }

    /// `true` for a unit whose name starts with `under`: the original forces
    /// the player's realm to spectral there.
    pub fn is_underworld_unit(unit: &str) -> bool {
        unit.to_ascii_lowercase().starts_with("under")
    }

    pub fn morph_time(&self) -> i16 {
        self.morph_time
    }

    pub fn morph_type(&self) -> u16 {
        self.morph_type
    }

    /// The player's own plane: it flips on the shift request, before the world
    /// has finished morphing.
    pub fn player_plane(&self) -> Plane {
        self.player
    }

    /// The plane the world is settled in, or `None` mid-morph.
    pub fn settled(&self) -> Option<Plane> {
        (self.morph_time == MORPH_DONE)
            .then_some(self.world_plane())
    }

    /// The plane the world is in: mid-morph still the old one.
    pub fn world_plane(&self) -> Plane {
        if self.morph_type == 0 { Plane::Material } else { Plane::Spectral }
    }

    /// How fast time goes in `plane`, [`ONE`] for the whole of it, for what slows down
    /// with its realm: it stands still from the first quarter of the change away from it
    /// to the last one of the change back.
    pub fn pace(&self, plane: Plane) -> i64 {
        let time = i64::from(self.morph_time.clamp(0, MORPH_DONE));
        let quarter = i64::from(MORPH_DONE) / 4;
        let part = match (self.morph_time == MORPH_DONE, self.world_plane() == plane) {
            (true, here) => quarter * i64::from(here),
            (false, true) => quarter - time.min(quarter),
            (false, false) => (time - 3 * quarter).max(0),
        };
        part * i64::from(ONE) / quarter
    }

    /// Ask for the next morph to complete in one step (the original's
    /// instant-shift message, used by scripted shifts).
    pub fn set_instant(&mut self) {
        self.instant = true;
    }

    /// The player's shift request.
    ///
    /// From material the player always shifts to spectral. From spectral the
    /// original also requires full spectral health; the caller checks it
    /// (`player_health::Health::can_shift_from`, `player-health.md`). The world
    /// morph restarts only when `morph_type` still names the player's old plane,
    /// exactly as in the original, so a second press mid-morph flips the player
    /// plane without restarting the world.
    pub fn request_shift(&mut self) {
        match self.player {
            Plane::Material => {
                self.player = Plane::Spectral;
                if self.morph_type == 0 {
                    self.toggle();
                }
            }
            Plane::Spectral => {
                self.player = Plane::Material;
                if self.morph_type != 0 {
                    self.toggle();
                }
            }
        }
    }

    /// Start a morph: the timer restarts unless the shift is instant.
    fn toggle(&mut self) {
        if !self.instant {
            self.morph_time = 0;
        }
    }

    /// Whether the frame coordinator runs the morph step this frame.
    pub fn wants_step(&self) -> bool {
        self.instant || self.morph_time < MORPH_DONE
    }

    /// One morph step for `time_mult` (`0x1000` per `1/30 s`). Returns `true`
    /// when the step ran, i.e. the world geometry must be re-evaluated.
    pub fn step(&mut self, time_mult: u32) -> bool {
        if !self.wants_step() {
            return false;
        }
        let advance = (time_mult.wrapping_mul(1000) / MORPH_RATE_DIVISOR) as i16;
        self.morph_time = self.morph_time.wrapping_add(advance);
        if self.instant || self.morph_time > MORPH_DONE {
            self.morph_time = MORPH_DONE;
        }
        if self.morph_time == MORPH_DONE {
            self.morph_type ^= 1;
            self.instant = false;
        }
        true
    }

    /// While it goes, how far it is from the material plane, in a straight line and
    /// of [`ONE`].
    pub fn shifting(&self) -> Option<i32> {
        let gone = i32::from(self.morph_time) * ONE / 1000;
        self.settled().is_none().then_some(if self.morph_type == 0 { gone } else { ONE - gone })
    }

    /// The `0..=0x1000` spectral weight applied to every morph vertex and colour.
    ///
    /// Mid-morph it is the original cubic ease-in/ease-out of `morph_time`,
    /// reversed when the morph returns to material; settled it is `0` or `0x1000`.
    pub fn vertex_weight(&self) -> i32 {
        if self.morph_time == MORPH_DONE {
            return if self.morph_type == 1 { ONE } else { 0 };
        }
        let time = f32::from(self.morph_time);
        let eased = if time > 500.0 {
            let k = ((1000.0 - time) + (1000.0 - time)) as i32;
            1000 - k * k * k / 2_000_000
        } else {
            let k = (time + time) as i32;
            k * k * k / 2_000_000
        };
        let eased = eased as f32;
        if self.morph_type == 0 {
            (eased * 4096.0 / 1000.0) as i32
        } else {
            ((1000.0 - eased) * 4096.0 / 1000.0) as i32
        }
    }

    /// Linear `0..=0x1000` weight of the **material** side, used by the fog.
    pub fn material_weight(&self) -> i32 {
        if self.morph_time == MORPH_DONE {
            return if self.morph_type == 0 { ONE } else { 0 };
        }
        let linear = (i32::from(self.morph_time) << 12) / 1000;
        if self.morph_type == 0 { ONE - linear } else { linear }
    }

    /// Fog `[far, near]`: linear blend from spectral towards material.
    pub fn fog(&self, material: [u16; 2], spectral: [u16; 2]) -> [u16; 2] {
        let weight = self.material_weight();
        [0, 1].map(|i| {
            let span = (i32::from(material[i]) - i32::from(spectral[i])) * weight;
            (span / ONE + i32::from(spectral[i])) as u16
        })
    }

    /// The back colour of the picture a frame after `now`, on its way to `goal`: an
    /// eighth of one and seven of the other, each rounded down. Only when all three
    /// parts are near does it arrive, so most stay a little short of it.
    pub fn back_follows(now: [u8; 3], goal: [u8; 3]) -> [u8; 3] {
        let next = [0, 1, 2].map(|part| ((u16::from(goal[part]) >> 3) + (u16::from(now[part]) * 7 >> 3)) as u8);
        let near = next.iter().zip(goal).all(|(next, goal)| next.abs_diff(goal) < 5);
        if near { goal } else { next }
    }

    /// Background colour: the original two-term fixed-point blend.
    pub fn back_color(&self, material: [u8; 3], spectral: [u8; 3]) -> [u8; 3] {
        if self.morph_time == MORPH_DONE {
            return if self.morph_type == 1 { spectral } else { material };
        }
        let mut weight = (i32::from(self.morph_time) << 12) / 1000;
        if self.morph_type == 1 {
            weight = ONE - weight;
        }
        [0, 1, 2].map(|i| {
            (((i32::from(spectral[i]) * weight) >> 12)
                + ((i32::from(material[i]) * (ONE - weight)) >> 12)) as u8
        })
    }
}

/// Morphed position of one record at `weight`: `home + (delta * weight >> 12)`,
/// with the original 16-bit wrap.
pub fn morph_position(vertex: &MorphVertex, weight: i32) -> [i16; 3] {
    [0, 1, 2].map(|i| {
        (((i32::from(vertex.delta[i]) * weight) >> 12) as i16).wrapping_add(vertex.home[i])
    })
}

/// A placed object that follows the realm shift.
///
/// The original moves every instance whose intro carries a non-zero spectral
/// offset to `intro + (offset * weight >> 12)` on each morph step, **unless**
/// the instance has ever moved by itself: applying a non-zero motion (or
/// linking it to another instance) sets a sticky flag that the morph skips.
/// The engine has no such flag on its movers, so it compares the live position
/// with the last one the morph assigned: any difference is the same sticky
/// "moved by itself" fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RealmAnchor {
    home: [i16; 3],
    offset: [i16; 3],
    expected: [i32; 3],
    displaced: bool,
}

impl RealmAnchor {
    /// Anchor for an authored record, or `None` when its offset is zero.
    pub fn new(home: [i16; 3], offset: [i16; 3]) -> Option<Self> {
        (offset != [0; 3]).then_some(Self {
            home,
            offset,
            expected: home.map(i32::from),
            displaced: false,
        })
    }

    /// Where the original creates the instance: the spectral position when the
    /// current morph started from the spectral realm (`morph_type == 1`), the
    /// authored one otherwise. The anchor records it as the expected position.
    pub fn spawn_position(&mut self, realm: &Realm) -> [i32; 3] {
        let weight = if realm.morph_type() == 1 { ONE } else { 0 };
        self.expected = self.position(weight);
        self.expected
    }

    /// The morph step for this instance. Returns the new position, or `None`
    /// once the object has moved by itself.
    pub fn follow(&mut self, current: [i32; 3], weight: i32) -> Option<[i32; 3]> {
        if self.displaced || current != self.expected {
            self.displaced = true;
            return None;
        }
        self.expected = self.position(weight);
        Some(self.expected)
    }

    /// Whether the realm alone may have put the object at `at`: its place in one
    /// of them. Anywhere else it has moved by itself.
    pub fn puts_at(&self, at: [i32; 3]) -> bool {
        [0, ONE].iter().any(|weight| self.position(*weight) == at)
    }

    pub fn displaced(&self) -> bool {
        self.displaced
    }

    fn position(&self, weight: i32) -> [i32; 3] {
        let record = MorphVertex {
            vertex: 0,
            delta: self.offset,
            home: self.home,
        };
        morph_position(&record, weight).map(i32::from)
    }
}

/// Lit vertex colour at `weight`: the material `rgb15` scaled by the unit's
/// light scale (`0x1000` = unscaled) blended towards the spectral `rgb15`.
pub fn vertex_color(material: u16, spectral: u16, weight: i32, scale: [i32; 3]) -> [u8; 3] {
    let channel = |rgb15: u16, i: u32| i32::from((rgb15 >> (5 * i)) & 0x1F) << 3;
    [0, 1, 2].map(|i| {
        let base = (channel(material, i) * scale[i as usize]) >> 12;
        ((((channel(spectral, i) - i32::from(base as i16)) * weight) >> 12) as u8)
            .wrapping_add(base as u8)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(realm: &mut Realm, steps: usize, time_mult: u32) {
        for _ in 0..steps {
            realm.step(time_mult);
        }
    }

    #[test]
    fn a_fresh_realm_is_settled_material_and_never_steps() {
        let mut realm = Realm::default();
        assert_eq!(realm.settled(), Some(Plane::Material));
        assert_eq!(realm.vertex_weight(), 0);
        assert!(!realm.step(TICK_TIME_MULT));
        assert_eq!(realm, Realm::default());
    }

    #[test]
    fn a_shift_takes_fifty_original_frames_or_one_hundred_ticks() {
        assert_eq!(TICK_TIME_MULT, 0x800);
        let mut frames = Realm::default();
        frames.request_shift();
        run(&mut frames, 49, FRAME_TIME_MULT);
        assert_eq!(frames.morph_time(), 980, "+20 per 1/30 s frame");
        assert_eq!(frames.settled(), None);
        frames.step(FRAME_TIME_MULT);
        assert_eq!(frames.settled(), Some(Plane::Spectral));

        let mut ticks = Realm::default();
        ticks.request_shift();
        run(&mut ticks, 99, TICK_TIME_MULT);
        assert_eq!(ticks.morph_time(), 990, "+10 per 1/60 s tick");
        ticks.step(TICK_TIME_MULT);
        assert_eq!(ticks.settled(), Some(Plane::Spectral));
        assert_eq!(ticks.vertex_weight(), ONE);
    }

    #[test]
    fn the_weight_follows_the_cubic_ease_in_both_directions() {
        let mut realm = Realm::default();
        realm.request_shift();
        let expect = [(100, 16), (250, 253), (500, 2048), (750, 3842), (900, 4079)];
        for (time, weight) in expect {
            realm.morph_time = time;
            assert_eq!(realm.vertex_weight(), weight, "to spectral at {time}");
        }
        realm.morph_time = 0;
        run(&mut realm, 100, TICK_TIME_MULT);
        realm.request_shift();
        assert_eq!((realm.player_plane(), realm.morph_time()), (Plane::Material, 0));
        assert_eq!(realm.vertex_weight(), ONE, "the return starts fully spectral");
        realm.morph_time = 250;
        assert_eq!(realm.vertex_weight(), 3842, "the reversed ease");
        run(&mut realm, 100, TICK_TIME_MULT);
        assert_eq!((realm.settled(), realm.vertex_weight()), (Some(Plane::Material), 0));
    }

    #[test]
    fn a_second_press_mid_morph_flips_only_the_player_plane() {
        let mut realm = Realm::default();
        realm.request_shift();
        run(&mut realm, 10, TICK_TIME_MULT);
        realm.request_shift();
        assert_eq!(realm.player_plane(), Plane::Material);
        assert_eq!(realm.morph_time(), 100, "the world morph is not restarted");
    }

    #[test]
    fn an_instant_shift_settles_in_one_step() {
        let mut realm = Realm::default();
        realm.set_instant();
        realm.request_shift();
        assert!(realm.step(TICK_TIME_MULT));
        assert_eq!(realm.settled(), Some(Plane::Spectral));
        assert!(!realm.wants_step());
    }

    #[test]
    fn positions_land_on_home_and_home_plus_delta() {
        let vertex = MorphVertex { vertex: 0, delta: [-101, 141, 0], home: [1000, -2000, 3000] };
        assert_eq!(morph_position(&vertex, 0), [1000, -2000, 3000]);
        assert_eq!(morph_position(&vertex, ONE), [899, -1859, 3000]);
        assert_eq!(morph_position(&vertex, 2048), [1000 - 51, -2000 + 70, 3000], "floor shift");
    }

    #[test]
    fn the_back_colour_comes_slowly_and_stops_short() {
        let follow = |from, goal, frames| (0..frames).fold(from, |now, _| Realm::back_follows(now, goal));
        let blue = [0, 40, 60];
        assert_eq!(follow([0; 3], blue, 1), [0, 5, 7]);
        assert_eq!(follow([0; 3], blue, 200), [0, 33, 49]);
        assert_eq!(follow(blue, [0; 3], 200), [0; 3], "down it arrives");
        assert_eq!(follow([12, 20, 20], [8, 16, 24], 1), [8, 16, 24], "near enough");
    }

    #[test]
    fn fog_and_back_colour_blend_between_the_level_values() {
        let mut realm = Realm::default();
        let (material, spectral) = ([12000, 9000], [4000, 1000]);
        assert_eq!(realm.fog(material, spectral), material);
        realm.request_shift();
        realm.morph_time = 500;
        assert_eq!(realm.fog(material, spectral), [8000, 5000]);
        assert_eq!(realm.back_color([0, 0, 0], [4, 0x30, 0x50]), [2, 0x18, 0x28]);
        realm.morph_time = 1000;
        realm.morph_type = 1;
        assert_eq!(realm.fog(material, spectral), spectral);
        assert_eq!(realm.back_color([0, 0, 0], [4, 0x30, 0x50]), [4, 0x30, 0x50]);
    }

    #[test]
    fn vertex_colours_end_on_the_scaled_material_and_raw_spectral_values() {
        assert_eq!(vertex_color(0x0C63, 0x2841, 0, [ONE; 3]), [24, 24, 24]);
        assert_eq!(vertex_color(0x0C63, 0x2841, ONE, [ONE; 3]), [8, 16, 80]);
        assert_eq!(vertex_color(0x0C63, 0x2841, 0, [2 * ONE, ONE, 0]), [48, 24, 0]);
    }

    #[test]
    fn an_anchor_follows_the_morph_until_the_object_moves_by_itself() {
        assert_eq!(RealmAnchor::new([1, 2, 3], [0; 3]), None, "zero offset");
        let mut anchor = RealmAnchor::new([100, -200, 300], [-40, 80, 0]).unwrap();
        let mut realm = Realm::default();
        assert_eq!(anchor.spawn_position(&realm), [100, -200, 300]);
        assert_eq!(anchor.follow([100, -200, 300], 2048), Some([80, -160, 300]));
        assert_eq!(anchor.follow([80, -160, 300], ONE), Some([60, -120, 300]));
        // Something else moved it: the morph never touches it again.
        assert_eq!(anchor.follow([61, -120, 300], 0), None);
        assert_eq!(anchor.follow([60, -120, 300], 0), None);
        assert!(anchor.displaced());

        // Created while the current morph started from the spectral realm.
        realm.request_shift();
        while realm.step(TICK_TIME_MULT) {}
        assert_eq!(realm.morph_type(), 1);
        let mut late = RealmAnchor::new([100, -200, 300], [-40, 80, 0]).unwrap();
        assert_eq!(late.spawn_position(&realm), [60, -120, 300]);
    }
}
