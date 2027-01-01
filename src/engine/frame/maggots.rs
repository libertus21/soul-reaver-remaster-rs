//! What a monster leaves behind now and then: a maggot, energy for the glyphs
//! that is there for ten seconds (`docs/notes/player-health.md` §5b).

use super::{DeferredSpawn, FrameState};
use crate::engine::cast::Manner;
use crate::engine::fading;
use crate::engine::live::LiveId;
use crate::engine::pickups::{Gift, Pickup};
use crate::engine::realm::Plane;
use crate::engine::weapons::Missile;

/// The models of the two: the second one gives more.
pub const NAMES: [&str; 2] = ["eaggot", "eaggots"];
/// What their files say of them, when they are there.
pub type Kinds = [Option<(Pickup, Manner)>; 2];

/// It stays so many frames of 1/30 s, and goes bit by bit in the last ones.
const STAYS: i32 = 300;
const GOES_IN: i32 = 30;
/// It comes this much a frame.
const COMES: i32 = 0x40;
/// It looks this far over itself for the floor.
const OVER: i32 = 0x9E;
/// With none of the glyphs there is no energy about.
const GLYPHS: u32 = 0xFC_0000;

/// One that is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Maggot {
    /// What its file says of it.
    kind: (Pickup, Manner),
    spectral: bool,
    left: i32,
    haze: i32,
    falls: Option<Missile>,
}

impl Maggot {
    fn new(kind: (Pickup, Manner), spectral: bool) -> Self {
        Self { kind, spectral, left: STAYS, haze: fading::ALL, falls: Some(Missile::dropped()) }
    }

    /// A frame later. Whether it is still there.
    fn frame(&mut self) -> bool {
        self.left -= 1;
        self.haze = if self.left < GOES_IN { fading::ALL - self.left * fading::ALL / GOES_IN } else { (self.haze - COMES).max(0) };
        self.left >= 0
    }
}

impl FrameState {
    /// What the files of the two say of them.
    pub fn furnish_maggots(&mut self, kinds: Kinds) {
        self.maggot_kinds = kinds;
    }

    /// A monster leaves one here, in its realm.
    pub(super) fn leave_maggot(&mut self, at: [i32; 3], second: bool, spectral: bool) {
        let Some(kind) = self.maggot_kinds[usize::from(second)] else { return };
        if !self.knows_glyphs() {
            return;
        }
        let maggot = Some(Maggot::new(kind, spectral));
        self.spawn_queue.push(DeferredSpawn { maggot, ..DeferredSpawn::plain(NAMES[usize::from(second)], at, [0; 3]) });
    }

    pub(super) fn maggot_born(&mut self, id: LiveId, maggot: Maggot) {
        let (pickup, manner) = maggot.kind;
        self.cast.born(id, manner);
        self.pickups.insert(id, pickup);
        self.maggots.insert(id, maggot);
        self.newcomers += 1;
    }

    fn knows_glyphs(&self) -> bool {
        self.player_view().abilities & GLYPHS != 0
    }

    /// Before his first glyph the levels have no energy either.
    pub(super) fn hide_energy(&mut self) {
        if self.knows_glyphs() {
            return;
        }
        let energy = self.pickups.iter().filter(|(_, pickup)| matches!(pickup.gift, Gift::Energy(_)));
        for id in energy.map(|(id, _)| *id).collect::<Vec<_>>() {
            // It is not one that he has taken.
            self.cast.leave(id);
            self.forget_pickup(id);
        }
    }

    /// They fall, come and go, in their own realm.
    pub(super) fn tick_maggots(&mut self) {
        let spectral = self.realm.player_plane() == Plane::Spectral;
        let frame = self.tick_index % 2 == 0;
        let mut gone = Vec::new();
        for (&id, maggot) in &mut self.maggots {
            let Ok(object) = self.live.get_mut(id) else { continue };
            object.visible = self.realm.settled().is_none_or(|plane| maggot.spectral == (plane == Plane::Spectral));
            if self.frozen || maggot.spectral != spectral {
                continue;
            }
            if let Some(travel) = maggot.falls.as_mut().and_then(Missile::step) {
                let [x, y, z] = object.position;
                let floor = self.world.monster_walls().ground_height(x, y, z + OVER);
                let lands = floor.filter(|&floor| z + travel[2] <= floor);
                object.position[2] = lands.unwrap_or(z + travel[2]);
                if lands.is_some() {
                    maggot.falls = None;
                }
            }
            if frame && !maggot.frame() {
                gone.push(id);
            }
        }
        gone.into_iter().for_each(|id| self.forget_pickup(id));
    }

    /// The realm that it is of, and how transparent it is there.
    pub(super) fn maggot(&self, id: LiveId) -> Option<(bool, i32)> {
        self.maggots.get(&id).map(|maggot| (maggot.spectral, maggot.haze))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{tick, world_with_floor};
    use super::*;
    use crate::engine::pickups::Energy;
    use crate::engine::monster_ghost::{tests::prey, SLUAGH};
    use crate::engine::monster_hurt::{tests::wounded, Blow};

    const FORCE: u32 = 1 << 18;

    fn ticks(frame: &mut FrameState, count: u64) {
        (0..count).for_each(|_| tick(frame, frame.tick_index + 1));
    }

    fn with_kinds(abilities: u32) -> FrameState {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        frame.give_abilities(abilities);
        let kind = |amount| Some((Pickup { gift: Gift::Energy(amount), reach: 300 }, Manner::default()));
        frame.furnish_maggots([kind(1), kind(4)]);
        ticks(&mut frame, 1);
        frame
    }

    #[test]
    fn it_falls_comes_bit_by_bit_and_is_gone_after_ten_seconds() {
        let mut frame = with_kinds(FORCE);
        frame.leave_maggot([450, 0, 500], false, false);
        ticks(&mut frame, 1);
        let (&id, _) = frame.maggots.first_key_value().expect("one");
        let at = |frame: &FrameState| frame.live.get(id).expect("there").position;
        assert_eq!((at(&frame), frame.haze(id)), ([450, 0, 500], fading::ALL as u16));
        ticks(&mut frame, 140);
        assert_eq!((at(&frame), frame.haze(id)), ([450, 0, 0], 0), "on the floor");
        ticks(&mut frame, 430);
        assert!((1..4096).contains(&frame.haze(id)), "it goes: {}", frame.haze(id));
        ticks(&mut frame, 40);
        assert!(frame.maggots.is_empty() && frame.pickups.is_empty() && frame.live.get(id).is_err());
    }

    #[test]
    fn he_takes_it_and_without_glyphs_there_is_none() {
        let mut frame = with_kinds(FORCE);
        frame.energy = Energy { now: 2, most: 8 };
        frame.leave_maggot([100, 0, 0], true, false);
        ticks(&mut frame, 3);
        assert_eq!((frame.energy.now, frame.maggots.len()), (6, 0));
        let mut frame = with_kinds(0);
        frame.leave_maggot([100, 0, 0], true, false);
        ticks(&mut frame, 3);
        assert!(frame.maggots.is_empty());
    }

    #[test]
    fn one_of_the_other_realm_waits_and_is_not_taken() {
        let mut frame = with_kinds(FORCE);
        frame.energy = Energy { now: 2, most: 8 };
        frame.leave_maggot([100, 0, 0], false, true);
        ticks(&mut frame, 700);
        let (id, maggot) = frame.maggots.first_key_value().expect("it waits");
        assert_eq!((maggot.left, frame.haze(*id), frame.energy.now), (STAYS, fading::ALL as u16, 2));
    }

    #[test]
    fn a_ghost_leaves_one_in_four_times_and_only_once() {
        let blow = Blow { from: [0, -400, 0], damage: 0x2000, push_distance: 0, push_frames: 0, fire: false };
        let left = |roll: i64| {
            let mut brain = wounded(SLUAGH);
            // Its first tick draws a number.
            brain.think([0; 3], &prey(-9000), None, &Default::default());
            assert!(brain.take_blow([0; 3], blow));
            brain.fight.roll = roll;
            brain.think([0; 3], &prey(-9000), None, &Default::default());
            let first = brain.takes_maggot().is_some();
            brain.switch(crate::engine::monster_hurt::DYING);
            brain.fight.roll = roll;
            brain.think([0; 3], &prey(-9000), None, &Default::default());
            (first, brain.takes_maggot().is_some())
        };
        assert_eq!((left(24), left(25)), ((true, false), (false, false)));
    }
}
