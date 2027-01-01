//! How humans behave before Raziel and before an enemy (`docs/notes/monster-combat.md`
//! §8k): they kneel to him while he is their friend, and a villager cowers.

use crate::engine::collision::CollisionMesh;
use crate::engine::monster::{MonsterBrain, HUMANS};
use crate::engine::monster_ghost::FLEEING;
use crate::engine::perception::{Prey, Sensed, PLAYER_TYPE};
use crate::engine::soundscape::Cue;
use crate::monster_moves::{HUNTER, OWN_CLIPS};

const VILLAGER: u32 = 0x8008;
/// They kneel to him nearer than this, unless an enemy is as near.
const HONOURS: i64 = 2000;
/// A villager cowers before an enemy nearer than this.
const COWERS: i64 = 0x280;
/// Those with this name cry out with another voice.
const OTHER_VOICE: &[u8] = b"vlgrb";

/// The animation records that only a human has, and its voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Manners {
    pub kneels: usize,
    pub rises: usize,
    /// A hunter has none.
    pub cowers: Option<usize>,
    pub other_voice: bool,
}

/// What it does in state 2 while he is near.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Honour {
    #[default]
    None,
    /// The first time through the clip it turns to him.
    Kneels,
    Stays,
    Rises,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Conduct {
    honour: Honour,
    cowers: bool,
    cries: bool,
    /// Where Raziel is.
    pub(super) him: [i32; 3],
}

impl Manners {
    /// Of the model whose monster record is at `record`.
    pub fn read(data: &[u8], record: usize) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        let villager = match word(record + 0x10)? {
            VILLAGER => true,
            HUNTER => false,
            _ => return None,
        };
        let own = word(record + OWN_CLIPS).filter(|&own| own != 0)? as usize;
        let clip = |index: usize| usize::try_from(*data.get(own + index)? as i8).ok();
        let name = word(0x24)? as usize;
        let other_voice = data.get(name..name + OTHER_VOICE.len()).is_some_and(|name| name.eq_ignore_ascii_case(OTHER_VOICE));
        Some(Self { kneels: clip(0)?, rises: clip(1)?, cowers: if villager { clip(2) } else { None }, other_voice })
    }
}

impl MonsterBrain {
    fn manners(&self) -> Option<Manners> {
        self.setup.moves.as_ref()?.manners
    }

    /// Where he is now.
    pub fn beholds(&mut self, him: [i32; 3]) {
        self.conduct.him = him;
    }

    /// How far he is when he is its friend and the nearest of them that it knows of.
    fn friend(&self) -> Option<i64> {
        let friend = self.setup.model_flags & HUMANS != 0 && self.setup.variant.enemies & PLAYER_TYPE == 0;
        let him = self.sensed().filter(|_| friend)?.distance;
        self.rivals.iter().all(|other| !other.ally || other.record.distance >= him).then_some(him)
    }

    /// It kneels before him, or did when it was last at rest.
    pub(super) fn on_its_knees(&self) -> bool {
        matches!(self.conduct.honour, Honour::Kneels | Honour::Stays)
    }

    pub(super) fn is_villager(&self) -> bool {
        self.setup.model_flags & VILLAGER == VILLAGER
    }

    /// The entry of state 2.
    pub(super) fn forgets_manners(&mut self) {
        self.conduct.honour = Honour::None;
    }

    /// State 2 with its friend near. Whether that is all it does.
    pub(super) fn honours(&mut self, position: [i32; 3], enemy: Option<Sensed>) -> bool {
        let Some((manners, him)) = self.manners().zip(self.friend()) else { return false };
        let kneels = him < HONOURS && enemy.is_none_or(|enemy| enemy.distance >= HONOURS);
        match self.conduct.honour {
            Honour::None if !kneels => return false,
            Honour::None => {
                self.conduct.honour = Honour::Kneels;
                self.play(Some(manners.kneels), true);
            }
            Honour::Kneels => {
                self.turn_toward(position, self.conduct.him);
                if self.clip_laps() {
                    self.conduct.honour = Honour::Stays;
                }
            }
            Honour::Stays if !kneels => {
                self.conduct.honour = Honour::Rises;
                self.play(Some(manners.rises), false);
            }
            Honour::Stays => {}
            Honour::Rises => {
                if self.clip_laps() {
                    self.conduct.honour = Honour::None;
                    self.rest();
                }
            }
        }
        true
    }

    /// Its clip has come to its end, or it has none.
    fn clip_laps(&mut self) -> bool {
        self.fight.play.as_mut().is_none_or(|play| play.laps())
    }

    /// The entry of state 19.
    pub(super) fn stands_up(&mut self) {
        self.conduct.cowers = false;
    }

    /// State 19 of a villager with an enemy before it. Whether that is all it does.
    pub(super) fn cowers(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>) -> bool {
        let Some(clip) = self.manners().and_then(|manners| manners.cowers) else { return false };
        if enemy.is_none_or(|enemy| enemy.distance >= COWERS) {
            if self.conduct.cowers {
                // It begins to run again.
                self.switch(FLEEING);
            }
            return self.conduct.cowers;
        }
        if !self.conduct.cowers {
            (self.conduct.cowers, self.conduct.cries) = (true, true);
            self.play(Some(clip), true);
        }
        self.turn_toward(position, prey.position);
        true
    }

    /// The cry that it lets out now.
    pub fn takes_scream(&mut self, at: [i32; 3]) -> Option<Cue> {
        let other = self.manners().is_some_and(|manners| manners.other_voice);
        std::mem::take(&mut self.conduct.cries).then(|| Cue::screams(other, at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::live::{LiveArena, LiveObject};
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_hurt::tests::wounded;

    fn human(flags: u32, cowers: Option<usize>) -> MonsterBrain {
        let mut brain = wounded(flags);
        let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        let third = moves.clips[0].clone();
        moves.clips.push(third);
        moves.manners = Some(Manners { kneels: 2, rises: 1, cowers, other_voice: false });
        (brain.setup.variant.enemies, brain.setup.variant.allies) = (2, 0xC000);
        brain.setup.variant.senses.sight_range = 4000;
        brain.switch(2);
        brain
    }

    fn live(brain: &mut MonsterBrain, y: i32, ticks: usize) {
        for _ in 0..ticks {
            brain.refresh_senses([0; 3], &prey(y), &CollisionMesh::default());
            brain.beholds([0, y, 0]);
            brain.picks_enemy();
            brain.think([0; 3], &prey(y), None, &CollisionMesh::default());
        }
    }

    fn clip(brain: &MonsterBrain) -> Option<usize> {
        brain.fight.play.map(|play| play.anim)
    }

    #[test]
    fn a_friend_kneels_while_he_is_near_and_then_rises() {
        let mut brain = human(HUNTER, None);
        live(&mut brain, -2500, 5);
        assert_eq!(brain.conduct.honour, Honour::None);
        live(&mut brain, -1500, 3);
        assert_eq!((brain.state(), brain.conduct.honour, clip(&brain)), (2, Honour::Kneels, Some(2)));
        live(&mut brain, -1500, 600);
        assert_eq!((brain.conduct.honour, clip(&brain)), (Honour::Stays, Some(2)));
        live(&mut brain, -2500, 1);
        assert_eq!((brain.conduct.honour, clip(&brain)), (Honour::Rises, Some(1)));
        live(&mut brain, -2500, 600);
        assert_eq!(brain.conduct.honour, Honour::None);
    }

    #[test]
    fn it_does_not_kneel_to_an_enemy_nor_when_another_friend_is_nearer() {
        let mut foe = human(HUNTER, None);
        foe.turns_on_him();
        live(&mut foe, -1500, 5);
        assert_eq!(foe.conduct.honour, Honour::None);
        let mut brain = human(HUNTER, None);
        let who = crate::engine::frame::afar::Who { unit: 1, id: LiveArena::new().spawn(LiveObject { class: crate::engine::class::RenderClass::Unclassified, name: "vlgra".to_string(), position: [0; 3], rotation: [0; 3], visible: true, slot: None, anim_index: 0, form: Default::default(), actor: None }) };
        brain.senses_rival([0; 3], who, VILLAGER, false, &prey(-500));
        assert!(brain.rivals.iter().any(|rival| rival.ally && !rival.enemy));
        live(&mut brain, -1500, 5);
        assert_eq!(brain.conduct.honour, Honour::None);
    }

    #[test]
    fn a_villager_cowers_and_cries_once_before_an_enemy_and_runs_when_he_is_away() {
        let mut brain = human(VILLAGER, Some(2));
        brain.turns_on_him();
        brain.setup.behaviour = crate::engine::monster_ghost::TIMID;
        brain.setup.variant.close_range = 3000;
        brain.switch(FLEEING);
        live(&mut brain, -900, 3);
        assert!(!brain.conduct.cowers && brain.takes_scream([0; 3]).is_none());
        live(&mut brain, -600, 3);
        assert_eq!((brain.state(), brain.conduct.cowers, clip(&brain)), (FLEEING, true, Some(2)));
        assert!(brain.takes_scream([0; 3]).is_some());
        live(&mut brain, -600, 100);
        assert!(brain.conduct.cowers && brain.takes_scream([0; 3]).is_none(), "only once");
        live(&mut brain, -900, 3);
        assert!(!brain.conduct.cowers && brain.state() == FLEEING);
        assert_ne!(clip(&brain), Some(2));
    }

    #[test]
    fn the_model_says_the_clips() {
        let mut data = vec![0u8; 0x60];
        (data[0x10], data[0x11], data[8], data[0x24]) = (8, 0x80, 0x40, 0x50);
        data[0x40..0x43].copy_from_slice(&[0x1A, 0x19, 0x18]);
        data[0x50..0x55].copy_from_slice(b"vlgrb");
        assert_eq!(Manners::read(&data, 0), Some(Manners { kneels: 0x1A, rises: 0x19, cowers: Some(0x18), other_voice: true }));
        data[0x11] = 0x40;
        assert_eq!(Manners::read(&data, 0).map(|manners| manners.cowers), Some(None), "a hunter");
        data[0x11] = 0x20;
        assert_eq!(Manners::read(&data, 0), None);
    }
}
