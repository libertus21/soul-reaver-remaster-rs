//! What comes and goes with the realm, and who appears or disappears bit by bit
//! ([`crate::engine::fading`]).

use super::FrameState;
use crate::engine::fading;
use crate::engine::live::LiveId;
use crate::engine::realm::{Plane, Realm};
use crate::engine::scene::SceneAssets;

impl FrameState {
    /// How transparent an object is now, 4096 for all.
    pub fn haze(&self, id: LiveId) -> u16 {
        let id = self.carrier(id);
        if Some(id) == self.surface_of_gate() {
            return self.gate_surface().unwrap_or(fading::ALL as u16);
        }
        let haze = if let Some(soul) = self.souls.get(&id) {
            soul.haze(&self.realm)
        } else if let Some((spectral, haze)) = self.maggot(id) {
            fading::one_realm(haze, spectral, &self.realm)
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
            _ if self.maggot(id).is_some() => self.maggot(id).map(|(spectral, _)| spectral),
            _ => self.cast.part(id).and_then(|part| part.realm),
        };
        own.is_some_and(|spectral| spectral != (plane == Plane::Spectral))
    }

    /// Whether a place is nearer to him than where the fog begins.
    pub(super) fn shows_clearly(&self, at: [i32; 3]) -> bool {
        let near = SceneAssets::own_fog(&self.world, &self.realm, &self.day)[1];
        super::within_radius(self.view.eye, at, near.into())
    }

    /// The colour behind all and of the fog, now.
    pub fn back(&self) -> [u8; 3] {
        self.back.unwrap_or_else(|| SceneAssets::own_back(&self.world, &self.day)[0])
    }

    /// The colour behind all goes on from `back`.
    pub fn begin_back(&mut self, back: [u8; 3]) {
        self.back = Some(back);
    }

    /// The monsters fade also while they do nothing.
    pub(super) fn tick_fades(&mut self) {
        let frame = self.tick_index % 2 == 0;
        if frame && self.player.is_some() {
            let [material, spectral] = SceneAssets::own_back(&self.world, &self.day);
            self.back = Some(Realm::back_follows(self.back.unwrap_or(material), self.realm.back_color(material, spectral)));
        }
        for brain in self.monsters.values_mut() {
            brain.fades_on(&self.realm, frame);
        }
    }
}
