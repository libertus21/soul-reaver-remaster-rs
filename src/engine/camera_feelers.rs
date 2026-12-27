//! What the camera feels between Raziel and itself: four lines beside, over
//! and under its own line of view (`docs/notes/follow-camera.md` §4).

use crate::engine::collision::CollisionMesh;
use crate::engine::player_physics::angle_diff;

type Point = [f64; 3];

/// The lines to its right, to its left, over it and under it, as bits.
pub const RIGHT: u8 = 1;
pub const LEFT: u8 = 2;
pub const OVER: u8 = 4;
pub const UNDER: u8 = 8;
pub const SIDES: u8 = RIGHT | LEFT;
pub const ALL: u8 = 15;

/// It stays this far from what a line meets, and this near at the closest.
const ROOM: f64 = 100.0;
const NEAREST: f64 = 220.0;
/// How far the lines are from the line of view, at him and at the eye.
const AT_HIM: f64 = 32.0;
const BESIDE: f64 = 290.0;
const ABOVE: f64 = 180.0;

/// What the lines have met.
#[derive(Debug, Clone, PartialEq)]
pub struct Felt {
    /// How many lines meet something, and which of them are in the way.
    pub met: usize,
    pub lines: u8,
    /// The line with the least room, and how much that is.
    pub worst: Option<usize>,
    pub room: i32,
    /// The room along each line; one that was not tried keeps what it had.
    pub rooms: [i32; 4],
    /// How far he moves to its right.
    pub across: i32,
    starts: [Point; 4],
    ends: [Point; 4],
    faces: [Option<[[i32; 3]; 3]>; 4],
    up: Point,
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn less(a: Point, b: Point) -> Point {
    [0, 1, 2].map(|axis| a[axis] - b[axis])
}

fn angle(way: Point) -> i64 {
    (way[1].atan2(way[0]) * 4096.0 / std::f64::consts::TAU).round() as i64 & 0xfff
}

/// How far the two side lines lean out, at him and at the eye, `[right, left]`.
/// The side he goes to, or that the camera turns to, is felt farther out.
fn spread(across: i32, turning: i32) -> [[f64; 2]; 2] {
    let turning = match turning {
        turning if turning < 0 && across < 1 => (turning - across).min(0),
        turning if turning > 0 && across > 0 => (turning - across).max(0),
        turning => turning,
    };
    let beside = f64::from(turning.abs() * 5);
    let near = f64::from(across.abs());
    let ahead = [AT_HIM + near, BESIDE + near * 5.0 + f64::from(across.abs() / 2)];
    let after = [AT_HIM + near * 2.0, BESIDE];
    let mut sides = if across > 0 { [ahead, after] } else if across < 0 { [after, ahead] } else { [after, after] };
    if turning > 0 {
        sides[0][1] += beside;
    } else if turning < 0 {
        sides[1][1] += beside;
    }
    sides
}

/// Try the lines from `from`, the point it looks at, to the `eye`. He moves by
/// `moved`; `turning` is how far out it feels to the side it turns to.
pub fn feel(from: [i32; 3], eye: [i32; 3], lines: u8, moved: [i32; 3], turning: Option<i32>, rooms: [i32; 4], walls: &[&CollisionMesh]) -> Felt {
    let (start, end) = (from.map(f64::from), eye.map(f64::from));
    let way = less(start, end);
    let (flat, long) = (way[0].hypot(way[1]), dot(way, way).sqrt().max(1.0));
    let along = way.map(|part| part / long);
    let level = if flat > 0.0 { [way[0] / flat, way[1] / flat] } else { [0.0, 1.0] };
    let right = [level[1], -level[0], 0.0];
    let up = [-along[2] * level[0], -along[2] * level[1], flat / long];
    // Under water he does not lean them.
    let across = turning.map_or(0, |_| dot(moved.map(f64::from), right).floor() as i32);
    let [to_right, to_left] = spread(across, turning.unwrap_or(0));
    let sides = [(right, to_right), (right.map(|part| -part), to_left), (up, [AT_HIM, ABOVE]), (up.map(|part| -part), [AT_HIM, ABOVE])];
    let at = |point: Point, off: Point, far: f64| [0, 1, 2].map(|axis| (point[axis] + off[axis] * far).round());
    let mut felt = Felt {
        met: 0,
        lines: 0,
        worst: None,
        room: long as i32,
        rooms,
        across,
        starts: sides.map(|(off, [near, _])| at(start, off, near)),
        ends: sides.map(|(off, [_, far])| at(end, off, far)),
        faces: [None; 4],
        up,
    };
    for line in (0..4).filter(|line| lines & 1 << line != 0) {
        let (from, to) = (felt.starts[line], felt.ends[line]);
        let ends = [from, to].map(|point| point.map(|part| part as i32));
        let hit = walls.iter().find_map(|walls| walls.line_meets(ends[0], ends[1], SIDES & 1 << line != 0));
        let length = dot(less(from, to), along);
        felt.rooms[line] = length as i32;
        let Some((part, face, back)) = hit else { continue };
        felt.met += 1;
        felt.rooms[line] = (length * part) as i32;
        // The back of a face right beside him is not in the way.
        if back && felt.rooms[line] < ROOM as i32 {
            continue;
        }
        felt.rooms[line] = (length * part - ROOM).max(NEAREST) as i32;
        felt.lines |= 1 << line;
        felt.faces[line] = Some(face);
        if felt.worst.is_none() || felt.rooms[line] < felt.room {
            (felt.worst, felt.room) = (Some(line), felt.rooms[line]);
        }
    }
    felt
}

impl Felt {
    /// How far to turn so that this side line gets past the edge of what it
    /// meets, once he has moved on by `moved`.
    pub fn way_round(&self, line: usize, moved: [i32; 3]) -> i64 {
        let Some(face) = self.faces[line] else { return 0 };
        let from = [0, 1, 2].map(|axis| self.starts[line][axis] + f64::from(moved[axis]));
        let now = angle(less(self.ends[line], self.starts[line]));
        let corners = face.map(|corner| corner.map(f64::from));
        let turns = (0..3).filter_map(|side| {
            let (one, other) = (corners[side], corners[(side + 1) % 3]);
            let along = less(other, one);
            let part = dot(less(from, one), self.up) / dot(along, self.up);
            let there = [0, 1, 2].map(|axis| one[axis] + along[axis] * part);
            (0.0..=1.0).contains(&part).then(|| angle_diff(now, angle(less(there, from))))
        });
        let farthest = if 1 << line == LEFT { turns.max() } else { turns.min() };
        farthest.filter(|turn| if 1 << line == LEFT { *turn <= 0x400 } else { *turn >= -0x400 }).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(corners: [[i32; 3]; 4]) -> CollisionMesh {
        CollisionMesh::from_room_triangles(&corners, &[[0, 1, 2], [0, 2, 3]])
    }

    fn tried(walls: &CollisionMesh) -> Felt {
        feel([0; 3], [0, -1600, 0], ALL, [0; 3], Some(0), [0; 4], &[walls])
    }

    #[test]
    fn it_feels_a_wall_with_every_line_and_a_post_with_one() {
        let felt = tried(&wall([[-900, -1000, -900], [-900, -1000, 900], [900, -1000, 900], [900, -1000, -900]]));
        let other = tried(&wall([[900, -1000, -900], [900, -1000, 900], [-900, -1000, 900], [-900, -1000, -900]]));
        // Over and under it only the front of a face counts.
        let mut lines = [felt.lines, other.lines];
        lines.sort_unstable();
        assert_eq!(lines, [SIDES, ALL]);
        assert_eq!((felt.room, felt.rooms[0], felt.rooms[1]), (900, 900, 900));
        let post = tried(&wall([[100, -1000, -900], [100, -1000, 900], [300, -1000, 900], [300, -1000, -900]]));
        assert_eq!((post.met, post.lines, post.worst, post.room), (1, RIGHT, Some(0), 900));
        assert_eq!(post.rooms[1], 1600);
        // Its near edge is to the left of the line: it turns less than none.
        assert!((-130..-30).contains(&post.way_round(0, [0; 3])), "{}", post.way_round(0, [0; 3]));
        assert_eq!(post.way_round(1, [0; 3]), 0);
    }

    #[test]
    fn it_never_comes_nearer_than_that_and_leaves_what_is_right_beside_him() {
        let at = |y: i32| [[-900, y, -900], [-900, y, 900], [900, y, 900], [900, y, -900]];
        let near = [tried(&wall(at(-50))), tried(&wall({ let mut turned = at(-50); turned.reverse(); turned }))];
        let mut rooms = near.map(|felt| (felt.lines, felt.room));
        rooms.sort_unstable();
        assert_eq!(rooms, [(0, 1600), (ALL, 220)], "the back of it is not in the way");
    }

    #[test]
    fn the_side_he_goes_to_is_felt_farther_out() {
        assert_eq!(spread(0, 0), [[32.0, 290.0]; 2]);
        assert_eq!(spread(10, 0), [[42.0, 345.0], [52.0, 290.0]]);
        assert_eq!(spread(-10, 0), [[52.0, 290.0], [42.0, 345.0]]);
        assert_eq!(spread(0, 0x48), [[32.0, 650.0], [32.0, 290.0]]);
        assert_eq!(spread(-10, -0x48)[1], [42.0, 655.0]);
    }
}
