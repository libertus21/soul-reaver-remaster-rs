//! What a blow does to Raziel besides the health it takes
//! (`docs/notes/player-health.md` section 3c).

use super::*;
use crate::engine::monster_fight::Play;
use crate::engine::perception;
use crate::player_moves::PlayerMoves;

/// A blow over this is a strong one: he stands and bends. A light one throws him back.
const LIGHT: i64 = 0x1000;
/// How far he turns to who struck him in a tick: `0x100` in a frame.
const TURN: i64 = 0x80;

/// He reels from a blow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flinch {
    /// Where what struck him was.
    pub from: [i32; 3],
    /// Which of his two clips it is, the one of a light blow first.
    which: usize,
    play: Play,
}

impl Flinch {
    fn start(moves: &PlayerMoves, damage: i64, from: [i32; 3], serial: u64) -> Option<Self> {
        let which = usize::from(damage > LIGHT);
        let gait = moves.flinches[which].as_ref()?;
        Some(Self { from, which, play: Play::new(gait.clips[0], &gait.motion, false, serial) })
    }
}

impl FrameState {
    /// A blow for `damage` from `from`. Returns whether it took its health now.
    pub fn strike_player(&mut self, damage: i64, from: [i32; 3]) -> bool {
        // Nothing hurts him while he uses a power of a glyph or finishes somebody.
        if self.player_rite.is_some() || self.player_stab.is_some() {
            return false;
        }
        if self.puts_off_blows() {
            if self.player_health.can_be_hit() {
                self.blow_waits.get_or_insert((damage, from));
            }
            return false;
        }
        if !self.hit_player(damage) {
            return false;
        }
        self.reels(damage, from);
        true
    }

    /// With his hands on an object he feels a blow only when he is done.
    pub(super) fn puts_off_blows(&self) -> bool {
        self.player_use.is_some() || self.player_hold.is_some() || self.player_lift.as_ref().is_some_and(|lift| lift.hands == crate::engine::weapons::Hands::Take)
    }

    /// The blow that waited, once he is done.
    pub(super) fn tick_blow_that_waits(&mut self) {
        if !self.puts_off_blows()
            && let Some((damage, from)) = self.blow_waits.take()
        {
            self.strike_player(damage, from);
        }
    }

    /// It ends whatever he was doing. In the water, at a ledge and while Dumah holds
    /// him it only hurts.
    fn reels(&mut self, damage: i64, from: [i32; 3]) {
        let holds_on = self.player_swim.is_some() || self.player_ledge.is_some();
        if holds_on || self.player_stunned.is_some() || self.puppet.is_some() || self.gate().is_some() || self.player_health.dying() {
            return;
        }
        if let Some(grip) = self.player_grip.take() {
            let facing = self.player_facing.unwrap_or(1024);
            self.throw_monster(grip.monster, facing, [crate::engine::grip::DROP_POWER, crate::engine::grip::THROW_LIFT]);
        }
        if self.player_climb.is_some() {
            self.leaves_wall();
            return;
        }
        let moves = Arc::clone(&self.player_moves);
        let Some(flinch) = Flinch::start(&moves, damage, from, self.climb_plays + 1) else { return };
        self.climb_plays += 1;
        self.drops_everything();
        self.player_flinch = Some(flinch);
    }

    /// He leaves off whatever he was doing, with nobody in his grip.
    pub(super) fn drops_everything(&mut self) {
        self.player_flinch = None;
        self.player_drops = None;
        (self.player_swing, self.player_toss, self.player_force, self.player_look) = (None, None, None, None);
        (self.player_devour, self.player_shove, self.player_lift) = (None, None, None);
        // In the air he goes no farther, and falls from there.
        (self.player_jump, self.player_air_clip, self.player_vertical_velocity) = (None, None, 0);
        self.player_glide_requested = false;
        self.player_crouching = false;
        self.player_moving = false;
        self.player_carry = [0; 2];
        self.stride = Stride::Still;
    }

    /// One tick of it: he turns to what struck him, and his clip carries him. Only
    /// the crouch button cuts it short. Returns the step.
    pub(super) fn tick_flinch(&mut self) -> Option<[i32; 2]> {
        let mut flinch = self.player_flinch.take()?;
        let moves = Arc::clone(&self.player_moves);
        let gait = moves.flinches[flinch.which].as_ref()?;
        let at = self.player_position()?;
        if self.player_health.dying() {
            return None;
        }
        if self.player_grounded && self.current_input.is_pressed(InputButton::Crouch) {
            self.sink();
            return Some([0; 2]);
        }
        let toward = (perception::facing_toward(at, flinch.from) - 0x400) & 0xfff;
        let facing = approach(self.player_facing.unwrap_or(toward), toward, TURN);
        self.player_facing = Some(facing);
        let step = self.carry(flinch.play.advance(&gait.motion));
        let falls = !self.player_grounded && self.player_vertical_velocity < FALL_STATE_BELOW;
        if !flinch.play.ended && !falls {
            self.player_flinch = Some(flinch);
        } else if !self.player_grounded {
            self.player_jump = Some(PlayerJump::Air { speed: 0, angle: facing, control: 0 });
            self.player_air_clip = Some(FALL_CLIP);
        }
        Some(step)
    }

    pub(super) fn flinch_clip(&self) -> Option<PlayerClip> {
        let flinch = self.player_flinch.as_ref()?;
        let gait = self.player_moves.flinches[flinch.which].as_ref()?;
        Some(PlayerClip { serial: flinch.play.serial(), leave_frames: 3, ..PlayerClip::once(gait.clips[0], gait.blend) })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{tick, world_with_floor};
    use super::*;
    use crate::monster_moves::MonsterClip;
    use crate::player_moves::Gait;

    /// He stands, and both clips take him 200 back in ten frames.
    fn standing() -> FrameState {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        let gait = |clip: usize| Gait {
            clips: [clip; 3],
            blend: 0,
            looping: false,
            motion: MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: (0..=10).map(|key| [0, 20 * key, 0]).collect() },
        };
        frame.set_player_moves(PlayerMoves { flinches: [Some(gait(125)), Some(gait(56))], ..Default::default() });
        for index in 0..5 {
            tick(&mut frame, index);
        }
        frame
    }

    #[test]
    fn dumah_stops_him_for_a_while_and_not_in_a_jump() {
        let mut frame = standing();
        frame.stun_him(180);
        assert_eq!(clip(&frame), Some(128));
        frame.stun_him(500);
        let before = frame.player_health.value();
        frame.strike_player(0x2000, [0, -500, 0]);
        assert!(frame.player_health.value() < before, "it hurts");
        let held = (5..).take_while(|&index| {
            tick(&mut frame, index);
            clip(&frame) == Some(128)
        });
        assert_eq!(held.count(), 179, "not longer, and he does not reel");
        frame.player_jump = Some(PlayerJump::Air { speed: 0, angle: 0, control: 0 });
        frame.stun_him(180);
        assert_eq!((frame.player_held_for, clip(&frame) == Some(128)), (0, false));
    }

    fn clip(frame: &FrameState) -> Option<usize> {
        frame.player_clip().map(|clip| clip.clip)
    }

    #[test]
    fn a_blow_turns_him_to_who_struck_him_and_throws_him_back() {
        for (damage, which) in [(0x1000, 125), (0x1001, 56)] {
            let mut frame = standing();
            let was = frame.player_position().unwrap();
            assert!(frame.strike_player(damage, [was[0] + 1000, was[1], was[2]]));
            assert!(!frame.strike_player(damage, was), "a second one does not count");
            assert_eq!(clip(&frame), Some(which));
            frame.queue_input(InputEvent::press(InputButton::Forward));
            (5..24).for_each(|index| tick(&mut frame, index));
            assert_eq!(clip(&frame), Some(which), "the stick does not end it");
            assert_eq!(frame.player_facing, Some(0));
            assert!(frame.player_position().unwrap()[0] < was[0] - 100, "{:?}", frame.player_position());
            (24..28).for_each(|index| tick(&mut frame, index));
            assert_ne!(clip(&frame), Some(which));
        }
    }

    #[test]
    fn the_crouch_button_cuts_it_short() {
        let mut frame = standing();
        assert!(frame.strike_player(0x1000, [1000, 0, 0]));
        tick(&mut frame, 5);
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        tick(&mut frame, 6);
        assert!(frame.player_flinch.is_none() && frame.player_crouching);
    }

    #[test]
    fn with_his_hands_on_a_thing_he_feels_it_later() {
        let mut frame = standing();
        let health = frame.player_health();
        frame.blow_waits = Some((0x1000, [1000, 0, 0]));
        tick(&mut frame, 5);
        assert!(frame.player_flinch.is_some() && frame.player_health() <= health - 20_000 && frame.blow_waits.is_none());
    }
}
