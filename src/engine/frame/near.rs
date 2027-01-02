//! What Raziel has near him to use, and what he has done at least once: the
//! scripts of the tutorial ask for both (`docs/notes/event-runtime.md`).

use super::{FrameState, InputButton, PlayerView, Stride};
use crate::engine::blocks;
use crate::engine::hint::Hint;
use crate::engine::realm::Plane;
use crate::engine::weapons::{Means, TossStage};
use crate::engine::player_health;

/// Bits of both words. A bit of the first is on while he could do it here.
pub const BLOCK: u32 = 1 << 0;
pub const ROLL: u32 = 1 << 1;
pub const SWITCH: u32 = 1 << 2;
pub const DOOR: u32 = 1 << 3;
pub const WEAPON: u32 = 1 << 4;
pub const MONSTER: u32 = 1 << 5;
pub const STUNNED: u32 = 1 << 6;
pub const SPEAR: u32 = 1 << 7;
pub const TORCH: u32 = 1 << 8;
pub const AIM: u32 = 1 << 9;
pub const FORCE: u32 = 1 << 10;
pub const GATE: u32 = 1 << 11;
pub const PORTAL: u32 = 1 << 13;
pub const SLOW: u32 = 1 << 14;
pub const BARS: u32 = 1 << 16;
/// He has heard that a warp gate is closed.
pub const REFUSED: u32 = 1 << 17;

/// The mark in the middle of a warp gate, and how near it he has to be.
const GATE_MARK: &str = "warpg";
const GATE_REACH: i64 = 0x100;
/// How near a monster counts, and how far above or below.
const MONSTER_REACH: i64 = 0x780;
const MONSTER_HEIGHT: i64 = 0x200;
/// The advice to shift, which no script shows.
const SHIFT_ADVICE: i32 = 12;

impl FrameState {
    /// Nothing holds him: he stands, walks or crouches.
    pub(super) fn free(&self) -> bool {
        self.player_grounded
            && self.player_jump.is_none()
            && self.player_swing.is_none()
            && self.player_use.is_none()
            && self.player_hold.is_none()
            && self.player_lift.is_none()
            && self.player_devour.is_none()
            && self.player_grip.is_none()
            && self.player_stab.is_none()
            && self.player_shove.is_none()
    }

    /// Blocks, doors, switches and the rest of the things belong to the material realm. Once the
    /// world has changed to the other he can do nothing with them.
    pub(super) fn reaches_things(&self) -> bool {
        self.realm.world_plane() == Plane::Material
    }

    /// Something heavy keeps his hands from blocks, doors and switches.
    pub(super) fn is_laden(&self) -> bool {
        self.held_weapon().is_some_and(|weapon| weapon.class == crate::engine::weapons::HEAVY)
    }

    /// Something by him makes the action button the one to use things, and not to strike.
    fn has_a_use(&self, at: [i32; 3]) -> bool {
        let facing = (self.player_facing.unwrap_or(1024) + 0x400) & 0xfff;
        self.block_in_front(at, blocks::PUSHED, blocks::GRAB_REACH, blocks::GRAB_HEIGHT).is_some()
            || self.block_in_front(at, blocks::FLIPPED, blocks::FLIP_REACH, blocks::FLIP_HEIGHT).is_some()
            || self.at_bars()
            || self.switch_to_use(at).is_some()
            || self.fixture_in_reach(at, facing).is_some()
            || self.warp_mark(at).is_some()
    }

    /// On his way he comes to a stop before he uses what is by him, and hears nothing
    /// until he stands. Without a sound he does not use it. A weapon at his feet he takes
    /// as he walks. Returns whether he is not at it yet.
    pub(super) fn comes_to_use(&mut self) -> bool {
        let still = matches!(self.stride, Stride::Still);
        if self.told == Some(InputButton::Action) {
            let stands = self.free() && still;
            self.told = self.told.filter(|_| self.free() && !still);
            self.current_input = self.current_input.only(InputButton::Action).without_press(InputButton::Action);
            if stands {
                self.current_input = self.current_input.with_press(InputButton::Action);
            }
            return !stands;
        }
        let Some(at) = self.player_position().filter(|_| self.current_input.is_pressed(InputButton::Action) && self.free() && !self.is_low()) else {
            return false;
        };
        let takes = self.player_held.is_none() && self.realm.player_plane() == Plane::Material && self.weapon_in_reach(at).is_some();
        let stops = matches!(self.stride, Stride::Stop(_));
        match self.stride {
            Stride::Walk | Stride::Pace(_) if takes => true,
            Stride::Walk | Stride::Pace(_) | Stride::Stop(_) if stops && takes || self.has_a_use(at) => {
                self.told = Some(InputButton::Action);
                self.current_input = self.current_input.only(InputButton::Action).without_press(InputButton::Action);
                true
            }
            Stride::Creep { .. } if !takes && self.has_a_use(at) => {
                self.current_input = self.current_input.without_press(InputButton::Action);
                true
            }
            _ => false,
        }
    }

    /// Where the thing is that he could use now, for the mark over it
    /// (`docs/notes/advice.md`): what a script waits for goes first.
    pub fn to_use(&self) -> Option<[i32; 3]> {
        let at = self.player_position()?;
        if !self.free() || self.gate().is_some() || self.puppet.is_some() || self.player_health.dying() {
            return None;
        }
        let hands = !self.is_laden();
        let facing = (self.player_facing.unwrap_or(1024) + 0x400) & 0xfff;
        let place = |id| self.live.get(id).ok().map(|object| object.position);
        self.script_place
            .or_else(|| self.block_in_front(at, blocks::PUSHED, blocks::GRAB_REACH, blocks::GRAB_HEIGHT).filter(|_| hands).map(|(_, place)| place))
            .or_else(|| self.switch_to_use(at).filter(|_| hands).map(|(place, _)| place))
            .or_else(|| self.fixture_in_reach(at, facing).map(|(found, _)| found.at))
            .or_else(|| self.warp_mark(at).map(|(place, _)| place))
            .or_else(|| {
                let empty = self.player_held.is_none() && self.realm.player_plane() == Plane::Material;
                place(self.weapon_in_reach(at).filter(|_| empty)?.1)
            })
    }

    /// What he could do where he stands.
    pub(super) fn near(&self) -> u32 {
        let (Some(player), Some(at)) = (self.player, self.player_position()) else { return 0 };
        let mut near = 0;
        let mut mark = |bit, there: bool| near |= if there { bit } else { 0 };
        let material = self.realm.player_plane() == Plane::Material;
        // A scene that has him is no way of standing.
        let free = self.free() && self.puppet.is_none();
        let stands = free && !self.player_crouching && !self.player_moving && self.player_toss.is_none();
        let block = |kind, reach, height| self.block_in_front(at, kind, reach, height).is_some();
        mark(BLOCK, stands && block(blocks::PUSHED, blocks::GRAB_REACH, blocks::GRAB_HEIGHT));
        mark(ROLL, free && self.player_crouching && block(blocks::FLIPPED, blocks::FLIP_REACH, blocks::FLIP_HEIGHT));
        if let Some((_, door)) = self.switch_to_use(at).filter(|_| stands) {
            mark(if door { DOOR } else { SWITCH }, true);
        }
        let empty = self.player_held.is_none();
        mark(WEAPON, free && empty && material && !self.player_crouching && self.weapon_in_reach(at).is_some());
        mark(MONSTER, self.monster_in_reach(at));
        mark(STUNNED, empty && self.blade().is_none() && material && self.monster_to_grab(at).is_some());
        if let Some(means) = self.means().filter(|&means| material && means != Means::Reaver && self.monster_to_stab(at, means).is_some()) {
            mark(if means == Means::Torch { TORCH } else { SPEAR }, true);
        }
        mark(AIM, self.player_toss.is_some() && self.player_force.is_none());
        mark(FORCE, self.has_force() || self.has_shot());
        mark(GATE, self.warp_mark(at).is_some());
        mark(SLOW, matches!(self.player_jump, Some(super::PlayerJump::Glide { .. })));
        mark(BARS, stands && self.at_bars());
        mark(PORTAL, !material && self.player_at_planar_portal(player));
        near
    }

    fn monster_in_reach(&self, at: [i32; 3]) -> bool {
        self.monsters.iter().any(|(id, brain)| {
            !brain.defeated()
                && !brain.is_untouchable()
                && !self.cast.away(*id)
                && self.live.get(*id).is_ok_and(|live| {
                    let gap = [0, 1, 2].map(|axis| i64::from(live.position[axis] - at[axis]));
                    player_health::approx_distance(gap[0], gap[1]) < MONSTER_REACH && gap[2].abs() < MONSTER_HEIGHT
                })
        }) || self.afar.iter().any(|afar| {
            let gap = [0, 1, 2].map(|axis| i64::from(afar.at[axis] - at[axis]));
            afar.reachable && !afar.down && player_health::approx_distance(gap[0], gap[1]) < MONSTER_REACH && gap[2].abs() < MONSTER_HEIGHT
        })
    }

    /// The middle of the warp gate he stands in, and which way it looks.
    pub(super) fn warp_mark(&self, at: [i32; 3]) -> Option<([i32; 3], i16)> {
        let placed = &self.world.placed;
        placed.by_name(GATE_MARK).iter().filter_map(|&slot| placed.record(slot)).find_map(|object| {
            let place = object.position.map(i32::from);
            let gap = [0, 1, 2].map(|axis| i64::from(place[axis] - at[axis]).pow(2));
            (gap.iter().sum::<i64>() < GATE_REACH.pow(2)).then_some((place, object.rotation[2]))
        })
    }

    /// Remember what he is doing now.
    pub(super) fn note_deeds(&mut self) {
        let warps = self.gate().is_some();
        let mut note = |bit, does: bool| self.player_deeds |= if does { bit } else { 0 };
        note(BLOCK, self.player_hold.is_some_and(|hold| !hold.struck()));
        note(ROLL, self.player_hold.is_some_and(|hold| hold.struck()));
        if let Some(switch) = self.player_use.as_ref().filter(|used| used.beyond.is_none()).and_then(|used| self.switches.get(&used.target())) {
            note(if switch.is_door() { DOOR } else { SWITCH }, true);
        }
        note(GATE, warps);
        note(SLOW, matches!(self.player_jump, Some(super::PlayerJump::Glide { slow: true, .. })));
        note(WEAPON, self.player_lift.as_ref().is_some_and(|lift| lift.hands == crate::engine::weapons::Hands::Take));
        note(MONSTER, self.player_swing.is_some());
        note(STUNNED, self.player_grip.is_some());
        note(SPEAR, self.player_stab.as_ref().is_some_and(|stab| !stab.fails && stab.means == Means::Staff));
        note(TORCH, self.player_stab.as_ref().is_some_and(|stab| !stab.fails && stab.means == Means::Torch));
        note(FORCE, self.player_force.is_some());
        note(AIM, self.player_force.is_none() && self.player_toss.as_ref().is_some_and(|toss| toss.stage == TossStage::Throw));
    }

    /// The advice that the game shows by itself: by a portal, until he has
    /// shifted at one.
    pub(super) fn advise(&mut self, view: &PlayerView) {
        let wanted = view.near & PORTAL != 0 && view.done & PORTAL == 0;
        match &mut self.hint {
            None if wanted => self.hint = Some(Hint::new(SHIFT_ADVICE, view.unit)),
            Some(hint) if hint.number == SHIFT_ADVICE && !wanted => hint.leave(),
            _ => {}
        }
    }
}
