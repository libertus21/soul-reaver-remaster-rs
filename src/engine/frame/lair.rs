//! The bars and gates of the lair of Melchiah, whom they do not stop while he is
//! a ghost ([`crate::engine::melchiah`]), and what Kain needs of the level of his
//! fight and does to Raziel in it ([`crate::engine::kain`]).

use super::FrameState;
use crate::engine::collision::{Body, CollisionMesh};
use crate::engine::live::LiveId;
use crate::engine::kain::WEAPON;
use crate::engine::melchiah::GATE;
use crate::engine::monster::MonsterBrain;

impl FrameState {
    /// The gates as they stand now, when he is here.
    pub(super) fn gates_of_melchiah(&self) -> Vec<CollisionMesh> {
        if self.world.bars.is_none() {
            return Vec::new();
        }
        let gates = self.solids.iter().filter(|(id, _)| !self.cast.away(**id) && self.live.get(**id).is_ok_and(|object| object.name.trim_end_matches('_') == GATE));
        gates.map(|(_, gate)| gate.clone()).collect()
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

/// Tell him whether he is among bars, or runs into them.
pub(super) fn feels_bars<'a>(brain: &mut MonsterBrain, mut bars: impl Iterator<Item = &'a CollisionMesh>, at: [i32; 3], step: [i32; 2], body: Body) {
    let ghost = brain.is_ghost() == Some(true);
    let step = if ghost && step == [0; 2] { [1, 0] } else { step };
    let to = [at[0] + step[0], at[1] + step[1], at[2]];
    let touches = to != at && bars.any(|bars| stops(bars, at, to, body));
    if ghost {
        brain.among_bars(touches);
    } else if touches {
        brain.meets_bars();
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
