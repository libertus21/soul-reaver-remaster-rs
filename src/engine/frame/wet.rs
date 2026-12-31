//! What the surface of the water shows of who goes through it, and the bubbles
//! that Raziel leaves in it (`docs/notes/water.md` §6).

use super::{AQUATIC, FrameState, LiveId, UP};
use crate::engine::realm::{MORPH_DONE, Plane};
use crate::engine::soundscape::Cue;
use crate::engine::swim::{Breath, TREAD_DEPTH, WADE_DEPTH};

/// The surface counts this far under his feet, or as far as he fell in the frame.
const UNDER_FEET: i32 = 0x80;
/// The same for a monster, and over its feet on the ground and in the air.
const ABOUT_MONSTER: i32 = 100;
const OVER_FLYING: i32 = 400;
/// Who moves up or down more than this in a frame splashes.
const SPLASHES_FROM: i32 = 0x14;
/// Nobody moves this far in a frame: he was put there.
const PLACED: i32 = 1000;
/// Only a window takes them, so without one the oldest go.
const KEPT: usize = 64;

/// Where somebody goes through the surface in one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wave {
    pub at: [i32; 3],
    /// How many lights it puts there. Standing on the ground there are two.
    pub lights: u8,
    pub splashes: bool,
}

/// What a window shows of the water.
#[derive(Clone, Debug, Default)]
pub struct Wet {
    pub waves: Vec<Wave>,
    pub breaths: Vec<Breath>,
    /// How high each one was in the last frame, and whether it was under water.
    was: std::collections::BTreeMap<LiveId, (i32, bool)>,
}

impl Wet {
    /// What there is since the last call.
    fn take(&mut self) -> (Vec<Wave>, Vec<Breath>) {
        (std::mem::take(&mut self.waves), std::mem::take(&mut self.breaths))
    }
}

impl FrameState {
    pub fn take_wet(&mut self) -> (Vec<Wave>, Vec<Breath>) {
        self.wet.take()
    }

    /// Once in a frame of the original, which is two ticks.
    pub(super) fn tick_wet(&mut self) {
        let Some(water) = self.world.level.water.filter(|_| self.tick_index.is_multiple_of(2)) else { return };
        let was = std::mem::take(&mut self.wet.was);
        let morphs = self.realm.morph_time() != MORPH_DONE;
        let shows = !morphs && self.realm.player_plane() == Plane::Material;
        let mut waves = Vec::new();
        if let Some((player, at)) = self.player.zip(self.player_position()) {
            let (before, swam) = was.get(&player).copied().unwrap_or((at[UP], self.player_swim.is_some()));
            let rise = Some(at[UP] - before).filter(|rise| rise.abs() < PLACED).unwrap_or(0);
            self.wet.was.insert(player, (at[UP], self.player_swim.is_some()));
            let breath = match &self.player_swim {
                Some(_) if !swam => Some(Breath::PLUNGE),
                Some(swim) => swim.breath(rise),
                None => (!morphs && rise < 0 && before > water && at[UP] < water).then_some(Breath::FEET_IN),
            };
            self.wet.breaths.extend(breath);
            let span = match &self.player_swim {
                Some(swim) => Some(swim.pelvis()[UP]).map(|pelvis| [pelvis + TREAD_DEPTH, pelvis - 4 * WADE_DEPTH]),
                None if self.player_climb.is_some() || self.player_ledge.is_some() => None,
                None => Some([at[UP] + self.player_moves.pelvis, at[UP] - UNDER_FEET.max(-rise)]),
            };
            if let Some(height) = span.filter(|_| shows).and_then(|span| self.surface(at, span)) {
                let lights = 1 + u8::from(self.player_grounded && self.player_swim.is_none());
                waves.push(Wave { at: [at[0], at[1], height], lights, splashes: rise.abs() > SPLASHES_FROM });
            }
        }
        let mut sinks = Vec::new();
        for (&id, brain) in &self.monsters {
            let Some(object) = self.live.get(id).ok().filter(|object| object.visible) else { continue };
            if !shows || brain.setup.model_flags & AQUATIC != 0 || brain.is_rahab() {
                continue;
            }
            let at = object.position;
            let under = at[UP] + brain.setup.moves.as_ref().map_or(0, |moves| moves.pelvis) <= water;
            let (before, swam) = was.get(&id).copied().unwrap_or((at[UP], under));
            self.wet.was.insert(id, (at[UP], under));
            if under {
                sinks.extend((!swam).then_some(Cue::sinks(at)));
                continue;
            }
            let rise = Some(at[UP] - before).filter(|rise| rise.abs() < PLACED).unwrap_or(0);
            let over = if brain.flying() { OVER_FLYING } else { ABOUT_MONSTER };
            if let Some(height) = self.surface(at, [at[UP] + over.max(-rise), at[UP] - ABOUT_MONSTER]) {
                waves.push(Wave { at: [at[0], at[1], height], lights: 1, splashes: rise.abs() > SPLASHES_FROM });
            }
        }
        self.cue(sinks);
        // Whoever splashes, it sounds at Raziel.
        if waves.iter().any(|wave| wave.splashes) {
            self.cue(self.player_position().map(Cue::splash));
        }
        self.wet.waves.extend(waves);
        let (waves, breaths) = (self.wet.waves.len().saturating_sub(KEPT), self.wet.breaths.len().saturating_sub(KEPT));
        self.wet.waves.drain(..waves);
        self.wet.breaths.drain(..breaths);
    }

    /// How high a face of the water is over or under `at`, between the heights
    /// `[top, bottom]`, with nothing solid over it.
    fn surface(&self, at: [i32; 3], [top, bottom]: [i32; 2]) -> Option<i32> {
        let room = &self.world.room;
        let heights = room.water.iter().filter_map(|&number| {
            let number = number as usize;
            let group = room.face_groups.get(number).and_then(|&group| room.groups.get(usize::from(group)));
            let offset = group.map_or([0; 3], |group| group.offset);
            let corners = (*room.faces.get(number)?).map(|corner| room.vertices.get(corner as usize).copied().unwrap_or_default());
            height_in([at[0] - offset[0], at[1] - offset[1]], corners).map(|height| height + offset[UP])
        });
        let height = heights.filter(|height| (bottom..=top).contains(height)).max()?;
        let line = |height| [at[0], at[1], height];
        self.world.collision.line_face(line(top), line(height)).is_none().then_some(height)
    }
}

/// How high a triangle is at a place, if it covers it.
fn height_in(at: [i32; 2], corners: [[i32; 3]; 3]) -> Option<i32> {
    let across = |a: [i32; 3], b: [i32; 3]| i64::from(a[0] - at[0]) * i64::from(b[1] - at[1]) - i64::from(a[1] - at[1]) * i64::from(b[0] - at[0]);
    let [a, b, c] = corners;
    let parts = [across(b, c), across(c, a), across(a, b)];
    let whole: i64 = parts.iter().sum();
    let covers = whole != 0 && parts.iter().all(|part| part * whole.signum() >= 0);
    covers.then(|| (0..3).map(|corner| parts[corner] * i64::from(corners[corner][UP])).sum::<i64>().div_euclid(whole) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_covers_what_is_over_it() {
        let slope = [[0, 0, 0], [100, 0, 100], [0, 100, 0]];
        assert_eq!(height_in([50, 10], slope), Some(50));
        assert_eq!(height_in([50, 10], [slope[0], slope[2], slope[1]]), Some(50), "from either side");
        assert_eq!(height_in([80, 80], slope), None);
    }
}
