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
            // One that a script made, or showed, stays so.
            *flags = if !thing.away { *flags & !(cast::HIDDEN | cast::WAITS) } else if *flags & cast::WAITS != 0 { *flags } else { *flags | cast::HIDDEN };
            manner.undrawn = thing.undrawn;
            // The realm goes on moving only what has not moved by itself.
            spawn.anchor = spawn.anchor.take().filter(|anchor| anchor.puts_at(thing.at));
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
                if let Some((index, variant)) = setup.possessed.filter(|_| wounds.possessed) {
                    (setup.variant_index, setup.variant) = (index, variant);
                }
                if !wounds.dead && setup.initial_behaviour == PLACED_DEAD {
                    // It has got up.
                    (setup.behaviour, setup.initial_behaviour) = (setup.triggered_behaviour, setup.triggered_behaviour);
                }
                if wounds.dead {
                    if !wounds.as_placed {
                        // No weapon comes out of it, and no water brings it back: that
                        // is for those that a level places so.
                        (setup.behaviour, setup.initial_behaviour, setup.death) = (PLACED_DEAD, PLACED_DEAD, 1);
                    }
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
    use crate::engine::realm::RealmAnchor;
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
    fn what_the_realm_moves_comes_back_where_it_went_by_itself() {
        let home = [10, 20, 30];
        let comes_back = |at: [i32; 3]| {
            let mut frame = FrameState::without_player(World::default());
            frame.queue_spawn("block", home.map(i32::from));
            frame.cast_spawn(3, 0, Manner::default());
            frame.spawn_queue[0].anchor = RealmAnchor::new(home, [0, -46, -16]);
            frame.recall(&UnitMemory { things: [(3, Thing { at, ..Thing::default() })].into(), ..UnitMemory::default() });
            frame.run_tick(ObjectTick::step(0)).expect("a tick");
            let id = frame.cast().who(3).expect("the block");
            (frame.live.get(id).expect("live").position, frame.anchors.len())
        };
        assert_eq!(comes_back([10, -620, 30]), ([10, -620, 30], 0), "he pushed it");
        assert_eq!(comes_back([10, 20, 30]), ([10, 20, 30], 1));
        assert_eq!(comes_back([10, -26, 14]), ([10, 20, 30], 1), "saved in the spectral realm");
    }

    #[test]
    fn a_body_that_a_wraith_took_is_still_up_and_one_that_lies_as_placed_can_still_rise() {
        let brain = |wounds: Wounds| {
            let attributes = MonsterAttributes { flags: 2, ..MonsterAttributes::parse(&synthetic_monster(0, &[(640, 240, 2, 11, false); 3])).expect("monster record") };
            let corpse = |command, value| crate::level::InstanceParam { command, args: vec![value] };
            let setup = MonsterSetup::new(&attributes, &[corpse(6, 1), corpse(1, 13), corpse(16, 3), corpse(15, 77)]);
            let mut frame = FrameState::without_player(World::default());
            frame.queue_spawn_monster("thing", None, [0, 0, 30], [0; 3], None, setup);
            frame.cast_spawn(3, 0, Manner::default());
            let body = Thing { at: [9, 9, 30], wounds: Some(wounds), ..Thing::default() };
            frame.recall(&UnitMemory { things: [(3, body)].into(), ..UnitMemory::default() });
            frame.stage_post_frame_changes().expect("it appears");
            let id = frame.cast().who(3).expect("the body");
            frame.monsters.remove(&id).expect("a monster")
        };
        let up = brain(Wounds { possessed: true, ..Wounds::default() });
        assert_eq!((up.corpse(), up.setup.variant_index, up.note().possessed), (false, 2, true));
        let lies = brain(Wounds { dead: true, as_placed: true, souled: true, ..Wounds::default() });
        assert!(lies.dries(30, None) && lies.dries(30, Some(-40)) && !lies.dries(30, Some(2000)));
        assert_eq!((lies.setup.variant_index, lies.note().as_placed), (1, true));
        let killed = brain(Wounds { dead: true, ..Wounds::default() });
        assert!(killed.corpse() && !killed.dries(30, None) && !killed.note().as_placed);
    }

    /// The body wakes when the water goes, and what is not a wraith stays where it is.
    #[test]
    fn a_wraith_gets_into_the_body_it_is_the_soul_of() {
        let level = |water: Option<i32>, soul: Option<u32>| {
            let made = |flags: u32| MonsterAttributes { flags, ..MonsterAttributes::parse(&synthetic_monster(0, &[(640, 240, 2, 11, false); 3])).expect("monster record") };
            let param = |command, value| crate::level::InstanceParam { command, args: vec![value] };
            let mut world = World::default();
            world.level.water = water;
            let mut frame = FrameState::without_player(world);
            let far = [30000, 0, 0];
            frame.guest = Some(crate::engine::perception::Prey { position: far, sight_point: far, silent: true, moving: false, attacking: false, facing: 0, body: None, guard: Default::default() });
            let body = MonsterSetup::new(&made(2), &[param(6, 1), param(1, 13), param(16, 3)]);
            for (slot, setup) in [(0, body), (1, MonsterSetup::new(&made(soul.unwrap_or(2)), &[]))] {
                frame.queue_spawn_monster(format!("thing{slot}"), None, [0, 0, 30], [0; 3], None, setup);
                frame.cast_spawn(slot, 0, Manner::default());
            }
            frame.stage_post_frame_changes().expect("they appear");
            let [body, other] = [0, 1].map(|slot| frame.cast().who(slot).expect("a monster"));
            if soul.is_some() {
                frame.wake_with(body, Some(other));
            }
            (0..4).for_each(|tick| drop(frame.run_tick(ObjectTick::step(tick)).expect("a tick")));
            (frame.monsters[&body].corpse(), frame.monsters[&body].setup.variant_index, frame.monsters.contains_key(&other))
        };
        assert_eq!(level(Some(300), None), (true, 1, true), "under water");
        assert_eq!(level(None, None), (false, 1, true), "without a wraith");
        assert_eq!(level(Some(300), Some(crate::engine::monster_ghost::WRAITH)), (false, 2, false));
        assert_eq!(level(Some(300), Some(2)), (false, 1, true), "a vampire is no soul");
    }

    #[test]
    fn a_dead_body_stays_dead_and_gives_its_soul_once() {
        for souled in [false, true] {
            let body = Thing { at: [9, 9, 30], wounds: Some(Wounds { lost: 1 << 20, dead: true, souled, ..Wounds::default() }), ..Thing::default() };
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
