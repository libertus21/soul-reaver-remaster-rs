//! The paths of the monsters of a unit (`docs/notes/path-planner.md`).

use std::sync::Arc;

use super::FrameState;
use super::afar::{Afar, hunted};
use crate::engine::axis::UP;
use crate::engine::live::LiveId;
use crate::engine::perception::Prey;
use crate::engine::planner::{Around, Near, MOST_PATHS};
use crate::engine::realm::{Plane, MORPH_DONE};

impl FrameState {
    /// What this unit is for a path that goes through it, `shift` away.
    pub fn ways(&self, shift: [i32; 3]) -> Near {
        let level = &self.world.level;
        let solids = self.solids.iter().filter(|(id, _)| !self.cast.away(**id)).map(|(_, solid)| solid);
        Near { unit: level.unit_id.map_or(-1, i32::from), shift, ways: self.world.ways.clone(), water: level.water, floors: self.world.floors.clone(), sunny: level.sunny, solids: solids.chain(self.interaction.closed()).cloned().collect() }
    }

    /// This unit goes through the net of `main`, which comes back with [`Self::returns_net`].
    /// What lies behind a warp gate has its own.
    pub(super) fn borrows_net(&mut self, main: &mut Self, shift: [i32; 3]) {
        self.net_borrowed = !self.ways_beyond.is_empty();
        if self.net_borrowed {
            self.planner = std::mem::take(&mut main.planner);
            self.planner.travels(shift);
            self.net_zero = shift[UP];
        }
    }

    pub(super) fn returns_net(&mut self, main: &mut Self, shift: [i32; 3]) {
        if std::mem::take(&mut self.net_borrowed) {
            self.net_zero = 0;
            main.planner = std::mem::take(&mut self.planner);
            main.planner.travels(shift.map(|axis| -axis));
        }
    }

    /// How many of its monsters have a path.
    pub fn paths(&self) -> usize {
        self.monsters.values().filter(|brain| brain.has_path()).count()
    }

    /// How many those of the other units have.
    pub fn set_paths_elsewhere(&mut self, paths: usize) {
        self.paths_elsewhere = paths;
    }

    /// The loaded units around this one.
    pub fn set_ways_beyond(&mut self, near: Vec<Near>) {
        self.ways_beyond = Arc::new(near);
    }

    fn ways_around(&self) -> Around {
        Around {
            units: std::iter::once(self.ways([0; 3])).chain(self.ways_beyond.iter().cloned()).collect(),
            spectral: self.realm.player_plane() == Plane::Spectral && self.realm.morph_time() == MORPH_DONE,
            zero: self.net_zero,
        }
    }

    /// Every other tick, 1/30 s of the path of each monster that wants to go
    /// somewhere. Without terrain nothing is planned.
    pub(super) fn plan_paths(&mut self, awake: &[LiveId], prey: &Prey, others: &[Afar]) {
        if self.world.ways.is_empty() {
            return;
        }
        self.planner_beat = !self.planner_beat;
        let (mut monsters, mut planner) = (std::mem::take(&mut self.monsters), std::mem::take(&mut self.planner));
        let around = self.planner_beat.then(|| self.ways_around());
        let mut paths = monsters.values().filter(|brain| brain.has_path()).count() + self.paths_elsewhere;
        for (id, brain) in &mut monsters {
            let at = self.live.get(*id).ok().map(|object| object.position).filter(|_| awake.contains(id));
            let target = at.and_then(|at| Some((at, brain.seeks(at, &hunted(others, brain.rival(), prey)?)?)));
            let had = brain.has_path();
            brain.pathless = target.is_some() && !had && paths >= MOST_PATHS;
            match (target, &around) {
                _ if brain.pathless => {}
                (Some((at, target)), Some(around)) => brain.plan(&mut planner, around, at, target),
                (Some(_), None) => brain.waits_for_a_path(),
                (None, _) => brain.drops_path(&mut planner),
            }
            paths += usize::from(brain.has_path());
            paths -= usize::from(had);
        }
        (self.monsters, self.planner) = (monsters, planner);
    }

    /// And of the net that they go through, around the player.
    pub(super) fn plan_net(&mut self, prey: &Prey) {
        if self.world.ways.is_empty() || self.net_borrowed || !self.planner_beat {
            return;
        }
        let mut planner = std::mem::take(&mut self.planner);
        planner.step(&self.ways_around(), prey.position);
        self.planner = planner;
    }
}
