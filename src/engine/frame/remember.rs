//! A unit in a saved game, and Raziel (`docs/notes/saved-games.md`).


use super::FrameState;
use super::strays::GUESTS;
use crate::engine::cast;
use crate::engine::event_runtime::EventRuntime;
use crate::engine::live::LiveId;
use crate::engine::memory::{Hero, Thing, UnitMemory, Wounds};
use crate::engine::weapons::PLACED_DEAD;

impl FrameState {
    pub fn hero(&self) -> Hero {
        Hero { abilities: self.player_abilities, deeds: self.player_deeds, energy: self.energy, goodwill: self.goodwill, ..self.player_health.note() }
    }

    /// Raziel as he was, with all the health of the realm he is in.
    pub fn recall_hero(&mut self, hero: &Hero) {
        (self.player_abilities, self.player_deeds, self.energy, self.goodwill) = (hero.abilities, hero.deeds, hero.energy, hero.goodwill);
        self.player_health.recall(hero, self.realm.player_plane());
    }

    /// What of this unit is not as its file has it, with its scripts.
    pub fn remember(&self, scripts: Option<&EventRuntime>) -> UnitMemory {
        let mut memory = UnitMemory { gone: self.cast.lost().range(..GUESTS).copied().collect(), ..UnitMemory::default() };
        if let Some(events) = scripts {
            memory.vars = events.changed_vars();
            (memory.groups, memory.lifts) = events.changed_groups();
        }
        for (slot, id) in self.cast.roles().filter(|(slot, _)| *slot < GUESTS) {
            let Some(thing) = self.thing(id) else { continue };
            let fades = self.monsters.get(&id).is_some_and(|brain| brain.fades());
            if fades && thing.wounds.is_some_and(|wounds| wounds.souled) {
                memory.gone.insert(slot);
            } else {
                memory.things.insert(slot, thing);
            }
        }
        memory
    }

    pub(super) fn thing(&self, id: LiveId) -> Option<Thing> {
        let object = self.live.get(id).ok()?;
        let switch = self.switches.get(&id).map(|switch| switch.note());
        let path = self.movers.get(&id).map(|mover| mover.note());
        let brain = self.monsters.get(&id);
        let wounds = brain.map(|brain| {
            let wounds = brain.note();
            // A soul that he has not eaten comes out of the body again.
            let free = self.souls.values().any(|soul| soul.body == Some(id));
            Wounds { souled: wounds.souled && !free, ..wounds }
        });
        let block = self.blocks.get(&id);
        // What he holds goes back to its place.
        let weapon = self.weapons.contains_key(&id) && self.player_held != Some(id);
        if switch.is_none() && path.is_none() && wounds.is_none() && block.is_none() && !weapon {
            return None;
        }
        let part = self.cast.part(id)?;
        let mut turned = block.map_or(object.rotation, |block| block.turned());
        if let Some(brain) = brain {
            turned[2] = brain.facing() as i16;
        }
        let at = block.map_or(object.position, |block| block.base());
        Some(Thing { at, turned, undrawn: part.undrawn, away: part.away, switch, path, wounds, unit: None })
    }

    /// Give a unit that has just been loaded back what it was. Its objects are
    /// still to appear.
    pub fn recall(&mut self, memory: &UnitMemory) {
        if let Some(events) = &mut self.event_runtime {
            events.recall(memory);
        }
        self.cast.lose(&memory.gone);
        self.spawn_queue.iter().for_each(|spawn| super::keep_record(&mut self.records, spawn));
        self.spawn_queue.retain(|spawn| spawn.role.is_none_or(|(slot, ..)| !memory.gone.contains(&slot)));
        for spawn in &mut self.spawn_queue {
            let Some((slot, flags, manner)) = &mut spawn.role else { continue };
            let Some(thing) = memory.things.get(slot) else { continue };
            *flags = if thing.away { *flags | cast::HIDDEN } else { *flags & !cast::HIDDEN };
            manner.undrawn = thing.undrawn;
            if spawn.anchor.is_none() {
                (spawn.position, spawn.rotation) = (thing.at, thing.turned);
            }
            if let (Some(switch), Some(note)) = (&mut spawn.switch, thing.switch) {
                switch.recall(note);
            }
            if let (Some(mover), Some(note)) = (&mut spawn.mover, thing.path) {
                mover.recall(note);
            }
            if let (Some(setup), Some(wounds)) = (&mut spawn.monster, thing.wounds) {
                setup.facing = thing.turned[2].into();
                // In another unit it is taken there from this one.
                (setup.lost, setup.freed) = (wounds.lost, wounds.freed);
                if wounds.dead {
                    // No weapon comes out of it: that is for those that a level
                    // places run through.
                    (setup.behaviour, setup.initial_behaviour, setup.death) = (PLACED_DEAD, PLACED_DEAD, setup.death.max(1));
                    setup.placed_soul = wounds.souled;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::cast::Manner;
    use crate::engine::clock::ObjectTick;
    use crate::engine::monster::MonsterSetup;
    use crate::engine::pickups::Energy;
    use crate::engine::movers::tests::mover;
    use crate::engine::world::World;
    use crate::monster_data::{MonsterAttributes, tests::synthetic_monster};

    /// A lift (record 2), two monsters (3 and 5) and something else (4).
    fn unit(memory: Option<&UnitMemory>) -> FrameState {
        let attributes = MonsterAttributes::parse(&synthetic_monster(0, &[(640, 240, 2, 11, false)])).expect("monster record");
        let setup = MonsterSetup::new(&attributes, &[]);
        let mut frame = FrameState::without_player(World::default());
        for slot in 2..6 {
            let monster = setup.clone().filter(|_| slot % 2 == 1);
            frame.queue_spawn_monster(format!("thing{slot}"), None, [0, 0, 30], [0; 3], None, monster);
            frame.furnish_spawn([0; 3], None, (slot == 2).then(|| mover(0, 4, &[])));
            frame.cast_spawn(slot, 0, Manner::default());
        }
        if let Some(memory) = memory {
            frame.recall(memory);
        }
        frame.run_tick(ObjectTick::step(0)).expect("a tick");
        frame
    }

    #[test]
    fn a_unit_comes_back_as_it_was_left() {
        let mut left = unit(None);
        let who = |frame: &FrameState, slot: usize| frame.cast().who(slot);
        let monster = who(&left, 3).expect("a monster");
        left.despawn_queue.push(who(&left, 4).expect("something"));
        for tick in 1..9 {
            left.run_tick(ObjectTick::step(tick)).expect("a tick");
        }
        left.live.get_mut(monster).expect("live").position = [500, -40, 30];
        let memory = left.remember(left.events());
        assert_eq!(memory.gone, [4].into());
        assert_eq!(memory.things.keys().copied().collect::<Vec<_>>(), [2, 3, 5]);
        assert!(memory.things[&2].path.is_some_and(|path| path[0] > 0), "the lift moves");

        let back = unit(Some(&memory));
        assert_eq!(who(&back, 4), None);
        let again = back.remember(back.events());
        assert_eq!(again.gone, memory.gone, "it is still gone in the next save");
        assert_eq!((again.things[&3].at, again.things[&2].path), ([500, -40, 30], memory.things[&2].path));
    }

    #[test]
    fn a_dead_body_stays_dead_and_gives_its_soul_once() {
        for souled in [false, true] {
            let body = Thing { at: [9, 9, 30], wounds: Some(Wounds { lost: 1 << 20, dead: true, souled, freed: false }), ..Thing::default() };
            let memory = UnitMemory { things: [(3, body)].into(), ..UnitMemory::default() };
            let mut frame = unit(Some(&memory));
            let id = frame.cast().who(3).expect("the body");
            let brain = frame.monsters.get_mut(&id).expect("a monster");
            assert!(brain.defeated() && !brain.gone());
            assert_eq!(brain.soul().is_none(), souled);
            assert!(brain.soul().is_none());
        }
    }

    #[test]
    fn raziel_keeps_what_he_can_do_and_wakes_up_full() {
        let mut frame = FrameState::without_player(World::default());
        let hero = Hero { abilities: 0x48, deeds: 3, bars: 2, pieces: 6, fed: true, perished: true, energy: Energy { now: 4, most: 9 }, goodwill: -41 };
        frame.recall_hero(&hero);
        assert_eq!(frame.hero(), hero);
        assert!(frame.player_health.is_full(frame.realm.player_plane()));
    }
}
