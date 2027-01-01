//! Raziel dies: he wakes before the Elder God (`docs/notes/player-health.md`
//! §3c).

use super::{FrameState, UP};
use crate::engine::doorway::Doorway;
use crate::engine::realm::Realm;
use crate::engine::scenes::PlayerOrder;
use crate::engine::soundscape::Cue;
use crate::engine::weather::Air;

/// Where he wakes: at the place where a game begins.
const HOME: &str = "under1";
/// How long the picture turns at least, in ticks: 66 steps of a clock that has
/// 30 in a second.
const AWAY: u32 = 132;
/// The kind of a fade from black, and the frames until he sees again.
const FADE: i32 = 10;
const WAKES: i32 = 32;

/// How far he is on his way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Passing {
    /// Ticks left until he can be put there.
    Away(u32),
    Over,
}

impl FrameState {
    /// He dies and is taken away. All stays as it is seen while the picture turns.
    pub(super) fn perish(&mut self) {
        if self.passing_away.is_some() {
            return;
        }
        self.passing_away = Some(Passing::Away(AWAY));
        self.cue(self.player_position().into_iter().flat_map(Cue::dies));
    }

    /// He is in the spectral realm with half his health, out of sight.
    fn is_gone(&mut self) {
        self.player_health.perish();
        self.reaver_goes();
        self.drop_weapon(None);
        self.player_hold = None;
        self.realm = Realm::settled_spectral();
        self.apply_realm_geometry();
        self.abroad.stage.air = Air::default();
        self.obey_scene(PlayerOrder::Fade(FADE, WAKES));
    }

    /// The world stands still while he is taken away. Returns whether it does.
    pub(super) fn tick_passing(&mut self) -> bool {
        let Some(Passing::Away(left)) = self.passing_away.filter(|_| self.guest_view.is_none()) else { return false };
        self.passing_away = Some(if left > 1 { Passing::Away(left - 1) } else { Passing::Over });
        if left <= 1 {
            self.is_gone();
        }
        true
    }

    /// Whether he is on his way, and the units around stand still too.
    pub(super) fn is_away(&self) -> bool {
        matches!(self.passing_away, Some(Passing::Away(_)))
    }

    /// For how many ticks the picture has turned, while it does.
    pub fn turned(&self) -> Option<u32> {
        match self.passing_away? {
            Passing::Away(left) => Some(AWAY - left),
            Passing::Over => None,
        }
    }

    /// The way home, once.
    pub(super) fn way_home(&mut self) -> Option<Doorway> {
        self.passing_away.take_if(|passing| *passing == Passing::Over)?;
        Some(Doorway { target: HOME.into(), home: true, corner: self.player_position()?, ..Doorway::default() })
    }

    /// Where a game begins in this unit, and the way he looks there.
    pub fn home(&self) -> Option<([i32; 3], i16)> {
        let placed = &self.world.placed;
        let record = placed.record(placed.by_name(super::PLAYER_NAME).first().copied()?)?;
        Some((record.position.map(i32::from), record.rotation[UP]))
    }

    /// He wakes there and stands.
    pub fn wake(&mut self) {
        let Some((place, yaw)) = self.home() else { return };
        self.let_go();
        self.stand_still();
        self.place_player(place);
        self.face_player(((i64::from(yaw) - 1024) & 0xfff) as f32);
        (self.camera, self.player_before, self.player_stood) = (None, None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{frame, tick};
    use super::*;

    #[test]
    fn he_dies_once_the_world_waits_and_the_way_home_opens() {
        let mut frame = frame();
        tick(&mut frame, 0);
        frame.obey_scene(PlayerOrder::Perish);
        let at = frame.player_position().expect("a player");
        for index in 1..=u64::from(AWAY) {
            assert!(frame.take_crossing().is_none() && frame.is_away(), "{index}");
            assert_eq!((frame.turned(), frame.fade().black()), (Some(index as u32 - 1), 0.0));
            frame.obey_scene(PlayerOrder::Perish);
            tick(&mut frame, index);
        }
        let heard: Vec<_> = frame.take_sound_cues().iter().map(|cue| (cue.sound, cue.pitch)).collect();
        assert_eq!(heard, [(0x1d9, 50), (0x1d9, 25), (0x12, -220), (0x1d9, 50)], "once");
        assert_eq!((frame.turned(), frame.player_position(), frame.fade().black()), (None, Some(at), 1.0));
        let door = frame.take_crossing().expect("the way home");
        assert_eq!((door.target.as_str(), door.home, door.corner), (HOME, true, at));
        assert!(frame.take_crossing().is_none());
        assert!(!frame.is_away());
    }
}
