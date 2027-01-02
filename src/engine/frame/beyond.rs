//! Using what stands in the next unit, such as a door on the other side of a
//! doorway that looks at him (`docs/notes/soul-reaver.md`).

use std::sync::Arc;

use super::FrameState;
use crate::engine::live::LiveId;
use crate::engine::perception;
use crate::engine::realm::Plane;
use crate::engine::switches::{Switch, Use};
use crate::engine::touch::Struck;
use crate::switch_data::Fixture;

/// A fixture as he finds it, in the coordinates of his unit.
#[derive(Debug, Clone)]
pub struct Found {
    pub id: LiveId,
    /// The unit it is in, when that is not his.
    pub unit: Option<String>,
    pub name: String,
    pub at: [i32; 3],
    pub yaw: i16,
    pub fixture: Arc<Fixture>,
}

/// One that he has used in another unit: which unit, the fixture and its way.
pub type Worked = (String, LiveId, usize);

/// A door or a switch of the next unit, in the coordinates of his.
#[derive(Debug, Clone)]
pub struct FoundSwitch {
    id: LiveId,
    unit: String,
    name: String,
    at: [i32; 3],
    yaw: i16,
    switch: Switch,
}

/// What he did to a switch of another unit.
#[derive(Debug, Clone)]
pub enum Handled {
    /// He used it: how it is now, and how much it turned about z.
    Used(Box<Switch>, i16),
    /// He let go of one that he held.
    LetGo,
}

/// The solid things of the next units that are this near are looked at.
const SOLID_REACH: i32 = 1024;

/// And its walls: more than he goes in a tick, and as wide as he is.
pub const WALL_REACH: i32 = 512;

impl FrameState {
    /// The doors and switches of this unit, for who is in the next one.
    pub fn found_switches(&self, unit: &str, shift: [i32; 3]) -> Vec<FoundSwitch> {
        let found = self.switches.iter().filter_map(|(&id, switch)| {
            let object = self.live.get(id).ok()?;
            let at = std::array::from_fn(|axis| object.position[axis] + shift[axis]);
            Some(FoundSwitch { id, unit: unit.to_owned(), name: object.name.clone(), at, yaw: object.rotation[2], switch: switch.clone() })
        });
        found.collect()
    }

    pub fn look_at_switches(&mut self, found: Vec<FoundSwitch>) {
        self.switches_beyond = found;
    }

    /// What he has done to those since the last call.
    pub fn take_worked_switches(&mut self) -> Vec<(String, LiveId, Handled)> {
        std::mem::take(&mut self.worked_switches)
    }

    /// He used one of this unit from another.
    pub fn put_switch(&mut self, id: LiveId, handled: Handled) {
        let Some(switch) = self.switches.get_mut(&id) else { return };
        let turn = match handled {
            Handled::Used(used, turn) => {
                *switch = *used;
                turn
            }
            Handled::LetGo => switch.work(),
        };
        let passable = switch.passable();
        self.turn_object(id, turn);
        self.interaction.set_passable(id, passable);
    }

    /// The walls and closed doors of the next unit and whatever else is solid there stop him
    /// as those of his own do. Call it after [`Self::tell_floors_beyond`].
    pub fn take_solids_beyond(&mut self, unit: &Self, shift: [i32; 3]) {
        let Some(at) = self.player_position() else { return };
        let there = [0, 1, 2].map(|axis| at[axis] - shift[axis]);
        let solids = unit.solids.iter().filter(|(id, _)| !unit.cast.away(**id)).map(|(_, solid)| solid.as_ref());
        for solid in solids.clone().filter(|solid| solid.is_near(there, SOLID_REACH)) {
            self.floor_beyond.take_surfaces(solid, shift, at, SOLID_REACH);
        }
        for solid in unit.interaction.closed().map(AsRef::as_ref).chain(solids) {
            self.walls_beyond.take_walls(solid, shift, at, WALL_REACH, false);
            self.walls_beyond.take_sight(solid, shift, at, WALL_REACH);
        }
        // The original tries the terrain of every loaded unit after that of his own.
        self.walls_beyond.take_walls(&unit.world.collision, shift, at, WALL_REACH, true);
        self.walls_beyond.take_sight(&unit.world.collision, shift, at, WALL_REACH);
        self.climbable_beyond.take_sight(&unit.world.climbable, shift, at, WALL_REACH);
        if let Some(gratings) = &unit.world.gratings {
            self.gratings_beyond.take_sight(gratings, shift, at, WALL_REACH);
        }
    }

    /// The nearest door or switch of the next unit in his reach, nearer than `than`.
    pub(super) fn switch_beyond(&self, at: [i32; 3], facing: i64, than: Option<i64>) -> Option<usize> {
        let near = self.switches_beyond.iter().enumerate().filter(|_| self.reaches_things()).filter_map(|(index, found)| Some((found.switch.within_reach(found.at, at, facing)?, index)));
        near.min().filter(|(distance, _)| than.is_none_or(|than| *distance < than)).map(|(_, index)| index)
    }

    /// Where the door or switch is that he would use now, here or in the next
    /// unit, and whether it is a door.
    pub(super) fn switch_to_use(&self, at: [i32; 3]) -> Option<([i32; 3], bool)> {
        let facing = (self.player_facing.unwrap_or(1024) + 0x400) & 0xfff;
        let own = self.switch_in_reach(at);
        if let Some(index) = self.switch_beyond(at, facing, own.map(|(distance, _)| distance)) {
            let found = &self.switches_beyond[index];
            return Some((found.at, found.switch.is_door()));
        }
        let (_, id) = own?;
        Some((self.live.get(id).ok()?.position, self.switches[&id].is_door()))
    }

    /// Use the door or switch of the next unit that he has in front of him, if it
    /// is nearer than `than`.
    pub(super) fn use_beyond(&mut self, at: [i32; 3], facing: i64, than: Option<i64>) -> Option<(Use, [i32; 3], i64)> {
        let index = self.switch_beyond(at, facing, than)?;
        let found = &mut self.switches_beyond[index];
        let (mut used, stands, facing, turn) = Use::begin(found.id, &found.name, found.at, found.yaw, &mut found.switch, at, self.player_uses + 1)?;
        used.beyond = Some(found.unit.clone());
        self.worked_switches.push((found.unit.clone(), found.id, Handled::Used(Box::new(found.switch.clone()), turn)));
        Some((used, stands, facing))
    }

    /// What of this unit he can still use, `shift` away.
    pub fn found_fixtures(&self, shift: [i32; 3]) -> impl Iterator<Item = Found> {
        let unused = |(id, fixture): &(&LiveId, &Arc<Fixture>)| !(fixture.once && self.used_fixtures.contains_key(id));
        self.fixtures.iter().filter(unused).filter_map(move |(&id, fixture)| {
            let object = self.live.get(id).ok()?;
            let at = std::array::from_fn(|axis| object.position[axis] + shift[axis]);
            Some(Found { id, unit: None, name: object.name.clone(), at, yaw: object.rotation[2], fixture: Arc::clone(fixture) })
        })
    }

    /// Tell him what there is in the units around. A weapon has to be taken out
    /// in its own.
    pub fn look_beyond(&mut self, found: Vec<Found>) {
        self.beyond = found;
        self.beyond.retain(|found| found.fixture.weapon.is_none());
    }

    /// What he has used there since the last call.
    pub fn take_worked(&mut self) -> Option<Worked> {
        self.worked_beyond.take()
    }

    /// He has used one of this unit: its marks for the scripts, and its clip.
    pub fn mark_fixture(&mut self, target: LiveId, way: usize) {
        let Some(fixture) = self.fixtures.get(&target) else { return };
        self.struck.extend(fixture.marks(way).map(|mark| (Struck::Object(target), mark)));
        self.used_fixtures.insert(target, 0);
    }

    /// The nearest fixture that he can use here with what he holds, and which of
    /// its ways that is.
    pub(super) fn fixture_in_reach(&self, at: [i32; 3], facing: i64) -> Option<(Found, usize)> {
        let material = self.realm.player_plane() == Plane::Material;
        let holds = self.holds();
        let near = self.found_fixtures([0; 3]).chain(self.beyond.iter().cloned()).filter(|_| self.reaches_things()).filter_map(|found| {
            let fire = &found.fixture;
            let way = fire.way(holds).filter(|_| material || fire.weapon.is_none())?;
            let (distance, local) = perception::relative(at, facing, found.at);
            let [around, up] = fire.cone;
            let within = distance < fire.reach && (fire.below + 1..fire.above).contains(&local[2]);
            (within && perception::in_cone(local, around, up)).then_some((distance, found, way))
        });
        near.min_by_key(|(distance, ..)| *distance).map(|(_, found, way)| (found, way))
    }

    /// He walked from the unit `left` into `entered` while he used something.
    pub(super) fn carry_use(&mut self, left: &str, entered: &str) {
        self.beyond.clear();
        self.switches_beyond.clear();
        self.walls_beyond = Default::default();
        self.climbable_beyond = Default::default();
        self.gratings_beyond = Default::default();
        self.sight_beyond = Default::default();
        if let Some(used) = &mut self.player_use {
            used.beyond = match used.beyond.take() {
                None => Some(left.to_ascii_lowercase()),
                Some(unit) => Some(unit).filter(|unit| !unit.eq_ignore_ascii_case(entered)),
            };
        }
    }
}
