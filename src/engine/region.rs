//! The units joined to the player's by doorways, alive together with it
//! (`docs/notes/unit-doorways.md`).
//!
//! Every unit is a [`FrameState`]; only the player's has him. Walking through a
//! doorway makes two units trade places, so each one is found again as it was
//! left: its monsters, its wounds and its doors.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use crate::engine::collision::CollisionMesh;
use crate::engine::doorway::Doorway;
use crate::engine::frame::beyond::{Found, WALL_REACH};
use crate::engine::frame::gate::Beyond;
use crate::engine::frame::strays::Moved;
use crate::engine::frame::{FLOOR_REACH, FrameError, FrameState};
use crate::engine::live::LiveId;
use crate::engine::memory::Memory;
use crate::engine::play::{self, RunError};
use crate::engine::planner::Near;
use crate::engine::scene::SceneAssets;
use crate::engine::world::{World, WorldError};

/// How many doorways away a unit is kept alive and drawn.
const DEPTH: usize = 2;

/// A unit as it lies around the player's, behind one or more doorways.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    /// What to add to its coordinates to get the player's unit's.
    pub shift: [i32; 3],
    /// The doorways on the way, the nearest first, in those coordinates.
    pub doors: Vec<Doorway>,
}

/// A monster of a saved game that was in another unit than its own.
#[derive(Clone)]
struct Roamer {
    home: String,
    slot: usize,
    unit: String,
    /// It, out of its own unit, while the other one is not loaded.
    moved: Option<(LiveId, Moved)>,
}

/// A monster that has gone from one unit into another, by who it was and is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub from: (String, LiveId),
    pub to: (String, LiveId),
}

#[derive(Clone, Default)]
pub struct Region {
    units: BTreeMap<String, FrameState>,
    places: Vec<Place>,
    /// Units that the doorways name and that do not exist.
    missing: BTreeSet<String>,
    /// The saved game that this one goes on from. A unit takes what is of it
    /// when it is loaded.
    memory: Memory,
    roamers: Vec<Roamer>,
    changes: Vec<Change>,
}

pub fn key(name: &str) -> String {
    name.to_ascii_lowercase()
}

impl Region {
    /// Around a unit of a saved game.
    pub fn of(memory: Memory) -> Self {
        let things = memory.units.iter().flat_map(|(home, unit)| unit.things.iter().map(move |(slot, thing)| (home, *slot, thing)));
        let away = things.filter_map(|(home, slot, thing)| Some(Roamer { home: home.clone(), slot, unit: thing.unit.clone()?, moved: None }));
        Self { roamers: away.collect(), memory, ..Self::default() }
    }

    /// The game as it is now. `main` is the player's unit.
    pub fn remember(&self, main: &FrameState) -> Memory {
        let mut memory = self.memory.clone();
        memory.ticks += main.ticks();
        memory.day = main.day().ticks();
        memory.hero = main.hero();
        memory.far = main.far();
        for unit in self.units.values().chain([main]) {
            memory.units.insert(key(&unit.world().level.name), unit.remember(main.scripts_of(unit)));
        }
        // What still waits for its unit is as it was.
        for Roamer { home, slot, .. } in &self.roamers {
            let thing = self.memory.units.get(home).and_then(|unit| unit.things.get(slot));
            thing.map(|thing| memory.units.entry(home.clone()).or_default().things.insert(*slot, thing.clone()));
        }
        // A block or a monster in another unit is a thing of its own.
        for (home, thing) in self.units.values().chain([main]).flat_map(FrameState::strays_things) {
            memory.units.entry(home.unit.clone()).or_default().things.insert(home.slot, thing);
        }
        memory
    }

    fn load(&self, main: &FrameState, assets: &mut SceneAssets, bigfile: &Path, name: &str) -> Result<Option<FrameState>, RunError> {
        let mut unit = load(main, assets, bigfile, name)?;
        if let (Some(unit), Some(memory)) = (&mut unit, self.memory.units.get(name)) {
            unit.recall(memory);
        }
        Ok(unit)
    }

    /// The loaded units around the player's. One can have several places.
    pub fn places(&self) -> &[Place] {
        &self.places
    }

    pub fn unit(&self, name: &str) -> Option<&FrameState> {
        self.units.get(name)
    }

    pub fn unit_mut(&mut self, name: &str) -> Option<&mut FrameState> {
        self.units.get_mut(name)
    }

    /// Every unit that is kept, by name.
    pub fn units_mut(&mut self) -> impl Iterator<Item = (&String, &mut FrameState)> {
        self.units.iter_mut()
    }

    /// Units kept, visited or near, without the player's.
    pub fn count(&self) -> usize {
        self.units.len()
    }

    /// Forget every unit: the player was put somewhere else.
    pub fn clear(&mut self) {
        *self = Self::of(std::mem::take(&mut self.memory));
    }

    /// Find the places around `main`. Returns the nearest unit that is not
    /// loaded yet and how many doorways away it is.
    fn join(&mut self, main: &FrameState) -> Option<(String, usize)> {
        let world = main.world();
        let (places, next) = around(&world.level.name, &world.doorways, DEPTH, false, |name| match self.units.get(name) {
            Some(unit) => Known::Loaded(&unit.world().doorways),
            None if self.missing.contains(name) => Known::Missing,
            None => Known::Unknown,
        });
        self.places = places;
        next
    }

    /// Put a monster of a saved game in the unit where it was, once that is loaded.
    /// Its own unit makes it. Returns whether there was one.
    fn settle(&mut self, main: &mut FrameState, assets: &mut SceneAssets, bigfile: &Path) -> Result<bool, RunError> {
        let here = key(&main.world().level.name);
        for index in 0..self.roamers.len() {
            let Roamer { home, slot, unit, .. } = &self.roamers[index];
            let (home, slot, unit) = (home.clone(), *slot, unit.clone());
            let there = unit == here || self.units.contains_key(&unit);
            if there && home != here && !self.units.contains_key(&home) {
                let Some(own) = self.load(main, assets, bigfile, &home)? else { continue };
                self.units.insert(home.clone(), own);
                self.tick_unit(main, &home).map_err(RunError::engine)?;
            }
            if self.roamers[index].moved.is_none() {
                let number = |main: &FrameState, own: &FrameState, id| own.number_of(id, main.scripts_of(own));
                let own = if home == here { Some(&*main) } else { self.units.get(&home) };
                let Some((id, number)) = own.and_then(|own| own.cast().who(slot).map(|id| (id, number(main, own, id)))) else { continue };
                let own = if home == here { &mut *main } else { self.units.get_mut(&home).expect("it is loaded") };
                self.roamers[index].moved = own.take_monster(id, number).map(|moved| (id, moved));
            }
            if there {
                let roamer = self.roamers.remove(index);
                let there = if unit == here { Some(main) } else { self.units.get_mut(&unit) };
                if let Some((there, (id, moved))) = there.zip(roamer.moved) {
                    let now = there.put(moved, [0; 3]);
                    self.changes.push(Change { from: (home, id), to: (unit, now) });
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The monsters that have gone from one unit into another since the last call,
    /// by the names of the units in small letters.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// Load the nearest unit that is missing, up to `depth` doorways away.
    /// Returns whether there was one, so a window can load one per frame.
    pub fn load_next(
        &mut self,
        main: &mut FrameState,
        assets: &mut SceneAssets,
        bigfile: &Path,
        depth: usize,
    ) -> Result<bool, RunError> {
        if self.settle(main, assets, bigfile)? {
            return Ok(true);
        }
        let Some((name, _)) = self.join(main).filter(|(_, away)| *away <= depth) else { return Ok(false) };
        match self.load(main, assets, bigfile, &name)? {
            Some(unit) => {
                self.units.insert(name.clone(), unit);
                self.join(main);
                // One tick puts its objects in place.
                self.tick_unit(main, &name).map_err(RunError::engine)?;
            }
            None => {
                self.missing.insert(name);
            }
        }
        Ok(true)
    }

    /// One tick of every unit around `main`.
    pub fn tick(&mut self, main: &mut FrameState) -> Result<(), FrameError> {
        self.fetch(main);
        let names: BTreeSet<String> = self.places.iter().map(|place| place.name.clone()).collect();
        main.wake_scripts(names.iter().filter_map(|name| self.units.get(name)));
        if let Some((name, target, way)) = main.take_worked()
            && let Some(unit) = self.units.get_mut(&name)
        {
            unit.mark_fixture(target, way);
        }
        for (name, id, worked) in main.take_worked_switches() {
            if let Some(unit) = self.units.get_mut(&name) {
                unit.put_switch(id, worked);
            }
        }
        names.iter().try_for_each(|name| {
            self.share_paths(main);
            self.tick_unit(main, name)
        })?;
        self.share_paths(main);
        self.units.iter_mut().filter(|(name, _)| !names.contains(*name)).for_each(|(_, unit)| unit.unload());
        // One doorway away is as far as his hands go.
        let next = self.places.iter().filter(|place| place.doors.len() == 1);
        let found = next.filter_map(|place| Some((place, self.units.get(&place.name)?.found_fixtures(place.shift))));
        main.look_beyond(found.flat_map(|(place, found)| found.map(|found| Found { unit: Some(place.name.clone()), ..found })).collect());
        if let Some(at) = main.player_position() {
            let units = self.places.iter().filter_map(|place| Some((self.units.get(&place.name)?, place.shift)));
            let edges = units.flat_map(|(unit, shift)| unit.edges([0, 1, 2].map(|axis| at[axis] - shift[axis])).map(move |mesh| (mesh, shift)));
            let around: Vec<_> = edges.collect();
            main.grab_ledge_beyond(&around);
        }
        let next = self.places.iter().filter(|place| place.doors.len() == 1 && !place.doors[0].warp);
        let next: Vec<_> = next.filter_map(|place| Some((place, self.units.get(&place.name)?))).collect();
        main.look_at_switches(next.iter().flat_map(|(place, unit)| unit.found_switches(&place.name, place.shift)).collect());
        // What lies behind a warp gate is not beside him.
        let beside = self.places.iter().filter(|place| !place.doors.iter().any(|door| door.warp));
        let beside: Vec<_> = beside.filter_map(|place| Some((&self.units.get(&place.name)?.world().collision, place.shift))).collect();
        main.tell_floors_beyond(&beside);
        let seen = self.places.iter().filter(|place| !place.doors.iter().any(|door| door.warp));
        let seen: Vec<_> = seen.filter_map(|place| Some((self.units.get(&place.name)?.world().camera_walls(), place.shift))).collect();
        main.tell_sight_beyond(&seen);
        next.iter().for_each(|(place, unit)| main.take_solids_beyond(unit, place.shift));
        self.tell_ways(main);
        self.pass_hits(main);
        self.pass_blocks(main);
        self.pass_throws(main);
        self.pass_sent(main);
        self.tell_monsters(main);
        self.tell_doorsteps(main);
        if let Some(room) = main.gate_target() {
            if let Some(unit) = self.units.get_mut(room) {
                unit.seen_through_gate();
            }
            main.look_through_gate(match self.units.get(room) {
                None => Beyond::Unknown,
                Some(unit) if unit.gate_awake() => Beyond::Awake,
                Some(_) => Beyond::Asleep,
            });
        }
        // One torch shines at a time, and only in a unit that is near.
        let taken = main.shining().is_some();
        let dark = self.units.iter_mut().filter(|(name, _)| taken || !names.contains(*name));
        dark.for_each(|(_, unit)| unit.stop_shining());
        Ok(())
    }

    /// Each monster near a doorway is told the terrain behind it: the original tries that
    /// of every unit.
    fn tell_doorsteps(&mut self, main: &mut FrameState) {
        let home = key(&main.world().level.name);
        let near: BTreeSet<&str> = self.places.iter().map(|place| place.name.as_str()).chain([home.as_str()]).collect();
        let mut told = Vec::new();
        for &name in &near {
            let unit = |name: &str| if name == home { Some(&*main) } else { self.units.get(name) };
            let Some(own) = unit(name) else { continue };
            let roamers = own.roamers();
            if roamers.is_empty() {
                continue;
            }
            let mut open = Vec::new();
            let mut beside: BTreeSet<(String, [i32; 3])> = BTreeSet::new();
            for door in own.world().doorways.iter().filter(|door| !door.warp) {
                let target = key(&door.target);
                let there = unit(&target).filter(|_| near.contains(target.as_str()));
                let Some(corner) = there.and_then(|unit| twin(&unit.world().doorways, door)).map(|twin| twin.corner) else { continue };
                open.push(door.number);
                beside.insert((target, std::array::from_fn(|axis| door.corner[axis] - corner[axis])));
            }
            for (id, at) in roamers {
                let mut ground = CollisionMesh::default();
                for (target, shift) in &beside {
                    let next = unit(target).expect("it is loaded");
                    let walls = next.world().monster_walls();
                    ground.take_surfaces(walls, *shift, at, FLOOR_REACH);
                    ground.take_walls(walls, *shift, at, WALL_REACH, true);
                    ground.take_sight(walls, *shift, at, WALL_REACH);
                    for door in next.closed_doors() {
                        ground.take_walls(door, *shift, at, WALL_REACH, false);
                        ground.take_sight(door, *shift, at, WALL_REACH);
                    }
                }
                for door in own.closed_doors() {
                    ground.take_walls(door, [0; 3], at, WALL_REACH, false);
                    ground.take_sight(door, [0; 3], at, WALL_REACH);
                }
                told.push((name.to_owned(), id, at, ground, open.clone()));
            }
        }
        for (name, id, at, ground, open) in told {
            let unit = if name == home { &mut *main } else { self.units.get_mut(&name).expect("it was there") };
            unit.set_ground(id, at, ground, open);
        }
    }

    /// Only so many monsters of all the units have a path at a time.
    fn share_paths(&mut self, main: &mut FrameState) {
        let all = main.paths() + self.units.values().map(FrameState::paths).sum::<usize>();
        main.set_paths_elsewhere(all - main.paths());
        for unit in self.units.values_mut() {
            unit.set_paths_elsewhere(all - unit.paths());
        }
    }

    /// Every unit with monsters is told the ways through the ones around it: the
    /// original tries those of every loaded unit. Behind a warp gate is not around.
    fn tell_ways(&mut self, main: &mut FrameState) {
        let beside = self.places.iter().filter(|place| !place.doors.iter().any(|door| door.warp));
        let beside = beside.filter_map(|place| Some((place.name.clone(), self.units.get(&place.name)?.ways(place.shift))));
        let all: Vec<_> = std::iter::once((String::new(), main.ways([0; 3]))).chain(beside).collect();
        let around = |own: &str, shift: [i32; 3]| {
            let others = all.iter().filter(|(name, _)| name != own);
            others.map(|(_, near)| Near { shift: std::array::from_fn(|axis| near.shift[axis] - shift[axis]), ..near.clone() }).collect()
        };
        main.set_ways_beyond(around("", [0; 3]));
        for place in self.places.iter().filter(|place| place.doors.iter().any(|door| door.warp)) {
            if let Some(unit) = self.units.get_mut(&place.name) {
                unit.set_ways_beyond(Vec::new());
            }
        }
        for (name, near) in &all[1..] {
            if let Some(unit) = self.units.get_mut(name) {
                unit.set_ways_beyond(around(name, near.shift));
            }
        }
    }

    /// The monsters of all the loaded units that are not behind a warp gate know of
    /// each other and hear each other's calls, and he knows of them all.
    fn tell_monsters(&mut self, main: &mut FrameState) {
        let mut beside: Vec<(&String, [i32; 3])> = Vec::new();
        for place in self.places.iter().filter(|place| !place.doors.iter().any(|door| door.warp)) {
            if beside.iter().all(|(name, _)| **name != place.name) {
                beside.push((&place.name, place.shift));
            }
        }
        let mut all = main.monsters_from_afar([0; 3]);
        all.extend(main.souls_from_afar([0; 3]));
        let mut calls = vec![main.take_calls()];
        for (name, shift) in &beside {
            let unit = self.units.get_mut(*name);
            calls.push(unit.map_or(Vec::new(), |unit| {
                all.extend(unit.monsters_from_afar(*shift));
                all.extend(unit.souls_from_afar(*shift));
                unit.take_calls()
            }));
        }
        let tell = |index: usize, unit: &mut FrameState, shift: [i32; 3]| {
            let own = unit.unit_number();
            unit.set_monsters_afar(all.iter().filter(|afar| afar.unit() != own).map(|afar| afar.seen_from(shift)).collect());
            let others = calls.iter().enumerate().filter(|(other, _)| *other != index);
            unit.hears_calls(&others.flat_map(|(_, kinds)| kinds.iter().copied()).collect::<Vec<_>>());
        };
        tell(0, main, [0; 3]);
        for (index, (name, shift)) in beside.iter().enumerate() {
            if let Some(unit) = self.units.get_mut(*name) {
                tell(index + 1, unit, *shift);
            }
        }
    }

    /// What monsters did to those of other units.
    fn pass_hits(&mut self, main: &mut FrameState) {
        let places: BTreeMap<String, [i32; 3]> = self.places.iter().rev().map(|place| (place.name.clone(), place.shift)).collect();
        let mut hits = vec![(main.take_hits_abroad(), [0; 3])];
        hits.extend(places.iter().filter_map(|(name, shift)| Some((self.units.get_mut(name)?.take_hits_abroad(), *shift))));
        for (hits, from) in hits.iter().filter(|(hits, _)| !hits.is_empty()) {
            main.takes_hits(hits, from.map(|part| -part));
            for (name, shift) in &places {
                if let Some(unit) = self.units.get_mut(name) {
                    unit.takes_hits(hits, std::array::from_fn(|axis| shift[axis] - from[axis]));
                }
            }
        }
    }

    /// The blocks that stand in his unit and are of the next one come into it,
    /// and he is told what lies around the one that he holds.
    fn pass_blocks(&mut self, main: &mut FrameState) {
        let next = || self.places.iter().filter(|place| place.doors.len() == 1);
        if let Some(at) = main.asks_for_sides() {
            let sides = next().filter_map(|place| Some(self.units.get(&place.name)?.side(place.shift))).collect();
            main.tell_sides(at, sides);
        }
        for place in next() {
            let Some(unit) = self.units.get_mut(&place.name) else { continue };
            for id in unit.strayed(main, place.shift) {
                let taken = unit.take_block(id, unit.number_of(id, main.scripts_of(unit)));
                taken.map(|block| main.put_block(block, place.shift));
            }
        }
    }

    /// The monster of the next unit that he grabs or stabs comes into his.
    fn fetch(&mut self, main: &mut FrameState) {
        let Some((number, id)) = main.fetches() else { return };
        let of = |place: &&Place| self.units.get(&place.name).is_some_and(|unit| unit.unit_number() == number);
        let place = self.places.iter().find(of).map(|place| (place.name.clone(), place.shift));
        let now = place.and_then(|(name, shift)| {
            let unit = self.units.get_mut(&name)?;
            let scripts = unit.number_of(id, main.scripts_of(unit));
            let now = main.put(unit.take_monster(id, scripts)?, shift);
            let is = (main.unit_number(), now);
            self.units.values_mut().chain([&mut *main]).for_each(|unit| unit.foe_goes((number, id), is));
            self.changes.push(Change { from: (name, id), to: (key(&main.world().level.name), now) });
            Some(now)
        });
        main.fetched(now);
    }

    /// The monsters that a script put in another unit go there, and their own
    /// units hear of those that are no more.
    fn pass_sent(&mut self, main: &mut FrameState) {
        let home = key(&main.world().level.name);
        let names: Vec<String> = self.units.keys().cloned().chain([home.clone()]).collect();
        let shift = |name: &String| if *name == home { Some([0; 3]) } else { self.places.iter().find(|place| place.name == *name).map(|place| place.shift) };
        let number = |unit: &FrameState| unit.world().level.unit_id;
        for from in &names {
            let Some(unit) = (if *from == home { Some(&*main) } else { self.units.get(from) }) else { continue };
            for (id, sent) in unit.sent() {
                let to = if number(main) == Some(sent) { Some(&home) } else { self.units.iter().find(|(_, unit)| number(unit) == Some(sent)).map(|(name, _)| name) };
                let Some((to, (was, is))) = to.and_then(|to| Some((to.clone(), shift(from).zip(shift(to))?))) else { continue };
                let unit = if *from == home { &*main } else { &self.units[from] };
                let scripts = unit.number_of(id, main.scripts_of(unit));
                let unit = if *from == home { &mut *main } else { self.units.get_mut(from).expect("it was there") };
                let Some(moved) = unit.take_monster(id, scripts) else { continue };
                let there = if to == home { &mut *main } else { self.units.get_mut(&to).expect("it was there") };
                let now = there.put(moved, std::array::from_fn(|axis| was[axis] - is[axis]));
                self.changes.push(Change { from: (from.clone(), id), to: (to, now) });
                break;
            }
            let unit = if *from == home { &mut *main } else { self.units.get_mut(from).expect("it was there") };
            for lost in unit.take_lost() {
                let own = if lost.unit == home { Some(&mut *main) } else { self.units.get_mut(&lost.unit) };
                own.into_iter().for_each(|own| own.lose(lost.slot));
            }
        }
    }

    /// What was thrown through a doorway goes on in the unit behind it, if that is
    /// loaded. So does a monster that walks through.
    fn pass_throws(&mut self, main: &mut FrameState) {
        let home = key(&main.world().level.name);
        let names: Vec<String> = self.units.keys().cloned().collect();
        let mut passing: Vec<_> = main.take_passing().into_iter().map(|passing| (home.clone(), passing)).collect();
        for name in names {
            let Some(unit) = self.units.get_mut(&name) else { continue };
            passing.extend(unit.take_passing().into_iter().map(|passing| (name.clone(), passing)));
        }
        for (from, passing) in passing {
            let target = key(&passing.door.target);
            let there = if target == home { Some(&*main) } else { self.units.get(&target) };
            let Some(corner) = there.and_then(|unit| twin(&unit.world().doorways, &passing.door)).map(|twin| twin.corner) else { continue };
            let shift = std::array::from_fn(|axis| corner[axis] - passing.door.corner[axis]);
            let unit = if from == home { Some(&*main) } else { self.units.get(&from) };
            let number = unit.zip(passing.monster()).and_then(|(unit, id)| unit.number_of(id, main.scripts_of(unit)));
            let thrown = if from == home { main.take_thrown(&passing, number) } else { self.units.get_mut(&from).and_then(|unit| unit.take_thrown(&passing, number)) };
            let there = if target == home { Some(&mut *main) } else { self.units.get_mut(&target) };
            let now = thrown.zip(there).and_then(|(thrown, unit)| unit.put_thrown(thrown, shift));
            if let Some((id, now)) = passing.monster().zip(now) {
                let number = |name: &String| if *name == home { Some(main.unit_number()) } else { self.units.get(name).map(FrameState::unit_number) };
                if let Some((was, is)) = number(&from).zip(number(&target)) {
                    self.units.values_mut().chain([&mut *main]).for_each(|unit| unit.foe_goes((was, id), (is, now)));
                }
                self.changes.push(Change { from: (from, id), to: (target, now) });
            }
        }
    }

    /// The unit around the player's with the torch that shines, if it is not in
    /// his own, and its nearest place.
    pub fn shining(&self) -> Option<(&Place, &FrameState)> {
        let mut near = self.places.iter().filter_map(|place| Some((place, self.units.get(&place.name)?)));
        near.find(|(_, unit)| unit.shining().is_some())
    }

    fn tick_unit(&mut self, main: &mut FrameState, name: &str) -> Result<(), FrameError> {
        let place = self.places.iter().find(|place| place.name == name);
        let (shift, next) = place.map_or(([0; 3], false), |place| (place.shift, place.doors.len() == 1));
        match self.units.get_mut(name) {
            Some(unit) => unit.tick_beside(main, shift.map(|axis| -axis), next),
            None => Ok(()),
        }
    }

    /// Follow the player through `door`. Returns the name of the unit he left,
    /// or `None` when the doorway leads nowhere: then he steps back.
    pub fn cross(
        &mut self,
        main: &mut FrameState,
        assets: &mut SceneAssets,
        bigfile: &Path,
        door: &Doorway,
    ) -> Result<Option<String>, RunError> {
        let target = key(&door.target);
        if door.home && target == key(&main.world().level.name) {
            main.wake();
            return Ok(Some(target));
        }
        let unit = match self.units.remove(&target) {
            Some(unit) => Some(unit),
            None => self.load(main, assets, bigfile, &target)?,
        };
        let there = unit.and_then(|unit| {
            let corner = if door.home { unit.home()?.0 } else { twin(&unit.world().doorways, door)?.corner };
            Some((unit, corner))
        });
        let Some((mut unit, corner)) = there else {
            main.step_back();
            return Ok(None);
        };
        let left = key(&main.world().level.name);
        main.cross_with_scripts(&mut unit, std::array::from_fn(|axis| corner[axis] - door.corner[axis]));
        if let Some((was, now)) = main.take_brought() {
            self.changes.push(Change { from: (left.clone(), was), to: (target, now) });
        }
        if door.home {
            main.wake();
        }
        self.units.insert(left.clone(), unit);
        self.join(main);
        Ok(Some(left))
    }
}

/// What is known of a unit that a doorway names.
pub enum Known<'a> {
    /// Its doorways.
    Loaded(&'a [Doorway]),
    /// It does not exist.
    Missing,
    /// It was not looked for yet.
    Unknown,
}

/// The places up to `depth` doorways around the unit `main`, and the nearest
/// unknown unit with how many doorways away it is. With `once` a unit has only
/// its nearest place, not one for every way to it.
pub fn around<'a>(
    main: &str,
    doorways: &[Doorway],
    depth: usize,
    once: bool,
    find: impl Fn(&str) -> Known<'a>,
) -> (Vec<Place>, Option<(String, usize)>) {
    let mut places: Vec<Place> = Vec::new();
    let mut next = None;
    let start = Place { name: key(main), shift: [0; 3], doors: Vec::new() };
    let mut queue = VecDeque::from([(start.clone(), doorways)]);
    while let Some((from, doorways)) = queue.pop_front().filter(|(from, _)| from.doors.len() < depth) {
        for door in doorways {
            let target = key(&door.target);
            let back = start.name == target || from.doors.iter().any(|door| key(&door.target) == target);
            if back || once && places.iter().any(|place| place.name == target) {
                continue;
            }
            let there = match find(&target) {
                Known::Loaded(there) => there,
                Known::Missing => continue,
                Known::Unknown => {
                    next.get_or_insert((target, from.doors.len() + 1));
                    continue;
                }
            };
            let Some(twin) = twin(there, door) else { continue };
            let here = moved(door, from.shift);
            let place = Place {
                name: target,
                shift: std::array::from_fn(|axis| here.corner[axis] - twin.corner[axis]),
                doors: from.doors.iter().cloned().chain([here]).collect(),
            };
            queue.push_back((place.clone(), there));
            places.push(place);
        }
    }
    (places, next)
}

/// The other side of `door` among the doorways of the unit behind it.
fn twin<'a>(doorways: &'a [Doorway], door: &Doorway) -> Option<&'a Doorway> {
    // The gates all look the same way: he comes out of the face that he went in.
    let number = if door.warp { door.number } else { door.target_number };
    doorways.iter().find(|twin| twin.number == number)
}

fn moved(door: &Doorway, shift: [i32; 3]) -> Doorway {
    let point = |point: [i32; 3]| std::array::from_fn(|axis| point[axis] + shift[axis]);
    Doorway {
        corner: point(door.corner),
        faces: door.faces.iter().map(|face| face.map(point)).collect(),
        ..door.clone()
    }
}

/// Load a unit without the player, with its objects about to appear.
fn load(
    main: &FrameState,
    assets: &mut SceneAssets,
    bigfile: &Path,
    name: &str,
) -> Result<Option<FrameState>, RunError> {
    let world = match World::load_with(bigfile, name, main.world().level.experience.clone()) {
        Ok(world) => world,
        Err(WorldError::UnitNotFound { .. }) => return Ok(None),
        Err(error) => return Err(RunError::World(error)),
    };
    let mut unit = FrameState::without_player(world);
    unit.set_interactions_enabled(main.interactions_enabled());
    play::boot_world(&mut unit, bigfile)?;
    if unit.interactions_enabled() {
        let base = assets.interaction_collision(unit.world());
        unit.install_interaction_base(base);
    }
    Ok(Some(unit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::world::LevelData;

    /// A unit whose doorways are `(number, target, its number, corner)`.
    fn unit(name: &str, doors: &[(i32, &str, i32, [i32; 3])]) -> FrameState {
        let doorways = doors.iter().map(|&(number, target, target_number, corner)| Doorway {
            target: target.into(),
            target_number,
            number,
            corner,
            ..Doorway::default()
        });
        FrameState::without_player(World {
            level: LevelData { name: name.into(), ..LevelData::default() },
            doorways: doorways.collect(),
            ..World::default()
        })
    }

    #[test]
    fn a_gate_leads_out_of_the_same_face() {
        let door = |number, target_number| Doorway { number, target_number, warp: true, ..Doorway::default() };
        let there = [door(1, 2), door(2, 1)];
        assert_eq!(twin(&there, &door(1, 1)).map(|twin| twin.number), Some(1));
        assert_eq!(twin(&there, &door(2, 1)).map(|twin| twin.number), Some(2));
    }

    #[test]
    fn the_units_around_lie_where_their_doorways_meet() {
        let main = unit("A", &[(1, "b", 7, [100, 0, 0]), (2, "gone", 1, [0; 3])]);
        let mut region = Region::default();
        assert_eq!(region.join(&main), Some(("b".into(), 1)));
        let b = unit("b", &[(7, "a", 1, [-50, 0, 0]), (8, "c", 3, [-50, 400, 0])]);
        region.units.insert("b".into(), b);
        region.missing.insert("gone".into());
        assert_eq!(region.join(&main), Some(("c".into(), 2)), "not back to a");
        region.units.insert("c".into(), unit("c", &[(3, "b", 8, [0; 3]), (4, "d", 1, [9; 3])]));
        assert_eq!(region.join(&main), None, "d is three doorways away");
        let found: Vec<_> =
            region.places().iter().map(|place| (place.name.as_str(), place.shift, place.doors.len())).collect();
        assert_eq!(found, [("b", [150, 0, 0], 1), ("c", [100, 400, 0], 2)]);
        assert_eq!(region.places()[1].doors[1].corner, [100, 400, 0], "the second doorway, seen from a");
    }

    #[test]
    fn a_bolt_flies_on_in_the_unit_behind_the_doorway() {
        use crate::engine::clock::ObjectTick;
        use crate::engine::force::Bolt;
        use crate::engine::frame::passing::Thrown;
        use crate::engine::weapons::Missile;
        // The doorway stands across y = 1000 and leads to larger y.
        let mut world = crate::engine::frame::tests::world_with_floor(0, 0);
        world.level.name = "A".into();
        let face = [[-5000, 1000, -5000], [15000, 1000, -5000], [-5000, 1000, 15000]];
        world.doorways = vec![Doorway { target: "b".into(), target_number: 7, number: 1, corner: [100, 0, 0], faces: vec![face], ..Doorway::default() }];
        // Without him nothing moves in a unit.
        let mut main = FrameState::new(world);
        let start = [0, 900, 0];
        main.put_thrown(Thrown::Bolt(Bolt { at: start, missile: Missile::thrown(start, 1024, None, 344), age: 0, kind: None, thing: None, foe: None, by: None, number: 1, over: None }), [0; 3]);
        let mut region = Region::default();
        region.units.insert("b".into(), unit("b", &[(7, "a", 1, [-50, 0, 0])]));
        region.join(&main);
        for tick in 0..5 {
            main.run_tick(ObjectTick::step(tick)).expect("a tick");
            region.tick(&mut main).expect("a tick");
        }
        assert!(main.bolts().is_empty());
        let [bolt] = region.units["b"].bolts() else { panic!("one bolt there") };
        assert!(bolt.at[0] == -150 && bolt.at[1] > 1200, "{:?}", bolt.at);
    }

    #[test]
    fn a_monster_goes_through_a_doorway_and_is_still_of_its_unit() {
        use crate::engine::frame::tests::with_dumah;
        let face = |x: i32| vec![[[x, -500, 0], [x, 0, 900], [x, 500, 0]]];
        let mut main = unit("A", &[(1, "b", 7, [100, 0, 0])]);
        let door = Doorway { target: "a".into(), target_number: 1, number: 7, corner: [-50, 0, 0], faces: face(-50), ..Doorway::default() };
        let mut region = Region::default();
        region.units.insert("b".into(), with_dumah(World { doorways: vec![door.clone()], level: LevelData { name: "b".into(), ..LevelData::default() }, ..World::default() }, [-80, 0, 0]));
        region.join(&main);
        let saved = |region: &Region, main: &FrameState| region.remember(main).units["b"].clone();
        assert_eq!(saved(&region, &main).things[&9].unit, None);

        assert!(!region.units.get_mut("b").expect("b").push_out([-70, 0, 0]), "not yet at the doorway");
        assert!(region.units.get_mut("b").expect("b").push_out([-40, 0, 0]));
        region.pass_throws(&mut main);
        assert_eq!(main.roamer_at(), Some([110, 0, 0]), "in the coordinates of a");
        assert_eq!(region.units["b"].roamer_at(), None);
        let [change] = &region.take_changes()[..] else { panic!("one change") };
        assert_eq!((change.from.0.as_str(), change.to.0.as_str()), ("b", "a"));
        let memory = region.remember(&main);
        assert_eq!(memory.units["b"].things[&9].unit.as_deref(), Some("a"));
        assert_eq!(memory.units["b"].things[&9].at, [110, 0, 0]);
        assert!(memory.units["a"].things.is_empty() && !memory.units["b"].gone.contains(&9));
        let text = Memory::parse(&memory.text()).expect("it reads");
        assert_eq!(text.units["b"], memory.units["b"]);
        let [waits] = &Region::of(memory).roamers[..] else { panic!("one waits") };
        assert_eq!((waits.home.as_str(), waits.slot, waits.unit.as_str()), ("b", 9, "a"));

        // Its own unit hears that it is no more.
        main.end_of(change.to.1);
        region.pass_sent(&mut main);
        let end = saved(&region, &main);
        assert!(end.gone.contains(&9) && !end.things.contains_key(&9));
        assert!(region.remember(&main).units["a"].gone.is_empty());
    }

    /// He throws one from `a` along `+Y` through a doorway into `b`, whose zero is
    /// 1000 along `+X`.
    #[test]
    fn a_vampire_flies_through_a_doorway_and_lands_in_the_next_unit() {
        use crate::engine::{frame::tests::flung, clock::ObjectTick};
        let wall = [[-5000, 1000, -5000], [15000, 1000, -5000], [-5000, 1000, 15000]];
        let run = |loaded: bool| {
            let mut main = flung(Doorway { target: "b".into(), target_number: 7, number: 1, corner: [1000, 1000, 0], faces: vec![wall], ..Doorway::default() });
            let mut region = Region::default();
            if loaded {
                let mut next = flung(Doorway { target: "a".into(), target_number: 1, number: 7, corner: [0, 1000, 0], ..Doorway::default() });
                next.clear_monsters();
                region.units.insert("b".into(), next);
            }
            region.join(&main);
            for tick in 40..200 {
                region.tick(&mut main).expect("a tick");
                main.run_tick(ObjectTick::step(tick)).expect("a tick");
            }
            let there = region.units.get("b").map_or(Vec::new(), |unit| unit.monster_places());
            (main.monster_places(), there, region.take_changes().len())
        };
        let (here, there, changes) = run(true);
        let [at] = there[..] else { panic!("one there: {here:?} {there:?}") };
        assert!(here.is_empty() && at[0] == -1000 && at[1] > 1000 && at[2] == 0, "{at:?}");
        assert_eq!(changes, 1);
        let (here, ..) = run(false);
        assert!(here.len() == 1 && here[0][1] < 1000, "nothing is behind it: {here:?}");
    }

    /// `a`, where he stands with a staff, and the stunned vampire of `b` 700 ahead of
    /// him, beyond the doorway at `y`. The zero of `b` is 1000 along `+X`.
    fn over_a_doorway(y: i32) -> (FrameState, Region) {
        use crate::engine::frame::tests::{before_a_stunned, flung};
        let (mut main, _, vampire) = before_a_stunned([0, 700, 0]);
        let wall = vec![[[-5000, y, -5000], [15000, y, -5000], [-5000, y, 15000]]];
        main.add_doorway(Doorway { target: "b".into(), target_number: 7, number: 1, corner: [1000, y, 0], faces: wall, ..Doorway::default() });
        let mut next = flung(Doorway { target: "a".into(), target_number: 1, number: 7, corner: [0, y, 0], ..Doorway::default() });
        next.clear_monsters();
        next.name_it("b", 2);
        main.name_it("a", 1);
        let moved = main.take_monster(vampire, None).expect("the vampire");
        next.put(moved, [-1000, 0, 0]);
        let mut region = Region::default();
        region.units.insert("b".into(), next);
        region.join(&main);
        (main, region)
    }

    fn ticks(main: &mut FrameState, region: &mut Region, ticks: std::ops::Range<u64>) {
        for tick in ticks {
            main.run_tick(crate::engine::clock::ObjectTick::step(tick)).expect("a tick");
            region.tick(main).expect("a tick");
        }
    }

    #[test]
    fn he_grabs_a_stunned_vampire_of_the_next_unit_and_throws_it_back_there() {
        use crate::engine::monster_hurt::{GRABBED, STUNNED};
        let (mut main, mut region) = over_a_doorway(300);
        ticks(&mut main, &mut region, 1..4);
        assert_eq!((main.monster_states(), region.units["b"].monster_states()), (vec![], vec![STUNNED]));
        main.acts(true);
        ticks(&mut main, &mut region, 4..6);
        assert_eq!((main.monster_states(), region.units["b"].monster_states()), (vec![GRABBED], vec![]));
        ticks(&mut main, &mut region, 6..60);
        assert_eq!(main.monster_states(), [GRABBED]);
        main.acts(true);
        ticks(&mut main, &mut region, 60..63);
        assert!(main.monster_states().is_empty(), "he let go of it beyond the doorway");
        ticks(&mut main, &mut region, 63..200);
        let [at] = region.units["b"].monster_places()[..] else { panic!("one there") };
        assert!((-1100..-900).contains(&at[0]) && at[1] > 700 && at[2] == 0, "{at:?}");
        assert_eq!(region.take_changes().len(), 2);
    }

    #[test]
    fn he_runs_a_vampire_of_the_next_unit_through() {
        use crate::engine::monster_hurt::DEAD;
        let (mut main, mut region) = over_a_doorway(300);
        ticks(&mut main, &mut region, 1..4);
        main.acts(false);
        ticks(&mut main, &mut region, 4..400);
        assert_eq!((main.monster_states(), region.units["b"].monster_states()), (vec![DEAD], vec![]));
        assert_eq!(main.hanging_weapons().len(), 1, "the staff is in it");
    }

    #[test]
    fn it_comes_along_when_he_crosses_the_doorway_to_run_it_through() {
        use crate::engine::monster_hurt::DEAD;
        let (mut main, mut region) = over_a_doorway(100);
        ticks(&mut main, &mut region, 1..4);
        main.acts(false);
        ticks(&mut main, &mut region, 4..6);
        assert!(main.finishes_one() && main.monster_states().len() == 1);
        let mut next = region.units.remove("b").expect("b");
        main.walk_into_unit(&mut next, [-1000, 0, 0]);
        assert!(main.finishes_one() && next.monster_states().is_empty() && main.take_brought().is_some());
        for tick in 6..400 {
            main.run_tick(crate::engine::clock::ObjectTick::step(tick)).expect("a tick");
        }
        assert_eq!(main.monster_states(), [DEAD]);
        let [at] = main.monster_places()[..] else { panic!("one") };
        assert!((-1010..-990).contains(&at[0]), "{at:?}");
    }

    #[test]
    fn one_torch_shines_among_the_units_that_are_near() {
        use crate::engine::frame::tests::with_light;
        let lit = || {
            let mut held = with_light();
            held.walk_into_unit(&mut unit("b", &[(7, "a", 1, [-50, 0, 0])]), [0; 3]);
            held
        };
        let mut main = unit("A", &[(1, "b", 7, [100, 0, 0])]);
        let mut region = Region::default();
        region.units.insert("b".into(), lit());
        region.units.insert("far".into(), lit());
        region.join(&main);
        region.tick(&mut main).expect("a tick");
        assert_eq!(region.shining().map(|(place, _)| place.shift), Some([150, 0, 0]));
        assert!(region.units["far"].shining().is_none(), "nobody goes near it");
        region.tick(&mut with_light()).expect("a tick");
        assert!(region.shining().is_none(), "he took another one");
    }

    #[test]
    fn the_scripts_of_the_next_unit_hold_him_and_those_beyond_do_not() {
        use crate::engine::event_runtime::{UNIT_LOADED, tests::asking};
        use crate::engine::scenes::PlayerOrder;
        let after = |doors: usize| {
            let mut main = crate::engine::frame::tests::with_light();
            let mut region = Region::default();
            let level = LevelData { name: "b".into(), unit_id: Some(2), ..LevelData::default() };
            let mut b = FrameState::without_player(World { level, ..World::default() });
            b.set_event_runtime(Some(asking(vec![PlayerOrder::Take, PlayerOrder::Place([10, 20, 30])])));
            region.units.insert("b".into(), b);
            region.places = vec![Place { name: "b".into(), shift: [150, 0, 0], doors: vec![Doorway::default(); doors] }];
            region.tick(&mut main).expect("a tick");
            let held = (main.in_scene(), main.player_position() == Some([160, 20, 30]));
            // When he comes back next to it, its scripts are told again.
            region.places[0].doors.truncate(1);
            let loaded = |main: &FrameState, region: &Region| main.scripts_of(&region.units["b"]).is_some_and(|events| events.was_told(UNIT_LOADED));
            let told = [(); 2].map(|()| {
                region.tick(&mut main).expect("a tick");
                loaded(&main, &region)
            });
            assert_eq!(told, [doors == 2, false]);
            held
        };
        assert_eq!(after(1), (true, true), "in the coordinates of his unit");
        assert_eq!(after(2), (false, false), "the original has not loaded it");
    }

    #[test]
    fn a_unit_with_two_ways_to_it_can_have_one_place() {
        let door = |number: i32, target: &str| Doorway { target: target.into(), target_number: number, number, ..Doorway::default() };
        let (a, b, c) = ([door(1, "b"), door(2, "c")], [door(1, "a"), door(3, "c")], [door(2, "a"), door(3, "b")]);
        let names = |once: bool, depth: usize| {
            let find = |name: &str| Known::Loaded(if name == "b" { &b } else { &c });
            around("A", &a, depth, once, find).0.into_iter().map(|place| place.name).collect::<Vec<_>>()
        };
        assert_eq!(names(false, 2), ["b", "c", "c", "b"]);
        assert_eq!(names(true, 2), ["b", "c"]);
        assert_eq!(names(true, 0), [""; 0]);
    }
}
