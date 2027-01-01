//! Pushing against a wall, and going through bars in the spectral realm
//! (`docs/notes/bars.md`).

use std::sync::Arc;

use super::{FrameState, HORIZONTAL_A, HORIZONTAL_B, LiveId, PlayerClip, Stride, UP, near, step_along};
use crate::engine::dissolve::Sieve;
use crate::engine::monster_fight::Play;
use crate::engine::realm::Plane;
use crate::pose;

/// The ability to go through bars.
pub const THROUGH_BARS: u32 = 1;

/// How far ahead of his hips a wall counts, and how far behind bars nothing solid
/// may be.
const REACH: i64 = 0x100;
const FREE: i64 = 0x140;
/// How straight he has to face a wall, and bars: the cosine, of 4096.
const STRAIGHT: f64 = 4033.0 / 4096.0;
const STRAIGHT_TO_BARS: f64 = 3784.0 / 4096.0;
/// He walks against it for this long first, with no pause longer than that.
const PUSHES_AFTER: u32 = 32;
const PAUSE: u32 = 4;

/// What he does at the wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Push,
    Back,
    Through,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shove {
    stage: Stage,
    play: Play,
    /// The bars that let him in.
    bars: Option<Sieve>,
}

/// For how many ticks he has walked against a wall, and since when he does not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Against {
    ticks: u32,
    missed: u32,
}

impl Against {
    fn tick(&mut self, against: bool) -> bool {
        self.missed = if against { 0 } else { self.missed + 1 };
        if self.missed > PAUSE {
            *self = Self::default();
        }
        self.ticks += u32::from(against);
        self.ticks >= PUSHES_AFTER
    }
}

impl FrameState {
    /// The wall that he faces straight, close ahead, and whether it is bars. Those of the
    /// next unit count as his own do.
    fn wall_ahead(&self) -> Option<(Sieve, bool)> {
        let mut from = self.player_position()?;
        from[UP] += self.player_moves.pelvis;
        let ahead = step_along(2 * REACH, self.player_facing?);
        let mut to = from;
        (to[HORIZONTAL_A], to[HORIZONTAL_B]) = (from[HORIZONTAL_A] + ahead[0], from[HORIZONTAL_B] + ahead[1]);
        let solids = self.solids.iter().filter(|(id, _)| !self.cast.away(**id)).map(|(_, solid)| solid.as_ref());
        let hits = [&self.world.collision, &self.walls_beyond].into_iter().chain(solids).filter_map(|walls| walls.line_face(from, to));
        let (part, normal) = hits.min_by(|one, other| one.0.total_cmp(&other.0))?;
        let gratings = self.world.gratings.iter().chain([&self.gratings_beyond]).filter_map(|gratings| gratings.line_face(from, to));
        let bars = gratings.into_iter().any(|(at, _)| at - part < 1e-6);
        let long = normal.iter().map(|&side| (side as f64).powi(2)).sum::<f64>().sqrt();
        let into: f64 = [0, 1, 2].iter().map(|&axis| normal[axis] as f64 / long * f64::from(to[axis] - from[axis]) / REACH as f64).sum();
        if into.abs() < if bars { STRAIGHT_TO_BARS } else { STRAIGHT } {
            return None;
        }
        // Its front is where he is.
        let unit = normal.map(|side| (-side as f64 / long * into.signum() * 4096.0).round() as i32);
        let at = [0, 1, 2].map(|axis| from[axis] + (f64::from(to[axis] - from[axis]) * part).round() as i32);
        Some((Sieve { normal: unit, at }, bars))
    }

    /// He is where bars would let him through.
    fn may_melt(&self) -> bool {
        self.player_abilities & THROUGH_BARS != 0 && self.realm.player_plane() == Plane::Spectral
    }

    /// The bars that he could go through now.
    pub(super) fn at_bars(&self) -> bool {
        self.may_melt() && self.wall_ahead().is_some_and(|(_, bars)| bars)
    }

    /// Whether something that is not of the room stands ahead.
    fn ahead_is_free(&self) -> bool {
        let (Some(at), Some(facing)) = (self.player_position(), self.player_facing) else { return false };
        let ahead = step_along(2 * FREE, facing);
        let mut from = at;
        from[UP] += self.player_moves.pelvis;
        let to = [from[0] + ahead[0], from[1] + ahead[1], from[2]];
        let mut solids = self.solids.iter().filter(|(id, _)| !self.cast.away(**id));
        !solids.any(|(_, solid)| solid.line_face(from, to).is_some()) && !self.body_in_the_way(at, [to[0], to[1], at[2]])
    }

    /// One tick of it. `true` while he is at it.
    pub(super) fn tick_shove(&mut self, player: LiveId) -> bool {
        let moves = Arc::clone(&self.player_moves);
        let Some(clips) = moves.shoves.as_ref() else { return false };
        let [right, forward] = self.current_input.stick();
        let pushes = right != 0 || forward != 0;
        let start = |stage: Stage, serial: u64| Play::new(clips[stage as usize].clips[0], &clips[stage as usize].motion, false, serial);
        let Some(mut shove) = self.player_shove.take() else {
            let walks = matches!(self.stride, Stride::Start(_) | Stride::Walk | Stride::Pace(_) | Stride::Creep { low: false, .. });
            let could = walks && pushes && self.free() && self.puppet.is_none() && !self.player_health.dying();
            let against = could && self.wall_ahead().is_some();
            if self.player_against.tick(against) && against {
                self.player_against = Against::default();
                self.stride = Stride::Still;
                self.climb_plays += 1;
                self.player_shove = Some(Shove { stage: Stage::Push, play: start(Stage::Push, self.climb_plays), bars: None });
                return true;
            }
            return false;
        };
        // Without the stick he gives up, but not once he is in the bars.
        if self.player_health.dying() || !self.player_grounded || !pushes && shove.stage != Stage::Through {
            return false;
        }
        if shove.stage == Stage::Push && shove.bars.is_none() && self.may_melt() {
            shove.bars = self.wall_ahead().filter(|(_, bars)| *bars && self.ahead_is_free()).map(|(sieve, _)| sieve);
        }
        let travel = shove.play.advance(&clips[shove.stage as usize].motion);
        let step = self.carry(travel);
        if let Some(mut at) = self.player_position() {
            if shove.stage == Stage::Through {
                (at[HORIZONTAL_A], at[HORIZONTAL_B]) = (at[HORIZONTAL_A] + step[0], at[HORIZONTAL_B] + step[1]);
            } else if shove.bars.is_none() {
                at = self.swept(at, [step[0], step[1], 0]);
            }
            self.set_player_at(player, at);
        }
        if shove.play.ended {
            shove = match (shove.stage, shove.bars) {
                (Stage::Push, Some(sieve)) => {
                    let way = pose::binary_yaw_from_direction(-sieve.normal[0] as f32, -sieve.normal[1] as f32);
                    if let Some(yaw) = way {
                        self.player_facing = Some((yaw.round() as i64) & 0xfff);
                        self.player_yaw = Some(pose::rotation_from_binary_angles(0.0, 0.0, yaw));
                        self.player_yaw_binary = Some(yaw);
                    }
                    self.player_carry = [0; 2];
                    self.climb_plays += 1;
                    Shove { stage: Stage::Through, play: start(Stage::Through, self.climb_plays), bars: shove.bars }
                }
                (Stage::Push, None) => {
                    self.climb_plays += 1;
                    Shove { stage: Stage::Back, play: start(Stage::Back, self.climb_plays), bars: None }
                }
                (Stage::Through, _) => {
                    self.player_deeds |= near::BARS;
                    return true;
                }
                (Stage::Back, _) => return true,
            };
        }
        self.player_shove = Some(shove);
        true
    }

    pub(super) fn shove_clip(&self) -> Option<PlayerClip> {
        let shove = self.player_shove.as_ref()?;
        let gait = &self.player_moves.shoves.as_ref()?[shove.stage as usize];
        Some(PlayerClip { serial: shove.play.serial(), sections: Some(gait.clips), leave_frames: 3, ..PlayerClip::once(gait.clips[0], gait.blend) })
    }

    /// The bars that he is going through.
    pub fn sieve(&self) -> Option<Sieve> {
        self.player_shove?.bars
    }

    pub(super) fn shift_shove(&mut self, by: [i32; 3]) {
        if let Some(sieve) = self.player_shove.as_mut().and_then(|shove| shove.bars.as_mut()) {
            sieve.at = [0, 1, 2].map(|axis| sieve.at[axis] + by[axis]);
        }
    }
}
