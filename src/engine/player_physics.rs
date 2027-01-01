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

/// Vertical take-off velocity of the high jump (crouch held, then jump).
pub const HIGH_JUMP_VELOCITY: i64 = 195;

/// Forward speed the high jump sets while the stick is held in the air (its
/// take-off itself has no forward speed).
pub const HIGH_JUMP_AIR_CONTROL_FORWARD: i64 = 21;

/// Ticks the glide's opening clip (`16`: 28 keys at 100, 5 interpolation
/// frames) plays before the glide loop: `(500 + 2800) / 50`.
pub const GLIDE_OPEN_TICKS: u32 = 66;

/// Ticks from the press to take-off for the high jump from the crouch state:
/// clip `38`, 1 interpolation frame, end `(5 - 1) * 100 + 100 = 500`
/// (the tail is INFERRED to be 100 like clips 26 and 34): `(100 + 500) / 50`.
pub const HIGH_TAKEOFF_TICKS: u32 = 12;

/// Ticks from the press to take-off for the high jump from the move state:
/// clip `26` with 1 interpolation frame, `(100 + 200) / 50`.
pub const MOVING_HIGH_TAKEOFF_TICKS: u32 = 6;

/// Forward take-off velocity of the running jump (from the move state).
pub const RUNNING_JUMP_FORWARD: i64 = 83;

/// Forward speed the standing jump sets while the stick is held in the air.
pub const AIR_CONTROL_FORWARD: i64 = 40;

/// Gliding: forward speed along the facing, in units per 1/30 s frame.
pub const GLIDE_FORWARD: i64 = 52;

/// Gliding: the constant vertical speed (no gravity while gliding).
pub const GLIDE_DESCENT: i64 = -24;

/// Gliding turn rate per 1/30 s frame, toward the stick (physics mode 8).
pub const GLIDE_TURN_PER_FRAME: i64 = 0x60;

/// The jump state hands over to the fall state once the vertical speed drops
/// below this; a jump press made earlier in the air waits until then.
pub const FALL_STATE_BELOW: i64 = -32;

/// The same for walking or standing off an edge, once he has attacked.
pub const FALL_AFTER_ATTACK_BELOW: i64 = -96;

/// How far he turns in a tick of the turn on the spot: `0x100` a frame.
pub const TURN_ON_SPOT: i64 = 0x80;

/// What a fall that did not begin with a jump gives him forward, and a running jump once its
/// button is let go (units per frame squared).
pub const DRIFT: i64 = 4;

/// The keys of the clip that starts a walk in which nothing pulls him down.
pub const START_HOLDS_KEYS: i64 = 7;

/// Ticks of its opening clip in which letting go of the button does not end the glide: the 5
/// blend frames and 13 more.
pub const GLIDE_KEPT_TICKS: u32 = 36;

/// Forward speed of a glide that the sneak button slows, and the frames it takes to get there.
pub const GLIDE_SLOW_FORWARD: i64 = 24;
pub const GLIDE_SLOWS: i64 = 4;

/// The glide turn of one tick (`0x60 * t >> 12`, 48 binary units).
pub fn glide_turn_step() -> i64 {
    (GLIDE_TURN_PER_FRAME * TIME_MULT_PER_TICK) >> 12
}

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
/// up to `0xADF` slow, below `0xEB9` medium, otherwise full.
pub fn gait_index(magnitude: i64) -> usize {
    match magnitude {
        m if m < 0x0ae0 => 0,
        m if m < 0x0eb9 => 1,
        _ => 2,
    }
}

/// The gait of [`gait_index`].
pub fn gait_for(magnitude: i64) -> Gait {
    GAITS[gait_index(magnitude)]
}

/// How far a stick is pushed, from its two axes of up to `0x80`: an axis at its
/// end is all the way, whatever the other does.
pub fn stick_magnitude(stick: [i32; 2]) -> i64 {
    let [x, y] = stick.map(|axis| i64::from(axis.abs()));
    if x * x + y * y < 0x400 {
        return 0;
    }
    if x.max(y) >= 0x80 {
        return KEYBOARD_MAGNITUDE;
    }
    // The original's quick length: near the root of the sum of the squares.
    let (long, short) = (x.max(y), x.min(y) + x.min(y) / 2);
    let length = long + short / 4 + short / 64 - long / 128 - long / 32;
    (length * 0x20).clamp(0x400, KEYBOARD_MAGNITUDE)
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

/// Binary angle (`4096` per turn, engine convention: `0` is `+X`, `1024` is
/// `+Y`) of a direction `[right, forward]`, of the keys or of a stick.
pub fn direction_angle(direction: [i32; 2]) -> Option<i64> {
    let [right, forward] = direction;
    if right != 0 && forward != 0 && right.abs() != forward.abs() {
        let turns = f64::from(forward).atan2(f64::from(right)) / std::f64::consts::TAU;
        return Some((turns * 4096.0).round() as i64 & 0xfff);
    }
    Some(match direction.map(i32::signum) {
        [1, 0] => 0,
        [1, 1] => 512,
        [0, 1] => 1024,
        [-1, 1] => 1536,
        [-1, 0] => 2048,
        [-1, -1] => 2560,
        [0, -1] => 3072,
        [1, -1] => 3584,
        _ => return None,
    })
}

/// Signed shortest difference `to - from` in `-2047..=2048`.
pub fn angle_diff(from: i64, to: i64) -> i64 {
    let d = (to - from) & 0xfff;
    if d < 0x801 { d } else { d - 0x1000 }
}

/// Where a stick that far to his left goes, from his own facing: `[right,
/// forward]`, only one of them. What he holds on to is ahead.
pub fn quarter(diff: i64) -> [i32; 2] {
    match diff {
        -0x1ff..=0x1ff => [0, 1],
        0x200..=0x5ff => [-1, 0],
        -0x5ff..=-0x200 => [1, 0],
        _ => [0, -1],
    }
}

/// The move state's turn per tick toward a difference: `0x70` per frame, or
/// `|diff * t >> 12| / 4 + 0x70` once that exceeds `0x300`, scaled by `t`.
pub fn turn_step(diff: i64) -> i64 {
    let scaled = (diff.abs() * TIME_MULT_PER_TICK) >> 12;
    let rate = if scaled < 0x301 { 0x70 } else { scaled / 4 + 0x70 };
    (rate * TIME_MULT_PER_TICK) >> 12
}

/// Turn `from` toward `to` by at most `step`; land on `to` when closer.
pub fn approach(from: i64, to: i64, step: i64) -> i64 {
    let diff = angle_diff(from, to);
    if diff == 0 || diff.abs() < step {
        return to & 0xfff;
    }
    (from + step * diff.signum()) & 0xfff
}

/// One tick of constant `speed` (units per 1/30 s frame) along a binary
/// angle, rounded to whole world units.
pub fn step_along(speed: i64, angle: i64) -> [i32; 2] {
    let per_tick = integrate(speed, 0).0 as f64;
    let radians = angle as f64 * std::f64::consts::TAU / 4096.0;
    [(per_tick * radians.cos()).round() as i32, (per_tick * radians.sin()).round() as i32]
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
    fn a_stick_points_anywhere_and_its_end_is_all_the_way() {
        assert_eq!((direction_angle([90, 90]), direction_angle([0, -70])), (Some(512), Some(3072)));
        assert_eq!((direction_angle([100, 58]), direction_angle([100, -58])), (Some(343), Some(3753)));
        assert_eq!((stick_magnitude([0, 0x80]), stick_magnitude([-0x80, 60])), (0x1000, 0x1000));
        assert_eq!((stick_magnitude([20, 20]), stick_magnitude([0, 33])), (0, 0x400));
        assert_eq!((stick_magnitude([127, 0]), stick_magnitude([90, 90])), (0xF80, 0xF60));
        assert_eq!((gait_index(0xADF), gait_index(0xAE0), gait_index(0xEB8), gait_index(0xEB9)), (0, 1, 1, 2));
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
        assert_eq!(gait_for(0x0ae0).clip, 124);
        assert_eq!(gait_for(0x0eb9).clip, 2);
        assert_eq!(
            ground_forward_per_tick(0x0eb8),
            26,
            "0x1800 * 35 at the medium top"
        );
    }

    #[test]
    fn turning_follows_the_move_state_rate() {
        assert_eq!(turn_step(100), 56, "0x70 per frame, half per tick");
        assert_eq!(turn_step(2048), (((1024 / 4) + 0x70) * 0x800) >> 12, "large turns are faster");
        assert_eq!(angle_diff(4000, 100), 196, "the wrap takes the short way");
        assert_eq!(approach(1024, 0, 56), 968);
        assert_eq!(approach(30, 0, 56), 0, "lands on the target");
        assert_eq!(approach(10, 4090, 56), 4090);
        assert_eq!(step_along(60, 1024), [0, 30]);
        assert_eq!(step_along(60, 512), [21, 21]);
        assert_eq!(direction_angle([-1, 1]), Some(1536));
    }

    #[test]
    fn gliding_descends_at_a_constant_speed_and_turns_48_per_tick() {
        assert_eq!(glide_turn_step(), 48);
        assert_eq!(integrate(GLIDE_DESCENT, 0), (-12, GLIDE_DESCENT), "no gravity");
        assert_eq!(step_along(GLIDE_FORWARD, 1024), [0, 26]);
    }

    #[test]
    fn jump_speeds_step_along_the_facing() {
        assert_eq!(step_along(RUNNING_JUMP_FORWARD, 1024), [0, 41]);
        assert_eq!(step_along(AIR_CONTROL_FORWARD, 2048), [-20, 0]);
        assert_eq!(step_along(AIR_CONTROL_FORWARD, 512), [14, 14]);
    }
}
