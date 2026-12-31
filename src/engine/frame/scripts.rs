//! Where the scripts of the units are while others run
//! ([`crate::engine::event_runtime::abroad`]).

use super::FrameState;
use crate::engine::event_runtime::{EventRuntime, UNIT_LOADED};
use crate::engine::event_runtime::abroad::{Abroad, Far};

impl FrameState {
    /// What the scripts of all units have changed, by the numbers of the units.
    pub fn far(&self) -> Far {
        let mut far = self.abroad.far();
        far.extend(self.event_runtime.iter().flat_map(|events| events.far(self.world.level.unit_id.unwrap_or(0))));
        far
    }

    /// The same, from a saved game, after [`Self::recall`]: what others wrote for
    /// this unit while it was not loaded is newer than what it had.
    pub fn recall_far(&mut self, far: &Far) {
        self.abroad = Abroad::of(far.clone());
        if let (Some(unit), Some(events)) = (self.world.level.unit_id, &mut self.event_runtime) {
            self.abroad.greet(unit, events);
        }
    }

    /// The scripts of `unit`, in it or resting here.
    pub fn scripts_of<'a>(&'a self, unit: &'a Self) -> Option<&'a EventRuntime> {
        unit.event_runtime.as_ref().or_else(|| self.abroad.unit(unit.world.level.unit_id?))
    }

    /// Only the scripts of `near` can be asked to do something.
    pub fn wake_scripts<'a>(&mut self, near: impl Iterator<Item = &'a Self>) {
        self.abroad.wake(&near.filter_map(|unit| unit.world.level.unit_id).collect());
    }

    /// The original loads a unit each time he comes next to it, and tells its
    /// scripts. Here it was kept.
    pub(super) fn load_scripts(&mut self, main: &mut Self, next: bool) {
        if next && !self.loaded {
            main.return_scripts(self);
            if let Some(events) = &mut self.event_runtime {
                events.signal(UNIT_LOADED);
            }
        }
        self.loaded = next;
    }

    /// He is far from this unit.
    pub fn unload(&mut self) {
        self.loaded = false;
    }

    /// Give `unit` its own back.
    fn return_scripts(&mut self, unit: &mut Self) {
        let Some(number) = unit.world.level.unit_id else { return };
        match &mut unit.event_runtime {
            Some(events) => self.abroad.greet(number, events),
            None => unit.event_runtime = self.abroad.take(number),
        }
    }

    /// Give `unit`, whose zero is at `origin`, its scripts for a tick and all
    /// the others with them.
    pub(super) fn lend_scripts(&mut self, unit: &mut Self, origin: [i32; 3]) {
        self.return_scripts(unit);
        if let Some(events) = &mut unit.event_runtime {
            events.origin = origin;
        }
        self.rest_scripts();
        unit.abroad = std::mem::take(&mut self.abroad);
    }

    pub(super) fn take_scripts(&mut self, unit: &mut Self) {
        self.abroad = std::mem::take(&mut unit.abroad);
        self.event_runtime = self.event_runtime.take().or_else(|| self.abroad.take(self.world.level.unit_id?));
        self.leave_scripts(unit);
    }

    /// Put its own scripts with the others.
    fn rest_scripts(&mut self) {
        if let (Some(number), Some(mut events)) = (self.world.level.unit_id, self.event_runtime.take()) {
            events.origin = [0; 3];
            self.event_runtime = self.abroad.put(number, events);
        }
    }

    fn leave_scripts(&mut self, unit: &mut Self) {
        if let (Some(number), Some(events)) = (unit.world.level.unit_id, unit.event_runtime.take()) {
            unit.event_runtime = self.abroad.put(number, events);
        }
    }

    /// [`Self::walk_into_unit`], and the scripts of both change places too.
    pub fn cross_with_scripts(&mut self, next: &mut Self, shift: [i32; 3]) {
        self.return_scripts(next);
        self.walk_into_unit(next, shift);
        self.leave_scripts(next);
        self.abroad.shift(shift);
        if let Some(events) = &mut self.event_runtime {
            events.origin = [0; 3];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::memory::UnitMemory;
    use crate::engine::world::World;

    #[test]
    fn what_others_wrote_for_a_unit_is_newer_than_what_a_saved_game_has_of_it() {
        let mut frame = FrameState::new(World::default());
        frame.world.level.unit_id = Some(2);
        frame.event_runtime = Some(crate::engine::event_runtime::tests::runtime());
        frame.recall(&UnitMemory { vars: [(1, [2, 0, 0, 0, 0])].into(), ..UnitMemory::default() });
        frame.recall_far(&Far::from([((2, -2), [3, 0, 0, 0, 0]), ((5, 1), [1, 0, 0, 0, 0])]));
        assert_eq!(frame.far(), Far::from([((2, -2), [3, 0, 0, 0, 0]), ((5, 1), [1, 0, 0, 0, 0])]));
    }
}
