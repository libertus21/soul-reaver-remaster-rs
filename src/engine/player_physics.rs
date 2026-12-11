//! Raziel's ground and airborne physics, from the original (`docs/notes/player-physics.md`).
//!
//! The original integrates an instance once per frame with a time multiplier
//! `t` (`0x1000` for one 1/30 s frame):
//!
//! - `a' = acceleration * t >> 12`;
//! - `position += (a' * t >> 13) + (velocity * t >> 12)`;
//! - `velocity = clamp(velocity + a', -max, max)`.
//!
//! Every shift is a truncating C division (`/ 4096`, `/ 8192`). Velocities are
//! world units per 1/30 s frame. This engine ticks at 60 Hz, so `t = 0x800`.

/// Time multiplier of one 60 Hz engine tick (`0x1000` is one 1/30 s frame).
pub const TIME_MULT_PER_TICK: i64 = 0x800;

/// Gravity: the acceleration every airborne player state sets (`-16`).
pub const GRAVITY: i64 = -16;

/// Velocity clamp per axis set when the player instance is created.
pub const MAX_SPEED: i64 = 256;

/// Vertical take-off velocity of the standing and the running jump.
pub const JUMP_VELOCITY: i64 = 154;

/// Forward take-off velocity of the running jump (from the move state).
pub const RUNNING_JUMP_FORWARD: i64 = 83;

/// Forward speed the standing jump sets while the stick is held in the air.
pub const AIR_CONTROL_FORWARD: i64 = 40;

/// Ticks from the press to take-off for the standing jump: the crouch clip
/// (`34`) is switched in with 2 interpolation frames and plays once to its end
/// time `(6 - 1) * 100 + 100 = 600`; the take-off waits for its done message.
/// `(200 + 600)` animation units at 50 units per tick.
pub const STANDING_TAKEOFF_TICKS: u32 = 16;

/// Ticks from the press to take-off for the running jump: clip `26`, no
/// interpolation, end time `(2 - 1) * 100 + 100 = 200`.
pub const RUNNING_TAKEOFF_TICKS: u32 = 4;

/// One ground gait of the move state (`docs/notes/player-physics.md` §6):
/// the clip, the forward root-segment push per 1/30 s frame at normal
/// animation speed, and the animation speed range over a stick range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gait {
    pub clip: usize,
    /// Forward push per frame at animation speed `0x1000`.
    pub forward: i64,
    /// Animation speed at (and below) `magnitude_low`.
    pub speed_low: i64,
    /// Animation speed at (and above) `magnitude_high`.
    pub speed_high: i64,
    pub magnitude_low: i64,
    pub magnitude_high: i64,
}

/// The three analog gaits, slowest first.
pub const GAITS: [Gait; 3] = [
    Gait {
        clip: 123,
        forward: 16,
        speed_low: 0x1000,
        speed_high: 0x1c00,
        magnitude_low: 0x08fc,
        magnitude_high: 0x0adf,
    },
    Gait {
        clip: 124,
        forward: 35,
        speed_low: 0x0ccc,
        speed_high: 0x1800,
        magnitude_low: 0x0adf,
        magnitude_high: 0x0eb8,
    },
    Gait {
        clip: 2,
        forward: 60,
        speed_low: 0x0ddb,
        speed_high: 0x1000,
        magnitude_low: 0x0eb8,
        magnitude_high: 0x1000,
    },
];

/// Stick magnitude of a keyboard direction: always full.
pub const KEYBOARD_MAGNITUDE: i64 = 0x1000;

/// The gait the move state picks for a stick magnitude (`0..=0x1000`):
/// below `0xADF` slow, below `0xEB9` medium, otherwise full.
pub fn gait_for(magnitude: i64) -> Gait {
    match magnitude {
        m if m < 0x0adf => GAITS[0],
        m if m < 0x0eb9 => GAITS[1],
        _ => GAITS[2],
    }
}

/// Animation speed of a gait at a stick magnitude: linear between the low
/// and high ends, clamped outside them.
pub fn gait_speed(gait: Gait, magnitude: i64) -> i64 {
    if magnitude > gait.magnitude_high {
        gait.speed_high
    } else if magnitude < gait.magnitude_low {
        gait.speed_low
    } else {
        gait.speed_high
            - (gait.speed_high - gait.speed_low) * (gait.magnitude_high - magnitude)
                / (gait.magnitude_high - gait.magnitude_low)
    }
}

/// Forward ground speed at a stick magnitude, in units per 1/30 s frame.
pub fn ground_forward_per_frame(magnitude: i64) -> i64 {
    let gait = gait_for(magnitude);
    (gait_speed(gait, magnitude) * gait.forward) >> 12
}

/// Forward ground distance of one tick at a stick magnitude:
/// `speed * t * forward >> 24` (an arithmetic shift, so it floors).
/// The original computes this per frame; the engine's walk uses
/// [`ground_forward_per_frame`] through [`horizontal_step`], which agrees.
#[cfg(test)]
pub fn ground_forward_per_tick(magnitude: i64) -> i64 {
    let gait = gait_for(magnitude);
    (gait_speed(gait, magnitude) * TIME_MULT_PER_TICK * gait.forward) >> 24
}

/// `value * mult >> shift` with C truncation toward zero.
fn scale(value: i64, mult: i64, shift: u32) -> i64 {
    (value * mult) / (1i64 << shift)
}

/// One tick of the original integrator on one axis: the position delta and
/// the new velocity.
pub fn integrate(velocity: i64, acceleration: i64) -> (i64, i64) {
    let step = scale(acceleration, TIME_MULT_PER_TICK, 12);
    let delta = scale(step, TIME_MULT_PER_TICK, 13) + scale(velocity, TIME_MULT_PER_TICK, 12);
    let velocity = (velocity + step).clamp(-MAX_SPEED, MAX_SPEED);
    (delta, velocity)
}

/// Horizontal displacement of one tick at a constant `speed` (no acceleration)
/// along an input direction `[right, forward]` in `-1..=1`. A diagonal is
/// scaled by `181 / 256` (about `1 / sqrt 2`) so the speed is the same.
pub fn horizontal_step(speed: i64, direction: [i32; 2]) -> [i32; 2] {
    let per_tick = integrate(speed, 0).0;
    let diagonal = direction[0] != 0 && direction[1] != 0;
    let factor = if diagonal { 181 } else { 256 };
    direction.map(|axis| (i64::from(axis) * per_tick * factor / 256) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_integrator_matches_the_original_arithmetic_at_60_hz() {
        // a' = -16 * 0x800 >> 12 = -8; position term -8 * 0x800 >> 13 = -2.
        assert_eq!(integrate(JUMP_VELOCITY, GRAVITY), (75, 146));
        assert_eq!(integrate(2, GRAVITY), (-1, -6));
        assert_eq!(integrate(-3, GRAVITY), (-3, -11), "truncation toward zero");
        assert_eq!(integrate(-255, GRAVITY), (-129, -MAX_SPEED), "the clamp");
    }

    #[test]
    fn a_standing_jump_peaks_741_units_up_after_19_rising_ticks() {
        let (mut height, mut velocity, mut ticks) = (0i64, JUMP_VELOCITY, 0);
        loop {
            let (delta, next) = integrate(velocity, GRAVITY);
            if delta <= 0 {
                break;
            }
            height += delta;
            velocity = next;
            ticks += 1;
        }
        assert_eq!((height, ticks), (741, 19));
    }

    #[test]
    fn the_keyboard_walks_at_the_full_gait_30_units_per_tick() {
        assert_eq!(gait_for(KEYBOARD_MAGNITUDE).clip, 2);
        assert_eq!(gait_speed(GAITS[2], KEYBOARD_MAGNITUDE), 0x1000);
        assert_eq!(ground_forward_per_tick(KEYBOARD_MAGNITUDE), 30);
        assert_eq!(
            i64::from(crate::engine::frame::PLAYER_SPEED_UNITS_PER_TICK),
            30
        );
    }

    #[test]
    fn analog_gaits_pick_their_clip_and_scale_the_speed() {
        assert_eq!(gait_for(0x0400).clip, 123);
        assert_eq!(
            gait_speed(GAITS[0], 0x0400),
            0x1000,
            "clamped at the slow end"
        );
        assert_eq!(ground_forward_per_tick(0x0400), 8);
        assert_eq!(gait_for(0x0adf).clip, 124);
        assert_eq!(gait_for(0x0eb9).clip, 2);
        assert_eq!(
            ground_forward_per_tick(0x0eb8),
            26,
            "0x1800 * 35 at the medium top"
        );
    }

    #[test]
    fn horizontal_steps_keep_the_speed_on_diagonals() {
        assert_eq!(horizontal_step(RUNNING_JUMP_FORWARD, [0, 1]), [0, 41]);
        assert_eq!(horizontal_step(AIR_CONTROL_FORWARD, [-1, 0]), [-20, 0]);
        assert_eq!(horizontal_step(AIR_CONTROL_FORWARD, [1, 1]), [14, 14]);
    }
}
