//! The eggs and mounds that monsters hide in (`docs/notes/monster-lurk.md`).

use super::{FrameState, UP};
use crate::engine::cast::CastOrder;
use crate::engine::live::LiveId;
use crate::engine::monster::Footing;
use crate::engine::perception::Prey;
use crate::engine::scenes::SceneClip;
use crate::engine::shatter::Splinters;

/// The clip of a den that shakes.
const SHAKES: usize = 0;

impl FrameState {
    /// The hidden ones are where their den is.
    pub(super) fn move_lurkers(&mut self, awake: &[LiveId], prey: &Prey) {
        let water = self.world.level.water;
        for id in awake {
            let Some(brain) = self.monsters.get_mut(id).filter(|brain| brain.lurk.is_hidden()) else { continue };
            let name = brain.den_name();
            let there = self.live.iter().filter(|(id, object)| Some(object.name.as_str()) == name && !self.despawn_queue.contains(id));
            let dens: Vec<_> = there.map(|(id, object)| (id, object.position)).collect();
            let has_dens = name.is_some_and(|name| !self.world.placed.by_name(name).is_empty());
            let (den, shaken) = brain.picks_den(&dens, has_dens, prey);
            if let Some((_, place)) = den {
                if let Ok(object) = self.live.get_mut(*id) {
                    object.position = place;
                }
                let hangs = self.monsters.get(id).is_some_and(|brain| !matches!(self.footing(place, &brain.setup), Footing::Ground | Footing::Water));
                self.monsters.entry(*id).and_modify(|brain| brain.hangs_there(hangs, water.is_some_and(|water| brain.hip(place[UP]) <= water)));
            }
            if let Some(shaken) = shaken {
                self.cast.obey(shaken, CastOrder::Clip(SceneClip { clip: SHAKES, ..SceneClip::default() }));
            }
        }
    }

    /// An object ends in pieces.
    pub(super) fn ends_in_pieces(&mut self, id: LiveId) {
        // The wave of fire may have burnt it already.
        if self.despawn_queue.contains(&id) {
            return;
        }
        let splinters = self.touches.get(&id).and_then(|touch| touch.splinters).unwrap_or(Splinters::PLAIN);
        self.break_up(id, splinters);
    }
}
