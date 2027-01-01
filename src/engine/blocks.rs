//! The blocks Raziel pushes and pulls (`docs/notes/push-blocks.md`): their
//! record, the square they move by, the checks before a move, the move itself
//! the fall over an edge and the roll of a block Raziel strikes.

use std::path::Path;
use std::sync::Arc;

use crate::engine::collision::CollisionMesh;
use crate::engine::live::LiveId;
use crate::engine::movers::Shape;
use crate::object;
use crate::pose::{self, Mat3};
use crate::sra::SraAnimation;

const TUNING: usize = 0x1C;
const PHYSICAL: u16 = 0xB00B;
const BLOCK_FAMILY: u16 = 1;
/// Type bits: it can be pushed, and rolled over by a blow.
pub const PUSHED: u16 = 0x8;
pub const FLIPPED: u16 = 0x2;
/// Not of the record: its object has the flag that makes it start to fall fast.
const FALLS_FAST: u16 = 0x4000;
const FAST_OBJECT: u32 = 0x400;

/// The side of a block, and how far one move takes it.
pub const SQUARE: i32 = 640;
/// The line ahead of a block: how far over its base, and how far it goes.
const PROBE_AHEAD: i32 = 0x2C0;
const PROBE_UP: i32 = 0xA0;
/// How far under its base there is still a floor ahead: 640 under that line.
const PROBE_DOWN: i32 = 0x280 - PROBE_UP;
/// Where it goes over an edge the floor further down is looked at too, as far
/// as this, and a steep one stops it.
const EDGE_DOWN: i32 = 0xA00 - PROBE_UP;
const EDGE_UPRIGHT: i32 = 0xF3C;
/// How much the normal of a level floor points up, of 4096.
const LEVEL: i32 = 0xFFD;
/// The same look for him, from the middle of his body where he holds it.
const HIS_UP: i32 = 167;
const HIS_DOWN: i32 = 0x280 - HIS_UP;
/// With a creature in the next square, the way has to be free as far as this.
const CREATURE_AHEAD: i32 = 0x540;
/// A block is put back to steps of 160 up and down after a move.
const SNAP: i32 = 0xA0 / 2;
/// How a block falls: 10 a frame², in quarters of a unit and ticks. One that
/// rolled over an edge, and some others, start at 50 a frame.
const FALL_PULL: i32 = 10;
const FAST_FALL: i32 = 25;
/// How far over its middle a block needs room to roll.
const ROLL_ROOM: i32 = 0x280;
/// The floor that it may be tipped up to: 640 higher, 9 more or less.
const TIP_FLOOR: std::ops::RangeInclusive<i32> = SQUARE - 9..=SQUARE + 9;
/// The height of a face's normal, of 4096, that makes it a floor or a slope.
const FLOORS: [i64; 2] = [0x1000, 0xE4F];
/// How far from its centre Raziel stands to hold it: 320 and 141.
pub const HOLD_AT: i32 = 0x140 + 0x8D;
/// Where Raziel can take hold of one: nearer than 525, at most 255 above or
/// below, and in front of him within `0x3C7` of 4096.
pub const GRAB_REACH: i64 = 0x20D;
pub const GRAB_HEIGHT: i32 = 0xFF;
pub const GRAB_ANGLE: i64 = 0x3C7;
/// Where a blow rolls one over: nearer than 640, at most 15 above or below,
/// in the same angle.
pub const FLIP_REACH: i64 = 0x280;
pub const FLIP_HEIGHT: i32 = 0xF;

/// The paths of `PATHS.SRA` a block moves with. Paths 2 and 3 go along the
/// side Raziel holds: 2 along (−t₁, t₀) and 3 along (t₁, −t₀), t from the
/// block to him. Path 6 goes over an edge.
pub const PUSH_PATH: u8 = 5;
pub const PULL_PATH: u8 = 4;
pub const RIGHT_PATH: u8 = 2;
pub const LEFT_PATH: u8 = 3;
pub const EDGE_PATH: u8 = 6;
/// A roll of a quarter turn onto the next square, and the same over an edge.
pub const FLIP_PATH: u8 = 1;
pub const FLIP_FALL_PATH: u8 = 14;
/// A roll up the wall ahead, onto the floor a square higher.
pub const TIP_PATH: u8 = 7;
const QUARTER: i32 = 1024;
/// The bones of the body that they are for.
const BONES: usize = 3;

/// The ticks of a path: its keys, 50 time units each, 50 units a tick.
fn path_ticks(path: u8) -> u32 {
    match path {
        RIGHT_PATH | LEFT_PATH => 102,
        PULL_PATH => 82,
        EDGE_PATH => 62,
        FLIP_PATH | TIP_PATH => 104,
        FLIP_FALL_PATH => 80,
        _ => 92,
    }
}

/// How a block goes along each path: at every key how far ahead, how far up and
/// how far turned it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Paths(Vec<Track>);

type Track = Arc<[[i32; 3]]>;

impl Paths {
    /// The clips of `PATHS.SRA`, beside the archive. All blocks borrow them.
    pub fn load(dat: &Path) -> Option<Self> {
        let clips = SraAnimation::load(std::fs::read(dat.with_file_name("OBJECT").join("PATHS.SRA")).ok()?, BONES).ok()?;
        Some(Self((0..clips.clip_count()).map(|clip| Self::track(&clips, clip).unwrap_or_default()).collect()))
    }

    /// The first bone goes along (−y is ahead) and up a little in each key; the
    /// second, the block's middle, turns about x.
    fn track(clips: &SraAnimation, clip: usize) -> Option<Track> {
        let mut gone = [0.0; 2];
        let keys = 0..clips.frame_count_of(clip).ok()?;
        keys.map(|key| {
            let lanes = clips.decode_clip_lanes(clip, key).ok()?;
            gone = [gone[0] - lanes[0][9], gone[1] + lanes[0][10]];
            Some([gone[0], gone[1], lanes[1][0]].map(|part| part.round() as i32))
        })
        .collect()
    }

    /// The track of `path`; an even one where there are no clips.
    fn of(&self, path: u8) -> Track {
        let length = path_ticks(path);
        let read = self.0.get(usize::from(path)).filter(|track| track.len() == length as usize);
        read.cloned().unwrap_or_else(|| (1..=length).map(|tick| even(path, tick as f32 / length as f32)).collect())
    }
}

/// A path without its clip: at one pace, a roll about its bottom edge.
fn even(path: u8, part: f32) -> [i32; 3] {
    let gone = (SQUARE as f32 * part).round() as i32;
    let (sin, cos) = (part * std::f32::consts::FRAC_PI_2).sin_cos();
    let turned = (QUARTER as f32 * part).round() as i32;
    match path {
        FLIP_PATH | FLIP_FALL_PATH => [(MIDDLE * (1.0 + sin - cos)).round() as i32, (MIDDLE * (sin + cos - 1.0)).round() as i32, turned],
        TIP_PATH => [gone, gone, turned],
        _ => [gone, 0, 0],
    }
}

/// Raziel's clips: taking hold, leaning on it, holding, pushing and pulling;
/// with the frames of blend of those that have some.
pub const GRAB_CLIP: usize = 21;
pub const GRAB_BLEND: u8 = 6;
pub const LEAN_CLIP: usize = 20;
pub const LEAN_BLEND: u8 = 3;
pub const HOLD_CLIP: usize = 22;
pub const HOLD_BLEND: u8 = 2;
pub const PUSH_CLIP: usize = 46;
pub const PULL_CLIP: usize = 31;
/// With paths 2 and 3, and the shove.
pub const RIGHT_CLIP: usize = 30;
pub const LEFT_CLIP: usize = 45;
pub const EDGE_CLIP: usize = 23;
/// The ticks after which the block goes when a tap of the button shoves it: 400
/// of the clip's time, and its blend.
pub const SHOVE_AT: u64 = 14;
/// His clip after a blow rolled one over, and after it tipped one up a wall.
pub const FLIP_CLIP: usize = 5;
pub const TIP_CLIP: usize = 85;

/// A floor: its height, and how much its normal points up, of 4096.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ground {
    pub height: i32,
    pub upright: i32,
}

/// What the floor ahead of a block allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// A slope, or no floor at all: no move. The original lets it go where there
    /// is none.
    Shut,
    /// A level floor at most 480 down: a move of one square. With the height that
    /// it ends at: its own unless the floor is more than half a step down.
    Plain(i32),
    /// A floor further down, however far, at this height: over the edge, then down.
    Edge(i32),
}

impl Way {
    /// The way ahead of a block's base at `at`, given the highest floor under
    /// the point 704 ahead.
    pub fn of(at: [i32; 3], ground: Option<Ground>) -> Self {
        let Some(Ground { height, upright }) = ground else { return Self::Shut };
        match at[2] - height {
            down if down > EDGE_DOWN || down > PROBE_DOWN && upright > EDGE_UPRIGHT => Self::Edge(height),
            down if down > PROBE_DOWN || upright < LEVEL => Self::Shut,
            down => Self::Plain(if down < SNAP { at[2] } else { height }),
        }
    }
}

/// What he is doing with a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing {
    /// He goes up to it. With the button let go by the end of it, he shoves it.
    Takes,
    /// He leans on it, and only then he can move it.
    Leans,
    Holds,
    /// He moves it and goes along.
    Moves,
    /// He shoves it and stays: with a tap of the button, or over an edge.
    Shoves { tapped: bool },
    /// He rolled it over with a blow: he does not hold it, and his clip of the
    /// blow plays out.
    Strikes,
}

/// Raziel holding a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hold {
    pub block: LiveId,
    /// From the block to him, along an axis.
    pub toward: [i32; 2],
    pub doing: Doing,
    /// Ticks since he began that.
    pub ticks: u64,
    /// The path of the move under way.
    pub path: Option<u8>,
    /// Counts the moves, so that two pushes in a row show as two clips.
    pub serial: u64,
}

impl Hold {
    pub fn new(block: LiveId, toward: [i32; 2]) -> Self {
        Self { block, toward, doing: Doing::Takes, ticks: 0, path: None, serial: 0 }
    }

    pub fn struck(&self) -> bool {
        self.doing == Doing::Strikes
    }

    /// He goes on to something else with it.
    pub fn now(&mut self, doing: Doing, path: Option<u8>) {
        (self.doing, self.ticks, self.path, self.serial) = (doing, 0, path, self.serial + u64::from(path.is_some()));
    }
}

/// The type bits of an object's record when it is a block that can be pushed.
pub fn block_kind(bytes: &[u8]) -> Option<u16> {
    let data = object::object_view(bytes)?.0;
    let flags = u32::from_le_bytes(data.get(..4)?.try_into().ok()?);
    Some(kind_in(data)? | if flags & FAST_OBJECT != 0 { FALLS_FAST } else { 0 })
}

fn kind_in(data: &[u8]) -> Option<u16> {
    let at = u32::from_le_bytes(data.get(TUNING..TUNING + 4)?.try_into().ok()?) as usize;
    let record = data.get(at..at.checked_add(8)?).filter(|_| at != 0)?;
    let word = |at: usize| u16::from_le_bytes([record[at], record[at + 1]]);
    (word(4) == PHYSICAL && word(2) == BLOCK_FAMILY && word(6) & PUSHED != 0).then(|| word(6))
}

/// One move of a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slide {
    pub path: u8,
    from: [i32; 3],
    /// One square along an axis.
    step: [i32; 2],
    ticks: u32,
    track: Track,
    /// Its height and the floor it falls to after the path.
    height: i32,
    floor: i32,
    /// How fast a fall begins, and how many ticks it has gone on.
    speed: i32,
    fallen: i32,
}

impl Slide {
    /// How far ahead, up and turned it is after this many ticks. What a fall
    /// began before its square was done goes on at the same pace.
    fn gone(&self) -> [i32; 3] {
        let ticks = self.ticks as usize;
        if ticks == 0 {
            return [0; 3];
        }
        let last = self.track.len() - 1;
        let at = self.track[last.min(ticks - 1)];
        let pace = |axis: usize| self.track[last][axis] - self.track[last - 1][axis];
        let on = |axis: usize, whole: i32| if ticks > last { (at[axis] + pace(axis) * (ticks - 1 - last) as i32).min(whole) } else { at[axis] };
        [on(0, SQUARE), at[1], on(2, QUARTER)]
    }

    /// Where the block is after this many ticks.
    fn at(&self) -> [i32; 3] {
        if self.over() {
            return [self.from[0] + self.step[0], self.from[1] + self.step[1], self.floor];
        }
        let ahead = self.gone()[0];
        [self.from[0] + self.step[0].signum() * ahead, self.from[1] + self.step[1].signum() * ahead, self.height]
    }

    fn done(&self) -> bool {
        self.ticks as usize >= self.track.len()
    }

    /// One tick on: along the path, then down to its floor.
    fn tick(&mut self) {
        self.ticks += 1;
        if self.ticks as usize <= self.track.len() {
            self.height = self.from[2] + self.gone()[1];
            if self.done() && self.height - self.floor < SNAP {
                self.height = self.floor;
            }
        } else if self.height > self.floor {
            let gone = |ticks: i32| self.speed * ticks + FALL_PULL * ticks * ticks / 8;
            let step = gone(self.fallen + 1) - gone(self.fallen);
            self.fallen += 1;
            self.height = (self.height - step).max(self.floor);
        }
    }

    /// Whether the path is done and the block is not falling.
    fn over(&self) -> bool {
        self.done() && self.height == self.floor
    }

    fn rolls(&self) -> bool {
        matches!(self.path, FLIP_PATH | FLIP_FALL_PATH | TIP_PATH)
    }

    /// How far the roll has turned, as a part of its quarter turn.
    fn rolled(&self) -> f32 {
        if self.rolls() { self.gone()[2] as f32 / QUARTER as f32 } else { 0.0 }
    }

    /// The quarter turn of the roll, so far: about the horizontal axis
    /// across its way, the top going ahead.
    fn roll(&self, part: f32) -> Mat3 {
        let way = [self.step[0].signum() as f32, self.step[1].signum() as f32, 0.0];
        pose::axis_angle_matrix([-way[1], way[0], 0.0], 90.0 * part).unwrap_or(IDENTITY)
    }
}

const IDENTITY: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
/// The centre of a block above its base, where its turning bone is.
const MIDDLE: f32 = (SQUARE / 2) as f32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: u16,
    shape: Shape,
    pub slide: Option<Slide>,
    /// The middle of its bottom side, on the square it stands on.
    base: [i32; 3],
    /// How it is turned, as a placed record says it.
    turned: [i16; 3],
    paths: Arc<Paths>,
}

impl Block {
    /// A block with its solid triangles, or the cube of its side without them.
    pub fn new(kind: u16, shape: Shape) -> Self {
        let shape = if shape.is_empty() { cube() } else { shape };
        Self { kind, shape, slide: None, base: [0; 3], turned: [0; 3], paths: Arc::default() }
    }

    /// It moves with these clips.
    pub fn with_paths(self, paths: Arc<Paths>) -> Self {
        Self { paths, ..self }
    }

    /// Put it where its record places it.
    pub fn place(&mut self, base: [i32; 3], turned: [i16; 3]) {
        (self.base, self.turned) = (base, turned);
    }

    /// The floor under it moved.
    pub fn carry(&mut self, by: [i32; 3]) {
        self.base = [0, 1, 2].map(|axis| self.base[axis] + by[axis]);
    }

    /// The same place in the coordinates of another unit, `by` away, also as it
    /// moves.
    pub fn shift(&mut self, by: [i32; 3]) {
        self.carry(by);
        if let Some(slide) = &mut self.slide {
            slide.from = [0, 1, 2].map(|axis| slide.from[axis] + by[axis]);
            (slide.height, slide.floor) = (slide.height + by[2], slide.floor + by[2]);
        }
    }

    pub fn moving(&self) -> bool {
        self.slide.is_some()
    }

    /// Its move is done and it goes down to the floor.
    pub fn falls(&self) -> bool {
        self.slide.as_ref().is_some_and(Slide::done)
    }

    /// The square it stands on, or passes over: what scripts and Raziel see.
    pub fn base(&self) -> [i32; 3] {
        self.slide.as_ref().map_or(self.base, Slide::at)
    }

    /// Where its model is drawn and how it is turned. A rolled block turns
    /// about its middle, so its model's origin leaves the base.
    pub fn drawn(&self) -> ([i32; 3], [i16; 3]) {
        let mut turn = pose::placed_turn(self.turned);
        let base = self.base();
        let middle = [base[0] as f32, base[1] as f32, base[2] as f32 + MIDDLE];
        if let Some(slide) = self.slide.as_ref().filter(|slide| slide.rolls()) {
            let roll = slide.roll(slide.rolled());
            turn = pose::mat3_mul(roll, turn);
        }
        let origin: [i32; 3] = std::array::from_fn(|row| (middle[row] - turn[row][2] * MIDDLE).round() as i32);
        (origin, pose::placed_angles(turn))
    }

    /// How it is turned: its placed rotation and every roll since.
    pub fn turned(&self) -> [i16; 3] {
        self.turned
    }

    /// Its triangles where it is now.
    pub fn solid(&self) -> CollisionMesh {
        let (origin, turned) = self.drawn();
        let mut points: Vec<[f32; 3]> = self.shape.iter().flatten().map(|point| point.map(|axis| axis as f32)).collect();
        pose::turn_placed(points.iter_mut(), turned);
        let points: Vec<[i32; 3]> = points.iter().map(|point| [0, 1, 2].map(|axis| point[axis].round() as i32 + origin[axis])).collect();
        let faces: Vec<[u32; 3]> = (0..self.shape.len() as u32).map(|face| [3 * face, 3 * face + 1, 3 * face + 2]).collect();
        CollisionMesh::from_room_triangles(&points, &faces)
    }

    /// Whether it slides when it is pushed.
    pub fn slides(&self) -> bool {
        self.kind & PUSHED != 0
    }

    /// Whether `other`, a block's base, stands on top of this one.
    pub fn carries(&self, other: [i32; 3]) -> bool {
        let base = self.base();
        (other[0] - base[0]).abs() < SQUARE / 2 && (other[1] - base[1]).abs() < SQUARE / 2 && (other[2] - base[2] - SQUARE).abs() <= PROBE_UP
    }

    /// Start a move of one square along `axis` (each part −1, 0 or 1) with
    /// `path`, ending on the floor at height `floor`. The caller has checked
    /// the way ([`Way`], [`clear_ahead`]).
    pub fn start(&mut self, at: [i32; 3], axis: [i32; 2], path: u8, floor: i32) -> bool {
        if self.moving() {
            return false;
        }
        let step = axis.map(|part| part * SQUARE);
        let speed = if path == FLIP_FALL_PATH || self.kind & FALLS_FAST != 0 { FAST_FALL } else { 0 };
        self.slide = Some(Slide { path, from: at, step, ticks: 0, track: self.paths.of(path), height: at[2], floor, speed, fallen: 0 });
        true
    }

    /// One tick: where the block is now, and whether its move ended. After the
    /// path it falls to its floor.
    pub fn tick(&mut self) -> Option<([i32; 3], bool)> {
        let slide = self.slide.as_mut()?;
        slide.tick();
        let (at, over) = (slide.at(), slide.over());
        if over {
            if slide.rolls() {
                self.turned = pose::placed_angles(pose::mat3_mul(slide.roll(1.0), pose::placed_turn(self.turned)));
            }
            (self.base, self.slide) = (at, None);
        }
        Some((at, over))
    }
}

/// The highest floor in `mesh` under the point 704 ahead of a block's base,
/// no higher than 160 above it. A face that looks down is none: the lid of the walls that
/// keep a block in lets one in from above.
pub fn ground_ahead(at: [i32; 3], axis: [i32; 2], mesh: &CollisionMesh) -> Option<Ground> {
    let ahead = [at[0] + axis[0] * PROBE_AHEAD, at[1] + axis[1] * PROBE_AHEAD];
    mesh.highest_slope(ahead[0], ahead[1], at[2] + PROBE_UP).map(|(height, upright)| Ground { height, upright })
}

/// Whether he can go along with a block: from his feet at `at`, 704 ahead,
/// nothing of `meshes` is in the way and one of them has a floor.
pub fn he_goes<'a>(at: [i32; 3], axis: [i32; 2], meshes: impl Iterator<Item = &'a CollisionMesh> + Clone) -> (bool, bool) {
    let ahead = [at[0] + axis[0] * PROBE_AHEAD, at[1] + axis[1] * PROBE_AHEAD];
    let clear = meshes.clone().all(|mesh| clear_line(at, axis, HIS_UP, PROBE_AHEAD, mesh));
    let floor = meshes.filter_map(|mesh| mesh.highest_floor(ahead[0], ahead[1], at[2] + HIS_UP)).max();
    (clear, floor.is_some_and(|floor| at[2] - floor <= HIS_DOWN))
}

/// The axis of a path, from the side `toward` Raziel.
pub fn path_axis(path: u8, toward: [i32; 2]) -> [i32; 2] {
    match path {
        PUSH_PATH | EDGE_PATH | FLIP_PATH | FLIP_FALL_PATH | TIP_PATH => toward.map(|part| -part),
        RIGHT_PATH => [-toward[1], toward[0]],
        LEFT_PATH => [toward[1], -toward[0]],
        _ => toward,
    }
}

/// Whether nothing stops a block's line. A wall seen from behind does not: some
/// let a block into its place and not out again.
fn open(mesh: &CollisionMesh, from: [i32; 3], to: [i32; 3]) -> bool {
    mesh.line_meets(from, to, false).is_none()
}

/// Nothing of `mesh` in the way ahead: one line from the block's middle, 160
/// above its base, to 704 ahead. A wall a little nearer than the far side of
/// the next square lets it in: many stand 11 short of the grid.
pub fn clear_ahead(at: [i32; 3], axis: [i32; 2], mesh: &CollisionMesh) -> bool {
    clear_line(at, axis, PROBE_UP, PROBE_AHEAD, mesh)
}

/// The same for one stacked on it: from its very middle.
pub fn clear_stacked(at: [i32; 3], axis: [i32; 2], mesh: &CollisionMesh) -> bool {
    clear_line(at, axis, SQUARE / 2, PROBE_AHEAD, mesh)
}

/// The same when a creature stands in the next square: it needs room as well.
pub fn clear_past_creature(at: [i32; 3], axis: [i32; 2], mesh: &CollisionMesh) -> bool {
    clear_line(at, axis, SQUARE / 2, CREATURE_AHEAD, mesh)
}

/// Whether what is at `creature` stands in the square next to a block.
pub fn in_next_square(at: [i32; 3], axis: [i32; 2], creature: [i32; 3]) -> bool {
    let next = [at[0] + axis[0] * SQUARE, at[1] + axis[1] * SQUARE, at[2]];
    (0..3).all(|part| (creature[part] - next[part]).abs() <= SQUARE / 2)
}

/// Nothing of `mesh` on a level line, `up` over `at` and `far` long.
fn clear_line(at: [i32; 3], axis: [i32; 2], up: i32, far: i32, mesh: &CollisionMesh) -> bool {
    let from = [at[0], at[1], at[2] + up];
    open(mesh, from, [from[0] + axis[0] * far, from[1] + axis[1] * far, from[2]])
}

/// Whether a block has room to roll: over its middle, and unless it goes over an
/// edge also ahead up there.
pub fn room_to_roll(at: [i32; 3], axis: [i32; 2], over_edge: bool, mesh: &CollisionMesh) -> bool {
    let middle = [at[0], at[1], at[2] + SQUARE / 2];
    open(mesh, middle, [middle[0], middle[1], middle[2] + ROLL_ROOM]) && (over_edge || clear_above(at, axis, mesh))
}

/// Nothing in the way 704 ahead, 640 over a block's middle.
fn clear_above(at: [i32; 3], axis: [i32; 2], mesh: &CollisionMesh) -> bool {
    let over = [at[0], at[1], at[2] + SQUARE / 2 + ROLL_ROOM];
    open(mesh, over, [over[0] + axis[0] * PROBE_AHEAD, over[1] + axis[1] * PROBE_AHEAD, over[2]])
}

/// The floor that a rolling block tips up to when the wall ahead stops it: a
/// square higher, with the way there clear.
pub fn floor_up<'a>(at: [i32; 3], axis: [i32; 2], meshes: impl Iterator<Item = &'a CollisionMesh> + Clone) -> Option<i32> {
    let ahead = [at[0] + axis[0] * PROBE_AHEAD, at[1] + axis[1] * PROBE_AHEAD, at[2] + PROBE_UP];
    let hits = meshes.clone().filter_map(|mesh| mesh.line_meets([at[0], at[1], at[2] + PROBE_UP], ahead, false));
    let (_, [a, b, c], _) = hits.min_by(|one, other| one.0.total_cmp(&other.0))?;
    let normal = crate::engine::collision::face_normal(a, b, c);
    let length = normal.map(|part| part as f64).iter().map(|part| part * part).sum::<f64>().sqrt();
    let upright = (normal[2] as f64 * 4096.0 / length) as i64;
    let wall = FLOORS.iter().all(|floor| (upright - floor).abs() > 3);
    let floor = meshes.clone().filter_map(|mesh| mesh.highest_floor(ahead[0], ahead[1], ahead[2] + ROLL_ROOM)).max()?;
    (wall && TIP_FLOOR.contains(&(floor - at[2])) && meshes.clone().all(|mesh| clear_above(at, axis, mesh))).then_some(floor)
}

/// The direction from a block to Raziel, cut to the nearest axis.
pub fn face_toward(block: [i32; 3], player: [i32; 3]) -> [i32; 2] {
    let (dx, dy) = (player[0] - block[0], player[1] - block[1]);
    if dx.abs() >= dy.abs() { [dx.signum(), 0] } else { [0, dy.signum()] }
}

/// The 12 triangles of the block's cube, looking out, its base at the origin.
fn cube() -> Shape {
    let (low, high) = ([-SQUARE / 2, -SQUARE / 2, 0], [SQUARE / 2, SQUARE / 2, SQUARE]);
    let corner = |bits: usize| [0, 1, 2].map(|axis| if bits >> axis & 1 == 0 { low[axis] } else { high[axis] });
    let faces = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    faces.iter().flat_map(|&[a, b, c, d]| [[corner(a), corner(c), corner(b)], [corner(a), corner(d), corner(c)]]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor_ahead(at: [i32; 3], axis: [i32; 2], mesh: &CollisionMesh) -> bool {
        matches!(Way::of(at, ground_ahead(at, axis, mesh)), Way::Plain(_))
    }

    /// A floor of `width` along x from 0, around y = 0, at height 0.
    fn floor(width: i32) -> CollisionMesh {
        let points = [[-2000, -2000, 0], [width, -2000, 0], [width, 2000, 0], [-2000, 2000, 0]];
        CollisionMesh::from_room_triangles(&points, &[[0, 1, 2], [0, 2, 3]])
    }

    #[test]
    fn a_block_moves_one_square_over_its_clip() {
        let mut block = Block::new(0x0E, Shape::from(Vec::new()));
        assert_eq!(block.shape.len(), 12, "the cube stands in for missing triangles");
        assert!(block.start([0, 0, 0], [1, 0], PUSH_PATH, 0));
        assert!(!block.start([0, 0, 0], [1, 0], PUSH_PATH, 0), "one move at a time");
        let mut last = None;
        for tick in 1..=path_ticks(PUSH_PATH) {
            let (at, over) = block.tick().expect("moving");
            assert_eq!(over, tick == path_ticks(PUSH_PATH));
            if tick == path_ticks(PUSH_PATH) / 2 {
                assert_eq!(at, [320, 0, 0]);
            }
            last = Some(at);
        }
        assert_eq!(last, Some([SQUARE, 0, 0]));
        assert!(block.tick().is_none() && !block.moving());
    }

    #[test]
    fn over_an_edge_it_falls_to_the_floor_below() {
        let mut block = Block::new(0x0E, Shape::from(Vec::new()));
        let way = |height: i32, upright: i32| Way::of([0, 0, 0], Some(Ground { height, upright }));
        assert_eq!(way(-1000, 4096), Way::Edge(-1000));
        assert_eq!(way(-3520, 4096), Way::Edge(-3520), "the ledge of `gasrm1`");
        assert_eq!((way(-1000, 0xE4F), way(-3520, 0xE4F)), (Way::Shut, Way::Edge(-3520)), "it sees no slope that far down");
        assert_eq!((way(-480, 4096), way(-10, 4096), way(-10, 0xE4F)), (Way::Plain(-480), Way::Plain(0), Way::Shut));
        assert_eq!(Way::of([0, 0, 0], None), Way::Shut);
        assert!(block.start([0, 0, 0], [0, 1], EDGE_PATH, -1000));
        let mut ticks = 0;
        let end = loop {
            ticks += 1;
            let (at, over) = block.tick().expect("moving");
            if ticks == 62 {
                assert_eq!(at, [0, SQUARE, 0], "the path first");
            }
            if over {
                break at;
            }
        };
        assert_eq!(end, [0, SQUARE, -1000]);
        // 10 a frame² from a stand: 28.3 ticks for 1000.
        assert_eq!(ticks, 62 + 29);
    }

    #[test]
    fn after_a_plain_move_it_falls_to_a_floor_a_step_down() {
        for (kind, ticks) in [(0x0E, 20), (0x0E | FALLS_FAST, 12)] {
            let mut block = Block::new(kind, Shape::from(Vec::new()));
            assert!(block.start([0; 3], [1, 0], PUSH_PATH, -480));
            for _ in 0..path_ticks(PUSH_PATH) {
                assert!(!block.falls());
                assert!(block.tick().is_some_and(|(at, over)| at[2] == 0 && !over));
            }
            assert!(block.falls());
            assert_eq!((1..).find(|_| block.tick().is_some_and(|(_, over)| over)), Some(ticks));
            assert_eq!(block.base(), [SQUARE, 0, -480]);
        }
    }

    #[test]
    fn a_creature_in_the_next_square_needs_room_behind_it() {
        assert!(in_next_square([0; 3], [0, 1], [320, 400, -320]));
        assert!(!in_next_square([0; 3], [0, 1], [0, 300, 0]) && !in_next_square([0; 3], [0, 1], [0, 640, 400]));
        let wall = |y: i32| CollisionMesh::from_room_triangles(&[[-500, y, -100], [500, y, -100], [0, y, 2000]], &[[0, 1, 2]]);
        assert!(!clear_past_creature([0; 3], [0, 1], &wall(1300)) && clear_past_creature([0; 3], [0, 1], &wall(1400)));
        assert!(clear_ahead([0; 3], [0, 1], &wall(1300)));
    }

    #[test]
    fn a_roll_turns_it_a_quarter_about_its_middle() {
        let mut block = Block::new(0x0E, Shape::from(Vec::new()));
        block.place([0, 0, 0], [0; 3]);
        assert!(block.start([0, 0, 0], [0, 1], FLIP_PATH, 0));
        for _ in 0..52 {
            block.tick();
        }
        let (half, _) = block.drawn();
        assert!(half[2] > 0 && half[1] > 0, "half way it stands on its edge: {half:?}");
        while block.tick().is_some_and(|(_, over)| !over) {}
        assert_eq!((block.base(), block.turned()), ([0, SQUARE, 0], [3072, 0, 0]), "its top goes ahead");
        assert_eq!(block.drawn().0, [0, SQUARE / 2, SQUARE / 2]);
        let solid = block.solid();
        assert_eq!(solid.ground_height(0, SQUARE, 10_000), Some(SQUARE), "it fills the next square");
        assert_eq!(solid.ground_height(0, 0, 10_000), None, "and not this one");
    }

    #[test]
    fn a_wall_with_a_floor_a_square_up_tips_a_block_onto_it() {
        let step = |height: i32| {
            let mut step = Block::new(0x0E, Shape::from(Vec::new()));
            step.place([0, SQUARE, height - SQUARE], [0; 3]);
            step.solid()
        };
        let up = |meshes: &[CollisionMesh]| floor_up([0; 3], [0, 1], meshes.iter());
        assert_eq!(up(&[step(SQUARE)]), Some(SQUARE));
        assert_eq!(up(&[step(SQUARE + 20)]), None, "too high");
        assert_eq!(up(&[step(SQUARE), step(2 * SQUARE)]), None, "something stands up there");
        assert_eq!(up(&[floor(2000)]), None, "nothing to tip against");

        let mut block = Block::new(0x0E, Shape::from(Vec::new()));
        block.place([0; 3], [0; 3]);
        assert!(block.start([0; 3], [0, 1], TIP_PATH, SQUARE));
        while block.tick().is_some_and(|(_, over)| !over) {}
        assert_eq!((block.base(), block.turned()), ([0, SQUARE, SQUARE], [3072, 0, 0]));
    }

    #[test]
    fn a_low_ceiling_stops_a_roll_and_not_a_push() {
        let ceiling = CollisionMesh::from_room_triangles(&[[-900, -900, 700], [900, -900, 700], [0, 900, 700]], &[[0, 2, 1]]);
        assert!(!room_to_roll([0; 3], [1, 0], false, &ceiling) && !room_to_roll([0; 3], [1, 0], true, &ceiling));
        assert!(room_to_roll([0; 3], [1, 0], false, &floor(2000)));
        assert!(clear_ahead([0; 3], [1, 0], &ceiling));
    }

    #[test]
    fn the_side_paths_go_across_the_held_side() {
        let toward = [0, -1];
        assert_eq!(path_axis(PUSH_PATH, toward), [0, 1]);
        assert_eq!(path_axis(PULL_PATH, toward), [0, -1]);
        // Looking along +y, his right is +x.
        assert_eq!(path_axis(RIGHT_PATH, toward), [1, 0]);
        assert_eq!(path_axis(LEFT_PATH, toward), [-1, 0]);
    }

    #[test]
    fn the_floor_and_the_way_ahead_are_probed() {
        assert!(!floor_ahead([0, 0, 0], [1, 0], &floor(500)), "the floor ends under the next square");
        assert!(floor_ahead([0, 0, 0], [-1, 0], &floor(500)));
        assert!(floor_ahead([0, 0, 480], [-1, 0], &floor(500)));
        assert!(!floor_ahead([0, 0, 481], [-1, 0], &floor(500)), "too far down");
        let mut wall = Block::new(0x0E, Shape::from(Vec::new()));
        wall.place([SQUARE, 0, 0], [0; 3]);
        let wall = wall.solid();
        assert!(!clear_ahead([0, 0, 0], [1, 0], &wall), "another block in the next square");
        assert!(clear_ahead([0, 0, 0], [-1, 0], &wall));
        assert!(clear_ahead([0, 0, 0], [0, 1], &wall));
        assert!(floor_ahead([0, 0, SQUARE], [1, 0], &wall), "the top of a block is a floor");
    }

    #[test]
    fn a_lid_that_looks_down_is_no_floor() {
        let lid = |faces: &[[u32; 3]]| CollisionMesh::from_room_triangles(&[[-900, -900, -400], [900, -900, -400], [900, 900, -400], [-900, 900, -400]], faces);
        let probe = |mesh: &CollisionMesh| ground_ahead([0; 3], [1, 0], mesh);
        assert_eq!(probe(&lid(&[[0, 1, 2], [0, 2, 3]])), Some(Ground { height: -400, upright: 4096 }));
        assert_eq!(probe(&lid(&[[0, 2, 1], [0, 3, 2]])), None, "it lets a block in from above");
    }

    #[test]
    fn a_wall_a_little_short_of_the_grid_lets_the_block_in() {
        let wall = |x: i32| CollisionMesh::from_room_triangles(&[[x, -500, -100], [x, 500, -100], [x, 0, 2000]], &[[0, 2, 1]]);
        assert!(clear_ahead([0, 0, 0], [1, 0], &wall(SQUARE * 3 / 2 - 11)));
        assert!(!clear_ahead([0, 0, 0], [1, 0], &wall(PROBE_AHEAD - 1)));
        assert!(clear_ahead([SQUARE, 0, 0], [-1, 0], &wall(SQUARE / 2)), "from behind it lets the block through");
        assert!(!clear_ahead([0, 0, 0], [1, 0], &wall(SQUARE / 2)), "and not back");
    }

    #[test]
    fn the_record_marks_a_push_block() {
        let mut data = vec![0u8; 0x40];
        data[TUNING..TUNING + 4].copy_from_slice(&0x30u32.to_le_bytes());
        data[0x30..0x38].copy_from_slice(&[0xE3, 0x2F, 1, 0, 0x0B, 0xB0, 0x0E, 0]);
        assert_eq!(kind_in(&data), Some(0x0E));
        data[0x36] = 0x02;
        assert_eq!(kind_in(&data), None, "no push bit");
    }

    #[test]
    fn raziel_faces_the_side_he_stands_at() {
        assert_eq!(face_toward([0, 0, 0], [500, 100, 0]), [1, 0]);
        assert_eq!(face_toward([0, 0, 0], [100, -500, 0]), [0, -1]);
    }
}
