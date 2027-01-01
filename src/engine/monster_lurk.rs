//! Monsters that hide in an object of the level, an egg or a mound of earth, and
//! burst out of it (`docs/notes/monster-lurk.md`).

use crate::engine::live::LiveId;
use crate::engine::glyphs;
use crate::engine::monster::{MonsterBrain, CRAWLER, TICKS_PER_SECOND};
use crate::engine::monster_ambush::SPRINGING;
use crate::engine::monster_burrow::SKINNER;
use crate::engine::monster_fight::distance;
use crate::engine::monster_hurt::{Exposure, Spell, FALLING};
use crate::engine::perception::{Prey, Sensed, HEARD};

pub const LURKING: i32 = 26;
/// The clip that it bursts out with.
const BURSTS_OUT: usize = 0x1C;
/// Which object each kind hides in, as its model numbers them.
const DENS: [&str; 4] = ["moregg", "eggsac", "wcegg", "mound"];
/// It shakes them this long after the last time, or up to this much later, ms.
const SHAKES_AFTER: u64 = 2000;
const SHAKES_WITHIN: i64 = 0x1000;
/// How fast a `wallcr` goes ahead as it falls out of its egg, per 1/30 s.
pub const DRIFT: i64 = 15;

/// An object that it can hide in, and where.
pub type Den = (LiveId, [i32; 3]);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Lurk {
    hidden: bool,
    shakes_at: u64,
    /// The one it is in, and whether nothing is under it there.
    den: Option<Den>,
    hangs: bool,
    /// It is in the water there.
    wet: bool,
    drifts: bool,
    /// The level has some, or had.
    has_dens: bool,
    breaks: Option<LiveId>,
    left: bool,
}

impl Lurk {
    pub(super) fn switches(&mut self, state: i32) {
        self.hidden &= state == LURKING;
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// Its last den is gone, and so is it.
    pub fn has_left(&self) -> bool {
        self.left
    }

    /// The den that it has just burst out of.
    pub fn takes_break(&mut self) -> Option<LiveId> {
        self.breaks.take()
    }

    /// Whether it has just begun to fall out, and goes ahead as it does.
    pub fn takes_drift(&mut self) -> bool {
        std::mem::take(&mut self.drifts)
    }
}

impl MonsterBrain {
    /// The name of what it hides in.
    pub fn den_name(&self) -> Option<&'static str> {
        DENS.get(self.setup.moves.as_ref()?.den?).copied()
    }

    /// State 26 begins.
    pub(super) fn starts_to_lurk(&mut self) {
        self.lurk.hidden = true;
        self.shakes_later();
    }

    fn shakes_later(&mut self) {
        let wait = SHAKES_AFTER + (self.fight.random() & (SHAKES_WITHIN - 1)) as u64;
        self.lurk.shakes_at = self.clock() + wait * TICKS_PER_SECOND / 1000;
    }

    /// It goes to the den near its home that is nearest to him. Now and then it
    /// shakes one of them. Returns both.
    pub fn picks_den(&mut self, dens: &[Den], has_dens: bool, prey: &Prey) -> (Option<Den>, Option<LiveId>) {
        let (home, reach) = (self.home(), i64::from(self.setup.distance_a));
        let (mut shaken, mut nearest) = (None, None);
        for &den in dens.iter().filter(|den| distance(den.1, home) < reach) {
            let gap = distance(den.1, prey.position);
            if nearest.is_none_or(|(_, least)| gap < least) {
                nearest = Some((den, gap));
            }
            // Once in 16, every 1/30 s.
            if self.clock() % 2 == 0 && self.clock() > self.lurk.shakes_at && self.fight.random() & 0xF == 0 {
                shaken = Some(den.0);
                self.shakes_later();
            }
        }
        if let (Some((_, gap)), Some(record)) = (nearest, self.sensed_mut()) {
            record.distance = gap;
        }
        (self.lurk.den, self.lurk.has_dens) = (nearest.map(|(den, _)| den), has_dens);
        (self.lurk.den, shaken)
    }

    /// Whether nothing is under it where it is now, and whether that is in the water.
    pub fn hangs_there(&mut self, hangs: bool, wet: bool) {
        (self.lurk.hangs, self.lurk.wet) = (hangs, wet);
    }

    /// Everybody sees it now, and what it was in breaks.
    fn bares_itself(&mut self) {
        self.lurk.hidden = false;
        self.lurk.breaks = self.lurk.den.map(|(id, _)| id);
    }

    fn falls_out(&mut self) {
        self.switch(FALLING);
        self.lurk.drifts = self.setup.model_flags == CRAWLER;
    }

    /// The wave of the glyph `slot` comes to it where it hides. Only three reach it.
    pub(super) fn is_found_by(&mut self, slot: usize) -> Spell {
        let burns = slot == glyphs::FIRE && self.fears(Exposure::Fire) != 0 && !self.lurk.wet;
        let spell = match slot {
            _ if burns => Spell::Burns,
            glyphs::WATER if self.fears(Exposure::Water) != 0 => Spell::Nothing,
            glyphs::FIRE | glyphs::SUNLIGHT if self.fears(Exposure::Sun) != 0 => Spell::Dazzled,
            _ => return Spell::Nothing,
        };
        self.bares_itself();
        if self.lurk.hangs {
            self.falls_out();
        }
        if burns {
            self.killed_by(Exposure::Fire);
        } else if !self.lurk.hangs {
            self.is_dazed_by(spell);
        }
        spell
    }

    /// State 26. Hidden it only waits to hear him near.
    pub(super) fn lurks(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>) {
        if !self.lurk.hidden {
            if enemy.is_some() {
                self.turn_toward(position, prey.position);
            }
            if self.fight.play.is_none_or(|play| play.ended) {
                self.takes_up(self.setup.triggered_behaviour);
            }
            return;
        }
        if self.lurk.den.is_none() && self.lurk.has_dens {
            self.lurk.left = true;
            return;
        }
        let heard = enemy.filter(|record| record.senses & HEARD != 0);
        if !self.near_its_mark(prey) && !heard.is_some_and(|record| self.near_itself(record)) {
            return;
        }
        self.bares_itself();
        self.fight.play = None;
        self.play_action(BURSTS_OUT, false);
        if self.setup.model_flags == SKINNER {
            self.lies_under();
            self.switch(SPRINGING);
        } else if self.lurk.hangs {
            self.falls_out();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster::Footing;
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_hurt::tests::wounded;
    use crate::engine::monster_hurt::{DYING, STUNNED};

    const NEAR: Den = (LiveId { index: 7, generation: 0 }, [0, -400, 0]);
    const FAR: Den = (LiveId { index: 8, generation: 0 }, [0, 700, 0]);

    fn lurker() -> MonsterBrain {
        let mut brain = wounded(10);
        let setup = &mut brain.setup;
        (setup.behaviour, setup.initial_behaviour, setup.triggered_behaviour) = (16, 16, 11);
        (setup.distance_a, setup.sense_radius) = (1000, 800);
        brain.create(Footing::Air);
        brain
    }

    /// Ticks with him at `y`; the dens that it shook.
    fn ticks(brain: &mut MonsterBrain, dens: &[Den], y: i32, bits: u8, count: usize) -> Vec<LiveId> {
        let him = prey(y);
        let mut shaken = Vec::new();
        for _ in 0..count {
            brain.refresh_senses([0; 3], &him, &CollisionMesh::default());
            if let Some(record) = brain.sensed_mut() {
                record.senses = bits;
            }
            if brain.lurk.is_hidden() {
                shaken.extend(brain.picks_den(dens, true, &him).1);
            }
            brain.think([0; 3], &him, None, &CollisionMesh::default());
        }
        shaken
    }

    #[test]
    fn it_hides_in_the_den_nearest_to_him_and_shakes_them() {
        let mut brain = lurker();
        assert!(brain.is_unseen() && brain.is_untouchable() && !brain.is_solid());
        assert_eq!(brain.picks_den(&[FAR, NEAR], true, &prey(-3000)).0, Some(NEAR));
        assert_eq!(brain.picks_den(&[FAR, NEAR], true, &prey(3000)).0, Some(FAR));
        brain.setup.distance_a = 500;
        assert_eq!(brain.picks_den(&[FAR, NEAR], true, &prey(3000)).0, Some(NEAR), "the other one is too far from its home");
        let shaken = ticks(&mut brain, &[NEAR], -3000, HEARD, 1200);
        assert!((3..=10).contains(&shaken.len()), "{shaken:?}");
        assert_eq!(brain.state(), LURKING);
    }

    #[test]
    fn it_bursts_out_when_it_hears_him_near() {
        let mut brain = lurker();
        ticks(&mut brain, &[NEAR], -1000, crate::engine::perception::SEEN, 60);
        assert!(brain.is_unseen(), "it does not hear him");
        ticks(&mut brain, &[NEAR], -1000, HEARD, 3);
        assert!(!brain.is_unseen() && !brain.is_untouchable());
        assert_eq!((brain.lurk.takes_break(), brain.lurk.takes_break()), (Some(NEAR.0), None));
        ticks(&mut brain, &[], -1000, HEARD, 300);
        assert!(brain.state() != LURKING && brain.setup.behaviour == 11 && !brain.lurk.has_left());
    }

    #[test]
    fn it_falls_out_of_one_that_hangs() {
        let mut brain = lurker();
        brain.hangs_there(true, false);
        ticks(&mut brain, &[NEAR], -1000, HEARD, 2);
        assert!(brain.falls() && !brain.lurk.takes_drift());
        let mut crawler = lurker();
        crawler.setup.model_flags = CRAWLER;
        crawler.hangs_there(true, false);
        ticks(&mut crawler, &[NEAR], -1000, HEARD, 2);
        assert_eq!((crawler.lurk.takes_drift(), crawler.lurk.takes_drift()), (true, false));
    }

    #[test]
    fn three_glyphs_find_it_and_the_sun_only_stuns_it() {
        let found = |slot, [fire, water, sun]: [u8; 3], hangs, wet| {
            let mut brain = lurker();
            let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
            moves.variants[0].vulns = crate::monster_moves::Vulns { fire, water, sun, sound: 1, ..Default::default() };
            brain.picks_den(&[NEAR], true, &prey(-3000));
            brain.hangs_there(hangs, wet);
            let spell = brain.enchant(slot, [0; 3], [0; 3]);
            assert_eq!(brain.lurk.takes_break().is_some(), !brain.is_unseen(), "its den breaks as it shows");
            (spell, brain.state())
        };
        let all = [1; 3];
        for slot in [glyphs::FORCE, glyphs::STONE, glyphs::SOUND] {
            assert_eq!(found(slot, all, false, false), (Spell::Nothing, LURKING));
        }
        assert_eq!(found(glyphs::WATER, all, false, false), (Spell::Nothing, STUNNED));
        assert_eq!(found(glyphs::SUNLIGHT, all, false, false), (Spell::Dazzled, STUNNED));
        assert_eq!(found(glyphs::FIRE, all, false, false), (Spell::Burns, DYING));
        assert_eq!(found(glyphs::FIRE, all, false, true), (Spell::Dazzled, STUNNED), "no fire under water");
        assert_eq!(found(glyphs::FIRE, all, true, false), (Spell::Burns, FALLING), "it dies when it lands");
        assert_eq!(found(glyphs::SUNLIGHT, all, true, false).1, FALLING);
        for slot in [glyphs::WATER, glyphs::FIRE, glyphs::SUNLIGHT] {
            assert_eq!(found(slot, [0; 3], false, false), (Spell::Nothing, LURKING), "it does not feel it");
        }
    }

    #[test]
    fn a_skinner_springs_out_at_once() {
        let mut brain = lurker();
        brain.setup.model_flags = SKINNER;
        ticks(&mut brain, &[NEAR], -1000, HEARD, 3);
        assert_eq!(brain.state(), SPRINGING);
        assert!(brain.is_untouchable() && brain.takes_burst());
    }

    #[test]
    fn without_dens_left_it_is_gone() {
        let mut brain = lurker();
        ticks(&mut brain, &[], -3000, HEARD, 1);
        assert!(brain.gone());
    }
}
