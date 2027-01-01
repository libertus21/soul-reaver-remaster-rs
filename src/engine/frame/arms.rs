//! What humans have in their hands (`docs/notes/weapons.md` §1b): made with them, and
//! let go when they die.

use super::FrameState;
use crate::engine::live::{LiveId, LiveObject};
use crate::engine::monster::MonsterSetup;
use crate::engine::monster_hurt::{DEAD, DYING, IMPALED, SKEWERED, SPEARED};
use crate::engine::weapons::{grasped, hand_matrix, Weapon, PLACED_DEAD};
use crate::monster_moves::{HUNTER, WORSHIPPER};

/// Right and left, of [`crate::monster_moves::MonsterMoves::hands`].
const RIGHT: usize = 0;
const LEFT: usize = 1;

/// A weapon in the hand of a monster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Arm {
    pub holder: LiveId,
    hand: usize,
}

/// A weapon that a monster is made with, by its object, and in which hand.
pub type Made = (&'static str, usize, Weapon);

/// The objects that a monster is made with, and the hand each is in.
pub fn carried(setup: &MonsterSetup) -> &'static [(&'static str, usize)] {
    let first = setup.variant_index == 0;
    match setup.model_flags {
        _ if setup.initial_behaviour == PLACED_DEAD => &[],
        HUNTER if first => &[("xbow", RIGHT)],
        HUNTER => &[("fthrow", RIGHT)],
        WORSHIPPER if first => &[("stick", LEFT)],
        WORSHIPPER => &[("knife", RIGHT), ("knife", LEFT)],
        _ => &[],
    }
}

/// A dead human costs him this much with humans at first, and this much each time after.
const FIRST_LOSS: i16 = 41;
const LOSS: i16 = 5;

/// What humans think of him once he killed a human, or something else.
pub(super) fn goodwill(now: i16, human: bool) -> i16 {
    match human {
        true if now < -FIRST_LOSS => now.saturating_sub(LOSS),
        true => -FIRST_LOSS,
        false => now.saturating_add(2),
    }
}

impl FrameState {
    /// Make the spawn queued last one with weapons.
    pub fn furnish_arms(&mut self, arms: Vec<Made>) {
        if let Some(spawn) = self.spawn_queue.last_mut() {
            spawn.arms = arms;
        }
    }

    pub(super) fn arm(&mut self, holder: LiveId, arms: Vec<Made>) {
        for (name, hand, weapon) in arms {
            let Ok(position) = self.live.get(holder).map(|object| object.position) else { return };
            let object = LiveObject { class: crate::engine::class::classify(name), name: name.to_string(), position, rotation: [0; 3], visible: true, slot: None, anim_index: 0, form: Default::default(), actor: None };
            let id = self.live.spawn(object);
            self.weapons.insert(id, weapon);
            self.arms.insert(id, Arm { holder, hand });
        }
    }

    /// What has a weapon strikes with the one in the hand that its attack uses.
    pub(super) fn ready_arms(&mut self) {
        for (&id, brain) in &mut self.monsters {
            let Some(bone) = brain.striking_bone() else { continue };
            let Some(hands) = brain.setup.moves.as_ref().map(|moves| moves.hands) else { continue };
            let arms = self.arms.iter().filter(|(_, arm)| arm.holder == id);
            let spheres = arms.map(|(arm, held)| {
                let weapon = self.weapons.get(arm).filter(|_| hands[held.hand].0 == bone);
                weapon.into_iter().flat_map(|weapon| &weapon.edges).map(|edge| (edge.centre, edge.radius)).collect::<Vec<_>>()
            });
            brain.strikes_with(spheres.reduce(|all, more| [all, more].concat()));
        }
    }

    fn armed(&self, holder: LiveId, hand: usize) -> Option<LiveId> {
        self.arms.iter().find(|(_, arm)| **arm == Arm { holder, hand }).map(|(&id, _)| id)
    }

    /// The knife in its right hand leaves it, from where and as it holds it.
    pub(super) fn throw_knife(&mut self, holder: LiveId) -> Option<(Weapon, LiveObject)> {
        let id = self.armed(holder, RIGHT)?;
        self.arms.remove(&id);
        let held = self.live.despawn(id).ok()?;
        let knife = self.weapons.remove(&id)?;
        self.spare_knife = Some(knife.clone());
        Some((knife, held))
    }

    /// It needs a knife in its right hand: the one in its left, or else a new one.
    pub(super) fn draw_knife(&mut self, holder: LiveId) {
        if self.armed(holder, RIGHT).is_some() {
            return;
        }
        if let Some(arm) = self.armed(holder, LEFT).and_then(|id| self.arms.get_mut(&id)) {
            arm.hand = RIGHT;
        } else if let Some(knife) = self.spare_knife.clone() {
            self.arm(holder, vec![("knife", RIGHT, knife)]);
        }
    }

    /// The weapons go where who has them goes, and fall when they die.
    pub(super) fn tick_arms(&mut self) {
        let mut falls = Vec::new();
        for (&id, arm) in &self.arms {
            let Some((brain, body)) = self.monsters.get(&arm.holder).zip(self.live.get(arm.holder).ok()) else {
                self.despawn_queue.push(id);
                continue;
            };
            // It lets go as it has it then.
            if matches!(brain.state(), DYING | DEAD | SKEWERED | SPEARED | IMPALED) {
                falls.push((id, body.position));
                continue;
            }
            let grip = self.weapons.get(&id).map_or([0; 3], |weapon| weapon.grip);
            let place = grasped(body.position, brain.facing() as f32, &hand_matrix(&brain.grip(arm.hand)), grip);
            if let Ok(object) = self.live.get_mut(id) {
                (object.position, object.rotation) = place;
            }
        }
        for (id, feet) in falls {
            self.arms.remove(&id);
            self.open_hand(id, Some(feet));
        }
    }

    /// The weapons in the hands of monsters: each one, who has it, the bone and the point
    /// of the weapon that is there.
    pub(super) fn hands_full(&self) -> impl Iterator<Item = (LiveId, LiveId, usize, [i32; 3])> + '_ {
        self.arms.iter().filter_map(|(&id, arm)| {
            let bone = self.monsters.get(&arm.holder)?.setup.moves.as_ref()?.hands[arm.hand].0;
            Some((id, arm.holder, bone, self.weapons.get(&id)?.grip))
        })
    }

    /// Who has this in their hand; itself if it is in nobody's.
    pub(super) fn carrier(&self, id: LiveId) -> LiveId {
        self.arms.get(&id).map_or(id, |arm| arm.holder)
    }

    /// Take the weapons of a monster out of this unit with it.
    pub(super) fn disarm(&mut self, holder: LiveId) -> Vec<(LiveObject, Weapon, usize)> {
        let ids: Vec<_> = self.arms.iter().filter(|(_, arm)| arm.holder == holder).map(|(&id, arm)| (id, arm.hand)).collect();
        let taken = ids.into_iter().filter_map(|(id, hand)| {
            self.arms.remove(&id);
            Some((self.live.despawn(id).ok()?, self.weapons.remove(&id)?, hand))
        });
        taken.collect()
    }

    pub(super) fn rearm(&mut self, holder: LiveId, arms: Vec<(LiveObject, Weapon, usize)>) {
        for (object, weapon, hand) in arms {
            let id = self.live.spawn(LiveObject { slot: None, ..object });
            self.weapons.insert(id, weapon);
            self.arms.insert(id, Arm { holder, hand });
        }
    }

    /// The jets of flames: who throws each one, the hand it leaves and its slots.
    pub fn jets(&self) -> impl Iterator<Item = (LiveId, usize, Vec<Option<i64>>)> + '_ {
        self.monsters.iter().filter_map(|(&id, brain)| {
            let slots: Vec<_> = brain.jet().collect();
            (!slots.is_empty()).then_some((id, brain.setup.moves.as_ref()?.hands[RIGHT].0, slots))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{run, throw_at};
    use super::*;

    fn weapon() -> Weapon {
        Weapon { kind: 0, damage: 0x1000, alt_damage: 0x1000, class: 2, push: [200, 4], lit: false, light: None, glow: 0, segments: [0; 3], splinters: None, grip: [0, 0, 7], shape: Default::default(), edges: Vec::new() }
    }

    #[test]
    fn a_hunter_has_its_weapon_until_it_dies() {
        let floor = [(0, -5000, 5000, -5000, 5000)];
        let (mut frame, _, hunter) = throw_at(&floor, |brain| {
            brain.setup.model_flags = HUNTER;
            std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).hands[RIGHT] = (29, [0, -100, 300]);
        });
        let [(name, hand)] = carried(&frame.monsters[&hunter].setup) else { panic!("one weapon") };
        assert_eq!((*name, *hand), ("xbow", RIGHT));
        frame.arm(hunter, vec![(name, *hand, weapon())]);
        let (&bow, _) = frame.arms.first_key_value().expect("in its hand");
        run(&mut frame, 31, 1);
        assert!(frame.hanging_weapons().contains(&(bow, hunter, 29, [0, 0, 7])));
        assert_eq!((frame.carrier(bow), frame.live.get(bow).expect("live").position[2]), (hunter, 293));
        // It takes it to another unit.
        let taken = frame.disarm(hunter);
        assert!(taken.len() == 1 && frame.arms.is_empty() && frame.live.get(bow).is_err());
        frame.rearm(hunter, taken);
        let (&bow, _) = frame.arms.first_key_value().expect("in its hand again");
        frame.monsters.get_mut(&hunter).expect("hunter").switch(DYING);
        run(&mut frame, 32, 2);
        assert!(frame.arms.is_empty() && frame.carrier(bow) == bow);
        assert_eq!(frame.live.get(bow).expect("live").position[2], 0, "it lies on the floor");
    }

    #[test]
    fn a_thrown_knife_is_gone_and_the_other_hand_gives_its_own() {
        let floor = [(0, -5000, 5000, -5000, 5000)];
        let (mut frame, _, foe) = throw_at(&floor, |_| {});
        frame.arm(foe, vec![("knife", RIGHT, weapon()), ("knife", LEFT, weapon())]);
        let left = frame.armed(foe, LEFT).expect("left");
        assert!(frame.throw_knife(foe).is_some() && frame.throw_knife(foe).is_none() && frame.arms.len() == 1);
        frame.draw_knife(foe);
        assert_eq!((frame.armed(foe, RIGHT), frame.armed(foe, LEFT)), (Some(left), None));
        frame.throw_knife(foe).expect("the second");
        frame.draw_knife(foe);
        assert!(frame.armed(foe, RIGHT).is_some_and(|id| id != left) && frame.arms.len() == 1, "a new one");
        frame.draw_knife(foe);
        assert_eq!(frame.arms.len(), 1);
    }

    #[test]
    fn humans_are_his_enemies_once_he_killed_one() {
        assert_eq!([goodwill(0, false), goodwill(9, true), goodwill(-41, true), goodwill(-42, true)], [2, -41, -41, -47]);
        let floor = [(0, -5000, 5000, -5000, 5000)];
        let (mut frame, _, hunter) = throw_at(&floor, |brain| {
            (brain.setup.model_flags, brain.setup.variant.enemies) = (HUNTER, 0x2002);
        });
        run(&mut frame, 31, 1);
        assert_eq!(frame.monsters[&hunter].setup.variant.enemies, 0x2002);
        frame.goodwill = -1;
        run(&mut frame, 32, 1);
        assert_eq!(frame.monsters[&hunter].setup.variant.enemies, 0x2003);
    }
}
