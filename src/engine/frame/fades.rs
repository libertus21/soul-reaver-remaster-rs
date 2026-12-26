//! What comes and goes with the realm, and who appears or disappears bit by bit
//! ([`crate::engine::fading`]).

use super::FrameState;
use crate::engine::fading;
use crate::engine::live::LiveId;
use crate::engine::realm::Plane;

impl FrameState {
    /// How transparent an object is now, 4096 for all.
    pub(super) fn haze(&self, id: LiveId) -> u16 {
        let haze = if let Some(soul) = self.souls.get(&id) {
            soul.haze(&self.realm)
        } else if let Some(brain) = self.monsters.get(&id) {
            brain.haze(&self.realm)
        } else if let Some((_, holder, ..)) = self.sword_of_kain().filter(|(sword, ..)| *sword == id) {
            return self.haze(holder);
        } else {
            self.cast.part(id).and_then(|part| part.realm).map_or(0, |spectral| fading::one_realm(0, spectral, &self.realm))
        };
        haze.clamp(0, fading::ALL) as u16
    }

    /// It is of the realm that the world is not in.
    pub(super) fn elsewhere(&self, id: LiveId) -> bool {
        let Some(plane) = self.realm.settled() else { return false };
        let own = match (self.souls.get(&id), self.monsters.get(&id)) {
            (Some(soul), _) => Some(soul.spectral),
            (_, Some(brain)) => brain.realm(),
            _ => self.cast.part(id).and_then(|part| part.realm),
        };
        own.is_some_and(|spectral| spectral != (plane == Plane::Spectral))
    }

    /// Whether a place is nearer to him than where the fog begins.
    pub(super) fn shows_clearly(&self, at: [i32; 3]) -> bool {
        let near = crate::engine::scene::SceneAssets::own_fog(&self.world, &self.realm, &self.day)[1];
        super::within_radius(self.view.eye, at, near.into())
    }

    /// The monsters fade also while they do nothing.
    pub(super) fn tick_fades(&mut self) {
        let frame = self.tick_index % 2 == 0;
        for brain in self.monsters.values_mut() {
            brain.fades_on(&self.realm, frame);
        }
    }
}
