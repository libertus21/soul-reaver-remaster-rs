//! Wall crawlers that hold on to a wall, and leap from it (`docs/notes/monster-cling.md`).

use crate::engine::collision::CollisionMesh;
use crate::engine::monster::{MonsterBrain, CRAWLER_FLOOR, CRAWLER_REACH};
use crate::engine::monster_ambush::SPRINGING;
use crate::engine::monster_fight::distance;
use crate::engine::perception::{self, Prey, Sensed};

/// Its own clips: on the wall, a look around there, how it goes at him and how
/// it only lets go, and the landing of both.
const HOLDS: usize = 3;
const LOOKS: usize = 4;
const LEAPS: usize = 21;
const LETS_GO: usize = 23;
const LANDS: usize = 24;
/// The chance of a look around each 1/30 s, of 0x8000.
const LOOK_CHANCE: i64 = 0x6D;
/// It is this far from its wall, which has to be this near.
const FROM_WALL: f64 = 150.0;
const WALL_NEAR: f64 = 300.0;
/// Its middle, which leaps, is this high.
const MIDDLE: i32 = 0x1B4;
/// A leap reaches him in this many frames, with this much more height to lose.
const LEAP_FRAMES: i64 = 15;
const LEAP_RISE: i64 = 0x8BC;
/// It is never faster than this along an axis, per frame.
const FASTEST: i64 = 400;
/// How it lets go, per frame: away from the wall, and up.
const AWAY: i64 = 20;
const UP: i64 = 42;
/// It looks for a way to him for this many ticks. No way leads off a wall, so then
/// it lets go.
const PATIENCE: u32 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    /// On the wall, and for how long it has looked for a way to him.
    Wall(u32),
    Flies,
    Lands,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Cling {
    hold: Option<Hold>,
    launch: Option<[i64; 3]>,
}

impl Cling {
    /// Whatever else happens to it, it does not hold on any longer.
    pub(super) fn switches(&mut self) {
        if let Some(Hold::Wall(_)) = self.hold.take() {
            self.launch = Some([0; 3]);
        }
    }

    pub(super) fn holds(&self) -> bool {
        self.hold.is_some()
    }

    pub(super) fn leaps(&self) -> bool {
        self.hold == Some(Hold::Flies)
    }

    /// How fast it leaves its wall, per frame, if it has just done it.
    pub fn takes_launch(&mut self) -> Option<[i64; 3]> {
        self.launch.take()
    }
}

/// Where a crawler at `at` that looks toward `facing` would hold on, and which way
/// it would look then. `None` near a floor or without a wall behind it.
pub fn wall_behind(walls: &CollisionMesh, at: [i32; 3], facing: i64) -> Option<([i32; 3], i64)> {
    if !walls.line_clear(at, [at[0], at[1], at[2] - CRAWLER_FLOOR]) {
        return None;
    }
    let [up, down] = CRAWLER_REACH.map(|point| perception::body_point(at, point, facing));
    let (_, normal) = [(at, up), (at, down), (up, down)].into_iter().find_map(|(from, to)| walls.line_face(from, to))?;
    let length = normal.iter().map(|&part| (part as f64).powi(2)).sum::<f64>().sqrt();
    let normal = normal.map(|part| part as f64 / length);
    let along = |from: [i32; 3], far: f64| [0, 1, 2].map(|axis| from[axis] + (normal[axis] * far).round() as i32);
    // The face looks to either side.
    let (side, part) = [1.0, -1.0].into_iter().find_map(|side| Some((side, walls.line_face(at, along(at, -side * WALL_NEAR))?.0)))?;
    let place = along(along(at, -side * WALL_NEAR * part), side * FROM_WALL);
    Some((place, perception::facing_toward([0; 3], [0, 1, 2].map(|axis| (normal[axis] * side * 4096.0) as i32))))
}

impl MonsterBrain {
    /// It begins on a wall.
    pub(super) fn holds_on(&mut self) {
        self.cling.hold = Some(Hold::Wall(0));
        self.play(Some(HOLDS), true);
    }

    /// Go over to a state that does not end what it does.
    fn passes_to(&mut self, state: i32) {
        let kept = self.cling;
        self.switch(state);
        self.enters_nothing();
        self.cling = kept;
    }

    fn leaves(&mut self, clip: usize, speed: [i64; 3]) {
        (self.cling.hold, self.cling.launch) = (Some(Hold::Flies), Some(speed));
        self.play(Some(clip), false);
    }

    /// It touches the ground after a leap. `false` if it did not leap.
    pub(super) fn ends_leap(&mut self) -> bool {
        let leapt = self.cling.leaps();
        if leapt {
            self.cling.hold = Some(Hold::Lands);
            self.play(Some(LANDS), false);
        }
        leapt
    }

    /// A tick on the wall, in the air after it, or as it lands.
    pub(super) fn clings(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>) {
        let ended = self.fight.play.is_none_or(|play| play.ended);
        match self.cling.hold {
            Some(Hold::Wall(_)) if self.state() == 2 => {
                if enemy.is_some() {
                    self.setup.behaviour = self.setup.triggered_behaviour;
                    self.passes_to(1);
                } else if self.near_its_mark(prey) || distance([position[0], position[1], position[2] + MIDDLE], prey.position) < i64::from(self.setup.sense_radius) {
                    let gap = [0, 1, 2].map(|axis| i64::from(prey.position[axis] - position[axis]));
                    let speed = [gap[0], gap[1], gap[2] - i64::from(MIDDLE) + LEAP_RISE];
                    self.passes_to(SPRINGING);
                    self.leaves(LEAPS, speed.map(|part| (part / LEAP_FRAMES).clamp(-FASTEST, FASTEST)));
                } else if self.fight.play.is_some_and(|play| play.anim() == LOOKS) {
                    if ended {
                        self.play(Some(HOLDS), true);
                    }
                } else if self.clock() % 2 == 0 && self.fight.random() < LOOK_CHANCE {
                    self.play(Some(LOOKS), false);
                }
            }
            Some(Hold::Wall(waited)) => {
                if waited > PATIENCE {
                    let ahead = perception::body_point([0; 3], [0, -4096, 0], self.facing());
                    let [x, y, _] = ahead.map(|part| i64::from(part) * AWAY / 4096);
                    self.leaves(LETS_GO, [x, y, UP]);
                } else {
                    self.cling.hold = Some(Hold::Wall(waited + 1));
                }
            }
            Some(Hold::Lands) if ended => {
                self.cling.hold = None;
                if self.state() == SPRINGING {
                    // Whoever it leapt at it knows now.
                    let (distance, local) = perception::relative(position, self.facing(), prey.position);
                    let expires = self.memory_until();
                    self.remember(Sensed { distance, local, senses: 0, fresh: false, expires });
                }
                self.switch(1);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::monster::Footing;
    use crate::engine::monster_ghost::tests::prey;
    use crate::engine::monster_hurt::tests::wounded;
    use std::sync::Arc;

    fn crawler() -> MonsterBrain {
        let mut brain = wounded(10);
        let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        let clip = moves.clips[0].clone();
        moves.clips.resize(LANDS + 1, clip);
        (brain.setup.model_flags, brain.setup.sense_radius) = (crate::engine::monster::CRAWLER, 1000);
        brain.create(Footing::Wall);
        brain
    }

    fn think(brain: &mut MonsterBrain, y: i32, known: bool) {
        let him = prey(y);
        if known {
            brain.refresh_senses([0; 3], &him, &CollisionMesh::default());
        }
        brain.think([0; 3], &him, None, &CollisionMesh::default());
    }

    #[test]
    fn it_leaps_at_him_when_he_is_near_and_then_knows_him() {
        let mut brain = crawler();
        for _ in 0..300 {
            think(&mut brain, -1500, false);
        }
        assert!(brain.state() == 2 && brain.cling.holds() && !brain.flying());
        think(&mut brain, -950, false);
        assert!(!brain.flying(), "it is its middle that counts");
        think(&mut brain, -885, false);
        assert_eq!((brain.state(), brain.flying()), (SPRINGING, true));
        assert_eq!(brain.cling.takes_launch(), Some([0, -59, (0x8BC - 0x1B4) / 15]));
        assert_eq!(brain.cling.takes_launch(), None);
        brain.land(-200);
        assert!(!brain.flying() && brain.health() > 0);
        let whole = brain.wear().0;
        (0..200).for_each(|_| think(&mut brain, -900, false));
        assert!(!brain.cling.holds() && brain.sensed().is_some() && brain.wear().0 <= whole);
        assert!(![2, SPRINGING].contains(&brain.state()));
    }

    #[test]
    fn it_lets_go_when_it_has_found_no_way_to_him() {
        let mut brain = crawler();
        brain.setup.sense_radius = 0;
        for tick in 0..PATIENCE {
            think(&mut brain, -1500, true);
            assert!(!brain.flying(), "it looks for one at {tick}");
        }
        (0..3).for_each(|_| think(&mut brain, -1500, true));
        assert_eq!((brain.state(), brain.flying()), (1, true));
        assert_eq!(brain.cling.takes_launch(), Some([0, -20, 42]), "away from the wall behind it");
    }

    #[test]
    fn a_blow_takes_it_off_the_wall() {
        let mut brain = crawler();
        brain.switch(8);
        assert!(!brain.cling.holds() && brain.cling.takes_launch() == Some([0; 3]));
    }

    #[test]
    fn it_finds_the_wall_behind_it() {
        // A wall at y = 200, and a floor far below.
        let corners = [[-900, 200, -900], [900, 200, -900], [0, 200, 1800]];
        let walls = CollisionMesh::from_room_triangles(&corners, &[[0, 1, 2]]);
        assert_eq!(wall_behind(&walls, [0, 0, 0], 0), Some(([0, 50, 0], 0)));
        assert_eq!(wall_behind(&walls, [0, 0, 0], 0x800), None, "it is before it");
    }
}
