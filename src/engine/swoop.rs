//! What only a `vwraith` does (`docs/notes/monster-combat.md` §8i): it flies, at the height
//! of its enemy, and from far it swoops on it.

use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::{ahead, MonsterAct};
use crate::engine::monster_ghost::WRAITH;
use crate::engine::perception::{Prey, Sensed};

/// What its model has of this, per frame of 1/30 s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Swoop {
    /// So high over its enemy it comes, and how fast its height changes on the way.
    pub over: i32,
    pub climbs: i32,
    /// The same as it chases, and as it fights.
    pub follows: i32,
    pub levels: i32,
    /// Nearer than this it strikes, and farther than this it begins.
    pub ends: i64,
    pub begins: i64,
    /// The animation records of how it begins and goes on, and the attack at its end.
    pub clips: [usize; 2],
    pub attack: usize,
}

impl Swoop {
    /// `own` and `clips`: what only its model has.
    pub fn read(data: &[u8], own: usize, clips: usize) -> Option<Self> {
        let half = |at: usize| Some(i16::from_le_bytes(data.get(own + at..own + at + 2)?.try_into().ok()?));
        let clip = |at: usize| Some(usize::from(*data.get(clips + usize::from(*data.get(own + at)?))?));
        Some(Self {
            over: half(2)?.into(),
            climbs: half(4)?.into(),
            follows: half(6)?.into(),
            levels: half(8)?.into(),
            ends: half(0xA)?.into(),
            begins: half(0xC)?.into(),
            clips: [clip(0xE)?, clip(0xF)?],
            attack: usize::from(*data.get(own + 0x10)?),
        })
    }
}

impl MonsterBrain {
    /// It needs no floor under it.
    pub fn flies(&self) -> bool {
        self.setup.model_flags == WRAITH
    }

    fn swoop(&self) -> Option<Swoop> {
        self.setup.moves.as_ref()?.swoop
    }

    /// Toward the height `to`, so far in a frame.
    fn rises(&self, from: i32, to: i32, speed: i32) -> i32 {
        let now = if self.clock() % 2 == 0 { speed / 2 } else { speed - speed / 2 };
        (to - from).clamp(-now, now)
    }

    /// The step of a clip whose record says how fast it goes, as its root stays.
    pub(super) fn own_step(&self) -> [i32; 2] {
        let speed = self.fight.play.zip(self.setup.moves.as_ref()).and_then(|(play, moves)| moves.glides.get(play.anim())).copied().unwrap_or(0);
        let [x, y, _] = ahead([0; 3], self.facing(), speed / 2);
        [x, y]
    }

    /// State 1: whether it swoops. If not it only follows the height of its enemy.
    pub(super) fn swoops(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, act: &mut MonsterAct) -> bool {
        let Some(swoop) = self.swoop() else { return false };
        let Some(record) = enemy else {
            self.swooping = false;
            return false;
        };
        if !self.swooping {
            let may = prey.position[2] <= position[2] && record.distance > swoop.begins && !self.keeps_off(prey);
            if !may || !self.play(Some(swoop.clips[0]), false) {
                act.rises = self.rises(position[2], prey.position[2], swoop.follows);
                return false;
            }
            self.swooping = true;
        }
        let shown = self.fight.play.map(|play| (play.anim(), play.ended));
        if !shown.is_some_and(|(anim, _)| swoop.clips.contains(&anim)) {
            // A blow came between.
            self.play(Some(swoop.clips[0]), false);
        }
        self.turns_as_it_runs(position, prey.position);
        act.rises = self.rises(position[2], prey.position[2] + swoop.over, swoop.climbs);
        if record.distance < swoop.ends {
            self.swooping = false;
            self.fight.attack = Some(swoop.attack);
            self.switch(6);
        } else if shown == Some((swoop.clips[0], true)) {
            self.play(Some(swoop.clips[1]), true);
        }
        if self.fight.play.is_some_and(|play| play.anim() == swoop.clips[1]) {
            act.step = self.own_step();
        }
        true
    }

    /// As it fights it comes to the height of its enemy, and strikes only from there.
    pub(super) fn levels(&mut self, position: [i32; 3], prey: &Prey, act: &mut MonsterAct) {
        let Some(swoop) = self.swoop() else { return };
        act.rises = self.rises(position[2], prey.position[2], swoop.levels);
        if self.state() == 6 && position[2] + act.rises != prey.position[2] {
            self.switch(13);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_hurt::tests::wounded;

    const SWOOP: Swoop = Swoop { over: 325, climbs: 25, follows: 8, levels: 15, ends: 2500, begins: 2499, clips: [2, 3], attack: 0 };

    fn wraith() -> MonsterBrain {
        let mut brain = wounded(WRAITH);
        let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        let still = crate::monster_moves::MonsterClip { root: vec![[0; 3]; 3], ..moves.clips[0].clone().expect("a clip") };
        moves.clips.extend([Some(still.clone()), Some(still)]);
        (moves.swoop, moves.glides) = (Some(SWOOP), vec![0, 0, 0, 80]);
        (brain.setup.variant.senses.sight_range, brain.setup.variant.enemies) = (6000, 1);
        brain.setup.sense_radius = 6000;
        brain
    }

    fn flies(brain: &mut MonsterBrain, at: &mut [i32; 3], prey: &Prey, ticks: usize) -> Vec<i32> {
        let mut states = Vec::new();
        for _ in 0..ticks {
            brain.refresh_senses(*at, prey, &CollisionMesh::default());
            let act = brain.think(*at, prey, None, &CollisionMesh::default());
            *at = [at[0] + act.step[0], at[1] + act.step[1], at[2] + act.rises];
            if states.last() != Some(&brain.state()) {
                states.push(brain.state());
            }
        }
        states
    }

    #[test]
    fn what_only_its_model_has_is_read() {
        let mut data = vec![0u8; 0x20];
        for (at, half) in [200i16, 325, 25, 8, 15, 2500, 2499, 0x100].into_iter().enumerate() {
            data[at * 2..at * 2 + 2].copy_from_slice(&half.to_le_bytes());
        }
        (data[0x10], data[0x18], data[0x19]) = (2, 16, 17);
        assert_eq!(Swoop::read(&data, 0, 0x18), Some(Swoop { clips: [16, 17], attack: 2, ..SWOOP }));
        assert_eq!(Swoop::read(&data, 0x18, 0), None);
    }

    #[test]
    fn from_far_it_swoops_on_him_from_above() {
        let (mut brain, mut at) = (wraith(), [0, 0, 600]);
        let him = prey(-4500);
        brain.refresh_senses(at, &him, &CollisionMesh::default());
        brain.switch(1);
        brain.run_pending_entry();
        flies(&mut brain, &mut at, &him, 2);
        assert!(brain.swooping && at[1] == 0, "first it gathers itself: {at:?}");
        let states = flies(&mut brain, &mut at, &him, 70);
        assert!(states.contains(&6), "{states:?}");
        assert!(at[1] < -2000, "40 a tick: {at:?}");
        assert!(at[2] < 600 && !brain.swooping, "toward 325 over him: {at:?}");
    }

    #[test]
    fn it_strikes_only_from_his_height() {
        let (mut brain, mut at) = (wraith(), [0, 0, 300]);
        let him = prey(-400);
        brain.refresh_senses(at, &him, &CollisionMesh::default());
        brain.switch(13);
        brain.run_pending_entry();
        let states = flies(&mut brain, &mut at, &him, 30);
        assert!(!states.contains(&6) && (60..90).contains(&at[2]), "15 a frame: {states:?} {at:?}");
        flies(&mut brain, &mut at, &him, 30);
        assert_eq!(at[2], 0);
    }
}
