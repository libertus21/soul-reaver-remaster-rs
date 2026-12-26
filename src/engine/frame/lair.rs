//! The bars and gates of the lair of Melchiah, whom they do not stop while he is
//! a ghost ([`crate::engine::melchiah`]).

use super::FrameState;
use crate::engine::collision::{Body, CollisionMesh};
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
