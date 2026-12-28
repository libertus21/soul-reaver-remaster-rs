//! Which monsters know of one another (`docs/notes/monster-combat.md` §8e).

use super::FrameState;
use crate::engine::live::LiveId;
use crate::engine::perception::Prey;

impl FrameState {
    /// Each `sluagh` looks where the others are.
    pub(super) fn gather_flocks(&mut self, awake: &[LiveId]) {
        let flocks: Vec<LiveId> = awake.iter().filter(|id| self.monsters[id].flocks()).copied().collect();
        let places: Vec<_> = flocks.iter().filter_map(|&id| Some((id, self.live.get(id).ok()?.position))).collect();
        let here: Vec<_> = places.iter().filter(|(id, _)| !self.monsters[id].defeated()).copied().collect();
        for (id, at) in places {
            let kin = here.iter().filter(|(other, _)| *other != id).map(|(_, place)| *place);
            if let Some(brain) = self.monsters.get_mut(&id) {
                brain.sees_allies(at, kin);
            }
        }
    }

    /// The `calls` of this tick reach the monsters of the kinds that they name.
    pub(super) fn carry_calls(&mut self, calls: &[(LiveId, u32)], awake: &[LiveId], prey: &Prey) {
        for (caller, kinds) in calls {
            for id in awake.iter().filter(|id| *id != caller) {
                let Some((brain, object)) = self.monsters.get_mut(id).zip(self.live.get(*id).ok()) else { continue };
                if brain.setup.model_flags & kinds != 0 {
                    brain.hears_call(object.position, prey);
                }
            }
        }
    }
}
