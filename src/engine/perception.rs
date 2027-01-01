//! How a monster notices the player (`docs/notes/monster-perception.md`).
//!
//! One monster per tick refreshes its senses, in turns. It measures the player
//! in its own frame and tests a sight cone with a line-of-sight check, a
//! hearing cone and a short radius. What it noticed stays remembered for a few
//! seconds after the senses lose it.

use crate::engine::collision::CollisionMesh;
use crate::engine::live::LiveId;
use crate::engine::player_health::approx_distance;
use crate::monster_data::MonsterSenses;

/// Nothing farther than this is sensed at all.
pub const SENSE_LIMIT: i64 = 12_000;

/// Half width, in world units, the sight cone always covers: close up the cone
/// is never narrower than `atan(500 / distance)`.
const SIGHT_HALF_WIDTH: i64 = 500;

/// Sense bits of one refresh.
pub const SEEN: u8 = 0x20;
pub const HEARD: u8 = 0x40;
pub const NEAR: u8 = 0x80;

/// The type bit the player answers with; a monster whose enemy mask carries it
/// treats the player as an enemy.
pub const PLAYER_TYPE: u32 = 1;

/// The player as the senses read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prey {
    pub position: [i32; 3],
    /// The point the line of sight aims at.
    pub sight_point: [i32; 3],
    /// Standing still or crouching: hearing ignores the player.
    pub silent: bool,
    pub moving: bool,
    pub attacking: bool,
    /// Where the player looks, as a monster's facing (`0` along `-y`).
    pub facing: i64,
    /// The two spheres of his body, if its model is known.
    pub body: Option<[([i32; 3], i32); 2]>,
    pub guard: Guard,
}

/// What Raziel does that keeps others from striking him.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Guard {
    /// He is in the stance, and whom he faces.
    pub stance: bool,
    pub faces: Option<crate::engine::frame::afar::Who>,
    /// He finishes somebody, or was hit a moment ago.
    pub spared: bool,
}

impl Prey {
    /// The same for who measures from a place that is `shift` away.
    pub fn moved(self, shift: [i32; 3]) -> Self {
        let moved = |at: [i32; 3]| std::array::from_fn(|axis| at[axis] + shift[axis]);
        let body = self.body.map(|body| body.map(|(at, radius)| (moved(at), radius)));
        Self { position: moved(self.position), sight_point: moved(self.sight_point), body, ..self }
    }
}

/// The monster's remembered record of the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sensed {
    pub distance: i64,
    /// The player in the monster's frame: `-y` is ahead.
    pub local: [i64; 3],
    /// Sense bits since the last expiry test.
    pub senses: u8,
    /// Not reported to the state machine yet.
    pub fresh: bool,
    /// The monster's own clock value after which an unsensed record is dropped.
    pub expires: u64,
}

/// The engine's two-argument arctangent over 4096 units per turn: `0` along
/// `+b`, a quarter turn along `+a`. Piecewise linear within each octant.
pub fn arc_tangent(a: i64, b: i64) -> i64 {
    let b = if b == 0 { 1 } else { b };
    if a == 0 {
        return if b > 0 { 0 } else { 0x800 };
    }
    let (la, lb) = (a.abs(), b.abs());
    match (a > 0, b > 0) {
        (true, true) if lb < la => 0x400 - (lb << 9) / la,
        (true, true) => (la << 9) / lb,
        (true, false) if lb < la => 0x400 + (lb << 9) / la,
        (true, false) => 0x800 - (la << 9) / lb,
        (false, true) if la < lb => 0x1000 - (la << 9) / lb,
        (false, true) => 0xC00 + (lb << 9) / la,
        (false, false) if la < lb => 0x800 + (la << 9) / lb,
        (false, false) => 0xC00 - (lb << 9) / la,
    }
}

/// Whether a point in the monster's frame lies inside a cone around `-y`. The
/// limits are the half angles, horizontal and vertical.
pub fn in_cone(local: [i64; 3], horizontal: i64, vertical: i64) -> bool {
    let [x, y, z] = local;
    arc_tangent(x.abs(), -y) < horizontal && arc_tangent(z.abs(), approx_distance(x, y)) < vertical
}

/// The facing that points from `from` to `to`: models look along `-y`.
pub fn facing_toward(from: [i32; 3], to: [i32; 3]) -> i64 {
    let dx = f64::from(from[0]) - f64::from(to[0]);
    let dy = f64::from(from[1]) - f64::from(to[1]);
    let angle = (dy.atan2(dx) / std::f64::consts::TAU * 4096.0) as i64;
    (angle - 0x400) & 0xfff
}

/// How far two angles are from each other, of 4096.
pub fn between(one: i64, other: i64) -> i64 {
    let off = (one - other) & 0xfff;
    off.min(0x1000 - off)
}

/// Rotate a world vector into the frame of a body facing `yaw`.
fn to_local(vector: [i64; 3], yaw: i64) -> [i64; 3] {
    let angle = yaw as f64 / 4096.0 * std::f64::consts::TAU;
    let (sin, cos) = ((angle.sin() * 4096.0).round() as i64, (angle.cos() * 4096.0).round() as i64);
    let [x, y, z] = vector;
    [(x * cos + y * sin) >> 12, (y * cos - x * sin) >> 12, z]
}

/// How far and where `point` is for a body at `position` facing `yaw`.
pub fn relative(position: [i32; 3], yaw: i64, point: [i32; 3]) -> (i64, [i64; 3]) {
    let offset = [0, 1, 2].map(|axis| i64::from(point[axis]) - i64::from(position[axis]));
    (approx_distance(offset[0], offset[1]), to_local(offset, yaw))
}

/// A model-space vector of a body facing `yaw`, in the world, in 1/4096 units.
pub fn turned(local: [i32; 3], yaw: i64) -> [i64; 2] {
    let angle = yaw as f64 / 4096.0 * std::f64::consts::TAU;
    let (sin, cos) = ((angle.sin() * 4096.0).round() as i64, (angle.cos() * 4096.0).round() as i64);
    let (x, y) = (i64::from(local[0]), i64::from(local[1]));
    [x * cos - y * sin, y * cos + x * sin]
}

/// A model-space point of a body at `position` facing `yaw`, in the world.
pub fn body_point(position: [i32; 3], local: [i32; 3], yaw: i64) -> [i32; 3] {
    // Rotating by the opposite angle undoes `to_local`.
    let turned = to_local(local.map(i64::from), -yaw);
    [0, 1, 2].map(|axis| position[axis].saturating_add(turned[axis] as i32))
}

/// One refresh. `None` when the player is beyond [`SENSE_LIMIT`]; otherwise the
/// distance, the player in the monster's frame and the sense bits.
pub fn sense(
    senses: &MonsterSenses,
    position: [i32; 3],
    eye: [i32; 3],
    yaw: i64,
    prey: &Prey,
    walls: &CollisionMesh,
) -> Option<(i64, [i64; 3], u8)> {
    let delta = [0, 1, 2].map(|axis| i64::from(prey.position[axis]) - i64::from(position[axis]));
    let distance = approx_distance(delta[0], delta[1]);
    if distance >= SENSE_LIMIT {
        return None;
    }
    let local = to_local(delta, yaw);
    // The ranges are compared unsigned, so a negative one never limits.
    let within = |range: i16| range < 0 || distance < i64::from(range);
    let mut bits = 0;
    if within(senses.near_range) {
        bits |= NEAR;
    }
    if within(senses.sight_range) {
        let least = arc_tangent(SIGHT_HALF_WIDTH, distance);
        let [horizontal, vertical] = senses.sight_cone.map(|limit| i64::from(limit).max(least));
        if in_cone(local, horizontal, vertical) && walls.line_clear(eye, prey.sight_point) {
            bits |= SEEN;
        }
    }
    if !prey.silent && within(senses.hearing_range) {
        let [horizontal, vertical] = senses.hearing_cone.map(i64::from);
        if in_cone(local, horizontal, vertical) {
            bits |= HEARD;
        }
    }
    Some((distance, local, bits))
}

/// Whose turn it is to refresh its senses: one monster per tick, each once per
/// round, then one idle tick before the next round.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SenseTurns {
    done: Vec<LiveId>,
    idle: bool,
}

impl SenseTurns {
    /// The monster whose turn this tick is, in `order`.
    pub fn next(&mut self, order: &[LiveId]) -> Option<LiveId> {
        if std::mem::take(&mut self.idle) {
            self.done.clear();
        }
        let turn = order.iter().copied().find(|id| !self.done.contains(id));
        match turn {
            Some(id) => self.done.push(id),
            None => self.idle = true,
        }
        turn
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The most common shipped senses.
    pub(crate) const COMMON: MonsterSenses = MonsterSenses {
        sight_cone: [796, 398],
        sight_range: 5000,
        hearing_cone: [2048, 1024],
        hearing_range: 4000,
        near_range: 300,
    };

    fn prey(x: i32, y: i32, silent: bool) -> Prey {
        Prey { position: [x, y, 0], sight_point: [x, y, 50], silent, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() }
    }

    fn bits(yaw: i64, prey: Prey, walls: &CollisionMesh) -> Option<u8> {
        sense(&COMMON, [0; 3], [0, 0, 50], yaw, &prey, walls).map(|(_, _, bits)| bits)
    }

    #[test]
    fn the_arctangent_covers_the_turn() {
        for (a, b, angle) in [
            (0, 5, 0),
            (5, 5, 0x200),
            (5, 0, 0x400 - 102),
            (5, -5, 0x600),
            (0, -5, 0x800),
            (-5, -5, 0xA00),
            (-5, 5, 0xE00),
        ] {
            assert_eq!(arc_tangent(a, b), angle, "{a},{b}");
        }
        assert_eq!(arc_tangent(5000, 0), 0x400, "b = 0 reads as 1");
    }

    #[test]
    fn facing_and_the_local_frame_agree() {
        for (to, yaw) in [([0, -100, 0], 0), ([100, 0, 0], 1024), ([0, 100, 0], 2048), ([-100, 0, 0], 3072)] {
            assert_eq!(facing_toward([0; 3], to), yaw);
            let local = to_local(to.map(i64::from), yaw);
            assert_eq!(local, [0, -100, 0], "the faced point is straight ahead");
        }
    }

    #[test]
    fn sight_needs_the_cone_the_range_and_a_clear_line() {
        let open = CollisionMesh::default();
        assert_eq!(bits(0, prey(0, -4500, true), &open), Some(SEEN), "ahead, beyond hearing");
        assert_eq!(bits(2048, prey(0, -4500, true), &open), Some(0), "behind");
        assert_eq!(bits(0, prey(0, -6000, true), &open), Some(0), "too far");
        assert_eq!(bits(0, prey(0, -13_000, false), &open), None, "beyond the limit");
        let wall = CollisionMesh::from_room_triangles(
            &[[-900, -1000, -900], [900, -1000, -900], [0, -1000, 900]],
            &[[0, 1, 2]],
        );
        assert_eq!(bits(0, prey(0, -3000, true), &wall), Some(0), "a wall hides the player");
        assert_eq!(bits(0, prey(0, -3000, false), &wall), Some(HEARD), "but does not stop hearing");
    }

    #[test]
    fn a_silent_player_is_not_heard_but_is_felt_up_close() {
        let open = CollisionMesh::default();
        assert_eq!(bits(2048, prey(10, -1000, false), &open), Some(HEARD));
        assert_eq!(bits(2048, prey(0, -1000, false), &open), Some(0), "the limit is strict: not at exactly 180 degrees");
        assert_eq!(bits(2048, prey(0, -1000, true), &open), Some(0), "sneaking up from behind works");
        assert_eq!(bits(2048, prey(0, -200, true), &open), Some(NEAR));
    }

    #[test]
    fn monsters_take_turns_with_one_idle_tick_per_round() {
        use crate::engine::live::{LiveArena, LiveObject};
        let mut arena = LiveArena::new();
        let mut spawn = || {
            arena.spawn(LiveObject {
                class: crate::engine::class::RenderClass::Unclassified,
                name: "ronin".to_string(),
                position: [0; 3],
                rotation: [0; 3],
                visible: true,
                slot: None,
                anim_index: 0,
                form: Default::default(),
                actor: None,
            })
        };
        let ids = [spawn(), spawn()];
        let mut turns = SenseTurns::default();
        let round: Vec<_> = (0..6).map(|_| turns.next(&ids)).collect();
        let (a, b) = (Some(ids[0]), Some(ids[1]));
        assert_eq!(round, [a, b, None, a, b, None]);
    }
}
