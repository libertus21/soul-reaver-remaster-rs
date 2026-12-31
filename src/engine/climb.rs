//! Raziel on a wall he can climb (`docs/notes/wall-climbing.md`).
//!
//! In the air, two lines ahead that both meet a climbable face take hold of
//! the wall. On it the stick picks a move up, down or to a side; each move
//! is a clip whose root motion carries him, and lines in his frame check that
//! the wall goes on that way.

use crate::engine::axis::{HORIZONTAL_A, HORIZONTAL_B, UP};
use crate::engine::collision::CollisionMesh;
use crate::engine::monster_fight::Play;
use crate::engine::perception;
use crate::level::TerrainGroup;

/// Ability bits (`Raziel.Abilities`): climbing walls and swimming.
pub const WALL_CRAWL: u32 = 0x2;
pub const SWIM: u32 = 0x10;
/// The abilities the game gives in the Lost Levels and the demo.
pub const LOOSE_ABILITIES: u32 = 0x1FF_FC7F;

/// The grab's two lines: this far ahead, at these heights over his root.
pub const GRAB_REACH: i32 = 256;
pub const GRAB_HEIGHTS: [i32; 2] = [544, 400];
/// The lines on the wall: this far ahead, the one above at [`ABOVE`], the
/// two of a side move [`SIDE`] to that side at [`SIDE_HEIGHTS`], and the one
/// below at [`BELOW`] under his root.
pub const WALL_REACH: i32 = 320;
pub const ABOVE: i32 = 160;
pub const SIDE: i32 = 128;
pub const SIDE_HEIGHTS: [i32; 2] = [192, 0];
pub const BELOW: i32 = 320;
/// On a wall the original has his root this much higher, and his body where it was. The
/// lines on the wall go from there; the ones that take hold of it do not.
pub const RAISED: i32 = 318;
/// It holds him this far off the wall that a line from this far behind him to this far
/// ahead meets.
pub const OFF_WALL: i32 = 186;
const BEHIND: i32 = 64;
const FOLLOW_REACH: i32 = 448;
/// The top of a wall: looked for this far into it, and at most this far over the line.
const TOP_INTO: i32 = 32;
const TOP_OVER: i32 = 64;
/// Letting go plays clip 35, once, without a blend.
pub const DROP_CLIP: usize = 35;

/// The moves on a wall, in the order of `PlayerMoves::climbs.moves`.
pub const UP_WAY: usize = 0;
pub const DOWN_WAY: usize = 1;
/// To his left (his `+x`), then to his right.
pub const LEFT_WAY: usize = 2;
pub const RIGHT_WAY: usize = 3;

/// What a line meets first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    Nothing,
    Plain,
    /// A climbable face, with its normal.
    Climbable([i64; 3]),
}

/// Where Raziel is on a wall; each part plays its clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Climb {
    Grab(Play),
    Hold(Play),
    Move { way: usize, play: Play },
    Stop(Play),
}

impl Climb {
    pub fn play(&self) -> &Play {
        match self {
            Self::Grab(play) | Self::Hold(play) | Self::Stop(play) | Self::Move { play, .. } => play,
        }
    }
}

/// The faces around him, of the level and of the levels next to it.
#[derive(Clone, Copy)]
pub struct Walls<'a> {
    pub solid: [&'a CollisionMesh; 2],
    pub climbable: [&'a CollisionMesh; 2],
}

fn first(meshes: [&CollisionMesh; 2], from: [i32; 3], to: [i32; 3]) -> Option<(f64, [i64; 3])> {
    meshes.into_iter().filter_map(|mesh| mesh.line_face(from, to)).min_by(|one, other| one.0.total_cmp(&other.0))
}

/// The face a line from `from` to `to` meets first, and whether it is one
/// Raziel can climb.
pub fn touch(walls: Walls, from: [i32; 3], to: [i32; 3]) -> Touch {
    let Some((nearest, _)) = first(walls.solid, from, to) else {
        return Touch::Nothing;
    };
    match first(walls.climbable, from, to) {
        Some((at, normal)) if at <= nearest + 1e-9 => Touch::Climbable(normal),
        _ => Touch::Plain,
    }
}

/// A point of his frame (`+x` his left, `-y` ahead, `+z` up) in the world.
pub fn point(at: [i32; 3], facing: i64, local: [i32; 3]) -> [i32; 3] {
    let turned = perception::turned(local, facing + 0x400);
    let mut world = at;
    world[HORIZONTAL_A] += (turned[0] as f64 / 4096.0).round() as i32;
    world[HORIZONTAL_B] += (turned[1] as f64 / 4096.0).round() as i32;
    world[UP] += local[2];
    world
}

/// The line `reach` ahead from a point of his frame.
fn ahead(at: [i32; 3], facing: i64, local: [i32; 3], reach: i32) -> ([i32; 3], [i32; 3]) {
    (point(at, facing, local), point(at, facing, [local[0], local[1] - reach, local[2]]))
}

/// A face this steep is a wall: its normal's up part is under half its length.
fn steep(normal: [i64; 3]) -> bool {
    let length = (normal.iter().map(|part| (*part as f64).powi(2)).sum::<f64>()).sqrt();
    (normal[UP] as f64).abs() * 2.0 < length
}

/// Both lines of a side move, `side` to one side, meet climbable faces.
pub fn side_clear(walls: Walls, at: [i32; 3], facing: i64, side: i32) -> bool {
    SIDE_HEIGHTS.iter().all(|&height| {
        let (from, to) = ahead(at, facing, [side, 0, height], WALL_REACH);
        matches!(touch(walls, from, to), Touch::Climbable(_))
    })
}

/// Whether the wall goes on the way of a move: checked when it starts
/// (`starting`) and on every tick of it. `Err(())` going down means ground
/// under him: he steps off the wall.
pub fn goes_on(
    walls: Walls,
    at: [i32; 3],
    facing: i64,
    way: usize,
    starting: bool,
) -> Result<bool, ()> {
    let at = raised(at);
    let line = |local, reach| {
        let (from, to) = ahead(at, facing, local, reach);
        touch(walls, from, to)
    };
    Ok(match way {
        UP_WAY => matches!(line([0, 0, ABOVE], WALL_REACH), Touch::Climbable(_)),
        DOWN_WAY => {
            if !starting && first(walls.solid, at, point(at, facing, [0, 0, -BELOW])).is_some() {
                return Err(());
            }
            match line([0, 0, -BELOW], WALL_REACH) {
                Touch::Climbable(_) => true,
                Touch::Nothing => starting,
                Touch::Plain => false,
            }
        }
        LEFT_WAY => side_clear(walls, at, facing, SIDE),
        _ => side_clear(walls, at, facing, -SIDE),
    })
}

/// His root on a wall, for his feet at `at`.
fn raised(at: [i32; 3]) -> [i32; 3] {
    [at[0], at[1], at[2] + RAISED]
}

/// Where a wall holds him, [`OFF_WALL`] out from it, for his feet at `at`.
pub fn follow(walls: Walls, at: [i32; 3], facing: i64) -> [i32; 3] {
    let root = raised(at);
    let (from, to) = (point(root, facing, [0, BEHIND, 0]), point(root, facing, [0, -FOLLOW_REACH, 0]));
    let Some((part, _)) = first(walls.solid, from, to) else { return at };
    let off = (part * f64::from(BEHIND + FOLLOW_REACH)).round() as i32 - BEHIND;
    point(at, facing, [0, OFF_WALL - off, 0])
}

/// Whether he has come to the top of the wall, from where he hangs on: the line
/// at [`ABOVE`] still meets it, its top is less than [`TOP_OVER`] over that, and
/// nothing is in the way there.
pub fn at_top(walls: Walls, at: [i32; 3], facing: i64) -> bool {
    let root = raised(at);
    let (from, to) = (point(root, facing, [0, BEHIND, ABOVE]), point(root, facing, [0, -(FOLLOW_REACH + OFF_WALL / 2), ABOVE]));
    let Some((part, _)) = first(walls.solid, from, to) else { return false };
    let hit = [0, 1, 2].map(|axis| from[axis] + (f64::from(to[axis] - from[axis]) * part).round() as i32);
    let inside = point(hit, facing, [0, -TOP_INTO, 0]);
    let over = point(inside, facing, [0, 0, TOP_OVER]);
    first(walls.solid, over, inside).is_some() && first(walls.solid, point(root, facing, [0, 0, TOP_OVER]), over).is_none()
}

/// The facing that holds a wall ahead of Raziel at `at`, or `None`: both
/// grab lines meet climbable faces, the lower one steep, and both side moves
/// are free.
pub fn grab(walls: Walls, at: [i32; 3], facing: i64) -> Option<i64> {
    let mut normal = None;
    for height in GRAB_HEIGHTS {
        let (from, to) = ahead(at, facing, [0, 0, height], GRAB_REACH);
        let Touch::Climbable(face) = touch(walls, from, to) else {
            return None;
        };
        normal = Some(face);
    }
    let normal = normal.filter(|&normal| steep(normal))?;
    if !side_clear(walls, at, facing, SIDE) || !side_clear(walls, at, facing, -SIDE) {
        return None;
    }
    // He faces into the wall: against the normal's side that looks at him.
    let toward = perception::turned([0, -1, 0], facing + 0x400);
    let sign = if normal[HORIZONTAL_A] * toward[0] + normal[HORIZONTAL_B] * toward[1] > 0 { 1.0 } else { -1.0 };
    let yaw = crate::pose::binary_yaw_from_direction(sign * normal[HORIZONTAL_A] as f32, sign * normal[HORIZONTAL_B] as f32)?;
    Some((yaw.round() as i64) & 0xfff)
}

/// The ledge lines: open at [`GRAB_HEIGHTS`]`[0]` ahead and above him up to
/// [`CLEAR_ABOVE`], a wall at [`GRAB_HEIGHTS`]`[1]`, and a level top found
/// [`INTO_WALL`] past its face, coming down [`TOP_SPAN`].
pub const CLEAR_ABOVE: [i32; 2] = [144, 672];
pub const INTO_WALL: i32 = 16;
pub const TOP_SPAN: i32 = 144;
/// A ledge's top is level: its normal's up part over `0xB50` of `0x1000`.
const LEVEL_TOP: f64 = 0xB50 as f64 / 4096.0;
/// Hanging, his root is this far from the wall and this far under the top.
pub const HANG_OUT: i32 = 196;
pub const HANG_DOWN: i32 = 498;

/// A ledge he hangs from: where his root goes and the facing into the wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ledge {
    pub at: [i32; 3],
    pub facing: i64,
    /// Which of the meshes its top belongs to.
    pub of: usize,
}

/// The ledge ahead of Raziel at `at`, or `None` (`docs/notes/ledges.md`).
/// `meshes` are the level, the blocks near him and the levels around, each with
/// what to add to its coordinates to get his.
pub fn ledge(meshes: &[(&CollisionMesh, [i32; 3])], at: [i32; 3], facing: i64) -> Option<Ledge> {
    let line_face = |from: [i32; 3], to: [i32; 3]| {
        let seen = meshes.iter().enumerate().filter_map(|(of, (mesh, shift))| {
            let there = |point: [i32; 3]| std::array::from_fn(|axis| point[axis] - shift[axis]);
            let (part, normal, flags) = mesh.line_face_flags(there(from), there(to))?;
            Some((part, normal, flags & TerrainGroup::NO_HOLD == 0, of))
        });
        seen.min_by(|one, other| one.0.total_cmp(&other.0))
    };
    let (from, to) = ahead(at, facing, [0, 0, GRAB_HEIGHTS[0]], GRAB_REACH);
    if line_face(from, to).is_some() {
        return None;
    }
    if line_face(point(at, facing, [0, 0, CLEAR_ABOVE[0]]), point(at, facing, [0, 0, CLEAR_ABOVE[1]])).is_some() {
        return None;
    }
    let (from, to) = ahead(at, facing, [0, 0, GRAB_HEIGHTS[1]], GRAB_REACH);
    let (part, normal, holds, _) = line_face(from, to)?;
    let hit = [0, 1, 2].map(|axis| from[axis] + (f64::from(to[axis] - from[axis]) * part).round() as i32);
    // The normal's side that looks at him, flattened.
    let toward = perception::turned([0, -1, 0], facing + 0x400);
    let sign = if normal[HORIZONTAL_A] * toward[0] + normal[HORIZONTAL_B] * toward[1] > 0 { 1.0 } else { -1.0 };
    // A wall that leans over him will do, however much it leans.
    let leans_over = sign * normal[UP] as f64 > 0.0;
    if !holds || !(steep(normal) || leans_over) {
        return None;
    }
    let flat = [sign * normal[HORIZONTAL_A] as f64, sign * normal[HORIZONTAL_B] as f64];
    let length = flat[0].hypot(flat[1]);
    let inward = [flat[0] / length, flat[1] / length];
    // Into the wall the way he faces, whichever way the wall does.
    let inside = point(hit, facing, [0, -INTO_WALL, 0]);
    let top_from = point(inside, facing, [0, 0, TOP_SPAN]);
    let (down, top_normal, holds, of) = line_face(top_from, inside)?;
    if !holds {
        return None;
    }
    let top_length = (top_normal.iter().map(|part| (*part as f64).powi(2)).sum::<f64>()).sqrt();
    if (top_normal[UP] as f64).abs() <= LEVEL_TOP * top_length {
        return None;
    }
    let top = top_from[UP] - (f64::from(TOP_SPAN) * down).round() as i32;
    // His root: out from the wall's plane by `HANG_OUT`, `HANG_DOWN` under
    // the top. The plane goes through the hit.
    let offset = f64::from(at[HORIZONTAL_A] - hit[HORIZONTAL_A]) * inward[0] + f64::from(at[HORIZONTAL_B] - hit[HORIZONTAL_B]) * inward[1];
    let mut hang = at;
    hang[HORIZONTAL_A] -= (inward[0] * (offset + f64::from(HANG_OUT))).round() as i32;
    hang[HORIZONTAL_B] -= (inward[1] * (offset + f64::from(HANG_OUT))).round() as i32;
    hang[UP] = top - HANG_DOWN;
    let yaw = crate::pose::binary_yaw_from_direction(inward[0] as f32, inward[1] as f32)?;
    Some(Ledge { at: hang, facing: (yaw.round() as i64) & 0xfff, of })
}

/// Raziel at a ledge: taking hold, hanging, or pulling himself up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hang {
    Grab(Play),
    Hold(Play),
    Pull(Play),
}

impl Hang {
    pub fn play(&self) -> &Play {
        match self {
            Self::Grab(play) | Self::Hold(play) | Self::Pull(play) => play,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A climbable wall across `y = -300`, from `x = -1000` to `1000`, and up
    /// from `0` to `top`, with ground at `0`.
    pub fn wall(top: i32) -> (CollisionMesh, CollisionMesh) {
        let vertices = vec![
            [-1000, -300, 0],
            [1000, -300, 0],
            [1000, -300, top],
            [-1000, -300, top],
            [-3000, -3000, 0],
            [3000, -3000, 0],
            [3000, 3000, 0],
            [-3000, 3000, 0],
        ];
        let wall = [[0u32, 1, 2], [0, 2, 3]];
        let ground = [[4u32, 5, 6], [4, 6, 7]];
        let all: Vec<_> = wall.iter().chain(&ground).copied().collect();
        (CollisionMesh::from_room_triangles(&vertices, &all), CollisionMesh::from_room_triangles(&vertices, &wall))
    }

    static NONE: std::sync::LazyLock<CollisionMesh> = std::sync::LazyLock::new(CollisionMesh::default);

    fn walls<'a>(world: &'a CollisionMesh, climbable: &'a CollisionMesh) -> Walls<'a> {
        Walls { solid: [world, &NONE], climbable: [climbable, &NONE] }
    }

    /// Facing `-y`: binary angle `3072`.
    const TO_WALL: i64 = 3072;

    #[test]
    fn a_climbable_wall_ahead_is_taken_hold_of_facing_it() {
        let (world, climbable) = wall(3000);
        assert_eq!(point([0; 3], TO_WALL, [0, -100, 50]), [0, -100, 50]);
        assert_eq!(grab(walls(&world, &climbable), [0, -100, 600], TO_WALL - 300), Some(TO_WALL));
        assert_eq!(grab(walls(&world, &climbable), [0, -100, 600], 1024), None, "facing away");
        assert_eq!(grab(walls(&world, &climbable), [0, -100, 2800], TO_WALL), None, "over its top");
        assert_eq!(grab(walls(&world, &climbable), [0, 200, 600], TO_WALL), None, "out of reach");
        let plain = CollisionMesh::default();
        assert_eq!(grab(walls(&world, &plain), [0, -100, 600], TO_WALL), None, "not climbable");
    }

    /// A block whose face is across `y = -300` and whose top is at `top`.
    fn block(top: i32) -> CollisionMesh {
        let vertices = vec![
            [-1000, -300, 0], [1000, -300, 0], [1000, -300, top], [-1000, -300, top],
            [-1000, -2000, top], [1000, -2000, top],
        ];
        CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [3, 2, 5], [3, 5, 4]])
    }

    #[test]
    fn a_ledge_ahead_between_the_two_heights_is_hung_from() {
        let world = block(1000);
        // His root 520 under the top: the wall at 400 up, open at 544.
        let hang = ledge(&[(&world, [0; 3])], [30, -100, 480], TO_WALL - 200).expect("a ledge");
        assert_eq!(hang.facing, TO_WALL);
        assert_eq!(hang.at, [30, -300 + HANG_OUT, 1000 - HANG_DOWN]);
        assert_eq!(ledge(&[(&world, [0; 3])], [0, -100, 300], TO_WALL), None, "the top is too high");
        assert_eq!(ledge(&[(&world, [0; 3])], [0, -100, 700], TO_WALL), None, "too low: open at 400");
        assert_eq!(ledge(&[(&world, [0; 3])], [0, 300, 480], TO_WALL), None, "out of reach");
        assert_eq!(ledge(&[(&world, [0; 3])], [0, -100, 480], 1024), None, "facing away");
    }

    #[test]
    fn a_face_that_is_marked_is_not_taken_hold_of() {
        let vertices = [
            [-1000, -300, 0], [1000, -300, 0], [1000, -300, 1000], [-1000, -300, 1000],
            [-1000, -2000, 1000], [1000, -2000, 1000],
        ];
        let faces = [[0, 1, 2], [0, 2, 3], [3, 2, 5], [3, 5, 4]];
        let holds = |wall: u16, top: u16| {
            let mesh = CollisionMesh::of_room(&vertices, &faces, &[wall, wall, top, top]);
            ledge(&[(&CollisionMesh::default(), [0; 3]), (&mesh, [0; 3])], [30, -100, 480], TO_WALL).map(|ledge| ledge.of)
        };
        assert_eq!(holds(TerrainGroup::WATER, 0), Some(1), "another mark, and whose top it is");
        assert_eq!((holds(TerrainGroup::NO_HOLD, 0), holds(0, TerrainGroup::NO_HOLD)), (None, None));
    }

    #[test]
    fn a_wall_that_leans_over_him_has_a_ledge_and_a_slope_has_none() {
        // The foot of the wall is that much nearer than its top, which is across y = -300.
        let leaning = |foot: i32, he: i32| {
            let vertices = [
                [-1000, -300 + foot, 500], [1000, -300 + foot, 500], [1000, -300, 1000], [-1000, -300, 1000],
                [-1000, -2000, 1000], [1000, -2000, 1000],
            ];
            let mesh = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [3, 2, 5], [3, 5, 4]]);
            ledge(&[(&mesh, [0; 3])], [0, he, 480], TO_WALL).is_some()
        };
        assert!(leaning(0, -200));
        assert!(leaning(-600, -200), "over him");
        assert!(!leaning(600, 0), "a slope up");
    }

    #[test]
    fn at_the_top_of_a_wall_with_a_floor_behind_it_he_can_hang() {
        let (block, bare) = (block(3000), wall(3000).0);
        let there = |world: &CollisionMesh, up: i32| at_top(walls(world, world), [0, -114, up], TO_WALL);
        // The line at 478 over his feet, and the top up to 64 over it.
        assert_eq!([2400, 2490, 2500, 2530].map(|up| there(&block, up)), [false, true, true, false]);
        assert!(!there(&bare, 2500), "nothing to stand on behind it");
        assert_eq!(follow(walls(&bare, &bare), [0, -60, 1000], TO_WALL), [0, -114, 1000], "its distance");
        assert_eq!(follow(walls(&bare, &bare), [0, -60, 2900], TO_WALL), [0, -60, 2900], "no wall there");
    }

    #[test]
    fn the_wall_goes_on_up_down_and_to_the_sides_while_it_is_there() {
        let (world, climbable) = wall(3000);
        let on = |at, way| goes_on(walls(&world, &climbable), at, TO_WALL, way, false);
        assert_eq!(on([0, 0, 1000], UP_WAY), Ok(true));
        assert_eq!(on([0, 0, 2600], UP_WAY), Ok(false), "the top");
        assert_eq!(on([0, 0, 1000], DOWN_WAY), Ok(true));
        assert_eq!(on([0, 0, 1], DOWN_WAY), Err(()), "the ground");
        assert_eq!(on([0, 0, 1000], LEFT_WAY), Ok(true));
        assert_eq!(on([950, 0, 1000], RIGHT_WAY), Ok(true), "his right is -x facing -y");
        assert_eq!(on([950, 0, 1000], LEFT_WAY), Ok(false), "the edge");
    }
}
