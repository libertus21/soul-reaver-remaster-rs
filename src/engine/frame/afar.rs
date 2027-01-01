//! The monsters of the other loaded units. The original keeps everybody in one
//! list, so Raziel, the monsters and their calls know no units
//! (`docs/notes/facing-an-enemy.md` §1, `docs/notes/monster-combat.md` §8e).

use super::flocks::ATTACKING;
use super::{Blow, FrameState};
use crate::engine::blood::{Blood, WORLD_DROPS};
use crate::engine::live::LiveId;
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_hurt::Exposure;
use crate::engine::perception::Prey;
use crate::engine::realm::Plane;
use crate::engine::soul_eater::Sucker;
use crate::engine::weapons::Means;

/// A monster, whatever unit it is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Who {
    pub(in crate::engine) unit: i32,
    pub(in crate::engine) id: LiveId,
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
    pub(super) dead: bool,
    /// Its body, what the others sense of it and what comes out of it.
    pub(super) body: Vec<([i32; 3], i32)>,
    pub(super) prey: Prey,
    pub(super) blood: Blood,
}

/// What a monster does to another one, or to a soul.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Harm {
    Blow(Blow),
    Flames,
    /// It sucks it in.
    Sucks(Sucker),
    /// The soul that it sucked in is its own.
    Feeds(i16),
}

/// Whom it does it to, and who.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    on: Who,
    by: Who,
    harm: Harm,
}

/// Somebody calls those of these `kinds` against `foe`, or against Raziel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Call {
    pub(super) kinds: u32,
    pub(super) foe: Option<Who>,
}

/// What Raziel can do to a monster now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Open {
    pub(super) grab: bool,
    pub(super) stab: bool,
    pub(super) reaver: bool,
    /// He can try, whether it works or not.
    pub(super) tries: bool,
    /// Only the Soul Reaver is worth a try: a human or a boss.
    pub(super) tough: bool,
    pub(super) human: bool,
    /// He can suck its soul out of it.
    pub(super) sip: bool,
}

impl Open {
    fn of(brain: &MonsterBrain) -> Self {
        Self { grab: brain.grabbable(), stab: brain.open_to_a_stab(), reaver: brain.open_to_the_reaver(), tries: brain.invites_a_try(), tough: brain.is_human() || brain.setup.boss, human: brain.is_human(), sip: brain.open_to_a_sip() }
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
    Sip,
}

fn stands(brain: &MonsterBrain) -> bool {
    brain.setup.moves.as_ref().is_some_and(|moves| !moves.body.is_empty())
}

/// What a monster goes for: Raziel, or the one that is its enemy.
pub(super) fn hunted(others: &[Afar], foe: Option<Who>, him: &Prey) -> Option<Prey> {
    match foe {
        Some(who) => others.iter().find(|other| other.who == who).map(|other| other.prey),
        None => Some(*him),
    }
}

impl Hit {
    pub(super) fn new(on: Who, by: Who, harm: Harm) -> Self {
        Self { on, by, harm }
    }
}

impl Afar {
    pub fn seen_from(&self, shift: [i32; 3]) -> Self {
        let moved = |at: [i32; 3]| std::array::from_fn(|axis| at[axis] - shift[axis]);
        let body = self.body.iter().map(|&(at, radius)| (moved(at), radius)).collect();
        Self { at: moved(self.at), body, prey: self.prey.moved(shift.map(|part| -part)), ..self.clone() }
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

    /// A monster has gone into another unit. Those who fight it still do.
    pub fn foe_goes(&mut self, was: (i32, LiveId), is: (i32, LiveId)) {
        let [was, is] = [was, is].map(|(unit, id)| Who { unit, id });
        self.monsters.values_mut().for_each(|brain| brain.rival_goes(was, is));
        self.afar.iter_mut().filter(|afar| afar.who == was).for_each(|afar| afar.who = is);
        self.afar.retain(|afar| afar.who.unit != self.world.level.unit_id.map_or(-1, i32::from));
        self.foe.goes(was, is);
    }

    /// Those of this unit in the plane of Raziel, for the other units.
    pub fn monsters_from_afar(&self, shift: [i32; 3]) -> Vec<Afar> {
        let here = self.monsters.iter().filter(|(id, brain)| self.awake(brain) && !self.cast.away(**id));
        let seen = here.filter_map(|(&id, brain)| {
            let place = self.live.get(id).ok()?.position;
            let moved = |at: [i32; 3]| std::array::from_fn(|axis| at[axis] + shift[axis]);
            Some(Afar {
                who: self.who(id),
                at: moved(place),
                dead: brain.is_dead(),
                body: brain.body(place).into_iter().map(|(at, radius)| (moved(at), radius)).collect(),
                prey: brain.as_prey(place).moved(shift),
                blood: brain.blood(),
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
            let at = self.live.get(id).ok()?.position;
            let faced = brain.faced(at)?;
            // Of a leg of Zephon it is the place itself.
            let pelvis = brain.setup.moves.as_ref().filter(|_| faced == at).map_or(0, |moves| moves.pelvis);
            Some((self.who(id), faced, pelvis))
        });
        own.chain(self.afar.iter().filter(|afar| afar.reachable && !afar.down && afar.kind != crate::engine::zephon::LEG).map(|afar| (afar.who, afar.at, afar.pelvis)))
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
    pub fn take_calls(&mut self) -> Vec<Call> {
        std::mem::take(&mut self.calls)
    }

    /// Monsters of another unit call.
    pub fn hears_calls(&mut self, calls: &[Call]) {
        let Some(prey) = self.guest.or_else(|| self.prey()).filter(|_| !calls.is_empty() && !self.frozen) else { return };
        let others = self.everybody();
        let (spectral, unit) = (self.realm.player_plane() == Plane::Spectral, self.unit_number());
        for (id, brain) in self.monsters.iter_mut().filter(|(id, brain)| brain.is_in(spectral) && self.cast.free(**id)) {
            let Ok(object) = self.live.get(*id) else { continue };
            let who = Who { unit, id: *id };
            let kind = brain.setup.model_flags;
            for call in calls.iter().filter(|call| kind & call.kinds != 0 && call.foe != Some(who)) {
                if let Some(prey) = hunted(&others, call.foe, &prey) {
                    brain.hears_call(object.position, &prey, call.foe);
                }
            }
        }
    }

    /// The monsters of all the units, as those of this one see them.
    pub(super) fn everybody(&self) -> Vec<Afar> {
        let mut all = self.monsters_from_afar([0; 3]);
        all.extend(self.afar.iter().cloned());
        all
    }

    /// The souls of this unit in the plane of Raziel, as the monsters sense them.
    pub(super) fn souls_around(&self) -> impl Iterator<Item = Afar> + '_ {
        let spectral = self.realm.player_plane() == crate::engine::realm::Plane::Spectral;
        let here = self.souls.iter().filter(move |(id, soul)| soul.spectral == spectral && !self.cast.away(**id));
        here.map(|(&id, soul)| Afar {
            who: self.who(id),
            at: soul.position(),
            dead: false,
            body: Vec::new(),
            prey: soul.as_prey(),
            blood: Blood::Blue,
            kind: crate::engine::soul_eater::SOUL,
            pelvis: 0,
            attacks: false,
            down: true,
            reachable: true,
            solid: false,
            open: Open::default(),
        })
    }

    /// The same for the monsters of other units.
    pub fn souls_from_afar(&self, shift: [i32; 3]) -> Vec<Afar> {
        self.souls_around().map(|soul| soul.seen_from(shift.map(|part| -part))).collect()
    }

    /// One monster hurts others. Those of other units hear of it at the end of the tick.
    pub(super) fn hurts(&mut self, hit: Hit) {
        if hit.on.unit != self.unit_number() {
            self.hits_abroad.push(hit);
            return;
        }
        let id = hit.on.id;
        let Ok(at) = self.live.get(id).map(|object| object.position) else { return };
        match hit.harm {
            // The next tick of the souls uses it.
            Harm::Sucks(sucker) => {
                self.suckers.retain(|other| other.monster != sucker.monster);
                self.suckers.push(sucker);
            }
            Harm::Feeds(juice) => _ = self.monsters.entry(id).and_modify(|brain| brain.eats_up(juice)),
            Harm::Blow(blow) => {
                let Some(brain) = self.monsters.get_mut(&id).filter(|brain| !brain.held()) else { return };
                brain.blames(Some(hit.by));
                let _ = self.takes_blow(id, at, blow, false);
                self.monsters.entry(id).and_modify(|brain| brain.blames(None));
            }
            Harm::Flames => {
                let wound = self.monsters.get_mut(&id).and_then(|brain| brain.exposed(Exposure::Fire).then(|| brain.own_wound(id, WORLD_DROPS)));
                self.wound(wound.flatten());
            }
        }
    }

    pub fn take_hits_abroad(&mut self) -> Vec<Hit> {
        std::mem::take(&mut self.hits_abroad)
    }

    /// Those of a unit that is `shift` away, in the coordinates of this one.
    pub fn takes_hits(&mut self, hits: &[Hit], shift: [i32; 3]) {
        let unit = self.unit_number();
        let moved = |at: [i32; 3]| std::array::from_fn(|axis| at[axis] + shift[axis]);
        for hit in hits.iter().filter(|hit| hit.on.unit == unit) {
            let harm = match hit.harm.clone() {
                Harm::Blow(blow) => Harm::Blow(Blow { from: moved(blow.from), ..blow }),
                Harm::Sucks(sucker) => {
                    let body = sucker.body.iter().map(|&(at, radius)| (moved(at), radius)).collect();
                    Harm::Sucks(Sucker { at: moved(sucker.at), body, ..sucker })
                }
                other => other,
            };
            self.hurts(Hit { harm, ..*hit });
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
    use crate::engine::monster_hurt::THROWN;
    use crate::engine::monster_hurt::tests::wounded;
    use crate::engine::soul::Soul;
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
    fn one_lap_stuns_a_vampire_of_the_next_unit_and_hurts_a_human() {
        use crate::engine::monster_hurt::{DYING, STUNNED};
        let after = |flags: u32, ability: u32| {
            let mut main = FrameState::new(world_with_floor(0, 0));
            tick(&mut main, 0);
            main.player_abilities = ability;
            let mut unit = beside([-5000, 0, 0], wounded(flags).setup.clone());
            let id = *unit.monsters.keys().next().expect("a monster");
            unit.cast.enter(9, id, 0, crate::engine::cast::Manner { circled: true, ..Default::default() });
            let health = unit.monsters[&id].health();
            for step in 0..66u64 {
                let turn = step as f64 * std::f64::consts::TAU / 64.0;
                assert!(main.place_player([(400.0 * turn.cos()) as i32, (400.0 * turn.sin()) as i32, 0]));
                (main.player_moving, main.stride, main.player_grounded, main.ticks) = (true, super::super::Stride::Walk, true, step);
                main.tick_circling();
                main.circle_beside(&mut unit, SHIFT.map(|part| -part));
            }
            (unit.monsters[&id].state(), unit.monsters[&id].health() == health, main.circle().map(|circle| circle.closed))
        };
        let constrict = crate::engine::constrict::CONSTRICT;
        assert_eq!(after(0x42, constrict), (STUNNED, true, Some(None)));
        assert_eq!(after(8, constrict).0, DYING);
        let none = after(0x42, 0);
        assert!(none.0 != STUNNED && none.2.is_none());
    }

    #[test]
    fn the_wave_of_a_glyph_goes_over_the_next_unit_once_and_crosses_with_him() {
        use crate::engine::glyphs::{FORCE, Wave};
        let mut main = FrameState::new(world_with_floor(0, 0));
        main.world.level.unit_id = Some(1);
        tick(&mut main, 0);
        let mut unit = beside([-3000, 0, 0], skinner());
        let id = *unit.monsters.keys().next().expect("a monster");
        main.wave = Wave::of(FORCE, [0; 3]);
        for _ in 0..4 {
            main.tick_wave();
            main.wave_beside(&mut unit, SHIFT.map(|part| -part));
        }
        assert_ne!(unit.monsters[&id].state(), THROWN, "it is 2000 away");
        for _ in 0..8 {
            main.tick_wave();
            main.wave_beside(&mut unit, SHIFT.map(|part| -part));
        }
        assert_eq!(unit.monsters[&id].state(), THROWN);
        assert_eq!(main.wave.as_ref().map(|wave| wave.at), Some([0; 3]));
        main.walk_into_unit(&mut unit, SHIFT.map(|part| -part));
        let wave = main.wave.as_mut().expect("it goes on");
        assert_eq!(wave.at, SHIFT.map(|part| -part));
        assert!(!wave.reaches(Who { unit: 2, id }, [-3000, 0, 0]), "it was there before");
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
            unit.hears_calls(&[Call { kinds, foe: None }]);
            assert_eq!(unit.monsters.values().all(|brain| brain.sensed().is_some()), knows);
        }
    }

    #[test]
    fn a_blow_of_one_monster_hurts_another_in_this_unit_or_the_next() {
        let mut unit = beside([0; 3], skinner());
        let id = *unit.monsters.keys().next().expect("a monster");
        let by = Who { unit: 7, id };
        let blow = Blow { from: [0, -500, 0], damage: 0x1000, push_distance: 200, push_frames: 4, fire: false };
        let on = unit.who(id);
        unit.hurts(Hit::new(on, by, Harm::Blow(blow)));
        assert_eq!(unit.monsters[&id].health(), 0x1000);
        unit.monsters.values_mut().for_each(MonsterBrain::picks_enemy);
        assert_eq!((unit.monsters[&id].rival(), unit.monsters[&id].sensed()), (Some(by), None), "it knows who did it");

        let mut other = beside([0; 3], skinner());
        other.world.level.unit_id = Some(3);
        other.hurts(Hit::new(on, by, Harm::Flames));
        let hits = other.take_hits_abroad();
        assert_eq!(hits.len(), 1);
        other.takes_hits(&hits, SHIFT);
        assert_eq!(other.monsters.values().next().map(MonsterBrain::health), Some(0x2000), "not one of its own");
        assert!(other.take_hits_abroad().is_empty());
    }

    #[test]
    fn a_ghost_sucks_in_a_soul_of_the_next_unit() {
        let (mut unit, mut other) = (beside([0; 3], skinner()), beside([0; 3], skinner()));
        other.world.level.unit_id = Some(3);
        for unit in [&mut unit, &mut other] {
            unit.guest = Some(crate::engine::monster_ghost::tests::prey(-20_000));
        }
        other.monsters.clear();
        let mut soul = Soul::placed([900, 0, 300]);
        soul.spectral = false;
        other.queue_spawn_soul(soul);
        other.stage_post_frame_changes().expect("it appears");
        let eater = unit.who(*unit.monsters.keys().next().expect("a monster"));
        let seen = other.souls_from_afar(SHIFT);
        assert_eq!(seen.iter().map(|soul| (soul.unit(), soul.at)).collect::<Vec<_>>(), [(3, [5900, 0, 300])]);
        unit.set_monsters_afar(seen.clone());
        assert!(unit.everybody().iter().any(|one| one.kind == crate::engine::soul_eater::SOUL));

        let health = unit.monsters[&eater.id].health();
        let fed = (0..600).find(|_| {
            let sucker = Sucker { soul: seen[0].who.id, monster: eater, at: [5000, 0, 300], waist: [5000, 0, 300], body: vec![([5000, 0, 300], 100)] };
            unit.hurts(Hit::new(seen[0].who, eater, Harm::Sucks(sucker)));
            other.takes_hits(&unit.take_hits_abroad(), SHIFT.map(|part| -part));
            other.tick_souls();
            unit.takes_hits(&other.take_hits_abroad(), SHIFT);
            unit.monsters[&eater.id].health() > health
        });
        assert!(fed.is_some_and(|ticks| ticks > 20), "{fed:?}");
        assert!(other.souls.is_empty() && unit.souls.is_empty());
    }

    #[test]
    fn what_a_monster_throws_hurts_another_one_but_not_the_one_that_threw_it() {
        for own in [false, true] {
            let mut unit = beside([0; 3], skinner());
            unit.guest = Some(crate::engine::monster_ghost::tests::prey(-20_000));
            let id = *unit.monsters.keys().next().expect("a monster");
            let by = own.then(|| unit.who(id));
            unit.bolts.push(super::super::Bolt { by, ..super::super::Bolt::hostile([0, -900, 300], [0, 900, 300], 100, 1, None) });
            (0..60).for_each(|_| unit.tick_bolts());
            assert_eq!(unit.monsters[&id].health(), if own { 0x2000 } else { 0x1000 });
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
