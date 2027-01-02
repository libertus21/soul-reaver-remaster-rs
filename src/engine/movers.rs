//! Objects that move along a path (`docs/notes/object-paths.md`).

use std::sync::Arc;

use crate::engine::collision::CollisionMesh;
use crate::engine::realm::{Plane, Realm};
use crate::object_path::{FRAME, ObjectPath};
use crate::pose;

/// What the object's header says about moving: stand still until told to, stop
/// for good at the end, be gone at the end, stop at the end, and then be where
/// it starts. The last one counts with [`RESTS`] only.
const WAITS: u32 = 0x0100_0800;
const ENDS: u32 = 0x1000_0000;
const LEAVES: u32 = 0x2000;
const STOPS: u32 = 0x0100_1000;
const RESTS: u32 = 0x1000;
const RETURNS: u32 = 0x80_0000;
/// Who stands on it goes with it.
const TAKES_ALONG: u32 = 0x400;
/// The flag of its model that has it slow down with its realm.
const FADES: u32 = 0x0200_0000;
/// It belongs to the spectral realm; it is in both.
const SPECTRAL: u32 = 8;
const IN_BOTH: u32 = 0x8_0000;
/// The path's bits that start it again at its end.
const STARTS_AGAIN: u8 = 6;

/// The triangles an object is solid with, around its own origin.
pub type Shape = Arc<[[[i32; 3]; 3]]>;

/// What a script asks of an object's path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathOrder {
    Play(bool),
    /// Be at this frame and stay.
    Frame(i64),
    /// Go to this frame, the short way or over the end in one direction.
    GoTo(i64, Round),
    /// 1 back and forth, anything else from the start again.
    Repeat(i32),
    Backwards(bool),
    /// Stay between two frames, or not any more.
    Between(Option<[i64; 2]>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Round {
    No,
    Forwards,
    Backwards,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mover {
    path: Arc<ObjectPath>,
    /// Where its record places it and turned how.
    home: [i32; 3],
    rotation: [i16; 3],
    header: u32,
    fades: bool,
    pub shape: Shape,
    time: i64,
    playing: bool,
    backwards: bool,
    over: bool,
    repeats: u8,
    target: Option<i64>,
    between: Option<[i64; 2]>,
}

/// How a thing went from one place and turn to another, and what goes with it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ride {
    from: [i32; 3],
    to: [i32; 3],
    turn: pose::Mat3,
}

impl Ride {
    pub fn new(from: ([i32; 3], [i16; 3]), to: ([i32; 3], [i16; 3])) -> Self {
        let (was, now) = (pose::placed_turn(from.1), pose::placed_turn(to.1));
        let back = [0, 1, 2].map(|row| [0, 1, 2].map(|column| was[column][row]));
        Self { from: from.0, to: to.0, turn: if from.1 == to.1 { pose::placed_turn([0; 3]) } else { pose::mat3_mul(now, back) } }
    }

    /// Where a point goes that goes with it.
    pub fn point(&self, point: [f32; 3]) -> [f32; 3] {
        let away = [0, 1, 2].map(|axis| point[axis] - self.from[axis] as f32);
        [0, 1, 2].map(|row| self.to[row] as f32 + (0..3).map(|axis| self.turn[row][axis] * away[axis]).sum::<f32>())
    }

    /// The same for a whole one.
    pub fn place(&self, point: [i32; 3]) -> [i32; 3] {
        self.point(point.map(|axis| axis as f32)).map(|axis| axis.round() as i32)
    }

    /// How far it turned about z.
    pub fn yaw(&self) -> i64 {
        (self.turn[1][0].atan2(self.turn[0][0]) * 4096.0 / std::f32::consts::TAU).round() as i64
    }
}

/// The corners of `shape` at a place, turned: three for each triangle.
fn corners(shape: &Shape, at: [i32; 3], rotation: [i16; 3]) -> Vec<[f32; 3]> {
    let mut points: Vec<[f32; 3]> = shape.iter().flatten().map(|point| point.map(|axis| axis as f32)).collect();
    pose::turn_placed(points.iter_mut(), rotation);
    points.iter_mut().for_each(|point| *point = [0, 1, 2].map(|axis| point[axis] + at[axis] as f32));
    points
}

/// How far the floor may be from the feet of who stands on it.
const UNDER_FEET: f32 = 64.0;

/// Where a point that stands on a shape goes when the shape moves, and how far
/// that turns it about z. Each is the shape, its place and its turn; what
/// belongs to one bone moves as one, so the triangle under the point tells.
pub fn carried(point: [f32; 3], from: (&Shape, [i32; 3], [i16; 3]), to: (&Shape, [i32; 3], [i16; 3])) -> Option<([f32; 3], i64)> {
    let less = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|axis| a[axis] - b[axis]);
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let unit = |a: [f32; 3]| (dot(a, a) > 0.0).then(|| a.map(|axis| axis / dot(a, a).sqrt()));
    // Along the first side, across it, and out of the face.
    let axes = |face: &[[f32; 3]]| {
        let along = unit(less(face[1], face[0]))?;
        let out = unit(cross(along, less(face[2], face[0])))?;
        Some([along, cross(out, along), out])
    };
    let (was, now) = (corners(from.0, from.1, from.2), corners(to.0, to.1, to.2));
    let gap = |face: &[[f32; 3]]| {
        let out = axes(face)?[2];
        let side = |a: usize, b: usize| (face[b][0] - face[a][0]) * (point[1] - face[a][1]) - (face[b][1] - face[a][1]) * (point[0] - face[a][0]);
        let sides = [side(0, 1), side(1, 2), side(2, 0)];
        let inside = sides.iter().all(|&side| side >= 0.0) || sides.iter().all(|&side| side <= 0.0);
        let gap = (dot(less(point, face[0]), out) / out[2]).abs();
        (inside && out[2].abs() > 0.01 && gap <= UNDER_FEET).then_some(gap)
    };
    let faces = was.chunks_exact(3).zip(now.chunks_exact(3));
    let (_, was, now) = faces.filter_map(|(was, now)| Some((gap(was)?, was, now))).min_by(|a, b| a.0.total_cmp(&b.0))?;
    let (before, after) = (axes(was)?, axes(now)?);
    let inside = before.map(|axis| dot(less(point, was[0]), axis));
    let at = [0, 1, 2].map(|row| now[0][row] + (0..3).map(|axis| after[axis][row] * inside[axis]).sum::<f32>());
    // Which way what pointed along x points now.
    let ahead = [0, 1].map(|row| (0..3).map(|axis| after[axis][row] * before[axis][0]).sum::<f32>());
    let turn = ahead[1].atan2(ahead[0]) * 4096.0 / std::f32::consts::TAU;
    Some((at, turn.round() as i64))
}

/// The triangles of `shape` at a place, turned.
pub fn solid(shape: &Shape, at: [i32; 3], rotation: [i16; 3]) -> CollisionMesh {
    let points: Vec<[i32; 3]> = corners(shape, at, rotation).iter().map(|point| point.map(|axis| axis.round() as i32)).collect();
    let faces: Vec<[u32; 3]> = (0..shape.len() as u32).map(|face| [3 * face, 3 * face + 1, 3 * face + 2]).collect();
    CollisionMesh::from_room_triangles(&points, &faces)
}

impl Mover {
    pub fn new(path: Arc<ObjectPath>, header: u32, shape: Shape, home: [i32; 3], rotation: [i16; 3]) -> Self {
        let (playing, repeats) = (header & WAITS == 0, path.repeats);
        Self { path, home, rotation, header, fades: false, shape, time: 0, playing, backwards: false, over: false, repeats, target: None, between: None }
    }

    /// With the flags of its model.
    pub fn with_model(mut self, flags: u32) -> Self {
        self.fades = flags & FADES != 0;
        self
    }

    /// Where on its path it is and what it does there, as numbers.
    pub fn note(&self) -> [i64; 8] {
        let [first, last] = self.between.unwrap_or([-1; 2]);
        let flags = [self.playing, self.backwards, self.over].map(i64::from);
        let target = self.target.unwrap_or(-1);
        [self.time, flags[0], flags[1], flags[2], self.repeats.into(), target, first, last]
    }

    pub fn recall(&mut self, [time, playing, backwards, over, repeats, target, first, last]: [i64; 8]) {
        self.time = time.clamp(0, self.frames() * FRAME);
        (self.playing, self.backwards, self.over) = (playing != 0, backwards != 0, over != 0);
        self.repeats = repeats as u8;
        self.target = (target >= 0).then_some(target);
        self.between = (first >= 0).then_some([first, last]);
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    /// While the world is in the other realm it stands still where it is.
    pub fn moves_in(&self, plane: Plane) -> bool {
        self.header & IN_BOTH != 0 || plane == self.own()
    }

    fn own(&self) -> Plane {
        if self.header & SPECTRAL != 0 { Plane::Spectral } else { Plane::Material }
    }

    /// How fast time goes for it, 4096 for the whole of it.
    pub fn pace(&self, realm: &Realm) -> i64 {
        if self.fades { realm.pace(self.own()) } else { i64::from(self.moves_in(realm.world_plane())) * 4096 }
    }

    /// Who stands on it goes where it goes. Others slide under his feet.
    pub fn takes_along(&self) -> bool {
        self.header & TAKES_ALONG != 0
    }

    /// It came to the end of its path and is no more.
    pub fn is_gone(&self) -> bool {
        self.over && self.header & LEAVES != 0
    }

    /// How big it is along each of its own axes, 4096 for one.
    pub fn stretch(&self) -> [i16; 3] {
        self.path.size(self.time).map_or([0x1000; 3], |size| size.map(|axis| axis.clamp(0, i16::MAX.into()) as i16))
    }

    pub fn backwards(&self) -> bool {
        self.backwards
    }

    pub fn frame(&self) -> i64 {
        self.time / FRAME
    }

    pub fn frames(&self) -> i64 {
        self.path.frames()
    }

    /// As a script reads it: 2 from the start again, 1 in any other case.
    pub fn repeats(&self) -> i32 {
        if self.repeats & 2 != 0 { 2 } else { i32::from(self.repeats & 5 != 0) }
    }

    /// Where the path has it, and how it is turned there.
    pub fn place(&self) -> ([i32; 3], [i16; 3]) {
        let turned = self.path.rotation(self.time).map_or(self.rotation, |turn| {
            pose::placed_angles(pose::mat3_mul(pose::placed_turn(self.rotation), turn))
        });
        (self.path.position(self.time).unwrap_or(self.home), turned)
    }

    /// Its triangles where it is.
    pub fn solid(&self, at: [i32; 3], rotation: [i16; 3]) -> CollisionMesh {
        let size = self.stretch();
        if size == [0x1000; 3] {
            return solid(&self.shape, at, rotation);
        }
        let big = |point: [i32; 3]| [0, 1, 2].map(|axis| (i64::from(point[axis]) * i64::from(size[axis]) >> 12) as i32);
        solid(&self.shape.iter().map(|face| face.map(big)).collect(), at, rotation)
    }

    /// Do what a script asks. True when that moves the object at once.
    pub fn obey(&mut self, order: PathOrder) -> bool {
        match order {
            PathOrder::Play(playing) => self.playing = playing,
            PathOrder::Frame(frame) => {
                self.playing = false;
                return self.seek(frame);
            }
            PathOrder::GoTo(frame, round) => {
                let (frame, now) = (frame.clamp(0, self.frames()), self.frame());
                if frame == now {
                    self.playing = false;
                    return self.seek(frame);
                }
                (self.playing, self.target) = (true, Some(frame));
                let around = round == if frame < now { Round::Forwards } else { Round::Backwards };
                if around {
                    self.repeats = 2;
                }
                self.backwards = (frame < now) != around;
            }
            PathOrder::Repeat(how) => self.repeats = match how {
                1 => 1,
                2 => 2,
                _ => 4,
            },
            PathOrder::Backwards(backwards) => self.backwards = backwards,
            PathOrder::Between(frames) => {
                self.between = frames.map(|[first, last]| [first.max(0), last.min(self.frames())]);
            }
        }
        false
    }

    fn seek(&mut self, frame: i64) -> bool {
        let before = self.time;
        self.time = frame.clamp(0, self.frames()) * FRAME;
        self.time != before
    }

    fn starts_again(&self) -> bool {
        self.repeats & STARTS_AGAIN != 0
    }

    /// Go on for `passed`. True when it moved.
    pub fn tick(&mut self, passed: i64) -> bool {
        if !self.playing || self.over {
            return false;
        }
        let (before, length) = (self.frame(), self.frames() * FRAME);
        let was = self.time;
        self.time += if self.backwards { -passed } else { passed };
        let mut at_end = if self.backwards { self.time < 0 } else { self.time > length };
        if at_end {
            self.time = match self.starts_again() && length > 0 {
                true => {
                    at_end = false;
                    self.time.rem_euclid(length)
                }
                false => self.time.clamp(0, length),
            };
        }
        let now = self.frame();
        if let Some(target) = self.target {
            let (low, high) = if self.backwards { (now, before) } else { (before, now) };
            let wrapped = low > high;
            let there = if wrapped { target <= high || target >= low } else { low <= target && target <= high };
            if there {
                (self.target, self.playing, at_end) = (None, false, false);
                self.seek(target);
            }
        }
        if let Some([first, last]) = self.between {
            let left = if self.backwards {
                first <= before && now <= first || last < now
            } else {
                before <= last && last <= now || now < first
            };
            if left {
                at_end = !self.starts_again();
                self.seek(if at_end == self.backwards { first } else { last });
            }
        }
        if at_end {
            self.end();
        }
        self.time != was
    }

    fn end(&mut self) {
        self.over = self.header & (ENDS | LEAVES) != 0;
        if self.over || self.header & STOPS != 0 {
            self.playing = false;
        }
        if self.header & RETURNS != 0 {
            if self.header & RESTS != 0 && !self.over {
                self.time = 0;
            }
        } else if self.repeats & 4 == 0 {
            self.backwards ^= true;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::object_path::tests::lift;

    /// A lift of 10 frames and 200 units, that waits unless `header` is 0.
    pub(crate) fn mover(header: u32, repeats: u8, shape: &[[[i32; 3]; 3]]) -> Mover {
        let (data, at) = lift(10, 200, [0, 0, 2896, 2896], repeats);
        Mover::new(Arc::new(ObjectPath::parse(&data, at).unwrap()), header, shape.into(), [7, 8, 100], [0, 0, 512])
    }

    fn run(mover: &mut Mover, ticks: u32) -> i64 {
        for _ in 0..ticks {
            mover.tick(FRAME / 2);
        }
        mover.frame()
    }

    #[test]
    fn a_door_waits_then_opens_once_and_closes_the_next_time() {
        let mut door = mover(0x0100_0000, 1, &[]);
        assert_eq!(run(&mut door, 10), 0);
        door.obey(PathOrder::Play(true));
        assert_eq!((run(&mut door, 10), door.playing()), (5, true));
        assert_eq!((run(&mut door, 30), door.playing()), (10, false));
        assert_eq!(door.place(), ([7, 8, 300], [0, 0, 1536]), "up, and a quarter turn on top of its own");
        door.obey(PathOrder::Play(true));
        assert_eq!((run(&mut door, 40), door.playing()), (0, false));
    }

    #[test]
    fn it_moves_in_its_own_realm() {
        let moves = |header| [Plane::Material, Plane::Spectral].map(|plane| mover(header, 1, &[]).moves_in(plane));
        assert_eq!(moves(0), [true, false]);
        assert_eq!(moves(SPECTRAL), [false, true]);
        assert_eq!(moves(IN_BOTH), [true, true]);
    }

    #[test]
    fn what_it_does_at_its_end() {
        let at_end = |header| {
            let mut mover = mover(header, 1, &[]);
            mover.obey(PathOrder::Play(true));
            run(&mut mover, 30);
            (mover.frame(), mover.playing(), mover.is_gone(), mover.backwards())
        };
        assert_eq!(at_end(0x1000), (10, false, false, true));
        assert_eq!(at_end(0x1000 | RETURNS), (0, false, false, false), "back where it starts");
        assert_eq!(at_end(LEAVES).2, true);
        assert_eq!(at_end(ENDS), (10, false, false, true));
    }

    #[test]
    fn one_that_fades_slows_down_with_its_realm() {
        let mut realm = Realm::default();
        let (plain, fades) = (mover(0, 1, &[]), mover(0, 1, &[]).with_model(FADES));
        assert_eq!([&plain, &fades].map(|mover| mover.pace(&realm)), [4096; 2]);
        realm.request_shift();
        let paces: Vec<_> = (0..200).map(|_| { realm.step(crate::engine::realm::TICK_TIME_MULT); [&plain, &fades].map(|mover| mover.pace(&realm)) }).collect();
        assert!(paces.iter().any(|pace| pace[0] == 4096 && pace[1] < 4096 && pace[1] > 0), "{paces:?}");
        assert!(paces.iter().any(|pace| *pace == [4096, 0]) && paces.last() == Some(&[0, 0]));
    }

    #[test]
    fn a_ride_takes_points_along_and_back() {
        let ride = Ride::new(([100, 0, 0], [0; 3]), ([100, 0, 50], [0, 0, 1024]));
        assert_eq!((ride.place([200, 0, 10]), ride.yaw()), ([100, 100, 60], 1024));
        let tips = Ride::new(([0; 3], [0; 3]), ([0; 3], [1024, 0, 0]));
        assert_eq!((tips.place([5, 100, 0]), tips.yaw()), ([5, 0, 100], 0));
    }

    #[test]
    fn a_script_sends_it_to_a_frame() {
        let mut lift = mover(0x0100_0000, 1, &[]);
        lift.obey(PathOrder::GoTo(7, Round::No));
        assert_eq!((run(&mut lift, 40), lift.playing()), (7, false));
        lift.obey(PathOrder::GoTo(2, Round::No));
        assert!(lift.backwards());
        assert_eq!(run(&mut lift, 40), 2);
        assert!(lift.obey(PathOrder::Frame(10)));
        assert_eq!(lift.place().0, [7, 8, 300]);
        // Over the end and from the start again.
        lift.obey(PathOrder::GoTo(3, Round::Forwards));
        assert!(!lift.backwards());
        assert_eq!((run(&mut lift, 5) < 3, run(&mut lift, 40)), (true, 3));
    }

    #[test]
    fn what_moves_by_itself_goes_back_and_forth_or_round() {
        let mut swings = mover(0, 1, &[]);
        assert_eq!(run(&mut swings, 16), 8);
        assert!(run(&mut swings, 12) < 10 && swings.backwards() && swings.playing());
        let mut turns = mover(0, 4, &[]);
        assert_eq!(run(&mut turns, 30), 5);
        assert!(!turns.backwards());
        turns.obey(PathOrder::Between(Some([4, 8])));
        let frames: Vec<i64> = (0..40).map(|_| run(&mut turns, 1)).collect();
        assert_eq!(frames.iter().min().zip(frames.iter().max()), Some((&4, &7)));
    }
    #[test]
    fn who_stands_on_a_bone_goes_and_turns_with_it() {
        let shape: Shape = vec![[[0, 0, 100], [400, 0, 100], [0, 400, 100]]].into();
        let from = (&shape, [1000, 0, 0], [0; 3]);
        let goes = |point, at, yaw| carried(point, from, (&shape, at, [0, 0, yaw])).map(|(at, turn)| (at.map(|axis| axis.round() as i32), turn));
        assert_eq!(goes([1100.0, 100.0, 100.0], [1000, 50, 30], 0), Some(([1100, 150, 130], 0)));
        assert_eq!(goes([1100.0, 50.0, 100.0], [1000, 0, 0], 1024), Some(([950, 100, 100], 1024)), "a quarter of a turn");
        assert_eq!(goes([1500.0, 100.0, 100.0], [1000, 0, 0], 0), None, "beside it");
        assert_eq!(goes([1100.0, 100.0, 300.0], [1000, 0, 0], 0), None, "over it");
    }
}
