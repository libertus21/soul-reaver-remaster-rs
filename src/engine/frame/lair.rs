//! The bars and gates of the lair of Melchiah, whom they do not stop while he is
//! a ghost ([`crate::engine::melchiah`]), and what Kain needs of the level of his
//! fight and does to Raziel in it ([`crate::engine::kain`]).

use super::{FrameState, Paced, PlayerClip, PlayerJump, FALL_CLIP};
use crate::engine::collision::{face_normal, Body, CollisionMesh};
use crate::engine::dissolve::Sieve;
use crate::engine::live::LiveId;
use crate::engine::kain::{BURNED_CLIP, WEAPON};
use crate::engine::melchiah::GATE;
use crate::engine::monster::MonsterBrain;

/// His clip while Dumah holds him, at half its speed, and the frames into and out of it.
const STUNNED_CLIP: usize = 128;
const STUNNED_BLENDS: [u8; 2] = [3, 12];

impl FrameState {
    /// The gates as they stand now, when he is here.
    pub(super) fn gates_of_melchiah(&self) -> Vec<CollisionMesh> {
        if self.world.bars.is_none() {
            return Vec::new();
        }
        let gates = self.solids.iter().filter(|(id, _)| !self.cast.away(**id) && self.live.get(**id).is_ok_and(|object| object.name.trim_end_matches('_') == GATE));
        gates.map(|(_, gate)| CollisionMesh::clone(gate)).collect()
    }

    /// Kain is of a small unit beside the one of the fight, whose marks are
    /// `shift` away from this one's.
    pub(super) fn show_marks(&mut self, marks: &[([i32; 3], u16)], shift: [i32; 3]) {
        for brain in self.monsters.values_mut() {
            brain.sees_marks(|| marks.iter().map(|(at, mark)| (std::array::from_fn(|axis| at[axis] + shift[axis]), *mark)).collect());
        }
    }

    /// Raziel can do nothing for so many ticks.
    pub(super) fn hold_him(&mut self, ticks: u64) {
        self.player_held_for = self.player_held_for.max(ticks);
    }

    /// A stamp or a blow of Dumah stops him for so many ticks. One who is held already
    /// is not held longer, and in the air it does nothing, but for a ghost that falls:
    /// he stops there and falls on. With his hands on something it waits.
    pub(super) fn stun_him(&mut self, ticks: u64) {
        let climbs = self.player_climb.is_some() || self.player_ledge.is_some() || self.player_swim.is_some();
        let busy = self.player_rite.is_some() || self.player_stab.is_some() || self.puppet.is_some() || self.gate().is_some();
        if ticks == 0 || self.player.is_none() || self.player_held_for > 0 || self.player_health.dying() || climbs || busy {
            return;
        }
        if self.puts_off_blows() || self.player_grip.is_some() {
            self.stun_waits = Some(ticks);
            return;
        }
        if self.player_jump.is_some() {
            let falls = matches!(self.player_jump, Some(PlayerJump::Air { .. })) && self.player_air_clip.is_some_and(|clip| clip.clip == FALL_CLIP.clip);
            if falls && self.player_health.value() < crate::engine::player_health::BAR {
                let angle = self.player_facing.unwrap_or(1024);
                self.drops_everything();
                self.player_jump = Some(PlayerJump::Air { speed: 0, angle, control: 0 });
                self.player_air_clip = Some(FALL_CLIP);
            }
            return;
        }
        self.drops_everything();
        self.climb_plays += 1;
        (self.player_held_for, self.player_stunned) = (ticks, Some((self.climb_plays, 0)));
    }

    /// The stop that waited, once his hands are free.
    pub(super) fn tick_stun_that_waits(&mut self) {
        if !self.puts_off_blows()
            && self.player_grip.is_none()
            && let Some(ticks) = self.stun_waits.take()
        {
            self.stun_him(ticks);
        }
    }

    pub(super) fn stunned_clip(&self) -> Option<PlayerClip> {
        let (serial, ticks) = self.player_stunned?;
        let paced = Some(Paced { first: 0, clock: ticks * 25 });
        let [enter, leave_frames] = STUNNED_BLENDS;
        Some(PlayerClip { leave_frames, serial, paced, ..PlayerClip::looped(STUNNED_CLIP, enter) })
    }

    /// The light of Kain is on him: he loses that, drops what he does and shakes in it
    /// until it lets him go.
    pub(super) fn burn_him(&mut self, damage: Option<i64>) {
        let Some(damage) = damage else { return };
        if self.player.is_none() {
            self.guest_burned = Some(damage);
            return;
        }
        if self.player_rite.is_some() || self.player_stab.is_some() {
            return;
        }
        self.hit_player(damage);
        if self.player_held_for > 0 && !self.player_health.dying() && self.puppet.is_none() {
            self.drops_everything();
            self.climb_plays += 1;
            self.player_burned = Some((self.climb_plays, 0));
        }
    }

    /// His clip in the light is of the model of Kain, at half its speed.
    pub(super) fn burned_clip(&self) -> Option<PlayerClip> {
        let (serial, ticks) = self.player_burned?;
        let paced = Some(Paced { first: 0, clock: ticks * 25 });
        Some(PlayerClip { leave_frames: 12, serial, paced, ..PlayerClip::looped(BURNED_CLIP, 0) })
    }

    /// A monster drains his health: `0x1000` is as much as he loses by himself.
    pub(super) fn drain_him(&mut self, amount: i64) {
        if amount == 0 || self.player_rite.is_some() {
        } else if self.player.is_some() {
            self.player_health.environment(self.realm.player_plane(), amount);
            self.reaver_goes();
        } else {
            self.guest_drains += amount;
        }
    }

    /// Kain and his sword, while he is between two places.
    pub(super) fn veiled(&self) -> [Option<LiveId>; 2] {
        let him = self.monsters.iter().find(|(_, brain)| brain.vanished()).map(|(id, _)| *id);
        [him, him.and_then(|_| self.sword_of_kain()).map(|(sword, ..)| sword)]
    }

    /// The Soul Reaver hangs from Kain while he is there.
    pub(super) fn sword_of_kain(&self) -> Option<(LiveId, LiveId, usize, [i32; 3])> {
        let (id, bone) = self.monsters.iter().find_map(|(id, brain)| Some((*id, brain.kain()?.grip())))?;
        let named = |id: &LiveId| self.live.get(*id).is_ok_and(|object| object.name.trim_end_matches('_') == WEAPON);
        let sword = self.cast.roles().map(|(_, id)| id).find(named)?;
        Some((sword, id, bone, [0; 3]))
    }
}

/// Tell him whether he is among bars or in a gate, or runs into them with the spheres
/// that `was` there before. The plane of the light is that of the first face that one of
/// them touches.
pub(super) fn feels_bars(brain: &mut MonsterBrain, gates: &[CollisionMesh], bars: &CollisionMesh, was: &[([i32; 3], i32)], at: [i32; 3], step: [i32; 2], body: Body) {
    let to = [at[0] + step[0], at[1] + step[1], at[2]];
    let now = brain.body(to);
    let face = bars.meets(was, &now);
    let gate = gates.iter().any(|gate| gate.meets(was, &now).is_some());
    if brain.is_ghost() == Some(true) {
        brain.among_bars(gate || face.is_some());
    } else if gate || to != at && blocked(gates, at, to, body) {
        brain.meets_bars(at, None);
    } else if let Some([a, b, c]) = face {
        brain.meets_bars(at, Sieve::facing(face_normal(a, b, c), a));
    }
}

/// Whether one of the gates is in the way.
pub(super) fn blocked(gates: &[CollisionMesh], from: [i32; 3], to: [i32; 3], body: Body) -> bool {
    gates.iter().any(|gate| stops(gate, from, to, body))
}

fn stops(walls: &CollisionMesh, from: [i32; 3], to: [i32; 3], body: Body) -> bool {
    let to = [to[0], to[1], from[2]];
    walls.sweep(from, [to[0] - from[0], to[1] - from[1], 0], body) != to
}
