//! Ordered 18-stage frame pipeline.
//!
//! The original in-game frame coordinator runs a fixed list of subsystems in a
//! documented order (`docs/notes/actor-ai.md`, section 1). That order is
//! behaviour: reordering two stages can change the observable state of the same
//! inputs. [`STAGE_ORDER`] is therefore the single ordered definition, and
//! [`FrameState::run_tick`] is the only driver.
//!
//! Stages 1, 2, 6, 9, 12, 15 and 18 are implemented for this milestone.
//! The remaining stages are **named no-ops** with
//! the documented name, never `todo!()`: adding AI, animation, contact or
//! streaming later is filling a body, not editing the loop.
//!
//! Stage 8 (the four-step player move/collide/commit solver) stays a named
//! no-op: the original's exact solver is UNKNOWN and is not claimed. The
//! deterministic horizontal sweep and the gravity/ground resolver live beside
//! the movement they resolve, in stage 9, so the two cannot drift apart. That
//! resolver is a correct deterministic implementation, not a reproduction of the
//! original.
//!
//! Gravity acts only when the loaded collision mesh carries walkable floor
//! triangles. A synthetic or geometry-free world has no ground plane, so stage 9
//! leaves `Y` untouched and the synthetic determinism goldens stay stable.
//!
//! A jump is a deterministic input edge, not a timer: the `Jump` press edge
//! replaces the vertical velocity with a documented synthetic upward impulse
//! **only while the player ended the previous tick grounded**. Rising motion is
//! resolved by the same collision mesh, which clamps the head at the lowest
//! surface above the feet. A jump therefore cannot start in mid-air and there is
//! no double jump; landing re-enables the next press edge. The velocity and the
//! grounded flag are diagnostics and are not part of the canonical fold.
//!
//! The player is updated twice per tick, exactly as documented: first by the
//! direct player path (stage 9) and again as an ordinary live object in the
//! generic per-object pass (stage 12). The double update is original behaviour
//! and must not be "fixed" here.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use crate::engine::doorway::Doorway;
use crate::engine::pace::Pace;
use crate::engine::actor::{ActorProfile, ActorRuntime};
use crate::engine::axis::{HORIZONTAL_A, HORIZONTAL_B, UP};
use crate::engine::class::{CLASS_TABLE, Hooks, Query, RenderClass, classify};
use crate::engine::clock::{ObjectTick, SimClock};
use crate::engine::dissolve::Pulse;
use crate::engine::collision::{Body, Bump, CollisionMesh, GroundProbe, MAX_STEP_UP_UNITS, PLAYER_PROBE_DOWN};
use crate::engine::player_physics::{
    AIR_CONTROL_FORWARD, DRIFT, FALL_AFTER_ATTACK_BELOW, FALL_STATE_BELOW, START_HOLDS_KEYS, TURN_ON_SPOT, GLIDE_KEPT_TICKS, GLIDE_OPEN_TICKS, HIGH_JUMP_AIR_CONTROL_FORWARD, HIGH_JUMP_VELOCITY,
    HIGH_TAKEOFF_TICKS, MOVING_HIGH_TAKEOFF_TICKS, GLIDE_DESCENT, GRAVITY, JUMP_VELOCITY, KEYBOARD_MAGNITUDE, RUNNING_JUMP_FORWARD,
    RUNNING_TAKEOFF_TICKS, STANDING_TAKEOFF_TICKS, angle_diff, approach, direction_angle,
    glide_turn_step, ground_forward_per_frame, quarter, step_along, stick_magnitude, turn_step,
};

/// Which jump the press started (`docs/notes/player-physics.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JumpKind {
    Standing,
    /// As from standing, while a walk comes to its stop: he crouches less.
    Stopping,
    Running,
    /// Crouch held: from the crouch state, or `moving` from the move state.
    High { moving: bool },
}

impl JumpKind {
    /// The crouch clip the press plays (the idle/move/crouch state's switch).
    fn crouch_clip(self) -> PlayerClip {
        match self {
            Self::Standing => PlayerClip::once(34, 2),
            Self::Running | Self::Stopping => PlayerClip::once(26, 0),
            Self::High { moving: false } => PlayerClip::once(38, 1),
            Self::High { moving: true } => PlayerClip::once(26, 1),
        }
    }

    /// The clip the jump state plays at take-off.
    fn air_clip(self) -> PlayerClip {
        match self {
            Self::Standing | Self::Stopping => PlayerClip::once(35, 0),
            Self::Running => PlayerClip::once(27, 0),
            Self::High { .. } => PlayerClip::once(39, 0),
        }
    }

    fn takeoff_ticks(self) -> u32 {
        match self {
            Self::Standing => STANDING_TAKEOFF_TICKS,
            Self::Running | Self::Stopping => RUNNING_TAKEOFF_TICKS,
            Self::High { moving: false } => HIGH_TAKEOFF_TICKS,
            Self::High { moving: true } => MOVING_HIGH_TAKEOFF_TICKS,
        }
    }

    /// Which of the crouches of [`crate::player_moves::Gaits`] it is.
    fn crouch(self) -> usize {
        match self {
            Self::Standing => 0,
            Self::Running | Self::Stopping => 1,
            Self::High { moving } => 2 + usize::from(moving),
        }
    }

    /// `(vertical, forward, air control)` at take-off.
    fn takeoff(self) -> (i64, i64, i64) {
        match self {
            Self::Standing | Self::Stopping => (JUMP_VELOCITY, 0, AIR_CONTROL_FORWARD),
            Self::Running => (JUMP_VELOCITY, RUNNING_JUMP_FORWARD, 0),
            Self::High { .. } => (HIGH_JUMP_VELOCITY, 0, HIGH_JUMP_AIR_CONTROL_FORWARD),
        }
    }
}

/// A jump in progress (`docs/notes/player-physics.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlayerJump {
    /// Crouching before take-off: ticks left, which jump, and the binary `angle`
    /// that he turns to in a running one. `short`: the button was let go meanwhile.
    Prepare { ticks: u32, kind: JumpKind, angle: i64, short: bool },
    /// Airborne: a constant horizontal speed (world units per 1/30 s frame)
    /// along a binary `angle`. `control` is the forward speed the stick sets
    /// (the standing and the high jump): his body goes on facing where he took
    /// off. With `0` he goes where he faces, and turns to `angle` on the way.
    Air { speed: i64, angle: i64, control: i64 },
    /// Gliding while the jump button is held: no gravity, a constant descent,
    /// forward along the facing, which turns toward `target`.
    /// `slow`: with the sneak button, and its clip.
    Glide { target: i64, ticks: u32, lean: i8, slow: bool },
}

/// He slides down a slope that he cannot stand on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Slide {
    /// He went onto it with his back to the way down.
    back: bool,
    /// How fast he falls, per 1/30 s frame, and where the slope takes him in this tick.
    velocity: i64,
    step: [i32; 2],
}

pub mod gate;
pub mod bars;
mod carries;
pub mod arms;
mod death;
pub mod posture;
mod fades;
pub mod flinch;
mod brood;
pub mod maggots;
mod thrown;
mod burrow;
mod flocks;
mod lair;
mod lurk;
mod near;
pub mod look;
pub mod passing;
mod powers;
pub mod afar;
pub mod beyond;
pub mod strays;
mod remember;
mod scripts;
pub mod stance;
mod ways;
pub mod wet;

/// What a script can ask about Raziel, wherever he is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlayerView {
    /// The unit he is in.
    pub unit: Option<i16>,
    /// Bits of what he does now.
    pub doing: u32,
    /// Bits of what he has done at least once.
    pub done: u32,
    /// Bits of what he could do here ([`near`]).
    pub near: u32,
    /// Whether his health is full.
    pub full: bool,
    /// What he can do (`docs/notes/abilities.md`).
    pub abilities: u32,
    /// Whether there is something in his hand.
    pub carries: bool,
    /// Bits of where he is in the water (`docs/notes/swimming.md` §1).
    pub water: i32,
    /// Where he is, in the coordinates of the unit that asks. A unit that is
    /// not next to his does not see him.
    pub at: Option<[i32; 3]>,
    /// The buttons he holds, as scripts read them.
    pub word: i32,
}

/// How far a slope takes him in one tick, seen from above, when he falls that fast.
fn slide_step(down: [f32; 2], falls: i64) -> [i32; 2] {
    let speed = falls.max(LEAST_SLIDE) as f32 / 2.0;
    down.map(|part| (part * speed).round() as i32)
}

impl PlayerView {
    pub const RUNNING_JUMP: u32 = 1 << 5;
    pub const TAKES_HOLD: u32 = 1 << 9;
    pub const HOLDS: u32 = 1 << 10;
    pub const AIMS: u32 = 1 << 17;
    pub const SWIMS: u32 = 1 << 18;
    /// He faces the enemy he has chosen.
    pub const FACES: u32 = 1 << 25;
    pub const STRIKES: u32 = 1 << 29;
    pub const WARPS: u32 = 1 << 31;
    pub const FED: u32 = 1 << 12;
    pub const PERISHED: u32 = 1 << 15;
    pub const DEEP: i32 = 0x10;
    pub const OVER_WATER: i32 = 0x20;
    pub const AT_SURFACE: i32 = 0x40;
}

/// The clip Raziel's jump, fall or glide state switches to
/// (`docs/notes/player-physics.md` §5e): presentation only, never folded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerClip {
    pub clip: usize,
    pub interp_frames: u8,
    pub looping: bool,
    /// Interpolation frames into whatever follows; `0` leaves it to that.
    pub leave_frames: u8,
    /// Tells two attacks with the same clip apart.
    pub serial: u64,
    /// Only the torso plays it; the legs go on with the motion map.
    pub torso: bool,
    /// A clip for each section when they differ; `None` plays `clip` on all.
    pub sections: Option<[usize; 3]>,
    /// The torso stays at the end of its clip.
    pub kept: bool,
    /// The walk's, which goes at the speed of the stick.
    pub paced: Option<Paced>,
    /// What his chest plays by itself over the sections.
    pub chest: Option<Chest>,
}

/// A clip of his chest that goes on or changes whatever his legs do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chest {
    pub clip: usize,
    pub blend: u8,
    pub looping: bool,
    pub serial: u64,
}

/// Where a clip of the walk began and how much of it has gone, in time units
/// and with the blend into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paced {
    pub first: u16,
    pub clock: u64,
}

impl PlayerClip {
    const fn once(clip: usize, interp_frames: u8) -> Self {
        Self { clip, interp_frames, looping: false, leave_frames: 0, serial: 0, torso: false, sections: None, kept: false, paced: None, chest: None }
    }

    const fn looped(clip: usize, interp_frames: u8) -> Self {
        Self { looping: true, ..Self::once(clip, interp_frames) }
    }
}

/// Where Raziel's walk is on the ground (`docs/notes/raziel-animation.md`
/// §3c): standing, turning on the spot toward the stick, starting off,
/// walking, or coming to a stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Stride {
    #[default]
    Still,
    Turn { side: usize, target: i64, play: Play },
    Start(Play),
    Walk,
    /// The same, at the pace of the stick, when his clips are known.
    Pace(Pace),
    /// Without a sound, or crouched (`low`).
    Creep { low: bool, play: Play },
    Stop(Play),
}

/// His bone 1 this far under the water's surface is deep water: the swim
/// state with the ability, otherwise death in material
/// (`docs/notes/water.md`). The game's own swim data sets it.
use crate::engine::swim::SWIM_DEPTH;

/// What a clip goes on in a tick, 100 to a frame of most clips.
const CLIP_UNITS: u64 = 50;

/// The floors of the units around that are this near are looked at: farther than he
/// comes before they are told again.
pub const FLOOR_REACH: i32 = 512;
/// Solid things as near as this are looked at for a ledge.
const LEDGE_SIGHT: i32 = 512;
/// Faces of the units around this near could be between him and his camera, at
/// its farthest (4096).
const SIGHT_REACH: i32 = 4400;

/// The stick this far off his facing turns him on the spot first.
const TURN_ON_THE_SPOT: i64 = 0x200;

/// Nearer than this to its origin he stands in a doorway.
const DOORWAY_DEPTH: i64 = 200;

/// The fall state's clip: `36`, 4 interpolation frames, once.
const FALL_CLIP: PlayerClip = PlayerClip::once(36, 4);

/// Blend frames into the walk: from its start, and from standing when the
/// stick is not at its end.
const WALK_BLEND: u8 = 11;
const SLOW_BLEND: u8 = 3;

/// The clip of standing, of the motion map.
const IDLE_CLIP: usize = 0;
/// Idle, he plays this clip once every 900 frames.
const FIDGET_EVERY: u64 = 900 * 2;
use crate::engine::determinism::{WorldEntry, WorldState, world_state_hash_with_interactions};
use crate::engine::events::{EngineEvent, EventQueue};
use crate::engine::input::{InputButton, InputEvent, InputFrame, InputQueue};
use crate::engine::event_runtime::{EventRuntime, UNIT_ENTERED, controller_word};
use crate::engine::event_runtime::abroad::Abroad;
use crate::engine::shadows::{self, Under};
use crate::engine::shatter::Splinters;
use crate::engine::force::{self, Bolt, Thing};
use crate::engine::thrown::Missile as Flies;
use crate::engine::glyphs;
use crate::engine::reaver::{self, Reaver};
use crate::engine::weapons::{Means, Stab};
use afar::{Deed, Harm, Hit, Open};
use crate::engine::monster_rivals::meet;
use crate::engine::whirl::{self, Circle};
use crate::engine::touch::{Struck, Touch};
use crate::engine::hint::Hint;
use crate::engine::daytime::{Daytime, Phase};
use crate::level::{TerrainGroup, Who};
use crate::engine::blocks::{self, Block, Doing, Hold};
use crate::engine::pickups::{Energy, Pickup};
use crate::engine::movers::{Mover, Ride};
use crate::engine::picture::{Fade, Shake};
use crate::engine::cast::{Cast, CastOrder, Manner};
use crate::engine::gaze::{Gaze, Tilt};
use crate::engine::glyphs::Touched;
use crate::engine::hum;
use crate::engine::lighting::Shine;
use crate::engine::soundscape::{Cue, SoundOrder};
use crate::engine::shatter::Wreck;
use crate::sfx::Happening;
use crate::engine::scenes::{PlayerOrder, Puppet, SceneCue, SceneView};
use crate::engine::switches::{Switch, Use};
use crate::engine::interaction::{
    ActivateTarget, InteractOutcome, InteractTrigger, InteractionLayer,
};
use crate::engine::follow_camera::{FollowCamera, Followed};
use crate::engine::grip::{Flight, Grip};
use crate::engine::monster_ground::Soil;
use crate::engine::monster_hurt::Exposure;
use crate::engine::soul::{Devour, Fate, Soul};
use crate::engine::soul_eater::Sucker;
use crate::engine::live::{Form, LiveArena, LiveId, LiveObject};
use crate::engine::monster_cling::wall_behind;
use crate::engine::monster::{CRAWLER, Duty, Footing, GROUND_PROBE_DEPTH, MonsterBrain, MonsterSetup, NO_STATE, SWIMMER};
use crate::engine::climb::{self, Climb};
use crate::engine::blood::{Bleeding, Blood, Flow, Wound, HAND_DROPS, MARKER_DROPS, PLAYER_DROPS, WEAPON_DROPS, WORLD_DROPS};
use crate::engine::monster_fight::{MonsterAct, Play, Shot};
use crate::engine::monster_hurt::Blow;
use crate::engine::perception::{self, Prey, SenseTurns};
use crate::engine::player_attack::Swing;
use crate::engine::planner::{Near, Planner};
use crate::engine::player_health::HealthEvent;
use crate::engine::rumble::{self, Shock};
use crate::engine::realm::{self, Realm, RealmAnchor, TICK_TIME_MULT};
use crate::engine::tracker::{ObjectTracker, TrackerError};
use crate::engine::world::World;
use crate::player_moves::{FIDGET_BLEND, FIDGET_CLIP, PlayerMoves, TrailRecord, RUNNING, STANDING};
use crate::pose;
use crate::engine::updraft::{Lift, Updraft};
use crate::switch_data::Hazard;

/// The player's authored placed name. The spawn policy binds this record.
pub const PLAYER_NAME: &str = "raziel";

/// Direct translation speed in integer world units per tick.
///
/// Stage 9 applies this delta through the deterministic horizontal sweep. The
/// sweep only reduces it when a wall is in the way.
/// The original's full-stick walk (`player_physics::ground_forward_per_frame`
/// at keyboard magnitude): 60 units per 1/30 s frame, 30 per tick.
pub const PLAYER_SPEED_UNITS_PER_TICK: i32 = 30;
/// Without a window nobody takes them.
const MAX_SOUND_ORDERS: usize = 256;

/// How fast he goes down a slope over 45 degrees at least, straight down and per
/// 1/30 s frame: the slope turns it into its own way (`player-physics.md`).
const LEAST_SLIDE: i64 = 48;
/// The clips of a slide, with his face down the slope and with his back to it.
const SLIDE_CLIPS: [usize; 2] = [73, 77];
const SLIDE_BLEND: u8 = 6;
/// The part of 4096 by which the normal of a floor points up, at least, for him
/// to stand on it: 45 degrees.
const USUAL_FOOTING: i16 = 0xB50;
/// How far under the lowest point of a unit a fall has left it. A chasm may go on
/// far under the last floor: scripts wait for him there, or a doorway.
const LOST_BELOW: i32 = 2000;

/// How far objects show in a unit that does not say how far its fog is.
pub const DEFAULT_CULL_RADIUS: i32 = 4096;

/// One stage of the documented frame coordinator.
///
/// The discriminants are the documented stage numbers and are part of the
/// determinism gate; never renumber or reorder them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Stage {
    /// 1. Frame delta / fixed-point timestep and tick-boundary input sampling.
    Clock = 1,
    /// 2. Per-frame scratch reset (contact lists, accumulators).
    ScratchReset = 2,
    /// 3. Script/event unit execution (16 units).
    ScriptUnits = 3,
    /// 4. Per-unit audio emitters.
    AudioEmitters = 4,
    /// 5. Clock / time-of-day.
    TimeOfDay = 5,
    /// 6. Object activation and distance culling (query hook).
    ActivationCull = 6,
    /// 7. Per-unit animation/timer advance.
    AnimationTimers = 7,
    /// 8. Player movement solver. Documented no-op: direct translation only.
    PlayerSolver = 8,
    /// 9. Player input to movement (direct translation).
    PlayerMovement = 9,
    /// 10. Pairwise contact broad phase and resolver.
    PairwiseContact = 10,
    /// 11. Hit-record pass per object.
    HitList = 11,
    /// 12. Per-object tick (`+0x1A8`).
    PerObjectTick = 12,
    /// 13. Area/trigger query pass.
    TriggerQuery = 13,
    /// 14. Moving-object world/contact pass.
    MovingContact = 14,
    /// 15. Render submission (CPU scene snapshot).
    RenderSubmission = 15,
    /// 16. Streaming / prefetch.
    Streaming = 16,
    /// 17. Particles.
    Particles = 17,
    /// 18. Post-frame spawn/despawn and object-tracker recompute.
    PostFrameChanges = 18,
}

impl Stage {
    /// Documented stage number. Never renumber.
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// Stable stage name used by the determinism golden table.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::ScratchReset => "scratch-reset",
            Self::ScriptUnits => "script-units",
            Self::AudioEmitters => "audio-emitters",
            Self::TimeOfDay => "time-of-day",
            Self::ActivationCull => "activation-cull",
            Self::AnimationTimers => "animation-timers",
            Self::PlayerSolver => "player-solver",
            Self::PlayerMovement => "player-movement",
            Self::PairwiseContact => "pairwise-contact",
            Self::HitList => "hit-list",
            Self::PerObjectTick => "per-object-tick",
            Self::TriggerQuery => "trigger-query",
            Self::MovingContact => "moving-contact",
            Self::RenderSubmission => "render-submission",
            Self::Streaming => "streaming",
            Self::Particles => "particles",
            Self::PostFrameChanges => "post-frame-changes",
        }
    }
}

/// The 18 documented stages, in documented order.
///
/// This array is the single ordered definition. The determinism gate pins it
/// with a golden table, so a reorder fails a test instead of silently changing
/// behaviour.
pub const STAGE_ORDER: [Stage; 18] = [
    Stage::Clock,
    Stage::ScratchReset,
    Stage::ScriptUnits,
    Stage::AudioEmitters,
    Stage::TimeOfDay,
    Stage::ActivationCull,
    Stage::AnimationTimers,
    Stage::PlayerSolver,
    Stage::PlayerMovement,
    Stage::PairwiseContact,
    Stage::HitList,
    Stage::PerObjectTick,
    Stage::TriggerQuery,
    Stage::MovingContact,
    Stage::RenderSubmission,
    Stage::Streaming,
    Stage::Particles,
    Stage::PostFrameChanges,
];

/// Integer camera view used by stage 6 distance culling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CullView {
    pub eye: [i32; 3],
    pub radius: i32,
}

impl Default for CullView {
    fn default() -> Self {
        Self {
            eye: [0, 0, 0],
            radius: DEFAULT_CULL_RADIUS,
        }
    }
}

/// One item of the CPU render snapshot produced by stage 15.
///
/// This is a data snapshot, not a renderer and not a mesh: the renderer slice
/// maps it to draw items later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderItem {
    pub id: LiveId,
    pub class: u8,
    pub position: [i32; 3],
    pub visible: bool,
}

/// Per-tick scratch state, reset by stage 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameScratch {
    activated: usize,
    culled: usize,
}

impl FrameScratch {
    pub const fn activated(self) -> usize {
        self.activated
    }

    pub const fn culled(self) -> usize {
        self.culled
    }
}

/// Deterministic counters for the frame driver.
///
/// These are diagnostics, not simulation state: they do not enter the canonical
/// digest. They make the documented double player update observable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameStats {
    pub ticks: u64,
    pub direct_player_ticks: u64,
    pub generic_ticks: u64,
    pub generic_player_ticks: u64,
    pub hooked_ticks: u64,
    pub hooked_player_ticks: u64,
    /// Tick-hook calls that reached an actor carrier. A class tick hook fires on
    /// `raziel__` and `monster_`; this counter additionally requires the live
    /// object to carry an [`ActorRuntime`], so it proves that the actor path ran
    /// and not merely that the class gate opened.
    pub actor_ticks: u64,
    /// Events pushed through [`FrameState::queue_event`]. Events synthesized by
    /// a producing stage would not pass through this counter.
    pub events_queued: u64,
    /// Events drained at the delivery stage and handed to a target lookup.
    pub events_delivered: u64,
    /// Delivered events whose target class installs an event hook. The hook body
    /// is an empty witness; this counter proves the seam reached the object.
    pub event_hook_calls: u64,
    /// Events handed to an actor carrier through the per-object tick. It counts
    /// only target-matched events on a live object that has an
    /// [`ActorRuntime`] and a tick hook, so it proves `advance` received a
    /// non-empty view without changing any state.
    pub actor_events_passed: u64,
    pub spawned: u64,
    pub despawned: u64,
}

/// A spawn deferred to the post-frame stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeferredSpawn {
    pub name: String,
    /// The loaded model's class, resolved at load-complete before actor
    /// initialisation. The class table is applied to this, not to the placed
    /// instance name (`object-prototype`). `None` is the synthetic/no-model
    /// fallback: the instance-name prefix lookup is the only key available.
    pub class: Option<RenderClass>,
    pub position: [i32; 3],
    /// How the record places it.
    pub rotation: [i16; 3],
    /// What makes it a door or a switch, and where its record places it.
    pub switch: Option<Switch>,
    /// The path it moves along.
    pub mover: Option<Mover>,
    /// What makes it a block Raziel pushes.
    pub block: Option<Block>,
    /// What makes it a weapon Raziel picks up.
    pub weapon: Option<crate::engine::weapons::Weapon>,
    /// The fire it is, or the place a weapon is stuck in.
    pub fixture: Option<Arc<crate::switch_data::Fixture>>,
    /// What it does to the monsters by it.
    pub hazard: Option<Hazard>,
    /// The rising air it is.
    pub updraft: Option<Updraft>,
    pub pickup: Option<Pickup>,
    /// What blows touch of it, and how it breaks.
    pub touch: Option<Touch>,
    /// The actor profile the loaded model carried, if any. It is copied from
    /// `ModelAsset::actor` and initialised here, **after** the class was
    /// captured; the class never comes from this profile.
    pub actor: Option<ActorProfile>,
    /// The authored record's realm anchor, when it moves with the realm shift.
    /// Its spawn position replaces `position` (`docs/notes/realm-morph.md`).
    pub anchor: Option<RealmAnchor>,
    /// The monster's creation settings, for a monster model.
    pub monster: Option<MonsterSetup>,
    /// Its place among the records, their flags, and how the model starts.
    pub role: Option<(usize, u32, Manner)>,
    /// A soul out of a dead body.
    pub soul: Option<Soul>,
    /// A maggot that a monster leaves.
    pub maggot: Option<maggots::Maggot>,
    /// What a monster has in its hands.
    pub arms: Vec<arms::Made>,
}

/// Keep what makes the object of a record, for a script that makes it again.
fn keep_record(records: &mut BTreeMap<usize, DeferredSpawn>, spawn: &DeferredSpawn) {
    if let Some((slot, flags, manner)) = spawn.role {
        records.entry(slot).or_insert_with(|| DeferredSpawn { role: Some((slot, flags & !crate::engine::cast::WAITS, manner)), ..spawn.clone() });
    }
}

impl DeferredSpawn {
    /// Something of that name and nothing more.
    fn plain(name: &str, position: [i32; 3], rotation: [i16; 3]) -> Self {
        Self {
            name: name.into(),
            class: None,
            position,
            rotation,
            switch: None,
            mover: None,
            block: None,
            weapon: None,
            fixture: None,
            hazard: None,
            updraft: None,
            pickup: None,
            actor: None,
            anchor: None,
            monster: None,
            role: None,
            touch: None,
            soul: None,
            maggot: None,
            arms: Vec::new(),
        }
    }
}

/// What the frame driver can fail on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    Tracker(TrackerError),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tracker(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// A monster closer than this is in his way when he looks for room ahead.
const MONSTER_BODY_GAP: i64 = 150;
/// Farther apart in height than this, bodies pass each other.
const MONSTER_BODY_HEIGHT: i32 = 400;
/// The height change a monster's step follows.
const MONSTER_STEP_HEIGHT: i32 = 128;
/// A model flag of monsters the water check skips.
const AQUATIC: u32 = 4;

/// How far under a body its ground counts: on its feet, and in the air.
const ON_FEET: i32 = 100;
const FLYING_OVER: i32 = 400;

/// What the ground `depth` or less under `at` does to a body.
fn ground_exposures(ground: &CollisionMesh, sun: Option<bool>, at: [i32; 3], depth: i32) -> impl Iterator<Item = Exposure> {
    let under = ground.ground(at[HORIZONTAL_A], at[HORIZONTAL_B], at[UP].saturating_add(ON_FEET));
    let under = under.filter(|(height, _)| *height >= at[UP].saturating_sub(depth));
    under.into_iter().flat_map(move |(_, flags)| Exposure::of_ground(flags, sun))
}

/// `distance` ahead of `at` along a binary angle, across.
fn step_ahead(at: [i32; 3], angle: i64, distance: i64) -> [i32; 2] {
    let radians = angle as f64 * std::f64::consts::TAU / 4096.0;
    let part = |value: f64| (distance as f64 * value).round() as i32;
    [at[HORIZONTAL_A] + part(radians.cos()), at[HORIZONTAL_B] + part(radians.sin())]
}

/// What there is around a monster besides its level: the terrain of other units, and
/// the solid things near it.
#[derive(Clone, Copy, Default)]
struct Around<'a> {
    beyond: Option<&'a CollisionMesh>,
    things: &'a [&'a CollisionMesh],
}

/// The floor at a place under `top`: that of the level, or of a thing that stands on it.
fn floor_at(walls: &CollisionMesh, around: Around<'_>, at: [i32; 3], top: i32) -> Option<i32> {
    let ground = |mesh: &CollisionMesh| mesh.ground_height(at[HORIZONTAL_A], at[HORIZONTAL_B], top);
    let level = ground(walls).or_else(|| around.beyond.and_then(&ground));
    level.into_iter().chain(around.things.iter().filter_map(|thing| ground(thing))).max()
}

/// Move a monster by its clip's step: stopped by walls and at the edge of the
/// floor.
fn monster_step(walls: &CollisionMesh, around: Around<'_>, from: [i32; 3], step: [i32; 2], body: Body) -> [i32; 3] {
    let mut delta = [0; 3];
    delta[HORIZONTAL_A] = step[0];
    delta[HORIZONTAL_B] = step[1];
    let joined = around.beyond.filter(|beyond| beyond.has_walls()).map(|beyond| walls.joined_near(from, beyond::WALL_REACH, beyond));
    let to = joined.as_ref().unwrap_or(walls).sweep(from, delta, body);
    let to = around.things.iter().fold(to, |to, thing| thing.sweep(from, [0, 1, 2].map(|axis| to[axis] - from[axis]), body));
    footed(walls, around, from, to).unwrap_or(from)
}

/// The height of `at`, or that of the floor that it would be under.
fn over_floor(walls: &CollisionMesh, around: Around<'_>, at: [i32; 3]) -> i32 {
    at[UP].max(floor_at(walls, around, at, at[UP] + MONSTER_STEP_HEIGHT).unwrap_or(at[UP]))
}

/// `to` on its floor, if one is near enough to that of `from`.
fn footed(walls: &CollisionMesh, around: Around<'_>, from: [i32; 3], mut to: [i32; 3]) -> Option<[i32; 3]> {
    if walls.has_ground() {
        let ground = floor_at(walls, around, to, to[UP].saturating_add(MONSTER_STEP_HEIGHT));
        to[UP] = ground.filter(|ground| *ground >= from[UP].saturating_sub(MONSTER_STEP_HEIGHT))?;
    }
    Some(to)
}

/// The same with its spheres where its clip has them, which were at `was` before. They
/// also meet the walls when only the clip moves them.
fn body_step(walls: &CollisionMesh, around: Around<'_>, brain: &MonsterBrain, was: &[([i32; 3], i32)], from: [i32; 3], step: [i32; 2]) -> [i32; 3] {
    let straight = [from[0] + step[0], from[1] + step[1], from[2]];
    // One that flies keeps its height, but does not go under a floor.
    let footed = |to: [i32; 3]| if brain.flies() { Some([to[0], to[1], over_floor(walls, around, to)]) } else { footed(walls, around, from, to) };
    let to = if step == [0; 2] { from } else { footed(straight).unwrap_or(straight) };
    let body = brain.body(to);
    let by = walls.bumped(was, &body).map_or([0; 3], |bump| bump.by);
    let by = around.beyond.into_iter().chain(around.things.iter().copied()).fold(by, |by, mesh| {
        let moved: Vec<_> = body.iter().map(|&(at, radius)| ([0, 1, 2].map(|axis| at[axis] + by[axis]), radius)).collect();
        let more = mesh.bumped(was, &moved).map_or([0; 3], |bump| bump.by);
        [0, 1, 2].map(|axis| by[axis] + more[axis])
    });
    let by = [by[0], by[1]];
    if step == [0; 2] && by == [0; 2] {
        return from;
    }
    footed([to[0] + by[0], to[1] + by[1], to[2]]).unwrap_or(from)
}

/// Milestone simulation state: authored world, live objects, tracker, clock and
/// the input edge queue.
///
/// The clock is fed by the caller; [`FrameState::frame`] converts wall time into
/// fixed ticks and runs [`FrameState::run_tick`] for each one. Input never
/// advances the clock.
#[derive(Clone)]
pub struct FrameState {
    world: World,
    live: LiveArena,
    tracker: ObjectTracker,
    clock: SimClock,
    input_queue: InputQueue,
    events: EventQueue,
    current_input: InputFrame,
    /// The buttons as they are, also while a script holds the player.
    pad: InputFrame,
    /// Raziel in the hands of a script, and what the window owes the scene.
    puppet: Option<Puppet>,
    gaze: Gaze,
    /// How the scripts have Raziel lit.
    player_shine: Shine,
    /// Whether each monster was last over a floor in the shade. Raziel's is in his [`Shine`].
    shaded: BTreeMap<LiveId, bool>,
    fade: Fade,
    shake: Shake,
    scene_cues: Vec<SceneCue>,
    /// What the scripts asked of the sounds. Only a window takes them.
    sound_orders: Vec<SoundOrder>,
    /// What the pad should feel. Only a window takes it.
    shocks: Vec<Shock>,
    /// Effects of their lists that the scripts had objects start.
    effect_orders: Vec<(LiveId, u8)>,
    /// The blood that blows drew. Only a window shows it.
    wounds: Vec<Wound>,
    /// Whom the wave of a glyph lit up. Only a window shows it.
    touched: Vec<Touched>,
    /// He has begun to pick up a weapon, and the light of it was not shown yet.
    grasped: bool,
    /// What the water shows. Only a window shows it.
    wet: wet::Wet,
    music_orders: Vec<(usize, bool)>,
    sound_cues: Vec<Cue>,
    /// What his voices should begin. Only a window takes it.
    hum: Option<hum::Start>,
    /// The bolt that he gathers with this throw, if it is one.
    player_gathers: Option<hum::Held>,
    /// What broke and still has pieces in the air.
    wrecks: Vec<Wreck>,
    /// What happened to the weapons that may sound.
    happenings: Vec<(LiveId, Happening)>,
    /// A script stopped the monsters.
    frozen: bool,
    /// A script took the buttons from him, without a scene that holds him.
    stilled: bool,
    player: Option<LiveId>,
    /// Signed vertical velocity in world units per 1/30 s frame (the original's
    /// unit). Positive is rising (a jump); negative is falling; zero is
    /// grounded. Not part of the canonical fold.
    player_vertical_velocity: i64,
    /// The jump in progress, if any.
    player_jump: Option<PlayerJump>,
    /// A jump press made in the air, waiting for the fall state to glide.
    player_glide_requested: bool,
    /// He falls after a glide: what he still turns to.
    player_glided: Option<i64>,
    /// He picks up speed forward in the air; `true`: and turns to the stick.
    player_drifts: Option<bool>,
    /// He jumped or fell out of a turn on the spot, and turns as fast as in it.
    player_spins: bool,
    /// Where the stick last pointed.
    player_way: Option<i64>,
    /// How he moves while he crouches for a jump.
    player_dips: Option<Play>,
    /// That speed while he is off the ground and does not fall yet.
    player_push: i64,
    /// How fast he goes down when walking or standing in the air becomes a fall.
    falls_below: i64,
    /// The airborne clip of the current jump (take-off, then the fall).
    player_air_clip: Option<PlayerClip>,
    /// In the crouch state (`player-physics.md` §5f).
    player_crouching: bool,
    /// He is going down to the crouch.
    player_sinks: Option<Play>,
    /// Raziel's attacks, the one in progress, how many there were, and what is
    /// left of the last step of its clip in 1/4096 units.
    player_moves: Arc<PlayerMoves>,
    player_swing: Option<Swing>,
    player_swings: u64,
    player_hits: u64,
    player_carry: [i64; 2],
    /// The last non-zero move input `[right, forward]`.
    player_heading: [i32; 2],
    /// Raziel's facing, a binary angle (`player_physics` convention); `None`
    /// until the first move, which snaps to it.
    player_facing: Option<i64>,
    /// Whether the player ended the last tick resting on a walkable floor.
    player_grounded: bool,
    /// Whether stage 9 committed a non-zero horizontal delta this tick.
    /// Presentation/diagnostic state only: it never enters the canonical fold.
    player_moving: bool,
    /// The facing yaw last produced from a non-zero horizontal movement delta.
    /// `None` until the player first moves; a zero delta keeps the previous
    /// value. Presentation state only: it never enters the canonical fold.
    player_yaw: Option<pose::Mat3>,
    /// The binary yaw (`4096` units per turn) behind [`Self::player_yaw`], so the
    /// scene can rebuild the same root pose through [`pose::pose_from_yaw`].
    player_yaw_binary: Option<f32>,
    /// How long he has been in the idle state, in ticks.
    player_idle: u64,
    player_posture: posture::Posture,
    /// How far he went up or down in the last tick.
    player_fell: i32,
    /// Distance and tilt of the camera that follows him. Without one his stick
    /// is read in the axes of the world.
    follows: Option<[i32; 2]>,
    camera: Option<FollowCamera>,
    camera_mouse: bool,
    view: CullView,
    stats: FrameStats,
    scratch: FrameScratch,
    /// Placed objects that follow the realm shift, keyed by live id.
    anchors: BTreeMap<LiveId, RealmAnchor>,
    cast: Cast,
    /// Live monsters' AI states (`docs/notes/monster-params.md`).
    monsters: BTreeMap<LiveId, MonsterBrain>,
    /// The souls out of dead bodies (`soul.rs`).
    souls: BTreeMap<LiveId, Soul>,
    /// Monsters flying from his throw (`grip.rs`).
    flights: BTreeMap<LiveId, Flight>,
    /// The weapons in the world (`weapons.rs`).
    weapons: BTreeMap<LiveId, crate::engine::weapons::Weapon>,
    /// Monsters on an impaling marker, and the marker's slot: a used marker
    /// takes no other body until this one is gone.
    impaled: BTreeMap<LiveId, usize>,
    touches: BTreeMap<LiveId, Touch>,
    /// What was struck since the scripts last looked, and the attribute that asks.
    struck: Vec<(Struck, u16)>,
    /// Whose turn it is to refresh its senses, and the monster that took it.
    sense_turns: SenseTurns,
    sense_turn: Option<LiveId>,
    /// The point of the player's model the monsters' line of sight aims at.
    player_sight_point: [i32; 3],
    /// What walls and ceilings stop of him.
    player_body: Body,
    /// Where he last stood in this unit, and how often he was put back there.
    player_stood: Option<[i32; 3]>,
    player_rescues: u64,
    /// Player-driven open/closed state, closed-door collision and the activation
    /// log. See [`crate::engine::interaction`].
    interaction: InteractionLayer,
    /// The unit's doors and switches, and the one Raziel uses.
    switches: BTreeMap<LiveId, Switch>,
    player_use: Option<Use>,
    /// What he could use in the units around, and what he has used there.
    beyond: Vec<beyond::Found>,
    worked_beyond: Option<beyond::Worked>,
    player_uses: u64,
    /// The objects that move along a path, what they are solid with where they
    /// are now, and the one Raziel stands on.
    movers: BTreeMap<LiveId, Mover>,
    solids: BTreeMap<LiveId, Arc<CollisionMesh>>,
    player_rides: Option<LiveId>,
    /// Where what he stands on last put him, and the same to the fraction.
    player_rests: Option<([i32; 3], [f32; 3])>,
    /// The floors of the units around that are near him.
    floor_beyond: CollisionMesh,
    /// The terrain of the units around this one, by the monster that goes from one
    /// to another.
    grounds: BTreeMap<LiveId, passing::Ground>,
    /// The monster of another unit that he takes hold of.
    fetches: Option<(afar::Who, Deed)>,
    /// The monster that crossed a doorway with him: who it was and who it is.
    brought: Option<(LiveId, LiveId)>,
    /// The ways through this unit and the ones around it, for the monsters that
    /// look for theirs. They go on every other tick.
    planner: Planner,
    ways_beyond: Arc<Vec<Near>>,
    /// The monsters of the other loaded units, and whom those of this one called.
    afar: Vec<afar::Afar>,
    calls: Vec<afar::Call>,
    /// What they did to those of the other units.
    hits_abroad: Vec<afar::Hit>,
    /// Monsters of other units that suck in souls of this one.
    suckers: Vec<Sucker>,
    /// How the bodies of this unit push who is in another one.
    guest_push: [i32; 2],
    planner_beat: bool,
    /// Its net is that of Raziel's unit, lent for this tick.
    net_borrowed: bool,
    /// How high the zero of the unit that lent it is here.
    net_zero: i32,
    /// How many monsters of the other units have a path.
    paths_elsewhere: usize,
    switches_beyond: Vec<beyond::FoundSwitch>,
    worked_switches: Vec<(String, LiveId, beyond::Handled)>,
    /// The walls there that are near him, in the coordinates of his unit.
    walls_beyond: CollisionMesh,
    /// The faces that he can climb there.
    climbable_beyond: CollisionMesh,
    /// The bars there.
    gratings_beyond: CollisionMesh,
    /// What of the units around could be between him and his camera, or make him slide.
    sight_beyond: CollisionMesh,
    /// The blocks Raziel pushes, and the one he holds.
    blocks: BTreeMap<LiveId, Block>,
    player_hold: Option<Hold>,
    player_slide: Option<Slide>,
    /// He pushes against a wall, or goes through bars (`frame/bars.rs`).
    player_shove: Option<bars::Shove>,
    player_against: bars::Against,
    /// The blocks here that belong to other units, and what lies behind the
    /// doorways around the one that he holds, as it stood there.
    strays: BTreeMap<LiveId, strays::Home>,
    sides: Option<([i32; 3], Vec<strays::Side>)>,
    /// Where his walk is, and how many of its clips started.
    stride: Stride,
    strides: u64,
    /// Raziel on a wall (`climb.rs`), the clips started there, and whether
    /// he let go of one and has not stood since.
    player_climb: Option<Climb>,
    /// How the wall has him turned, and what he faced when he took hold of it.
    wall_turn: climb::Turn,
    wall_grabbed: i64,
    /// What is left of his last step on it, in 1/4096.
    wall_carry: [i64; 3],
    /// The clip of letting go of it: until it ends he only falls.
    player_drops: Option<Play>,
    player_tilt: Tilt,
    /// Raziel at a ledge (`climb.rs`).
    player_ledge: Option<climb::Hang>,
    /// Raziel swimming (`swim.rs`).
    player_swim: Option<crate::engine::swim::Swim>,
    /// Raziel sucking souls in (`soul.rs`).
    player_devour: Option<Devour>,
    /// He was told to suck souls, to use something or to open the ring of the glyphs, on his way, and
    /// comes to a stop first.
    told: Option<InputButton>,
    /// The living human whose soul he sucks.
    player_sips: Option<LiveId>,
    /// Raziel holding a stunned monster (`grip.rs`).
    player_grip: Option<Grip>,
    /// The weapon in his hand, and his pick-up clip while it plays.
    player_held: Option<LiveId>,
    /// The torch whose light shines: the last he took or lit.
    shining: Option<LiveId>,
    player_lift: Option<crate::engine::weapons::Lift>,
    /// He is running a vampire through, and the staffs in bodies.
    player_stab: Option<crate::engine::weapons::Stab>,
    /// He reels from a blow, and one that he feels when his hands are free.
    player_flinch: Option<flinch::Flinch>,
    /// He stands facing an enemy, and which one it is.
    player_stance: Option<stance::Stance>,
    foe: stance::Foe,
    blow_waits: Option<(i64, [i32; 3])>,
    skewers: BTreeMap<LiveId, LiveId>,
    /// The weapons in the hands of monsters.
    arms: BTreeMap<LiveId, arms::Arm>,
    /// What a knife is like, once one was thrown.
    spare_knife: Option<crate::engine::weapons::Weapon>,
    /// He aims or throws his weapon, and the weapons in the air.
    player_toss: Option<crate::engine::weapons::Toss>,
    player_look: Option<look::Look>,
    /// How far to the left and up his body looks at what he aims at by himself.
    player_eyes: [f32; 2],
    /// What the throw button does in this tick.
    special: thrown::Special,
    missiles: BTreeMap<LiveId, crate::engine::weapons::Missile>,
    /// What was thrown and has gone through a doorway in this tick.
    passing: Vec<passing::Passing>,
    /// The force bolt he is about to throw, by its age, and those in the air.
    player_force: Option<u32>,
    /// The ring of the glyphs, the power he uses and its wave.
    ring: Option<glyphs::Ring>,
    /// The button of the glyphs went down: letting it go opens or closes the ring.
    ring_armed: bool,
    player_rite: Option<glyphs::Rite>,
    wave: Option<glyphs::Wave>,
    /// That bolt is one of the Soul Reaver.
    player_shot: bool,
    /// The bolts that he has thrown.
    bolts_thrown: u32,
    /// The Soul Reaver, once he has it.
    reaver: Option<Reaver>,
    /// The fixtures of this unit that he used, and for how many ticks.
    used_fixtures: BTreeMap<LiveId, u32>,
    bolts: Vec<Bolt>,
    /// The fires that light a torch and the weapons stuck in walls.
    fixtures: BTreeMap<LiveId, Arc<crate::switch_data::Fixture>>,
    /// The fires, the sun and the water that kill the monsters by them.
    hazards: BTreeMap<LiveId, Hazard>,
    /// The rising air of the unit, and what it does to him.
    updrafts: BTreeMap<LiveId, Updraft>,
    lift: Lift,
    pickups: BTreeMap<LiveId, Pickup>,
    /// The action press of this tick went to a pick-up.
    action_taken: bool,
    climb_plays: u64,
    let_go_of_wall: bool,
    /// He died, and is being taken away.
    passing_away: Option<death::Passing>,
    /// What he needs of a floor to stand on it, which scripts change.
    footing: i16,
    /// His ability bits; the Lost Levels and the demo give him a fixed set.
    pub(super) player_abilities: u32,
    /// What humans think of him: under 0 they are his enemies.
    goodwill: i16,
    /// What he has for the glyphs.
    pub(super) energy: Energy,
    /// The tick in which he last took some.
    pub(super) took_energy: Option<u64>,
    /// His run in circles, and what he has just gone around twice.
    circling: crate::engine::constrict::Circling,
    /// The light behind him after a lap, and the middle once there are two.
    lap_light: Option<Option<[i32; 3]>>,
    circled: Vec<(LiveId, i32)>,
    /// How long that light still winds into the middle.
    lap_winds: u32,
    /// The unit's event scripts.
    event_runtime: Option<EventRuntime>,
    /// The scripts of the units around the player's.
    abroad: Abroad,
    spawn_queue: Vec<DeferredSpawn>,
    /// How each record makes its object, but for monsters: a script can make one
    /// again.
    records: BTreeMap<usize, DeferredSpawn>,
    despawn_queue: Vec<LiveId>,
    scene: Vec<RenderItem>,
    ticks: u64,
    tick_index: u64,
    stage_trace: Vec<Stage>,
    /// Where the player stood before this tick's movement.
    player_before: Option<[i32; 3]>,
    /// Where his bone 1 was before he swam this tick.
    player_swam: Option<[i32; 3]>,
    /// The same before a block or something that moves took him along.
    player_carried: Option<[i32; 3]>,
    /// The doorway the player walked through, until the unit changes.
    crossing: Option<usize>,
    /// Material/spectral morph state. It moves room geometry (and therefore
    /// positions) only after a `Shift` press, so it is not folded separately.
    realm: Realm,
    /// The time of day, which the unit he is in gives to the others.
    day: Daytime,
    /// The colour behind all and of the fog, which follows that of the unit. A unit
    /// has none until Raziel is in it.
    back: Option<[u8; 3]>,
    /// Raziel's health, which gates and forces the realm shift.
    pub(super) player_health: crate::engine::player_health::Health,
    /// The player as the monsters of this unit see him from the next one
    /// (`engine::region`), and the damage they did to him.
    guest: Option<Prey>,
    guest_view: Option<PlayerView>,
    /// What the scripts of a unit beside the player's ask of him.
    asked: Vec<PlayerOrder>,
    /// Whether the original would have this unit loaded: the player's, and those
    /// next to it.
    loaded: bool,
    /// The advice on the screen. Raziel takes it along from unit to unit.
    hint: Option<Hint>,
    ended: bool,
    /// Where a script waits for his action button.
    script_place: Option<[i32; 3]>,
    /// What he has done at least once.
    player_deeds: u32,
    /// The warp gate he looks through.
    gate: Option<gate::Gate>,
    /// A script has switched on the warp gate of this unit.
    gate_awake: bool,
    /// Somebody has seen this unit through a gate.
    gate_seen: bool,
    guest_blow: Option<(i64, [i32; 3])>,
    guest_holds: u64,
    guest_stuns: u64,
    guest_burned: Option<i64>,
    guest_drains: i64,
    /// What Zephon makes in his fight.
    brood: brood::Brood,
    maggot_kinds: maggots::Kinds,
    /// The energy that monsters have left.
    maggots: BTreeMap<LiveId, maggots::Maggot>,
    newcomers: u64,
    /// How far what is in the player's unit shows, of this one beside it.
    visitor_sight: i32,
    /// How many ticks a light still holds him: he does nothing meanwhile.
    player_held_for: u64,
    /// The light of Kain burns him: its clip, and the ticks since it began.
    player_burned: Option<(u64, u64)>,
    /// Dumah stopped him: the same of that clip, and a stop that waits for his hands.
    player_stunned: Option<(u64, u64)>,
    stun_waits: Option<u64>,
}

impl FrameState {
    /// Build the frame state from a loaded world.
    ///
    /// The player is bound immediately from the placed `raziel` record, exactly
    /// like the original player spawn path. When the unit has no `raziel`
    /// record the state stays playerless instead of panicking.
    pub fn new(world: World) -> Self {
        let mut state = Self::without_player(world);
        if state.world.level.source.file.is_some() {
            state.player_abilities = climb::LOOSE_ABILITIES;
        }
        state.bind_player();
        state
    }

    /// The state of a unit that the player is not in.
    pub fn without_player(world: World) -> Self {
        let unit = world.level.name.clone();
        let player_health = crate::engine::player_health::Health::for_unit(
            &world.level.name,
            crate::engine::realm::Plane::Material,
        );
        let mut state = Self {
            world,
            live: LiveArena::new(),
            tracker: ObjectTracker::new(),
            clock: SimClock::new(),
            input_queue: InputQueue::new(),
            events: EventQueue::new(),
            current_input: InputFrame::NONE,
            pad: InputFrame::NONE,
            puppet: None,
            gaze: Gaze::default(),
            player_shine: Shine::default(),
            shaded: BTreeMap::new(),
            fade: Fade::first(&unit),
            shake: Shake::default(),
            scene_cues: Vec::new(),
            sound_orders: Vec::new(),
            shocks: Vec::new(),
            effect_orders: Vec::new(),
            wounds: Vec::new(),
            touched: Vec::new(),
            grasped: false,
            wet: wet::Wet::default(),
            music_orders: Vec::new(),
            sound_cues: Vec::new(),
            hum: None,
            player_gathers: None,
            happenings: Vec::new(),
            wrecks: Vec::new(),
            frozen: false,
            stilled: false,
            player: None,
            player_vertical_velocity: 0,
            player_jump: None,
            player_glide_requested: false,
            player_glided: None,
            player_drifts: None,
            player_spins: false,
            player_way: None,
            player_dips: None,
            player_push: 0,
            falls_below: FALL_STATE_BELOW,
            player_air_clip: None,
            player_crouching: false,
            player_sinks: None,
            player_moves: Arc::default(),
            player_swing: None,
            player_swings: 0,
            player_hits: 0,
            player_carry: [0; 2],
            player_heading: [0, 1],
            player_facing: None,
            player_grounded: false,
            player_moving: false,
            player_yaw: None,
            player_yaw_binary: None,
            player_idle: 0,
            player_posture: Default::default(),
            player_fell: 0,
            follows: None,
            camera: None,
            camera_mouse: false,
            view: CullView::default(),
            stats: FrameStats::default(),
            scratch: FrameScratch::default(),
            anchors: BTreeMap::new(),
            cast: Cast::default(),
            monsters: BTreeMap::new(),
            souls: BTreeMap::new(),
            flights: BTreeMap::new(),
            impaled: BTreeMap::new(),
            touches: BTreeMap::new(),
            struck: Vec::new(),
            weapons: BTreeMap::new(),
            sense_turns: SenseTurns::default(),
            sense_turn: None,
            player_sight_point: [0; 3],
            player_body: Body::default(),
            player_stood: None,
            player_rescues: 0,
            interaction: InteractionLayer::new(true),
            switches: BTreeMap::new(),
            movers: BTreeMap::new(),
            solids: BTreeMap::new(),
            floor_beyond: CollisionMesh::default(),
            grounds: BTreeMap::new(),
            fetches: None,
            brought: None,
            planner: Planner::default(),
            ways_beyond: Arc::default(),
            afar: Vec::new(),
            calls: Vec::new(),
            hits_abroad: Vec::new(),
            suckers: Vec::new(),
            guest_push: [0; 2],
            planner_beat: false,
            net_borrowed: false,
            net_zero: 0,
            paths_elsewhere: 0,
            switches_beyond: Vec::new(),
            worked_switches: Vec::new(),
            walls_beyond: CollisionMesh::default(),
            climbable_beyond: CollisionMesh::default(),
            gratings_beyond: CollisionMesh::default(),
            sight_beyond: CollisionMesh::default(),
            player_rides: None,
            player_rests: None,
            blocks: BTreeMap::new(),
            player_hold: None,
            player_slide: None,
            player_shove: None,
            player_against: bars::Against::default(),
            strays: BTreeMap::new(),
            sides: None,
            stride: Stride::Still,
            strides: 0,
            player_climb: None,
            wall_turn: climb::Turn::default(),
            wall_grabbed: 0,
            wall_carry: [0; 3],
            player_drops: None,
            player_tilt: Tilt::default(),
            player_ledge: None,
            player_swim: None,
            player_devour: None,
            told: None,
            player_sips: None,
            player_grip: None,
            player_held: None,
            shining: None,
            player_lift: None,
            player_stab: None,
            player_flinch: None,
            player_stance: None,
            foe: stance::Foe::default(),
            blow_waits: None,
            skewers: BTreeMap::new(),
            arms: BTreeMap::new(),
            spare_knife: None,
            player_toss: None,
            player_look: None,
            player_eyes: [0.0; 2],
            special: Default::default(),
            passing: Vec::new(),
            missiles: BTreeMap::new(),
            player_force: None,
            ring: None,
            ring_armed: false,
            player_rite: None,
            wave: None,
            player_shot: false,
            bolts_thrown: 0,
            reaver: None,
            used_fixtures: BTreeMap::new(),
            bolts: Vec::new(),
            fixtures: BTreeMap::new(),
            hazards: BTreeMap::new(),
            updrafts: BTreeMap::new(),
            lift: Lift::default(),
            pickups: BTreeMap::new(),
            action_taken: false,
            climb_plays: 0,
            let_go_of_wall: false,
            player_abilities: 0,
            goodwill: 0,
            footing: USUAL_FOOTING,
            passing_away: None,
            energy: Energy::default(),
            took_energy: None,
            circling: Default::default(),
            lap_light: None,
            circled: Vec::new(),
            lap_winds: 0,
            player_use: None,
            beyond: Vec::new(),
            worked_beyond: None,
            player_uses: 0,
            event_runtime: None,
            abroad: Abroad::default(),
            spawn_queue: Vec::new(),
            records: BTreeMap::new(),
            despawn_queue: Vec::new(),
            scene: Vec::new(),
            ticks: 0,
            tick_index: 0,
            stage_trace: Vec::with_capacity(STAGE_ORDER.len()),
            player_before: None,
            player_swam: None,
            player_carried: None,
            crossing: None,
            realm: Realm::default(),
            day: Daytime::default(),
            back: None,
            player_health,
            guest: None,
            guest_view: None,
            asked: Vec::new(),
            loaded: false,
            hint: None,
            ended: false,
            script_place: None,
            player_deeds: 0,
            gate: None,
            gate_awake: false,
            gate_seen: false,
            guest_blow: None,
            guest_holds: 0,
            guest_stuns: 0,
            guest_burned: None,
            guest_drains: 0,
            brood: brood::Brood::default(),
            maggot_kinds: [None; 2],
            maggots: BTreeMap::new(),
            newcomers: 0,
            visitor_sight: 0,
            player_held_for: 0,
            player_burned: None,
            player_stunned: None,
            stun_waits: None,
        };
        if Realm::is_underworld_unit(&state.world.level.name) {
            state.realm = Realm::settled_spectral();
            state.apply_realm_geometry();
        }
        state
    }

    fn bind_player(&mut self) {
        let Some(slot) = self.world.placed.by_name(PLAYER_NAME).first().copied() else {
            return;
        };
        let Some(record) = self.world.placed.record(slot) else {
            return;
        };
        let position = [
            i32::from(record.position[0]),
            i32::from(record.position[1]),
            i32::from(record.position[2]),
        ];
        self.spawn_player(position);
    }

    fn spawn_player(&mut self, position: [i32; 3]) {
        self.player = Some(self.live.spawn(LiveObject {
            name: PLAYER_NAME.to_string(),
            class: RenderClass::Raziel,
            position,
            rotation: [0; 3],
            visible: true,
            slot: None,
            anim_index: 0,
            form: Default::default(),
            actor: None,
        }));
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn live(&self) -> &LiveArena {
        &self.live
    }

    pub fn tracker(&self) -> &ObjectTracker {
        &self.tracker
    }

    pub fn clock(&self) -> &SimClock {
        &self.clock
    }

    pub fn player(&self) -> Option<LiveId> {
        self.player
    }

    pub fn player_position(&self) -> Option<[i32; 3]> {
        self.player
            .and_then(|id| self.live.get(id).ok())
            .map(|object| object.position)
    }

    /// The `--player-pos` test aid: he begins there, also in a unit that has no
    /// record for him because he only comes to it through a doorway.
    pub fn start_player(&mut self, position: [i32; 3]) {
        if !self.place_player(position) {
            self.spawn_player(position);
        }
    }

    /// Move the bound player to an explicit position.
    ///
    /// It overrides the authored record
    /// position before the first tick and changes nothing else. It is a pure
    /// function of its argument, so the same position replays identically.
    /// Returns `false` when no player is bound.
    pub fn place_player(&mut self, position: [i32; 3]) -> bool {
        let Some(player) = self.player else {
            return false;
        };
        match self.live.get_mut(player) {
            Ok(object) => {
                object.position = position;
                true
            }
            Err(_) => false,
        }
    }

    /// Point the player at `yaw_binary` (4096 units per turn), the same
    /// facing fields the physics sets when the player turns by moving.
    pub fn face_player(&mut self, yaw_binary: f32) {
        self.player_yaw = Some(pose::rotation_from_binary_angles(0.0, 0.0, yaw_binary));
        self.player_yaw_binary = Some(yaw_binary);
        self.player_facing = Some((yaw_binary.round() as i64) & 0xfff);
    }

    /// Have a camera follow the player, `distance` away and tilted down by
    /// `tilt`. From now on his stick is read as that camera sees it.
    pub fn follow_player(&mut self, distance: i32, tilt: i32) {
        self.follows = Some([distance, tilt]);
        self.camera = None;
    }

    /// What the camera that follows the player shows.
    pub fn follow_view(&self) -> Option<SceneView> {
        self.look_view().or_else(|| self.camera.as_ref().map(FollowCamera::view))
    }

    /// Whether the player turns it with a mouse: then it tilts faster.
    pub fn camera_by_mouse(&mut self, mouse: bool) {
        self.camera_mouse = mouse;
    }

    /// The player turns that camera.
    pub fn turn_camera(&mut self, yaw: i64, tilt: i32) {
        if let Some(camera) = &mut self.camera {
            camera.turn(yaw, tilt);
        }
    }

    /// Put that camera behind him when there is none, or when it has lost him.
    fn meet_camera(&mut self) -> Option<Followed> {
        let ([distance, tilt], feet) = (self.follows?, self.player_position()?);
        let gliding = matches!(self.player_jump, Some(PlayerJump::Glide { .. }));
        let holds_on = self.player_climb.is_some() || self.player_ledge.is_some() || self.player_swim.is_some();
        let airborne = !self.player_grounded && !gliding && !holds_on;
        let who = Followed {
            feet,
            facing: self.player_facing.unwrap_or(1024),
            in_the_air: airborne,
            ground: airborne.then(|| self.floor_near(self.player?, feet, i32::MAX / 2)).flatten(),
            gliding,
            hanging: self.player_ledge.is_some(),
            sneaking: matches!(self.stride, Stride::Creep { low: false, .. }),
            holds: self.player_hold.as_ref().is_some_and(|hold| !hold.struck()),
            foe: self.player_stance.and_then(|_| self.foe_at()),
            gate: self.gate().is_some(),
            slope: self.player_grounded.then(|| self.slope_under(feet)).flatten(),
            looks: self.current_input.is_held(InputButton::Look) && self.player_look.is_none(),
            mouse: self.camera_mouse,
            pushing: self.current_input.stick()[1] > 0,
            slow: self.player_crouching || gliding || self.player_stance.is_some() || matches!(self.stride, Stride::Creep { .. }) || self.player_swim.is_some(),
            swimming: self.player_swim.as_ref().and_then(|swim| {
                let at_surface = swim.phase == crate::engine::swim::Phase::Surface;
                Some(crate::engine::follow_camera::Swimming { pelvis: swim.pelvis(), pitch: swim.pitch, at_surface, water: self.world.level.water? })
            }),
        };
        match &mut self.camera {
            Some(camera) => camera.keep(who),
            None => self.camera = Some(FollowCamera::behind(who, distance, tilt)),
        }
        Some(who)
    }

    /// One tick of that camera. While a scene has its own, it waits there.
    fn tick_camera(&mut self) {
        let Some(who) = self.meet_camera() else { return };
        let Some(mut camera) = self.camera.take() else { return };
        let look = self.tick_look_camera();
        match (self.scene_camera(), look) {
            (Some(view), _) => camera.lend(view, who),
            (None, Some(view)) => camera.lend_to_look(view, who),
            (None, None) => camera.tick(who, &[self.world.camera_walls(), &self.sight_beyond]),
        }
        self.camera = Some(camera);
    }

    /// The ground that he stands on, if it is one that tilts the camera: its normal.
    fn slope_under(&self, feet: [i32; 3]) -> Option<[i32; 3]> {
        let most = feet[UP].saturating_add(shadows::ABOVE);
        let (height, normal) = self.world.slopes.as_ref()?.highest_normal(feet[HORIZONTAL_A], feet[HORIZONTAL_B], most)?;
        let steep = normal[UP] < crate::engine::follow_camera::LEVEL_GROUND;
        (steep && self.floor_near(self.player?, feet, shadows::BELOW) == Some(height)).then_some(normal)
    }

    /// Where a stick `[right, forward]` points, as a movement angle: up is away
    /// from the camera.
    fn aim(&self, stick: [i32; 2]) -> Option<i64> {
        let away = match &self.camera {
            Some(camera) => camera.yaw(),
            None if self.follows.is_some() => self.player_facing.unwrap_or(1024),
            None => 1024,
        };
        Some((direction_angle(stick)? - 1024 + away) & 0xfff)
    }

    /// The nearest monster that is awake, and where.
    pub fn nearest_monster(&self) -> Option<([i32; 3], &MonsterBrain)> {
        let him = self.player_position()?;
        let awake = self.monsters.iter().filter(|(id, brain)| self.awake(brain) && !self.cast.away(**id));
        let placed = awake.filter_map(|(id, brain)| Some((self.live.get(*id).ok()?.position, brain)));
        placed.min_by_key(|(at, _)| [0, 1].map(|axis| i64::from(at[axis] - him[axis]).pow(2)).iter().sum::<i64>())
    }

    /// How many monsters of the unit are awake and not beaten.
    pub fn monsters_left(&self) -> usize {
        self.monsters.iter().filter(|(id, brain)| self.awake(brain) && !brain.defeated() && !self.cast.away(**id)).count()
    }

    /// The stick that takes him toward a place of the level, all the way. None
    /// when he is there: his last step brings him nearer.
    pub fn stick_to(&self, [x, y]: [i32; 2]) -> [i16; 2] {
        let there = self.player_position().map(|at| [f64::from(x - at[0]), f64::from(y - at[1])]);
        let Some([east, north]) = there.filter(|way| way[0].hypot(way[1]) > 120.0) else { return [0; 2] };
        let away = self.aim([0, 1]).unwrap_or(1024) as f64 / 4096.0 * std::f64::consts::TAU;
        let (sin, cos) = away.sin_cos();
        let (right, forward) = (east * sin - north * cos, east * cos + north * sin);
        [right, forward].map(|part| (part / right.abs().max(forward.abs()) * 128.0).round() as i16)
    }

    /// Where the stick points from his own facing, `[right, forward]`, wherever
    /// the camera is: how he moves a block, a ledge's hold or on a wall.
    fn own_way(&self) -> [i32; 2] {
        let facing = self.player_facing.unwrap_or(1024);
        self.aim(self.current_input.stick()).map_or([0; 2], |target| quarter(angle_diff(facing, target)))
    }

    /// Move this frame into a different unit, preserving the player's identity.
    ///
    /// This is the one-unit half of a world swap: [`crate::engine::play::swap_unit`]
    /// loads the target [`World`] and calls this to replace the authored world.
    /// The bound player keeps its [`LiveId`] and only changes position; every
    /// other live object, the tracker slots, the
    /// event and input queues and the CPU render snapshot belong to the unit
    /// being left and are released here, so nothing leaks into the new unit.
    ///
    /// The global tick count and the clock are **kept**, so a warp is a pure
    /// function of a global tick schedule and a segment keeps counting ticks
    /// across the transition. The new unit re-seeds its live actors through the
    /// ordinary boot pass; they materialize at the next stage 18 exactly like a
    /// fresh run, so this method never invents a spawn.
    ///
    /// A frame with no bound player (the previous unit placed no `raziel` and
    /// used the fallback elsewhere) spawns the player at `player_position`
    /// instead of staying playerless.
    pub fn enter_unit(&mut self, world: World, player_position: [i32; 3]) {
        self.replace_unit(world, player_position);
        self.input_queue = InputQueue::new();
        self.current_input = InputFrame::NONE;
        self.player_held = None;
        self.passing_away = None;
        self.stand_still();
        // The abilities are the game's; a loose unit plays with the fixed set.
        if self.world.level.source.file.is_some() {
            self.player_abilities |= climb::LOOSE_ABILITIES;
        }
    }

    /// He leaves off whatever he was doing.
    fn stand_still(&mut self) {
        self.player_vertical_velocity = 0;
        self.player_jump = None;
        (self.player_drifts, self.player_push, self.player_way) = (None, 0, None);
        self.player_glide_requested = false;
        self.player_air_clip = None;
        self.player_crouching = false;
        self.player_heading = [0, 1];
        self.player_facing = None;
        self.player_grounded = false;
        (self.player_climb, self.player_ledge, self.let_go_of_wall) = (None, None, false);
        (self.player_drops, self.player_tilt) = (None, Tilt::default());
        self.player_swim = None;
        self.player_devour = None;
        self.player_grip = None;
        (self.player_lift, self.player_stab) = (None, None);
        (self.player_flinch, self.blow_waits) = (None, None);
        (self.player_stance, self.foe) = (None, stance::Foe::default());
        (self.player_toss, self.player_force, self.player_look) = (None, None, None);
        (self.ring, self.player_rite, self.wave) = (None, None, None);
        (self.player_shove, self.player_slide) = (None, None);
        self.player_moving = false;
        self.player_yaw = None;
        self.player_yaw_binary = None;
    }

    /// Walk into the unit behind a doorway. The player keeps moving, facing and
    /// holding the same buttons, and only the coordinates shift. `next` becomes
    /// the unit he left, as he left it.
    pub fn walk_into_unit(&mut self, next: &mut Self, shift: [i32; 3]) {
        let player = self.player.take().and_then(|id| self.live.despawn(id).ok());
        self.carry_use(&self.world.level.name.clone(), &next.world.level.name);
        // The weapon in his hand comes along.
        let was_held = self.player_held;
        let held = self.player_held.take().and_then(|id| {
            let weapon = self.weapons.remove(&id)?;
            self.anchors.remove(&id);
            self.cast.leave(id);
            Some((self.live.despawn(id).ok()?, weapon))
        });
        // So does the block that he holds.
        let hold = self.player_hold.filter(|hold| !hold.struck());
        let pushed = hold.and_then(|hold| Some((hold, self.take_block(hold.block, self.number_of(hold.block, self.event_runtime.as_ref()))?)));
        // And the monster that he goes for with what he holds.
        let stab = self.player_stab.take().filter(|stab| !self.skewers.values().any(|body| *body == stab.monster));
        let victim = stab.and_then(|stab| {
            let number = self.number_of(stab.monster, self.event_runtime.as_ref());
            Some((self.take_monster(stab.monster, number)?, stab))
        });
        // What he was doing to somebody here ends here.
        (self.player_stab, self.player_toss, self.player_grip, self.player_devour) = (None, None, None, None);
        self.player_force = None;
        (self.ring, self.player_rite) = (None, None);
        self.wave.iter_mut().for_each(|wave| wave.travels(shift));
        self.circling.travels(shift);
        self.player_swim.iter_mut().for_each(|swim| swim.travels(shift));
        self.lap_light = self.lap_light.map(|closed| closed.map(|place| std::array::from_fn(|axis| place[axis] + shift[axis])));
        std::mem::swap(&mut self.world, &mut next.world);
        self.through_gate(next);
        std::mem::swap(&mut self.gate_awake, &mut next.gate_awake);
        std::mem::swap(&mut self.gate_seen, &mut next.gate_seen);
        std::mem::swap(&mut self.live, &mut next.live);
        std::mem::swap(&mut self.tracker, &mut next.tracker);
        std::mem::swap(&mut self.events, &mut next.events);
        std::mem::swap(&mut self.anchors, &mut next.anchors);
        std::mem::swap(&mut self.cast, &mut next.cast);
        std::mem::swap(&mut self.monsters, &mut next.monsters);
        std::mem::swap(&mut self.shaded, &mut next.shaded);
        self.planner.travels(shift);
        next.planner = Planner::default();
        std::mem::swap(&mut self.planner_beat, &mut next.planner_beat);
        (self.ways_beyond, next.ways_beyond) = (Arc::default(), Arc::default());
        // He goes on facing whom he faced, on either side.
        (self.afar, next.afar) = (next.monsters_from_afar(shift), Vec::new());
        std::mem::swap(&mut self.sense_turns, &mut next.sense_turns);
        std::mem::swap(&mut self.sense_turn, &mut next.sense_turn);
        std::mem::swap(&mut self.interaction, &mut next.interaction);
        self.interaction.trade_run(&mut next.interaction);
        std::mem::swap(&mut self.switches, &mut next.switches);
        std::mem::swap(&mut self.movers, &mut next.movers);
        std::mem::swap(&mut self.weapons, &mut next.weapons);
        std::mem::swap(&mut self.fixtures, &mut next.fixtures);
        std::mem::swap(&mut self.used_fixtures, &mut next.used_fixtures);
        std::mem::swap(&mut self.hazards, &mut next.hazards);
        std::mem::swap(&mut self.updrafts, &mut next.updrafts);
        std::mem::swap(&mut self.pickups, &mut next.pickups);
        std::mem::swap(&mut self.maggots, &mut next.maggots);
        std::mem::swap(&mut self.skewers, &mut next.skewers);
        std::mem::swap(&mut self.arms, &mut next.arms);
        std::mem::swap(&mut self.spare_knife, &mut next.spare_knife);
        std::mem::swap(&mut self.missiles, &mut next.missiles);
        (self.passing, next.passing) = (Vec::new(), Vec::new());
        std::mem::swap(&mut self.grounds, &mut next.grounds);
        std::mem::swap(&mut self.bolts, &mut next.bolts);
        std::mem::swap(&mut self.souls, &mut next.souls);
        std::mem::swap(&mut self.flights, &mut next.flights);
        std::mem::swap(&mut self.impaled, &mut next.impaled);
        std::mem::swap(&mut self.touches, &mut next.touches);
        std::mem::swap(&mut self.struck, &mut next.struck);
        std::mem::swap(&mut self.solids, &mut next.solids);
        std::mem::swap(&mut self.blocks, &mut next.blocks);
        std::mem::swap(&mut self.strays, &mut next.strays);
        (self.player_rides, self.sides) = (None, None);
        self.player_hold = pushed.map(|(hold, block)| Hold { block: self.put_block(block, shift), ..hold });
        self.brought = None;
        if let Some((monster, mut stab)) = victim {
            let now = self.put(monster, shift);
            self.brought = Some((stab.monster, now));
            stab.travels(shift, now);
            self.player_stab = Some(stab);
        }
        // A torch he leaves goes on shining there.
        let carried = self.shining.take_if(|torch| Some(*torch) == was_held).is_some();
        std::mem::swap(&mut self.shining, &mut next.shining);
        std::mem::swap(&mut self.event_runtime, &mut next.event_runtime);
        (self.loaded, next.loaded) = (true, true);
        std::mem::swap(&mut self.sound_orders, &mut next.sound_orders);
        std::mem::swap(&mut self.effect_orders, &mut next.effect_orders);
        std::mem::swap(&mut self.wounds, &mut next.wounds);
        std::mem::swap(&mut self.touched, &mut next.touched);
        std::mem::swap(&mut self.music_orders, &mut next.music_orders);
        std::mem::swap(&mut self.sound_cues, &mut next.sound_cues);
        std::mem::swap(&mut self.hum, &mut next.hum);
        std::mem::swap(&mut self.happenings, &mut next.happenings);
        std::mem::swap(&mut self.wrecks, &mut next.wrecks);
        // The scripts of the unit he left still hold him.
        if let Some(puppet) = &mut self.puppet {
            puppet.shift(shift);
        }
        if let Gaze::At(place) = &mut self.gaze {
            *place = std::array::from_fn(|axis| place[axis] + shift[axis]);
        }
        if let Some(events) = &mut self.event_runtime {
            events.signal(UNIT_ENTERED);
        }
        std::mem::swap(&mut self.spawn_queue, &mut next.spawn_queue);
        std::mem::swap(&mut self.records, &mut next.records);
        std::mem::swap(&mut self.despawn_queue, &mut next.despawn_queue);
        let was = std::mem::replace(&mut next.realm, self.realm);
        if let Some(mut player) = player {
            player.position = std::array::from_fn(|axis| player.position[axis] + shift[axis]);
            if let Some(camera) = &mut self.camera {
                camera.shift(shift);
            }
            if let Some(look) = &mut self.player_look {
                look.shift(shift);
            }
            let blow = self.blow_waits.as_mut().map(|(_, from)| from);
            for from in self.player_flinch.as_mut().map(|flinch| &mut flinch.from).into_iter().chain(blow) {
                *from = std::array::from_fn(|axis| from[axis] + shift[axis]);
            }
            self.shift_shove(shift);
            if let (Some(_), Some(before)) = (self.player_hold, self.player_before) {
                // With a block he stands on the floor: that of the unit he
                // left may end right at the doorway.
                player.position[UP] = before[UP] + shift[UP];
                (self.player_grounded, self.player_vertical_velocity) = (true, 0);
            }
            player.visible = true;
            player.slot = None;
            self.player = Some(self.live.spawn(player));
        }
        if let Some((mut object, weapon)) = held {
            object.position = std::array::from_fn(|axis| object.position[axis] + shift[axis]);
            object.slot = None;
            let id = self.live.spawn(object);
            self.weapons.insert(id, weapon);
            self.player_held = Some(id);
            if carried {
                (self.shining, next.shining) = (Some(id), None);
            }
        }
        (self.player_before, self.crossing) = (None, None);
        self.floor_beyond = CollisionMesh::default();
        self.player_stood = None;
        self.scene.clear();
        self.scratch = FrameScratch::default();
        self.view = CullView::default();
        if Realm::is_underworld_unit(&self.world.level.name) {
            self.realm = Realm::settled_spectral();
        }
        if was.vertex_weight() != self.realm.vertex_weight() {
            self.apply_realm_geometry();
        }
    }

    /// Give a unit next to the player's one tick: `main` is the player's unit
    /// and `shift` what to add to its coordinates to get this one's. The scripts
    /// of the `next` units, one doorway away, see him and hold him and the
    /// camera like those of his own.
    pub fn tick_beside(&mut self, main: &mut Self, shift: [i32; 3], next: bool) -> Result<(), FrameError> {
        let moved = |point: [i32; 3]| std::array::from_fn(|axis| point[axis] + shift[axis]);
        if !Realm::is_underworld_unit(&self.world.level.name) {
            let was = std::mem::replace(&mut self.realm, main.realm);
            if was.vertex_weight() != self.realm.vertex_weight() {
                self.apply_realm_geometry();
            }
        }
        self.guest = main.prey().map(|prey| Prey {
            position: moved(prey.position),
            sight_point: moved(prey.sight_point),
            body: prey.body.map(|body| body.map(|(at, radius)| (moved(at), radius))),
            ..prey
        });
        let view = main.player_view();
        let (at, word, near) = if next { (view.at.map(moved), view.word, view.near) } else { (None, 0, 0) };
        (self.guest_view, self.hint) = (Some(PlayerView { at, word, near, ..view }), main.hint);
        self.frozen = main.frozen || main.ring.is_some() || main.is_away();
        self.load_scripts(main, next);
        let stage = (!next).then(|| std::mem::take(&mut main.abroad.stage));
        (self.day, self.goodwill) = (main.day, main.goodwill);
        self.view = CullView { eye: moved(main.view.eye), radius: self.sight(main.air()) };
        self.visitor_sight = main.view.radius;
        self.show_marks(if next { &main.world.marks } else { &[] }, shift);
        main.lend_scripts(self, shift.map(|axis| -axis));
        self.borrows_net(main, shift);
        let ran = self.run_tick(ObjectTick::step(main.tick_index));
        self.returns_net(main, shift);
        main.take_scripts(self);
        if let Some(stage) = stage {
            main.abroad.stage = stage;
        }
        ran?;
        (main.hint, main.goodwill) = (self.hint, self.goodwill);
        let asked = std::mem::take(&mut self.asked);
        if next {
            let back = shift.map(|axis| -axis);
            for order in asked {
                main.obey_scene(order.moved(back));
            }
            let used = self.script_place.map(|at| std::array::from_fn(|axis| at[axis] + back[axis]));
            main.script_place = main.script_place.or(used);
        }
        main.hold_him(std::mem::take(&mut self.guest_holds));
        main.stun_him(std::mem::take(&mut self.guest_stuns));
        main.burn_him(self.guest_burned.take());
        main.shocks.append(&mut self.shocks);
        main.drain_him(std::mem::take(&mut self.guest_drains));
        if let Some((damage, from)) = self.guest_blow.take() {
            main.strike_player(damage, std::array::from_fn(|axis| from[axis] - shift[axis]));
        }
        main.push_him(std::mem::take(&mut self.guest_push));
        main.strike_beside(self, shift);
        main.wave_beside(self, shift);
        main.circle_beside(self, shift);
        Ok(())
    }

    /// The doorway the player walked through since the last call.
    pub fn take_crossing(&mut self) -> Option<Doorway> {
        if let Some(home) = self.way_home() {
            self.crossing = None;
            return Some(home);
        }
        self.world.doorways.get(self.crossing.take()?).cloned()
    }

    /// Put the player back on this side of a doorway that leads nowhere.
    pub fn step_back(&mut self) {
        if let (Some(player), Some(before)) = (self.player, self.player_before)
            && let Ok(object) = self.live.get_mut(player)
        {
            let back = std::array::from_fn(|axis| before[axis] - object.position[axis]);
            object.position = before;
            self.player_swim.iter_mut().for_each(|swim| swim.travels(back));
        }
    }

    /// Change the loaded unit under the player; what belongs to the player stays.
    fn replace_unit(&mut self, world: World, player_position: [i32; 3]) {
        (self.player_before, self.crossing) = (None, None);
        (self.player_stood, self.camera, self.back) = (None, None, None);
        if Realm::is_underworld_unit(&world.level.name) {
            self.realm = Realm::settled_spectral();
        }
        self.world = world;
        match self.player {
            Some(player) => {
                let leaving: Vec<LiveId> = self
                    .live
                    .order()
                    .iter()
                    .copied()
                    .filter(|id| *id != player)
                    .collect();
                for id in leaving {
                    let _ = self.live.despawn(id);
                }
                if let Ok(object) = self.live.get_mut(player) {
                    object.position = player_position;
                    object.visible = true;
                    object.slot = None;
                    object.anim_index = 0;
                    object.actor = None;
                }
            }
            None => {
                self.live = LiveArena::new();
                self.spawn_player(player_position);
            }
        }
        self.tracker = ObjectTracker::new();
        self.anchors.clear();
        self.cast = Cast::default();
        self.monsters.clear();
        self.shaded.clear();
        (self.planner, self.ways_beyond, self.afar) = (Planner::default(), Arc::default(), Vec::new());
        self.souls.clear();
        self.flights.clear();
        self.impaled.clear();
        self.touches.clear();
        self.struck.clear();
        self.skewers.clear();
        self.missiles.clear();
        self.bolts.clear();
        self.wrecks.clear();
        self.effect_orders.clear();
        self.wounds.clear();
        self.touched.clear();
        self.grasped = false;
        self.wet = wet::Wet::default();
        self.fixtures.clear();
        self.used_fixtures.clear();
        self.hazards.clear();
        self.updrafts.clear();
        self.pickups.clear();
        self.maggots.clear();
        self.sense_turns = SenseTurns::default();
        self.sense_turn = None;
        self.interaction.enter_unit();
        self.switches.clear();
        self.movers.clear();
        self.solids.clear();
        self.blocks.clear();
        self.strays.clear();
        self.sides = None;
        (self.player_use, self.player_rides, self.player_hold) = (None, None, None);
        self.beyond.clear();
        (self.switches_beyond, self.worked_switches) = (Vec::new(), Vec::new());
        self.walls_beyond = CollisionMesh::default();
        self.sight_beyond = CollisionMesh::default();
        self.set_event_runtime(None);
        self.abroad = Abroad::default();
        self.spawn_queue.clear();
        self.records.clear();
        self.despawn_queue.clear();
        self.events = EventQueue::new();
        self.scene.clear();
        self.scratch = FrameScratch::default();
        self.view = CullView::default();
        // A unit entered mid-morph or in the spectral realm takes the current
        // realm immediately, as the original morphs a unit when it loads.
        if self.realm.vertex_weight() != 0 {
            self.apply_realm_geometry();
        }
    }

    /// Give the unit its event scripts. One that holds the player is entered.
    pub fn set_event_runtime(&mut self, mut events: Option<EventRuntime>) {
        if let Some(events) = events.as_mut().filter(|_| self.player.is_some()) {
            events.signal(UNIT_ENTERED);
        }
        self.event_runtime = events;
        self.let_go();
    }

    /// The advice on the screen.
    /// Whether the unit lies in the sun; `None` when there is none, at night.
    fn sun(&self) -> Option<bool> {
        (self.day.phase() != Phase::Night).then_some(self.world.level.sunny)
    }

    pub fn day(&self) -> &Daytime {
        &self.day
    }

    pub fn day_mut(&mut self) -> &mut Daytime {
        &mut self.day
    }

    /// Whether the last scene has ended the game.
    pub fn ended(&self) -> bool {
        self.ended
    }

    pub fn hint(&self) -> Option<Hint> {
        self.hint
    }

    pub fn events(&self) -> Option<&EventRuntime> {
        self.event_runtime.as_ref()
    }

    /// The material/spectral realm state.
    pub fn realm(&self) -> &Realm {
        &self.realm
    }

    /// Live objects anchored to the realm shift: `(anchored, displaced)`.
    pub fn realm_anchors(&self) -> (usize, usize) {
        let displaced = self.anchors.values().filter(|anchor| anchor.displaced()).count();
        (self.anchors.len(), displaced)
    }

    /// Rebuild the room collision from the morphed vertex positions.
    ///
    /// The original morphs the terrain vertex list in place, so collision follows
    /// the morph every frame. Units without a morph list keep their mesh.
    fn apply_realm_geometry(&mut self) {
        if self.world.morph.vertices.is_empty() {
            return;
        }
        self.rebuild_collision();
        // The same per-unit step then moves every anchored instance that has
        // not moved by itself.
        let weight = self.realm.vertex_weight();
        for (id, anchor) in &mut self.anchors {
            if let Ok(object) = self.live.get_mut(*id) {
                if let Some(position) = anchor.follow(object.position, weight) {
                    object.position = position;
                }
            }
        }
    }

    /// The room as it is now: where the realm has its vertices, without the
    /// terrain groups that a script opened.
    fn rebuild_collision(&mut self) {
        let vertices = self.room_vertices();
        self.world.raise_walls(&vertices);
        self.interaction.room_changed();
    }

    /// The vertices of the room where the realm has them.
    fn room_vertices(&self) -> Vec<[i32; 3]> {
        let weight = self.realm.vertex_weight();
        let mut vertices = self.world.room.vertices.clone();
        for record in &self.world.morph.vertices {
            if let Some(vertex) = vertices.get_mut(usize::from(record.vertex)) {
                *vertex = realm::morph_position(record, weight).map(i32::from);
            }
        }
        vertices
    }

    /// Take the terrain groups as the scripts left them.
    fn set_terrain(&mut self, groups: &[TerrainGroup]) {
        if self.world.room.groups == groups {
            return;
        }
        // Where an open one is makes no difference.
        let touch = |groups: &[TerrainGroup]| {
            let touch = |group: &TerrainGroup| (group.flags & TerrainGroup::TOUCH, (group.flags & TerrainGroup::OPEN == 0).then_some(group.offset));
            groups.iter().map(touch).collect::<Vec<_>>()
        };
        let moved = touch(&self.world.room.groups) != touch(groups);
        let was: Vec<_> = self.world.room.groups.iter().map(|group| group.offset).collect();
        let shifts: Vec<_> = groups.iter().zip(was).map(|(group, was)| [0, 1, 2].map(|axis| group.offset[axis] - was[axis])).collect();
        if moved && shifts.iter().any(|shift| *shift != [0; 3]) {
            self.carry_riders(&shifts);
        }
        self.world.room.groups = groups.to_vec();
        if moved {
            self.rebuild_collision();
        }
    }

    /// Who stands on a part of the level that moves goes with it: Raziel, the
    /// monsters and the blocks.
    fn carry_riders(&mut self, shifts: &[[i32; 3]]) {
        let room = &self.world.room;
        let solid: Vec<_> = room.faces_for(Who::Raziel).collect();
        let on: Vec<_> = solid.iter().map(|(face, _)| room.face_groups.get(*face).copied()).collect();
        let vertices = self.room_vertices();
        let (vertices, faces) = room.moved(&vertices, solid);
        let shift = |id: LiveId| {
            let at = self.live.get(id).ok()?.position;
            let at = self.blocks.get(&id).map_or(at, Block::base);
            let (face, height) = CollisionMesh::floor_under(&vertices, &faces, at)?;
            let shift = *shifts.get(usize::from((*on.get(face)?)?))?;
            (shift != [0; 3] && (height - at[UP]).abs() <= MAX_STEP_UP_UNITS).then_some((id, shift))
        };
        let player = self.player.filter(|_| self.player_grounded && self.player_rides.is_none());
        let blocks = self.blocks.iter().filter(|(_, block)| !block.moving()).map(|(id, _)| *id);
        let riders: Vec<_> = player.into_iter().chain(self.monsters.keys().copied()).chain(blocks).filter_map(shift).collect();
        for (id, shift) in riders {
            if let Some(block) = self.blocks.get_mut(&id) {
                block.carry(shift);
                self.solids.insert(id, Arc::new(block.solid()));
            }
            if let Ok(object) = self.live.get_mut(id) {
                object.position = [0, 1, 2].map(|axis| object.position[axis] + shift[axis]);
            }
        }
    }

    /// Scripts have raised the water this far.
    fn raise_water(&mut self, rise: i32) {
        let level = &mut self.world.level;
        let by = rise - std::mem::replace(&mut level.risen, rise);
        level.water = level.water.map(|water| water + by);
    }

    /// The player's facing yaw, produced by
    /// [`pose::yaw_rotation_from_direction`] from the committed movement delta.
    ///
    /// `None` until the player first moves. It is presentation state, not part
    /// of the canonical digest; standing still preserves the last value.
    pub fn player_yaw(&self) -> Option<pose::Mat3> {
        self.player_yaw
    }

    /// The binary angle (`4096` units per turn) behind [`Self::player_yaw`].
    ///
    /// This is the exact input [`pose::pose_from_yaw`] consumes, so the scene can
    /// rebuild the same root rotation without re-deriving it from a matrix.
    pub fn player_yaw_binary(&self) -> Option<f32> {
        self.player_yaw_binary
    }

    /// Whether the player ended the last tick resting on a walkable floor.
    ///
    /// This is a diagnostic, not part of the canonical digest. A world with no
    /// floor geometry always reports `false` because `Y` is not resolved there.
    pub fn player_grounded(&self) -> bool {
        self.player_grounded
    }

    /// Whether stage 9 committed a non-zero horizontal delta on the last tick.
    ///
    /// Diagnostic presentation state, not part of the canonical digest. A tick
    /// with no input, or one where the sweep was fully blocked, reports `false`.
    pub fn player_moving(&self) -> bool {
        self.player_moving
    }

    /// What his legs do: against a wall he walks on the spot, as his walk only
    /// ends with the stick. A crack or a low step between two floors is no fall
    /// yet: that starts at the speed at which a jump becomes one.
    pub fn player_footing(&self) -> crate::engine::actors::Footing {
        let stepping = self.player_jump.is_none() && self.player_vertical_velocity >= self.falls_at();
        crate::engine::actors::Footing {
            grounded: self.player_grounded || stepping,
            moving: self.player_moving || matches!(self.stride, Stride::Walk | Stride::Pace(_) | Stride::Creep { .. }),
        }
    }

    /// The player's signed vertical velocity in fixed-point subunits per tick.
    /// Positive is rising; negative is falling; zero is grounded or at the apex.
    /// Diagnostic only.
    pub fn player_vertical_velocity(&self) -> i64 {
        self.player_vertical_velocity
    }

    /// Whether the player stands at a planar portal (`player-health.md` §3).
    fn player_at_planar_portal(&self, player: LiveId) -> bool {
        use crate::engine::player_health::{PLANAR_PORTALS, at_portal};
        // The contact test also asks for `morph_type != 0`: a spectral world,
        // or a morph that started from it.
        if self.realm.morph_type() == 0 {
            return false;
        }
        let Ok(position) = self.live.get(player).map(|object| object.position) else {
            return false;
        };
        self.live.iter().any(|(id, object)| {
            id != player
                && PLANAR_PORTALS.iter().any(|name| object.name.eq_ignore_ascii_case(name))
                && at_portal(position, object.position)
        })
    }

    /// What he has for the powers of the glyphs.
    pub fn energy(&self) -> Energy {
        self.energy
    }

    /// The tick in which he last took some.
    pub fn took_energy(&self) -> Option<u64> {
        self.took_energy
    }

    /// He goes over to the other realm, if he can.
    fn shift_realm(&mut self) {
        let (Some(player), plane) = (self.player, self.realm.player_plane()) else { return };
        if self.player_health.can_shift_from(plane, self.player_at_planar_portal(player)) {
            if plane == crate::engine::realm::Plane::Spectral {
                self.player_deeds |= near::PORTAL;
            }
            self.goes_over();
        }
    }

    fn goes_over(&mut self) {
        let plane = self.realm.player_plane();
        self.realm.request_shift();
        self.player_health.shifted_from(plane);
        self.cue(self.player_position().map(Cue::shift));
    }

    /// What the health display shows, unless a script hides it.
    pub fn health_bar(&self) -> Option<crate::engine::spiral::Bar> {
        (!self.fade.hides_display()).then(|| self.player_health.bar(self.realm.player_plane()))
    }

    /// Raziel's health value (`player-health.md`). Not folded.
    pub fn player_health(&self) -> i64 {
        self.player_health.value()
    }

    /// The clip Raziel's jump, fall or glide state plays, or `None` when the
    /// grounded/ledge-fall motion map applies. Presentation only.
    /// A hit on Raziel carrying `damage` (the hit record's fixed-point
    /// `+0x14`, `0x1000` per unit): the entry of the hit state, as far as
    /// health goes. Returns whether it applied (`player-health.md` §3b).
    pub fn hit_player(&mut self, damage: i64) -> bool {
        let hurt = self.player_health.hit(damage);
        if hurt {
            self.shake_pad(Shock::HURT);
            self.reaver_goes();
        }
        hurt
    }

    fn shake_pad(&mut self, shock: Shock) {
        if self.shocks.len() < MAX_SOUND_ORDERS {
            self.shocks.push(shock);
        }
    }

    /// What the pad should feel since the last call.
    pub fn take_shocks(&mut self) -> Vec<Shock> {
        std::mem::take(&mut self.shocks)
    }

    /// The clips of his chest and his head for what he has in his hand.
    pub fn in_hand(&self) -> Option<&Arc<crate::player_moves::Armed>> {
        let class = self.held_weapon().map(|weapon| usize::from(weapon.class)).or(self.blade().map(|_| 4))?;
        self.player_moves.armed.get(class.min(4).checked_sub(1)?)
    }

    /// A clip of walking, jumping or crouching with what he has in his hand.
    fn with_hand(&self, clip: PlayerClip) -> PlayerClip {
        let row = self.in_hand().and_then(|armed| armed.get(&clip.clip));
        PlayerClip { sections: row.map(|&[chest, head]| [clip.clip, chest, head]).or(clip.sections), ..clip }
    }

    pub fn player_clip(&self) -> Option<PlayerClip> {
        if self.player_health.dying() {
            // The dying state: clip 214 with 3 interpolation frames, once.
            return Some(PlayerClip::once(214, 3));
        }
        if let Some(clip) = self.burned_clip().or_else(|| self.stunned_clip()).or_else(|| self.egg_clip()).or_else(|| self.climb_clip()).or_else(|| self.swim_clip()).or_else(|| self.rite_clip()).or_else(|| self.devour_clip()).or_else(|| self.stab_clip()).or_else(|| self.toss_clip()).or_else(|| self.grip_clip()).or_else(|| self.gate_clip()).or_else(|| self.shove_clip()) {
            return Some(clip);
        }
        if let (Some(ledges), Some(hang)) = (self.player_moves.ledges.as_ref(), self.player_ledge.as_ref()) {
            let gait = match hang {
                climb::Hang::Grab(_) => &ledges[0],
                climb::Hang::Hold(_) => &ledges[1],
                climb::Hang::Pull(_) => &ledges[2],
            };
            let clip = if gait.looping { PlayerClip::looped(gait.clips[0], gait.blend) } else { PlayerClip::once(gait.clips[0], gait.blend) };
            return Some(PlayerClip { serial: hang.play().serial(), sections: Some(gait.clips), ..clip });
        }
        if let Some(clip) = self.flinch_clip().or_else(|| self.stance_clip()) {
            return Some(clip);
        }
        if let Some(slide) = &self.player_slide {
            return Some(PlayerClip::looped(SLIDE_CLIPS[usize::from(slide.back)], SLIDE_BLEND));
        }
        if let Some(lift) = &self.player_lift {
            use crate::engine::weapons::Hands;
            let clip = PlayerClip { serial: lift.play.serial(), ..PlayerClip::once(lift.gait.clips[0], lift.gait.blend) };
            match lift.hands {
                Hands::Take => return Some(PlayerClip { torso: true, ..clip }),
                Hands::Lay if !self.player_crouching => {}
                Hands::Lay | Hands::Put => return Some(PlayerClip { sections: Some(lift.gait.clips), ..clip }),
            }
        }
        if let Some((play, gait)) = self.player_sinks.as_ref().filter(|_| self.player_crouching).zip(self.sinking()) {
            return Some(PlayerClip { serial: play.serial(), sections: Some(gait.clips), ..PlayerClip::once(gait.clips[0], gait.blend) });
        }
        if self.player_crouching {
            // The crouch state's hold: clip 4, 8 interpolation frames, loop.
            return Some(self.with_hand(PlayerClip::looped(4, 8)));
        }
        if let Some(hold) = &self.player_hold {
            // His head is free as he holds, pushes or pulls.
            let free_head = |clip: PlayerClip| PlayerClip { sections: Some([clip.clip, clip.clip, 0]), ..clip };
            let back = |clip: PlayerClip| PlayerClip { leave_frames: 3, ..clip };
            let clip = match (hold.doing, hold.path) {
                (Doing::Takes, _) => PlayerClip::once(blocks::GRAB_CLIP, blocks::GRAB_BLEND),
                (Doing::Leans, _) => back(PlayerClip::once(blocks::LEAN_CLIP, blocks::LEAN_BLEND)),
                (Doing::Holds, _) => back(free_head(PlayerClip::looped(blocks::HOLD_CLIP, blocks::HOLD_BLEND))),
                (Doing::Shoves { tapped: false }, _) => back(PlayerClip::once(blocks::EDGE_CLIP, blocks::LEAN_BLEND)),
                (Doing::Shoves { tapped: true }, _) => back(free_head(PlayerClip::once(blocks::EDGE_CLIP, blocks::LEAN_BLEND))),
                (_, Some(blocks::TIP_PATH)) => PlayerClip::once(blocks::TIP_CLIP, 0),
                (_, Some(blocks::PUSH_PATH)) => free_head(PlayerClip::once(blocks::PUSH_CLIP, 0)),
                (_, Some(blocks::PULL_PATH)) => free_head(PlayerClip::once(blocks::PULL_CLIP, 0)),
                (_, Some(blocks::RIGHT_PATH)) => PlayerClip::once(blocks::RIGHT_CLIP, 0),
                (_, Some(blocks::LEFT_PATH)) => PlayerClip::once(blocks::LEFT_CLIP, 0),
                _ => PlayerClip::once(blocks::FLIP_CLIP, 0),
            };
            return Some(PlayerClip { serial: hold.serial, ..clip });
        }
        if let Some(used) = self.player_use.as_ref().filter(|used| !used.stands()) {
            let (clip, interp_frames, looping) = used.clip();
            return Some(PlayerClip { clip, interp_frames, looping, leave_frames: 3, serial: used.serial(), torso: false, sections: None, kept: false, paced: None, chest: None });
        }
        if let Some(swing) = &self.player_swing {
            return swing.clip(&self.player_moves);
        }
        if let Some(clip) = self.stride_clip() {
            return Some(self.with_hand(clip));
        }
        if self.fidgets() {
            return Some(PlayerClip { leave_frames: 3, ..PlayerClip::once(FIDGET_CLIP, FIDGET_BLEND as u8) });
        }
        match self.player_jump? {
            PlayerJump::Prepare { kind, .. } => Some(self.with_hand(kind.crouch_clip())),
            PlayerJump::Air { .. } => self.player_air_clip.map(|clip| self.with_hand(clip)),
            PlayerJump::Glide { ticks, lean, slow, .. } => Some(if ticks < GLIDE_OPEN_TICKS {
                PlayerClip::once(16, 5)
            } else {
                match lean {
                    1 => PlayerClip::once(43, 6),
                    -1 => PlayerClip::once(44, 6),
                    _ => PlayerClip::looped(if slow { 17 } else { 18 }, 5),
                }
            }),
        }
    }

    /// The clip of what he does on a wall.
    fn climb_clip(&self) -> Option<PlayerClip> {
        let climbs = self.player_moves.climbs.as_ref()?;
        let climb = self.player_climb.as_ref()?;
        let gait = match climb {
            Climb::Grab(_) => &climbs.grab,
            Climb::Hold(_) => &climbs.hold,
            Climb::Stop(_) => &climbs.stop,
            Climb::Move { way, .. } => &climbs.moves[*way],
        };
        let clip = if gait.looping { PlayerClip::looped(gait.clips[0], gait.blend) } else { PlayerClip::once(gait.clips[0], gait.blend) };
        Some(PlayerClip { serial: climb.play().serial(), sections: Some(gait.clips), ..clip })
    }

    /// The clip of a turn on the spot, a start or a stop of his walk.
    fn stride_clip(&self) -> Option<PlayerClip> {
        let gaits = self.player_moves.gaits.as_ref().filter(|_| self.player_jump.is_none())?;
        let (gait, play) = match &self.stride {
            Stride::Turn { side, play, .. } => (&gaits.turn[*side], play),
            Stride::Start(play) => (&gaits.start, play),
            Stride::Stop(play) => (&gaits.stop, play),
            Stride::Pace(pace) if self.player_footing().grounded => {
                let paced = Some(Paced { first: pace.first, clock: pace.clock() });
                return Some(PlayerClip { serial: pace.serial, paced, ..PlayerClip::looped(pace.clip(), pace.blend) });
            }
            Stride::Creep { low, play } => (if *low { &gaits.crouch } else { &gaits.sneak }, play),
            Stride::Still | Stride::Walk | Stride::Pace(_) => return None,
        };
        let clip = PlayerClip { looping: gait.looping, ..PlayerClip::once(gait.clips[0], gait.blend) };
        Some(PlayerClip { serial: play.serial(), sections: Some(gait.clips), ..clip })
    }

    /// He crouches, in his place or walking.
    fn is_low(&self) -> bool {
        self.player_crouching || matches!(self.stride, Stride::Creep { low: true, .. })
    }

    /// He has stood idle for so long that he moves a little.
    fn fidgets(&self) -> bool {
        let length = self.player_moves.fidget_ticks;
        self.player_idle >= FIDGET_EVERY && self.in_hand().is_none() && self.player_idle % FIDGET_EVERY < length
    }

    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    pub fn scratch(&self) -> FrameScratch {
        self.scratch
    }

    pub fn scene(&self) -> &[RenderItem] {
        &self.scene
    }

    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    pub fn tick_index(&self) -> u64 {
        self.tick_index
    }

    pub fn current_input(&self) -> InputFrame {
        self.current_input
    }

    /// The buttons as they are, also while a script holds the player.
    pub fn pad(&self) -> InputFrame {
        self.pad
    }

    pub fn fade(&self) -> Fade {
        self.fade
    }

    pub fn shake(&self) -> Shake {
        self.shake
    }

    /// Whether a script holds the player.
    pub fn player_held(&self) -> bool {
        self.puppet.is_some()
    }

    /// What the scenes show and say since the last call.
    pub fn take_scene_cues(&mut self) -> Vec<SceneCue> {
        std::mem::take(&mut self.scene_cues)
    }

    /// What the scripts asked of the sounds since the last call.
    pub fn take_effect_orders(&mut self) -> Vec<(LiveId, u8)> {
        std::mem::take(&mut self.effect_orders)
    }

    /// The wounds made since the last call.
    pub fn take_wounds(&mut self) -> Vec<Wound> {
        std::mem::take(&mut self.wounds)
    }

    /// Raziel, if he has begun to pick up a weapon since the last call.
    pub fn take_grasp(&mut self) -> Option<LiveId> {
        self.player.filter(|_| std::mem::take(&mut self.grasped))
    }

    /// What may draw blood with its next blow, so the way it moves matters.
    pub fn strikers_in_sight(&self) -> Vec<LiveId> {
        let player = self.player_swing.as_ref().and(self.player_held.or(self.player));
        let monsters = self.monsters.iter().filter(|(_, brain)| matches!(brain.state(), 6 | crate::engine::monster_ambush::SPRINGING) || brain.run_through()).map(|(id, _)| *id);
        player.into_iter().chain(monsters).chain(self.missiles.keys().copied()).collect()
    }

    /// The monsters that bleed by themselves.
    pub fn bleeding(&self) -> Vec<(LiveId, Bleeding)> {
        let awake = self.monsters.iter().filter(|(id, brain)| self.awake(brain) && !self.cast.away(**id));
        awake.flat_map(|(id, brain)| brain.bleeding().into_iter().map(|kind| (*id, kind))).collect()
    }

    fn wound(&mut self, wound: Option<Wound>) {
        // Without a window nobody takes them.
        self.wounds.extend(wound.filter(|_| self.wounds.len() < MAX_SOUND_ORDERS));
    }

    pub fn take_sound_orders(&mut self) -> Vec<SoundOrder> {
        std::mem::take(&mut self.sound_orders)
    }

    /// The music modifiers the scripts turned on or off since the last call.
    pub fn take_music_orders(&mut self) -> Vec<(usize, bool)> {
        std::mem::take(&mut self.music_orders)
    }

    /// The sounds that things which happened make, since the last call.
    pub fn take_sound_cues(&mut self) -> Vec<Cue> {
        std::mem::take(&mut self.sound_cues)
    }

    /// What happened to the weapons since the last call.
    pub fn take_happenings(&mut self) -> Vec<(LiveId, Happening)> {
        std::mem::take(&mut self.happenings)
    }

    /// What broke, while its pieces fly.
    pub fn wrecks(&self) -> &[Wreck] {
        &self.wrecks
    }

    /// A thrown weapon that breaks is gone; its pieces stay a while.
    fn shatter(&mut self, id: LiveId) {
        let splinters = self.weapons.get(&id).and_then(|weapon| weapon.splinters);
        if let Some(splinters) = splinters {
            self.break_up(id, splinters);
        }
    }

    fn break_up(&mut self, id: LiveId, splinters: crate::engine::shatter::Splinters) {
        let Ok(object) = self.live.get_mut(id) else { return };
        self.wrecks.push(Wreck { id, object: object.clone(), splinters, age: 0 });
        object.visible = false;
        self.missiles.remove(&id);
        self.despawn_queue.push(id);
    }

    /// Whether it breaks on what it meets: not in the spectral realm.
    fn brittle(&self, id: LiveId) -> bool {
        self.realm.player_plane() == crate::engine::realm::Plane::Material && self.weapons.get(&id).is_some_and(|weapon| weapon.splinters.is_some())
    }

    fn happens(&mut self, id: LiveId, what: Happening) {
        if self.happenings.len() < MAX_SOUND_ORDERS {
            self.happenings.push((id, what));
        }
    }

    /// Whether it is a torch that burns.
    pub fn burns(&self, id: LiveId) -> bool {
        self.weapons.get(&id).is_some_and(crate::engine::weapons::Weapon::burns)
    }

    pub fn torch_in_hand(&self) -> bool {
        self.player_held.is_some_and(|held| self.burns(held))
    }

    /// The weapons that are in no record of this unit, with their names.
    pub fn brought_weapons(&self) -> Vec<(LiveId, String)> {
        let ids = self.weapons.keys().filter(|id| !self.cast.placed(**id));
        ids.filter_map(|&id| Some((id, self.live.get(id).ok()?.name.clone()))).collect()
    }

    fn cue(&mut self, cues: impl IntoIterator<Item = Cue>) {
        self.sound_cues.extend(cues);
        self.sound_cues.truncate(MAX_SOUND_ORDERS);
    }

    pub fn gaze(&self) -> Gaze {
        self.gaze
    }

    /// How an object is lit, as the scripts have it.
    pub fn shine(&self, id: LiveId) -> Shine {
        if Some(id) == self.player {
            return Shine { sieve: self.sieve(), ..self.player_shine };
        }
        let shaded = self.shaded.get(&id).copied().unwrap_or(false);
        let monster = self.monsters.get(&id);
        let charred = monster.is_some_and(MonsterBrain::charred);
        let stone = monster.map_or(0, MonsterBrain::stone);
        let dissolving = monster.and_then(MonsterBrain::dissolving);
        let sieve = monster.and_then(MonsterBrain::sieve);
        let sunk = monster.and_then(MonsterBrain::sunk_in);
        let faint = self.haze(id);
        Shine { shaded, charred, stone, faint, dissolving, sieve, sunk, ..self.cast.part(id).map(|part| part.shine).unwrap_or_default() }
    }

    /// Take the player out of a script's hands.
    fn let_go(&mut self) {
        (self.frozen, self.stilled) = (false, false);
        self.gaze = Gaze::Free;
        if self.puppet.take().is_some() {
            self.scene_cues.push(SceneCue::Release);
        }
    }

    /// Do what a script asks of the player. A unit he is not in asks nothing.
    fn obey_scene(&mut self, order: PlayerOrder) {
        match order {
            PlayerOrder::Fade(kind, frames) => return self.fade.set(kind, frames),
            PlayerOrder::Shake(frames, percent) => {
                self.shake.set(frames, percent);
                let (frames, percent) = self.shake.now();
                return self.shake_pad(Shock::quake(frames, percent));
            }
            PlayerOrder::Rumble(shock) => {
                let [light, light_frames, heavy, heavy_frames] = shock.map(i32::from);
                self.shake_pad(Shock::light(light, light_frames * rumble::FRAME));
                return self.shake_pad(Shock::heavy(heavy, heavy_frames * rumble::FRAME));
            }
            PlayerOrder::Hour(hour) => return self.day = crate::engine::daytime::Daytime::at(hour, 0),
            PlayerOrder::Camera(order, at_once) => {
                self.meet_camera();
                if let Some(camera) = &mut self.camera {
                    camera.obey(order, at_once);
                }
                return;
            }
            _ => {}
        }
        if self.player.is_none() {
            return;
        }
        match order {
            PlayerOrder::Take => {
                self.leave_gate();
                self.puppet = Some(Puppet::default());
            }
            PlayerOrder::Release => {
                (self.puppet, self.gaze, self.stilled) = (None, Gaze::Free, false);
                self.scene_cues.push(SceneCue::Release);
            }
            PlayerOrder::Place(place) => _ = self.place_player(place),
            PlayerOrder::Face(yaw) => self.face_player(yaw as f32),
            PlayerOrder::Freeze(on) => self.frozen = on,
            PlayerOrder::Ability(bit) => {
                self.player_abilities |= 1 << bit;
                // A new kind of the Soul Reaver is the one he has from then on.
                if let Some(reaver) = self.reaver.as_mut().filter(|_| (10..=17).contains(&bit)) {
                    reaver.turn_into(bit as u8 - 9);
                }
            }
            PlayerOrder::Steepest(degrees) => {
                let least = |degrees: i32| (f64::from(degrees % 360 * 0x1000 / 360) * std::f64::consts::TAU / 4096.0).cos() * 4096.0;
                self.footing = degrees.map_or(USUAL_FOOTING, |degrees| least(degrees) as i16);
            }
            PlayerOrder::Perish => self.perish(),
            PlayerOrder::Faint => self.player_health.drown(),
            PlayerOrder::LetGo => self.drop_weapon(None),
            PlayerOrder::Still(on) => self.stilled = on,
            PlayerOrder::Shift(to) => {
                use crate::engine::realm::Plane;
                let from = self.realm.player_plane();
                if from != to && (to == Plane::Spectral || self.player_health.is_full(from)) {
                    self.goes_over();
                }
            }
            PlayerOrder::Look(place) => self.gaze = Gaze::At(place),
            PlayerOrder::Light(group) => self.player_shine.groups[0] = group,
            PlayerOrder::SpectralLight(group) => self.player_shine.groups[1] = group,
            PlayerOrder::Floor(on) => self.player_shine.floor = on,
            // Only a scene that holds him stops it.
            PlayerOrder::LookAway if self.puppet.is_none() || self.gaze == Gaze::Free => {}
            PlayerOrder::LookAway => self.gaze = Gaze::Kept,
            PlayerOrder::Voice(path) => self.scene_cues.push(SceneCue::Voice(path)),
            PlayerOrder::End => self.ended = true,
            order => {
                let clip = self.puppet.as_mut().and_then(|puppet| puppet.obey(&order));
                self.scene_cues.extend(clip.map(SceneCue::Clip));
            }
        }
    }

    /// One tick of Raziel in a script's hands: the step he takes.
    fn led_step(&mut self) -> Option<[i32; 2]> {
        let at = self.player_position()?;
        let (step, facing, clip) = self.puppet.as_mut()?.tick(at, self.player_facing.unwrap_or(1024));
        self.player_facing = Some(facing);
        self.scene_cues.extend(clip.map(SceneCue::Clip));
        Some(step)
    }

    /// Stage trace of the last [`FrameState::run_tick`] call.
    pub fn stage_trace(&self) -> &[Stage] {
        &self.stage_trace
    }

    pub fn set_view(&mut self, view: CullView) {
        self.view = view;
    }

    /// The view stage 6 will use on the next tick.
    pub fn view(&self) -> CullView {
        self.view
    }

    /// How far its objects show, with the weather in `air`: to the end of its fog.
    fn sight(&self, air: &crate::engine::weather::Air) -> i32 {
        let own = crate::engine::scene::SceneAssets::own_fog(&self.world, &self.realm, &self.day);
        Some(air.fog(self.world.level.unit_id, own)[0].into()).filter(|far| *far > 0).unwrap_or(DEFAULT_CULL_RADIUS)
    }

    /// Point the stage-6 cull eye at the bound player, and look as far as the fog.
    ///
    /// The third-person camera follows the player, so distance culling must
    /// agree with it. The original culls around the camera; a fixed origin eye
    /// hides every actor in a zone whose spawn sits far from the world origin
    /// (see `docs/notes/play-culling.md`).
    ///
    /// The eye is the player's position as of the **last completed tick**,
    /// captured before the next tick's stages run. That makes the view a pure
    /// function of the state the tick starts from, so a replay is identical; a
    /// playerless world keeps whatever view it already has.
    ///
    /// While a script holds the camera, that is the eye.
    pub fn cull_to_player(&mut self) {
        let radius = self.sight(self.air());
        let scene = self.scene_camera().map(|shot| shot.eye.map(|axis| axis as i32));
        if let Some(eye) = scene.or_else(|| self.player_position()) {
            self.view = CullView { eye, radius };
        }
    }

    /// Where the left stick of the pad is: right and forward, up to `0x80`.
    pub fn set_stick(&mut self, stick: [i16; 2]) {
        self.input_queue.set_stick(stick);
    }

    pub fn queue_input(&mut self, event: InputEvent) {
        self.input_queue.push(event);
    }

    pub fn queued_input_len(&self) -> usize {
        self.input_queue.pending_len()
    }

    /// Queue one event for the tick that is about to run.
    ///
    /// This is the carrier seam, not gameplay. In this slice no producing stage
    /// feeds it from real world state: stage 11 has no animation timeline to
    /// reach a strike transition, and stage 13 has no pinned cylinder extent or
    /// trigger-record source. The seam exists so the queue, the delivery stage
    /// and the actor view are real and testable; a later evidence-backed slice
    /// replaces the empty producer bodies, not the plumbing.
    ///
    /// The event is delivered once, at the delivery stage of the next tick, and
    /// the queue is cleared there. It is never delivered by a later tick and it
    /// never enters the canonical digest.
    pub fn queue_event(&mut self, event: EngineEvent) {
        self.events.push(event);
        self.stats.events_queued = self.stats.events_queued.saturating_add(1);
    }

    /// Events waiting for the next tick's delivery stage.
    pub fn pending_events(&self) -> usize {
        self.events.len()
    }

    /// Defer a spawn to stage 18 of the next tick.
    ///
    /// A spawn queued during a frame is therefore not visible to stages 6-15 of
    /// that frame: it lands in the post-frame bookkeeping pass, exactly like an
    /// asynchronous load completion.
    pub fn queue_spawn(&mut self, name: impl Into<String>, position: [i32; 3]) {
        self.queue_spawn_loaded(name, position, None);
    }

    /// Defer a spawn that carries the actor profile the loaded model supplied.
    ///
    /// This is the spawner's only route to an [`ActorRuntime`]: a model with no
    /// actor block produces `actor = None`, so a non-actor can never gain an
    /// actor carrier by name or class.
    pub fn queue_spawn_loaded(
        &mut self,
        name: impl Into<String>,
        position: [i32; 3],
        actor: Option<ActorProfile>,
    ) {
        self.queue_spawn_with_class(name, None, position, actor);
    }

    /// Defer a spawn whose class was resolved from the loaded model.
    ///
    /// The class is captured at load-complete, before actor initialisation; the
    /// post-frame stage only copies it. `None` keeps the synthetic instance-name
    /// fallback.
    pub fn queue_spawn_with_class(
        &mut self,
        name: impl Into<String>,
        class: Option<RenderClass>,
        position: [i32; 3],
        actor: Option<ActorProfile>,
    ) {
        self.spawn_queue.push(DeferredSpawn {
            name: name.into(),
            class,
            position,
            rotation: [0; 3],
            switch: None,
            mover: None,
            block: None,
            weapon: None,
            fixture: None,
            hazard: None,
            updraft: None,
            pickup: None,
            actor,
            anchor: None,
            monster: None,
            role: None,
            touch: None,
            soul: None,
            maggot: None,
            arms: Vec::new(),
        });
    }

    /// Defer the spawn of an authored placed record.
    ///
    /// Like [`Self::queue_spawn_with_class`], but a record with a spectral
    /// offset is anchored: it is created at its spectral position when the
    /// world is spectral and then follows every morph step until it moves by
    /// itself.
    pub fn queue_spawn_placed(
        &mut self,
        name: impl Into<String>,
        class: Option<RenderClass>,
        position: [i16; 3],
        spectral_offset: [i16; 3],
        actor: Option<ActorProfile>,
    ) {
        self.queue_spawn_monster(name, class, position, spectral_offset, actor, None);
    }

    /// [`Self::queue_spawn_placed`] for a record whose model is a monster: the
    /// settings become a [`MonsterBrain`] when the spawn is realised.
    pub fn queue_spawn_monster(
        &mut self,
        name: impl Into<String>,
        class: Option<RenderClass>,
        position: [i16; 3],
        spectral_offset: [i16; 3],
        actor: Option<ActorProfile>,
        monster: Option<MonsterSetup>,
    ) {
        self.spawn_queue.push(DeferredSpawn {
            name: name.into(),
            class,
            position: position.map(i32::from),
            rotation: [0; 3],
            switch: None,
            mover: None,
            block: None,
            weapon: None,
            fixture: None,
            hazard: None,
            updraft: None,
            pickup: None,
            actor,
            anchor: RealmAnchor::new(position, spectral_offset),
            monster,
            role: None,
            touch: None,
            soul: None,
            maggot: None,
            arms: Vec::new(),
        });
    }

    /// How the record of the spawn queued last turns it, and what it is.
    pub fn furnish_spawn(&mut self, rotation: [i16; 3], switch: Option<Switch>, mover: Option<Mover>) {
        if let Some(spawn) = self.spawn_queue.last_mut() {
            (spawn.rotation, spawn.switch, spawn.mover) = (rotation, switch, mover);
        }
    }

    /// Make the spawn queued last a weapon Raziel picks up.
    pub fn furnish_weapon(&mut self, weapon: Option<crate::engine::weapons::Weapon>) {
        if let Some(spawn) = self.spawn_queue.last_mut() {
            spawn.weapon = weapon;
        }
    }

    /// Make the spawn queued last something that he takes.
    pub fn furnish_pickup(&mut self, pickup: Option<Pickup>) {
        if let Some(spawn) = self.spawn_queue.last_mut() {
            spawn.pickup = pickup;
        }
    }

    /// How the spawn queued last can be touched and broken.
    pub fn furnish_touch(&mut self, touch: Touch) {
        if let Some(spawn) = self.spawn_queue.last_mut() {
            spawn.touch = Some(touch);
        }
    }

    pub(super) fn pickups(&self) -> impl Iterator<Item = (LiveId, Pickup)> {
        self.pickups.iter().map(|(&id, &pickup)| (id, pickup))
    }

    /// His bone 1 at rest, over his feet.
    pub(super) fn sight_point(&self) -> [i32; 3] {
        self.player_sight_point
    }

    /// It was taken.
    pub(super) fn forget_pickup(&mut self, id: LiveId) {
        self.pickups.remove(&id);
        self.despawn_queue.push(id);
    }

    /// Make the spawn queued last a fire that lights torches, or a weapon stuck
    /// in a wall, and what it does to the monsters by it.
    pub fn furnish_fixture(&mut self, fixture: Option<Arc<crate::switch_data::Fixture>>, hazard: Option<Hazard>) {
        if let Some(spawn) = self.spawn_queue.last_mut() {
            (spawn.fixture, spawn.hazard) = (fixture, hazard);
        }
    }

    /// Make the spawn queued last a column of rising air.
    pub fn furnish_updraft(&mut self, updraft: Option<Updraft>) {
        if let Some(spawn) = self.spawn_queue.last_mut() {
            spawn.updraft = updraft;
        }
    }

    /// Make the spawn queued last a block Raziel pushes.
    pub fn furnish_block(&mut self, block: Option<Block>) {
        if let Some(spawn) = self.spawn_queue.last_mut() {
            spawn.block = block;
        }
    }

    /// The blocks Raziel pushes, and the one he holds.
    pub fn blocks(&self) -> &BTreeMap<LiveId, Block> {
        &self.blocks
    }

    /// Where the scripts see an object, and how a block is turned: a block by
    /// its base and its rolls, anything else where it is drawn.
    pub fn script_place(&self, id: LiveId) -> Option<([i32; 3], Option<[i16; 3]>)> {
        if let Some(block) = self.blocks.get(&id) {
            return Some((block.base(), Some(block.turned())));
        }
        self.live.get(id).ok().map(|object| (object.position, None))
    }

    pub fn player_hold(&self) -> Option<&Hold> {
        self.player_hold.as_ref()
    }

    /// Whether he can suck that monster in.
    pub fn is_weak(&self, id: LiveId) -> bool {
        self.monsters.get(&id).is_some_and(|brain| brain.weak() && !brain.swallowed())
    }

    /// What the scripts of his lair see of Melchiah, now and after they let a
    /// gate go.
    pub fn melchiah_tells(&self, id: LiveId) -> Option<[i32; 2]> {
        self.monsters.get(&id)?.tells(self.live.get(id).ok()?.position)
    }

    /// The number of the clip that an object plays, and the frame it is at.
    pub fn clip_played(&self, id: LiveId) -> Option<[i32; 2]> {
        let brain = self.monsters.get(&id);
        let given = self.cast.part(id).and_then(|part| part.playing.as_ref());
        let Some(given) = given else { return brain?.clip_played() };
        let number = match brain {
            Some(brain) if given.clip.host.is_none() => brain.clip_of(given.clip.clip)?,
            _ => given.clip.clip,
        };
        Some([number as i32, i32::from(given.clip.start / 100) + (given.ticks / 2) as i32])
    }

    /// Whether that monster is dead, and whether it is dying.
    pub fn monster_fate(&self, id: LiveId) -> Option<(bool, bool)> {
        self.monsters.get(&id).map(MonsterBrain::fate)
    }

    /// With the ability, two laps at a run around something turn it, or stun it.
    fn tick_circling(&mut self) {
        use crate::engine::constrict::{self, Circling};
        self.circled.clear();
        self.lap_winds = self.lap_winds.saturating_sub(1);
        self.circling.forget_lap();
        let runs = self.player_abilities & constrict::CONSTRICT != 0
            && self.player_moving
            && matches!(self.stride, Stride::Walk | Stride::Pace(_))
            && self.player_grounded
            && self.puppet.is_none();
        let Some(at) = self.player_position().filter(|_| runs) else {
            self.circling = Circling::default();
            self.lap_light = self.lap_light.filter(Option::is_some);
            return;
        };
        if !self.ticks.is_multiple_of(2) {
            return;
        }
        self.circling.step(at);
        let mut circling = std::mem::take(&mut self.circling);
        let round = self.is_gone_around(&mut circling, at);
        self.circling = circling;
        if self.circling.once() {
            self.lap_light = Some(None);
        } else if self.lap_light == Some(None) {
            self.lap_light = None;
        }
        self.ends_lap(at, round);
    }

    /// The lap he has just run may also be around something in a unit beside his, which is
    /// `shift` away.
    fn circle_beside(&mut self, unit: &mut Self, shift: [i32; 3]) {
        let Some(at) = self.player_position() else { return };
        let back = shift.map(|axis| -axis);
        self.circling.travels(shift);
        let round = unit.is_gone_around(&mut self.circling, std::array::from_fn(|axis| at[axis] + shift[axis]));
        self.circling.travels(back);
        self.ends_lap(at, round.map(|(place, twice)| (std::array::from_fn(|axis| place[axis] + back[axis]), twice)));
    }

    /// What his lap does in this unit; he is `from` there. The place of what he has gone
    /// around, and whether it was the second time.
    fn is_gone_around(&mut self, circling: &mut crate::engine::constrict::Circling, from: [i32; 3]) -> Option<([i32; 3], bool)> {
        let things: Vec<_> = self.cast.circled().filter_map(|id| Some((self.who(id), self.live.get(id).ok()?.position))).collect();
        let lap = circling.rounds(things.into_iter())?;
        let id = lap.thing.id;
        let blow = Blow { from, damage: crate::engine::constrict::BLOW, push_distance: 0, push_frames: 0, fire: false };
        // The first time a vampire is only stunned.
        if lap.twice || self.monsters.get_mut(&id).is_some_and(|brain| !brain.constrict(blow)) {
            self.struck(id, lap.place, blow);
        }
        if lap.twice {
            self.circled.push((id, lap.way));
        }
        Some((lap.place, lap.twice))
    }

    /// The light and the sound of a lap around something.
    fn ends_lap(&mut self, at: [i32; 3], round: Option<([i32; 3], bool)>) {
        match round {
            Some((place, true)) => {
                (self.lap_light, self.lap_winds) = (Some(Some(place)), crate::engine::whirl::WINDS_IN);
                self.cue([Cue::rounds(at)]);
            }
            Some(_) => self.lap_light = Some(None),
            None => {}
        }
    }

    /// Whether the player may save now: not in a scene, nor while the world changes realm or
    /// the light of his laps winds in.
    pub fn can_save(&self) -> bool {
        !self.in_scene() && self.realm.settled().is_some() && self.lap_winds == 0
    }

    /// What his voices should begin since the last call.
    pub fn take_hum(&mut self) -> Option<hum::Start> {
        self.hum.take()
    }

    /// What he does that sounds as long as it lasts.
    pub fn sounding(&self) -> Option<hum::Held> {
        let held = self.player_toss.as_ref().and(self.player_gathers).or_else(|| self.player_slide.map(|_| hum::Held::Slide));
        held.filter(|_| !self.is_away())
    }

    /// The way down of a slope that he cannot stand on.
    fn downhill(&self) -> Option<[f32; 2]> {
        let stands = self.player_grounded && matches!(self.player_jump, None | Some(PlayerJump::Prepare { .. }));
        let at = self.player_position().filter(|_| stands)?;
        self.world.collision.downhill(at[HORIZONTAL_A], at[HORIZONTAL_B], at[UP], self.footing)
    }

    /// The first push of the slope already puts him on a floor that he can stand on:
    /// he is moved there and does not slide.
    fn stands_after(&self, down: [f32; 2]) -> bool {
        let Some(mut at) = self.player_position() else { return false };
        at[HORIZONTAL_A] += (down[0] * LEAST_SLIDE as f32).round() as i32;
        at[HORIZONTAL_B] += (down[1] * LEAST_SLIDE as f32).round() as i32;
        let floor = self.world.collision.ground_height(at[HORIZONTAL_A], at[HORIZONTAL_B], at[UP] + MAX_STEP_UP_UNITS);
        floor.filter(|height| at[UP] - height <= PLAYER_PROBE_DOWN)
            .is_some_and(|height| self.world.collision.downhill(at[HORIZONTAL_A], at[HORIZONTAL_B], height, self.footing).is_none())
    }

    /// A slope over 45 degrees, or what a script says, takes him: he can do nothing
    /// until he is off it. `last` is his slide of the tick before.
    fn tick_slide(&mut self, last: Option<Slide>) -> bool {
        let busy = self.puppet.is_some()
            || self.player_look.is_some()
            || self.player_flinch.is_some()
            || self.player_rite.is_some()
            || self.player_stab.is_some()
            || self.player_toss.is_some()
            || self.player_devour.is_some()
            || self.player_grip.is_some()
            || self.player_use.is_some()
            || self.player_lift.is_some()
            || self.player_hold.is_some()
            || self.player_shove.is_some()
            || self.gate().is_some();
        let Some(down) = self.downhill().filter(|_| !busy) else { return false };
        if last.is_none() && self.stands_after(down) {
            return false;
        }
        let mut slide = last.unwrap_or_else(|| self.starts_to_slide(down));
        // Off the end of the slope he falls on as fast as this.
        self.player_vertical_velocity = slide.velocity;
        slide.velocity = crate::engine::player_physics::integrate(slide.velocity, GRAVITY).1;
        slide.step = slide_step(down, -slide.velocity);
        self.player_slide = Some(slide);
        true
    }

    /// He turns with his face or his back to the way down, and does nothing else.
    fn starts_to_slide(&mut self, down: [f32; 2]) -> Slide {
        let way = pose::binary_yaw_from_direction(down[0], down[1]).map_or(0, |yaw| yaw.round() as i64);
        let back = angle_diff(self.player_facing.unwrap_or(way), way).abs() >= 0x400;
        self.player_facing = Some((way + if back { 0x800 } else { 0 }) & 0xfff);
        (self.player_jump, self.player_swing, self.player_air_clip) = (None, None, None);
        self.player_crouching = false;
        Slide { back, velocity: 0, step: [0; 2] }
    }

    /// Who runs around something with a light behind.
    pub fn circle(&self) -> Option<Circle> {
        let own = self.player.zip(self.lap_light).map(|(by, closed)| Circle { by, bones: whirl::OF_RAZIEL, closed });
        let mut others = self.monsters.iter().filter_map(|(id, brain)| brain.circle().map(|(bones, closed)| Circle { by: *id, bones, closed }));
        others.next().or(own)
    }

    /// Where he looks while he sucks souls in, from raising his hands to closing them.
    pub fn sucks_toward(&self) -> Option<i64> {
        self.player_devour.as_ref().map(|_| self.player_facing.unwrap_or(0))
    }

    /// The monsters that drink his life now, and with which bone.
    pub fn drinkers(&self) -> impl Iterator<Item = (LiveId, usize)> + '_ {
        self.monsters.iter().filter_map(|(id, brain)| Some((*id, brain.drinks_with()?)))
    }

    /// His ability bits (`docs/notes/abilities.md`).
    pub fn abilities(&self) -> u32 {
        self.player_abilities
    }

    /// Abilities to try things with. Powers of glyphs come with energy.
    pub fn give_abilities(&mut self, bits: u32) {
        self.player_abilities |= bits;
        if (glyphs::FORCE..glyphs::SHIFT).any(|slot| bits & glyphs::ability(slot) != 0) {
            self.energy.widen(glyphs::ENERGY_OF_ALL);
        }
    }

    /// Which way he has just gone around that object twice: 1 against the clock,
    /// −1 with it, 0 when he did not.
    pub fn gone_around(&self, id: LiveId) -> i32 {
        self.circled.iter().find(|(thing, _)| *thing == id).map_or(0, |(_, way)| *way)
    }

    /// What the scripts of any unit can ask about Raziel.
    pub fn player_view(&self) -> PlayerView {
        let mut doing = 0;
        if matches!(self.player_jump, Some(PlayerJump::Prepare { kind: JumpKind::Running, .. })) {
            doing |= PlayerView::RUNNING_JUMP;
        }
        if let Some(hold) = self.player_hold.filter(|hold| !hold.struck()) {
            doing |= if hold.doing == Doing::Takes && hold.ticks == 0 { PlayerView::TAKES_HOLD } else { PlayerView::HOLDS };
        }
        if self.player_swim.is_some() {
            doing |= PlayerView::SWIMS;
        }
        if self.player_swing.is_some() {
            doing |= PlayerView::STRIKES;
        } else if self.player_stance.is_some() {
            doing |= PlayerView::FACES;
        }
        if self.player_toss.is_some() {
            doing |= PlayerView::AIMS;
        }
        if self.gate().is_some() {
            doing |= PlayerView::WARPS;
        }
        let mut done = self.player_deeds;
        if self.player_health.fed() {
            done |= PlayerView::FED;
        }
        if self.player_health.perished() {
            done |= PlayerView::PERISHED;
        }
        let full = self.player_health.is_full(self.realm.player_plane());
        self.guest_view.unwrap_or(PlayerView { unit: self.world.level.unit_id, doing, done, near: self.near(), full, abilities: self.player_abilities, carries: self.player_held.is_some(), water: self.water_word(), at: self.player_position(), word: controller_word(self) })
    }

    /// The terrain group of the floor he stands on. In the air there is none.
    pub fn player_ground(&self) -> Option<i16> {
        let at = self.player_position().filter(|_| self.player_grounded)?;
        let room = &self.world.room;
        let vertices = self.room_vertices();
        let (vertices, faces) = room.moved(&vertices, room.faces_for(Who::Raziel).collect());
        let (face, _) = CollisionMesh::floor_under(&vertices, &faces, at)?;
        let number = room.solid_groups().nth(face)??;
        room.groups.get(usize::from(number)).map(|group| group.id)
    }

    /// Which record the spawn queued last is of, so that scripts can name it.
    pub fn cast_spawn(&mut self, slot: usize, flags: u32, manner: Manner) {
        if let Some(spawn) = self.spawn_queue.last_mut() {
            if spawn.name == "soul" {
                // One without a body: it floats where it is.
                spawn.soul = Some(Soul::placed(spawn.position));
                (spawn.monster, spawn.anchor) = (None, None);
            }
            spawn.role = Some((slot, flags, manner));
        }
    }

    /// The objects of the unit as its scripts have them.
    pub fn cast(&self) -> &Cast {
        &self.cast
    }

    /// Begin a scene of the unit, by its number. The error has the ones there are.
    pub fn start_scene(&mut self, scene: i16) -> Result<(), Vec<i16>> {
        self.event_runtime.as_mut().map_or(Err(Vec::new()), |events| events.start_scene(scene))
    }

    /// An order for the object of a record that is not there.
    fn direct_absent(&mut self, slot: usize, order: CastOrder) {
        let waits = self.spawn_queue.iter_mut().rev().find_map(|spawn| spawn.role.as_mut().filter(|role| role.0 == slot));
        match (order, waits) {
            (CastOrder::Appear, None) if !self.cast.lost().contains(&slot) => self.spawn_queue.extend(self.records.get(&slot).cloned()),
            // One that is still to appear.
            (CastOrder::Draw(shown), Some((_, flags, _))) => *flags = if shown { *flags & !crate::engine::cast::HIDDEN } else { *flags | crate::engine::cast::HIDDEN },
            _ => {}
        }
    }

    /// Do what a script asks of the object of a record.
    fn direct(&mut self, slot: usize, order: CastOrder) {
        if order == CastOrder::Forgive {
            self.cast.forgive(slot);
            return;
        }
        let Some(id) = self.cast.who(slot) else {
            self.direct_absent(slot, order);
            return;
        };
        if self.cast.absent(slot) && order != CastOrder::Appear {
            return;
        }
        match order {
            CastOrder::Place(place) => {
                if let Ok(object) = self.live.get_mut(id) {
                    object.position = place;
                }
                self.set_solid(id);
                self.cast.obey(id, CastOrder::Place(place));
            }
            CastOrder::Face(rotation) => {
                if let Some(brain) = self.monsters.get_mut(&id) {
                    brain.face(i64::from(rotation[2]));
                } else if let Ok(object) = self.live.get_mut(id) {
                    object.rotation = rotation;
                }
                self.set_solid(id);
            }
            CastOrder::Walk(_) | CastOrder::Turn(_) => {
                let duty = match order {
                    CastOrder::Walk(place) => Duty::Walk(place),
                    CastOrder::Turn(yaw) => Duty::Turn(yaw.into()),
                    _ => return,
                };
                if let Some(brain) = self.monsters.get_mut(&id) {
                    brain.send(duty);
                    if let Duty::Walk(_) = duty {
                        // Its own walk takes the place of the clip of a script.
                        self.cast.release(id);
                    }
                }
            }
            CastOrder::Look(place) => self.monsters.get_mut(&id).into_iter().for_each(|brain| brain.told_to_look(place)),
            CastOrder::Effect(number) if self.touches.get(&id).is_some_and(|touch| touch.breaks.contains(&number)) => {
                // Its pieces fly, but only the script takes it away.
                let splinters = self.touches.get(&id).and_then(|touch| touch.splinters).unwrap_or(Splinters::PLAIN);
                if let Ok(object) = self.live.get(id) {
                    self.wrecks.push(Wreck { id, object: object.clone(), splinters, age: 0 });
                }
            }
            CastOrder::Effect(number) => {
                if self.effect_orders.len() < MAX_SOUND_ORDERS {
                    self.effect_orders.push((id, number));
                }
            }
            CastOrder::Shove(way) => {
                let axis = [[0, 1], [1, 0], [0, -1], [-1, 0]][usize::from(way & 3)];
                if let Some(at) = self.blocks.get(&id).map(Block::base) {
                    self.shove(id, at, axis);
                }
            }
            CastOrder::Tell(what) => {
                if let (Some(brain), Ok(object)) = (self.monsters.get_mut(&id), self.live.get(id)) {
                    brain.told(what, object.position);
                    if brain.obeys() {
                        // It shows its own clip, not the one of the script.
                        self.cast.release(id);
                    }
                }
            }
            CastOrder::FireAt(target) => {
                let there = self.cast.who(target).and_then(|target| Some((target, self.live.get(target).ok()?.position)));
                if let (Some(brain), Some((target, there))) = (self.monsters.get_mut(&id), there) {
                    brain.told_to_fire_at(target, there);
                    self.cast.release(id);
                }
            }
            CastOrder::Strengthen(on) => {
                if let Some(brain) = self.monsters.get_mut(&id) {
                    brain.strengthen(on);
                }
            }
            CastOrder::End(way) => {
                let touch = self.touches.get(&id);
                let pieces = matches!(way, 2 | 5) || way == 1 && touch.is_some_and(|touch| touch.fragile);
                if pieces && self.live.get(id).is_ok_and(|object| object.visible) {
                    self.ends_in_pieces(id);
                } else {
                    self.despawn_queue.push(id);
                }
            }
            CastOrder::Perish(of) => {
                if let Some(brain) = self.monsters.get_mut(&id) {
                    brain.perish(of);
                }
            }
            CastOrder::Take(false) if self.monsters.contains_key(&id) => {
                self.cast.release(id);
                self.cast.obey(id, CastOrder::Take(false));
            }
            order => {
                // The clip of a script moves it from now on.
                if let (CastOrder::Clip(_), Some(brain)) = (&order, self.monsters.get_mut(&id)) {
                    brain.stop_duty();
                }
                self.cast.obey(id, order);
            }
        }
    }

    /// What Raziel's attacks do. Without them the attack button does nothing.
    pub fn set_player_moves(&mut self, moves: PlayerMoves) {
        self.player_moves = Arc::new(moves);
    }

    /// The attack in progress, by its number, what leaves its trail (he or the
    /// weapon in his hand) and the trail.
    pub fn player_trail(&self) -> Option<(u64, LiveId, TrailRecord)> {
        let swing = self.player_swing.as_ref()?;
        let trail = swing.trail(&self.player_moves, self.held_weapon())?;
        Some((swing.serial(), self.player_held.or(self.player)?, trail))
    }

    /// Attacks Raziel has started, every record of a combo counted.
    pub fn player_swings(&self) -> u64 {
        self.player_swings
    }

    /// Raziel's attack state (`docs/notes/player-combat.md`). Returns the world
    /// step of its clip while it holds him, `None` when he moves freely.
    fn tick_swing(&mut self, stick: Option<i64>) -> Option<[i32; 2]> {
        let moves = Arc::clone(&self.player_moves);
        let free = self.player_grounded && self.player_jump.is_none() && !self.player_health.dying();
        if !free {
            self.player_swing = None;
            return None;
        }
        let pressed = self.current_input.is_pressed(InputButton::Action) && !self.action_taken || self.special == thrown::Special::Strikes;
        if self.player_swing.is_none() && pressed && !self.is_low() {
            // Only at a full run he strikes on the run.
            let slow = matches!(self.stride, Stride::Creep { .. }) || matches!(self.stride, Stride::Pace(pace) if !pace.is_full());
            let combo = if self.player_moving && stick.is_some() && !slow { RUNNING } else { STANDING };
            self.start_swing(combo);
            if combo == RUNNING {
                self.begin_homing();
            }
            return self.player_swing.as_ref().filter(|swing| !swing.running()).map(|_| [0; 2]);
        }
        let swing = self.player_swing.as_mut()?;
        let running = swing.running();
        let tick = swing.tick(&moves, pressed, stick.is_some());
        self.player_swings = swing.serial();
        let spent = swing.spent(&moves);
        if !running && !self.turn_to_foe() && spent {
            // Physics mode 2: he turns toward the stick but stays in place.
            if let (Some(facing), Some(target)) = (self.player_facing, stick) {
                self.player_facing = Some(approach(facing, target, turn_step(angle_diff(facing, target))));
            }
        }
        if tick.over {
            self.player_swing = None;
        }
        if running {
            return None;
        }
        Some(self.carry(tick.travel))
    }

    /// Start a combo, the one for what he has in hand.
    fn start_swing(&mut self, combo: usize) {
        let armed = if self.blade().is_some() { combo + reaver::COMBO } else { combo };
        let combo = self.held_weapon().map_or(armed, |weapon| weapon.combo(combo));
        self.player_swing = Swing::start(&self.player_moves, combo, self.player_swings + 1);
        if self.player_swing.is_some() {
            self.player_swings += 1;
            self.player_carry = [0; 2];
            let heading = self.aim(self.player_heading).unwrap_or(1024);
            self.player_facing.get_or_insert(heading);
        }
    }

    pub fn set_player_body(&mut self, body: Body) {
        self.player_body = body;
    }

    /// The model-space point of the player that monsters try to see.
    pub fn set_player_sight_point(&mut self, point: [i32; 3]) {
        self.player_sight_point = point;
    }

    /// One tick of the monsters: the monster whose turn came up last tick
    /// refreshes its senses, then every monster of the player's plane runs its
    /// state (`docs/notes/monster-perception.md`).
    ///
    /// Time stands still for the monsters of the other plane, so they are
    /// skipped.
    fn tick_monsters(&mut self) {
        self.lets_it_be();
        self.tick_fades();
        self.tick_posture();
        let Some(prey) = self.guest.or_else(|| self.prey()) else {
            return;
        };
        if !self.frozen {
            self.strike_monsters();
        }
        self.passing.clear();
        // Held by a scene, they only do what it asks.
        let acts = |id: LiveId, brain: &MonsterBrain| !self.frozen && self.cast.free(id) || (brain.duty() || brain.obeys() || brain.rounds()) && !self.cast.away(id) || brain.is_crushed();
        let spectral = self.realm.player_plane() == crate::engine::realm::Plane::Spectral;
        let zone = self.world.level.unit_id;
        let mouth = self.mouth().filter(|_| spectral).map(|[mouth, _]| mouth);
        let (mut eaten, mut left, mut screams, mut draughts) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut births = Vec::new();
        let mut wounds = Vec::new();
        let mut blow = None;
        let mut broken = Vec::new();
        let (mut shots, mut draws, mut cries) = (Vec::new(), Vec::new(), Vec::new());
        for (id, brain) in &mut self.monsters {
            brain.kain_sees(&self.realm);
            if !self.cast.free(*id) {
                brain.held_by_scene();
            }
        }
        // The water reaches material monsters while the world is not morphing.
        let water = self.world.level.water.filter(|_| !spectral && self.realm.morph_time() == crate::engine::realm::MORPH_DONE);
        let sun = self.sun();
        let light = self.world.level.sunny.then(|| self.day.sun());
        let hazards = self.hazards.iter().filter_map(|(&id, hazard)| self.live.get(id).ok().filter(|object| object.visible).map(|object| (*hazard, object.position)));
        let hazards: Vec<_> = hazards.collect();
        let awake: Vec<LiveId> = self
            .monsters
            .iter()
            .filter(|(id, brain)| brain.is_in(spectral) && acts(**id, brain))
            .map(|(id, _)| *id)
            .collect();
        let (mut others, unit) = (self.everybody(), self.unit_number());
        others.extend(self.souls_around());
        for id in &awake {
            let (Some(brain), Ok(object)) = (self.monsters.get_mut(id), self.live.get(*id)) else {
                continue;
            };
            brain.knows_only(|who| others.iter().any(|other| other.who == who));
            if self.sense_turn == Some(*id) {
                brain.refresh_senses(object.position, &prey, self.world.monster_walls());
                brain.forgets_rivals();
                let me = afar::Who { unit, id: *id };
                for other in others.iter().filter(|other| other.who != me && other.reachable) {
                    brain.senses_rival(object.position, other.who, other.kind, other.dead, &other.prey);
                }
            }
            brain.feels_in_water(object.position, &prey);
            brain.beholds(prey.position);
            brain.picks_enemy();
        }
        self.sense_turn = self.sense_turns.next(&awake);
        // A body that lay drowned gets up when the water has gone.
        let surface = self.world.level.water;
        let dried = |id: &&LiveId| self.monsters.get(id).zip(self.live.get(**id).ok()).is_some_and(|(brain, object)| brain.dries(object.position[UP], surface));
        for body in awake.iter().filter(dried).copied().collect::<Vec<_>>() {
            self.wake_body(body);
        }
        if !self.frozen {
            self.move_lurkers(&awake, &prey);
        }
        self.gather_flocks(&awake);
        if !self.frozen {
            self.plan_paths(&awake, &prey, &others);
        }
        self.gather_brood();
        self.ready_arms();
        let gates = self.gates_of_melchiah();
        let sword = self.sword_of_kain().map(|(sword, ..)| sword);
        let (mut stuns, mut holds, mut drains, mut shakes, mut bursts) = (0, 0, 0, false, false);
        let (mut burned, mut jolts) = (None, Vec::new());
        let (mut calls, mut dens, mut hits, mut heard) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let stood: Vec<_> = awake.iter().filter_map(|id| Some((*id, self.live.get(*id).ok()?.position))).collect();
        let shoal: Vec<_> = stood.iter().filter(|(id, _)| self.monsters.get(id).is_some_and(|brain| brain.setup.model_flags == SWIMMER)).copied().collect();
        for (id, brain) in &mut self.monsters {
            let Ok(object) = self.live.get(*id) else { continue };
            let foe = brain.rival().and_then(|who| others.iter().find(|other| other.who == who));
            let free = self.cast.free(*id);
            if !(free && self.frozen) {
                brain.turns_head(object.position, foe.map_or(prey.position, |foe| foe.prey.position), free, self.tick_index);
            }
        }
        for id in &awake {
            let (Some(brain), Ok(object)) = (self.monsters.get_mut(id), self.live.get_mut(*id)) else {
                continue;
            };
            if self.tick_index.is_multiple_of(2) {
                brain.minds_its_kind(*id, object.position, &shoal);
            }
            if self.goodwill < 0 {
                brain.turns_on_him();
            }
            // Its enemy can be another monster.
            let me = afar::Who { unit, id: *id };
            let foe = brain.rival().and_then(|who| others.iter().find(|other| other.who == who));
            let hunts = foe.map_or(prey, |foe| foe.prey);
            brain.is_called(me);
            let was = if brain.is_rooted() { Vec::new() } else { brain.body(object.position) };
            brain.suck(mouth);
            brain.sees_water(self.world.level.water);
            brain.knows_ground(Soil { sun, water: self.world.level.water, near: self.ways_beyond.clone(), spectral });
            if let Some(middle) = brain.is_in_water(object.position, self.world.level.water.filter(|_| !spectral), light, self.day.phase() == Phase::Day) {
                // It swam about its middle, so its feet may be under the floor behind a doorway.
                let [x, y, z] = object.position;
                let floor = |mesh: &CollisionMesh| mesh.ground_height(x, y, z + middle);
                let floor = floor(self.world.monster_walls()).or_else(|| floor(&self.grounds.get(id)?.mesh));
                object.position[UP] = floor.map_or(z, |floor| floor.max(z));
            }
            brain.sees_realm(&self.realm, self.guest.is_none());
            brain.is_home(self.guest.is_none());
            brain.hears_where(if let Some(foe) = foe { i16::try_from(foe.unit()).ok() } else if self.guest.is_some() { self.guest_view.and_then(|view| view.unit) } else { zone });
            if brain.digs() {
                Self::feels_ground(&self.world, brain, object.position, &hunts);
            }
            let act = if brain.duty() {
                MonsterAct { step: brain.run_duty(object.position, &hunts), ..MonsterAct::default() }
            } else {
                let bars = self.world.bars.as_ref().filter(|_| brain.is_ghost().is_some());
                brain.think(object.position, &hunts, zone, bars.map_or(self.world.monster_walls(), |[_, rest]| rest))
            };
            if let Some(place) = act.place {
                object.position = place;
                // The place is where Raziel is.
                let unit = self.guest_view.and_then(|view| view.unit).filter(|_| !brain.is_dumah());
                for (id, unit) in [Some(*id), sword].into_iter().flatten().zip(std::iter::repeat(unit)) {
                    unit.into_iter().for_each(|unit| self.cast.obey(id, CastOrder::Visit(unit)));
                }
            }
            if let Some(to) = act.swims {
                if brain.goes_anywhere()
                    && let Some(passing) = Self::walks_out(&self.world.doorways, *id, object.position, to, brain.setup.moves.as_ref().map_or(0, |moves| moves.pelvis))
                {
                    self.passing.push(passing);
                } else {
                    object.position = to;
                }
            }
            wounds.extend(brain.take_flow(*id));
            let stops = if brain.is_dumah() { &mut stuns } else { &mut holds };
            *stops = act.holds.unwrap_or(0).max(*stops);
            let spheres = brain.setup.moves.as_ref().map(|moves| Body::of(&moves.body));
            let body = spheres.flatten().unwrap_or_default();
            let bars = self.world.bars.as_ref().filter(|_| brain.is_ghost().is_some());
            if let Some([bars, _]) = bars {
                lair::feels_bars(brain, &gates, bars, &was, object.position, act.step, body);
            }
            let posed = !was.is_empty() && brain.is_solid();
            let wanted = [object.position[0] + act.step[0], object.position[1] + act.step[1], object.position[UP]];
            // A wall in the sun burns it too.
            let brushed = if act.step == [0; 2] || was.is_empty() { Vec::new() } else { self.world.monster_walls().met_flags(&was, &brain.body(wanted), TerrainGroup::HARMS) };
            if brain.swims() || act.swims.is_some() {
                // It has gone where it goes.
            } else if act.step != [0; 2] || posed && !brain.duty() && act.place.is_none() {
                let ghost = brain.is_ghost() == Some(true);
                let walls = bars.filter(|_| ghost).map_or(self.world.monster_walls(), |[_, rest]| rest);
                // A scene takes it through things, and so does being a ghost.
                let things = if brain.duty() || ghost { Vec::new() } else { carries::things_near(self.solids.iter(), |thing| self.cast.away(thing), object.position) };
                let around = Around { beyond: self.grounds.get(id).map(|ground| &ground.mesh), things: &things };
                let mut to = if posed {
                    body_step(walls, around, brain, &was, object.position, act.step)
                } else {
                    monster_step(walls, around, object.position, act.step, body)
                };
                if bars.is_some() && !ghost && lair::blocked(&gates, object.position, to, body) {
                    to = object.position;
                }
                // It does not walk onto ground that hurts it, unless something
                // makes it.
                let led = brain.duty() || brain.state() == crate::engine::monster_hurt::REELING;
                let pelvis = brain.setup.moves.as_ref().map_or(0, |moves| moves.pelvis);
                if brain.goes_anywhere()
                    && let Some(passing) = Self::walks_out(&self.world.doorways, *id, object.position, to, pelvis)
                {
                    self.passing.push(passing);
                } else if !brain.duty() && let Some(edge) = Self::over_edge(&self.world, around, brain, object.position, act.step, body) {
                    let angle = brain.facing() - 0x400;
                    let speed = brain.steps_off();
                    object.position = edge;
                    self.flights.insert(*id, Flight::hop(angle, speed));
                } else if led || !ground_exposures(self.world.monster_walls(), sun, to, ON_FEET).any(|what| brain.fears(what) != 0) {
                    object.position = to;
                }
            }
            object.position = act.put.unwrap_or(object.position);
            if act.rises != 0 {
                object.position[UP] = over_floor(self.world.monster_walls(), Around { beyond: self.grounds.get(id).map(|ground| &ground.mesh), things: &[] }, [object.position[0], object.position[1], object.position[UP] + act.rises]);
            }
            if let Some(soul) = brain.rival().filter(|_| act.eats) {
                let sucker = Sucker { soul: soul.id, monster: me, at: object.position, waist: brain.waist(object.position), body: brain.body(object.position) };
                hits.push(Hit::new(soul, me, Harm::Sucks(sucker)));
            }
            // `MON_CheckEnvironment`: its bone 1 at or under the surface is in
            // the water (`vampire-deaths.md`).
            let dry = brain.setup.model_flags & AQUATIC != 0 || brain.is_rahab();
            let wet = !dry && water.is_some_and(|water| brain.hip(object.position[UP]) <= water);
            // Out of the water the ground under it counts, if nobody holds it.
            let depth = if brain.flying() { FLYING_OVER } else { ON_FEET };
            let ground = (!dry && !wet && !brain.held()).then(|| ground_exposures(self.world.monster_walls(), sun, object.position, depth));
            let near = hazards.iter().flat_map(|(hazard, at)| hazard.reaches([0, 1, 2].map(|axis| at[axis] - object.position[axis])));
            let near = near.filter(|&what| !wet || what != Exposure::Fire);
            let hidden = brain.lurk.is_hidden();
            for what in wet.then_some(Exposure::Water).into_iter().chain(ground.into_iter().flatten()).chain(brushed.into_iter().flat_map(|flags| Exposure::of_ground(flags, sun))).chain(near).filter(|_| !hidden) {
                if brain.exposed(what) {
                    wounds.extend(brain.own_wound(*id, WORLD_DROPS));
                }
            }
            let pelvis_there = foe.map_or(self.player_moves.pelvis, |foe| foe.pelvis);
            shots.extend(act.shot.map(|shot| (*id, Shot { at: [shot.at[0], shot.at[1], shot.at[UP] + pelvis_there], ..shot }, object.position)));
            draws.extend(act.draws.then_some(*id));
            drains += act.drains.filter(|_| foe.is_none()).unwrap_or(0);
            shakes |= act.shakes;
            bursts |= brain.takes_burst();
            dens.extend(brain.lurk.takes_break());
            if brain.killed_by_him() {
                self.goodwill = arms::goodwill(self.goodwill, brain.is_human());
            }
            calls.extend(brain.takes_call().map(|kinds| (*id, afar::Call { kinds, foe: brain.rival() })));
            burned = burned.or(act.burns_him);
            jolts.extend(brain.takes_jolt());
            heard.extend(brain.takes_heard().map(|what| (what, object.position)));
            screams.extend(brain.takes_scream(object.position));
            screams.extend(brain.takes_gulp(object.position));
            draughts.extend(act.gives);
            if brain.takes_cry() {
                cries.push(object.position);
            }
            // Flames reach its enemy when they are as high as its bone 1.
            let scorches = act.scorches.filter(|(height, _)| (height - hunts.position[UP] - pelvis_there).abs() < crate::engine::flame_thrower::LEVEL);
            // What it strikes with stops at the first body, whoever that is.
            let from = object.position;
            let harm = |damage, [push_distance, push_frames]: [i64; 2]| Harm::Blow(Blow { from, damage, push_distance, push_frames, fire: false });
            let mut on_him = act.damage.or(scorches.map(|(_, damage)| damage));
            let mut struck = None;
            if let Some(foe) = foe {
                if on_him.take().is_some() && scorches.is_some() {
                    hits.push(Hit::new(foe.who, me, Harm::Flames));
                }
                if let Some(damage) = act.damage {
                    struck = Some(foe);
                    hits.push(Hit::new(foe.who, me, harm(damage, brain.push())));
                }
            }
            if let Some(swipe) = brain.swipe(from).filter(|_| act.damage.is_none()) {
                let meets_him = foe.is_some() && prey.body.is_some_and(|body| meet(&swipe.edges, &body));
                let other = others.iter().find(|other| other.who != me && other.reachable && !other.dead && meet(&swipe.edges, &other.body));
                if meets_him {
                    on_him = Some(swipe.damage);
                } else if let Some(other) = other {
                    struck = Some(other);
                    hits.push(Hit::new(other.who, me, harm(swipe.damage, swipe.push)));
                }
                if meets_him || other.is_some() {
                    brain.lands();
                }
            }
            if let Some((bone, other)) = brain.striking_bone().zip(struck) {
                wounds.push(Wound { by: *id, bone, still: false, flow: Flow::Drops(PLAYER_DROPS), blood: other.blood, on: None, burns: false });
            }
            if let Some(damage) = on_him {
                let bone = brain.striking_bone();
                wounds.extend(bone.map(|bone| Wound { by: *id, bone, still: false, flow: Flow::Drops(PLAYER_DROPS), blood: Blood::Blue, on: None, burns: false }));
                blow = blow.or(Some((damage, object.position)));
            }
            if let Some(juice) = brain.soul() {
                let mut soul = Soul::born(brain.waist(object.position), juice);
                soul.body = Some(*id);
                // A corpse's soul has long been in the spectral realm.
                soul.spectral = brain.corpse();
                births.push(soul);
            }
            if brain.swallowed() {
                eaten.push((brain.juice(), object.position));
            }
            if let Some((second, over)) = brain.takes_maggot() {
                left.push(([object.position[0], object.position[1], object.position[UP] + over], second, brain.setup.spectral));
            }
            if brain.breaks() {
                broken.push((*id, brain.setup.moves.as_ref().and_then(|moves| moves.splinters).unwrap_or(Splinters::PLAIN)));
            } else if brain.gone() || brain.swallowed() {
                self.goodwill = self.goodwill.saturating_add(brain.is_human().into());
                self.despawn_queue.push(*id);
                self.despawn_queue.extend(sword.filter(|_| brain.has_left()));
            }
        }
        self.carry_calls(&calls, &awake, &prey, &others);
        for hit in hits {
            self.hurts(hit);
        }
        self.part_bodies(&stood);
        self.part_from_player(&stood, &prey);
        if self.guest.is_some() {
            self.guest_holds = self.guest_holds.max(holds);
            self.guest_stuns = self.guest_stuns.max(stuns);
        } else {
            self.hold_him(holds);
            self.stun_him(stuns);
        }
        self.burn_him(burned);
        jolts.into_iter().for_each(|jolt| self.shake_pad(jolt));
        self.drain_him(drains);
        for den in dens {
            self.ends_in_pieces(den);
        }
        if bursts {
            self.shake_pad(Shock::BURST);
        }
        if shakes {
            let (frames, percent) = crate::engine::glyphs::STONE_SHAKE;
            self.obey_scene(PlayerOrder::Shake(frames, percent));
            self.hum = Some(hum::Start::Stamp);
        }
        for id in draws {
            self.draw_knife(id);
        }
        for (id, shot, feet) in shots {
            // It flies at the middle of its enemy.
            let at = shot.at;
            self.bolts_thrown += 1;
            let number = self.bolts_thrown;
            let by = Some(afar::Who { unit, id });
            let hostile = |kind| Bolt { by, ..Bolt::hostile(shot.from, at, shot.speed, number, kind) };
            let bolt = match shot.what {
                Flies::Bolt(kind) => hostile(kind),
                Flies::Arrow => Bolt { thing: Some(Thing::Arrow), ..hostile(None) },
                Flies::Knife => {
                    let Some((knife, held)) = self.throw_knife(id) else { continue };
                    let bolt = Bolt { by, ..Bolt::hostile(held.position, at, shot.speed, number, None) };
                    let radius = knife.edges.iter().map(|edge| edge.radius).max().unwrap_or(0);
                    Bolt { thing: Some(Thing::Knife(radius, held.rotation)), foe: Some(knife.damage), ..bolt }
                }
            };
            // With a wall between it and its knife that one is lost. What is new in its
            // hand is not asked about.
            let held = matches!(shot.what, Flies::Knife);
            if !held || self.world.collision.line_face([feet[0], feet[1], bolt.at[UP]], bolt.at).is_none() {
                self.bolts.push(bolt);
            }
        }
        self.cue(cries.into_iter().map(Cue::wails));
        self.cue(screams);
        for draught in draughts {
            self.shake_pad(Shock::sip(draught.shakes));
            self.player_health.devour(self.realm.player_plane(), draught.juice);
        }
        self.cue(heard.into_iter().flat_map(|(what, at)| Cue::of_kain(what, at)));
        for (id, splinters) in broken {
            self.break_up(id, splinters);
        }
        for wound in wounds {
            self.wound(Some(wound));
        }
        for soul in births {
            self.queue_spawn_soul(soul);
        }
        for (juice, at) in eaten {
            self.cue([Cue::swallowed(at)]);
            self.gulp(juice);
        }
        for (at, second, spectral) in left {
            self.leave_maggot(at, second, spectral);
        }
        if let Some((damage, from)) = blow {
            self.blow_lands(damage, from);
        }
        self.plan_net(&prey);
        self.tick_brood();
        self.tick_wave();
        self.tick_flights();
        self.tick_missiles();
        self.douse_torches();
        self.tick_torches();
        self.tick_souls();
        self.tick_maggots();
    }

    /// `0x1000003`: the monster leaves his hand along `angle`.
    fn throw_monster(&mut self, id: LiveId, angle: i64, [across, up]: [i64; 2]) {
        let markers = self.impalers();
        let Some(brain) = self.monsters.get_mut(&id) else { return };
        // The aim starts from where he held it.
        let sphere = self.live.get(id).ok().and_then(|object| brain.widest_sphere(object.position));
        brain.throw();
        // It turns back toward him (a monster looks along -y).
        brain.face(angle + 0x400 + 0x800);
        // A vampire is first aimed at a marker in reach, and then at what burns
        // or drowns, whether it fears it or not.
        let spikes = brain.setup.moves.as_ref().and_then(|moves| moves.variants.get(brain.setup.variant_index)).map(|variant| variant.spikes);
        if let (Some((from, _)), Some(spikes)) = (sphere.filter(|_| brain.setup.model_flags & 8 == 0), spikes) {
            let throw = (angle + 0x400) & 0xfff;
            if let Some((_, facing, flight)) = markers.iter().find_map(|(_, marker)| crate::engine::grip::aim(&spikes, from, throw, marker)) {
                brain.face(facing);
                self.flights.insert(id, flight);
                return;
            }
            let places = self.hazards.keys().filter_map(|&hazard| Some(self.live.get(hazard).ok()?.position));
            if let Some(flight) = places.into_iter().find_map(|place| crate::engine::grip::aim_at(&spikes, from, throw, place)) {
                self.flights.insert(id, flight);
                return;
            }
        }
        self.flights.insert(id, Flight::along(angle, across, up));
    }

    /// The unit's impaling markers that hold no body: `marker` records with
    /// the flag `0x8000`.
    fn impalers(&self) -> Vec<(usize, crate::engine::grip::Impaler)> {
        let placed = &self.world.placed;
        placed
            .by_name("marker")
            .iter()
            .filter(|slot| !self.impaled.values().any(|used| used == *slot))
            .filter_map(|&slot| placed.record(slot).filter(|record| record.flags & 0x8000 != 0).map(|record| (slot, record)))
            .map(|(slot, record)| (slot, crate::engine::grip::Impaler { position: record.position.map(i32::from), rotation: record.rotation }))
            .collect()
    }

    /// A flying body that lands or hits a wall by a free marker is impaled on
    /// it: its bone 3 goes to the marker's point, turned as the marker is.
    fn impale_on_marker(&mut self, id: LiveId) -> bool {
        let markers = self.impalers();
        let (Some(brain), Ok(object)) = (self.monsters.get_mut(&id), self.live.get_mut(id)) else { return false };
        let Some((sphere, radius)) = brain.widest_sphere(object.position) else { return false };
        let near = |marker: &crate::engine::grip::Impaler| {
            crate::engine::grip::about([0, 1, 2].map(|axis| marker.position[axis] - sphere[axis])) < crate::engine::grip::IMPALE_RADII * radius
        };
        let Some((slot, marker)) = markers.into_iter().find(|(_, marker)| near(marker)) else { return false };
        let facing = i64::from(marker.rotation[2]);
        // The point goes in before it turns.
        let held = brain.spine([0; 3]);
        object.position = [0, 1, 2].map(|axis| marker.position[axis] - held[axis]);
        brain.face(facing);
        let tilt = i64::from(marker.rotation[0]) & 0xfff;
        brain.impale(tilt.min(0x1000 - tilt) < 0x2AA);
        let wound = brain.own_wound(id, MARKER_DROPS);
        self.flights.remove(&id);
        self.impaled.insert(id, slot);
        self.wound(wound);
        true
    }

    /// Where its step takes it if the floor ends there and it goes down.
    fn over_edge(world: &World, around: Around<'_>, brain: &MonsterBrain, from: [i32; 3], step: [i32; 2], body: Body) -> Option<[i32; 3]> {
        if step == [0; 2] || !brain.goes_anywhere() || brain.flies() {
            return None;
        }
        let walls = world.monster_walls();
        let to = [from[0] + step[0], from[1] + step[1], from[UP]];
        let ends = footed(walls, around, from, to).is_none() && walls.sweep(from, [step[0], step[1], 0], body) == to;
        // Its unit ends with a doorway, which is not an edge.
        let up = brain.setup.moves.as_ref().map_or(0, |moves| moves.pelvis);
        let leaves = |door: &Doorway| door.crossed([from[0], from[1], from[UP] + up], [to[0], to[1], to[UP] + up]);
        (ends && brain.goes_down_to(walls, to) && !world.doorways.iter().any(leaves)).then_some(to)
    }

    /// Thrown monsters fly: a wall stops them and they drop, the floor
    /// lands them.
    fn tick_flights(&mut self) {
        // One of the other plane, or that a scene holds, waits.
        let spectral = self.realm.player_plane() == crate::engine::realm::Plane::Spectral;
        let waits = |id: LiveId, brain: &MonsterBrain| brain.previous() == NO_STATE && (brain.setup.spectral != spectral || self.frozen || !self.cast.free(id));
        for (&id, _) in self.monsters.iter().filter(|(id, brain)| brain.falls() && !waits(**id, brain)) {
            self.flights.entry(id).or_insert_with(Flight::dropped);
        }
        for (&id, brain) in &mut self.monsters {
            if let Some(speed) = brain.cling.takes_launch() {
                self.flights.insert(id, Flight::leap(speed));
            }
            if let Some(speed) = brain.vault.takes_launch() {
                self.flights.insert(id, Flight::vault(speed));
            }
            if brain.lurk.takes_drift() {
                self.flights.insert(id, Flight::drifts(brain.facing() - 0x400, crate::engine::monster_lurk::DRIFT));
            }
        }
        let hangs = |id: LiveId, brain: &MonsterBrain| self.live.get(id).is_ok_and(|body| self.footing(body.position, &brain.setup) == Footing::Air && !self.lies_beyond(id, body.position));
        let limp = self.monsters.iter().filter(|(id, brain)| brain.limp() && !waits(**id, brain) && !self.flights.contains_key(id));
        let limp: Vec<LiveId> = limp.filter(|(id, brain)| hangs(**id, brain)).map(|(id, _)| *id).collect();
        self.flights.extend(limp.into_iter().map(|id| (id, Flight::dropped())));
        // One that drowns in his hands goes down too.
        for (&id, _) in self.monsters.iter().filter(|(_, brain)| brain.sinks_drowned() && brain.entry_pending()) {
            self.flights.entry(id).or_insert_with(Flight::dropped);
        }
        let ids: Vec<LiveId> = self.flights.keys().copied().collect();
        let (sun, water) = (self.sun(), self.world.level.water.filter(|_| !spectral));
        for id in ids {
            let (Some(brain), Ok(object), Some(flight)) = (self.monsters.get_mut(&id), self.live.get_mut(id), self.flights.get_mut(&id)) else {
                self.flights.remove(&id);
                continue;
            };
            let limp = brain.limp() || brain.sinks_drowned();
            if !limp && !brain.flying() && !brain.entry_pending() && !flight.leaps || flight.leaps && brain.swims() {
                self.flights.remove(&id);
                continue;
            }
            let from = object.position;
            let dry = brain.setup.model_flags & AQUATIC != 0 || brain.is_rahab();
            flight.wades(!dry && water.is_some_and(|water| brain.hip(from[UP]) <= water));
            let travel = flight.step();
            let across = [travel[0], travel[1], 0];
            let body = brain.setup.moves.as_ref().and_then(|moves| Body::of(&moves.body)).unwrap_or_default();
            let walls = self.world.monster_walls();
            let around = self.grounds.get(&id);
            let wanted = [0, 1, 2].map(|axis| from[axis] + travel[axis]);
            let posed = brain.body(from);
            let hits = |walls: &CollisionMesh| walls.bumped(&posed, &brain.body(wanted)).filter(|bump| bump.by[..2] != [0; 2]);
            let things = carries::things_near(self.solids.iter(), |thing| self.cast.away(thing), from);
            let bump = hits(walls).or_else(|| hits(&around?.mesh)).or_else(|| things.iter().find_map(|thing| hits(thing)));
            let mut to = match bump {
                Some(bump) => [wanted[0] + bump.by[0], wanted[1] + bump.by[1], from[2]],
                None if posed.is_empty() => walls.sweep(from, across, body),
                None => [wanted[0], wanted[1], from[2]],
            };
            // Through a doorway it goes on in the unit behind it, unless that is not there.
            let pelvis = brain.setup.moves.as_ref().map_or(0, |moves| moves.pelvis);
            let through = [to[0], to[1], from[UP] + travel[UP]];
            let out = if brain.goes_anywhere() { Self::walks_out(&self.world.doorways, id, from, through, pelvis) } else { None };
            if out.as_ref().is_some_and(|out| !around.is_some_and(|around| around.open.contains(&out.door.number))) {
                to = from;
            } else if let Some(out) = out {
                self.passing.push(out);
                continue;
            }
            let blocked = (to[0] - wanted[0]).abs() + (to[1] - wanted[1]).abs() > 1;
            let mut wound = None;
            if let Some(place) = bump.and_then(|bump| brain.catches(walls, to, bump.normal)) {
                // It holds on there.
                self.flights.remove(&id);
                object.position = place;
                continue;
            }
            if blocked {
                if brain.hit_wall() {
                    // Its back is to the wall.
                    if let Some(Bump { normal: [x, y, _], .. }) = bump {
                        brain.face((y.atan2(x) / std::f64::consts::TAU * 4096.0).round() as i64 + 0x400);
                    }
                    wound = brain.own_wound(id, 0);
                }
                // The face it hits may burn it.
                if let Some((centre, radius)) = brain.widest_sphere(from) {
                    let length = f64::from(travel[0]).hypot(f64::from(travel[1])).max(1.0);
                    let past = (length + 2.0 * f64::from(radius)) / length;
                    let end = [0, 1, 2].map(|axis| centre[axis] + (f64::from(across[axis]) * past) as i32);
                    for what in walls.line_flags(centre, end).filter(|flags| flags & TerrainGroup::HARMS != 0).flat_map(|flags| Exposure::of_ground(flags, sun)) {
                        if brain.exposed(what) {
                            wound = brain.own_wound(id, WORLD_DROPS);
                        }
                    }
                }
                flight.stop();
            }
            // It stays at the wall until the clip of the blow ends.
            let stays = brain.state() == crate::engine::monster_hurt::IMPACT;
            if stays {
                self.flights.remove(&id);
                object.position = to;
                self.wound(wound);
                self.impale_on_marker(id);
                continue;
            }
            to[UP] = from[UP] + travel[UP];
            let ground = if walls.has_ground() {
                let under = |mesh: &CollisionMesh| mesh.ground_height(to[0], to[1], from[UP].max(to[UP]) + MONSTER_STEP_HEIGHT);
                let level = under(walls).or_else(|| under(&around?.mesh));
                level.into_iter().chain(things.iter().filter_map(|thing| under(thing))).max()
            } else {
                None
            };
            let landed = ground.is_some_and(|ground| flight.lands(to[UP] - ground, travel));
            if landed {
                to[UP] = ground.unwrap_or(to[UP]);
                if !limp && brain.flying() {
                    brain.land(flight.fall());
                }
                self.flights.remove(&id);
            }
            object.position = to;
            // What it was killed with goes down with it.
            for (staff, _) in self.skewers.iter().filter(|(_, body)| limp && **body == id) {
                if let Ok(staff) = self.live.get_mut(*staff) {
                    staff.position[UP] += to[UP] - from[UP];
                }
            }
            self.wound(wound);
            // The wall or the ground by a marker: it is impaled instead.
            if !limp && (blocked || landed) {
                self.impale_on_marker(id);
            }
        }
    }

    /// The floor of another unit is right under it, or a thing that it lies on.
    fn lies_beyond(&self, id: LiveId, at: [i32; 3]) -> bool {
        let floor = |mesh: &CollisionMesh| mesh.ground_height(at[0], at[1], at[UP] + GROUND_PROBE_DEPTH);
        let things = carries::things_near(self.solids.iter(), |thing| self.cast.away(thing), at);
        self.grounds.get(&id).map(|ground| &ground.mesh).into_iter().chain(things).filter_map(floor).any(|floor| (at[UP] - floor).abs() <= GROUND_PROBE_DEPTH)
    }

    /// The grab state: the attack button by a stunned monster in front of
    /// him takes it; then he holds it, turns with the stick, and the button
    /// again throws it. Returns whether he is in it.
    fn tick_grip(&mut self) -> bool {
        use crate::engine::grip::{Stage, HELD_AHEAD, THROW_POWER};
        let moves = Arc::clone(&self.player_moves);
        let (Some(grips), Some(feet)) = (moves.grips.as_ref(), self.player_position()) else { return false };
        let facing = self.player_facing.unwrap_or(1024);
        let pressed = self.current_input.is_pressed(InputButton::Action);
        if let Some(mut grip) = self.player_grip.take() {
            let held = self.monsters.get(&grip.monster).is_some_and(|brain| brain.held());
            if !held {
                self.lets_go(grip.monster, feet);
                return false;
            }
            let [right, forward] = self.current_input.stick();
            if right != 0 || forward != 0 {
                if let Some(angle) = self.aim([right, forward]) {
                    self.player_facing = Some(angle);
                }
            }
            let facing = self.player_facing.unwrap_or(facing);
            grip.tick(grips);
            if grip.stage == Stage::Hold && pressed {
                self.throw_monster(grip.monster, facing, [THROW_POWER, crate::engine::grip::THROW_LIFT]);
                self.lets_go(grip.monster, feet);
                return true;
            }
            // It hangs from his hand by its bone 3.
            let point = self.monsters.get(&grip.monster).and_then(|brain| brain.hung_by()).map(|at| at.map(|axis| -axis));
            let hand = point.and_then(|point| grips.held_at(grip.stage == Stage::Hold, point, grip.play.time()));
            let place = hand.map_or_else(
                || {
                    let [x, y] = step_ahead(feet, facing, HELD_AHEAD);
                    [x, y, feet[UP]]
                },
                |hand| crate::engine::weapons::in_hand(feet, facing, hand),
            );
            if let Ok(object) = self.live.get_mut(grip.monster) {
                object.position = place;
            }
            if let Some(brain) = self.monsters.get_mut(&grip.monster) {
                brain.face(facing + 0x400 + 0x800);
            }
            self.player_grip = Some(grip);
            return true;
        }
        let free = self.player_grounded
            && self.player_jump.is_none()
            && self.player_swing.is_none()
            && self.player_use.is_none()
            && self.player_hold.is_none();
        // Only with empty hands, and the Soul Reaver is something in them.
        if !free || !pressed || self.player_held.is_some() || self.blade().is_some() {
            return false;
        }
        let Some(who) = self.monster_to_grab(feet) else { return false };
        self.takes_hold(who, Deed::Grab)
    }

    /// He takes hold of a monster of his unit.
    fn does(&mut self, id: LiveId, deed: Deed) -> bool {
        let moves = Arc::clone(&self.player_moves);
        let (Some(feet), Ok(at)) = (self.player_position(), self.live.get(id).map(|object| object.position)) else { return false };
        let toward = (perception::facing_toward(feet, at) - 0x400) & 0xfff;
        let Some(brain) = self.monsters.get_mut(&id) else { return false };
        match deed {
            Deed::Grab => {
                let Some(grips) = moves.grips.as_ref() else { return false };
                brain.grab(self.player_facing.unwrap_or(1024) + 0x400 + 0x800);
                self.player_grip = Some(Grip::start(grips, id, self.climb_plays + 1));
            }
            Deed::Finish(means) => {
                let Some(gait) = moves.finishes(means) else { return false };
                if means == Means::Reaver {
                    brain.quail();
                }
                let end = self.beside(feet, at, toward, means.apart());
                self.player_facing = Some(toward);
                self.player_stab = Some(Stab::start(gait, id, [feet, end], means, self.climb_plays + 1));
            }
            Deed::TooSoon(means) => {
                let Some(gait) = moves.misses(means) else { return false };
                brain.dodge(perception::facing_toward(at, feet));
                // Only with the Soul Reaver he goes to it.
                let mut end = feet;
                if means == Means::Reaver {
                    end = self.beside(feet, at, toward, means.apart());
                    self.player_facing = Some(toward);
                }
                self.player_stab = Some(Stab::start(gait, id, [feet, end], means, self.climb_plays + 1).failing());
            }
            Deed::Sip => {
                let Some(devours) = moves.devours.as_ref() else { return false };
                brain.is_sipped();
                let gives = brain.sipped().then_some(id);
                let end = self.beside(feet, at, toward, crate::engine::monster_sip::APART);
                let Some(him) = self.player.and_then(|player| self.live.get_mut(player).ok()) else { return false };
                him.position = end;
                (self.player_facing, self.player_sips) = (Some(toward), gives);
                self.player_devour = Some(Devour::start(devours, true, self.climb_plays + 1));
            }
        }
        self.player_crouching = false;
        self.climb_plays += 1;
        true
    }

    /// The stunned monster in front of him that he can take.
    fn monster_to_grab(&self, feet: [i32; 3]) -> Option<afar::Who> {
        use crate::engine::grip::{ARC, HEIGHT, REACH};
        let facing = self.player_facing.unwrap_or(1024);
        self.in_touch().filter(|(.., open)| open.grab).find_map(|(who, at, _)| {
            let gap = [0, 1].map(|axis| i64::from(at[axis] - feet[axis]));
            let distance = crate::engine::player_health::approx_distance(gap[0], gap[1]);
            let toward = crate::engine::perception::facing_toward(feet, at) - 0x400;
            let off = crate::engine::player_physics::angle_diff(facing, toward).abs();
            (distance < REACH && i64::from(at[UP] - feet[UP]).abs() < HEIGHT && off < ARC).then_some(who)
        })
    }

    /// The nearest weapon on the floor that he can pick up.
    fn weapon_in_reach(&self, feet: [i32; 3]) -> Option<(i64, LiveId, u8)> {
        use crate::engine::weapons::{Missile, ABOVE, BELOW, REACH};
        self
            .weapons
            .iter()
            .filter(|(id, weapon)| self.reaches_things() && weapon.liftable() && self.missiles.get(id).is_none_or(Missile::is_down) && !self.egg_is_shut_off(**id))
            .filter_map(|(&id, weapon)| {
                let at = self.live.get(id).ok()?.position;
                if self.skewers.get(&id).is_some_and(|body| !self.lies_dead(*body)) {
                    return None;
                }
                let gap = [0, 1].map(|axis| i64::from(at[axis] - feet[axis]));
                let distance = crate::engine::player_health::approx_distance(gap[0], gap[1]);
                let rise = at[UP] - feet[UP];
                (distance < REACH && (BELOW..ABOVE).contains(&rise)).then_some((distance, id, weapon.class))
            })
            .min()
    }

    /// The vampire that the weapon in his hand could finish, how far it is,
    /// where, and which way.
    fn monster_to_stab(&self, feet: [i32; 3], means: Means) -> Option<afar::Who> {
        self.monster_ahead(feet, |open| open.to(means)).map(|(who, _)| who)
    }

    /// The nearest one in his reach that `fits`: how far, where, and the way to it.
    fn monster_ahead(&self, feet: [i32; 3], fits: impl Fn(Open) -> bool) -> Option<(afar::Who, Open)> {
        use crate::engine::weapons::{STAB_ABOVE, STAB_BELOW, STAB_REACH};
        let facing = self.player_facing.unwrap_or(1024);
        let near = self.in_touch().filter(|(.., open)| fits(*open)).filter_map(|(who, at, open)| {
            let distance = crate::engine::player_health::approx_distance(i64::from(at[0] - feet[0]), i64::from(at[1] - feet[1]));
            let toward = perception::facing_toward(feet, at) - 0x400;
            let off = crate::engine::player_physics::angle_diff(facing, toward).abs();
            let level = (STAB_BELOW..STAB_ABOVE).contains(&(at[UP] - feet[UP]));
            (distance < STAB_REACH && level && off < crate::engine::grip::ARC).then_some((distance, who, open))
        });
        near.min_by_key(|(distance, who, _)| (*distance, *who)).map(|(_, who, open)| (who, open))
    }

    /// The nearest door or switch that he can work from `at`.
    fn switch_in_reach(&self, at: [i32; 3]) -> Option<(i64, LiveId)> {
        let facing = (self.player_facing.unwrap_or(1024) + 0x400) & 0xfff;
        let near = |(&id, switch): (&LiveId, &Switch)| {
            let object = self.live.get(id).ok()?;
            Some((switch.within_reach(object.position, at, facing)?, id))
        };
        self.switches.iter().filter(|_| self.reaches_things()).filter_map(near).min()
    }

    /// His weapon (`docs/notes/weapons.md`): the action button picks up a
    /// liftable one lying near his feet, or crouched lays the held one down
    /// ([`Self::tick_put_down`]), and the held one stays in his hand. `true` when the action
    /// press of this tick went to a pick-up.
    fn tick_lift(&mut self) -> bool {
        use crate::engine::weapons::{Hands, Lift};
        let moves = Arc::clone(&self.player_moves);
        let Some(feet) = self.player_position() else { return false };
        let mut taken = false;
        // Whatever takes him out of the crouch leaves the weapon in his hand.
        self.player_lift = self.player_lift.take().filter(|lift| lift.hands != Hands::Lay || self.player_crouching);
        if let Some(mut lift) = self.player_lift.take() {
            if !lift.tick() {
                self.player_lift = Some(lift);
            } else if lift.hands != Hands::Take {
                let class = self.held_weapon().map_or(0, |weapon| weapon.class);
                self.drop_weapon(moves.opens(lift.hands, class));
            }
        } else if self.player_held.is_none()
            && self.player_grounded
            && self.player_jump.is_none()
            && self.player_swing.is_none()
            && !self.player_crouching
            && self.realm.player_plane() == crate::engine::realm::Plane::Material
            && self.current_input.is_pressed(InputButton::Action)
        {
            if let Some((_, id, class)) = self.weapon_in_reach(feet) {
                self.climb_plays += 1;
                self.player_lift = Lift::start(&moves, class, Hands::Take, self.climb_plays);
                self.player_held = Some(id);
                self.missiles.remove(&id);
                self.pull_out(id);
                (taken, self.grasped) = (true, true);
            }
        }
        self.carry_weapon();
        taken
    }

    /// What he plays going down to the crouch with what he has in his hand.
    fn sinking(&self) -> Option<&crate::player_moves::Gait> {
        let class = self.held_weapon().map_or(0, |weapon| usize::from(weapon.class).min(4));
        self.player_moves.sinks.get(class)?.as_ref()
    }

    /// He goes down to the crouch. From a crouched walk he is down already.
    fn sink(&mut self) {
        self.player_crouching = true;
        self.climb_plays += 1;
        self.player_sinks = self.sinking().map(|gait| Play::new(gait.clips[1], &gait.motion, false, self.climb_plays));
    }

    /// One tick of it. Standing up or laying a weapon down ends it.
    fn tick_sink(&mut self) {
        let Some(mut play) = self.player_sinks.take().filter(|_| self.player_crouching && self.player_lift.is_none()) else { return };
        let Some(gait) = self.sinking() else { return };
        play.advance(&gait.motion);
        self.player_sinks = (!play.ended).then_some(play);
    }

    /// Crouched, the action button lays down what he holds, and does nothing with
    /// empty hands. Returns whether that keeps him where he is: he was walking.
    fn tick_put_down(&mut self) -> bool {
        use crate::engine::weapons::{Hands, Lift};
        if self.player_lift.is_none()
            && self.is_low()
            && self.player_grounded
            && self.player_jump.is_none()
            && self.player_swing.is_none()
            && !self.player_health.dying()
            && self.current_input.is_pressed(InputButton::Action)
            && let Some(held) = self.player_held
        {
            let class = self.weapons.get(&held).map_or(0, |weapon| weapon.class);
            let hands = if self.player_crouching { Hands::Lay } else { Hands::Put };
            let moves = Arc::clone(&self.player_moves);
            self.climb_plays += 1;
            self.player_lift = Lift::start(&moves, class, hands, self.climb_plays);
            if self.player_lift.is_none() {
                self.drop_weapon(None);
                return true;
            }
        } else if !self.puts_down() {
            return false;
        } else {
            self.tick_lift();
        }
        let stays = self.puts_down();
        if stays {
            self.stride = Stride::Still;
        }
        stays
    }

    fn puts_down(&self) -> bool {
        self.player_lift.as_ref().is_some_and(|lift| lift.hands == crate::engine::weapons::Hands::Put)
    }

    /// His body lies so in the water.
    fn lean(&self) -> pose::PoseMatrix {
        let lean = self.player_swim.as_ref().map_or(0, |swim| swim.pitch);
        pose::PoseMatrix { rotation: pose::rotation_from_binary_angles(lean as f32, 0.0, 0.0), ..pose::PoseMatrix::identity() }
    }

    /// A point of his body at rest, as he lies in the water.
    fn leaned(&self, point: [i32; 3]) -> [i32; 3] {
        let turn = self.lean().rotation;
        [0, 1, 2].map(|row| (0..3).map(|axis| turn[row][axis] * point[axis] as f32).sum::<f32>().round() as i32)
    }

    /// The point inside his body as high as `at`, or the middle of it as he swims.
    fn inside(&self, feet: [i32; 3], at: [i32; 3]) -> [i32; 3] {
        self.player_swim.as_ref().map_or([feet[0], feet[1], at[UP]], |swim| swim.pelvis())
    }

    /// The weapon he holds stays at his hand.
    fn carry_weapon(&mut self) {
        let Some((held, feet)) = self.player_held.zip(self.player_position()) else { return };
        let facing = self.player_facing.unwrap_or(1024);
        let lies = self.weapons.get(&held).is_some_and(crate::engine::weapons::Weapon::lies);
        let hand = self.leaned(self.player_moves.hand);
        if let Ok(object) = self.live.get_mut(held) {
            object.position = crate::engine::weapons::in_hand(feet, facing, hand);
            object.rotation = if lies { crate::engine::weapons::lying(facing) } else { [0, 0, ((facing + 0x400) & 0xfff) as i16] };
        }
    }

    fn lies_dead(&self, body: LiveId) -> bool {
        self.monsters.get(&body).is_none_or(|brain| brain.state() == crate::engine::monster_hurt::DEAD)
    }

    /// He pulls a staff out of a body: its soul goes back and it gets up.
    fn pull_out(&mut self, weapon: LiveId) {
        if let Some(body) = self.skewers.remove(&weapon) {
            self.wake_body(body);
        }
    }

    /// The soul of a dead body goes back and it gets up. A wraith that a level names
    /// as its soul gets into it and is gone from where it was.
    fn wake_body(&mut self, body: LiveId) {
        // One that is in this realm has to fly back first.
        let spectral = self.realm.player_plane() == crate::engine::realm::Plane::Spectral;
        let near = self.souls.iter_mut().find(|(id, soul)| soul.body == Some(body) && soul.spectral == spectral && !self.cast.away(**id));
        if let Some((soul, at)) = near.zip(self.live.get(body).ok()).map(|((_, soul), object)| (soul, object.position)) {
            return soul.goes_back(at);
        }
        let soul_id = self.monsters.get(&body).map_or(0, |brain| brain.setup.soul_id);
        let soul = self.event_runtime.as_ref().and_then(|events| self.cast.who(events.slot_of(soul_id)?));
        self.wake_with(body, soul);
    }

    fn wake_with(&mut self, body: LiveId, soul: Option<LiveId>) {
        let wraith = soul.filter(|id| self.monsters.get(id).is_some_and(|brain| brain.setup.model_flags == crate::engine::monster_ghost::WRAITH));
        if let Some(brain) = self.monsters.get_mut(&body) {
            brain.pull_out();
            if wraith.is_some() {
                brain.possess();
            }
        }
        self.despawn_queue.extend(wraith);
        self.takes_soul(body);
    }

    /// The soul that came out of a body is in it again.
    fn takes_soul(&mut self, body: LiveId) {
        let soul = self.souls.iter().find(|(_, soul)| soul.body == Some(body)).map(|(&id, _)| id);
        if let Some(soul) = soul {
            self.souls.remove(&soul);
            self.despawn_queue.push(soul);
        }
    }

    /// What he would finish a monster with now.
    fn means(&self) -> Option<Means> {
        if let Some(weapon) = self.held_weapon() {
            return if weapon.sets_fire() { Some(Means::Torch) } else { weapon.pierces().then_some(Means::Staff) };
        }
        let material = self.realm.player_plane() == crate::engine::realm::Plane::Material;
        (material && self.blade().is_some()).then_some(Means::Reaver)
    }

    /// With a staff in his hand the action button runs through a vampire in
    /// front of him that is stunned or has not noticed him. With the Soul Reaver
    /// the throw button tears one. Returns whether he is doing it.
    fn tick_stab(&mut self) -> bool {
        use crate::engine::weapons::STAB_APART;
        let moves = Arc::clone(&self.player_moves);
        let (Some(feet), Some(player)) = (self.player_position(), self.player) else { return false };
        // The one under way, or the one that what he holds would do.
        let spent = self.held_weapon().is_some_and(crate::engine::weapons::Weapon::spent_torch);
        let held = || self.means().or(spent.then_some(Means::Torch));
        let Some(means) = self.player_stab.as_ref().map(|stab| stab.means).or_else(held) else { return false };
        if self.player_health.dying() {
            self.player_stab = None;
            return false;
        }
        if let Some(mut stab) = self.player_stab.take() {
            let Some(gait) = (if stab.fails { moves.misses(means) } else { moves.finishes(means) }) else { return false };
            let tick = stab.tick(gait);
            if let Ok(object) = self.live.get_mut(player) {
                object.position = tick.at;
            }
            self.carry_weapon();
            let facing = self.player_facing.unwrap_or(1024);
            if let (Some(brain), Ok(object)) = (self.monsters.get_mut(&stab.monster), self.live.get_mut(stab.monster)) {
                if tick.takes && !brain.defeated() {
                    let [x, y] = step_ahead(tick.at, facing, STAB_APART);
                    object.position = [x, y, object.position[UP]];
                    brain.skewer(facing + 0x400 + 0x800);
                }
                let burns = means == Means::Torch || self.reaver.as_ref().is_some_and(|reaver| reaver.kind() == reaver::FIRE);
                if tick.goes_in && means == Means::Reaver && (!burns || brain.is_dumah() || brain.petrified()) {
                    brain.tear();
                } else if tick.goes_in && means != Means::Staff {
                    let wound = if brain.exposed(Exposure::Fire) { brain.own_wound(stab.monster, WORLD_DROPS) } else { None };
                    self.wound(wound);
                    if let Some(torch) = self.player_held.and_then(|held| self.weapons.get_mut(&held)) {
                        torch.lit = false;
                    }
                } else if tick.goes_in && brain.pierce() {
                    let there = brain.spine(object.position);
                    if let Some(staff) = self.player_held.take() {
                        self.skewers.insert(staff, stab.monster);
                        if let Ok(staff) = self.live.get_mut(staff) {
                            staff.position = there;
                        }
                    }
                }
            }
            if !tick.over {
                self.player_stab = Some(stab);
            }
            return true;
        }
        let ready = self.player_grounded
            && self.player_jump.is_none()
            && self.player_swing.is_none()
            && self.player_use.is_none()
            && self.player_hold.is_none()
            && self.player_lift.is_none()
            && self.player_devour.is_none();
        let buttons: &[_] = if means == Means::Reaver { &[InputButton::Throw] } else { &[InputButton::Action, InputButton::Throw] };
        // Crouched, the action button lays the weapon down.
        let pressed = buttons.iter().any(|&button| self.current_input.is_pressed(button) && (button != InputButton::Throw || self.special == thrown::Special::Own) && (button != InputButton::Action || !self.is_low()));
        if !ready || !pressed {
            return false;
        }
        if self.current_input.is_pressed(InputButton::Throw) && self.special == thrown::Special::Own && self.try_too_soon(feet, means, spent) {
            return true;
        }
        let Some(who) = self.monster_to_stab(feet, means).filter(|_| !spent) else { return false };
        moves.finishes(means).is_some() && self.takes_hold(who, Deed::Finish(means))
    }

    /// Where he ends up to finish a monster that is `at`, looking at it.
    fn beside(&self, feet: [i32; 3], at: [i32; 3], facing: i64, apart: i64) -> [i32; 3] {
        let end = step_ahead(at, facing + 0x800, apart);
        let mut beyond = self.floor_beyond.clone();
        beyond.take_walls(&self.walls_beyond, [0; 3], feet, beyond::WALL_REACH, false);
        monster_step(&self.world.collision, Around { beyond: Some(&beyond), things: &[] }, feet, [end[0] - feet[0], end[1] - feet[1]], self.player_body)
    }

    /// The throw button at a monster that is well, or with a torch that is out: he
    /// tries, and it steps aside (`docs/notes/soul-reaver.md` §5). Returns whether
    /// he does it. Without the Soul Reaver a human is not worth a try.
    fn try_too_soon(&mut self, feet: [i32; 3], means: Means, spent: bool) -> bool {
        let reaves = means == Means::Reaver;
        let nearest = self.monster_ahead(feet, |open| open.tries && (reaves || !open.tough));
        let Some((who, open)) = nearest else { return false };
        if !spent && open.to(means) {
            return false;
        }
        self.player_moves.misses(means).is_some() && self.takes_hold(who, Deed::TooSoon(means))
    }

    fn stab_clip(&self) -> Option<PlayerClip> {
        let stab = self.player_stab.as_ref()?;
        let gait = if stab.fails { self.player_moves.misses(stab.means) } else { self.player_moves.finishes(stab.means) }?;
        let clip = PlayerClip::once(gait.clips[0], gait.blend);
        Some(PlayerClip { serial: stab.play.serial(), sections: Some(gait.clips), leave_frames: gait.blend, ..clip })
    }

    /// With a weapon in his hand the throw button aims it while it is held
    /// and throws it when it is let go. The stick turns him; crouching gives
    /// up. Returns whether he is doing it.
    fn tick_toss(&mut self) -> bool {
        use crate::engine::weapons::{Toss, TossStage};
        if self.player_health.dying() {
            (self.player_toss, self.player_force) = (None, None);
            return false;
        }
        if let Some(mut toss) = self.player_toss.take() {
            if toss.stage != TossStage::Throw {
                // A bolt he cannot give up.
                if self.player_force.is_none() && self.current_input.is_pressed(InputButton::Crouch) {
                    return true;
                }
                // While he looks around by hand he stands as he is (INFERRED).
                let [right, forward] = if self.player_look.is_some() { [0; 2] } else { self.current_input.stick() };
                if (right != 0 || forward != 0)
                    && let Some(angle) = self.aim([right, forward])
                {
                    self.player_facing = Some(angle);
                }
            }
            let (leaves, over) = toss.tick(self.current_input.is_held(InputButton::Throw));
            self.carry_weapon();
            self.player_force = self.player_force.map(|age| age + 1);
            if leaves {
                self.launch(&toss.moves);
            }
            self.player_toss = (!over).then_some(toss);
            return true;
        }
        let ready = self.player_grounded
            && self.player_jump.is_none()
            && self.player_swing.is_none()
            && self.player_use.is_none()
            && self.player_hold.is_none()
            && self.player_lift.is_none()
            && self.player_devour.is_none()
            || self.floats();
        if !ready || self.special != thrown::Special::Own || !self.current_input.is_pressed(InputButton::Throw) {
            return false;
        }
        let class = self.held_weapon().map_or(0, |weapon| usize::from(weapon.class));
        let (shot, force) = (self.has_shot(), self.has_force());
        let moves = if shot { self.player_moves.shot.clone() } else if force { self.player_moves.force.clone() } else { class.checked_sub(1).and_then(|class| self.player_moves.tosses.get(class)?.clone()) };
        let Some(moves) = moves else { return false };
        (self.player_force, self.player_shot) = ((shot || force).then_some(0), shot);
        self.player_gathers = if shot { Some(hum::Held::Reaver) } else { force.then_some(hum::Held::Force) };
        self.player_crouching = false;
        self.climb_plays += 2;
        self.player_toss = Some(Toss::start(moves, self.climb_plays));
        true
    }

    /// He can throw a force bolt: his hands are empty and it is the material realm.
    fn has_force(&self) -> bool {
        self.player_abilities & force::FORCE != 0 && self.player_held.is_none() && self.realm.player_plane() == crate::engine::realm::Plane::Material
    }

    /// He throws the one of the Soul Reaver instead, in either realm.
    fn has_shot(&self) -> bool {
        self.player_abilities & force::FORCE != 0 && self.blade().is_some()
    }

    fn toss_clip(&self) -> Option<PlayerClip> {
        let toss = self.player_toss.as_ref()?;
        let gait = toss.gait();
        let clip = PlayerClip::once(gait.clips[0], gait.blend);
        Some(PlayerClip { serial: toss.play.serial(), sections: Some(gait.clips), leave_frames: toss.moves.leave_blend, ..clip })
    }

    /// What a throw flies at: the nearest monster before him that is not too
    /// near, at its bone 1.
    fn throw_target(&self) -> Option<[i32; 3]> {
        use crate::engine::weapons::{AIM_ARC, AIM_FROM};
        let (feet, facing) = (self.player_position()?, self.player_facing.unwrap_or(1024));
        self.foes().filter_map(|(_, at, pelvis)| {
            let gap = [0, 1, 2].map(|axis| i64::from(at[axis] - feet[axis]));
            let squared: i64 = gap.iter().map(|part| part * part).sum();
            let off = crate::engine::player_physics::angle_diff(facing, perception::facing_toward(feet, at) - 0x400).abs();
            let level = crate::engine::player_health::approx_distance(gap[0], gap[1]);
            let tilt = ((gap[2].abs() as f64).atan2(level as f64) / std::f64::consts::TAU * 4096.0) as i64;
            (squared > AIM_FROM * AIM_FROM && off < AIM_ARC && tilt < AIM_ARC).then_some((squared, [at[0], at[1], at[2] + pelvis]))
        })
        .min()
        .map(|(_, at)| at)
    }

    /// The weapon leaves his hand and flies.
    fn launch(&mut self, moves: &crate::player_moves::TossMoves) {
        use crate::engine::weapons::{grasped, hand_matrix, Missile};
        let Some(feet) = self.player_position() else { return };
        let hand = self.lean().then(&hand_matrix(&moves.hand));
        if let Some(age) = self.player_force.take() {
            let facing = self.player_facing.unwrap_or(1024);
            let kind = self.blade().filter(|_| self.player_shot);
            if self.player_shot && kind.is_none() {
                return;
            }
            let from = [0, 0, if kind.is_some() { -reaver::LEAVES } else { 0 }];
            let (at, _) = grasped(feet, ((facing + 0x400) & 0xfff) as f32, &hand, from);
            // What his hand is already beyond is the first thing it meets.
            let inside = self.inside(feet, at);
            let blocked = self.world.collision.line_face(inside, at).is_some();
            let start = if blocked { inside } else { at };
            let missile = match self.look_way() {
                Some(way) => Missile::aimed(way, moves.speed),
                None => Missile::thrown(start, facing, self.throw_target(), moves.speed),
            };
            self.bolts_thrown += 1;
            self.bolts.push(Bolt { at: start, missile, age: if kind.is_some() { 0 } else { age }, kind, thing: None, foe: None, by: None, number: self.bolts_thrown, over: None });
            return;
        }
        self.throw_weapon(feet, moves);
    }

    /// The weapons in the air: one that meets a monster or a wall stays in
    /// it or falls.
    fn tick_missiles(&mut self) {
        self.wrecks.iter_mut().for_each(|wreck| wreck.age += 1);
        self.wrecks.retain(Wreck::lasts);
        self.passing.retain(|passing| passing.monster().is_some());
        if self.frozen {
            return;
        }
        self.tick_bolts();
        for id in self.missiles.keys().copied().collect::<Vec<_>>() {
            if self.missiles[&id].is_down() {
                self.settle_missile(id);
                continue;
            }
            let Some(travel) = self.missiles.get_mut(&id).and_then(|missile| missile.step()) else {
                self.missiles.remove(&id);
                self.despawn_queue.push(id);
                continue;
            };
            let from = self.live.get(id).map_or([0; 3], |object| object.position);
            if self.missiles[&id].falls {
                self.drop_missile(id, travel);
            } else {
                self.fly_missile(id, travel);
            }
            if self.missiles.contains_key(&id) && let Ok(object) = self.live.get(id) {
                self.flies_out(passing::What::Weapon(id), from, object.position);
            }
        }
    }

    /// The force bolts in the air.
    pub fn bolts(&self) -> &[Bolt] {
        &self.bolts
    }

    /// What flies and has a model, as something that is still whole.
    pub fn flying(&self) -> Vec<Wreck> {
        let whole = |bolt: &Bolt| {
            let (name, model) = bolt.thing?.model();
            let name = crate::object::model_name(name, model.into());
            let object = LiveObject { class: RenderClass::Unclassified, name, position: bolt.at, rotation: bolt.angles(), visible: true, slot: None, anim_index: 0, form: Default::default(), actor: None };
            Some(Wreck { id: crate::engine::flames::shot_id(bolt), object, splinters: Splinters::PLAIN, age: 0 })
        };
        self.bolts.iter().filter_map(whole).collect()
    }

    /// How old the one in his bare hand is.
    pub fn force_in_hand(&self) -> Option<u32> {
        self.player_force.filter(|_| !self.player_shot)
    }

    fn tick_bolts(&mut self) {
        for mut bolt in std::mem::take(&mut self.bolts) {
            bolt.age += 1;
            let lasts = if bolt.over.is_some() {
                bolt.end()
            } else if let Some(travel) = bolt.missile.step() {
                let from = bolt.at;
                let flies = self.fly_bolt(&mut bolt, travel);
                if flies {
                    self.flies_out(passing::What::Bolt(bolt.number), from, bolt.at);
                } else if bolt.thing.is_some() {
                    continue;
                } else {
                    bolt.over = Some(0);
                    self.cue(Cue::burst(bolt.kind, bolt.at));
                }
                true
            } else {
                false
            };
            if lasts {
                self.bolts.push(bolt);
            }
        }
    }

    /// One tick of a bolt. Returns whether it flies on.
    fn fly_bolt(&mut self, bolt: &mut Bolt, travel: [i32; 3]) -> bool {
        /// Its sphere is checked this often in a tick, so it passes nothing.
        const PARTS: i32 = 4;
        let start = bolt.at;
        for part in 1..=PARTS {
            let next = [0, 1, 2].map(|axis| start[axis] + travel[axis] * part / PARTS);
            // Fire under the water meets nothing.
            if bolt.kind == Some(reaver::FIRE) && self.world.level.water.is_some_and(|water| next[UP] < water) {
                bolt.at = next;
                continue;
            }
            if let Some(struck) = self.bolt_meets((next, bolt.radius()), travel) {
                if bolt.foe.is_some() {
                    return false;
                }
                // It moves a whole frame, of two ticks, and then meets objects before
                // the level: a window behind an invisible wall takes it.
                let ahead = PARTS * (1 + i32::from(self.tick_index.is_multiple_of(2)));
                let object = || {
                    let places = (part..=ahead).map(|part| [0, 1, 2].map(|axis| start[axis] + travel[axis] * part / PARTS));
                    let mut met = places.filter_map(|place| self.object_met((place, bolt.radius()), travel));
                    met.next().map(|(id, _)| Struck::Object(id))
                };
                let struck = struck.filter(|struck| matches!(struck, Struck::Object(_))).or_else(object).or(struck);
                // The one of the Soul Reaver is also a blow of it.
                if let (Some(_), Some(Struck::Object(_))) = (bolt.kind, struck) {
                    self.struck.extend(struck.map(|struck| (struck, crate::engine::event_runtime::STRUCK)));
                }
                if self.realm.player_plane() == crate::engine::realm::Plane::Material {
                    self.force_on(struck, bolt.missile.way());
                }
                return false;
            }
            bolt.at = next;
            if let Some(damage) = bolt.foe {
                if self.guest.or_else(|| self.prey()).is_some_and(|prey| crate::engine::zephon::strikes(next, bolt.radius(), &prey)) {
                    self.blow_lands(damage, start);
                    return false;
                }
                let unit = self.unit_number();
                let thrower = bolt.by.filter(|by| by.unit == unit).map(|by| by.id);
                if let Some((monster, at, _)) = self.touched_by(&[(next, bolt.radius())], thrower) {
                    let _ = self.takes_blow(monster, at, bolt.stray(start, damage), false);
                    return false;
                }
                continue;
            }
            if let Some((monster, at, _)) = self.touched(&[(next, bolt.radius())]) {
                let spectral = self.monsters.get(&monster).is_some_and(|brain| brain.setup.spectral);
                self.monsters.get_mut(&monster).into_iter().for_each(MonsterBrain::hit_from_afar);
                let mut blow = bolt.blow(start, spectral);
                if !blow.fire && self.monsters.get(&monster).is_some_and(MonsterBrain::swims) {
                    blow.damage = crate::engine::monster_swim::BOLT_DAMAGE;
                }
                let shorn = if bolt.kind.is_some() { self.shears(monster, at) } else { None };
                self.player_hits += u64::from(shorn.unwrap_or_else(|| self.struck(monster, at, blow)));
                self.bolt_flings(monster, at, self.player_position().unwrap_or(start));
                return false;
            }
        }
        true
    }

    /// A monster or its bolt hits him, in this unit or in the next.
    fn blow_lands(&mut self, damage: i64, from: [i32; 3]) {
        if self.player.is_none() {
            self.guest_blow.get_or_insert((damage, from));
        } else {
            self.strike_player(damage, from);
        }
    }

    /// The nearest object that stops a bolt going along `way`, and how far it is.
    fn object_met(&self, sphere: ([i32; 3], i32), way: [i32; 3]) -> Option<(LiveId, f64)> {
        let still = self.touches.iter().filter(|(id, touch)| !touch.shape.is_empty() && !self.solids.contains_key(id));
        let still = still.filter(|(id, _)| self.switches.get(id).is_none_or(|switch| !switch.passable()));
        let still = still.filter_map(|(id, touch)| {
            let object = self.live.get(*id).ok()?;
            Some((*id, crate::engine::movers::solid(&touch.shape, object.position, object.rotation).sphere_meets(sphere, way)?))
        });
        let moving = self.solids.iter().filter_map(|(id, solid)| Some((*id, solid.sphere_meets(sphere, way)?)));
        still.chain(moving).filter(|(id, _)| !self.cast.away(*id) && !self.monsters.contains_key(id)).min_by(|one, other| one.1.total_cmp(&other.1))
    }

    /// The nearest thing that stops a bolt going along `way`: an object, or a
    /// part of the level with its terrain group.
    fn bolt_meets(&self, sphere: ([i32; 3], i32), way: [i32; 3]) -> Option<Option<Struck>> {
        let object = self.object_met(sphere, way);
        let level = self.world.collision.sphere_meets(sphere, way);
        match (object, level) {
            (Some((id, far)), level) if level.is_none_or(|level| far <= level) => Some(Some(Struck::Object(id))),
            (_, Some(_)) => Some(self.group_met(sphere, way).map(Struck::Group)),
            _ => None,
        }
    }

    /// The terrain group of the nearest face that a sphere meets.
    fn group_met(&self, sphere: ([i32; 3], i32), way: [i32; 3]) -> Option<usize> {
        let room = &self.world.room;
        let solid: Vec<_> = room.faces_for(Who::Raziel).collect();
        let groups: Vec<_> = solid.iter().map(|(face, _)| room.face_groups.get(*face).copied()).collect();
        let vertices = self.room_vertices();
        let (vertices, faces) = room.moved(&vertices, solid);
        let face = CollisionMesh::face_met(&vertices, &faces, sphere, way)?;
        (*groups.get(face)?).map(usize::from)
    }

    /// What a bolt does to what it meets: the scripts can ask for it, and a
    /// block slides a square the way the bolt went.
    fn force_on(&mut self, struck: Option<Struck>, way: Option<[i32; 2]>) {
        let Some(struck) = struck else { return };
        self.struck.push((struck, crate::engine::event_runtime::FORCED));
        if let (Struck::Object(id), Some(axis)) = (struck, way)
            && self.player_rides != Some(id)
            && let Some(at) = self.blocks.get(&id).filter(|block| block.slides()).map(Block::base)
        {
            self.shove(id, at, axis);
        }
    }

    /// The block at `at` goes a square along `axis`, over an edge too, when it can.
    fn shove(&mut self, id: LiveId, at: [i32; 3], axis: [i32; 2]) -> bool {
        let (blocks::Way::Plain(floor) | blocks::Way::Edge(floor)) = self.block_way(id, at, axis) else { return false };
        self.blocks.get_mut(&id).is_some_and(|block| block.start(at, axis, blocks::EDGE_PATH, floor))
    }

    /// A staff stays in a monster that is stunned or not aware of him; any
    /// other throw is a blow, and the weapon falls.
    fn missile_hits(&mut self, id: LiveId, weapon: &crate::engine::weapons::Weapon, monster: LiveId, from: [i32; 3]) {
        let (Some(brain), Ok(object)) = (self.monsters.get_mut(&monster), self.live.get(monster)) else { return };
        let (at, mut burns) = (object.position, false);
        if weapon.class == 1 && brain.defenceless() {
            brain.spear();
            self.missiles.remove(&id);
            self.skewers.insert(id, monster);
            self.player_hits += 1;
        } else {
            if weapon.sets_fire() && brain.defenceless() {
                brain.exposed(Exposure::Fire);
                burns = true;
                self.player_hits += 1;
                if let Some(torch) = self.weapons.get_mut(&id) {
                    torch.lit = false;
                }
            } else {
                let [push_distance, push_frames] = weapon.push;
                // In the water it hurts twice as much.
                let damage = weapon.damage(0x1000) * if brain.swims() { 2 } else { 1 };
                self.player_hits += u64::from(brain.take_blow(at, Blow { from, damage, push_distance, push_frames, fire: false }));
            }
            self.missiles.insert(id, crate::engine::weapons::Missile::dropped());
        }
        if self.monsters.get(&monster).is_some_and(MonsterBrain::feels_blows) {
            self.cue([Cue::hit(at)]);
        }
        self.draw_blood(vec![(id, 1, WEAPON_DROPS)], self.blood(monster), Some(monster), burns);
    }

    /// The weapons in monsters placed dead by one: the nearest to each of `placed`.
    fn skewer_corpses(&mut self, placed: &[LiveId]) {
        use crate::engine::weapons::{CORPSE_REACH, PLACED_DEAD};
        for &body in placed {
            let dead = self.monsters.get(&body).is_some_and(|brain| brain.setup.initial_behaviour == PLACED_DEAD && brain.setup.death == 0);
            let Some(at) = self.live.get(body).ok().filter(|_| dead).map(|object| object.position) else { continue };
            let staffs = self.weapons.iter().filter(|(id, _)| !self.skewers.contains_key(id) && !self.arms.contains_key(id) && self.player_held != Some(**id));
            let near = staffs.filter_map(|(&id, _)| {
                let there = self.live.get(id).ok()?.position;
                let gap: i64 = (0..3).map(|axis| i64::from(there[axis] - at[axis]).pow(2)).sum();
                (gap < CORPSE_REACH.pow(2)).then_some((gap, id))
            });
            if let Some((_, staff)) = near.min() {
                self.skewers.insert(staff, body);
            }
        }
    }

    /// The monster he holds, and himself.
    pub fn gripped(&self) -> Option<(LiveId, LiveId)> {
        let grip = self.player_grip.as_ref()?;
        self.monsters.get(&grip.monster).filter(|brain| brain.held())?;
        Some((grip.monster, self.player?))
    }

    fn grip_clip(&self) -> Option<PlayerClip> {
        let (grips, grip) = (self.player_moves.grips.as_ref()?, self.player_grip.as_ref()?);
        let gait = grip.gait(grips);
        let clip = if gait.looping { PlayerClip::looped(gait.clips[0], gait.blend) } else { PlayerClip::once(gait.clips[0], gait.blend) };
        Some(PlayerClip { serial: grip.play.serial(), sections: Some(gait.clips), kept: grip.stage == crate::engine::grip::Stage::Hold, leave_frames: grips.release_blend, ..clip })
    }

    fn queue_spawn_soul(&mut self, soul: Soul) {
        let at = soul.position();
        self.spawn_queue.push(DeferredSpawn {
            soul: Some(soul),
            ..DeferredSpawn::plain("soul", at, [0; 3])
        });
    }

    /// The souls float, fade into the spectral realm, and fly to him while
    /// he or a monster sucks them in. One in another realm is not there.
    fn tick_souls(&mut self) {
        let eaters = std::mem::take(&mut self.suckers);
        let spectral = self.realm.player_plane() == crate::engine::realm::Plane::Spectral;
        let (mouth, belt) = self.mouth().map_or((None, [0; 3]), |[mouth, belt]| (Some(mouth), belt));
        let prey = self.guest.or_else(|| self.prey());
        let his = prey.and_then(|prey| prey.body);
        // They run from him and from the `sluagh`.
        let sluagh = |brain: &MonsterBrain| brain.setup.model_flags == crate::engine::monster_ghost::SLUAGH && !brain.is_dead() && self.awake(brain);
        let hunters = self.monsters.iter().filter(|(id, brain)| sluagh(brain) && !self.cast.away(**id));
        let hunters = hunters.filter_map(|(id, brain)| Some(brain.as_prey(self.live.get(*id).ok()?.position)));
        let foes: Vec<Prey> = prey.into_iter().chain(hunters).collect();
        let (mut eaten, mut back, mut fed, mut gulps) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (id, soul) in &mut self.souls {
            let Ok(object) = self.live.get_mut(*id) else { continue };
            let there = !self.cast.away(*id);
            object.visible = there && self.realm.settled().is_none_or(|plane| soul.spectral == (plane == crate::engine::realm::Plane::Spectral));
            if !there || soul.spectral != spectral || self.frozen {
                continue;
            }
            if mouth.is_some() {
                soul.stays();
            }
            let near = |point: [i32; 3]| {
                let gap = [0, 1, 2].map(|axis| f64::from(point[axis] - object.position[axis]));
                (gap.iter().map(|part| part * part).sum::<f64>().sqrt() as i64) < crate::engine::soul::REACH
            };
            let his = mouth.filter(|&point| near(point)).map(|point| (point, belt, his.as_ref().map_or(&[][..], |body| &body[..])));
            let other = eaters.iter().find(|eater| eater.soul == *id && near(eater.at)).filter(|_| his.is_none());
            let drawn_to = his.or(other.map(|eater| (eater.at, eater.waist, &eater.body[..])));
            match soul.tick(drawn_to, &foes, self.world.monster_walls()) {
                Fate::Floats => {}
                Fate::Eaten => {
                    gulps.push(Cue::swallowed(object.position));
                    match other {
                        Some(eater) => fed.push((*id, eater.monster, soul.juice)),
                        None => eaten.push((*id, soul.juice)),
                    }
                    if let Some(brain) = soul.body.and_then(|body| self.monsters.get_mut(&body)) {
                        brain.soulless();
                    }
                }
                Fate::Back => back.extend(soul.body),
            }
            object.position = soul.position();
        }
        self.cue(gulps);
        for body in back {
            self.takes_soul(body);
            if let Some(brain) = self.monsters.get_mut(&body) {
                brain.pull_out();
            }
        }
        for (id, monster, juice) in fed {
            self.souls.remove(&id);
            self.despawn_queue.push(id);
            self.hurts(Hit::new(monster, self.who(id), Harm::Feeds(juice)));
        }
        for (id, juice) in eaten {
            self.souls.remove(&id);
            self.despawn_queue.push(id);
            self.gulp(juice);
        }
    }

    /// His bone 15 while he sucks, and his bone 2.
    fn mouth(&self) -> Option<[[i32; 3]; 2]> {
        let (devours, devour) = (self.player_moves.devours.as_ref()?, self.player_devour.as_ref()?);
        let feet = self.player_position().filter(|_| devour.sucking())?;
        let strokes = self.player_moves.swims.as_ref().zip(self.player_swim.as_ref());
        let legs = strokes.map_or_else(|| (0, devour.stood(&devours.reach)), |(swims, swim)| (swim.stroke.gait(swims).clips[0], swim.play.time()));
        let chest = (devour.stage.gait(devours).clips[1], devour.play.time());
        let bones = devours.reach.at(chest, legs).unwrap_or([[0, 0, devours.height]; 2]);
        Some(bones.map(|bone| crate::engine::weapons::in_hand(feet, self.player_facing.unwrap_or(1024), self.leaned(bone))))
    }

    /// What he sucked in feeds him.
    fn gulp(&mut self, juice: i16) {
        self.shake_pad(Shock::SWALLOW);
        self.player_health.devour(self.realm.player_plane(), juice);
        if let (Some(devours), Some(devour)) = (self.player_moves.devours.as_ref(), self.player_devour.as_mut()) {
            devour.gulp(devours);
        }
    }

    /// The soul suck state: the button, standing on the ground, starts it;
    /// he stands while it lasts. Returns whether he is in it.
    fn tick_devour(&mut self) -> bool {
        let moves = Arc::clone(&self.player_moves);
        let Some(devours) = moves.devours.as_ref() else { return false };
        let held = self.current_input.is_held(InputButton::Devour);
        let over = self.player_sips.is_some_and(|id| !self.monsters.get(&id).is_some_and(MonsterBrain::sipped));
        if let Some(mut devour) = self.player_devour.take() {
            if devour.tick(devours, held && !over) {
                self.player_devour = Some(devour);
                return true;
            }
            return false;
        }
        // Standing, walking and crouching states all take the button.
        let free = self.player_grounded
            && self.player_jump.is_none()
            && self.player_swing.is_none()
            && self.player_use.is_none()
            && self.player_hold.is_none()
            || self.floats();
        if !free {
            self.told = None;
        } else if self.current_input.is_pressed(InputButton::Devour) && !self.floats() {
            // Turning on the spot, or without a sound, he does not hear the button.
            self.told = self.hears_hands().then_some(InputButton::Devour);
        }
        // On his way he comes to a stop first, and hears nothing until he stands. Then he
        // sucks if the button is still held.
        if let Some(button) = self.told.filter(|button| *button != InputButton::Devour || !matches!(self.stride, Stride::Still)) {
            self.current_input = self.current_input.only(button);
            return false;
        }
        let begins = self.told.take().is_some() && held || self.floats() && self.current_input.is_pressed(InputButton::Devour);
        if free && begins {
            if let Some(who) = self.human_to_sip() {
                return self.takes_hold(who, Deed::Sip);
            }
            self.player_crouching = false;
            self.climb_plays += 1;
            let armed = self.player_held.is_some() || self.blade().is_some();
            self.player_devour = Some(Devour::start(devours, armed, self.climb_plays));
            return true;
        }
        false
    }

    /// Turning on the spot, or without a sound, he hears neither the button that sucks souls
    /// nor the one of the glyphs.
    fn hears_hands(&self) -> bool {
        !matches!(self.stride, Stride::Turn { .. } | Stride::Creep { low: false, .. })
    }

    /// The nearest human in his reach whose soul he can suck, unless his hands are
    /// full with something heavy.
    fn human_to_sip(&self) -> Option<afar::Who> {
        use crate::engine::weapons::{ABOVE, BELOW, HEAVY, REACH};
        let (feet, facing) = (self.player_position()?, self.player_facing.unwrap_or(1024));
        let hands = self.held_weapon().is_none_or(|weapon| weapon.class != HEAVY);
        let near = self.in_touch().filter(|(.., open)| hands && open.sip).filter_map(|(who, at, _)| {
            let [x, y, up] = [0, 1, 2].map(|axis| i64::from(at[axis] - feet[axis]));
            let distance = crate::engine::player_health::approx_distance(x, y);
            let off = crate::engine::player_physics::angle_diff(facing, perception::facing_toward(feet, at) - 0x400).abs();
            let steep = (up.abs() as f64).atan2((x as f64).hypot(y as f64)) * 2048.0 / std::f64::consts::PI;
            let ahead = off < crate::engine::monster_sip::ARC && steep < crate::engine::monster_sip::ARC as f64;
            (distance < REACH && (BELOW..ABOVE).contains(&(at[UP] - feet[UP])) && ahead).then_some((distance, who))
        });
        near.min().map(|(_, who)| who)
    }

    /// Once he does not suck any more he lets go of the human, whatever came between.
    fn lets_it_be(&mut self) {
        let holds = self.player_devour.as_ref().is_some_and(|devour| devour.stage != crate::engine::soul::Stage::Close);
        if let Some(id) = self.player_sips.filter(|_| !holds) {
            self.player_sips = None;
            if let Some(brain) = self.monsters.get_mut(&id) {
                brain.is_spared();
            }
        }
    }

    fn devour_clip(&self) -> Option<PlayerClip> {
        let (devours, devour) = (self.player_moves.devours.as_ref()?, self.player_devour.as_ref()?);
        let gait = devour.stage.gait(devours);
        let clip = if gait.looping { PlayerClip::looped(gait.clips[1], devour.blend) } else { PlayerClip::once(gait.clips[1], devour.blend) };
        Some(PlayerClip { serial: devour.play.serial(), sections: Some(gait.clips), ..clip })
    }

    /// The player as the monsters notice him.
    fn prey(&self) -> Option<Prey> {
        let position = self.player_position()?;
        let still = self.player_grounded && !self.player_moving && self.player_jump.is_none();
        Some(Prey {
            position,
            sight_point: [0, 1, 2].map(|axis| position[axis] + self.player_sight_point[axis]),
            silent: (self.player_crouching || still || self.player_stance.is_some() || matches!(self.stride, Stride::Creep { .. })) && self.player_swing.is_none(),
            moving: self.player_moving,
            attacking: self.player_swing.is_some(),
            // Raziel's angle 0 looks along +x, a monster's along -y.
            facing: self.body_facing().unwrap_or(0) + 0x400,
            body: self.body_now(position),
            guard: crate::engine::perception::Guard {
                stance: self.player_stance.is_some(),
                faces: self.foe.target.filter(|_| self.player_stance.is_some()),
                spared: self.player_stab.is_some() || self.player_health.spared(),
            },
        })
    }

    /// Where a step takes him, stopped by walls, closed doors and solid objects.
    fn swept(&mut self, before: [i32; 3], delta: [i32; 3]) -> [i32; 3] {
        // Closed doors add their walls to the room walls for the horizontal
        // sweep only; open doors and the room-alone case keep the old path.
        self.interaction.rebuild(&self.world.collision);
        let collision = self.interaction.combined().unwrap_or(&self.world.collision);
        if let Some(after) = self.body_swept(collision, before, delta) {
            return after;
        }
        // Those of the next units go into the same sweep: at a doorway he comes to
        // rest at the same place whichever unit is his.
        let joined = self.walls_beyond.has_walls().then(|| collision.joined_near(before, beyond::WALL_REACH, &self.walls_beyond));
        let collision = joined.as_ref().unwrap_or(collision);
        let mut after = collision.sweep(before, delta, self.player_body);
        for (_, solid) in self.solids.iter().filter(|(id, _)| !self.cast.away(**id)) {
            let free = after;
            after = solid.sweep(before, [0, 1, 2].map(|axis| after[axis] - before[axis]), self.player_body);
            if after != free {
                after = collision.sweep(before, [0, 1, 2].map(|axis| after[axis] - before[axis]), self.player_body);
            }
        }
        after
    }

    /// Whether a step of the player runs into the body of a standing monster.
    fn body_in_the_way(&self, from: [i32; 3], to: [i32; 3]) -> bool {
        self.bodies().any(|at| {
            let gap = |point: [i32; 3]| perception::relative(at, 0, point).0;
            let level = (at[UP] - from[UP]).abs() < MONSTER_BODY_HEIGHT;
            level && gap(to) < MONSTER_BODY_GAP && gap(to) < gap(from)
        })
    }

    /// Whether a monster shares the player's plane.
    fn awake(&self, brain: &MonsterBrain) -> bool {
        let spectral = self.realm.player_plane() == crate::engine::realm::Plane::Spectral;
        brain.is_in(spectral)
    }

    /// The hands of Raziel's attack against the bodies of the monsters: the
    /// first one touched takes the blow (`docs/notes/player-combat.md`).
    fn strike_monsters(&mut self) {
        let hands = self.open_hands();
        self.strike_things(&hands);
        let Some((id, at, hand)) = self.touched(&hands) else { return };
        let strikers = self.strikers(hand);
        let spectral = self.monsters.get(&id).is_some_and(|brain| brain.setup.spectral);
        let Some((blow, armed)) = self.blow_on(spectral) else { return };
        let burns = self.blow_burns(&blow);
        if self.blade().is_some() {
            self.monsters.get_mut(&id).into_iter().for_each(MonsterBrain::feels_the_reaver);
            if let Some(hit) = self.shears(id, at) {
                self.player_hits += u64::from(hit);
                return self.draw_blood(strikers, self.blood(id), Some(id), burns);
            }
        }
        match self.takes_blow(id, at, blow, armed) {
            Ok(hit) => {
                self.player_hits += u64::from(hit);
                self.draw_blood(strikers, self.blood(id), Some(id), burns);
            }
            Err(broken) => self.player_hits += u64::from(broken),
        }
    }

    /// Spend the blow of the attack in progress on a monster, of the spectral realm
    /// or not. Returns it and whether a weapon gives it.
    fn blow_on(&mut self, spectral: bool) -> Option<(Blow, bool)> {
        let (blade, mut blow) = (self.blade(), self.land()?);
        if let Some(kind) = blade {
            (blow.damage, blow.fire) = (reaver::damage(kind, spectral), kind == reaver::FIRE);
        }
        Some((blow, blade.is_some() || self.player_held.is_some()))
    }

    /// Whether the wounds of a blow burn.
    fn blow_burns(&self, blow: &Blow) -> bool {
        blow.fire || self.blade().is_none() && self.held_weapon().is_some_and(|weapon| weapon.sets_fire())
    }

    /// Whether the blow counted. One that is stone only breaks, by a weapon: then
    /// it is an error, with whether it did.
    fn takes_blow(&mut self, id: LiveId, at: [i32; 3], blow: Blow, armed: bool) -> Result<bool, bool> {
        let Some(brain) = self.monsters.get_mut(&id).filter(|brain| brain.petrified()) else { return Ok(self.struck(id, at, blow)) };
        let broken = armed && brain.smash();
        if broken {
            self.cue([Cue::hit(at)]);
        }
        Err(broken)
    }

    /// Note the objects that his hands or the weapon in them touch, for the scripts.
    fn strike_things(&mut self, hands: &[([i32; 3], i32)]) {
        if hands.is_empty() {
            return;
        }
        let there = self.touches.iter().filter(|(id, _)| !self.monsters.contains_key(id) && !self.cast.away(**id) && self.player_held != Some(**id));
        let touched = there.filter(|(id, touch)| self.live.get(**id).is_ok_and(|object| touch.meets(object.position, object.rotation, hands)));
        let touched = touched.map(|(id, _)| Struck::Object(*id));
        // A part of the level that his hand goes into.
        let at = self.player_position().filter(|_| !self.world.room.groups.is_empty());
        let part = |(hand, at): (&([i32; 3], i32), [i32; 3])| self.group_met(*hand, [hand.0[0] - at[0], hand.0[1] - at[1], 0]);
        let parts = hands.iter().zip(std::iter::repeat(at)).filter_map(|(hand, at)| part((hand, at?)).map(Struck::Group));
        let touched: Vec<_> = touched.chain(parts).map(|what| (what, crate::engine::event_runtime::STRUCK)).collect();
        for struck in touched {
            if !self.struck.contains(&struck) {
                self.struck.push(struck);
            }
        }
    }

    /// What was struck since the scripts last looked.
    pub fn marks(&self) -> &[(Struck, u16)] {
        &self.struck
    }

    /// The spheres of the hands that can hit now, in the world.
    fn open_hands(&self) -> Vec<([i32; 3], i32)> {
        let Some((swing, position)) = self.player_swing.as_ref().zip(self.player_position()) else {
            return Vec::new();
        };
        // The model looks along -y, Raziel's angle 0 along +x.
        let facing = self.player_facing.unwrap_or(1024) + 0x400;
        // A weapon in hand strikes instead of his hands.
        let hands = match self.held_weapon() {
            Some(weapon) => swing.edges(&self.player_moves, weapon),
            None if self.blade().is_some() => swing.blade(&self.player_moves),
            None => swing.hands(&self.player_moves),
        };
        hands.into_iter().map(|(at, radius)| (perception::body_point(position, at, facing), radius)).collect()
    }

    /// The weapons that hang from a body: each one, its holder, the bone and the
    /// point of the weapon that is there.
    pub fn hanging_weapons(&self) -> Vec<(LiveId, LiveId, usize, [i32; 3])> {
        let grip = |weapon: LiveId| self.weapons.get(&weapon).map_or([0; 3], |weapon| weapon.grip);
        let held = self.player_held.zip(self.player).map(|(held, player)| (held, player, crate::player_moves::HAND, grip(held)));
        let stuck = self.skewers.iter().map(|(&staff, &body)| (staff, body, crate::engine::weapons::SKEWER_BONE, grip(staff)));
        held.into_iter().chain(stuck).chain(self.sword_of_kain()).chain(self.egg_of_zephon()).chain(self.hands_full()).collect()
    }

    /// Whether this is a torch that went out.
    pub fn is_spent(&self, id: LiveId) -> bool {
        self.weapons.get(&id).is_some_and(|torch| torch.spent() && torch.glow == 0)
    }

    /// The record of the weapon in his hand.
    fn held_weapon(&self) -> Option<&crate::engine::weapons::Weapon> {
        self.weapons.get(&self.player_held?)
    }

    /// Spend the blow of the attack in progress.
    fn land(&mut self) -> Option<Blow> {
        let from = self.player_position()?;
        let weapon = self.player_held.and_then(|held| self.weapons.get(&held));
        self.player_swing.as_mut()?.land(&self.player_moves, from, weapon)
    }

    /// What draws blood if the attack lands now with its sphere `hand`: the
    /// body, the bone and how many drops.
    fn strikers(&self, hand: usize) -> Vec<(LiveId, usize, i32)> {
        let Some(swing) = &self.player_swing else { return Vec::new() };
        let Some((held, weapon)) = self.player_held.zip(self.held_weapon()) else {
            let hands = swing.bleeding_hands(&self.player_moves).into_iter();
            return hands.filter_map(|bone| Some((self.player?, bone, HAND_DROPS))).collect();
        };
        swing.edge_bone(&self.player_moves, weapon, hand).map(|bone| (held, bone, WEAPON_DROPS)).into_iter().collect()
    }

    /// `on` is the body that it leaves a mark on, and `burns` whether by fire.
    fn draw_blood(&mut self, strikers: Vec<(LiveId, usize, i32)>, blood: Blood, on: Option<LiveId>, burns: bool) {
        for (by, bone, drops) in strikers {
            self.wound(Some(Wound { by, bone, still: false, flow: Flow::Drops(drops), blood, on, burns }));
        }
    }

    fn blood(&self, id: LiveId) -> Blood {
        self.monsters.get(&id).map_or(Blood::Nothing, MonsterBrain::blood)
    }

    /// The first monster of the player's plane that one of `hands` touches, and
    /// which of them does.
    fn touched(&self, hands: &[([i32; 3], i32)]) -> Option<(LiveId, [i32; 3], usize)> {
        self.touched_by(hands, None)
    }

    /// What a monster threw does not touch that one.
    fn touched_by(&self, hands: &[([i32; 3], i32)], thrower: Option<LiveId>) -> Option<(LiveId, [i32; 3], usize)> {
        if hands.is_empty() {
            return None;
        }
        self.monsters.iter().find_map(|(id, brain)| {
            if thrower == Some(*id) || !self.reachable(brain) || brain.defeated() || self.cast.away(*id) {
                return None;
            }
            let at = self.live.get(*id).ok()?.position;
            let hand = brain.body(at).into_iter().find_map(|(centre, radius)| {
                hands.iter().position(|&(hand, reach)| {
                    let gap: i64 = (0..3).map(|axis| i64::from(hand[axis] - centre[axis]).pow(2)).sum();
                    gap <= i64::from(reach + radius).pow(2)
                })
            });
            hand.map(|hand| (*id, at, hand))
        })
    }

    /// The Soul Reaver or its bolt meets Dumah, whether it counts or not. `None` for
    /// the others, who take it as a blow.
    fn shears(&mut self, id: LiveId, at: [i32; 3]) -> Option<bool> {
        let hit = self.monsters.get_mut(&id)?.dumah_shorn()?;
        if hit {
            self.cue([Cue::hit(at)]);
        }
        Some(hit)
    }

    /// A blow lands on a monster at `at`. Returns whether it counted.
    fn struck(&mut self, id: LiveId, at: [i32; 3], blow: Blow) -> bool {
        let (hit, rings) = self.monsters.get_mut(&id).map_or((false, false), |brain| (brain.take_blow(at, blow), brain.rings()));
        if hit || rings {
            self.cue([Cue::hit(at)]);
        }
        hit
    }

    /// Blows of Raziel that landed.
    pub fn player_hits(&self) -> u64 {
        self.player_hits
    }

    /// Where the shadow of Raziel or a monster falls. Whoever hangs, climbs or is
    /// held has none, nor does a body that was placed dead.
    pub fn shadow_under(&self, id: LiveId) -> Option<Under> {
        let at = self.live.get(id).ok().filter(|object| object.visible)?.position;
        let (feet, below) = if self.player == Some(id) {
            if self.player_climb.is_some() || self.player_ledge.is_some() {
                return None;
            }
            (shadows::RAZIEL_FEET, shadows::BELOW)
        } else {
            let brain = self.monsters.get(&id).filter(|brain| !brain.held() && !brain.corpse())?;
            (brain.setup.moves.as_ref()?.feet?, shadows::MONSTER_BELOW)
        };
        if self.player == Some(id) && self.player_grounded {
            return Some(Under { feet, floor: at[UP] });
        }
        self.floor_near(id, at, below).map(|floor| Under { feet, floor })
    }

    /// The height of the floor under an object at `at`, of the room or of a solid
    /// object, when it is less than `below` down.
    fn floor_near(&self, id: LiveId, at: [i32; 3], below: i32) -> Option<i32> {
        let solids = self.solids.iter().filter(|(solid, _)| **solid != id && !self.cast.away(**solid)).map(|(_, mesh)| mesh.as_ref());
        let floors = [self.world.monster_walls(), &self.floor_beyond].into_iter().chain(solids);
        let floor = floors.filter_map(|mesh| mesh.highest_floor(at[HORIZONTAL_A], at[HORIZONTAL_B], at[UP].saturating_add(shadows::ABOVE))).max()?;
        (floor > at[UP] - below).then_some(floor)
    }

    /// See whether Raziel and the monsters are over a floor in the shade. As in the
    /// original it counts when they are in the air, or have just come: on their
    /// feet they keep the light they landed with (`docs/notes/object-lighting.md`).
    fn tick_shade(&mut self) {
        let airborne = self.player.filter(|_| !self.player_grounded);
        let monsters = self.monsters.iter().filter(|(id, brain)| brain.falls() || !self.shaded.contains_key(id)).map(|(id, _)| *id);
        let looks: Vec<LiveId> = airborne.into_iter().chain(monsters).collect();
        for id in looks {
            let Ok(at) = self.live.get(id).map(|object| object.position) else { continue };
            let Some(floor) = self.floor_near(id, at, shadows::BELOW) else { continue };
            let shade = self.world.shades.as_ref().and_then(|shades| shades.highest_floor(at[HORIZONTAL_A], at[HORIZONTAL_B], at[UP].saturating_add(shadows::ABOVE)));
            let shaded = shade == Some(floor);
            if self.player == Some(id) {
                self.player_shine.shaded = shaded;
            } else {
                self.shaded.insert(id, shaded);
            }
        }
    }

    /// The live monsters' AI states, in id order.
    pub fn monster(&self, id: LiveId) -> Option<&MonsterBrain> {
        self.monsters.get(&id)
    }

    pub fn monsters(&self) -> impl Iterator<Item = (&LiveId, &MonsterBrain)> {
        self.monsters.iter()
    }

    /// Whether a monster that is not defeated stands within `reach` of Raziel.
    pub fn monster_within(&self, reach: i64) -> bool {
        let Some(player) = self.player_position() else { return false };
        let near = |at: [i32; 3]| {
            let square: i64 = (0..3).map(|axis| (i64::from(at[axis]) - i64::from(player[axis])).pow(2)).sum();
            square < reach * reach
        };
        self.monsters.iter().any(|(id, brain)| !brain.defeated() && self.live.get(*id).is_ok_and(|live| near(live.position)))
            || self.afar.iter().any(|afar| !afar.down && near(afar.at))
    }

    /// Where a fresh monster is. The creation ground probe takes a floor within
    /// [`GROUND_PROBE_DEPTH`] plus the variant's extra height of the origin,
    /// above or below it (shipped monsters sit up to ~50 units under their
    /// floor). A crawler looks for a wall first.
    fn footing(&self, position: [i32; 3], setup: &MonsterSetup) -> Footing {
        let walls = self.world.monster_walls();
        let reach = GROUND_PROBE_DEPTH + i32::from(setup.variant.probe_height);
        let ground = walls.ground_height(position[0], position[1], position[UP] + reach);
        if setup.model_flags == CRAWLER && ground.is_some() && wall_behind(walls, position, setup.facing).is_some() {
            return Footing::Wall;
        }
        match ground {
            Some(ground) if (position[UP] - ground).abs() <= reach => Footing::Ground,
            _ if self.world.level.water.is_some_and(|water| position[UP] < water) => Footing::Water,
            Some(_) => Footing::Air,
            None => Footing::Nothing,
        }
    }

    /// Attach an actor profile to an already-live object (the bound player).
    ///
    /// The player is bound by [`FrameState::new`] before assets are read, so the
    /// boot pass supplies its profile here once. Returns `true` when the id
    /// resolves and the carrier was attached.
    pub fn attach_actor(&mut self, id: LiveId, profile: ActorProfile) -> bool {
        let Ok(object) = self.live.get_mut(id) else {
            return false;
        };
        object.actor = Some(ActorRuntime::initial(profile));
        true
    }

    /// Defer a despawn to stage 18 of the next tick.
    pub fn queue_despawn(&mut self, id: LiveId) {
        self.despawn_queue.push(id);
    }

    pub fn pending_changes(&self) -> (usize, usize) {
        (self.spawn_queue.len(), self.despawn_queue.len())
    }

    /// Enable or disable the whole interaction layer (`--no-interactions`).
    ///
    /// Disabling clears every open flag and the closed-door collision overlay, so
    /// the run reproduces the pre-interaction digests exactly.
    pub fn set_interactions_enabled(&mut self, enabled: bool) {
        self.interaction.set_enabled(enabled);
    }

    pub fn interactions_enabled(&self) -> bool {
        self.interaction.enabled()
    }

    /// Install the per-placement closed-door collision meshes for the loaded
    /// unit. The simulation never parses game data; `play.rs` builds them from
    /// the shared [`SceneAssets`](crate::engine::scene::SceneAssets) resolver.
    pub fn install_interaction_base(
        &mut self,
        base: BTreeMap<(String, [i32; 3]), CollisionMesh>,
    ) {
        self.interaction.set_base(base);
    }

    /// Install the `--interact-at` fixed-tick schedule.
    pub fn set_interaction_schedule(
        &mut self,
        schedule: Vec<crate::engine::interaction::InteractAt>,
    ) {
        self.interaction.set_schedule(schedule);
    }

    /// Activate the nearest interactable within
    /// [`INTERACT_RADIUS_UNITS`](crate::engine::interaction::INTERACT_RADIUS_UNITS)
    /// of the player (the windowed `E` key).
    pub fn activate_nearest(&mut self, trigger: InteractTrigger) -> Option<InteractOutcome> {
        let player = self.player_position();
        self.interaction
            .activate(&self.live, ActivateTarget::Nearest, player, trigger)
    }

    /// Activate one live slot directly (tests and explicit scripted targets).
    pub fn activate_live(
        &mut self,
        slot: u32,
        generation: Option<u32>,
        trigger: InteractTrigger,
    ) -> Option<InteractOutcome> {
        let player = self.player_position();
        self.interaction.activate(
            &self.live,
            ActivateTarget::Id { slot, generation },
            player,
            trigger,
        )
    }

    /// Drain the activation log so the caller can print one console line each.
    pub fn take_interaction_log(&mut self) -> Vec<InteractOutcome> {
        self.interaction.take_log()
    }

    /// The production digest, including the open interaction state.
    ///
    /// With no door open it is byte-identical to
    /// [`world_state_hash`](crate::engine::determinism::world_state_hash) of
    /// [`Self::world_state`], so `--no-interactions` and any idle run keep the
    /// previous digests.
    pub fn production_digest(&self) -> u64 {
        let state = self.world_state();
        let open = self.interaction.open_ordinals(&self.live);
        world_state_hash_with_interactions(&state, &open)
    }

    /// Canonical world state in the existing determinism fold shape.
    ///
    /// T8 does not change the fold: it reuses [`WorldState`] and
    /// `world_state_hash` as a pure function. T10 owns the CLI digest.
    pub fn world_state(&self) -> WorldState {
        WorldState {
            tick: self.ticks,
            live: self
                .live
                .iter()
                .map(|(_, object)| {
                    let (actor, relation, current, queued, alternate, entry_action) =
                        match &object.actor {
                            Some(runtime) => (
                                1,
                                runtime.relation(),
                                runtime.current(),
                                runtime.queued(),
                                runtime.alternate(),
                                runtime.entry_action(),
                            ),
                            None => (0, 0, 0, 0, None, 0),
                        };
                    WorldEntry {
                        class: object.class.code(),
                        position: object.position,
                        visible: object.visible,
                        actor,
                        relation,
                        current,
                        queued,
                        alternate,
                        entry_action,
                    }
                })
                .collect(),
        }
    }

    /// Advance the fixed clock by `delta` and run every due tick.
    ///
    /// The return value is the number of ticks executed. The count comes from
    /// [`SimClock`] alone; queued input cannot change it.
    pub fn frame(&mut self, delta: Duration) -> Result<usize, FrameError> {
        let batch = self.clock.advance(delta);
        let mut count = 0;
        for tick in batch.ticks() {
            self.cull_to_player();
            self.run_tick(*tick)?;
            count += 1;
            if self.crossing.is_some() || self.passing_away == Some(death::Passing::Over) {
                // The caller changes the unit before anything else moves.
                break;
            }
        }
        Ok(count)
    }

    /// Run the 18 stages once, in documented order, for one fixed tick.
    ///
    /// Input is sampled exactly once here, at the tick boundary (stage 1).
    pub fn run_tick(&mut self, tick: ObjectTick) -> Result<(), FrameError> {
        self.stage_trace.clear();
        for stage in STAGE_ORDER {
            self.stage_trace.push(stage);
            // Nothing goes on while he chooses a power of a glyph.
            if stage == Stage::ScratchReset && (self.tick_passing() || self.tick_ring()) {
                break;
            }
            match stage {
                Stage::Clock => self.stage_clock(tick),
                Stage::ScratchReset => self.stage_scratch_reset(),
                Stage::ScriptUnits => self.stage_script_units(),
                Stage::AudioEmitters => self.stage_audio_emitters(),
                Stage::TimeOfDay => self.stage_time_of_day(),
                Stage::ActivationCull => self.stage_activation_cull(),
                Stage::AnimationTimers => self.stage_animation_timers(),
                Stage::PlayerSolver => self.stage_player_solver(),
                Stage::PlayerMovement => self.stage_player_movement(),
                Stage::PairwiseContact => self.stage_pairwise_contact(),
                Stage::HitList => self.stage_hit_list(),
                Stage::PerObjectTick => self.stage_per_object_tick(),
                Stage::TriggerQuery => self.stage_trigger_query(),
                // Monsters move in stage 12, by their own minds.
                Stage::MovingContact => {}
                Stage::RenderSubmission => self.stage_render_submission(),
                Stage::Streaming => self.stage_streaming(),
                Stage::Particles => self.stage_particles(),
                Stage::PostFrameChanges => self.stage_post_frame_changes()?,
            }
        }
        self.tick_circling();
        self.tick_camera();
        self.ticks = self.ticks.saturating_add(1);
        self.stats.ticks = self.ticks;
        Ok(())
    }

    /// Stage 1 - fixed step: record the tick and sample input at the boundary.
    ///
    /// The interaction layer is registered and its `--interact-at` schedule is
    /// applied here, before any stage reads the live set, so a scripted
    /// activation is a pure function of the global tick index exactly like
    /// `--warp-at`.
    fn stage_clock(&mut self, tick: ObjectTick) {
        self.tick_index = tick.index;
        if self.interaction.enabled() {
            self.interaction.register_live(&self.live);
            let player = self.player_position();
            self.interaction
                .apply_schedule(&self.live, player, tick.index);
        }
        self.pad = self.input_queue.sample();
        let held = self.puppet.is_some() || self.stilled || self.player_held_for > 0;
        self.player_held_for = self.player_held_for.saturating_sub(1);
        self.player_burned = self.player_burned.filter(|_| self.player_held_for > 0).map(|(serial, ticks)| (serial, ticks + 1));
        self.player_stunned = self.player_stunned.filter(|_| self.player_held_for > 0 && self.puppet.is_none()).map(|(serial, ticks)| (serial, ticks + 1));
        self.current_input = if held { InputFrame::NONE } else { self.pad };
    }

    /// Stage 2 - clear the per-frame scratch block.
    fn stage_scratch_reset(&mut self) {
        self.scratch = FrameScratch::default();
    }

    /// Whether this is a unit beside the player's, during its tick.
    pub fn is_beside(&self) -> bool {
        self.guest_view.is_some()
    }

    /// The camera that a script holds, while it holds one.
    pub fn scene_camera(&self) -> Option<SceneView> {
        self.abroad.stage.view()
    }

    /// The name of the unit that the camera of a scene stands in, when it is not
    /// the player's.
    pub fn scene_room(&self) -> Option<&str> {
        self.abroad.stage.eye_in().filter(|name| !name.eq_ignore_ascii_case(&self.world.level.name))
    }

    /// The kind of camera that scripts asked for last.
    pub fn camera_mode(&self) -> i32 {
        self.abroad.stage.mode
    }

    /// The snow, the rain and the fog that scripts ask for.
    pub fn air(&self) -> &crate::engine::weather::Air {
        &self.abroad.stage.air
    }

    /// Whether a scene goes on.
    pub fn in_scene(&self) -> bool {
        self.puppet.is_some() || self.event_runtime.as_ref().is_some_and(|events| events.scenes_running() > 0)
    }

    /// Stage 3 - script/event unit execution.
    ///
    /// The original coordinator runs the realm morph step at the head of this
    /// stage, immediately before the per-unit `Processing unit %s` pass, and only
    /// while a morph is running. Then the unit's monitors look at the world once.
    fn stage_script_units(&mut self) {
        // A unit beside the player's takes the realm from it.
        if self.guest.is_none() && self.realm.step(TICK_TIME_MULT) {
            self.apply_realm_geometry();
            self.shake_pad(Shock::SHIFT);
        }
        if self.guest_view.is_none() {
            if !self.world.morph.holds_time {
                self.day.tick();
            }
            self.hint = self.hint.and_then(|hint| hint.tick(self.world.level.unit_id, self.puppet.is_some() || self.stilled));
            self.note_deeds();
            let view = self.player_view();
            self.advise(&view);
            self.script_place = None;
            if self.event_runtime.is_none() {
                let watched = self.abroad.watched(None, self.player_position().unwrap_or_default());
                let behind = self.follow_view();
                self.abroad.stage.tick(behind, watched);
            }
        }
        // Once a frame, which is two ticks.
        if self.guest_view.is_none() && self.tick_index % 2 == 0 {
            self.abroad.stage.air.tick(self.realm.settled());
        }
        self.tick_gate_surface();
        self.hide_energy();
        self.tick_shade();
        // The scripts begin when everything they name is there.
        if self.spawn_queue.is_empty()
            && let Some(mut events) = self.event_runtime.take()
        {
            events.abroad = std::mem::take(&mut self.abroad);
            events.poll(self);
            self.abroad = std::mem::take(&mut events.abroad);
            self.struck.clear();
            self.gate_awake = events.gate_awake();
            self.hint = events.hint();
            self.script_place = events.to_use();
            self.set_terrain(&self.with_gate(events.terrain()));
            self.raise_water(events.water_rise());
            self.world.morph.moments = events.moments();
            self.world.level.water = events.take_water().or(self.world.level.water);
            for (number, order) in events.take_orders() {
                let Some(id) = events.record_of(number).and_then(|slot| self.cast.who(slot)) else { continue };
                if let Some(turn) = self.switches.get_mut(&id).map(|switch| switch.obey(order)) {
                    self.turn_object(id, turn);
                }
            }
            for (number, order) in events.take_path_orders() {
                let Some(id) = events.record_of(number).and_then(|slot| self.cast.who(slot)) else { continue };
                if self.movers.get_mut(&id).is_some_and(|mover| mover.obey(order)) {
                    self.follow_path(id);
                }
            }
            self.cast.tick();
            for (slot, order) in events.take_cast_orders() {
                self.direct(slot, order);
            }
            self.sound_orders.extend(events.take_sound_orders());
            self.sound_orders.truncate(MAX_SOUND_ORDERS);
            self.music_orders.extend(events.take_music_orders());
            self.music_orders.truncate(MAX_SOUND_ORDERS);
            self.fade.tick();
            self.shake.tick();
            let orders = events.take_player_orders();
            if self.guest_view.is_some() {
                self.asked.extend(orders);
            } else {
                orders.into_iter().for_each(|order| self.obey_scene(order));
            }
            self.event_runtime = Some(events);
        }
        self.tick_switches();
        // What carries him takes him through a doorway too.
        let before = self.player_position();
        self.tick_movers();
        self.set_standing();
        self.tick_blocks();
        self.player_carried = before.filter(|_| self.player_position() != before);
    }

    /// One tick of the moving blocks: each goes on with its move, and Raziel
    /// with the one he holds, until it falls. What he shoves he does not follow.
    fn tick_blocks(&mut self) {
        let stacks: Vec<(LiveId, Vec<LiveId>)> = self.blocks.iter().filter(|(_, block)| block.moving()).map(|(&id, _)| (id, self.stacked_on(id))).collect();
        let moved: Vec<(LiveId, [i32; 3], [i32; 3], bool)> = self
            .blocks
            .iter_mut()
            .filter_map(|(&id, block)| {
                let was = block.base();
                block.tick().map(|(at, over)| (id, was, at, over))
            })
            .collect();
        for (id, was, at, over) in moved {
            let Some(block) = self.blocks.get(&id) else { continue };
            let Ok(object) = self.live.get_mut(id) else { continue };
            (object.position, object.rotation) = block.drawn();
            let solid = Arc::new(block.solid());
            let before = self.solids.insert(id, Arc::clone(&solid));
            let ride = Ride::new((was, [0; 3]), (at, [0; 3]));
            // What is stacked on it goes along, also over an edge and down.
            for &above in stacks.iter().filter(|(under, _)| *under == id).flat_map(|(_, stack)| stack) {
                let (Some(block), Ok(object)) = (self.blocks.get_mut(&above), self.live.get_mut(above)) else { continue };
                block.carry([0, 1, 2].map(|axis| at[axis] - was[axis]));
                object.position = block.drawn().0;
                self.solids.insert(above, Arc::new(block.solid()));
            }
            if let Some(before) = before {
                self.move_monsters(id, [&before, &solid], &ride, true);
            }
            let falls = self.blocks.get(&id).is_some_and(Block::falls);
            let Some(hold) = self.player_hold.as_mut().filter(|hold| hold.block == id && hold.doing == Doing::Moves) else { continue };
            if over {
                hold.now(Doing::Holds, None);
            } else if falls {
                self.player_hold = None;
            }
            if let Some(player) = self.player.and_then(|player| self.live.get_mut(player).ok()) {
                player.position[0] += at[0] - was[0];
                player.position[1] += at[1] - was[1];
            }
        }
    }

    /// The blocks that stand on this one, from the lowest up.
    fn stacked_on(&self, id: LiveId) -> Vec<LiveId> {
        let on = |under: LiveId| {
            let under = self.blocks.get(&under)?;
            self.blocks.iter().find(|(id, block)| !self.cast.away(**id) && under.carries(block.base())).map(|(&id, _)| id)
        };
        std::iter::successors(on(id), |&under| on(under)).take(self.blocks.len()).collect()
    }

    /// What stands solid apart from `but`. What a script took away does not.
    fn solids_but(&self, but: LiveId) -> impl Iterator<Item = &CollisionMesh> {
        self.solids.iter().filter(move |(id, _)| **id != but && !self.cast.away(**id)).map(|(_, solid)| solid.as_ref())
    }

    /// Where a block at `at` can go along `axis`: the highest floor ahead, of
    /// the level or the top of another block, with nothing of either in the
    /// way. No block may move while another does.
    fn block_way(&self, id: LiveId, at: [i32; 3], axis: [i32; 2]) -> blocks::Way {
        let others = || self.solids_but(id);
        let walls = self.world.walls_by_a_block(Who::Block, &self.room_vertices());
        let collision = walls.as_ref();
        let clear = blocks::clear_ahead(at, axis, collision) && others().all(|solid| blocks::clear_ahead(at, axis, solid));
        // What is stacked on it goes with it, and needs its way free too.
        let stack = self.stacked_on(id);
        let free = stack.iter().filter_map(|above| Some((above, self.blocks.get(above)?.base()))).all(|(&above, at)| {
            std::iter::once(collision).chain(self.solids_but(above)).all(|solid| blocks::clear_stacked(at, axis, solid))
        });
        if self.blocks.values().any(Block::moving) || !clear || !free {
            return blocks::Way::Shut;
        }
        let ground = others().chain([collision]).filter_map(|mesh| blocks::ground_ahead(at, axis, mesh)).max();
        let way = if ground.is_none() { self.way_beyond(at, axis) } else { blocks::Way::of(at, ground) };
        // A live monster ahead is pushed on, and needs room too.
        let mut live = self.monsters.iter().filter(|(id, brain)| !brain.is_dead() && !self.cast.away(**id)).filter_map(|(&id, _)| self.live.get(id).ok());
        let stopped = matches!(way, blocks::Way::Plain(_))
            && live.any(|monster| monster.visible && blocks::in_next_square(at, axis, monster.position))
            && !others().chain([collision]).all(|solid| blocks::clear_past_creature(at, axis, solid));
        if stopped { blocks::Way::Shut } else { way }
    }

    /// Raziel and the blocks (`docs/notes/push-blocks.md`): the button takes
    /// hold of one in front of him, and a tap of it shoves that one a square away.
    /// While he holds it, forward pushes it, back pulls it and the sides move it
    /// one square across; a push where the floor ends shoves it over the edge.
    /// Letting go of the button lets go of it. Returns the world step while he
    /// has one.
    fn tick_hold(&mut self, player: LiveId) -> Option<[i32; 2]> {
        let at = self.player_position()?;
        if let Some(mut hold) = self.player_hold {
            hold.ticks += 1;
            if hold.struck() {
                // His blow plays out; the block rolls on by itself.
                let ticks = if hold.path == Some(blocks::TIP_PATH) { self.player_moves.tip_ticks } else { self.player_moves.flip_ticks };
                self.player_hold = (hold.ticks < ticks).then_some(hold);
                return Some([0; 2]);
            }
            let Some(block_at) = self.blocks.get(&hold.block).map(Block::base) else {
                self.player_hold = None;
                return Some([0; 2]);
            };
            // He can lean only on one at his height; a shove needs less.
            let held = self.current_input.is_held(InputButton::Action) && (block_at[UP] - at[UP]).abs() <= blocks::FLIP_HEIGHT;
            if hold.doing == Doing::Takes && hold.ticks >= self.player_moves.grab_ticks {
                if held { hold.now(Doing::Leans, None) } else { hold.now(Doing::Shoves { tapped: true }, Some(blocks::EDGE_PATH)) }
            }
            if let Doing::Shoves { tapped } = hold.doing {
                let refused = tapped && hold.ticks == blocks::SHOVE_AT && !self.shove(hold.block, block_at, blocks::path_axis(blocks::EDGE_PATH, hold.toward));
                let over = hold.ticks >= self.player_moves.shove_ticks && !(tapped && hold.ticks <= blocks::SHOVE_AT);
                self.player_hold = (!refused && !over).then_some(hold);
                return Some([0; 2]);
            }
            if matches!(hold.doing, Doing::Leans | Doing::Holds) && !held {
                self.player_hold = None;
                return Some([0; 2]);
            }
            if hold.doing == Doing::Leans && hold.ticks >= self.player_moves.lean_ticks {
                hold.now(Doing::Holds, None);
            }
            let path = match self.own_way() {
                [_, 1] => Some(blocks::PUSH_PATH),
                [_, -1] => Some(blocks::PULL_PATH),
                [1, _] => Some(blocks::RIGHT_PATH),
                [-1, _] => Some(blocks::LEFT_PATH),
                _ => None,
            };
            if let (Doing::Holds, Some(path)) = (hold.doing, path) {
                let axis = blocks::path_axis(path, hold.toward);
                // Unless he pushes, he steps a square along with it himself.
                let his_way = path == blocks::PUSH_PATH || {
                    let walls = self.world.walls_by_a_block(Who::Mover, &self.room_vertices());
                    // The other blocks stop him too, and he can stand on them.
                    let meshes: Vec<&CollisionMesh> = self.solids_but(hold.block).chain([walls.as_ref()]).collect();
                    let (clear, floor) = blocks::he_goes(at, axis, meshes.iter().copied());
                    clear && (floor || self.steps_beyond(at, axis))
                };
                let start = match self.block_way(hold.block, block_at, axis) {
                    blocks::Way::Plain(floor) => Some((path, floor)),
                    blocks::Way::Edge(floor) if path == blocks::PUSH_PATH => Some((blocks::EDGE_PATH, floor)),
                    blocks::Way::Edge(floor) if path == blocks::PULL_PATH => Some((path, floor)),
                    _ => None,
                };
                if let Some((path, floor)) = start.filter(|_| his_way)
                    && self.blocks.get_mut(&hold.block).is_some_and(|block| block.start(block_at, axis, path, floor))
                {
                    hold.now(if path == blocks::EDGE_PATH { Doing::Shoves { tapped: false } } else { Doing::Moves }, Some(path));
                }
            }
            self.player_hold = Some(hold);
            return Some([0; 2]);
        }
        if !self.current_input.is_pressed(InputButton::Action) || self.is_low() || self.player_swing.is_some() {
            return None;
        }
        if self.is_laden() {
            return None;
        }
        let (id, place) = self.block_in_front(at, blocks::PUSHED, blocks::GRAB_REACH, blocks::GRAB_HEIGHT)?;
        let toward = self.stand_at(player, place);
        self.player_hold = Some(Hold::new(id, toward));
        Some([0; 2])
    }

    /// The nearest block of `kind` that stands still in front of Raziel at
    /// `at`, nearer than `reach` and at most `height` above or below, and the
    /// middle of its base.
    fn block_in_front(&self, at: [i32; 3], kind: u16, reach: i64, height: i32) -> Option<(LiveId, [i32; 3])> {
        // The model looks along -y, Raziel's angle 0 along +x.
        let facing = i64::from(self.player_facing.unwrap_or(1024));
        let near = |(&id, block): (&LiveId, &Block)| {
            let place = Some(block.base()).filter(|_| !block.moving() && block.kind & kind != 0)?;
            let (dx, dy) = (i64::from(place[0] - at[0]), i64::from(place[1] - at[1]));
            let distance = ((dx * dx + dy * dy) as f64).sqrt() as i64;
            let toward = ((dy as f64).atan2(dx as f64) * 2048.0 / std::f64::consts::PI) as i64;
            let off = (toward - facing).rem_euclid(4096);
            let off = off.min(4096 - off);
            (distance < reach && (place[2] - at[2]).abs() <= height && off < blocks::GRAB_ANGLE).then_some((distance, id, place))
        };
        self.blocks.iter().filter(|(id, _)| self.reaches_things() && !self.cast.away(**id)).filter_map(near).min().map(|(_, id, place)| (id, place))
    }

    /// Put Raziel at his distance from the side of a block he is at, facing
    /// it. Returns the axis from the block to him.
    fn stand_at(&mut self, player: LiveId, place: [i32; 3]) -> [i32; 2] {
        let Some(at) = self.player_position() else { return [0, -1] };
        let toward = blocks::face_toward(place, at);
        if let Ok(object) = self.live.get_mut(player) {
            object.position = [place[0] + toward[0] * blocks::HOLD_AT, place[1] + toward[1] * blocks::HOLD_AT, at[2]];
        }
        // He faces the block: against the side's way out.
        self.player_facing = Some(match toward {
            [1, 0] => 2048,
            [-1, 0] => 0,
            [0, 1] => 3072,
            _ => 1024,
        });
        toward
    }

    /// A blow that lands on a block that rolls over, before the last one of a
    /// combo, rolls it a square away from him (`docs/notes/push-blocks.md`).
    fn strike_blocks(&mut self) {
        let (Some(player), Some(at)) = (self.player, self.player_position()) else { return };
        let third = self.player_swing.as_ref().is_none_or(|swing| swing.step() >= 2);
        if third || self.open_hands().is_empty() {
            return;
        }
        let Some((id, place)) = self.block_in_front(at, blocks::FLIPPED, blocks::FLIP_REACH, blocks::FLIP_HEIGHT) else { return };
        // A block with another on top does not roll.
        if self.blocks.iter().any(|(other, block)| *other != id && self.blocks[&id].carries(block.base())) {
            return;
        }
        let toward = blocks::face_toward(place, at);
        let axis = blocks::path_axis(blocks::FLIP_PATH, toward);
        let walls = self.world.walls_by_a_block(Who::Block, &self.room_vertices());
        let meshes: Vec<&CollisionMesh> = self.solids_but(id).chain([walls.as_ref()]).collect();
        let room = |over_edge: bool| meshes.iter().all(|mesh| blocks::room_to_roll(place, axis, over_edge, mesh));
        let (path, floor) = match self.block_way(id, place, axis) {
            blocks::Way::Plain(floor) if room(false) => (blocks::FLIP_PATH, floor),
            blocks::Way::Edge(floor) if room(true) => (blocks::FLIP_FALL_PATH, floor),
            blocks::Way::Shut if !self.blocks.values().any(Block::moving) => {
                let Some(floor) = blocks::floor_up(place, axis, meshes.iter().copied()) else { return };
                (blocks::TIP_PATH, floor)
            }
            _ => return,
        };
        drop(meshes);
        drop(walls);
        if !self.blocks.get_mut(&id).is_some_and(|block| block.start(place, axis, path, floor)) {
            return;
        }
        let _ = self.land();
        self.player_swing = None;
        let toward = self.stand_at(player, place);
        let serial = self.player_hold.map_or(0, |hold| hold.serial) + 1;
        self.player_hold = Some(Hold { doing: Doing::Strikes, path: Some(path), serial, ..Hold::new(id, toward) });
    }

    /// One tick of the objects that move along a path. Those of the other
    /// realm stand still: a door that is closing stays open for a spectral
    /// Raziel.
    fn tick_movers(&mut self) {
        let realm = self.realm;
        let time = |mover: &Mover| i64::from(TICK_TIME_MULT) * mover.pace(&realm) >> 12;
        let moved: Vec<LiveId> = self.movers.iter_mut().filter_map(|(&id, mover)| mover.tick(time(mover)).then_some(id)).collect();
        self.despawn_queue.extend(self.movers.iter().filter(|(_, mover)| mover.is_gone()).map(|(id, _)| *id));
        for id in moved {
            self.follow_path(id);
        }
    }

    /// What an object on a path is solid with, where it is now.
    fn set_solid(&mut self, id: LiveId) {
        if let (Some(mover), Ok(object)) = (self.movers.get(&id), self.live.get(id))
            && !mover.shape.is_empty()
        {
            self.solids.insert(id, Arc::new(mover.solid(object.position, object.rotation)));
        }
    }

    /// What stands fixed is solid where it is, and as its clip has it.
    fn set_standing(&mut self) {
        let mut rides = None;
        for (&id, touch) in &mut self.touches {
            let (Some(stands), Ok(object)) = (&mut touch.stands, self.live.get(id)) else { continue };
            let playing = self.cast.part(id).and_then(|part| part.playing.as_ref()).filter(|playing| playing.clip.host.is_none());
            let clip = playing.map_or((0, 0, false), |playing| (playing.clip.clip, u64::from(playing.clip.start) + playing.ticks * CLIP_UNITS, playing.clip.looping));
            let time = touch.moves.get(clip.0).map(|shape| (clip.0, shape.time(clip.1, clip.2)));
            let now = (object.position, object.rotation, time);
            if *stands == now {
                continue;
            }
            let was = std::mem::replace(stands, now);
            let shape = touch.shape_at(time);
            self.solids.insert(id, Arc::new(crate::engine::movers::solid(&shape, now.0, now.1)));
            if self.player_rides == Some(id) && touch.takes_along {
                rides = Some((touch.shape_at(was.2), was, shape, now));
            }
        }
        let Some((before, was, shape, now)) = rides else { return };
        let Some(at) = self.player_position() else { return };
        let exact = self.player_rests.filter(|has| has.0 == at).map_or(at.map(|axis| axis as f32), |has| has.1);
        let Some((exact, turn)) = crate::engine::movers::carried(exact, (&before, was.0, was.1), (&shape, now.0, now.1)) else { return };
        let goes = exact.map(|axis| axis.round() as i32);
        self.player_rests = Some((goes, exact));
        if let Some(player) = self.player.and_then(|player| self.live.get_mut(player).ok()) {
            player.position = goes;
        }
        self.player_facing = self.player_facing.map(|facing| (facing + turn) & 0xfff);
    }

    /// The objects that move along a path.
    pub fn movers(&self) -> &BTreeMap<LiveId, Mover> {
        &self.movers
    }

    /// One tick of the doors and switches.
    fn tick_switches(&mut self) {
        let player = self.player_position().or(self.guest.map(|guest| guest.position));
        for (&id, switch) in &mut self.switches {
            let Ok(object) = self.live.get(id) else { continue };
            let clear = player.is_none_or(|player| perception::relative(object.position, 0, player).0 > DOORWAY_DEPTH);
            switch.tick(clear);
            self.interaction.set_passable(id, switch.passable());
        }
    }

    fn turn_object(&mut self, id: LiveId, turn: i16) {
        if let Ok(object) = self.live.get_mut(id) {
            object.rotation[2] = object.rotation[2].wrapping_add(turn);
        }
    }

    /// The unit's doors and switches.
    pub fn switches(&self) -> &BTreeMap<LiveId, Switch> {
        &self.switches
    }

    pub fn fixtures(&self) -> &BTreeMap<LiveId, Arc<crate::switch_data::Fixture>> {
        &self.fixtures
    }

    /// The fixtures he used, and how many ticks ago.
    pub fn used_fixtures(&self) -> &BTreeMap<LiveId, u32> {
        &self.used_fixtures
    }

    /// The Soul Reaver on his arm.
    pub fn reaver(&self) -> Option<&Reaver> {
        self.reaver.as_ref()
    }

    /// Its kind while he can strike with it.
    pub fn blade(&self) -> Option<u8> {
        self.reaver.as_ref().filter(|reaver| reaver.out() && self.player_held.is_none()).map(Reaver::kind)
    }

    /// The monster that he is finishing with it.
    pub fn torn(&self) -> Option<LiveId> {
        self.player_stab.as_ref().filter(|stab| stab.means == Means::Reaver && !stab.fails).map(|stab| stab.monster)
    }

    /// A blow in the material realm takes it away until he is whole again
    /// (`docs/notes/soul-reaver.md`).
    fn reaver_goes(&mut self) {
        if self.realm.player_plane() == crate::engine::realm::Plane::Material
            && let Some(reaver) = &mut self.reaver
        {
            reaver.turn_into(reaver::MATERIAL);
        }
    }

    /// It is out while his hands are empty: always in the spectral realm, and in
    /// the material one with all his health, which it then keeps.
    fn tick_reaver(&mut self, plane: crate::engine::realm::Plane) {
        self.player_health.kept = self.player_abilities & reaver::REAVER != 0;
        if !self.player_health.kept {
            self.reaver = None;
            return;
        }
        if self.reaver.is_none() {
            self.player_abilities |= reaver::GIVES;
            self.player_health.fill(plane);
        }
        let whole = plane == crate::engine::realm::Plane::Spectral || self.player_health.is_full(plane);
        let out = whole && self.player_held.is_none();
        let wet = self.world.level.water.zip(self.player_position()).is_some_and(|(water, at)| at[UP] + self.player_moves.wrist < water);
        let aims = self.player_force.is_some() && self.player_shot;
        let arm = if self.player_held.is_some() || self.player_climb.is_some() {
            reaver::Arm::Busy
        } else if self.player_idle > 0 {
            reaver::Arm::Rests
        } else {
            reaver::Arm::Free
        };
        let reaver = self.reaver.get_or_insert_with(|| Reaver::new(plane));
        reaver.tick(out, plane, wet);
        reaver.charge(aims && out);
        reaver.on(arm);
        let shake = reaver.shake();
        shake.into_iter().for_each(|shock| self.shake_pad(shock));
    }

    /// What he holds, as a fixture asks for it: his bare hands are his kinds of
    /// the Soul Reaver too while he is whole.
    fn holds(&self) -> u16 {
        use crate::switch_data::{TAKES_LIT, TAKES_NOTHING, TAKES_REAVER, TAKES_UNLIT};
        if self.player_held.is_some() {
            let Some(weapon) = self.held_weapon() else { return 0 };
            return if weapon.spent() { TAKES_UNLIT } else if weapon.sets_fire() { TAKES_LIT } else { 0 };
        }
        let Some(reaver) = self.reaver.filter(|_| self.player_health.is_full(self.realm.player_plane())) else { return TAKES_NOTHING };
        let kinds = (self.player_abilities >> 9) as u16 & TAKES_REAVER;
        TAKES_NOTHING | kinds | if reaver.kind() == reaver::FIRE { TAKES_LIT } else { 0 }
    }

    /// What using a fixture does, at that time of his clip.
    fn work_fixture(&mut self, target: LiveId, way: usize, beyond: Option<String>) {
        use crate::switch_data::{LIGHTS, PULLS, TAKES_REAVER};
        let fixture = match &beyond {
            Some(unit) => self.beyond.iter().find(|found| found.id == target && found.unit.as_ref() == Some(unit)).map(|found| Arc::clone(&found.fixture)),
            None => self.fixtures.get(&target).cloned(),
        };
        let Some(fixture) = fixture else { return };
        let used = &fixture.ways[way];
        match beyond {
            Some(unit) => self.worked_beyond = Some((unit, target, way)),
            None => self.mark_fixture(target, way),
        }
        if used.takes & TAKES_REAVER != 0 {
            // A fire sets the Soul Reaver on fire.
            if let (Some(reaver), 1 | 2 | 6) = (&mut self.reaver, used.does) {
                reaver.turn_into(used.does as u8);
            }
        } else if let (PULLS, Some(weapon)) = (used.does, &fixture.weapon) {
            self.fixtures.remove(&target);
            self.weapons.insert(target, weapon.clone());
            self.player_held = Some(target);
        } else if let (LIGHTS, Some(torch)) = (used.does, self.player_held.and_then(|held| self.weapons.get_mut(&held))) {
            torch.lit = true;
        }
    }

    /// Doors and switches Raziel has used.
    pub fn player_swims(&self) -> bool {
        self.player_swim.is_some()
    }

    pub fn player_uses(&self) -> u64 {
        self.player_uses
    }

    /// The object whose clip Raziel plays with his own body.
    pub fn player_borrows(&self) -> Option<&str> {
        if self.egg_holds_him() {
            return Some(crate::engine::zephon::EGG);
        }
        if self.player_burned.is_some() {
            return Some("kain");
        }
        self.player_use.as_ref().filter(|used| used.borrows()).map(|used| used.lender.as_str())
    }

    /// Water puts a torch out.
    fn douse_torches(&mut self) {
        let Some(water) = self.world.level.water else { return };
        for (&id, torch) in self.weapons.iter_mut().filter(|(_, weapon)| weapon.sets_fire()) {
            if self.live.get(id).is_ok_and(|object| object.position[UP] < water) {
                (torch.lit, torch.glow) = (false, 0);
            }
        }
    }

    /// The torch in his hand takes the light, and it keeps it when he lets go.
    fn tick_torches(&mut self) {
        if let Some(held) = self.player_held
            && let Some(torch) = self.weapons.get_mut(&held).filter(|torch| torch.lit && torch.light.is_some())
        {
            torch.glow = torch.glow.max(1);
            self.shining = Some(held);
        }
        self.weapons.values_mut().for_each(crate::engine::weapons::Weapon::smoulder);
        self.shining = self.shining.filter(|id| self.live.get(*id).is_ok() && self.weapons.get(id).is_some_and(|torch| torch.glow > 0));
    }

    /// The one light that shines is in another unit, or its unit is gone.
    pub fn stop_shining(&mut self) {
        self.shining = None;
    }

    /// The torch that lights what is around it, its light and how much of it.
    pub fn shining(&self) -> Option<(LiveId, &crate::engine::torchlight::Light, i32)> {
        let torch = self.weapons.get(&self.shining?)?;
        Some((self.shining?, torch.light.as_ref()?, torch.glow))
    }

    /// Raziel's use of a door or a switch (`docs/notes/physical-objects.md`).
    /// The button uses what he has in front of him; with nothing there it is an
    /// attack. Returns the world step of the clip while it holds him.
    fn tick_use(&mut self, player: LiveId) -> Option<[i32; 2]> {
        if !self.player_grounded || self.player_jump.is_some() || self.player_health.dying() {
            (self.player_use, self.player_hold) = (None, None);
            self.leave_gate();
            return None;
        }
        if self.gate().is_some() {
            return self.tick_gate(player);
        }
        // Holding a block comes first, as in the original.
        if self.player_use.is_none()
            && let Some(step) = self.tick_hold(player)
        {
            return Some(step);
        }
        if let Some(used) = self.player_use.as_mut() {
            // A blow makes him let go of a lever, and he feels it then.
            let held = self.current_input.is_held(InputButton::Action) && self.blow_waits.is_none();
            let tick = used.tick(held);
            let (target, way, beyond) = (used.target(), used.way(), used.beyond.clone());
            if tick.lets_go {
                match beyond.clone() {
                    None => self.put_switch(target, beyond::Handled::LetGo),
                    Some(unit) => self.worked_switches.push((unit, target, beyond::Handled::LetGo)),
                }
            }
            if tick.acts {
                self.work_fixture(target, way, beyond);
            }
            if tick.over {
                self.player_use = None;
            }
            return Some(self.carry(tick.travel));
        }
        let pressed = self.current_input.is_pressed(InputButton::Action);
        if !pressed || self.is_low() || self.player_swing.is_some() {
            return None;
        }
        let at = self.player_position()?;
        // The model looks along -y, Raziel's angle 0 along +x.
        let facing = (self.player_facing.unwrap_or(1024) + 0x400) & 0xfff;
        // Doors and switches come before what he works with what he holds.
        let own = self.switch_in_reach(at).filter(|_| !self.is_laden());
        let than = own.map(|(distance, _)| distance);
        let switches = own.is_some() || !self.is_laden() && self.switch_beyond(at, facing, than).is_some();
        if !switches && let Some((found, way)) = self.fixture_in_reach(at, facing) {
            let toward = match found.fixture.squared {
                true => i64::from(found.yaw) + 0x400,
                false => perception::facing_toward(at, found.at) - 0x400,
            };
            let stands = step_ahead(found.at, toward + 0x800, found.fixture.stand);
            self.player_uses += 1;
            let mut used = Use::work(found.id, &found.name, &found.fixture, way, self.player_uses);
            used.beyond = found.unit;
            self.player_use = Some(used);
            self.player_carry = [0; 2];
            self.player_facing = Some(toward & 0xfff);
            if let Ok(object) = self.live.get_mut(player) {
                object.position = [stands[0], stands[1], at[UP]];
            }
            return Some([0; 2]);
        }
        if switches && let Some((used, stands, toward)) = self.use_beyond(at, facing, than) {
            (self.player_use, self.player_carry) = (Some(used), [0; 2]);
            self.player_uses += 1;
            self.player_facing = Some((toward - 0x400) & 0xfff);
            if let Ok(object) = self.live.get_mut(player) {
                object.position = stands;
            }
            return Some([0; 2]);
        }
        let Some((_, id)) = own else { return self.tick_gate(player) };
        let object = self.live.get(id).ok()?;
        let (name, place, yaw) = (object.name.clone(), object.position, object.rotation[2]);
        let switch = self.switches.get_mut(&id)?;
        let (used, stands, facing, turn) = Use::begin(id, &name, place, yaw, switch, at, self.player_uses + 1)?;
        (self.player_use, self.player_carry) = (Some(used), [0; 2]);
        self.player_uses += 1;
        self.turn_object(id, turn);
        self.player_facing = Some((facing - 0x400) & 0xfff);
        if let Ok(object) = self.live.get_mut(player) {
            object.position = stands;
        }
        self.interaction.set_passable(id, self.switches.get(&id).is_some_and(Switch::passable));
        Some([0; 2])
    }

    /// Raziel is in material, with no swim ability (the game starts without
    /// it), and his bone 1 is deeper than [`SWIM_DEPTH`] under the unit's
    /// water. The water is not there while the world morphs.
    fn in_deep_water(&self, plane: crate::engine::realm::Plane) -> bool {
        self.player_abilities & climb::SWIM == 0 && self.deep_water(plane)
    }

    fn deep_water(&self, plane: crate::engine::realm::Plane) -> bool {
        let (Some(water), Some(at)) = (self.world.level.water, self.player_position()) else {
            return false;
        };
        plane == crate::engine::realm::Plane::Material
            && self.realm.morph_time() == crate::engine::realm::MORPH_DONE
            && !self.player_health.dying()
            && at[UP] + self.player_moves.pelvis - water < -SWIM_DEPTH
    }

    fn floats(&self) -> bool {
        self.player_swim.as_ref().is_some_and(crate::engine::swim::Swim::floats)
    }

    /// He uses his hands no more.
    fn drops_his_hands(&mut self) {
        (self.player_toss, self.player_force, self.player_look, self.player_devour) = (None, None, None, None);
    }

    /// Under water the throw button aims what he has, as on the ground. He hangs there
    /// while it lasts, and his body lies as his camera looks. Returns whether he does it.
    fn tick_swim_toss(&mut self, player: LiveId, swims: &crate::player_moves::Swims) -> bool {
        let (aimed, down) = (self.player_toss.is_some(), self.view_down());
        if !self.tick_toss() {
            return false;
        }
        if !aimed {
            (self.player_look, self.player_devour) = (None, None);
            self.player_swim.iter_mut().for_each(|swim| swim.aims(swims, down));
        } else if self.player_toss.is_none() {
            self.player_swim.iter_mut().for_each(|swim| swim.aimed(swims));
        }
        self.player_swim.iter_mut().for_each(|swim| swim.goes_on(swims));
        self.tick_look();
        self.place_swimmer(player);
        true
    }

    fn place_swimmer(&mut self, player: LiveId) {
        let Some((root, pitch, yaw)) = self.player_swim.as_ref().map(|swim| (swim.root(self.player_moves.pelvis), swim.pitch as f32, swim.facing as f32)) else { return };
        self.set_player_at(player, root);
        self.player_yaw = Some(pose::rotation_from_binary_angles(pitch, 0.0, yaw));
    }

    /// The swim clip playing (`swim.rs`).
    fn swim_clip(&self) -> Option<PlayerClip> {
        let (swims, swim) = (self.player_moves.swims.as_ref()?, self.player_swim.as_ref()?);
        let gait = swim.stroke.gait(swims);
        let clip = PlayerClip::looped(gait.clips[0], gait.blend);
        // His hands do something else meanwhile.
        let throws = self.player_toss.as_ref().map(|toss| (toss.gait(), toss.gait().blend, toss.play.serial()));
        let hands = throws.or_else(|| {
            let (devours, devour) = self.player_moves.devours.as_ref().zip(self.player_devour.as_ref())?;
            Some((devour.stage.gait(devours), devour.blend, devour.play.serial()))
        });
        let chest = hands.map(|(gait, blend, serial)| Chest { clip: gait.clips[1], blend, looping: gait.looping, serial });
        let paced = Some(Paced { first: 0, clock: swim.clock() });
        Some(PlayerClip { serial: swim.play.serial(), sections: Some(gait.clips), chest, paced, ..clip })
    }

    /// How deep his bone 1 is, for the scripts.
    fn water_word(&self) -> i32 {
        use crate::engine::swim::TREAD_DEPTH;
        let under = self.world.level.water.zip(self.player_position()).map(|(water, at)| water - at[UP] - self.player_moves.pelvis);
        match under {
            Some(under) if under > SWIM_DEPTH => PlayerView::DEEP,
            Some(under) if (1..TREAD_DEPTH).contains(&under) => PlayerView::AT_SURFACE,
            Some(under) if under >= 0 => 0,
            _ => PlayerView::OVER_WATER,
        }
    }

    /// Swimming (`docs/notes/swimming.md`): with the swim ability, in
    /// material, deep water takes him in. Returns whether he swims this tick.
    fn tick_swim(&mut self, player: LiveId, plane: crate::engine::realm::Plane) -> bool {
        use crate::engine::swim::{Buttons, Out, Swim};
        let moves = Arc::clone(&self.player_moves);
        // Swimming on into a unit without water he comes out of it.
        let water = self.world.level.water.or(self.player_swim.as_ref().map(|_| crate::engine::swim::NO_WATER));
        let (Some(swims), Some(water)) = (moves.swims.as_ref(), water) else {
            self.player_swim = None;
            return false;
        };
        let facing = self.player_facing.unwrap_or(1024);
        let goes_on = plane == crate::engine::realm::Plane::Material && !self.player_health.dying();
        if goes_on && self.floats() && self.tick_swim_toss(player, swims) {
            return true;
        }
        let mut swim = match self.player_swim.take() {
            Some(swim) if goes_on => swim,
            Some(_) => {
                self.drops_his_hands();
                self.player_jump = Some(PlayerJump::Air { speed: 0, angle: facing, control: 0 });
                return false;
            }
            // Something heavy in his hands takes him to the bottom.
            None if self.held_weapon().is_some_and(|weapon| weapon.class == crate::engine::weapons::HEAVY) => return false,
            None if self.player_abilities & climb::SWIM != 0 && self.deep_water(plane) => {
                let Some(at) = self.player_position() else { return false };
                let speed = match self.player_jump {
                    Some(PlayerJump::Air { speed, .. }) => speed,
                    _ => 0,
                };
                let pelvis = [at[0], at[1], at[UP] + moves.pelvis];
                (self.player_jump, self.player_crouching, self.player_air_clip) = (None, false, None);
                self.drops_his_hands();
                Swim::sink(swims, pelvis, facing, speed, self.player_vertical_velocity)
            }
            None => return false,
        };
        let buttons = Buttons {
            stick: self.current_input.stick(),
            jump_pressed: self.current_input.is_pressed(InputButton::Jump),
            jump_held: self.current_input.is_held(InputButton::Jump),
            crouch_pressed: self.current_input.is_pressed(InputButton::Crouch),
            crouch_held: self.current_input.is_held(InputButton::Crouch),
            sneak_pressed: self.current_input.is_pressed(InputButton::Sneak),
            sneak_held: self.current_input.is_held(InputButton::Sneak),
        };
        let solids = self.solids.iter().filter(|(id, _)| !self.cast.away(**id)).map(|(_, solid)| solid.as_ref());
        let walls: Vec<_> = [&self.world.collision, &self.walls_beyond].into_iter().chain(solids).collect();
        self.player_swam = Some(swim.pelvis());
        let out = swim.tick(swims, buttons, water, &walls);
        self.set_player_at(player, swim.root(moves.pelvis));
        self.player_facing = Some(swim.facing);
        let (pitch, yaw) = (swim.pitch as f32, swim.facing as f32);
        self.player_yaw = Some(pose::rotation_from_binary_angles(pitch, 0.0, yaw));
        self.player_yaw_binary = Some(yaw);
        (self.player_grounded, self.player_vertical_velocity, self.player_moving, self.player_idle) = (false, 0, false, 0);
        match out {
            Out::Swims => self.player_swim = Some(swim),
            Out::Falls(rise) => {
                // The fall state with clip 35.
                self.player_jump = Some(PlayerJump::Air { speed: 0, angle: swim.facing, control: 0 });
                self.player_vertical_velocity = rise;
                self.player_air_clip = Some(PlayerClip::once(35, 0));
            }
            Out::Leaps => {
                // Gravity, 21 forward and 195 up, and the fall clip 35.
                let [forward, up] = crate::engine::swim::LEAP;
                self.player_jump = Some(PlayerJump::Air { speed: forward, angle: swim.facing, control: JumpKind::Standing.takeoff().2 });
                self.player_vertical_velocity = up;
                self.player_air_clip = Some(PlayerClip::once(35, 0));
                self.player_yaw = Some(pose::rotation_from_binary_angles(0.0, 0.0, yaw));
            }
            // The idle state: he stands on the floor.
            Out::Stands => self.player_yaw = Some(pose::rotation_from_binary_angles(0.0, 0.0, yaw)),
        }
        // His legs swim on while he sucks souls. He stops where he leaves the deep.
        if !self.floats() || !self.tick_devour() {
            self.player_devour = None;
        }
        self.tick_look();
        true
    }

    /// One tick of his walk toward `target`, the stick's direction
    /// (`docs/notes/raziel-animation.md` §3c). Returns the world step.
    ///
    /// - Standing, a stick more than `0x200` off his facing turns him on the
    ///   spot (clip 53 to his left, 54 to his right) until he faces it; one
    ///   nearer starts the walk with its own clip and root motion.
    /// - Walking, the move state turns toward the stick at its rate and pushes
    ///   the root forward along the facing (60 per frame for a key).
    /// - Letting go stops the walk with its clip; letting go while starting
    ///   stands him still, and the stick while stopping starts again.
    /// - With the sneak button, or else crouched, the clip carries him at once
    ///   and wherever the stick points; letting go stands him still or leaves
    ///   him crouched.
    fn stride_step(&mut self, target: Option<i64>) -> Option<[i32; 2]> {
        let moves = Arc::clone(&self.player_moves);
        let Some(gaits) = moves.gaits.as_ref() else {
            self.stride = if target.is_some() { Stride::Walk } else { Stride::Still };
            return target.map(|target| self.walk_toward(target, ground_forward_per_frame(KEYBOARD_MAGNITUDE)));
        };
        let magnitude = stick_magnitude(self.current_input.stick());
        let part_way = magnitude < KEYBOARD_MAGNITUDE;
        let facing = self.player_facing.or(target).unwrap_or(1024);
        // With something heavy he walks on the bottom.
        let drags = self.player_abilities & climb::SWIM != 0 && self.deep_water(self.realm.player_plane());
        let mut play = |gait: &crate::player_moves::Gait| {
            self.strides += 1;
            Play::new(gait.clips[0], &gait.motion, gait.looping, self.strides)
        };
        let input = self.current_input;
        let held = [InputButton::Sneak, InputButton::Crouch].map(|button| input.is_held(button));
        let creeps = (held != [false; 2]).then_some(!held[0]);
        let creep = |low: bool| if low { &gaits.crouch } else { &gaits.sneak };
        let mut stride = match (self.stride, target) {
            (Stride::Creep { .. }, Some(_)) if creeps.is_none() => {
                self.strides += 1;
                Stride::Pace(Pace::new(magnitude, if part_way { SLOW_BLEND } else { 0 }, self.strides))
            }
            (stride @ Stride::Creep { low, .. }, Some(_)) if creeps == Some(low) => stride,
            (Stride::Creep { low, .. }, None) => {
                self.player_crouching = low && held[1];
                Stride::Still
            }
            (Stride::Walk | Stride::Pace(_) | Stride::Creep { .. }, Some(_)) if creeps.is_some() => {
                Stride::Creep { low: !held[0], play: play(creep(!held[0])) }
            }
            (Stride::Still | Stride::Start(_) | Stride::Stop(_), Some(_)) if held[0] => Stride::Creep { low: false, play: play(creep(false)) },
            (Stride::Start(_), Some(_)) if input.is_pressed(InputButton::Crouch) => Stride::Creep { low: true, play: play(creep(true)) },
            (Stride::Still, Some(target)) if angle_diff(facing, target).abs() > TURN_ON_THE_SPOT => {
                let side = usize::from(angle_diff(facing, target) < 0);
                Stride::Turn { side, target, play: play(&gaits.turn[side]) }
            }
            (Stride::Still, Some(_)) if part_way => {
                self.strides += 1;
                Stride::Pace(Pace::new(magnitude, SLOW_BLEND, self.strides))
            }
            (Stride::Still | Stride::Stop(_), Some(_)) => Stride::Start(play(&gaits.start)),
            (Stride::Start(_) | Stride::Turn { .. }, None) => Stride::Still,
            (Stride::Pace(pace), None) if !pace.is_full() => Stride::Still,
            (Stride::Walk | Stride::Pace(_), None) => Stride::Stop(play(&gaits.stop)),
            (stride, _) => stride,
        };
        let mut next = None;
        let step = match (&mut stride, target) {
            (Stride::Turn { side, target: last, play }, stick) => {
                *last = stick.unwrap_or(*last);
                let facing = approach(facing, *last, TURN_ON_SPOT);
                self.player_facing = Some(facing);
                play.advance(&gaits.turn[*side].motion);
                if facing == *last & 0xfff || play.ended {
                    next = Some(Stride::Still);
                }
                None
            }
            (Stride::Start(play), Some(target)) => {
                self.player_facing = Some(approach(facing, target, turn_step(angle_diff(facing, target))));
                let travel = play.advance(&gaits.start.motion);
                let cut = part_way && play.time() >= gaits.start_until;
                if play.ended || cut {
                    self.strides += 1;
                    next = Some(Stride::Pace(Pace::new(magnitude, if cut { 0 } else { WALK_BLEND }, self.strides)));
                }
                Some(self.carry(travel))
            }
            (Stride::Pace(pace), Some(target)) => {
                pace.drags = drags;
                let forward = pace.tick(magnitude, gaits, &mut self.strides);
                Some(self.walk_toward(target, forward))
            }
            (Stride::Creep { low, play }, Some(target)) => {
                self.player_facing = Some(approach(facing, target, turn_step(angle_diff(facing, target))));
                let travel = play.advance(&creep(*low).motion);
                Some(self.carry(travel))
            }
            (Stride::Stop(play), None) => {
                // He goes on turning to where the stick was.
                let way = self.player_way.unwrap_or(facing);
                self.player_facing = Some(approach(facing, way, turn_step(angle_diff(facing, way))));
                let travel = play.advance(&gaits.stop.motion);
                if play.ended {
                    next = Some(Stride::Still);
                }
                Some(self.carry(travel))
            }
            _ => None,
        };
        self.stride = next.unwrap_or(stride);
        step
    }

    /// The move state's tick: turn toward `target` and push him `forward` for a
    /// 1/30 s frame.
    fn walk_toward(&mut self, target: i64, forward: i64) -> [i32; 2] {
        let facing = self.player_facing.unwrap_or(target);
        let facing = approach(facing, target, turn_step(angle_diff(facing, target)));
        self.player_facing = Some(facing);
        step_along(forward, facing)
    }

    /// A running jump turns as a walk does, to the stick or to where it last was.
    fn turn_in_jump(&mut self, stick: [i32; 2], target: i64) -> i64 {
        let target = self.aim(stick).unwrap_or(target);
        let facing = self.player_facing.unwrap_or(target);
        let step = if self.player_spins { TURN_ON_SPOT } else { turn_step(angle_diff(facing, target)) };
        self.player_facing = Some(approach(facing, target, step));
        target
    }

    /// The crouch for a jump carries him too.
    fn dips(&mut self, kind: JumpKind) -> Option<[i32; 2]> {
        let moves = Arc::clone(&self.player_moves);
        let (gaits, play) = moves.gaits.as_ref().zip(self.player_dips.as_mut())?;
        let travel = play.advance(&gaits.jump[kind.crouch()].motion);
        Some(self.carry(travel)).filter(|step| *step != [0; 2])
    }

    /// Where he goes in the air. In a jump that the stick steers his body does not turn there.
    fn flies_to(&self) -> i64 {
        match self.player_jump {
            Some(PlayerJump::Air { angle, control, .. }) if control != 0 => angle,
            _ => self.player_facing.unwrap_or(1024),
        }
    }

    /// The world step of a clip's travel, what is left over kept for the next.
    fn carry(&mut self, travel: [i32; 3]) -> [i32; 2] {
        let step = perception::turned(travel, self.player_facing.unwrap_or(1024) + 0x400);
        [0, 1].map(|axis| {
            let total = self.player_carry[axis] + step[axis];
            self.player_carry[axis] = total.rem_euclid(0x1000);
            total.div_euclid(0x1000) as i32
        })
    }

    /// Stage 4 - per-unit audio emitters. Documented no-op until the audio slice.
    fn stage_audio_emitters(&mut self) {}

    /// Stage 5 - clock / time-of-day. Documented no-op until the time-of-day
    /// table is wired.
    fn stage_time_of_day(&mut self) {}

    /// Stage 6 - activation and distance culling.
    ///
    /// Walks the live list in order, compares integer squared distance against
    /// the view radius, writes the `visible` flag and calls the class query hook
    /// when one is installed. A null query hook is the documented opt-out.
    fn stage_activation_cull(&mut self) {
        let view = self.view;
        let veiled = self.veiled();
        let visitors: std::collections::BTreeSet<LiveId> = self.cast.visitors().map(|(id, _)| id).collect();
        let surface = self.surface_of_gate().filter(|_| self.gate_surface().is_some());
        for id in self.live.order().to_vec() {
            let Ok(position) = self.live.get(id).map(|object| object.position) else {
                continue;
            };
            let by = self.carrier(id);
            let hidden = self.interaction.hides(by) || self.cast.undrawn(by) || by != id && self.cast.away(by) || self.elsewhere(by) || self.monsters.get(&by).is_some_and(MonsterBrain::is_unseen) || veiled.contains(&Some(id));
            let hidden = hidden && surface != Some(id);
            let radius = if visitors.contains(&id) { self.visitor_sight.max(view.radius) } else { view.radius };
            let visible = within_radius(view.eye, position, radius) && !hidden;
            if let Ok(object) = self.live.get_mut(id) {
                object.visible = visible;
            }
            if visible {
                self.scratch.activated += 1;
            } else {
                self.scratch.culled += 1;
            }

            let hook = self
                .live
                .get(id)
                .ok()
                .and_then(|object| hooks_for_class(object.class).query);
            if let Some(hook) = hook {
                let _answer = hook(&self.world, id, Query);
            }
        }
    }

    /// Stage 7 - per-unit animation/timer advance. Documented no-op until the
    /// animation slice.
    fn stage_animation_timers(&mut self) {}

    /// Stage 8 - player movement solver. Documented no-op.
    ///
    /// The original runs a four-step sequential move/collide/commit solver from
    /// the frame tick. Its exact probe/resolve/commit order is UNKNOWN, so this
    /// stage stays a named no-op instead of inventing a partial copy. The
    /// deterministic horizontal sweep that makes walls solid lives in stage 9,
    /// next to the translation it resolves.
    fn stage_player_solver(&mut self) {}

    /// Stage 9 - player input to movement through the deterministic sweep, the
    /// jump rule and the gravity/ground/ceiling resolver.
    ///
    /// The sampled input becomes an integer horizontal `X`/`Y` delta (the world
    /// is Z-up, see [`crate::engine::axis`]) and is resolved against the world's
    /// [`CollisionMesh`](crate::engine::collision::CollisionMesh). A zero axis
    /// performs no horizontal movement and no collision query, so a no-input
    /// tick cannot change the position on its own. The sweep stops before walls
    /// and slides along them.
    ///
    /// A `Jump` press edge while grounded starts the original's jump
    /// (`docs/notes/player-physics.md`): a crouch that holds the player still
    /// ([`STANDING_TAKEOFF_TICKS`] standing, [`RUNNING_TAKEOFF_TICKS`] when
    /// moving), then take-off at [`JUMP_VELOCITY`]. The running jump flies
    /// forward at [`RUNNING_JUMP_FORWARD`]; the standing jump steers at
    /// [`AIR_CONTROL_FORWARD`] while the stick is held. With `Crouch` held the
    /// press is the high jump ([`HIGH_JUMP_VELOCITY`], steering at
    /// [`HIGH_JUMP_AIR_CONTROL_FORWARD`]). A held button and a
    /// mid-air press do nothing; landing ends the jump.
    ///
    /// Vertical motion (`Z`) is resolved after the horizontal sweep, at the
    /// resulting horizontal point: gravity accumulates a signed velocity, a
    /// rising player is clamped below the lowest ceiling above the feet, and a
    /// falling player lands exactly on the highest floor at or below the feet. A
    /// world with no floor triangles leaves `Z` untouched, unless it is a shaft
    /// ([`World::is_shaft`]). This is a correct
    /// deterministic resolver, not the original four-step solver.
    ///
    /// The committed horizontal delta also produces the player's facing yaw:
    /// the requested input is not used directly, so a blocked player keeps the
    /// previous facing and a slide faces along the wall. The delta is integer,
    /// so the produced rotation is deterministic.
    fn stage_player_movement(&mut self) {
        let Some(player) = self.player else {
            return;
        };
        self.player_before = self.player_carried.take().or(self.player_position());
        let slide = self.player_slide.take();
        self.player_shine.pulse = self.player_shine.pulse.and_then(Pulse::later);
        self.stats.direct_player_ticks = self.stats.direct_player_ticks.saturating_add(1);

        // The shift request belongs to the player's input; the world morph it
        // starts advances from the next tick's stage 3.
        // Shifting from spectral needs full spectral health; material health
        // running out forces the shift (`player-health.md`).
        if self.current_input.is_pressed(InputButton::Shift) {
            self.shift_realm();
        }
        let plane = self.realm.player_plane();
        if self.in_deep_water(plane) {
            self.player_health.drown();
        }
        self.tick_pickups();
        self.used_fixtures.values_mut().for_each(|ticks| *ticks = ticks.saturating_add(1));
        self.tick_reaver(plane);
        match self.player_health.tick(plane) {
            HealthEvent::ForcedShift => {
                self.realm.request_shift();
                self.player_health.shifted_from(plane);
                self.cue(self.player_position().map(Cue::shift));
            }
            // The dying state restarts the idle state with clip 214
            // (`player_clip`).
            HealthEvent::Dying => self.player_jump = None,
            // Death sets the world realm to spectral (`morph_type = 1`).
            HealthEvent::Died => return self.perish(),
            HealthEvent::Beat => {
                self.shake_pad(Shock::HEART);
                // Its tilt starts anywhere.
                let turn = (self.tick_index * 479 % 1000) as i32;
                self.player_shine.pulse = Some(Pulse::new(self.player_health.beat_shows(), turn));
            }
            HealthEvent::None => {}
        }

        self.player_tilt.rights();
        self.special = Default::default();
        self.tick_eyes();
        if self.player_climb.is_some() {
            self.tick_climb(player);
            self.carry_weapon();
            return;
        }
        if self.player_ledge.is_some() {
            self.tick_ledge(player);
            self.carry_weapon();
            return;
        }
        if self.tick_swim(player, plane) {
            self.carry_weapon();
            return;
        }
        let slides = self.tick_slide(slide);
        // Down a face too steep to stand on he hears no button either.
        let skids = slide.filter(|_| !slides);
        self.tick_blow_that_waits();
        self.tick_stun_that_waits();
        // A power that he uses off the ground: he falls on, and hears nothing.
        let casts = !self.player_grounded && self.tick_rite();
        if casts {
            self.current_input = InputFrame::NONE;
        }
        let reels = casts || self.player_flinch.is_some();
        self.told = self.told.filter(|_| !slides && !reels);
        if let Some(button) = self.told {
            self.current_input = self.current_input.only(button);
        }
        if !slides && !reels {
            self.tick_look();
            self.special = self.special_button();
        }
        if !slides && !reels && (self.tick_put_down() || self.tick_rite() || self.tick_stab() || self.tick_toss() || self.player_look.is_some() || self.tick_devour() || self.tick_grip() || self.tick_shove(player)) {
            self.player_moving = false;
            return;
        }
        let used = if slides || reels || self.comes_to_use() { None } else { self.tick_use(player) };
        self.action_taken = !slides && !reels && used.is_none() && self.tick_lift();
        let busy = slides || reels || used.is_some();
        let [right, forward] = if busy { [0; 2] } else { self.current_input.stick() };
        let axis_held = right != 0 || forward != 0;
        if axis_held {
            self.player_heading = [right, forward];
            self.player_way = self.aim(self.player_heading);
        }
        // The crouch state: a crouch press while standing still enters it; it
        // holds Raziel in place. The release or leaving the ground stands him
        // up; the stick makes him walk crouched. A jump press there is the high jump.
        let mut stood_up_by_stick = false;
        self.tick_sink();
        let faces = self.takes_stance(busy);
        if self.player_crouching {
            // He does not stand up before the weapon is on the floor.
            if !self.player_grounded || !self.current_input.is_held(InputButton::Crouch) && self.player_lift.is_none() {
                self.player_crouching = false;
            } else if axis_held {
                self.player_crouching = false;
                let moves = Arc::clone(&self.player_moves);
                if let Some(gaits) = moves.gaits.as_ref() {
                    self.strides += 1;
                    let play = Play::new(gaits.crouch.clips[0], &gaits.crouch.motion, true, self.strides);
                    self.stride = Stride::Creep { low: true, play };
                } else {
                    stood_up_by_stick = true;
                }
            }
        } else if self.player_grounded
            && self.player_jump.is_none()
            && !self.player_moving
            && !axis_held
            && !busy
            && self.current_input.is_pressed(InputButton::Crouch)
        {
            self.sink();
        }
        let mut jump_pressed = !busy && !faces && self.current_input.is_pressed(InputButton::Jump);
        let mut jump_from_swing = false;
        if let Some(swing) = self.player_swing.as_mut().filter(|swing| !swing.running()) {
            // A standing attack keeps the press until the hands are done.
            swing.jump |= jump_pressed;
            jump_pressed = swing.jump && swing.spent(&self.player_moves);
            jump_from_swing = jump_pressed;
        }
        // A press while grounded starts the crouch; take-off follows when the
        // crouch animation ends (`player_physics`).
        let mut takeoff = None;
        if !matches!(self.player_jump, Some(PlayerJump::Air { .. })) {
            (self.player_glided, self.player_drifts) = (None, None);
        }
        if self.player_swing.is_some() {
            self.falls_below = FALL_AFTER_ATTACK_BELOW;
        }
        // Just off an edge he is not falling yet, and can still jump.
        let treads = self.player_grounded || skids.is_none() && self.player_drops.is_none() && self.player_vertical_velocity >= self.falls_at();
        match self.player_jump {
            None if treads && jump_pressed => {
                self.player_crouching = false;
                let moving = self.player_moving || !matches!(self.stride, Stride::Still);
                self.player_spins = matches!(self.stride, Stride::Turn { .. });
                let kind = if jump_from_swing || matches!(self.stride, Stride::Turn { .. } | Stride::Start(_)) {
                    JumpKind::Running
                } else if matches!(self.stride, Stride::Stop(_)) {
                    JumpKind::Stopping
                } else if self.current_input.is_held(InputButton::Crouch) {
                    JumpKind::High { moving }
                } else if moving {
                    JumpKind::Running
                } else {
                    JumpKind::Standing
                };
                let ticks = kind.takeoff_ticks();
                self.climb_plays += 1;
                let crouches = self.player_moves.gaits.as_ref().map(|gaits| &gaits.jump[kind.crouch()]);
                self.player_dips = crouches.map(|gait| Play::new(gait.clips[0], &gait.motion, false, self.climb_plays));
                let angle = self
                    .player_facing
                    .or_else(|| self.aim(self.player_heading))
                    .unwrap_or(1024);
                self.player_facing.get_or_insert(angle);
                self.player_jump = Some(PlayerJump::Prepare { ticks, kind, angle, short: false });
            }
            Some(PlayerJump::Prepare { ticks, kind, angle, short }) => {
                let short = short || !self.current_input.is_held(InputButton::Jump);
                let angle = if matches!(kind, JumpKind::Running) { self.turn_in_jump([right, forward], angle) } else { angle };
                if ticks > 1 {
                    self.player_jump = Some(PlayerJump::Prepare { ticks: ticks - 1, kind, angle, short });
                } else {
                    let (vertical, speed, control) = kind.takeoff();
                    // A standing jump is a third lower then.
                    let hop = short && matches!(kind, JumpKind::Standing | JumpKind::Stopping);
                    takeoff = Some(if hop { vertical * 2 / 3 } else { vertical });
                    self.player_air_clip = Some(kind.air_clip());
                    self.player_drifts = (short && matches!(kind, JumpKind::Running)).then_some(true);
                    self.player_jump = Some(PlayerJump::Air { speed, angle, control });
                }
            }
            Some(PlayerJump::Air { control, .. }) if control != 0 && axis_held => {
                // Physics mode 4: the facing snaps to the stick.
                if let Some(angle) = self.aim([right, forward]) {
                    self.player_jump = Some(PlayerJump::Air { speed: control, angle, control });
                }
            }
            Some(PlayerJump::Air { speed, angle, control: 0 }) if speed > 0 && self.player_drifts.is_none_or(|turns| turns) => {
                if !self.current_input.is_held(InputButton::Jump) {
                    self.player_drifts = Some(true);
                }
                let angle = self.turn_in_jump([right, forward], angle);
                self.player_jump = Some(PlayerJump::Air { speed, angle, control: 0 });
            }
            Some(PlayerJump::Air { .. }) if self.player_glided.is_some() => {
                let target = self.aim([right, forward]).or(self.player_glided);
                self.player_glided = target;
                self.player_facing = self.player_facing.zip(target).map(|(facing, target)| approach(facing, target, glide_turn_step()));
            }
            Some(PlayerJump::Glide { target, ticks, slow, .. }) => {
                if !self.current_input.is_held(InputButton::Jump) && ticks >= GLIDE_KEPT_TICKS {
                    self.player_glided = Some(target);
                    self.player_air_clip = Some(FALL_CLIP);
                    // Release: the fall state, no forward speed, gravity again.
                    self.player_jump = Some(PlayerJump::Air {
                        speed: 0,
                        angle: self.player_facing.unwrap_or(1024),
                        control: 0,
                    });
                    self.player_vertical_velocity = 0;
                } else {
                    let target = self.aim([right, forward]).unwrap_or(target);
                    let facing = self.player_facing.unwrap_or(target);
                    // The lean follows the turn still to make, while steering.
                    let lean = if axis_held {
                        angle_diff(facing, target).signum() as i8
                    } else {
                        0
                    };
                    self.player_facing = Some(approach(facing, target, glide_turn_step()));
                    let ticks = ticks.saturating_add(1);
                    let (brakes, pressed) = (self.current_input.is_held(InputButton::Sneak), self.current_input.is_pressed(InputButton::Sneak));
                    let brakes = brakes && ticks >= GLIDE_OPEN_TICKS;
                    self.lift.slows(brakes, self.player_vertical_velocity);
                    // Once he leans he goes back to the clip of a plain glide.
                    let slow = lean == 0 && brakes && (slow || pressed || ticks == GLIDE_OPEN_TICKS);
                    self.player_jump = Some(PlayerJump::Glide { target, ticks, lean, slow });
                }
            }
            _ => {}
        }
        if skids.is_none() {
            self.update_glide_request();
        }
        let swung = if reels {
            self.tick_flinch()
        } else if busy {
            used
        } else if faces {
            self.tick_stance(self.aim([right, forward]))
        } else { self.tick_swing(self.aim([right, forward])) };
        self.strike_blocks();
        let led = if self.player_jump.is_none() { self.led_step() } else { None };
        let planned = match self.player_jump {
            None if led.is_some() => led.filter(|step| *step != [0, 0]),
            None if swung.is_some() => swung.filter(|step| *step != [0, 0]),
            Some(PlayerJump::Prepare { kind, .. }) => self.dips(kind),
            Some(PlayerJump::Glide { .. }) => self
                .player_facing
                .map(|facing| step_along(self.lift.forward(), facing)),
            Some(PlayerJump::Air { speed, .. }) => {
                Some(step_along(speed, self.flies_to())).filter(|step| *step != [0, 0])
            }
            None if slides || self.player_crouching || stood_up_by_stick => None,
            None => {
                let way = self.aim([right, forward]);
                let way = self.homing(way);
                self.stride_step(way)
            }
        };
        let strides = planned.is_some() && !matches!(self.player_jump, Some(PlayerJump::Prepare { .. }));
        // What he picked up since he left the ground comes on top of his steps.
        let push = if self.player_jump.is_none() && swung.is_none() && led.is_none() { self.player_push } else { 0 };
        let planned = if push == 0 {
            planned
        } else {
            let (step, on) = (planned.unwrap_or([0; 2]), step_along(push, self.player_facing.unwrap_or(1024)));
            Some([0, 1].map(|axis| step[axis] + on[axis]))
        };
        if self.player_jump.is_some() || led.is_some() || swung.is_some() || slides || self.player_crouching || stood_up_by_stick {
            self.stride = Stride::Still;
        }
        // The slope also takes him along while he does something else there.
        let slid = self.player_slide.map(|slide| slide.step);
        let planned = match slid.or_else(|| self.downhill().map(|down| slide_step(down, 0))) {
            Some(down) => {
                let step = planned.unwrap_or([0; 2]);
                Some([0, 1].map(|axis| step[axis] + down[axis]))
            }
            None => planned,
        };
        let mut horizontal_delta = None;
        let stood = self.player_position().unwrap_or_default();
        // His clip alone can also put him into a wall.
        if let Some([step_a, step_b]) = planned.or_else(|| (self.sways() || !self.player_grounded).then_some([0; 2])) {
            let mut delta = [0i32; 3];
            delta[HORIZONTAL_A] = step_a;
            delta[HORIZONTAL_B] = step_b;
            let before = self.live.get(player).map_or([0; 3], |object| object.position);
            let after = self.swept(before, delta);
            if let Ok(object) = self.live.get_mut(player) {
                object.position = after;
                let gone = [after[HORIZONTAL_A] - before[HORIZONTAL_A], after[HORIZONTAL_B] - before[HORIZONTAL_B]];
                // What a wall gives back is no step of his.
                let ahead = i64::from(gone[0]) * i64::from(step_a) + i64::from(gone[1]) * i64::from(step_b) > 0;
                horizontal_delta = planned.map(|_| if ahead { gone } else { [0; 2] });
            }
        }
        // A lunge is not a walk: the legs and the monsters tell them apart.
        self.player_moving = swung.is_none()
            && !slides
            && strides
            && matches!(horizontal_delta, Some([dx, dy]) if dx != 0 || dy != 0);
        let idle = self.player_grounded && !self.player_moving && self.player_jump.is_none() && !busy;
        let idle = idle && !slides && swung.is_none() && !self.player_crouching && self.puppet.is_none() && !self.player_health.dying();
        self.player_idle = if idle && !axis_held { self.player_idle.saturating_add(1) } else { 0 };
        if let Some(facing) = self.body_facing() {
            let yaw = facing as f32;
            self.player_yaw = Some(pose::rotation_from_binary_angles(0.0, 0.0, yaw));
            self.player_yaw_binary = Some(yaw);
        } else if let Some([dx, dy]) = horizontal_delta
            && let Some(rotation) = pose::yaw_rotation_from_direction(dx as f32, dy as f32)
        {
            self.player_yaw = Some(rotation);
            self.player_yaw_binary = pose::binary_yaw_from_direction(dx as f32, dy as f32);
            self.player_facing = self.player_yaw_binary.map(|yaw| (yaw.round() as i64) & 0xfff);
        }

        if let Some(vertical) = takeoff {
            self.player_vertical_velocity = vertical;
        }

        let Ok(mut position) = self.live.get(player).map(|object| object.position) else {
            return;
        };
        // A jump up a slope goes along it, not under it.
        if matches!(self.player_jump, Some(PlayerJump::Air { .. }))
            && !self.world.is_shaft()
            && let Some(height) = self.world.collision.risen_ground(stood, position)
        {
            position[UP] = height;
        }
        let gliding = matches!(self.player_jump, Some(PlayerJump::Glide { .. }));
        let lifted = if self.player_grounded {
            self.lift = Lift::default();
            0
        } else {
            let columns = self.updrafts.iter().filter(|(id, _)| !self.cast.away(**id));
            let felt = columns.filter_map(|(&id, column)| {
                let foot = self.live.get(id).ok()?.position;
                column.at([0, 1, 2].map(|axis| position[axis] - foot[axis]))
            });
            self.lift.tick(felt.last(), gliding, axis_held, self.player_vertical_velocity)
        };
        // Crouching for a jump, or at the beginning of a walk, he does not go down.
        let held_up = !self.player_grounded && (matches!(self.player_jump, Some(PlayerJump::Prepare { .. })) || self.begins_to_walk());
        if held_up {
            self.player_vertical_velocity = 0;
        }
        let acceleration = lifted + if gliding || held_up { 0 } else { GRAVITY };
        // The jump state has no ground probe; every other state has.
        let jumping = matches!(self.player_jump, Some(PlayerJump::Air { .. }))
            && self.player_vertical_velocity >= FALL_STATE_BELOW;
        let probe = if jumping {
            GroundProbe::CONTACT
        } else {
            GroundProbe { up: self.player_sight_point[UP].max(MAX_STEP_UP_UNITS), down: PLAYER_PROBE_DOWN }
        };
        let (velocity, top) = (self.player_vertical_velocity, self.top());
        let mut step = if self.world.is_shaft() {
            CollisionMesh::free_step(position, velocity, acceleration)
        } else {
            self.world.collision.vertical_step_with(position, velocity, acceleration, probe, top)
        };
        self.player_rides = None;
        for (&id, solid) in self.solids.iter().filter(|(id, _)| !self.cast.away(**id)) {
            let on = solid.vertical_step_with(position, velocity, acceleration, probe, top);
            if on.grounded && (!step.grounded || on.vertical > step.vertical) {
                (step, self.player_rides) = (on, Some(id));
            } else if !on.grounded && !step.grounded && on.vertical < step.vertical {
                step = on;
            }
        }
        // Where his unit has no floor, that of the next one holds him: two floors
        // need not meet right at the doorway.
        let mut beyond = false;
        if !step.grounded && !self.world.is_shaft() && self.floor_beyond.has_ground() {
            let on = self.floor_beyond.vertical_step_with(position, velocity, acceleration, probe, top);
            beyond = on.grounded;
            step = if beyond { on } else { step };
        }
        // What is too steep to stand on carries him down beside it.
        let through = [position[0], position[1], step.vertical];
        let falls = !step.grounded && step.vertical < stood[UP] && !self.world.is_shaft();
        // At a doorway it may be a face of the next unit.
        let slid = || self.world.collision.slid_off(stood, through, false).or_else(|| self.sight_beyond.slid_off(stood, through, true));
        if let Some((at, stands)) = falls.then(slid).flatten() {
            (step.vertical, step.grounded) = (at[UP], stands);
            step.velocity = if stands { 0 } else { step.velocity };
            let out = [HORIZONTAL_A, HORIZONTAL_B].map(|axis| (at[axis] - through[axis]) as f32);
            if !stands && !jumping && !busy && !reels && self.puppet.is_none() && out != [0.0; 2] {
                let slide = skids.unwrap_or_else(|| self.starts_to_slide(out));
                self.player_slide = Some(Slide { velocity: step.velocity, ..slide });
            }
            if let Ok(object) = self.live.get_mut(player) {
                object.position = at;
            }
        }
        self.player_vertical_velocity = step.velocity;
        self.player_grounded = step.grounded;
        let free = !busy && !reels && swung.is_none() && led.is_none() && self.puppet.is_none() && self.player_slide.is_none() && !self.player_health.dying();
        self.goes_off_an_edge(free && !held_up, [right, forward]);
        if step.grounded
            && matches!(self.player_jump, Some(PlayerJump::Air { .. } | PlayerJump::Glide { .. }))
        {
            self.player_jump = None;
        }
        if step.grounded {
            self.player_glide_requested = false;
            (self.player_air_clip, self.player_drops, self.player_glided) = (None, None, None);
        } else if self.player_drops.is_some() {
            self.tick_drop();
        } else if matches!(self.player_jump, Some(PlayerJump::Air { .. }))
            && step.velocity < FALL_STATE_BELOW
        {
            // The jump state hands over to the fall state.
            self.player_air_clip = Some(FALL_CLIP);
        }
        if let Ok(object) = self.live.get_mut(player) {
            self.player_fell = if step.grounded { 0 } else { step.vertical - object.position[UP] };
            object.position[UP] = step.vertical;
        }
        self.let_go_of_wall &= !self.player_grounded;
        self.grab_wall();
        self.catch_fall(player, beyond);
    }

    /// The speed down at which he falls instead of walking or standing on.
    fn falls_at(&self) -> i64 {
        if matches!(self.stride, Stride::Start(_)) { FALL_STATE_BELOW } else { self.falls_below }
    }

    /// He is in the first keys of the clip that starts his walk.
    fn begins_to_walk(&self) -> bool {
        let Some(gaits) = self.player_moves.gaits.as_ref().filter(|_| self.player_jump.is_none()) else { return false };
        matches!(&self.stride, Stride::Start(play) if play.time() < START_HOLDS_KEYS * i64::from(gaits.start.motion.key_time))
    }

    /// Off the ground without a jump he goes on with what he did, and picks up speed forward.
    /// When he goes down fast enough that is a fall, and of his walk only the turning is left.
    fn goes_off_an_edge(&mut self, free: bool, stick: [i32; 2]) {
        // Without any floor there is no edge either.
        if self.player_grounded || !self.world.collision.has_ground() {
            self.player_push = 0;
            return;
        }
        let gains = |speed: i64| crate::engine::player_physics::integrate(speed, DRIFT).1;
        match &mut self.player_jump {
            Some(PlayerJump::Air { speed, .. }) if self.player_drifts.is_some() => *speed = gains(*speed),
            None if free => {
                let speed = gains(self.player_push);
                self.player_push = speed;
                if self.player_vertical_velocity < self.falls_at() {
                    let facing = self.player_facing.unwrap_or(1024);
                    let turns = !matches!(self.stride, Stride::Still);
                    self.player_spins = matches!(self.stride, Stride::Turn { .. });
                    let angle = self.aim(stick).or(self.player_way).filter(|_| turns).unwrap_or(facing);
                    self.player_facing = Some(facing);
                    self.player_jump = Some(PlayerJump::Air { speed, angle, control: 0 });
                    (self.player_drifts, self.player_push, self.player_air_clip) = (Some(turns), 0, Some(FALL_CLIP));
                    (self.stride, self.player_moving, self.player_crouching) = (Stride::Still, false, false);
                }
            }
            _ => self.player_push = 0,
        }
    }

    /// He jumps, falls, glides or slides, and did not let go of a wall or ledge since he
    /// last stood.
    fn may_take_hold(&self) -> bool {
        let airborne = (!self.player_grounded || self.player_slide.is_some()) && self.player_flinch.is_none() && self.player_rite.is_none() && matches!(self.player_jump, None | Some(PlayerJump::Air { .. } | PlayerJump::Glide { .. }));
        airborne && !self.let_go_of_wall && self.player_drops.is_none() && self.player_climb.is_none() && self.player_ledge.is_none()
    }

    /// The same with the units around: the floor behind a doorway above him is
    /// of the next one. Each comes with what to add to its coordinates to get his.
    pub fn grab_ledge_beyond(&mut self, around: &[(&CollisionMesh, [i32; 3])]) {
        if self.may_take_hold() && self.player_swim.is_none() {
            self.grab_ledge(around);
        }
    }

    /// The floors of the units around that he could come to next.
    pub fn tell_floors_beyond(&mut self, around: &[(&CollisionMesh, [i32; 3])]) {
        self.floor_beyond = CollisionMesh::default();
        self.walls_beyond = CollisionMesh::default();
        self.climbable_beyond = CollisionMesh::default();
        self.gratings_beyond = CollisionMesh::default();
        if let Some(at) = self.player_position() {
            around.iter().for_each(|(mesh, shift)| self.floor_beyond.take_surfaces(mesh, *shift, at, FLOOR_REACH));
        }
    }

    /// What of the units around his camera keeps off, and he slides down.
    pub fn tell_sight_beyond(&mut self, around: &[(&CollisionMesh, [i32; 3])]) {
        self.sight_beyond = CollisionMesh::default();
        if let Some(at) = self.player_position() {
            around.iter().for_each(|(mesh, shift)| self.sight_beyond.take_sight(mesh, *shift, at, SIGHT_REACH));
        }
    }

    /// The jump, fall and glide states take hold of a climbable wall ahead:
    /// with the ability, in material, and not while he lets go of one.
    fn grab_wall(&mut self) {
        if !self.may_take_hold() {
            return;
        }
        self.grab_ledge(&[]);
        if self.player_ledge.is_some()
            || self.player_abilities & climb::WALL_CRAWL == 0
            || self.realm.player_plane() != crate::engine::realm::Plane::Material
            || self.player_health.dying()
        {
            return;
        }
        let (Some(climbs), Some(at)) = (self.player_moves.climbs.as_ref(), self.player_position()) else {
            return;
        };
        let facing = self.flies_to();
        let Some(facing) = climb::grab(self.climb_walls(), at, facing) else {
            return;
        };
        self.climb_plays += 1;
        let play = Play::new(climbs.grab.clips[0], &climbs.grab.motion, false, self.climb_plays);
        self.player_climb = Some(Climb::Grab(play));
        self.player_slide = None;
        self.player_facing = Some(facing);
        (self.wall_turn, self.wall_grabbed, self.wall_carry) = (climb::Turn::upright(facing), facing, [0; 3]);
        (self.player_jump, self.player_air_clip, self.player_vertical_velocity) = (None, None, 0);
        self.player_glide_requested = false;
        self.stride = Stride::Still;
    }

    fn climb_walls(&self) -> climb::Walls<'_> {
        climb::Walls { solid: [&self.world.collision, &self.walls_beyond], climbable: [&self.world.climbable, &self.climbable_beyond] }
    }

    /// He lets go of the wall: he is thrown back from it, facing as when he took hold.
    fn leaves_wall(&mut self) {
        let moves = Arc::clone(&self.player_moves);
        let (Some(climbs), Some(player), Some(at)) = (moves.climbs.as_ref(), self.player, self.player_position()) else { return };
        self.climb_plays += 1;
        self.player_drops = Some(Play::new(climbs.drop.clips[0], &climbs.drop.motion, false, self.climb_plays));
        self.player_climb = None;
        self.player_jump = Some(PlayerJump::Air { speed: climb::PUSH_OFF, angle: self.wall_grabbed, control: 0 });
        self.player_air_clip = Some(PlayerClip::once(climb::DROP_CLIP, 0));
        self.player_vertical_velocity = 0;
        self.set_player_at(player, self.wall_turn.off(at));
        self.stands_off(self.wall_grabbed);
    }

    /// The wall no longer turns him: from now on he faces `facing`, and his body follows.
    fn stands_off(&mut self, facing: i64) {
        self.player_tilt.leave(angle_diff(facing, self.wall_turn.facing) as f32);
        self.player_facing = Some(facing);
        self.player_yaw = Some(pose::rotation_from_binary_angles(0.0, 0.0, facing as f32));
        self.player_yaw_binary = Some(facing as f32);
    }

    /// The clip of letting go of a wall gives way to the fall state.
    fn tick_drop(&mut self) {
        let moves = Arc::clone(&self.player_moves);
        let (Some(play), Some(climbs)) = (self.player_drops.as_mut(), moves.climbs.as_ref()) else { return };
        play.advance(&climbs.drop.motion);
        if play.ended {
            (self.player_drops, self.player_air_clip) = (None, Some(FALL_CLIP));
        }
    }

    /// How his body is turned beside where he faces.
    pub fn player_tilt(&self) -> Tilt {
        self.player_swim.as_ref().map_or(self.player_tilt, |swim| Tilt::forward(swim.pitch))
    }

    /// What is solid has edges too, but not a block that moves.
    fn things_with_edges(&self, at: [i32; 3]) -> impl Iterator<Item = (LiveId, &CollisionMesh)> {
        let still = move |id: &LiveId| !self.cast.away(*id) && !self.blocks.get(id).is_some_and(Block::moving);
        self.solids.iter().filter(move |(id, solid)| still(id) && solid.is_near(at, LEDGE_SIGHT)).map(|(id, solid)| (*id, solid.as_ref()))
    }

    /// All that somebody at `at`, in the numbers of this unit, may hang from.
    pub fn edges(&self, at: [i32; 3]) -> impl Iterator<Item = &CollisionMesh> {
        let closed = self.interaction.closed().map(Arc::as_ref).filter(move |door| door.is_near(at, LEDGE_SIGHT));
        std::iter::once(&self.world.collision).chain(self.things_with_edges(at).map(|(_, solid)| solid)).chain(closed)
    }

    /// A ledge ahead in the jump, fall and glide states: he stops, faces the
    /// wall and hangs `HANG_DOWN` under its top (`docs/notes/ledges.md`).
    fn grab_ledge(&mut self, around: &[(&CollisionMesh, [i32; 3])]) {
        let (Some(ledges), Some(at), Some(player)) = (self.player_moves.ledges.as_ref(), self.player_position(), self.player) else {
            return;
        };
        let things: Vec<_> = self.things_with_edges(at).collect();
        let closed = self.interaction.closed().map(Arc::as_ref).filter(|door| door.is_near(at, LEDGE_SIGHT));
        let here = things.iter().map(|(_, solid)| *solid).chain([&self.world.collision]).chain(closed).map(|mesh| (mesh, [0; 3]));
        let meshes: Vec<_> = here.chain(around.iter().copied()).collect();
        let Some(ledge) = climb::ledge(&meshes, at, self.flies_to()) else {
            return;
        };
        // He goes along with the thing he hangs from.
        self.player_rides = things.get(ledge.of).map(|(id, _)| *id);
        self.climb_plays += 1;
        let grab = if self.player_vertical_velocity < 0 { &ledges[3] } else { &ledges[0] };
        let play = Play::new(grab.clips[0], &grab.motion, false, self.climb_plays);
        self.player_ledge = Some(climb::Hang::Grab(play));
        self.player_slide = None;
        self.player_facing = Some(ledge.facing);
        self.set_player_at(player, ledge.at);
        (self.player_jump, self.player_air_clip, self.player_vertical_velocity) = (None, None, 0);
        self.player_glide_requested = false;
        self.stride = Stride::Still;
    }

    /// One tick at a ledge: the stick ahead or the jump button pulls him up,
    /// whose clip carries him onto the top; the stick back lets go.
    fn tick_ledge(&mut self, player: LiveId) {
        let moves = Arc::clone(&self.player_moves);
        let (Some(ledges), Some(mut at), Some(hang)) = (moves.ledges.as_ref(), self.player_position(), self.player_ledge) else {
            self.player_ledge = None;
            return;
        };
        let facing = self.player_facing.unwrap_or(1024);
        let [_, forward] = self.own_way();
        let pull = forward > 0 || self.current_input.is_pressed(InputButton::Jump);
        let mut start = |gait: &crate::player_moves::Gait| {
            self.climb_plays += 1;
            Play::new(gait.clips[0], &gait.motion, gait.looping, self.climb_plays)
        };
        let mut hang = match hang {
            climb::Hang::Pull(_) => hang,
            _ if pull => climb::Hang::Pull(start(&ledges[2])),
            climb::Hang::Hold(_) if forward < 0 => {
                // Letting go: the fall state with clip 36, and no new hold
                // before he stands.
                self.player_ledge = None;
                self.let_go_of_wall = true;
                self.player_jump = Some(PlayerJump::Air { speed: 0, angle: facing, control: 0 });
                self.player_air_clip = Some(FALL_CLIP);
                return;
            }
            _ => hang,
        };
        match &mut hang {
            climb::Hang::Grab(play) => {
                play.advance(&ledges[0].motion);
                if play.ended {
                    hang = climb::Hang::Hold(start(&ledges[1]));
                }
            }
            climb::Hang::Hold(play) => {
                play.advance(&ledges[1].motion);
            }
            climb::Hang::Pull(play) => {
                let travel = play.advance(&ledges[2].motion);
                let ended = play.ended;
                let step = self.carry(travel);
                at[HORIZONTAL_A] += step[0];
                at[HORIZONTAL_B] += step[1];
                at[UP] += travel[2];
                if ended {
                    // On the top: the idle state, standing.
                    self.player_ledge = None;
                    self.set_player_at(player, at);
                    return;
                }
            }
        }
        self.player_ledge = Some(hang);
        self.set_player_at(player, at);
        self.player_grounded = false;
        self.player_vertical_velocity = 0;
        self.player_moving = false;
        self.player_idle = 0;
        let yaw = facing as f32;
        self.player_yaw = Some(pose::rotation_from_binary_angles(0.0, 0.0, yaw));
        self.player_yaw_binary = Some(yaw);
    }

    /// One tick on a wall (`docs/notes/wall-climbing.md`): the jump button
    /// lets go; the stick starts a move the wall allows, and letting go of it
    /// stops; each clip's root motion carries him.
    fn tick_climb(&mut self, player: LiveId) {
        let moves = Arc::clone(&self.player_moves);
        let (Some(climbs), Some(mut at), Some(climb)) = (moves.climbs.as_ref(), self.player_position(), self.player_climb) else {
            self.player_climb = None;
            return;
        };
        if self.current_input.is_pressed(InputButton::Jump) {
            self.leaves_wall();
            return;
        }
        let turn = self.wall_turn;
        let [right, forward] = self.own_way();
        let way = match (forward.signum(), right.signum()) {
            (1, _) => Some(climb::UP_WAY),
            (-1, _) => Some(climb::DOWN_WAY),
            (_, -1) => Some(climb::LEFT_WAY),
            (_, 1) => Some(climb::RIGHT_WAY),
            _ => None,
        };
        let walls = self.climb_walls();
        let mut plays = self.climb_plays;
        let mut start = |gait: &crate::player_moves::Gait| {
            plays += 1;
            Play::new(gait.clips[0], &gait.motion, gait.looping, plays)
        };
        let mut climb = match (climb, way) {
            (Climb::Grab(_), _) => climb,
            (Climb::Move { way: now, .. }, Some(way)) if now == way => climb,
            (_, Some(way)) if climb::goes_on(walls, at, turn, way, true) == Ok(true) => {
                Climb::Move { way, play: start(&climbs.moves[way]) }
            }
            (Climb::Move { .. }, None) => Climb::Stop(start(&climbs.stop)),
            _ => climb,
        };
        let mut moved = None;
        let ended = match &mut climb {
            Climb::Grab(play) => {
                play.advance(&climbs.grab.motion);
                play.ended
            }
            Climb::Hold(play) => {
                play.advance(&climbs.hold.motion);
                false
            }
            Climb::Stop(play) => {
                play.advance(&climbs.stop.motion);
                play.ended
            }
            Climb::Move { way, play } => {
                let gait = &climbs.moves[*way];
                moved = Some((*way, play.advance(&gait.motion)));
                play.ended && !gait.looping
            }
        };
        let mut next = ended.then(|| Climb::Hold(start(&climbs.hold)));
        self.climb_plays = plays;
        if let Some((way, travel)) = moved {
            // The clip carries him along the wall.
            let step = turn.along(travel);
            for axis in [HORIZONTAL_A, HORIZONTAL_B, UP] {
                let total = self.wall_carry[axis] + step[axis];
                self.wall_carry[axis] = total.rem_euclid(0x1000);
                at[axis] += total.div_euclid(0x1000) as i32;
            }
            match climb::goes_on(self.climb_walls(), at, turn, way, false) {
                Err(()) => {
                    // Ground under him: he steps off the wall onto it.
                    at = turn.off(at);
                    let floors = [&self.world.collision, &self.floor_beyond].into_iter();
                    let floor = floors.filter_map(|mesh| mesh.ground_height(at[0], at[1], at[UP] + climb::RAISED)).max();
                    at[UP] = floor.unwrap_or(at[UP]).max(at[UP]);
                    self.player_climb = None;
                    self.let_go_of_wall = true;
                    self.set_player_at(player, at);
                    self.stands_off(turn.facing);
                    return;
                }
                Ok(false) if next.is_none() => {
                    self.climb_plays += 1;
                    next = Some(Climb::Stop(Play::new(climbs.stop.clips[0], &climbs.stop.motion, false, self.climb_plays)));
                }
                Ok(_) => {}
            }
        }
        let climb = next.unwrap_or(climb);
        let Some(held) = climb::follow(self.climb_walls(), at, turn) else {
            // The wall is gone: he falls from there.
            self.player_climb = None;
            self.set_player_at(player, turn.off(at));
            self.stands_off(turn.facing);
            return;
        };
        (at, self.wall_turn) = (held.at, held.turn);
        let facing = held.turn.facing;
        self.player_tilt.holds(held.turn.lean, held.bend);
        // At the top he goes on as at any ledge.
        if let Some(ledges) = moves.ledges.as_ref().filter(|_| held.top && !matches!(climb, Climb::Grab(_))) {
            self.climb_plays += 1;
            let play = Play::new(ledges[0].clips[0], &ledges[0].motion, false, self.climb_plays);
            (self.player_climb, self.player_ledge) = (None, Some(climb::Hang::Grab(play)));
            at = held.turn.off(at);
            let edge = climb::ledge(&self.climb_walls().solid.map(|mesh| (mesh, [0; 3])), at, facing);
            let (at, facing) = edge.map_or((at, facing), |edge| (edge.at, edge.facing));
            self.set_player_at(player, at);
            self.stands_off(facing);
            return;
        }
        self.player_facing = Some(facing);
        self.player_climb = Some(climb);
        self.set_player_at(player, at);
        self.player_grounded = false;
        self.player_vertical_velocity = 0;
        self.player_moving = false;
        self.player_idle = 0;
        let yaw = facing as f32;
        self.player_yaw = Some(pose::rotation_from_binary_angles(0.0, 0.0, yaw));
        self.player_yaw_binary = Some(yaw);
    }

    fn set_player_at(&mut self, player: LiveId, at: [i32; 3]) {
        if let Ok(object) = self.live.get_mut(player) {
            object.position = at;
        }
    }

    /// Nothing is under the floors of a unit: a fall that leaves it ends where
    /// he last stood.
    fn catch_fall(&mut self, player: LiveId, beyond: bool) {
        let Ok(object) = self.live.get_mut(player) else { return };
        if self.player_grounded {
            // The edge of the next unit only does while he has not stood on his own.
            if !beyond || self.player_stood.is_none() {
                self.player_stood = Some(object.position);
            }
            return;
        }
        let [x, y, z] = object.position;
        let lost = self.world.collision.bounds().is_some_and(|bounds| z < bounds.min[UP] - LOST_BELOW)
            // At a doorway the floor of the next unit may be that far down.
            && self.floor_beyond.ground_height(x, y, z).is_none();
        if let Some(stood) = self.player_stood.filter(|_| lost && !self.world.is_shaft()) {
            object.position = stood;
            (self.player_vertical_velocity, self.player_jump, self.player_air_clip) = (0, None, None);
            self.player_rescues += 1;
        }
    }

    /// How often Raziel fell out of a unit.
    pub fn player_rescues(&self) -> u64 {
        self.player_rescues
    }

    /// The glide entry (`player-physics.md` §5c): a jump press in the air is
    /// held until Raziel is in the fall state (falling off a ledge, or a jump
    /// below [`FALL_STATE_BELOW`]) and descending; releasing first cancels it.
    fn update_glide_request(&mut self) {
        let airborne = !self.player_grounded;
        let pressed = self.current_input.is_pressed(InputButton::Jump);
        match self.player_jump {
            None | Some(PlayerJump::Air { .. }) if airborne && pressed => {
                self.player_glide_requested = true;
            }
            _ => {}
        }
        if !self.current_input.is_held(InputButton::Jump) {
            self.player_glide_requested = false;
        }
        let velocity = self.player_vertical_velocity;
        let falling = match self.player_jump {
            _ if self.player_drops.is_some() => false,
            None => airborne,
            Some(PlayerJump::Air { .. }) => velocity < FALL_STATE_BELOW,
            _ => false,
        };
        if self.player_glide_requested && falling && velocity < 0 {
            self.player_glide_requested = false;
            let facing = self.player_facing.or_else(|| self.aim(self.player_heading));
            let target = facing.unwrap_or(1024);
            self.player_facing = Some(target);
            self.player_jump = Some(PlayerJump::Glide { target, ticks: 0, lean: 0, slow: false });
            self.player_vertical_velocity = GLIDE_DESCENT;
        }
    }

    /// Stage 10 - pairwise contact broad phase and resolver. Documented no-op
    /// until the contact slice.
    fn stage_pairwise_contact(&mut self) {}

    /// Stage 11 - hit-record pass per object.
    ///
    /// Evidence: the pass walks each object's attack/hit list and resolves it
    /// (`docs/notes/actor-ai.md` section 1). The **producer** of a hit record is
    /// the actor base update's strike transition, which needs the animation
    /// timeline's action kind (`docs/notes/actor-ai.md` section 3). This engine
    /// has no animation timeline, so it has no evidenced source of a hit record
    /// and this pass queues none. The body is the producer seam; it does not
    /// manufacture a hit to keep the pass busy.
    fn stage_hit_list(&mut self) {}

    /// Stage 12 - generic per-object tick.
    ///
    /// Walks the live list in live order and calls the class tick hook when one
    /// is installed. The player is in this list too, so it is updated a second
    /// time after stage 9; that double update is documented original behaviour.
    fn stage_per_object_tick(&mut self) {
        let tick = ObjectTick::step(self.tick_index);
        // Snapshot this tick's events once, in FIFO order. Stage 11 has already
        // run as a producer seam; stage 13 has not drained the queue yet, so the
        // carrier sees exactly the events that belong to this tick.
        let batch: Vec<EngineEvent> = self.events.pending().to_vec();
        for id in self.live.order().to_vec() {
            self.stats.generic_ticks = self.stats.generic_ticks.saturating_add(1);
            if self.player == Some(id) {
                self.stats.generic_player_ticks = self.stats.generic_player_ticks.saturating_add(1);
            }
            let (hook, has_actor) = match self.live.get(id) {
                Ok(object) => (hooks_for_class(object.class).tick, object.actor.is_some()),
                Err(_) => (None, false),
            };
            if let Some(hook) = hook {
                self.stats.hooked_ticks = self.stats.hooked_ticks.saturating_add(1);
                // The carrier receives only the events addressed to it, in the
                // same FIFO order. The slice is read-only: `advance` still
                // selects nothing.
                let targeted: Vec<EngineEvent> = batch
                    .iter()
                    .copied()
                    .filter(|event| event.target() == id)
                    .collect();
                if has_actor {
                    self.stats.actor_ticks = self.stats.actor_ticks.saturating_add(1);
                    self.stats.actor_events_passed = self
                        .stats
                        .actor_events_passed
                        .saturating_add(targeted.len() as u64);
                }
                if self.player == Some(id) {
                    self.stats.hooked_player_ticks =
                        self.stats.hooked_player_ticks.saturating_add(1);
                }
                hook(&mut self.world, &mut self.live, id, tick, &targeted);
            }
        }
        self.tick_monsters();
        self.tick_arms();
        self.tick_wet();
    }

    /// Stage 13 - area/trigger query pass and the defined event delivery stage.
    ///
    /// Evidence: a spatial query from a cylinder around each object
    /// (`docs/notes/actor-ai.md` section 1). The cylinder dimensions and the
    /// trigger-record source are UNKNOWN, so this pass produces no contact
    /// event. It is also the **delivery stage**: every event queued for this
    /// tick is drained here, in FIFO order, delivered to the target's event hook
    /// and then forgotten. Because the drain clears the queue, an event produced
    /// in tick N can never be delivered by tick N+1.
    fn stage_trigger_query(&mut self) {
        self.deliver_events();
        self.find_crossing();
    }

    /// Test the player's step against the doorways. The original follows bone 1
    /// of the posed model; its rest height above the feet stands for it here,
    /// but for one who swims, whose body turns about it.
    fn find_crossing(&mut self) {
        let swam = self.player_swam.take();
        let (Some(from), Some(to)) = (self.player_before, self.player_position()) else {
            return;
        };
        let raise = |mut point: [i32; 3]| {
            point[UP] += self.player_sight_point[UP];
            point
        };
        let from = swam.unwrap_or(raise(from));
        let to = self.player_swim.as_ref().map_or(raise(to), |swim| swim.pelvis());
        self.crossing = self.world.doorways.iter().position(|door| door.crossed(from, to));
    }

    /// Deliver every queued event to its target object's event hook.
    ///
    /// Delivery follows the queue's FIFO order and never reorders by class,
    /// producer or target. A target that is no longer live still counts as
    /// delivered; a null hook is the documented class opt-out and makes zero
    /// calls. The hook body is an empty witness, so this function changes no
    /// simulation state; the drain is what makes the event transient.
    fn deliver_events(&mut self) {
        let events = self.events.drain();
        for event in events {
            self.stats.events_delivered = self.stats.events_delivered.saturating_add(1);
            let target = event.target();
            let hook = self
                .live
                .get(target)
                .ok()
                .and_then(|object| hooks_for_class(object.class).event);
            if let Some(hook) = hook {
                self.stats.event_hook_calls = self.stats.event_hook_calls.saturating_add(1);
                hook(&mut self.world, target, &event);
            }
        }
    }

    /// Stage 15 - render submission as a CPU snapshot.
    ///
    /// Items are emitted in live order, so the snapshot is deterministic. No
    /// mesh is built and no backend is called.
    fn stage_render_submission(&mut self) {
        self.scene.clear();
        for (id, object) in self.live.iter() {
            self.scene.push(RenderItem {
                id,
                class: object.class.code(),
                position: object.position,
                visible: object.visible,
            });
        }
    }

    /// Stage 16 - streaming / prefetch. Documented no-op until the streaming
    /// slice.
    fn stage_streaming(&mut self) {}

    /// Stage 17 - particles. Documented no-op until the particle slice.
    fn stage_particles(&mut self) {}

    /// Stage 18 - post-frame spawn/despawn bookkeeping and tracker recompute.
    ///
    /// Despawns are applied first, then spawns, then the tracker is reconciled
    /// against the live names: every live name owns a ready slot (duplicates
    /// share one) and a slot whose name has no live object is released.
    fn stage_post_frame_changes(&mut self) -> Result<(), FrameError> {
        for id in std::mem::take(&mut self.despawn_queue) {
            if self.live.despawn(id).is_ok() {
                self.anchors.remove(&id);
                self.cast.lose_one(id);
                self.monsters.remove(&id);
                self.souls.remove(&id);
                self.flights.remove(&id);
                self.impaled.remove(&id);
                self.touches.remove(&id);
                self.weapons.remove(&id);
                self.skewers.remove(&id);
                self.arms.remove(&id);
                self.missiles.remove(&id);
                let freed: Vec<LiveId> = self.skewers.iter().filter(|(_, body)| **body == id).map(|(&staff, _)| staff).collect();
                for staff in freed {
                    self.skewers.remove(&staff);
                    self.rest_weapon(staff);
                }
                if self.player_held == Some(id) {
                    (self.player_held, self.player_lift) = (None, None);
                }
                self.switches.remove(&id);
                self.fixtures.remove(&id);
                self.used_fixtures.remove(&id);
                self.hazards.remove(&id);
                self.updrafts.remove(&id);
                self.pickups.remove(&id);
                self.maggots.remove(&id);
                self.movers.remove(&id);
                self.blocks.remove(&id);
                self.solids.remove(&id);
                if self.player == Some(id) {
                    self.player = None;
                }
                self.stats.despawned = self.stats.despawned.saturating_add(1);
            }
        }

        let mut placed = Vec::new();
        for mut spawn in std::mem::take(&mut self.spawn_queue) {
            keep_record(&mut self.records, &spawn);
            if let Some(anchor) = spawn.anchor.as_mut() {
                spawn.position = anchor.spawn_position(&self.realm);
            }
            let form = spawn.monster.as_ref().map_or_else(Form::default, |setup| Form { model: setup.variant.model, scale: setup.variant.scale, ..Form::default() });
            let object = LiveObject {
                class: spawn
                    .class
                    .unwrap_or_else(|| classify(&spawn.name)),
                name: spawn.name,
                position: spawn.position,
                rotation: spawn.rotation,
                visible: true,
                slot: None,
                anim_index: 0,
                form,
                // Actor initialisation runs here, in stage 18, strictly after
                // the class was captured at load-complete. It never feeds back
                // into the class.
                actor: spawn.actor.map(ActorRuntime::initial),
            };
            let position = object.position;
            let id = self.live.spawn(object);
            if let Some((slot, flags, manner)) = spawn.role {
                self.cast.enter(slot, id, flags, manner);
            }
            if let Some(switch) = spawn.switch {
                self.switches.insert(id, switch);
            }
            if let Some(updraft) = spawn.updraft {
                self.updrafts.insert(id, updraft);
            }
            if let Some(hazard) = spawn.hazard {
                self.hazards.insert(id, hazard);
            }
            let fixed = spawn.block.is_none() && spawn.mover.is_none() && spawn.monster.is_none() && spawn.weapon.is_none();
            let fixed = fixed && spawn.fixture.is_none() && spawn.pickup.is_none() && !self.switches.contains_key(&id);
            if let Some(mut touch) = spawn.touch {
                let stands = fixed && !touch.shape.is_empty() && self.live.get(id).is_ok_and(|object| crate::engine::interaction::kind_of(&object.name).is_none());
                touch.stands = stands.then_some(([i32::MIN; 3], [0; 3], None));
                self.touches.insert(id, touch);
            }
            if let Some(pickup) = spawn.pickup {
                self.pickups.insert(id, pickup);
            }
            if let Some(fixture) = spawn.fixture {
                self.fixtures.insert(id, fixture);
            }
            if let Some(weapon) = spawn.weapon {
                self.weapons.insert(id, weapon);
            }
            if let Some(mut block) = spawn.block {
                block.place(position, spawn.rotation);
                self.solids.insert(id, Arc::new(block.solid()));
                self.blocks.insert(id, block);
            }
            if let Some(mover) = spawn.mover {
                self.movers.insert(id, mover);
                self.set_solid(id);
            }
            if let Some(anchor) = spawn.anchor {
                self.anchors.insert(id, anchor);
            }
            if let Some(soul) = spawn.soul {
                self.souls.insert(id, soul);
            }
            if let Some(maggot) = spawn.maggot {
                self.maggot_born(id, maggot);
            }
            if let Some(setup) = spawn.monster {
                let footing = self.footing(position, &setup);
                let mut brain = MonsterBrain::new(setup).place(position, id.index.wrapping_mul(0x9E37_79B1));
                if self.shows_clearly(position) {
                    brain.appears();
                }
                if let (Footing::Wall, Some(wall)) = (footing, wall_behind(self.world.monster_walls(), position, brain.facing())) {
                    brain.create(footing);
                    brain.leans_on(&wall);
                    if let Ok(object) = self.live.get_mut(id) {
                        object.position = wall.place;
                    }
                } else {
                    brain.create(footing);
                }
                brain.lair(self.world.ways.marks(), self.world.placed.by_name(crate::engine::kain::WEAPON).first().is_some());
                self.monsters.insert(id, brain);
                self.arm(id, spawn.arms);
                placed.push(id);
            }
            self.stats.spawned = self.stats.spawned.saturating_add(1);
        }
        self.skewer_corpses(&placed);
        self.set_standing();

        self.recompute_tracker()
    }

    fn recompute_tracker(&mut self) -> Result<(), FrameError> {
        for id in self.live.order().to_vec() {
            let name = match self.live.get(id) {
                Ok(object) => object.name.clone(),
                Err(_) => continue,
            };
            let slot = self
                .tracker
                .acquire(&name)
                .map_err(FrameError::Tracker)?;
            self.tracker
                .complete(slot)
                .map_err(FrameError::Tracker)?;
            if let Ok(object) = self.live.get_mut(id) {
                object.slot = Some(slot);
            }
        }

        let mut live_names: Vec<String> = Vec::with_capacity(self.live.len());
        for id in self.live.order() {
            if let Ok(object) = self.live.get(*id) {
                live_names.push(object.name.clone());
            }
        }
        let stale: Vec<usize> = self
            .tracker
            .slots()
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| match slot.name() {
                Some(name) if !live_names.iter().any(|live| live.as_str() == name) => Some(index),
                _ => None,
            })
            .collect();
        for slot in stale {
            self.tracker.release(slot).map_err(FrameError::Tracker)?;
        }
        Ok(())
    }
}

fn within_radius(eye: [i32; 3], point: [i32; 3], radius: i32) -> bool {
    let dx = i64::from(point[0]) - i64::from(eye[0]);
    let dy = i64::from(point[1]) - i64::from(eye[1]);
    let dz = i64::from(point[2]) - i64::from(eye[2]);
    let radius = i64::from(radius);
    dx * dx + dy * dy + dz * dz <= radius * radius
}

fn hooks_for_class(class: RenderClass) -> Hooks {
    CLASS_TABLE
        .iter()
        .find(|entry| entry.class == class)
        .map_or(Hooks::NONE, |entry| entry.hooks)
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::engine::blood::{Blood, Flow, Wound, HAND_DROPS, WEAPON_DROPS};
    use std::sync::Arc;
    use crate::engine::doorway::Doorway;
    use crate::level::TerrainGroup;
    use super::{
        CullView, DEFAULT_CULL_RADIUS, FrameState, FrameStats, PLAYER_SPEED_UNITS_PER_TICK,
        STAGE_ORDER, Stage,
    };
    use crate::engine::actor::ActorProfile;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::determinism::world_state_hash;
    use crate::engine::events::{ContactRecord, EngineEvent, HitRecord, Message};
    use crate::engine::input::{InputButton, InputEvent};
    use crate::engine::clock::ObjectTick;
    use crate::engine::live::LiveId;
    use crate::engine::world::World;
    use crate::level::{ObjectRecord, ObjectReport};
    use std::time::Duration;

    fn record(name: &str, position: [i16; 3]) -> ObjectRecord {
        ObjectRecord {
            name: name.to_string(),
            position,
            object_type: 4,
            archetype: 7,
            instance_id: 1,
            flags: 0,
            rotation: [0; 3],
            spectral_offset: [0; 3],
            params: Vec::new(),
            spline_offset: 0,
            light_groups: [0; 2],
        }
    }

    fn world_with_raziel() -> World {
        let report = ObjectReport {
            room_offset: 0,
            count: 1,
            array_offset: 0,
            unit_id: None,
            objects: vec![record("raziel", [0, 0, 0])],
        };
        World::from_report("test".to_string(), 1, &report)
    }

    fn empty_world() -> World {
        World::from_report(
            "test".to_string(),
            1,
            &ObjectReport {
                room_offset: 0,
                count: 0,
                array_offset: 0,
                unit_id: None,
                objects: Vec::new(),
            },
        )
    }

    /// One representative name per documented class prefix.
    const CLASS_PROBES: [&str; 6] = [
        "raziel__player",
        "sreavr__probe",
        "glphicon_probe",
        "physical_probe",
        "monster_wallcr",
        "particle_dust",
    ];

    fn probe_trios() -> [[u8; 3]; 8] {
        [
            [13, 31, 31],
            [25, 16, 12],
            [9, 5, 11],
            [7, 13, 27],
            [19, 2, 11],
            [20, 3, 2],
            [9, 0, 55],
            [19, 8, 1],
        ]
    }

    fn actor_profile(ids: &[u8]) -> ActorProfile {
        ActorProfile::parse(&crate::actor::synthetic_actor("probe", ids, probe_trios()))
            .expect("a synthetic actor must parse")
            .expect("a synthetic actor must carry a block")
    }

    fn carrier_profiles(frame: &FrameState) -> Vec<(crate::actor::ActorKind, [[u8; 3]; 8], Vec<u8>)> {
        frame
            .live()
            .iter()
            .filter_map(|(_, object)| object.actor.as_ref())
            .map(|actor| {
                let profile = actor.profile();
                (
                    profile.kind,
                    profile.trios,
                    profile.entries.iter().map(|entry| entry.id).collect(),
                )
            })
            .collect()
    }

    pub(crate) fn frame() -> FrameState {
        FrameState::new(world_with_raziel())
    }

    /// The raziel world plus one vertical wall at `x = 100` spanning the
    /// horizontal `y = -500..500` and the vertical `z = -100..400`. The player
    /// starts at the origin, 100 units away.
    fn world_with_wall() -> World {
        let mut world = world_with_raziel();
        let vertices = vec![
            [100, -5000, -100],
            [100, 5000, -100],
            [100, 5000, 400],
            [100, -5000, 400],
        ];
        let faces = vec![[0u32, 1, 2], [0, 2, 3]];
        world.collision = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert!(!world.collision.is_empty(), "the test wall must be a barrier");
        world
    }

    /// A collision mesh made of upward-facing (+Z) floor quads. Each tuple is
    /// `(up, x0, x1, h0, h1)`, where `up` is the vertical coordinate and
    /// `h0..h1` is the horizontal world Y range.
    pub(crate) fn floor_mesh(quads: &[(i32, i32, i32, i32, i32)]) -> CollisionMesh {
        let mut vertices = Vec::new();
        let mut faces = Vec::new();
        for &(up, x0, x1, h0, h1) in quads {
            let base = vertices.len() as u32;
            vertices.extend([
                [x0, h0, up],
                [x1, h0, up],
                [x1, h1, up],
                [x0, h1, up],
            ]);
            faces.push([base, base + 1, base + 2]);
            faces.push([base, base + 2, base + 3]);
        }
        CollisionMesh::from_room_triangles(&vertices, &faces)
    }

    /// The raziel world plus one walkable floor at vertical `floor_up`, with the
    /// player spawned `player_up` units above it.
    pub(crate) fn world_with_floor(floor_up: i32, player_up: i16) -> World {
        let report = ObjectReport {
            room_offset: 0,
            count: 1,
            array_offset: 0,
            unit_id: None,
            objects: vec![record("raziel", [0, 0, player_up])],
        };
        let mut world = World::from_report("test".to_string(), 1, &report);
        world.collision = floor_mesh(&[(floor_up, -500, 500, -500, 500)]);
        assert!(world.collision.has_ground(), "the fixture must carry ground");
        world
    }

    /// One walkable floor at vertical `floor_up` and one downward-facing plane
    /// at `ceiling_up`, spanning the same 200x200 footprint.
    fn floor_and_ceiling_mesh(floor_up: i32, ceiling_up: i32) -> CollisionMesh {
        let mut vertices = Vec::new();
        let mut faces = Vec::new();
        vertices.extend([
            [-100, -100, floor_up],
            [100, -100, floor_up],
            [100, 100, floor_up],
            [-100, 100, floor_up],
        ]);
        faces.push([0, 1, 2]);
        faces.push([0, 2, 3]);
        let base = vertices.len() as u32;
        vertices.extend([
            [-100, -100, ceiling_up],
            [-100, 100, ceiling_up],
            [100, 100, ceiling_up],
            [100, -100, ceiling_up],
        ]);
        faces.push([base, base + 1, base + 2]);
        faces.push([base, base + 2, base + 3]);
        CollisionMesh::from_room_triangles(&vertices, &faces)
    }

    /// The raziel world at the origin with a walkable floor at 0 and a solid
    /// wall at `x = 100` tall enough that a jump cannot clear it.
    fn world_with_wall_and_floor() -> World {
        let mut world = world_with_raziel();
        let mut vertices = vec![
            [100, -5000, -100],
            [100, 5000, -100],
            [100, 5000, 2000],
            [100, -5000, 2000],
        ];
        let mut faces = vec![[0u32, 1, 2], [0, 2, 3]];
        let base = vertices.len() as u32;
        vertices.extend([
            [-5000, -5000, 0],
            [100, -5000, 0],
            [100, 5000, 0],
            [-5000, 5000, 0],
        ]);
        faces.push([base, base + 1, base + 2]);
        faces.push([base, base + 2, base + 3]);
        world.collision = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert!(!world.collision.is_empty(), "the fixture must carry a wall");
        assert!(world.collision.has_ground(), "the fixture must carry ground");
        world
    }

    pub(crate) fn tick(frame: &mut FrameState, index: u64) {
        frame
            .run_tick(ObjectTick::step(index))
            .expect("the synthetic frame must tick");
    }

    #[test]
    fn a_terrain_group_stops_blocking_when_a_script_opens_it() {
        let mut world = world_with_raziel();
        world.room.vertices = vec![[-500, -500, 0], [500, -500, 0], [0, 500, 0]];
        world.room.faces = vec![[0, 1, 2]];
        world.room.groups = vec![TerrainGroup::new(3, TerrainGroup::HIDDEN)];
        world.room.face_groups = vec![0];
        world.collision = CollisionMesh::from_room_triangles(&world.room.vertices, &world.room.solid_faces());
        let closed = world.collision.clone();
        assert!(closed.has_ground(), "what is hidden still blocks");
        let mut frame = FrameState::new(world);
        frame.set_terrain(&[TerrainGroup::new(3, TerrainGroup::HIDDEN | TerrainGroup::OPEN)]);
        assert!(!frame.world().collision.has_ground());
        frame.set_terrain(&[TerrainGroup::new(3, TerrainGroup::HIDDEN)]);
        assert_eq!(frame.world().collision, closed);
    }

    #[test]
    fn scripts_change_how_raziel_is_lit() {
        use crate::engine::{lighting::Shine, scenes::PlayerOrder};
        let mut frame = FrameState::new(world_with_raziel());
        tick(&mut frame, 0);
        let player = frame.player.expect("a player");
        assert_eq!(frame.shine(player), Shine::default());
        frame.obey_scene(PlayerOrder::Light(3));
        frame.obey_scene(PlayerOrder::Floor(false));
        assert_eq!(frame.shine(player), Shine { groups: [3, 0], floor: false, ..Default::default() });
    }

    #[test]
    fn a_shift_press_morphs_the_room_collision_and_settles_in_one_hundred_ticks() {
        use crate::engine::realm::Plane;
        use crate::level::MorphVertex;
        let mut world = world_with_raziel();
        world.room.vertices = vec![[-500, -500, 0], [500, -500, 0], [0, 500, 0]];
        world.room.faces = vec![[0, 1, 2]];
        world.collision = CollisionMesh::from_room_triangles(&world.room.vertices, &world.room.faces);
        world.morph.vertices =
            vec![MorphVertex { vertex: 2, delta: [0, 0, -200], home: [0, 500, 0] }];
        let material = world.collision.clone();
        let mut frame = FrameState::new(world);

        frame.queue_input(InputEvent::press(InputButton::Shift));
        tick(&mut frame, 0);
        assert_eq!(frame.realm().player_plane(), Plane::Spectral);
        assert_eq!(frame.take_sound_cues().iter().map(|cue| (cue.sound, cue.reach)).collect::<Vec<_>>(), [(0x1d9, 32767)]);
        assert_eq!(frame.realm().morph_time(), 0, "the morph starts on the next stage 3");
        assert_eq!(frame.world().collision, material);
        for index in 1..100 {
            tick(&mut frame, index);
        }
        assert_eq!(frame.realm().settled(), None);
        tick(&mut frame, 100);
        assert_eq!(frame.realm().settled(), Some(Plane::Spectral));
        let spectral = CollisionMesh::from_room_triangles(
            &[[-500, -500, 0], [500, -500, 0], [0, 500, -200]],
            &[[0, 1, 2]],
        );
        assert_eq!(frame.world().collision, spectral);
    }

    #[test]
    fn a_lift_stops_raziel_and_carries_him() {
        use crate::engine::movers::{PathOrder, tests::mover};
        // A plate at 7,8 that rises from 100 to 300 and turns a quarter.
        let plate = [[[-300, -300, 0], [300, -300, 0], [300, 300, 0]], [[-300, -300, 0], [300, 300, 0], [-300, 300, 0]]];
        let mut frame = FrameState::new(world_with_floor(-1000, 1100));
        let player = frame.player().unwrap();
        frame.live.get_mut(player).unwrap().position = [107, 8, 100];
        frame.queue_spawn_with_class("lift", None, [7, 8, 100], None);
        frame.furnish_spawn([0, 0, 512], None, Some(mover(0x0100_0400, 1, &plate)));
        let run = |frame: &mut FrameState, ticks: u64| {
            for _ in 0..ticks {
                frame.frame(Duration::from_nanos(16_666_667)).unwrap();
            }
            frame.player_position().unwrap()
        };
        // The plate comes in the first tick, and until then he falls.
        assert_eq!(run(&mut frame, 20), [107, 9, 100], "he stands on the plate, not on the floor");
        let id = *frame.movers.keys().next().unwrap();
        frame.movers.get_mut(&id).unwrap().obey(PathOrder::Play(true));
        let carried = run(&mut frame, 40);
        let off = [7, 108, 300].iter().zip(carried).map(|(goal, at)| (goal - at).abs()).max();
        assert!(off <= Some(2), "up with it, and round with it: {carried:?}");
        let id = *frame.movers.keys().next().unwrap();
        let (up, material) = (frame.movers[&id].frame(), frame.realm);
        frame.movers.get_mut(&id).unwrap().obey(PathOrder::GoTo(0, crate::engine::movers::Round::No));
        frame.realm = super::Realm::settled_spectral();
        run(&mut frame, 40);
        assert_eq!(frame.movers[&id].frame(), up, "a spectral Raziel stops it");
        frame.realm = material;
        run(&mut frame, 40);
        assert_eq!(frame.movers[&id].frame(), 0, "and it goes on when he is back");
        // One without the flag that takes along goes up with him, and turns under him.
        frame.movers.insert(id, mover(0x0100_0000, 1, &plate));
        frame.live.get_mut(player).unwrap().position = [107, 8, 100];
        frame.player_sight_point[2] = 400;
        run(&mut frame, 2);
        frame.movers.get_mut(&id).unwrap().obey(PathOrder::Play(true));
        assert_eq!(run(&mut frame, 40), [107, 8, 300]);
    }

    #[test]
    fn placed_objects_with_a_spectral_offset_follow_the_morph_until_they_move() {
        use crate::level::MorphVertex;
        let position = |frame: &FrameState, name: &str| {
            frame.live().iter().find(|(_, object)| object.name == name).map(|(_, o)| o.position)
        };
        let mut world = world_with_raziel();
        world.room.vertices = vec![[-500, -500, 0], [500, -500, 0], [0, 500, 0]];
        world.room.faces = vec![[0, 1, 2]];
        world.morph.vertices =
            vec![MorphVertex { vertex: 2, delta: [0, 0, -200], home: [0, 500, 0] }];
        let mut frame = FrameState::new(world);
        frame.queue_spawn_placed("otorch", None, [100, 0, 0], [0, 40, -200], None);
        frame.queue_spawn_placed("wcegg", None, [200, 0, 0], [0, 0, -100], None);
        frame.queue_spawn_placed("marker", None, [300, 0, 0], [0; 3], None);
        frame.queue_input(InputEvent::press(InputButton::Shift));
        tick(&mut frame, 0);
        assert_eq!(position(&frame, "otorch"), Some([100, 0, 0]));

        for index in 1..=50 {
            tick(&mut frame, index);
        }
        let weight = frame.realm().vertex_weight();
        assert!(weight > 0 && weight < 0x1000);
        let expected = crate::engine::realm::morph_position(
            &MorphVertex { vertex: 0, delta: [0, 40, -200], home: [100, 0, 0] },
            weight,
        );
        assert_eq!(position(&frame, "otorch"), Some(expected.map(i32::from)));
        // The egg moves by itself mid-morph: the morph never touches it again.
        let egg = frame.live().iter().find(|(_, o)| o.name == "wcegg").map(|(id, _)| id).unwrap();
        frame.live.get_mut(egg).unwrap().position = [210, 0, 0];

        for index in 51..=100 {
            tick(&mut frame, index);
        }
        assert_eq!(frame.realm().morph_type(), 1);
        assert_eq!(position(&frame, "otorch"), Some([100, 40, -200]));
        assert_eq!(position(&frame, "wcegg"), Some([210, 0, 0]));
        assert_eq!(position(&frame, "marker"), Some([300, 0, 0]), "zero offset never moves");

        // An object created while the world is spectral starts there.
        frame.queue_spawn_placed("flamegs", None, [0, 0, 0], [5, 6, 7], None);
        tick(&mut frame, 101);
        assert_eq!(position(&frame, "flamegs"), Some([5, 6, 7]));
    }

    #[test]
    fn the_driver_invokes_the_eighteen_stages_in_order() {
        let mut frame = frame();
        tick(&mut frame, 0);
        assert_eq!(frame.stage_trace(), STAGE_ORDER);
        assert_eq!(frame.stage_trace().len(), 18);
        assert_eq!(frame.ticks(), 1);
    }

    #[test]
    fn enter_unit_keeps_the_player_and_releases_the_old_live_set() {
        let mut frame = frame();
        let player = frame.player().expect("the fixture binds a player");
        frame.queue_spawn("capsule0", [10, 0, 0]);
        tick(&mut frame, 0);
        assert_eq!(frame.live().len(), 2, "player plus the spawned actor");

        let world = World::from_report(
            "under2".to_string(),
            2,
            &ObjectReport {
                room_offset: 0,
                count: 1,
                array_offset: 0,
                unit_id: None,
                objects: vec![record("monster_wallcr", [5, 0, 0])],
            },
        );
        frame.enter_unit(world, [7, 8, 9]);

        assert_eq!(frame.player(), Some(player), "the player keeps its identity");
        assert_eq!(frame.player_position(), Some([7, 8, 9]));
        assert_eq!(frame.live().len(), 1, "the old unit's actors are released");
        assert_eq!(frame.world().level.name, "under2");
        assert_eq!(frame.ticks(), 1, "the global tick count survives the swap");
        assert_eq!(frame.tracker().ready_slots().count(), 0);
    }

    #[test]
    fn the_floor_of_the_next_unit_holds_him_where_his_own_has_none() {
        // His floor ends at 500; that of the next unit begins there, 60 lower.
        let next = floor_mesh(&[(100, -500, 500, -500, 500)]);
        let stands = |around: &[(&CollisionMesh, [i32; 3])]| {
            let mut frame = FrameState::new(world_with_floor(0, 0));
            tick(&mut frame, 0);
            assert!(frame.player_grounded());
            frame.place_player([0, 560, 0]);
            frame.tell_floors_beyond(around);
            tick(&mut frame, 1);
            (frame.player_grounded(), frame.player_position().expect("a player")[2])
        };
        assert!(!stands(&[]).0, "nothing there");
        assert_eq!(stands(&[(&next, [0, 1000, -160])]), (true, -60));
        assert!(!stands(&[(&next, [0, 3000, -160])]).0, "too far away");
    }

    #[test]
    fn walking_through_a_doorway_keeps_the_movement_and_shifts_the_place() {
        let door = Doorway {
            target: "under2".to_string(),
            faces: vec![[[-9000, 40, -9000], [9000, 40, -9000], [0, 40, 9000]]],
            ..Doorway::default()
        };
        let mut world = world_with_raziel();
        world.doorways = vec![door.clone()];
        let mut frame = FrameState::new(world.clone());
        let start = frame.player_position().expect("a player");
        frame.queue_input(InputEvent::press(InputButton::Forward));
        let mut crossed = None;
        for index in 0..20 {
            tick(&mut frame, index);
            crossed = frame.take_crossing();
            if crossed.is_some() {
                break;
            }
        }
        assert_eq!(crossed, Some(door));
        let at = frame.player_position().expect("a player");
        assert!(at[1] > 40 && at[1] > start[1], "just past the doorway: {at:?}");
        let player = frame.player();

        let object = crate::engine::live::LiveObject { name: "left".into(), ..frame.live.get(player.expect("a player")).expect("live").clone() };
        let torch = frame.live.spawn(crate::engine::live::LiveObject { name: "hndtrch".into(), ..object.clone() });
        frame.weapons.insert(torch, torch_weapon(true));
        frame.player_held = Some(torch);
        frame.live.spawn(object);
        let mut next = FrameState::without_player(world_with_raziel());
        assert!(next.live().is_empty(), "the next unit has no second Raziel");
        frame.walk_into_unit(&mut next, [1000, -2000, 5]);
        assert_eq!(frame.live().len(), 2);
        assert!(frame.held_weapon().is_some_and(|torch| torch.lit), "the torch in his hand comes along");
        assert!(next.weapons.is_empty() && next.player_held.is_none());
        assert_eq!(next.live().iter().map(|(_, object)| object.name.as_str()).collect::<Vec<_>>(), ["left"]);
        assert_eq!((next.player(), next.world().doorways.len()), (None, 1));
        assert_eq!(frame.player_position(), Some([at[0] + 1000, at[1] - 2000, at[2] + 5]));
        tick(&mut frame, 20);
        assert!(frame.player_moving(), "the held button still walks");
        assert!(frame.take_crossing().is_none());
    }

    #[test]
    fn the_player_falls_down_a_shaft_and_out_of_it() {
        let mut world = world_with_raziel();
        let wall = ([[9000, -9000, -9000], [9000, 9000, -9000], [9000, 0, 9000]], [[0, 1, 2]]);
        world.collision = CollisionMesh::from_room_triangles(&wall.0, &wall.1);
        let mut still = FrameState::new(world.clone());
        let start = still.player_position().expect("a player");
        tick(&mut still, 0);
        assert_eq!(still.player_position(), Some(start), "a room without ways out is not a shaft");

        let below = start[2] - 200;
        world.doorways = vec![Doorway {
            faces: vec![[[-9000, -9000, below], [9000, -9000, below], [0, 9000, below]]],
            ..Doorway::default()
        }];
        let mut frame = FrameState::new(world);
        let crossed = (0..120).any(|index| {
            tick(&mut frame, index);
            frame.take_crossing().is_some()
        });
        assert!(crossed, "{:?}", frame.player_position());
    }

    #[test]
    fn a_fall_out_of_the_level_ends_where_he_last_stood() {
        let mut world = world_with_raziel();
        world.collision = floor_mesh(&[(0, -300, 300, -300, 300)]);
        let mut frame = FrameState::new(world);
        frame.place_player([0, 0, 0]);
        frame.queue_input(InputEvent::press(InputButton::Right));
        for index in 0..200 {
            tick(&mut frame, index);
            if frame.player_rescues() > 0 {
                break;
            }
        }
        assert_eq!(frame.player_rescues(), 1);
        let at = frame.player_position().expect("a player");
        assert!((200..=300).contains(&at[0]) && at[2] == 0, "{at:?}");
    }

    #[test]
    fn a_fall_down_a_chasm_goes_on_to_its_bottom() {
        let mut world = world_with_raziel();
        // A floor, and a wall that goes far down under its edge.
        let vertices = [[-300, -300, 0], [300, -300, 0], [300, 300, 0], [-300, 300, 0], [4000, -300, -9000], [4000, 300, -9000], [4000, 0, 0]];
        world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [4, 5, 6]]);
        let mut frame = FrameState::new(world);
        frame.place_player([0, 0, 0]);
        frame.queue_input(InputEvent::press(InputButton::Right));
        let mut deepest = 0;
        for index in 0..400 {
            tick(&mut frame, index);
            if frame.player_rescues() > 0 {
                break;
            }
            deepest = frame.player_position().expect("a player")[2].min(deepest);
        }
        assert_eq!(frame.player_rescues(), 1);
        assert!(deepest < -10_000, "{deepest}");
    }

    #[test]
    fn a_running_jump_goes_up_a_slope_and_not_under_it() {
        for rise in [200, 900, 1900] {
            let mut world = world_with_raziel();
            let vertices = [[0, -9000, 0], [2000, -9000, rise], [2000, 9000, rise], [0, 9000, 0]];
            world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3]]);
            let mut frame = FrameState::new(world);
            frame.set_player_sight_point([0, 0, 400]);
            frame.place_player([100, 0, rise / 20]);
            frame.queue_input(InputEvent::press(InputButton::Right));
            (0..10).for_each(|index| tick(&mut frame, index));
            frame.queue_input(InputEvent::press(InputButton::Jump));
            let mut top = 0;
            for index in 10..50 {
                tick(&mut frame, index);
                let at = frame.player_position().expect("a player");
                let over = at[2] - at[0] * rise / 2000;
                assert!(over >= -2, "rise {rise}: {at:?}");
                top = top.max(over);
            }
            assert!(top > 100 || rise == 1900, "rise {rise}: he left the ground, {top}");
        }
    }

    #[test]
    fn a_steep_slope_carries_him_down_and_a_gentle_one_does_not() {
        let slope = |rise: i32| {
            let mut world = world_with_raziel();
            let vertices = [[0, -9000, 0], [2000, -9000, rise], [2000, 9000, rise], [0, 9000, 0]];
            world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3]]);
            let mut frame = FrameState::new(world);
            frame.set_player_sight_point([0, 0, 400]);
            frame.place_player([1000, 0, rise / 2]);
            frame.queue_input(InputEvent::press(InputButton::Right));
            (0..10).for_each(|index| tick(&mut frame, index));
            (frame.player_position().expect("a player"), frame.sounding())
        };
        let (gentle, sound) = slope(1900);
        assert!(gentle[0] > 1200 && gentle[2] > 1100 && sound.is_none(), "43 degrees: he climbs, {gentle:?}");
        let (steep, sound) = slope(2800);
        assert_eq!(sound, Some(crate::engine::hum::Held::Slide));
        assert!(steep[0] < 950, "54 degrees: he slides, {steep:?}");
    }

    #[test]
    fn he_slides_with_his_face_or_his_back_to_the_way_down_and_faster_and_faster() {
        let slide = |facing: i64| {
            let mut world = world_with_raziel();
            let vertices = [[0, -9000, 0], [6000, -9000, 8400], [6000, 9000, 8400], [0, 9000, 0], [-9000, -9000, 0], [-9000, 9000, 0]];
            world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [4, 0, 3], [4, 3, 5]]);
            let mut frame = FrameState::new(world);
            frame.set_player_sight_point([0, 0, 400]);
            frame.place_player([5500, 0, 7700]);
            (frame.player_facing, frame.player_grounded) = (Some(facing), true);
            // Nothing that he wants to do is heard.
            frame.queue_input(InputEvent::press(InputButton::Jump));
            frame.queue_input(InputEvent::press(InputButton::Right));
            let mut ways = vec![frame.player_position().expect("a player")[0]];
            let mut clips = Vec::new();
            let mut turned = None;
            for index in 0..400 {
                tick(&mut frame, index);
                let at = frame.player_position().expect("a player");
                if frame.player_slide.is_none() && index > 1 {
                    return (ways, clips, turned, at);
                }
                assert!(frame.player_grounded && frame.player_jump.is_none(), "{index}: {at:?}");
                clips.extend(frame.player_clip().map(|clip| clip.clip));
                ways.push(at[0]);
                turned = frame.player_facing;
            }
            panic!("he never got off it: {ways:?}");
        };
        let down = crate::pose::binary_yaw_from_direction(-1.0, 0.0).expect("a way").round() as i64;
        for (facing, clip, turned) in [(down + 0x300, 73, down), (down - 0x700, 77, down + 0x800)] {
            let (ways, clips, facing, end) = slide(facing & 0xfff);
            assert!(clips[2..].iter().all(|one| *one == clip), "{clips:?}");
            assert_eq!(facing.map(|facing| facing & 0xfff), Some(turned & 0xfff));
            // 54 degrees: 48 a frame straight down are 11 across in a tick.
            assert_eq!(ways[4] - ways[3], -11, "{ways:?}");
            assert!(ways[ways.len() - 2] - ways[ways.len() - 1] > 30, "{ways:?}");
            // Off it he can walk again, and does.
            assert!(end[0] <= 30, "{end:?}");
        }
    }

    #[test]
    fn he_slides_down_a_face_too_steep_for_a_floor_too() {
        // 70 degrees, down to a floor.
        let mut world = world_with_raziel();
        let vertices = [[0, -9000, 0], [1000, -9000, 2750], [1000, 9000, 2750], [0, 9000, 0], [-9000, -9000, 0], [-9000, 9000, 0]];
        world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [4, 0, 3], [4, 3, 5]]);
        let mut frame = FrameState::new(world);
        frame.set_player_sight_point([0, 0, 400]);
        frame.place_player([600, 0, 2000]);
        frame.player_facing = Some(0);
        let mut slid = 0;
        for index in 0..200 {
            if slid == 3 {
                frame.queue_input(InputEvent::press(InputButton::Jump));
            }
            tick(&mut frame, index);
            if frame.player_slide.is_some() {
                slid += 1;
                assert_eq!((clip_of(&frame), frame.player_facing, frame.player_jump.is_none()), (Some(77), Some(0), true), "his back to the way down");
            }
        }
        let at = frame.player_position().expect("a player");
        assert!(slid > 10 && frame.player_slide.is_none() && frame.player_grounded && at[0] <= 30 && at[2] == 0, "{slid} {at:?}");
    }

    /// A floor that ends at y = 0, far over another, and he runs to the edge along `-y`.
    fn by_an_edge(from: [i32; 3]) -> FrameState {
        let mut world = world_with_raziel();
        let vertices = [[-9000, 0, 0], [9000, 0, 0], [9000, 9000, 0], [-9000, 9000, 0], [-9000, -9000, -6000], [9000, -9000, -6000], [9000, 9000, -6000], [-9000, 9000, -6000]];
        world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]]);
        let mut frame = FrameState::new(world);
        frame.place_player(from);
        frame.player_facing = Some(3072);
        frame
    }

    #[test]
    fn walking_off_an_edge_he_falls_without_the_speed_of_his_walk() {
        let run = |below: i64| {
            let mut frame = by_an_edge([0, 200, 0]);
            frame.falls_below = below;
            frame.queue_input(InputEvent::press(InputButton::Back));
            let mut steps = Vec::new();
            for index in 0..60 {
                let before = frame.player_position().expect("a player");
                tick(&mut frame, index);
                let after = frame.player_position().expect("a player");
                if !frame.player_grounded {
                    steps.push((frame.player_jump.is_some(), before[1] - after[1]));
                }
            }
            steps
        };
        let (first, later) = (run(super::FALL_STATE_BELOW), run(super::FALL_AFTER_ATTACK_BELOW));
        let walks = |steps: &[(bool, i32)]| steps.iter().filter(|(falls, _)| !falls).count();
        assert!(walks(&first) > 1 && walks(&later) > walks(&first) + 5, "{first:?} {later:?}");
        for steps in [first, later] {
            let at = walks(&steps);
            assert!(steps[at - 1].1 >= 28 && steps[at + 1].1 < 16, "{steps:?}");
            assert_eq!(steps[at + 21].1 - steps[at + 1].1, 20, "4 more per frame, in each of them");
        }
    }

    /// He stands on a floor with the clips of his gaits, and looks along `+y`.
    fn with_gaits() -> FrameState {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        frame.world.collision = floor_mesh(&[(0, -9000, 9000, -9000, 9000)]);
        frame.set_player_moves(gait_moves());
        tick(&mut frame, 0);
        frame.player_facing = Some(1024);
        frame
    }

    #[test]
    fn a_turn_on_the_spot_is_fast_and_ends_with_the_stick() {
        let mut frame = with_gaits();
        frame.queue_input(InputEvent::press(InputButton::Back));
        (1..=4).for_each(|index| tick(&mut frame, index));
        assert_eq!(frame.player_facing.map(|facing| (facing - 1024).rem_euclid(4096)), Some(4 * 128), "half a circle in 8 frames");
        frame.queue_input(InputEvent::release(InputButton::Back));
        (5..10).for_each(|index| tick(&mut frame, index));
        assert_eq!(frame.player_facing, Some(1024 + 4 * 128));
    }

    #[test]
    fn a_jump_out_of_a_turn_runs_and_out_of_a_stop_it_does_not() {
        let mut frame = with_gaits();
        frame.queue_input(InputEvent::press(InputButton::Back));
        tick(&mut frame, 1);
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, 2);
        assert!(matches!(frame.player_jump, Some(super::PlayerJump::Prepare { kind: super::JumpKind::Running, .. })), "{:?}", frame.player_jump);
        tick(&mut frame, 3);
        assert_eq!(frame.player_facing, Some(1024 + 2 * 128), "he goes on turning as fast");

        let mut frame = with_gaits();
        frame.queue_input(InputEvent::press(InputButton::Forward));
        (1..40).for_each(|index| tick(&mut frame, index));
        frame.queue_input(InputEvent::release(InputButton::Forward));
        tick(&mut frame, 40);
        assert!(frame.player_grounded && matches!(frame.stride, super::Stride::Stop(_)), "{:?}", frame.stride);
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, 41);
        assert_eq!((clip_of(&frame), matches!(frame.player_jump, Some(super::PlayerJump::Prepare { ticks: 4, .. }))), (Some(26), true));
        (42..46).for_each(|index| tick(&mut frame, index));
        assert_eq!(clip_of(&frame), Some(35));
    }

    #[test]
    fn just_off_an_edge_he_can_still_jump() {
        for (below, jumps) in [(super::FALL_STATE_BELOW, false), (super::FALL_AFTER_ATTACK_BELOW, true)] {
            let mut frame = by_an_edge([0, -200, 0]);
            frame.falls_below = below;
            for index in 0..8 {
                tick(&mut frame, index);
            }
            frame.queue_input(InputEvent::press(InputButton::Jump));
            let height = frame.player_position().map(|at| at[2]);
            tick(&mut frame, 8);
            tick(&mut frame, 9);
            assert_eq!(matches!(frame.player_jump, Some(super::PlayerJump::Prepare { .. })), jumps, "{:?}", frame.player_jump);
            assert_eq!(frame.player_position().map(|at| at[2]) == height, jumps, "he hangs there while he crouches");
        }
    }

    #[test]
    fn a_running_jump_gains_speed_once_its_button_is_let_go() {
        let far = |held: u64| {
            let mut frame = by_an_edge([0, 8000, 0]);
            frame.queue_input(InputEvent::press(InputButton::Back));
            for index in 0..10 {
                tick(&mut frame, index);
            }
            let from = frame.player_position().expect("a player");
            frame.queue_input(InputEvent::press(InputButton::Jump));
            for index in 0..30 {
                if index == held {
                    frame.queue_input(InputEvent::release(InputButton::Jump));
                }
                tick(&mut frame, 10 + index);
            }
            from[1] - frame.player_position().expect("a player")[1]
        };
        let (short, later, never) = (far(2), far(15), far(99));
        assert!(short > later && later > never, "{short} {later} {never}");
    }

    #[test]
    fn sliding_by_an_edge_he_takes_hold_of_it() {
        // A wall across y = -300 up to 1000, and at its foot a slope of 54 degrees away from it.
        let vertices = [
            [-1000, -300, 700], [1000, -300, 700], [1000, -300, 1000], [-1000, -300, 1000],
            [-1000, -2000, 1000], [1000, -2000, 1000], [-1000, 1700, -2100], [1000, 1700, -2100],
        ];
        let mut frame = under_a_ledge();
        frame.world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [3, 2, 5], [3, 5, 4], [0, 1, 7], [0, 7, 6]]);
        frame.place_player([0, -240, 616]);
        frame.player_facing = Some(3072);
        let slid = (0..30).find(|&index| {
            tick(&mut frame, index);
            frame.player_ledge.is_some()
        });
        assert!(slid.is_some_and(|ticks| ticks > 0) && frame.player_slide.is_none(), "{slid:?} {:?}", frame.player_position());
        assert_eq!(frame.player_position().map(|at| at[2]), Some(1000 - crate::engine::climb::HANG_DOWN));
    }

    #[test]
    fn at_the_foot_of_a_slope_he_is_put_back_on_the_floor_and_does_not_slide() {
        for (from, slides) in [(15, false), (60, true)] {
            let mut world = world_with_raziel();
            let vertices = [[0, -9000, 0], [6000, -9000, 8400], [6000, 9000, 8400], [0, 9000, 0], [-9000, -9000, 0], [-9000, 9000, 0]];
            world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [4, 0, 3], [4, 3, 5]]);
            let mut frame = FrameState::new(world);
            frame.set_player_sight_point([0, 0, 400]);
            frame.place_player([from, 0, from * 7 / 5]);
            let mut slid = false;
            for index in 0..20 {
                tick(&mut frame, index);
                slid |= frame.player_slide.is_some();
            }
            let at = frame.player_position().expect("a player");
            assert_eq!((slid, at[0] <= 0, at[2]), (slides, true, 0), "{from}: {at:?}");
        }
    }

    #[test]
    fn a_script_says_how_steep_a_slope_he_stands_on() {
        use crate::engine::scenes::PlayerOrder;
        // 54 degrees.
        let mut world = world_with_raziel();
        let vertices = [[0, -9000, 0], [2000, -9000, 2800], [2000, 9000, 2800], [0, 9000, 0]];
        world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3]]);
        for (limit, slides) in [(Some(70), false), (Some(90), false), (Some(43), true), (None, true)] {
            let mut frame = FrameState::new(world.clone());
            frame.obey_scene(PlayerOrder::Steepest(Some(70)));
            frame.obey_scene(PlayerOrder::Steepest(limit));
            frame.place_player([1000, 0, 1400]);
            run(&mut frame, 0, 10);
            let at = frame.player_position().expect("a player");
            assert_eq!(at[0] < 900, slides, "{limit:?}: {at:?}");
        }
    }

    #[test]
    fn a_script_pushes_a_block_over_an_edge() {
        let (mut frame, id) = with_block_on(1500, &[(0, -5000, 5000, -5000, 1900), (-700, -5000, 5000, 1900, 5000)]);
        assert!(frame.block_way(id, [0, 1500, 0], [0, 1]) == crate::engine::blocks::Way::Edge(-700));
        frame.cast.join(Some(7), id, crate::engine::cast::Part::default());
        frame.direct(7, super::CastOrder::Shove(0));
        run(&mut frame, 1, 200);
        assert_eq!(block_at(&frame, id), [0, 1500 + 640, -700]);
    }

    #[test]
    fn a_script_ends_him_wherever_he_is() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.obey_scene(crate::engine::scenes::PlayerOrder::Perish);
        run(&mut frame, 1, 132);
        assert_ne!(frame.player_view().done & super::PlayerView::PERISHED, 0);
        assert_eq!((frame.player_health(), frame.realm.player_plane()), (50_000, crate::engine::realm::Plane::Spectral));
    }

    #[test]
    fn a_doorway_to_nowhere_puts_the_player_back() {
        let mut frame = frame();
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 0);
        let at = frame.player_position();
        tick(&mut frame, 1);
        assert_ne!(frame.player_position(), at);
        frame.step_back();
        assert_eq!(frame.player_position(), at);
    }

    #[test]
    fn enter_unit_spawns_a_player_when_the_previous_unit_had_none() {
        let mut frame = FrameState::new(empty_world());
        assert!(frame.player().is_none());
        frame.enter_unit(world_with_raziel(), [3, 4, 5]);
        assert_eq!(frame.player_position(), Some([3, 4, 5]));
        assert_eq!(frame.live().len(), 1);
    }

    #[test]
    fn the_player_is_ticked_directly_and_again_in_the_generic_pass() {
        let mut frame = frame();
        tick(&mut frame, 0);

        let stats = frame.stats();
        assert_eq!(stats.direct_player_ticks, 1, "stage 9 updates the player");
        assert_eq!(
            stats.generic_player_ticks, 1,
            "the player is also an ordinary live object in stage 12"
        );
        assert_eq!(
            stats.hooked_player_ticks, 1,
            "the Raziel class installs the non-null tick hook"
        );
        assert_eq!(stats.generic_ticks, frame.live().len() as u64);
        assert_eq!(
            stats.hooked_ticks, stats.generic_ticks,
            "every synthetic live object carries a tick hook in this fixture"
        );

        tick(&mut frame, 1);
        let stats = frame.stats();
        assert_eq!((stats.direct_player_ticks, stats.generic_player_ticks), (2, 2));
    }

    #[test]
    fn only_the_two_class_table_tick_rows_receive_the_per_object_pass() {
        let mut frame = FrameState::new(empty_world());
        for name in CLASS_PROBES {
            frame.queue_spawn(name, [0, 0, 0]);
        }
        // Stage 18 of the first tick applies the deferred spawns; stage 12 of
        // the second tick is the first pass that sees all six objects.
        tick(&mut frame, 0);
        assert_eq!(frame.live().len(), CLASS_PROBES.len());

        let expected_hooks = frame
            .live()
            .iter()
            .filter(|(_, object)| super::hooks_for_class(object.class).tick.is_some())
            .count() as u64;
        assert_eq!(
            expected_hooks, 2,
            "the class table installs a tick only for raziel__ and monster_"
        );

        tick(&mut frame, 1);
        let stats = frame.stats();
        assert_eq!(
            stats.generic_ticks,
            CLASS_PROBES.len() as u64,
            "stage 12 visits every live object"
        );
        assert_eq!(
            stats.hooked_ticks, expected_hooks,
            "only the two tick rows run a body; the other four make zero calls"
        );
        assert_eq!(
            stats.actor_ticks, 0,
            "no live object carries an actor profile in this fixture"
        );

        for index in 2..7 {
            tick(&mut frame, index);
        }
        let stats = frame.stats();
        assert_eq!(stats.generic_ticks, 6 * CLASS_PROBES.len() as u64);
        assert_eq!(
            stats.hooked_ticks,
            6 * expected_hooks,
            "the dispatch is stable across ticks and never drifts to another class"
        );
    }

    #[test]
    fn the_four_non_tick_classes_never_reach_the_actor_pass() {
        let mut frame = FrameState::new(empty_world());
        for name in ["sreavr__probe", "glphicon_probe", "physical_probe", "particle_dust"] {
            frame.queue_spawn(name, [0, 0, 0]);
        }
        tick(&mut frame, 0);
        for index in 1..11 {
            tick(&mut frame, index);
        }

        let stats = frame.stats();
        assert_eq!(stats.generic_ticks, 10 * 4);
        assert_eq!(stats.hooked_ticks, 0, "no non-tick class may run a tick body");
        assert_eq!(stats.actor_ticks, 0);
    }

    #[test]
    fn a_monster_instance_is_classified_from_its_loaded_class_not_its_name() {
        let mut frame = FrameState::new(empty_world());
        let profile = actor_profile(&[0x18, 0x25]);

        // Real-data shape: the placed instance is bare `skinner`; the loaded
        // model supplied the monster row. Contrast: the same bare name with no
        // model class stays unclassified.
        frame.queue_spawn_with_class(
            "skinner",
            Some(crate::engine::class::RenderClass::Monster),
            [0, 0, 0],
            Some(profile),
        );
        frame.queue_spawn("skinner", [1, 0, 0]);

        // Stage 18 of tick 0 applies the spawns; stage 12 of tick 1 sees them.
        tick(&mut frame, 0);
        tick(&mut frame, 1);

        let live: Vec<_> = frame.live().iter().map(|(_, object)| object).collect();
        assert_eq!(live.len(), 2);
        // The carrier is the stable key that separates the two same-named objects.
        let keyed = live
            .iter()
            .find(|object| object.actor.is_some())
            .expect("class-keyed spawn");
        let bare = live
            .iter()
            .find(|object| object.actor.is_none())
            .expect("bare spawn");
        assert_eq!(
            keyed.class,
            crate::engine::class::RenderClass::Monster,
            "the loaded class must select the monster row"
        );
        assert!(keyed.actor.is_some(), "the monster carrier is attached");
        assert_eq!(
            bare.class,
            crate::engine::class::RenderClass::Unclassified,
            "the bare instance name must not be the class key"
        );
        assert!(bare.actor.is_none());

        let stats = frame.stats();
        assert_eq!(stats.hooked_ticks, 1, "only the class-keyed monster ticks");
        assert_eq!(stats.actor_ticks, 1, "and its carrier is advanced");
    }

    #[test]
    fn the_class_is_fixed_before_actor_initialisation_runs() {
        let mut frame = FrameState::new(empty_world());
        let profile = actor_profile(&[0x18, 0x25]);

        frame.queue_spawn_with_class(
            "skinner_",
            Some(crate::engine::class::RenderClass::Physical),
            [0, 0, 0],
            Some(profile),
        );

        assert_eq!(frame.pending_changes().0, 1, "the spawn is still deferred");
        assert!(frame.live().is_empty(), "no actor exists before stage 18");

        // Stage 18 initialises the actor carrier. The class was already fixed in
        // the deferred spawn, so it cannot be re-derived from the profile.
        tick(&mut frame, 0);
        let object = frame
            .live()
            .iter()
            .map(|(_, object)| object)
            .next()
            .expect("the deferred spawn is applied");
        assert_eq!(
            object.class,
            crate::engine::class::RenderClass::Physical,
            "the load-time class survives actor initialisation"
        );
        let actor = object.actor.as_ref().expect("the profile is initialised");
        assert_eq!(
            actor.profile().kind,
            crate::actor::ActorKind::Monster,
            "the profile kind is not the class source"
        );
    }

    #[test]
    fn non_tick_classes_install_no_hook() {
        let mut frame = FrameState::new(empty_world());
        for class in [
            crate::engine::class::RenderClass::Sreavr,
            crate::engine::class::RenderClass::GlyphIcon,
            crate::engine::class::RenderClass::Physical,
            crate::engine::class::RenderClass::Particle,
        ] {
            frame.queue_spawn_with_class("probe", Some(class), [0, 0, 0], None);
        }
        tick(&mut frame, 0);
        for index in 1..6 {
            tick(&mut frame, index);
        }

        let stats = frame.stats();
        assert_eq!(stats.generic_ticks, 5 * 4);
        assert_eq!(
            stats.hooked_ticks, 0,
            "no non-tick class may install a hook"
        );
        assert_eq!(stats.actor_ticks, 0);
    }

    #[test]
    fn actor_state_sequence_is_stable_and_repeatable() {
        fn run() -> (Vec<Vec<(u8, u8)>>, u64) {
            let mut frame = FrameState::new(empty_world());
            let profile = actor_profile(&[0x18, 0x25]);
            frame.queue_spawn_loaded("monster_wallcr", [1, 0, 0], Some(profile.clone()));
            frame.queue_spawn_loaded("raziel__probe", [2, 0, 0], Some(profile));
            tick(&mut frame, 0);

            let mut sequence = Vec::new();
            for index in 1..=20 {
                tick(&mut frame, index);
                sequence.push(
                    frame
                        .live()
                        .iter()
                        .map(|(_, object)| {
                            let actor = object.actor.as_ref().expect("both probes are actors");
                            (actor.relation(), actor.current())
                        })
                        .collect::<Vec<_>>(),
                );
            }
            (sequence, frame.stats().actor_ticks)
        }

        let (first, first_ticks) = run();
        let (second, second_ticks) = run();
        assert_eq!(
            first, second,
            "the same actor world must replay the same per-tick runtime state"
        );
        assert_eq!(first_ticks, second_ticks);
        assert_eq!(
            first_ticks,
            2 * 20,
            "both tick classes reach an actor carrier on every tick"
        );
        assert!(
            first.iter().all(|row| row == &vec![(0u8, 0u8); 2]),
            "no relation or action id is selected while the decision body is UNKNOWN"
        );
    }

    #[test]
    fn profile_data_is_observable_and_unchanged_by_ticking() {
        let mut frame = FrameState::new(empty_world());
        let profile = actor_profile(&[0x18, 0x25, 0x26]);
        frame.queue_spawn_loaded("monster_wallcr", [0, 0, 0], Some(profile.clone()));
        tick(&mut frame, 0);

        let before = carrier_profiles(&frame);
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].1, probe_trios());
        assert_eq!(before[0].2, vec![0x18, 0x25, 0x26]);

        for index in 1..=30 {
            tick(&mut frame, index);
        }

        assert_eq!(
            carrier_profiles(&frame),
            before,
            "ticking must not consume, reorder or reinterpret the behaviour data"
        );
        assert_eq!(
            frame
                .live()
                .iter()
                .find(|(_, object)| object.name == "monster_wallcr")
                .and_then(|(_, object)| object.actor.as_ref())
                .expect("the carrier survives")
                .current(),
            0,
            "the profile ids stay data; no id is copied into the current state"
        );
    }

    #[test]
    fn a_non_actor_class_never_advances_an_actor_carrier() {
        let mut frame = FrameState::new(empty_world());
        frame.queue_spawn_loaded("particle_dust", [0, 0, 0], Some(actor_profile(&[0x18])));
        // A tick class with no actor block is hooked but has nothing to advance.
        frame.queue_spawn_loaded("monster_wallcr", [1, 0, 0], None);
        tick(&mut frame, 0);

        for index in 1..=10 {
            tick(&mut frame, index);
        }

        let stats = frame.stats();
        assert_eq!(stats.generic_ticks, 10 * 2);
        assert_eq!(
            stats.hooked_ticks, 10,
            "only the monster row installs a tick; the particle class never does"
        );
        assert_eq!(
            stats.actor_ticks, 0,
            "the particle carrier is never advanced and the monster has no carrier"
        );

        let particle = frame
            .live()
            .iter()
            .find(|(_, object)| object.name == "particle_dust")
            .and_then(|(_, object)| object.actor.as_ref())
            .expect("the non-actor class still carries the data it was given");
        assert_eq!((particle.relation(), particle.current()), (0, 0));
    }

    #[test]
    fn zero_input_leaves_the_player_position_unchanged() {
        let mut frame = frame();
        let before = frame.player_position().expect("the player is bound");
        for index in 0..60 {
            tick(&mut frame, index);
        }
        assert_eq!(frame.queued_input_len(), 0);
        assert_eq!(frame.player_position(), Some(before));
        assert_eq!(frame.ticks(), 60);
    }

    fn monster_position(frame: &FrameState, name: &str) -> [i32; 3] {
        let id = id_of(frame, name);
        frame.live().get(id).expect("the monster is live").position
    }

    /// A zone whose spawn sits far from the world origin, like the real
    /// `cathy28` (`raziel` at `-2849,5455,11510`). The second object is 600
    /// units away, well inside the default radius but far outside it when the
    /// eye is pinned to the origin.
    fn world_spawned_far_from_origin() -> World {
        World::from_report(
            "cathy28".to_string(),
            1,
            &ObjectReport {
                room_offset: 0,
                count: 2,
                array_offset: 0,
                unit_id: None,
                objects: vec![
                    record("raziel", [9000, -7000, 11510]),
                    record("monster_wallcr", [9600, -7000, 11510]),
                ],
            },
        )
    }

    #[test]
    fn an_origin_fixed_eye_culls_every_actor_in_an_offset_zone() {
        // The regression fixture: without the driver sync, stage 6 uses
        // `CullView::default()` and both actors are outside the 4096 radius.
        let mut frame = FrameState::new(world_spawned_far_from_origin());
        frame.queue_spawn("monster_wallcr", [9600, -7000, 11510]);
        tick(&mut frame, 0); // stage 18 realizes the enemy after tick 0
        assert_eq!(frame.live().len(), 2);
        assert_eq!(frame.view(), CullView::default());

        tick(&mut frame, 1);
        assert_eq!(
            frame.scratch().activated(),
            0,
            "the origin eye must not reach the offset spawn"
        );
        assert_eq!(frame.scratch().culled(), 2);
        let player = frame.player().expect("the player is bound");
        assert!(!frame.live().get(player).expect("live player").visible);
    }

    #[test]
    fn cull_follows_the_player_so_an_offset_zone_draws_its_actors() {
        let mut frame = FrameState::new(world_spawned_far_from_origin());
        frame.queue_spawn("monster_wallcr", [9600, -7000, 11510]);
        let spawn = frame.player_position().expect("the player is bound");
        frame.cull_to_player();
        assert_eq!(
            frame.view(),
            CullView {
                eye: spawn,
                radius: DEFAULT_CULL_RADIUS,
            }
        );
        tick(&mut frame, 0);
        frame.cull_to_player();
        tick(&mut frame, 1);

        assert_eq!(frame.scratch().activated(), 2, "player and nearby enemy");
        assert_eq!(frame.scratch().culled(), 0);
        let player = frame.player().expect("the player is bound");
        assert!(
            frame.live().get(player).expect("live player").visible,
            "the player body must be drawn once the eye follows it"
        );
        assert!(
            frame
                .live()
                .iter()
                .find(|(_, object)| object.name == "monster_wallcr")
                .map(|(_, object)| object.visible)
                .unwrap_or(false),
            "the enemy inside the radius must survive the cull"
        );
    }

    #[test]
    fn objects_show_as_far_as_the_fog_of_the_unit_they_are_in() {
        let mut world = world_with_raziel();
        world.morph.fog = [9000, 3000];
        let mut frame = FrameState::new(world);
        frame.queue_spawn("monster_wallcr", [500, 0, 0]);
        frame.run_tick(ObjectTick::step(0)).expect("a tick");
        frame.cull_to_player();
        assert_eq!(frame.view().radius, 9000);
        let id = *frame.live.order().iter().find(|id| Some(**id) != frame.player).expect("another object");
        frame.cast.join(None, id, crate::engine::cast::Part::default());
        let mut shows = |away: i32| {
            frame.live.get_mut(id).expect("object").position = [away, 0, 0];
            frame.stage_activation_cull();
            frame.live.get(id).expect("object").visible
        };
        assert_eq!([shows(8900), shows(9100)], [true, false]);
        frame.visitor_sight = 20000;
        frame.cast.obey(id, crate::engine::cast::CastOrder::Visit(7));
        frame.stage_activation_cull();
        assert!(frame.live.get(id).expect("object").visible, "it is in a unit where one sees farther");
        frame.cast.obey(id, crate::engine::cast::CastOrder::Place([0; 3]));
        frame.stage_activation_cull();
        assert!(!frame.live.get(id).expect("object").visible, "it is back");
    }

    #[test]
    fn a_playerless_world_keeps_its_view() {
        let mut frame = FrameState::new(empty_world());
        let custom = CullView {
            eye: [1, 2, 3],
            radius: 10,
        };
        frame.set_view(custom);
        frame.cull_to_player();
        assert_eq!(frame.view(), custom, "no bound player, no view change");
    }

    #[test]
    fn the_origin_player_keeps_the_default_view_and_the_under1_digest() {
        // Determinism guard. With the player at the origin the eye is [0,0,0],
        // which equals `CullView::default()`. `under1` therefore folds the same
        // visibility bytes as before this change and its 60-tick digest stays
        // `ede39c540a10ee39`. Any other unit may legitimately change digest.
        let mut frame = FrameState::new(world_with_raziel());
        assert_eq!(frame.player_position(), Some([0, 0, 0]));
        frame.cull_to_player();
        assert_eq!(frame.view(), CullView::default());
    }

    #[test]
    fn the_frame_driver_points_the_cull_at_the_player_each_tick() {
        let mut frame = FrameState::new(world_spawned_far_from_origin());
        let spawn = frame.player_position().expect("the player is bound");
        assert_eq!(frame.view(), CullView::default());
        frame
            .frame(Duration::from_secs(1))
            .expect("the synthetic frame must tick");
        assert!(frame.ticks() > 0, "one second runs real fixed ticks");
        assert_eq!(
            frame.view(),
            CullView {
                eye: spawn,
                radius: DEFAULT_CULL_RADIUS,
            },
            "the windowed driver must feed the player eye back into stage 6"
        );
    }

    #[test]
    fn the_live_player_body_tracks_the_player_position_as_it_moves() {
        // The scene copies `LiveObject.position` into `DrawItem.world`, so this
        // is the body's rendered position. Requirement: it must equal
        // `player_position()` and follow a committed move, not stay at spawn.
        let mut frame = frame();
        let player = frame.player().expect("the player is bound");
        let spawn = frame.live().get(player).expect("live player").position;

        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 0);

        let moved = frame.player_position().expect("the player is bound");
        assert_eq!(moved, [0, PLAYER_SPEED_UNITS_PER_TICK, 0], "forward is +Y");
        assert_ne!(moved, spawn);
        assert_eq!(
            frame.live().get(player).expect("live player").position,
            moved,
            "the live entry the scene reads must carry the moved position"
        );
        let draw = frame
            .scene()
            .iter()
            .find(|item| item.id == player)
            .expect("stage 15 snapshots the player");
        assert_eq!(draw.position, moved, "the drawn body follows the player");
    }

    #[test]
    fn zero_input_with_a_wall_matches_the_collision_free_digest() {
        let mut walled = FrameState::new(world_with_wall());
        let mut plain = FrameState::new(world_with_raziel());
        for index in 0..40 {
            tick(&mut walled, index);
            tick(&mut plain, index);
        }
        assert_eq!(walled.player_position(), Some([0, 0, 0]), "no input, no collision move");
        assert_eq!(plain.player_position(), Some([0, 0, 0]));
        assert_eq!(
            world_state_hash(&walled.world_state()),
            world_state_hash(&plain.world_state()),
            "a wall must not change a no-input run"
        );
    }

    #[test]
    fn a_player_spawned_above_the_floor_falls_and_lands_on_it() {
        let mut frame = FrameState::new(world_with_floor(0, 50));
        let mut landed = false;
        for index in 0..200 {
            tick(&mut frame, index);
            let position = frame.player_position().expect("the player is bound");
            assert!(
                position[2] >= 0,
                "the player must never pass through the floor: {position:?}"
            );
            if frame.player_grounded() {
                landed = true;
                break;
            }
        }
        assert!(landed, "gravity must land the player on the floor");
        assert_eq!(frame.player_position().expect("the player is bound")[2], 0);
        assert_eq!(frame.player_vertical_velocity(), 0);
    }

    #[test]
    fn a_grounded_player_rests_without_jitter_or_sinking_over_300_ticks() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        for index in 0..300 {
            tick(&mut frame, index);
            assert_eq!(
                frame.player_position().expect("the player is bound")[2],
                0,
                "the resting height moved on tick {index}"
            );
            assert!(frame.player_grounded(), "the player lost the ground on tick {index}");
            assert_eq!(frame.player_vertical_velocity(), 0);
        }
    }

    #[test]
    fn walking_off_a_ledge_starts_a_fall_and_landing_stops_it() {
        let report = ObjectReport {
            room_offset: 0,
            count: 1,
            array_offset: 0,
            unit_id: None,
            objects: vec![record("raziel", [0, 0, 0])],
        };
        let mut world = World::from_report("test".to_string(), 1, &report);
        // Upper floor y = 0 for x in -500..=100; lower floor y = -300 for
        // x in 100..=2500.
        world.collision = floor_mesh(&[
            (0, -500, 100, -500, 500),
            (-300, 100, 2500, -500, 500),
        ]);
        let mut frame = FrameState::new(world);
        frame.queue_input(InputEvent::press(InputButton::Right));

        let mut fell = false;
        let mut landed_low = false;
        for index in 0..300 {
            tick(&mut frame, index);
            let position = frame.player_position().expect("the player is bound");
            assert!(position[2] >= -300, "fell through the lower floor: {position:?}");
            if !frame.player_grounded() {
                fell = true;
            }
            if fell && frame.player_grounded() {
                landed_low = true;
                assert_eq!(position[2], -300, "must land on the lower floor");
                break;
            }
        }
        assert!(fell, "walking off the ledge must start a fall");
        assert!(landed_low, "the fall must stop on the lower floor");
        assert!(frame.player_position().expect("the player is bound")[0] > 100);
        assert_eq!(frame.player_vertical_velocity(), 0);
    }

    #[test]
    fn zero_input_after_landing_keeps_a_stable_position() {
        let mut frame = FrameState::new(world_with_floor(0, 50));
        for index in 0..200 {
            tick(&mut frame, index);
            if frame.player_grounded() {
                break;
            }
        }
        assert!(frame.player_grounded());
        let settled = frame.player_position();
        for index in 200..260 {
            tick(&mut frame, index);
            assert_eq!(frame.player_position(), settled, "tick {index} oscillated");
        }
    }

    #[test]
    fn the_same_gravity_run_twice_yields_the_same_positions_and_digest() {
        fn run() -> (Vec<[i32; 3]>, u64) {
            let mut frame = FrameState::new(world_with_floor(0, 50));
            frame.queue_input(InputEvent::press(InputButton::Right));
            let mut positions = Vec::new();
            for index in 0..120 {
                tick(&mut frame, index);
                positions.push(frame.player_position().expect("the player is bound"));
            }
            (positions, world_state_hash(&frame.world_state()))
        }

        let first = run();
        let second = run();
        assert_eq!(first.0, second.0, "the same gravity run must replay positions");
        assert_eq!(first.1, second.1, "the same gravity run must fold the same digest");
    }

    #[test]
    fn a_jump_rises_peaks_and_lands_back_on_the_ground() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        assert!(frame.player_grounded(), "the first tick must establish the ground");

        frame.queue_input(InputEvent::press(InputButton::Jump));
        let mut peak = 0;
        let mut landed = false;
        for index in 1..200 {
            tick(&mut frame, index);
            let y = frame.player_position().expect("the player is bound")[2];
            assert!(y >= 0, "the jump must not fall through the floor: tick {index}");
            peak = peak.max(y);
            if index <= u64::from(crate::engine::player_physics::STANDING_TAKEOFF_TICKS) {
                assert_eq!(
                    (y, frame.player_grounded()),
                    (0, true),
                    "the crouch keeps the player on the ground until take-off"
                );
                continue;
            }
            if frame.player_grounded() {
                landed = true;
                assert_eq!(y, 0, "the jump must land exactly on the ground");
                assert_eq!(frame.player_vertical_velocity(), 0);
                break;
            }
        }
        assert!(peak > 0, "the jump must rise");
        assert_eq!(peak, 741, "the original standing jump peaks at 741 units");
        assert!(landed, "the jump must come back down");
    }

    /// The clips a player with attacks shows, and where he ends, when `held`
    /// is held and the attack button is tapped every `tap` ticks.
    pub(crate) fn attack_run(held: Option<InputButton>, tap: u64, ticks: u64) -> (Vec<Option<usize>>, FrameState) {
        let mut world = world_with_floor(0, 0);
        world.collision = floor_mesh(&[(0, -5000, 5000, -5000, 5000)]);
        let mut frame = FrameState::new(world);
        frame.set_player_moves(crate::engine::player_attack::tests::moves());
        tick(&mut frame, 0);
        if let Some(button) = held {
            frame.queue_input(InputEvent::press(button));
        }
        let mut shown = vec![None];
        for index in 1..ticks {
            if index % tap == 5 {
                frame.queue_input(InputEvent::press(InputButton::Action));
                frame.queue_input(InputEvent::release(InputButton::Action));
            }
            tick(&mut frame, index);
            if shown.last() != Some(&clip_of(&frame)) {
                shown.push(clip_of(&frame));
            }
        }
        (shown, frame)
    }

    #[test]
    fn the_attack_button_plays_the_combo_and_its_clips_carry_him() {
        let (_, frame) = attack_run(None, 1000, 8);
        let trail = frame.player_trail().map(|(attack, id, trail)| (attack, Some(id), trail.bones));
        assert_eq!(trail, Some((1, frame.player, [30, 33])), "his own hand leaves it");
        let (shown, frame) = attack_run(None, 1000, 60);
        assert_eq!(shown, vec![None, Some(132), None], "one press");
        assert_eq!(frame.player_trail(), None);
        assert_eq!(frame.player_position().map(|at| at[1]), Some(0), "the first clip stays in place");
        let (shown, frame) = attack_run(None, 6, 55);
        assert_eq!(shown[..4], [None, Some(132), Some(133), Some(134)]);
        assert_eq!(frame.player_swings(), 3);
        // The second clip lunges 100 ahead: along +y, where he starts looking.
        assert!(matches!(frame.player_position(), Some([0, 60..=100, _])), "{:?}", frame.player_position());
    }

    /// Raziel at the origin looking along +y, on a floor that ends at `edge`
    /// along y, with a block whose base is at `[0, y, 0]`.
    fn with_block(y: i32, edge: i32) -> (FrameState, LiveId) {
        with_block_on(y, &[(0, -5000, 5000, -5000, edge)])
    }

    /// The same on floors of `floor_mesh` quads.
    fn with_block_on(y: i32, quads: &[(i32, i32, i32, i32, i32)]) -> (FrameState, LiveId) {
        use crate::engine::blocks::Block;
        let mut world = world_with_floor(0, 0);
        world.collision = floor_mesh(quads);
        let mut frame = FrameState::new(world);
        tick(&mut frame, 0);
        let mut object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        (object.name, object.position) = ("pshblk".to_string(), [0, y, 0]);
        let id = frame.live.spawn(object);
        let mut block = Block::new(0x0E, crate::engine::movers::Shape::from(Vec::new()));
        block.place([0, y, 0], [0; 3]);
        frame.solids.insert(id, Arc::new(block.solid()));
        frame.blocks.insert(id, block);
        (frame, id)
    }

    pub(crate) fn run(frame: &mut FrameState, from: u64, ticks: u64) {
        for index in from..from + ticks {
            tick(frame, index);
        }
    }

    fn block_at(frame: &FrameState, id: LiveId) -> [i32; 3] {
        frame.live.get(id).expect("block").position
    }

    #[test]
    fn a_block_near_him_is_told_and_so_is_that_he_has_held_one() {
        let (mut frame, _) = with_block(500, 5000);
        use super::near;
        let seen = |frame: &FrameState| (frame.player_view().near & near::BLOCK, frame.player_view().done & near::BLOCK);
        assert_eq!(seen(&frame), (near::BLOCK, 0));
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 1);
        tick(&mut frame, 2);
        assert_eq!(seen(&frame), (0, near::BLOCK));
        let (mut frame, _) = with_block(500, 5000);
        for (next, near) in [(true, near::BLOCK), (false, 0)] {
            let mut beside = FrameState::without_player(World::default());
            beside.tick_beside(&mut frame, [0; 3], next).expect("a tick");
            assert_eq!(seen(&beside).0, near, "two doorways away it is not told");
        }
        frame.puppet = Some(crate::engine::scenes::Puppet::default());
        assert_eq!(seen(&frame), (0, 0), "a scene has him");
        let (frame, _) = with_block(1500, 5000);
        assert_eq!(seen(&frame), (0, 0), "too far");
    }

    #[test]
    fn he_is_at_a_warp_gate_only_in_its_middle() {
        use super::near;
        for (at, there) in [([0, 200, 0], near::GATE), ([0, 300, 0], 0), ([0, 0, 300], 0)] {
            let mut world = portal_world("test", [0, 100, 0]);
            let both = [record("raziel", [0, 0, 0]), record("warpg", at)];
            let both = both.iter().map(crate::engine::placed::PlacedObject::from_record).collect();
            world.placed = crate::engine::placed::PlacedDb::from_records(both);
            let mut frame = FrameState::new(world);
            tick(&mut frame, 0);
            assert_eq!(frame.player_view().near & near::GATE, there, "{at:?}");
        }
    }

    /// Raziel at the gate of `under3`, looking through it.
    fn at_gate(awake: bool) -> FrameState {
        let mut world = portal_world("under3", [0, 100, 0]);
        let both = [record("raziel", [0, 0, 0]), record("warpg", [0, 100, 0])];
        let both = both.iter().map(crate::engine::placed::PlacedObject::from_record).collect();
        world.placed = crate::engine::placed::PlacedDb::from_records(both);
        world.doorways = vec![crate::engine::doorway::Doorway { warp: true, target: "warpgate".into(), ..Default::default() }];
        let mut frame = FrameState::new(world);
        frame.gate_awake = awake;
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 1);
        frame.queue_input(InputEvent::release(InputButton::Action));
        frame
    }

    #[test]
    fn a_gate_shows_the_next_room_and_the_stick_turns_it() {
        use super::gate::Beyond;
        let mut frame = at_gate(true);
        assert_eq!(frame.player_position().map(|at| [at[0], at[1]]), Some([0, 100]), "in its middle");
        assert_ne!(frame.player_view().doing & super::PlayerView::WARPS, 0);
        assert_eq!(frame.gate_surface(), Some(0x1000), "its surface begins to come");
        run(&mut frame, 2, 15);
        assert!(frame.gate_surface().is_some_and(|clear| (0x700..0x900).contains(&clear)));
        run(&mut frame, 17, 25);
        assert_eq!(frame.gate_surface(), Some(0), "it hides the gate while the room is loaded");
        assert_eq!((frame.gate_target(), frame.world().doorways[0].target.as_str()), (Some("clfpil3"), "clfpil3"));
        frame.look_through_gate(Beyond::Asleep);
        run(&mut frame, 42, 40);
        assert_eq!((frame.gate_surface(), frame.gate_grey()), (None, Some(40)), "a room that is off is grey");
        frame.queue_input(InputEvent::press(InputButton::Left));
        tick(&mut frame, 82);
        frame.queue_input(InputEvent::release(InputButton::Left));
        assert_eq!(frame.world().doorways[0].target, "clfpil3", "the old room goes under the surface");
        run(&mut frame, 83, 40);
        assert_eq!((frame.gate_target(), frame.gate_grey()), (Some("chrono17"), None), "over the room he is in");
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 123);
        frame.queue_input(InputEvent::release(InputButton::Action));
        assert!(frame.gate().is_none(), "he lets go");
        assert_eq!(frame.gate_surface(), Some(0), "and it goes on alone");
        frame.look_through_gate(Beyond::Awake);
        run(&mut frame, 124, 80);
        assert!(frame.gate_surface().is_some_and(|clear| clear > 0) && frame.world().doorways[0].target == "warpgate");
        run(&mut frame, 204, 30);
        assert!(frame.gate_surface().is_none() && frame.gate.is_none());
    }

    #[test]
    fn a_gate_that_is_off_lets_go_of_him() {
        let frame = at_gate(false);
        assert!(frame.gate().is_none() && frame.gate_surface().is_none());
    }

    #[test]
    fn a_gate_shows_its_lights_once_it_is_on() {
        let mut frame = at_gate(false);
        let parts = [1, 2, 6].map(|id| TerrainGroup::new(id, TerrainGroup::HIDDEN));
        let shown = |frame: &FrameState| frame.with_gate(&parts).iter().map(|part| part.flags & TerrainGroup::HIDDEN == 0).collect::<Vec<_>>();
        assert_eq!(shown(&frame), [false; 3]);
        frame.seen_through_gate();
        assert_eq!(shown(&frame), [false, true, true], "or when it is seen through another");
    }

    #[test]
    fn he_walks_through_a_gate_only_when_both_are_on() {
        use super::gate::Beyond;
        for (there, goes) in [(Beyond::Awake, true), (Beyond::Asleep, false)] {
            let mut frame = at_gate(true);
            run(&mut frame, 2, 40);
            frame.look_through_gate(there);
            run(&mut frame, 42, 40);
            let before = frame.player_position();
            frame.queue_input(InputEvent::press(InputButton::Forward));
            tick(&mut frame, 82);
            assert_eq!(frame.gate_refused(), !goes, "{there:?}");
            run(&mut frame, 83, 20);
            assert_eq!(frame.player_position() != before, goes);
            assert!(!frame.gate_refused(), "told once");
        }
    }

    #[test]
    fn he_takes_hold_of_a_block_in_front_and_pushes_it_one_square() {
        let (mut frame, id) = with_block(500, 5000);
        assert_eq!(frame.to_use(), Some([0, 500, 0]), "the mark is over it");
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 1);
        assert_eq!(frame.to_use(), None, "he has it");
        assert_eq!(frame.player_view().doing, super::PlayerView::TAKES_HOLD);
        assert_eq!(frame.player_hold().map(|hold| hold.toward), Some([0, -1]));
        assert_eq!(frame.player_position(), Some([0, 500 - crate::engine::blocks::HOLD_AT, 0]), "he stands at his distance");
        assert_eq!(clip_of(&frame), Some(crate::engine::blocks::GRAB_CLIP));
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 2);
        assert_eq!(frame.player_view().doing, super::PlayerView::HOLDS);
        assert_eq!(clip_of(&frame), Some(crate::engine::blocks::PUSH_CLIP));
        frame.queue_input(InputEvent::release(InputButton::Forward));
        run(&mut frame, 3, 120);
        assert_eq!(block_at(&frame, id), [0, 500 + crate::engine::blocks::SQUARE, 0]);
        assert_eq!(frame.player_position().map(|at| at[1]), Some(500 + crate::engine::blocks::SQUARE - crate::engine::blocks::HOLD_AT), "he goes with it");
        frame.queue_input(InputEvent::release(InputButton::Action));
        run(&mut frame, 123, 2);
        assert!(frame.player_hold().is_none(), "letting go of the button lets go of the block");
    }

    #[test]
    fn other_blocks_carry_him_and_stop_him_as_he_pulls_one() {
        use crate::engine::blocks::{Block, SQUARE};
        // The level ends behind him: only another block can be there.
        for (height, goes) in [(None, false), (Some(-SQUARE), true), (Some(0), false)] {
            let (mut frame, id) = with_block_on(500, &[(0, -5000, 5000, -350, 5000)]);
            if let Some(height) = height {
                let mut object = frame.live.get(id).expect("live").clone();
                let place = [0, 500 - 2 * SQUARE, height];
                object.position = place;
                let other = frame.live.spawn(object);
                let mut block = Block::new(0x0E, crate::engine::movers::Shape::from(Vec::new()));
                block.place(place, [0; 3]);
                frame.solids.insert(other, Arc::new(block.solid()));
                frame.blocks.insert(other, block);
            }
            frame.queue_input(InputEvent::press(InputButton::Action));
            tick(&mut frame, 1);
            frame.queue_input(InputEvent::press(InputButton::Back));
            run(&mut frame, 2, 30);
            assert_eq!(block_at(&frame, id)[1] < 500, goes, "{height:?}");
        }
    }

    #[test]
    fn what_is_stacked_on_a_block_goes_with_it_when_nothing_stops_it() {
        use crate::engine::blocks::{Block, SQUARE};
        // A third block beside the upper one shuts the way of both.
        for shut in [false, true] {
            let (mut frame, id) = with_block(500, 5000);
            let places = [[0, 500, SQUARE], [0, 500 + SQUARE, SQUARE]];
            let above: Vec<_> = places.into_iter().take(1 + usize::from(shut)).map(|place| {
                let mut object = frame.live.get(id).expect("live").clone();
                object.position = place;
                let other = frame.live.spawn(object);
                let mut block = Block::new(0x0E, Vec::new().into());
                block.place(place, [0; 3]);
                frame.solids.insert(other, Arc::new(block.solid()));
                frame.blocks.insert(other, block);
                other
            }).collect();
            frame.queue_input(InputEvent::press(InputButton::Action));
            tick(&mut frame, 1);
            frame.queue_input(InputEvent::press(InputButton::Forward));
            run(&mut frame, 2, 30);
            assert_eq!(block_at(&frame, id)[1] > 500, !shut);
            let (under, over) = (block_at(&frame, id), block_at(&frame, above[0]));
            assert_eq!(over, [under[0], under[1], SQUARE], "it rides on it");
        }
    }

    #[test]
    fn a_block_goes_through_what_a_script_took_away() {
        use crate::engine::blocks::SQUARE;
        for away in [false, true] {
            let (mut frame, id) = with_block(500, 5000);
            let mut object = frame.live.get(id).expect("live").clone();
            object.position = [0, 500 + SQUARE, 0];
            let other = frame.live.spawn(object);
            let mut stands = crate::engine::blocks::Block::new(0x0E, Vec::new().into());
            stands.place([0, 500 + SQUARE, 0], [0; 3]);
            frame.solids.insert(other, Arc::new(stands.solid()));
            frame.cast.join(Some(4), other, crate::engine::cast::Part { away, ..Default::default() });
            frame.queue_input(InputEvent::press(InputButton::Action));
            tick(&mut frame, 1);
            frame.queue_input(InputEvent::press(InputButton::Forward));
            run(&mut frame, 2, 30);
            assert_eq!(block_at(&frame, id)[1] > 500, away);
        }
    }

    #[test]
    fn he_pushes_a_block_through_a_doorway_and_it_stays_his_units() {
        use crate::engine::blocks::{HOLD_AT, SQUARE};
        let shift = [0, -5000, 100];
        // His unit ends 200 behind the block and the next one begins there.
        let (mut frame, id) = with_block_on(500, &[(0, -5000, 5000, -5000, 1000)]);
        frame.world.level.name = "One".into();
        let face = [[-9000, 1000, -9000], [9000, 1000, -9000], [0, 1000, 9000]];
        frame.world.doorways = vec![Doorway { target: "two".into(), faces: vec![face, [face[0], face[2], face[1]]], ..Default::default() }];
        frame.cast.join(Some(4), id, crate::engine::cast::Part::default());
        let mut next = FrameState::without_player(World { collision: floor_mesh(&[(100, -5000, 5000, -4000, 5000)]), ..World::default() });
        next.world.level.name = "Two".into();
        let back = shift.map(|part: i32| -part);
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 1);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        run(&mut frame, 2, 5);
        assert_eq!(block_at(&frame, id), [0, 500, 0], "he knows of no floor there");
        let at = frame.asks_for_sides().expect("he holds it");
        frame.tell_sides(at, vec![next.side(back)]);
        run(&mut frame, 7, 40);
        assert_eq!(frame.asks_for_sides(), None, "it moves");
        // With the second push he comes to the doorway himself.
        while frame.take_crossing().is_none() {
            assert!(frame.player_position().is_some_and(|at| at[1] < 1100), "past the doorway");
            if let Some(at) = frame.asks_for_sides() {
                frame.tell_sides(at, vec![next.side(back)]);
            }
            tick(&mut frame, 47);
        }
        frame.walk_into_unit(&mut next, shift);
        let id = frame.player_hold().expect("he still pushes it").block;
        frame.queue_input(InputEvent::release(InputButton::Forward));
        run(&mut frame, 48, 100);
        assert_eq!(block_at(&frame, id), [0, 500 + 2 * SQUARE - 5000, 100]);
        assert_eq!(frame.player_position(), Some([0, 500 + 2 * SQUARE - HOLD_AT - 5000, 100]));
        let home = super::strays::Home { unit: "one".into(), slot: 4, number: None, shift, seat: None };
        assert_eq!(frame.strays().collect::<Vec<_>>(), [(id, &home)]);
        let kept = frame.strays_things().map(|(home, thing)| (home.slot, thing.at)).collect::<Vec<_>>();
        assert_eq!(kept, [(4, [0, 500 + 2 * SQUARE, 0])], "a saved game has it by its own unit");
        assert!(next.blocks().is_empty());
        // Loaded again it stands past the end of its unit, and comes over.
        let taken = frame.take_block(id, None).expect("a block");
        let id = next.put_block(taken, back);
        assert_eq!((next.cast().who(4), next.strays().count()), (Some(id), 0), "it is at home");
        assert_eq!(next.strayed(&frame, shift), [id]);
        assert!(next.strayed(&next, [0; 3]).is_empty());
        // The scripts of the unit where it is know it by its number there.
        let taken = next.take_block(id, Some(2054)).expect("a block");
        let id = frame.put_block(taken, shift);
        let place = frame.strays().find_map(|(_, home)| home.place()).expect("it has a number");
        assert_eq!((frame.cast().who(place), next.cast().who(4)), (Some(id), None));
        let kept = frame.strays_things().map(|(home, thing)| (home.slot, thing.unit)).collect::<Vec<_>>();
        assert_eq!(kept, [(4, None)], "it is still a thing of its own unit");
        let taken = frame.take_block(id, None).expect("a block");
        next.put_block(taken, back);
        assert_eq!(frame.cast().who(place), None);
    }

    #[test]
    fn he_runs_around_a_dial_with_the_ability() {
        use crate::engine::cast::Manner;
        let around = |abilities: u32| {
            let mut lights = Vec::new();
            let mut frame = with_block_on(0, &[(0, -5000, 5000, -5000, 5000)]).0;
            let dial = frame.live.spawn(frame.live.get(frame.player.expect("player")).expect("live").clone());
            frame.cast.enter(5, dial, 0, Manner { circled: true, ..Manner::default() });
            assert!(frame.place_player([400, 0, 0]));
            frame.player_abilities = abilities;
            let mut ways = Vec::new();
            for tick in 0..260u64 {
                let turn = tick as f64 * std::f64::consts::TAU / 64.0;
                let at = [(400.0 * turn.cos()) as i32, (400.0 * turn.sin()) as i32, 0];
                assert!(frame.place_player(at));
                (frame.player_moving, frame.stride, frame.player_grounded) = (true, super::Stride::Walk, true);
                frame.ticks = tick;
                frame.tick_circling();
                ways.push(frame.gone_around(dial));
                lights.push(frame.circle().map(|circle| circle.closed));
            }
            lights.dedup();
            assert_eq!(frame.take_sound_cues().iter().filter(|cue| cue.sound == 0x30).count(), ways.iter().filter(|way| **way != 0).count());
            (ways.into_iter().filter(|way| *way != 0).collect::<Vec<_>>(), lights)
        };
        let (behind, closed) = (Some(None), Some(Some([0; 3])));
        assert_eq!(around(crate::engine::constrict::CONSTRICT), (vec![1, 1], vec![None, behind, closed, behind, closed]), "each time for one tick");
        assert_eq!(around(0), (vec![], vec![None]));
    }

    #[test]
    fn his_hands_ring_a_bell_and_a_script_breaks_it() {
        use crate::engine::cast::{CastOrder, Manner};
        let mut frame = with_block_on(0, &[(0, -5000, 5000, -5000, 5000)]).0;
        let bell = frame.live.spawn(frame.live.get(frame.player.expect("player")).expect("live").clone());
        frame.live.get_mut(bell).expect("bell").position = [2000, 0, 0];
        frame.cast.enter(5, bell, 0, Manner::default());
        frame.touches.insert(bell, super::Touch { spheres: vec![([0, 0, 300], 281)], ..Default::default() });
        frame.strike_things(&[([1600, 0, 300], 40)]);
        assert!(frame.marks().is_empty());
        for _ in 0..2 {
            frame.strike_things(&[([1700, 0, 300], 40)]);
        }
        assert_eq!(frame.marks(), [(super::Struck::Object(bell), crate::engine::event_runtime::STRUCK)]);
        frame.direct(5, CastOrder::End(5));
        assert_eq!((frame.wrecks().len(), frame.wrecks()[0].splinters), (1, super::Splinters::PLAIN));
        tick(&mut frame, 1);
        assert!(frame.live.get(bell).is_err() && frame.cast.who(5).is_none());
    }

    #[test]
    fn an_effect_breaks_a_gate_that_stays_until_a_script_hides_it() {
        use crate::engine::cast::{CastOrder, Manner};
        let mut frame = with_block_on(0, &[(0, -5000, 5000, -5000, 5000)]).0;
        let gate = frame.live.spawn(frame.live.get(frame.player.expect("player")).expect("live").clone());
        frame.cast.enter(5, gate, 0, Manner::default());
        frame.touches.insert(gate, super::Touch { breaks: vec![1], ..Default::default() });
        frame.direct(5, CastOrder::Effect(0));
        assert_eq!((frame.wrecks().len(), frame.take_effect_orders()), (0, vec![(gate, 0)]));
        frame.direct(5, CastOrder::Effect(1));
        assert_eq!((frame.wrecks().len(), frame.take_effect_orders()), (1, vec![]));
        assert!(frame.live.get(gate).is_ok_and(|object| object.visible));
    }

    #[test]
    fn his_shadow_lies_on_the_floor_unless_he_hangs_or_is_too_high() {
        let mut frame = FrameState::new(world_with_floor(0, 10));
        let player = frame.player().expect("player");
        let mut floor = |up: i32, grounded: bool| {
            assert!(frame.place_player([0, 0, up]));
            frame.player_grounded = grounded;
            frame.shadow_under(player).map(|under| under.floor)
        };
        assert_eq!(floor(40, true), Some(40), "on his feet it is at them");
        assert_eq!(floor(900, false), Some(0));
        assert_eq!(floor(1280, false), None);
        let mut frame = under_a_ledge();
        let hangs = (1..300).any(|index| {
            tick(&mut frame, index);
            frame.player_ledge.is_some()
        });
        assert!(hangs);
        assert_eq!(frame.shadow_under(frame.player().expect("player")), None);
    }

    #[test]
    fn he_is_in_the_shade_of_the_floor_that_he_came_down_on() {
        let mut world = world_with_floor(0, 10);
        let corners = [[-100, -100, 0], [100, -100, 0], [0, 100, 0]];
        world.shades = Some(CollisionMesh::from_room_triangles(&corners, &[[0, 1, 2]]));
        let mut frame = FrameState::new(world);
        let player = frame.player().expect("player");
        let mut shaded = |at: [i32; 3], grounded: bool| {
            assert!(frame.place_player(at));
            frame.player_grounded = grounded;
            frame.tick_shade();
            frame.shine(player).shaded
        };
        assert!(!shaded([0, 0, 0], true), "on his feet it does not count");
        assert!(shaded([0, 0, 300], false));
        assert!(shaded([400, 0, 0], true), "he takes it with him");
        assert!(!shaded([400, 0, 300], false));
        assert!(shaded([0, 0, 300], false));
        let monster = frame.live.iter().map(|(id, _)| id).find(|id| *id != player);
        frame.shaded.extend(monster.map(|id| (id, true)));
        let mut next = FrameState::without_player(world_with_floor(0, 10));
        frame.walk_into_unit(&mut next, [0; 3]);
        assert!(frame.shine(frame.player().expect("player")).shaded, "through a doorway too");
        assert_eq!((frame.shaded.len(), next.shaded.len()), (0, usize::from(monster.is_some())), "the others stay in their unit");
    }

    #[test]
    fn he_hangs_from_the_edge_of_a_block() {
        let (mut frame, id) = with_block(600, 5000);
        let ledges = under_a_ledge().player_moves.ledges.clone();
        frame.set_player_moves(super::PlayerMoves { ledges, ..Default::default() });
        let top = crate::engine::blocks::SQUARE;
        assert!(frame.place_player([0, 150, top - 500]));
        (frame.player_facing, frame.player_grounded) = (Some(1024), false);
        frame.grab_ledge(&[]);
        assert!(frame.player_ledge.is_some());
        assert_eq!(frame.player_position(), Some([0, 280 - crate::engine::climb::HANG_OUT, top - crate::engine::climb::HANG_DOWN]));
        frame.player_ledge = None;
        frame.solids.remove(&id);
        frame.grab_ledge(&[]);
        assert!(frame.player_ledge.is_none());
    }

    /// Raziel before a wall across `y = -300`, of bars or not, and walks at it for
    /// `ticks`: his clips, whether bars had him, and where he ends.
    fn against_a_wall(abilities: u32, spectral: bool, bars: bool, ticks: u64) -> (Vec<usize>, bool, [i32; 3]) {
        use crate::player_moves::Gait;
        let gait = |clip: usize, travel: i32| Gait {
            clips: [clip; 3],
            blend: 3,
            looping: false,
            motion: crate::monster_moves::MonsterClip {
                speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100,
                root: (0..=10).map(|key| [0, -travel * key / 10, 0]).collect(),
            },
        };
        let mut world = world_with_floor(0, 0);
        let vertices = [
            [-1000, -300, 0], [1000, -300, 0], [1000, -300, 1000], [-1000, -300, 1000],
            [-3000, -3000, 0], [3000, -3000, 0], [3000, 3000, 0], [-3000, 3000, 0],
        ];
        let wall = [[0u32, 1, 2], [0, 2, 3]];
        let all: Vec<_> = wall.iter().chain(&[[4u32, 5, 6], [4, 6, 7]]).copied().collect();
        world.collision = CollisionMesh::from_room_triangles(&vertices, &all);
        world.gratings = bars.then(|| CollisionMesh::from_room_triangles(&vertices, &wall));
        let mut frame = FrameState::new(world);
        frame.player_abilities = abilities;
        if spectral {
            frame.realm = crate::engine::realm::Realm::settled_spectral();
        }
        frame.set_player_moves(super::PlayerMoves { shoves: Some([gait(81, 0), gait(82, 0), gait(108, 600)]), pelvis: 400, ..Default::default() });
        assert!(frame.place_player([0, -100, 0]));
        frame.player_facing = Some(3072);
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Back));
        let (mut clips, mut caught) = (Vec::new(), false);
        for index in 1..ticks {
            tick(&mut frame, index);
            clips.extend(frame.player_clip().map(|clip| clip.clip).filter(|clip| [81, 82, 108].contains(clip)));
            caught |= frame.sieve().is_some_and(|sieve| sieve.normal == [0, 4096, 0] && sieve.at[1] == -300);
        }
        clips.dedup();
        (clips, caught, frame.player_position().expect("a player"))
    }

    #[test]
    fn he_goes_through_bars_in_the_spectral_realm_with_the_ability() {
        let (clips, caught, at) = against_a_wall(1, true, true, 100);
        assert_eq!((clips, caught), (vec![81, 108], true));
        assert!(at[1] < -300 && at[2] == 0, "{at:?}");
        // Anywhere else he only pushes, and steps back.
        for (abilities, spectral, bars) in [(0, true, true), (1, false, true), (1, true, false)] {
            let (clips, caught, at) = against_a_wall(abilities, spectral, bars, 90);
            assert_eq!((clips, caught), (vec![81, 82], false));
            assert!(at[1] > -300, "{at:?}");
        }
    }

    #[test]
    fn he_finds_the_bars_of_the_next_unit() {
        let vertices = [[-1000, -300, 0], [1000, -300, 0], [1000, -300, 1000], [-1000, -300, 1000]];
        let wall = [[0u32, 1, 2], [0, 2, 3]];
        let next = |bars: bool| {
            let mut world = world_with_floor(0, 0);
            world.collision = CollisionMesh::from_room_triangles(&vertices, &wall);
            world.gratings = bars.then(|| CollisionMesh::from_room_triangles(&vertices, &wall));
            FrameState::new(world)
        };
        let mut frame = FrameState::new(world_with_floor(0, 0));
        frame.player_abilities = 1;
        frame.realm = crate::engine::realm::Realm::settled_spectral();
        frame.set_player_moves(super::PlayerMoves { pelvis: 400, ..Default::default() });
        assert!(frame.place_player([0, 0, 0]));
        frame.player_facing = Some(3072);
        // It lies 100 further on here than in its own numbers.
        let shift = [0, 100, 0];
        for (bars, finds) in [(true, true), (false, false)] {
            frame.tell_floors_beyond(&[]);
            assert!(!frame.at_bars());
            frame.take_solids_beyond(&next(bars), shift);
            assert_eq!(frame.at_bars(), finds);
        }
    }

    #[test]
    fn he_takes_hold_further_into_the_clip_when_he_falls() {
        for (velocity, time) in [(20, 0), (0, 0), (-20, 400)] {
            let mut frame = under_a_ledge();
            frame.player_vertical_velocity = velocity;
            frame.grab_ledge(&[]);
            assert_eq!(frame.player_ledge.map(|hang| hang.play().time()), Some(time), "at {velocity}");
        }
    }

    #[test]
    fn he_goes_with_what_he_hangs_from_and_not_from_a_block_that_moves() {
        let mut frame = under_a_ledge();
        let id = frame.live.iter().map(|(id, _)| id).find(|id| Some(*id) != frame.player);
        let id = id.unwrap_or_else(|| frame.player.expect("a player"));
        let thing = std::mem::replace(&mut frame.world.collision, floor_mesh(&[(0, -3000, 3000, -3000, 3000)]));
        frame.solids.insert(id, Arc::new(thing));
        frame.grab_ledge(&[]);
        assert!(frame.player_ledge.is_some());
        assert_eq!(frame.player_rides, Some(id));
        let (mut frame, id) = with_block(600, 5000);
        let ledges = under_a_ledge().player_moves.ledges.clone();
        frame.set_player_moves(super::PlayerMoves { ledges, ..Default::default() });
        assert!(frame.place_player([0, 150, crate::engine::blocks::SQUARE - 500]));
        (frame.player_facing, frame.player_grounded) = (Some(1024), false);
        assert!(!frame.blocks[&id].moving());
        frame.grab_ledge(&[]);
        assert_eq!(frame.player_rides, Some(id));
    }

    #[test]
    fn he_hangs_from_a_floor_of_the_next_unit() {
        let mut frame = under_a_ledge();
        let there = std::mem::replace(&mut frame.world.collision, floor_mesh(&[(-5000, -9000, 9000, -9000, 9000)]));
        let shift = [40, 0, 0];
        frame.grab_ledge_beyond(&[]);
        assert!(frame.player_ledge.is_none(), "nothing here");
        frame.grab_ledge_beyond(&[(&there, shift)]);
        assert!(frame.player_ledge.is_some());
        frame.player_ledge = None;
        frame.let_go_of_wall = true;
        frame.grab_ledge_beyond(&[(&there, shift)]);
        assert!(frame.player_ledge.is_none(), "not before he stands again");
    }

    #[test]
    fn he_pulls_a_block_and_cannot_push_it_off_the_floor() {
        let (mut frame, id) = with_block(500, 1200);
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 1);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        run(&mut frame, 2, 120);
        assert_eq!(block_at(&frame, id), [0, 500, 0], "the floor ends under the next square");
        frame.queue_input(InputEvent::release(InputButton::Forward));
        frame.queue_input(InputEvent::press(InputButton::Back));
        tick(&mut frame, 122);
        frame.queue_input(InputEvent::release(InputButton::Back));
        run(&mut frame, 123, 100);
        assert_eq!(block_at(&frame, id), [0, 500 - crate::engine::blocks::SQUARE, 0]);
        assert_eq!(frame.player_position().map(|at| at[1]), Some(500 - crate::engine::blocks::SQUARE - crate::engine::blocks::HOLD_AT));
    }

    #[test]
    fn a_push_where_the_floor_ends_shoves_it_over_the_edge() {
        let (mut frame, id) = with_block_on(500, &[(0, -5000, 5000, -5000, 1000), (-1000, -5000, 5000, 1000, 5000)]);
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 1);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 2);
        frame.queue_input(InputEvent::release(InputButton::Forward));
        assert_eq!(frame.player_hold().and_then(|hold| hold.path), Some(crate::engine::blocks::EDGE_PATH));
        assert_eq!(clip_of(&frame), Some(crate::engine::blocks::EDGE_CLIP));
        run(&mut frame, 3, 150);
        assert_eq!(block_at(&frame, id), [0, 500 + crate::engine::blocks::SQUARE, -1000], "over and down");
        assert_eq!(frame.player_position().map(|at| at[1]), Some(500 - crate::engine::blocks::HOLD_AT), "he stays");
        assert!(frame.player_hold().is_none(), "and lets go");
    }

    #[test]
    fn a_tap_of_the_button_shoves_a_block_a_square() {
        use crate::engine::blocks::{Doing, EDGE_CLIP, HOLD_AT, SQUARE};
        for (from, to, goes) in [(0, 5000, true), (100, 5000, true), (0, 1200, false)] {
            let (mut frame, id) = with_block(500, to);
            frame.blocks.get_mut(&id).expect("block").place([0, 500, from], [0; 3]);
            frame.queue_input(InputEvent::press(InputButton::Action));
            tick(&mut frame, 1);
            if from == 0 {
                frame.queue_input(InputEvent::release(InputButton::Action));
            }
            tick(&mut frame, 2);
            assert_eq!(frame.player_hold().map(|hold| hold.doing), Some(Doing::Shoves { tapped: true }), "one that is not at his height too");
            assert_eq!(clip_of(&frame), Some(EDGE_CLIP));
            run(&mut frame, 3, 13);
            assert_eq!(frame.blocks[&id].base()[1], 500, "his arms come first");
            run(&mut frame, 16, 100);
            assert_eq!(frame.blocks[&id].base()[1], if goes { 500 + SQUARE } else { 500 });
            assert_eq!(frame.player_position().map(|at| at[1]), Some(500 - HOLD_AT), "he stays");
            assert!(frame.player_hold().is_none());
        }
    }

    #[test]
    fn he_loses_a_block_that_falls_as_he_pushes_it() {
        use crate::engine::blocks::{HOLD_AT, SQUARE};
        let (mut frame, id) = with_block_on(500, &[(0, -5000, 5000, -5000, 1000), (-400, -5000, 5000, 1000, 5000)]);
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 1);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        run(&mut frame, 2, 150);
        assert_eq!(block_at(&frame, id), [0, 500 + SQUARE, -400], "a whole push, and down");
        assert!(frame.player_hold().is_none());
        assert!(frame.player_position().is_some_and(|at| at[1] >= 500 + SQUARE - HOLD_AT));
    }

    #[test]
    fn the_sides_move_it_across() {
        let (mut frame, id) = with_block(500, 5000);
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 1);
        frame.queue_input(InputEvent::press(InputButton::Right));
        tick(&mut frame, 2);
        frame.queue_input(InputEvent::release(InputButton::Right));
        assert_eq!(clip_of(&frame), Some(crate::engine::blocks::RIGHT_CLIP));
        run(&mut frame, 3, 110);
        assert_eq!(block_at(&frame, id), [crate::engine::blocks::SQUARE, 500, 0], "looking along +y, right is +x");
        assert_eq!(frame.player_position().map(|at| at[0]), Some(crate::engine::blocks::SQUARE), "he goes with it");
        frame.queue_input(InputEvent::press(InputButton::Left));
        run(&mut frame, 113, 2);
        assert_eq!(clip_of(&frame), Some(crate::engine::blocks::LEFT_CLIP));
    }

    /// Wall clips of 10 keys (20 ticks): the moves go 640 up or down, or 200
    /// to a side.
    fn climb_moves() -> super::PlayerMoves {
        use crate::player_moves::{Climbs, Gait};
        let gait = |clip: usize, looping: bool, travel: [i32; 3]| Gait {
            clips: [clip, clip, 0],
            blend: 3,
            looping,
            motion: crate::monster_moves::MonsterClip {
                speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100,
                root: (0..=10).map(|key| travel.map(|part| part * key / 10)).collect(),
            },
        };
        let climbs = Climbs {
            grab: gait(75, false, [0; 3]),
            hold: gait(76, true, [0; 3]),
            stop: gait(106, false, [0; 3]),
            moves: [gait(104, true, [0, 0, 640]), gait(149, true, [0, 0, -640]), gait(145, false, [200, 0, 0]), gait(146, false, [-200, 0, 0])],
            drop: gait(35, false, [0; 3]),
        };
        super::PlayerMoves { climbs: Some(climbs), ..Default::default() }
    }

    /// Raziel 100 from a climbable wall across `y = -300` (`x` from `-1000`
    /// to `1000`, up to `3000`), facing it, on ground at `0`.
    fn at_a_wall(abilities: u32) -> FrameState {
        let mut world = world_with_floor(0, 0);
        let vertices = vec![
            [-1000, -300, 0], [1000, -300, 0], [1000, -300, 3000], [-1000, -300, 3000],
            [-3000, -3000, 0], [3000, -3000, 0], [3000, 3000, 0], [-3000, 3000, 0],
        ];
        let wall = [[0u32, 1, 2], [0, 2, 3]];
        let all: Vec<_> = wall.iter().chain(&[[4u32, 5, 6], [4, 6, 7]]).copied().collect();
        world.collision = CollisionMesh::from_room_triangles(&vertices, &all);
        world.climbable = CollisionMesh::from_room_triangles(&vertices, &wall);
        let mut frame = FrameState::new(world);
        frame.player_abilities = abilities;
        frame.set_player_moves(climb_moves());
        assert!(frame.place_player([0, -100, 0]));
        frame.player_facing = Some(3072);
        tick(&mut frame, 0);
        frame
    }

    /// Jump and run until he holds the wall; the tick after.
    fn jump_onto_the_wall(frame: &mut FrameState) -> Option<u64> {
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(frame, 1);
        frame.queue_input(InputEvent::release(InputButton::Jump));
        (2..80).find(|&index| {
            tick(frame, index);
            frame.player_climb.is_some()
        })
    }

    #[test]
    fn a_jump_at_a_climbable_wall_takes_hold_and_climbs_it() {
        let mut frame = at_a_wall(crate::engine::climb::WALL_CRAWL);
        let held = jump_onto_the_wall(&mut frame).expect("he takes hold");
        assert_eq!(clip_of(&frame), Some(75));
        assert_eq!(frame.player_facing, Some(3072));
        let grabbed = frame.player_position().expect("player");
        run(&mut frame, held + 1, 21);
        assert_eq!(clip_of(&frame), Some(76), "then he holds still");
        let held_at = [grabbed[0], -300 + crate::engine::climb::OFF_WALL, grabbed[2]];
        assert_eq!(frame.player_position(), Some(held_at), "without falling");
        frame.queue_input(InputEvent::press(InputButton::Back));
        run(&mut frame, held + 22, 10);
        assert_eq!(clip_of(&frame), Some(104));
        let climbed = frame.player_position().expect("player")[crate::engine::axis::UP] - grabbed[crate::engine::axis::UP];
        assert!((300..=330).contains(&climbed), "half the clip's 640: {climbed}");
        frame.queue_input(InputEvent::release(InputButton::Back));
        tick(&mut frame, held + 32);
        assert_eq!(clip_of(&frame), Some(106), "letting go of the stick stops");
        run(&mut frame, held + 33, 21);
        assert_eq!(clip_of(&frame), Some(76));
        frame.queue_input(InputEvent::press(InputButton::Right));
        tick(&mut frame, held + 54);
        assert_eq!(frame.player_clip().map(|clip| clip.sections), Some(Some([145, 145, 0])));
        frame.queue_input(InputEvent::release(InputButton::Right));
        // Down to the ground: he steps off the wall.
        frame.queue_input(InputEvent::press(InputButton::Forward));
        let off = (held + 55..held + 200).find(|&index| {
            tick(&mut frame, index);
            frame.player_climb.is_none()
        });
        assert!(off.is_some(), "the ground ends the climb");
        frame.queue_input(InputEvent::release(InputButton::Forward));
        run(&mut frame, held + 200, 10);
        assert!(frame.player_grounded);
    }

    #[test]
    fn letting_go_or_a_blow_throws_him_back_from_the_wall() {
        for blow in [false, true] {
            let mut frame = at_a_wall(crate::engine::climb::WALL_CRAWL);
            let held = jump_onto_the_wall(&mut frame).expect("he takes hold");
            tick(&mut frame, held + 1);
            // High on it, as the wall had turned him a little.
            frame.place_player([0, -114, 2000]);
            frame.wall_grabbed = 3000;
            if blow {
                assert!(frame.strike_player(0x100, [0, 0, 2000]));
            } else {
                frame.queue_input(InputEvent::press(InputButton::Jump));
                tick(&mut frame, held + 2);
                frame.queue_input(InputEvent::release(InputButton::Jump));
            }
            assert_eq!((frame.player_climb, frame.player_flinch.is_some()), (None, false));
            assert_eq!(clip_of(&frame), Some(crate::engine::climb::DROP_CLIP));
            assert_eq!((frame.player_facing, frame.player_tilt().aside), (Some(3000), 72.0), "his body still turned");
            let from = frame.player_position().expect("player");
            run(&mut frame, held + 3, 10);
            let to = frame.player_position().expect("player");
            assert!((390..=402).contains(&(to[1] - from[1])), "80 a frame: {from:?} {to:?}");
            assert_eq!((clip_of(&frame), frame.player_tilt()), (Some(crate::engine::climb::DROP_CLIP), Default::default()));
            assert!(!frame.may_take_hold(), "not while the clip plays");
            let falls = (held + 13..held + 40).find(|&index| {
                tick(&mut frame, index);
                clip_of(&frame) == Some(36)
            });
            assert!(falls.is_some() && frame.may_take_hold(), "in the fall he can");
        }
    }

    #[test]
    fn a_script_gives_the_ability_to_climb() {
        let mut frame = at_a_wall(0);
        frame.obey_scene(crate::engine::scenes::PlayerOrder::Ability(1));
        assert_eq!(frame.player_abilities, crate::engine::climb::WALL_CRAWL);
        assert!(jump_onto_the_wall(&mut frame).is_some());
    }

    #[test]
    fn without_the_ability_or_in_spectral_he_does_not_take_hold() {
        let mut frame = at_a_wall(0);
        assert_eq!(jump_onto_the_wall(&mut frame), None);
        let mut frame = at_a_wall(crate::engine::climb::WALL_CRAWL);
        frame.realm = super::Realm::settled_spectral();
        assert_eq!(jump_onto_the_wall(&mut frame), None);
    }

    /// Raziel falling at `[0, -100, 500]`, facing a block across `y = -300`
    /// whose top is at `1000`, over ground at `0`. The pull clip carries him
    /// 324 ahead and 511 up in 20 ticks.
    fn under_a_ledge() -> FrameState {
        use crate::player_moves::Gait;
        let gait = |clip: usize, looping: bool, travel: [i32; 3]| Gait {
            clips: [clip, clip, 0],
            blend: 3,
            looping,
            motion: crate::monster_moves::MonsterClip {
                speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100,
                root: (0..=10).map(|key| travel.map(|part| part * key / 10)).collect(),
            },
        };
        let mut world = world_with_floor(0, 0);
        let vertices = vec![
            [-1000, -300, 0], [1000, -300, 0], [1000, -300, 1000], [-1000, -300, 1000],
            [-1000, -2000, 1000], [1000, -2000, 1000],
            [-3000, -3000, 0], [3000, -3000, 0], [3000, 3000, 0], [-3000, 3000, 0],
        ];
        let faces = [[0u32, 1, 2], [0, 2, 3], [3, 5, 2], [3, 4, 5], [6, 7, 8], [6, 8, 9]];
        world.collision = CollisionMesh::from_room_triangles(&vertices, &faces);
        let mut frame = FrameState::new(world);
        let mut ledges = [gait(7, false, [0; 3]), gait(6, true, [0; 3]), gait(8, false, [0, -324, 511]), gait(7, false, [0; 3])];
        ledges[3].motion.start = 400;
        frame.set_player_moves(super::PlayerMoves { ledges: Some(ledges), ..Default::default() });
        assert!(frame.place_player([0, -100, 500]));
        frame.player_facing = Some(3072);
        frame
    }

    #[test]
    fn falling_by_a_ledge_hangs_from_it_and_pulls_up_onto_it() {
        let mut frame = under_a_ledge();
        tick(&mut frame, 0);
        assert!(frame.player_ledge.is_some(), "he takes hold");
        assert_eq!(frame.player_clip().map(|clip| clip.clip), Some(7));
        assert_eq!(frame.player_position(), Some([0, -300 + crate::engine::climb::HANG_OUT, 1000 - crate::engine::climb::HANG_DOWN]));
        run(&mut frame, 1, 30);
        assert_eq!(frame.player_clip().map(|clip| clip.clip), Some(6), "then he hangs");
        assert_eq!(frame.player_position().map(|at| at[2]), Some(502), "without falling");
        frame.queue_input(InputEvent::press(InputButton::Back));
        tick(&mut frame, 31);
        assert_eq!(frame.player_clip().map(|clip| clip.clip), Some(8));
        frame.queue_input(InputEvent::release(InputButton::Back));
        run(&mut frame, 32, 30);
        assert!(frame.player_ledge.is_none());
        assert!(frame.player_grounded, "on the top");
        let [_, y, z] = frame.player_position().expect("player");
        assert_eq!(z, 1000);
        assert!(y < -400, "over the edge: {y}");
    }

    #[test]
    fn the_stick_back_lets_go_of_a_ledge() {
        let mut frame = under_a_ledge();
        run(&mut frame, 0, 31);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 31);
        assert!(frame.player_ledge.is_none());
        frame.queue_input(InputEvent::release(InputButton::Forward));
        let landed = (32..120).find(|&index| {
            tick(&mut frame, index);
            assert!(frame.player_ledge.is_none(), "no new hold before he stands");
            frame.player_grounded
        });
        assert!(landed.is_some());
    }

    /// Raziel on a floor at `-1000` with water at `water`, his pelvis 317 up.
    fn wading(water: i32) -> FrameState {
        let mut world = world_with_floor(-1000, -1000);
        world.level.water = Some(water);
        let mut frame = FrameState::new(world);
        frame.set_player_moves(super::PlayerMoves { pelvis: 317, ..Default::default() });
        frame
    }

    #[test]
    fn the_surface_shows_who_goes_through_it() {
        let pool = |water: i32| {
            let mut frame = wading(water);
            let room = &mut frame.world.room;
            room.vertices = vec![[-5000, -5000, water], [5000, -5000, water], [5000, 5000, water]];
            (room.faces, room.water) = (vec![[0, 1, 2]], vec![0]);
            let at = frame.player_position().expect("he is there");
            assert!(frame.place_player([100, 50, at[2]]));
            frame
        };
        // He stands in it up to his knees: two lights in every frame, and no drops.
        let mut frame = pool(-900);
        (0..40).for_each(|index| tick(&mut frame, index));
        frame.take_wet();
        (40..44).for_each(|index| tick(&mut frame, index));
        let (waves, breaths) = frame.take_wet();
        assert!(frame.player_grounded());
        assert_eq!(waves, vec![super::wet::Wave { at: [100, 50, -900], lights: 2, splashes: false }; 2]);
        assert!(breaths.is_empty());
        // He falls into it: drops, and bubbles once, as his feet go under.
        frame.take_sound_cues();
        assert!(frame.place_player([1000, 50, -400]));
        let (mut waves, mut breaths) = (Vec::new(), Vec::new());
        for index in 44..120 {
            tick(&mut frame, index);
            let (more, bubbles) = frame.take_wet();
            waves.extend(more);
            breaths.extend(bubbles);
        }
        assert!(waves.iter().any(|wave| wave.splashes && wave.lights == 1), "{waves:?}");
        assert_eq!(breaths, [crate::engine::swim::Breath::FEET_IN]);
        assert!(frame.take_sound_cues().iter().any(|cue| (cue.sound, cue.alone) == (1, true)));
        // Beside the pool the water shows nothing.
        assert!(frame.place_player([-100, 50, -1000]));
        frame.take_wet();
        (120..130).for_each(|index| tick(&mut frame, index));
        assert!(frame.take_wet().0.is_empty());
        // Deep under it neither.
        let mut frame = pool(-500);
        (0..40).for_each(|index| tick(&mut frame, index));
        frame.take_wet();
        (40..44).for_each(|index| tick(&mut frame, index));
        assert!(frame.take_wet().0.is_empty());
    }

    #[test]
    fn a_script_takes_his_buttons_without_a_scene_and_gives_them_back() {
        use crate::engine::scenes::PlayerOrder;
        let mut frame = FrameState::new(world_with_raziel());
        tick(&mut frame, 0);
        frame.hint = Some(crate::engine::hint::Hint::new(4, None));
        frame.queue_input(InputEvent::press(InputButton::Action));
        frame.obey_scene(PlayerOrder::Still(true));
        tick(&mut frame, 1);
        assert!(frame.pad().is_held(InputButton::Action) && !frame.current_input().is_held(InputButton::Action));
        (2..80).for_each(|index| tick(&mut frame, index));
        assert_eq!(frame.hint, None, "the advice goes too");
        frame.obey_scene(PlayerOrder::Still(false));
        tick(&mut frame, 80);
        assert!(frame.current_input().is_held(InputButton::Action));
    }

    #[test]
    fn scripts_know_that_he_aims_and_glides() {
        let mut frame = FrameState::new(world_with_raziel());
        tick(&mut frame, 0);
        let slows = |frame: &FrameState| (frame.near() & super::near::SLOW != 0, frame.player_deeds & super::near::SLOW != 0);
        assert_eq!((frame.player_view().doing & super::PlayerView::AIMS, slows(&frame)), (0, (false, false)));
        frame.player_jump = Some(super::PlayerJump::Glide { target: 0, ticks: 30, lean: 0, slow: false });
        frame.note_deeds();
        assert_eq!(slows(&frame), (true, false), "he could");
        frame.player_jump = Some(super::PlayerJump::Glide { target: 0, ticks: 30, lean: 0, slow: true });
        frame.note_deeds();
        assert_eq!(slows(&frame), (true, true));
        frame.player_toss = Some(crate::engine::weapons::Toss::start(toss_moves(), 1));
        assert_ne!(frame.player_view().doing & super::PlayerView::AIMS, 0);
    }

    #[test]
    fn a_script_takes_him_to_the_other_realm_from_anywhere() {
        use crate::engine::{realm::Plane, scenes::PlayerOrder};
        let mut frame = FrameState::new(world_with_raziel());
        tick(&mut frame, 0);
        let plane = |frame: &FrameState| frame.realm().player_plane();
        frame.obey_scene(PlayerOrder::Shift(Plane::Material));
        assert_eq!(plane(&frame), Plane::Material, "he is there");
        frame.obey_scene(PlayerOrder::Shift(Plane::Spectral));
        assert_eq!(plane(&frame), Plane::Spectral);
        let full = frame.player_health.is_full(Plane::Spectral);
        frame.obey_scene(PlayerOrder::Shift(Plane::Material));
        assert_eq!(plane(&frame) == Plane::Material, full, "back only with all his health, but away from any portal");
    }

    #[test]
    fn his_hands_mark_the_part_of_the_level_that_they_go_into() {
        let mut world = world_with_raziel();
        world.room.vertices = vec![[500, -500, 0], [500, 500, 0], [500, 0, 900]];
        world.room.faces = vec![[0, 1, 2], [0, 2, 1]];
        world.room.groups = vec![TerrainGroup::new(3, 0), TerrainGroup::new(9, 0)];
        world.room.face_groups = vec![1; 2];
        let mut frame = FrameState::new(world);
        tick(&mut frame, 0);
        frame.place_player([0, 0, 0]);
        frame.strike_things(&[([400, 0, 300], 40)]);
        assert!(frame.marks().is_empty());
        for _ in 0..2 {
            frame.strike_things(&[([470, 0, 300], 40)]);
        }
        assert_eq!(frame.marks(), [(super::Struck::Group(1), crate::engine::event_runtime::STRUCK)]);
    }

    #[test]
    fn a_soul_of_the_level_waits_for_the_script_that_makes_it() {
        let manner = crate::engine::cast::Manner::default;
        let mut frame = FrameState::new(world_with_raziel());
        frame.queue_spawn_placed("soul", None, [500, 0, 0], [0; 3], None);
        frame.cast_spawn(3, crate::engine::cast::WAITS, manner());
        frame.queue_spawn_placed("soul", None, [900, 0, 0], [0; 3], None);
        frame.cast_spawn(4, 0, manner());
        tick(&mut frame, 0);
        assert_eq!(frame.souls.len(), 2);
        let [waits, there] = [3, 4].map(|slot| frame.cast().who(slot).unwrap());
        assert!(frame.cast().away(waits) && !frame.cast().away(there));
        assert!(frame.souls.values().all(|soul| soul.spectral), "they belong to the spectral realm");
        frame.direct(3, super::CastOrder::Appear);
        assert!(!frame.cast().away(waits), "a script made it");
    }

    #[test]
    fn he_stands_on_the_terrain_group_of_the_highest_floor_in_reach() {
        let mut world = world_with_raziel();
        let square = |z: i32| [[-500, -500, z], [500, -500, z], [500, 500, z], [-500, 500, z]];
        world.room.vertices = [square(-400), square(0)].concat();
        world.room.faces = vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
        world.room.groups = vec![TerrainGroup::new(3, 0), TerrainGroup::new(9, 0)];
        world.room.face_groups = vec![0, 0, 1, 1];
        let mut frame = FrameState::new(world);
        frame.rebuild_collision();
        let at = frame.player_position().unwrap();
        frame.player_grounded = true;
        assert_eq!((at[2], frame.player_ground()), (0, Some(9)));
        frame.player_grounded = false;
        assert_eq!(frame.player_ground(), None, "in the air");
        frame.player_grounded = true;
        frame.set_terrain(&[TerrainGroup::new(3, 0), TerrainGroup::new(9, TerrainGroup::OPEN)]);
        assert_eq!(frame.player_ground(), None, "an open group holds nobody, and the other floor is far below");
    }

    #[test]
    fn a_floor_that_moves_takes_him_and_the_blocks_along() {
        let (mut frame, block) = with_block_on(0, &[(0, -5000, 5000, -5000, 5000)]);
        let room = &mut frame.world.room;
        room.vertices = vec![[-5000, -5000, 0], [5000, -5000, 0], [5000, 5000, 0], [-5000, 5000, 0]];
        room.faces = vec![[0, 1, 2], [0, 2, 3]];
        (room.groups, room.face_groups) = (vec![TerrainGroup::new(4, 0)], vec![0, 0]);
        frame.rebuild_collision();
        assert!(frame.place_player([-1000, 0, 0]));
        tick(&mut frame, 0);
        let was = (frame.player_position().expect("he is there"), frame.blocks[&block].base());
        let raised = TerrainGroup { offset: [30, 0, 700], ..TerrainGroup::new(4, 0) };
        frame.set_terrain(&[raised]);
        let up = |at: [i32; 3]| [at[0] + 30, at[1], at[2] + 700];
        assert_eq!((frame.player_position(), frame.blocks[&block].base()), (Some(up(was.0)), up(was.1)));
        tick(&mut frame, 1);
        assert_eq!((frame.player_position(), frame.player_grounded()), (Some(up(was.0)), true), "he stands on it");
        frame.world.level.water = Some(100);
        frame.raise_water(-50);
        frame.raise_water(-50);
        assert_eq!(frame.world.level.water, Some(50));
    }

    #[test]
    fn five_pieces_of_health_make_another_bar() {
        use super::Pickup;
        use crate::engine::pickups::Gift;
        use crate::engine::realm::Plane;
        let mut frame = FrameState::new(world_with_floor(0, 0));
        run(&mut frame, 0, 10);
        let bar = frame.player_health.full(Plane::Material);
        for (index, x) in [300, 100, 100, 100, 100, 100].into_iter().enumerate() {
            frame.queue_spawn_monster("healthu", None, [x, 0, 0], [0; 3], None, None);
            frame.furnish_pickup(Some(Pickup { gift: Gift::Piece, reach: 165 }));
            run(&mut frame, 10 + 5 * index as u64, 5);
        }
        assert_eq!(frame.pickups.len(), 1, "one is out of reach");
        assert_eq!(frame.player_health.full(Plane::Material), bar + 100_000);
        assert!(frame.player_health() > bar, "and it is full");
        frame.player_health.hit(0x4000);
        frame.queue_spawn_monster("healthr", None, [100, 0, 0], [0; 3], None, None);
        frame.furnish_pickup(Some(Pickup { gift: Gift::Fill, reach: 150 }));
        run(&mut frame, 40, 5);
        assert!(frame.player_health() > bar && frame.pickups.len() == 2, "it stays");
    }

    #[test]
    fn holding_the_button_he_sucks_in_a_soul_and_gains_health() {
        use crate::engine::soul::{Soul, Stage, HUMAN_JUICE};
        use crate::monster_moves::MonsterClip;
        use crate::player_moves::{Devours, Gait};
        let mut frame = FrameState::new(world_with_floor(0, 0));
        let gait = |clip: usize| Gait {
            clips: [0, clip, 0],
            blend: 0,
            looping: clip == 79,
            motion: MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 9] },
        };
        let devours = Devours { draw: gait(78), armed: gait(94), hold: gait(79), gulp: gait(80), close: gait(47), height: 500, reach: Default::default() };
        frame.set_player_moves(super::PlayerMoves { devours: Some(devours), ..Default::default() });
        run(&mut frame, 0, 10);
        frame.player_health.hit(0x4000);
        let before = frame.player_health();
        frame.queue_spawn_soul(Soul::born([1500, 0, 0], HUMAN_JUICE));
        run(&mut frame, 10, 2);
        assert_eq!((frame.souls.len(), frame.sucks_toward()), (1, None), "the soul is out");
        frame.queue_input(InputEvent::press(InputButton::Devour));
        tick(&mut frame, 12);
        assert!(frame.sucks_toward().is_some());
        assert_eq!(frame.player_clip().and_then(|clip| clip.sections), Some([0, 78, 0]), "he raises his hands");
        run(&mut frame, 13, 150);
        assert!(frame.souls.is_empty(), "it flew to him");
        // A fifth of a bar, less what material health loses meanwhile.
        let gained = frame.player_health() - before;
        assert!((19_500..=20_000).contains(&gained), "{gained}");
        assert!(frame.player_devour.as_ref().is_some_and(|devour| devour.stage != Stage::Draw { armed: false }));
        frame.queue_input(InputEvent::release(InputButton::Devour));
        tick(&mut frame, 163);
        assert_eq!(frame.player_clip().map(|clip| clip.clip), Some(47), "his hands close");
        run(&mut frame, 164, 30);
        assert!(frame.player_devour.is_none() && frame.sucks_toward().is_none());
    }

    #[test]
    fn on_his_way_he_stops_before_the_ring_opens_and_turning_he_does_not_hear_it() {
        let mut frame = with_gaits();
        frame.queue_input(InputEvent::press(InputButton::Forward));
        run(&mut frame, 1, 60);
        let at = frame.player_position();
        frame.queue_input(InputEvent::press(InputButton::Glyphs));
        run(&mut frame, 61, 4);
        assert!(frame.ring().is_none() && frame.told.is_none(), "he goes on until it is let go");
        frame.queue_input(InputEvent::release(InputButton::Glyphs));
        run(&mut frame, 65, 1);
        assert!(frame.ring().is_none() && frame.told == Some(InputButton::Glyphs));
        let opens = (66..200).find(|&index| {
            tick(&mut frame, index);
            frame.ring().is_some()
        });
        assert!(opens.is_some_and(|index| index > 67) && matches!(frame.stride, super::Stride::Still), "{opens:?}");
        assert_ne!(frame.player_position(), at);

        let mut frame = with_gaits();
        frame.queue_input(InputEvent::press(InputButton::Back));
        run(&mut frame, 1, 2);
        assert!(matches!(frame.stride, super::Stride::Turn { .. }));
        frame.queue_input(InputEvent::press(InputButton::Glyphs));
        frame.queue_input(InputEvent::release(InputButton::Glyphs));
        run(&mut frame, 3, 1);
        assert!(frame.ring().is_none() && frame.told.is_none());
    }

    #[test]
    fn on_his_way_he_stops_before_he_sucks_and_only_if_the_button_is_held() {
        use crate::player_moves::{Devours, Gait};
        let begin = || {
            let mut frame = with_gaits();
            let gait = |clip: usize| Gait {
                clips: [0, clip, 0],
                blend: 0,
                looping: clip == 79,
                motion: crate::monster_moves::MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 9] },
            };
            let devours = Devours { draw: gait(78), armed: gait(94), hold: gait(79), gulp: gait(80), close: gait(47), height: 500, reach: Default::default() };
            frame.set_player_moves(super::PlayerMoves { devours: Some(devours), ..gait_moves() });
            run(&mut frame, 1, 9);
            frame.queue_input(InputEvent::press(InputButton::Forward));
            run(&mut frame, 10, 60);
            assert!(matches!(frame.stride, super::Stride::Pace(_)), "{:?}", frame.stride);
            frame.queue_input(InputEvent::press(InputButton::Devour));
            tick(&mut frame, 70);
            assert!(frame.player_devour.is_none() && matches!(frame.stride, super::Stride::Stop(_)), "the stick does not count: {:?}", frame.stride);
            frame
        };
        let mut frame = begin();
        let begun = (71..200).find(|&index| {
            tick(&mut frame, index);
            frame.player_devour.is_some()
        });
        assert!(begun.is_some_and(|index| index > 74), "{begun:?}");
        let mut frame = begin();
        frame.queue_input(InputEvent::release(InputButton::Devour));
        run(&mut frame, 71, 100);
        assert!(frame.player_devour.is_none() && frame.player_moving, "he walks on");
    }

    #[test]
    fn he_sucks_at_a_living_villager_as_long_as_he_holds_the_button() {
        use crate::engine::monster_hurt::{DEAD, STUNNED};
        use crate::player_moves::{Devours, Gait};
        let begin = || {
            let (mut frame, torch, villager) = with_torch(true, 500);
            let gait = |clip: usize| Gait {
                clips: [0, clip, 0],
                blend: 0,
                looping: clip == 79,
                motion: crate::monster_moves::MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 9] },
            };
            let devours = Devours { draw: gait(78), armed: gait(94), hold: gait(79), gulp: gait(80), close: gait(47), height: 500, reach: Default::default() };
            frame.set_player_moves(super::PlayerMoves { devours: Some(devours), ..Default::default() });
            frame.player_held = None;
            frame.weapons.remove(&torch);
            frame.monsters.insert(villager, crate::engine::monster_sip::tests::villager());
            (1..5).for_each(|index| tick(&mut frame, index));
            frame.player_health.hit(0x4000);
            frame.queue_input(InputEvent::press(InputButton::Devour));
            tick(&mut frame, 5);
            (frame, villager)
        };
        let (mut frame, villager) = begin();
        let before = frame.player_health();
        let gap = |frame: &FrameState| crate::engine::perception::relative(frame.player_position().expect("he"), 0, frame.live.get(villager).expect("it").position).0;
        assert!((200..=225).contains(&gap(&frame)), "he goes to it: {}", gap(&frame));
        assert!(frame.monsters[&villager].sipped());
        assert_eq!(frame.player_clip().and_then(|clip| clip.sections), Some([0, 94, 0]));
        (6..106).for_each(|index| tick(&mut frame, index));
        let gained = frame.player_health() - before;
        assert!((25_000..27_000).contains(&gained), "{gained}");
        frame.queue_input(InputEvent::release(InputButton::Devour));
        (106..110).for_each(|index| tick(&mut frame, index));
        assert_eq!((frame.monsters[&villager].state(), frame.player_sips), (STUNNED, None), "he lets it live");

        let (mut frame, villager) = begin();
        (6..330).for_each(|index| tick(&mut frame, index));
        assert!(frame.monsters[&villager].defeated() && frame.player_sips.is_none());
        (330..400).for_each(|index| tick(&mut frame, index));
        assert!(frame.monsters.get(&villager).is_none_or(|brain| brain.state() == DEAD));
        assert!(frame.souls.is_empty() && frame.player_devour.is_none(), "nothing is left to rise");
    }

    #[test]
    fn with_the_ability_he_swims_up_to_the_surface() {
        use crate::engine::swim::{tests::swims, Phase, Stroke, SURFACE_DEPTH};
        let mut frame = wading(0);
        frame.set_player_moves(super::PlayerMoves { pelvis: 317, swims: Some(swims()), ..Default::default() });
        frame.obey_scene(crate::engine::scenes::PlayerOrder::Ability(4));
        let full = frame.player_health.full(Plane::Material);
        run(&mut frame, 0, 2);
        let swim = frame.player_swim.as_ref().expect("he swims");
        assert_eq!((swim.phase, swim.stroke), (Phase::Under, Stroke::Float));
        assert_eq!(clip_of(&frame), Some(63));
        assert!(frame.player_health.value() > full - 100, "the water does not drive him out");
        frame.queue_input(InputEvent::press(InputButton::Jump));
        let surfaced = (2..200).find(|&index| {
            tick(&mut frame, index);
            frame.player_swim.as_ref().is_some_and(|swim| swim.phase == Phase::Surface)
        });
        assert!(surfaced.is_some(), "a held kick takes him up");
        assert_eq!(frame.player_swim.as_ref().map(|swim| swim.pelvis()[2]), Some(-SURFACE_DEPTH));
        // Through a doorway under water he goes on from the same place.
        let (was, shift) = (frame.player_position().expect("he is there"), [5000, -3000, 0]);
        let mut next = wading(0);
        frame.walk_into_unit(&mut next, shift);
        tick(&mut frame, 200);
        let now = frame.player_position().expect("he is there");
        assert!((0..2).all(|axis| (now[axis] - was[axis] - shift[axis]).abs() < 100), "{was:?} {now:?}");
    }

    /// The surface is also the way into the unit above, which is dry.
    #[test]
    fn at_a_surface_between_two_units_he_stays_till_he_leaps() {
        use crate::engine::swim::{tests::swims, Phase};
        let mut frame = wading(0);
        frame.world.doorways = vec![Doorway { faces: vec![[[-90000, -90000, 0], [0, 90000, 0], [90000, -90000, 0]]], ..Default::default() }];
        frame.set_player_moves(super::PlayerMoves { pelvis: 317, swims: Some(swims()), ..Default::default() });
        frame.obey_scene(crate::engine::scenes::PlayerOrder::Ability(4));
        run(&mut frame, 0, 2);
        frame.queue_input(InputEvent::press(InputButton::Jump));
        for index in 2..300 {
            tick(&mut frame, index);
            assert!(frame.crossing.is_none(), "lying at the surface he is under it");
        }
        assert!(frame.player_swim.as_ref().is_some_and(|swim| swim.phase == Phase::Surface));
        // Into the dry unit he goes with the leap of who comes out of the water.
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        frame.world.level.water = None;
        frame.player_swim.as_mut().expect("he swims").phase = Phase::Coil;
        tick(&mut frame, 300);
        assert!(frame.player_swim.is_none() && frame.player_vertical_velocity > 100);
    }

    /// Afloat in deep water, with what he needs to throw a bolt and to suck souls.
    fn afloat() -> FrameState {
        let mut frame = wading(0);
        let motion = crate::monster_moves::MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 9] };
        let upper = |clip: usize, looping: bool| crate::player_moves::Gait { clips: [0, clip, 0], blend: 4, looping, motion: motion.clone() };
        let devours = crate::player_moves::Devours { draw: upper(78, false), armed: upper(94, false), hold: upper(79, true), gulp: upper(80, false), close: upper(47, false), height: 500, reach: Default::default() };
        frame.set_player_moves(super::PlayerMoves { pelvis: 317, swims: Some(crate::engine::swim::tests::swims()), force: Some(toss_moves()), devours: Some(devours), ..Default::default() });
        frame.obey_scene(crate::engine::scenes::PlayerOrder::Ability(4));
        frame.player_abilities |= crate::engine::force::FORCE;
        frame.player_facing = Some(1024);
        run(&mut frame, 0, 2);
        assert!(frame.floats());
        frame
    }

    #[test]
    fn under_water_he_aims_as_his_camera_looks_and_throws_from_where_he_hangs() {
        let mut frame = afloat();
        frame.follow_player(2250, 57);
        run(&mut frame, 2, 10);
        frame.player_swim.as_mut().expect("he swims").pitch = 0x600;
        let down = frame.view_down();
        frame.queue_input(InputEvent::press(InputButton::Throw));
        run(&mut frame, 12, 1);
        let at = frame.player_swim.as_ref().expect("he swims").pelvis();
        let clip = frame.player_clip().expect("a clip");
        assert_eq!((clip.sections, clip.chest.map(|chest| chest.clip)), (Some([63; 3]), Some(10)), "only his chest throws");
        assert_eq!(frame.player_swim.as_ref().map(|swim| swim.pitch), Some(down));
        frame.queue_input(InputEvent::press(InputButton::Forward));
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        frame.turn_look(0, 0x100);
        run(&mut frame, 13, 20);
        assert!(frame.aims(), "a bolt is not given up");
        assert_eq!(frame.player_swim.as_ref().map(|swim| (swim.pelvis(), swim.pitch)), Some((at, down)), "he hangs there");
        assert_eq!(frame.look().map(|look| look.up), Some(0x100), "without the button to look");
        frame.queue_input(InputEvent::release(InputButton::Forward));
        frame.queue_input(InputEvent::release(InputButton::Throw));
        run(&mut frame, 33, 10);
        let from = frame.bolts()[0].at;
        run(&mut frame, 43, 4);
        let way = [0, 1, 2].map(|axis| f64::from(frame.bolts()[0].at[axis] - from[axis]));
        let up = way[2].atan2(way[0].hypot(way[1])) * 4096.0 / std::f64::consts::TAU;
        assert!((up - (0x100 - down) as f64).abs() < 8.0, "{up} {down}");
        run(&mut frame, 47, 20);
        assert!(!frame.aims() && frame.look().is_none());
        assert_eq!(frame.player_swim.as_ref().map(|swim| swim.pitch), Some(0x600), "he lies as he did before");
    }

    #[test]
    fn his_legs_swim_on_while_he_sucks_souls() {
        let mut frame = afloat();
        frame.queue_input(InputEvent::press(InputButton::Devour));
        run(&mut frame, 2, 30);
        let chest = |frame: &FrameState| frame.player_clip().and_then(|clip| clip.chest).map(|chest| chest.clip);
        assert_eq!(chest(&frame), Some(79));
        frame.player_swim.as_mut().expect("he swims").pitch = 0x400;
        frame.tick_look();
        let ([at, _], feet) = (frame.mouth().expect("he sucks"), frame.player_position().expect("player"));
        assert_eq!([0, 1, 2].map(|axis| at[axis] - feet[axis]), [0, 500, 0], "before him, as he lies level: {at:?} {feet:?}");
        frame.queue_input(InputEvent::press(InputButton::Jump));
        run(&mut frame, 32, 3);
        assert_eq!((clip_of(&frame), chest(&frame)), (Some(68), Some(79)));
        let ring = |frame: &mut FrameState, at| {
            frame.queue_input(InputEvent::press(InputButton::Glyphs));
            frame.queue_input(InputEvent::release(InputButton::Glyphs));
            tick(frame, at);
            frame.ring().is_some()
        };
        assert!(!ring(&mut frame, 35), "his hands are busy");
        // A coil takes his whole body.
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        run(&mut frame, 36, 12);
        assert_eq!((clip_of(&frame), chest(&frame)), (Some(65), None));
        assert!(!ring(&mut frame, 48));
    }

    #[test]
    fn he_looks_around_as_he_swims() {
        let mut frame = afloat();
        frame.queue_input(InputEvent::press(InputButton::Look));
        frame.queue_input(InputEvent::press(InputButton::Jump));
        run(&mut frame, 2, 2);
        let at = frame.player_position();
        run(&mut frame, 4, 20);
        assert!(frame.look().is_some() && frame.player_position() != at, "he swims on");
        frame.queue_input(InputEvent::release(InputButton::Look));
        run(&mut frame, 24, 1);
        assert!(frame.look().is_none());
        // The ring of the glyphs leaves him floating.
        frame.queue_input(InputEvent::press(InputButton::Glyphs));
        frame.queue_input(InputEvent::release(InputButton::Glyphs));
        tick(&mut frame, 25);
        assert!(frame.ring().is_some() && clip_of(&frame) == Some(63));
    }

    #[test]
    fn a_weapon_changes_the_clips_of_his_chest_and_not_of_his_legs() {
        let row = |rows: &[(usize, [usize; 2])]| std::sync::Arc::new(rows.iter().copied().collect());
        let armed = [row(&[]), row(&[(4, [172, 0]), (34, [150, 34])]), row(&[]), row(&[(4, [9, 9])])];
        let mut frame = FrameState::new(world_with_floor(0, 0));
        frame.set_player_moves(super::PlayerMoves { armed, fidget_ticks: 40, ..Default::default() });
        tick(&mut frame, 0);
        let sections = |frame: &FrameState| frame.player_clip().and_then(|clip| clip.sections);
        frame.player_crouching = true;
        assert_eq!((sections(&frame), frame.in_hand().is_some()), (None, false), "bare hands");
        let object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        let held = frame.live.spawn(object);
        frame.weapons.insert(held, crate::engine::weapons::Weapon { class: 2, ..torch_weapon(true) });
        frame.player_held = Some(held);
        assert_eq!(sections(&frame), Some([4, 172, 0]));
        frame.player_crouching = false;
        frame.player_jump = Some(super::PlayerJump::Prepare { kind: super::JumpKind::Standing, ticks: 0, angle: 0, short: false });
        assert_eq!(sections(&frame), Some([34, 150, 34]));
        // And he does not stretch with something in his hand.
        frame.player_jump = None;
        frame.player_idle = super::FIDGET_EVERY;
        assert_eq!(frame.player_clip(), None);
        frame.player_held = None;
        assert!(frame.player_clip().is_some());
        // Any class past the third takes the last row.
        frame.weapons.get_mut(&held).expect("held").class = 8;
        (frame.player_held, frame.player_crouching) = (Some(held), true);
        assert_eq!(sections(&frame), Some([4, 9, 9]));
    }

    #[test]
    fn he_goes_down_once_and_then_stays_crouched() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        let motion = crate::monster_moves::MonsterClip { speed: 0x1000, blend: 3, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 5] };
        let gait = |clips| Some(crate::player_moves::Gait { clips, blend: 3, looping: false, motion: motion.clone() });
        frame.set_player_moves(super::PlayerMoves { sinks: vec![gait([3; 3])], ..Default::default() });
        tick(&mut frame, 0);
        let clip = |frame: &FrameState| frame.player_clip().map(|clip| (clip.clip, clip.looping));
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        tick(&mut frame, 1);
        assert_eq!(clip(&frame), Some((3, false)));
        let down = (2..60).find(|&index| {
            tick(&mut frame, index);
            clip(&frame) == Some((4, true))
        });
        // 3 frames of blend and 5 keys, at two ticks for each.
        assert!(down.is_some_and(|index| (14..20).contains(&index)), "{down:?}");
        frame.queue_input(InputEvent::release(InputButton::Crouch));
        tick(&mut frame, 60);
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        tick(&mut frame, 61);
        assert_eq!(clip(&frame), Some((3, false)), "and again");
        frame.queue_input(InputEvent::release(InputButton::Crouch));
        tick(&mut frame, 62);
        assert!(!frame.player_crouching && clip(&frame).is_none_or(|(clip, _)| clip != 3), "letting go stands him up at once");
        // From a crouched walk he is down already.
        tick(&mut frame, 63);
        frame.player_crouching = true;
        assert_eq!(clip(&frame), Some((4, true)));
    }

    /// Crouched with a torch in his hand, and with clips to lay it down.
    fn crouched_with_torch() -> (FrameState, LiveId) {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        let motion = crate::monster_moves::MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 10] };
        let gait = |clips| Some(crate::player_moves::Gait { clips, blend: 7, looping: false, motion: motion.clone() });
        let (drops, lays) = (vec![None, None, gait([3, 105, 69])], vec![None, None, gait([4, 222, 0])]);
        frame.set_player_moves(super::PlayerMoves { drops, lays, ..Default::default() });
        tick(&mut frame, 0);
        let object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        let held = frame.live.spawn(object);
        frame.weapons.insert(held, torch_weapon(true));
        frame.player_held = Some(held);
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        (1..100).for_each(|index| tick(&mut frame, index));
        (frame, held)
    }

    #[test]
    fn the_crouch_keeps_the_weapon_and_the_action_button_lays_it_down() {
        let (mut frame, held) = crouched_with_torch();
        assert_eq!((frame.player_held, frame.player_crouching), (Some(held), true), "the crouch alone does not");
        tap(&mut frame, InputButton::Action);
        frame.queue_input(InputEvent::release(InputButton::Crouch));
        tick(&mut frame, 100);
        assert_eq!(frame.player_clip().and_then(|clip| clip.sections), Some([4, 222, 0]));
        assert!(frame.player_crouching && frame.player_held.is_some(), "he stays down until it is there");
        (101..200).for_each(|index| tick(&mut frame, index));
        assert_eq!((frame.player_held, frame.player_crouching, frame.player_lift.is_none()), (None, false, true));
        assert!(frame.weapons.contains_key(&held) && frame.player_swing.is_none());
    }

    #[test]
    fn the_stick_takes_him_away_with_the_weapon_still_in_his_hand() {
        let (mut frame, held) = crouched_with_torch();
        tap(&mut frame, InputButton::Action);
        tick(&mut frame, 100);
        assert!(frame.player_lift.is_some());
        frame.queue_input(InputEvent::press(InputButton::Forward));
        (101..200).for_each(|index| tick(&mut frame, index));
        assert_eq!((frame.player_held, frame.player_lift.is_none()), (Some(held), true));
    }

    #[test]
    fn walking_crouched_he_stops_to_put_it_down() {
        let (mut frame, _) = crouched_with_torch();
        frame.player_crouching = false;
        let play = super::Play::new(3, &crate::monster_moves::MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 10] }, true, 1);
        frame.stride = super::Stride::Creep { low: true, play };
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tap(&mut frame, InputButton::Action);
        tick(&mut frame, 100);
        let at = frame.player_position();
        assert_eq!(frame.player_clip().and_then(|clip| clip.sections), Some([3, 105, 69]));
        (101..110).for_each(|index| tick(&mut frame, index));
        assert_eq!((frame.player_position(), frame.player_held.is_some()), (at, true));
        (110..200).for_each(|index| tick(&mut frame, index));
        assert!(frame.player_held.is_none() && frame.player_position() != at, "and then he goes on");
    }

    #[test]
    fn he_swims_with_a_torch_that_the_water_puts_out_and_not_with_an_urn() {
        for (class, swims) in [(2, true), (crate::engine::weapons::HEAVY, false)] {
            let mut frame = wading(0);
            frame.set_player_moves(super::PlayerMoves { pelvis: 317, swims: Some(crate::engine::swim::tests::swims()), ..Default::default() });
            frame.player_abilities = crate::engine::climb::SWIM;
            let object = crate::engine::live::LiveObject { name: "hndtrch".into(), position: [0, 0, 9000], ..frame.live.get(frame.player.expect("player")).expect("live").clone() };
            let held = frame.live.spawn(object);
            frame.weapons.insert(held, crate::engine::weapons::Weapon { class, ..torch_weapon(true) });
            frame.player_held = Some(held);
            for index in 1..60 {
                tick(&mut frame, index);
            }
            assert_eq!(frame.player_swim.is_some(), swims, "class {class}");
            assert_eq!(frame.player_held, Some(held));
            // It goes with his hand, under the water. An urn does not burn.
            assert!(!swims || !frame.weapons[&held].lit);
        }
    }

    #[test]
    fn deep_water_in_material_forces_the_shift() {
        let mut frame = wading(0);
        let full = frame.player_health.full(Plane::Material);
        assert_eq!(frame.player_health.value(), full);
        run(&mut frame, 0, 2);
        assert_eq!(frame.take_sound_cues().iter().filter(|cue| cue.sound == 0x1d9).map(|cue| cue.reach).collect::<Vec<_>>(), [32767]);
        assert_eq!(
            frame.player_health.value(),
            crate::engine::player_health::SPECTRAL_AFTER_PARTIAL,
            "the bar is set to one, and falls under it at once"
        );
    }

    #[test]
    fn shallow_water_and_the_spectral_realm_do_nothing() {
        // 317 - 1000 + 800: his pelvis is above the surface.
        let mut frame = wading(-800);
        let full = frame.player_health.full(Plane::Material);
        run(&mut frame, 0, 4);
        assert!(frame.player_health.value() > full - 100, "only the material drain");
        // Just under the swim depth: 317 - 1000 + 427 = -256.
        let mut frame = wading(-427);
        run(&mut frame, 0, 4);
        assert!(frame.player_health.value() > full - 100);
        let mut frame = wading(0);
        frame.realm = super::Realm::settled_spectral();
        run(&mut frame, 0, 4);
        assert_eq!(frame.player_health.value(), crate::engine::player_health::BAR);
    }

    /// Gaits of 10-key clips: a start that goes 400 ahead, a stop that goes
    /// 100, and turns that stay.
    fn gait_moves() -> super::PlayerMoves {
        use crate::player_moves::{Gait, Gaits};
        let gait = |clips: [usize; 3], blend, travel: i32| Gait {
            clips,
            blend,
            looping: false,
            motion: crate::monster_moves::MonsterClip {
                speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100,
                root: (0..=10).map(|key| [0, -travel * key / 10, 0]).collect(),
            },
        };
        let gaits = Gaits {
            start: gait([42, 42, 0], 2, 400),
            stop: gait([32, 32, 70], 0, 100),
            turn: [gait([53; 3], 2, 0), gait([54; 3], 2, 0)],
            sneak: Gait { looping: true, ..gait([1, 1, 0], 3, 200) },
            crouch: Gait { looping: true, ..gait([74; 3], 3, 150) },
            ..Gaits::still()
        };
        super::PlayerMoves { gaits: Some(gaits), ..Default::default() }
    }

    #[test]
    fn a_walk_starts_and_stops_with_its_clips_and_their_motion() {
        let mut world = world_with_floor(0, 0);
        world.collision = floor_mesh(&[(0, -5000, 5000, -5000, 5000)]);
        let mut frame = FrameState::new(world);
        frame.set_player_moves(gait_moves());
        tick(&mut frame, 0);
        frame.player_facing = Some(1024);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 1);
        assert_eq!(frame.player_clip().map(|clip| (clip.clip, clip.sections)), Some((42, Some([42, 42, 0]))));
        run(&mut frame, 2, 19);
        let started = frame.player_position().expect("player")[1];
        assert!((380..=400).contains(&started), "the start clip carries him: {started}");
        run(&mut frame, 21, 4);
        let walk = frame.player_clip().expect("then the walk");
        assert_eq!((walk.clip, walk.interp_frames, walk.looping), (2, 11, true));
        let walked = frame.player_position().expect("player")[1];
        run(&mut frame, 25, 10);
        assert_eq!(frame.player_position().expect("player")[1] - walked, 10 * PLAYER_SPEED_UNITS_PER_TICK);
        frame.queue_input(InputEvent::release(InputButton::Forward));
        tick(&mut frame, 35);
        assert_eq!(frame.player_clip().map(|clip| clip.sections), Some(Some([32, 32, 70])), "the stop, 70 on the last section");
        let stopping = frame.player_position().expect("player")[1];
        run(&mut frame, 36, 30);
        let stopped = frame.player_position().expect("player")[1] - stopping;
        assert!((80..=100).contains(&stopped), "the stop clip carries him: {stopped}");
        assert_eq!(frame.player_clip(), None);
    }

    #[test]
    fn a_stick_not_at_its_end_walks_slowly_at_once_and_stops_at_once() {
        let mut world = world_with_floor(0, 0);
        world.collision = floor_mesh(&[(0, -5000, 5000, -5000, 5000)]);
        let mut frame = FrameState::new(world);
        frame.set_player_moves(gait_moves());
        tick(&mut frame, 0);
        frame.player_facing = Some(1024);
        frame.set_stick([0, 60]);
        run(&mut frame, 1, 10);
        assert_eq!(frame.player_position(), Some([0, 80, 0]), "16 in a frame");
        assert_eq!(frame.player_clip().map(|clip| (clip.clip, clip.interp_frames)), Some((123, 3)));
        frame.set_stick([0, 30]);
        tick(&mut frame, 11);
        assert_eq!((frame.player_position(), frame.player_clip()), (Some([0, 80, 0]), None));
        frame.set_stick([58, 100]);
        run(&mut frame, 12, 20);
        assert_eq!(frame.player_facing, super::direction_angle([58, 100]), "he goes where it points");
    }

    #[test]
    fn he_sneaks_at_once_and_walks_crouched_without_a_sound() {
        let mut world = world_with_floor(0, 0);
        world.collision = floor_mesh(&[(0, -5000, 5000, -5000, 5000)]);
        let mut frame = FrameState::new(world);
        frame.set_player_moves(gait_moves());
        tick(&mut frame, 0);
        frame.player_facing = Some(1024);
        let shown = |frame: &FrameState| frame.player_clip().map(|clip| (clip.sections, clip.looping));
        let silent = |frame: &FrameState| frame.prey().expect("prey").silent;
        // To his right, with no turn on the spot and no start.
        frame.queue_input(InputEvent::press(InputButton::Sneak));
        frame.queue_input(InputEvent::press(InputButton::Right));
        run(&mut frame, 1, 20);
        assert_eq!(shown(&frame), Some((Some([1, 1, 0]), true)));
        assert!(silent(&frame) && frame.player_moving() && frame.player_position().expect("player")[0] > 100);
        // Without the button he runs on.
        frame.queue_input(InputEvent::release(InputButton::Sneak));
        tick(&mut frame, 21);
        assert_eq!(frame.player_clip().map(|clip| (clip.clip, clip.interp_frames)), Some((2, 0)));
        assert!(!silent(&frame));
        // The crouch button on the way, and the stick let go: he stays low.
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        run(&mut frame, 22, 5);
        assert_eq!(shown(&frame), Some((Some([74; 3]), true)));
        assert!(silent(&frame));
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 27);
        assert_eq!(shown(&frame), Some((Some([74; 3]), true)), "no blow from down there");
        frame.queue_input(InputEvent::release(InputButton::Right));
        tick(&mut frame, 28);
        assert_eq!(clip_of(&frame), Some(4));
        // And from there the stick takes him on, crouched.
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 29);
        assert_eq!(shown(&frame), Some((Some([74; 3]), true)));
        frame.queue_input(InputEvent::release(InputButton::Crouch));
        frame.queue_input(InputEvent::release(InputButton::Forward));
        run(&mut frame, 30, 2);
        assert_eq!(frame.player_clip(), None);
    }

    #[test]
    fn what_he_holds_is_ahead_wherever_he_looks() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Right));
        tick(&mut frame, 1);
        // The stick points at angle 0; he looks there, away, and to each side.
        let ways = [0, 2048, 1024, 3072, 0x1ff, 0x200].map(|facing| {
            frame.player_facing = Some(facing);
            frame.own_way()
        });
        assert_eq!(ways, [[0, 1], [0, -1], [1, 0], [-1, 0], [0, 1], [1, 0]]);
        frame.queue_input(InputEvent::release(InputButton::Right));
        tick(&mut frame, 2);
        assert_eq!(frame.own_way(), [0; 2]);
    }

    #[test]
    fn a_stick_far_off_his_facing_turns_him_on_the_spot_first() {
        let mut world = world_with_floor(0, 0);
        world.collision = floor_mesh(&[(0, -5000, 5000, -5000, 5000)]);
        let mut frame = FrameState::new(world);
        frame.set_player_moves(gait_moves());
        tick(&mut frame, 0);
        frame.player_facing = Some(1024);
        frame.queue_input(InputEvent::press(InputButton::Right));
        tick(&mut frame, 1);
        assert_eq!(frame.player_clip().map(|clip| clip.clip), Some(54), "to his right");
        assert_eq!(frame.player_position(), Some([0, 0, 0]), "on the spot");
        let turned = (2..40).find(|&index| {
            tick(&mut frame, index);
            frame.player_clip().is_some_and(|clip| clip.clip == 42)
        });
        assert!(turned.is_some(), "then he starts off");
        assert_eq!(frame.player_facing, Some(0), "facing the stick");
        frame.queue_input(InputEvent::release(InputButton::Right));
        frame.queue_input(InputEvent::press(InputButton::Left));
        run(&mut frame, 40, 1);
        assert_eq!(frame.player_clip().map(|clip| clip.clip), Some(42), "a start is not a stand: the turn waits");
    }

    #[test]
    fn a_blow_rolls_a_block_a_square_away_and_turns_it() {
        let (mut frame, id) = with_block(600, 5000);
        frame.set_player_moves(crate::engine::player_attack::tests::moves());
        frame.queue_input(InputEvent::press(InputButton::Action));
        frame.queue_input(InputEvent::release(InputButton::Action));
        let hold = (1..31)
            .find_map(|index| {
                tick(&mut frame, index);
                frame.player_hold().copied()
            })
            .expect("the blow rolled it");
        assert!(hold.struck() && hold.path == Some(crate::engine::blocks::FLIP_PATH));
        assert_eq!(frame.player_position().map(|at| at[1]), Some(600 - crate::engine::blocks::HOLD_AT), "he stands at it");
        run(&mut frame, 31, 120);
        let turned = frame.script_place(id).expect("block");
        assert_eq!(turned, ([0, 600 + crate::engine::blocks::SQUARE, 0], Some([3072, 0, 0])), "a square on, its top ahead");
        let drawn = frame.live.get(id).expect("block");
        assert_eq!(drawn.position, [0, 600 + crate::engine::blocks::SQUARE / 2, crate::engine::blocks::SQUARE / 2], "turned about its middle");
        assert!(frame.player_hold().is_none());
    }

    #[test]
    fn a_blow_does_not_roll_a_block_that_cannot_go() {
        let (mut frame, id) = with_block(600, 1300);
        frame.set_player_moves(crate::engine::player_attack::tests::moves());
        frame.queue_input(InputEvent::press(InputButton::Action));
        frame.queue_input(InputEvent::release(InputButton::Action));
        run(&mut frame, 1, 150);
        assert_eq!(frame.script_place(id), Some(([0, 600, 0], Some([0; 3]))), "no floor ahead");
    }

    #[test]
    fn in_the_spectral_realm_he_does_nothing_with_things() {
        let (mut frame, _) = with_block(500, 5000);
        let feet = frame.player_position().expect("the player is bound");
        let reach = |frame: &FrameState| {
            frame.block_in_front(feet, super::blocks::PUSHED, super::blocks::GRAB_REACH, super::blocks::GRAB_HEIGHT).is_some()
                || frame.block_in_front(feet, super::blocks::FLIPPED, super::blocks::FLIP_REACH, super::blocks::FLIP_HEIGHT).is_some()
        };
        assert!(reach(&frame));
        frame.realm.request_shift();
        assert!(reach(&frame), "the world has not changed yet");
        frame.realm = super::Realm::settled_spectral();
        assert!(!reach(&frame));
        frame.queue_input(InputEvent::press(InputButton::Action));
        (1..20).for_each(|index| tick(&mut frame, index));
        assert!(frame.player_hold.is_none());

        frame.queue_spawn("sudoor", [feet[0], feet[1] + 200, feet[2]]);
        frame.furnish_spawn([0; 3], Some(super::Switch::new(std::sync::Arc::new(crate::switch_data::tests::door()))), None);
        frame.queue_input(InputEvent::release(InputButton::Action));
        (20..22).for_each(|index| tick(&mut frame, index));
        assert!(frame.switch_to_use(feet).is_none());
        frame.realm = super::Realm::default();
        assert!(frame.switch_to_use(feet).is_some_and(|(_, door)| door));
    }

    #[test]
    fn a_block_behind_him_or_too_far_is_not_taken() {
        let (mut frame, _) = with_block(-500, 5000);
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 1);
        assert!(frame.player_hold().is_none(), "behind him");
        let (mut frame, _) = with_block(600, 5000);
        frame.queue_input(InputEvent::press(InputButton::Action));
        tick(&mut frame, 1);
        assert!(frame.player_hold().is_none(), "beyond 525");
    }

    /// Raziel attacks a monster that stands `y` ahead of him for `ticks`.
    fn fight(y: i32, spectral: bool, ticks: u64) -> FrameState {
        let mut frame = attack_run(None, 1000, 2).1;
        let mut brain = crate::engine::monster_hurt::tests::wounded(0x42);
        brain.setup.spectral = spectral;
        let mut object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        (object.name, object.position) = ("skinner".to_string(), [0, y, 0]);
        let id = frame.live.spawn(object);
        frame.monsters.insert(id, brain);
        frame.queue_input(InputEvent::press(InputButton::Action));
        for index in 2..2 + ticks {
            tick(&mut frame, index);
        }
        frame
    }

    fn torch_weapon(lit: bool) -> crate::engine::weapons::Weapon {
        crate::engine::weapons::Weapon { kind: 0x21, damage: 0x2000, alt_damage: 0x1000, class: 2, push: [200, 4], lit, light: None, glow: 0, segments: [0; 3], splinters: None, grip: [0; 3], shape: Default::default(), edges: Vec::new() }
    }

    /// Raziel with a torch in his hand that shines.
    pub(crate) fn with_light() -> FrameState {
        let (mut frame, torch, _) = with_torch(true, 9000);
        let keys = [1u8, 0, 0, 4, 8, 0, 0, 0, 80, 0, 40, 0, 0, 0, 0xE8, 3];
        frame.weapons.get_mut(&torch).expect("torch").light = crate::engine::torchlight::Light::read(&keys, 0);
        frame.tick_torches();
        frame
    }

    #[test]
    fn a_torch_shines_in_the_unit_it_is_in() {
        let strength = |frame: &FrameState| frame.shining().map(|(_, _, glow)| glow);
        let (mut frame, mut other) = (with_light(), FrameState::without_player(world_with_floor(0, 0)));
        frame.walk_into_unit(&mut other, [0; 3]);
        assert_eq!((strength(&frame), strength(&other)), (Some(0x45), None), "it comes along in his hand");
        assert_eq!(frame.shining().map(|(id, ..)| id), frame.player_held);
        frame.player_held = None;
        frame.walk_into_unit(&mut other, [0; 3]);
        assert_eq!((strength(&frame), strength(&other)), (None, Some(0x45)), "left there, it shines there");
        other.tick_torches();
        assert_eq!(strength(&other), Some(0x89), "and goes on growing");
        frame.walk_into_unit(&mut other, [0; 3]);
        assert_eq!((strength(&frame), strength(&other)), (Some(0x89), None), "he is back");
    }

    #[test]
    fn a_torch_lights_from_his_hand_and_until_it_is_out() {
        let (mut frame, torch, _) = with_torch(true, 9000);
        let glow = |frame: &FrameState| frame.weapons[&torch].glow;
        let keys = [1u8, 0, 0, 4, 8, 0, 0, 0, 80, 0, 40, 0, 0, 0, 0xE8, 3];
        frame.weapons.get_mut(&torch).expect("torch").light = crate::engine::torchlight::Light::read(&keys, 0);
        frame.player_held = None;
        frame.tick_torches();
        assert!(frame.shining().is_none() && glow(&frame) == 0, "in its holder it lights nothing");
        frame.player_held = Some(torch);
        (0..30).for_each(|_| frame.tick_torches());
        assert_eq!(frame.shining().map(|(id, _, glow)| (id, glow)), Some((torch, 1 + 30 * 0x44)));
        frame.player_held = None;
        (0..60).for_each(|_| frame.tick_torches());
        assert_eq!(frame.shining().map(|(_, _, glow)| glow), Some(0x1000), "let go, it still shines");
        frame.weapons.get_mut(&torch).expect("torch").lit = false;
        (0..60).for_each(|_| frame.tick_torches());
        assert!(frame.shining().is_some() && !frame.is_spent(torch), "it dies down");
        frame.tick_torches();
        assert!(frame.shining().is_none() && frame.is_spent(torch));
    }

    /// Raziel at the origin looking along +y with a torch in his hand, and
    /// something `ahead` of him.
    fn with_torch(lit: bool, ahead: i32) -> (FrameState, LiveId, LiveId) {
        let mut world = world_with_floor(0, 0);
        world.collision = floor_mesh(&[(0, -5000, 5000, -5000, 5000)]);
        let mut frame = FrameState::new(world);
        let mut moves = crate::engine::player_attack::tests::moves();
        let motion = crate::monster_moves::MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 206, tail: 206, root: vec![[0; 3]; 31] };
        moves.torch = Some(crate::player_moves::Gait { clips: [138, 138, 0], blend: 0, looping: false, motion });
        frame.set_player_moves(moves);
        tick(&mut frame, 0);
        let mut object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        (object.name, object.position) = ("hndtrch".to_string(), [0, 0, 0]);
        let torch = frame.live.spawn(object.clone());
        frame.weapons.insert(torch, torch_weapon(lit));
        frame.player_held = Some(torch);
        (object.name, object.position, object.class) = ("other".to_string(), [0, ahead, 0], crate::engine::class::RenderClass::Monster);
        let other = frame.live.spawn(object);
        (frame, torch, other)
    }

    /// Zephon at y 3000, who lays an egg, and Raziel with a burning torch far
    /// from him. Returns the egg too, once it lies on the floor.
    fn with_an_egg() -> (FrameState, LiveId, LiveId, u64) {
        let (mut frame, _, boss) = with_torch(true, 3000);
        let mut brain = crate::engine::monster::MonsterBrain::new(crate::engine::zephon::tests::part_setup(false));
        brain.create(crate::engine::monster::Footing::Ground);
        brain.lair(&[], true);
        brain.told(crate::engine::zephon::said::LAY, [0; 3]);
        frame.monsters.insert(boss, brain);
        frame.furnish_brood(Some(torch_weapon(true)), None);
        let egg = |frame: &FrameState| frame.live.iter().find(|(_, object)| object.name == crate::engine::zephon::EGG).map(|(id, _)| id);
        let came = (1..60).find(|&index| {
            tick(&mut frame, index);
            egg(&frame).is_some()
        });
        let (came, egg) = came.zip(egg(&frame)).expect("an egg");
        tick(&mut frame, came + 1);
        assert!(frame.egg_is_shut_off(egg), "it hangs from him");
        for index in came + 2..came + 40 {
            tick(&mut frame, index);
        }
        let at = frame.live.get(egg).expect("egg").position;
        assert!((0..=216).contains(&at[2]) && at[1] < 3000 && !frame.egg_is_shut_off(egg), "it fell ahead of him, on its shell: {at:?}");
        assert!(!frame.burns(egg), "it is not lit, and the torch is far");
        (frame, boss, egg, came + 40)
    }

    #[test]
    fn the_blue_of_the_spectral_realm_comes_slowly_into_a_new_unit() {
        let mut world = world_with_floor(0, 0);
        world.morph.spectral_back_color = [0, 40, 60];
        let mut frame = FrameState::new(world);
        frame.realm = super::Realm::settled_spectral();
        assert_eq!(frame.back(), [0; 3], "it starts as the material one");
        tick(&mut frame, 0);
        tick(&mut frame, 1);
        assert_eq!(frame.back(), [0, 5, 7], "a step each two ticks");
        for index in 2..200 {
            tick(&mut frame, index);
        }
        assert_eq!(frame.back(), [0, 33, 49]);
        let mut next = world_with_floor(0, 0);
        next.morph.back_color = [9, 8, 7];
        frame.replace_unit(next, [0; 3]);
        assert_eq!(frame.back(), [9, 8, 7], "another unit starts with its own");
    }

    #[test]
    fn a_fire_lights_the_egg_of_zephon_and_thrown_at_him_it_burns_him() {
        let (mut frame, boss, egg, now) = with_an_egg();
        frame.live.get_mut(egg).expect("egg").position = [0, 600, 0];
        tick(&mut frame, now);
        assert!(frame.burns(egg), "the torch is near");
        assert!(frame.egg_hits(egg, boss), "it breaks open on him");
        assert!(frame.egg_is_shut_off(egg));
        frame.weapons.get_mut(&egg).expect("egg").splinters = Some(crate::engine::shatter::tests::URN);
        let bodies: Vec<_> = (now + 1..now + 5).map(|index| {
            tick(&mut frame, index);
            frame.monsters[&boss].stings()
        }).collect();
        assert!(!bodies.contains(&false) && frame.live.get(egg).is_ok(), "he burns where he is, and it stays a while");
        // The scene of his end freezes the monsters, but not the egg.
        for index in now + 5..now + 300 {
            frame.frozen = true;
            tick(&mut frame, index);
            if index == now + 15 {
                assert!(frame.burns(egg) && frame.wrecks().iter().any(|wreck| wreck.id == egg), "its shell flies apart");
            }
            assert!(index != now + 30 || !frame.burns(egg), "the flame goes out");
        }
        assert!(frame.live.get(egg).is_err(), "and goes away");
    }

    #[test]
    fn a_sting_comes_out_of_the_floor_for_who_stays_on_it() {
        // How often it hurts him in 200 ticks, with Zephon far away.
        let blows = |stings: bool, spectral: bool| {
            let (mut frame, _, boss) = with_torch(true, 30000);
            let mut brain = crate::engine::monster::MonsterBrain::new(crate::engine::zephon::tests::part_setup(false));
            brain.create(crate::engine::monster::Footing::Ground);
            brain.lair(&[], true);
            frame.monsters.insert(boss, brain);
            frame.world.room.vertices = vec![[-4000, -4000, 0], [4000, -4000, 0], [0, 6000, 0]];
            frame.world.room.faces = vec![[0, 1, 2]];
            frame.realm = if spectral { super::Realm::settled_spectral() } else { super::Realm::default() };
            frame.world.room.stings = vec![stings];
            frame.furnish_brood(Some(torch_weapon(true)), Some(crate::engine::zephon::tests::sting()));
            let mut health = frame.player_health.value();
            let mut hurt = Vec::new();
            for index in 1..200 {
                tick(&mut frame, index);
                let now = frame.player_health.value();
                // He takes on the health of the realm in the first one.
                if index > 1 && health - now > 1000 {
                    hurt.push(index as i64);
                }
                health = now;
            }
            assert!(!frame.live.iter().any(|(_, object)| object.name == crate::engine::zephon::STING), "it is gone again");
            hurt
        };
        assert_eq!((blows(false, true), blows(true, false)), (vec![], vec![]), "only in the spectral realm");
        let hurt = blows(true, true);
        let waits = (crate::engine::zephon::span(60) + crate::engine::zephon::span(30)) as i64;
        assert!(hurt.len() == 1 && (waits..waits + 8).contains(&hurt[0]), "once, after the count: {hurt:?}");
    }

    #[test]
    fn an_egg_that_opens_in_his_hand_holds_him() {
        let (mut frame, _, egg, now) = with_an_egg();
        for index in now..now + 30 {
            tick(&mut frame, index);
        }
        frame.player_held = Some(egg);
        let opened = (now + 30..now + 300).find(|&index| {
            tick(&mut frame, index);
            frame.egg_holds_him()
        });
        let life = crate::engine::zephon::span(60) + crate::engine::zephon::milliseconds(330);
        let opened = opened.expect("it opens") - now - 30;
        assert!((life..life + 6).contains(&opened), "its time began again: {opened}");
        assert!(frame.player_held.is_none() && frame.egg_clip().is_some());
        for index in now + 300..now + 420 {
            tick(&mut frame, index);
        }
        assert!(!frame.egg_holds_him());
    }

    #[test]
    fn a_burning_torch_kills_a_stunned_vampire_once() {
        use crate::engine::monster_hurt::{DYING, STUNNED};
        let (mut frame, torch, vampire) = with_torch(true, 800);
        let mut brain = crate::engine::monster_hurt::tests::wounded(0x42);
        std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).variants[0].vulns.fire = 2;
        std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).variants[0].combat.as_mut().expect("combat").stun_ms = 9000;
        brain.switch(STUNNED);
        brain.run_pending_entry();
        frame.monsters.insert(vampire, brain);
        frame.queue_input(InputEvent::press(InputButton::Action));
        frame.queue_input(InputEvent::release(InputButton::Action));
        tick(&mut frame, 1);
        assert_eq!(clip_of(&frame), Some(138));
        for index in 2..60 {
            tick(&mut frame, index);
        }
        assert_eq!(frame.monsters[&vampire].state(), DYING);
        assert!(!frame.weapons[&torch].lit, "it goes out");
        assert_eq!(frame.player_held, Some(torch), "and stays in his hand");
        assert_eq!(frame.player_position().map(|at| at[1]), Some(314), "486 before where it was");
    }

    use crate::engine::{reaver, weapons::Means};

    /// Raziel with the Soul Reaver of a kind, and the monster `brain` at y 500.
    fn with_the_reaver(kind: u8, brain: crate::engine::monster::MonsterBrain) -> (FrameState, LiveId) {
        use crate::player_moves::STANDING;
        let (mut frame, torch, monster) = with_torch(true, 500);
        let mut moves = crate::engine::player_attack::tests::moves();
        moves.combos.resize(14, Vec::new());
        moves.combos[STANDING + reaver::COMBO] = vec![moves.combos[STANDING][1].clone()];
        moves.blade = Some(reaver::Blade { spheres: vec![([0, 0, -200], 113)], bones: vec![[0, 0, -344], [0; 3]] });
        let motion = crate::monster_moves::MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 60] };
        moves.reave = Some(crate::player_moves::Gait { clips: [212, 212, 0], blend: 5, looping: false, motion });
        frame.set_player_moves(moves);
        frame.player_held = None;
        frame.weapons.remove(&torch);
        frame.monsters.insert(monster, brain);
        frame.obey_scene(crate::engine::scenes::PlayerOrder::Ability(3));
        (1..5).for_each(|index| tick(&mut frame, index));
        frame.reaver.as_mut().expect("he has it").turn_into(kind);
        (frame, monster)
    }

    fn tap(frame: &mut FrameState, button: InputButton) {
        frame.queue_input(InputEvent::press(button));
        frame.queue_input(InputEvent::release(button));
    }

    #[test]
    fn a_blow_of_the_soul_reaver_takes_the_same_whatever_the_attack() {
        for (kind, spectral, health) in [(reaver::MATERIAL, false, 0x1000), (reaver::FIRE, false, 0)] {
            let mut brain = crate::engine::monster_hurt::tests::wounded(0x42);
            brain.setup.spectral = spectral;
            std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).variants[0].combat.as_mut().map(|combat| (combat.health, combat.regain) = (0x4000, 0));
            let (mut frame, monster) = with_the_reaver(kind, brain);
            assert_eq!(frame.blade(), Some(kind));
            tap(&mut frame, InputButton::Action);
            tick(&mut frame, 5);
            assert_eq!(clip_of(&frame), Some(133), "its own combo");
            let mut index = 6;
            while frame.player_hits() == 0 && index < 60 {
                tick(&mut frame, index);
                index += 1;
            }
            let brain = &frame.monsters[&monster];
            assert_eq!((frame.player_hits(), brain.health()), (1, health));
            let burns = brain.bleeding().iter().any(|loss| matches!(loss, crate::engine::blood::Bleeding::Fire(_)));
            assert_eq!(burns, kind == reaver::FIRE);
        }
        assert_eq!(reaver::damage(reaver::SPECTRAL, true), 0x2000);
    }

    #[test]
    fn the_soul_reaver_tears_a_weak_vampire_and_its_body_breaks() {
        use crate::engine::monster_hurt::STUNNED;
        let (mut frame, vampire) = with_the_reaver(reaver::MATERIAL, crate::engine::monster_hurt::tests::wounded(0x42));
        frame.monsters.get_mut(&vampire).expect("alive").switch(13);
        tap(&mut frame, InputButton::Throw);
        tick(&mut frame, 5);
        assert!(frame.player_stab.as_ref().is_some_and(|stab| stab.fails) && frame.torn().is_none(), "one that is well steps aside");
        assert_eq!((clip_of(&frame), frame.monsters[&vampire].state()), (Some(212), crate::engine::monster_hurt::DODGING));
        let health = frame.monsters[&vampire].health();
        let mut states = vec![crate::engine::monster_hurt::DODGING];
        for index in 6..240 {
            tick(&mut frame, index);
            states.push(frame.monsters[&vampire].state());
            if frame.player_stab.is_none() {
                break;
            }
        }
        assert!(frame.player_stab.is_none() && frame.wrecks().is_empty(), "nothing came of it");
        assert_eq!(frame.monsters[&vampire].health(), health);
        states.dedup();
        assert!(states.len() > 1 && !states.contains(&STUNNED), "{states:?}");
        (frame.player_swing, frame.player_facing) = (None, Some(1024));
        let player = frame.player.expect("he is there");
        frame.live.get_mut(player).expect("live").position = [0; 3];
        frame.monsters.get_mut(&vampire).expect("alive").switch(STUNNED);
        frame.live.get_mut(vampire).expect("live").position = [0, 500, 0];
        tap(&mut frame, InputButton::Action);
        tick(&mut frame, 6);
        assert!(frame.player_grip.is_none() && frame.player_swing.is_some(), "he strikes and does not take it");
        frame.player_swing = None;
        tap(&mut frame, InputButton::Throw);
        tick(&mut frame, 7);
        assert_eq!((clip_of(&frame), frame.torn()), (Some(212), Some(vampire)));
        let mut index = 8;
        while frame.wrecks().is_empty() && index < 200 {
            tick(&mut frame, index);
            index += 1;
        }
        // Clip time 3500 is 35 frames.
        assert!((76..=84).contains(&index), "{index}");
        assert_eq!(frame.wrecks().iter().map(|wreck| wreck.id).collect::<Vec<_>>(), [vampire]);
        tick(&mut frame, index);
        assert!(!frame.monsters.contains_key(&vampire) && frame.live.get(vampire).is_err());
        assert_eq!(frame.souls.len(), 1);
    }

    #[test]
    fn a_torch_that_is_out_fails_even_with_a_stunned_vampire() {
        use crate::engine::monster_hurt::STUNNED;
        let (mut frame, torch, vampire) = with_torch(false, 500);
        frame.player_held = Some(torch);
        let mut moves = crate::engine::player_attack::tests::moves();
        let motion = crate::monster_moves::MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 20] };
        moves.missed[1] = Some(crate::player_moves::Gait { clips: [138; 3], blend: 3, looping: false, motion });
        frame.set_player_moves(moves);
        let mut brain = crate::engine::monster_hurt::tests::wounded(0x42);
        brain.switch(STUNNED);
        frame.monsters.insert(vampire, brain);
        let feet = frame.player_position();
        tap(&mut frame, InputButton::Throw);
        tick(&mut frame, 1);
        assert_eq!((clip_of(&frame), frame.player_toss.is_some()), (Some(138), false));
        (2..30).for_each(|index| tick(&mut frame, index));
        assert_eq!((frame.player_position(), frame.monsters[&vampire].state()), (feet, STUNNED), "neither of them moves");
        assert!(frame.monsters[&vampire].bleeding().is_empty() && frame.player_stab.as_ref().is_some_and(|stab| stab.fails));
    }

    #[test]
    fn the_soul_reaver_breaks_a_vampire_of_stone() {
        for kind in [reaver::MATERIAL, reaver::FIRE] {
            let (mut frame, vampire) = with_the_reaver(kind, crate::engine::monster_hurt::tests::wounded(0x42));
            frame.monsters.get_mut(&vampire).expect("alive").switch(crate::engine::monster_hurt::PETRIFIED);
            assert!(frame.monster_to_stab([0; 3], Means::Staff).is_none());
            tap(&mut frame, InputButton::Throw);
            tick(&mut frame, 5);
            assert_eq!(frame.torn(), Some(vampire));
            assert!(frame.monsters[&vampire].petrified(), "it stays stone until the blow");
            let breaks = (6..240).any(|index| (tick(&mut frame, index), !frame.wrecks().is_empty()).1);
            assert!(breaks, "{kind}");
        }
    }

    #[test]
    fn the_soul_reaver_finishes_a_human_at_any_time_while_it_is_out() {
        let (mut frame, _) = with_the_reaver(reaver::MATERIAL, crate::engine::monster_hurt::tests::wounded(0x8008));
        assert_eq!(frame.means(), Some(Means::Reaver));
        assert!(frame.monster_to_stab([0; 3], Means::Reaver).is_some(), "a human, whatever it does");
        assert!(frame.monster_to_stab([0; 3], Means::Staff).is_none());
        frame.reaver.as_mut().expect("he has it").tick(false, Plane::Material, false);
        assert_eq!((frame.means(), frame.blade()), (None, None), "it is not out");
    }

    /// One way to use a fixture, with a clip of 40 frames.
    fn way(takes: u16, does: u16) -> crate::switch_data::Way {
        crate::switch_data::Way { takes, does, clip: Some(1), gesture: Some(crate::switch_data::tests::clip(40, [0; 3])) }
    }

    #[test]
    fn the_soul_reaver_works_a_door_while_he_is_whole() {
        let (mut frame, torch, place) = with_torch(true, 300);
        let door = crate::switch_data::Fixture {
            ways: [way(4, 0), way(0x40, 0)],
            acts: 500, stand: 256, reach: 640, below: -128, above: 128, cone: [1365, 1024], squared: false, rest: None, used: None, repeats: false, once: false, weapon: None,
        };
        frame.fixtures.insert(place, std::sync::Arc::new(door));
        let reach = |frame: &FrameState| frame.fixture_in_reach([0; 3], 0x800).is_some();
        frame.player_held = None;
        frame.weapons.remove(&torch);
        tick(&mut frame, 1);
        assert!(frame.reaver.is_none() && !reach(&frame), "he does not have it");
        frame.obey_scene(crate::engine::scenes::PlayerOrder::Ability(3));
        (2..12).for_each(|index| tick(&mut frame, index));
        assert!(frame.reaver.is_some_and(|reaver| reaver.out()) && frame.player_abilities & 0xC08 == 0xC08);
        assert!(frame.player_health.is_full(Plane::Material), "it keeps him whole");
        assert!(reach(&frame));
        frame.queue_input(InputEvent::press(InputButton::Action));
        frame.queue_input(InputEvent::release(InputButton::Action));
        let mut marks = Vec::new();
        for index in 12..40 {
            tick(&mut frame, index);
            marks.extend(frame.marks().iter().map(|(_, mark)| *mark));
        }
        marks.sort_unstable();
        marks.dedup();
        assert_eq!(marks, [0x79, 0x7A], "both of its ways do the same");
        assert!(frame.hit_player(0x1000));
        tick(&mut frame, 40);
        assert!(frame.reaver.is_some_and(|reaver| !reaver.out()) && !reach(&frame), "a blow takes it away");
    }

    #[test]
    fn he_works_a_door_of_the_next_unit_and_the_marks_are_left_there() {
        let (mut next, torch, place) = with_torch(true, 300);
        let door = crate::switch_data::Fixture {
            ways: [way(1, 0), way(0, 1)],
            acts: 500, stand: 256, reach: 640, below: -128, above: 128, cone: [1365, 1024], squared: false, rest: None, used: None, repeats: false, once: true, weapon: None,
        };
        next.fixtures.insert(place, std::sync::Arc::new(door));
        let (mut frame, ..) = with_torch(true, 9000);
        let there = |next: &FrameState| next.found_fixtures([0, 100, 0]).map(|found| super::beyond::Found { unit: Some("next".into()), ..found }).collect::<Vec<_>>();
        frame.look_beyond(there(&next));
        frame.queue_input(InputEvent::press(InputButton::Action));
        frame.queue_input(InputEvent::release(InputButton::Action));
        tick(&mut frame, 1);
        assert_eq!(frame.player_position().map(|at| at[1]), Some(400 - 256), "before it, in his own unit");
        let worked = (2..40).find_map(|index| {
            tick(&mut frame, index);
            frame.take_worked()
        });
        assert_eq!(worked, Some(("next".to_string(), place, 0)));
        assert!(frame.marks().is_empty() && frame.weapons[&torch].lit);
        next.mark_fixture(place, 0);
        assert_eq!(next.marks(), [(super::Struck::Object(place), 0x79)]);
        assert!(there(&next).is_empty(), "it works once");
    }

    #[test]
    fn a_closed_door_of_the_next_unit_stops_him_and_he_opens_it_from_here() {
        let unit = |player: i32| {
            let mut frame = FrameState::new(world_with_floor(0, 0));
            assert!(frame.place_player([0, player, 0]));
            frame
        };
        // The door is at the origin of the next unit, and that is 400 off.
        let mut next = unit(9000);
        next.queue_spawn("sudoor", [0; 3]);
        next.furnish_spawn([0; 3], Some(super::Switch::new(std::sync::Arc::new(crate::switch_data::tests::door()))), None);
        tick(&mut next, 0);
        let door = *next.switches().keys().next().expect("the door is there");
        let wall = [[[-600, 0, -200], [600, 0, -200], [600, 0, 900]], [[-600, 0, -200], [600, 0, 900], [-600, 0, 900]]];
        next.solids.insert(door, Arc::new(crate::engine::movers::solid(&wall.into_iter().collect(), [0; 3], [0; 3])));
        let shift = [0, 400, 0];
        let mut frame = unit(-300);
        frame.player_facing = Some(1024);
        let tell = |frame: &mut FrameState, next: &FrameState| {
            frame.look_at_switches(next.found_switches("next", shift));
            frame.tell_floors_beyond(&[]);
            frame.take_solids_beyond(next, shift);
        };
        frame.queue_input(InputEvent::press(InputButton::Forward));
        for index in 1..120 {
            tell(&mut frame, &next);
            tick(&mut frame, index);
        }
        let stopped = frame.player_position().expect("the player is bound")[1];
        assert!((100..400).contains(&stopped), "at the door: {stopped}");
        frame.queue_input(InputEvent::release(InputButton::Forward));
        for index in 120..150 {
            tell(&mut frame, &next);
            tick(&mut frame, index);
        }
        assert_eq!(frame.switch_to_use(frame.player_position().expect("the player is bound")), Some((shift, true)));
        frame.queue_input(InputEvent::press(InputButton::Action));
        tell(&mut frame, &next);
        tick(&mut frame, 150);
        let worked = frame.take_worked_switches();
        let [(unit, id, super::beyond::Handled::Used(..))] = &worked[..] else { panic!("he used it: {worked:?}") };
        assert_eq!((unit.as_str(), *id), ("next", door));
        assert!(!next.switches()[&door].passable());
        worked.into_iter().for_each(|(_, id, handled)| next.put_switch(id, handled));
        assert!(next.switches()[&door].passable() && next.switches()[&door].busy());
    }

    /// He stands before a door, or another switch, with what he holds.
    fn before_a_switch(kind: u8, class: u8) -> (FrameState, LiveId) {
        let (mut frame, held, place) = with_torch(true, 5000);
        let mut model = crate::switch_data::tests::door();
        model.record.kind = kind;
        frame.switches.insert(place, super::Switch::new(Arc::new(model)));
        frame.live.get_mut(place).expect("it is there").position = [0, 300, 0];
        if class == 0 {
            (frame.player_held, _) = (None, frame.weapons.remove(&held));
        } else {
            frame.weapons.get_mut(&held).expect("he holds it").class = class;
        }
        frame.player_facing = Some(1024);
        (frame, place)
    }

    #[test]
    fn on_his_way_he_stops_before_he_opens_a_door_and_without_a_sound_he_leaves_it() {
        for (sneaks, opens) in [(false, true), (true, false)] {
            let (mut frame, door) = before_a_switch(crate::switch_data::DOOR, 0);
            if sneaks {
                frame.queue_input(InputEvent::press(InputButton::Sneak));
            }
            frame.queue_input(InputEvent::press(InputButton::Forward));
            tick(&mut frame, 1);
            frame.stride = if sneaks { super::Stride::Creep { low: false, play: super::Play::new(0, &crate::monster_moves::tests::clip(), true, 1) } } else { super::Stride::Walk };
            frame.queue_input(InputEvent::press(InputButton::Action));
            tick(&mut frame, 2);
            assert!(frame.player_use.is_none() && frame.player_swing.is_none(), "not yet");
            tick(&mut frame, 3);
            assert_eq!((frame.player_use.is_some(), frame.switches[&door].passable()), (opens, opens));
        }
    }

    #[test]
    fn with_something_heavy_in_his_hands_he_opens_no_door() {
        for (class, opens) in [(1, true), (crate::engine::weapons::HEAVY, false)] {
            let (mut frame, door) = before_a_switch(crate::switch_data::DOOR, class);
            frame.queue_input(InputEvent::press(InputButton::Action));
            tick(&mut frame, 1);
            assert_eq!(frame.switches[&door].passable(), opens);
        }
    }

    #[test]
    fn a_blow_makes_him_let_go_of_a_lever() {
        let (mut frame, lever) = before_a_switch(crate::switch_data::HELD, 0);
        frame.queue_input(InputEvent::press(InputButton::Action));
        for index in 1..60 {
            tick(&mut frame, index);
        }
        assert!(frame.player_use.is_some() && frame.switches[&lever].passable(), "he holds it");
        assert!(!frame.strike_player(0x800, [0, 900, 0]), "he does not feel it yet");
        tick(&mut frame, 60);
        assert!(frame.player_use.is_none() && !frame.switches[&lever].passable());
    }

    #[test]
    fn he_lights_a_torch_that_went_out_in_a_fire_and_water_puts_it_out() {
        let (mut frame, torch, place) = with_torch(false, 400);
        let fire = crate::switch_data::Fixture {
            ways: [way(0x40, 6), way(crate::switch_data::TAKES_UNLIT, crate::switch_data::LIGHTS)],
            acts: 2000, stand: 320, reach: 500, below: -640, above: 384, cone: [1365, 1024], squared: false, rest: None, used: None, repeats: false, once: false, weapon: None,
        };
        frame.fixtures.insert(place, std::sync::Arc::new(fire));
        frame.queue_input(InputEvent::press(InputButton::Action));
        frame.queue_input(InputEvent::release(InputButton::Action));
        tick(&mut frame, 1);
        assert_eq!(frame.player_borrows(), Some("other"), "his clip is the fire's");
        assert_eq!(frame.player_position().map(|at| at[1]), Some(80));
        tick(&mut frame, 2);
        assert!(!frame.weapons[&torch].lit);
        for index in 3..120 {
            tick(&mut frame, index);
        }
        assert!(frame.weapons[&torch].lit && frame.player_use.is_none());
        // Lit, the fire is of no use to him.
        assert!(frame.fixture_in_reach([0, 80, 0], 0x800).is_none());
        frame.world.level.water = Some(5000);
        tick(&mut frame, 120);
        assert!(!frame.weapons[&torch].lit);
    }

    #[test]
    fn he_pulls_a_weapon_out_of_a_wall_with_his_bare_hands() {
        let (mut frame, torch, place) = with_torch(true, 300);
        let fixture = |squared| crate::switch_data::Fixture {
            ways: [way(crate::switch_data::TAKES_NOTHING, crate::switch_data::PULLS), Default::default()],
            acts: 2400, stand: 208, reach: 320, below: -128, above: 128, cone: [682, 682], squared,
            rest: None, used: None, repeats: false, once: false,
            weapon: Some(crate::engine::weapons::Weapon { kind: 0x201, class: 1, ..torch_weapon(false) }),
        };
        frame.fixtures.insert(place, std::sync::Arc::new(fixture(false)));
        assert!(frame.fixture_in_reach([0; 3], 0x800).is_none(), "his hand is full");
        frame.player_held = None;
        frame.weapons.remove(&torch);
        assert!(frame.fixture_in_reach([0; 3], 0x800).is_some());
        assert!(frame.fixture_in_reach([0, 0, 200], 0x800).is_none(), "too far down");
        frame.queue_input(InputEvent::press(InputButton::Action));
        frame.queue_input(InputEvent::release(InputButton::Action));
        tick(&mut frame, 1);
        assert_eq!((frame.player_borrows(), frame.player_position().map(|at| at[1])), (Some("other"), Some(92)));
        for index in 2..40 {
            tick(&mut frame, index);
        }
        assert_eq!(frame.player_held, None, "not yet");
        for index in 40..120 {
            tick(&mut frame, index);
        }
        assert_eq!(frame.player_held, Some(place));
        assert!(frame.fixtures.is_empty() && frame.player_use.is_none());
        assert!(frame.held_weapon().is_some_and(crate::engine::weapons::Weapon::liftable), "he can put it down and take it again");
    }

    /// He stands before a floor with a staff, and a stunned vampire is `at` a place.
    pub(crate) fn before_a_stunned(at: [i32; 3]) -> (FrameState, LiveId, LiveId) {
        use crate::engine::monster_hurt::STUNNED;
        use crate::engine::weapons::Weapon;
        let mut world = world_with_floor(0, 0);
        world.collision = floor_mesh(&[(0, -5000, 5000, -5000, 5000)]);
        let mut frame = FrameState::new(world);
        let mut moves = crate::engine::player_attack::tests::moves();
        let motion = crate::monster_moves::MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 206, tail: 206, root: vec![[0; 3]; 31] };
        moves.stab = Some(crate::player_moves::Gait { clips: [59, 59, 0], blend: 3, looping: false, motion: motion.clone() });
        let gait = |clip| crate::player_moves::Gait { clips: [clip; 3], blend: 0, looping: false, motion: crate::monster_moves::tests::clip() };
        moves.grips = Some(crate::player_moves::Grips { grab: gait(57), hold: gait(55), release_blend: 0, hands: [Vec::new(), Vec::new()] });
        frame.set_player_moves(moves);
        tick(&mut frame, 0);
        let mut object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        (object.name, object.position) = ("stdskin".to_string(), [0, 0, 0]);
        let staff = frame.live.spawn(object.clone());
        frame.weapons.insert(staff, Weapon { kind: 1, damage: 0x2000, alt_damage: 0, class: 1, push: [200, 4], lit: false, light: None, glow: 0, segments: [0; 3], splinters: None, grip: [0; 3], shape: Default::default(), edges: Vec::new() });
        frame.player_held = Some(staff);
        (object.name, object.position, object.class) = ("skinner".to_string(), at, crate::engine::class::RenderClass::Monster);
        let vampire = frame.live.spawn(object);
        let mut brain = crate::engine::monster_hurt::tests::wounded(0x42);
        // Its clip while the staff goes in.
        let its = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        its.variants[0].enums[0x0D] = its.clips.len() as _;
        its.clips.push(Some(motion));
        brain.switch(STUNNED);
        brain.run_pending_entry();
        frame.monsters.insert(vampire, brain);
        (frame, staff, vampire)
    }

    #[test]
    fn he_runs_a_stunned_vampire_through_and_wakes_it_by_taking_the_staff_back() {
        use crate::engine::monster_hurt::DEAD;
        let (mut frame, staff, vampire) = before_a_stunned([0, 800, 0]);
        frame.queue_input(InputEvent::press(InputButton::Action));
        frame.queue_input(InputEvent::release(InputButton::Action));
        tick(&mut frame, 1);
        assert_eq!(clip_of(&frame), Some(59));
        assert_eq!(frame.hanging_weapons(), [(staff, frame.player.unwrap(), crate::player_moves::HAND, [0; 3])]);
        for index in 2..500 {
            // No other button stops him.
            if index == 20 {
                frame.queue_input(InputEvent::press(InputButton::Devour));
                frame.queue_input(InputEvent::release(InputButton::Devour));
            }
            tick(&mut frame, index);
        }
        assert!(clip_of(&frame) != Some(59), "he is free again");
        assert_eq!(frame.hanging_weapons(), [(staff, vampire, 3, [0; 3])]);
        assert_eq!(frame.monsters[&vampire].state(), DEAD);
        let gap = frame.live.get(vampire).unwrap().position[1] - frame.player_position().unwrap()[1];
        assert!((518..=522).contains(&gap), "{gap}");
        assert_eq!(frame.souls.len(), 1);
        // A step nearer, the staff is in reach.
        let player = frame.player.unwrap();
        frame.live.get_mut(player).unwrap().position[1] += 100;
        frame.queue_input(InputEvent::press(InputButton::Action));
        for index in 500..504 {
            tick(&mut frame, index);
        }
        assert_eq!((frame.player_held, frame.skewers.len(), frame.souls.len()), (Some(staff), 0, 1));
        assert_eq!(frame.monsters[&vampire].state(), DEAD, "its soul kept away from him, and flies back");
        assert_eq!([frame.take_grasp(), frame.take_grasp()], [Some(player), None], "one light for it");
        let back = (504..1100).find(|&index| {
            tick(&mut frame, index);
            frame.souls.is_empty()
        });
        assert!(back.is_some_and(|index| index > 520), "it took a while: {back:?}");
        run(&mut frame, 1100, 196);
        assert!(frame.monsters[&vampire].state() != DEAD, "it got up");
    }

    /// A vampire that fears sun and fire, at `at` on ground of the group flags
    /// `flags`, before a wall at y 3000 in the sun.
    fn vampire_on(flags: u16, at: [i32; 3]) -> (FrameState, LiveId) {
        let mut world = world_with_floor(0, 0);
        world.room.vertices = vec![[-5000, -5000, 0], [5000, -5000, 0], [5000, 5000, 0], [-5000, 5000, 0]];
        world.room.vertices.extend([[-5000, 3000, -900], [5000, 3000, -900], [5000, 3000, 2000], [-5000, 3000, 2000]]);
        world.room.faces = vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]];
        let group = |flags| TerrainGroup::new(0, flags);
        (world.room.groups, world.room.face_groups) = (vec![group(TerrainGroup::OPEN); 2], vec![0, 0, 1, 1]);
        let mut frame = FrameState::new(world);
        frame.set_terrain(&[group(flags), group(TerrainGroup::SUN)]);
        tick(&mut frame, 0);
        let mut object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        (object.name, object.position, object.class) = ("skinner".to_string(), at, crate::engine::class::RenderClass::Monster);
        let vampire = frame.live.spawn(object);
        let mut brain = crate::engine::monster_hurt::tests::wounded(0x42);
        let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.variants[0].vulns = crate::monster_moves::Vulns { sun: 2, fire: 2, water: 3, impale: 2, sound: 0 };
        moves.variants[0].spikes = crate::engine::grip::tests::spikes();
        frame.monsters.insert(vampire, brain);
        (frame, vampire)
    }

    #[test]
    fn with_ten_paths_elsewhere_it_gets_none() {
        for elsewhere in [9, 10] {
            let (mut frame, vampire) = vampire_on(0, [0, 2900, 0]);
            frame.set_paths_elsewhere(elsewhere);
            let had = (1..200).any(|index| {
                tick(&mut frame, index);
                frame.paths() == 1
            });
            assert_eq!(had, elsewhere < 10, "{} {}", elsewhere, frame.monsters[&vampire].state());
        }
    }

    #[test]
    fn a_blow_takes_it_over_an_edge_and_it_lands_below() {
        use crate::engine::monster_hurt::{Blow, FALLING};
        for (low, deepest, falls) in [(-600, 1200, true), (-600, 500, false)] {
            let (mut frame, vampire) = vampire_on(TerrainGroup::OPEN, [0, -100, 0]);
            let mut points = vec![[-5000, -200, 0], [5000, -200, 0], [5000, 5000, 0], [-5000, 5000, 0]];
            points.extend([[-5000, -5000, low], [5000, -5000, low], [5000, -200, low], [-5000, -200, low]]);
            frame.world.monster_walls = Some(CollisionMesh::from_room_triangles(&points, &[[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]]));
            let brain = frame.monsters.get_mut(&vampire).expect("brain");
            std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).variants[0].deepest = deepest;
            assert!(brain.take_blow([0, -100, 0], Blow { from: [0, 300, 0], damage: 0, push_distance: 300, push_frames: 10, fire: false }));
            let states: Vec<_> = (1..120).map(|index| {
                tick(&mut frame, index);
                frame.monsters[&vampire].state()
            }).collect();
            let at = frame.live.get(vampire).expect("live").position;
            assert_eq!((states.contains(&FALLING), at[2]), (falls, if falls { low } else { 0 }), "{at:?} {states:?}");
        }
    }

    /// A fire in the level at `at`.
    fn light_fire(frame: &mut FrameState, at: [i32; 3]) {
        let mut object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        (object.name, object.position) = ("blaze".to_string(), at);
        let id = frame.live.spawn(object);
        frame.hazards.insert(id, crate::switch_data::tests::fire());
    }

    /// The state of [`vampire_on`] some ticks after `set`.
    fn state_on(flags: u16, at: [i32; 3], set: impl FnOnce(&mut FrameState)) -> i32 {
        let (mut frame, vampire) = vampire_on(flags, at);
        set(&mut frame);
        for index in 1..4 {
            tick(&mut frame, index);
        }
        frame.monsters[&vampire].state()
    }

    #[test]
    fn the_sun_and_the_fires_of_a_level_kill_its_vampires() {
        use crate::engine::daytime::Daytime;
        use crate::engine::monster_hurt::DYING;
        let sunny = |frame: &mut FrameState| frame.world.level.sunny = true;
        let at = [0, 2000, 0];
        assert_ne!(state_on(0, at, |_| ()), DYING);
        assert_eq!(state_on(0, at, sunny), DYING);
        assert_eq!(state_on(TerrainGroup::SUN, at, |_| ()), DYING);
        let at_hour = |hour| move |frame: &mut FrameState| {
            frame.world.level.sunny = true;
            *frame.day_mut() = Daytime::at(hour, 0);
        };
        assert_ne!(state_on(TerrainGroup::SUN, at, at_hour(22)), DYING, "there is no sun at night");
        assert_eq!(state_on(TerrainGroup::SUN, at, at_hour(18)), DYING);
        assert_ne!(state_on(TerrainGroup::SHADE, at, sunny), DYING);
        assert_ne!(state_on(0, [0, 2000, 900], sunny), DYING, "the ground is too far down");
        // A fire 200 away reaches it, one 300 away does not.
        let fire = |away: i32| move |frame: &mut FrameState| light_fire(frame, [away, 2000, 0]);
        assert_eq!(state_on(0, at, fire(200)), DYING);
        assert_ne!(state_on(0, at, fire(300)), DYING);
    }

    /// Throw a vampire from `from` along +y, and a bit aside with `aside`.
    /// Returns where it lands and whether it burns then.
    fn throw_from(from: [i32; 3], aside: i64, set: impl FnOnce(&mut FrameState)) -> ([i32; 3], bool) {
        use crate::engine::monster_hurt::GRABBED;
        let (mut frame, vampire) = vampire_on(0, from);
        set(&mut frame);
        frame.monsters.get_mut(&vampire).expect("vampire").switch(GRABBED);
        tick(&mut frame, 1);
        frame.throw_monster(vampire, 0x400 + aside, [crate::engine::grip::THROW_POWER, crate::engine::grip::THROW_LIFT]);
        let mut index = 2;
        while index < 300 && (index < 5 || frame.monsters[&vampire].flying()) {
            tick(&mut frame, index);
            index += 1;
        }
        let burns = frame.monsters[&vampire].bleeding().iter().any(|what| matches!(what, crate::engine::blood::Bleeding::Fire(_)));
        (frame.live.get(vampire).expect("vampire").position, burns)
    }

    #[test]
    fn a_body_he_holds_hangs_from_his_hand_until_it_breaks_free() {
        use crate::engine::monster_hurt::{BREAK_HOLD, GRABBED};
        let (mut frame, vampire) = vampire_on(0, [0, 2000, 0]);
        let gait = |clip| crate::player_moves::Gait { clips: [clip; 3], blend: 0, looping: false, motion: crate::monster_moves::tests::clip() };
        // His hand is 300 ahead and 900 up, and does not turn.
        let hand = vec![[[4096, 0, 0, 0], [0, 4096, 0, -300], [0, 0, 4096, 900]]; 3];
        let grips = crate::player_moves::Grips { grab: gait(57), hold: gait(55), release_blend: 0, hands: [hand.clone(), hand] };
        std::sync::Arc::make_mut(&mut frame.player_moves).grips = Some(grips.clone());
        let feet = frame.player_position().expect("player");
        frame.player_facing = Some(0);
        let brain = frame.monsters.get_mut(&vampire).expect("vampire");
        let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.hung.insert(0, vec![[0, 0, 700]]);
        brain.grab(0);
        frame.player_grip = Some(crate::engine::grip::Grip::start(&grips, vampire, 1));
        let mut states = Vec::new();
        for index in 1..200 {
            tick(&mut frame, index);
            let state = frame.monsters[&vampire].state();
            if frame.monsters[&vampire].falls() {
                break;
            }
            assert_eq!(frame.gripped(), Some((vampire, frame.player.expect("player"))));
            states.push(state);
            let clip = frame.player_clip().expect("his clip");
            assert_eq!(clip.kept, clip.clip == 55, "his torso stays at the end of the grab");
            if index > 2 {
                let at = frame.live.get(vampire).expect("vampire").position;
                assert_eq!([at[0] - feet[0], at[1] - feet[1], at[2] - feet[2]], [300, 0, 200], "bone 3 is in his hand");
            }
        }
        assert!(states.contains(&GRABBED) && states.ends_with(&[BREAK_HOLD]), "{states:?}");
        assert!(frame.monsters[&vampire].falls() && frame.gripped().is_none(), "it drops from there");
    }

    #[test]
    fn a_throw_toward_a_fire_is_aimed_at_it() {
        let fire = |frame: &mut FrameState| light_fire(frame, [0, 2000, 200]);
        let (at, burns) = throw_from([0; 3], 100, fire);
        assert!(burns && at[0].abs() < 100 && (at[1] - 2000).abs() < 250, "{at:?}");
        // Without it, or too far aside, it falls short and is not hurt.
        assert!(matches!(throw_from([0; 3], 100, |_| ()), ([_, ..1500, _], false)));
        assert!(matches!(throw_from([0; 3], 400, fire), ([_, ..1500, _], false)));
    }

    #[test]
    fn a_body_thrown_against_a_wall_in_the_sun_burns() {
        let (at, burns) = throw_from([0, 2400, 0], 0, |_| ());
        assert!(burns && (2400..3000).contains(&at[1]), "{at:?}");
    }

    /// Raziel at the origin looking along +y throws a staff at a monster
    /// 2000 ahead, changed by `set`. Returns the staff and the monster too.
    fn toss_moves() -> crate::player_moves::TossMoves {
        let motion = crate::monster_moves::MonsterClip { speed: 0x1000, blend: 0, start: 0, key_time: 100, tail: 100, root: vec![[0; 3]; 11] };
        let gait = |clip: usize, blend: u8| crate::player_moves::Gait { clips: [clip; 3], blend, looping: false, motion: motion.clone() };
        let hand = [[0x1000, 0, 0, 0], [0, 0, -0x1000, -200], [0, 0x1000, 0, 300]];
        crate::player_moves::TossMoves { lift: None, aim: gait(10, 20), throw: gait(9, 2), release: 400, leave_blend: 10, speed: 344, reach: [[-0x200, 0x200], [-0x300, 0x300]], higher: 0, hand }
    }

    /// A unit with Dumah as its record 9, free, `at` a place.
    pub(crate) fn with_dumah(world: World, at: [i32; 3]) -> FrameState {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        let object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        let mut frame = FrameState::without_player(world);
        let id = frame.live.spawn(crate::engine::live::LiveObject { name: "roninbss".into(), position: at, slot: None, ..object });
        frame.monsters.insert(id, crate::engine::dumah::tests::free_dumah());
        frame.cast.join(Some(9), id, Default::default());
        frame
    }

    impl FrameState {
        /// Send the monster that may go to another unit `to` a place. Whether
        /// that is through a doorway.
        pub(crate) fn push_out(&mut self, to: [i32; 3]) -> bool {
            let (&id, _) = self.monsters.iter().find(|(_, brain)| brain.is_free()).expect("it is here");
            let from = self.live.get(id).expect("live").position;
            let out = Self::walks_out(&self.world.doorways, id, from, to, 100);
            self.passing.extend(out);
            !self.passing.is_empty()
        }

        pub(crate) fn add_doorway(&mut self, door: crate::engine::doorway::Doorway) {
            self.world.doorways.push(door);
        }

        pub(crate) fn name_it(&mut self, name: &str, number: i16) {
            (self.world.level.name, self.world.level.unit_id) = (name.into(), Some(number));
        }

        /// What its monsters do.
        pub(crate) fn monster_states(&self) -> Vec<i32> {
            self.monsters.values().map(crate::engine::monster::MonsterBrain::state).collect()
        }

        pub(crate) fn finishes_one(&self) -> bool {
            self.player_stab.is_some()
        }

        /// He presses the action button, without his staff if his hands are `empty`.
        pub(crate) fn acts(&mut self, empty: bool) {
            if let Some(staff) = self.player_held.take_if(|_| empty) {
                self.weapons.remove(&staff);
            }
            self.queue_input(InputEvent::press(InputButton::Action));
            self.queue_input(InputEvent::release(InputButton::Action));
        }

        pub(crate) fn clear_monsters(&mut self) {
            self.monsters.keys().copied().collect::<Vec<_>>().into_iter().for_each(|id| drop(self.live.despawn(id)));
            (self.monsters, self.flights) = Default::default();
        }

        pub(crate) fn monster_places(&self) -> Vec<[i32; 3]> {
            self.monsters.keys().filter_map(|id| Some(self.live.get(*id).ok()?.position)).collect()
        }

        pub(crate) fn end_of(&mut self, id: LiveId) {
            self.cast.lose_one(id);
            self.live.despawn(id).expect("live");
        }
    }

    /// A floor, a `door` and a vampire over it that flies to it along `+Y`.
    pub(crate) fn flung(door: crate::engine::doorway::Doorway) -> FrameState {
        let mut world = world_with_floor(0, 0);
        world.collision = floor_mesh(&[(0, -5000, 5000, -5000, 5000)]);
        world.doorways = vec![door];
        let mut frame = FrameState::new(world);
        tick(&mut frame, 0);
        let object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        let id = frame.live.spawn(crate::engine::live::LiveObject { name: "skinner".into(), position: [0, 700, 0], class: crate::engine::class::RenderClass::Monster, slot: None, ..object });
        frame.monsters.insert(id, crate::engine::monster_hurt::tests::wounded(0x42));
        frame.throw_monster(id, 0x400, [crate::engine::grip::THROW_POWER, crate::engine::grip::THROW_LIFT]);
        frame
    }

    pub(crate) fn throw_at(quads: &[(i32, i32, i32, i32, i32)], set: impl FnOnce(&mut crate::engine::monster::MonsterBrain)) -> (FrameState, LiveId, LiveId) {
        use crate::engine::weapons::{Edge, Weapon, THROWN};
        let mut world = world_with_floor(0, 0);
        world.collision = floor_mesh(quads);
        let mut frame = FrameState::new(world);
        let mut moves = crate::engine::player_attack::tests::moves();
        moves.tosses = vec![Some(toss_moves())];
        frame.set_player_moves(moves);
        tick(&mut frame, 0);
        let mut object = frame.live.get(frame.player.expect("player")).expect("live").clone();
        object.name = "stdskin".to_string();
        let staff = frame.live.spawn(object.clone());
        let edges = vec![Edge { hands: THROWN, bone: 1, centre: [0, 0, 100], radius: 110 }];
        frame.weapons.insert(staff, Weapon { kind: 0x201, damage: 0x2000, alt_damage: 0, class: 1, push: [200, 4], lit: false, light: None, glow: 0, segments: [0; 3], splinters: None, grip: [0; 3], shape: Default::default(), edges });
        frame.player_held = Some(staff);
        (object.name, object.position, object.class) = ("skinner".to_string(), [0, 2000, 0], crate::engine::class::RenderClass::Monster);
        let vampire = frame.live.spawn(object);
        let mut brain = crate::engine::monster_hurt::tests::wounded(0x42);
        std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).pelvis = 300;
        set(&mut brain);
        frame.monsters.insert(vampire, brain);
        frame.queue_input(InputEvent::press(InputButton::Throw));
        for index in 1..30 {
            tick(&mut frame, index);
        }
        assert_eq!((clip_of(&frame), frame.player_held), (Some(10), Some(staff)), "he aims while it is held");
        frame.queue_input(InputEvent::release(InputButton::Throw));
        tick(&mut frame, 30);
        assert_eq!(clip_of(&frame), Some(9));
        (frame, staff, vampire)
    }

    /// He throws a force bolt along +y.
    fn throw_force(frame: &mut FrameState) {
        frame.set_player_moves(super::PlayerMoves { force: Some(toss_moves()), ..Default::default() });
        frame.player_facing = Some(1024);
        frame.queue_input(InputEvent::press(InputButton::Throw));
        run(frame, 1, 30);
        assert_eq!(frame.sounding(), frame.has_force().then_some(crate::engine::hum::Held::Force));
        frame.queue_input(InputEvent::release(InputButton::Throw));
        run(frame, 31, 20);
    }

    #[test]
    fn a_force_bolt_pushes_a_block_from_afar() {
        let bolt = |edge, abilities| {
            let (mut frame, id) = with_block(1500, edge);
            frame.player_abilities = abilities;
            throw_force(&mut frame);
            run(&mut frame, 51, 200);
            assert!(frame.bolts().is_empty() && frame.sounding().is_none());
            let forced = frame.marks().contains(&(super::Struck::Object(id), crate::engine::event_runtime::FORCED));
            (block_at(&frame, id)[1] - 1500, forced, frame.player_view().done & super::near::FORCE != 0)
        };
        let square = crate::engine::blocks::SQUARE;
        assert_eq!(bolt(5000, crate::engine::force::FORCE), (square, true, true));
        assert_eq!(bolt(5000, 0), (0, false, false), "without the ability he throws nothing");
        assert_eq!(bolt(1900, crate::engine::force::FORCE), (0, true, true), "no floor to go to");
    }

    #[test]
    fn the_bolt_of_a_monster_only_hurts_him() {
        use crate::engine::force::Bolt;
        // A block is between them, or not.
        for (from, hurts) in [([0, 3000, 150], false), ([0, -2000, 150], true)] {
            let (mut frame, block) = with_block(1500, 5000);
            let (health, at) = (frame.player_health.value(), frame.player_position().expect("player"));
            frame.bolts.push(Bolt::hostile(from, [at[0], at[1], at[2] + 150], 100, 1, Some(8)));
            run(&mut frame, 1, 150);
            assert_eq!(health - frame.player_health.value() >= 20000, hurts, "a unit of it");
            assert!(frame.bolts().is_empty() && frame.marks().is_empty(), "no script is told");
            // An arrow has a model, and is gone at once.
            let arrow = Bolt { thing: Some(super::Thing::Arrow), ..Bolt::hostile(from, [at[0], at[1], at[2] + 150], 100, 2, None) };
            frame.bolts.push(arrow);
            assert_eq!(frame.flying()[0].object.name, "force#2");
            assert_eq!(block_at(&frame, block)[1], 1500, "it does not push");
        }
    }

    #[test]
    fn a_bolt_meets_a_window_just_behind_the_level() {
        use crate::engine::force::Bolt;
        for (depth, marked) in [(2, true), (2000, false)] {
            for wait in 0..2 {
                let (mut frame, _) = with_block(-4000, 5000);
                let window = frame.live.spawn(frame.live.get(frame.player.expect("player")).expect("live").clone());
                frame.live.get_mut(window).expect("window").position = [0, 3000, 0];
                let corners = [[-900, -900, -depth], [900, -900, -depth], [0, 900, -depth]];
                let shape = vec![corners, [corners[0], corners[2], corners[1]]].into();
                frame.touches.insert(window, super::Touch { shape, ..Default::default() });
                let bolt = Bolt { foe: None, kind: None, ..Bolt::hostile([0, 2000, 900], [0, 3000, 0], 344, 1, None) };
                run(&mut frame, 1, wait);
                frame.bolts.push(bolt);
                run(&mut frame, 1 + wait, 30);
                let mark = (super::Struck::Object(window), crate::engine::event_runtime::FORCED);
                assert_eq!(frame.marks().contains(&mark), marked, "{depth} behind, after {wait}");
            }
        }
    }

    #[test]
    fn a_script_brings_back_what_broke() {
        use crate::engine::cast::{CastOrder, HIDDEN, Manner};
        let (mut frame, _) = with_block(1500, 5000);
        frame.queue_spawn("glass", [0, 0, 900]);
        frame.cast_spawn(5, 0, Manner::default());
        run(&mut frame, 1, 1);
        let first = frame.cast.who(5).expect("glass");
        frame.direct(5, CastOrder::Forgive);
        run(&mut frame, 2, 1);
        assert_eq!(frame.cast.who(5), Some(first), "it does nothing to one that is whole");
        frame.direct(5, CastOrder::End(5));
        run(&mut frame, 3, 1);
        frame.direct(5, CastOrder::Appear);
        run(&mut frame, 4, 1);
        assert_eq!(frame.cast.who(5), None, "broken is broken");
        for order in [CastOrder::Forgive, CastOrder::Appear, CastOrder::Appear, CastOrder::Draw(false)] {
            frame.direct(5, order);
        }
        assert_eq!(frame.spawn_queue.iter().filter_map(|spawn| spawn.role).map(|role| (role.0, role.1)).collect::<Vec<_>>(), [(5, HIDDEN)]);
        run(&mut frame, 5, 1);
        let again = frame.cast.who(5).expect("a new one");
        assert!(frame.cast.undrawn(again) && !frame.cast.lost().contains(&5));
    }

    #[test]
    fn what_he_throws_goes_where_he_looks() {
        let (mut frame, _) = with_block(1500, 5000);
        frame.player_abilities = crate::engine::force::FORCE;
        frame.set_player_moves(super::PlayerMoves { force: Some(toss_moves()), ..Default::default() });
        frame.player_facing = Some(1024);
        frame.follow_player(2250, 57);
        run(&mut frame, 1, 20);
        let feet = frame.player_position().expect("player");
        frame.queue_input(InputEvent::press(InputButton::Look));
        frame.queue_input(InputEvent::press(InputButton::Right));
        run(&mut frame, 21, 60);
        assert_eq!((frame.player_position(), frame.player_facing), (Some(feet), Some(1024)), "he stands still");
        frame.turn_look(2000, 2000);
        assert_eq!(frame.look().map(|look| (look.left, look.up)), Some((0x400, 0x200)), "only so far");
        frame.queue_input(InputEvent::press(InputButton::Throw));
        run(&mut frame, 81, 60);
        assert_eq!(frame.look().map(|look| look.left), Some(0x300), "and less with something to throw");
        frame.turn_look(-0x300, 0);
        run(&mut frame, 141, 60);
        let view = frame.follow_view().expect("a view");
        let [_, y, z] = [0, 1, 2].map(|axis| view.target[axis] - view.eye[axis]);
        assert!(y > 500.0 && (z - y).abs() < 20.0, "half way up: {view:?}");
        // Up and back it would be 460 away, but the floor comes first.
        assert!((view.eye[1] - feet[1] as f32 + 428.0).abs() < 5.0, "it stands behind his shoulder: {view:?}");
        frame.queue_input(InputEvent::release(InputButton::Throw));
        run(&mut frame, 201, 12);
        let from = frame.bolts()[0].at;
        run(&mut frame, 213, 10);
        let to = frame.bolts()[0].at;
        let [x, y, z] = [0, 1, 2].map(|axis| to[axis] - from[axis]);
        assert!(x.abs() < 5 && y > 1000 && (y - z).abs() < 5, "{from:?} {to:?}");
        run(&mut frame, 223, 60);
        frame.queue_input(InputEvent::release(InputButton::Look));
        run(&mut frame, 283, 60);
        assert!(frame.look().is_none() && frame.player_position() != Some(feet), "he walks again");
    }

    #[test]
    fn a_bolt_of_the_soul_reaver_strikes_as_it_does() {
        use crate::engine::monster_hurt::{STUNNED, THROWN};
        for (kind, sound) in [(reaver::MATERIAL, 0x0D), (reaver::FIRE, 0x1A2)] {
            let mut brain = crate::engine::monster_hurt::tests::wounded(0x42);
            std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).pelvis = 300;
            let (mut frame, vampire) = with_the_reaver(kind, brain);
            let mut moves = crate::engine::player_attack::tests::moves();
            // It leaves his hand as the clip begins.
            moves.shot = Some(crate::player_moves::TossMoves { release: 0, ..toss_moves() });
            frame.set_player_moves(moves);
            frame.live.get_mut(vampire).expect("live").position = [0, 2500, 0];
            frame.queue_input(InputEvent::press(InputButton::Throw));
            tick(&mut frame, 6);
            assert!(frame.player_toss.is_none(), "it takes the ability of the force");
            frame.queue_input(InputEvent::release(InputButton::Throw));
            tick(&mut frame, 7);
            frame.player_abilities |= crate::engine::force::FORCE;
            frame.player_facing = Some(1024);
            frame.queue_input(InputEvent::press(InputButton::Throw));
            (8..20).for_each(|index| tick(&mut frame, index));
            assert_eq!((clip_of(&frame), frame.force_in_hand()), (Some(10), None));
            frame.queue_input(InputEvent::release(InputButton::Throw));
            tick(&mut frame, 20);
            assert_eq!(frame.bolts().iter().map(|bolt| bolt.kind).collect::<Vec<_>>(), [Some(kind)]);
            frame.take_sound_cues();
            let mut index = 21;
            while frame.bolts()[0].over.is_none() && index < 60 {
                tick(&mut frame, index);
                index += 1;
            }
            assert_eq!((frame.player_hits(), frame.monsters[&vampire].state()), (1, THROWN));
            assert_eq!(frame.monsters[&vampire].bleeding().is_empty(), kind != reaver::FIRE);
            assert!(frame.take_sound_cues().iter().any(|cue| cue.sound == sound));
            let (mut stunned, mut farthest) = (false, 0);
            for index in index..index + 200 {
                tick(&mut frame, index);
                stunned |= frame.monsters[&vampire].state() == STUNNED;
                farthest = farthest.max(frame.live.get(vampire).expect("live").position[1]);
            }
            assert!(frame.bolts().is_empty() && farthest > 4000, "its end is over, and the vampire flew {farthest}");
            // The throw came before the stun began, so its health comes back in the air.
            assert!(!stunned && frame.monsters[&vampire].health() > 0);
        }
    }

    #[test]
    fn a_vampire_thrown_into_the_water_sinks_and_gets_up_when_it_is_gone() {
        use crate::engine::monster_hurt::DEAD;
        let (mut frame, torch, vampire) = with_torch(true, 1500);
        frame.player_held = None;
        frame.weapons.remove(&torch);
        // A pool 2000 deep, with its water 500 under the brink.
        frame.world.collision = floor_mesh(&[(0, -5000, 5000, -5000, 1000), (-2000, -5000, 5000, 1000, 9000)]);
        frame.world.level.water = Some(-500);
        let mut brain = crate::engine::monster_hurt::tests::wounded(0x42);
        let moves = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves"));
        moves.variants[0].vulns.water = 3;
        moves.pelvis = 300;
        frame.monsters.insert(vampire, brain);
        tick(&mut frame, 5);
        frame.throw_monster(vampire, 0x400, [crate::engine::grip::THROW_POWER, crate::engine::grip::THROW_LIFT]);
        let at = |frame: &FrameState| frame.live.get(vampire).expect("live").position;
        let mut index = 6;
        while !frame.monsters[&vampire].defeated() && index < 200 {
            tick(&mut frame, index);
            index += 1;
        }
        let drowns = at(&frame);
        assert!((-1000..-700).contains(&drowns[2]) && drowns[1] > 2000, "where its bone 1 is under: {drowns:?}");
        (index..index + 20).for_each(|index| tick(&mut frame, index));
        let sinks = at(&frame);
        assert!((sinks[1] - drowns[1]).abs() < 60 && (150..260).contains(&(drowns[2] - sinks[2])), "{drowns:?} {sinks:?}");
        (index + 20..index + 400).for_each(|index| tick(&mut frame, index));
        assert_eq!((at(&frame)[2], frame.monsters[&vampire].state()), (-2000, DEAD), "on the bottom");
        frame.world.level.water = None;
        (index + 400..index + 1000).for_each(|index| tick(&mut frame, index));
        assert!(!frame.monsters[&vampire].defeated(), "{}", frame.monsters[&vampire].state());
    }

    #[test]
    fn a_bolt_of_fire_meets_nothing_under_the_water() {
        for (kind, water, meets) in [(reaver::FIRE, 5000, false), (reaver::FIRE, -5000, true), (reaver::MATERIAL, 5000, true)] {
            let (mut frame, id) = with_block(1500, 5000);
            frame.set_player_moves(super::PlayerMoves { shot: Some(toss_moves()), ..Default::default() });
            frame.obey_scene(crate::engine::scenes::PlayerOrder::Ability(3));
            frame.player_abilities |= crate::engine::force::FORCE;
            frame.player_facing = Some(1024);
            run(&mut frame, 1, 4);
            frame.reaver.as_mut().expect("he has it").turn_into(kind);
            frame.queue_input(InputEvent::press(InputButton::Throw));
            run(&mut frame, 5, 30);
            assert!(frame.take_shocks().len() >= 10, "the pad shakes");
            frame.queue_input(InputEvent::release(InputButton::Throw));
            let mut index = 35;
            while frame.bolts().is_empty() && index < 60 {
                run(&mut frame, index, 1);
                index += 1;
            }
            frame.world.level.water = Some(water);
            run(&mut frame, index, 40);
            assert_eq!(frame.marks().contains(&(super::Struck::Object(id), crate::engine::event_runtime::STRUCK)), meets, "{kind} {water}");
        }
    }

    #[test]
    fn a_bolt_of_the_soul_reaver_counts_as_its_blow_too() {
        let (mut frame, id) = with_block(1500, 5000);
        frame.set_player_moves(super::PlayerMoves { shot: Some(toss_moves()), ..Default::default() });
        frame.obey_scene(crate::engine::scenes::PlayerOrder::Ability(3));
        frame.player_abilities |= crate::engine::force::FORCE;
        frame.player_facing = Some(1024);
        run(&mut frame, 1, 4);
        frame.queue_input(InputEvent::press(InputButton::Throw));
        run(&mut frame, 5, 30);
        frame.queue_input(InputEvent::release(InputButton::Throw));
        run(&mut frame, 35, 200);
        for mark in [crate::engine::event_runtime::FORCED, crate::engine::event_runtime::STRUCK] {
            assert!(frame.marks().contains(&(super::Struck::Object(id), mark)));
        }
        assert_eq!(block_at(&frame, id)[1] - 1500, crate::engine::blocks::SQUARE);
    }

    #[test]
    fn a_force_bolt_hurts_a_monster_and_is_gone() {
        let (mut frame, id) = with_block(4000, 5000);
        frame.player_abilities = crate::engine::force::FORCE;
        let mut object = frame.live.get(id).expect("block").clone();
        (object.name, object.position, object.class) = ("skinner".to_string(), [0, 2000, 0], crate::engine::class::RenderClass::Monster);
        let vampire = frame.live.spawn(object);
        let mut brain = crate::engine::monster_hurt::tests::wounded(0x42);
        std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).pelvis = 300;
        frame.monsters.insert(vampire, brain);
        let health = frame.monsters[&vampire].health();
        throw_force(&mut frame);
        assert!(frame.monsters[&vampire].health() < health && frame.bolts().iter().all(|bolt| bolt.over.is_some()));
        // It flies away from him, as one that he throws.
        assert!(frame.monsters[&vampire].flying());
        run(&mut frame, 51, 22);
        assert!(frame.bolts().is_empty() && frame.live.get(vampire).expect("vampire").position[1] > 2600);
    }

    #[test]
    fn a_thrown_staff_stays_in_a_stunned_monster() {
        use crate::engine::monster_hurt::{DEAD, STUNNED};
        let (mut frame, staff, vampire) = throw_at(&[(0, -5000, 5000, -5000, 5000)], |brain| {
            let combat = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).variants[0].combat.as_mut().expect("combat");
            combat.stun_ms = 9000;
            brain.switch(STUNNED);
        });
        let mut index = 31;
        while frame.skewers.is_empty() && index < 100 {
            tick(&mut frame, index);
            index += 1;
        }
        let at = frame.live.get(vampire).unwrap().position;
        for index in index..index + 60 {
            tick(&mut frame, index);
        }
        assert!(frame.missiles.is_empty() && frame.player_held.is_none());
        assert_eq!(frame.hanging_weapons(), [(staff, vampire, 3, [0; 3])]);
        assert_eq!((frame.monsters[&vampire].state(), frame.souls.len()), (DEAD, 1));
        assert_eq!(frame.live.get(vampire).unwrap().position, at, "it is not pushed");
        assert_eq!(clip_of(&frame), None, "he is free again");
    }

    #[test]
    fn a_thrown_staff_only_hurts_a_monster_that_fights() {
        let (mut frame, staff, vampire) = throw_at(&[(0, -5000, 5000, -5000, 5000)], |brain| {
            let combat = std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).variants[0].combat.as_mut().expect("combat");
            combat.health = 0x7000;
            brain.take_blow([0, 2000, 0], crate::engine::monster_hurt::Blow { from: [0; 3], damage: 0x100, push_distance: 0, push_frames: 0, fire: false });
        });
        for index in 31..200 {
            tick(&mut frame, index);
            if frame.player_hits > 0 {
                break;
            }
        }
        assert!(frame.monsters[&vampire].health() <= 0x5000, "{:x}", frame.monsters[&vampire].health());
        for index in 200..300 {
            tick(&mut frame, index);
        }
        assert!(frame.missiles.is_empty() && frame.hanging_weapons().is_empty());
        let wounds: Vec<_> = frame.take_wounds().iter().map(|wound| (wound.by, wound.bone, wound.flow)).collect();
        assert_eq!(wounds, [(staff, 1, Flow::Drops(WEAPON_DROPS))]);
        use crate::sfx::Happening;
        assert_eq!(frame.take_happenings(), [(staff, Happening::Thrown), (staff, Happening::Hit), (staff, Happening::Hit)], "the vampire, then the floor");
        assert_eq!(frame.live.get(staff).unwrap().position[2], 0, "it lies on the floor");
    }

    #[test]
    fn a_thrown_urn_breaks_on_what_it_hits() {
        let (mut frame, urn, vampire) = throw_at(&[(0, -5000, 5000, -5000, 5000)], |brain| {
            std::sync::Arc::make_mut(brain.setup.moves.as_mut().expect("moves")).variants[0].combat.as_mut().expect("combat").health = 0x7000;
        });
        let weapon = frame.weapons.get_mut(&urn).expect("urn");
        (weapon.class, weapon.splinters) = (3, Some(crate::engine::shatter::tests::URN));
        let mut index = 31;
        while frame.wrecks().is_empty() && index < 200 {
            tick(&mut frame, index);
            index += 1;
        }
        assert!(frame.monsters[&vampire].health() < 0x7000, "it still hurts");
        assert_eq!(frame.wrecks().iter().map(|wreck| wreck.id).collect::<Vec<_>>(), [urn]);
        assert!(frame.live.get(urn).is_err() && frame.missiles.is_empty(), "nothing is left to pick up");
        for index in index..index + 80 {
            tick(&mut frame, index);
        }
        assert!(frame.wrecks().is_empty(), "its pieces last 40 frames");
    }

    #[test]
    fn a_weapon_that_hits_a_wall_falls_on_this_side_of_it() {
        let (mut frame, thing, _) = throw_at(&[(0, -5000, 5000, -5000, 5000)], |brain| brain.setup.spectral = true);
        // The floor ends at the wall. Its sphere comes behind the rest of it.
        let vertices = [[-5000, -5000, 0], [5000, -5000, 0], [5000, 3000, 0], [-5000, 3000, 0], [5000, 3000, 5000], [-5000, 3000, 5000]];
        frame.world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [3, 2, 4], [3, 4, 5]]);
        let weapon = frame.weapons.get_mut(&thing).expect("weapon");
        weapon.kind = 1;
        (weapon.edges[0].centre, weapon.edges[0].radius) = ([0, -150, 0], 20);
        frame.live.get_mut(thing).expect("live").rotation = [0; 3];
        run(&mut frame, 31, 200);
        let at = frame.live.get(thing).expect("live").position;
        assert!(frame.missiles.is_empty() && at[2] == 0 && (2500..3000).contains(&at[1]), "{at:?}");
    }

    #[test]
    fn a_weapon_that_falls_by_a_leaning_wall_slides_down_to_its_foot() {
        let (mut frame, thing, _) = throw_at(&[(0, -5000, 5000, -5000, 5000)], |brain| brain.setup.spectral = true);
        // The floor ends at the foot of the wall, which leans away from him.
        let vertices = [[-5000, -5000, 0], [5000, -5000, 0], [5000, 2000, 0], [-5000, 2000, 0], [5000, 2400, 2000], [-5000, 2400, 2000]];
        frame.world.collision = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [3, 2, 4], [3, 4, 5]]);
        // It has left his hand by then.
        run(&mut frame, 31, 60);
        frame.live.get_mut(thing).expect("live").position = [0, 2200, 1500];
        frame.missiles.insert(thing, crate::engine::weapons::Missile::dropped());
        run(&mut frame, 91, 200);
        let at = frame.live.get(thing).expect("live").position;
        assert!(frame.missiles.is_empty() && at[2] == 0 && (1900..=2000).contains(&at[1]), "{at:?}");
    }

    #[test]
    fn a_throw_that_meets_nothing_is_gone() {
        // The monster is behind him: he throws level, and nothing is there.
        let (mut frame, staff, _) = throw_at(&[(0, -5000, 5000, -5000, 5000)], |brain| brain.setup.spectral = true);
        for index in 31..400 {
            tick(&mut frame, index);
        }
        assert!(frame.missiles.is_empty());
        assert!(frame.live.get(staff).is_err(), "five seconds in the air and it is gone");
    }

    #[test]
    fn a_monster_is_within_reach_only_while_it_stands_near() {
        let frame = fight(7000, false, 1);
        assert!(frame.monster_within(0x1E00));
        assert!(!frame.monster_within(6000));
        let frame = fight(8000, false, 1);
        assert!(!frame.monster_within(0x1E00));
        let mut frame = fight(300, false, 1);
        for brain in frame.monsters.values_mut() {
            brain.switch(crate::engine::monster_hurt::DEAD);
        }
        assert!(!frame.monster_within(0x1E00), "the dead do not count");
    }

    #[test]
    fn his_hand_hurts_the_monster_it_touches() {
        let hurt = |frame: &FrameState| frame.monsters().next().map(|(_, brain)| (brain.state(), brain.health()));
        let mut frame = fight(300, false, 6);
        assert_eq!(frame.player_hits(), 1, "his hand is 200 ahead");
        let cues = frame.take_sound_cues();
        assert_eq!(cues.iter().map(|cue| (cue.sound, cue.pitch, cue.volume)).collect::<Vec<_>>(), [(0x15, 650, 80)]);
        assert!(frame.take_sound_cues().is_empty(), "taken once");
        assert!(fight(380, false, 14).take_sound_cues().is_empty(), "a miss is silent");
        let wounds = frame.take_wounds();
        let on = frame.monsters().next().map(|(id, _)| *id);
        let wound = Wound { by: frame.player.unwrap(), bone: 31, still: false, flow: Flow::Drops(HAND_DROPS), blood: Blood::Red, on, burns: false };
        assert_eq!(wounds, [wound], "the attack names one hand");
        assert!(frame.take_wounds().is_empty() && fight(380, false, 14).take_wounds().is_empty());
        // It has been healing 25 per tick since.
        assert!(matches!(hurt(&frame), Some((8, 0x1000..0x1100))), "{:?}", hurt(&frame));
        assert_eq!(fight(300, false, 14).player_hits(), 1, "one blow per attack");
        assert_eq!(fight(380, false, 14).player_hits(), 0, "two radii of 47 and 100 do not reach");
        assert_eq!(fight(300, true, 14).player_hits(), 0, "the other plane");
    }

    #[test]
    fn he_runs_on_while_his_torso_attacks() {
        let (shown, attacking) = attack_run(Some(InputButton::Forward), 6, 40);
        assert_eq!(shown, vec![None, Some(139), Some(223)]);
        assert!(attacking.player_clip().is_some_and(|clip| clip.torso));
        let (_, running) = attack_run(Some(InputButton::Forward), 1000, 40);
        assert_eq!(attacking.player_position(), running.player_position());
    }

    #[test]
    fn a_jump_waits_for_the_hands() {
        let mut frame = attack_run(None, 1000, 8).1;
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, 8);
        assert_eq!(clip_of(&frame), Some(132), "the press is kept");
        for index in 9..20 {
            tick(&mut frame, index);
        }
        assert_eq!(clip_of(&frame), Some(26), "the running jump");
    }

    pub(crate) fn clip_of(frame: &FrameState) -> Option<usize> {
        frame.player_clip().map(|clip| clip.clip)
    }

    #[test]
    fn the_jump_states_name_their_clips_from_crouch_to_landing() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        assert_eq!(clip_of(&frame), None, "grounded idle uses the motion map");
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, 1);
        assert_eq!(frame.player_clip(), Some(super::PlayerClip::once(34, 2)), "standing crouch");
        for index in 2..=17 {
            tick(&mut frame, index);
        }
        assert_eq!(frame.player_clip(), Some(super::PlayerClip::once(35, 0)), "take-off");
        let mut seen_fall = false;
        for index in 18..200 {
            tick(&mut frame, index);
            if frame.player_grounded() {
                break;
            }
            if frame.player_vertical_velocity() < -32 {
                assert_eq!(frame.player_clip(), Some(super::PlayerClip::once(36, 4)));
                seen_fall = true;
            }
        }
        assert!(seen_fall, "the fall state's clip plays below -32");
        assert_eq!(clip_of(&frame), None, "landing hands back to the motion map");
    }

    #[test]
    fn running_and_high_jumps_use_their_own_clips() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 1);
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, 2);
        assert_eq!(frame.player_clip(), Some(super::PlayerClip::once(26, 0)), "running crouch");
        for index in 3..=6 {
            tick(&mut frame, index);
        }
        assert_eq!(clip_of(&frame), Some(27), "running take-off");

        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, 1);
        assert_eq!(frame.player_clip(), Some(super::PlayerClip::once(38, 1)), "crouch-state crouch");
        for index in 2..=13 {
            tick(&mut frame, index);
        }
        assert_eq!(clip_of(&frame), Some(39), "high take-off");
    }

    #[test]
    fn the_glide_opens_then_loops_and_leans_while_steering() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        assert!(frame.place_player([0, 0, 20_000]), "the player is bound");
        tick(&mut frame, 0);
        // He is falling already: just off an edge the button is a jump.
        frame.player_vertical_velocity = -40;
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, 1);
        assert_eq!(frame.player_clip(), Some(super::PlayerClip::once(16, 5)), "the glide opens");
        let open = u64::from(crate::engine::player_physics::GLIDE_OPEN_TICKS);
        for index in 2..=open + 1 {
            tick(&mut frame, index);
        }
        assert_eq!(clip_of(&frame), Some(18), "then the glide loop");
        assert!(frame.player_clip().is_some_and(|clip| clip.looping));
        frame.queue_input(InputEvent::press(InputButton::Right));
        tick(&mut frame, open + 2);
        assert_eq!(clip_of(&frame), Some(44), "turning clockwise leans with clip 44");
        frame.queue_input(InputEvent::release(InputButton::Jump));
        let facing = frame.player_facing;
        tick(&mut frame, open + 3);
        assert_eq!(clip_of(&frame), Some(36), "the release falls");
        tick(&mut frame, open + 4);
        assert_eq!(frame.player_facing, facing.map(|facing| (facing - 48) & 0xfff), "and he turns on");
    }

    #[test]
    fn a_glide_just_begun_goes_on_without_the_button_and_the_sneak_button_slows_it() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        assert!(frame.place_player([0, 0, 20_000]), "the player is bound");
        tick(&mut frame, 0);
        // He is falling already: just off an edge the button is a jump.
        frame.player_vertical_velocity = -40;
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, 1);
        frame.queue_input(InputEvent::release(InputButton::Jump));
        let ends = (2..80).find(|&index| {
            tick(&mut frame, index);
            clip_of(&frame) == Some(36)
        });
        assert_eq!(ends, Some(38), "5 frames of blend and 13 of the clip");

        frame.queue_input(InputEvent::press(InputButton::Jump));
        frame.queue_input(InputEvent::press(InputButton::Sneak));
        run(&mut frame, 80, 60);
        assert_eq!(clip_of(&frame), Some(16), "it opens first");
        run(&mut frame, 140, 20);
        let from = frame.player_position().expect("player");
        assert_eq!(clip_of(&frame), Some(17));
        run(&mut frame, 160, 10);
        let to = frame.player_position().expect("player");
        assert_eq!([to[1] - from[1], to[2] - from[2]], [120, -120], "24 a frame ahead, and down as ever");
        frame.queue_input(InputEvent::release(InputButton::Sneak));
        tick(&mut frame, 170);
        assert_eq!(clip_of(&frame), Some(18));
    }

    #[test]
    fn a_tap_of_the_button_is_a_shorter_standing_jump() {
        let top = |held: u64| {
            let mut frame = FrameState::new(world_with_floor(0, 0));
            tick(&mut frame, 0);
            frame.queue_input(InputEvent::press(InputButton::Jump));
            (1..60).map(|index| {
                if index == held {
                    frame.queue_input(InputEvent::release(InputButton::Jump));
                }
                tick(&mut frame, index);
                frame.player_position().map_or(0, |at| at[2])
            }).max().unwrap_or(0)
        };
        let (short, long) = (top(5), top(30));
        assert!((long * 4 / 9 - short).abs() < 40, "two thirds of the speed: {short} {long}");
    }

    use crate::engine::realm::Plane;

    fn portal_world(unit: &str, portal: [i16; 3]) -> World {
        let report = ObjectReport {
            room_offset: 0,
            count: 2,
            array_offset: 0,
            unit_id: None,
            objects: vec![record("raziel", [0, 0, 0]), record("portal", portal)],
        };
        let mut world = World::from_report(unit.to_string(), 1, &report);
        world.collision = floor_mesh(&[(0, -5000, 5000, -5000, 5000)]);
        world
    }

    #[test]
    fn placed_monsters_get_a_brain_and_their_first_state() {
        use crate::engine::monster::{MonsterSetup, NO_STATE};
        use crate::monster_data::{MonsterAttributes, tests::synthetic_monster};
        let attributes = MonsterAttributes::parse(&synthetic_monster(0, &[(640, 240, 2, 11, false)]))
            .expect("monster record");
        let setup = |flags: u32| MonsterSetup { model_flags: flags, ..MonsterSetup::new(&attributes, &[]).unwrap() };
        let mut frame = FrameState::new(world_with_floor(0, 0));
        frame.queue_spawn_monster("ronin", None, [0, 0, 30], [0; 3], None, Some(setup(0x202)));
        frame.queue_spawn_monster("ronin", None, [0, 0, 3000], [0; 3], None, Some(setup(0x202)));
        frame.queue_spawn_monster("soul", None, [0, 0, 3000], [0; 3], None, Some(setup(0x4)));
        frame.queue_spawn_placed("marker", None, [0, 0, 0], [0; 3], None);
        tick(&mut frame, 0);
        let states: Vec<(i32, i32)> = frame.monsters().map(|(_, brain)| (brain.state(), brain.previous())).collect();
        assert_eq!(states, vec![(2, NO_STATE), (4, NO_STATE), (2, NO_STATE)], "ground, air, soul kind");
    }

    #[test]
    fn a_monster_placed_in_the_air_falls_when_its_plane_is_up() {
        use crate::engine::monster::MonsterSetup;
        use crate::monster_data::{MonsterAttributes, tests::synthetic_monster};
        let mut frame = FrameState::new(world_with_floor(0, 0));
        for spectral in [false, true] {
            let attributes = MonsterAttributes::parse(&synthetic_monster(0, &[(640, 240, 2, 11, spectral)])).expect("monster record");
            let setup = MonsterSetup::new(&attributes, &[]).expect("setup");
            frame.queue_spawn_monster("ronin", None, [0, 50, 900], [0; 3], None, Some(setup));
        }
        let run = |frame: &mut FrameState, ticks: std::ops::Range<u64>| {
            for index in ticks {
                tick(frame, index);
            }
            let ids: Vec<LiveId> = frame.monsters().map(|(id, _)| *id).collect();
            ids.iter().map(|id| (frame.live.get(*id).expect("live").position[2], frame.monsters[id].falls())).collect::<Vec<_>>()
        };
        assert_eq!(run(&mut frame, 0..90), [(0, false), (900, true)], "the spectral one waits");
        frame.queue_input(InputEvent::press(InputButton::Shift));
        assert_eq!(run(&mut frame, 90..400), [(0, false), (0, false)]);
    }

    #[test]
    fn a_body_placed_dead_in_the_air_falls_and_stays_dead() {
        use crate::engine::monster::MonsterSetup;
        use crate::monster_data::{MonsterAttributes, tests::synthetic_monster};
        let mut frame = FrameState::new(world_with_floor(0, 0));
        let attributes = MonsterAttributes::parse(&synthetic_monster(0, &[(640, 240, 2, 11, false)])).expect("monster record");
        let dead = crate::level::InstanceParam { command: 1, args: vec![13] };
        let setup = MonsterSetup::new(&attributes, &[dead]);
        frame.queue_spawn_monster("ronin", None, [0, 50, 900], [0; 3], None, setup);
        tick(&mut frame, 0);
        let body = *frame.monsters().next().expect("the body").0;
        frame.queue_spawn_placed("staff", None, [0, 50, 920], [0; 3], None);
        tick(&mut frame, 1);
        let staff = frame.live.iter().map(|(id, _)| id).find(|id| *id != body && Some(*id) != frame.player).expect("the staff");
        frame.skewers.insert(staff, body);
        let above = frame.live.get(staff).expect("live").position[2] - frame.live.get(body).expect("live").position[2];
        (2..120).for_each(|index| tick(&mut frame, index));
        assert_eq!(frame.live.get(staff).expect("live").position[2], above, "the staff goes with it");
        let (id, brain) = frame.monsters().next().expect("the body");
        assert_eq!((frame.live.get(*id).expect("live").position[2], brain.limp(), brain.note().lost), (0, true, 0));
    }

    #[test]
    fn only_monsters_of_the_players_plane_notice_the_player() {
        use crate::engine::monster::MonsterSetup;
        use crate::monster_data::{MonsterAttributes, tests::synthetic_monster};
        let model = |spectral| {
            MonsterAttributes::parse(&synthetic_monster(0, &[(640, 240, 2, 11, spectral)])).unwrap()
        };
        let mut frame = FrameState::new(world_with_floor(0, 0));
        for spectral in [false, true] {
            let setup = MonsterSetup::new(&model(spectral), &[]).unwrap();
            // Facing -y, with the player straight ahead.
            frame.queue_spawn_monster("ronin", None, [0, 50, 0], [0; 3], None, Some(setup));
        }
        for index in 0..6 {
            tick(&mut frame, index);
        }
        let states: Vec<(i32, bool)> =
            frame.monsters().map(|(_, brain)| (brain.state(), brain.sensed().is_some())).collect();
        assert_eq!(states, vec![(24, true), (2, false)], "material player, material then spectral monster");
    }

    #[test]
    fn spectral_death_respawns_at_half_health_in_a_spectral_world() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        frame.queue_input(InputEvent::press(InputButton::Shift));
        tick(&mut frame, 1);
        assert!(frame.hit_player(0x5000));
        assert_eq!(frame.player_health(), 0);
        let mut index = 2;
        while frame.player_clip() != Some(super::PlayerClip::once(214, 3)) {
            tick(&mut frame, index);
            index += 1;
            assert!(index < 200, "the dying state must start");
        }
        assert_eq!(frame.player_health(), 0x20D);
        while frame.player_health() != 50_000 {
            tick(&mut frame, index);
            index += 1;
            assert!(index < 400, "death must follow");
        }
        assert_eq!(frame.player_clip(), None, "the dying clip ends with death");
        assert_eq!(frame.realm().settled(), Some(Plane::Spectral));
    }

    #[test]
    fn the_pad_feels_the_blows_the_shift_and_the_scripts() {
        use crate::engine::rumble::{self, Shock};
        use crate::engine::scenes::PlayerOrder;
        let mut frame = FrameState::new(world_with_floor(0, 0));
        assert!(frame.hit_player(0x1000) && !frame.hit_player(0x1000));
        assert_eq!(frame.take_shocks(), [Shock::HURT], "the second one does not land");
        tick(&mut frame, 0);
        assert!(frame.take_shocks().is_empty());
        frame.queue_input(InputEvent::press(InputButton::Shift));
        (1..5).for_each(|index| tick(&mut frame, index));
        let shocks = frame.take_shocks();
        assert!(shocks.len() >= 3 && shocks.iter().all(|shock| *shock == Shock::SHIFT));
        frame.obey_scene(PlayerOrder::Rumble([1, 5, 100, 20]));
        assert_eq!(frame.take_shocks(), [Shock::light(1, 5 * rumble::FRAME), Shock::heavy(100, 20 * rumble::FRAME)]);
        frame.obey_scene(PlayerOrder::Shake(30, 5));
        frame.obey_scene(PlayerOrder::Shake(10, 50));
        assert_eq!(frame.take_shocks(), [Shock::quake(30, 5), Shock::quake(30, 50)], "the longer time stays");
    }

    #[test]
    fn underworld_units_start_spectral_and_never_return() {
        let mut frame = FrameState::new(portal_world("under9", [0, 100, 0]));
        frame.queue_spawn_placed("portal", None, [0, 100, 0], [0; 3], None);
        assert_eq!(frame.realm().player_plane(), Plane::Spectral);
        assert_eq!(frame.realm().settled(), Some(Plane::Spectral));
        assert_eq!(frame.player_health(), 100, "health is frozen there");
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Shift));
        tick(&mut frame, 1);
        assert_eq!(frame.realm().player_plane(), Plane::Spectral, "even at a portal");
    }

    #[test]
    fn the_portal_returns_to_material_only_from_a_spectral_world() {
        let mut frame = FrameState::new(portal_world("test", [0, 100, 0]));
        frame.queue_spawn_placed("portal", None, [0, 100, 0], [0; 3], None);
        // Shift on the first tick, before any drain: spectral health is full.
        frame.queue_input(InputEvent::press(InputButton::Shift));
        tick(&mut frame, 1);
        assert_eq!(frame.player_health(), 100_000);
        frame.queue_input(InputEvent::release(InputButton::Shift));
        tick(&mut frame, 2);
        assert_eq!(frame.realm().player_plane(), Plane::Spectral);
        assert_eq!(frame.realm().morph_type(), 0, "the world morph is still running");
        frame.queue_input(InputEvent::press(InputButton::Shift));
        tick(&mut frame, 3);
        assert_eq!(
            frame.realm().player_plane(),
            Plane::Spectral,
            "the portal needs morph_type != 0, set when the morph to spectral ends"
        );
        frame.queue_input(InputEvent::release(InputButton::Shift));
        for index in 4..110 {
            tick(&mut frame, index);
        }
        assert_eq!(frame.realm().settled(), Some(Plane::Spectral));
        assert_eq!(frame.hint().map(|hint| hint.number), Some(12), "the game says that he can shift here");
        frame.queue_input(InputEvent::press(InputButton::Shift));
        tick(&mut frame, 110);
        assert_ne!(frame.player_view().done & super::near::PORTAL, 0);
        assert_eq!(frame.realm().player_plane(), Plane::Material, "now the portal works");
    }

    #[test]
    fn crouching_holds_raziel_until_release_or_the_stick() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        tick(&mut frame, 1);
        assert_eq!(clip_of(&frame), Some(4), "the crouch hold loops clip 4");
        tick(&mut frame, 2);
        assert_eq!(clip_of(&frame), Some(4));
        frame.queue_input(InputEvent::release(InputButton::Crouch));
        tick(&mut frame, 3);
        assert_eq!(clip_of(&frame), None, "the release stands up to idle");

        frame.queue_input(InputEvent::press(InputButton::Crouch));
        tick(&mut frame, 4);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 5);
        assert_eq!(clip_of(&frame), None, "the stick stands up");
        assert_eq!(frame.player_position(), Some([0, 0, 0]), "and walks from the next tick");
        tick(&mut frame, 6);
        assert_eq!(frame.player_position(), Some([0, PLAYER_SPEED_UNITS_PER_TICK, 0]));
    }

    #[test]
    fn a_crouch_press_while_walking_does_not_crouch() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 1);
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        tick(&mut frame, 2);
        assert_eq!(clip_of(&frame), None, "the move state ignores the crouch press");
        assert_eq!(
            frame.player_position(),
            Some([0, 2 * PLAYER_SPEED_UNITS_PER_TICK, 0]),
            "Raziel keeps walking"
        );
    }

    #[test]
    fn crouch_held_with_jump_is_the_higher_high_jump() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        frame.queue_input(InputEvent::press(InputButton::Jump));
        let mut peak = 0;
        for index in 1..200 {
            tick(&mut frame, index);
            let y = frame.player_position().expect("the player is bound")[2];
            if index <= u64::from(crate::engine::player_physics::HIGH_TAKEOFF_TICKS) {
                assert_eq!(y, 0, "the crouch-state crouch lasts 12 ticks");
                continue;
            }
            peak = peak.max(y);
            if frame.player_grounded() {
                break;
            }
        }
        assert!(frame.player_grounded(), "the high jump lands");
        assert_eq!(peak, 1176, "the original high jump peaks at 1176 units");
        assert_eq!(frame.player_position().expect("bound")[1], 0, "no forward speed");
    }

    #[test]
    fn the_high_jump_steers_at_21_per_frame() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Crouch));
        frame.queue_input(InputEvent::press(InputButton::Jump));
        for index in 1..=12 {
            tick(&mut frame, index);
        }
        frame.queue_input(InputEvent::press(InputButton::Right));
        tick(&mut frame, 13);
        let before = frame.player_position().expect("bound");
        tick(&mut frame, 14);
        let after = frame.player_position().expect("bound");
        assert_eq!(after[0] - before[0], 10, "21 per frame is 10 per tick");
    }

    #[test]
    fn a_standing_jump_goes_to_the_stick_and_his_body_faces_where_he_took_off() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.player_facing = Some(1024);
        frame.queue_input(InputEvent::press(InputButton::Jump));
        (1..=super::JumpKind::Standing.takeoff_ticks() as u64 + 1).for_each(|index| tick(&mut frame, index));
        frame.queue_input(InputEvent::press(InputButton::Right));
        (20..40).for_each(|index| tick(&mut frame, index));
        let at = frame.player_position().expect("bound");
        assert!(at[0] > 300 && at[1] == 0 && !frame.player_grounded(), "{at:?}");
        assert_eq!((frame.flies_to(), frame.player_yaw_binary()), (0, Some(1024.0)));
        frame.queue_input(InputEvent::release(InputButton::Right));
        (40..200).for_each(|index| tick(&mut frame, index));
        assert!(frame.player_grounded());
        assert_eq!((frame.player_facing, frame.player_yaw_binary()), (Some(1024), Some(1024.0)));
    }

    #[test]
    fn a_running_jump_turns_to_the_stick_in_the_air() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 1);
        frame.queue_input(InputEvent::press(InputButton::Jump));
        (2..10).for_each(|index| tick(&mut frame, index));
        let (at, facing) = (frame.player_position().expect("bound"), frame.player_facing);
        assert_eq!((at[0], facing), (0, Some(1024)), "straight on");
        frame.queue_input(InputEvent::release(InputButton::Forward));
        frame.queue_input(InputEvent::press(InputButton::Right));
        tick(&mut frame, 10);
        assert_eq!(frame.player_facing, Some(1024 - 56), "as fast as on the ground");
        // He goes on turning to where the stick was.
        frame.queue_input(InputEvent::release(InputButton::Right));
        (11..32).for_each(|index| tick(&mut frame, index));
        assert!(!frame.player_grounded() && frame.player_position().is_some_and(|now| now[0] > 300));
        assert_eq!((frame.player_facing, frame.player_yaw_binary()), (Some(0), Some(0.0)));
    }

    #[test]
    fn holding_jump_while_falling_glides_and_releasing_falls_again() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        assert!(frame.place_player([0, 0, 3000]), "the player is bound");
        tick(&mut frame, 0);
        assert!(!frame.player_grounded(), "the player starts falling");
        // He is falling already: just off an edge the button is a jump.
        frame.player_vertical_velocity = -40;

        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, 1);
        let start = frame.player_position().expect("the player is bound");
        for index in 2..12 {
            tick(&mut frame, index);
        }
        let glided = frame.player_position().expect("the player is bound");
        assert_eq!(frame.player_vertical_velocity(), -24, "no gravity while gliding");
        assert_eq!(glided[2] - start[2], -120, "a constant 12 units down per tick");
        assert_eq!(glided[1] - start[1], 260, "52 per frame along the facing");

        // The opening clip is past the part that keeps him gliding.
        run(&mut frame, 12, 28);
        frame.queue_input(InputEvent::release(InputButton::Jump));
        tick(&mut frame, 40);
        tick(&mut frame, 41);
        assert_eq!(
            frame.player_vertical_velocity(),
            -16,
            "the release zeroes the descent and gravity is back (-8 per tick)"
        );
        let fell = frame.player_position().expect("the player is bound");
        tick(&mut frame, 42);
        assert_eq!(
            frame.player_position().expect("the player is bound")[1],
            fell[1],
            "the fall after a glide has no forward speed"
        );
    }

    #[test]
    fn a_fixed_object_stops_him_and_holds_him_until_it_is_away() {
        // A square 300 up, and a wall on its near side.
        let top = [[[-200, 200, 300], [200, 200, 300], [200, 600, 300]], [[-200, 200, 300], [200, 600, 300], [-200, 600, 300]]];
        let side = [[[-200, 200, 0], [200, 200, 0], [200, 200, 300]], [[-200, 200, 0], [200, 200, 300], [-200, 200, 300]]];
        let shape: crate::engine::movers::Shape = top.into_iter().chain(side).collect();
        let run = |start: [i32; 3], name: &str, flags, input| {
            let mut frame = FrameState::new(world_with_floor(0, 0));
            assert!(frame.place_player(start), "the player is bound");
            frame.queue_spawn(name, [0; 3]);
            frame.furnish_touch(super::Touch { shape: shape.clone(), ..Default::default() });
            frame.cast_spawn(0, flags, super::Manner::default());
            tick(&mut frame, 0);
            frame.queue_input(InputEvent::press(input));
            for index in 1..90 {
                tick(&mut frame, index);
            }
            frame.player_position().expect("the player is bound")
        };
        assert_eq!(run([0, 400, 500], "bellow", 0, InputButton::Shift)[2], 300, "on it");
        assert_eq!(run([0, 400, 500], "bellow", crate::engine::cast::HIDDEN, InputButton::Shift)[2], 0, "it is hidden");
        assert_eq!(run([0, 400, 500], "sudoor", 0, InputButton::Shift)[2], 0, "a door has its own way");
    }

    #[test]
    fn rising_air_carries_a_glide_unless_it_is_hidden() {
        for (flags, rises) in [(0, true), (crate::engine::cast::HIDDEN, false)] {
            let mut frame = FrameState::new(world_with_floor(0, 0));
            assert!(frame.place_player([0, 0, 700]), "the player is bound");
            frame.queue_spawn("updraft", [0, 0, 100]);
            frame.furnish_updraft(Some(crate::engine::updraft::tests::column()));
            frame.cast_spawn(0, flags, super::Manner::default());
            tick(&mut frame, 0);
            frame.player_vertical_velocity = -40;
            frame.queue_input(InputEvent::press(InputButton::Jump));
            for index in 1..60 {
                tick(&mut frame, index);
            }
            let at = frame.player_position().expect("the player is bound");
            assert_eq!(at[2] > 700, rises, "{at:?}");
        }
    }

    #[test]
    fn a_jump_press_on_the_way_up_glides_once_falling() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Jump));
        let mut index = 1;
        while frame.player_vertical_velocity() <= 0 {
            tick(&mut frame, index);
            index += 1;
        }
        // Rising: a second press is held until the fall state.
        frame.queue_input(InputEvent::release(InputButton::Jump));
        tick(&mut frame, index);
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, index + 1);
        assert!(frame.player_vertical_velocity() > 0, "still rising, no glide yet");
        let mut glided = false;
        for next in index + 2..index + 200 {
            tick(&mut frame, next);
            if frame.player_vertical_velocity() == -24 {
                glided = true;
                break;
            }
            assert!(!frame.player_grounded(), "the glide must start before landing");
        }
        assert!(glided, "the held press glides once the jump falls below -32");
    }

    #[test]
    fn a_jump_under_a_low_ceiling_stops_there_and_falls_back() {
        let report = ObjectReport {
            room_offset: 0,
            count: 1,
            array_offset: 0,
            unit_id: None,
            objects: vec![record("raziel", [0, 0, 0])],
        };
        let mut world = World::from_report("test".to_string(), 1, &report);
        world.collision = floor_and_ceiling_mesh(0, 60);
        let mut frame = FrameState::new(world);
        tick(&mut frame, 0);
        assert!(frame.player_grounded());

        let clearance = 60 - super::Body::default().to;
        frame.queue_input(InputEvent::press(InputButton::Jump));
        let mut peak = 0;
        let mut landed = false;
        for index in 1..200 {
            tick(&mut frame, index);
            let y = frame.player_position().expect("the player is bound")[2];
            assert!(y <= clearance, "the head must stop at the ceiling: tick {index}");
            peak = peak.max(y);
            if peak > 0 && frame.player_grounded() {
                landed = true;
                assert_eq!(y, 0);
                break;
            }
        }
        assert_eq!(peak, clearance, "the jump stops at the ceiling clearance");
        assert!(landed, "the player must fall back to the floor");
    }

    #[test]
    fn a_jump_while_airborne_does_nothing() {
        let mut frame = FrameState::new(world_with_floor(0, 500));
        tick(&mut frame, 0);
        assert!(!frame.player_grounded(), "the spawn is airborne");

        let before = frame.player_position().expect("the player is bound")[2];
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, 1);
        assert!(
            frame.player_vertical_velocity() <= 0,
            "a mid-air press must not start a jump"
        );
        assert!(
            frame.player_position().expect("the player is bound")[2] <= before,
            "a mid-air press must not lift the player"
        );
        // Let go, or the fall goes on as a glide, and over the floor again after what is left of it.
        frame.queue_input(InputEvent::release(InputButton::Jump));
        run(&mut frame, 2, 40);
        assert!(frame.place_player([0, 0, 300]));

        // Landing restores the ability: a fresh press after the floor is
        // reached does start a jump.
        for index in 42..200 {
            tick(&mut frame, index);
            if frame.player_grounded() {
                break;
            }
        }
        assert!(frame.player_grounded(), "the fall must land");
        tick(&mut frame, 200);
        frame.queue_input(InputEvent::press(InputButton::Jump));
        let mut rose = false;
        for index in 201..=(201 + u64::from(crate::engine::player_physics::STANDING_TAKEOFF_TICKS)) {
            tick(&mut frame, index);
            rose |= frame.player_vertical_velocity() > 0;
        }
        assert!(rose, "landing must re-enable the jump");
    }

    #[test]
    fn a_running_jump_takes_off_after_four_ticks_at_the_original_forward_speed() {
        use crate::engine::player_physics::RUNNING_TAKEOFF_TICKS;
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 1);
        assert!(frame.player_moving(), "the player is walking");
        frame.queue_input(InputEvent::press(InputButton::Jump));
        tick(&mut frame, 2);
        let crouch = frame.player_position().expect("the player is bound");
        for index in 3..2 + u64::from(RUNNING_TAKEOFF_TICKS) {
            tick(&mut frame, index);
            assert_eq!(frame.player_position(), Some(crouch), "the crouch stands still");
        }
        tick(&mut frame, 2 + u64::from(RUNNING_TAKEOFF_TICKS));
        let flight = frame.player_position().expect("the player is bound");
        assert_eq!(flight[1] - crouch[1], 41, "83 units per 1/30 s frame forward");
        assert_eq!(flight[2] - crouch[2], 75, "the 154 take-off, first tick");
    }

    #[test]
    fn a_held_jump_button_does_not_jump_again() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        tick(&mut frame, 0);
        frame.queue_input(InputEvent::press(InputButton::Jump));

        let mut rises = 0;
        let mut was_rising = false;
        let mut landed_after_jump = false;
        for index in 1..300 {
            tick(&mut frame, index);
            let rising = frame.player_vertical_velocity() > 0;
            if rising && !was_rising {
                rises += 1;
            }
            was_rising = rising;
            if !rising && frame.player_grounded() {
                landed_after_jump = true;
            }
        }
        assert_eq!(rises, 1, "a held button is one edge and one jump");
        assert!(landed_after_jump, "the single jump must land");
    }

    #[test]
    fn jumping_into_a_wall_corner_does_not_tunnel() {
        let mut frame = FrameState::new(world_with_wall_and_floor());
        tick(&mut frame, 0);
        assert!(frame.player_grounded());
        frame.queue_input(InputEvent::press(InputButton::Right));
        frame.queue_input(InputEvent::press(InputButton::Forward));
        frame.queue_input(InputEvent::press(InputButton::Jump));

        let mut peak = 0;
        for index in 1..180 {
            tick(&mut frame, index);
            let position = frame.player_position().expect("the player is bound");
            assert!(position[0] < 100, "the player tunnelled the wall on tick {index}");
            assert!(position[2] >= 0, "the player fell through the floor on tick {index}");
            peak = peak.max(position[2]);
        }
        assert!(peak > 0, "the combined script must include a jump");
    }

    #[test]
    fn zero_input_never_moves_the_player_upward() {
        let mut frame = FrameState::new(world_with_floor(0, 50));
        let mut previous = frame.player_position().expect("the player is bound")[2];
        for index in 0..200 {
            tick(&mut frame, index);
            let y = frame.player_position().expect("the player is bound")[2];
            assert!(y <= previous, "tick {index} moved upward without a jump");
            assert!(frame.player_vertical_velocity() <= 0);
            previous = y;
        }
        assert!(frame.player_grounded(), "the no-input fall still lands");
    }

    #[test]
    fn the_same_jump_input_script_replays_the_same_digest() {
        fn run() -> (Vec<[i32; 3]>, u64) {
            let mut frame = FrameState::new(world_with_floor(0, 0));
            tick(&mut frame, 0);
            let mut positions = Vec::new();
            for index in 1..=140 {
                match index {
                    5 => frame.queue_input(InputEvent::press(InputButton::Jump)),
                    40 => frame.queue_input(InputEvent::release(InputButton::Jump)),
                    70 => frame.queue_input(InputEvent::press(InputButton::Jump)),
                    _ => {}
                }
                tick(&mut frame, index);
                positions.push(frame.player_position().expect("the player is bound"));
            }
            (positions, world_state_hash(&frame.world_state()))
        }

        let first = run();
        assert_eq!(first, run(), "the same jump script must replay byte for byte");
    }

    #[test]
    fn a_wall_stops_the_player_on_the_near_side() {
        let mut frame = FrameState::new(world_with_wall());
        frame.queue_input(InputEvent::press(InputButton::Right));
        frame.queue_input(InputEvent::press(InputButton::Forward));
        for index in 0..60 {
            tick(&mut frame, index);
        }
        let position = frame.player_position().expect("the player is bound");
        assert!(position[0] < 100, "the player crossed the wall: {position:?}");
        assert!(
            (80..=84).contains(&position[0]),
            "the player must stop at the radius: {position:?}"
        );
        assert!(
            position[1] > 200,
            "a diagonal push must slide along the wall: {position:?}"
        );
    }

    #[test]
    fn the_same_walled_input_script_replays_identically() {
        fn run() -> Vec<([i32; 3], u64)> {
            let mut frame = FrameState::new(world_with_wall());
            frame.queue_input(InputEvent::press(InputButton::Right));
            frame.queue_input(InputEvent::press(InputButton::Forward));
            let mut observed = Vec::new();
            for index in 0..60 {
                tick(&mut frame, index);
                observed.push((
                    frame.player_position().expect("the player is bound"),
                    world_state_hash(&frame.world_state()),
                ));
            }
            observed
        }

        let first = run();
        assert_eq!(first, run(), "the same input script must replay byte for byte");
        assert!(first.last().expect("60 ticks").0[0] < 100);
    }

    #[test]
    fn forward_input_moves_the_player_by_the_expected_integer_delta() {
        let mut frame = frame();
        let before = frame.player_position().expect("the player is bound");
        let before_hash = world_state_hash(&frame.world_state());

        frame.queue_input(InputEvent::press(InputButton::Forward));
        for index in 0..60 {
            tick(&mut frame, index);
        }

        let after = frame.player_position().expect("the player is bound");
        assert_eq!(after[0], before[0]);
        assert_eq!(after[1], before[1] + 60 * PLAYER_SPEED_UNITS_PER_TICK);
        assert_eq!(
            after[2], before[2],
            "walking horizontally must not change the vertical (Z) coordinate"
        );
        assert_ne!(
            world_state_hash(&frame.world_state()),
            before_hash,
            "moving the player must change the canonical state"
        );
    }

    fn assert_facing_x(rotation: crate::pose::Mat3, expected: [f32; 3]) {
        let local_x = [rotation[0][0], rotation[1][0], rotation[2][0]];
        for axis in 0..3 {
            assert!(
                (local_x[axis] - expected[axis]).abs() < 1e-5,
                "local +X maps to {local_x:?}, expected {expected:?}"
            );
        }
    }

    #[test]
    fn facing_follows_the_committed_movement_and_survives_standing_still() {
        let mut frame = frame();
        assert_eq!(frame.player_yaw(), None, "no facing before the first move");

        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 0);
        let forward = frame.player_yaw().expect("forward movement sets the facing");
        assert_facing_x(forward, [0.0, 1.0, 0.0]);
        assert!(frame.player_yaw_binary().is_some());

        frame.queue_input(InputEvent::release(InputButton::Forward));
        tick(&mut frame, 1);
        assert_eq!(
            frame.player_yaw(),
            Some(forward),
            "standing still preserves the previous facing"
        );
        assert_eq!(frame.player_position(), Some([0, PLAYER_SPEED_UNITS_PER_TICK, 0]));

        frame.queue_input(InputEvent::press(InputButton::Right));
        tick(&mut frame, 2);
        assert_eq!(
            frame.player_yaw_binary(),
            Some(968.0),
            "Raziel turns 56 binary units per tick toward the new direction"
        );
        for index in 3..22 {
            tick(&mut frame, index);
        }
        let right = frame.player_yaw().expect("right movement sets the facing");
        assert_facing_x(right, [1.0, 0.0, 0.0]);
        assert_ne!(right, forward, "a different direction produces a different rotation");
    }

    #[test]
    fn the_stick_goes_where_the_camera_sees_it() {
        let mut frame = frame();
        frame.follow_player(2250, 57);
        frame.face_player(0.0);
        tick(&mut frame, 0);
        let start = frame.player_position().expect("the player is bound");
        frame.queue_input(InputEvent::press(InputButton::Forward));
        for index in 1..20 {
            tick(&mut frame, index);
        }
        let on = frame.player_position().expect("the player is bound");
        assert!(on[0] > start[0] + 200 && on[1] == start[1], "up goes away from the camera: {on:?}");

        frame.queue_input(InputEvent::release(InputButton::Forward));
        frame.turn_camera(1024, 0);
        frame.queue_input(InputEvent::press(InputButton::Forward));
        for index in 20..60 {
            tick(&mut frame, index);
        }
        let turned = frame.player_position().expect("the player is bound");
        assert!(turned[1] > on[1] + 500, "and the mouse turns that too: {turned:?}");
    }

    #[test]
    fn the_look_button_puts_the_camera_behind_him_as_he_runs() {
        let mut frame = frame();
        frame.follow_player(1600, 57);
        frame.face_player(0.0);
        tick(&mut frame, 0);
        frame.turn_camera(1500, 0);
        let yaw = |frame: &FrameState| frame.camera.as_ref().expect("a camera").yaw();
        assert_eq!(yaw(&frame), 1500);
        frame.queue_input(InputEvent::press(InputButton::Right));
        (1..30).for_each(|index| tick(&mut frame, index));
        frame.queue_input(InputEvent::press(InputButton::Look));
        (30..34).for_each(|index| tick(&mut frame, index));
        assert!(frame.look().is_none(), "he runs");
        let (facing, before) = (frame.player_facing.expect("he faces somewhere"), yaw(&frame));
        frame.queue_input(InputEvent::release(InputButton::Look));
        (34..60).for_each(|index| tick(&mut frame, index));
        let [was, is] = [before, yaw(&frame)].map(|yaw| crate::engine::player_physics::angle_diff(yaw, facing).abs());
        assert!(was > 700 && is < 250, "{was} {is}");
    }

    #[test]
    fn he_moves_a_little_when_he_has_stood_idle_for_long() {
        let mut frame = FrameState::new(world_with_floor(0, 0));
        frame.set_player_moves(super::PlayerMoves { fidget_ticks: 40, ..Default::default() });
        let mut shown = Vec::new();
        for index in 0..3700 {
            tick(&mut frame, index);
            if frame.player_clip().is_some_and(|clip| clip.clip == super::FIDGET_CLIP) {
                shown.push(index);
            }
        }
        assert_eq!(shown.len(), 80, "twice in a minute");
        assert!((1795..1810).contains(&shown[0]), "{}", shown[0]);
    }

    #[test]
    fn player_moving_tracks_the_committed_horizontal_delta() {
        let mut frame = frame();
        tick(&mut frame, 0);
        assert!(!frame.player_moving(), "no input means no movement");

        frame.queue_input(InputEvent::press(InputButton::Forward));
        tick(&mut frame, 1);
        assert!(frame.player_moving(), "a committed delta reports movement");

        frame.queue_input(InputEvent::release(InputButton::Forward));
        tick(&mut frame, 2);
        assert!(
            !frame.player_moving(),
            "releasing the button clears the movement signal"
        );

        let mut blocked = FrameState::new(world_with_wall());
        assert!(
            blocked.place_player([100 - super::Body::default().radius, 0, 0]),
            "the player is bound"
        );
        blocked.queue_input(InputEvent::press(InputButton::Right));
        tick(&mut blocked, 3);
        assert!(
            !blocked.player_moving(),
            "a fully blocked sweep commits no delta"
        );
    }

    #[test]
    fn tick_count_is_independent_of_the_event_burst_size() {
        fn run(burst: usize) -> u64 {
            let mut frame = frame();
            for _ in 0..burst {
                frame.queue_input(InputEvent::press(InputButton::Forward));
            }
            // Same wall-time window: one second, in ten 100 ms deliverables,
            // then drain the capped remainder.
            for _ in 0..10 {
                frame.frame(Duration::from_millis(100)).expect("frame");
            }
            loop {
                let executed = frame.frame(Duration::ZERO).expect("drain");
                if executed == 0 {
                    break;
                }
            }
            frame.stats().ticks
        }

        let single = run(1);
        let burst = run(100);
        assert_eq!(single, burst, "input must never drive simulation stepping");
        assert_eq!(single, 60, "one second at 60 Hz is sixty ticks");
    }

    #[test]
    fn stage_two_resets_the_scratch_block_every_tick() {
        let mut frame = frame();
        frame.set_view(CullView {
            eye: [10_000, 0, 0],
            radius: 10,
        });
        tick(&mut frame, 0);
        assert_eq!(frame.scratch().culled(), 1);
        assert_eq!(frame.scratch().activated(), 0);
        let player = frame.player().expect("the player is bound");
        assert!(!frame.live().get(player).expect("live player").visible);

        tick(&mut frame, 1);
        assert_eq!(
            frame.scratch().culled(),
            1,
            "stage 2 clears the accumulation; it must not grow to 2"
        );
    }

    #[test]
    fn stage_fifteen_snapshots_live_order_before_post_frame_spawns() {
        let mut frame = frame();
        frame.queue_spawn("monster_wallcr", [10, 0, 0]);
        tick(&mut frame, 0);

        assert_eq!(frame.live().len(), 2, "stage 18 applied the deferred spawn");
        assert_eq!(
            frame.scene().len(),
            1,
            "stage 15 ran before stage 18, so the snapshot has only the player"
        );
        assert_eq!(frame.scene()[0].id, frame.player().expect("player"));

        tick(&mut frame, 1);
        assert_eq!(frame.scene().len(), 2);
        let scene_ids: Vec<_> = frame.scene().iter().map(|item| item.id).collect();
        let live_ids: Vec<_> = frame.live().order().to_vec();
        assert_eq!(scene_ids, live_ids, "the render snapshot follows live order");
        assert_eq!(
            frame.scene()[1].class,
            crate::engine::class::RenderClass::Monster.code()
        );
    }

    #[test]
    fn stage_eighteen_recomputes_the_tracker_for_spawns_and_despawns() {
        let mut frame = frame();
        frame.queue_spawn("monster_wallcr", [10, 0, 0]);
        tick(&mut frame, 0);

        assert_eq!(frame.tracker().find("raziel"), Some(0));
        assert_eq!(frame.tracker().find("monster_wallcr"), Some(1));
        for slot in [0usize, 1] {
            assert_eq!(
                frame.tracker().slots()[slot].state(),
                crate::engine::tracker::SlotState::Ready
            );
        }
        let player = frame.player().expect("the player is bound");
        assert_eq!(frame.live().get(player).expect("player").slot, Some(0));

        frame.queue_despawn(player);
        tick(&mut frame, 1);
        assert_eq!(frame.player(), None, "the despawned player is unbound");
        assert_eq!(frame.live().len(), 1);
        assert_eq!(frame.tracker().find("raziel"), None, "the slot is released");
        assert_eq!(frame.tracker().find("monster_wallcr"), Some(1));
        assert_eq!(frame.stats().despawned, 1);
    }

    #[test]
    fn despawn_of_an_unknown_id_is_a_no_op_not_a_panic() {
        let mut frame = frame();
        let stale = crate::engine::live::LiveId {
            index: 99,
            generation: 0,
        };
        frame.queue_despawn(stale);
        tick(&mut frame, 0);
        assert_eq!(frame.stats().despawned, 0);
        assert_eq!(frame.live().len(), 1);
    }

    #[test]
    fn stage_names_come_from_the_ordered_definition() {
        let codes: Vec<u8> = STAGE_ORDER.iter().map(|stage| stage.code()).collect();
        assert_eq!(codes, (1..=18u8).collect::<Vec<_>>());
        assert_eq!(STAGE_ORDER[0], Stage::Clock);
        assert_eq!(STAGE_ORDER[17], Stage::PostFrameChanges);
        assert_eq!(STAGE_ORDER[17].name(), "post-frame-changes");
    }

    fn id_of(frame: &FrameState, name: &str) -> LiveId {
        frame
            .live()
            .iter()
            .find(|(_, object)| object.name == name)
            .map(|(id, _)| id)
            .unwrap_or_else(|| panic!("no live object named '{name}'"))
    }

    #[test]
    fn he_can_begin_where_no_record_puts_him() {
        let mut frame = FrameState::new(empty_world());
        assert!(!frame.place_player([1, 2, 3]));
        frame.start_player([1, 2, 3]);
        assert_eq!(frame.player_position(), Some([1, 2, 3]));
        frame.start_player([4, 5, 6]);
        assert_eq!((frame.player_position(), frame.live().len()), (Some([4, 5, 6]), 1));
    }

    #[test]
    fn queued_events_are_drained_once_at_the_delivery_stage() {
        let mut frame = frame();
        let player = frame.player().expect("the player is bound");
        frame.queue_event(EngineEvent::Message(Message {
            target: player,
            code: 1,
        }));
        frame.queue_event(EngineEvent::Contact(ContactRecord {
            source: player,
            target: player,
        }));
        assert_eq!(frame.pending_events(), 2);

        tick(&mut frame, 0);
        assert_eq!(frame.pending_events(), 0, "the delivery stage drained the queue");
        assert_eq!(frame.stats().events_delivered, 2);
        assert_eq!(
            frame.stats().event_hook_calls,
            2,
            "the Raziel row installs the event witness, so delivery reaches a hook"
        );

        tick(&mut frame, 1);
        assert_eq!(
            frame.stats().events_delivered,
            2,
            "a drained event is never delivered again"
        );
        assert_eq!(frame.stats().event_hook_calls, 2);
    }

    #[test]
    fn an_event_produced_in_one_tick_is_never_delivered_in_the_next() {
        let mut frame = frame();
        let player = frame.player().expect("the player is bound");
        frame.queue_event(EngineEvent::Hit(HitRecord {
            attacker: player,
            target: player,
            bone: 2,
            radius_mask: 0x0004,
        }));
        tick(&mut frame, 0);
        let delivered = frame.stats().events_delivered;
        assert_eq!(delivered, 1);

        for index in 1..=5 {
            tick(&mut frame, index);
            assert_eq!(
                frame.stats().events_delivered,
                delivered,
                "tick {index} must not see the previous tick's event"
            );
            assert_eq!(frame.pending_events(), 0);
        }
        assert_eq!(frame.stats().events_queued, 1);
    }

    #[test]
    fn events_reach_the_actor_carrier_without_changing_its_state() {
        fn run(with_events: bool) -> (crate::engine::actor::ActorRuntime, u64, u64) {
            let mut frame = FrameState::new(empty_world());
            frame.queue_spawn_loaded(
                "monster_wallcr",
                [0, 0, 0],
                Some(actor_profile(&[0x18, 0x25, 0x26])),
            );
            tick(&mut frame, 0);
            let actor = id_of(&frame, "monster_wallcr");

            if with_events {
                frame.queue_event(EngineEvent::Hit(HitRecord {
                    attacker: actor,
                    target: actor,
                    bone: 1,
                    radius_mask: 0x0001,
                }));
                frame.queue_event(EngineEvent::Message(Message {
                    target: actor,
                    code: 9,
                }));
            }

            for index in 1..=20 {
                tick(&mut frame, index);
            }
            let runtime = frame
                .live()
                .get(actor)
                .expect("the actor is live")
                .actor
                .clone()
                .expect("the actor carrier survives");
            (
                runtime,
                frame.stats().actor_events_passed,
                world_state_hash(&frame.world_state()),
            )
        }

        let (without, passed_without, digest_without) = run(false);
        let (with, passed_with, digest_with) = run(true);

        assert_eq!(
            without, with,
            "advance receives events but must not change relation, state, target or flags"
        );
        assert_eq!((without.relation(), without.current()), (0, 0));
        assert_eq!(passed_without, 0, "the no-event run passes nothing");
        assert_eq!(
            passed_with, 2,
            "both target-matched events reached advance in their tick"
        );
        assert_eq!(
            digest_with, digest_without,
            "events are transient and must not enter the canonical fold"
        );
    }

    #[test]
    fn an_event_run_replays_the_same_digest_and_stats() {
        fn run() -> (u64, FrameStats) {
            let mut frame = FrameState::new(empty_world());
            frame.queue_spawn_loaded(
                "monster_wallcr",
                [1, 0, 0],
                Some(actor_profile(&[0x18, 0x25])),
            );
            tick(&mut frame, 0);
            let actor = id_of(&frame, "monster_wallcr");
            frame.queue_event(EngineEvent::Contact(ContactRecord {
                source: actor,
                target: actor,
            }));
            for index in 1..=15 {
                tick(&mut frame, index);
            }
            (world_state_hash(&frame.world_state()), frame.stats())
        }

        let first = run();
        let second = run();
        assert_eq!(first, second, "the same event run must replay byte for byte");
        assert!(first.1.actor_events_passed > 0);
    }

    #[test]
    fn the_hit_and_trigger_passes_produce_no_event_without_an_evidenced_source() {
        let mut frame = frame();
        for index in 0..10 {
            tick(&mut frame, index);
            assert_eq!(
                frame.pending_events(),
                0,
                "no producing pass may invent a hit or a trigger"
            );
        }
        assert_eq!(frame.stats().events_queued, 0);
        assert_eq!(frame.stats().events_delivered, 0);
    }

    #[test]
    fn a_scripted_activation_fires_at_its_tick_and_logs_one_line() {
        use crate::engine::interaction::{ActivateTarget, InteractAt, InteractTrigger};
        let mut frame = FrameState::new(world_with_raziel());
        frame.queue_spawn("sudoor", [0, 0, 0]);
        frame.set_interaction_schedule(vec![InteractAt {
            tick: 3,
            target: ActivateTarget::Nearest,
        }]);

        let mut seen = Vec::new();
        for index in 0..6 {
            tick(&mut frame, index);
            seen.extend(frame.take_interaction_log());
        }
        assert_eq!(seen.len(), 1, "exactly one activation across the run");
        assert_eq!(seen[0].name, "sudoor");
        assert!(seen[0].open);
        assert_eq!(seen[0].trigger, InteractTrigger::Proximity);
        assert_eq!(
            seen[0].line(),
            "interact object=sudoor pos=0,0,0 state=open trigger=proximity"
        );
    }

    #[test]
    fn the_digest_changes_only_when_a_door_opens() {
        use crate::engine::interaction::{ActivateTarget, InteractAt};
        fn run(activate: bool, interactions: bool) -> (u64, u64) {
            let mut frame = FrameState::new(world_with_raziel());
            frame.set_interactions_enabled(interactions);
            frame.queue_spawn("sudoor", [0, 0, 0]);
            if activate {
                frame.set_interaction_schedule(vec![InteractAt {
                    tick: 2,
                    target: ActivateTarget::Nearest,
                }]);
            }
            for index in 0..5 {
                tick(&mut frame, index);
            }
            (frame.production_digest(), world_state_hash(&frame.world_state()))
        }

        let (plain, plain_world) = run(false, true);
        assert_eq!(
            plain, plain_world,
            "no activation must be byte-identical to the pre-interaction fold"
        );
        let (opened, _) = run(true, true);
        assert_ne!(opened, plain, "opening a door must move the digest");

        let (disabled, disabled_world) = run(true, false);
        assert_eq!(
            disabled, disabled_world,
            "--no-interactions must keep the plain world fold"
        );
        assert_eq!(
            disabled, plain,
            "--no-interactions reproduces the no-activation digest exactly"
        );
    }

    #[test]
    fn a_passive_toggle_still_folds_into_the_digest() {
        use crate::engine::interaction::{ActivateTarget, InteractAt};
        fn digest(activate: bool) -> u64 {
            let mut frame = FrameState::new(world_with_raziel());
            frame.queue_spawn("plswtch", [0, 0, 0]);
            if activate {
                frame.set_interaction_schedule(vec![InteractAt {
                    tick: 2,
                    target: ActivateTarget::Nearest,
                }]);
            }
            for index in 0..5 {
                tick(&mut frame, index);
            }
            frame.production_digest()
        }

        assert_ne!(
            digest(true),
            digest(false),
            "a passive toggle is observable state and must move the digest"
        );
    }

    #[test]
    fn a_closed_door_blocks_the_player_and_an_open_one_lets_it_through() {
        use crate::engine::interaction::InteractTrigger;
        // A vertical wall at world x=100, y -500..500, z 0..300.
        let vertices = vec![
            [100, -500, 0],
            [100, 500, 0],
            [100, 500, 300],
            [100, -500, 300],
        ];
        let faces = vec![[0, 1, 2], [0, 2, 3]];
        let door = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert!(!door.is_empty(), "the fixture door must carry walls");

        let mut frame = FrameState::new(world_with_raziel());
        let mut base = std::collections::BTreeMap::new();
        base.insert(("sudoor".to_string(), [0, 0, 0]), door);
        frame.install_interaction_base(base);
        frame.queue_spawn("sudoor", [0, 0, 0]);
        tick(&mut frame, 0);

        frame.queue_input(InputEvent::press(InputButton::Right));
        for index in 1..40 {
            tick(&mut frame, index);
        }
        let blocked = frame.player_position().expect("the player is bound");
        assert!(
            blocked[0] < 100,
            "the closed door must stop the player: {blocked:?}"
        );

        let door = id_of(&frame, "sudoor");
        let outcome = frame
            .activate_live(door.index, Some(door.generation), InteractTrigger::Script)
            .expect("the door toggles open");
        assert!(outcome.open);

        for index in 40..160 {
            tick(&mut frame, index);
        }
        let passed = frame.player_position().expect("the player is bound");
        assert!(
            passed[0] > 100,
            "the open door must let the player through: {passed:?}"
        );
    }
}
