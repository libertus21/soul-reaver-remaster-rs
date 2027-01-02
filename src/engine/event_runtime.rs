//! Live event-script runtime for one loaded unit.
//!
//! Positive-control signals are per-tick monitors: each slot evaluates its
//! condition record and, when true, runs its action record. Actions supported
//! here are the gameplay trigger subset: arming a type-3 Event target through
//! attribute `0x1A` (`current_stream 0 -> 1`) and reading/writing its five
//! saved `i16` variables through attribute `3`. An armed signal is a scene and
//! runs here too. See `docs/notes/event-runtime.md` and `live-scenes.md`.

pub mod abroad;
pub mod morphs;
pub mod stage;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::engine::doorway::Doorway;
use abroad::{Abroad, between};
use stage::Home;
use crate::engine::frame::{FrameState, PlayerView};
use crate::engine::hint::Hint;
use crate::engine::input::InputButton;
use crate::engine::memory::UnitMemory;
use crate::engine::realm::Plane;
use crate::campath::Campath;
use crate::engine::movers::{Mover, PathOrder, Round};
use crate::engine::cast::{CastOrder, Part};
use crate::engine::daytime::Phase;
use crate::engine::noises::Change;
use crate::engine::soundscape::{Maker, SoundOrder};
use crate::engine::scenes::{CameraOrder, PlayerOrder, SceneClip, Shot, Track, Voices};
use crate::engine::switches::Order;
use crate::engine::touch::Struck;
use crate::switch_data::{ENABLED, ON, TURNING_OFF, TURNING_ON};
use crate::engine::world::World;
use crate::event_decode::{self, Kind, Step, StepOp};
use crate::event_script::{self, EventScript};
use crate::level::{self, TerrainGroup};
use crate::level_edit::{self, Experience};

/// The game attributes that turn a music modifier on and off.
/// Puts an object at a place.
const PLACE: u16 = 0x4C;
const MODIFIER_ON: u16 = 0x87;
const MODIFIER_OFF: u16 = 0x88;
/// The end of the game.
const END: u16 = 0x91;
/// The ones that say how much snow and rain falls.
const SNOW: u16 = 0x58;
const RAIN: u16 = 0x59;
/// The attributes of a unit that set how far and how near its fog is.
const FOG_FAR: u16 = 0x70;
const FOG_NEAR: u16 = 0x71;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Id {
    Desc(u16),
    Player,
    Game,
    List(u16),
    /// One of a list or of another unit, by its authored id.
    Object(u32),
    /// An event, a terrain group or a signal of another unit, by its number.
    Number(i16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Val {
    Num(i32),
    Vec3([i32; 3]),
    /// How an object is turned about x, y and z, and the one axis of it a
    /// comparison looks at (`6`..`8`, or `0x60`..`0x62` either way round);
    /// `None` looks at x and y.
    Facing([i16; 3], Option<u16>),
    /// A place and how near to it counts as there.
    Near([i32; 3], Reach),
    /// Bits: equal to a number when they hold all of its bits.
    Bits(i32),
    /// Flags: equal to the number of one that is set.
    Flags(u32),
    /// Which way Raziel has just gone around an object twice. As a number it is
    /// whether he did.
    Around(i32),
    /// The id of a terrain group.
    Group(Option<i16>),
    /// The name of the kind of an object of another unit.
    Name(Option<String>),
    Obj(Kind, Id),
    Attr { target: Box<Val>, attr: u16, inline: Vec<i16> },
}

/// Whether two turns match as the scripts compare them: built as matrices,
/// the axes asked for must point the same way within `3968` of `4096`. With
/// no axis asked for, x and y must; with `0x60`..`0x62` either way round will
/// do.
fn same_turn(a: [i16; 3], b: [i16; 3], axis: Option<u16>) -> bool {
    let (a, b) = (crate::pose::placed_turn(a), crate::pose::placed_turn(b));
    let along = |axis: usize| ((0..3).map(|row| a[row][axis] * b[row][axis]).sum::<f32>() * 4096.0).round() as i32;
    let same = |dot: i32| (3968..=4224).contains(&dot);
    match axis {
        None => same(along(0)) && same(along(1)),
        Some(axis @ 6..=8) => same(along(usize::from(axis - 6))),
        Some(axis) => {
            let dot = along(usize::from(axis.saturating_sub(0x60).min(2)));
            same(dot) || same(-dot)
        }
    }
}

/// How near another place is the same one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// `0x17`: this radius.
    Ball(i32),
    /// `0x18`: this radius on the ground and half the height.
    Cylinder(i32, i32),
    /// `0x19`: half the size of a box.
    Box([i32; 3]),
}

impl Reach {
    /// What a place has when its script gives none.
    const DEFAULT: Self = Self::Box([160; 3]);

    fn new(attr: u16, inline: &[i16]) -> Option<Self> {
        let size = |index: usize| inline.get(index).map(|size| i32::from(*size));
        match attr {
            0x17 => Some(Self::Ball(size(0)?)),
            0x18 => Some(Self::Cylinder(size(0)?, size(1)?)),
            0x19 => Some(Self::Box([size(0)?, size(1)?, size(2)?])),
            _ => None,
        }
    }

    fn holds(self, from: [i32; 3], to: [i32; 3]) -> bool {
        let away: [i64; 3] = std::array::from_fn(|axis| i64::from(to[axis]) - i64::from(from[axis]));
        let square = |size: i32| i64::from(size) * i64::from(size);
        let ground = away[0] * away[0] + away[1] * away[1];
        match self {
            Self::Ball(radius) => ground + away[2] * away[2] < square(radius),
            Self::Cylinder(radius, height) => ground < square(radius) && away[2].abs() < i64::from(height),
            Self::Box(size) => (0..3).all(|axis| away[axis].abs() <= i64::from(size[axis])),
        }
    }
}

/// The signals the engine itself sends to a unit, by the id scripts give them,
/// with the header field that points at their command block.
const UNIT_SIGNALS: [(i16, usize); 4] = [(SHIFTED_TO_MATERIAL, 0xB4), (SHIFTED_TO_SPECTRAL, 0xB8), (UNIT_LOADED, 0xBC), (UNIT_ENTERED, 0xC0)];
const SHIFTED_TO_MATERIAL: i16 = -2;
const SHIFTED_TO_SPECTRAL: i16 = -3;
/// The unit of a descriptor of several objects that means all units, as 0 does.
const ANY_UNIT: u32 = b'?' as u32;
pub const UNIT_LOADED: i16 = -4;
pub const UNIT_ENTERED: i16 = -5;
/// The attribute that asks whether a blow of Raziel struck something.
pub const STRUCK: u16 = 0x3C;
/// The same of his force bolt.
pub const FORCED: u16 = 0x6A;
/// What scripts can ask and say of an object that is not there: that it is gone,
/// and that it is to be made.
const OF_RECORDS: [u16; 9] = [0x04, 0x09, 0x3E, 0x3F, 0x8A, 0x92, 0x97, 0xA0, 0xA6];

/// What a script reads of a door or switch: on and off once its clip is over,
/// disabled, enabled, turning on and turning off.
fn switch_reads(state: u16, attr: u16) -> Option<i32> {
    let holds = match attr {
        0x24 => state & (ON | TURNING_ON) == ON,
        0x25 => state & (ON | TURNING_OFF) == 0,
        0x26 => state & ENABLED == 0,
        0x27 => state & ENABLED != 0,
        0x8F => state & TURNING_ON != 0,
        0x90 => state & TURNING_OFF != 0,
        _ => return None,
    };
    Some(i32::from(holds))
}

/// What a script reads of how an object is drawn: hidden or not, not in the way,
/// its groups of the level's lights and whether the floor colours it.
fn part_reads(part: &Part, attr: u16) -> Option<i32> {
    Some(match attr {
        0x0A | 0x34 => part.undrawn.into(),
        0x0B => (!part.undrawn).into(),
        0x35 => part.away.into(),
        0x5B => part.shine.groups[0].into(),
        0x5C => part.shine.groups[1].into(),
        0x67 => part.shine.floor.into(),
        _ => return None,
    })
}

/// What a script reads of an object's path: whether it moves (`0x0D`, `0x29`) or
/// not (`0x0E`), its frame, how it repeats, which way it goes and its length.
fn path_reads(mover: &Mover, attr: u16) -> Option<i32> {
    Some(match attr {
        0x0D | 0x29 => i32::from(mover.playing()),
        0x0E => i32::from(!mover.playing()),
        0x0F | 0x28 => mover.frame() as i32,
        0x10 => mover.repeats(),
        0x11 => if mover.backwards() { -1 } else { 1 },
        0x16 => mover.frames() as i32,
        _ => return None,
    })
}

/// The object a chain of path attributes starts from, and the chain.
fn spline_of(target: &Val) -> Option<(Id, Vec<(u16, &[i16])>)> {
    let Val::Attr { target, attr, inline } = target else { return None };
    let (id, mut attrs) = match &**target {
        Val::Obj(Kind::Spline, id @ (Id::Desc(_) | Id::Object(_))) => (*id, Vec::new()),
        chain => spline_of(chain)?,
    };
    attrs.push((*attr, inline.as_slice()));
    Some((id, attrs))
}

/// The camera objects of the levels behind the doorways, read when a script
/// first names one that its own level does not have.
#[derive(Clone, Debug, Default)]
struct NextLevels {
    doorways: Vec<Doorway>,
    experience: Option<Arc<Experience>>,
    cameras: Option<HashMap<u32, Track>>,
}

impl NextLevels {
    fn around(world: &World) -> Self {
        Self { doorways: world.doorways.clone(), experience: world.level.experience.clone(), cameras: None }
    }

    fn camera(&mut self, id: u32, bigfile: &Path) -> Option<Track> {
        let Self { doorways, experience, cameras } = self;
        let cameras = cameras.get_or_insert_with(|| {
            let read = |door: &Doorway| cameras_behind(door, bigfile, experience.as_deref());
            doorways.iter().filter_map(read).flatten().collect()
        });
        cameras.get(&id).cloned()
    }
}

/// The camera objects of the level behind `door`, in this level's coordinates.
fn cameras_behind(door: &Doorway, bigfile: &Path, experience: Option<&Experience>) -> Option<Vec<(u32, Track)>> {
    let bytes = level_edit::resolve(bigfile, &door.target, experience)?.bytes(bigfile).ok()?;
    let data = bytes.get(level::parse_pcm_bytes(&bytes).ok()?.structure.data_base..)?;
    let (_, report, _, _, doorways) = level::unit_world(&bytes).ok()?;
    let twin = doorways.iter().find(|twin| twin.number == door.target_number)?;
    let shift: [i32; 3] = std::array::from_fn(|axis| door.corner[axis] - twin.corner[axis]);
    let cameras = level::campath_placements(&report.objects).into_iter().filter_map(|placed| {
        let id = level::authored_instance_id(data, &report, placed.index)?;
        let at = report.objects.get(placed.index)?.position;
        let home = std::array::from_fn(|axis| i32::from(at[axis]) + shift[axis]);
        Some((id, Track { path: Campath::parse(data, placed.spline_offset).ok(), home, behind: Some((door.target.clone(), shift)) }))
    });
    Some(cameras.collect())
}

/// What a chain of path attributes asks for. The last one names the deed; a range
/// (`0x1F`) before it counts by itself, and `0x22` and `0x23` say which way round.
fn path_orders(attrs: &[(u16, &[i16])], value: Option<i32>) -> Vec<PathOrder> {
    let mut orders = Vec::new();
    let mut round = Round::No;
    let mut deed = None;
    for (attr, inline) in attrs {
        match (attr, *inline) {
            (0x1F, [-1, -1]) => orders.push(PathOrder::Between(None)),
            (0x1F, [first, last]) => orders.push(PathOrder::Between(Some([i64::from(*first), i64::from(*last)]))),
            (0x22, _) => round = Round::Forwards,
            (0x23, _) => round = Round::Backwards,
            _ => deed = Some(*attr),
        }
    }
    let on = value != Some(0);
    orders.extend(match (deed, value.map(i64::from)) {
        (Some(0x0D | 0x29), _) => Some(PathOrder::Play(on)),
        (Some(0x0E), _) => Some(PathOrder::Play(!on)),
        (Some(0x0F | 0x28), Some(frame)) => Some(PathOrder::Frame(frame)),
        (Some(0x1C), Some(frame)) => Some(PathOrder::GoTo(frame, round)),
        (Some(0x10), _) => Some(PathOrder::Repeat(value.unwrap_or(0))),
        (Some(0x11), _) => Some(PathOrder::Backwards(value.is_none_or(|way| way < 1))),
        _ => None,
    });
    orders
}

/// Where the player is for a unit that does not see him: near nothing.
const NOWHERE: [i32; 3] = [i32::MIN / 2; 3];

/// The placed record a script names.
#[derive(Debug, Clone)]
struct Placed {
    slot: usize,
    rotation: [i16; 3],
    name: String,
    /// The path of those that are cameras.
    campath: Option<Campath>,
}

/// Raziel among the objects that scripts name.
const PLAYER: u32 = u32::MAX;

/// The models look along -y, Raziel's angle 0 along +x.
fn raziels_angle(rotation: [i16; 3]) -> i64 {
    (i64::from(rotation[2]) - 1024) & 0xfff
}

#[derive(Debug, Clone)]
struct SignalState {
    current_stream: u8,
    vars: [i16; 5],
}

/// A monitor slot suspended by a timer action: resume at `pc` when `wake_tick`
/// is reached.
#[derive(Debug, Clone)]
struct Pending {
    steps: Vec<Step>,
    pc: usize,
    wake_tick: u64,
}

/// Per-unit event monitor/arm state.
#[derive(Clone, Debug)]
pub struct EventRuntime {
    data: Vec<u8>,
    /// The number and the name of its unit, and where the zero of it is for the
    /// player's.
    unit: Option<i16>,
    name: String,
    pub origin: [i32; 3],
    /// The scripts of the other units, while it runs.
    pub abroad: Abroad,
    /// What Raziel does, and the terrain group he stands on. In the air it is
    /// the last one.
    view: PlayerView,
    ground: Option<i16>,
    /// The placed objects that were there, and whether they still are.
    met: HashMap<u32, bool>,
    /// Those that are not there: gone for good, or not made yet by a script.
    absent: HashSet<u32>,
    /// Those of them no script can make again, unless it is let to.
    gone: HashSet<u32>,
    /// The number of the clip that each one plays, and its frame.
    playing: HashMap<u32, [i32; 2]>,
    /// How each of them is drawn and whether it is in the way.
    looks: HashMap<u32, Part>,
    /// The time of day, and what the next number by chance comes from.
    hour: Phase,
    chance: Cell<u32>,
    /// The blocks and monsters of other units that are in this one now. They are
    /// among `placed` too.
    guests: HashSet<u32>,
    /// The blocks among them, by number, and their names.
    visitors: BTreeMap<u32, String>,
    /// The monsters that are here: whether each is dead, and whether it dies.
    fates: HashMap<u32, (bool, bool)>,
    /// What Melchiah shows them, now and after a gate is let go.
    tells: HashMap<u32, [i32; 2]>,
    /// Those that he can suck in.
    weak: HashSet<u32>,
    /// The objects that each clause of the last condition found (`list n`).
    found: Vec<Vec<u32>>,
    /// What Raziel has just gone around twice, and which way.
    around: HashMap<u32, i32>,
    /// What Raziel struck and no script has asked about since, by its kind of
    /// thing, its number and the attribute that asks. Asking forgets it.
    struck: RefCell<HashSet<(Kind, u32, u16)>>,
    /// A clause has failed already: those after it do not count as asked.
    peeks: Cell<bool>,
    hint: Option<Hint>,
    /// Where the action button would set a script off, this tick.
    to_use: Option<[i32; 3]>,
    script: EventScript,
    states: Vec<SignalState>,
    /// Authored instance id -> placed record position.
    positions: Vec<(u32, [i32; 3])>,
    placed: HashMap<u32, Placed>,
    /// Where each is now, and how it is turned.
    here: HashMap<u32, [i32; 3]>,
    turned: HashMap<u32, [i16; 3]>,
    pending: Vec<Vec<Option<Pending>>>,
    /// The slots that ran and may not run again, and whether the action that
    /// runs is of that kind.
    spent: HashSet<(usize, usize)>,
    once: bool,
    ticks: u64,
    game_values: HashMap<(u16, Vec<i16>), i32>,
    /// Per-instance numeric attributes written by script actions and later
    /// readable by conditions (`Instance.attr` other than position).
    instance_values: HashMap<(u32, u16, Vec<i16>), i32>,
    /// The objects that move along a path, as this poll has them, and what the
    /// scripts ask of them.
    movers: HashMap<u32, Mover>,
    path_orders: Vec<(u32, PathOrder)>,
    /// Per-descriptor Signal attribute state (e.g. attr 0x32 once written).
    signal_values: HashMap<(usize, u16, u16, Vec<i16>), i32>,
    /// Room signal command block flags (`id -> block[+6] & 1`).
    signal_blocks: HashMap<u16, i32>,
    /// The blocks that fired: their flags last for one evaluation.
    fired: Vec<u16>,
    /// The ones of the last evaluation, which the other units may still ask for.
    faded: Vec<u16>,
    /// The unit's terrain groups, as the scripts left them, and their flags at
    /// first.
    terrain: Vec<TerrainGroup>,
    first_flags: Vec<u16>,
    /// The ones that scripts raised or lowered, by their place there.
    lifts: BTreeMap<usize, Lift>,
    /// The parts of the level whose vertices move.
    morphs: Vec<morphs::Morph>,
    /// The height that a script has just given the unit's water.
    water: Option<i32>,
    /// The states of the doors and switches, and what the scripts ask of them.
    switches: HashMap<u32, u16>,
    /// How many times each was worked, and how many the scripts noticed. Asking
    /// is what notices.
    worked: HashMap<u32, (u32, Cell<u32>)>,
    orders: Vec<(u32, Order)>,
    /// How many actions the monitors started.
    actions: u64,
    /// The plane the world was settled in last.
    plane: Option<Plane>,
    /// The same, and none while it changes.
    settled: Option<Plane>,
    /// Trigger-face signal offsets and triangles (room signal table byte offset).
    trigger_faces: Vec<(u16, [[i32; 3]; 3])>,
    signal_table: usize,
    previous_player: Option<[i32; 3]>,
    /// Where to look for a camera that this level does not have.
    next_levels: NextLevels,
    bigfile: PathBuf,
    voices: Option<Voices>,
    /// The clips the scripts are putting together, each for an object.
    clips: HashMap<u32, SceneClip>,
    cast_orders: Vec<(usize, CastOrder)>,
    /// Which of an object's sounds the script speaks of, and what it asked.
    sound: usize,
    sound_orders: Vec<SoundOrder>,
    /// The music modifiers the scripts turned on or off.
    music_orders: Vec<(usize, bool)>,
    player_orders: Vec<PlayerOrder>,
}

/// A part of the level that a script moves up or down, in ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Lift {
    from: i32,
    to: i32,
    length: i32,
    ticks: i32,
    /// The water goes with it; how far it has.
    wet: i32,
    wets: bool,
}

impl Lift {
    fn height(&self) -> i32 {
        if self.ticks >= self.length { self.to } else { self.from + (self.to - self.from) * (self.ticks / 2) / (self.length / 2) }
    }
}

/// The flags of a terrain group that an attribute stands for, and whether it is
/// true when the group has all of them.
fn group_flags(attr: u16) -> Option<(u16, bool)> {
    match attr {
        0x0A => Some((TerrainGroup::HIDDEN | TerrainGroup::OPEN, true)),
        0x0B => Some((TerrainGroup::HIDDEN | TerrainGroup::OPEN, false)),
        0x34 => Some((TerrainGroup::HIDDEN, true)),
        0x35 => Some((TerrainGroup::OPEN, true)),
        0x73 => Some((TerrainGroup::UNLIT, true)),
        0x95 => Some((TerrainGroup::FIRE, true)),
        _ => None,
    }
}

/// Segment from `from` to `to` crossing the front-to-back of `face`.
fn crosses_face(face: &[[i32; 3]; 3], from: [i32; 3], to: [i32; 3]) -> bool {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let [a, b, c] = face.map(|p| p.map(f64::from));
    let (from, to) = (from.map(f64::from), to.map(f64::from));
    let normal = cross(sub(b, a), sub(c, a));
    let before = dot(normal, sub(from, a));
    let after = dot(normal, sub(to, a));
    if before < 0.0 || after >= 0.0 {
        return false;
    }
    let part = before / (before - after);
    let hit: [f64; 3] = std::array::from_fn(|axis| from[axis] + (to[axis] - from[axis]) * part);
    [(a, b), (b, c), (c, a)].into_iter().all(|(p, q)| dot(normal, cross(sub(q, p), sub(hit, p))) >= 0.0)
}

/// Map room signal block ids to `block[+6] & 1`, using the signal table
/// pointer at `room + 0x50` and the trigger-face signal offsets.
fn signal_block_flags(data: &[u8]) -> HashMap<u16, i32> {
    let mut flags = HashMap::new();
    let Some(room) = read_u32(data, 0).filter(|room| *room != 0).map(|room| room as usize) else {
        return flags;
    };
    let Some(table) = read_u32(data, room + 0x50).filter(|table| *table != 0).map(|table| table as usize) else {
        return flags;
    };
    let Ok(triggers) = level::trigger_faces(data) else { return flags; };
    for (offset, _) in triggers {
        let block = table.saturating_add(usize::from(offset));
        if let Some(id) = read_u32(data, block + 4) {
            let flag = i32::from(data.get(block + 6).copied().unwrap_or(0) & 1);
            flags.entry((id & 0xFFFF) as u16).or_insert(flag);
        }
    }
    flags
}

fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at.checked_add(4)?).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_i16(data: &[u8], at: usize) -> Option<i16> {
    data.get(at..at.checked_add(2)?).map(|s| i16::from_le_bytes([s[0], s[1]]))
}

/// The action button in that word.
const ACTION_WORD: i32 = 0x20;

/// What a condition comes to.
#[derive(Default)]
struct Weighed {
    /// How many of its clauses are not true.
    misses: usize,
    /// It asks for the action button, which is not held.
    waits: bool,
    /// The place that it wants Raziel at.
    place: Option<[i32; 3]>,
    /// The clause it is at, and the objects that each one found.
    clause: usize,
    found: Vec<Vec<u32>>,
}

impl Weighed {
    /// The place, when all it still needs is the button.
    fn to_use(&self) -> Option<[i32; 3]> {
        self.place.filter(|_| self.misses == 1 && self.waits)
    }
}

/// `game.1B` next to the action button's number.
fn is_action(read: &Val, with: &Val) -> bool {
    matches!((read, with), (Val::Attr { target, attr: 0x1B, .. }, Val::Num(ACTION_WORD)) if matches!(**target, Val::Obj(Kind::Game, _)))
}

/// The same attributes of one of the objects.
fn one_of(val: &Val, id: u32) -> Val {
    match val {
        Val::Attr { target, attr, inline } => Val::Attr { target: Box::new(one_of(target, id)), attr: *attr, inline: inline.clone() },
        _ => Val::Obj(Kind::Instance, Id::Object(id)),
    }
}

/// `player.05`, with how near or not.
fn is_his_place(val: &Val) -> bool {
    match val {
        Val::Attr { target, attr: 5, .. } => matches!(**target, Val::Obj(_, Id::Player)),
        Val::Attr { target, .. } => is_his_place(target),
        _ => false,
    }
}

/// The P1 controller command word read by `Game attr 0x1B`, mapped from the
/// port's held buttons. The original strips bits `0x10|0x80` only when both
/// are set, so `== 144` can never be true.
pub fn controller_word(frame: &FrameState) -> i32 {
    let held = frame.pad().held();
    let mut word = 0i32;
    let mut set = |button: InputButton, bit: i32| {
        if held & button.bit() != 0 {
            word |= bit;
        }
    };
    set(InputButton::Action, 0x20);
    set(InputButton::Jump, 0x80);
    set(InputButton::Shift, 0x10);
    set(InputButton::Crouch, 0x40);
    set(InputButton::Forward, 1);
    set(InputButton::Back, 2);
    set(InputButton::Left, 4);
    set(InputButton::Right, 8);
    if word & 0x90 == 0x90 {
        word &= !0x90;
    }
    word
}

/// The line about a warp gate that is closed.
const GATE_CLOSED: i32 = 0xef;

impl EventRuntime {
    /// Load the unit's event runtime. One without scripts has it too, for what
    /// those of other units do with its objects.
    pub fn load(world: &World, bigfile: &Path) -> Option<Self> {
        let bytes = world.level.source.bytes(bigfile).ok()?;
        let unit = level::parse_pcm_bytes(&bytes).ok()?;
        let data = bytes.get(unit.structure.data_base..)?.to_vec();
        let script = event_script::parse(&data).unwrap_or(EventScript { signals: Vec::new() });
        let (_, report, _, _, _) = level::unit_world(&bytes).ok()?;
        let mut positions = Vec::new();
        let mut placed = HashMap::new();
        for slot in 0..report.objects.len() {
            if let Some(id) = level::authored_instance_id(&data, &report, slot)
                && let Some(object) = report.objects.get(slot)
            {
                positions.push((id, object.position.map(i32::from)));
                let campath = world.campaths.iter().find(|campath| campath.index == slot);
                let campath = campath.and_then(|campath| Campath::parse(&data, campath.spline_offset).ok());
                placed.insert(id, Placed { slot, rotation: object.rotation, name: object.name.clone(), campath });
            }
        }
        let movie = world.level.name.to_ascii_lowercase().starts_with("movie");
        let states = script
            .signals
            .iter()
            .map(|signal| {
                let mut vars = [0i16; 5];
                let at = signal.signal_offset as usize + 6;
                for (index, var) in vars.iter_mut().enumerate() {
                    if let Some(value) = read_i16(&data, at + index * 2) {
                        *var = value;
                    }
                }
                // The remaster itself starts the scene of a level that is only a movie.
                let current_stream = if movie && signal.control == -1 { 1 } else { signal.current_stream };
                SignalState { current_stream, vars }
            })
            .collect();
        let pending = script
            .signals
            .iter()
            .map(|signal| vec![None; signal.slot_count()])
            .collect();
        let signal_blocks = signal_block_flags(&data);
        let room = read_u32(&data, 0).filter(|room| *room != 0).map(|room| room as usize).unwrap_or(0);
        let signal_table = if room == 0 { 0 } else { read_u32(&data, room + 0x50).unwrap_or(0) as usize };
        let trigger_faces = level::trigger_faces(&data).unwrap_or_default();
        let morphs = morphs::of(&data);
        let mut runtime = Self { morphs, water: None, data, unit: world.level.unit_id, name: world.level.name.clone(), origin: [0; 3], abroad: Abroad::default(), faded: Vec::new(), script, states, positions, placed, here: HashMap::new(), to_use: None, turned: HashMap::new(), pending, spent: HashSet::new(), once: false, ticks: 0, game_values: HashMap::new(), instance_values: HashMap::new(), movers: HashMap::new(), path_orders: Vec::new(), signal_values: HashMap::new(), signal_blocks, fired: Vec::new(), terrain: world.room.groups.clone(), first_flags: world.room.groups.iter().map(|group| group.flags).collect(), lifts: BTreeMap::new(), switches: HashMap::new(), worked: HashMap::new(), orders: Vec::new(), actions: 0, plane: None, settled: None, trigger_faces, signal_table, previous_player: None, view: PlayerView::default(), ground: None, met: HashMap::new(), absent: HashSet::new(), gone: HashSet::new(), playing: HashMap::new(), looks: HashMap::new(), peeks: Cell::new(false), hour: Phase::Day, chance: Cell::new(1), fates: HashMap::new(), tells: HashMap::new(), weak: HashSet::new(), found: Vec::new(), around: HashMap::new(), struck: RefCell::default(), guests: HashSet::new(), visitors: BTreeMap::new(), hint: None, next_levels: NextLevels::around(world), bigfile: bigfile.to_path_buf(), voices: None, clips: HashMap::new(), cast_orders: Vec::new(), sound: 0, sound_orders: Vec::new(), music_orders: Vec::new(), player_orders: Vec::new() };
        runtime.signal(UNIT_LOADED);
        Some(runtime)
    }

    /// Send the unit one of the engine's signals, when it listens to it.
    pub fn signal(&mut self, id: i16) {
        let field = UNIT_SIGNALS.iter().find(|(signal, _)| *signal == id).map(|(_, field)| *field);
        if field.and_then(|field| read_u32(&self.data, field)).is_some_and(|block| block != 0) {
            self.fire(id as u16);
        }
    }

    fn fire(&mut self, id: u16) {
        self.signal_blocks.insert(id, 1);
        self.fired.push(id);
    }

    /// Know the monsters and the blocks of other units that are here by their numbers.
    fn welcome(&mut self, frame: &FrameState) {
        let name = |who| frame.live().get(who).ok().map(|object| object.name.clone());
        let blocks = frame.strays().filter(|(_, home)| home.seat.is_none());
        self.visitors = blocks.filter_map(|(who, home)| Some((home.number?, name(who)?))).collect();
        let here: HashMap<u32, (usize, String)> = frame
            .strays()
            .filter_map(|(who, home)| Some((home.number?, (home.place()?, name(who)?))))
            .collect();
        for id in self.guests.iter().filter(|id| !here.contains_key(id)) {
            self.placed.remove(id);
            self.met.remove(id);
        }
        self.guests = here.keys().copied().collect();
        for (id, (slot, name)) in here {
            self.placed.insert(id, Placed { slot, rotation: [0; 3], name, campath: None });
        }
    }

    /// Run the monitors and the armed scenes, in the order of the unit. Returns
    /// the signals newly armed this tick.
    pub fn poll(&mut self, frame: &FrameState) -> Vec<usize> {
        self.see_realm(frame.realm().settled());
        self.ticks = self.ticks.saturating_add(1);
        self.to_use = None;
        self.view = frame.player_view();
        let word = self.view.word;
        let pos = self.view.at.unwrap_or(NOWHERE);
        self.ground = frame.player_ground().or(self.ground.filter(|_| frame.player_position().is_some()));
        self.hint = frame.hint();
        self.welcome(frame);
        self.absent = self.placed.iter().filter(|(_, placed)| frame.cast().absent(placed.slot)).map(|(id, _)| *id).collect();
        self.gone = self.placed.iter().filter(|(_, placed)| frame.cast().lost().contains(&placed.slot)).map(|(id, _)| *id).collect();
        self.playing = self.placed.iter().filter_map(|(id, placed)| Some((*id, frame.clip_played(frame.cast().who(placed.slot)?)?))).collect();
        let parts = self.placed.iter().filter_map(|(id, placed)| Some((*id, frame.cast().part(frame.cast().who(placed.slot)?)?.clone())));
        self.looks = parts.collect();
        self.hour = frame.day().phase();
        for (id, placed) in &self.placed {
            if self.absent.contains(id) && self.met.get(id).is_none() {
                continue;
            }
            if frame.cast().who(placed.slot).is_some() {
                self.met.insert(*id, true);
            } else if let Some(here) = self.met.get_mut(id) {
                *here = false;
            }
        }
        self.fates = self
            .placed
            .iter()
            .filter_map(|(id, placed)| Some((*id, frame.monster_fate(frame.cast().who(placed.slot)?)?)))
            .collect();
        self.tells = self
            .placed
            .iter()
            .filter_map(|(id, placed)| Some((*id, frame.melchiah_tells(frame.cast().who(placed.slot)?)?)))
            .collect();
        self.weak = self
            .placed
            .iter()
            .filter(|(_, placed)| frame.cast().who(placed.slot).is_some_and(|who| frame.is_weak(who)))
            .map(|(id, _)| *id)
            .collect();
        self.around = self
            .placed
            .iter()
            .filter_map(|(id, placed)| Some((*id, frame.gone_around(frame.cast().who(placed.slot)?))))
            .filter(|(_, way)| *way != 0)
            .collect();
        for (struck, attr) in frame.marks() {
            let struck = match struck {
                Struck::Object(id) => self.placed.iter().find(|(_, placed)| frame.cast().who(placed.slot) == Some(*id)).map(|(number, _)| (Kind::Instance, *number)),
                Struck::Group(group) => Some((Kind::TGroup, *group as u32)),
            };
            self.struck.borrow_mut().extend(struck.map(|(kind, number)| (kind, number, *attr)));
        }
        for (id, placed) in &self.placed {
            if let Some((at, turned)) = frame.cast().who(placed.slot).and_then(|who| frame.script_place(who)) {
                self.here.insert(*id, at);
                if let Some(turned) = turned {
                    self.turned.insert(*id, turned);
                }
            }
        }
        for (who, home) in frame.strays() {
            if let (Some(number), Some((at, turned))) = (home.number, frame.script_place(who)) {
                self.here.insert(number, at);
                self.turned.extend(turned.map(|turned| (number, turned)));
            }
        }
        self.move_terrain();
        self.tick_morphs(frame.realm().settled());
        // The unit he is in moves the camera on for all.
        if !frame.is_beside() {
            let watched = self.abroad.watched(Some(self), pos);
            self.abroad.stage.tick(frame.follow_view(), watched);
        }
        if frame.gate_refused() {
            self.speak(GATE_CLOSED);
        }
        // A trigger face counts in the unit he is in.
        if frame.is_beside() {
            self.previous_player = None;
        } else {
            self.update_trigger_faces(pos);
        }
        // By their records: two of them may be in one place.
        for (id, who) in self.placed.iter().filter_map(|(id, placed)| Some((*id, frame.cast().who(placed.slot)?))) {
            if let Some(switch) = frame.switches().get(&who) {
                self.switches.insert(id, switch.state());
                self.worked.entry(id).or_default().0 = switch.worked();
            }
            if let Some(mover) = frame.movers().get(&who) {
                self.movers.insert(id, mover.clone());
            }
        }
        let mut armed = Vec::new();
        self.resume(word, pos, &mut armed);
        for signal_index in 0..self.script.signals.len() {
            self.run_slots(signal_index, 0, word, pos, &mut armed);
        }
        self.faded = std::mem::take(&mut self.fired);
        for id in &self.faded {
            self.signal_blocks.insert(*id, 0);
        }
        armed
    }

    /// The plane the world is settled in, and none while it changes.
    fn see_realm(&mut self, plane: Option<Plane>) {
        match (self.plane, plane) {
            (Some(Plane::Material), Some(Plane::Spectral)) => self.signal(SHIFTED_TO_SPECTRAL),
            (Some(Plane::Spectral), Some(Plane::Material)) => self.signal(SHIFTED_TO_MATERIAL),
            _ => {}
        }
        self.settled = plane;
        self.plane = plane.or(self.plane);
    }

    /// What waited goes on, before any condition is asked: an action that ends
    /// now can begin again in the same tick. The slots after it have their turn
    /// at once, and once more with all the others.
    fn resume(&mut self, word: i32, pos: [i32; 3], armed: &mut Vec<usize>) {
        for signal_index in 0..self.pending.len() {
            for slot in 0..self.pending[signal_index].len() {
                let Some(pending) = self.pending[signal_index][slot].take_if(|pending| pending.wake_tick <= self.ticks) else { continue };
                if let Some((delay, next_pc)) = self.exec_action(&pending.steps, pending.pc, signal_index, word, pos, armed) {
                    self.schedule(signal_index, slot, pending.steps, next_pc, delay);
                }
                self.note_once(signal_index, slot);
                if self.script.signals[signal_index].control >= 0 {
                    self.run_slots(signal_index, slot + 1, word, pos, armed);
                }
            }
        }
    }

    /// Ask the conditions of a signal from a slot on, and run the actions of those
    /// that are true.
    fn run_slots(&mut self, signal_index: usize, from: usize, word: i32, pos: [i32; 3], armed: &mut Vec<usize>) {
        let scene = self.script.signals[signal_index].control < 0;
        let slots = self.script.signals[signal_index].slot_count();
        let turn = usize::from(self.states[signal_index].current_stream);
        // A slot was true and has no action: the next action there is runs,
        // and the conditions up to it are not asked. So scripts say "or".
        let mut held = false;
        for slot in from..slots {
            if scene && turn == slot + 1 && self.pending[signal_index][slot].is_some() {
                // It is still at it: to begin it again does nothing.
                self.states[signal_index].current_stream = if turn < slots { turn as u8 + 1 } else { 0 };
            }
            if self.pending[signal_index][slot].is_some() {
                held = false;
                continue;
            }
            if scene && turn != slot + 1 && !held || self.spent.contains(&(signal_index, slot)) {
                held = false;
                continue;
            }
            let condition = self.script.signals[signal_index].conditions.get(slot).and_then(|r| r.as_ref()).cloned();
            let passes = match condition {
                _ if held => true,
                None => true,
                Some(record) => {
                    let signal = self.script.signals[signal_index].clone();
                    let steps = event_decode::decode(&self.data, &signal, &record);
                    let weighed = steps.ok().and_then(|steps| self.weigh(&steps, signal_index, word, pos));
                    if let Some(place) = weighed.as_ref().and_then(Weighed::to_use) {
                        let far = |at: [i32; 3]| [0, 1, 2].map(|axis| i64::from(at[axis] - pos[axis]).pow(2)).iter().sum::<i64>();
                        self.to_use = self.to_use.filter(|other| far(*other) <= far(place)).or(Some(place));
                    }
                    let holds = weighed.as_ref().is_some_and(|weighed| weighed.misses == 0);
                    if let Some(weighed) = weighed.filter(|weighed| holds && !weighed.found.is_empty()) {
                        self.found = weighed.found;
                    }
                    holds
                }
            };
            if !passes {
                continue;
            }
            if scene {
                // A scene goes through its slots once, each when it is true.
                self.states[signal_index].current_stream = if slot + 1 < slots { slot as u8 + 2 } else { 0 };
            }
            let action = self.script.signals[signal_index].actions.get(slot).and_then(|r| r.as_ref()).cloned();
            held = action.is_none();
            let Some(record) = action else { continue; };
            let signal = self.script.signals[signal_index].clone();
            if let Ok(steps) = event_decode::decode(&self.data, &signal, &record) {
                self.actions += 1;
                if let Some((delay, next_pc)) =
                    self.exec_action(&steps, 0, signal_index, word, pos, armed)
                {
                    self.schedule(signal_index, slot, steps, next_pc, delay);
                }
                self.note_once(signal_index, slot);
            }
        }
    }

    fn note_once(&mut self, signal_index: usize, slot: usize) {
        if std::mem::take(&mut self.once) {
            self.spent.insert((signal_index, slot));
        }
    }

    /// Begin the scene with this control word, or say which ones there are.
    pub fn start_scene(&mut self, scene: i16) -> Result<(), Vec<i16>> {
        let controls = self.script.signals.iter().map(|signal| signal.control);
        let found = controls.clone().position(|control| control == scene && scene < 0);
        let at = found.ok_or_else(|| controls.filter(|control| *control < 0).collect::<Vec<_>>())?;
        self.states[at].current_stream = 1;
        Ok(())
    }

    /// Begin a scene from its first slot, unless it is at it.
    fn arm(&mut self, signal_index: usize, desc: u16, armed: &mut Vec<usize>) {
        if let Some(target) = self.event_target(signal_index, Id::Desc(desc))
            && self.states[target].current_stream == 0
        {
            self.states[target].current_stream = 1;
            armed.push(target);
        }
    }

    /// Mark room signal blocks whose trigger face the player crossed this step.
    fn update_trigger_faces(&mut self, position: [i32; 3]) {
        let Some(previous) = self.previous_player.replace(position) else { return; };
        if previous == position || previous == NOWHERE || position == NOWHERE || self.trigger_faces.is_empty() {
            return;
        }
        let mut hit = Vec::new();
        for (offset, face) in &self.trigger_faces {
            if crosses_face(face, previous, position) {
                let block = self.signal_table.saturating_add(usize::from(*offset));
                if let Some(id) = read_u32(&self.data, block + 4) {
                    hit.push((id & 0xFFFF) as u16);
                }
            }
        }
        for id in hit {
            self.fire(id);
        }
    }

    fn schedule(&mut self, signal_index: usize, slot: usize, steps: Vec<Step>, pc: usize, delay: u64) {
        self.pending[signal_index][slot] = Some(Pending {
            steps,
            pc,
            wake_tick: self.ticks.saturating_add(delay),
        });
    }

    /// The unit's terrain groups.
    pub fn terrain(&self) -> &[TerrainGroup] {
        &self.terrain
    }

    /// The place in `terrain` of the group a script of this signal calls `desc`.
    fn terrain_group(&self, signal_index: usize, id: Id) -> Option<usize> {
        let desc = match id {
            Id::Number(id) => return self.terrain.iter().position(|group| group.id == id),
            Id::Desc(desc) if self.elsewhere(signal_index, Kind::TGroup, id).is_none() => desc,
            _ => return None,
        };
        let table = self.script.signals[signal_index].descriptor_table as usize;
        let entry = read_u32(&self.data, table.checked_add(usize::from(desc) * 4)?).filter(|_| table != 0)? as usize;
        if entry == 0 || read_i16(&self.data, entry)? != 4 {
            return None;
        }
        let id = read_i16(&self.data, entry.checked_add(2)?)?;
        self.terrain.iter().position(|group| group.id == id)
    }

    /// Hide (`0x0A`) or show (`0x0B`) a terrain group, which also opens or closes
    /// it, or do only one of both (`0x34`, `0x35`). Not true does the opposite.
    fn set_terrain(&mut self, signal_index: usize, desc: Id, attr: u16, on: bool) {
        let Some((flags, of)) = group_flags(attr) else { return };
        if let Some(group) = self.terrain_group(signal_index, desc) {
            let group = &mut self.terrain[group];
            group.flags = if on == of { group.flags | flags } else { group.flags & !flags };
        }
    }

    /// `0x2C(height, frames)` raises or lowers a group in so many 1/30 s, and
    /// `0x2E` the water with it. `0x2D(height)` and `0x2F(height)` do it at once.
    fn lift_terrain(&mut self, signal_index: usize, desc: Id, attr: u16, numbers: &[i16]) {
        let (Some(group), Some(to)) = (self.terrain_group(signal_index, desc), numbers.first()) else { return };
        let frames = if matches!(attr, 0x2C | 0x2E) { numbers.get(1).copied().unwrap_or(0) } else { 0 };
        let lift = self.lifts.entry(group).or_default();
        *lift = Lift { from: lift.height(), to: i32::from(*to), length: 2 * i32::from(frames), ticks: 0, wet: lift.wet, wets: matches!(attr, 0x2E | 0x2F) };
    }

    /// Put the groups where the scripts and the objects they go with have them.
    fn move_terrain(&mut self) {
        for lift in self.lifts.values_mut() {
            let was = lift.height();
            lift.ticks = (lift.ticks + 1).min(lift.length);
            lift.wet += if lift.wets { lift.height() - was } else { 0 };
        }
        for (index, group) in self.terrain.iter_mut().enumerate() {
            let home = || self.positions.iter().find(|(id, _)| *id == group.follows).map(|(_, home)| *home);
            let gone = (group.follows != 0).then(|| self.here.get(&group.follows).copied().zip(home())).flatten();
            group.offset = gone.map_or([0; 3], |(here, home)| [0, 1, 2].map(|axis| here[axis] - home[axis]));
            group.offset[2] += self.lifts.get(&index).map_or(0, Lift::height);
        }
    }

    /// The record of the object with this id.
    pub fn slot_of(&self, id: u32) -> Option<usize> {
        self.placed.get(&id).map(|placed| placed.slot)
    }

    /// How far the scripts have raised the water.
    pub fn water_rise(&self) -> i32 {
        self.lifts.values().map(|lift| lift.wet).sum()
    }

    /// The height that a script has given the water since the last call.
    pub fn take_water(&mut self) -> Option<i32> {
        self.water.take()
    }

    /// The flags of the groups that scripts changed, and how far they raised
    /// them, with the water or without.
    pub fn changed_groups(&self) -> (BTreeMap<i16, u16>, BTreeMap<i16, (i32, bool)>) {
        let flags = self.terrain.iter().zip(&self.first_flags).filter(|(group, flags)| group.flags != **flags);
        let lifts = self.lifts.iter().map(|(group, lift)| (self.terrain[*group].id, (lift.to, lift.wet != 0 || lift.wets)));
        (flags.map(|(group, _)| (group.id, group.flags)).collect(), lifts.collect())
    }

    /// How many actions the monitors started.
    pub fn actions(&self) -> u64 {
        self.actions
    }

    /// The number of scenes that have begun and are not over.
    pub fn scenes_running(&self) -> usize {
        let scenes = self.script.signals.iter().zip(&self.pending).zip(&self.states);
        scenes.filter(|((signal, pending), state)| signal.control < 0 && (state.current_stream != 0 || pending.iter().any(Option::is_some))).count()
    }

    /// What the scripts asked of the player since the last call.
    pub fn take_player_orders(&mut self) -> Vec<PlayerOrder> {
        std::mem::take(&mut self.player_orders)
    }

    fn set_camera(&mut self, mode: i32, player_pos: [i32; 3]) {
        let home = Home { name: self.name.clone(), origin: self.origin };
        let watched = self.abroad.watched(Some(self), between(player_pos, self.origin, [0; 3]));
        self.abroad.stage.set(mode, home, watched);
    }

    /// What a camera order names: the path of a camera object, or its place.
    /// It can stand in a level next to this one.
    fn track(&mut self, signal_index: usize, desc: u16) -> Option<Track> {
        let id = self.instance_id(signal_index, desc)?;
        let Some(home) = self.instance_position(signal_index, desc) else {
            return self.next_levels.camera(id, &self.bigfile);
        };
        let path = self.placed.get(&id).and_then(|placed| placed.campath.clone());
        Some(Track { path, home, behind: None })
    }

    fn order_camera(&mut self, order: CameraOrder) {
        self.player_orders.push(PlayerOrder::Camera(order, self.abroad.stage.slowness == 0));
    }

    fn authored_vars(&self, event: usize) -> [i16; 5] {
        let at = self.script.signals.get(event).map(|signal| signal.signal_offset as usize + 6);
        std::array::from_fn(|index| at.and_then(|at| read_i16(&self.data, at + index * 2)).unwrap_or(0))
    }

    /// The variables of the events that are not as the unit has them.
    pub fn changed_vars(&self) -> BTreeMap<usize, [i16; 5]> {
        let vars = self.states.iter().map(|state| state.vars).enumerate();
        vars.filter(|(event, vars)| *vars != self.authored_vars(*event)).collect()
    }

    /// How a saved game left the unit.
    pub fn recall(&mut self, memory: &UnitMemory) {
        for (event, vars) in &memory.vars {
            if let Some(state) = self.states.get_mut(*event) {
                state.vars = *vars;
            }
        }
        for group in &mut self.terrain {
            group.flags = memory.groups.get(&group.id).copied().unwrap_or(group.flags);
        }
        for (index, group) in self.terrain.iter().enumerate() {
            if let Some((to, wets)) = memory.lifts.get(&group.id).copied() {
                self.lifts.insert(index, Lift { from: to, to, wet: if wets { to } else { 0 }, wets, ..Lift::default() });
            }
        }
        // What is gone was there.
        let gone = self.placed.iter().filter(|(_, placed)| memory.gone.contains(&placed.slot));
        self.met.extend(gone.map(|(id, _)| (*id, false)));
    }

    /// The number of the object of a record.
    pub fn number_of(&self, slot: usize) -> Option<u32> {
        self.placed.iter().find(|(_, placed)| placed.slot == slot).map(|(number, _)| *number)
    }

    /// Whether the warp gate of the unit is on: variable 0 of event 1.
    pub fn gate_awake(&self) -> bool {
        self.script.signals.iter().zip(&self.states).any(|(signal, state)| signal.control == 1 && state.vars[0] == 1)
    }

    /// Where something waits only for the action button, by the scripts.
    pub fn to_use(&self) -> Option<[i32; 3]> {
        self.to_use
    }

    /// The advice that the scripts leave on the screen.
    pub fn hint(&self) -> Option<Hint> {
        self.hint
    }

    /// `game.8E = n` shows an advice, `game.9C = n` takes that one away once it
    /// is all there.
    fn order_hint(&mut self, attr: u16, value: i32) {
        match (attr, &mut self.hint) {
            (0x8E, hint) => *hint = Some(Hint::new(value, self.view.unit)),
            (0x9C, Some(hint)) if hint.number == value => hint.leave(),
            (0x93, Some(hint)) => hint.leave(),
            _ => {}
        }
    }

    /// An order for the player with a place or a way to look.
    fn order_player(&mut self, attr: u16, value: &Val) {
        self.player_orders.push(match (attr, value) {
            (0x4C, Val::Vec3(place)) => PlayerOrder::Place(*place),
            (0x4B, Val::Vec3(place)) => PlayerOrder::Walk(*place),
            (0x72, Val::Vec3(place)) => PlayerOrder::Go(*place),
            (0x7B, Val::Vec3(place)) => PlayerOrder::TurnTo(*place),
            (0x4D, Val::Facing(yaw, _)) => PlayerOrder::Face(raziels_angle(*yaw)),
            (0x50, Val::Facing(yaw, _)) => PlayerOrder::Turn(raziels_angle(*yaw)),
            (0x20, Val::Num(3)) => PlayerOrder::Stand,
            (0x53, Val::Vec3(place)) => PlayerOrder::Look(*place),
            (0x54, value) if !matches!(value, Val::Num(0)) => PlayerOrder::LookAway,
            // The world changes for him, whatever keeps him from it.
            (0x14, value) => PlayerOrder::Shift(if matches!(value, Val::Num(0)) { Plane::Material } else { Plane::Spectral }),
            (0x15, value) => PlayerOrder::Shift(if matches!(value, Val::Num(0)) { Plane::Spectral } else { Plane::Material }),
            (0xA5, value) => PlayerOrder::Still(!matches!(value, Val::Num(0))),
            (0x20, Val::Num(1)) => PlayerOrder::Push,
            (0x20, Val::Num(2)) => PlayerOrder::LetGo,
            (0x20, Val::Num(4)) => PlayerOrder::Faint,
            (0x5B, &Val::Num(group)) if group >= 0 => PlayerOrder::Light(group as u8),
            (0x5C, &Val::Num(group)) if group >= 0 => PlayerOrder::SpectralLight(group as u8),
            (0x67, value) => PlayerOrder::Floor(!matches!(value, Val::Num(0))),
            (0x6C, &Val::Num(degrees)) => PlayerOrder::Steepest(Some(degrees)),
            (0x6D, _) => PlayerOrder::Steepest(None),
            (0x6E, _) => PlayerOrder::Perish,
            // `player.6F = n` gives the ability bit `1 << n`.
            (0x6F, &Val::Num(bit)) if (0..32).contains(&bit) => PlayerOrder::Ability(bit as u8),
            _ => return,
        });
    }

    /// An order for an object. What one puts in its place, the next script reads.
    fn order_cast(&mut self, id: u32, attr: u16, value: &Val) {
        let target = if let (0xA3, Val::Obj(Kind::Instance, Id::Object(target))) = (attr, value) { self.placed.get(target).map(|target| target.slot) } else { None };
        let Some(placed) = self.placed.get_mut(&id) else { return };
        let on = !matches!(value, Val::Num(0));
        let mut orders = Vec::new();
        match (attr, value) {
            (0x0A | 0x0B, _) => orders.extend([CastOrder::Draw(on == (attr == 0x0B)), CastOrder::Solid(on == (attr == 0x0B))]),
            // Make one that waited for a script.
            (0x3E, _) => orders.push(CastOrder::Appear),
            (0x34, _) => orders.push(CastOrder::Draw(!on)),
            (0x35, _) => orders.push(CastOrder::Solid(!on)),
            (0x4C, Val::Vec3(place)) => {
                self.here.insert(id, *place);
                orders.push(CastOrder::Place(*place));
            }
            (0x4D, Val::Facing(rotation, _)) => {
                placed.rotation = *rotation;
                self.turned.insert(id, *rotation);
                orders.push(CastOrder::Face(*rotation));
            }
            (0x4B | 0x72, Val::Vec3(place)) => {
                self.here.insert(id, *place);
                orders.push(CastOrder::Walk(*place));
            }
            (0x50, Val::Facing(rotation, _)) => {
                placed.rotation = *rotation;
                self.turned.insert(id, *rotation);
                orders.push(CastOrder::Turn(rotation[2]));
            }
            (0x53, Val::Vec3(place)) => orders.push(CastOrder::Look(Some(*place))),
            (0x54, _) if on => orders.push(CastOrder::Look(None)),
            (0x4E | 0x4F, _) => orders.push(CastOrder::Take(on == (attr == 0x4E))),
            (0x5B, &Val::Num(group)) if group >= 0 => orders.push(CastOrder::Light(group as u8)),
            (0x5C, &Val::Num(group)) if group >= 0 => orders.push(CastOrder::SpectralLight(group as u8)),
            (0x67, _) => orders.push(CastOrder::Floor(on)),
            (0x04, Val::Num(0)) => {
                self.met.remove(&id);
                orders.push(CastOrder::Forgive);
            }
            (0x04, &Val::Num(way)) if way >= 0x100 => orders.extend(u8::try_from(way - 0x100).ok().map(CastOrder::Perish)),
            (0x04, &Val::Num(way)) => orders.extend(u8::try_from(way).ok().filter(|way| *way < 7).map(CastOrder::End)),
            (0x37, &Val::Num(number)) => orders.extend(u8::try_from(number).ok().map(CastOrder::Effect)),
            (0x36, &Val::Num(way)) => orders.extend(u8::try_from(way).ok().filter(|way| *way < 4).map(CastOrder::Shove)),
            (0x33, &Val::Num(what)) => {
                orders.push(CastOrder::Tell(what));
                // They ask for the answer at once.
                if let Some(tells) = self.tells.get_mut(&id).filter(|_| what == 3) {
                    tells[0] = tells[1];
                }
            }
            // Fire at Raziel or at an object, and stop.
            (0xA3, Val::Obj(Kind::Instance, Id::Player)) => orders.push(CastOrder::Tell(3)),
            (0xA3, _) => orders.extend(target.map(CastOrder::FireAt)),
            (0xA4, _) => orders.push(CastOrder::Tell(4)),
            (0x40, _) => orders.push(CastOrder::Strengthen(on)),
            _ => {}
        }
        self.cast_orders.extend(orders.into_iter().map(|order| (placed.slot, order)));
    }

    /// What the scripts asked of the placed objects since the last call, by the
    /// place of their records.
    pub fn take_cast_orders(&mut self) -> Vec<(usize, CastOrder)> {
        std::mem::take(&mut self.cast_orders)
    }

    /// Put together or play a clip of the player or of an object. Playing it
    /// leaves nothing for the next one.
    fn order_clip(&mut self, who: u32, attr: u16, value: Option<&Val>, signal_index: usize) {
        match (attr, value) {
            (0x65, Some(value @ (Val::Obj(Kind::Instance, _) | Val::Name(_)))) => {
                let host = match value {
                    Val::Obj(_, id) => self.name_of(signal_index, *id),
                    Val::Name(name) => name.clone(),
                    _ => None,
                };
                self.clips.entry(who).or_default().host = host;
            }
            (0x1E, Some(Val::Num(clip))) => self.clips.entry(who).or_default().clip = usize::try_from(*clip).unwrap_or(0),
            // In frames of 1/30 s.
            (0x0F | 0x28, Some(Val::Num(start))) => self.clips.entry(who).or_default().start = u16::try_from(start.saturating_mul(100)).unwrap_or(0),
            (0x66, Some(Val::Num(frames))) => self.clips.entry(who).or_default().blend = (*frames).clamp(0, 255) as u8,
            (0x0D | 0x0E | 0x29 | 0x2A | 0x6B, _) => {
                let clip = self.clips.remove(&who).unwrap_or_default();
                let stop = attr != 0x2A && attr != 0x6B && (attr == 0x0E) != matches!(value, Some(Val::Num(0)));
                let clip = SceneClip { looping: attr == 0x2A, still: attr == 0x6B, ..clip };
                if who == PLAYER {
                    self.player_orders.extend((!stop).then_some(PlayerOrder::Clip(clip)));
                } else if let Some(placed) = self.placed.get(&who) {
                    let order = if stop { CastOrder::Stop } else { CastOrder::Clip(clip) };
                    self.cast_orders.push((placed.slot, order));
                }
            }
            _ => {}
        }
    }

    /// Start a line. Returns how long to wait first when one still plays.
    fn speak(&mut self, id: i32) -> Option<u64> {
        if let Some(left) = self.abroad.stage.speaks_for() {
            return Some(left);
        }
        if self.voices.as_ref().is_some_and(Voices::outdated) {
            self.voices = None;
        }
        let line = self.voices.get_or_insert_with(|| Voices::beside(&self.bigfile)).line(id);
        if let Some((path, ticks)) = line {
            self.abroad.stage.speak(ticks);
            self.player_orders.push(PlayerOrder::Voice(path));
        }
        None
    }

    /// Resolve a type-3 Event descriptor of `signal_index`: the target signal
    /// whose file `control` word matches the descriptor's `+2` value.
    fn event_target(&self, signal_index: usize, id: Id) -> Option<usize> {
        let desc = match id {
            Id::Number(control) => return self.script.signals.iter().position(|signal| signal.control == control),
            Id::Desc(desc) if self.elsewhere(signal_index, Kind::Event, id).is_none() => desc,
            _ => return None,
        };
        let signal = &self.script.signals[signal_index];
        let table = signal.descriptor_table as usize;
        if table == 0 {
            return None;
        }
        let entry = read_u32(&self.data, table.checked_add(usize::from(desc) * 4)?)? as usize;
        if entry == 0 || read_i16(&self.data, entry)? != 3 {
            return None;
        }
        let control = read_i16(&self.data, entry.checked_add(2)?)?;
        self.script
            .signals
            .iter()
            .position(|candidate| candidate.control == control && candidate.signal_offset != signal.signal_offset)
            .or_else(|| self.script.signals.iter().position(|candidate| candidate.control == control))
    }

    /// The authored id of the object a script of this signal calls `desc`. Every
    /// signal numbers its objects on its own.
    fn instance_id(&self, signal_index: usize, desc: u16) -> Option<u32> {
        let table = self.script.signals[signal_index].descriptor_table as usize;
        if table == 0 {
            return None;
        }
        let entry = read_u32(&self.data, table.checked_add(usize::from(desc) * 4)?)? as usize;
        if entry == 0 || read_i16(&self.data, entry)? != 1 {
            return None;
        }
        read_u32(&self.data, entry.checked_add(8)?)
    }

    fn instance_key(&self, signal_index: usize, id: Id) -> Option<u32> {
        match id {
            Id::Player => Some(PLAYER),
            Id::Desc(desc) => Some(self.instance_id(signal_index, desc).unwrap_or(1 << 31 | u32::from(desc))),
            Id::Object(id) => Some(id),
            _ => None,
        }
    }

    /// Ask the sound named last for something. A false value asks the opposite.
    fn order_sound(&mut self, signal_index: usize, id: Id, attr: u16, inline: &[i16], holds: bool) {
        let change = match (attr, inline) {
            (0x0D, _) => if holds { Change::On } else { Change::Off },
            (0x0E, _) => if holds { Change::Off } else { Change::On },
            (0x7F, &[by, frames]) => Change::Volume(by.into(), frames.into()),
            (0x80, &[by, frames]) => Change::Pitch(by.into(), frames.into()),
            _ => return,
        };
        let maker = match self.instance_key(signal_index, id) {
            Some(PLAYER) => Maker::Player,
            Some(id) => self.placed.get(&id).map_or(Maker::Spot(id), |placed| Maker::Placed(placed.slot)),
            None => return,
        };
        self.sound_orders.push((maker, self.sound, change));
    }

    /// What the scripts asked of the sounds since the last call.
    pub fn take_sound_orders(&mut self) -> Vec<SoundOrder> {
        std::mem::take(&mut self.sound_orders)
    }

    /// The music modifiers the scripts turned on (`game.87`) or off
    /// (`game.88`) since the last call.
    pub fn take_music_orders(&mut self) -> Vec<(usize, bool)> {
        std::mem::take(&mut self.music_orders)
    }

    /// Work a door or switch from a script. A false value asks the opposite.
    fn order(&mut self, instance: u32, attr: u16, holds: bool) {
        let order = match (attr, holds) {
            (0x24, true) | (0x25, false) => Order::On,
            (0x25, true) | (0x24, false) => Order::Off,
            (0x26, true) | (0x27, false) => Order::Disable,
            (0x27, true) | (0x26, false) => Order::Enable,
            _ => return,
        };
        if self.switches.contains_key(&instance) {
            self.orders.push((instance, order));
        }
    }

    /// What the scripts asked of doors and switches since the last call.
    pub fn take_orders(&mut self) -> Vec<(u32, Order)> {
        std::mem::take(&mut self.orders)
    }

    /// Tell the object whose path `target` names what to do. It does so at once
    /// for what the script reads next.
    fn order_path(&mut self, target: &Val, value: Option<i32>, signal_index: usize) {
        let Some((id, attrs)) = spline_of(target) else { return };
        let Some(id) = self.object_id(signal_index, id) else { return };
        let Some(mover) = self.movers.get_mut(&id) else { return };
        for order in path_orders(&attrs, value) {
            mover.obey(order);
            self.path_orders.push((id, order));
        }
    }

    /// The record of the object that the scripts call by this number.
    pub fn record_of(&self, number: u32) -> Option<usize> {
        self.placed.get(&number).map(|placed| placed.slot)
    }

    /// What the scripts asked of the objects on paths since the last call.
    pub fn take_path_orders(&mut self) -> Vec<(u32, PathOrder)> {
        std::mem::take(&mut self.path_orders)
    }

    /// The numbers behind `==`: bits hold a number, everything else equals it.
    fn equal(a: &Val, b: &Val) -> Option<bool> {
        match (a, b) {
            (Val::Num(a), Val::Num(b)) => Some(a == b),
            (Val::Bits(a), Val::Num(b)) | (Val::Num(b), Val::Bits(a)) => Some(a & b == *b),
            (Val::Flags(a), Val::Num(b)) | (Val::Num(b), Val::Flags(a)) => Some(u32::try_from(*b).is_ok_and(|b| b < 32 && a >> b & 1 != 0)),
            (Val::Around(way), Val::Num(b)) | (Val::Num(b), Val::Around(way)) => Some(i32::from(*way != 0) == *b),
            (Val::Group(a), Val::Group(b)) => Some(a == b),
            (Val::Vec3(a), Val::Vec3(b) | Val::Near(b, _)) => Some(Reach::DEFAULT.holds(*a, *b)),
            (Val::Near(a, reach), Val::Vec3(b) | Val::Near(b, _)) => Some(reach.holds(*a, *b)),
            (Val::Facing(a, one), Val::Facing(b, other)) => Some(same_turn(*a, *b, one.or(*other))),
            _ => None,
        }
    }

    fn instance_position(&self, signal_index: usize, desc: u16) -> Option<[i32; 3]> {
        self.object_position(self.instance_id(signal_index, desc)?)
    }

    fn object_position(&self, object: u32) -> Option<[i32; 3]> {
        if let Some(here) = self.here.get(&object) {
            return Some(*here);
        }
        self.positions.iter().find(|(id, _)| *id == object).map(|(_, position)| *position)
    }

    fn object_id(&self, signal_index: usize, id: Id) -> Option<u32> {
        match id {
            Id::Desc(desc) => self.instance_id(signal_index, desc),
            Id::Object(id) => Some(id),
            _ => None,
        }
    }

    /// The objects that a value speaks of when it speaks of several: all those
    /// of a name in the unit that the descriptor tells, or in all when it tells none,
    /// or the ones an earlier clause found.
    fn several(&self, val: &Val, signal_index: usize, found: &[Vec<u32>]) -> Option<Vec<u32>> {
        match val {
            Val::Attr { target, .. } => self.several(target, signal_index, found),
            Val::Obj(Kind::List, Id::List(clause)) => Some(found.get(usize::from(*clause)).cloned().unwrap_or_default()),
            Val::Obj(Kind::SubList, Id::Desc(desc)) => {
                let table = self.script.signals[signal_index].descriptor_table as usize;
                let entry = read_u32(&self.data, table.checked_add(usize::from(*desc) * 4)?).filter(|_| table != 0)? as usize;
                let name = self.data.get(read_u32(&self.data, entry.checked_add(8)?)? as usize..)?;
                let name = name.split(|byte| matches!(byte, 0 | b'?')).next()?;
                let named = self.placed.iter().filter(|(id, placed)| {
                    placed.name.as_bytes().eq_ignore_ascii_case(name) && self.met.get(id) != Some(&false) && !self.visitors.contains_key(id)
                });
                let mut ids: Vec<_> = named.map(|(id, placed)| (placed.slot, *id)).collect();
                ids.sort_unstable();
                let everywhere = matches!(read_u32(&self.data, entry.checked_add(4)?)?, 0 | ANY_UNIT);
                let visitors = self.visitors.iter().filter(|(_, visitor)| everywhere && visitor.as_bytes().eq_ignore_ascii_case(name));
                Some(ids.into_iter().map(|(_, id)| id).chain(visitors.map(|(id, _)| *id)).collect())
            }
            _ => None,
        }
    }

    /// Compare what several objects have with something: those for which it is
    /// true. `!=` is only true when it is for all of them.
    fn those(&self, many: (&Val, Vec<u32>), other: &Val, equal: bool, signal_index: usize, word: i32, player_pos: [i32; 3]) -> Option<Vec<u32>> {
        let (val, ids) = many;
        let other = self.resolve(other, signal_index, word, player_pos)?;
        let holds = |id: &u32| {
            let one = self.resolve(&one_of(val, *id), signal_index, word, player_pos)?;
            Some(Self::equal(&one, &other)? == equal)
        };
        let all = ids.len();
        let those: Vec<_> = ids.into_iter().filter(|id| holds(id) == Some(true)).collect();
        Some(if equal || those.len() == all { those } else { Vec::new() })
    }

    fn resolve(&self, val: &Val, signal_index: usize, word: i32, player_pos: [i32; 3]) -> Option<Val> {
        if self.lacks(val, signal_index) {
            return None;
        }
        match val {
            Val::Num(_) | Val::Bits(_) | Val::Flags(_) | Val::Group(_) | Val::Name(_) | Val::Around(_) | Val::Vec3(_) | Val::Facing(..) | Val::Near(..) | Val::Obj(_, _) => Some(val.clone()),
            Val::Attr { target, attr, inline } => {
                let base = match &**target {
                    // Some things are known of an object that is not there.
                    Val::Obj(kind, id) => Val::Obj(*kind, *id),
                    target => self.resolve(target, signal_index, word, player_pos)?,
                };
                let (kind, id) = match base {
                    Val::Obj(kind, id) => (kind, id),
                    Val::Vec3(at) | Val::Near(at, _) if matches!(attr, 6..=8) => return Some(Val::Num(at[usize::from(attr - 6)])),
                    Val::Vec3(at) | Val::Near(at, _) => return Reach::new(*attr, inline).map(|reach| Val::Near(at, reach)),
                    Val::Around(way) if matches!(attr, 0x3A | 0x3B) => return Some(Val::Num(i32::from(way == if *attr == 0x3A { -1 } else { 1 }))),
                    Val::Facing(rotation, _) if matches!(attr, 6..=8 | 0x60..=0x62) => return Some(Val::Facing(rotation, Some(*attr))),
                    _ => return None,
                };
                if let Some((unit, id)) = self.elsewhere(signal_index, kind, id) {
                    let what = Val::Attr { target: Box::new(Val::Obj(kind, id)), attr: *attr, inline: inline.clone() };
                    let read = self.read_abroad(unit, &what, word, player_pos);
                    // What is not loaded is in no unit.
                    return read.or_else(|| (kind == Kind::Instance && *attr == 0x97).then_some(Val::Num(0)));
                }
                match (kind, *attr, id) {
                    (Kind::Game, 0x1B, _) => Some(Val::Bits(word)),
                    (Kind::VmObject, attr, id) => self.morphs[self.morph(signal_index, id)?].read(attr).map(Val::Num),
                    (Kind::Camera, 0x10, _) => Some(Val::Num(self.abroad.stage.mode)),
                    (Kind::Camera, 0x75, _) => Some(Val::Num(i32::from(self.abroad.stage.shot.as_ref().is_none_or(Shot::over)))),
                    (Kind::Camera, 0x43, _) => Some(Val::Num(self.abroad.stage.slowness)),
                    (Kind::Camera, 0x46, _) => Some(Val::Num(self.abroad.stage.tilt)),
                    (Kind::Camera, 0x68 | 0x69, _) => Some(Val::Num(self.abroad.stage.roll_to)),
                    (Kind::Camera, 0x47, _) => Some(Val::Num(self.abroad.stage.distance)),
                    // What is near him to use is only known in part.
                    (Kind::Game, 0x9A, _) => Some(Val::Flags(self.view.near)),
                    (Kind::Game, 0x9B, _) => Some(Val::Flags(self.view.done)),
                    (Kind::Game, 0x01, _) => Some(Val::Num((self.ticks / 2) as i32)),
                    (Kind::Game, 0x02, _) => Some(Val::Num(match self.hour {
                        Phase::Dawn => 1,
                        Phase::Day => 2,
                        Phase::Dusk => 3,
                        Phase::Night => 4,
                    })),
                    // A number by chance, from the first to under the second.
                    (Kind::Game, 0x5A, _) => {
                        let [from, to] = inline[..] else { return None };
                        let next = self.chance.get().wrapping_mul(0x41C6_4E6D).wrapping_add(0x3039 + self.ticks as u32);
                        self.chance.set(next);
                        Some(Val::Num(i32::from(from) + (next >> 16) as i32 % (i32::from(to) - i32::from(from)).max(1)))
                    }
                    (Kind::Game, 0x78, _) => Some(Val::Num(i32::from(self.abroad.stage.speaks_for().is_none()))),
                    (Kind::Game, 0x9D, _) => Some(Val::Num(self.hint.map_or(-1, |hint| hint.number))),
                    (Kind::Game, attr, _) if attr != 0x42 => {
                        let key = (attr, inline.clone());
                        Some(Val::Num(self.game_values.get(&key).copied().unwrap_or(0)))
                    }
                    // A unit that does not see him has no place for him.
                    (Kind::Instance, 5, Id::Player) => Some(Val::Vec3(player_pos)).filter(|_| player_pos[0] > NOWHERE[0] / 2),
                    (Kind::Instance, 5, Id::Desc(desc)) => self.instance_position(signal_index, desc).map(Val::Vec3),
                    (Kind::Instance, 5, Id::Object(id)) => self.object_position(id).map(Val::Vec3),
                    (Kind::Instance, 9, Id::Desc(_) | Id::Object(_)) => {
                        let id = self.object_id(signal_index, id)?;
                        let turned = self.turned.get(&id).copied().or_else(|| self.placed.get(&id).map(|placed| placed.rotation));
                        turned.map(|rotation| Val::Facing(rotation, None))
                    }
                    (Kind::Instance, 0x12, Id::Player) => Some(Val::Bits(self.view.water)),
                    (Kind::Instance, 0x89, Id::Player) => Some(Val::Flags(self.view.abilities)),
                    // The original tells three kinds of things apart; no level does.
                    (Kind::Instance, 0xA1, Id::Player) => Some(Val::Num(i32::from(self.view.carries))),
                    (Kind::Instance, 0x13, Id::Player) => Some(Val::Flags(self.view.doing)),
                    (Kind::Instance, 0x2B, Id::Player) => Some(Val::Group(self.ground)),
                    (Kind::Instance, 0x97, Id::Player) => self.view.unit.map(|unit| Val::Num(unit.into())),
                    (Kind::Instance, 0x97, Id::Desc(_) | Id::Object(_)) => {
                        let there = self.met.get(&self.object_id(signal_index, id)?) == Some(&true);
                        Some(Val::Num(self.unit.filter(|_| there).map_or(0, i32::from)))
                    }
                    (Kind::Instance, 0x9F, Id::Player) => Some(Val::Num(i32::from(self.view.full))),
                    // It was there, and it is no more: dead, broken or eaten.
                    (Kind::Instance, 0x92, Id::Desc(_) | Id::Object(_)) => {
                        let id = self.object_id(signal_index, id)?;
                        Some(Val::Num(i32::from(self.met.get(&id) == Some(&false))))
                    }
                    (Kind::Instance, 0x39, Id::Desc(_) | Id::Object(_)) => {
                        let id = self.object_id(signal_index, id)?;
                        Some(Val::Around(self.around.get(&id).copied().unwrap_or(0)))
                    }
                    (Kind::Instance, STRUCK | FORCED, Id::Desc(_) | Id::Object(_)) => Some(self.mark(Kind::Instance, self.object_id(signal_index, id)?, *attr)),
                    // The number of the clip it plays, its frame, and that it does.
                    (Kind::Animate, 0x1E, Id::Desc(_) | Id::Object(_)) => self.playing.get(&self.object_id(signal_index, id)?).map(|[clip, _]| Val::Num(*clip)),
                    (Kind::Animate, 0x0F | 0x28, Id::Desc(_) | Id::Object(_)) => self.playing.get(&self.object_id(signal_index, id)?).map(|[_, frame]| Val::Num(*frame)),
                    (Kind::Animate, 0x0D | 0x29, _) => Some(Val::Num(0)),
                    (Kind::Animate, 0x0E, _) => Some(Val::Num(1)),
                    // A creature without health that is still to be sucked in.
                    (Kind::Instance, 0xA0, Id::Desc(_) | Id::Object(_)) => {
                        Some(Val::Num(i32::from(self.weak.contains(&self.object_id(signal_index, id)?))))
                    }
                    // Dead, with its body there or not.
                    (Kind::Instance, 0xA6, Id::Desc(_) | Id::Object(_)) => {
                        let id = self.object_id(signal_index, id)?;
                        let lies = self.fates.get(&id).is_some_and(|(dead, _)| *dead);
                        Some(Val::Num(i32::from(lies || self.met.get(&id) == Some(&false))))
                    }
                    // A monster that lies dead, and one that is dying.
                    (Kind::Instance, 0x8B | 0xA7, Id::Desc(_) | Id::Object(_)) => {
                        let (dead, dying) = self.fates.get(&self.object_id(signal_index, id)?)?;
                        Some(Val::Num(i32::from(if *attr == 0x8B { *dead } else { *dying })))
                    }
                    // Which world he is in. While it changes he is in neither.
                    (Kind::Instance, 0x14, Id::Player) => Some(Val::Num(i32::from(self.settled == Some(Plane::Spectral)))),
                    (Kind::Instance, 0x15, Id::Player) => Some(Val::Num(i32::from(self.settled == Some(Plane::Material)))),
                    (Kind::Instance, attr, id) => {
                        let key = self.instance_key(signal_index, id)?;
                        if let (0x38, Some([bits, _])) = (attr, self.tells.get(&key)) {
                            return Some(Val::Num(*bits));
                        }
                        if let (0x79, Some((worked, noticed))) = (attr, self.worked.get(&key)) {
                            let before = if self.peeks.get() { noticed.get() } else { noticed.replace(*worked) };
                            return Some(Val::Num(i32::from(before != *worked)));
                        }
                        if let Some(value) = self.switches.get(&key).and_then(|state| switch_reads(*state, attr)) {
                            return Some(Val::Num(value));
                        }
                        if let Some(value) = self.looks.get(&key).and_then(|part| part_reads(part, attr)) {
                            return Some(Val::Num(value));
                        }
                        if let Some(value) = self.instance_values.get(&(key, attr, inline.clone())) {
                            return Some(Val::Num(*value));
                        }
                        // He used it with what he held, in its first or second way.
                        let id = self.object_id(signal_index, id).filter(|_| crate::switch_data::MARKS.contains(&attr))?;
                        Some(self.mark(Kind::Instance, id, attr))
                    }
                    (Kind::Event, 3, id) => {
                        let index = usize::try_from(*inline.first()?).ok()?;
                        if index >= 5 {
                            return None;
                        }
                        let target = self.event_target(signal_index, id)?;
                        Some(Val::Num(i32::from(self.states[target].vars[index])))
                    }
                    (Kind::Spline, attr, id) => {
                        path_reads(self.movers.get(&self.object_id(signal_index, id)?)?, attr).map(Val::Num)
                    }
                    (Kind::Signal, 0x32, Id::Desc(desc)) => {
                        let key = (signal_index, desc, 0x32, inline.clone());
                        if let Some(value) = self.signal_values.get(&key) {
                            return Some(Val::Num(*value));
                        }
                        let signal = &self.script.signals[signal_index];
                        let table = signal.descriptor_table as usize;
                        let entry = read_u32(&self.data, table.checked_add(usize::from(desc) * 4)?)? as usize;
                        if entry == 0 || read_i16(&self.data, entry)? != 6 {
                            return None;
                        }
                        let id = read_i16(&self.data, entry.checked_add(2)?)? as u16;
                        self.signal_blocks.get(&id).map(|flag| Val::Num(*flag))
                    }
                    // Another unit asks: it may come after this one was done.
                    (Kind::Signal, 0x32, Id::Number(number)) => {
                        let number = number as u16;
                        let flag = self.signal_blocks.get(&number).copied()?;
                        Some(Val::Num(flag | i32::from(self.faded.contains(&number))))
                    }
                    (Kind::TGroup, STRUCK | FORCED, id) => Some(self.mark(Kind::TGroup, self.terrain_group(signal_index, id)? as u32, *attr)),
                    (Kind::TGroup, attr, id) => {
                        let (flags, of) = group_flags(attr)?;
                        let group = self.terrain[self.terrain_group(signal_index, id)?];
                        Some(Val::Num(i32::from((group.flags & flags == flags) == of)))
                    }
                    (Kind::Signal, attr, Id::Desc(desc)) => {
                        let key = (signal_index, desc, attr, inline.clone());
                        self.signal_values.get(&key).map(|value| Val::Num(*value))
                    }
                    _ => None,
                }
            }
        }
    }

    /// Whether he left this mark on something. It is taken off as it is read,
    /// unless an earlier clause has failed: the original does not get here then.
    fn mark(&self, kind: Kind, number: u32, attr: u16) -> Val {
        let (mark, mut struck) = ((kind, number, attr), self.struck.borrow_mut());
        Val::Num(i32::from(if self.peeks.get() { struck.contains(&mark) } else { struck.remove(&mark) }))
    }

    /// Whether this is about an object that is not there. Of those only a few
    /// things are known.
    fn lacks(&self, val: &Val, signal_index: usize) -> bool {
        match val {
            Val::Attr { target, attr, .. } => match &**target {
                // One that is gone for good is not made again.
                Val::Obj(Kind::Instance, id) if *attr == 0x3E => self.object_id(signal_index, *id).is_some_and(|id| self.gone.contains(&id)),
                Val::Obj(Kind::Instance, _) if OF_RECORDS.contains(attr) => false,
                target => self.lacks(target, signal_index),
            },
            Val::Obj(Kind::Instance | Kind::Spline | Kind::Animate | Kind::Sound, id @ (Id::Desc(_) | Id::Object(_))) => {
                self.object_id(signal_index, *id).is_some_and(|id| self.absent.contains(&id))
            }
            _ => false,
        }
    }

    /// What an object itself counts as next to `==`: a terrain group its id, a
    /// unit its number.
    fn comparable(&self, val: Val, signal_index: usize) -> Option<Val> {
        let Val::Obj(kind @ (Kind::TGroup | Kind::Ins1), Id::Desc(desc)) = val else { return Some(val) };
        if kind == Kind::TGroup {
            let group = self.terrain.get(self.terrain_group(signal_index, Id::Desc(desc))?)?;
            return Some(Val::Group(Some(group.id)));
        }
        let table = self.script.signals.get(signal_index)?.descriptor_table as usize;
        let entry = read_u32(&self.data, table.checked_add(usize::from(desc) * 4)?)? as usize;
        read_u32(&self.data, entry.checked_add(4)?).map(|unit| Val::Num((unit as i16).into()))
    }

    /// Binary stack math (operation ids from the original handler: 1 add,
    /// 2 sub, 3 mul, 4 div, 5 mod, 6 gt, 7 lt, 8 ge, 9 le, 10 eq, 11 ne,
    /// 12 bit-and).
    fn math(&self, op: u8, a: &Val, b: &Val, signal_index: usize, word: i32, player_pos: [i32; 3]) -> Option<Val> {
        let a = self.resolve(a, signal_index, word, player_pos)?;
        let b = self.resolve(b, signal_index, word, player_pos)?;
        if let (10 | 11, Some(equal)) = (op, Self::equal(&a, &b)) {
            return Some(Val::Num(i32::from(equal == (op == 10))));
        }
        match (a, b) {
            (Val::Num(a) | Val::Bits(a), Val::Num(b) | Val::Bits(b)) => Some(Val::Num(match op {
                1 => a.wrapping_add(b),
                2 => a.wrapping_sub(b),
                3 => a.wrapping_mul(b),
                4 => if b == 0 { 0 } else { a / b },
                5 => if b == 0 { 0 } else { a.rem_euclid(b) },
                6 => i32::from(a > b),
                7 => i32::from(a < b),
                8 => i32::from(a >= b),
                9 => i32::from(a <= b),
                12 => i32::from(a & b != 0),
                _ => return None,
            })),
            (Val::Vec3(a), Val::Vec3(b)) if op == 1 => Some(Val::Vec3([0, 1, 2].map(|i| a[i].wrapping_add(b[i])))),
            (Val::Vec3(a), Val::Vec3(b)) if op == 2 => Some(Val::Vec3([0, 1, 2].map(|i| a[i].wrapping_sub(b[i])))),
            _ => None,
        }
    }

    /// Evaluate a condition record: its `apply` comparisons are ANDed. Any
    /// unsupported attribute/comparison fails closed (`false`).
    #[cfg(test)]
    fn eval_condition(&self, steps: &[Step], signal_index: usize, word: i32, player_pos: [i32; 3]) -> bool {
        self.weigh(steps, signal_index, word, player_pos).is_some_and(|weighed| weighed.misses == 0)
    }

    /// Go through a condition record. `None` when it cannot be told.
    fn weigh(&self, steps: &[Step], signal_index: usize, word: i32, player_pos: [i32; 3]) -> Option<Weighed> {
        let weighed = self.weigh_clauses(steps, signal_index, word, player_pos);
        self.peeks.set(false);
        weighed
    }

    fn weigh_clauses(&self, steps: &[Step], signal_index: usize, word: i32, player_pos: [i32; 3]) -> Option<Weighed> {
        let mut stack: Vec<Val> = Vec::new();
        let mut weighed = Weighed::default();
        for step in steps {
            match &step.op {
                StepOp::PushObj { index, kind } => stack.push(Val::Obj(*kind, Id::Desc(*index))),
                StepOp::PushGame => stack.push(Val::Obj(Kind::Game, Id::Game)),
                StepOp::PushPlayer => stack.push(Val::Obj(Kind::Instance, Id::Player)),
                StepOp::PushList(index) => stack.push(Val::Obj(Kind::List, Id::List(*index))),
                StepOp::PushConst(value) => stack.push(Val::Num(i32::from(*value))),
                StepOp::Attr { attr, inline, .. } => {
                    let top = stack.pop()?;
                    if let Val::Obj(kind, id) = top
                        && let Some(next) = crate::event_decode::attr_kind_transform(kind, *attr)
                    {
                        stack.push(Val::Obj(next, id));
                    } else {
                        stack.push(Val::Attr { target: Box::new(top), attr: *attr, inline: inline.clone() });
                    }
                }
                StepOp::Compare(op) => {
                    let (b, a) = (stack.pop()?, stack.pop()?);
                    let many = [(&a, &b), (&b, &a)].into_iter().find_map(|(many, other)| Some((many, self.several(many, signal_index, &weighed.found)?, other)));
                    if let Some((many, ids, other)) = many {
                        if !matches!(*op, "==" | "!=") {
                            return None;
                        }
                        let those = self.those((many, ids), other, *op == "==", signal_index, word, player_pos)?;
                        stack.push(Val::Num(i32::from(!those.is_empty())));
                        let clause = weighed.clause;
                        if weighed.found.len() <= clause {
                            weighed.found.resize(clause + 1, Vec::new());
                        }
                        weighed.found[clause] = those;
                        continue;
                    }
                    let presses = [(&a, &b), (&b, &a)].into_iter().any(|(read, with)| is_action(read, with));
                    let his = [is_his_place(&a), is_his_place(&b)];
                    let a = self.resolve(&a, signal_index, word, player_pos)?;
                    let b = self.resolve(&b, signal_index, word, player_pos)?;
                    match (his, &a, &b) {
                        ([true, _], _, Val::Vec3(at) | Val::Near(at, _)) | ([_, true], Val::Vec3(at) | Val::Near(at, _), _) => weighed.place = Some(*at),
                        _ => {}
                    }
                    let value = match (*op, a, b) {
                        ("==" | "!=", a, b) => {
                            let sides = (self.comparable(a, signal_index), self.comparable(b, signal_index));
                            let (Some(a), Some(b)) = sides else { return None; };
                            let equal = Self::equal(&a, &b)?;
                            equal == (*op == "==")
                        }
                        ("&", Val::Num(a) | Val::Bits(a), Val::Num(b)) => a & b != 0,
                        _ => return None,
                    };
                    weighed.waits |= presses && !value;
                    stack.push(Val::Num(i32::from(value)));
                }
                StepOp::Math { op } => {
                    let (b, a) = (stack.pop()?, stack.pop()?);
                    stack.push(self.math(*op, &a, &b, signal_index, word, player_pos)?);
                }
                StepOp::Apply => {
                    weighed.clause += 1;
                    // A clause may be a bare attribute, such as "this signal fired".
                    if let Some(top) = stack.pop() {
                        match self.resolve(&top, signal_index, word, player_pos) {
                            Some(Val::Num(0)) => {
                                weighed.misses += 1;
                                self.peeks.set(true);
                            }
                            Some(Val::Num(_)) => {}
                            _ => return None,
                        }
                    }
                }
                StepOp::End => break,
                StepOp::Block | StepOp::Nop(_) => {}
                _ => return None,
            }
        }
        Some(weighed)
    }

    /// Assign a resolved value to an attribute target (Event vars, Game /
    /// Instance / Spline state, camera state).
    fn assign_target(&mut self, target: &Val, value: Val, signal_index: usize, word: i32, player_pos: [i32; 3]) {
        if let Some(ids) = self.several(target, signal_index, &self.found) {
            for id in ids {
                self.assign_target(&one_of(target, id), value.clone(), signal_index, word, player_pos);
            }
            return;
        }
        if let Some((unit, what)) = self.chain_elsewhere(target, signal_index) {
            return self.write_abroad(unit, &what, value, signal_index, word, player_pos);
        }
        if spline_of(target).is_some() {
            if let Some(Val::Num(value)) = self.resolve(&value, signal_index, word, player_pos) {
                self.order_path(target, Some(value), signal_index);
            }
            return;
        }
        if let Val::Attr { target, attr, inline } = target {
            match &**target {
                Val::Obj(Kind::Event, id) if *attr == 3 => {
                    if let Some(index) = inline.first().and_then(|index| usize::try_from(*index).ok())
                        && index < 5
                        && let Some(Val::Num(value)) = self.resolve(&value, signal_index, word, player_pos)
                        && let Some(target_signal) = self.event_target(signal_index, *id)
                    {
                        self.states[target_signal].vars[index] = value as i16;
                    }
                }
                Val::Obj(Kind::Game, Id::Game) => {
                    if let Some(Val::Num(value)) = self.resolve(&value, signal_index, word, player_pos) {
                        if matches!(*attr, MODIFIER_ON | MODIFIER_OFF)
                            && let Ok(modifier) = usize::try_from(value)
                        {
                            self.music_orders.push((modifier, *attr == MODIFIER_ON));
                        }
                        match *attr {
                            0x02 => self.player_orders.extend(usize::try_from(value - 1).ok().and_then(|time| [6, 7, 18, 19].get(time)).map(|hour| PlayerOrder::Hour(*hour))),
                            END if value != 0 => self.player_orders.push(PlayerOrder::End),
                            SNOW => self.abroad.stage.air.snow = value,
                            RAIN => self.abroad.stage.air.rain = value,
                            _ => {}
                        }
                        self.order_hint(*attr, value);
                        self.game_values.insert((*attr, inline.clone()), value);
                    }
                }
                Val::Obj(Kind::Animate, id) => {
                    let value = self.resolve(&value, signal_index, word, player_pos);
                    if let Some(who) = self.instance_key(signal_index, *id) {
                        self.order_clip(who, *attr, value.as_ref(), signal_index);
                    }
                }
                Val::Obj(Kind::Sound, id) => {
                    if let Some(Val::Num(value)) = self.resolve(&value, signal_index, word, player_pos) {
                        self.order_sound(signal_index, *id, *attr, inline, value != 0);
                    }
                }
                Val::Obj(Kind::Instance, id) => {
                    let (key, of) = (self.instance_key(signal_index, *id), self.unit_of(&value, signal_index));
                    match (key, self.resolve(&value, signal_index, word, player_pos)) {
                        (Some(PLAYER), Some(value)) => self.order_player(*attr, &value),
                        (Some(key), Some(value)) => {
                            // An object is asked for by what it is, not by its place in this signal.
                            let value = match value {
                                Val::Obj(Kind::Instance, id @ Id::Desc(_)) => Val::Obj(Kind::Instance, self.object_id(signal_index, id).map_or(id, Id::Object)),
                                value => value,
                            };
                            self.order_cast(key, *attr, &value);
                            if *attr == PLACE {
                                self.visit(key, of);
                            }
                        }
                        _ => {}
                    }
                    if let Some(key) = key
                        && let Some(Val::Num(value)) = self.resolve(&value, signal_index, word, player_pos)
                    {
                        self.order(key, *attr, value != 0);
                        self.instance_values.insert((key, *attr, inline.clone()), value);
                    }
                }
                Val::Obj(Kind::TGroup, id) => {
                    if let Some(Val::Num(value)) = self.resolve(&value, signal_index, word, player_pos) {
                        self.set_terrain(signal_index, *id, *attr, value != 0);
                    }
                }
                Val::Obj(Kind::VmObject, id) => {
                    if let (Some(morph), Some(Val::Num(value))) = (self.morph(signal_index, *id), self.resolve(&value, signal_index, word, player_pos)) {
                        self.morphs[morph].write(*attr, value);
                    }
                }
                // The water of a unit.
                Val::Obj(Kind::Ins1, _) if *attr == 0x41 => {
                    if let Some(Val::Num(height)) = self.resolve(&value, signal_index, word, player_pos) {
                        self.water = Some(height);
                    }
                }
                Val::Obj(Kind::Ins1, id) if matches!(*attr, FOG_FAR | FOG_NEAR) => {
                    let unit = if let Id::Number(unit) = id { Some(*unit) } else { self.unit };
                    if let (Some(unit), Some(Val::Num(distance))) = (unit, self.resolve(&value, signal_index, word, player_pos)) {
                        self.abroad.stage.air.set_fog(unit, *attr == FOG_NEAR, distance);
                    }
                }
                Val::Obj(Kind::Signal, Id::Desc(desc)) => {
                    if let Some(Val::Num(value)) = self.resolve(&value, signal_index, word, player_pos) {
                        self.signal_values.insert((signal_index, *desc, *attr, inline.clone()), value);
                    }
                }
                Val::Obj(Kind::Camera, _) if *attr == 0x49 => {
                    self.abroad.stage.watched = match value {
                        Val::Obj(Kind::Instance, Id::Desc(desc)) => {
                            let found = self.instance_position(signal_index, desc).zip(self.instance_id(signal_index, desc));
                            found.map(|(home, id)| (self.unit, home, id))
                        }
                        _ => None,
                    };
                }
                Val::Obj(Kind::Camera, _) if matches!(*attr, 0x44 | 0x45) => {
                    if let Val::Obj(Kind::Instance, Id::Desc(desc)) = value {
                        self.abroad.stage.focus[usize::from(*attr - 0x44)] = self.track(signal_index, desc);
                    }
                }
                Val::Obj(Kind::Camera, _) => {
                    if let Some(Val::Num(value)) = self.resolve(&value, signal_index, word, player_pos) {
                        match *attr {
                            0x10 => self.set_camera(value, player_pos),
                            0x43 => self.abroad.stage.slowness = value,
                            0x09 => self.order_camera(CameraOrder::Yaw(value)),
                            0x46 => {
                                self.abroad.stage.tilt = value;
                                self.order_camera(CameraOrder::Tilt(value));
                            }
                            0x68 | 0x69 => {
                                self.abroad.stage.roll_to = value;
                                let ticks = inline.first().filter(|_| *attr == 0x69).map_or(0, |ticks| (*ticks).max(0) as u32);
                                self.abroad.stage.roll.set(value, ticks);
                            }
                            0x47 => {
                                self.abroad.stage.distance = value;
                                self.order_camera(CameraOrder::Distance(value));
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Run one action record from `start`. When it has to wait, for a timer
    /// (`attr 0x31`, `n` frames), a voice or the player's change of hands, stop
    /// and return `(ticks, step index)` so the slot resumes after that.
    fn exec_action(
        &mut self,
        steps: &[Step],
        start: usize,
        signal_index: usize,
        word: i32,
        player_pos: [i32; 3],
        armed: &mut Vec<usize>,
    ) -> Option<(u64, usize)> {
        let mut stack: Vec<Val> = Vec::new();
        let mut statement = start;
        for (pc, step) in steps.iter().enumerate().skip(start) {
            if stack.is_empty() {
                statement = pc;
            }
            match &step.op {
                StepOp::PushObj { index, kind } => stack.push(Val::Obj(*kind, Id::Desc(*index))),
                StepOp::PushGame => stack.push(Val::Obj(Kind::Game, Id::Game)),
                StepOp::PushPlayer => stack.push(Val::Obj(Kind::Instance, Id::Player)),
                StepOp::PushList(index) => stack.push(Val::Obj(Kind::List, Id::List(*index))),
                StepOp::PushConst(value) => stack.push(Val::Num(i32::from(*value))),
                StepOp::Attr { attr, inline, .. } => {
                    let Some(top) = stack.pop() else { break; };
                    if let Val::Obj(kind, id) = top
                        && let Some(next) = crate::event_decode::attr_kind_transform(kind, *attr)
                    {
                        if next == Kind::Sound {
                            self.sound = inline.first().map_or(0, |&number| number.max(0) as usize);
                        }
                        stack.push(Val::Obj(next, id));
                    } else {
                        stack.push(Val::Attr { target: Box::new(top), attr: *attr, inline: inline.clone() });
                    }
                }
                StepOp::Assign => {
                    let (Some(value), Some(target)) = (stack.pop(), stack.pop()) else { break; };
                    if let Val::Attr { target: event, attr: 0x1A, .. } = &target
                        && let Val::Obj(Kind::Event, Id::Desc(desc)) = **event
                    {
                        // Whatever it is set to.
                        self.arm(signal_index, desc, armed);
                        continue;
                    }
                    if let Val::Attr { target: game, attr: 0x76, .. } = &target
                        && matches!(**game, Val::Obj(Kind::Game, _))
                        && let Some(Val::Num(id)) = self.resolve(&value, signal_index, word, player_pos)
                    {
                        // A line that starts holds the script for a tick.
                        return Some(self.speak(id).map_or((1, pc + 1), |wait| (wait, statement)));
                    }
                    if self.waits_for(&target, signal_index) || self.waits_for(&value, signal_index) {
                        return Some((2, statement));
                    }
                    self.assign_target(&target, value, signal_index, word, player_pos);
                }
                StepOp::DupEq(opcode) => {
                    let Some(target) = stack.pop() else { break; };
                    let Some(Val::Num(current)) = self.resolve(&target, signal_index, word, player_pos) else { break; };
                    let value = if *opcode == 0x11 { current.wrapping_add(1) } else { current.wrapping_sub(1) };
                    self.assign_target(&target, Val::Num(value), signal_index, word, player_pos);
                }
                StepOp::Math { op } => {
                    let (Some(b), Some(a)) = (stack.pop(), stack.pop()) else { break; };
                    let Some(value) = self.math(*op, &a, &b, signal_index, word, player_pos) else { break; };
                    stack.push(value);
                }
                StepOp::Apply => {
                    let Some(top) = stack.pop() else { continue; };
                    if self.waits_for(&top, signal_index) {
                        return Some((2, statement));
                    }
                    if let Some((unit, what)) = self.chain_elsewhere(&top, signal_index) {
                        self.write_abroad(unit, &what, Val::Num(1), signal_index, word, player_pos);
                        continue;
                    }
                    match top {
                        Val::Attr { target, attr: 0x1A, .. } => {
                            if let Val::Obj(Kind::Event, Id::Desc(desc)) = *target {
                                self.arm(signal_index, desc, armed);
                            }
                        }
                        Val::Attr { target, attr: 0x31, inline } => {
                            if let Val::Obj(Kind::Game, Id::Game) = *target
                                && let Some(&delay) = inline.first()
                                && delay >= 0
                            {
                                return Some((2 * delay as u64, pc + 1));
                            }
                        }
                        Val::Attr { target, attr: attr @ (0x4A | 0x5D), inline }
                            if matches!((&*target, attr), (Val::Obj(Kind::Game, _), 0x4A) | (Val::Obj(Kind::Camera, _), 0x5D)) =>
                        {
                            if let [first, second] = inline[..] {
                                let (first, second) = (i32::from(first), i32::from(second));
                                let order = if attr == 0x4A { PlayerOrder::Fade } else { PlayerOrder::Shake };
                                self.player_orders.push(order(first, second));
                            }
                        }
                        Val::Attr { target, attr: 0xA2, inline } if matches!(*target, Val::Obj(Kind::Game, _)) => {
                            if let Ok(shock) = <[i16; 4]>::try_from(&inline[..]) {
                                self.player_orders.push(PlayerOrder::Rumble(shock));
                            }
                        }
                        Val::Attr { target, attr, .. } if matches!(*target, Val::Obj(Kind::Game, _)) => match attr {
                            0x93 => self.order_hint(attr, 1),
                            0x51 | 0x52 => self.player_orders.push(PlayerOrder::Freeze(attr == 0x52)),
                            0xA8 => if let Some(left) = self.abroad.stage.speaks_for() {
                                return Some((left, statement));
                            },
                            _ => {}
                        },
                        Val::Attr { target, attr, .. } if matches!(*target, Val::Obj(Kind::Animate, _)) => {
                            if let Val::Obj(_, id) = *target
                                && let Some(who) = self.instance_key(signal_index, id)
                            {
                                self.order_clip(who, attr, None, signal_index);
                            }
                        }
                        Val::Attr { target, attr, inline } if matches!(*target, Val::Obj(Kind::Sound, _)) => {
                            if let Val::Obj(_, id) = *target {
                                self.order_sound(signal_index, id, attr, &inline, true);
                            }
                        }
                        Val::Attr { target, attr: 0x48, .. } => {
                            if let Val::Obj(Kind::Camera, _) = *target {
                                self.abroad.stage.restore();
                            }
                        }
                        morph @ Val::Attr { .. } if matches!(&morph, Val::Attr { target, .. } if matches!(**target, Val::Obj(Kind::VmObject, _))) => {
                            self.assign_target(&morph, Val::Num(1), signal_index, word, player_pos);
                        }
                        path @ Val::Attr { .. } if spline_of(&path).is_some() => self.order_path(&path, None, signal_index),
                        Val::Attr { target, attr, inline } if matches!(*target, Val::Obj(Kind::TGroup, _)) => {
                            if let Val::Obj(_, desc) = *target {
                                if matches!(attr, 0x2C..=0x2F) {
                                    self.lift_terrain(signal_index, desc, attr, &inline);
                                }
                                self.set_terrain(signal_index, desc, attr, true);
                            }
                        }
                        Val::Attr { target, attr, inline } => {
                            if let Val::Obj(Kind::Instance, id) = *target
                                && let Some(key) = self.instance_key(signal_index, id)
                            {
                                let value = if attr == 0x4F { 0 } else { 1 };
                                self.order(key, attr, true);
                                self.order_cast(key, attr, &Val::Num(1));
                                self.instance_values.insert((key, attr, inline), value);
                                match (id, attr) {
                                    (Id::Player, 0x4E) => {
                                        // He is taken in the next frame.
                                        self.player_orders.push(PlayerOrder::Take);
                                        return Some((2, pc + 1));
                                    }
                                    (Id::Player, 0x4F) => self.player_orders.push(PlayerOrder::Release),
                                    (Id::Player, 0x54) => self.player_orders.push(PlayerOrder::LookAway),
                                    (Id::Player, 0x6D | 0x6E | 0x14 | 0x15) => self.order_player(attr, &Val::Num(1)),
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
                StepOp::End => break,
                StepOp::Block => self.once = true,
                StepOp::Nop(_) => {}
                _ => break,
            }
        }
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {

    #[test]
    fn turns_compare_by_their_axes() {
        assert!(super::same_turn([0, 0, 1024], [0, 0, 1024], None));
        assert!(super::same_turn([0, 0, 1024], [0, 0, 1024 + 60], None), "within 3968 of 4096");
        assert!(!super::same_turn([0, 0, 0], [0, 0, 1024], None));
        assert!(super::same_turn([0, 0, 0], [0, 0, 2048], Some(8)), "only z");
        assert!(!super::same_turn([0, 0, 0], [0, 0, 2048], Some(6)));
        assert!(super::same_turn([0, 0, 0], [0, 0, 2048], Some(0x60)), "x either way round");
        assert!(super::same_turn([3072, 0, 0], [1024, 2048, 2048], None), "two spellings of one turn");
    }

    use super::*;

    #[test]
    fn scripts_ask_what_raziel_does_and_where_he_stands() {
        let mut events = runtime();
        // Object 2 is the terrain group 7, object 3 the unit -9231.
        events.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        events.data[0x60..0x62].copy_from_slice(&4i16.to_le_bytes());
        events.data[0x62..0x64].copy_from_slice(&7i16.to_le_bytes());
        events.data[0x2C..0x30].copy_from_slice(&0x70u32.to_le_bytes());
        events.data[0x70..0x72].copy_from_slice(&5i16.to_le_bytes());
        events.data[0x74..0x78].copy_from_slice(&(-9231i32).to_le_bytes());
        events.terrain = vec![TerrainGroup::new(7, 0)];
        let ask = |events: &EventRuntime, kind: Kind, attr: u16, with: StepOp| {
            let (whose, what) = (if kind == Kind::Game { StepOp::PushGame } else { StepOp::PushPlayer }, StepOp::Attr { target: kind, attr, inline: Vec::new() });
            let ops = [whose, what, with, StepOp::Compare("=="), StepOp::Apply, StepOp::End];
            let steps: Vec<Step> = ops.into_iter().enumerate().map(|(word, op)| Step { word, op }).collect();
            events.eval_condition(&steps, 0, 0, [0; 3])
        };
        let him = |events: &EventRuntime, attr, with| ask(events, Kind::Instance, attr, with);
        let group = || StepOp::PushObj { index: 2, kind: Kind::TGroup };
        assert!(!him(&events, 0x2B, group()), "in the air from the start");
        events.ground = Some(7);
        assert!(him(&events, 0x2B, group()));
        events.ground = Some(8);
        assert!(!him(&events, 0x2B, group()));
        events.view = PlayerView { unit: Some(-9231), doing: PlayerView::SWIMS, done: PlayerView::FED, near: 1 << 3, full: true, abilities: 1 << 22, water: PlayerView::AT_SURFACE, ..PlayerView::default() };
        assert!(him(&events, 0x89, StepOp::PushConst(22)) && !him(&events, 0x89, StepOp::PushConst(19)));
        assert!(him(&events, 0x12, StepOp::PushConst(64)) && !him(&events, 0x12, StepOp::PushConst(16)));
        assert!(him(&events, 0xA1, StepOp::PushConst(0)));
        assert!(him(&events, 0x97, StepOp::PushObj { index: 3, kind: Kind::Ins1 }));
        assert!(him(&events, 0x13, StepOp::PushConst(18)));
        assert!(!him(&events, 0x13, StepOp::PushConst(0)), "a number names a flag");
        assert!(him(&events, 0x9F, StepOp::PushConst(1)));
        let game = |events: &EventRuntime, attr, number| ask(events, Kind::Game, attr, StepOp::PushConst(number));
        assert!(game(&events, 0x9B, 12) && !game(&events, 0x9B, 15));
        assert!(game(&events, 0x9A, 3) && !game(&events, 0x9A, 0), "a door near him");
        // An advice comes in, stays, and leaves only once it is all there.
        assert!(game(&events, 0x9D, -1));
        events.order_hint(0x8E, 4);
        events.order_hint(0x9C, 4);
        let new = Hint::new(4, events.view.unit);
        assert_eq!(events.hint, Some(new));
        let there = (0..30).try_fold(new, |hint, _| hint.tick(events.view.unit, false));
        events.hint = there;
        events.order_hint(0x9C, 5);
        assert_eq!(events.hint, there);
        assert!(game(&events, 0x9D, 4));
        events.order_hint(0x9C, 4);
        assert_ne!(events.hint, there, "on its way out");
    }

    /// Object 2 of signal 0 is `number` of a unit, of that kind.
    pub(super) fn named(events: &mut EventRuntime, kind: i16, unit: i32, number: i32) {
        events.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        events.data[0x60..0x62].copy_from_slice(&kind.to_le_bytes());
        events.data[0x62..0x64].copy_from_slice(&(number as i16).to_le_bytes());
        events.data[0x64..0x68].copy_from_slice(&unit.to_le_bytes());
        events.data[0x68..0x6C].copy_from_slice(&number.to_le_bytes());
    }

    /// Scripts that ask this of the player in their next tick.
    pub(crate) fn asking(orders: Vec<PlayerOrder>) -> EventRuntime {
        let mut events = EventRuntime { player_orders: orders, unit: Some(2), ..runtime() };
        events.data.resize(0x100, 0);
        events.data[0xBC..0xC0].copy_from_slice(&0xD0u32.to_le_bytes());
        events
    }

    impl EventRuntime {
        /// Whether its last evaluation had this signal of the engine.
        pub(crate) fn was_told(&self, signal: i16) -> bool {
            self.faded.contains(&(signal as u16))
        }
    }

    pub(crate) fn runtime() -> EventRuntime {
        let mut data = vec![0u8; 0x100];
        data[0x20..0x24].copy_from_slice(&0x40u32.to_le_bytes());
        data[0x40..0x42].copy_from_slice(&3i16.to_le_bytes());
        data[0x42..0x44].copy_from_slice(&(-2i16).to_le_bytes());
        data[0x24..0x28].copy_from_slice(&0x50u32.to_le_bytes());
        data[0x50..0x52].copy_from_slice(&6i16.to_le_bytes());
        data[0x52..0x54].copy_from_slice(&4i16.to_le_bytes());
        let script = EventScript {
            signals: vec![
                crate::event_script::EventSignal {
                    signal_offset: 0, control: 1, id: 2, current_stream: 0, descriptor_table: 0x20,
                    conditions: Vec::new(), actions: Vec::new(),
                },
                crate::event_script::EventSignal {
                    signal_offset: 0, control: -2, id: 6, current_stream: 0, descriptor_table: 0,
                    conditions: Vec::new(), actions: Vec::new(),
                },
            ],
        };
        EventRuntime {
            morphs: Vec::new(),
            water: None,
            data,
            unit: None,
            name: String::new(),
            origin: [0; 3],
            abroad: Abroad::default(),
            faded: Vec::new(),
            script,
            states: vec![
                SignalState { current_stream: 0, vars: [0; 5] },
                SignalState { current_stream: 0, vars: [7, 0, 0, 0, 0] },
            ],
            positions: Vec::new(),
            placed: HashMap::new(),
            here: HashMap::new(),
            turned: HashMap::new(),
            pending: vec![vec![None; 1], vec![None; 1]],
            spent: HashSet::new(),
            once: false,
            ticks: 0,
            game_values: HashMap::new(),
            instance_values: HashMap::new(),
            movers: HashMap::new(),
            path_orders: Vec::new(),
            signal_values: HashMap::new(),
            signal_blocks: HashMap::new(),
            fired: Vec::new(),
            terrain: Vec::new(),
            first_flags: Vec::new(),
            lifts: BTreeMap::new(),
            switches: HashMap::new(),
            worked: HashMap::new(),
            orders: Vec::new(),
            actions: 0,
            plane: None,
            settled: None,
            trigger_faces: Vec::new(),
            signal_table: 0,
            previous_player: None,
            view: PlayerView::default(),
            ground: None,
            met: HashMap::new(),
            guests: HashSet::new(),
            visitors: BTreeMap::new(),
            fates: HashMap::new(), tells: HashMap::new(),
            weak: HashSet::new(),
            found: Vec::new(),
            around: HashMap::new(),
            struck: RefCell::default(),
            hint: None,
            to_use: None,
            next_levels: NextLevels::default(),
            bigfile: PathBuf::new(),
            voices: Some(Voices::default()),
            clips: HashMap::new(),
            absent: HashSet::new(), gone: HashSet::new(), playing: HashMap::new(), looks: HashMap::new(),
            peeks: Cell::new(false), hour: Phase::Day, chance: Cell::new(1),
            cast_orders: Vec::new(), sound: 0, sound_orders: Vec::new(),
            music_orders: Vec::new(), player_orders: Vec::new(),
        }
    }

    #[test]
    fn a_script_puts_together_a_clip_for_an_object_and_then_starts_over() {
        let mut events = runtime();
        events.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        events.data[0x60] = 1;
        events.data[0x68] = 5;
        let placed = Placed { slot: 9, rotation: [0; 3], name: "kain".to_string(), campath: None };
        events.placed.insert(5, placed);
        let of = |kind, attr| Val::Attr { target: Box::new(Val::Obj(kind, Id::Desc(2))), attr, inline: Vec::new() };
        for (attr, value) in [(0x65, Val::Obj(Kind::Instance, Id::Desc(2))), (0x1E, Val::Num(3)), (0x28, Val::Num(150)), (0x66, Val::Num(30))] {
            events.assign_target(&of(Kind::Animate, attr), value, 0, 0, [0; 3]);
        }
        assert!(events.take_cast_orders().is_empty(), "nothing plays yet");
        for attr in [0x2A, 0x29, 0x0E] {
            events.order_clip(5, attr, None, 0);
        }
        let clip = SceneClip { host: Some("kain".to_string()), clip: 3, blend: 30, start: 15_000, looping: true, still: false, head: None };
        let orders = [CastOrder::Clip(clip), CastOrder::Clip(SceneClip::default()), CastOrder::Stop];
        assert_eq!(events.take_cast_orders(), orders.map(|order| (9, order)));

        events.assign_target(&of(Kind::Instance, 0x0A), Val::Num(1), 0, 0, [0; 3]);
        events.assign_target(&of(Kind::Instance, 0x4C), Val::Vec3([1, 2, 3]), 0, 0, [0; 3]);
        events.assign_target(&of(Kind::Instance, 0x37), Val::Num(6), 0, 0, [0; 3]);
        let orders = [CastOrder::Draw(false), CastOrder::Solid(false), CastOrder::Place([1, 2, 3]), CastOrder::Effect(6)];
        assert_eq!(events.take_cast_orders(), orders.map(|order| (9, order)));
        assert_eq!(events.instance_position(0, 2), Some([1, 2, 3]), "the next script finds it there");
    }

    #[test]
    fn a_script_asks_the_sounds_of_an_object() {
        let mut rt = runtime();
        let ask = |number: i16, attr: u16, inline: Vec<i16>, value: Option<i16>| {
            let mut steps = vec![
                Step { word: 0, op: StepOp::PushPlayer },
                Step { word: 1, op: StepOp::Attr { target: Kind::Instance, attr: 0x7E, inline: vec![number] } },
                Step { word: 2, op: StepOp::Attr { target: Kind::Sound, attr, inline } },
            ];
            match value {
                Some(value) => steps.extend([Step { word: 3, op: StepOp::PushConst(value) }, Step { word: 4, op: StepOp::Assign }]),
                None => steps.push(Step { word: 3, op: StepOp::Apply }),
            }
            steps
        };
        let mut armed = Vec::new();
        for steps in [ask(1, 0x0D, vec![], None), ask(0, 0x0D, vec![], Some(0)), ask(2, 0x7F, vec![-40, 30], None)] {
            assert_eq!(rt.exec_action(&steps, 0, 0, 0, [0; 3], &mut armed), None);
        }
        let asked = [(1, Change::On), (0, Change::Off), (2, Change::Volume(-40, 30))];
        assert_eq!(rt.take_sound_orders(), asked.map(|(number, change)| (Maker::Player, number, change)));
    }

    /// `thing.attr == number`, for each clause, about object 2.
    fn clauses(asked: &[(u16, i16)]) -> Vec<Step> {
        let ops = asked.iter().flat_map(|&(attr, number)| {
            let what = StepOp::Attr { target: Kind::Instance, attr, inline: Vec::new() };
            [StepOp::PushObj { index: 2, kind: Kind::Instance }, what, StepOp::PushConst(number), StepOp::Compare("=="), StepOp::Apply]
        });
        ops.chain([StepOp::End]).enumerate().map(|(word, op)| Step { word, op }).collect()
    }

    #[test]
    fn a_clause_after_a_false_one_does_not_use_a_blow_up() {
        let mut events = runtime();
        named(&mut events, 1, 0, 5);
        events.unit = None;
        events.struck.borrow_mut().insert((Kind::Instance, 5, STRUCK));
        let ask = |events: &EventRuntime, asked: &[(u16, i16)]| events.eval_condition(&clauses(asked), 0, 0, [0; 3]);
        assert!(!ask(&events, &[(0x92, 1), (STRUCK, 1)]), "it is there");
        assert!(ask(&events, &[(0x92, 0), (STRUCK, 1)]), "the blow still counts");
        assert!(!ask(&events, &[(0x92, 0), (STRUCK, 1)]), "once");
        events.struck.borrow_mut().insert((Kind::Instance, 5, STRUCK));
        assert!(!ask(&events, &[(STRUCK, 1), (0x92, 1)]));
        assert!(!ask(&events, &[(STRUCK, 1)]), "asked before the one that failed");
    }

    #[test]
    fn a_script_waits_for_an_object_that_is_not_there() {
        let mut events = runtime();
        named(&mut events, 1, 0, 5);
        events.unit = None;
        events.positions.push((5, [7, 8, 9]));
        events.placed.insert(5, Placed { slot: 9, rotation: [0; 3], name: "ronin".into(), campath: None });
        let of = |attr| Val::Attr { target: Box::new(Val::Obj(Kind::Instance, Id::Desc(2))), attr, inline: Vec::new() };
        assert_eq!(events.resolve(&of(5), 0, 0, [0; 3]), Some(Val::Vec3([7, 8, 9])));
        events.absent.insert(5);
        events.met.insert(5, false);
        assert_eq!(events.resolve(&of(5), 0, 0, [0; 3]), None, "it has no place");
        assert_eq!(events.resolve(&of(0x92), 0, 0, [0; 3]), Some(Val::Num(1)), "that it is gone is known");
        let step = |attr| {
            let what = StepOp::Attr { target: Kind::Instance, attr, inline: Vec::new() };
            let ops = [StepOp::PushObj { index: 2, kind: Kind::Instance }, what, StepOp::PushConst(1), StepOp::Assign, StepOp::End];
            ops.into_iter().enumerate().map(|(word, op)| Step { word, op }).collect::<Vec<_>>()
        };
        let run = |events: &mut EventRuntime, attr| events.exec_action(&step(attr), 0, 0, 0, [0; 3], &mut Vec::new());
        assert_eq!(run(&mut events, 0x0A), Some((2, 0)), "the same again in the next frame");
        assert!(events.take_cast_orders().is_empty());
        assert_eq!(run(&mut events, 0x3E), None, "but it can be made");
        assert_eq!(events.take_cast_orders(), [(9, CastOrder::Appear)]);
        events.gone.insert(5);
        assert_eq!(run(&mut events, 0x3E), Some((2, 0)), "not when it is gone for good");
        assert!(events.take_cast_orders().is_empty());
        (events.absent, events.gone) = Default::default();
        assert_eq!(run(&mut events, 0x0A), None);
    }

    #[test]
    fn scripts_read_how_an_object_is_shown_and_what_it_plays() {
        let mut events = runtime();
        named(&mut events, 1, 0, 5);
        events.unit = None;
        let mut part = Part { undrawn: true, ..Part::default() };
        part.shine.groups = [3, 4];
        events.looks.insert(5, part);
        events.playing.insert(5, [31, 6]);
        let read = |events: &EventRuntime, kind, attr| events.resolve(&Val::Attr { target: Box::new(Val::Obj(kind, Id::Desc(2))), attr, inline: Vec::new() }, 0, 0, [0; 3]);
        for (attr, value) in [(0x0A, 1), (0x0B, 0), (0x34, 1), (0x35, 0), (0x5B, 3), (0x5C, 4)] {
            assert_eq!(read(&events, Kind::Instance, attr), Some(Val::Num(value)), "{attr:x}");
        }
        for (attr, value) in [(0x1E, 31), (0x28, 6), (0x0E, 1), (0x29, 0)] {
            assert_eq!(read(&events, Kind::Animate, attr), Some(Val::Num(value)), "{attr:x}");
        }
    }

    #[test]
    fn scripts_know_the_hour_and_take_numbers_by_chance() {
        let mut events = runtime();
        let game = |attr, inline| Val::Attr { target: Box::new(Val::Obj(Kind::Game, Id::Game)), attr, inline };
        events.hour = Phase::Night;
        assert_eq!(events.resolve(&game(0x02, vec![]), 0, 0, [0; 3]), Some(Val::Num(4)));
        events.assign_target(&game(0x02, vec![]), Val::Num(3), 0, 0, [0; 3]);
        assert_eq!(events.take_player_orders(), [PlayerOrder::Hour(18)]);
        let rolls: HashSet<_> = (0..200).map(|_| events.resolve(&game(0x5A, vec![5, 8]), 0, 0, [0; 3])).map(|val| if let Some(Val::Num(n)) = val { n } else { -1 }).collect();
        assert_eq!(rolls, HashSet::from([5, 6, 7]));
    }

    #[test]
    fn scripts_move_his_hands_take_his_buttons_and_change_his_realm() {
        let mut events = runtime();
        for (attr, value) in [(0x20, 1), (0xA5, 1), (0xA5, 0), (0x14, 1), (0x15, 1)] {
            events.order_player(attr, &Val::Num(value));
        }
        let orders = [PlayerOrder::Push, PlayerOrder::Still(true), PlayerOrder::Still(false), PlayerOrder::Shift(Plane::Spectral), PlayerOrder::Shift(Plane::Material)];
        assert_eq!(events.take_player_orders(), orders);
    }

    #[test]
    fn a_script_disables_and_enables_a_switch() {
        assert_eq!([0x26, 0x27].map(|attr| switch_reads(ENABLED, attr)), [Some(0), Some(1)]);
        let mut events = runtime();
        events.switches.insert(5, ENABLED);
        for (attr, holds) in [(0x26, true), (0x27, true), (0x26, false), (0x27, false)] {
            events.order(5, attr, holds);
        }
        assert_eq!(events.take_orders(), [Order::Disable, Order::Enable, Order::Enable, Order::Disable].map(|order| (5, order)));
    }

    #[test]
    fn a_script_notices_once_that_a_switch_was_worked() {
        let mut events = runtime();
        // Object 2 of signal 0 is the instance with id 5.
        events.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        events.data[0x60] = 1;
        events.data[0x68] = 5;
        let worked = Val::Attr { target: Box::new(Val::Obj(Kind::Instance, Id::Desc(2))), attr: 0x79, inline: Vec::new() };
        let read = |events: &EventRuntime| events.resolve(&worked, 0, 0, [0; 3]);
        events.worked.entry(5).or_default();
        assert_eq!(read(&events), Some(Val::Num(0)));
        events.worked.entry(5).or_default().0 = 1;
        assert_eq!([read(&events), read(&events)], [Some(Val::Num(1)), Some(Val::Num(0))]);
    }

    #[test]
    fn a_script_notices_a_blow_once_and_ends_an_object() {
        let mut events = runtime();
        events.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        events.data[0x60] = 1;
        events.data[0x68] = 5;
        let blow = Val::Attr { target: Box::new(Val::Obj(Kind::Instance, Id::Desc(2))), attr: STRUCK, inline: Vec::new() };
        let read = |events: &EventRuntime| events.resolve(&blow, 0, 0, [0; 3]);
        assert_eq!(read(&events), Some(Val::Num(0)));
        events.struck.borrow_mut().insert((Kind::Instance, 5, STRUCK));
        assert_eq!([read(&events), read(&events)], [Some(Val::Num(1)), Some(Val::Num(0))]);
        // The force bolt leaves its own mark, on parts of the level too.
        events.data[0x2C..0x30].copy_from_slice(&0x70u32.to_le_bytes());
        (events.data[0x70], events.data[0x72]) = (4, 7);
        events.terrain = vec![TerrainGroup::new(3, 0), TerrainGroup::new(7, 0)];
        for (kind, number, desc) in [(Kind::Instance, 5, 2), (Kind::TGroup, 1, 3)] {
            let force = Val::Attr { target: Box::new(Val::Obj(kind, Id::Desc(desc))), attr: FORCED, inline: Vec::new() };
            events.struck.borrow_mut().insert((kind, number, FORCED));
            assert_eq!([0, 1].map(|_| events.resolve(&force, 0, 0, [0; 3])), [Some(Val::Num(1)), Some(Val::Num(0))], "{kind:?}");
        }
        events.placed.insert(5, Placed { slot: 9, name: "bell".into(), rotation: [0; 3], campath: None });
        for way in [5, 0, 7, 259] {
            events.order_cast(5, 0x04, &Val::Num(way));
        }
        assert_eq!(events.take_cast_orders(), [(9, CastOrder::End(5)), (9, CastOrder::Forgive), (9, CastOrder::Perish(3))]);
        // Kain fires at an object or at Raziel until he is told to stop.
        for (attr, value) in [(0xA3, Val::Obj(Kind::Instance, Id::Object(5))), (0xA3, Val::Obj(Kind::Instance, Id::Player)), (0xA4, Val::Num(1))] {
            events.order_cast(5, attr, &value);
        }
        assert_eq!(events.take_cast_orders(), [(9, CastOrder::FireAt(9)), (9, CastOrder::Tell(3)), (9, CastOrder::Tell(4))]);
        for (attr, value) in [(0x36, 1), (0x36, 4), (0x40, 1), (0x40, 0)] {
            events.order_cast(5, attr, &Val::Num(value));
        }
        let orders = [CastOrder::Shove(1), CastOrder::Strengthen(true), CastOrder::Strengthen(false)];
        assert_eq!(events.take_cast_orders(), orders.map(|order| (9, order)));
    }

    #[test]
    fn a_script_holds_a_fixed_camera_between_two_places() {
        let mut events = runtime();
        events.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        events.data[0x60] = 1;
        events.data[0x68] = 5;
        events.positions = vec![(5, [1, 2, 3])];
        let camera = |attr| Val::Attr { target: Box::new(Val::Obj(Kind::Camera, Id::Game)), attr, inline: Vec::new() };
        for attr in [0x44, 0x45] {
            events.assign_target(&camera(attr), Val::Obj(Kind::Instance, Id::Desc(2)), 0, 0, [0; 3]);
        }
        assert_eq!(events.abroad.stage.view(), None);
        events.assign_target(&camera(0x10), Val::Num(5), 0, 0, [0; 3]);
        let place = [1.0, 2.0, 3.0];
        assert_eq!(events.abroad.stage.view(), Some(crate::engine::scenes::SceneView { eye: place, target: place, roll: 0.0 }));
        events.assign_target(&camera(0x44), Val::Obj(Kind::Instance, Id::Desc(2)), 0, 0, [0; 3]);
        events.assign_target(&camera(0x10), Val::Num(5), 0, 0, [0; 3]);
        assert_eq!(events.abroad.stage.saved, [0], "a second shot keeps the camera from before both");
        assert_eq!(events.abroad.stage.view().map(|view| view.target), Some([0.0, 0.0, 352.0]), "it looks at the player");
        events.assign_target(&camera(0x10), Val::Num(13), 0, 0, [0; 3]);
        assert_eq!(events.abroad.stage.view(), None);
    }

    #[test]
    fn scripts_hide_and_open_the_terrain_group_they_name() {
        let mut events = runtime();
        // Object 2 of signal 0 is the group with id 5.
        events.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        events.data[0x60] = 4;
        events.data[0x62] = 5;
        events.terrain = vec![TerrainGroup::new(0, 0), TerrainGroup::new(5, 0x1001)];
        let group = |attr| Val::Attr { target: Box::new(Val::Obj(Kind::TGroup, Id::Desc(2))), attr, inline: Vec::new() };
        let mut flags = |attr, value| {
            events.assign_target(&group(attr), Val::Num(value), 0, 0, [0; 3]);
            assert_eq!(events.terrain[0].flags, 0);
            let read = events.resolve(&group(attr), 0, 0, [0; 3]);
            (events.terrain[1].flags, read)
        };
        assert_eq!(flags(0x35, 1), (0x1003, Some(Val::Num(1))), "open, and still hidden");
        assert_eq!(flags(0x35, 0), (0x1001, Some(Val::Num(0))));
        assert_eq!(flags(0x0B, 1), (0x1000, Some(Val::Num(1))), "shown");
        assert_eq!(flags(0x0A, 1), (0x1003, Some(Val::Num(1))), "gone");
        assert_eq!(flags(0x34, 0), (0x1002, Some(Val::Num(0))));
    }

    #[test]
    fn numeric_math_feeds_conditions_and_variables() {
        let mut rt = runtime();
        let condition = vec![
            Step { word: 0, op: StepOp::PushConst(7) },
            Step { word: 1, op: StepOp::PushConst(4) },
            Step { word: 2, op: StepOp::Math { op: 2 } },
            Step { word: 3, op: StepOp::PushConst(3) },
            Step { word: 4, op: StepOp::Compare("==") },
            Step { word: 5, op: StepOp::Apply },
        ];
        assert!(rt.eval_condition(&condition, 0, 0, [0; 3]));
        let action = vec![
            Step { word: 0, op: StepOp::PushObj { index: 0, kind: Kind::Event } },
            Step { word: 1, op: StepOp::Attr { target: Kind::Event, attr: 3, inline: vec![0] } },
            Step { word: 2, op: StepOp::PushObj { index: 0, kind: Kind::Event } },
            Step { word: 3, op: StepOp::Attr { target: Kind::Event, attr: 3, inline: vec![0] } },
            Step { word: 4, op: StepOp::PushConst(4) },
            Step { word: 5, op: StepOp::Math { op: 3 } },
            Step { word: 6, op: StepOp::Assign },
        ];
        let mut armed = Vec::new();
        assert_eq!(rt.exec_action(&action, 0, 0, 0, [0; 3], &mut armed), None);
        assert_eq!(rt.states[1].vars[0], 28);
    }

    #[test]
    fn event_variable_condition_and_arm_action_work() {
        let mut rt = runtime();
        let condition = vec![
            Step { word: 0, op: StepOp::PushObj { index: 0, kind: Kind::Event } },
            Step { word: 1, op: StepOp::Attr { target: Kind::Event, attr: 3, inline: vec![0] } },
            Step { word: 2, op: StepOp::PushConst(7) },
            Step { word: 3, op: StepOp::Compare("==") },
            Step { word: 4, op: StepOp::Apply },
        ];
        assert!(rt.eval_condition(&condition, 0, 0, [0; 3]));
        let action = vec![
            Step { word: 0, op: StepOp::PushObj { index: 0, kind: Kind::Event } },
            Step { word: 1, op: StepOp::Attr { target: Kind::Event, attr: 0x1A, inline: Vec::new() } },
            Step { word: 2, op: StepOp::Apply },
            Step { word: 3, op: StepOp::PushObj { index: 0, kind: Kind::Event } },
            Step { word: 4, op: StepOp::Attr { target: Kind::Event, attr: 3, inline: vec![0] } },
            Step { word: 5, op: StepOp::PushConst(9) },
            Step { word: 6, op: StepOp::Assign },
        ];
        let mut armed = Vec::new();
        assert_eq!(rt.exec_action(&action, 0, 0, 0, [0; 3], &mut armed), None);
        assert_eq!(armed, vec![1]);
        assert_eq!(rt.states[1].current_stream, 1);
        assert_eq!(rt.states[1].vars[0], 9);
    }

    #[test]
    fn setting_the_players_6f_gives_an_ability() {
        let mut rt = runtime();
        let give = |bit| vec![
            Step { word: 0, op: StepOp::PushPlayer },
            Step { word: 1, op: StepOp::Attr { target: Kind::Instance, attr: 0x6F, inline: Vec::new() } },
            Step { word: 2, op: StepOp::PushConst(bit) },
            Step { word: 3, op: StepOp::Assign },
        ];
        let mut armed = Vec::new();
        assert_eq!(rt.exec_action(&give(1), 0, 0, 0, [0; 3], &mut armed), None);
        assert_eq!(rt.exec_action(&give(40), 0, 0, 0, [0; 3], &mut armed), None);
        assert_eq!(rt.take_player_orders(), vec![PlayerOrder::Ability(1)], "a bit past 31 is not one");
    }

    #[test]
    fn scripts_say_how_steep_he_stands_and_end_him() {
        let mut rt = runtime();
        let him = |attr| [Step { word: 0, op: StepOp::PushPlayer }, Step { word: 1, op: StepOp::Attr { target: Kind::Instance, attr, inline: Vec::new() } }];
        let mut armed = Vec::new();
        let mut limit = him(0x6C).to_vec();
        limit.extend([Step { word: 2, op: StepOp::PushConst(70) }, Step { word: 3, op: StepOp::Assign }]);
        rt.exec_action(&limit, 0, 0, 0, [0; 3], &mut armed);
        for attr in [0x6D, 0x6E] {
            let mut steps = him(attr).to_vec();
            steps.push(Step { word: 2, op: StepOp::Apply });
            rt.exec_action(&steps, 0, 0, 0, [0; 3], &mut armed);
        }
        assert_eq!(rt.take_player_orders(), [PlayerOrder::Steepest(Some(70)), PlayerOrder::Steepest(None), PlayerOrder::Perish]);
    }

    #[test]
    fn scripts_ask_whether_a_monster_is_dead_or_can_be_sucked_in() {
        let mut events = runtime();
        events.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        events.data[0x60] = 1;
        events.data[0x68] = 5;
        let read = |events: &EventRuntime| {
            [0xA0, 0xA6].map(|attr| events.resolve(&Val::Attr { target: Box::new(Val::Obj(Kind::Instance, Id::Desc(2))), attr, inline: Vec::new() }, 0, 0, [0; 3]))
        };
        let told = |weak, dead| [weak, dead].map(|told| Some(Val::Num(told)));
        assert_eq!(read(&events), told(0, 0));
        events.weak.insert(5);
        assert_eq!(read(&events), told(1, 0));
        events.weak.clear();
        events.fates.insert(5, (true, false));
        assert_eq!(read(&events), told(0, 1));
        events.fates.clear();
        events.met.insert(5, false);
        assert_eq!(read(&events), told(0, 1), "its body is gone too");
    }

    #[test]
    fn game_camera_transform_records_and_restores_modes() {
        let mut rt = runtime();
        let set = vec![
            Step { word: 0, op: StepOp::PushGame },
            Step { word: 1, op: StepOp::Attr { target: Kind::Game, attr: 0x42, inline: Vec::new() } },
            Step { word: 2, op: StepOp::Attr { target: Kind::Camera, attr: 0x10, inline: Vec::new() } },
            Step { word: 3, op: StepOp::PushConst(5) },
            Step { word: 4, op: StepOp::Assign },
        ];
        let mut armed = Vec::new();
        assert_eq!(rt.exec_action(&set, 0, 0, 0, [0; 3], &mut armed), None);
        assert_eq!(rt.abroad.stage.mode, 5);
        assert_eq!(rt.abroad.stage.saved, vec![0]);
        let tilt = |attr| vec![
            Step { word: 0, op: StepOp::PushGame },
            Step { word: 1, op: StepOp::Attr { target: Kind::Game, attr: 0x42, inline: Vec::new() } },
            Step { word: 2, op: StepOp::Attr { target: Kind::Camera, attr, inline: Vec::new() } },
            Step { word: 3, op: StepOp::PushConst(75) },
            Step { word: 4, op: StepOp::Assign },
        ];
        for attr in [0x46, 0x47, 0x09] {
            assert_eq!(rt.exec_action(&tilt(attr), 0, 0, 0, [0; 3], &mut armed), None);
        }
        let orders = [CameraOrder::Tilt(75), CameraOrder::Distance(75), CameraOrder::Yaw(75)];
        assert_eq!(rt.take_player_orders(), orders.map(|order| PlayerOrder::Camera(order, true)));
        let restore = vec![
            Step { word: 0, op: StepOp::PushGame },
            Step { word: 1, op: StepOp::Attr { target: Kind::Game, attr: 0x42, inline: Vec::new() } },
            Step { word: 2, op: StepOp::Attr { target: Kind::Camera, attr: 0x48, inline: Vec::new() } },
            Step { word: 3, op: StepOp::Apply },
        ];
        assert_eq!(rt.exec_action(&restore, 0, 0, 0, [0; 3], &mut armed), None);
        assert_eq!(rt.abroad.stage.mode, 0);
        let read = vec![
            Step { word: 0, op: StepOp::PushGame },
            Step { word: 1, op: StepOp::Attr { target: Kind::Game, attr: 0x42, inline: Vec::new() } },
            Step { word: 2, op: StepOp::Attr { target: Kind::Camera, attr: 0x10, inline: Vec::new() } },
            Step { word: 3, op: StepOp::PushConst(0) },
            Step { word: 4, op: StepOp::Compare("==") },
            Step { word: 5, op: StepOp::Apply },
        ];
        assert!(rt.eval_condition(&read, 0, 0, [0; 3]));
    }

    #[test]
    fn instance_apply_flags_toggle_on_player_and_are_readable() {
        let mut rt = runtime();
        let enter = vec![
            Step { word: 0, op: StepOp::PushPlayer },
            Step { word: 1, op: StepOp::Attr { target: Kind::Instance, attr: 0x4E, inline: Vec::new() } },
            Step { word: 2, op: StepOp::Apply },
        ];
        let leave = vec![
            Step { word: 0, op: StepOp::PushPlayer },
            Step { word: 1, op: StepOp::Attr { target: Kind::Instance, attr: 0x4F, inline: Vec::new() } },
            Step { word: 2, op: StepOp::Apply },
        ];
        let read = |attr| vec![
            Step { word: 0, op: StepOp::PushPlayer },
            Step { word: 1, op: StepOp::Attr { target: Kind::Instance, attr, inline: Vec::new() } },
            Step { word: 2, op: StepOp::PushConst(1) },
            Step { word: 3, op: StepOp::Compare("==") },
            Step { word: 4, op: StepOp::Apply },
        ];
        let mut armed = Vec::new();
        assert_eq!(rt.exec_action(&enter, 0, 0, 0, [0; 3], &mut armed), Some((2, 3)), "a frame later");
        assert!(rt.eval_condition(&read(0x4E), 0, 0, [0; 3]));
        assert_eq!(rt.exec_action(&leave, 0, 0, 0, [0; 3], &mut armed), None);
        assert!(!rt.eval_condition(&read(0x4F), 0, 0, [0; 3]));
    }

    #[test]
    fn instance_numeric_attributes_fail_closed_until_written() {
        let mut rt = runtime();
        let read = |attr| vec![
            Step { word: 0, op: StepOp::PushObj { index: 1, kind: Kind::Instance } },
            Step { word: 1, op: StepOp::Attr { target: Kind::Instance, attr, inline: Vec::new() } },
            Step { word: 2, op: StepOp::PushConst(1) },
            Step { word: 3, op: StepOp::Compare("==") },
            Step { word: 4, op: StepOp::Apply },
        ];
        assert!(!rt.eval_condition(&read(0x24), 0, 0, [0; 3]));
        let write = vec![
            Step { word: 0, op: StepOp::PushObj { index: 1, kind: Kind::Instance } },
            Step { word: 1, op: StepOp::Attr { target: Kind::Instance, attr: 0x24, inline: Vec::new() } },
            Step { word: 2, op: StepOp::PushConst(1) },
            Step { word: 3, op: StepOp::Assign },
        ];
        let mut armed = Vec::new();
        assert_eq!(rt.exec_action(&write, 0, 0, 0, [0; 3], &mut armed), None);
        assert!(rt.eval_condition(&read(0x24), 0, 0, [0; 3]));
    }

    #[test]
    fn game_87_and_88_turn_music_modifiers_on_and_off() {
        let mut rt = runtime();
        let set = |attr, value| vec![
            Step { word: 0, op: StepOp::PushGame },
            Step { word: 1, op: StepOp::Attr { target: Kind::Game, attr, inline: Vec::new() } },
            Step { word: 2, op: StepOp::PushConst(value) },
            Step { word: 3, op: StepOp::Assign },
        ];
        let mut armed = Vec::new();
        for (attr, value) in [(0x87, 13), (0x88, 13), (0xA8, 13)] {
            assert_eq!(rt.exec_action(&set(attr, value), 0, 0, 0, [0; 3], &mut armed), None);
        }
        assert_eq!(rt.take_music_orders(), [(13, true), (13, false)]);
        assert!(rt.take_music_orders().is_empty());
    }

    #[test]
    fn scripts_order_snow_rain_and_the_fog_of_a_unit() {
        let mut rt = runtime();
        let of = |thing, attr| Val::Attr { target: Box::new(thing), attr, inline: Vec::new() };
        let game = |attr| of(Val::Obj(Kind::Game, Id::Game), attr);
        for (what, value) in [(game(0x58), 80), (game(0x59), 200), (of(Val::Obj(Kind::Ins1, Id::Number(7)), 0x70), 9000), (of(Val::Obj(Kind::Ins1, Id::Number(7)), 0x71), 7000)] {
            rt.assign_target(&what, Val::Num(value), 0, 0, [0; 3]);
        }
        let air = &rt.abroad.stage.air;
        assert_eq!((air.snow, air.rain, air.fog(Some(7), [12000, 11000])), (80, 200, [9000, 7000]));
    }

    #[test]
    fn scripts_and_objects_move_parts_of_the_level() {
        let mut events = runtime();
        // Object 2 is the terrain group 7.
        events.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        events.data[0x60] = 4;
        events.data[0x62] = 7;
        events.terrain = vec![TerrainGroup { follows: 40, ..TerrainGroup::new(3, 0) }, TerrainGroup::new(7, 0)];
        events.first_flags = vec![0; 2];
        events.positions.push((40, [10, 20, 30]));
        events.lift_terrain(0, Id::Desc(2), 0x2C, &[1280, 100]);
        let height = |events: &mut EventRuntime, ticks| {
            (0..ticks).for_each(|_| events.move_terrain());
            events.terrain()[1].offset
        };
        assert_eq!(height(&mut events, 100), [0, 0, 640], "half of its 100 frames");
        assert_eq!(height(&mut events, 200), [0, 0, 1280]);
        assert_eq!(events.water_rise(), 0);
        events.lift_terrain(0, Id::Desc(2), 0x2E, &[280, 1]);
        assert_eq!((height(&mut events, 2), events.water_rise()), ([0, 0, 280], -1000), "the water goes with it");
        events.set_terrain(0, Id::Desc(2), 0x0A, true);
        assert_eq!(events.changed_groups(), (BTreeMap::from([(7, 3)]), BTreeMap::from([(7, (280, true))])));
        assert_eq!(events.terrain()[0].offset, [0; 3]);
        events.here.insert(40, [10, 25, 90]);
        events.move_terrain();
        assert_eq!(events.terrain()[0].offset, [0, 5, 60], "as far as its object");
    }

    #[test]
    fn scripts_speak_of_all_the_objects_of_a_name() {
        let mut events = runtime();
        // Object 2 is every `blk`, object 3 the marker 40.
        events.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        events.data[0x60] = 2;
        events.data[0x68..0x6C].copy_from_slice(&0x70u32.to_le_bytes());
        events.data[0x70..0x75].copy_from_slice(b"blk?\0");
        events.data[0x2C..0x30].copy_from_slice(&0x80u32.to_le_bytes());
        events.data[0x80] = 1;
        events.data[0x88] = 40;
        let mut add = |id, slot, name: &str, at, turn| {
            events.placed.insert(id, Placed { slot, rotation: [0, 0, turn], name: name.to_string(), campath: None });
            events.positions.push((id, at));
        };
        add(40, 0, "marker", [1000, 0, 0], 1024);
        add(41, 1, "blk", [1100, 0, 0], 1024);
        add(42, 2, "blk", [5000, 0, 0], 0);
        add(43, 3, "crate", [1000, 0, 0], 0);
        let push = |index, kind| StepOp::PushObj { index, kind };
        let attr = |target, attr| StepOp::Attr { target, attr, inline: Vec::new() };
        let clause = |many, value, sign| [push(3, Kind::Instance), attr(Kind::Instance, value), many, attr(Kind::SubList, value), StepOp::Compare(sign), StepOp::Apply];
        let ask = |events: &EventRuntime, clauses: &[[StepOp; 6]]| {
            let steps: Vec<_> = clauses.iter().flatten().map(|op| Step { word: 0, op: op.clone() }).collect();
            let weighed = events.weigh(&steps, 0, 0, [0; 3]).expect("it can be told");
            (weighed.misses, weighed.found)
        };
        let blocks = || push(2, Kind::SubList);
        let there = clause(blocks(), 5, "==");
        let turned = clause(StepOp::PushList(0), 9, "==");
        assert_eq!(ask(&events, &[there.clone(), turned.clone()]), (0, vec![vec![41], vec![41]]), "one is there, turned so");
        assert_eq!(ask(&events, &[clause(blocks(), 5, "!=")]).0, 1, "not all are away");
        events.here.insert(41, [1100, 0, 5000]);
        assert_eq!(ask(&events, &[there.clone(), turned.clone()]), (2, vec![vec![], vec![]]));
        assert_eq!(ask(&events, &[clause(blocks(), 5, "!=")]).0, 0);
        events.here.insert(42, [1000, 100, 0]);
        assert_eq!(ask(&events, &[there, turned]), (1, vec![vec![42], vec![]]), "the other one, which is not turned");
        events.visitors.insert(99, "blk".into());
        events.placed.insert(99, Placed { slot: 1 << 24, rotation: [0; 3], name: "blk".into(), campath: None });
        events.here.insert(99, [1000, 0, 100]);
        let there = [clause(blocks(), 5, "==")];
        assert_eq!(ask(&events, &there), (0, vec![vec![42, 99]]), "a descriptor without a unit means all");
        let unit = events.data[0x60..].windows(4).position(|word| word == 0x70u32.to_le_bytes()).unwrap() + 0x60 - 4;
        events.data[unit] = 7;
        assert_eq!(ask(&events, &there), (0, vec![vec![42]]), "with one, only its own");
        events.found = vec![vec![42]];
        let hide = Val::Attr { target: Box::new(Val::Obj(Kind::List, Id::List(0))), attr: 0x0A, inline: Vec::new() };
        events.assign_target(&hide, Val::Num(1), 0, 0, [0; 3]);
        assert_eq!(events.take_cast_orders(), [(2, CastOrder::Draw(false)), (2, CastOrder::Solid(false))]);
    }

    #[test]
    fn a_true_slot_without_an_action_runs_the_next_one() {
        // `event.03(0) == 7` holds, `== 9` does not; the actions set `.03(n)` to 5.
        let run = |control: i16, true_first: bool| {
            let mut rt = runtime();
            let mut record = |words: &[i16]| {
                let at = rt.data.len() as u32;
                rt.data.extend(words.iter().flat_map(|word| word.to_le_bytes()));
                Some(crate::event_script::EventRecord { record_offset: at, length_words: words.len() as u16, flags: 0, bytecode_offset: at })
            };
            let ask = |number: i16| [6, 5, 1, 0, 2, 3, 0, 0xC, number, 4, 5, 7];
            let set = |var: i16| [8, 5, 1, 0, 2, 3, var, 0xC, 5, 3, 5, 9];
            let conditions = vec![record(&ask(if true_first { 7 } else { 9 })), record(&ask(9)), record(&ask(9))];
            let actions = vec![None, record(&set(1)), record(&set(2))];
            let signal = &mut rt.script.signals[0];
            (signal.control, signal.conditions, signal.actions) = (control, conditions, actions);
            rt.states[0].current_stream = 1;
            rt.pending[0] = vec![None; 3];
            // Its table names the second signal, whose first number is 7.
            rt.data[0x42..0x44].copy_from_slice(&(-2i16).to_le_bytes());
            rt.poll(&FrameState::without_player(crate::engine::frame::tests::world_with_floor(0, 0)));
            (rt.states[1].vars, rt.states[0].current_stream)
        };
        assert_eq!(run(1, true).0, [7, 5, 0, 0, 0], "the second condition is not asked, the third is");
        assert_eq!(run(1, false).0, [7, 0, 0, 0, 0]);
        assert_eq!(run(-3, true), ([7, 5, 0, 0, 0], 3), "a scene goes on after the slot that ran");
        assert_eq!(run(-3, false), ([7, 0, 0, 0, 0], 1), "or waits");
    }

    #[test]
    fn while_the_world_changes_he_is_in_neither_realm() {
        let mut rt = runtime();
        let mut now = |plane| {
            rt.see_realm(plane);
            [0x14, 0x15].map(|attr| {
                let ask = Val::Attr { target: Box::new(Val::Obj(Kind::Instance, Id::Player)), attr, inline: Vec::new() };
                rt.resolve(&ask, 0, 0, [0; 3]) == Some(Val::Num(1))
            })
        };
        assert_eq!(now(Some(Plane::Material)), [false, true]);
        assert_eq!(now(None), [false, false]);
        assert_eq!(now(Some(Plane::Spectral)), [true, false]);
    }

    #[test]
    fn what_waited_goes_on_before_any_condition_is_asked() {
        // Slot 0 waits to the end of its action, which sets `.03(1)` to 5 when
        // `.03(0)` is 7; slot 1 waits to set `.03(0)` to `then`.
        let run = |then: i16| {
            let mut rt = runtime();
            let mut record = |words: &[i16]| {
                let at = rt.data.len() as u32;
                rt.data.extend(words.iter().flat_map(|word| word.to_le_bytes()));
                Some(crate::event_script::EventRecord { record_offset: at, length_words: words.len() as u16, flags: 0, bytecode_offset: at })
            };
            let never = [6, 5, 1, 0, 2, 3, 0, 0xC, 1, 4, 5, 7];
            let conditions = vec![record(&[6, 5, 1, 0, 2, 3, 0, 0xC, 7, 4, 5, 7]), record(&never)];
            let actions = vec![record(&[8, 5, 1, 0, 2, 3, 1, 0xC, 5, 3, 5, 9]), record(&[8, 5, 1, 0, 2, 3, 0, 0xC, then, 3, 5, 9])];
            let signal = &mut rt.script.signals[0];
            (signal.conditions, signal.actions) = (conditions, actions);
            let signal = signal.clone();
            let late = event_decode::decode(&rt.data, &signal, signal.actions[1].as_ref().expect("an action")).expect("it can be read");
            rt.pending[0] = [Vec::new(), late].map(|steps| Some(Pending { steps, pc: 0, wake_tick: 1 })).into();
            rt.poll(&FrameState::without_player(crate::engine::frame::tests::world_with_floor(0, 0)));
            rt.states[1].vars
        };
        assert_eq!(run(7), [7, 5, 0, 0, 0], "it begins again in the tick in which it ends");
        assert_eq!(run(9), [9, 0, 0, 0, 0], "the condition is asked after both");
    }

    #[test]
    fn block_lets_an_action_run_once_and_is_nothing_in_a_condition() {
        let mut rt = runtime();
        let action = vec![
            Step { word: 0, op: StepOp::PushGame },
            Step { word: 1, op: StepOp::Attr { target: Kind::Game, attr: 0xA8, inline: Vec::new() } },
            Step { word: 2, op: StepOp::PushConst(7) },
            Step { word: 3, op: StepOp::Assign },
            Step { word: 4, op: StepOp::Block },
            Step { word: 5, op: StepOp::PushGame },
            Step { word: 6, op: StepOp::Attr { target: Kind::Game, attr: 0xA8, inline: Vec::new() } },
            Step { word: 7, op: StepOp::PushConst(9) },
            Step { word: 8, op: StepOp::Assign },
        ];
        let mut armed = Vec::new();
        assert_eq!(rt.exec_action(&action, 0, 0, 0, [0; 3], &mut armed), None);
        assert_eq!(rt.game_values.get(&(0xA8, Vec::new())), Some(&9), "it goes on");
        rt.note_once(0, 0);
        assert!(rt.spent.contains(&(0, 0)) && !rt.once);
        let condition = vec![
            Step { word: 0, op: StepOp::PushConst(1) },
            Step { word: 1, op: StepOp::Apply },
            Step { word: 2, op: StepOp::Block },
        ];
        assert!(rt.eval_condition(&condition, 0, 0, [0; 3]));
    }

    #[test]
    fn crossing_a_trigger_face_sets_its_signal_block_flag() {
        let mut rt = runtime();
        rt.signal_table = 0x90;
        rt.data[0x94..0x98].copy_from_slice(&7u32.to_le_bytes());
        rt.trigger_faces = vec![(0, [[100, 0, 0], [100, 0, 100], [100, 100, 0]])];
        rt.signal_blocks.clear();
        rt.update_trigger_faces([90, 20, 10]);
        assert!(rt.signal_blocks.is_empty());
        rt.update_trigger_faces([110, 20, 10]);
        assert_eq!(rt.signal_blocks.get(&7), Some(&1));
    }

    #[test]
    fn a_clause_may_be_a_bare_signal() {
        let mut rt = runtime();
        let fired = vec![
            Step { word: 0, op: StepOp::PushObj { index: 1, kind: Kind::Signal } },
            Step { word: 2, op: StepOp::Attr { target: Kind::Signal, attr: 0x32, inline: Vec::new() } },
            Step { word: 4, op: StepOp::Apply },
        ];
        assert!(!rt.eval_condition(&fired, 0, 0, [0; 3]), "unknown to the unit");
        rt.signal_blocks.insert(4, 0);
        assert!(!rt.eval_condition(&fired, 0, 0, [0; 3]));
        rt.fire(4);
        assert!(rt.eval_condition(&fired, 0, 0, [0; 3]));
    }

    #[test]
    fn the_engine_signals_only_a_unit_that_listens() {
        let mut rt = runtime();
        rt.signal(UNIT_LOADED);
        assert!(rt.fired.is_empty());
        rt.data[0xBC..0xC0].copy_from_slice(&0x18cu32.to_le_bytes());
        rt.signal(UNIT_LOADED);
        assert_eq!((rt.fired.clone(), rt.signal_blocks.get(&(-4i16 as u16))), (vec![0xFFFC], Some(&1)));
    }

    /// `object.05 == player.05`, with how near when it is given.
    fn near(reach: Option<(u16, Vec<i16>)>) -> Vec<Step> {
        let attr = |target, attr, inline| Step { word: 0, op: StepOp::Attr { target, attr, inline } };
        let mut steps = vec![
            Step { word: 0, op: StepOp::PushObj { index: 2, kind: Kind::Instance } },
            attr(Kind::Instance, 5, Vec::new()),
        ];
        steps.extend(reach.map(|(kind, size)| attr(Kind::Vec3, kind, size)));
        steps.extend([
            Step { word: 0, op: StepOp::PushPlayer },
            attr(Kind::Instance, 5, Vec::new()),
            Step { word: 0, op: StepOp::Compare("==") },
            Step { word: 0, op: StepOp::Apply },
        ]);
        steps
    }

    #[test]
    fn a_place_is_reached_before_he_stands_on_it() {
        let mut rt = runtime();
        rt.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        rt.data[0x60..0x62].copy_from_slice(&1i16.to_le_bytes());
        rt.data[0x68..0x6C].copy_from_slice(&77u32.to_le_bytes());
        rt.positions = vec![(77, [1000, 0, 0])];
        let at = |reach, player| rt.eval_condition(&near(reach), 0, 0, player);
        assert!(at(None, [1160, -160, 160]) && !at(None, [1161, 0, 0]));
        assert!(at(Some((0x17, vec![500])), [1300, 300, 0]) && !at(Some((0x17, vec![500])), [1300, 400, 0]));
        assert!(at(Some((0x18, vec![500, 50])), [1400, 0, 49]) && !at(Some((0x18, vec![500, 50])), [1400, 0, 50]));
        assert!(at(Some((0x19, vec![10, 20, 30])), [1010, 20, -30]) && !at(Some((0x19, vec![10, 20, 30])), [1011, 0, 0]));
        assert!(!at(Some((0x17, vec![32767])), NOWHERE));
    }

    #[test]
    fn a_place_that_only_waits_for_the_button_is_told() {
        let mut rt = runtime();
        rt.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        rt.data[0x60..0x62].copy_from_slice(&1i16.to_le_bytes());
        rt.data[0x68..0x6C].copy_from_slice(&77u32.to_le_bytes());
        rt.positions = vec![(77, [1000, 0, 0])];
        let button = |with| {
            let read = StepOp::Attr { target: Kind::Game, attr: 0x1B, inline: Vec::new() };
            [StepOp::PushGame, read, StepOp::PushConst(with), StepOp::Compare("=="), StepOp::Apply].map(|op| Step { word: 0, op })
        };
        let mut steps = near(Some((0x17, vec![500])));
        steps.extend(button(0x20));
        let told = |steps: &[Step], word, player| rt.weigh(steps, 0, word, player).and_then(|weighed| weighed.to_use());
        assert_eq!(told(&steps, 0, [1300, 0, 0]), Some([1000, 0, 0]));
        assert_eq!(told(&steps, 0x20, [1300, 0, 0]), None, "it is held");
        assert_eq!(told(&steps, 0, [2300, 0, 0]), None, "too far away");
        assert_eq!(told(&button(0x20), 0, [1300, 0, 0]), None, "nowhere in particular");
        let mut other = near(None);
        other.extend(button(1));
        assert_eq!(told(&other, 0, [1000, 0, 0]), None, "another button");
    }

    #[test]
    fn a_button_is_held_whatever_else_is() {
        let mut rt = runtime();
        let held = vec![
            Step { word: 0, op: StepOp::PushGame },
            Step { word: 1, op: StepOp::Attr { target: Kind::Game, attr: 0x1B, inline: Vec::new() } },
            Step { word: 3, op: StepOp::PushConst(0x20) },
            Step { word: 5, op: StepOp::Compare("==") },
            Step { word: 6, op: StepOp::Apply },
        ];
        rt.plane = None;
        assert!(rt.eval_condition(&held, 0, 0x21, [0; 3]));
        assert!(!rt.eval_condition(&held, 0, 1, [0; 3]));
    }

    #[test]
    fn signal_attr_32_reads_the_room_block_flag_when_present() {
        let mut rt = runtime();
        let read = vec![
            Step { word: 0, op: StepOp::PushObj { index: 1, kind: Kind::Signal } },
            Step { word: 1, op: StepOp::Attr { target: Kind::Signal, attr: 0x32, inline: Vec::new() } },
            Step { word: 2, op: StepOp::PushConst(1) },
            Step { word: 3, op: StepOp::Compare("==") },
            Step { word: 4, op: StepOp::Apply },
        ];
        assert!(!rt.eval_condition(&read, 0, 0, [0; 3]));
        rt.signal_blocks.insert(4, 1);
        assert!(rt.eval_condition(&read, 0, 0, [0; 3]));
    }

    #[test]
    fn signal_attributes_round_trip_after_assignment() {
        let mut rt = runtime();
        let read = vec![
            Step { word: 0, op: StepOp::PushObj { index: 0, kind: Kind::Signal } },
            Step { word: 1, op: StepOp::Attr { target: Kind::Signal, attr: 0x32, inline: Vec::new() } },
            Step { word: 2, op: StepOp::PushConst(1) },
            Step { word: 3, op: StepOp::Compare("==") },
            Step { word: 4, op: StepOp::Apply },
        ];
        assert!(!rt.eval_condition(&read, 0, 0, [0; 3]));
        let write = vec![
            Step { word: 0, op: StepOp::PushObj { index: 0, kind: Kind::Signal } },
            Step { word: 1, op: StepOp::Attr { target: Kind::Signal, attr: 0x32, inline: Vec::new() } },
            Step { word: 2, op: StepOp::PushConst(1) },
            Step { word: 3, op: StepOp::Assign },
        ];
        let mut armed = Vec::new();
        assert_eq!(rt.exec_action(&write, 0, 0, 0, [0; 3], &mut armed), None);
        assert!(rt.eval_condition(&read, 0, 0, [0; 3]));
    }

    #[test]
    fn a_script_moves_an_object_along_its_path_and_reads_where_it_is() {
        let mut rt = runtime();
        // Object 2 of signal 0 is the instance with id 5.
        rt.data[0x28..0x2C].copy_from_slice(&0x60u32.to_le_bytes());
        rt.data[0x60] = 1;
        rt.data[0x68] = 5;
        let chain = |attrs: &[(u16, &[i16])]| {
            attrs.iter().fold(Val::Obj(Kind::Spline, Id::Desc(2)), |target, (attr, inline)| Val::Attr {
                target: Box::new(target),
                attr: *attr,
                inline: inline.to_vec(),
            })
        };
        assert_eq!(rt.resolve(&chain(&[(0x28, &[])]), 0, 0, [0; 3]), None, "what has no path cannot be read");
        rt.movers.insert(5, crate::engine::movers::tests::mover(0x0100_0000, 1, &[]));
        rt.assign_target(&chain(&[(0x1C, &[])]), Val::Num(7), 0, 0, [0; 3]);
        assert_eq!(rt.resolve(&chain(&[(0x29, &[])]), 0, 0, [0; 3]), Some(Val::Num(1)));
        rt.assign_target(&chain(&[(0x28, &[])]), Val::Num(4), 0, 0, [0; 3]);
        assert_eq!(rt.resolve(&chain(&[(0x0F, &[])]), 0, 0, [0; 3]), Some(Val::Num(4)));
        rt.order_path(&chain(&[(0x1F, &[2, 8]), (0x0D, &[])]), None, 0);
        rt.assign_target(&chain(&[(0x1C, &[]), (0x22, &[])]), Val::Num(3), 0, 0, [0; 3]);
        let orders: Vec<PathOrder> = rt.take_path_orders().into_iter().map(|(_, order)| order).collect();
        let expected = [
            PathOrder::GoTo(7, Round::No),
            PathOrder::Frame(4),
            PathOrder::Between(Some([2, 8])),
            PathOrder::Play(true),
            PathOrder::GoTo(3, Round::Forwards),
        ];
        assert_eq!(orders, expected);
    }

    #[test]
    fn dupeq_increments_and_decrements_the_top_attribute() {
        let mut rt = runtime();
        rt.states[1].vars[0] = 5;
        let target = vec![
            Step { word: 0, op: StepOp::PushObj { index: 0, kind: Kind::Event } },
            Step { word: 1, op: StepOp::Attr { target: Kind::Event, attr: 3, inline: vec![0] } },
        ];
        let mut inc = target.clone();
        inc.push(Step { word: 2, op: StepOp::DupEq(0x11) });
        let mut dec = target;
        dec.push(Step { word: 2, op: StepOp::DupEq(0x12) });
        let mut armed = Vec::new();
        assert_eq!(rt.exec_action(&inc, 0, 0, 0, [0; 3], &mut armed), None);
        assert_eq!(rt.states[1].vars[0], 6);
        assert_eq!(rt.exec_action(&dec, 0, 0, 0, [0; 3], &mut armed), None);
        assert_eq!(rt.states[1].vars[0], 5);
    }

    #[test]
    fn game_flags_round_trip_through_assignments_and_conditions() {
        let mut rt = runtime();
        let action = vec![
            Step { word: 0, op: StepOp::PushGame },
            Step { word: 1, op: StepOp::Attr { target: Kind::Game, attr: 0xA8, inline: Vec::new() } },
            Step { word: 2, op: StepOp::PushConst(7) },
            Step { word: 3, op: StepOp::Assign },
        ];
        let mut armed = Vec::new();
        assert_eq!(rt.exec_action(&action, 0, 0, 0, [0; 3], &mut armed), None);
        let condition = vec![
            Step { word: 0, op: StepOp::PushGame },
            Step { word: 1, op: StepOp::Attr { target: Kind::Game, attr: 0xA8, inline: Vec::new() } },
            Step { word: 2, op: StepOp::PushConst(7) },
            Step { word: 3, op: StepOp::Compare("==") },
            Step { word: 4, op: StepOp::Apply },
        ];
        assert!(rt.eval_condition(&condition, 0, 0, [0; 3]));
    }

    #[test]
    fn monitor_timer_suspends_and_resumes_the_action() {
        let mut rt = runtime();
        let action = vec![
            Step { word: 0, op: StepOp::PushGame },
            Step { word: 1, op: StepOp::Attr { target: Kind::Game, attr: 0x31, inline: vec![10] } },
            Step { word: 2, op: StepOp::Apply },
            Step { word: 3, op: StepOp::PushObj { index: 0, kind: Kind::Event } },
            Step { word: 4, op: StepOp::Attr { target: Kind::Event, attr: 0x1A, inline: Vec::new() } },
            Step { word: 5, op: StepOp::Apply },
        ];
        let mut armed = Vec::new();
        let paused = rt.exec_action(&action, 0, 0, 0, [0; 3], &mut armed).expect("timer");
        assert_eq!(paused, (20, 3));
        assert!(armed.is_empty());
        let resumed = rt.exec_action(&action, paused.1, 0, 0, [0; 3], &mut armed);
        assert_eq!(resumed, None);
        assert_eq!(armed, vec![1]);
    }
}

