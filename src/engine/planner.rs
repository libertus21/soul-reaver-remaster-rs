//! The way around obstacles of the monsters that chase
//! (`docs/notes/path-planner.md`): a small net of places around the player, tried
//! line by line, and the path of each monster through it.
//!
//! Everything here is in the coordinates of one unit and runs once every 1/30 s.

use std::sync::Arc;

use crate::engine::axis::{HORIZONTAL_A, HORIZONTAL_B, UP};
use crate::engine::collision::CollisionMesh;
use crate::engine::player_health::approx_distance;
use crate::engine::zephon::far;

type Place = [i32; 3];

/// The net has at most this many places, and stops adding chance ones earlier.
const MOST_NODES: usize = 32;
const ENOUGH_NODES: usize = 16;
/// So many monsters have a path at a time. For the others there is no way.
pub const MOST_PATHS: usize = 10;
/// A path keeps this many places.
const MOST_STEPS: usize = 8;

/// Two places farther apart than this are never joined.
const JOINED_WITHIN: i64 = 6000;
/// The net follows the player when he is this far from where he was.
const FOLLOWS: i64 = 500;
/// Places farther from him than this are given up.
const AROUND: i32 = 12_000;
/// A chance place is this far from every other.
const APART: i64 = 1000;
const TRIES: usize = 5;
/// Marks this near to him, across and up, are taken; and farther, given up.
const MARKS_WITHIN: [i64; 2] = [8000, 4000];
const MARKS_LEFT: [i64; 2] = [10_000, 5000];

/// A line is tried this high over the ground, and this deep under it: a step
/// higher or deeper than that is in its way.
const LINE_HEIGHTS: [i32; 2] = [0x100, -0x100];
/// How much of the way ahead a monster tries.
const LOOKS_AHEAD: i64 = 0x500;
/// How long a path may be looked for, in 1/30 s.
const GIVES_UP: u32 = 100;
/// A place is passed when the monster goes away from it this near, or is there.
const PASSED: i64 = 400;
const THERE: i64 = 0x32;
/// The end of a path is good while its target is this near to it.
const STILL_GOOD: i64 = 0x400;
/// How far off the surface a place is.
const OFF: f64 = 10.0;

/// Bits of a mark's number (`docs/level-format.md`).
const MARK_OF_ONE: u16 = 0x1000;
pub const MARK_CEILING: u16 = 0x2000;
const MARK_WATER: u16 = 0x4000;
const MARK_WALL: u16 = 0x8000;

/// What a place is there for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Chance,
    Player,
    Start,
    Goal,
    Mark,
}

/// What it lies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Surface {
    Floor,
    Wall,
    Ceiling,
    Water,
}

/// What of a unit matters here, as it is now.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Ways {
    /// What a line does not pass, from its front.
    faces: Vec<[Place; 3]>,
    /// Which of them are bars that Melchiah passes.
    bars: Vec<bool>,
    /// The marks of the level, on the ground.
    marks: Vec<(Place, u16)>,
    /// The sphere that the unit is in: its middle and how far it goes.
    sphere: Option<(Place, i32)>,
}

/// Where a line enters a face, how far along and the normal there.
struct Hit {
    at: Place,
    part: f64,
    normal: [f64; 3],
    bars: bool,
}

impl Ways {
    pub fn new(vertices: &[Place], faces: &[[u32; 3]]) -> Self {
        Self::barred(vertices, faces, &[])
    }

    /// The same, with which of the faces are bars. Those past their end are not.
    pub fn barred(vertices: &[Place], faces: &[[u32; 3]], bars: &[bool]) -> Self {
        let corners = |face: &[u32; 3]| -> Option<[Place; 3]> {
            Some([*vertices.get(face[0] as usize)?, *vertices.get(face[1] as usize)?, *vertices.get(face[2] as usize)?])
        };
        let bars = bars.iter().copied().chain(std::iter::repeat(false));
        let (faces, bars): (Vec<_>, Vec<_>) = faces.iter().zip(bars).filter_map(|(face, bars)| Some((corners(face)?, bars))).unzip();
        let points = || faces.iter().flatten();
        let most = |axis: usize| points().map(move |point| point[axis]).max();
        let least = |axis: usize| points().map(move |point| point[axis]).min();
        let middle = [0, 1, 2].map(|axis| (most(axis).unwrap_or(0) + least(axis).unwrap_or(0)) / 2);
        let sphere = points().map(|point| far(*point, middle) as i32 + 1).max().map(|far| (middle, far));
        Self { faces, bars, marks: Vec::new(), sphere }
    }

    /// The same in the sphere that its level says.
    pub fn within(mut self, sphere: Option<(Place, i32)>) -> Self {
        self.sphere = sphere.or(self.sphere);
        self
    }

    /// The same marks on other walls.
    pub fn with_marks_of(mut self, other: &Self) -> Self {
        self.marks.clone_from(&other.marks);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Put the marks of the level on what they lie on.
    pub fn set_marks(&mut self, marks: &[(Place, u16)]) {
        let put = |&(at, number): &(Place, u16)| {
            let hit = match number {
                _ if number & (MARK_OF_ONE | MARK_WATER) != 0 => None,
                _ if number & MARK_WALL != 0 => self.probe(at, [-0x100, 0x280], &ALL_WAYS[1..5]),
                _ if number & MARK_CEILING != 0 => self.probe(at, [-0x100, 0x280], &ALL_WAYS[5..]),
                _ => self.probe(at, [0x80, -0x400], &ALL_WAYS[..1]),
            };
            (hit.map_or(at, |(at, _)| at), number)
        };
        self.marks = marks.iter().map(put).collect();
    }

    /// Where the marks of the level are, on what they lie on: it is there that the
    /// monsters look for them too.
    pub fn marks(&self) -> &[(Place, u16)] {
        &self.marks
    }

    /// The first face that a line enters.
    fn hit(&self, from: Place, to: Place) -> Option<Hit> {
        let min = [0, 1, 2].map(|axis| from[axis].min(to[axis]));
        let max = [0, 1, 2].map(|axis| from[axis].max(to[axis]));
        let mut nearest: Option<Hit> = None;
        for (face, &bars) in self.faces.iter().zip(&self.bars) {
            let beside = (0..3).any(|axis| face.iter().all(|corner| corner[axis] > max[axis]) || face.iter().all(|corner| corner[axis] < min[axis]));
            if beside {
                continue;
            }
            let normal = cross(face[0], face[1], face[2]);
            let over = |point: Place| (0..3).map(|axis| normal[axis] * i64::from(point[axis] - face[0][axis])).sum::<i64>();
            let (start, end) = (over(from), over(to));
            if start < 0 || end >= 0 {
                continue;
            }
            let side = |one: Place, two: Place| {
                let normal = cross(from, to, one);
                (0..3).map(|axis| i128::from(normal[axis]) * i128::from(two[axis] - from[axis])).sum::<i128>()
            };
            let sides = [side(face[0], face[1]), side(face[1], face[2]), side(face[2], face[0])];
            if sides.iter().any(|&side| side > 0) && sides.iter().any(|&side| side < 0) {
                continue;
            }
            let part = start as f64 / (start - end) as f64;
            if nearest.as_ref().is_none_or(|hit| part < hit.part) {
                let length = normal.iter().map(|&part| (part as f64).powi(2)).sum::<f64>().sqrt();
                let at = [0, 1, 2].map(|axis| from[axis] + (f64::from(to[axis] - from[axis]) * part) as i32);
                nearest = Some(Hit { at, part, normal: normal.map(|part| part as f64 / length), bars });
            }
        }
        nearest
    }

    /// What lies near `at` along the first of `ways` that finds something, from
    /// `near[0]` on one side of it to `near[1]`: the place on it and its normal.
    fn probe(&self, at: Place, near: [i32; 2], ways: &[Place]) -> Option<(Place, [f64; 3])> {
        ways.iter().find_map(|way| {
            let [from, to] = near.map(|far| [0, 1, 2].map(|axis| at[axis] + way[axis] * far));
            let hit = self.hit(from, to)?;
            Some(([0, 1, 2].map(|axis| hit.at[axis] + (hit.normal[axis] * OFF) as i32), hit.normal))
        })
    }

    fn holds(&self, at: Place) -> bool {
        self.sphere.is_some_and(|(middle, most)| far(at, middle) < i64::from(most))
    }
}

/// Up, the four sides and down: what is looked for along each is a floor, a wall
/// or a ceiling.
const ALL_WAYS: [Place; 6] = [[0, 0, 1], [1, 0, 0], [0, 1, 0], [-1, 0, 0], [0, -1, 0], [0, 0, -1]];
const SURFACES: [Surface; 6] = [Surface::Floor, Surface::Wall, Surface::Wall, Surface::Wall, Surface::Wall, Surface::Ceiling];

fn cross(a: Place, b: Place, c: Place) -> [i64; 3] {
    let [ab, ac] = [b, c].map(|to| [0, 1, 2].map(|axis| i64::from(to[axis]) - i64::from(a[axis])));
    [ab[1] * ac[2] - ab[2] * ac[1], ab[2] * ac[0] - ab[0] * ac[2], ab[0] * ac[1] - ab[1] * ac[0]]
}

/// One of the units around, `shift` away.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Near {
    /// Tells its marks from those of other units.
    pub unit: i32,
    pub shift: Place,
    pub ways: Arc<Ways>,
    /// Its water's surface, in its own coordinates.
    pub water: Option<i32>,
    /// Its floors, and whether it lies in the sun.
    pub floors: Arc<CollisionMesh>,
    pub sunny: bool,
    /// Its objects that stop a body.
    pub solids: Vec<Arc<CollisionMesh>>,
}

/// What lies around, for one step.
pub struct Around {
    pub units: Vec<Near>,
    /// Water holds nobody up in the spectral realm.
    pub spectral: bool,
    /// How high the zero of Raziel's unit is here.
    pub zero: i32,
}

impl Around {
    /// Whether nothing is in the way of a line. With `bars` it is enough that the first
    /// thing in it is bars, whatever comes after.
    fn passes(&self, from: Place, to: Place, height: i32, bars: bool) -> bool {
        let [from, to] = [from, to].map(|at| {
            let mut at = at;
            at[UP] += height;
            at
        });
        let hits = self.units.iter().filter_map(|near| Some((near.ways.hit(less(from, near.shift), less(to, near.shift))?, near.shift)));
        let end = match hits.min_by(|(one, _), (other, _)| one.part.total_cmp(&other.part)) {
            None => to,
            Some((hit, shift)) if bars && hit.bars => more(hit.at, shift),
            Some(_) => return false,
        };
        self.units.iter().all(|near| near.solids.iter().all(|solid| solid.line_clear(less(from, near.shift), less(end, near.shift))))
    }

    /// Whether a body walks straight from one place to another, as far as it looks.
    fn ahead(&self, from: Place, to: Place, swims: bool) -> bool {
        let length = far(from, to);
        let part = |axis: usize| from[axis] + (i64::from(to[axis] - from[axis]) * LOOKS_AHEAD / length) as i32;
        let to = if length > LOOKS_AHEAD { [part(0), part(1), part(2)] } else { to };
        if swims { self.passes(from, to, 0, true) } else { LINE_HEIGHTS.iter().all(|&height| self.passes(from, to, height, true)) }
    }

    /// Whether a leap between the shore and the water is free, `from` one `to` the other:
    /// both see its highest place.
    fn leaps(&self, from: Place, to: Place, bars: bool) -> bool {
        let top = self.top_of_leap(from, to);
        [from, to].iter().all(|&end| self.passes(end, top, 0, bars))
    }

    /// That place. The original takes how much higher it is than the other end for its height
    /// in the unit of Raziel, so a leap is found only where the water is near zero.
    fn top_of_leap(&self, from: Place, to: Place) -> Place {
        const FALLS: f64 = 8.944_271_909_999_16;
        let over = from[UP] - to[UP] + 0x280;
        // What its square root makes of less than nothing.
        let rises = if over < 0 { 32.0 } else { (f64::from(over) * 32.0 / 3.0).sqrt() / 16.0 };
        let part = rises / (FALLS + rises);
        let mut top = [0, 1, 2].map(|axis| to[axis] + (f64::from(from[axis] - to[axis]) * part) as i32);
        top[UP] = self.zero + over;
        top
    }

    /// What is near `at` in some unit.
    fn probe(&self, at: Place, near: [i32; 2], ways: &[Place]) -> Option<(Place, [f64; 3], i32)> {
        self.units.iter().find_map(|unit| {
            let (found, normal) = unit.ways.probe(less(at, unit.shift), near, ways)?;
            Some((more(found, unit.shift), normal, unit.unit))
        })
    }

    /// What `at` lies on or in, and where that is.
    fn rests(&self, at: Place) -> Option<(Place, Surface, i32)> {
        let swims = |unit: &&Near| {
            let own = less(at, unit.shift);
            unit.water.is_some_and(|water| own[UP] < water) && unit.ways.holds(own)
        };
        if let Some(unit) = self.units.iter().find(swims).filter(|_| !self.spectral) {
            return Some((at, Surface::Water, unit.unit));
        }
        ALL_WAYS.iter().zip(SURFACES).find_map(|(&way, surface)| {
            let (at, _, unit) = self.probe(at, [0x100, -0x280], &[way])?;
            Some((at, surface, unit))
        })
    }
}

fn less(at: Place, shift: Place) -> Place {
    [0, 1, 2].map(|axis| at[axis] - shift[axis])
}

fn more(at: Place, shift: Place) -> Place {
    [0, 1, 2].map(|axis| at[axis] + shift[axis])
}

fn flat(one: Place, two: Place) -> i64 {
    approx_distance(i64::from(two[HORIZONTAL_A] - one[HORIZONTAL_A]), i64::from(two[HORIZONTAL_B] - one[HORIZONTAL_B]))
}

fn rise(one: Place, two: Place) -> i64 {
    i64::from(two[UP] - one[UP]).abs()
}

/// One place of the net. In `tried` and `joined` a bit stands for another place:
/// whether the line to it was tried, and whether it is free.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Node {
    at: Place,
    kind: Kind,
    surface: Surface,
    /// Which mark of which unit it is.
    number: u16,
    unit: i32,
    tried: u32,
    joined: u32,
}

/// What the net does in the next 1/30 s.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Turn {
    #[default]
    Begins,
    /// Follow the player and add a place.
    Gathers,
    /// Try a line between two places.
    Tries,
    /// Try the same line back.
    TriesBack([usize; 2]),
}

/// The net of places around the player, one for all the units.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Planner {
    nodes: Vec<Node>,
    turn: Turn,
    /// Where the player was when the net last followed him.
    centre: Place,
    seed: u32,
}

impl Planner {
    /// The net in the coordinates of another unit, whose zero is `shift` away.
    pub fn travels(&mut self, shift: Place) {
        self.centre = more(self.centre, shift);
        self.nodes.iter_mut().for_each(|node| node.at = more(node.at, shift));
    }

    /// The C library's generator.
    fn random(&mut self) -> i32 {
        self.seed = self.seed.wrapping_mul(214_013).wrapping_add(2_531_011);
        (self.seed >> 16 & 0x7fff) as i32
    }

    fn add(&mut self, at: Place, kind: Kind, surface: Surface, number: u16, unit: i32) -> bool {
        let index = self.nodes.len();
        if index < MOST_NODES {
            self.nodes.push(Node { at, kind, surface, number, unit, tried: 1 << index, joined: 0 });
        }
        index < MOST_NODES
    }

    /// The last place takes the number of the one that goes.
    fn remove(&mut self, index: usize) {
        self.nodes.swap_remove(index);
        let last = self.nodes.len();
        let bits = |was: u32| {
            let moved = if was >> last & 1 != 0 { was | 1 << index } else { was & !(1 << index) };
            moved & !(1 << last)
        };
        for node in &mut self.nodes {
            (node.tried, node.joined) = (bits(node.tried), bits(node.joined));
        }
    }

    fn first(&self, kind: Kind) -> Option<usize> {
        self.nodes.iter().position(|node| node.kind == kind)
    }

    /// Give up the places from which a path starts and where it ends.
    pub fn forget(&mut self) {
        while let Some(index) = self.nodes.iter().position(|node| matches!(node.kind, Kind::Start | Kind::Goal)) {
            self.remove(index);
        }
    }

    /// Put an end of a path where `at` lies.
    fn put_end(&mut self, around: &Around, at: Place, kind: Kind) -> bool {
        around.rests(at).is_some_and(|(at, surface, unit)| {
            self.add(at, kind, surface, 0, unit);
            true
        })
    }

    /// 1/30 s of the net, with the player there.
    pub fn step(&mut self, around: &Around, player: Place) {
        self.turn = match self.turn {
            Turn::Begins => {
                let (at, _, unit) = around.probe(player, [0x100, -0x400], &ALL_WAYS[..1]).unwrap_or((player, [0.0; 3], 0));
                self.add(at, Kind::Player, Surface::Floor, 0, unit);
                self.take_marks(around, player);
                self.centre = player;
                Turn::Gathers
            }
            Turn::Gathers => {
                self.gather(around, player);
                Turn::Tries
            }
            Turn::Tries => self.try_a_line(around).map_or(Turn::Gathers, Turn::TriesBack),
            Turn::TriesBack([one, two]) => {
                self.try_line(around, two, one);
                Turn::Gathers
            }
        };
    }

    fn gather(&mut self, around: &Around, player: Place) {
        if far(player, self.centre) > FOLLOWS {
            if let Some(index) = self.first(Kind::Player) {
                let found = around.rests(player);
                if let Some((at, surface, unit)) = found {
                    self.move_to(index, at, surface, unit);
                } else if far(player, self.nodes[index].at) > i64::from(AROUND) {
                    self.move_to(index, player, Surface::Floor, 0);
                }
            }
            self.take_marks(around, player);
            for kind in [Kind::Chance, Kind::Start, Kind::Goal] {
                self.drop_where(|node| node.kind == kind && far(player, node.at) > i64::from(AROUND));
            }
            self.centre = player;
        }
        if self.nodes.len() >= ENOUGH_NODES {
            if let Some(index) = self.first(Kind::Chance).filter(|_| self.nodes.len() > ENOUGH_NODES) {
                self.remove(index);
            }
            return;
        }
        self.add_by_chance(around, player);
    }

    /// One that takes the place of another is looked at the next time.
    fn drop_where(&mut self, gone: impl Fn(&Node) -> bool) {
        let mut index = 0;
        while index < self.nodes.len() {
            if gone(&self.nodes[index]) {
                self.remove(index);
            }
            index += 1;
        }
    }

    fn move_to(&mut self, index: usize, at: Place, surface: Surface, unit: i32) {
        for node in &mut self.nodes {
            (node.tried, node.joined) = (node.tried & !(1 << index), node.joined & !(1 << index));
        }
        let node = &mut self.nodes[index];
        *node = Node { at, surface, unit, tried: 1 << index, joined: 0, ..*node };
    }

    /// Take the marks around the player, and give up those that are far.
    fn take_marks(&mut self, around: &Around, player: Place) {
        for unit in &around.units {
            for &(at, number) in unit.ways.marks.iter().filter(|(_, number)| number & MARK_OF_ONE == 0) {
                let at = more(at, unit.shift);
                if flat(at, player) >= MARKS_WITHIN[0] || rise(at, player) >= MARKS_WITHIN[1] {
                    continue;
                }
                let surface = match number {
                    _ if number & MARK_WALL != 0 => Surface::Wall,
                    _ if number & MARK_WATER != 0 => Surface::Water,
                    _ if number & MARK_CEILING != 0 => Surface::Ceiling,
                    _ => Surface::Floor,
                };
                let there = |node: &Node| node.kind == Kind::Mark && (node.number, node.unit) == (number, unit.unit);
                if !self.nodes.iter().any(there) {
                    self.add(at, Kind::Mark, surface, number, unit.unit);
                }
            }
        }
        self.drop_where(|node| node.kind == Kind::Mark && (flat(node.at, player) > MARKS_LEFT[0] || rise(node.at, player) > MARKS_LEFT[1]));
    }

    fn add_by_chance(&mut self, around: &Around, player: Place) {
        let found = (0..TRIES).find_map(|_| {
            let mut at = player;
            for axis in [HORIZONTAL_A, HORIZONTAL_B] {
                at[axis] += self.random() % (2 * AROUND) - AROUND;
            }
            let apart = self.nodes.iter().all(|node| flat(at, node.at) > APART);
            (far(player, at) < i64::from(AROUND) && apart).then_some(at)
        });
        let Some(at) = found else { return };
        let up = &ALL_WAYS[..1];
        let ground = around.probe(at, [0x100, -2000], up).or_else(|| around.probe(at, [2000, 0], up));
        // Not on what is steeper than 60 degrees.
        if let Some((at, _, unit)) = ground.filter(|(_, normal, _)| normal[UP] > 0.5) {
            self.add(at, Kind::Chance, Surface::Floor, 0, unit);
        }
    }

    /// Choose two places and try the line between them. Returns them when it is
    /// to be tried back.
    fn try_a_line(&mut self, around: &Around) -> Option<[usize; 2]> {
        // The two ends of a path go first.
        let ends = self.first(Kind::Start).zip(self.first(Kind::Goal));
        let ends = ends.filter(|&(start, goal)| self.nodes[start].tried >> goal & 1 == 0 || self.nodes[goal].tried >> start & 1 == 0);
        let (one, two) = match ends {
            Some(ends) => ends,
            None => {
                let one = self.loneliest()?;
                (one, self.nearest_untried(one)?)
            }
        };
        if far(self.nodes[one].at, self.nodes[two].at) >= JOINED_WITHIN {
            self.note(one, two, false);
            self.note(two, one, false);
            return None;
        }
        self.try_line(around, one, two);
        Some([one, two])
    }

    /// The place joined to the fewest others that has lines to try.
    fn loneliest(&self) -> Option<usize> {
        let all = self.nodes.len() as u32;
        let open = self.nodes.iter().enumerate().filter(|(_, node)| node.tried.count_ones() != all);
        open.min_by_key(|(_, node)| node.joined.count_ones()).map(|(index, _)| index)
    }

    fn nearest_untried(&mut self, from: usize) -> Option<usize> {
        let node = self.nodes[from];
        let mut nearest: Option<(i64, usize)> = None;
        for other in (0..self.nodes.len()).filter(|other| node.tried >> other & 1 == 0) {
            if !may_join(&node, &self.nodes[other]) {
                self.note(from, other, false);
                continue;
            }
            let distance = far(node.at, self.nodes[other].at);
            if nearest.is_none_or(|(least, _)| distance < least) {
                nearest = Some((distance, other));
            }
        }
        nearest.map(|(_, other)| other)
    }

    fn note(&mut self, from: usize, to: usize, free: bool) {
        let node = &mut self.nodes[from];
        node.tried |= 1 << to;
        node.joined = if free { node.joined | 1 << to } else { node.joined & !(1 << to) };
    }

    /// Whether something can go from one place straight to another. Both may
    /// have gone since they were chosen.
    fn try_line(&mut self, around: &Around, from: usize, to: usize) {
        let (Some(one), Some(two)) = (self.nodes.get(from), self.nodes.get(to)) else { return };
        // Through bars only between a mark and Raziel or an end of a path.
        let led = |one: &Node, two: &Node| one.kind == Kind::Mark && matches!(two.kind, Kind::Player | Kind::Start | Kind::Goal);
        let bars = led(one, two) || led(two, one);
        let free = match (one.surface.min(two.surface), one.surface.max(two.surface)) {
            (Surface::Floor, Surface::Floor) | (Surface::Ceiling, Surface::Ceiling) => LINE_HEIGHTS.iter().all(|&height| around.passes(one.at, two.at, height, bars)),
            (Surface::Floor, Surface::Water) => around.leaps(one.at, two.at, bars),
            _ => around.passes(one.at, two.at, 0, bars),
        };
        self.note(from, to, free);
    }

    /// The shortest path over the floor, through the water or up the walls from the place put
    /// at `start` to the goal.
    fn search(&self, start: Place, swims: bool, climbs: bool) -> Option<Vec<(Place, Surface)>> {
        let start = self.nodes.iter().rposition(|node| flat(start, node.at) < 0xB)?;
        let goal = self.first(Kind::Goal)?;
        if self.nodes[goal].joined & !(1 << goal) == 0 {
            return None;
        }
        let walks = |index: usize| match self.nodes[index].surface {
            Surface::Floor => true,
            Surface::Water => swims,
            // No way begins there.
            Surface::Wall => climbs && matches!(self.nodes[index].kind, Kind::Player | Kind::Goal | Kind::Mark),
            Surface::Ceiling => climbs && matches!(self.nodes[index].kind, Kind::Goal | Kind::Mark),
        };
        let joined = |from: usize, to: usize| self.nodes[from].tried & self.nodes[from].joined & 1 << to != 0;
        let place = |index: usize| (self.nodes[index].at, self.nodes[index].surface);
        if joined(start, goal) && walks(start) && walks(goal) {
            return Some(vec![place(start), place(goal)]);
        }
        // For each place: how long the way to it is and from which it comes.
        let mut found: Vec<Option<(i64, usize)>> = vec![None; self.nodes.len()];
        let mut done = vec![false; self.nodes.len()];
        found[start] = Some((0, start));
        loop {
            let open = (0..self.nodes.len()).filter(|&index| walks(index) && !done[index]);
            let open = open.filter_map(|index| Some((found[index]?.0 + far(self.nodes[index].at, self.nodes[goal].at), index)));
            // Of two that are as good, the later.
            let (_, best) = open.min_by_key(|&(length, index)| (length, usize::MAX - index))?;
            if best == goal {
                break;
            }
            done[best] = true;
            let so_far = found[best]?.0;
            for next in (0..self.nodes.len()).filter(|&next| next != best && joined(best, next)) {
                let length = (so_far + distance(self.nodes[best].at, self.nodes[next].at)).min(0x7fff);
                if found[next].is_none_or(|(now, _)| length < now) {
                    found[next] = Some((length, best));
                }
            }
        }
        let mut path = vec![place(goal)];
        let mut at = goal;
        while at != start && path.len() < MOST_NODES {
            at = found[at]?.1;
            path.push(place(at));
        }
        path.reverse();
        Some(path)
    }
}

/// The straight distance, in whole units.
fn distance(one: Place, two: Place) -> i64 {
    (0..3).map(|axis| (i64::from(two[axis]) - i64::from(one[axis])).pow(2)).sum::<i64>().isqrt()
}

/// Whether a line between two places can mean a way at all.
fn may_join(one: &Node, two: &Node) -> bool {
    let (low, high) = if one.surface <= two.surface { (one, two) } else { (two, one) };
    let marks = one.kind == Kind::Mark && two.kind == Kind::Mark;
    match (low.surface, high.surface) {
        (one, two) if one == two => true,
        // Up a wall from its foot, and from its top to the ceiling.
        (Surface::Floor, Surface::Wall) | (Surface::Wall, Surface::Ceiling) => {
            marks && (low.at[UP] + 1..low.at[UP] + 800).contains(&high.at[UP]) && flat(low.at, high.at) < 0x321
        }
        (Surface::Floor, Surface::Water) => marks,
        _ => false,
    }
}

/// What the place that a path leads to lies on, for who climbs or leaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Underfoot {
    Floor,
    Wall,
    Ceiling,
    Water,
}

/// Where a path has a monster go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lead {
    /// It is looked for.
    Looks,
    Goes(Place),
    /// There is none.
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Starts,
    Looks,
    Follows,
    /// Past the last place it goes straight.
    Straight,
    Fails,
}

/// How a place of a path is: not come to, left out, or gone to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    New,
    Skipped,
    Tried,
}

/// The path of one monster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path {
    step: Step,
    start: Place,
    /// Where the monster was 1/30 s ago.
    last: Place,
    places: Vec<(Place, Surface, Mark)>,
    current: usize,
    tries: u32,
    /// It is in the water now.
    pub swims: bool,
    /// It may go through water.
    pub dives: bool,
    pub climbs: bool,
    pub lead: Lead,
    /// The clip that the monster played and where it was, to tell when it begins
    /// again.
    pub played: (u64, i64),
}

impl Default for Path {
    fn default() -> Self {
        Self { step: Step::Starts, start: [0; 3], last: [0; 3], places: Vec::new(), current: 0, tries: 0, swims: false, dives: false, climbs: false, lead: Lead::Looks, played: (0, 0) }
    }
}

impl Path {
    /// The monster is in another unit, whose zero is `shift` away.
    pub fn travels(&mut self, shift: Place) {
        (self.start, self.last) = (more(self.start, shift), more(self.last, shift));
        self.places.iter_mut().for_each(|place| place.0 = more(place.0, shift));
        if let Lead::Goes(at) = &mut self.lead {
            *at = more(*at, shift);
        }
    }

    /// The place it goes to, or the last one.
    fn place(&self) -> Option<Place> {
        self.places.get(self.current).or(self.places.last()).map(|place| place.0)
    }

    pub fn underfoot(&self) -> Underfoot {
        match self.places.get(self.current).or(self.places.last()).map(|place| place.1) {
            Some(Surface::Wall) => Underfoot::Wall,
            Some(Surface::Ceiling) => Underfoot::Ceiling,
            Some(Surface::Water) => Underfoot::Water,
            _ => Underfoot::Floor,
        }
    }

    /// The place of its path that it goes to, and what it lies on. `None` while it is looked for.
    pub fn stop(&self) -> Option<(Place, Underfoot)> {
        matches!(self.step, Step::Follows | Step::Straight).then(|| self.place()).flatten().map(|place| (place, self.underfoot()))
    }

    fn starts_again(&mut self, planner: &mut Planner) {
        self.step = Step::Starts;
        planner.forget();
    }

    /// 1/30 s of a monster at `at` that wants to be at `target`.
    pub fn follow(&mut self, planner: &mut Planner, around: &Around, at: Place, target: Place) {
        let mut goes = target;
        match self.step {
            Step::Starts => {
                (self.start, self.tries) = (at, 0);
                if planner.put_end(around, target, Kind::Goal) {
                    planner.put_end(around, at, Kind::Start);
                    self.step = Step::Looks;
                }
            }
            Step::Looks => {
                self.tries += 1;
                if let Some(path) = planner.search(self.start, self.dives, self.climbs) {
                    self.places = path.into_iter().take(MOST_STEPS).map(|(at, surface)| (at, surface, Mark::New)).collect();
                    (self.step, self.current) = (Step::Follows, 1);
                } else if self.tries > GIVES_UP {
                    self.step = Step::Fails;
                }
            }
            Step::Follows => {
                self.goes_along(planner, around, at);
                goes = self.place().unwrap_or(target);
            }
            Step::Straight => {
                let good = far(at, target) <= STILL_GOOD || self.place().is_some_and(|end| far(end, target) <= STILL_GOOD);
                if !good || !around.ahead(at, target, self.swims) {
                    self.starts_again(planner);
                }
            }
            // Its monster has been told.
            Step::Fails => self.starts_again(planner),
        }
        self.last = at;
        self.lead = match self.step {
            Step::Starts | Step::Looks => Lead::Looks,
            Step::Follows | Step::Straight => Lead::Goes(goes),
            Step::Fails => Lead::None,
        };
    }

    fn goes_along(&mut self, planner: &mut Planner, around: &Around, at: Place) {
        self.current = self.current.min(self.places.len() - 1);
        let mut to = self.places[self.current].0;
        if self.places[self.current].2 == Mark::Tried {
            if !around.ahead(at, to, self.swims) {
                if self.current > 0 && self.places[self.current - 1].2 == Mark::Skipped {
                    self.goes_back();
                } else {
                    self.starts_again(planner);
                }
            }
        } else {
            to = self.leaves_out(at);
        }
        let (now, before) = (far(to, at), far(to, self.last));
        if before < now && now < PASSED || now < THERE {
            self.current += 1;
            if self.current + 1 >= self.places.len() && self.step == Step::Follows {
                self.step = Step::Straight;
                planner.forget();
            }
        }
    }

    /// Back to the last place that was not left out.
    fn goes_back(&mut self) {
        while self.current > 0 {
            let was = self.current;
            self.current -= 1;
            if self.places[self.current].2 != Mark::Skipped || self.current == 0 {
                self.places[was].2 = Mark::Tried;
                return;
            }
        }
    }

    /// Leave out the places that would make it turn sharply. Returns the one it
    /// goes to.
    fn leaves_out(&mut self, at: Place) -> Place {
        while let [(here, surface, mark), (next, following, _), ..] = self.places[self.current..] {
            if surface != Surface::Floor || following != surface || mark == Mark::Tried || self.current + 2 >= self.places.len() {
                break;
            }
            let [first, then] = [less(here, at), less(next, here)];
            let along: i64 = (0..3).map(|axis| i64::from(first[axis]) * i64::from(then[axis])).sum();
            let (one, two) = (far(at, here), far(here, next));
            if (one.max(two) * 0x2D4 >> 10) * one.min(two) < along {
                break;
            }
            self.places[self.current].2 = Mark::Skipped;
            self.current += 1;
        }
        self.places[self.current].2 = Mark::Tried;
        self.places[self.current].0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of floor, 8000 to a side, with a wall across it from `x` = -8000 to
    /// 2000 that is seen from both sides.
    fn room(high: i32) -> Vec<Near> {
        let across = |z: i32| [[-4000, -4000, z], [4000, -4000, z], [4000, 4000, z], [-4000, 4000, z]];
        let wall = [[-4000, 0, -400], [2000, 0, -400], [2000, 0, high], [-4000, 0, high]];
        let points: Vec<Place> = across(0).into_iter().chain(wall).collect();
        let faces = [[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7], [6, 5, 4], [7, 6, 4]];
        vec![Near { unit: 1, shift: [0; 3], ways: Arc::new(Ways::new(&points, &faces)), ..Near::default() }]
    }

    fn around(units: &[Near]) -> Around {
        Around { units: units.to_vec(), spectral: false, zero: 0 }
    }

    /// Someone who goes 40 units in 1/30 s wherever his path says. Returns where
    /// he was.
    fn goes(units: &[Near], from: Place, target: Place, steps: usize) -> Vec<Place> {
        let (mut planner, mut path, around) = (Planner::default(), Path::default(), around(units));
        let mut at = from;
        let mut way = vec![at];
        for _ in 0..steps {
            path.follow(&mut planner, &around, at, target);
            planner.step(&around, target);
            if let Lead::Goes(to) = path.lead {
                let far = far(at, to).max(40);
                at = [0, 1, 2].map(|axis| at[axis] + (i64::from(to[axis] - at[axis]) * 40 / far) as i32);
                way.push(at);
            }
        }
        way
    }

    #[test]
    fn a_line_enters_a_face_only_from_its_front() {
        let units = room(1000);
        assert!(units[0].ways.hit([0, 1000, 100], [0, 1000, -100]).is_some());
        assert!(units[0].ways.hit([0, 1000, -100], [0, 1000, 100]).is_none());
        let around = around(&units);
        assert_eq!(around.rests([0, 1000, 50]).map(|(at, surface, unit)| (at, surface, unit)), Some(([0, 1000, 10], Surface::Floor, 1)));
        assert!(!around.ahead([0, 500, 0], [0, -500, 0], false) && around.ahead([3000, 500, 0], [3000, -500, 0], false));
        assert!(around.ahead([0, 3000, 0], [0, -500, 0], false), "it does not look that far");
    }

    #[test]
    fn bars_let_through_only_a_line_from_a_mark() {
        let solid = room(1000);
        let ways = &solid[0].ways;
        let points: Vec<Place> = ways.faces.iter().flatten().copied().collect();
        let faces: Vec<[u32; 3]> = (0..points.len() as u32 / 3).map(|face| [0, 1, 2].map(|corner| 3 * face + corner)).collect();
        let ways = Ways::barred(&points, &faces, &[false, false, true, true, true, true]);
        let units = [Near { unit: 1, ways: Arc::new(ways), ..Near::default() }];
        let around = around(&units);
        let (here, there) = ([0, 500, 10], [0, -500, 10]);
        assert!(around.passes(here, there, 0x100, true) && !around.passes(here, there, 0x100, false));
        assert!(around.ahead(here, there, false), "nor do they stop who looks ahead");
        let joins = |kinds: [Kind; 2]| {
            let mut planner = Planner::default();
            for (at, kind) in [here, there].into_iter().zip(kinds) {
                planner.add(at, kind, Surface::Floor, 1, 1);
            }
            planner.try_line(&around, 0, 1);
            planner.nodes[0].joined >> 1 & 1 == 1
        };
        assert!(joins([Kind::Mark, Kind::Goal]) && joins([Kind::Start, Kind::Mark]) && joins([Kind::Player, Kind::Mark]));
        assert!(!joins([Kind::Start, Kind::Goal]) && !joins([Kind::Mark, Kind::Mark]) && !joins([Kind::Chance, Kind::Goal]));
    }

    #[test]
    fn a_wall_and_a_step_down_are_in_the_way() {
        assert!(!around(&room(300)).ahead([0, 500, 0], [0, -500, 0], false));
        // A floor 600 under the other one, open to its side.
        let points = [[0, 0, 0], [1000, 0, 0], [1000, 1000, 0], [0, 1000, 0], [1000, 0, -600], [2000, 0, -600], [2000, 1000, -600], [1000, 1000, -600]];
        let ways = Arc::new(Ways::new(&points, &[[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]]));
        let units = [Near { unit: 1, shift: [0; 3], ways, ..Near::default() }];
        assert!(!around(&units).ahead([700, 500, 0], [1400, 500, -600], false));
    }

    #[test]
    fn an_object_of_another_unit_is_in_the_way() {
        let (here, there) = ([3000, 500, 0], [3000, -500, 0]);
        let wall = [[2000, -400, -400], [4000, -400, -400], [4000, -400, 900], [2000, -400, 900]];
        let shape = [[wall[0], wall[1], wall[2]], [wall[0], wall[2], wall[3]]].into_iter().collect();
        let solids = vec![Arc::new(crate::engine::movers::solid(&shape, [0; 3], [0; 3]))];
        let with = |shift: Place| {
            let mut units = room(1000);
            units.push(Near { unit: 2, shift, solids: solids.clone(), ..Near::default() });
            around(&units).ahead(here, there, false)
        };
        assert!(!with([0; 3]) && !with([0, 300, 0]) && with([0, 3000, 0]) && with([-3000, 0, 0]));
    }

    #[test]
    fn the_net_goes_with_him_into_another_unit() {
        let (around, mut planner) = (around(&room(1000)), Planner::default());
        (0..90).for_each(|_| planner.step(&around, [3000, 500, 0]));
        let mut moved = planner.clone();
        moved.travels([0, 700, -90]);
        assert!(planner.nodes.len() > 4 && moved.centre == [3000, 1200, -90]);
        assert!(planner.nodes.iter().zip(&moved.nodes).all(|(was, now)| more(was.at, [0, 700, -90]) == now.at && was.joined == now.joined));
    }

    #[test]
    fn it_goes_straight_where_nothing_is_in_the_way() {
        let way = goes(&room(1000), [3000, 2000, 0], [3000, -2000, 0], 200);
        assert!(way.iter().all(|at| (at[0] - 3000).abs() < 60), "{way:?}");
        assert!(far(*way.last().expect("some"), [3000, -2000, 0]) < 100);
    }

    #[test]
    fn it_goes_around_a_wall() {
        let target = [-2000, -1500, 0];
        let way = goes(&room(1000), [-2000, 1500, 0], target, 3000);
        let last = *way.last().expect("some");
        assert!(far(last, target) < 200, "it ends at {last:?}");
        let across = way.windows(2).find(|step| step[0][1] > 0 && step[1][1] <= 0).expect("it goes across");
        assert!(across[1][0] > 2000, "past the end of the wall: {across:?}");
    }

    #[test]
    fn the_net_keeps_to_its_size_and_follows_the_player() {
        let units = room(1000);
        let around = around(&units);
        let mut planner = Planner::default();
        (0..600).for_each(|_| planner.step(&around, [3000, 2000, 0]));
        assert!(planner.nodes.len() <= ENOUGH_NODES && planner.nodes.len() > 4, "{}", planner.nodes.len());
        assert!(planner.nodes.iter().any(|node| node.joined.count_ones() > 1));
        (0..3).for_each(|_| planner.step(&around, [3000, 1000, 0]));
        let player = planner.first(Kind::Player).expect("there");
        assert_eq!(planner.nodes[player].at, [3000, 1000, 10]);
        // Far from everything the rest is given up, about half of it each time.
        (0..30).for_each(|step| planner.step(&around, [60_000 + 600 * step, 1000, 0]));
        assert_eq!(planner.nodes.iter().filter(|node| node.kind == Kind::Chance).count(), 0);
    }

    #[test]
    fn a_place_that_goes_gives_its_number_to_the_last() {
        let mut planner = Planner::default();
        for x in 0..4 {
            planner.add([x, 0, 0], Kind::Chance, Surface::Floor, 0, 1);
        }
        planner.note(0, 3, true);
        planner.note(2, 1, true);
        planner.note(3, 2, true);
        planner.remove(1);
        assert_eq!(planner.nodes.iter().map(|node| node.at[0]).collect::<Vec<_>>(), [0, 3, 2]);
        assert_eq!(planner.nodes.iter().map(|node| node.joined).collect::<Vec<_>>(), [0b010, 0b100, 0]);
        assert_eq!(planner.nodes.iter().map(|node| node.tried).collect::<Vec<_>>(), [0b011, 0b110, 0b100]);
    }

    #[test]
    fn marks_near_the_player_are_taken_and_those_of_one_monster_are_not() {
        let mut units = room(1000);
        let marks = [([1000, 2000, 300], 1), ([1500, 2000, 300], 0x1002), ([100, 100, 0], 0x4003)];
        Arc::make_mut(&mut units[0].ways).set_marks(&marks);
        let around = around(&units);
        let mut planner = Planner::default();
        planner.step(&around, [0, 2000, 0]);
        let taken: Vec<_> = planner.nodes.iter().filter(|node| node.kind == Kind::Mark).map(|node| (node.at, node.surface)).collect();
        assert_eq!(taken, [([1000, 2000, 10], Surface::Floor), ([100, 100, 0], Surface::Water)]);
        planner.centre = [0; 3];
        (0..2).for_each(|_| planner.take_marks(&around, [0, 13_000, 0]));
        assert!(planner.nodes.iter().all(|node| node.kind != Kind::Mark));
    }

    #[test]
    fn water_goes_as_far_as_the_sphere_of_its_unit() {
        let mut units = room(1000);
        units[0].water = Some(500);
        units[0].ways = Arc::new(Ways::clone(&units[0].ways).within(Some(([0; 3], 2500))));
        let around = around(&units);
        let on = |at: Place| around.rests(at).map(|(_, surface, _)| surface);
        assert_eq!([on([0, 2000, 10]), on([0, 3000, 10]), on([0, 2000, 510])], [Some(Surface::Water), Some(Surface::Floor), Some(Surface::Floor)]);
    }

    #[test]
    fn someone_in_the_water_is_not_walked_to() {
        let mut units = room(1000);
        units[0].water = Some(500);
        let (mut planner, mut path, around) = (Planner::default(), Path::default(), around(&units));
        let mut leads = Vec::new();
        for _ in 0..110 {
            path.follow(&mut planner, &around, [3000, 2000, 600], [3000, -2000, 100]);
            planner.step(&around, [3000, -2000, 100]);
            leads.push(path.lead);
        }
        assert!(leads.contains(&Lead::None) && !leads.iter().any(|lead| matches!(lead, Lead::Goes(_))));
    }

    #[test]
    fn a_path_goes_along_into_another_unit() {
        let (from, target) = ([-2000, 1500, 0], [-2000, -1500, 0]);
        let shift = [100, -50, 0];
        let mut path = Path { places: vec![(from, Surface::Floor, Mark::New), (target, Surface::Floor, Mark::New)], lead: Lead::Goes(target), ..Path::default() };
        path.travels(shift);
        assert_eq!((path.places[1].0, path.lead), (more(target, shift), Lead::Goes(more(target, shift))));
    }
}
