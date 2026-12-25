//! Objects that move along a path (`docs/notes/object-paths.md`).

use std::sync::Arc;

use crate::engine::collision::CollisionMesh;
use crate::engine::realm::Plane;
use crate::object_path::{FRAME, ObjectPath};
use crate::pose;

/// What the object's header says about moving: stand still until told to, stop
/// for good at the end, stop at the end.
const WAITS: u32 = 0x0100_0800;
const ENDS: u32 = 0x1000_2000;
const STOPS: u32 = 0x0100_1000;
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
    pub shape: Shape,
    time: i64,
    playing: bool,
    backwards: bool,
    over: bool,
    repeats: u8,
    target: Option<i64>,
    between: Option<[i64; 2]>,
}

/// The triangles of `shape` at a place, turned.
pub fn solid(shape: &Shape, at: [i32; 3], rotation: [i16; 3]) -> CollisionMesh {
    let mut points: Vec<[f32; 3]> = shape.iter().flatten().map(|point| point.map(|axis| axis as f32)).collect();
    pose::turn_placed(points.iter_mut(), rotation);
    let points: Vec<[i32; 3]> = points.iter().map(|point| [0, 1, 2].map(|axis| point[axis].round() as i32 + at[axis])).collect();
    let faces: Vec<[u32; 3]> = (0..shape.len() as u32).map(|face| [3 * face, 3 * face + 1, 3 * face + 2]).collect();
    CollisionMesh::from_room_triangles(&points, &faces)
}

impl Mover {
    pub fn new(path: Arc<ObjectPath>, header: u32, shape: Shape, home: [i32; 3], rotation: [i16; 3]) -> Self {
        let (playing, repeats) = (header & WAITS == 0, path.repeats);
        Self { path, home, rotation, header, shape, time: 0, playing, backwards: false, over: false, repeats, target: None, between: None }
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
        let own = if self.header & SPECTRAL != 0 { Plane::Spectral } else { Plane::Material };
        self.header & IN_BOTH != 0 || plane == own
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
        solid(&self.shape, at, rotation)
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
        self.over = self.header & ENDS != 0;
        if self.over || self.header & STOPS != 0 {
            self.playing = false;
        }
        if self.repeats & 4 == 0 {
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
}
