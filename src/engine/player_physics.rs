//! Raziel's airborne physics, from the original (`docs/notes/player-physics.md`).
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
    fn horizontal_steps_keep_the_speed_on_diagonals() {
        assert_eq!(horizontal_step(RUNNING_JUMP_FORWARD, [0, 1]), [0, 41]);
        assert_eq!(horizontal_step(AIR_CONTROL_FORWARD, [-1, 0]), [-20, 0]);
        assert_eq!(horizontal_step(AIR_CONTROL_FORWARD, [1, 1]), [14, 14]);
    }
}
