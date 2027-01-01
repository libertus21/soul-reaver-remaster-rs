//! Raziel sucks the soul of a human that is alive (`docs/notes/souls.md` §5). It stands
//! before him (state 27) while its soul goes into him. Let go in time it collapses
//! and comes to itself a minute later; else it falls dead, with no soul left to rise.

use crate::engine::monster::{MonsterBrain, TICKS_PER_SECOND};
use crate::engine::monster_hurt::{DYING, STUNNED};
use crate::engine::perception;
use crate::engine::soundscape::Cue;
use crate::engine::soul::HUMAN_JUICE;

/// He ends this far from it, and it has to be this little aside, above or below.
pub const APART: i64 = 220;
pub const ARC: i64 = 0x2AA;
/// State 27 of a human. Of a vampire it is another one.
pub const SIPPED: i32 = 27;
/// Its clips: while he sucks, as it collapses, and while it lies there.
const SIPS: usize = 0x25;
const COLLAPSES: usize = 0x1E;
const LIES: usize = 5;
/// With less health than this, or on its knees, it cannot resist.
const FRAIL: i64 = 0x1000;
/// With less soul than this it dies at his first pull.
const LAST: i64 = 0x2000;
/// What a whole soul has, by kind and variant, and after it has recovered.
const VILLAGER: i64 = 0x4000;
const FIGHTER: [i64; 2] = [0x5000, 0x6000];
const RECOVERED: i64 = 0x4000;
/// It takes 5000 ms to suck in all that it has as he begins.
const LASTS_MS: i64 = 5000;
const FRAME_MS: i64 = 33;
/// How long it lies there.
const FAINT: u64 = 60 * TICKS_PER_SECOND;

/// The soul of a living human.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Sip {
    /// What is left of it, once he has taken some.
    juice: Option<i64>,
    /// In units of `0x1000`, what it had as he began.
    had: i64,
    ticks: u64,
    faint: bool,
    wakes_at: u64,
    emptied: bool,
    gulps: bool,
}

/// What he gets in a frame, and how hard his pad shakes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Draught {
    pub juice: i16,
    pub shakes: i32,
}

impl MonsterBrain {
    fn whole_soul(&self) -> i64 {
        if self.is_villager() { VILLAGER } else { FIGHTER[usize::from(self.setup.variant_index != 0)] }
    }

    /// He can suck its soul out of it.
    pub fn open_to_a_sip(&self) -> bool {
        self.mortal() && !self.defeated() && !self.petrified() && (self.health() <= FRAIL || self.on_its_knees())
    }

    /// He pulls at it.
    pub fn is_sipped(&mut self) {
        let juice = *self.sip.juice.get_or_insert(self.whole_soul());
        if juice < LAST {
            self.emptied();
        } else {
            self.switch(SIPPED);
        }
    }

    /// He sucks at it now.
    pub fn sipped(&self) -> bool {
        self.mortal() && self.state() == SIPPED
    }

    /// He lets go of it, and it collapses.
    pub fn is_spared(&mut self) {
        if self.sipped() {
            self.sip.faint = true;
            self.switch(STUNNED);
        }
    }

    /// The entry of state 27.
    pub(super) fn starts_to_give(&mut self) {
        (self.sip.had, self.sip.ticks) = (self.sip.juice.unwrap_or(0) >> 12, 0);
        if !self.play_action(SIPS, false) {
            self.stand();
        }
    }

    /// State 27: it looks at him, and he gets some of its soul in each frame.
    pub(super) fn gives(&mut self, position: [i32; 3]) -> Option<Draught> {
        self.face(perception::facing_toward(position, self.conduct.him));
        self.sip.ticks += 1;
        if self.sip.ticks % 2 != 0 {
            return None;
        }
        let part = (self.sip.had << 12) * FRAME_MS / LASTS_MS;
        let left = (self.sip.juice.unwrap_or(0) - part).max(0);
        self.sip.juice = Some(left);
        if left == 0 {
            self.sip.gulps = true;
            self.emptied();
        }
        let shakes = 0x80 - (left << 7) / (self.sip.had << 12).max(1);
        Some(Draught { juice: part as i16, shakes: shakes as i32 })
    }

    fn emptied(&mut self) {
        (self.sip.juice, self.sip.emptied) = (Some(0), true);
        self.loses_all();
        self.switch(DYING);
    }

    /// Its death comes of that, and it only falls over.
    pub(super) fn is_emptied(&self) -> bool {
        self.sip.emptied
    }

    /// The sound of the last of it.
    pub fn takes_gulp(&mut self, at: [i32; 3]) -> Option<Cue> {
        std::mem::take(&mut self.sip.gulps).then(|| Cue::swallowed(at))
    }

    /// It has collapsed and lies there.
    pub(super) fn is_faint(&self) -> bool {
        self.sip.faint
    }

    /// The entry of state 9 when he lets go of it.
    pub(super) fn collapses(&mut self) {
        self.sip.wakes_at = self.clock() + FAINT;
        if !self.play_action(COLLAPSES, false) {
            self.stand();
        }
    }

    /// State 9 meanwhile. Then it gets up as any that was stunned.
    pub(super) fn lies_faint(&mut self, playing: bool) {
        if !playing && !self.play_action(LIES, true) {
            self.stand();
        }
        if self.clock() > self.sip.wakes_at {
            (self.sip.faint, self.sip.juice) = (false, Some(RECOVERED));
        }
    }

    /// What rises from its dead body: a quarter of what it had left.
    pub(super) fn leftover(&self) -> i16 {
        self.sip.juice.map_or(HUMAN_JUICE, |left| (left / 4).min(HUMAN_JUICE.into()) as i16)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_hurt::{tests::wounded, Blow, DEAD};

    pub(crate) fn villager() -> MonsterBrain {
        let mut brain = wounded(0x8008);
        let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.variants[0].combat.as_mut().expect("combat").health = 0x800;
        brain
    }

    fn live(brain: &mut MonsterBrain, ticks: usize) -> i64 {
        (0..ticks).filter_map(|_| brain.think([0; 3], &prey(-220), None, &CollisionMesh::default()).gives).map(|draught| i64::from(draught.juice)).sum()
    }

    #[test]
    fn only_a_frail_human_or_one_on_its_knees_gives_its_soul() {
        assert!(villager().open_to_a_sip());
        assert!(!wounded(0x4008).open_to_a_sip(), "a hunter that is well");
        assert!(!wounded(0x42).open_to_a_sip());
        let mut hunter = wounded(0x4008);
        assert!(hunter.take_blow([0; 3], Blow { from: [0, -400, 0], damage: 0x1000, push_distance: 0, push_frames: 4, fire: false }));
        assert!(hunter.open_to_a_sip());
        let mut stone = villager();
        stone.switch(crate::engine::monster_hurt::PETRIFIED);
        assert!(!stone.open_to_a_sip());
    }

    #[test]
    fn he_has_its_whole_soul_in_five_seconds_and_none_rises() {
        let mut brain = villager();
        brain.is_sipped();
        let mut got = 0;
        let ticks = (1..1000).find(|_| (got += live(&mut brain, 1), !brain.sipped()).1).expect("it ends");
        assert!((300..=308).contains(&ticks), "{ticks}");
        assert!((0x4000..0x4000 + 200).contains(&got), "{got:#x}");
        assert!(brain.takes_gulp([0; 3]).is_some() && brain.takes_gulp([0; 3]).is_none());
        live(&mut brain, 60);
        assert_eq!((brain.state(), brain.soul()), (DEAD, None));
        assert!(brain.fades(), "nothing comes back to its body");
    }

    #[test]
    fn let_go_it_collapses_for_a_minute_and_then_has_a_whole_soul_again() {
        let mut brain = villager();
        brain.is_sipped();
        let got = live(&mut brain, 100);
        assert!((0x1400..0x1600).contains(&got), "a third: {got:#x}");
        brain.is_spared();
        live(&mut brain, 3590);
        assert!(brain.state() == STUNNED && brain.is_faint() && !brain.grabbable());
        live(&mut brain, 100);
        assert!(!brain.defeated() && brain.state() != STUNNED);
        brain.is_sipped();
        assert!(brain.sipped());
    }

    #[test]
    fn a_second_time_too_soon_it_dies_at_once() {
        let mut brain = villager();
        brain.is_sipped();
        live(&mut brain, 200);
        brain.is_spared();
        live(&mut brain, 10);
        assert!(brain.open_to_a_sip());
        brain.is_sipped();
        assert_eq!(live(&mut brain, 60), 0);
        assert_eq!((brain.state(), brain.soul()), (DEAD, None));
    }

    #[test]
    fn killed_meanwhile_it_leaves_a_quarter_of_what_it_had_left() {
        let mut brain = villager();
        brain.is_sipped();
        live(&mut brain, 200);
        assert!(brain.take_blow([0; 3], Blow { from: [0, -400, 0], damage: 0x1000, push_distance: 0, push_frames: 4, fire: false }));
        assert!(!brain.sipped());
        live(&mut brain, 60);
        let juice = brain.soul().expect("a soul");
        assert!((0x500..0x600).contains(&juice), "{juice:#x}");
    }
}
