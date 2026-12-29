//! What a monster does while it knows of no enemy (`docs/notes/monster-wander.md`):
//! it rests, and some walk about or go round by the marks of the level.

use crate::engine::collision::CollisionMesh;
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_ambush::{HIDING, WAITS};
use crate::engine::monster_fight::{ahead, distance, stands, WALK};
use crate::engine::monster_ghost::{FLEEING, TIMID};
use crate::engine::perception::{facing_toward, Prey, Sensed};
use crate::engine::planner::Lead;

pub const WANDERING: i32 = 5;
const RESTING: i32 = 2;
/// Behaviours: it walks to places near its own, or by the marks of its route.
const ROAMS: u8 = 2;
const PATROLS: u8 = 3;
/// It looks for a place to go to for 1000 ms.
const LOOKS_FOR: u64 = 60;
/// It is there within this distance.
const THERE: i64 = 100;
/// On its way it looks this many steps ahead, at least so far, for a floor no
/// deeper than this.
const LOOKS_AHEAD: i64 = 8;
const LOOKS_AT_LEAST: i64 = 100;
const DEEPEST: i32 = 0x140;
/// How far from one of its kind it goes.
const NEAR_KIN: i64 = 800;

/// Where it goes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Wander {
    /// The place it walks to now, and until when it looks for one.
    pub(super) goal: Option<[i32; 3]>,
    until: u64,
    /// It is on its way there, and no longer looks for the way.
    walks: bool,
    /// The places of its marks and the next one.
    pub(super) route: Vec<[i32; 3]>,
    next: usize,
}

impl Wander {
    /// It is in another unit, whose zero is `shift` away.
    pub fn travels(&mut self, shift: [i32; 3]) {
        for at in self.route.iter_mut().chain(&mut self.goal) {
            *at = [0, 1, 2].map(|axis| at[axis] + shift[axis]);
        }
    }
}

impl MonsterBrain {
    /// Draw a clip to rest with, by weight. The one it plays goes on if it is the
    /// same.
    pub(super) fn rest(&mut self) {
        let drawn = self.draws_rest();
        if drawn.is_some() && self.fight.play.is_some_and(|play| play.looping && Some(play.anim()) == drawn) {
            return;
        }
        if !self.play(drawn, true) {
            self.stand();
        }
    }

    /// The same, played once. If it draws the one it played it stays as that ended.
    pub(super) fn rest_once(&mut self) {
        let drawn = self.draws_rest();
        if drawn.is_some() && self.fight.play.map(|play| play.anim()) != drawn {
            self.play(drawn, false);
        }
    }

    fn draws_rest(&mut self) -> Option<usize> {
        let mut roll = self.fight.random() % 100;
        let variant = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index));
        let list = variant.and_then(|variant| variant.idles.get(usize::from(self.setup.behaviour)).or(variant.idles.first()));
        list.and_then(|list| {
            let falls = list.iter().find(|&&(_, weight)| {
                let here = roll < i64::from(weight);
                roll -= i64::from(weight);
                here
            });
            falls.or(list.last()).map(|&(anim, _)| anim)
        })
    }

    /// State 2 without an enemy: another clip each time one ends, or a walk.
    pub(super) fn rests_on(&mut self) {
        if !self.fight.play.as_mut().is_some_and(|play| play.laps()) {
            return;
        }
        if matches!(self.setup.behaviour, ROAMS | PATROLS) {
            self.switch(WANDERING);
        } else {
            self.rest();
        }
    }

    /// The entry of state 5. It rests until it knows where to go.
    pub(super) fn start_wandering(&mut self) {
        (self.wander.goal, self.wander.walks, self.wander.until) = (None, false, self.clock() + LOOKS_FOR);
        let walks = self.fight.play.is_some_and(|play| Some(play.anim()) == self.action(WALK));
        if !walks {
            self.rest();
        }
    }

    /// State 5: to a place near where it belongs, or to the next mark of its route.
    pub(super) fn wanders(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, walls: &CollisionMesh) {
        if let Some(goal) = self.wander.goal {
            self.walks_to(position, goal, walls);
        } else if self.clock() > self.wander.until {
            self.switch(RESTING);
        } else {
            self.wander.goal = if self.setup.behaviour == PATROLS { self.next_mark() } else { self.near_home(position, prey, enemy, walls) };
        }
        if enemy.is_some_and(|record| self.scared(record.distance)) {
            self.switch(FLEEING);
        }
    }

    fn walks_to(&mut self, position: [i32; 3], goal: [i32; 3], walls: &CollisionMesh) {
        if !self.floor_ahead(position, walls) {
            // Where the floor ends it gives up, but first looks where it was to go.
            let turned = self.facing() == facing_toward(position, goal);
            if self.wander.walks || turned {
                self.switch(RESTING);
            } else {
                self.turn_toward(position, goal);
            }
            return;
        }
        if distance(position, goal) < THERE {
            // One time in four it goes on to another place at once.
            let on = if self.setup.behaviour == WAITS { HIDING } else if self.fight.random() & 3 == 0 { WANDERING } else { RESTING };
            return self.switch(on);
        }
        let place = match self.path.as_ref().map_or(Lead::Goes(goal), |path| path.lead) {
            Lead::None => return self.switch(RESTING),
            Lead::Looks => {
                self.turn_toward(position, goal);
                None
            }
            Lead::Goes(place) => Some(place),
        };
        if place.is_some() && !self.wander.walks {
            self.wander.walks = true;
            if self.fight.play.map(|play| play.anim()) != self.action(WALK) {
                self.play_action(WALK, true);
            }
        }
        if self.wander.walks {
            let rate = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index)).map_or(0, |variant| i64::from(variant.walk_turn));
            // Twice the rate when its turning circle would miss the place.
            let tight = rate > 0 && (self.speed_of(WALK) << 12) / rate > distance(position, goal) * 3;
            self.turn_at(position, place.unwrap_or(goal), if tight { rate * 2 } else { rate });
        }
    }

    fn floor_ahead(&self, position: [i32; 3], walls: &CollisionMesh) -> bool {
        let far = if self.wander.walks { self.speed_of(WALK) * LOOKS_AHEAD } else { 0 }.max(LOOKS_AT_LEAST) as i32;
        let there = ahead(position, self.facing(), far);
        let floor = walls.ground_height(there[0], there[1], position[2] + far / 2);
        !walls.has_ground() || floor.is_some_and(|floor| floor >= position[2] - DEEPEST)
    }

    fn next_mark(&mut self) -> Option<[i32; 3]> {
        let mark = *self.wander.route.get(self.wander.next)?;
        self.wander.next = (self.wander.next + 1) % self.wander.route.len();
        Some(mark)
    }

    /// A place at random around its home, or around the nearest of its kind. A
    /// timid one keeps away from its enemy.
    fn near_home(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, walls: &CollisionMesh) -> Option<[i32; 3]> {
        let danger = enemy.filter(|_| matches!(self.setup.behaviour, TIMID | 10)).map(|_| i64::from(self.setup.variant.close_range));
        let safe = |place| danger.is_none_or(|range| distance(place, prey.position) >= range);
        let (around, farthest) = self.ally.map_or((self.home(), i64::from(self.setup.distance_a)), |ally| (ally.at, NEAR_KIN));
        let around = if safe(around) { around } else { position };
        let (far, angle) = (self.fight.random() % farthest.max(1), self.fight.random() & 0xfff);
        let mut goal = ahead(around, angle, far as i32);
        if !stands(walls, goal) {
            return None;
        }
        goal[2] = walls.ground_height(goal[0], goal[1], goal[2] + crate::engine::monster_fight::STEP_UP).unwrap_or(goal[2]);
        Some(goal).filter(|&goal| safe(goal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_hurt::tests::wounded;
    use std::sync::Arc;

    /// A monster of this behaviour that rests with clip 0 and knows of nobody.
    fn calm(behaviour: u8) -> MonsterBrain {
        let mut brain = wounded(10);
        let mut moves = (**brain.setup.moves.as_ref().expect("moves")).clone();
        let walk = usize::try_from(moves.variants[0].enums[WALK]).expect("it walks");
        let rest = (0..moves.clips.len()).find(|&anim| anim != walk && moves.clips[anim].is_some()).expect("another clip");
        moves.variants[0].idles = vec![vec![(rest, 100)]; 17];
        brain.setup.moves = Some(Arc::new(moves));
        (brain.setup.behaviour, brain.setup.distance_a) = (behaviour, 2000);
        brain.switch(RESTING);
        brain.run_pending_entry();
        brain
    }

    /// The states it goes through and the places it is at.
    fn runs(brain: &mut MonsterBrain, ticks: usize) -> Vec<(i32, [i32; 3])> {
        let (walls, him, mut at) = (CollisionMesh::default(), prey(-100_000), [0; 3]);
        (0..ticks)
            .map(|_| {
                let act = brain.think(at, &him, None, &walls);
                at = [at[0] + act.step[0], at[1] + act.step[1], 0];
                (brain.state(), at)
            })
            .collect()
    }

    #[test]
    fn most_of_them_rest_where_they_were_placed() {
        let mut brain = calm(1);
        let shown = brain.shown().expect("it plays a rest").anim;
        assert!(runs(&mut brain, 2000).iter().all(|&(state, _)| state == RESTING));
        assert_eq!(brain.shown().map(|shown| shown.anim), Some(shown));
    }

    #[test]
    fn some_walk_about_near_their_home_and_rest_between() {
        let mut brain = calm(ROAMS);
        let way = runs(&mut brain, 6000);
        assert!(way.iter().any(|&(state, _)| state == WANDERING) && way.iter().any(|&(state, _)| state == RESTING));
        let far = way.iter().map(|&(_, at)| distance([0; 3], at)).max().expect("some");
        assert!((300..2600).contains(&far), "it went {far} away");
    }

    #[test]
    fn others_go_round_by_their_marks() {
        let mut brain = calm(PATROLS);
        brain.setup.route = vec![1, 2];
        let marks = [([1500, 0, 0], 1), ([1500, 1500, 0], 2), ([9000, 0, 0], 0x1001)];
        brain.lair(&marks, false);
        let way = runs(&mut brain, 9000);
        let first = |mark: [i32; 3], from: usize| way.iter().skip(from).position(|&(_, at)| distance(at, mark) < 150).map(|at| at + from);
        let one = first(marks[0].0, 0).expect("the first");
        let two = first(marks[1].0, one).expect("the second");
        assert!(first(marks[0].0, two).is_some(), "and back to the first");
    }

    #[test]
    fn it_gives_up_where_the_floor_ends() {
        let mut brain = calm(PATROLS);
        brain.wander.route = vec![[0, 5000, 0]];
        let to = 1000;
        let corners = [[-9000, -9000, 0], [9000, -9000, 0], [9000, to, 0], [-9000, to, 0]];
        let walls = CollisionMesh::of_room(&corners, &[[0, 1, 2], [0, 2, 3]], &[0, 0]);
        let mut at = [0; 3];
        let mut left = false;
        for _ in 0..3000 {
            let was = brain.state();
            let act = brain.think(at, &prey(-100_000), None, &walls);
            at = [at[0] + act.step[0], at[1] + act.step[1], 0];
            left |= was == WANDERING && brain.state() == RESTING;
            assert!(at[1] < to, "it stands at {at:?}");
        }
        assert!(left && at[1] > 300, "it went to {at:?}");
    }

    #[test]
    fn it_notices_raziel_on_its_way() {
        let mut brain = calm(ROAMS);
        let walls = CollisionMesh::default();
        while brain.state() != WANDERING {
            brain.think([0; 3], &prey(-100_000), None, &walls);
        }
        for _ in 0..4 {
            brain.refresh_senses([0; 3], &prey(-900), &walls);
            brain.think([0; 3], &prey(-900), None, &walls);
        }
        assert!(matches!(brain.state(), 13 | 24 | 25 | 1 | 6), "state {}", brain.state());
        assert_eq!(brain.setup.behaviour, brain.setup.triggered_behaviour);
    }
}
