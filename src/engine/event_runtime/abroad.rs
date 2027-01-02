//! Scripts name things of other units: their variables, objects, terrain
//! groups and signals (`docs/notes/event-runtime.md`, "Other units").
//!
//! The scripts of the units around the player's rest in his [`Abroad`], and
//! each unit takes its own out for its tick. So those that run find all the
//! others there.

use std::collections::{BTreeMap, BTreeSet};

use super::stage::Stage;
use crate::engine::cast::CastOrder;
use super::{EventRuntime, Id, Kind, Val, read_i16, read_u32};

/// The variables of events, by the number of their unit and their own.
pub type Far = BTreeMap<(i16, i16), [i16; 5]>;

#[derive(Clone, Debug, Default)]
pub struct Abroad {
    units: BTreeMap<i16, EventRuntime>,
    /// The ones that are kept but too far away to live.
    asleep: BTreeSet<i16>,
    /// The variables of units that are not loaded.
    far: Far,
    pub stage: Stage,
}

impl Abroad {
    pub fn of(far: Far) -> Self {
        Self { far, ..Self::default() }
    }

    /// Leave the scripts of a unit here. They come back when there are others
    /// of the same number.
    pub fn put(&mut self, unit: i16, events: EventRuntime) -> Option<EventRuntime> {
        if self.units.contains_key(&unit) {
            return Some(events);
        }
        self.units.insert(unit, events);
        None
    }

    pub fn take(&mut self, unit: i16) -> Option<EventRuntime> {
        self.units.remove(&unit)
    }

    pub fn unit(&self, unit: i16) -> Option<&EventRuntime> {
        self.units.get(&unit)
    }

    /// Give a unit that has just been loaded what others wrote for it.
    pub fn greet(&mut self, unit: i16, events: &mut EventRuntime) {
        for (signal, state) in events.script.signals.iter().zip(&mut events.states) {
            state.vars = self.far.remove(&(unit, signal.control)).unwrap_or(state.vars);
        }
    }

    /// Only these units live, with the player's.
    pub fn wake(&mut self, near: &BTreeSet<i16>) {
        self.asleep = self.units.keys().filter(|unit| !near.contains(unit)).copied().collect();
    }

    /// The player's unit is another one: its zero is `shift` away.
    pub fn shift(&mut self, shift: [i32; 3]) {
        self.stage.shift(shift);
        for events in self.units.values_mut() {
            events.origin = std::array::from_fn(|axis| events.origin[axis] + shift[axis]);
        }
    }

    /// The variables that are not as the units have them, of all there are.
    pub fn far(&self) -> Far {
        let changed = |(unit, events): (&i16, &EventRuntime)| events.far(*unit);
        self.units.iter().flat_map(changed).chain(self.far.clone()).collect()
    }

    /// The unit where a monster of another one is.
    fn host(&self, id: u32) -> Option<i16> {
        self.units.iter().find(|(_, events)| events.guests.contains(&id)).map(|(unit, _)| *unit)
    }

    fn near(&self, unit: i16) -> Option<&EventRuntime> {
        self.units.get(&unit).filter(|_| !self.asleep.contains(&unit))
    }
}

pub(super) fn between(point: [i32; 3], from: [i32; 3], to: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|axis| point[axis].saturating_add(from[axis] - to[axis]))
}

/// A value of a unit whose zero is `from`, for one whose zero is `to`.
fn moved(val: Val, from: [i32; 3], to: [i32; 3]) -> Val {
    match val {
        Val::Vec3(at) => Val::Vec3(between(at, from, to)),
        Val::Near(at, reach) => Val::Near(between(at, from, to), reach),
        val => val,
    }
}

impl EventRuntime {
    /// Its variables that are not as the unit has them.
    pub fn far(&self, unit: i16) -> Far {
        self.changed_vars().into_iter().map(|(event, vars)| ((unit, self.script.signals[event].control), vars)).collect()
    }

    /// The unit of what a script names, when it is another one, and what it is
    /// called there.
    pub(super) fn elsewhere(&self, signal_index: usize, kind: Kind, id: Id) -> Option<(i16, Id)> {
        let Id::Desc(desc) = id else { return None };
        let table = self.script.signals.get(signal_index)?.descriptor_table as usize;
        let entry = read_u32(&self.data, table.checked_add(usize::from(desc) * 4)?).filter(|entry| table != 0 && *entry != 0)? as usize;
        let unit = read_u32(&self.data, entry.checked_add(4)?)? as i16;
        let id = match read_i16(&self.data, entry)? {
            1 => read_u32(&self.data, entry.checked_add(8)?),
            _ => None,
        };
        // A monster of that unit can be in another one.
        let unit = id.filter(|id| !self.guests.contains(id)).and_then(|id| self.abroad.host(id)).unwrap_or(unit);
        self.unit.filter(|own| *own != unit)?;
        let id = match (kind, read_i16(&self.data, entry)?) {
            (Kind::Instance | Kind::Animate | Kind::Spline | Kind::Sound, 1) => {
                Id::Object(read_u32(&self.data, entry + 8).filter(|id| !self.placed.contains_key(id))?)
            }
            (Kind::Event, 3) | (Kind::TGroup, 4) | (Kind::Signal, 6) => Id::Number(read_i16(&self.data, entry + 2)?),
            (Kind::Ins1, 5) => Id::Number(unit),
            _ => return None,
        };
        Some((unit, id))
    }

    /// The same of a chain of attributes.
    pub(super) fn chain_elsewhere(&self, val: &Val, signal_index: usize) -> Option<(i16, Val)> {
        match val {
            Val::Obj(kind, id) => self.elsewhere(signal_index, *kind, *id).map(|(unit, id)| (unit, Val::Obj(*kind, id))),
            Val::Attr { target, attr, inline } => {
                let (unit, target) = self.chain_elsewhere(target, signal_index)?;
                Some((unit, Val::Attr { target: Box::new(target), attr: *attr, inline: inline.clone() }))
            }
            _ => None,
        }
    }

    /// Whether an action has to wait for the unit of what it names. Variables
    /// do not: they are kept for it.
    pub(super) fn waits_for(&self, target: &Val, signal_index: usize) -> bool {
        let of_event = event_variable(target).is_some();
        // Nor does it go on with an object that is gone or not made yet.
        let lacks = |(unit, what): (i16, Val)| self.abroad.near(unit).is_none_or(|there| there.lacks(&what, 0));
        !of_event && self.chain_elsewhere(target, signal_index).map_or_else(|| self.lacks(target, signal_index), lacks)
    }

    pub(super) fn read_abroad(&self, unit: i16, what: &Val, word: i32, player_pos: [i32; 3]) -> Option<Val> {
        if let (Some((event, index)), None) = (event_variable(what), self.abroad.unit(unit)) {
            let vars = self.abroad.far.get(&(unit, event?)).copied().unwrap_or_default();
            return vars.get(index).map(|value| Val::Num((*value).into()));
        }
        let there = if event_variable(what).is_some() { self.abroad.unit(unit) } else { self.abroad.near(unit) }?;
        there.peeks.set(self.peeks.get());
        let read = there.resolve(what, 0, word, between(player_pos, self.origin, there.origin));
        there.peeks.set(false);
        Some(moved(read?, there.origin, self.origin))
    }

    pub(super) fn write_abroad(&mut self, unit: i16, what: &Val, value: Val, signal_index: usize, word: i32, player_pos: [i32; 3]) {
        let of = self.unit_of(&value, signal_index);
        let value = match value {
            Val::Obj(Kind::Instance, id @ (Id::Desc(_) | Id::Object(_))) => Some(Val::Name(self.name_of(signal_index, id))),
            value => self.resolve(&value, signal_index, word, player_pos),
        };
        let Some(value) = value else { return };
        if let (Val::Attr { target, attr: attr @ (super::FOG_FAR | super::FOG_NEAR), .. }, Val::Num(distance)) = (what, &value)
            && matches!(**target, Val::Obj(Kind::Ins1, _))
        {
            return self.abroad.stage.air.set_fog(unit, *attr == super::FOG_NEAR, *distance);
        }
        let variable = event_variable(what);
        if let (Some((Some(event), index)), None, Val::Num(value)) = (variable, self.abroad.unit(unit), &value) {
            let vars = self.abroad.far.entry((unit, event)).or_default();
            if let Some(var) = vars.get_mut(index) {
                *var = *value as i16;
            }
            return;
        }
        if variable.is_none() && self.abroad.near(unit).is_none() {
            return;
        }
        let Some(there) = self.abroad.units.get_mut(&unit) else { return };
        there.sound = self.sound;
        let value = match (what, moved(value, self.origin, there.origin)) {
            // The height of its water.
            (Val::Attr { target, attr: 0x41, .. }, Val::Num(height)) if matches!(**target, Val::Obj(Kind::Ins1, _)) => {
                Val::Num(height + self.origin[2] - there.origin[2])
            }
            (_, value) => value,
        };
        there.assign_target(what, value, 0, word, between(player_pos, self.origin, there.origin));
        if let Val::Attr { target, attr: super::PLACE, .. } = what
            && let Val::Obj(Kind::Instance, Id::Object(id)) = **target
        {
            there.visit(id, of);
        }
    }

    /// The unit of what a value names.
    pub(super) fn unit_of(&self, value: &Val, signal_index: usize) -> Option<i16> {
        self.chain_elsewhere(value, signal_index).map(|(unit, _)| unit).or(self.unit)
    }

    /// An object that a script puts at a place is in the unit of that place from
    /// then on.
    pub(super) fn visit(&mut self, id: u32, unit: Option<i16>) {
        if let (Some(placed), Some(unit)) = (self.placed.get(&id), unit.filter(|unit| self.unit != Some(*unit))) {
            self.cast_orders.push((placed.slot, CastOrder::Visit(unit)));
        }
    }

    /// The object that a script names, by the name of its kind.
    pub(super) fn name_of(&self, signal_index: usize, id: Id) -> Option<String> {
        let (events, id) = match self.elsewhere(signal_index, Kind::Instance, id) {
            Some((unit, Id::Object(id))) => (self.abroad.near(unit)?, id),
            _ => (self, self.object_id(signal_index, id)?),
        };
        events.placed.get(&id).map(|placed| placed.name.clone())
    }
}

/// The event, when it goes by its number, and which of its variables.
fn event_variable(val: &Val) -> Option<(Option<i16>, usize)> {
    let Val::Attr { target, attr: 3, inline } = val else { return None };
    let Val::Obj(Kind::Event, id) = &**target else { return None };
    let index = usize::try_from(*inline.first()?).ok()?;
    Some((if let Id::Number(event) = id { Some(*event) } else { None }, index))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{named, runtime};
    use super::*;

    fn attr(kind: Kind, attr: u16, inline: Vec<i16>) -> Val {
        Val::Attr { target: Box::new(Val::Obj(kind, Id::Desc(2))), attr, inline }
    }

    /// Unit 1, whose object 2 is number `number` of unit 2.
    fn here(kind: i16, number: i32) -> EventRuntime {
        let mut events = runtime();
        (events.unit, events.origin) = (Some(1), [100, 0, 0]);
        named(&mut events, kind, 2, number);
        events
    }

    fn there() -> EventRuntime {
        EventRuntime { unit: Some(2), origin: [0, 50, 0], ..runtime() }
    }

    #[test]
    fn variables_of_a_unit_that_is_not_loaded_wait_for_it() {
        let (mut events, read) = (here(3, -2), attr(Kind::Event, 3, vec![1]));
        assert_eq!(events.resolve(&read, 0, 0, [0; 3]), Some(Val::Num(0)), "not those of its own event -2");
        events.assign_target(&read, Val::Num(9), 0, 0, [0; 3]);
        assert_eq!(events.states[1].vars, [7, 0, 0, 0, 0]);
        assert_eq!(events.resolve(&read, 0, 0, [0; 3]), Some(Val::Num(9)));
        assert_eq!(events.abroad.far(), Far::from([((2, -2), [0, 9, 0, 0, 0])]));
        let mut loaded = there();
        events.abroad.greet(2, &mut loaded);
        assert_eq!(loaded.states[1].vars, [0, 9, 0, 0, 0]);
        assert!(events.abroad.far().is_empty());
        // Now it is there, and even far away its variables are its own.
        assert!(events.abroad.put(2, loaded).is_none());
        events.abroad.wake(&BTreeSet::new());
        events.assign_target(&read, Val::Num(4), 0, 0, [0; 3]);
        assert_eq!(events.abroad.unit(2).map(|unit| unit.states[1].vars[1]), Some(4));
        assert!(!events.waits_for(&read, 0));
    }

    #[test]
    fn a_script_moves_an_object_of_the_next_unit_in_the_coordinates_of_that_one() {
        let mut events = here(1, 5);
        let place = attr(Kind::Instance, 0x4C, Vec::new());
        assert!(events.waits_for(&place, 0), "until that unit is loaded");
        let mut next = there();
        next.placed.insert(5, super::super::Placed { slot: 9, rotation: [0; 3], name: "srdoor".into(), campath: None });
        events.abroad.put(2, next);
        assert!(!events.waits_for(&place, 0));
        events.assign_target(&place, Val::Vec3([1, 2, 3]), 0, 0, [0; 3]);
        assert_eq!(events.abroad.unit(2).and_then(|unit| unit.here.get(&5)), Some(&[101, -48, 3]));
        let orders = [CastOrder::Place([101, -48, 3]), CastOrder::Visit(1)];
        assert_eq!(events.abroad.units.get_mut(&2).map(EventRuntime::take_cast_orders), Some(orders.map(|order| (9, order)).into()), "it is in this unit now");
        assert_eq!(events.resolve(&attr(Kind::Instance, 5, Vec::new()), 0, 0, [0; 3]), Some(Val::Vec3([1, 2, 3])));
        assert_eq!(events.name_of(0, Id::Desc(2)).as_deref(), Some("srdoor"));
        // What he did to it is told once.
        events.abroad.units.get_mut(&2).expect("the unit").struck.borrow_mut().insert((Kind::Instance, 5, 0x7A));
        let used = attr(Kind::Instance, 0x7A, Vec::new());
        assert_eq!([(); 2].map(|()| events.resolve(&used, 0, 0, [0; 3])), [1, 0].map(|used| Some(Val::Num(used))));
        events.abroad.wake(&BTreeSet::new());
        assert!(events.waits_for(&place, 0), "it is too far away");
    }

    #[test]
    fn a_script_sets_the_water_of_the_next_unit() {
        let (mut events, water) = (here(5, 0), attr(Kind::Ins1, 0x41, Vec::new()));
        events.origin = [0, 0, 300];
        assert!(events.waits_for(&water, 0), "until that unit is loaded");
        events.abroad.put(2, there());
        events.assign_target(&water, Val::Num(-2285), 0, 0, [0; 3]);
        assert_eq!(events.take_water(), None);
        let next = events.abroad.units.get_mut(&2).expect("the unit");
        assert_eq!([(); 2].map(|()| next.take_water()), [Some(-1985), None], "in its own coordinates");
    }

    #[test]
    fn all_units_have_one_camera() {
        use crate::engine::scenes::{CameraOrder, PlayerOrder, Track};
        let mut next = there();
        next.name = "next".into();
        let camera = |attr| Val::Attr { target: Box::new(Val::Obj(Kind::Camera, Id::Game)), attr, inline: Vec::new() };
        next.abroad.stage.focus[0] = Some(Track { path: None, home: [10, 0, 0], behind: None });
        next.abroad.stage.watched = Some((Some(2), [0, 0, 8], 5));
        next.assign_target(&camera(0x10), Val::Num(5), 0, 0, [0; 3]);
        let mut events = here(1, 5);
        events.origin = [0; 3];
        events.abroad = std::mem::take(&mut next.abroad);
        let view = events.abroad.stage.view().expect("the shot of the next unit");
        assert_eq!((view.eye, view.target), ([10.0, 50.0, 0.0], [0.0, 50.0, 520.0]), "in the coordinates of his");
        assert_eq!(events.abroad.stage.eye_in(), Some("next"));
        assert_eq!(events.resolve(&camera(0x10), 0, 0, [0; 3]), Some(Val::Num(5)));
        // He walks in there: the shot stays where it is.
        events.abroad.shift([0, -50, 0]);
        assert_eq!(events.abroad.stage.view().map(|view| view.eye), Some([10.0, 0.0, 0.0]));
        // Any script gives the camera back.
        events.abroad.stage.restore();
        assert_eq!((events.abroad.stage.mode, events.abroad.stage.view()), (0, None));
        events.assign_target(&camera(0x47), Val::Num(900), 0, 0, [0; 3]);
        assert_eq!(events.take_player_orders(), [PlayerOrder::Camera(CameraOrder::Distance(900), true)]);
    }

    #[test]
    fn a_unit_that_does_not_see_him_has_no_place_for_him() {
        let events = there();
        let place = Val::Attr { target: Box::new(Val::Obj(Kind::Instance, Id::Player)), attr: 5, inline: Vec::new() };
        assert_eq!(events.resolve(&place, 0, 0, [1, 2, 3]), Some(Val::Vec3([1, 2, 3])));
        assert_eq!(events.resolve(&place, 0, 0, super::super::NOWHERE), None);
    }

    #[test]
    fn a_signal_of_the_next_unit_is_heard_once() {
        let (mut events, mut next) = (here(6, 12), there());
        next.signal_blocks.insert(12, 0);
        next.faded.push(12);
        events.abroad.put(2, next);
        let fired = attr(Kind::Signal, 0x32, Vec::new());
        assert_eq!(events.resolve(&fired, 0, 0, [0; 3]), Some(Val::Num(1)));
        events.abroad.units.get_mut(&2).expect("the unit").faded.clear();
        assert_eq!(events.resolve(&fired, 0, 0, [0; 3]), Some(Val::Num(0)));
    }
}
