//! Travelling by warp gate (`docs/notes/warp-level-selection.md`): fourteen
//! rooms in a ring. In the middle of a gate the action button looks through it,
//! left and right choose the room behind and forward walks there.

use super::{FrameState, InputButton, LiveId, PlayerClip, near};
use crate::level::TerrainGroup;
use crate::engine::doorway::{Doorway, WARP_GATE};
use crate::engine::realm::Plane;
use crate::engine::soundscape::Cue;
use crate::engine::switches::{WALK_BLEND, WALK_CLIP, WALK_SPEED};

const ROOMS: [&str; 14] = [
    "under3", "clfpil3", "huba8", "out10", "city6", "cathy58", "cathy62", "stone15", "add6", "aluka43", "fill3", "hubb4",
    "oracle1", "chrono17",
];

/// Its surface comes over the old room and goes from the new one: 15 frames each.
const FADE_TICKS: u32 = 30;
/// The object that is the surface, and its number when nothing of it is seen.
pub(super) const SURFACE: &str = "wrpface";
const CLEAR: u32 = 0x1000;
/// How far before the opening it is drawn. The levels have it up to 6 units before
/// or behind, which is too near to tell from the grey.
const AHEAD: f64 = 8.0;
/// The grey over a room whose own gate is off.
const GREY: u32 = 0x28;
/// The parts of the level that a gate shows once it is on.
const LIT_PARTS: [i16; 2] = [2, 6];
/// He walks for 75 frames.
const WALK_TICKS: u32 = 150;

/// What the unit behind the gate answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Beyond {
    /// It is not loaded.
    Unknown,
    /// Its own gate was never switched on.
    Asleep,
    Awake,
}

/// What its surface does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Surface {
    /// It comes over the room that was seen.
    Covers,
    /// It hides the gate until the next room is loaded.
    Waits,
    /// It goes from the new room.
    Clears,
    Gone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    /// The room it goes to, as an index of [`ROOMS`]: the one it stands in once
    /// he has let go.
    room: usize,
    surface: Surface,
    /// How long the surface does that.
    ticks: u32,
    /// What the room that is seen now answers.
    beyond: Beyond,
    held: bool,
    /// How much longer he walks through it.
    walk: Option<u32>,
    /// This tick he pushes at a closed room, for the first time.
    refused: bool,
}

impl Gate {
    fn to(room: usize) -> Self {
        Self { room, surface: Surface::Covers, ticks: 0, beyond: Beyond::Unknown, held: true, walk: None, refused: false }
    }

    /// The other room is there, all of it.
    fn open(&self) -> bool {
        self.surface == Surface::Gone
    }

    fn turn(&mut self, room: usize) {
        (self.room, self.surface, self.ticks) = (room, Surface::Covers, 0);
    }

    /// How much of the way the surface has come or gone, of [`CLEAR`].
    fn part(&self) -> u32 {
        CLEAR * (self.ticks.min(FADE_TICKS) / 2) / (FADE_TICKS / 2)
    }

    /// How transparent the surface is. `None` when it is not there.
    fn surface(&self) -> Option<u16> {
        match self.surface {
            Surface::Covers => Some((CLEAR - self.part()) as u16),
            Surface::Waits => Some(0),
            Surface::Clears => Some(self.part() as u16),
            Surface::Gone => None,
        }
    }

    /// The grey in the place of the room, when its gate is off.
    fn grey(&self) -> Option<u8> {
        let part = match self.surface {
            Surface::Covers => CLEAR - self.part(),
            Surface::Waits => 0,
            Surface::Clears => self.part(),
            Surface::Gone => CLEAR,
        };
        (self.beyond == Beyond::Asleep).then_some((part * GREY / CLEAR) as u8)
    }
}

/// The room `by` places on from `room`, without `here`.
fn turned(room: usize, by: usize, here: usize) -> usize {
    let next = (room + by) % ROOMS.len();
    if next == here { (next + by) % ROOMS.len() } else { next }
}

fn aim(doorways: &mut [Doorway], target: &str) {
    for door in doorways.iter_mut().filter(|door| door.warp) {
        door.target = target.to_string();
    }
}

impl FrameState {
    /// The gate that he holds.
    pub fn gate(&self) -> Option<&Gate> {
        self.gate.as_ref().filter(|gate| gate.held)
    }

    /// How transparent the surface of the gate of this unit is. `None` when it is
    /// not there.
    pub fn gate_surface(&self) -> Option<u16> {
        self.gate.and_then(|gate| gate.surface())
    }

    /// The object that is the surface of the gate, while it does something.
    pub(super) fn surface_of_gate(&self) -> Option<LiveId> {
        self.gate?;
        self.cast.who(*self.world.placed.by_name(SURFACE).first()?)
    }

    /// The grey that hides the room behind the gate.
    pub fn gate_grey(&self) -> Option<u8> {
        self.gate.and_then(|gate| gate.grey())
    }

    /// Somebody sees this unit through a gate.
    pub fn seen_through_gate(&mut self) {
        self.gate_seen = true;
    }

    /// The parts of the level as the scripts have them, with those of a gate that is
    /// on or that is seen through another one.
    pub(super) fn with_gate(&self, groups: &[TerrainGroup]) -> Vec<TerrainGroup> {
        let mut groups = groups.to_vec();
        if (self.gate_awake || self.gate_seen) && self.warp_room().is_some() {
            groups.iter_mut().filter(|group| LIT_PARTS.contains(&group.id)).for_each(|group| group.flags &= !(TerrainGroup::HIDDEN | TerrainGroup::OPEN));
        }
        groups
    }

    /// The room that he looks at through the gate. Each tick it is told what is
    /// there.
    pub fn gate_target(&self) -> Option<&'static str> {
        self.gate.as_ref().filter(|gate| gate.walk.is_none() && gate.surface != Surface::Covers && Some(gate.room) != self.warp_room()).map(|gate| ROOMS[gate.room])
    }

    pub fn look_through_gate(&mut self, beyond: Beyond) {
        if let Some(gate) = &mut self.gate {
            gate.beyond = beyond;
        }
    }

    /// Whether a script has switched on the gate of this unit.
    pub fn gate_awake(&self) -> bool {
        self.gate_awake
    }

    /// Whether he has just pushed at a closed room, never before.
    pub fn gate_refused(&self) -> bool {
        self.gate.is_some_and(|gate| gate.refused)
    }

    /// Let go of the gate. It closes on its own.
    pub(super) fn leave_gate(&mut self) {
        if let Some(gate) = &mut self.gate {
            (gate.held, gate.walk, gate.refused) = (false, None, false);
        }
    }

    /// He came out in the other room: the gate he left closes, and he walks on.
    pub(super) fn through_gate(&mut self, left: &mut Self) {
        aim(&mut left.world.doorways, WARP_GATE);
        if self.gate.is_some_and(|gate| gate.walk.is_none()) {
            self.gate = None;
        }
    }

    /// The surface goes on, whether he holds the gate or not.
    pub(super) fn tick_gate_surface(&mut self) {
        let Some(mut gate) = self.gate.filter(|gate| gate.walk.is_none()) else { return };
        let here = self.warp_room();
        let own = Some(gate.room) == here;
        gate.ticks += 1;
        match gate.surface {
            Surface::Covers if gate.ticks > FADE_TICKS => {
                aim(&mut self.world.doorways, if own { WARP_GATE } else { ROOMS[gate.room] });
                gate.beyond = Beyond::Unknown;
                (gate.surface, gate.ticks) = (if own { Surface::Clears } else { Surface::Waits }, 0);
            }
            Surface::Waits if gate.beyond != Beyond::Unknown => (gate.surface, gate.ticks) = (Surface::Clears, 0),
            Surface::Clears if gate.ticks > FADE_TICKS && own && !gate.held => {
                self.gate = None;
                return;
            }
            Surface::Clears if gate.ticks > FADE_TICKS => (gate.surface, gate.ticks) = (Surface::Gone, 0),
            _ => {}
        }
        if gate.open() && !gate.held {
            // It covers the room that he leaves and clears with nothing behind.
            match here {
                Some(here) => gate.turn(here),
                None => return self.gate = None,
            }
        }
        self.gate = Some(gate);
    }

    /// One tick of it. Returns the world step while he is at it.
    pub(super) fn tick_gate(&mut self, player: LiveId) -> Option<[i32; 2]> {
        let Some(mut gate) = self.gate.filter(|gate| gate.held) else { return self.enter_gate(player) };
        if let Some(left) = gate.walk {
            if left == 0 {
                self.leave_gate();
                return Some([0; 2]);
            }
            gate.walk = Some(left - 1);
            self.gate = Some(gate);
            return Some(self.carry([0, -WALK_SPEED, 0]));
        }
        gate.refused = false;
        let held = |button| self.current_input.is_held(button);
        if self.current_input.is_pressed(InputButton::Action) || self.current_input.is_pressed(InputButton::Crouch) {
            self.leave_gate();
            self.cue(self.player_position().map(Cue::gate_left));
            return Some([0; 2]);
        }
        if gate.open() {
            let by = if held(InputButton::Right) {
                1
            } else if held(InputButton::Left) {
                ROOMS.len() - 1
            } else {
                0
            };
            if by != 0 {
                let here = self.warp_room().unwrap_or(gate.room);
                gate.turn(turned(gate.room, by, here));
                self.cue(self.player_position().map(Cue::gate_turned));
            } else if held(InputButton::Forward) {
                // The gate behind has to be on too.
                if gate.beyond == Beyond::Awake {
                    gate.walk = Some(WALK_TICKS);
                    self.player_carry = [0; 2];
                    if ROOMS[gate.room] == ROOMS[0] && self.realm.player_plane() == Plane::Material {
                        self.realm.request_shift();
                        self.player_health.shifted_from(Plane::Material);
                        self.cue(self.player_position().map(Cue::shift));
                    }
                } else {
                    // He is told so once.
                    gate.refused = self.player_deeds & near::REFUSED == 0;
                    self.player_deeds |= near::REFUSED;
                }
            }
        }
        self.gate = Some(gate);
        Some([0; 2])
    }

    fn enter_gate(&mut self, player: LiveId) -> Option<[i32; 2]> {
        if !self.current_input.is_pressed(InputButton::Action) || self.near() & near::GATE == 0 || self.is_low() || self.player_swing.is_some() {
            return None;
        }
        let here = self.warp_room()?;
        let at = self.player_position()?;
        let (place, yaw) = self.warp_mark(at)?;
        self.player_facing = Some((i64::from(yaw) - 0x400) & 0xfff);
        if let Ok(object) = self.live.get_mut(player) {
            object.position = [place[0], place[1], at[2]];
        }
        self.cue(self.player_position().map(Cue::gate_entered));
        // One that is off lets him go at once.
        if !self.gate_awake {
            return Some([0; 2]);
        }
        let next = turned(here, 1, here);
        self.gate = Some(match self.gate {
            // It was closing: it goes on with the room that it has or was leaving.
            Some(gate) if gate.room != here => Gate { held: true, ..gate },
            Some(gate) if gate.surface == Surface::Covers => Gate { held: true, room: next, ..gate },
            _ => Gate::to(next),
        });
        self.climb_plays += 1;
        self.place_surface();
        Some([0; 2])
    }

    /// The surface goes to the side of the opening that he stands on.
    fn place_surface(&mut self) {
        let (Some(id), Some(at)) = (self.surface_of_gate(), self.player_position()) else { return };
        let Ok(object) = self.live.get_mut(id) else { return };
        let before = self.world.doorways.iter().filter(|door| door.warp).find_map(|door| door.before(object.position, at, AHEAD));
        object.position = before.unwrap_or(object.position);
    }

    /// The number of this unit among the rooms.
    fn warp_room(&self) -> Option<usize> {
        ROOMS.iter().position(|room| room.eq_ignore_ascii_case(&self.world.level.name))
    }

    pub(super) fn gate_clip(&self) -> Option<PlayerClip> {
        self.gate?.walk?;
        Some(PlayerClip { serial: self.climb_plays, ..PlayerClip::looped(WALK_CLIP, WALK_BLEND) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rooms_go_round_without_the_one_he_is_in() {
        assert_eq!(turned(0, 1, 0), 1);
        assert_eq!(turned(1, 13, 0), 13, "over his own");
        assert_eq!(turned(13, 1, 0), 1);
        assert_eq!(turned(5, 13, 0), 4);
    }
}
