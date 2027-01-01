//! Wall crawlers that hold on to a wall, climb it and leap from it
//! (`docs/notes/monster-cling.md`).

use crate::engine::collision::CollisionMesh;
use crate::engine::monster::{MonsterBrain, CRAWLER, CRAWLER_FLOOR};
use crate::engine::monster_ambush::SPRINGING;
use crate::engine::monster_fight::{distance, MonsterAct};
use crate::engine::monster_hurt::{IMPACT, THROWN};
use crate::engine::monster_wander::WANDERING;
use crate::engine::perception::{self, Prey, Sensed};
use crate::engine::planner::{Lead, Underfoot, MARK_CEILING};
use crate::level::TerrainGroup;

/// Its own clips: on the wall, a look around and the climb there, how it goes at him and
/// how it only lets go, the landing of both, and the leap to a wall: how it
/// stretches out to it, flies, and takes hold.
const HOLDS: usize = 3;
const LOOKS: usize = 4;
const CRAWLS: usize = 5;
const LEAPS: usize = 21;
const LETS_GO: usize = 23;
const LANDS: usize = 24;
const REACHES: usize = 25;
const JUMPS: usize = 26;
const GRABS: usize = 27;
/// Of 0x8000, each 1/30 s: a look around there, and that it goes for the ceiling.
const LOOK_CHANCE: i64 = 0x6D;
const RISE_CHANCE: i64 = 0x7FFF / 91;
/// Its back feels for the wall at two points: this far behind its middle, and as far
/// over and under it.
const BACK: f64 = 250.0;
/// It is this far from its wall, which has to be this near.
const FROM_WALL: f64 = 150.0;
const WALL_NEAR: f64 = 300.0;
/// Of two faces the one within the first counts 100 times as much as one
/// beyond the second.
const WEIGHS: [f64; 2] = [100.0, 200.0];
/// Its middle, about which it turns there and which leaps, is this high.
const MIDDLE: i32 = 0x1B4;
/// A leap reaches him in this many frames, with this much more height to lose.
const LEAP_FRAMES: i64 = 15;
const LEAP_RISE: i64 = 0x8BC;
/// It is never faster than this along an axis, per frame.
const FASTEST: i64 = 400;
/// How it lets go, per frame: away from the wall, and up.
const AWAY: i64 = 20;
const UP: i64 = 42;
/// In the air it turns half round, this much in each of so many ticks, while it gets upright.
const TURNS_ROUND: i64 = 68;
const UPRIGHT: u32 = 30;
/// It looks for a way to him for this many ticks where nothing is planned.
const PATIENCE: u32 = 200;
/// It is at its mark this near to it.
const THERE: i64 = 300;
/// The wall of a mark is this near to it.
const WALL_AT_MARK: i32 = 0x140;
/// The leap to a wall: in how many frames it would be there, and how it slows down going up.
/// From which tick it turns to it, goes to it, stretches out, feels for it and gives up.
const WALL_FRAMES: i32 = 13;
const SLOWS: f64 = 3.0;
const TURNS_AT: u32 = 6;
const GOES_AT: u32 = 10;
const REACHES_AT: u32 = 26;
const FEELS_AT: u32 = 28;
const MISSES_AT: u32 = 36;
/// The bone that bends over an edge.
const SPINE: usize = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    /// On the wall, and for how long it has waited for a way to him.
    Wall(u32),
    /// It leapt at a wall so many ticks ago: how fast it goes there, and the turn
    /// from where it looked.
    Jumps { ticks: u32, across: [i32; 2], from: i64, turn: [i64; 2] },
    /// It takes hold.
    Grabs,
    /// It left a wall so many ticks ago.
    Flies(u32),
    Lands,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Cling {
    hold: Option<Hold>,
    launch: Option<[i64; 3]>,
    /// The mark or the enemy it climbs to.
    goal: Option<[i32; 3]>,
    /// The marks on the ceilings of its unit.
    overhead: Vec<[i32; 3]>,
    /// How high its middle is while it holds on.
    middle: i32,
    /// How it leans back, and how it is turned on the wall.
    lean: [f64; 2],
    bend: i64,
    /// Where between a unit the last tick left it.
    rest: [f64; 3],
}

// None of its numbers is ever not a number.
impl Eq for Cling {}

impl Cling {
    /// Whatever else happens to it, it does not hold on any longer.
    pub(super) fn switches(&mut self) {
        self.launch = match self.hold.take() {
            Some(Hold::Wall(_) | Hold::Grabs) => Some([0; 3]),
            Some(Hold::Jumps { ticks, across, .. }) if ticks >= GOES_AT => {
                let up = f64::from(UP as i32) - SLOWS * f64::from(ticks - GOES_AT) / 2.0;
                Some([across[0].into(), across[1].into(), up as i64])
            }
            Some(Hold::Jumps { .. }) => Some([0; 3]),
            _ => self.launch,
        };
        (self.goal, self.lean, self.bend) = (None, [0.0; 2], 0);
    }

    pub(super) fn holds(&self) -> bool {
        self.hold.is_some()
    }

    pub(super) fn leaps(&self) -> bool {
        matches!(self.hold, Some(Hold::Flies(_)))
    }

    /// It is on a wall, where its path goes on.
    pub(super) fn is_on_a_wall(&self) -> bool {
        matches!(self.hold, Some(Hold::Wall(_)))
    }

    /// How fast it leaves its wall, per frame, if it has just done it.
    pub fn takes_launch(&mut self) -> Option<[i64; 3]> {
        self.launch.take()
    }

    pub(super) fn middle_at(&self, position: [i32; 3]) -> [i32; 3] {
        [position[0], position[1], position[2] + self.middle]
    }

    /// Learn the marks of the unit it is in.
    pub(super) fn knows(&mut self, marks: &[([i32; 3], u16)]) {
        self.overhead = marks.iter().filter(|(_, number)| number & MARK_CEILING != 0).map(|(at, _)| *at).collect();
    }

    pub(super) fn travels(&mut self, shift: [i32; 3], marks: &[([i32; 3], u16)]) {
        self.goal = self.goal.map(|at| [0, 1, 2].map(|axis| at[axis] + shift[axis]));
        self.knows(marks);
    }

    /// How it is turned with its front there, unless it stands upright.
    fn turned(&self, facing: i64) -> Option<Turn> {
        (self.lean != [0.0; 2]).then(|| turn_of(facing as f64, self.lean))
    }
}

/// Where the sides, the back and the head of a body go.
type Turn = [[f64; 3]; 3];

fn dot(one: [f64; 3], other: [f64; 3]) -> f64 {
    (0..3).map(|axis| one[axis] * other[axis]).sum()
}

fn radians(angle: f64) -> f64 {
    angle * std::f64::consts::TAU / 4096.0
}

fn angle(sin: f64, cos: f64) -> f64 {
    sin.atan2(cos) / std::f64::consts::TAU * 4096.0
}

/// How far to go from one angle to another, the short way.
fn short(from: f64, to: f64) -> f64 {
    (to - from + 2048.0).rem_euclid(4096.0) - 2048.0
}

/// It is turned about its back, then leans back, then looks to where it faces.
fn turn_of(facing: f64, [pitch, roll]: [f64; 2]) -> Turn {
    let [(sz, cz), (sx, cx), (sy, cy)] = [facing, pitch, roll].map(|angle| radians(angle).sin_cos());
    [[cy, 0.0, -sy], [0.0, 1.0, 0.0], [sy, 0.0, cy]].map(|[x, y, z]| {
        let (y, z) = (y * cx - z * sx, y * sx + z * cx);
        [x * cz - y * sz, x * sz + y * cz, z]
    })
}

/// A point of a body turned so.
fn turn_by(turn: &Turn, point: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|axis| (0..3).map(|part| turn[part][axis] * point[part]).sum())
}

/// The facing and the lean back of a body whose front looks along `normal`.
fn angles_of(normal: [f64; 3]) -> (f64, f64) {
    let flat = normal[0].hypot(normal[1]);
    let facing = if flat < 1e-6 { -1024.0 } else { angle(-normal[1], -normal[0]) - 1024.0 };
    (facing, -angle(normal[2], flat))
}

/// The wall that a body feels behind it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grip {
    /// Where its middle goes.
    pub place: [i32; 3],
    pub facing: i64,
    lean: [f64; 2],
    bend: i64,
    /// The flags of the face.
    flags: u16,
}

/// The first face that a line enters from its front: where, which way it looks
/// and its flags.
fn face_on(walls: &CollisionMesh, from: [f64; 3], to: [f64; 3]) -> Option<([f64; 3], [f64; 3], u16)> {
    let (part, normal, flags) = walls.line_face_flags(from.map(|axis| axis.round() as i32), to.map(|axis| axis.round() as i32))?;
    let way = [0, 1, 2].map(|axis| to[axis] - from[axis]);
    let normal = normal.map(|axis| axis as f64);
    let length = dot(normal, normal).sqrt();
    let normal = normal.map(|axis| axis / length);
    (dot(normal, way) < 0.0).then(|| ([0, 1, 2].map(|axis| from[axis] + way[axis] * part), normal, flags))
}

/// What a body at `at` that faces there and leans so holds on to.
fn feels(walls: &CollisionMesh, at: [f64; 3], facing: f64, lean: [f64; 2]) -> Option<Grip> {
    let turn = turn_of(facing, lean);
    let [up, down] = [BACK, -BACK].map(|high| {
        let point = turn_by(&turn, [0.0, BACK, high]);
        [0, 1, 2].map(|axis| at[axis] + point[axis])
    });
    let mut faces: Vec<([f64; 3], [f64; 3])> = Vec::new();
    for (from, to) in [(at, up), (at, down), (up, down), (down, up)] {
        let Some((place, normal, _)) = face_on(walls, from, to) else { continue };
        // Two triangles of one flat wall are one.
        if faces.first().is_none_or(|first| dot(first.1, normal) < 0.9999) {
            faces.push((place, normal));
        }
        if faces.len() == 2 {
            break;
        }
    }
    let (normal, bend) = match faces[..] {
        [] => return None,
        [(_, normal)] => (normal, 0.0),
        [one, two, ..] => {
            let weigh = |(place, normal): ([f64; 3], [f64; 3])| {
                let off = dot([0, 1, 2].map(|axis| at[axis] - place[axis]), normal);
                if off < WEIGHS[0] { 100.0 } else { (WEIGHS[1] + 1.0 - off).max(1.0) }
            };
            let [first, second] = [weigh(one), weigh(two)];
            let mean = [0, 1, 2].map(|axis| one.1[axis] * first + two.1[axis] * second);
            let length = dot(mean, mean).sqrt();
            if length < 1e-6 {
                return None;
            }
            let mean = mean.map(|axis| axis / length);
            let main = if first < second { two.1 } else { one.1 };
            (mean, dot(mean, main).clamp(-1.0, 1.0).acos() / std::f64::consts::TAU * 4096.0)
        }
    };
    let along = |from: [f64; 3], far: f64| [0, 1, 2].map(|axis| from[axis] + normal[axis] * far);
    let (place, _, flags) = face_on(walls, at, along(at, -WALL_NEAR))?;
    let (faces, pitch) = angles_of(normal);
    // Its head goes on to where it was, over an edge too.
    let (front, head) = (turn[1].map(|axis| -axis), turn[2]);
    let over = dot(head, normal) / (1.0 + dot(front, normal)).max(1e-6);
    let head = [0, 1, 2].map(|axis| head[axis] - over * (front[axis] + normal[axis]));
    let upright = turn_of(faces, [pitch, 0.0]);
    let roll = angle(dot(head, upright[0]), dot(head, upright[2]));
    Some(Grip {
        place: along(place, FROM_WALL).map(|axis| axis.round() as i32),
        facing: faces.round() as i64 & 0xfff,
        lean: [short(0.0, pitch), roll],
        bend: bend.round() as i64,
        flags,
    })
}

/// Where a crawler at `at` that looks toward `facing` would hold on when it is made, and
/// how it would be turned then. `None` near a floor or without a wall behind it.
pub fn wall_behind(walls: &CollisionMesh, at: [i32; 3], facing: i64) -> Option<Grip> {
    if !walls.line_clear(at, [at[0], at[1], at[2] - CRAWLER_FLOOR]) {
        return None;
    }
    feels(walls, at.map(f64::from), facing as f64, [0.0; 2])
}

/// The wall that a mark lies on: a place on it and which way it looks.
fn wall_of(walls: &CollisionMesh, mark: [i32; 3]) -> Option<([f64; 3], [f64; 3])> {
    [[1, 0], [0, 1], [-1, 0], [0, -1]].into_iter().find_map(|[x, y]| {
        let [from, to] = [-WALL_AT_MARK, WALL_AT_MARK].map(|far| [mark[0] + x * far, mark[1] + y * far, mark[2]].map(f64::from));
        face_on(walls, from, to).map(|(place, normal, _)| (place, normal))
    })
}

impl MonsterBrain {
    /// It begins on a wall.
    pub(super) fn holds_on(&mut self) {
        (self.cling.hold, self.cling.middle) = (Some(Hold::Wall(0)), MIDDLE);
        self.play(Some(HOLDS), true);
    }

    /// Its back is to the wall that it was made by.
    pub fn leans_on(&mut self, wall: &Grip) {
        self.face(wall.facing);
        (self.cling.lean, self.cling.bend) = (wall.lean, wall.bend);
    }

    /// Thrown at a wall: some it holds on to. Where it is then.
    pub fn catches(&mut self, walls: &CollisionMesh, at: [i32; 3], normal: [f64; 3]) -> Option<[i32; 3]> {
        if self.state() != THROWN || self.setup.model_flags != CRAWLER {
            return None;
        }
        let (facing, _) = angles_of([normal[0], normal[1], 0.0]);
        let wall = feels(walls, at.map(f64::from), facing, [0.0; 2]).filter(|wall| wall.flags & TerrainGroup::CLINGS != 0)?;
        self.switch(IMPACT);
        self.enters_nothing();
        self.leans_on(&wall);
        (self.cling.hold, self.cling.middle) = (Some(Hold::Grabs), 0);
        self.play(Some(GRABS), false);
        Some(wall.place)
    }

    /// Go over to a state that does not end what it does.
    fn passes_to(&mut self, state: i32) {
        let kept = std::mem::take(&mut self.cling);
        self.switch(state);
        self.enters_nothing();
        self.cling = kept;
    }

    fn leaves(&mut self, clip: usize, speed: [i64; 3]) {
        (self.cling.hold, self.cling.launch) = (Some(Hold::Flies(0)), Some(speed));
        self.play(Some(clip), false);
    }

    /// It leaps at `target`.
    fn leaps_at(&mut self, clip: usize, position: [i32; 3], target: [i32; 3]) {
        let middle = self.cling.middle_at(position);
        let gap = [0, 1, 2].map(|axis| i64::from(target[axis] - middle[axis]));
        self.leaves(clip, [gap[0], gap[1], gap[2] + LEAP_RISE].map(|part| (part / LEAP_FRAMES).clamp(-FASTEST, FASTEST)));
    }

    fn lets_go(&mut self, clip: usize) {
        let away = turn_by(&turn_of(self.facing() as f64, self.cling.lean), [0.0, -(AWAY as f64), 0.0]).map(|part| part.round() as i64);
        self.leaves(clip, [away[0], away[1], away[2] + UP]);
    }

    /// It touches the ground after a leap. `false` if it did not leap.
    pub(super) fn ends_leap(&mut self) -> bool {
        let leapt = self.cling.leaps();
        if leapt {
            (self.cling.hold, self.cling.lean) = (Some(Hold::Lands), [0.0; 2]);
            self.play(Some(LANDS), false);
        }
        leapt
    }

    /// The point of its model there, turned as it is on its wall. `None` while it is upright.
    pub(super) fn clung(&self, position: [i32; 3], [x, y, z]: [i32; 3]) -> Option<[i32; 3]> {
        let turn = self.cling.turned(self.facing())?;
        let point = turn_by(&turn, [x, y, z - self.cling.middle].map(f64::from));
        let middle = self.cling.middle_at(position);
        Some([0, 1, 2].map(|axis| middle[axis] + point[axis].round() as i32))
    }

    /// How its model is turned then.
    pub(super) fn clings_at(&self) -> Option<[i16; 3]> {
        let [x, y, z] = self.cling.turned(self.facing())?;
        Some(crate::pose::placed_angles([0, 1, 2].map(|axis| [x[axis], y[axis], z[axis]].map(|part| part as f32))))
    }

    /// Its spine bends where it goes over an edge.
    pub(super) fn cling_bend(&self) -> Option<(usize, usize, i64)> {
        (self.cling.bend != 0).then_some((SPINE, 0, self.cling.bend))
    }

    /// Where it climbs to, if that is what its state is about.
    pub(super) fn climbs_to(&self) -> Option<[i32; 3]> {
        let climbs = self.state() == SPRINGING || self.cling.holds() && self.state() == 1;
        self.cling.goal.filter(|_| climbs && !self.entry_pending())
    }

    /// As fast as it turns when it runs, in a tick.
    fn turns_by(&self) -> i64 {
        let variant = self.setup.moves.as_ref().and_then(|moves| moves.variants.get(self.setup.variant_index));
        variant.map_or(0, |variant| i64::from(variant.run_turn)) / 2
    }

    /// A tick of one on the floor that goes for a wall or for the ceiling. `false` if it
    /// does what others do.
    pub(super) fn climbs(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, walls: &CollisionMesh) -> bool {
        if self.setup.model_flags != CRAWLER || self.entry_pending() || self.cling.holds() {
            return false;
        }
        if self.state() == 1 && enemy.is_some() && self.clock() % 2 == 0 && !self.cling.overhead.is_empty() && self.fight.random() < RISE_CHANCE {
            let far = |mark: &[i32; 3]| distance([mark[0], mark[1], 0], [prey.position[0], prey.position[1], 0]);
            let goal = self.cling.overhead.iter().copied().min_by_key(far);
            self.passes_to(SPRINGING);
            self.cling.goal = goal;
        }
        let goal = self.cling.goal.filter(|_| self.state() == SPRINGING);
        if goal.is_none() && !matches!(self.state(), 1 | WANDERING) {
            return false;
        }
        let way = self.way_to();
        if let Some((Lead::Goes(mark), Underfoot::Wall)) = way {
            self.turns_as_it_runs(position, mark);
            if self.facing() == perception::facing_toward(position, mark)
                && let Some((place, normal)) = wall_of(walls, mark)
                && f64::from(position[2]) < place[2]
            {
                self.jumps_to(position, place, normal);
                return true;
            }
        }
        let Some(goal) = goal else { return false };
        if matches!(way, Some((Lead::None, _))) {
            self.switch(1);
            self.run_pending_entry();
            return true;
        }
        let run = self.action(crate::engine::monster_fight::RUN);
        if self.fight.play.is_none_or(|play| Some(play.anim()) != run) {
            self.play(run, true);
        }
        self.turns_as_it_runs(position, if let Some((Lead::Goes(place), _)) = way { place } else { goal });
        self.drops_from(position, goal, prey, enemy);
        true
    }

    /// At the mark on the ceiling it leaps at its enemy under it.
    fn drops_from(&mut self, position: [i32; 3], goal: [i32; 3], prey: &Prey, enemy: Option<Sensed>) -> bool {
        let there = distance(self.cling.middle_at(position), goal) < THERE;
        if there && enemy.is_some() && goal[2] < self.cling.middle_at(position)[2] {
            self.leaps_at(LEAPS, position, prey.position);
        } else if there {
            self.lets_go(LEAPS);
        }
        there
    }

    fn jumps_to(&mut self, position: [i32; 3], place: [f64; 3], normal: [f64; 3]) {
        let across = [0, 1].map(|axis| ((place[axis] + normal[axis] * FROM_WALL) as i32 - position[axis]) / WALL_FRAMES);
        let (facing, pitch) = angles_of(normal);
        let from = self.facing();
        let turn = [short(from as f64, facing), short(0.0, pitch)].map(|angle| angle.round() as i64);
        (self.cling.middle, self.cling.lean, self.cling.rest) = (MIDDLE, [0.0; 2], [0.0; 3]);
        self.cling.hold = Some(Hold::Jumps { ticks: 0, across, from, turn });
        self.play(Some(JUMPS), false);
    }

    /// It is on that wall now.
    fn takes(&mut self, wall: &Grip) -> [i32; 3] {
        self.leans_on(wall);
        self.cling.rest = [0.0; 3];
        [wall.place[0], wall.place[1], wall.place[2] - self.cling.middle]
    }

    /// A tick of the leap to a wall.
    fn jumps(&mut self, position: [i32; 3], walls: &CollisionMesh, act: &mut MonsterAct) {
        let Some(Hold::Jumps { ticks, across, from, turn }) = self.cling.hold else { return };
        let ticks = ticks + 1;
        self.cling.hold = Some(Hold::Jumps { ticks, across, from, turn });
        if ticks > TURNS_AT {
            let part = f64::from((ticks - TURNS_AT).min(2 * WALL_FRAMES as u32)) / f64::from(2 * WALL_FRAMES);
            self.face(from + (turn[0] as f64 * part).round() as i64);
            self.cling.lean[0] = turn[1] as f64 * part;
        }
        let mut at = position;
        if ticks > GOES_AT {
            // Half a frame of it.
            let now = (ticks - GOES_AT) as i32;
            (0..2).for_each(|axis| at[axis] += across[axis] * now / 2 - across[axis] * (now - 1) / 2);
            let high = |ticks: i32| {
                let frames = f64::from(ticks) / 2.0;
                (f64::from(UP as i32) * frames - SLOWS * frames * frames / 2.0) as i32
            };
            at[2] += high(now) - high(now - 1);
        }
        if ticks == REACHES_AT {
            self.play(Some(REACHES), false);
        }
        if ticks >= FEELS_AT {
            if let Some(wall) = feels(walls, self.cling.middle_at(at).map(f64::from), self.facing() as f64, self.cling.lean) {
                at = self.takes(&wall);
                self.cling.hold = Some(Hold::Grabs);
                self.play(Some(GRABS), false);
            } else if ticks >= MISSES_AT {
                self.lets_go(LETS_GO);
            }
        }
        act.swims = Some(at);
    }

    /// A tick of its climb to `place`.
    fn crawls(&mut self, position: [i32; 3], place: [i32; 3], walls: &CollisionMesh, act: &mut MonsterAct) {
        let clip = self.fight.play.map(|play| play.anim());
        let facing = self.facing() as f64;
        let mut at = self.cling.middle_at(position).map(f64::from);
        if clip == Some(CRAWLS) {
            let step = turn_by(&turn_of(facing, self.cling.lean), self.fight.stepped.map(f64::from));
            (0..3).for_each(|axis| at[axis] += step[axis] + self.cling.rest[axis]);
        }
        let upright = turn_of(facing, [self.cling.lean[0], 0.0]);
        let gap = [0, 1, 2].map(|axis| f64::from(place[axis]) - at[axis]);
        let wanted = angle(dot(gap, upright[0]), dot(gap, upright[2]));
        let most = self.turns_by() as f64;
        self.cling.lean[1] += short(self.cling.lean[1], wanted).clamp(-most, most);
        let whole = match feels(walls, at, facing, self.cling.lean) {
            Some(wall) => {
                if clip != Some(CRAWLS) {
                    self.play(Some(CRAWLS), true);
                }
                let along = self.takes(&wall);
                // What it has gone along the wall is not lost in whole units.
                let turn = turn_of(self.facing() as f64, self.cling.lean);
                let lost = [0, 1, 2].map(|axis| at[axis] - f64::from(wall.place[axis]));
                let out = dot(lost, turn[1]);
                self.cling.rest = [0, 1, 2].map(|axis| (lost[axis] - out * turn[1][axis]).clamp(-1.0, 1.0));
                along
            }
            None => {
                if clip != Some(HOLDS) {
                    self.play(Some(HOLDS), true);
                }
                self.cling.rest = [0.0; 3];
                let at = at.map(|axis| axis.round() as i32);
                [at[0], at[1], at[2] - self.cling.middle]
            }
        };
        act.swims = Some(whole);
    }

    /// A tick on the wall, on the way to it, in the air after it, or as it lands.
    pub(super) fn clings(&mut self, position: [i32; 3], prey: &Prey, enemy: Option<Sensed>, walls: &CollisionMesh, act: &mut MonsterAct) {
        let ended = self.fight.play.is_none_or(|play| play.ended);
        self.heal();
        match self.cling.hold {
            Some(Hold::Jumps { .. }) => self.jumps(position, walls, act),
            Some(Hold::Grabs) if ended => {
                self.cling.hold = Some(Hold::Wall(0));
                if self.state() == IMPACT {
                    self.passes_to(2);
                    self.play(Some(HOLDS), true);
                }
            }
            Some(Hold::Wall(_)) if self.state() == 2 => {
                let middle = self.cling.middle_at(position);
                if enemy.is_some() {
                    self.setup.behaviour = self.setup.triggered_behaviour;
                    self.passes_to(1);
                } else if self.near_its_mark(prey) || distance(middle, prey.position) < i64::from(self.setup.sense_radius) {
                    self.passes_to(SPRINGING);
                    self.cling.goal = None;
                    self.leaps_at(LEAPS, position, prey.position);
                } else if self.fight.play.is_some_and(|play| play.anim() == LOOKS) {
                    if ended {
                        self.play(Some(HOLDS), true);
                    }
                } else if self.clock() % 2 == 0 && self.fight.random() < LOOK_CHANCE {
                    self.play(Some(LOOKS), false);
                }
            }
            Some(Hold::Wall(waited)) => self.goes_on_a_wall(position, waited, prey, enemy, walls, act),
            Some(Hold::Flies(ticks)) => {
                self.cling.hold = Some(Hold::Flies(ticks + 1));
                if ticks < UPRIGHT {
                    self.face(self.facing() + TURNS_ROUND);
                    let left = f64::from(UPRIGHT - ticks);
                    self.cling.lean = self.cling.lean.map(|angle| short(0.0, angle) * (left - 1.0) / left);
                    self.cling.bend = 0;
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
                self.switch(if self.state() == WANDERING { WANDERING } else { 1 });
            }
            _ => {}
        }
    }

    /// On the wall, on its way.
    fn goes_on_a_wall(&mut self, position: [i32; 3], waited: u32, prey: &Prey, enemy: Option<Sensed>, walls: &CollisionMesh, act: &mut MonsterAct) {
        if self.state() == 1 && enemy.is_some() {
            self.cling.goal = Some(prey.position);
        }
        match self.way_to() {
            Some((Lead::Goes(place), Underfoot::Floor)) => return self.leaps_at(LETS_GO, position, place),
            Some((Lead::Goes(place), _)) => self.crawls(position, place, walls, act),
            Some((Lead::None, _)) => {
                if self.state() == SPRINGING {
                    self.passes_to(1);
                }
                return self.lets_go(LETS_GO);
            }
            way => {
                if self.fight.play.is_some_and(|play| play.anim() == CRAWLS) {
                    self.play(Some(HOLDS), true);
                }
                if way.is_none() && waited > PATIENCE {
                    return self.lets_go(LETS_GO);
                }
                self.cling.hold = Some(Hold::Wall(waited + 1));
            }
        }
        let position = act.swims.unwrap_or(position);
        match self.state() {
            WANDERING if self.wander.goal.is_some_and(|goal| distance(self.cling.middle_at(position), goal) < THERE) => {
                self.passes_to(2);
                self.play(Some(HOLDS), true);
            }
            SPRINGING => {
                if let Some(goal) = self.cling.goal {
                    self.drops_from(position, goal, prey, enemy);
                }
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
    use crate::engine::planner::{Around, Near, Planner, Ways};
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

    /// A floor, a wall at `y` = 2000 over it that looks along `-y`, a ceiling, and a ledge
    /// at the wall from `x` = 1000. With a screen, another wall before the floor beyond.
    fn hall(screen: bool) -> (Vec<[i32; 3]>, Vec<[u32; 3]>) {
        let floor = [[-9000, -9000, 0], [9000, -9000, 0], [9000, 2000, 0], [-9000, 2000, 0]];
        let wall = [[-9000, 2000, 0], [9000, 2000, 0], [9000, 2000, 3600], [-9000, 2000, 3600]];
        let ceiling = [[-9000, 2000, 3600], [9000, 2000, 3600], [9000, -9000, 3600], [-9000, -9000, 3600]];
        let ledge = [[1000, 0, 1500], [5000, 0, 1500], [5000, 2000, 1500], [1000, 2000, 1500]];
        let side = [[1000, 0, 0], [1000, 0, 1500], [1000, 2000, 1500], [1000, 2000, 0]];
        let high = if screen { 3000 } else { 0 };
        let before = [[9000, 0, 0], [-9000, 0, 0], [-9000, 0, high], [9000, 0, high]];
        let faces = (0..6).flat_map(|side| [[0, 1, 2], [0, 2, 3]].map(|face| face.map(|corner| corner + 4 * side)));
        (floor.into_iter().chain(wall).chain(ceiling).chain(ledge).chain(side).chain(before).collect(), faces.collect())
    }

    /// Where a crawler at the foot of that wall goes in so many ticks with an enemy there.
    fn hunts(brain: &mut MonsterBrain, marks: &[([i32; 3], u16)], him: &Prey, ticks: usize) -> Vec<[i32; 3]> {
        let (points, faces) = hall(him.position[1] < 0);
        let walls = CollisionMesh::from_room_triangles(&points, &faces);
        let mut ways = Ways::new(&points, &faces);
        ways.set_marks(marks);
        brain.cling.knows(ways.marks());
        let near = Near { unit: 1, ways: Arc::new(ways), ..Near::default() };
        let (around, mut planner) = (Around { units: vec![near], spectral: false, zero: 0 }, Planner::default());
        let (mut at, mut way) = ([0, 1480, 0], Vec::new());
        for tick in 0..ticks {
            brain.remember(Sensed { distance: 3000, local: [0, -3000, 0], senses: 0, fresh: false, expires: u64::MAX });
            if tick % 2 == 0 {
                match brain.seeks(at, him) {
                    Some(target) => brain.plan(&mut planner, &around, at, target),
                    None => brain.drops_path(&mut planner),
                }
                planner.step(&around, him.position);
            }
            let act = brain.think(at, him, None, &walls);
            at = act.swims.unwrap_or(at);
            way.push(at);
            if brain.cling.launch.is_some() {
                break;
            }
        }
        way
    }

    /// The same crawler on the floor, hunting, with a clip that climbs 20 each 1/30 s.
    fn hunter() -> MonsterBrain {
        let mut brain = crawler();
        let moves = Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        let clip = moves.clips[CRAWLS].as_mut().expect("a clip");
        (clip.key_time, clip.speed) = (100, 0x1000);
        clip.root = (0..=10).map(|key| [0, 0, 20 * key]).collect();
        brain.cling = Cling::default();
        brain.switch(1);
        brain.run_pending_entry();
        brain
    }

    const UP_THE_WALL: [([i32; 3], u16); 3] = [([0, 1500, 50], 1), ([0, 1900, 500], 0x8001), ([0, 1900, 1900], 0x8002)];
    const TO_THE_LEDGE: [([i32; 3], u16); 2] = [([800, 1900, 1900], 0x8003), ([1300, 1500, 1550], 2)];

    #[test]
    fn it_climbs_to_an_enemy_on_a_ledge() {
        let mut brain = hunter();
        let him = Prey { position: [3500, 1000, 1500], ..prey(0) };
        let way = hunts(&mut brain, &[&UP_THE_WALL[..], &TO_THE_LEDGE].concat(), &him, 1500);
        let grabs = way.iter().position(|at| at[1] == 1850).expect("it is on the wall");
        assert!(way[grabs][2] > 150 && way[grabs][2] < 400, "{:?}", way[grabs]);
        assert!(way[grabs..].iter().all(|at| at[1] == 1850), "it stays on it");
        let highest = way.iter().map(|at| at[2]).max().expect("a way");
        assert!((1300..1600).contains(&highest), "its middle at the height of the mark: {highest}");
        let end = way.last().expect("a way");
        assert!((300..900).contains(&end[0]), "then it goes along it: {end:?}");
        assert!((brain.cling.lean[1] - 1024.0).abs() < 250.0, "head first: {:?}", brain.cling.lean);
        let head = brain.clung([0; 3], [0, 0, 2 * MIDDLE]).expect("it is turned");
        assert!(head[0].abs() > 350 && (head[2] - MIDDLE).abs() < 200, "about its middle: {head:?}");
        let speed = brain.cling.takes_launch().expect("it leaps to the ledge");
        assert!(speed[0] > 0 && speed[1] < 0 && speed[2] > 60, "{speed:?}");
    }

    #[test]
    fn it_lets_go_when_the_way_ends_and_gets_upright() {
        let mut brain = hunter();
        let him = Prey { position: [3500, 1000, 1500], ..prey(0) };
        hunts(&mut brain, &[&UP_THE_WALL[..], &TO_THE_LEDGE].concat(), &him, 1500);
        brain.cling.takes_launch();
        assert!(brain.cling.lean[1] > 500.0);
        let facing = brain.facing();
        brain.lets_go(LETS_GO);
        assert_eq!(brain.cling.takes_launch(), Some([0, -20, 42]));
        (0..40).for_each(|_| think(&mut brain, -1500, true));
        assert_eq!((brain.cling.lean, (brain.facing() - facing) & 0xfff), ([0.0; 2], 30 * 68));
    }

    #[test]
    fn it_goes_to_the_ceiling_over_him_and_drops() {
        let mut brain = hunter();
        let marks = [&UP_THE_WALL[..], &[([0, 1900, 3342], 0x8003), ([0, 1500, 3550], 0x2001), ([0, -2500, 3550], 0x2002)]].concat();
        brain.cling.goal = Some([0, -2500, 3590]);
        let goal = brain.cling.goal;
        brain.passes_to(SPRINGING);
        assert_eq!(brain.climbs_to(), goal);
        let him = Prey { position: [0, -2600, 0], ..prey(0) };
        let way = hunts(&mut brain, &marks, &him, 4000);
        let end = way.last().expect("a way");
        assert!((end[2] + MIDDLE - 3450).abs() < 5, "under the ceiling: {end:?}");
        assert!((end[1] + 2500).abs() < 300, "at the mark: {end:?}");
        assert_eq!(brain.cling.takes_launch(), Some([0, 0, UP - AWAY]), "the mark is over it, so it only lets go");
        assert!(brain.flying() && brain.state() == SPRINGING);
    }

    #[test]
    fn some_walls_hold_it_when_it_is_thrown_at_them() {
        let (points, faces) = hall(false);
        for (flags, holds) in [(0, false), (TerrainGroup::CLINGS, true)] {
            let walls = CollisionMesh::of_room(&points, &faces, &vec![flags; faces.len()]);
            let mut brain = crawler();
            brain.switch(THROWN);
            let at = brain.catches(&walls, [0, 1900, 900], [0.0, -1.0, 0.0]);
            assert_eq!(at, holds.then_some([0, 1850, 900]));
            if holds {
                brain.setup.sense_radius = 0;
                assert!(brain.state() == IMPACT && brain.health() == brain.health().max(1));
                (0..300).for_each(|_| think(&mut brain, -1500, false));
                assert!(brain.state() == 2 && brain.cling.is_on_a_wall());
            }
        }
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
        assert_eq!(wall_behind(&walls, [0, 0, 0], 0).map(|wall| (wall.place, wall.facing, wall.lean)), Some(([0, 50, 0], 0, [0.0; 2])));
        assert_eq!(wall_behind(&walls, [0, 0, 0], 0x800), None, "it is before it");
    }
}
