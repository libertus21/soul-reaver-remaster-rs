//! The monsters of the other loaded units. The original keeps everybody in one
//! list, so Raziel, the monsters and their calls know no units
//! (`docs/notes/facing-an-enemy.md` §1, `docs/notes/monster-combat.md` §8e).

use super::flocks::ATTACKING;
use super::{Blow, FrameState};
use crate::engine::live::LiveId;
use crate::engine::monster::MonsterBrain;
use crate::engine::realm::Plane;
use crate::engine::weapons::Means;

/// A monster, whatever unit it is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Who {
    unit: i32,
    pub(super) id: LiveId,
}

/// A monster of another unit, in the coordinates of this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Afar {
    pub(super) who: Who,
    pub(super) at: [i32; 3],
    pub(super) kind: u32,
    /// Where its bone 1 is over its feet.
    pub(super) pelvis: i32,
    pub(super) attacks: bool,
    pub(super) down: bool,
    /// Something can touch it.
    pub(super) reachable: bool,
    /// It has a body that stands in the way.
    pub(super) solid: bool,
    pub(super) open: Open,
}

/// What Raziel can do to a monster now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Open {
    pub(super) grab: bool,
    pub(super) stab: bool,
    pub(super) reaver: bool,
    /// He can try, whether it works or not.
    pub(super) tries: bool,
    pub(super) human: bool,
}

impl Open {
    fn of(brain: &MonsterBrain) -> Self {
        Self { grab: brain.grabbable(), stab: brain.open_to_a_stab(), reaver: brain.open_to_the_reaver(), tries: brain.invites_a_try(), human: brain.is_human() }
    }

    pub(super) fn to(self, means: Means) -> bool {
        if means == Means::Reaver { self.reaver } else { self.stab }
    }
}

/// What he does to a monster that he takes hold of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Deed {
    Grab,
    Finish(Means),
    TooSoon(Means),
}

fn stands(brain: &MonsterBrain) -> bool {
    brain.setup.moves.as_ref().is_some_and(|moves| !moves.body.is_empty())
}

impl Afar {
    pub fn seen_from(&self, shift: [i32; 3]) -> Self {
        Self { at: std::array::from_fn(|axis| self.at[axis] - shift[axis]), ..self.clone() }
    }

    pub fn unit(&self) -> i32 {
        self.who.unit
    }
}

impl FrameState {
    pub(super) fn who(&self, id: LiveId) -> Who {
        Who { unit: self.unit_number(), id }
    }

    pub fn unit_number(&self) -> i32 {
        self.world.level.unit_id.map_or(-1, i32::from)
    }

    /// The one he fights has gone into another unit.
    pub fn foe_goes(&mut self, was: (i32, LiveId), is: (i32, LiveId)) {
        let [was, is] = [was, is].map(|(unit, id)| Who { unit, id });
        self.foe.goes(was, is);
    }

    /// Those of this unit in the plane of Raziel, for the other units.
    pub fn monsters_from_afar(&self, shift: [i32; 3]) -> Vec<Afar> {
        let here = self.monsters.iter().filter(|(id, brain)| self.awake(brain) && !self.cast.away(**id));
        let seen = here.filter_map(|(&id, brain)| {
            let place = self.live.get(id).ok()?.position;
            Some(Afar {
                who: self.who(id),
                at: std::array::from_fn(|axis| place[axis] + shift[axis]),
                kind: brain.setup.model_flags,
                pelvis: brain.setup.moves.as_ref().map_or(0, |moves| moves.pelvis),
                attacks: brain.state() == ATTACKING,
                down: brain.defeated(),
                reachable: self.reachable(brain),
                solid: stands(brain),
                open: Open::of(brain),
            })
        });
        seen.collect()
    }

    /// The monsters of the other loaded units.
    pub fn set_monsters_afar(&mut self, afar: Vec<Afar>) {
        self.afar = afar;
    }

    /// Those that he can fight, of any unit, with where they and their bone 1 are.
    pub(super) fn foes(&self) -> impl Iterator<Item = (Who, [i32; 3], i32)> + '_ {
        let own = self.monsters.iter().filter(|(id, brain)| self.reachable(brain) && !brain.defeated() && !self.cast.away(**id));
        let own = own.filter_map(|(&id, brain)| {
            let pelvis = brain.setup.moves.as_ref().map_or(0, |moves| moves.pelvis);
            Some((self.who(id), self.live.get(id).ok()?.position, pelvis))
        });
        own.chain(self.afar.iter().filter(|afar| afar.reachable && !afar.down).map(|afar| (afar.who, afar.at, afar.pelvis)))
    }

    /// Those that he can touch, of any unit, where they are and what he can do to them.
    pub(super) fn in_touch(&self) -> impl Iterator<Item = (Who, [i32; 3], Open)> + '_ {
        let own = self.monsters.iter().filter(|(id, brain)| self.reachable(brain) && !self.cast.away(**id));
        let own = own.filter_map(|(&id, brain)| Some((self.who(id), self.live.get(id).ok()?.position, Open::of(brain))));
        own.chain(self.afar.iter().filter(|afar| afar.reachable).map(|afar| (afar.who, afar.at, afar.open)))
    }

    /// Where the living bodies stand that he cannot go through, of any unit.
    pub(super) fn bodies(&self) -> impl Iterator<Item = [i32; 3]> + '_ {
        let own = self.monsters.iter().filter(|(id, brain)| stands(brain) && self.reachable(brain) && !brain.defeated() && !self.cast.away(**id));
        let own = own.filter_map(|(id, _)| Some(self.live.get(*id).ok()?.position));
        own.chain(self.afar.iter().filter(|afar| afar.solid && afar.reachable && !afar.down).map(|afar| afar.at))
    }

    /// He does it to that one. One of another unit first comes into his, in this same tick.
    pub(super) fn takes_hold(&mut self, who: Who, deed: Deed) -> bool {
        if who.unit == self.unit_number() {
            return self.does(who.id, deed);
        }
        self.fetches = Some((who, deed));
        true
    }

    /// The unit, by its number, and the monster of it that he takes hold of.
    pub fn fetches(&self) -> Option<(i32, LiveId)> {
        self.fetches.map(|(who, _)| (who.unit, who.id))
    }

    /// It is in his unit now, as `id`, or cannot come.
    pub fn fetched(&mut self, id: Option<LiveId>) {
        if let Some(((_, deed), id)) = self.fetches.take().zip(id) {
            self.does(id, deed);
        }
    }

    /// Whom he let go of on the other side of a doorway belongs to the unit there.
    pub(super) fn lets_go(&mut self, id: LiveId, feet: [i32; 3]) {
        let Some((brain, object)) = self.monsters.get(&id).zip(self.live.get(id).ok()) else { return };
        let pelvis = brain.setup.moves.as_ref().map_or(0, |moves| moves.pelvis);
        let out = Self::walks_out(&self.world.doorways, id, feet, object.position, pelvis);
        self.passing.extend(out.map(super::passing::Passing::there));
    }

    /// Whom the monsters of this unit have called since the last time.
    pub fn take_calls(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.calls)
    }

    /// Monsters of another unit call these `kinds`.
    pub fn hears_calls(&mut self, kinds: &[u32]) {
        let Some(prey) = self.guest.or_else(|| self.prey()).filter(|_| !kinds.is_empty() && !self.frozen) else { return };
        let spectral = self.realm.player_plane() == Plane::Spectral;
        for (id, brain) in self.monsters.iter_mut().filter(|(id, brain)| brain.is_in(spectral) && self.cast.free(**id)) {
            let Ok(object) = self.live.get(*id) else { continue };
            if kinds.iter().any(|kinds| brain.setup.model_flags & kinds != 0) {
                brain.hears_call(object.position, &prey);
            }
        }
    }

    /// He strikes with what touches a monster of `unit`, whose coordinates are
    /// `shift` from his.
    pub(super) fn strike_beside(&mut self, unit: &mut Self, shift: [i32; 3]) {
        let moved = |at: [i32; 3]| std::array::from_fn(|axis| at[axis] + shift[axis]);
        let hands: Vec<_> = self.open_hands().into_iter().map(|(at, radius)| (moved(at), radius)).collect();
        unit.strike_things(&hands);
        let Some((id, at, hand)) = unit.touched(&hands) else { return };
        // What strikes is in his unit, and so is the blood.
        let strikers = self.strikers(hand);
        let ghost = unit.monsters.get(&id).is_some_and(|brain| brain.setup.spectral);
        let Some((blow, armed)) = self.blow_on(ghost) else { return };
        let burns = self.blow_burns(&blow);
        match unit.takes_blow(id, at, Blow { from: moved(blow.from), ..blow }, armed) {
            Ok(hit) => {
                self.player_hits += u64::from(hit);
                self.draw_blood(strikers, unit.blood(id), None, burns);
            }
            Err(broken) => self.player_hits += u64::from(broken),
        }
    }

    /// Bodies push him `away`, unless what he does holds him.
    pub(super) fn push_him(&mut self, away: [i32; 2]) {
        if away == [0; 2] || self.is_bound() {
            return;
        }
        let Some((player, before)) = self.player.zip(self.player_position()) else { return };
        let after = self.swept(before, [away[0], away[1], 0]);
        if let Ok(object) = self.live.get_mut(player) {
            object.position = after;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{attack_run, tick, world_with_floor};
    use super::*;
    use crate::engine::input::{InputButton, InputEvent};
    use crate::engine::monster::MonsterSetup;
    use crate::engine::monster_hurt::tests::wounded;
    use crate::engine::world::World;
    use crate::engine::world::LevelData;

    /// The unit of the monsters is 5000 along `+X` of his.
    const SHIFT: [i32; 3] = [5000, 0, 0];

    fn beside(at: [i16; 3], setup: MonsterSetup) -> FrameState {
        let level = LevelData { name: "b".into(), unit_id: Some(2), ..LevelData::default() };
        let mut unit = FrameState::without_player(World { level, ..World::default() });
        unit.queue_spawn_monster("skinner", None, at, [0; 3], None, Some(setup));
        unit.stage_post_frame_changes().expect("it appears");
        unit.monsters.values_mut().for_each(|brain| brain.switch(2));
        unit
    }

    fn skinner() -> MonsterSetup {
        wounded(0x42).setup.clone()
    }

    #[test]
    fn he_faces_a_monster_of_the_next_unit_and_goes_on_when_he_crosses() {
        let (mut main, own) = super::super::stance::tests::facing();
        main.world.level.unit_id = Some(1);
        main.monsters.remove(&own);
        let mut unit = beside([-4000, 0, 0], skinner());
        main.set_monsters_afar(unit.monsters_from_afar(SHIFT));
        let foes: Vec<_> = main.foes().map(|(who, at, _)| (who.unit, at)).collect();
        assert_eq!(foes, [(2, [1000, 0, 0])], "in his coordinates");

        tick(&mut main, 2);
        let foe = main.foe.target;
        assert!(foe.is_some_and(|foe| foe.unit == 2) && main.player_stance.is_some());
        main.walk_into_unit(&mut unit, SHIFT.map(|part| -part));
        assert_eq!(main.foes().map(|(who, at, _)| (who.unit, at)).collect::<Vec<_>>(), [(2, [-4000, 0, 0])]);
        assert_eq!(main.foes().next().map(|(who, ..)| who), foe, "the same one, now of his unit");
        assert_eq!(main.foe.target, foe);
    }

    #[test]
    fn his_blow_lands_on_a_monster_of_the_next_unit_and_only_a_weapon_breaks_stone() {
        let hits = |stone: bool| {
            let (_, mut main) = attack_run(None, 1000, 2);
            let mut setup = skinner();
            std::sync::Arc::make_mut(setup.moves.as_mut().expect("moves")).body = vec![([0, 0, 300], 3000)];
            let mut unit = beside([-4900, 0, 0], setup);
            if stone {
                unit.monsters.values_mut().for_each(|brain| _ = brain.enchant(crate::engine::glyphs::STONE, [0; 3], [0; 3]));
                assert!(unit.monsters.values().all(crate::engine::monster::MonsterBrain::petrified));
            }
            let was = main.player_hits;
            for index in 0..40 {
                if index == 1 {
                    main.queue_input(InputEvent::press(InputButton::Action));
                }
                tick(&mut main, 100 + index);
                main.strike_beside(&mut unit, SHIFT.map(|part| -part));
            }
            main.player_hits - was
        };
        assert!(hits(false) > 0);
        assert_eq!(hits(true), 0);
    }

    #[test]
    fn a_call_reaches_the_kind_in_the_next_unit() {
        for (kinds, knows) in [(u32::MAX, true), (0, false)] {
            let mut main = FrameState::new(world_with_floor(0, 0));
            tick(&mut main, 0);
            let mut setup = skinner();
            setup.variant.call_range = 7680;
            let mut unit = beside([1000, 0, 0], setup);
            unit.guest = main.prey();
            unit.hears_calls(&[kinds]);
            assert_eq!(unit.monsters.values().all(|brain| brain.sensed().is_some()), knows);
        }
    }

    #[test]
    fn an_ally_in_the_next_unit_is_company() {
        let mut setup = skinner();
        (setup.variant.allies, setup.variant.ally_range) = (setup.model_flags, 9600);
        let mut unit = beside([0; 3], setup);
        let ids: Vec<_> = unit.monsters.keys().copied().collect();
        let ally = |unit: &FrameState| unit.monsters[&ids[0]].ally.map(|ally| ally.at);
        unit.gather_flocks(&ids);
        assert_eq!(ally(&unit), None);
        let other = beside([-4000, 0, 0], skinner());
        unit.set_monsters_afar(other.monsters_from_afar(SHIFT));
        unit.gather_flocks(&ids);
        assert_eq!(ally(&unit), Some([1000, 0, 0]));
    }
}
