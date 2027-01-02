//! `--play` option parsing and the engine entry point.
//!
//! Parsing is pure: it never touches the filesystem and never constructs an
//! engine. [`run`] loads the world and the static scene first, then either
//! drives a headless fixed-tick loop through [`NullBackend`] or opens a winit
//! window with the wgpu backend.
//!
//! Texture pages are validated before the event loop is created, so a missing
//! page is a fail-fast exit 2 instead of a half-open window. The authored
//! placed-object seed pass is shared by both modes and always runs before a
//! window exists, so the window shows the same live world as the headless run.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyLocation, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{Window, WindowId};

use crate::cli_out::outln;
use crate::campath::{Campath, CampathError};
use crate::engine::cast::Manner;
use crate::engine::doorway::Doorway;
use crate::engine::follow_camera;
use crate::engine::lighting::Shine;
use crate::engine::torchlight::Glow;
use crate::engine::weather::{Eye, Weather};
use crate::engine::next_rooms::{self, NextRooms, Sight};
use crate::engine::region::{self, Change, Region};
use crate::engine::route::{self, Game};
use crate::engine::gaze::{self, Head};
use crate::engine::noises::Listener;
use crate::engine::soundscape::{self, Soundscape};
use crate::engine::hint::Advice;
use crate::engine::pad::{self, Pad, PadButton};
use crate::engine::rumble::Rumble;
use crate::engine::keys::KeyId;
use crate::engine::compass::{self, Compass};
use crate::engine::display::Shown;
use crate::engine::glyph_display::{self, GlyphDisplay};
use crate::engine::memory::{Memory, Shelf};
use crate::engine::daytime::Daytime;
use crate::engine::spiral::Spiral;
use crate::engine::subtitles::Spoken;
use crate::engine::settings::{Settings, loudness};
use crate::engine::ending::{Ending, Sound};
use crate::engine::title::{Order, Press, Title};
use crate::engine::title_view::TitleView;
use crate::engine::actor::ActorProfile;
use crate::engine::monster::MonsterSetup;
use crate::monster_data::MonsterAttributes;
use crate::engine::actors::{ActorSources, ActorAnimations, LabelStore, StateClip};
use crate::engine::assets::{AssetRequest, AssetStore, ImmediateSource};
use crate::engine::backend_wgpu::WgpuBackend;
use crate::engine::class::RenderClass;
use crate::engine::clock::ObjectTick;
use crate::engine::cutscene::{self, Cutscene};
use crate::engine::script_anim::{AnimMode, ScriptAnim};
use crate::engine::script_camera::ScriptCamera;
use crate::engine::shadows::Shadow;
use crate::engine::shatter::Debris;
use crate::engine::shot::ShotCamera;
use crate::engine::voice::VoicePlayer;
use crate::engine::frame::{FrameError, FrameState, PLAYER_NAME};
use crate::engine::input::{InputButton, InputEvent};
use crate::engine::event_runtime::EventRuntime;
use crate::engine::blocks::{Block, Paths};
use crate::engine::movers::{Mover, Shape};
use crate::engine::switches::Switch;
use crate::switch_data::SwitchModel;
use crate::engine::interaction::{InteractAt, InteractTrigger};
use crate::engine::live::LiveId;
use crate::engine::render_backend::{RenderBackend, RenderError};
use crate::engine::scenes::SceneCue;
use crate::engine::scene::{ActorPose, Beside, CameraView, PlayerFacing, SceneAssets};
use crate::engine::spawn::{Admission, EngineNameTable};
use crate::engine::world::{World, WorldError};
use crate::engine::glows::Beam;
use crate::engine::weapons;
use crate::engine::warp::{self, ScheduledWarp, WarpAt, WarpOutcome, WarpReason};
use crate::object_texture::PageBank;
use crate::render::{self, FlyCamera, OrbitCamera};
use crate::sra::{
    ANIMATION_FPS, ClipError, ClipMap, ClipSelection, ClipSelector, MotionState, PlaybackLoop,
};

/// Camera modes accepted by `--camera`.
///
/// The discriminants are explicit and `#[repr(u8)]` so the value hashed by
/// `determinism::write_options` cannot drift when a variant is added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CameraMode {
    Orbit = 0,
    Fly = 1,
    Player = 2,
}

impl CameraMode {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "orbit" => Some(Self::Orbit),
            "fly" => Some(Self::Fly),
            "player" => Some(Self::Player),
            _ => None,
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Orbit => Self::Fly,
            Self::Fly => Self::Player,
            Self::Player => Self::Orbit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    Place([i32; 2]),
    /// Around a place at this distance, with the clock when it is negative.
    Around([i32; 2], i32),
    /// The nearest monster that is awake.
    Enemy,
}

/// One step of an `--input-script` run: hold `buttons` for `ticks` ticks.
///
/// Steps are applied sequentially from tick 0, so the first step owns ticks
/// `0..ticks` and the next one starts where it ended. A step is a press at its
/// first tick and a release at the tick after its last, never a wall-clock
/// timer: the diagnostic therefore measures the same fixed ticks a headless
/// run always uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptStep {
    pub buttons: Vec<InputButton>,
    /// Where he is steered to, whatever the camera does.
    pub toward: Option<Goal>,
    /// How he turns his look each tick, to the left and up.
    pub look: [i64; 2],
    pub ticks: u32,
}

/// A parsed `--input-script` sequence.
///
/// Parsing is pure and bounded: the total tick count is capped so an untrusted
/// spec cannot request an unbounded run. The type exposes the exact per-tick
/// key events, which is what the diagnostics tests assert against.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InputScript {
    steps: Vec<ScriptStep>,
}

/// Largest tick count one `--input-script` step may request.
pub const MAX_SCRIPT_STEP_TICKS: u32 = 1_000_000;

/// Largest total tick count an `--input-script` may request.
pub const MAX_SCRIPT_TOTAL_TICKS: u64 = 1_000_000;

impl InputScript {
    /// Parse `button:ticks[,button:ticks...]`. Buttons held together are joined
    /// with a `+`, as in `forward+jump:20`. A place `x/y` of the level among them
    /// steers him there, `x/y/r` around it at the distance `r` (against the clock, or
    /// with it when `r` is negative), `enemy` to the nearest monster, and `wait` is
    /// no button.
    /// While `look` is held, `up`, `down`, `lookleft` and `lookright` turn it.
    ///
    /// Buttons are `forward`, `back`, `left`, `right`, `jump`, `action` and `shift`.
    /// Every step must carry a positive tick count and the total must stay
    /// within [`MAX_SCRIPT_TOTAL_TICKS`].
    pub fn parse(spec: &str) -> Option<Self> {
        let mut steps = Vec::new();
        let mut total = 0u64;
        for part in spec.split(',') {
            let (raw_button, raw_ticks) = part.split_once(':')?;
            let (mut buttons, mut toward, mut look) = (Vec::new(), None, [0; 2]);
            for raw in raw_button.split('+').map(str::trim) {
                if let Some((x, y)) = raw.split_once('/') {
                    toward = Some(match y.split_once('/') {
                        Some((y, far)) => Goal::Around([x.parse().ok()?, y.parse().ok()?], far.parse().ok()?),
                        None => Goal::Place([x.parse().ok()?, y.parse().ok()?]),
                    });
                } else if raw == "enemy" {
                    toward = Some(Goal::Enemy);
                } else if let Some((axis, turn)) = parse_script_look(raw) {
                    look[axis] += turn;
                } else if raw != "wait" {
                    buttons.push(parse_script_button(raw)?);
                }
            }
            let ticks = raw_ticks.trim().parse::<u32>().ok()?;
            if ticks == 0 || ticks > MAX_SCRIPT_STEP_TICKS {
                return None;
            }
            total = total.checked_add(u64::from(ticks))?;
            if total > MAX_SCRIPT_TOTAL_TICKS {
                return None;
            }
            steps.push(ScriptStep { buttons, toward, look, ticks });
        }
        (!steps.is_empty()).then_some(Self { steps })
    }

    pub fn steps(&self) -> &[ScriptStep] {
        &self.steps
    }

    /// Total number of ticks the whole sequence occupies.
    pub fn total_ticks(&self) -> u64 {
        self.steps
            .iter()
            .map(|step| u64::from(step.ticks))
            .sum()
    }

    /// The step that `tick` is in, and whether it is its last one.
    pub fn step_at(&self, tick: u64) -> Option<(usize, &ScriptStep, bool)> {
        let mut end = 0u64;
        self.steps.iter().enumerate().find_map(|(index, step)| {
            end += u64::from(step.ticks);
            (tick < end).then_some((index, step, tick + 1 == end))
        })
    }

    /// The key events applied at the start of `tick`, in step order.
    ///
    /// A step releases at the boundary tick and the following step presses at
    /// the same boundary, so two adjacent steps of the same button are two
    /// separate presses, not one held button.
    pub fn events_at(&self, tick: u64) -> Vec<InputEvent> {
        let mut events = Vec::new();
        let mut cursor = 0u64;
        for step in &self.steps {
            let end = cursor + u64::from(step.ticks);
            if tick == cursor {
                events.extend(step.buttons.iter().map(|&button| InputEvent::press(button)));
            }
            if tick == end {
                events.extend(step.buttons.iter().map(|&button| InputEvent::release(button)));
            }
            cursor = end;
        }
        events
    }
}

/// How much a script turns his look in a tick.
const SCRIPT_LOOK: i64 = 8;

fn parse_script_look(raw: &str) -> Option<(usize, i64)> {
    match raw {
        "lookleft" => Some((0, SCRIPT_LOOK)),
        "lookright" => Some((0, -SCRIPT_LOOK)),
        "up" => Some((1, SCRIPT_LOOK)),
        "down" => Some((1, -SCRIPT_LOOK)),
        _ => None,
    }
}

fn parse_script_button(raw: &str) -> Option<InputButton> {
    match raw.to_ascii_lowercase().as_str() {
        "forward" => Some(InputButton::Forward),
        "back" => Some(InputButton::Back),
        "left" => Some(InputButton::Left),
        "right" => Some(InputButton::Right),
        "jump" => Some(InputButton::Jump),
        "action" => Some(InputButton::Action),
        "shift" => Some(InputButton::Shift),
        "crouch" => Some(InputButton::Crouch),
        "devour" => Some(InputButton::Devour),
        "throw" => Some(InputButton::Throw),
        "sneak" => Some(InputButton::Sneak),
        "glyphs" => Some(InputButton::Glyphs),
        "look" => Some(InputButton::Look),
        "map" => Some(InputButton::Map),
        _ => None,
    }
}

/// Parse `X,Y,Z` into an integer world position.
fn parse_player_pos(raw: &str) -> Option<[i32; 3]> {
    let mut values = raw.split(',');
    let position = [
        values.next()?.trim().parse::<i32>().ok()?,
        values.next()?.trim().parse::<i32>().ok()?,
        values.next()?.trim().parse::<i32>().ok()?,
    ];
    values.next().is_none().then_some(position)
}

/// One parsed `--clip-assign <SPEC>` request.
///
/// The grammar is `FILE.SRA:state=clip[,state=clip...]`, with the states
/// `idle`, `walk`, `jump_up`, `fall` and `land`. The file name is mandatory:
/// without it the assignment would be anonymous, and this flag never applies
/// one spec to every resolved file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipAssignment {
    /// The `.SRA` file name exactly as written; resolution is case-insensitive.
    pub file: String,
    /// The state/clip pairs in the order they were written.
    pub fields: Vec<(MotionState, usize)>,
}

impl ClipAssignment {
    /// Parse one spec. Every refusal is a typed [`PlayError`], never a default.
    fn parse(spec: &str) -> Result<Self, PlayError> {
        let invalid = |reason: String| PlayError::InvalidClipAssign {
            spec: spec.to_string(),
            reason,
        };
        let (file, rest) = spec.split_once(':').ok_or_else(|| {
            invalid("expected FILE.SRA:state=clip[,state=clip...]".to_string())
        })?;
        if file.is_empty() {
            return Err(invalid(
                "the .SRA file name is required; an anonymous assignment is refused".to_string(),
            ));
        }
        if file.len() <= 4 || !file.to_ascii_lowercase().ends_with(".sra") {
            return Err(invalid(format!(
                "file name '{file}' must end with .SRA"
            )));
        }
        if rest.is_empty() {
            return Err(invalid("at least one state=clip pair is required".to_string()));
        }
        let mut fields = Vec::new();
        for item in rest.split(',') {
            let (field, clip) = item.split_once('=').ok_or_else(|| {
                invalid(format!("'{item}' must be a state=clip pair"))
            })?;
            let state = clip_assign_state(field).ok_or_else(|| {
                invalid(format!(
                    "unknown state '{field}': expected idle, walk, jump_up, fall or land"
                ))
            })?;
            if fields.iter().any(|(seen, _)| *seen == state) {
                return Err(invalid(format!(
                    "state '{}' is repeated",
                    state.label_field()
                )));
            }
            let clip = clip.parse::<usize>().map_err(|_| {
                invalid(format!(
                    "clip for '{}' must be a non-negative integer",
                    state.label_field()
                ))
            })?;
            fields.push((state, clip));
        }
        Ok(Self {
            file: file.to_string(),
            fields,
        })
    }
}

/// The five accepted `--clip-assign` field names.
fn clip_assign_state(field: &str) -> Option<MotionState> {
    match field {
        "idle" => Some(MotionState::Idle),
        "walk" => Some(MotionState::Moving),
        "jump_up" => Some(MotionState::Ascending),
        "fall" => Some(MotionState::Falling),
        "land" => Some(MotionState::Landing),
        _ => None,
    }
}

/// Parsed `--play` options.
///
/// `ticks` is resolved during parsing: headless defaults to 60, while `None`
/// in windowed mode means no frame cap. Windowed runs require `--textures`;
/// that is a runtime check so the parser stays pure and the T1 error surface is
/// unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayOptions {
    pub bigfile: PathBuf,
    pub textures: Option<PathBuf>,
    pub unit: String,
    /// Archive level-family prefix (`--group <PREFIX>`).
    ///
    /// Loads every archived unit whose self-declared name is the prefix plus
    /// ASCII digits, in numeric-suffix order, through the same discovery the
    /// `--level-* --group` modes use. Mutually exclusive with `--unit`.
    pub group: Option<String>,
    pub ticks: Option<u32>,
    pub headless: bool,
    pub camera: CameraMode,
    /// Presentation-only `.SRA` animation resource for the player mesh.
    ///
    /// This is the single-actor override; it keeps the explicit/default clip
    /// map and applies only to the player. Per-actor resolution lives in
    /// [`PlayOptions::sra_dir`].
    pub sra: Option<PathBuf>,
    /// Directory of per-actor `.SRA` files (`--sra-dir <DIR>`).
    ///
    /// Each live actor name resolves its own `<UPPERNAME>.SRA` case-insensitively.
    pub sra_dir: Option<PathBuf>,
    /// The experience to play (`--experience <NAME or DIR>`); `None` is the
    /// game as released.
    pub experience: Option<std::sync::Arc<crate::level_edit::Experience>>,
    /// Persistent per-file label store (`--labels-store <FILE>`).
    ///
    /// Lookup order is documented on [`PlayOptions::labels_store_sources`]:
    /// explicit, then the versioned `data/clip-labels.json` merged with the
    /// probe's `~/.sr1_clip_labels.json`. Only read when a directory was
    /// supplied.
    pub labels_store: Option<PathBuf>,
    /// Presentation playback rate, in frames per second for a divisor-100 clip.
    pub anim_fps: u32,
    /// Whether the animation wraps (`false`) or holds the last frame (`true`).
    pub anim_once: bool,
    /// Frozen clip override (`--clip <N>`); state selection is ignored.
    pub clip: Option<usize>,
    /// Explicit grounded/idle clip (`--clip-idle <N>`).
    pub clip_idle: Option<usize>,
    /// Explicit grounded/moving clip (`--clip-walk <N>`).
    pub clip_walk: Option<usize>,
    /// Airborne shortcut (`--clip-jump <N>`): sets ascending, falling and
    /// landing together. Testing aid, not a per-state override.
    pub clip_jump: Option<usize>,
    /// Explicit ascending clip (`--clip-jump-up <N>`).
    pub clip_jump_up: Option<usize>,
    /// Explicit falling clip (`--clip-fall <N>`).
    pub clip_fall: Option<usize>,
    /// Explicit landing clip (`--clip-land <N>`).
    pub clip_land: Option<usize>,
    /// Clip inspector (`--clip-inspect <N>`): every resolved actor plays clip
    /// `N`, looped, while keys assign the current clip to a state.
    pub clip_inspect: Option<usize>,
    /// Non-interactive visual assignments (`--clip-assign <SPEC>`, repeatable).
    ///
    /// Each entry names one resolved `.SRA` file and one or more state/clip
    /// pairs. The run writes them through the inspector's visual save path and
    /// never opens a window, so recording a clip does not depend on keyboard
    /// focus.
    pub clip_assign: Vec<ClipAssignment>,
    /// Deterministic diagnostic input sequence (`--input-script`, headless only).
    pub input_script: Option<InputScript>,
    /// Find the way of the plan in this file (`--route`, headless only).
    pub route: Option<PathBuf>,
    /// Explicit player position that overrides the authored record
    /// (`--player-pos`, a test aid).
    pub player_pos: Option<[i32; 3]>,
    /// The abilities he begins with, besides his own (`--abilities`).
    pub abilities: u32,
    /// A scene of the level to start with (`--scene`).
    pub scene: Option<i16>,
    /// Print the read-only per-object visibility line (`--cull-report`).
    ///
    /// Headless only: it reports the cull view and how many live objects the
    /// last tick left visible, after the acceptance line. It changes no state.
    pub cull_report: bool,
    /// Third-person boom distance override in world units (`--cam-distance`).
    pub cam_distance: Option<f32>,
    /// Third-person eye height override in world units (`--cam-height`).
    pub cam_height: Option<f32>,
    /// One-shot `--warp-to <UNIT>`: swap once after the first completed tick.
    pub warp_to: Option<String>,
    /// The saved game to go on from, and where to write one when a scripted
    /// run ends.
    pub load_save: Option<PathBuf>,
    pub write_save: Option<PathBuf>,
    /// Repeatable `--warp-at <TICK>:<UNIT>` switches (headless only).
    pub warp_at: Vec<WarpAt>,
    /// Windowed `--warp-cycle u1,u2,...`: `G` walks the list, one swap per press.
    pub warp_cycle: Option<Vec<String>>,
    /// Whether the interaction layer runs (`--no-interactions` turns it off).
    ///
    /// On by default: doors start closed, hide when opened and contribute their
    /// walls to the player sweep while closed. Turning it off clears every open
    /// flag and the door collision overlay, reproducing the pre-interaction
    /// digests exactly.
    pub interactions: bool,
    /// Repeatable `--interact-at <TICK>:<live-slot|nearest>` activations
    /// (headless only).
    pub interact_at: Vec<InteractAt>,
    /// `--cam-path <N>`: the N-th placed `campath` object, in placed order, is
    /// the camera source. `None` keeps the selected `--camera` mode.
    pub cam_path: Option<usize>,
    /// `--cinematic`: chain every placed `campath` of the loaded unit, in placed
    /// order, as one continuous camera move. Mutually exclusive with
    /// `--cam-path`, `--group` and a warp schedule: a chain belongs to one
    /// loaded unit.
    pub cinematic: bool,
    /// `--cutscene <TOKEN>`: play one scene's shipped voice timeline on the
    /// loaded unit's campath chain. Implies the cinematic camera and is
    /// mutually exclusive with `--cinematic` and `--cam-path`.
    pub cutscene: Option<String>,
    /// `--lang <CODE>`: voice and subtitle language.
    pub lang: String,
    /// `--mute`: never decode a voice line and never open an audio device.
    pub mute: bool,
    /// `--time HH:MM`: the time of day at which the game begins.
    pub time: Option<Daytime>,
    /// `--no-subtitles`: do not write what the voices say.
    pub subtitles: bool,
    /// `--lang` was given: it goes over the language of the options.
    pub lang_given: bool,
    /// Begin at the title: a window, and nothing that asks for a level.
    pub title: bool,
}

impl PlayOptions {
    pub const DEFAULT_UNIT: &'static str = "under1";

    /// Whether any warp entry point is active.
    ///
    /// `--warp-cycle` is the windowed browse tool and carries no tick schedule,
    /// so it is not part of the headless schedule check.
    pub fn has_warp_schedule(&self) -> bool {
        self.warp_to.is_some() || !self.warp_at.is_empty()
    }

    /// The headless warp schedule, sorted by tick.
    ///
    /// `--warp-to` becomes one entry at tick 1, so the swap happens after the
    /// first completed tick instead of bypassing it. `--warp-at` entries keep
    /// their global tick. The sort is stable, so two entries on the same tick
    /// apply in argv order and the last one before that tick's stages wins.
    pub fn headless_warp_schedule(&self) -> Vec<ScheduledWarp> {
        let mut schedule = Vec::new();
        if let Some(unit) = &self.warp_to {
            schedule.push(ScheduledWarp {
                tick: 1,
                unit: unit.clone(),
                reason: WarpReason::Flag,
            });
        }
        for at in &self.warp_at {
            schedule.push(ScheduledWarp {
                tick: at.tick,
                unit: at.unit.clone(),
                reason: WarpReason::Script,
            });
        }
        schedule.sort_by_key(|warp| warp.tick);
        schedule
    }

    /// Repository-relative copy of the measured label store.
    ///
    /// This copy is versioned so the measurements survive a lost home
    /// directory. It is data, not a game asset: only clip indices and `.SRA`
    /// file names.
    pub const REPO_LABELS_STORE: &'static str = "data/clip-labels.json";

    /// The single-path label store, in documented lookup order.
    ///
    /// 1. `--labels-store <FILE>` when given (explicit wins, even if missing).
    /// 2. [`Self::REPO_LABELS_STORE`] relative to the current directory when
    ///    that file exists.
    /// 3. The probe's user-home default (`~/.sr1_clip_labels.json`, resolved
    ///    from `USERPROFILE` or `HOME`).
    ///
    /// The actor loader reads [`Self::labels_store_sources`] so the repository
    /// copy and the home copy are merged per field, and the clip inspector
    /// saves to both durable targets instead of one. This helper stays as the
    /// single-path lookup that pins the documented order in tests.
    #[cfg(test)]
    pub fn labels_store_path(&self) -> PathBuf {
        self.labels_store_path_with(Path::new(Self::REPO_LABELS_STORE))
    }

    /// Every label store to merge, in precedence order.
    ///
    /// An explicit `--labels-store` is the only source. Otherwise the
    /// repository copy (when it exists) and the probe's home copy are both
    /// returned, and `LabelStore::merge` keeps the newer `updated` per field.
    /// Reading only the first existing file was the consumption gap: the probe
    /// writes the home copy, which was ignored whenever the versioned copy
    /// existed.
    pub fn labels_store_sources(&self) -> Vec<PathBuf> {
        self.labels_store_sources_with(Path::new(Self::REPO_LABELS_STORE))
    }

    /// The merge sources with an injectable repository path, so the order is
    /// testable without changing the process directory.
    fn labels_store_sources_with(&self, repo: &Path) -> Vec<PathBuf> {
        if let Some(path) = &self.labels_store {
            return vec![path.clone()];
        }
        let home = default_labels_store();
        let mut sources = Vec::new();
        if repo.is_file() {
            sources.push(repo.to_path_buf());
        }
        if sources.first() != Some(&home) {
            sources.push(home);
        }
        sources
    }

    /// Lookup order with an injectable repository path, so the order is
    /// testable without changing the process directory.
    #[cfg(test)]
    fn labels_store_path_with(&self, repo: &Path) -> PathBuf {
        if let Some(path) = &self.labels_store {
            return path.clone();
        }
        if repo.is_file() {
            return repo.to_path_buf();
        }
        default_labels_store()
    }

    /// Resolve the state-to-clip mapping against the loaded clip count.
    ///
    /// Explicit indices are strict: an index outside `0..clip_count` is a typed
    /// [`ClipError`]. The default map comes from
    /// [`ClipMap::for_clip_count`], which is always in range. `--clip-jump <N>`
    /// is a shortcut that sets all three airborne states; the per-state flags
    /// (`--clip-jump-up`, `--clip-fall`, `--clip-land`) override it
    /// individually because they are applied afterwards.
    pub fn clip_selection(&self, clip_count: usize) -> Result<ClipSelection, ClipError> {
        let default = ClipMap::for_clip_count(clip_count);
        let map = ClipMap {
            idle: self.clip_idle.unwrap_or(default.idle),
            walk: self.clip_walk.unwrap_or(default.walk),
            jump_up: self.clip_jump_up.or(self.clip_jump).unwrap_or(default.jump_up),
            fall: self.clip_fall.or(self.clip_jump).unwrap_or(default.fall),
            land: self.clip_land.or(self.clip_jump).unwrap_or(default.land),
        };
        let out_of_range = |clip: usize| ClipError::OutOfRange { clip, clip_count };
        if let Some(fixed) = self.clip {
            if fixed >= clip_count {
                return Err(out_of_range(fixed));
            }
            return Ok(ClipSelection {
                fixed: Some(fixed),
                map,
            });
        }
        for clip in [map.idle, map.walk, map.jump_up, map.fall, map.land] {
            if clip >= clip_count {
                return Err(out_of_range(clip));
            }
        }
        Ok(ClipSelection { fixed: None, map })
    }

    /// Parse the argv that follows `--play`.
    ///
    /// Pure by construction: unknown flags, missing values, a missing
    /// `--bigfile` and malformed `--ticks`/`--camera` values are typed errors.
    pub fn parse(args: &[String]) -> Result<Self, PlayError> {
        let mut options = Self {
            bigfile: PathBuf::new(),
            textures: None,
            unit: Self::DEFAULT_UNIT.to_string(),
            group: None,
            ticks: None,
            headless: false,
            camera: CameraMode::Fly,
            sra: None,
            sra_dir: None,
            experience: None,
            labels_store: None,
            anim_fps: ANIMATION_FPS,
            anim_once: false,
            clip: None,
            clip_idle: None,
            clip_walk: None,
            clip_jump: None,
            clip_jump_up: None,
            clip_fall: None,
            clip_land: None,
            clip_inspect: None,
            clip_assign: Vec::new(),
            input_script: None,
            route: None,
            player_pos: None,
            abilities: 0,
            scene: None,
            cull_report: false,
            cam_distance: None,
            cam_height: None,
            warp_to: None,
            load_save: None,
            write_save: None,
            warp_at: Vec::new(),
            warp_cycle: None,
            interactions: true,
            interact_at: Vec::new(),
            cam_path: None,
            cinematic: false,
            cutscene: None,
            lang: cutscene::DEFAULT_LANG.to_string(),
            mute: false,
            subtitles: true,
            time: None,
            lang_given: false,
            title: false,
        };
        let mut bigfile = None;
        let mut unit_given = false;
        let mut index = 0;
        while index < args.len() {
            let token = args[index].as_str();
            match token {
                "--bigfile" => bigfile = Some(PathBuf::from(value(args, index, "--bigfile")?)),
                "--textures" => {
                    options.textures = Some(PathBuf::from(value(args, index, "--textures")?));
                }
                "--unit" => {
                    options.unit = value(args, index, "--unit")?.to_string();
                    unit_given = true;
                }
                "--group" => {
                    options.group = Some(value(args, index, "--group")?.to_string());
                }
                "--ticks" => {
                    let raw = value(args, index, "--ticks")?;
                    options.ticks = Some(
                        raw.parse::<u32>()
                            .map_err(|_| PlayError::InvalidTicks(raw.to_string()))?,
                    );
                }
                "--camera" => {
                    let raw = value(args, index, "--camera")?;
                    options.camera = CameraMode::parse(raw)
                        .ok_or_else(|| PlayError::InvalidCamera(raw.to_string()))?;
                }
                "--sra" => {
                    options.sra = Some(PathBuf::from(value(args, index, "--sra")?));
                }
                "--experience" => {
                    let loaded = crate::level_edit::Experience::open(value(args, index, "--experience")?);
                    options.experience = Some(std::sync::Arc::new(loaded.map_err(PlayError::Experience)?));
                }
                "--sra-dir" => {
                    options.sra_dir = Some(PathBuf::from(value(args, index, "--sra-dir")?));
                }
                "--labels-store" => {
                    options.labels_store =
                        Some(PathBuf::from(value(args, index, "--labels-store")?));
                }
                "--anim-fps" => {
                    let raw = value(args, index, "--anim-fps")?;
                    let fps = raw
                        .parse::<u32>()
                        .map_err(|_| PlayError::InvalidAnimFps(raw.to_string()))?;
                    if !(1..=240).contains(&fps) {
                        return Err(PlayError::InvalidAnimFps(raw.to_string()));
                    }
                    options.anim_fps = fps;
                }
                "--anim-once" => {
                    options.anim_once = true;
                    index += 1;
                    continue;
                }
                "--clip" => options.clip = Some(clip_value(args, index, "--clip")?),
                "--clip-idle" => {
                    options.clip_idle = Some(clip_value(args, index, "--clip-idle")?)
                }
                "--clip-walk" => {
                    options.clip_walk = Some(clip_value(args, index, "--clip-walk")?)
                }
                "--clip-jump" => {
                    options.clip_jump = Some(clip_value(args, index, "--clip-jump")?)
                }
                "--clip-jump-up" => {
                    options.clip_jump_up = Some(clip_value(args, index, "--clip-jump-up")?)
                }
                "--clip-fall" => {
                    options.clip_fall = Some(clip_value(args, index, "--clip-fall")?)
                }
                "--clip-land" => {
                    options.clip_land = Some(clip_value(args, index, "--clip-land")?)
                }
                "--clip-inspect" => {
                    options.clip_inspect = Some(clip_value(args, index, "--clip-inspect")?)
                }
                "--clip-assign" => {
                    let raw = value(args, index, "--clip-assign")?;
                    options.clip_assign.push(ClipAssignment::parse(raw)?);
                }
                "--scene" => {
                    let raw = value(args, index, "--scene")?;
                    let scene = raw.parse::<i16>().ok().filter(|scene| *scene != 0);
                    options.scene = Some(-scene.ok_or_else(|| PlayError::BadScene(raw.to_string()))?.saturating_abs());
                }
                "--load-save" => options.load_save = Some(value(args, index, "--load-save")?.into()),
                "--route" => options.route = Some(value(args, index, "--route")?.into()),
                "--write-save" => options.write_save = Some(value(args, index, "--write-save")?.into()),
                "--input-script" => {
                    let raw = value(args, index, "--input-script")?;
                    options.input_script = Some(
                        InputScript::parse(raw)
                            .ok_or_else(|| PlayError::InvalidInputScript(raw.to_string()))?,
                    );
                }
                "--abilities" => {
                    let raw = value(args, index, "--abilities")?;
                    options.abilities = u32::from_str_radix(raw.trim_start_matches("0x"), 16)
                        .map_err(|_| PlayError::InvalidAbilities(raw.to_string()))?;
                }
                "--player-pos" => {
                    let raw = value(args, index, "--player-pos")?;
                    options.player_pos = Some(
                        parse_player_pos(raw)
                            .ok_or_else(|| PlayError::InvalidPlayerPos(raw.to_string()))?,
                    );
                }
                "--cam-distance" => {
                    let raw = value(args, index, "--cam-distance")?;
                    let distance = raw
                        .parse::<f32>()
                        .ok()
                        .filter(|distance| distance.is_finite())
                        .filter(|distance| (100.0..=5000.0).contains(distance))
                        .ok_or_else(|| PlayError::InvalidCamDistance(raw.to_string()))?;
                    options.cam_distance = Some(distance);
                }
                "--cam-height" => {
                    let raw = value(args, index, "--cam-height")?;
                    let height = raw
                        .parse::<f32>()
                        .ok()
                        .filter(|height| height.is_finite())
                        .filter(|height| (0.0..=5000.0).contains(height))
                        .ok_or_else(|| PlayError::InvalidCamHeight(raw.to_string()))?;
                    options.cam_height = Some(height);
                }
                "--warp-to" => {
                    options.warp_to = Some(value(args, index, "--warp-to")?.to_string());
                }
                "--warp-at" => {
                    let raw = value(args, index, "--warp-at")?;
                    options
                        .warp_at
                        .push(WarpAt::parse(raw).map_err(PlayError::InvalidWarpAt)?);
                }
                "--warp-cycle" => {
                    let raw = value(args, index, "--warp-cycle")?;
                    options.warp_cycle =
                        Some(warp::parse_cycle(raw).map_err(PlayError::InvalidWarpCycle)?);
                }
                "--interact-at" => {
                    let raw = value(args, index, "--interact-at")?;
                    options
                        .interact_at
                        .push(InteractAt::parse(raw).map_err(PlayError::InvalidInteractAt)?);
                }
                "--cam-path" => {
                    let raw = value(args, index, "--cam-path")?;
                    options.cam_path = Some(
                        raw.parse::<usize>()
                            .map_err(|_| PlayError::InvalidCamPath(raw.to_string()))?,
                    );
                }
                "--cinematic" => {
                    options.cinematic = true;
                    index += 1;
                    continue;
                }
                "--cutscene" => {
                    options.cutscene = Some(value(args, index, "--cutscene")?.to_string());
                }
                "--lang" => {
                    options.lang = value(args, index, "--lang")?.to_ascii_uppercase();
                    options.lang_given = true;
                }
                "--time" => {
                    let raw = value(args, index, "--time")?;
                    let parts = raw.split_once(':').and_then(|(hour, minute)| Some((hour.parse().ok()?, minute.parse().ok()?)));
                    let (hour, minute) = parts.filter(|&(hour, minute)| hour < 24 && minute < 60).ok_or_else(|| PlayError::InvalidTime(raw.to_string()))?;
                    options.time = Some(Daytime::at(hour, minute));
                }
                "--no-subtitles" => {
                    options.subtitles = false;
                    index += 1;
                    continue;
                }
                "--mute" => {
                    options.mute = true;
                    index += 1;
                    continue;
                }
                "--no-interactions" => {
                    options.interactions = false;
                    index += 1;
                    continue;
                }
                "--headless" => {
                    options.headless = true;
                    index += 1;
                    continue;
                }
                "--cull-report" => {
                    options.cull_report = true;
                    index += 1;
                    continue;
                }
                other => return Err(PlayError::UnknownOption(other.to_string())),
            }
            index += 2;
        }
        let Some(bigfile) = bigfile else {
            return Err(PlayError::MissingArchive);
        };
        options.bigfile = bigfile;
        let asked = unit_given
            || options.headless
            || options.cinematic
            || options.group.is_some()
            || options.scene.is_some()
            || options.cam_path.is_some()
            || options.cutscene.is_some()
            || options.warp_to.is_some()
            || options.warp_cycle.is_some()
            || options.clip_inspect.is_some()
            || !options.clip_assign.is_empty();
        options.title = !asked;
        if options.group.is_some() && unit_given {
            return Err(PlayError::UnitAndGroup);
        }
        if options.route.is_some() && (!options.headless || options.input_script.is_some()) {
            return Err(PlayError::RouteAlone);
        }
        if options.input_script.is_some() && !options.headless {
            return Err(PlayError::InputScriptRequiresHeadless);
        }
        if options.cull_report && !options.headless {
            return Err(PlayError::CullReportRequiresHeadless);
        }
        if !options.clip_assign.is_empty() {
            if options.clip_inspect.is_some() {
                return Err(PlayError::ClipAssignWithInspect);
            }
            if options.sra_dir.is_none() {
                return Err(PlayError::ClipAssignRequiresSraDir);
            }
        }
        if options.clip_inspect.is_some() {
            if options.headless {
                return Err(PlayError::ClipInspectRequiresWindow);
            }
            if options.sra_dir.is_none() {
                return Err(PlayError::ClipInspectRequiresSraDir);
            }
        }
        // World-warp selectors. `--warp-at` is a fixed-tick schedule (headless
        // only); `--warp-cycle` is the windowed browse tool; the selectors are
        // mutually exclusive and cannot ride on the scripted or clip-assign
        // diagnostics, which own their own output contracts.
        if options.warp_to.is_some() && !options.warp_at.is_empty() {
            return Err(PlayError::WarpConflict {
                detail: "--warp-to and --warp-at are mutually exclusive; use --warp-at TICK:UNIT for a scheduled swap".to_string(),
            });
        }
        if options.warp_cycle.is_some()
            && (options.warp_to.is_some() || !options.warp_at.is_empty())
        {
            return Err(PlayError::WarpConflict {
                detail: "--warp-cycle cannot be combined with --warp-to or --warp-at".to_string(),
            });
        }
        if !options.warp_at.is_empty() && !options.headless {
            return Err(PlayError::WarpAtRequiresHeadless);
        }
        if !options.interact_at.is_empty() && !options.headless {
            return Err(PlayError::InteractAtRequiresHeadless);
        }
        if options.cam_path.is_some() && options.group.is_some() {
            return Err(PlayError::CamPathWithGroup);
        }
        if options.cam_path.is_some()
            && (options.warp_to.is_some()
                || !options.warp_at.is_empty()
                || options.warp_cycle.is_some())
        {
            return Err(PlayError::CamPathWithWarp);
        }
        // `--cinematic` chains one loaded unit's campaths, so it shares the
        // camera-path constraints and cannot be combined with `--cam-path`.
        if options.cinematic && options.cam_path.is_some() {
            return Err(PlayError::CinematicWithCamPath);
        }
        if options.cinematic && options.group.is_some() {
            return Err(PlayError::CinematicWithGroup);
        }
        if options.cinematic
            && (options.warp_to.is_some()
                || !options.warp_at.is_empty()
                || options.warp_cycle.is_some())
        {
            return Err(PlayError::CinematicWithWarp);
        }
        // `--cutscene` implies the cinematic camera, so it owns the same one
        // loaded unit and cannot ride on another camera source or a swap.
        if options.cutscene.is_some() {
            if options.cinematic {
                return Err(PlayError::CutsceneWithCinematic);
            }
            if options.cam_path.is_some() {
                return Err(PlayError::CutsceneWithCamPath);
            }
            if options.group.is_some() {
                return Err(PlayError::CutsceneWithGroup);
            }
            if options.warp_to.is_some()
                || !options.warp_at.is_empty()
                || options.warp_cycle.is_some()
            {
                return Err(PlayError::CutsceneWithWarp);
            }
        }
        if options.warp_cycle.is_some() && (options.headless || !options.clip_assign.is_empty()) {
            return Err(PlayError::WarpCycleRequiresWindow);
        }
        if options.has_warp_schedule() && options.input_script.is_some() {
            return Err(PlayError::WarpConflict {
                detail: "--input-script cannot be combined with a warp schedule".to_string(),
            });
        }
        if options.has_warp_schedule() && !options.clip_assign.is_empty() {
            return Err(PlayError::WarpConflict {
                detail: "--clip-assign cannot be combined with a warp schedule".to_string(),
            });
        }
        // `--clip-assign` is a windowless one-shot, so it resolves ticks like
        // the headless path even when the caller omits `--headless`.
        if options.headless || !options.clip_assign.is_empty() {
            if options.ticks.is_none() {
                options.ticks = Some(60);
            }
            if options.ticks == Some(0) {
                return Err(PlayError::ZeroTicksHeadless);
            }
            if let Some(script) = &options.input_script {
                // The script always runs to its own end; `--ticks` may only
                // extend the idle tail, never truncate the sequence.
                let script_ticks = u32::try_from(script.total_ticks()).unwrap_or(u32::MAX);
                options.ticks = Some(options.ticks.unwrap_or(0).max(script_ticks));
            }
        }
        Ok(options)
    }
}

/// The probe's default label store, resolved at runtime from the environment.
fn default_labels_store() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map_or_else(
            || PathBuf::from(".sr1_clip_labels.json"),
            |home| Path::new(&home).join(".sr1_clip_labels.json"),
        )
}

fn value<'a>(
    args: &'a [String],
    index: usize,
    option: &'static str,
) -> Result<&'a str, PlayError> {
    args.get(index + 1)
        .map(String::as_str)
        .ok_or(PlayError::MissingValue(option))
}

fn clip_value(
    args: &[String],
    index: usize,
    option: &'static str,
) -> Result<usize, PlayError> {
    let raw = value(args, index, option)?;
    raw.parse::<usize>()
        .map_err(|_| PlayError::InvalidClip(raw.to_string()))
}

/// Typed `--play` failures. `main` prints each one and exits 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayError {
    Experience(String),
    UnknownOption(String),
    MissingValue(&'static str),
    BadScene(String),
    MissingArchive,
    UnitAndGroup,
    InvalidTicks(String),
    InvalidTime(String),
    ZeroTicksHeadless,
    InvalidCamera(String),
    InvalidAnimFps(String),
    InvalidClip(String),
    InvalidInputScript(String),
    RouteAlone,
    InputScriptRequiresHeadless,
    CullReportRequiresHeadless,
    ClipInspectRequiresWindow,
    ClipInspectRequiresSraDir,
    InvalidClipAssign {
        spec: String,
        reason: String,
    },
    ClipAssignRequiresSraDir,
    ClipAssignWithInspect,
    InvalidPlayerPos(String),
    InvalidAbilities(String),
    InvalidCamDistance(String),
    InvalidCamHeight(String),
    InvalidWarpAt(String),
    InvalidWarpCycle(String),
    WarpAtRequiresHeadless,
    WarpCycleRequiresWindow,
    WarpConflict { detail: String },
    InvalidInteractAt(String),
    InteractAtRequiresHeadless,
    InvalidCamPath(String),
    CamPathWithGroup,
    CamPathWithWarp,
    CinematicWithCamPath,
    CinematicWithGroup,
    CinematicWithWarp,
    CutsceneWithCinematic,
    CutsceneWithCamPath,
    CutsceneWithGroup,
    CutsceneWithWarp,
}

impl fmt::Display for PlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownOption(option) => write!(f, "unknown option '{option}' for --play"),
            Self::MissingValue(option) => write!(f, "option '{option}' needs a value"),
            Self::BadScene(value) => write!(f, "invalid value '{value}' for --scene: expected a number such as 6"),
            Self::Experience(error) => write!(f, "the experience does not load: {error}"),
            Self::MissingArchive => write!(f, "--play requires --bigfile <BIGFILE.DAT>"),
            Self::UnitAndGroup => write!(
                f,
                "--unit and --group are mutually exclusive: pass one of them"
            ),
            Self::InvalidTime(raw) => write!(f, "--time: {raw} is not HH:MM"),
            Self::InvalidTicks(value) => write!(
                f,
                "invalid value '{value}' for --ticks: expected a non-negative integer"
            ),
            Self::ZeroTicksHeadless => write!(
                f,
                "invalid value '0' for --ticks: expected a positive integer in headless mode"
            ),
            Self::InvalidCamera(value) => write!(
                f,
                "invalid value '{value}' for --camera: expected orbit, fly or player"
            ),
            Self::InvalidAnimFps(value) => write!(
                f,
                "invalid value '{value}' for --anim-fps: expected an integer in 1..=240"
            ),
            Self::InvalidClip(value) => write!(
                f,
                "invalid value '{value}' for a clip option: expected a non-negative integer"
            ),
            Self::InvalidInputScript(value) => write!(
                f,
                "invalid value '{value}' for --input-script: expected button:ticks pairs such as forward:60"
            ),
            Self::RouteAlone => write!(
                f,
                "--route requires --headless and goes without --input-script: its plan has the input"
            ),
            Self::InputScriptRequiresHeadless => write!(
                f,
                "--input-script requires --headless: the diagnostic is a fixed-tick run"
            ),
            Self::CullReportRequiresHeadless => write!(
                f,
                "--cull-report requires --headless: the diagnostic is a fixed-tick run"
            ),
            Self::ClipInspectRequiresWindow => write!(
                f,
                "--clip-inspect requires a window: it cannot run with --headless"
            ),
            Self::ClipInspectRequiresSraDir => write!(
                f,
                "--clip-inspect requires --sra-dir <DIR>: it inspects per-actor .SRA files"
            ),
            Self::InvalidClipAssign { spec, reason } => write!(
                f,
                "invalid value '{spec}' for --clip-assign: {reason}"
            ),
            Self::ClipAssignRequiresSraDir => write!(
                f,
                "--clip-assign requires --sra-dir <DIR>: it validates against per-actor .SRA files"
            ),
            Self::ClipAssignWithInspect => write!(
                f,
                "--clip-assign cannot be combined with --clip-inspect: one records non-interactively, the other is interactive"
            ),
            Self::InvalidAbilities(value) => write!(f, "invalid value '{value}' for --abilities: expected bits in hexadecimal"),
            Self::InvalidPlayerPos(value) => write!(
                f,
                "invalid value '{value}' for --player-pos: expected X,Y,Z integers"
            ),
            Self::InvalidCamDistance(value) => write!(
                f,
                "invalid value '{value}' for --cam-distance: expected a number in 100..=5000"
            ),
            Self::InvalidCamHeight(value) => write!(
                f,
                "invalid value '{value}' for --cam-height: expected a number in 0..=5000"
            ),
            Self::InvalidWarpAt(value) => write!(
                f,
                "invalid value '{value}' for --warp-at: expected TICK:UNIT such as 60:cathy28 ({value})"
            ),
            Self::InvalidWarpCycle(value) => write!(
                f,
                "invalid value '{value}' for --warp-cycle: expected a comma-separated list of unit names"
            ),
            Self::WarpAtRequiresHeadless => write!(
                f,
                "--warp-at requires --headless: the schedule is a fixed-tick run"
            ),
            Self::WarpCycleRequiresWindow => write!(
                f,
                "--warp-cycle requires a window: it is the interactive G-key browse tool"
            ),
            Self::WarpConflict { detail } => write!(f, "{detail}"),
            Self::InvalidInteractAt(message) => {
                write!(f, "invalid --interact-at: {message}")
            }
            Self::InteractAtRequiresHeadless => write!(
                f,
                "--interact-at requires --headless: the schedule is a fixed-tick run"
            ),
            Self::InvalidCamPath(value) => write!(
                f,
                "invalid value '{value}' for --cam-path: expected a non-negative integer"
            ),
            Self::CamPathWithGroup => write!(
                f,
                "--cam-path requires one loaded unit: it cannot be combined with --group"
            ),
            Self::CamPathWithWarp => write!(
                f,
                "--cam-path cannot be combined with a warp schedule: the camera path belongs to the loaded unit"
            ),
            Self::CinematicWithCamPath => write!(
                f,
                "--cinematic and --cam-path are mutually exclusive: pick one camera source"
            ),
            Self::CinematicWithGroup => write!(
                f,
                "--cinematic requires one loaded unit: it cannot be combined with --group"
            ),
            Self::CinematicWithWarp => write!(
                f,
                "--cinematic cannot be combined with a warp schedule: the chain belongs to the loaded unit"
            ),
            Self::CutsceneWithCinematic => write!(
                f,
                "--cutscene and --cinematic are mutually exclusive: --cutscene already plays the cinematic camera"
            ),
            Self::CutsceneWithCamPath => write!(
                f,
                "--cutscene and --cam-path are mutually exclusive: pick one camera source"
            ),
            Self::CutsceneWithGroup => write!(
                f,
                "--cutscene requires one loaded unit: it cannot be combined with --group"
            ),
            Self::CutsceneWithWarp => write!(
                f,
                "--cutscene cannot be combined with a warp schedule: the scene belongs to the loaded unit"
            ),
        }
    }
}

impl std::error::Error for PlayError {}

/// Runtime failure of a real run. `exit_code` is the process code `main` uses.
#[derive(Debug)]
pub enum RunError {
    MissingTextures,
    /// A world load or parse failure: fail with exit code 2.
    World(WorldError),
    Scene(String),
    /// A clip index outside the decoded set: a typed option error.
    Clip(crate::sra::ClipError),
    /// A missing or undecodable texture page: fail fast with exit code 2.
    Texture(String),
    /// An unreadable asset archive during headless boot: fail with exit code 2.
    Asset(String),
    Window(String),
    /// A `--clip-assign` file/clip that the resolved actor set cannot satisfy.
    ClipAssign(String),
    /// Engine invariant violated (tracker full, corrupt arena, impossible
    /// state). Exit code 4.
    Invariant(String),
    /// A world-swap target the archive does not carry, with a few valid names.
    WarpUnitNotFound { name: String, examples: Vec<String> },
    /// `--cam-path` could not resolve or decode the selected campath.
    CamPath(String),
    /// `--cinematic` could not resolve or decode the chained campaths.
    Cinematic(String),
    /// `--cutscene` could not resolve the scene's voice timeline.
    Cutscene(String),
}

impl RunError {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::World(_) | Self::Texture(_) | Self::Asset(_) => 2,
            Self::Invariant(_) => 4,
            _ => 1,
        }
    }

    fn scene(error: crate::engine::scene::SceneError) -> Self {
        if error.is_texture() {
            Self::Texture(error.to_string())
        } else {
            Self::Scene(error.to_string())
        }
    }

    /// Map a frame-driver failure to its process exit class.
    ///
    /// T8 left this pending: a full tracker is an engine invariant (exit 4),
    /// never a generic runtime failure.
    pub(super) fn engine(error: FrameError) -> Self {
        match error {
            FrameError::Tracker(inner) => Self::Invariant(inner.to_string()),
        }
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingTextures => write!(
                f,
                "--play without --headless requires --textures <TEXTURES.BIG>"
            ),
            Self::World(error) => write!(f, "{error}"),
            Self::Scene(detail) => write!(f, "cannot build the render scene: {detail}"),
            Self::Clip(error) => write!(f, "{error}"),
            Self::Texture(detail) => write!(f, "cannot decode texture page: {detail}"),
            Self::Asset(detail) => write!(f, "cannot read the asset archive: {detail}"),
            Self::Window(detail) => write!(f, "cannot open the play window: {detail}"),
            Self::ClipAssign(detail) => write!(f, "{detail}"),
            Self::Invariant(detail) => write!(f, "engine invariant failed: {detail}"),
            Self::WarpUnitNotFound { name, examples } => {
                if examples.is_empty() {
                    write!(f, "warp target unit '{name}' was not found in the archive")
                } else {
                    write!(
                        f,
                        "warp target unit '{name}' was not found in the archive; valid examples: {}",
                        examples.join(", ")
                    )
                }
            }
            Self::CamPath(detail) => write!(f, "--cam-path: {detail}"),
            Self::Cinematic(detail) => write!(f, "--cinematic: {detail}"),
            Self::Cutscene(detail) => write!(f, "--cutscene: {detail}"),
        }
    }
}

impl std::error::Error for RunError {}

/// Engine entry point.
///
/// The world and the static scene are loaded before a window exists. Headless
/// runs use [`NullBackend`] and a fixed tick sequence; windowed runs validate
/// every texture page used by the initial scene and only then create the winit
/// event loop.
pub fn run(options: &PlayOptions) -> Result<(), RunError> {
    // `--clip-assign` records labels and exits; it never needs a window, so a
    // caller can make the measurement without passing `--headless` at all.
    let windowless = options.headless || !options.clip_assign.is_empty();
    if !windowless && options.textures.is_none() {
        return Err(RunError::MissingTextures);
    }

    let world = match &options.group {
        Some(prefix) => World::load_group(&options.bigfile, prefix),
        None => World::load_with(&options.bigfile, &options.unit, options.experience.clone()),
    }
    .map_err(RunError::World)?;
    let camera_path = match options.cam_path {
        Some(index) => Some(load_camera_path(&world, &options.bigfile, index)?),
        None => None,
    };
    let cinematic = if options.cinematic {
        Some(load_cinematic(&world, &options.bigfile)?)
    } else {
        None
    };
    cutscene::speak(&options.lang);
    // The cutscene's dialogue is read from the install beside the archive; its
    // camera is exactly the `--cinematic` chain of the same loaded unit.
    let root = options
        .bigfile
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let cutscene_timeline = match &options.cutscene {
        Some(token) => {
            let timeline = match crate::engine::script_voice::load(root, &world, &options.bigfile, token, &options.lang)
                .map_err(|error| RunError::Cutscene(error.to_string()))?
            {
                Some(timeline) => timeline,
                None => Cutscene::load(root, token, &options.lang).map_err(|error| RunError::Cutscene(error.to_string()))?,
            };
            Some(timeline)
        }
        None => None,
    };
    let cutscene_camera = match &cutscene_timeline {
        Some(timeline) => Some(load_scene_camera(&world, &options.bigfile, &timeline.token, &options.lang)?),
        None => None,
    };
    let script_anim = match &options.cutscene {
        Some(token) => crate::engine::script_anim::load(root, &world, &options.bigfile, token, &options.lang)
            .ok()
            .flatten(),
        None => None,
    };
    let textures = if windowless {
        None
    } else {
        options.textures.as_deref()
    };
    let (mut assets, bank) =
        SceneAssets::load(&options.bigfile, &world.level, textures).map_err(RunError::scene)?;
    let mut frame = new_frame(world, options, &mut assets);
    frame.give_abilities(options.abilities);
    if let Some(position) = options.player_pos {
        // Test aid: override the authored record before the first tick. The
        // result is still a pure function of the same argv.
        frame.start_player(position);
    }
    let animation = if windowless {
        None
    } else {
        match options.sra.as_deref() {
            Some(path) => {
                let bytes = std::fs::read(path).map_err(|error| {
                    RunError::Asset(format!("cannot read {}: {error}", path.display()))
                })?;
                let slots = assets.bone_count(PLAYER_NAME).ok_or_else(|| {
                    RunError::Scene(format!(
                        "cannot resolve the player model '{PLAYER_NAME}' for --sra"
                    ))
                })?;
                let animation = crate::sra::SraAnimation::load(bytes, slots).map_err(RunError::Scene)?;
                Some(assets.fitted(animation, PLAYER_NAME))
            }
            None => None,
        }
    };
    let clip_selector = match &animation {
        Some(animation) => {
            let selection = options
                .clip_selection(animation.clip_count())
                .map_err(RunError::Clip)?;
            let landing_ticks = selection.map.landing_window(animation);
            Some(ClipSelector::new(selection, landing_ticks))
        }
        None => None,
    };

    if windowless {
        let ticks = options.ticks.unwrap_or(60);
        if let Some(plan) = &options.route {
            return run_route(frame, plan, options, &mut assets);
        }
        if let Some(script) = &options.input_script {
            return run_scripted(
                frame,
                script,
                ticks,
                options,
                &mut assets,
                camera_path.as_ref(),
                cinematic.as_ref(),
                cutscene_timeline.as_ref(),
            );
        }
        if options.has_warp_schedule() {
            return run_headless_warp(frame, ticks, options, &mut assets);
        }
        return run_headless(
            frame,
            ticks,
            options,
            &mut assets,
            camera_path.as_ref(),
            cinematic.as_ref(),
            cutscene_timeline.as_ref(),
            cutscene_camera.as_ref(),
            script_anim.as_ref(),
        );
    }

    run_windowed(
        frame,
        assets,
        bank.expect("windowed mode requested textures"),
        options,
        animation,
        clip_selector,
        camera_path,
        cinematic,
        cutscene_timeline,
        cutscene_camera,
        script_anim,
    )
}

/// Authored frames per engine tick.
///
/// The spline sampler advances `timeMult = 0x1000` per authored frame, and one
/// authored frame is 1/30 s (`docs/notes/realm-morph.md`,
/// `docs/notes/monster-animation.md`, `docs/notes/player-physics.md`), while the
/// engine ticks at 60 Hz. One authored frame is therefore two ticks.
///
/// INFERRED for campath: its `+0x38` block is not read per frame
/// (`docs/notes/campath-consumer.md`), so playback goes through the generic
/// spline sampler, which is the clock above. A capture is the only way to
/// confirm the step, and the camera runs at half speed if the step is one.
const TICKS_PER_AUTHORED_FRAME: u32 = 2;

/// The authored frame a tick falls in.
fn authored_frame(tick: u32) -> u32 {
    tick / TICKS_PER_AUTHORED_FRAME
}

/// The `--cam-path` camera: one decoded campath and the placed position to
/// fall back to when the block is empty.
struct CampathCamera {
    index: usize,
    keys: usize,
    duration: u32,
    campath: Campath,
    fallback: [f32; 3],
}

impl CampathCamera {
    /// The camera position at `tick`. An empty spline holds the placed
    /// position; a one-key spline holds its only key.
    fn eye(&self, tick: u32) -> [f32; 3] {
        self.campath
            .position_at(authored_frame(tick))
            .unwrap_or(self.fallback)
    }

    /// The exact headless diagnostic line: integer world positions, with the
    /// authored duration in frames and the engine duration in ticks.
    fn line(&self, tick: u32) -> String {
        let position = self.eye(tick);
        format!(
            "campath index={} keys={} frames={} ticks={} tick={} pos={},{},{}",
            self.index,
            self.keys,
            self.duration,
            self.duration * TICKS_PER_AUTHORED_FRAME,
            tick,
            position[0].round() as i64,
            position[1].round() as i64,
            position[2].round() as i64,
        )
    }
}

/// Resolve the N-th placed campath of the loaded unit and decode its spline.
///
/// The bytes are read through the same [`crate::level_edit::UnitSource`] that
/// built the world, so an experience's edits and a loose unit both resolve the
/// spline the world was seeded from. A unit with no campath, an index out of
/// range, a zero `+0x38` offset and every malformed block are typed
/// [`RunError::CamPath`] failures.
fn load_camera_path(
    world: &World,
    bigfile: &Path,
    index: usize,
) -> Result<CampathCamera, RunError> {
    let placement = campath_placement(world, index)?;
    let bytes = world
        .level
        .source
        .bytes(bigfile)
        .map_err(|error| RunError::Asset(error.to_string()))?;
    let unit = crate::level::parse_pcm_bytes(&bytes)
        .map_err(|error| RunError::Asset(error.to_string()))?;
    let data = bytes.get(unit.structure.data_base..).unwrap_or(&[]);
    let campath = Campath::parse(data, placement.spline_offset).map_err(|error| {
        RunError::CamPath(format!(
            "unit '{}' campath {index} (placed record {}): {error}",
            world.level.name, placement.index
        ))
    })?;
    Ok(CampathCamera {
        index,
        keys: campath.keys.len(),
        duration: campath.duration(),
        campath,
        fallback: placement.position.map(f32::from),
    })
}

/// Select the N-th placed campath. A unit with none and an index past the end
/// are distinct, clear errors, never a panic.
fn campath_placement(
    world: &World,
    index: usize,
) -> Result<crate::level::CampathPlacement, RunError> {
    let count = world.campaths.len();
    match world.campaths.get(index).copied() {
        Some(placement) => Ok(placement),
        None if count == 0 => Err(RunError::CamPath(format!(
            "unit '{}' places no campath object; --cam-path {index} cannot resolve",
            world.level.name
        ))),
        None => Err(RunError::CamPath(format!(
            "unit '{}' places {count} campath object(s); --cam-path {index} is out of range",
            world.level.name
        ))),
    }
}

/// One playable campath in a `--cinematic` chain.
///
/// `start_tick` is where the track begins on the chain's global timeline and
/// `duration_ticks` is the authored frame duration converted to engine ticks.
#[derive(Debug)]
struct CinematicTrack {
    campath: Campath,
    start_tick: u64,
    duration_frames: u32,
    duration_ticks: u64,
}

/// The `--cinematic` camera: every playable campath of one unit, chained in
/// placed order.
///
/// The chain is our own construction, not the original sequence: the level data
/// carries no link between campath records (`docs/notes/campath-format.md`
/// section 5), so the order is placed order and the sequencing is INFERRED.
#[derive(Debug)]
struct CinematicCamera {
    tracks: Vec<CinematicTrack>,
    total_ticks: u64,
}

impl CinematicCamera {
    /// Build the chain from decoded campaths in placed order.
    ///
    /// Empty tracks (zero keys) are skipped and consume no ticks. `None` when
    /// every campath is empty: there is no camera move to play.
    fn from_campaths(campaths: Vec<Campath>) -> Option<Self> {
        let mut tracks = Vec::new();
        let mut start = 0u64;
        for campath in campaths {
            if campath.keys.is_empty() {
                continue;
            }
            let duration_frames = campath.duration();
            let duration_ticks = u64::from(duration_frames) * u64::from(TICKS_PER_AUTHORED_FRAME);
            tracks.push(CinematicTrack {
                campath,
                start_tick: start,
                duration_frames,
                duration_ticks,
            });
            start = start.saturating_add(duration_ticks);
        }
        (!tracks.is_empty()).then_some(Self { tracks, total_ticks: start })
    }

    /// The track active at `tick`.
    ///
    /// A track owns ticks `[start, start + duration]`, so the tick exactly at a
    /// track's end still shows its last sample and the next track starts one
    /// tick later. Past the last track the final track stays selected.
    fn track_index(&self, tick: u64) -> usize {
        for (index, track) in self.tracks.iter().enumerate() {
            if tick <= track.start_tick.saturating_add(track.duration_ticks) {
                return index;
            }
        }
        self.tracks.len() - 1
    }

    /// The camera position at `tick`, evaluated on the active track's local
    /// authored frame so each move keeps its own geometry.
    fn eye(&self, tick: u64) -> [f32; 3] {
        let track = &self.tracks[self.track_index(tick)];
        let local = tick.saturating_sub(track.start_tick);
        let frame = u32::try_from(local / u64::from(TICKS_PER_AUTHORED_FRAME)).unwrap_or(u32::MAX);
        track.campath.position_at(frame).unwrap_or([0.0; 3])
    }

    /// The exact headless diagnostic line.
    fn line(&self, tick: u64) -> String {
        let index = self.track_index(tick);
        let track = &self.tracks[index];
        let position = self.eye(tick);
        format!(
            "cinematic tracks={} index={} frames={} ticks={} tick={} pos={},{},{}",
            self.tracks.len(),
            index,
            track.duration_frames,
            self.total_ticks,
            tick,
            position[0].round() as i64,
            position[1].round() as i64,
            position[2].round() as i64,
        )
    }
}

/// The camera a `--cutscene` runs on: the unit's armed script camera when it
/// has one, else the measured shot list (`crate::engine::shot`), else the
/// campath chain.
enum SceneCamera {
    Shots(ShotCamera),
    Script(ScriptCamera),
    Chain(CinematicCamera),
}

impl SceneCamera {
    /// Whether this camera is in charge at `tick`: the script camera waits
    /// until its mode-5 event fires; the shot list and chain are always on.
    fn active(&self, tick: u64) -> bool {
        match self {
            Self::Shots(_) | Self::Chain(_) => true,
            Self::Script(script) => script.active(tick),
        }
    }

    /// The camera eye at `tick` on the cutscene clock.
    fn eye(&self, tick: u64) -> [f32; 3] {
        match self {
            Self::Shots(shots) => shots.eye(tick),
            Self::Script(script) => script.eye(tick),
            Self::Chain(chain) => chain.eye(tick),
        }
    }

    /// The camera roll angle in degrees at `tick` (0 when not scripted).
    fn roll(&self, tick: u64) -> f32 {
        match self {
            Self::Script(script) => script.roll(tick),
            Self::Shots(_) | Self::Chain(_) => 0.0,
        }
    }

    /// The point the camera looks at. A shot keeps its authored direction for
    /// the whole window, including a still one; the script camera reads its
    /// look spline; the chain looks at its next sample and freezes the eye
    /// once the scene has ended.
    fn target(&self, tick: u64, ended: bool) -> [f32; 3] {
        match self {
            Self::Shots(shots) => shots.target(tick),
            Self::Script(script) => script.target(tick),
            Self::Chain(chain) => {
                if ended {
                    chain.eye(tick)
                } else {
                    chain.eye(tick.saturating_add(1))
                }
            }
        }
    }
}

/// The camera of one cutscene: the scene's measured shot list when one
/// exists, otherwise the unit's armed script camera when present, otherwise
/// the campath chain of the unit.
fn load_scene_camera(world: &World, bigfile: &Path, token: &str, lang: &str) -> Result<SceneCamera, RunError> {
    if let Some(shots) = ShotCamera::for_scene(&world.level.name, token) {
        return Ok(SceneCamera::Shots(shots));
    }
    match crate::engine::script_camera::load(world, bigfile, lang).map_err(RunError::Cinematic)? {
        Some(script) => return Ok(SceneCamera::Script(script)),
        None => {}
    }
    Ok(SceneCamera::Chain(load_cinematic(world, bigfile)?))
}

/// Decode every placed campath of the loaded unit and chain them in placed
/// order.
///
/// A unit with no campath is a typed [`RunError::Cinematic`]. A record with no
/// block (`+0x38` zero) or an empty block is a dead path: it is skipped and
/// consumes no ticks. Any other malformed block is a typed error naming the
/// placed record, never a panic.
fn load_cinematic(world: &World, bigfile: &Path) -> Result<CinematicCamera, RunError> {
    if world.campaths.is_empty() {
        return Err(RunError::Cinematic(format!(
            "unit '{}' places no campath object; --cinematic cannot resolve",
            world.level.name
        )));
    }
    let bytes = world
        .level
        .source
        .bytes(bigfile)
        .map_err(|error| RunError::Asset(error.to_string()))?;
    let unit = crate::level::parse_pcm_bytes(&bytes)
        .map_err(|error| RunError::Asset(error.to_string()))?;
    let data = bytes.get(unit.structure.data_base..).unwrap_or(&[]);
    let mut campaths = Vec::new();
    for placement in &world.campaths {
        match Campath::parse(data, placement.spline_offset) {
            Ok(campath) => campaths.push(campath),
            Err(CampathError::NoBlock) => continue,
            Err(error) => {
                return Err(RunError::Cinematic(format!(
                    "unit '{}' campath (placed record {}): {error}",
                    world.level.name, placement.index
                )));
            }
        }
    }
    CinematicCamera::from_campaths(campaths).ok_or_else(|| {
        RunError::Cinematic(format!(
            "unit '{}' places no playable campath object; --cinematic cannot resolve",
            world.level.name
        ))
    })
}

/// Headless `--cutscene` observer: one line on every active-line change and
/// once more at the run's final tick.
struct CutsceneTracker<'a> {
    timeline: &'a Cutscene,
    last_index: Option<usize>,
    last_printed_tick: Option<u64>,
    lines: Vec<String>,
}

impl<'a> CutsceneTracker<'a> {
    fn new(timeline: &'a Cutscene) -> Self {
        Self {
            timeline,
            last_index: None,
            last_printed_tick: None,
            lines: Vec::new(),
        }
    }

    /// Record the active line at `tick`, printing when it changes.
    fn observe(&mut self, tick: u64) {
        let elapsed = cutscene::elapsed_ms(tick);
        let Some(index) = self.timeline.started_line_index_at(elapsed) else {
            return;
        };
        if self.last_index != Some(index) {
            self.last_index = Some(index);
            self.push(tick, elapsed);
        }
    }

    /// Print once at the run's final tick when no change landed there.
    fn finish(&mut self, tick: u64) {
        let elapsed = cutscene::elapsed_ms(tick);
        if self.last_printed_tick != Some(tick)
            && self.timeline.started_line_index_at(elapsed).is_some()
        {
            self.push(tick, elapsed);
        }
    }

    fn push(&mut self, tick: u64, elapsed: u64) {
        self.lines.push(self.timeline.diagnostic(tick, elapsed));
        self.last_printed_tick = Some(tick);
    }
}

/// Windowed `--cutscene`: the dialogue clock, the cinematic camera and the
/// optional voice channel.
struct CutsceneApp {
    timeline: Cutscene,
    camera: SceneCamera,
    voice: VoicePlayer,
    last_index: Option<usize>,
    /// First tick at or past the dialogue's end; the camera freezes there.
    end_tick: u64,
}

/// The light of the torch of `frame` that shines, in the player's unit's
/// coordinates: `shift` is where another unit lies.
/// The light of a unit's force bolts, those in the air and the one in his hand, and
/// of the wave of a glyph.
fn force_light(assets: &mut SceneAssets, frame: &FrameState, poses: &[ActorPose], shift: [i32; 3], part: Option<next_rooms::ScreenPart>) -> Vec<Beam> {
    let hand = frame.force_in_hand().zip(frame.player()).and_then(|(age, player)| {
        let pose = poses.iter().find(|pose| pose.actor == player);
        let bones = assets.bone_places(frame.live().get(player).ok()?, pose)?;
        Some((bones.get(crate::player_moves::HAND)?.at, age))
    });
    let all = frame.bolts().iter().filter(|bolt| bolt.kind.is_none() && bolt.thing.is_none() && bolt.over.is_none()).map(|bolt| (bolt.at, bolt.age)).chain(hand);
    let all = all.map(|(at, age)| crate::engine::force::halo(at.map(|side| side as f32), age)).chain(frame.wave_light());
    all.map(|shape| Beam { shape: shape.moved(shift), part }).collect()
}

/// The shadows of Raziel and the monsters of a unit.
fn shadows(assets: &mut SceneAssets, frame: &FrameState, poses: &[ActorPose], shift: [i32; 3], part: impl Fn(LiveId) -> Option<Option<next_rooms::ScreenPart>>) -> Vec<Shadow> {
    let bodies = frame.player().into_iter().chain(frame.monsters().map(|(id, _)| *id));
    let shadow = |id| {
        let part = part(id)?;
        let under = frame.shadow_under(id)?;
        let bones = assets.bones_in_world(frame.live().get(id).ok()?, poses.iter().find(|pose| pose.actor == id))?;
        let [one, other] = under.feet.map(|foot| bones.get(foot).copied());
        Some(Shadow::new([one?, other?], under.floor, part).moved(shift))
    };
    bodies.filter_map(shadow).collect()
}

fn torch_glow(assets: &mut SceneAssets, frame: &FrameState, poses: &[ActorPose], shift: Option<[i32; 3]>, tick: u64) -> Option<Glow> {
    let (torch, light, strength) = frame.shining()?;
    let pose = poses.iter().find(|pose| pose.actor == torch);
    let bones = assets.bones_in_world(frame.live().get(torch).ok()?, pose)?;
    let glow = light.glow(torch, *bones.get(light.bone)?, tick, strength);
    Some(shift.map_or(glow, |shift| glow.from_beside(shift)))
}

impl CutsceneApp {
    fn new(timeline: Cutscene, camera: SceneCamera, voice: VoicePlayer) -> Self {
        let end_tick = cutscene::tick_at_ms(timeline.total_ms());
        Self {
            timeline,
            camera,
            voice,
            last_index: None,
            end_tick,
        }
    }

    /// The camera tick: follow the engine clock while the dialogue runs and
    /// hold the end position once it has ended.
    fn camera_tick(&self, tick: u64) -> u64 {
        tick.min(self.end_tick)
    }

    fn ended(&self, tick: u64) -> bool {
        tick >= self.end_tick
    }

    /// Advance the active voice line from the engine tick. A decode problem is
    /// reported once and playback continues silently.
    fn update(&mut self, tick: u64) {
        let elapsed = cutscene::elapsed_ms(tick);
        if let Some(index) = self.timeline.started_line_index_at(elapsed)
            && self.last_index != Some(index)
        {
            self.last_index = Some(index);
            if let Some(line) = self.timeline.lines.get(index) {
                let end = self
                    .timeline
                    .line_start_ms(index)
                    .unwrap_or(0)
                    .saturating_add(line.duration_ms);
                if elapsed < end {
                    match self.voice.play_line(&line.path) {
                        None => outln!("cutscene audio play tick={tick} line={index} file={}", line.voice),
                        Some(error) => outln!("cutscene audio: {error}"),
                    }
                }
            }
        }
        if self.ended(tick) {
            self.voice.stop();
        }
    }
}

/// The stable one-line headless acceptance contract.
///
/// The field order is part of the contract: `spec.md` states the same line and
/// the integration tests parse it. `digest` is the canonical FNV-1a 64 fold of
/// tick count plus the live-list order, class, position and visibility.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadlessReport {
    pub unit: String,
    pub rooms: usize,
    pub placed: usize,
    pub admitted: usize,
    pub tracked: usize,
    pub skipped_markers: usize,
    pub inert: usize,
    pub unresolved: usize,
    pub live: usize,
    pub ticks: u64,
    pub digest: u64,
}

impl HeadlessReport {
    /// Render the exact contract line, digest as 16 lowercase hex digits.
    pub fn line(&self) -> String {
        format!(
            "engine unit={} rooms={} placed={} admitted={} tracked={} skipped_markers={} inert={} unresolved={} live={} ticks={} digest={:016x}",
            self.unit,
            self.rooms,
            self.placed,
            self.admitted,
            self.tracked,
            self.skipped_markers,
            self.inert,
            self.unresolved,
            self.live,
            self.ticks,
            self.digest,
        )
    }
}

/// The read-only `--cull-report` diagnostic contract.
///
/// Printed as its own line after the acceptance line, so the acceptance
/// contract is unchanged. `visible` counts the live objects whose `visible`
/// flag the last stage-6 pass left set; that is exactly the set the scene
/// copies into draw items. `activated + culled` is the live count at stage-6
/// time, before any spawn queued this tick lands in stage 18.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CullReport {
    pub eye: [i32; 3],
    pub radius: i32,
    pub live: usize,
    pub visible: usize,
    pub activated: usize,
    pub culled: usize,
}

impl CullReport {
    /// Render the exact diagnostic line. Field order is part of the contract.
    pub fn line(&self) -> String {
        format!(
            "cull eye={},{},{} radius={} live={} visible={} activated={} culled={}",
            self.eye[0],
            self.eye[1],
            self.eye[2],
            self.radius,
            self.live,
            self.visible,
            self.activated,
            self.culled,
        )
    }
}

/// Build the diagnostic from the frame state the last tick left behind.
///
/// Pure and read-only: it reads the view, the live arena and the stage-2
/// scratch block and changes nothing.
fn cull_report(frame: &FrameState) -> CullReport {
    let view = frame.view();
    let scratch = frame.scratch();
    CullReport {
        eye: view.eye,
        radius: view.radius,
        live: frame.live().len(),
        visible: frame
            .live()
            .iter()
            .filter(|(_, object)| object.visible)
            .count(),
        activated: scratch.activated(),
        culled: scratch.culled(),
    }
}

/// One-time placed-database counts produced by the headless boot pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SeedCounts {
    placed: usize,
    admitted: usize,
    skipped_markers: usize,
    inert: usize,
    unresolved: usize,
}

/// Shared boot path: seed the live world from the authored placed records.
///
/// Both the headless and the windowed mode call this single function, so the
/// simulated live set and the rendered live set cannot drift. In windowed mode
/// it runs before the initial page check and before [`EventLoop::new`], which
/// means a seed failure is raised while no window or event loop exists.
///
/// The spawn policy decides admission; markers never enter the tracker, inert
/// names are only counted, and an unresolved model is counted rather than
/// spawned. The player is already bound by [`FrameState::new`], so its record is
/// not spawned a second time. Registry order is the placed-array order, which is
/// deterministic.

/// The player's bone a monster's line of sight aims at.
const PLAYER_SIGHT_BONE: usize = 1;

pub(super) fn boot_world(frame: &mut FrameState, bigfile: &Path) -> Result<SeedCounts, RunError> {
    let table = EngineNameTable::documented();
    let source = ImmediateSource::open(bigfile)
        .map_err(|error| RunError::Asset(error.to_string()))?;
    let mut assets = AssetStore::new(source);

    let player_bound = frame.player().is_some();
    let player = frame.player();
    let mut player_profile: Option<ActorProfile> = None;
    let mut player_sight_point = None;
    let mut player_body = None;
    let mut player_moves = None;
    let mut player_facing = None;
    let mut counts = SeedCounts::default();
    use crate::engine::weapons::Weapon;
    use crate::engine::pickups::Pickup;
    use crate::engine::touch::Touch;
    use crate::switch_data::{Fixture, Hazard};
    use crate::engine::updraft::Updraft;
    type Resolved = (bool, Option<ActorProfile>, RenderClass, Option<MonsterAttributes>, Option<Arc<SwitchModel>>, Option<((u32, u32), Shape, Manner, Option<(u16, Arc<Paths>)>, Option<Weapon>, (Option<Arc<Fixture>>, Option<Hazard>, Option<Pickup>, Vec<Updraft>), Touch)>);
    let mut resolved: BTreeMap<String, Resolved> = BTreeMap::new();
    let mut spawns: Vec<(String, RenderClass, [i16; 3], [i16; 3], [i16; 3], Option<ActorProfile>, Option<MonsterSetup>, Option<Switch>, (Option<Mover>, Option<Block>, Option<Weapon>, (Option<Arc<Fixture>>, Option<Hazard>, Option<Pickup>, Option<Updraft>)), (usize, u32, Manner), Touch)> =
        Vec::new();

    let records = frame.world().placed.records_for_boot();
    counts.placed = records.len();
    let paths = &frame.world().paths;
    for (slot, record) in records.iter().enumerate() {
        match table.admit(record) {
            Admission::MarkerOnly => {
                counts.skipped_markers += 1;
                continue;
            }
            Admission::Inert => {
                counts.inert += 1;
                continue;
            }
            Admission::System | Admission::Actor | Admission::BossSpecial | Admission::PlacedModel => {
                counts.admitted += 1;
            }
        }

        let name = &record.name;
        if name.eq_ignore_ascii_case(PLAYER_NAME) {
            // A unit beside the player's has his start, but not him.
            if !player_bound {
                continue;
            }
            // `FrameState::new` already bound the player live object; only its
            // data-keyed actor carrier is still missing. A player model without
            // a container stays a non-actor, exactly like an unresolved spawn.
            let completion = assets
                .load(AssetRequest::for_name(name))
                .map_err(|error| RunError::Asset(error.to_string()))?;
            if let Some(profile) = completion.asset().and_then(|asset| asset.actor.clone()) {
                player_profile = Some(profile);
            }
            player_body = completion.asset().and_then(|asset| asset.body);
            player_sight_point = completion
                .asset()
                .and_then(|asset| crate::object::bone_rest_position(&asset.model, PLAYER_SIGHT_BONE));
            player_moves = completion.asset().and_then(|asset| asset.moves.clone());
            player_facing.get_or_insert(record.rotation[2]);
            continue;
        }

        let (loaded, actor, class, monster, switch, moves) = match resolved.get(name) {
            Some(known) => known.clone(),
            None => {
                let completion = assets
                    .load(AssetRequest::for_name(name))
                    .map_err(|error| RunError::Asset(error.to_string()))?;
                let loaded = completion.is_loaded();
                let asset = completion.asset();
                let actor = asset.and_then(|asset| asset.actor.clone());
                // The class was resolved at load-complete from the captured
                // class-flags word and padded prototype, before the actor
                // profile was parsed. The boot pass must not re-derive it.
                let class = asset.map_or(RenderClass::Unclassified, |asset| asset.class);
                let monster = asset.and_then(|asset| asset.monster.clone());
                if !loaded {
                    counts.unresolved += 1;
                }
                let switch = asset.and_then(|asset| asset.switch.clone());
                let moves = asset.map(|asset| ((asset.header, asset.model.class_flags), asset.shape.clone(), asset.manner, asset.block.clone(), asset.weapon.clone(), (asset.fixture.clone(), asset.hazard, asset.pickup, asset.updrafts.clone()), asset.touch.clone()));
                let known = (loaded, actor, class, monster, switch, moves);
                resolved.insert(name.clone(), known.clone());
                known
            }
        };
        // A monster model's settings combine its variant record with this
        // placement's parameter list (`docs/notes/monster-params.md` §7).
        let monster = monster
            .and_then(|attributes| MonsterSetup::new(&attributes, &record.params))
            .map(|setup| MonsterSetup { facing: i64::from(record.rotation[2]), ..setup });
        if loaded {
            let home = record.position.map(i32::from);
            let manner = Manner { light: record.light_groups, ..moves.as_ref().map_or(Manner::default(), |moves| moves.2) };
            let block = moves.as_ref().and_then(|moves| moves.3.clone().map(|(kind, paths)| Block::new(kind, moves.1.clone()).with_paths(paths)));
            let weapon = moves.as_ref().and_then(|moves| moves.4.clone());
            let touch = moves.as_ref().map(|moves| moves.6.clone()).unwrap_or_default();
            let furnished = moves.as_ref().map_or((None, None, None, None), |moves| {
                let (fixture, hazard, pickup, updrafts) = moves.5.clone();
                (fixture, hazard, pickup, Updraft::placed(&updrafts, &record.params))
            });
            let mover = paths
                .get(&slot)
                .zip(moves)
                .map(|(path, ((header, model), shape, ..))| Mover::new(path.clone(), header, shape, home, record.rotation).with_model(model));
            spawns.push((
                name.clone(),
                class,
                record.position,
                record.rotation,
                record.spectral_offset,
                actor,
                monster,
                switch.map(Switch::new),
                (mover, block, weapon, furnished),
                (slot, record.flags, manner),
                touch,
            ));
        }
    }

    for (name, class, position, rotation, offset, actor, monster, switch, (mover, block, weapon, (fixture, hazard, pickup, updraft)), (slot, flags, manner), touch) in spawns {
        // No record places what is in the hands of a monster.
        let mut arms = Vec::new();
        for &(name, hand) in monster.as_ref().map_or(&[][..], crate::engine::frame::arms::carried) {
            let completion = assets.load(AssetRequest::for_name(name)).map_err(|error| RunError::Asset(error.to_string()))?;
            arms.extend(completion.asset().and_then(|asset| Some((name, hand, asset.weapon.clone()?))));
        }
        frame.queue_spawn_monster(name, Some(class), position, offset, actor, monster);
        frame.furnish_arms(arms);
        frame.furnish_spawn(rotation, switch, mover);
        frame.furnish_block(block);
        frame.furnish_weapon(weapon);
        frame.furnish_fixture(fixture, hazard);
        frame.furnish_updraft(updraft);
        frame.furnish_pickup(pickup);
        frame.furnish_touch(touch);
        frame.cast_spawn(slot, flags, manner);
    }
    // No record places what the monsters leave.
    let mut maggots = [None; 2];
    for (kind, name) in maggots.iter_mut().zip(crate::engine::frame::maggots::NAMES) {
        let completion = assets.load(AssetRequest::for_name(name)).map_err(|error| RunError::Asset(error.to_string()))?;
        *kind = completion.asset().and_then(|asset| Some((asset.pickup?, asset.manner)));
    }
    frame.furnish_maggots(maggots);
    if !frame.world().placed.by_name(crate::engine::zephon::NAME).is_empty() {
        // No record places what he makes in his fight.
        let mut load = |name: &str| -> Result<_, RunError> {
            let completion = assets.load(AssetRequest::for_name(name)).map_err(|error| RunError::Asset(error.to_string()))?;
            Ok(completion.asset().map(|asset| (asset.weapon.clone(), asset.sting.clone())))
        };
        let (egg, sting) = (load(crate::engine::zephon::EGG)?, load(crate::engine::zephon::STING)?);
        frame.furnish_brood(egg.and_then(|egg| egg.0), sting.and_then(|sting| sting.1));
    }
    if let (Some(player), Some(profile)) = (player, player_profile) {
        let _ = frame.attach_actor(player, profile);
    }
    if let Some(body) = player_body {
        frame.set_player_body(body);
    }
    if let Some(point) = player_sight_point {
        frame.set_player_sight_point(point);
    }
    if let Some(moves) = player_moves {
        frame.set_player_moves(moves);
    }
    if let Some(facing) = player_facing {
        frame.face_player(player_movement_yaw(facing));
    }
    frame.set_event_runtime(EventRuntime::load(frame.world(), bigfile));
    Ok(counts)
}

/// Begin with one of the unit's scenes.
fn start_scene(frame: &mut FrameState, scene: Option<i16>) -> Result<(), RunError> {
    match scene {
        Some(scene) => frame.start_scene(scene).map_err(|known| {
            let known: Vec<String> = known.iter().map(|scene| scene.unsigned_abs().to_string()).collect();
            RunError::Scene(format!("{} has no scene {}; its scenes: {}", frame.world().level.name, scene.unsigned_abs(), known.join(", ")))
        }),
        None => Ok(()),
    }
}

/// The world-swap seam: unload the current unit and load `target`, preserving
/// the player.
///
/// This is the single function every warp entry point calls, and the named seam
/// a future object-driven trigger would call. It performs the **complete** swap:
///
/// - loads the target [`World`] (placed records, collision mesh and level
///   identity) through the ordinary [`World::load`] path;
/// - replaces the render room through [`SceneAssets::reload`], clearing the
///   per-name object-mesh cache so no geometry from the old unit survives;
/// - moves the [`FrameState`] into the new world with [`FrameState::enter_unit`],
///   which keeps the bound player's [`crate::engine::live::LiveId`] and the
///   global tick count but releases the old live actors, tracker slots,
///   events, input and CPU scene;
/// - re-seeds the target unit's live actors through the same [`boot_world`] pass
///   a fresh run uses (they materialize at the next stage 18), and re-attaches
///   the player's actor profile;
/// - places the player by [`warp::placement`]: the first `raziel` placed record
///   when present, otherwise the first placed record, otherwise world origin
///   `[0, 0, 0]` — a deterministic fallback, never a guess.
///
/// Per-actor `.SRA` animations are rebuilt by the caller once the new unit's
/// actors are live, because the actor set only materializes in stage 18 of the
/// first tick after the swap (exactly like a fresh boot). Headless rebuilds them
/// after that tick; the window resets `actors_loaded` so its next tick reloads.
///
/// Walking through a doorway uses [`walk_through`] instead: there the player
/// keeps moving rather than being placed.
pub fn swap_unit(
    frame: &mut FrameState,
    assets: &mut SceneAssets,
    bigfile: &Path,
    target: &str,
    reason: WarpReason,
) -> Result<WarpOutcome, RunError> {
    let from = frame.world().level.name.clone();
    let experience = frame.world().level.experience.clone();
    let world = match World::load_with(bigfile, target, experience) {
        Ok(world) => world,
        Err(WorldError::UnitNotFound { name }) => {
            return Err(RunError::WarpUnitNotFound {
                name,
                examples: warp::valid_examples(bigfile),
            });
        }
        Err(error) => return Err(RunError::World(error)),
    };
    let (player, placed_at_spawn) = warp::placement(&world);
    frame.enter_unit(world, player);
    let reason = if placed_at_spawn {
        reason
    } else {
        WarpReason::SpawnMissing
    };
    boot_entered_unit(frame, assets, bigfile, from, reason)
}

/// Follow the player through `door` into the next unit, when there is one.
///
/// The two units meet at the same doorway, so the player's place in the new one
/// is the old place plus the difference between the twins' corners
/// (`docs/notes/unit-doorways.md`). A doorway whose unit or twin does not exist
/// stays shut: the player steps back and the result is `None`. Otherwise it is
/// the console line of the change.
fn walk_through(
    frame: &mut FrameState,
    assets: &mut SceneAssets,
    region: &mut Region,
    rooms: &mut NextRooms,
    bigfile: &Path,
    door: &Doorway,
) -> Result<Option<String>, RunError> {
    let Some(left) = region.cross(frame, assets, bigfile, door)? else { return Ok(None) };
    let unit = &frame.world().level;
    // Both rooms are in sight while he crosses: the one he left stays.
    if !rooms.enter(assets, &left, &region::key(&unit.name)) {
        assets.reload(bigfile, unit).map_err(RunError::scene)?;
    }
    let [x, y, z] = frame.player_position().unwrap_or([0; 3]);
    let reason = WarpReason::Walk.as_str();
    Ok(Some(format!("warp from={left} to={} player={x},{y},{z} reason={reason}", unit.name)))
}

/// The console line for one doorway: the swap, or that it leads nowhere.
fn crossing_line(door: &Doorway, change: Option<&String>) -> String {
    match change {
        Some(line) => line.clone(),
        None => format!("doorway to={},{} closed: no such unit or doorway", door.target, door.target_number),
    }
}

/// Load what the unit the frame just entered needs, and describe the change.
fn boot_entered_unit(
    frame: &mut FrameState,
    assets: &mut SceneAssets,
    bigfile: &Path,
    from: String,
    reason: WarpReason,
) -> Result<WarpOutcome, RunError> {
    let unit = frame.world().level.clone();
    assets.reload(bigfile, &unit).map_err(RunError::scene)?;
    let counts = boot_world(frame, bigfile)?;
    if frame.interactions_enabled() {
        // The swap released the old unit's door meshes; rebuild them for the new
        // placements. The `--interact-at` schedule spans the whole run.
        let base = assets.interaction_collision(frame.world());
        frame.install_interaction_base(base);
    }
    Ok(WarpOutcome {
        from,
        to: unit.name,
        player: frame.player_position().unwrap_or([0; 3]),
        reason,
        placed: counts.placed,
        admitted: counts.admitted,
        skipped_markers: counts.skipped_markers,
        inert: counts.inert,
        unresolved: counts.unresolved,
    })
}

/// One headless warp run: the per-segment acceptance reports and the swaps
/// between them, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WarpRunReport {
    segments: Vec<HeadlessReport>,
    swaps: Vec<WarpOutcome>,
}

impl WarpRunReport {
    /// The console lines in application order: each segment's `warp segment=`
    /// header and contract line, then the swap that leaves it.
    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (index, segment) in self.segments.iter().enumerate() {
            lines.push(format!("warp segment={index} unit={}", segment.unit));
            lines.push(segment.line());
            if let Some(swap) = self.swaps.get(index) {
                lines.push(swap.line());
            }
        }
        lines
    }
}

/// Extend the run to cover every scheduled warp plus one tick, so the last
/// segment always spends at least one tick in its unit.
fn effective_warp_ticks(ticks: u32, schedule: &[ScheduledWarp]) -> u32 {
    let needed = schedule
        .last()
        .map_or(0, |warp| warp.tick.saturating_add(1));
    ticks.max(u32::try_from(needed).unwrap_or(u32::MAX))
}

/// Build one segment's acceptance report from the live frame at its end.
/// `segment_ticks` is the count spent in that unit, so the segments partition
/// the whole run.
fn segment_report(frame: &FrameState, counts: SeedCounts, segment_ticks: u64) -> HeadlessReport {
    HeadlessReport {
        unit: frame.world().level.name.clone(),
        rooms: frame.world().level.rooms,
        placed: counts.placed,
        admitted: counts.admitted,
        tracked: frame.tracker().ready_slots().count(),
        skipped_markers: counts.skipped_markers,
        inert: counts.inert,
        unresolved: counts.unresolved,
        live: frame.live().len(),
        ticks: segment_ticks,
        digest: frame.production_digest(),
    }
}

/// Run the warp schedule over the fixed tick loop and collect the audit lines.
///
/// The warp is a pure function of the tick schedule: a swap scheduled for tick
/// `t` is applied at the start of tick `t`, before stage 1 samples input and
/// before stage 6 culls, so replaying the same argv reproduces the same segments
/// and digests. The initial unit is booted once, and each swap re-boots through
/// [`swap_unit`]; per-actor animations are rebuilt after the first tick of every
/// segment (headless discards them after printing nothing, since they are
/// presentation-only and never enter the digest).
fn headless_warp_plan(
    frame: &mut FrameState,
    ticks: u32,
    options: &PlayOptions,
    assets: &mut SceneAssets,
) -> Result<WarpRunReport, RunError> {
    let schedule = options.headless_warp_schedule();
    let ticks = effective_warp_ticks(ticks, &schedule);
    let mut counts = boot_world(frame, &options.bigfile)?;
    let mut segments = Vec::new();
    let mut swaps = Vec::new();
    let mut segment_start = frame.ticks();
    let mut first_tick_pending = true;
    let mut schedule_index = 0usize;

    for tick in 0..u64::from(ticks) {
        while schedule
            .get(schedule_index)
            .is_some_and(|warp| warp.tick == tick)
        {
            let scheduled = &schedule[schedule_index];
            segments.push(segment_report(
                frame,
                counts,
                frame.ticks() - segment_start,
            ));
            let outcome = swap_unit(
                frame,
                assets,
                &options.bigfile,
                &scheduled.unit,
                scheduled.reason,
            )?;
            counts = SeedCounts {
                placed: outcome.placed,
                admitted: outcome.admitted,
                skipped_markers: outcome.skipped_markers,
                inert: outcome.inert,
                unresolved: outcome.unresolved,
            };
            swaps.push(outcome);
            segment_start = frame.ticks();
            first_tick_pending = true;
            schedule_index += 1;
        }

        frame.cull_to_player();
        frame
            .run_tick(ObjectTick::step(tick))
            .map_err(RunError::engine)?;

        if first_tick_pending {
            // Rebuild the new unit's per-actor animations once its actors are
            // live. Headless discards them; the load itself keeps the rebuild
            // path exercised without touching the digest.
            if options.sra_dir.is_some() {
                let _actors = resolve_actor_animations(frame, assets, options)?;
            }
            first_tick_pending = false;
        }
    }

    segments.push(segment_report(
        frame,
        counts,
        frame.ticks() - segment_start,
    ));
    Ok(WarpRunReport { segments, swaps })
}

/// Production headless warp path: run the plan and print its audit lines.
fn run_headless_warp(
    mut frame: FrameState,
    ticks: u32,
    options: &PlayOptions,
    assets: &mut SceneAssets,
) -> Result<(), RunError> {
    let report = headless_warp_plan(&mut frame, ticks, options, assets)?;
    print_interaction_lines(&mut frame);
    for line in report.lines() {
        outln!("{line}");
    }
    if options.cull_report {
        outln!("{}", cull_report(&frame).line());
    }
    Ok(())
}


/// Run the fixed tick sequence and build the acceptance report.
///
/// Test-only plain variant: the production path is
/// [`headless_run_with_actors`], which runs the same ticks plus the one-time
/// actor load. The digest is the frame's production digest, which folds the
/// canonical world state plus the open interaction state. Any tracker overflow
/// becomes [`RunError::Invariant`] (exit 4).
#[cfg(test)]
fn headless_run(
    frame: &mut FrameState,
    bigfile: &Path,
    ticks: u32,
) -> Result<HeadlessReport, RunError> {
    let counts = boot_world(frame, bigfile)?;
    finish_headless_observed(frame, counts, ticks, 0, &mut |_| {})
}

/// Production headless path: boot, resolve and report per-actor animation, then
/// run the same fixed ticks.
///
/// The boot pass defers its spawns to the post-frame stage, so the first tick is
/// the point where the live list holds every boot actor. Running that tick is
/// not extra work: the remaining ticks start at 1. Loading animation only reads
/// files and never touches `FrameState`, so the digest cannot move.
fn headless_run_with_actors(
    frame: &mut FrameState,
    bigfile: &Path,
    ticks: u32,
    assets: &mut SceneAssets,
    options: &PlayOptions,
    observe: &mut dyn FnMut(&FrameState),
) -> Result<HeadlessReport, RunError> {
    let counts = boot_world(frame, bigfile)?;
    let mut start = 0;
    let mut npc_start = Vec::new();
    if ticks > 0 {
        frame.cull_to_player();
        frame
            .run_tick(ObjectTick::step(0))
            .map_err(RunError::engine)?;
        observe(frame);
        if !options.clip_assign.is_empty() {
            apply_clip_assign(
                options,
                frame,
                assets,
                &default_labels_store(),
                Path::new(PlayOptions::REPO_LABELS_STORE),
            )?;
        }
        let _actors = load_actor_animations(frame, assets, options)?;
        npc_start = npc_positions(frame);
        start = 1;
    }
    let report = finish_headless_observed(frame, counts, ticks, start, observe)?;
    if options.sra_dir.is_some() {
        for line in npc_motion_lines(frame, &npc_start) {
            outln!("{line}");
        }
    }
    Ok(report)
}

/// Where the monsters are before the first tick.
fn npc_positions(frame: &FrameState) -> Vec<(LiveId, String, [i32; 3])> {
    frame
        .live()
        .iter()
        .filter(|(id, object)| {
            Some(*id) != frame.player() && object.class == crate::engine::class::RenderClass::Monster
        })
        .map(|(id, object)| (id, object.name.clone(), object.position))
        .collect()
}

/// One bounded `npc-motion` line per distinct name, comparing start to end.
///
/// This is a diagnostic only: it never enters the acceptance line or the
/// canonical digest, and it is printed only when `--sra-dir` already produces
/// actor diagnostics.
fn npc_motion_lines(
    frame: &FrameState,
    before: &[(LiveId, String, [i32; 3])],
) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut lines = Vec::new();
    for (id, name, start) in before {
        let Ok(object) = frame.live().get(*id) else {
            continue;
        };
        if !seen.insert(name.as_str()) {
            continue;
        }
        let end = object.position;
        let [dx, dy, dz] = [0, 1, 2].map(|axis| end[axis] - start[axis]);
        lines.push(format!("npc-motion name={name} start={},{},{} end={},{},{} dx={dx} dy={dy} dz={dz}", start[0], start[1], start[2], end[0], end[1], end[2]));
    }
    lines
}

/// The fixed-tick tail with a per-tick observer for presentation diagnostics.
fn finish_headless_observed(
    frame: &mut FrameState,
    counts: SeedCounts,
    ticks: u32,
    start: u64,
    observe: &mut dyn FnMut(&FrameState),
) -> Result<HeadlessReport, RunError> {
    for index in start..u64::from(ticks) {
        frame.cull_to_player();
        frame
            .run_tick(ObjectTick::step(index))
            .map_err(RunError::engine)?;
        observe(frame);
    }
    Ok(HeadlessReport {
        unit: frame.world().level.name.clone(),
        rooms: frame.world().level.rooms,
        placed: counts.placed,
        admitted: counts.admitted,
        tracked: frame.tracker().ready_slots().count(),
        skipped_markers: counts.skipped_markers,
        inert: counts.inert,
        unresolved: counts.unresolved,
        live: frame.live().len(),
        ticks: frame.ticks(),
        digest: frame.production_digest(),
    })
}

fn run_headless(
    mut frame: FrameState,
    ticks: u32,
    options: &PlayOptions,
    assets: &mut SceneAssets,
    camera_path: Option<&CampathCamera>,
    cinematic: Option<&CinematicCamera>,
    cutscene: Option<&Cutscene>,
    cutscene_camera: Option<&SceneCamera>,
    script_anim: Option<&ScriptAnim>,
) -> Result<(), RunError> {
    let mut tracker = cutscene.map(CutsceneTracker::new);
    if let Some(tracker) = tracker.as_mut() {
        tracker.observe(0);
    }
    let mut observe = |frame: &FrameState| {
        if let Some(tracker) = tracker.as_mut() {
            tracker.observe(frame.ticks());
        }
    };
    let report = headless_run_with_actors(
        &mut frame,
        &options.bigfile,
        ticks,
        assets,
        options,
        &mut observe,
    )?;
    print_interaction_lines(&mut frame);
    outln!("{}", report.line());
    if options.cull_report {
        outln!("{}", cull_report(&frame).line());
    }
    if let Some(camera) = camera_path {
        let tick = u32::try_from(frame.ticks()).unwrap_or(u32::MAX);
        outln!("{}", camera.line(tick));
    }
    if let Some(cinematic) = cinematic {
        outln!("{}", cinematic.line(frame.ticks()));
    }
    if let Some(SceneCamera::Script(script)) = cutscene_camera
        && script.active(frame.ticks())
    {
        outln!("{}", script.line(frame.ticks()));
    }
    if let Some(anim) = script_anim {
        for cue in &anim.cues {
            outln!("{}", cue.line(&anim.host));
        }
        for cue in &anim.vmo {
            outln!("{}", cue.line());
        }
        for cue in &anim.sounds {
            outln!("{}", cue.line());
        }
    }
    if let Some(mut tracker) = tracker {
        tracker.finish(report.ticks);
        for line in tracker.lines {
            outln!("{line}");
        }
    }
    Ok(())
}

/// Print one `interact` line per activation, in order.
///
/// Called after a run so the audit lines reach the console without changing the
/// acceptance contract or the digest, which already folded the open state.
fn print_interaction_lines(frame: &mut FrameState) {
    for outcome in frame.take_interaction_log() {
        outln!("{}", outcome.line());
    }
}

/// The installed `OBJECT` folder next to the archive, when there is one.
fn clips_beside(bigfile: &Path) -> Option<PathBuf> {
    let folder = bigfile.parent()?.join("OBJECT");
    folder.is_dir().then_some(folder)
}

/// Resolve the per-actor animation set for the current live list.
///
/// Without `--sra-dir` this is an empty set and performs no I/O. The labels
/// stores and the `--sra` exclusion are the same the single-file path uses, so
/// a warp rebuild and a fresh boot resolve the identical set.
fn resolve_actor_animations(
    frame: &FrameState,
    assets: &mut SceneAssets,
    options: &PlayOptions,
) -> Result<ActorAnimations, RunError> {
    if options.sra_dir.is_none() {
        return Ok(ActorAnimations::default());
    }
    let stores = options.labels_store_sources();
    let exclude = options.sra.is_some().then(|| frame.player()).flatten();
    ActorAnimations::load(
        frame,
        assets,
        options.sra_dir.as_deref(),
        &stores,
        exclude,
    )
    .map_err(RunError::Scene)
}

/// Load per-actor animation when `--sra-dir` is active, printing the bounded
/// load-time diagnostic. Without a directory this is an empty set and prints
/// nothing, which keeps the default headless contract identical.
fn load_actor_animations(
    frame: &FrameState,
    assets: &mut SceneAssets,
    options: &PlayOptions,
) -> Result<ActorAnimations, RunError> {
    if options.sra_dir.is_none() {
        return Ok(ActorAnimations::default());
    }
    let actors = resolve_actor_animations(frame, assets, options)?;
    for line in actors.diagnostic_lines() {
        outln!("{line}");
    }
    Ok(actors)
}

/// The stable one-line `--input-script` diagnostic contract.
///
/// `blocked_ticks` counts ticks where the sampled movement axis was non-zero
/// but the committed horizontal delta was zero. That single counter separates
/// "the input never reached the simulation" (low, and the player moves) from
/// "the sweep refused every step" (equal to the moving ticks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovementReport {
    pub ticks: u64,
    pub start: [i32; 3],
    pub end: [i32; 3],
    pub blocked_ticks: u64,
    pub grounded: bool,
    pub player_bound: bool,
}

impl MovementReport {
    /// Render the exact diagnostic line. Field order is part of the contract.
    pub fn line(&self) -> String {
        format!(
            "movement ticks={} start={},{},{} end={},{},{} dx={} dy={} dz={} blocked_ticks={} grounded={} player_bound={}",
            self.ticks,
            self.start[0],
            self.start[1],
            self.start[2],
            self.end[0],
            self.end[1],
            self.end[2],
            self.end[0] - self.start[0],
            self.end[1] - self.start[1],
            self.end[2] - self.start[2],
            self.blocked_ticks,
            u8::from(self.grounded),
            u8::from(self.player_bound),
        )
    }
}

/// The place an eighth of a lap ahead of him on the circle around `place`.
fn ahead_around(place: [i32; 2], far: i32, at: [i32; 3]) -> [i32; 2] {
    let turn = std::f64::consts::FRAC_PI_4.copysign(f64::from(far));
    let way = f64::from(at[1] - place[1]).atan2(f64::from(at[0] - place[0])) + turn;
    let far = f64::from(far).abs();
    [place[0] + (far * way.cos()) as i32, place[1] + (far * way.sin()) as i32]
}

/// Queue one scripted tick's key events before the tick runs.
fn apply_script_tick(frame: &mut FrameState, script: &InputScript, tick: u64) {
    for event in script.events_at(tick) {
        frame.queue_input(event);
    }
    match script.step_at(tick) {
        Some((_, step, _)) => steer(frame, step),
        None => frame.set_stick([0; 2]),
    }
}

/// Turn his look and push the stick as this step asks, for one tick.
pub(super) fn steer(frame: &mut FrameState, step: &ScriptStep) {
    frame.turn_look(step.look[0], step.look[1]);
    let place = step.toward.and_then(|goal| match goal {
        Goal::Place(place) => Some(place),
        Goal::Around(place, far) => frame.player_position().map(|at| ahead_around(place, far, at)),
        Goal::Enemy => frame.nearest_monster().map(|(at, _)| [at[0], at[1]]),
    });
    let stick = place.map_or([0; 2], |place| frame.stick_to(place));
    frame.set_stick(stick);
}

/// Run `ticks` fixed steps with `script` applied from tick 0 and measure the
/// player's committed movement. `each_tick` runs after each one, with the doorway the
/// player walked through, if any; the function itself does no I/O.
pub fn run_script_ticks(
    frame: &mut FrameState,
    script: &InputScript,
    ticks: u64,
    each_tick: &mut dyn FnMut(&mut FrameState, Option<&Doorway>) -> Result<(), RunError>,
) -> Result<MovementReport, RunError> {
    let start = frame.player_position().unwrap_or([0; 3]);
    let mut blocked_ticks = 0u64;
    for index in 0..ticks {
        let before = frame.player_position();
        apply_script_tick(frame, script, index);
        frame.cull_to_player();
        frame
            .run_tick(ObjectTick::step(index))
            .map_err(RunError::engine)?;
        let after = frame.player_position();
        let [right, forward] = frame.current_input().move_axis();
        if (right != 0 || forward != 0)
            && let (Some(before), Some(after)) = (before, after)
            && after[0] == before[0]
            && after[1] == before[1]
        {
            blocked_ticks = blocked_ticks.saturating_add(1);
        }
        let door = frame.take_crossing();
        each_tick(frame, door.as_ref())?;
    }
    Ok(MovementReport {
        ticks: frame.ticks(),
        start,
        end: frame.player_position().unwrap_or(start),
        blocked_ticks,
        grounded: frame.player_grounded(),
        player_bound: frame.player().is_some(),
    })
}

/// After a tick without a window: go through the doorway, and load the units around.
/// Returns what the crossing changed.
pub(super) fn pass_tick(
    frame: &mut FrameState,
    assets: &mut SceneAssets,
    region: &mut Region,
    bigfile: &Path,
    door: Option<&Doorway>,
) -> Result<Option<String>, RunError> {
    let change = match door {
        Some(door) => walk_through(frame, assets, region, &mut NextRooms::default(), bigfile, door)?,
        None => None,
    };
    while region.load_next(frame, assets, bigfile, 1)? {}
    Ok(change)
}

/// Find the way of a `--route` plan, and print it as a script.
fn run_route(mut frame: FrameState, plan: &Path, options: &PlayOptions, assets: &mut SceneAssets) -> Result<(), RunError> {
    let text = std::fs::read_to_string(plan).map_err(|error| RunError::Asset(format!("cannot read {}: {error}", plan.display())))?;
    let legs = route::parse(&text).map_err(RunError::Asset)?;
    let memory = saved_game(options)?;
    boot_saved(&mut frame, &options.bigfile, &memory)?;
    start_scene(&mut frame, options.scene)?;
    let game = Game::new(frame, Region::of(memory.unwrap_or_default()));
    let (game, whole) = route::follow_in_archive(game, &legs, assets, &options.bigfile, &mut |line| outln!("{line}"))?;
    outln!("script={}", game.script());
    outln!("{}", realm_line(&game.frame));
    if let Some(file) = &options.write_save {
        game.region.remember(&game.frame).save(file).map_err(|error| RunError::Asset(error.to_string()))?;
    }
    outln!("route {}", if whole { "done" } else { "stuck" });
    Ok(())
}

fn run_scripted(
    mut frame: FrameState,
    script: &InputScript,
    ticks: u32,
    options: &PlayOptions,
    assets: &mut SceneAssets,
    camera_path: Option<&CampathCamera>,
    cinematic: Option<&CinematicCamera>,
    cutscene: Option<&Cutscene>,
) -> Result<(), RunError> {
    let memory = saved_game(options)?;
    boot_saved(&mut frame, &options.bigfile, &memory)?;
    start_scene(&mut frame, options.scene)?;
    let mut tracker = cutscene.map(CutsceneTracker::new);
    if let Some(tracker) = tracker.as_mut() {
        tracker.observe(0);
    }
    let mut region = Region::of(memory.unwrap_or_default());
    let mut tick = 0;
    let report = run_script_ticks(&mut frame, script, u64::from(ticks), &mut |frame, door| {
        if let Some((step, _, true)) = script.step_at(tick)
            && let Some([x, y, z]) = frame.player_position()
        {
            let unit = &frame.world().level.name;
            let enemy = frame.nearest_monster().map(|(at, brain)| format!(" enemy={},{},{} state={} health={:#x} left={}", at[0], at[1], at[2], brain.state(), brain.health(), frame.monsters_left()));
            let enemy = enemy.unwrap_or_default();
            outln!("step={} unit={unit} at={x},{y},{z} grounded={}{enemy}", step + 1, u8::from(frame.player_grounded()));
        }
        tick += 1;
        if let Some(tracker) = tracker.as_mut() {
            tracker.observe(frame.ticks());
        }
        let change = pass_tick(frame, assets, &mut region, &options.bigfile, door)?;
        if let Some(door) = door {
            outln!("{}", crossing_line(door, change.as_ref()));
        }
        region.tick(frame).map_err(RunError::engine)
    })?;
    if !region.places().is_empty() {
        let near: BTreeSet<&str> = region.places().iter().map(|place| place.name.as_str()).collect();
        let near = near.into_iter().collect::<Vec<_>>().join(",");
        outln!("region units={} near={near}", region.count() + 1);
    }
    if let Some(file) = &options.write_save {
        region.remember(&frame).save(file).map_err(|error| RunError::Asset(error.to_string()))?;
    }
    if !options.clip_assign.is_empty() {
        apply_clip_assign(
            options,
            &frame,
            assets,
            &default_labels_store(),
            Path::new(PlayOptions::REPO_LABELS_STORE),
        )?;
    }
    // The scripted run has already realized every deferred spawn. Resolving the
    // one-time actor diagnostic here is still presentation-only and leaves the
    // movement report and state untouched.
    let _actors = load_actor_animations(&frame, assets, options)?;
    print_interaction_lines(&mut frame);
    outln!("{}", report.line());
    outln!("{}", realm_line(&frame));
    if let Some(line) = monster_line(&frame) {
        outln!("{line}");
    }
    if frame.player_swings() > 0 {
        outln!("raziel attacks={} hits={}", frame.player_swings(), frame.player_hits());
    }
    if frame.ended() {
        outln!("the game has ended");
    }
    if let Some(events) = frame.events() {
        outln!("scripts ran={}", events.actions());
    }
    for group in frame.world().room.groups.iter().filter(|group| group.offset != [0; 3]) {
        let [x, y, z] = group.offset;
        outln!("terrain group={} moved={x},{y},{z}", group.id);
    }
    if let Some(hint) = frame.hint() {
        outln!("advice number={}", hint.number);
    }
    if frame.player_uses() > 0 {
        outln!("raziel used={}", frame.player_uses());
    }
    if frame.player_rescues() > 0 {
        outln!("raziel fell out={}", frame.player_rescues());
    }
    if options.cull_report {
        outln!("{}", cull_report(&frame).line());
    }
    if let Some(camera) = camera_path {
        let tick = u32::try_from(frame.ticks()).unwrap_or(u32::MAX);
        outln!("{}", camera.line(tick));
    }
    if let Some(cinematic) = cinematic {
        outln!("{}", cinematic.line(frame.ticks()));
    }
    if let Some(mut tracker) = tracker {
        tracker.finish(report.ticks);
        for line in tracker.lines {
            outln!("{line}");
        }
    }
    Ok(())
}

/// One diagnostic line for the live monsters' AI states after a scripted run,
/// or `None` when the unit has none: `monsters count=N states=S:n,...`.
pub fn monster_line(frame: &FrameState) -> Option<String> {
    let mut states: BTreeMap<i32, usize> = BTreeMap::new();
    let mut aware = 0;
    for (_, brain) in frame.monsters() {
        aware += usize::from(brain.sensed().is_some());
        *states.entry(brain.state()).or_default() += 1;
    }
    let count: usize = states.values().sum();
    (count > 0).then(|| {
        let states = states.iter().map(|(state, n)| format!("{state}:{n}")).collect::<Vec<_>>().join(",");
        format!("monsters count={count} states={states} aware={aware}")
    })
}

/// One diagnostic line for the realm state after a scripted run.
pub fn realm_line(frame: &FrameState) -> String {
    use crate::engine::realm::Plane;
    let name = |plane: Plane| match plane {
        Plane::Material => "material",
        Plane::Spectral => "spectral",
    };
    let realm = frame.realm();
    let morph = &frame.world().morph;
    let [far, near] = frame.air().fog(frame.world().level.unit_id, realm.fog(morph.fog, morph.spectral_fog));
    let (snow, rain) = (frame.air().snow, frame.air().rain);
    let [r, g, b] = realm.back_color(morph.back_color, morph.spectral_back_color);
    let (anchored, displaced) = frame.realm_anchors();
    let health = frame.player_health();
    format!(
        "realm player={} world={} morph_time={} weight={} morph_vertices={} fog={far},{near} back={r},{g},{b} anchored={anchored} displaced={displaced} health={health} snow={snow} rain={rain}",
        name(realm.player_plane()),
        realm.settled().map_or("morphing", name),
        realm.morph_time(),
        realm.vertex_weight(),
        morph.vertices.len(),
    )
}

/// The simulation of a world, before anything is in it.
/// Where the games of this experience are kept.
fn shelf(options: &PlayOptions) -> Shelf {
    let settings = Settings::file();
    let experience = options.experience.as_ref().map_or("", |experience| &experience.title);
    Shelf::new(settings.parent().unwrap_or(Path::new(".")), experience)
}

/// The saved game of `--load-save`.
fn saved_game(options: &PlayOptions) -> Result<Option<Memory>, RunError> {
    let Some(file) = &options.load_save else { return Ok(None) };
    let memory = Memory::load(file).ok_or_else(|| RunError::Asset(format!("{} is not a saved game", file.display())))?;
    Ok(Some(memory))
}

/// Boot the player's unit, as a saved game left it when there is one.
fn boot_saved(frame: &mut FrameState, bigfile: &Path, memory: &Option<Memory>) -> Result<SeedCounts, RunError> {
    let counts = boot_world(frame, bigfile)?;
    if let Some(memory) = memory {
        *frame.day_mut() = Daytime::after(memory.day);
        frame.recall_hero(&memory.hero);
        if let Some(unit) = memory.units.get(&frame.world().level.name.to_ascii_lowercase()) {
            frame.recall(unit);
        }
        frame.recall_far(&memory.far);
    }
    Ok(counts)
}

fn new_frame(world: World, options: &PlayOptions, assets: &mut SceneAssets) -> FrameState {
    let mut frame = FrameState::new(world);
    *frame.day_mut() = options.time.unwrap_or_default();
    let (distance, tilt) = boom(options);
    frame.follow_player(distance, tilt);
    frame.set_interactions_enabled(options.interactions);
    if options.interactions {
        // Build every closed-door collision mesh once from the shared resolver;
        // the simulation attaches them as the boot pass spawns the records.
        let base = assets.interaction_collision(frame.world());
        frame.install_interaction_base(base);
        frame.set_interaction_schedule(options.interact_at.clone());
    }
    frame
}

fn run_windowed(
    frame: FrameState,
    assets: SceneAssets,
    bank: PageBank,
    options: &PlayOptions,
    animation: Option<crate::sra::SraAnimation>,
    clip_selector: Option<ClipSelector>,
    camera_path: Option<CampathCamera>,
    cinematic: Option<CinematicCamera>,
    cutscene_timeline: Option<Cutscene>,
    cutscene_camera: Option<SceneCamera>,
    script_anim: Option<ScriptAnim>,
) -> Result<(), RunError> {
    let memory = saved_game(options)?;
    boot_before_window(frame, &options.bigfile, &memory, options.scene, |frame| {
        open_window(
            frame,
            assets,
            bank,
            options,
            animation,
            clip_selector,
            camera_path,
            cinematic,
            cutscene_timeline,
            cutscene_camera,
            script_anim,
        )
    })
}

/// Run the shared boot pass, then hand the booted frame to `windowed`.
///
/// The continuation is the only route to [`PlayApp`] and, through it, to
/// [`EventLoop::new`]. Because [`boot_world`] runs first and `?` returns on
/// failure, a seeding error is raised while no window or event loop exists.
/// The continuation is a closure so the ordering is testable without a
/// graphics stack.
fn boot_before_window<F>(mut frame: FrameState, bigfile: &Path, memory: &Option<Memory>, scene: Option<i16>, windowed: F) -> Result<(), RunError>
where
    F: FnOnce(FrameState) -> Result<(), RunError>,
{
    boot_saved(&mut frame, bigfile, memory)?;
    start_scene(&mut frame, scene)?;
    windowed(frame)
}

/// Windowed continuation: validate the initial pages, build the app and drive
/// the event loop. Reached only after [`boot_world`] succeeded.
fn open_window(
    frame: FrameState,
    mut assets: SceneAssets,
    bank: PageBank,
    options: &PlayOptions,
    animation: Option<crate::sra::SraAnimation>,
    clip_selector: Option<ClipSelector>,
    camera_path: Option<CampathCamera>,
    cinematic: Option<CinematicCamera>,
    cutscene_timeline: Option<Cutscene>,
    cutscene_camera: Option<SceneCamera>,
    script_anim: Option<ScriptAnim>,
) -> Result<(), RunError> {
    let mode = options.camera;
    let unit = options.unit.as_str();
    // The boot spawns land on the first tick, so per-actor animation is resolved
    // lazily then (one pass, never per frame) instead of seeing only the player.
    // The clips ship beside the archive, so the window finds them by itself.
    let actor_dir = options.sra_dir.clone().or_else(|| clips_beside(&options.bigfile));
    // The script's host is the animation source: its `.SRA` is loaded on the
    // player's skeleton slot count (Raziel), not the placed host model's.
    let cutscene_animation = script_anim.as_ref().and_then(|anim| {
        let directory = actor_dir.as_deref()?;
        let path = directory.join(format!("{}.SRA", anim.host.to_ascii_uppercase()));
        assets.clips(&path, PLAYER_NAME)
    });
    let actor_store = options.labels_store_sources();
    let actor_exclude = options.sra.is_some().then(|| frame.player()).flatten();
    // The initial scene is the complete set of pages the first frame draws.
    // Decoding them here keeps a bad page strictly before the window.
    {
        let initial = assets.build(frame.live(), CameraView::identity());
        for page in initial.material_pages.iter().flatten() {
            bank.decode_page(*page & crate::object::TEXTURE_PAGE_MASK)
                .map_err(|error| RunError::Texture(error.to_string()))?;
        }
    }

    // The shipped level data is Z-up (see `crate::engine::axis`), so the engine
    // window's free cameras use a Z-up basis.
    let start = match assets.render_spawn() {
        Some(spawn) => FlyCamera::looking_at_with_up(spawn, [0.0; 3], true),
        None => FlyCamera::new([0.0; 3]).z_up(),
    };
    let event_loop =
        EventLoop::new().map_err(|error| RunError::Window(format!("event loop: {error}")))?;
    let base_title = format!("soul reaver - {unit}");
    let inspect = options.clip_inspect.map(|clip| {
        ClipInspector::new(
            clip,
            default_labels_store(),
            PathBuf::from(PlayOptions::REPO_LABELS_STORE),
        )
    });
    // Only the windowed cutscene ever opens an audio device; `--mute` keeps it
    // silent, and a device failure degrades to a silent player with one line.
    let cutscene = match (cutscene_timeline, cutscene_camera) {
        (Some(timeline), Some(camera)) => {
            let (voice, warning) = VoicePlayer::new(options.mute);
            if let Some(reason) = warning {
                outln!("cutscene audio unavailable: {reason}");
            }
            Some(CutsceneApp::new(timeline, camera, voice))
        }
        _ => None,
    };
    let mut settings = Settings::load(&Settings::file());
    if options.lang_given {
        settings.speak(&options.lang);
    }
    cutscene::choose(settings.texts, settings.voices);
    let mut flames = crate::engine::flames::Flames::default();
    flames.load_shots(&assets, actor_dir.as_deref());
    let mut app = PlayApp {
        frame,
        assets,
        region: Region::of(saved_game(options)?.unwrap_or_default()),
        torn: None,
        broken: Vec::new(),
        last_poses: Vec::new(),
        rooms: NextRooms::default(),
        next_backs: BTreeMap::new(),
        sight: Sight::default(),
        bank: Some(bank),
        backend: None,
        window: None,
        mode,
        orbit: OrbitCamera::new().z_up(),
        fly: start,
        start,
        keys: CameraKeys::default(),
        mouse_last: None,
        drag: None,
        cutscene_restored: false,
        last_frame: Instant::now(),
        last_dt: 0.0,
        pad: Pad::default(),
        rumble: Rumble::default(),
        by_pad: false,
        pad_turn: [0.0; 2],
        init_error: None,
        title: base_title.clone(),
        animation,
        clip_selector,
        player_anim: None,
        actors: ActorAnimations::default(),
        actors_loaded: actor_dir.is_none(),
        newcomers: 0,
        actor_dir,
        actor_store,
        actor_sources: None,
        actor_exclude,
        anim_fps: options.anim_fps,
        anim_policy: if options.anim_once {
            PlaybackLoop::Once
        } else {
            PlaybackLoop::Loop
        },
        inspect,
        base_title,
        bigfile: options.bigfile.clone(),
        warp_to: options.warp_to.clone(),
        warp_cycle: options.warp_cycle.clone(),
        warp_cycle_index: None,
        actor_reload_after: None,
        cam_path: camera_path,
        cinematic,
        cutscene,
        script_anim,
        script_anim_cursor: 0,
        script_place_cursor: 0,
        script_vmo_cursor: 0,
        script_sound_cursor: 0,
        vmo_active: BTreeMap::new(),
        vmo_table: crate::vmo::VmoTable::default(),
        sound_state: BTreeMap::new(),
        cutscene_animation,
        script_puppet_started: false,
        script_puppet_ended: false,
        scene_voice: None,
        ending: None,
        songs: None,
        sounds: None,
        head: Head::default(),
        scene_clips: 0,
        explicit_cutscene: options.cutscene.is_some(),
        mute: options.mute,
        subtitles: options.subtitles,
        spoken: None,
        advice: None,
        spiral: Spiral::default(),
        compass: Compass::default(),
        glyphs: GlyphDisplay::default(),
        glyph_skin: None,
        spiral_frame: 0,
        menu_frames: 0.0,
        title_menu: options.title.then(|| Title::open(&options.bigfile, settings.clone(), shelf(options))),
        title_view: None,
        settings,
        options: options.clone(),
        flames,
        weather: Weather::default(),
        weather_in: String::new(),
    };
    app.reload_vmo_table();
    if !app.mute {
        let (sounds, warning) = Soundscape::open(&app.bigfile);
        if let Some(reason) = warning {
            outln!("sound effects unavailable: {reason}");
        }
        app.sounds = Some(sounds);
    }
    app.apply_settings();
    event_loop
        .run_app(&mut app)
        .map_err(|error| RunError::Window(format!("event loop: {error}")))?;
    match app.init_error {
        Some(detail) => Err(RunError::Window(detail)),
        None => Ok(()),
    }
}

/// Held camera keys, mirroring the legacy viewer's WASD/QE/Space/Shift map.
#[derive(Default)]
struct CameraKeys {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
    fast: bool,
    /// The arrows up and down.
    menu: [bool; 2],
}

impl CameraKeys {
    fn update(&mut self, event: &KeyEvent) {
        let held = event.state == ElementState::Pressed;
        match &event.logical_key {
            Key::Character(text) => match text.to_ascii_lowercase().as_str() {
                "w" => self.forward = held,
                "s" => self.back = held,
                "a" => self.left = held,
                "d" => self.right = held,
                "e" => self.up = held,
                "c" | "q" => self.down = held,
                _ => {}
            },
            Key::Named(NamedKey::Space) => self.up = held,
            Key::Named(NamedKey::ArrowUp) => self.menu[0] = held,
            Key::Named(NamedKey::ArrowDown) => self.menu[1] = held,
            Key::Named(NamedKey::Shift) => self.fast = held,
            _ => {}
        }
    }

    fn axes(&self) -> (f32, f32, f32) {
        let axis = |on: bool, off: bool| f32::from(on as u8) - f32::from(off as u8);
        (
            axis(self.forward, self.back),
            axis(self.right, self.left),
            axis(self.up, self.down),
        )
    }
}

/// The key of an event as if it went down alone: `Shift` and `Ctrl` are keys of
/// their own here.
fn key_id(event: &KeyEvent) -> Option<KeyId> {
    KeyId::of(&event.key_without_modifiers(), event.location == KeyLocation::Numpad)
}

/// The yaw that draws Raziel looking where he goes.
///
/// His movement angle `0` is world `+X`, but the models look along their own
/// `-Y`, as the monsters' facing already assumes: a quarter turn apart. Before
/// his first step he looks along `+Y`, away from the camera.
fn player_model_yaw(movement: Option<f32>) -> f32 {
    (movement.unwrap_or(1024.0) + 1024.0) % 4096.0
}

/// His movement angle when the model is placed with `facing`.
fn player_movement_yaw(facing: i16) -> f32 {
    (f32::from(facing) - 1024.0).rem_euclid(4096.0)
}

/// Mouse sensitivity of the player camera, in angle units per pixel.
const PLAYER_ORBIT_SENSITIVITY: f64 = 3.9;
/// The same while he looks around by hand, across and up.
const PLAYER_LOOK_SENSITIVITY: [f64; 2] = [4.0 / 3.0, 1.0];

/// Distance and tilt of the player camera: the original's, unless
/// `--cam-distance` and `--cam-height` ask for another place.
fn boom(options: &PlayOptions) -> (i32, i32) {
    let distance = options.cam_distance.unwrap_or(follow_camera::DISTANCE as f32);
    let tilt = options.cam_height.map_or(follow_camera::TILT, |height| {
        let up = (height - follow_camera::FOCUS_HEIGHT as f32) / distance;
        (up.clamp(-0.9, 0.9).asin() * 4096.0 / std::f32::consts::TAU).round() as i32
    });
    (distance as i32, tilt)
}

/// What these cameras show, from and to, in world units: near enough to stand
/// beside a wall without looking through it.
const VIEW_NEAR: f32 = 16.0;
const VIEW_FAR: f32 = 100_000.0;

/// Build the third-person view matrix for the Z-up world.
///
/// `eye` looks at `target` and screen up is world `+Z`. `right` is the
/// horizontal cross product of `forward` with world up and `up` is their cross
/// product, so the basis stays orthonormal even when the eye is directly above
/// the target. This is presentation only: it never reads or writes simulation
/// state, so determinism is unaffected.
fn third_person_mvp(eye: [f32; 3], target: [f32; 3], aspect: f32, scale: f32) -> [[f32; 4]; 4] {
    third_person_mvp_roll(eye, target, aspect, 0.0, scale)
}

/// The same view builder banked by `roll_degrees` around the view direction
/// (the script camera's roll actions, attrs 0x68/0x69).
fn third_person_mvp_roll(eye: [f32; 3], target: [f32; 3], aspect: f32, roll_degrees: f32, scale: f32) -> [[f32; 4]; 4] {
    third_person_mvp_tilt_roll(eye, target, aspect, 0.0, roll_degrees, scale)
}

/// The same view builder pitched by `tilt_degrees` (the follow camera's tilt
/// action, attr 0x09/0x46) and banked by `roll_degrees` around the view
/// direction (script camera roll, attrs 0x68/0x69).
fn third_person_mvp_tilt_roll(
    eye: [f32; 3],
    target: [f32; 3],
    aspect: f32,
    tilt_degrees: f32,
    roll_degrees: f32,
    scale: f32,
) -> [[f32; 4]; 4] {
    let dir = [
        target[0] - eye[0],
        target[1] - eye[1],
        target[2] - eye[2],
    ];
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    let forward = if len > 1e-6 {
        [dir[0] / len, dir[1] / len, dir[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    };
    let mut right = [forward[1], -forward[0], 0.0];
    let rlen = (right[0] * right[0] + right[1] * right[1]).sqrt();
    if rlen > 1e-6 {
        right = [right[0] / rlen, right[1] / rlen, 0.0];
    } else {
        right = [1.0, 0.0, 0.0];
    }
    let up = [
        right[1] * forward[2] - right[2] * forward[1],
        right[2] * forward[0] - right[0] * forward[2],
        right[0] * forward[1] - right[1] * forward[0],
    ];
    let (forward, up) = if tilt_degrees == 0.0 {
        (forward, up)
    } else {
        let (sin, cos) = tilt_degrees.to_radians().sin_cos();
        (
            [0, 1, 2].map(|axis| forward[axis] * cos + up[axis] * sin),
            [0, 1, 2].map(|axis| up[axis] * cos - forward[axis] * sin),
        )
    };
    let (right, up) = if roll_degrees == 0.0 {
        (right, up)
    } else {
        let (sin, cos) = roll_degrees.to_radians().sin_cos();
        (
            [0, 1, 2].map(|axis| right[axis] * cos + up[axis] * sin),
            [0, 1, 2].map(|axis| up[axis] * cos - right[axis] * sin),
        )
    };
    render::view_proj(eye, (right, up), forward, VIEW_NEAR * scale, VIEW_FAR * scale, aspect)
}

/// The five label fields the inspector can assign.
const LABEL_STATES: [MotionState; 5] = [
    MotionState::Idle,
    MotionState::Moving,
    MotionState::Ascending,
    MotionState::Falling,
    MotionState::Landing,
];

fn label_state_index(state: MotionState) -> usize {
    match state {
        MotionState::Idle => 0,
        MotionState::Moving => 1,
        MotionState::Ascending => 2,
        MotionState::Falling => 3,
        MotionState::Landing => 4,
    }
}

/// Interactive `--clip-inspect` state: the current clip, the file it is being
/// assigned for, and the pending state assignments.
///
/// None of this enters `FrameState`. It only decides what the per-actor
/// presentation path plays and what the visual save writes.
#[derive(Debug, Clone, Default)]
struct ClipInspector {
    clip: usize,
    target: usize,
    files: Vec<(String, usize)>,
    pending: BTreeMap<String, [Option<usize>; 5]>,
    /// The probe's durable home store: no git involvement, so a branch switch
    /// or checkout cannot discard it.
    home_path: PathBuf,
    /// The versioned repository copy under version control.
    repo_path: PathBuf,
    /// The ISO-8601 stamp of the last save that wrote both stores.
    saved: Option<String>,
}

impl ClipInspector {
    fn new(clip: usize, home_path: PathBuf, repo_path: PathBuf) -> Self {
        Self {
            clip,
            target: 0,
            files: Vec::new(),
            pending: BTreeMap::new(),
            home_path,
            repo_path,
            saved: None,
        }
    }

    fn configure(&mut self, files: Vec<(String, usize)>) {
        self.files = files;
        self.target = self.target.min(self.files.len().saturating_sub(1));
        self.clamp();
    }

    fn clamp(&mut self) {
        if let Some(count) = self.target_count() {
            self.clip = self.clip.min(count.saturating_sub(1));
        }
    }

    fn target_file(&self) -> Option<&str> {
        self.files.get(self.target).map(|(file, _)| file.as_str())
    }

    fn target_count(&self) -> Option<usize> {
        self.files.get(self.target).map(|(_, count)| *count)
    }

    fn next_file(&mut self) {
        if !self.files.is_empty() {
            self.target = (self.target + 1) % self.files.len();
            self.clamp();
        }
    }

    fn previous_clip(&mut self) {
        self.clip = self.clip.saturating_sub(1);
    }

    fn next_clip(&mut self) {
        if let Some(last) = self.target_count().and_then(|count| count.checked_sub(1)) {
            self.clip = (self.clip + 1).min(last);
        }
    }

    fn assign(&mut self, state: MotionState) {
        let Some(file) = self.target_file().map(str::to_string) else {
            return;
        };
        self.assign_clip(&file, state, self.clip);
    }

    /// Record one state/clip pair for `file`, whether it came from a key press
    /// or from the non-interactive `--clip-assign` entry point.
    fn assign_clip(&mut self, file: &str, state: MotionState, clip: usize) {
        self.pending.entry(file.to_string()).or_insert([None; 5])
            [label_state_index(state)] = Some(clip);
    }

    fn clear(&mut self) {
        self.pending.clear();
    }

    fn pending_summary(&self) -> String {
        let mut parts = Vec::new();
        for (file, slots) in &self.pending {
            for state in LABEL_STATES {
                if let Some(clip) = slots[label_state_index(state)] {
                    parts.push(format!("{file}:{}= {clip}", state.label_field()));
                }
            }
        }
        if parts.is_empty() {
            "none".to_string()
        } else {
            parts.join(",")
        }
    }

    /// The `saved=` marker for the status line: the stamp of the last save that
    /// wrote both stores, or `none` when no complete save has happened.
    fn saved_summary(&self) -> &str {
        self.saved.as_deref().unwrap_or("none")
    }

    /// Save every pending assignment to BOTH durable stores.
    ///
    /// The probe's home store and the versioned repository copy receive the
    /// same assignments and the same `assigned_at` stamp, so the merge stays
    /// consistent. Each write is attempted even when the other fails: a broken
    /// target never costs the other one, and the report names every failure.
    /// Pending assignments are cleared only when both writes succeed.
    fn save(&mut self) -> VisualSaveReport {
        let files = self.pending_fields();
        if files.is_empty() {
            return VisualSaveReport::skipped();
        }
        let assigned_at = utc_now_iso8601();
        let assignments = self.pending_assignments();
        let home = SaveOutcome {
            path: self.home_path.clone(),
            result: LabelStore::save_visual(&self.home_path, &assignments, &assigned_at),
        };
        let repo = SaveOutcome {
            path: self.repo_path.clone(),
            result: LabelStore::save_visual(&self.repo_path, &assignments, &assigned_at),
        };
        let complete = home.result.is_ok() && repo.result.is_ok();
        if complete {
            self.pending.clear();
            self.saved = Some(assigned_at);
        }
        VisualSaveReport {
            files,
            home: Some(home),
            repo: Some(repo),
        }
    }

    /// The pending assignments as store-write tuples.
    fn pending_assignments(&self) -> Vec<(String, MotionState, usize)> {
        let mut assignments = Vec::new();
        for (file, slots) in &self.pending {
            for state in LABEL_STATES {
                if let Some(clip) = slots[label_state_index(state)] {
                    assignments.push((file.clone(), state, clip));
                }
            }
        }
        assignments
    }

    /// One `(file, "idle=2,walk=7")` pair per `.SRA` file with pending work.
    fn pending_fields(&self) -> Vec<(String, String)> {
        let mut files = Vec::new();
        for (file, slots) in &self.pending {
            let fields: Vec<String> = LABEL_STATES
                .into_iter()
                .filter_map(|state| {
                    let clip = slots[label_state_index(state)]?;
                    Some(format!("{}={clip}", state.label_field()))
                })
                .collect();
            if !fields.is_empty() {
                files.push((file.clone(), fields.join(",")));
            }
        }
        files
    }
}

/// The result of writing to one durable target.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SaveOutcome {
    path: PathBuf,
    result: Result<(), String>,
}

/// What one Enter press did, and the exact console lines that report it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct VisualSaveReport {
    /// `(file, "idle=2,walk=7")` for every file that had pending assignments.
    /// Empty means Enter was pressed with nothing pending.
    files: Vec<(String, String)>,
    home: Option<SaveOutcome>,
    repo: Option<SaveOutcome>,
}

impl VisualSaveReport {
    fn skipped() -> Self {
        Self {
            files: Vec::new(),
            home: None,
            repo: None,
        }
    }

    /// The console lines for this report.
    ///
    /// Empty pending is never silent, and a failed target is never hidden
    /// behind a success line: only targets that actually wrote are named in
    /// `saved`, and every failure gets its own `save failed` line.
    fn lines(&self) -> Vec<String> {
        if self.files.is_empty() {
            return vec!["clip-inspect save skipped: no pending assignments".to_string()];
        }
        let home = self.home.as_ref().filter(|outcome| outcome.result.is_ok());
        let repo = self.repo.as_ref().filter(|outcome| outcome.result.is_ok());
        let mut lines = Vec::new();
        if home.is_some() || repo.is_some() {
            let mut targets = String::new();
            if let Some(home) = home {
                targets.push_str(&format!(" home={}", home.path.display()));
            }
            if let Some(repo) = repo {
                targets.push_str(&format!(" repo={}", repo.path.display()));
            }
            for (file, fields) in &self.files {
                lines.push(format!(
                    "clip-inspect saved file={file} fields={fields}{targets}"
                ));
            }
        }
        for outcome in [self.home.as_ref(), self.repo.as_ref()]
            .into_iter()
            .flatten()
        {
            if let Err(reason) = &outcome.result {
                lines.push(format!(
                    "clip-inspect save failed path={} reason={reason}",
                    outcome.path.display()
                ));
            }
        }
        if let Some(repo) = repo {
            lines.push(format!(
                "clip-inspect version-control repo={} is modified; commit it to keep the measurement",
                repo.path.display()
            ));
        }
        lines
    }
}

/// One validated `--clip-assign` pair: canonical `.SRA` file, state and clip.
type ResolvedAssignment = (String, MotionState, usize);

/// Resolve the `--clip-assign` specs against the files this run actually
/// resolved, then write them through the inspector's save path and print both
/// the resolved set and the per-target report.
fn apply_clip_assign(
    options: &PlayOptions,
    frame: &FrameState,
    assets: &mut SceneAssets,
    home: &Path,
    repo: &Path,
) -> Result<(), RunError> {
    let resolved = resolve_clip_assign_for_run(options, frame, assets)?;
    for line in clip_assign_lines(&resolved) {
        outln!("{line}");
    }
    let report = write_clip_assign(&resolved, home, repo);
    for line in report.lines() {
        outln!("{line}");
    }
    Ok(())
}

/// Resolve the specs against the per-actor animation set the normal path uses.
///
/// The set supplies both the accepted file names and each file's decoded clip
/// count, so an unknown file or an out-of-range clip is refused before any
/// store is touched.
fn resolve_clip_assign_for_run(
    options: &PlayOptions,
    frame: &FrameState,
    assets: &mut SceneAssets,
) -> Result<Vec<ResolvedAssignment>, RunError> {
    let Some(dir) = options.sra_dir.as_deref() else {
        return Err(RunError::ClipAssign(
            "--clip-assign requires --sra-dir <DIR>".to_string(),
        ));
    };
    let stores = options.labels_store_sources();
    let exclude = options.sra.is_some().then(|| frame.player()).flatten();
    let actors = ActorAnimations::load(frame, assets, Some(dir), &stores, exclude)
        .map_err(RunError::ClipAssign)?;
    resolve_clip_assignments(&options.clip_assign, &actors.files())
        .map_err(RunError::ClipAssign)
}

/// Validate specs against `(file, clip_count)` pairs, canonicalizing the file
/// name. A repeated state in a later spec replaces the earlier one; the result
/// is ordered by file and the store's canonical state order.
fn resolve_clip_assignments(
    specs: &[ClipAssignment],
    resolved_files: &[(String, usize)],
) -> Result<Vec<ResolvedAssignment>, String> {
    let available = || {
        if resolved_files.is_empty() {
            "none".to_string()
        } else {
            resolved_files
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    let mut out: Vec<ResolvedAssignment> = Vec::new();
    for spec in specs {
        let Some((canonical, count)) = resolved_files
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(&spec.file))
            .cloned()
        else {
            return Err(format!(
                "--clip-assign file '{}' is not a resolved .SRA in this run; available: {}",
                spec.file,
                available()
            ));
        };
        for (state, clip) in &spec.fields {
            if *clip >= count {
                return Err(format!(
                    "--clip-assign file '{canonical}' {}={clip} is outside its {count} decoded clips",
                    state.label_field()
                ));
            }
            match out
                .iter_mut()
                .find(|entry| entry.0.eq_ignore_ascii_case(&canonical) && entry.1 == *state)
            {
                Some(existing) => existing.2 = *clip,
                None => out.push((canonical.clone(), *state, *clip)),
            }
        }
    }
    out.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| label_state_index(left.1).cmp(&label_state_index(right.1)))
    });
    Ok(out)
}

/// One `clip-assign file=NAME state=clip ...` line per resolved file.
fn clip_assign_lines(resolved: &[ResolvedAssignment]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current: Option<&str> = None;
    let mut fields: Vec<String> = Vec::new();
    for (file, state, clip) in resolved {
        if current != Some(file.as_str()) {
            if let Some(previous) = current {
                lines.push(format!("clip-assign file={previous} {}", fields.join(" ")));
            }
            current = Some(file.as_str());
            fields.clear();
        }
        fields.push(format!("{}={clip}", state.label_field()));
    }
    if let Some(file) = current {
        lines.push(format!("clip-assign file={file} {}", fields.join(" ")));
    }
    lines
}

/// Write validated assignments through the same dual-store visual save the
/// interactive inspector uses. Pending is populated exactly like a key press.
fn write_clip_assign(
    resolved: &[ResolvedAssignment],
    home: &Path,
    repo: &Path,
) -> VisualSaveReport {
    let mut inspector = ClipInspector::new(0, home.to_path_buf(), repo.to_path_buf());
    for (file, state, clip) in resolved {
        inspector.assign_clip(file, *state, *clip);
    }
    inspector.save()
}

fn utc_now_iso8601() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    format_utc(seconds)
}

/// Format epoch seconds as `YYYY-MM-DDTHH:MM:SSZ`.
fn format_utc(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let remainder = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        remainder / 3_600,
        (remainder % 3_600) / 60,
        remainder % 60
    )
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    (year + i64::from(month <= 2), month as u32, day as u32)
}

/// The clips of `host` for the body of `body`.
fn lent_clips(assets: &mut SceneAssets, bigfile: &Path, host: &str, body: &str) -> Option<Arc<crate::sra::SraAnimation>> {
    let path = clips_beside(bigfile)?.join(format!("{}.SRA", host.to_ascii_uppercase()));
    assets.clips(&path, body)
}

/// A monster without a clip file still turns.
fn turn_monsters(poses: &mut Vec<ActorPose>, unit: &FrameState) {
    for (&id, brain) in unit.monsters() {
        if !poses.iter().any(|pose| pose.actor == id) {
            let yaw_binary = brain.facing() as f32;
            poses.push(ActorPose { actor: id, yaw_binary, animation: None, events: Vec::new(), position: None, rotation: None });
        }
        // One that swims lies in the water.
        let floats = unit.live().get(id).ok().and_then(|object| brain.floats_at(object.position));
        if let Some((pose, (position, rotation))) = poses.iter_mut().find(|pose| pose.actor == id).zip(floats) {
            (pose.yaw_binary, pose.position, pose.rotation) = (0.0, Some(position), Some(rotation));
        }
    }
}

/// Zephon and Rahab turn from the waist, and Zephon's legs lean.
fn bend_monsters(assets: &mut SceneAssets, poses: &mut [ActorPose], unit: &FrameState) {
    for (&id, brain) in unit.monsters() {
        let bends = brain.bends();
        if bends.is_empty() {
            continue;
        }
        let Some(slots) = poses.iter_mut().find(|pose| pose.actor == id).and_then(|pose| pose.animation.as_mut()) else { continue };
        let Ok(object) = unit.live().get(id) else { continue };
        for (bone, about, angle) in bends {
            let Some((bones, parent)) = assets.bones_of(object, slots, bone) else { continue };
            let mut turn = [0.0; 3];
            turn[about] = angle as f32;
            gaze::turn_about(&bones, (parent != bone && parent < bones.len()).then_some(parent), bone, turn, slots);
        }
    }
}

/// The monster he holds hangs from his hand.
fn hang_body(assets: &mut SceneAssets, poses: &mut [ActorPose], unit: &FrameState) -> Option<()> {
    let (body, holder) = unit.gripped()?;
    let mut bones = |id: LiveId, bone: usize| {
        let object = unit.live().get(id).ok()?;
        let pose = poses.iter().find(|pose| pose.actor == id)?;
        let (bones, _) = assets.bones_of(object, pose.animation.as_ref()?, bone)?;
        Some((pose.position.unwrap_or(object.position), pose.yaw_binary, bones))
    };
    let ((at, yaw, arm), (_, _, hung)) = (bones(holder, crate::player_moves::HAND)?, bones(body, 3)?);
    let (position, rotation) = weapons::clutched(at, yaw, arm.get(crate::player_moves::HAND)?, &hung)?;
    let pose = poses.iter_mut().find(|pose| pose.actor == body)?;
    (pose.yaw_binary, pose.position, pose.rotation) = (0.0, Some(position), Some(rotation));
    Some(())
}

/// A weapon in a hand or a body moves with the bone it hangs from.
fn hang_weapons(assets: &mut SceneAssets, poses: &mut Vec<ActorPose>, unit: &FrameState) {
    hang_body(assets, poses, unit);
    for (weapon, holder, bone, grip) in unit.hanging_weapons() {
        let Ok(body) = unit.live().get(holder) else { continue };
        let Some(pose) = poses.iter().find(|pose| pose.actor == holder) else { continue };
        let Some(slots) = &pose.animation else { continue };
        let Some((bones, _)) = assets.bones_of(body, slots, bone) else { continue };
        let Some(hold) = bones.get(bone) else { continue };
        let (position, rotation) = weapons::grasped(pose.position.unwrap_or(body.position), pose.yaw_binary, hold, grip);
        poses.retain(|pose| pose.actor != weapon);
        poses.push(ActorPose {
            actor: weapon,
            yaw_binary: 0.0,
            animation: None,
            events: Vec::new(),
            position: Some(position),
            rotation: Some(rotation),
        });
    }
}

struct PlayApp {
    frame: FrameState,
    assets: SceneAssets,
    /// The units around, what draws them and how the camera looks at them.
    region: Region,
    /// How the last monster he finished with the Soul Reaver stood.
    torn: Option<ActorPose>,
    /// How the other things that broke stood then, and how all did in the last
    /// picture.
    broken: Vec<ActorPose>,
    last_poses: Vec<ActorPose>,
    rooms: NextRooms,
    /// The back colours those rooms had in the last picture.
    next_backs: BTreeMap<String, [u8; 3]>,
    sight: Sight,
    bank: Option<PageBank>,
    backend: Option<WgpuBackend>,
    window: Option<Arc<Window>>,
    mode: CameraMode,
    orbit: OrbitCamera,
    fly: FlyCamera,
    start: FlyCamera,
    keys: CameraKeys,
    mouse_last: Option<PhysicalPosition<f64>>,
    drag: Option<MouseButton>,
    cutscene_restored: bool,
    last_frame: Instant,
    last_dt: f32,
    pad: Pad,
    rumble: Rumble,
    /// The pad was used last, and not a key or the mouse.
    by_pad: bool,
    /// What is left of the camera's turn by the pad: less than a unit.
    pad_turn: [f32; 2],
    init_error: Option<String>,
    title: String,
    animation: Option<crate::sra::SraAnimation>,
    /// State-driven clip selector; `None` when `--sra` is inactive.
    clip_selector: Option<ClipSelector>,
    /// The `--sra` player as an actor animation (sections, switches, events),
    /// built from `animation` and `clip_selector` once the player exists.
    player_anim: Option<crate::engine::actors::ActorAnimation>,
    /// Per-actor animations from `--sra-dir`; empty when it is inactive.
    actors: ActorAnimations,
    /// Whether the one-time per-actor load has run (or cannot run).
    actors_loaded: bool,
    /// The late objects whose clips are loaded.
    newcomers: u64,
    /// `--sra-dir`, kept until the first tick realizes the boot spawns.
    actor_dir: Option<PathBuf>,
    /// `--labels-store` or the merged repository-plus-home sources.
    actor_store: Vec<PathBuf>,
    /// Both of them once read, for the units around.
    actor_sources: Option<ActorSources>,
    /// Player id excluded from the per-actor set when `--sra` is its override.
    actor_exclude: Option<crate::engine::live::LiveId>,
    anim_fps: u32,
    anim_policy: PlaybackLoop,
    /// `--clip-inspect`: forced clip plus pending visual assignments.
    inspect: Option<ClipInspector>,
    /// The window title before the inspector appends its status.
    base_title: String,
    /// The archive, kept so a world swap can reload the target unit.
    bigfile: PathBuf,
    /// One-shot `--warp-to` still waiting for the first completed tick.
    warp_to: Option<String>,
    /// `--warp-cycle` unit list, walked by the `G` key.
    warp_cycle: Option<Vec<String>>,
    /// Next `--warp-cycle` index; `None` until the first press.
    warp_cycle_index: Option<usize>,
    /// Global tick at the last swap; the per-actor reload waits past it so the
    /// new unit's boot actors are live before they are bound to animations.
    actor_reload_after: Option<u64>,
    /// `--cam-path`: the authored camera spline, when one was selected.
    cam_path: Option<CampathCamera>,
    /// `--cinematic`: the chained campaths of the loaded unit, when requested.
    cinematic: Option<CinematicCamera>,
    /// `--cutscene`: the dialogue clock, the same cinematic chain and the
    /// windowed voice channel.
    cutscene: Option<CutsceneApp>,
    /// The armed script's host animation cues; presentation only.
    script_anim: Option<ScriptAnim>,
    /// The next cue of `script_anim` still to apply.
    script_anim_cursor: usize,
    /// The next player placement cue (`P 0x4C/0x4D`) still to apply.
    script_place_cursor: usize,
    /// The next VMO enable/disable cue (`VmObject 0xD/0xE`) still to apply.
    script_vmo_cursor: usize,
    /// The next Sound cue (`0x0D/0x0E/0x7F/0x80`) still to apply.
    script_sound_cursor: usize,
    /// Active VMO objects applied from `VmObject 0xD/0xE` cues (renderer hook).
    vmo_active: BTreeMap<String, bool>,
    /// Parsed room VMO table of the loaded unit (names/kinds/blob pointers).
    vmo_table: crate::vmo::VmoTable,
    /// Applied SFX state per sound descriptor: (playing, volume, pitch).
    sound_state: BTreeMap<u16, (bool, i32, i32)>,
    /// The host animation set loaded on the player's skeleton for a cutscene.
    cutscene_animation: Option<std::sync::Arc<crate::sra::SraAnimation>>,
    /// Whether the PuppetShow base clip started / ended.
    script_puppet_started: bool,
    script_puppet_ended: bool,
    /// Live gameplay event runtime of the loaded unit (windowed auto play).
    /// The voice of the scenes the simulation runs, the clips that other objects
    /// lend the player in them, and how many clips they started.
    scene_voice: Option<VoicePlayer>,
    /// What comes after the last scene, over the title, and its music.
    ending: Option<Ending>,
    songs: Option<[VoicePlayer; 2]>,
    /// The sounds around the player; none with `--mute`.
    sounds: Option<Soundscape>,
    head: Head,
    scene_clips: u64,
    /// `--cutscene` was explicit: unit changes never replace its timeline.
    explicit_cutscene: bool,
    subtitles: bool,
    /// The line that a scene speaks, and what writes it.
    spoken: Option<Spoken>,
    /// The texts of the advice, once one has been shown.
    advice: Option<Advice>,
    /// The health display, and the frame of the game that it shows.
    spiral: Spiral,
    compass: Compass,
    glyphs: GlyphDisplay,
    /// How the ring looks, once it is asked for.
    glyph_skin: Option<glyph_display::Skin>,
    spiral_frame: u64,
    /// The frames of the display that a pause has lasted and nothing has shown yet.
    menu_frames: f32,
    /// The title and the main menu, until a game starts, and what draws them.
    title_menu: Option<Title>,
    title_view: Option<TitleView>,
    settings: Settings,
    /// What the run was asked for, to begin again from the title.
    options: PlayOptions,
    flames: crate::engine::flames::Flames,
    weather: Weather,
    /// The unit whose coordinates the weather is in.
    weather_in: String,
    /// No sound.
    mute: bool,
}

impl PlayApp {
    fn aspect(&self) -> f32 {
        self.backend
            .as_ref()
            .map(|backend| backend.aspect())
            .unwrap_or(1.0)
    }

    /// The camera/control mode the window is actually in: a cutscene owns the
    /// player camera even when `--camera` defaulted to Fly.
    /// Whether the event runtime recorded an original follow camera mode.
    fn runtime_follow_camera(&self) -> bool {
        matches!(
            self.frame.camera_mode(),
            2 | 4 | 5 | 12 | 13 | 16
        )
    }

    fn control_mode(&self) -> CameraMode {
        if self.cutscene.is_some() || self.runtime_follow_camera() {
            CameraMode::Player
        } else {
            self.mode
        }
    }

    /// The local tick of the current cutscene (0 at its start).
    fn cutscene_tick(&self) -> u64 {
        self.frame.ticks()
    }

    /// The clips of the object `host`, for the player's skeleton.
    fn host_animation(&mut self, host: &str) -> Option<std::sync::Arc<crate::sra::SraAnimation>> {
        lent_clips(&mut self.assets, &self.bigfile, host, PLAYER_NAME)
    }

    /// Show and play what the scenes of the simulation ask for.
    fn show_scenes(&mut self) {
        let tick = self.frame.ticks();
        if self.frame.scene_camera().is_some() {
            // The player's camera takes over from a scene.
            self.mode = CameraMode::Player;
        }
        for cue in self.frame.take_scene_cues() {
            if let SceneCue::Voice(path) = cue {
                if self.explicit_cutscene {
                    continue;
                }
                self.spoken = Spoken::of(&path, tick);
                self.say(&path);
                continue;
            }
            let SceneCue::Clip(clip) = cue else {
                if let Some(actor) = self.frame.player().and_then(|player| self.actors.actor_mut(player)) {
                    actor.use_cutscene_animation(None);
                }
                continue;
            };
            let lent = clip.host.as_deref().and_then(|host| self.host_animation(host));
            if clip.host.is_some() && lent.is_none() {
                continue;
            }
            self.scene_clips += 1;
            let serial = self.scene_clips;
            if let Some(actor) = self.frame.player().and_then(|player| self.actors.actor_mut(player)) {
                actor.use_cutscene_animation(lent);
                let mode = if clip.looping { PlaybackLoop::Loop } else { PlaybackLoop::Once };
                actor.force_cutscene_clip(
                    tick,
                    StateClip { clip: clip.clip, interp_frames: clip.blend, first: clip.start, mode, leave_frames: 0, serial, torso: false, sections: clip.head.map(|head| [clip.clip, clip.clip, head]), kept: false, clock: None, chest: None },
                );
            }
        }
    }

    /// Play what sounds around: heard from the player, and from the camera
    /// while a scene has one.
    fn sound_around(&mut self) {
        let Some(sounds) = &mut self.sounds else { return };
        let scene = self.frame.scene_camera();
        let view = scene.or_else(|| self.frame.follow_view()).unwrap_or_default();
        let [x, y] = [0, 1].map(|axis| view.target[axis] - view.eye[axis]);
        let eye = view.eye.map(|value| value.round() as i32);
        let listener = Listener {
            at: self.frame.player_position().filter(|_| scene.is_none()).unwrap_or(eye),
            yaw: crate::pose::binary_yaw_from_direction(x, y).map_or(0, |yaw| yaw.round() as i32),
            spectral: soundscape::spectral(&self.frame),
            hour: self.frame.day().phase(),
        };
        sounds.tick(&mut self.frame, &mut self.region, listener);
    }

    /// Read the effects of the unit now loaded.
    fn reload_vmo_table(&mut self) {
        let Ok(bytes) = self.frame.world().level.source.bytes(&self.bigfile) else {
            self.vmo_table = crate::vmo::VmoTable::default();
            return;
        };
        let Ok(unit) = crate::level::parse_pcm_bytes(&bytes) else {
            self.vmo_table = crate::vmo::VmoTable::default();
            return;
        };
        self.vmo_table = crate::vmo::parse(&bytes[unit.structure.data_base..]).unwrap_or_default();
    }

    /// Active VMO entries (table entry + enabled) for the renderer hook.
    #[allow(dead_code)]
    fn active_vmo_entries(&self) -> Vec<(&crate::vmo::VmoEntry, bool)> {
        self.vmo_table
            .entries
            .iter()
            .filter_map(|entry| self.vmo_active.get(&entry.name).map(|enabled| (entry, *enabled)))
            .collect()
    }

    fn script_camera_finished(&self) -> bool {
        self.cutscene.as_ref().is_some_and(|cutscene| match &cutscene.camera {
            SceneCamera::Script(script) => script.freeze_tick.is_some_and(|freeze| self.cutscene_tick() >= freeze),
            SceneCamera::Shots(_) | SceneCamera::Chain(_) => false,
        })
    }

    /// Whether the armed script camera is currently in charge (suppresses
    /// movement input until its restore tick).
    fn script_camera_active(&self) -> bool {
        self.cutscene.as_ref().is_some_and(|cutscene| {
            matches!(&cutscene.camera, SceneCamera::Script(script) if script.active(self.cutscene_tick()))
        })
    }

    /// Swap the window into `target` through the shared [`swap_unit`] seam and
    /// reset the presentation state the new unit invalidates.
    fn perform_warp(&mut self, target: &str, reason: WarpReason) -> Result<(), RunError> {
        let outcome = swap_unit(
            &mut self.frame,
            &mut self.assets,
            &self.bigfile,
            target,
            reason,
        )?;
        outln!("{}", outcome.line());
        self.region.clear();
        self.rooms.clear();
        self.actors = ActorAnimations::default();
        self.reload_actors();
        self.unit_changed();
        self.reload_vmo_table();
        if let Some(spawn) = self.assets.render_spawn() {
            let camera = FlyCamera::looking_at_with_up(spawn, [0.0; 3], true);
            self.fly = camera;
            self.start = camera;
        }
        Ok(())
    }

    /// Follow the player through a doorway. Raziel's animation goes on, and so
    /// do those of the unit he enters, which was already on screen.
    fn walk_through(&mut self, door: &Doorway) -> Result<(), RunError> {
        let player = self.frame.player();
        let left = region::key(&self.frame.world().level.name);
        let change = walk_through(&mut self.frame, &mut self.assets, &mut self.region, &mut self.rooms, &self.bigfile, door)?;
        outln!("{}", crossing_line(door, change.as_ref()));
        if change.is_some() {
            // With the room of the unit he left are now the animations of this one.
            let known = self.rooms.get_mut(&left).map(|look| std::mem::take(&mut look.actors));
            let ready = self.actors_loaded && self.actor_reload_after.is_none();
            if known.is_none() {
                self.reload_actors();
            }
            let mut actors = known.unwrap_or_default();
            self.actors.move_player(player, &mut actors, self.frame.player());
            let before = std::mem::replace(&mut self.actors, actors);
            match self.rooms.get_mut(&left) {
                Some(look) if ready => look.actors = before,
                _ => self.rooms.forget(&left),
            }
            // Its colour goes on from the one it had through the doorway.
            if let Some(back) = self.next_backs.remove(&region::key(&self.frame.world().level.name)) {
                self.frame.begin_back(back);
            }
            self.unit_changed();
            self.reload_vmo_table();
        }
        Ok(())
    }

    /// The animation of a monster that went to another unit goes on there.
    fn follow_roamers(&mut self) {
        let here = region::key(&self.frame.world().level.name);
        for Change { from: (left, was), to: (unit, is) } in self.region.take_changes() {
            let left = if left == here { Some(&mut self.actors) } else { self.rooms.get_mut(&left).map(|look| &mut look.actors) };
            let actor = left.and_then(|actors| actors.take(was));
            let there = if unit == here { Some(&mut self.actors) } else { self.rooms.get_mut(&unit).map(|look| &mut look.actors) };
            match actor.zip(there) {
                Some((actor, there)) => there.put(is, actor),
                // They are loaded with it.
                None if unit == here => self.actors_loaded = false,
                None => self.rooms.forget(&unit),
            }
        }
    }

    /// Load the animations again once the unit's objects are live.
    fn reload_actors(&mut self) {
        self.actors_loaded = true;
        self.actor_reload_after = Some(self.frame.ticks());
    }

    /// Load one of the units around, or what draws it. One per frame, so that
    /// nothing stops while the player walks.
    fn load_around(&mut self) -> Result<(), RunError> {
        if self.region.load_next(&mut self.frame, &mut self.assets, &self.bigfile, usize::MAX)? {
            return Ok(());
        }
        if self.actor_sources.is_none()
            && let Some(folder) = self.actor_dir.as_deref()
        {
            self.actor_sources = Some(ActorSources::read(folder, &self.actor_store).map_err(RunError::Scene)?);
        }
        let Self { rooms, region, assets, actor_sources, bigfile, .. } = self;
        let actors = |unit: &FrameState| match actor_sources {
            Some(sources) => ActorAnimations::load_from(unit, assets, sources, None),
            None => Ok(ActorAnimations::default()),
        };
        rooms.load_next(bigfile, region, actors).map_err(RunError::Scene)?;
        Ok(())
    }

    /// The poses of a unit around, like [`Self::actor_poses`].
    fn poses_beside(&mut self, name: &str) -> Vec<ActorPose> {
        let Some((unit, look)) = self.region.unit(name).zip(self.rooms.get_mut(name)) else {
            return Vec::new();
        };
        look.actors.follow_monsters(unit.monsters());
        look.actors.follow_switches(unit.switches());
        look.actors.follow_fixtures(unit.fixtures(), unit.used_fixtures());
        let (assets, bigfile) = (&mut self.assets, &self.bigfile);
        look.actors.follow_cast(unit.cast(), |host, body| lent_clips(assets, bigfile, host, body));
        let ticks = self.frame.ticks();
        let mut poses = look.actors.poses(unit.live(), ticks, self.anim_fps, self.anim_policy, None, None);
        turn_monsters(&mut poses, unit);
        hang_weapons(&mut self.assets, &mut poses, unit);
        poses
    }

    /// Reset the presentation state that belonged to the unit we left.
    fn unit_changed(&mut self) {
        if let Some(inspect) = self.inspect.as_mut() {
            inspect.clear();
        }
        self.base_title = format!("soul reaver - {}", self.frame.world().level.name);
        self.title = self.base_title.clone();
        if let Some(window) = &self.window {
            window.set_title(&self.title);
        }
    }

    /// Advance the `--warp-cycle` list by one unit. Returns `true` when the
    /// caller must exit (a swap failure, reported through `init_error`).
    fn cycle_warp(&mut self) -> bool {
        let Some(list) = self.warp_cycle.clone() else {
            return false;
        };
        if list.is_empty() {
            return false;
        }
        let index = self.warp_cycle_index.unwrap_or(0);
        let target = list[index % list.len()].clone();
        match self.perform_warp(&target, WarpReason::Key) {
            Ok(()) => {
                self.warp_cycle_index = Some((index + 1) % list.len());
                false
            }
            Err(error) => {
                self.init_error = Some(error.to_string());
                true
            }
        }
    }

    /// The player's produced root facing for the scene builder, if it has moved.
    ///
    /// When `--sra` is active the selector observes the deterministic grounded,
    /// moving and signed-vertical-velocity signals once per rendered frame and
    /// maps them to one of the five motion states. The playback clock consumes
    /// the clip's local tick, so a state change restarts the new clip at frame
    /// 0. Everything here is presentation-only: it is not part of `FrameState`
    /// and never enters the canonical digest.
    fn player_facing(&mut self) -> Option<PlayerFacing> {
        let player = self.frame.player()?;
        let yaw_binary = player_model_yaw(self.frame.player_yaw_binary());
        let tick = self.frame.ticks();
        let grounded = self.frame.player_grounded();
        let moving = self.frame.player_moving();
        let vertical_velocity = self.frame.player_vertical_velocity();
        let state_clip = self.frame.player_clip().map(Into::into);
        if self.player_anim.is_none()
            && let (Some(animation), Some(selector)) = (&self.animation, &self.clip_selector)
        {
            let slots = animation.slot_count();
            let actor = crate::engine::actors::ActorAnimation::new(
                player,
                "raziel".to_string(),
                "--sra".to_string(),
                animation.clone(),
                crate::sra::ClipLabels::NONE,
            )
            .with_selector(selector.clone());
            self.player_anim = Some(match crate::engine::actors::SectionPlan::raziel(slots) {
                Some(plan) => actor.with_sections(plan),
                None => actor,
            });
        }
        let animation = match self.player_anim.as_mut() {
            Some(actor) => {
                actor.observe_signals(tick, grounded, moving, vertical_velocity);
                // The jump, fall and glide states name Raziel's own clips.
                if actor.has_sections() {
                    actor.force_clip(tick, state_clip);
                }
                actor.poses(tick, self.anim_fps, self.anim_policy)
            }
            None => None,
        };
        Some(PlayerFacing {
            player,
            yaw_binary,
            animation,
        })
    }

    /// Apply the cutscene's PuppetShow base clip, its host animation cues and
    /// the animation-source swap on the player's actor (`script_anim`).
    fn apply_script_anim(&mut self) {
        let tick = self.cutscene_tick();
        let Some(player) = self.frame.player() else { return; };
        let (host, puppet) = {
            let Some(anim) = self.script_anim.as_ref() else { return; };
            (anim.host.clone(), anim.puppet)
        };
        if let Some(anim) = self.script_anim.as_ref() {
            while let Some(cue) = anim.place.get(self.script_place_cursor).copied() {
                if cue.tick > tick {
                    break;
                }
                self.script_place_cursor += 1;
                if let Some(position) = cue.position {
                    let position = [0, 1, 2].map(|axis| i32::from(position[axis]));
                    self.frame.place_player(position);
                }
                if let Some(yaw) = cue.yaw {
                    self.frame.face_player(player_movement_yaw(yaw));
                }
            }
        }
        let due_vmo = self.script_anim.as_ref().map_or(0, |anim| {
            anim.vmo
                .iter()
                .skip(self.script_vmo_cursor)
                .take_while(|cue| cue.tick <= tick)
                .count()
        });
        for _ in 0..due_vmo {
            if let Some(cue) = self.script_anim.as_ref().and_then(|anim| anim.vmo.get(self.script_vmo_cursor)) {
                self.vmo_active.insert(cue.object.clone(), cue.enabled);
                if let Some(entry) = self.vmo_table.entries.iter().find(|entry| entry.name == cue.object) {
                    outln!(
                        "script-vmo entry object={} kind={} parameter={} blob=0x{:X}",
                        entry.name, entry.kind, entry.parameter, entry.blob_offset
                    );
                }
                outln!("script-vmo applied object={} tick={} enabled={}", cue.object, cue.tick, cue.enabled);
            }
            self.script_vmo_cursor += 1;
        }
        let due_sound = self.script_anim.as_ref().map_or(0, |anim| {
            anim.sounds
                .iter()
                .skip(self.script_sound_cursor)
                .take_while(|cue| cue.tick <= tick)
                .count()
        });
        for _ in 0..due_sound {
            if let Some(cue) = self.script_anim.as_ref().and_then(|anim| anim.sounds.get(self.script_sound_cursor)) {
                let entry = self.sound_state.entry(cue.sound).or_insert((false, 100, 100));
                match cue.attr {
                    0x0D => entry.0 = true,
                    0x0E => entry.0 = false,
                    0x7F => entry.1 = cue.value,
                    0x80 => entry.2 = cue.value,
                    _ => {}
                }
                outln!("script-sound applied {}", cue.line().trim_start_matches("script-sound "));
            }
            self.script_sound_cursor += 1;
        }
        if let Some(puppet) = puppet {
            if !self.script_puppet_started && tick >= puppet.start_tick {
                if let Some(actor) = self.actors.actor_mut(player) {
                    self.script_puppet_started = true;
                    let clip = StateClip {
                        clip: puppet.clip,
                        interp_frames: puppet.blend_frames,
                        first: 0,
                        mode: PlaybackLoop::Loop,
                        leave_frames: 0,
                        serial: 0,
                        torso: false,
                        sections: None,
                        kept: false,
                        clock: None,
                        chest: None,
                    };
                    actor.force_cutscene_clip(tick, clip);
                }
            }
            if !self.script_puppet_ended && puppet.end_tick.is_some_and(|end| tick >= end) {
                if let Some(actor) = self.actors.actor_mut(player) {
                    self.script_puppet_ended = true;
                    actor.use_cutscene_animation(None);
                }
                self.actors.force_clip_by_name(&host, tick, None);
            }
        }
        loop {
            let Some(cue) = self.script_anim.as_ref().and_then(|anim| anim.cues.get(self.script_anim_cursor).copied()) else { break; };
            if cue.tick > tick { break; }
            let Some(host_animation) = self.cutscene_animation.clone() else { break; };
            let cursor = self.script_anim_cursor;
            let Some(actor) = self.actors.actor_mut(player) else { break; };
            actor.use_cutscene_animation(Some(host_animation));
            let clip = StateClip {
                clip: cue.clip,
                // G2: the script end value is the crossfade duration in
                // 100-unit steps, i.e. the engine's interpolation frames.
                interp_frames: cue.end_frame.clamp(0, 255) as u8,
                first: 0,
                mode: if cue.mode == AnimMode::Loop { PlaybackLoop::Loop } else { PlaybackLoop::Once },
                leave_frames: 0,
                serial: cursor as u64 + 1,
                torso: false,
                sections: None,
                kept: false,
                clock: None,
                chest: None,
            };
            actor.force_clip(tick, Some(clip));
            self.actors.force_clip_by_name(&host, tick, Some(clip));
            outln!("script-anim applied actor=raziel host={host} tick={tick} clip={}", cue.clip);
            self.script_anim_cursor += 1;
        }
    }

    /// The animations of the door or switch Raziel uses, for his own body.
    fn borrowed_animation(&mut self) -> Option<Arc<crate::sra::SraAnimation>> {
        let lender = self.frame.player_borrows()?;
        let (_, path) = self.actor_sources.as_ref()?.directory().resolve(lender)?;
        self.assets.clips(path, PLAYER_NAME)
    }

    /// Every live actor's pose for this frame.
    ///
    /// Per-actor animations from `--sra-dir` are observed first; the legacy
    /// single-file `--sra` player pose is added only when the per-actor set did
    /// not already cover that id. The player still turns on its produced yaw
    /// even when it has no clip, exactly as the no-animation path did.
    fn actor_poses(&mut self) -> Vec<ActorPose> {
        let tick = self.frame.ticks();
        let player = self.frame.player();
        let player_yaw = Some(player_model_yaw(self.frame.player_yaw_binary()));
        let fps = self.anim_fps;
        let policy = self.anim_policy;
        if let Some(clip) = self.inspect.as_ref().map(|inspect| inspect.clip) {
            return self.actors.inspect_poses(
                self.frame.live(),
                tick,
                fps,
                clip,
                player,
                player_yaw,
            );
        }
        self.actors.follow_monsters(self.frame.monsters());
        self.actors.follow_switches(self.frame.switches());
        self.actors.follow_fixtures(self.frame.fixtures(), self.frame.used_fixtures());
        let (assets, bigfile) = (&mut self.assets, &self.bigfile);
        self.actors.follow_cast(self.frame.cast(), |host, body| lent_clips(assets, bigfile, host, body));
        let borrowed = self.borrowed_animation();
        self.actors.lend_player(player, borrowed);
        self.actors.follow_player(player, tick, self.frame.player_clip().map(Into::into), self.frame.player_footing());
        self.actors.arm_player(player, self.frame.in_hand());
        let mut poses = self.actors.poses(
            self.frame.live(),
            tick,
            fps,
            policy,
            player,
            player_yaw,
        );
        turn_monsters(&mut poses, &self.frame);
        bend_monsters(&mut self.assets, &mut poses, &self.frame);
        if let Some(facing) = self.player_facing()
            && !poses.iter().any(|pose| pose.actor == facing.player)
        {
            poses.push(ActorPose {
                actor: facing.player,
                yaw_binary: facing.yaw_binary,
                animation: facing.animation,
                events: Vec::new(),
                position: None,
                rotation: None,
            });
        }
        self.turn_head(&mut poses);
        hang_weapons(&mut self.assets, &mut poses, &self.frame);
        poses
    }

    /// Raziel looks where a scene tells him.
    fn turn_head(&mut self, poses: &mut [ActorPose]) {
        let Some(player) = self.frame.player() else { return };
        let Ok(body) = self.frame.live().get(player) else { return };
        let Some(pose) = poses.iter_mut().find(|pose| pose.actor == player) else { return };
        let at = pose.position.unwrap_or(body.position);
        if let Some(slots) = &mut pose.animation
            && let Some((bones, neck)) = self.assets.bones_of(body, slots, gaze::HEAD)
        {
            self.head.turn(self.frame.gaze(), self.frame.ticks(), at, pose.yaw_binary, neck, &bones, slots);
        }
        let chest = self.frame.chest_turn();
        if chest != 0
            && let Some(slots) = &mut pose.animation
            && let Some((bones, parent)) = self.assets.bones_of(body, slots, gaze::CHEST)
        {
            gaze::bend(&bones, [parent, gaze::CHEST], [chest as f32, 0.0], slots);
        }
        let tilt = self.frame.player_tilt();
        if let Some(slots) = pose.animation.as_mut().filter(|_| tilt != Default::default()) {
            for (bone, turn) in [(gaze::CHEST, [-tilt.bend, 0.0, 0.0]), (0, [tilt.lean, 0.0, tilt.aside])] {
                if let Some((bones, parent)) = self.assets.bones_of(body, slots, bone) {
                    gaze::turn_about(&bones, (bone != 0).then_some(parent), bone, turn, slots);
                }
            }
        }
        // By hand, or at what he aims at by himself.
        let look = self.frame.look().map(|look| ([look.left as f32, look.up as f32], self.frame.aims()));
        let eyes = Some((self.frame.eyes(), false)).filter(|(eyes, _)| *eyes != [0.0; 2]);
        let (Some(([left, up], aims)), Some(slots)) = (look.or(eyes), &mut pose.animation) else { return };
        for &(bone, share) in gaze::bends(aims) {
            if let Some((bones, parent)) = self.assets.bones_of(body, slots, bone) {
                gaze::bend(&bones, [parent, bone], [left * share, up * share], slots);
            }
        }
    }

    /// Resolve per-actor animation once, after the first tick realized the
    /// boot spawns. Skipped when no directory was supplied.
    fn load_actors_if_ready(&mut self) -> Result<(), String> {
        if self.actors_loaded || self.frame.ticks() == 0 {
            return Ok(());
        }
        self.actors_loaded = true;
        let Some(directory) = self.actor_dir.as_deref() else {
            return Ok(());
        };
        let mut actors = ActorAnimations::load(
            &self.frame,
            &mut self.assets,
            Some(directory),
            &self.actor_store,
            self.actor_exclude,
        )?;
        actors.take_playing(std::mem::take(&mut self.actors));
        for line in actors.diagnostic_lines() {
            outln!("{line}");
        }
        self.actors = actors;
        if let Some(inspect) = self.inspect.as_mut() {
            inspect.configure(self.actors.files());
            let clip = inspect.clip;
            for line in self.actors.inspect_lines(clip) {
                outln!("{line}");
            }
        }
        if self.inspect.is_some() {
            outln!("{}", self.inspect_status_line());
            if let Some(window) = &self.window {
                window.set_title(&self.inspect_title());
            }
        }
        Ok(())
    }

    /// The inspector status: current clip geometry, target file and pending
    /// assignments, so what is on screen is always identifiable.
    fn inspect_status_line(&self) -> String {
        let Some(inspect) = &self.inspect else {
            return self.base_title.clone();
        };
        let Some(file) = inspect.target_file() else {
            return format!(
                "clip-inspect clip={} files=0 pending=none saved={}",
                inspect.clip,
                inspect.saved_summary()
            );
        };
        let count = inspect.target_count().unwrap_or(0);
        let clip = inspect.clip.min(count.saturating_sub(1));
        let (frames, divisor, duration) = self.actors.file_clip_info(file, clip).map_or(
            (0, 0, 0.0),
            |info| {
                (
                    info.frame_count,
                    info.divisor,
                    info.frame_count as f64 * f64::from(info.divisor)
                        / crate::sra::ANIMATION_UNITS_PER_SECOND as f64,
                )
            },
        );
        format!(
            "clip-inspect clip={clip} frames={frames} divisor={divisor} dur={duration:.3} target={file} files={} pending={} saved={}",
            inspect.files.len(),
            inspect.pending_summary(),
            inspect.saved_summary()
        )
    }

    fn inspect_title(&self) -> String {
        match &self.inspect {
            Some(_) => format!("{} - {}", self.base_title, self.inspect_status_line()),
            None => self.base_title.clone(),
        }
    }

    fn refresh_inspect(&mut self, window: &Window) {
        if self.inspect.is_none() {
            return;
        }
        outln!("{}", self.inspect_status_line());
        window.set_title(&self.inspect_title());
    }

    fn save_inspect(&mut self, window: &Window) {
        let Some(inspect) = self.inspect.as_mut() else {
            return;
        };
        let report = inspect.save();
        for line in report.lines() {
            outln!("{line}");
        }
        window.set_title(&self.inspect_title());
    }

    /// The eye of a camera, off its place while a script shakes it.
    fn shaken(&self, eye: [f32; 3]) -> [f32; 3] {
        let offset = self.frame.shake().offset();
        std::array::from_fn(|axis| eye[axis] + offset[axis])
    }

    fn camera_view(&mut self, aspect: f32) -> CameraView {
        if let Some(cutscene) = &self.cutscene {
            let real_tick = self.cutscene_tick();
            // The script camera runs on the real clock past the dialogue end
            // and hands the view back to the player camera at its restore tick;
            // the measured/chain cameras hold the dialogue-end tick.
            let tick = if matches!(&cutscene.camera, SceneCamera::Script(_)) {
                real_tick
            } else {
                cutscene.camera_tick(real_tick)
            };
            // Before mode 5 / after the restore the cutscene camera is not in
            // charge: keep the normal camera (the player camera below).
            if cutscene.camera.active(tick) {
                let eye_world = cutscene.camera.eye(tick);
                // A shot keeps its authored look direction for the whole window; the
                // chain looks at its next sample and holds the eye once the scene has
                // ended.
                let target_world = cutscene.camera.target(tick, cutscene.ended(real_tick));
                let roll = cutscene.camera.roll(tick);
                let transform = self.assets.transform();
                self.sight = Sight::Free;
                return CameraView {
                    mvp: third_person_mvp_roll(
                        transform.apply(eye_world),
                        transform.apply(target_world),
                        aspect,
                        roll,
                        transform.scale,
                    ),
                };
            }
        }
        if let Some(view) = self.frame.scene_camera() {
            let transform = self.assets.transform();
            let near = |name: &str| self.region.places().iter().find(|place| place.doors.len() == 1 && place.name.eq_ignore_ascii_case(name));
            self.sight = self.frame.scene_room().and_then(near).map_or(Sight::Free, |place| Sight::Behind(place.doors[0].number));
            return CameraView {
                mvp: third_person_mvp_roll(transform.apply(self.shaken(view.eye)), transform.apply(view.target), aspect, view.roll, transform.scale),
            };
        }
        if let Some(cinematic) = &self.cinematic {
            let tick = self.frame.ticks();
            let eye_world = cinematic.eye(tick);
            // Look toward the next sample, across a track boundary if needed;
            // the shared MVP builder keeps a stable basis past the end.
            let target_world = cinematic.eye(tick.saturating_add(1));
            let transform = self.assets.transform();
            self.sight = Sight::Free;
            return CameraView {
                mvp: third_person_mvp(
                    transform.apply(eye_world),
                    transform.apply(target_world),
                    aspect,
                    transform.scale,
                ),
            };
        }
        if let Some(camera) = &self.cam_path {
            let tick = u32::try_from(self.frame.ticks()).unwrap_or(u32::MAX);
            let eye_world = camera.eye(tick);
            // Look toward the next sample; the shared MVP builder keeps a
            // sane basis when the spline has stopped and both points coincide.
            let target_world = camera.eye(tick.saturating_add(1));
            let transform = self.assets.transform();
            self.sight = Sight::Free;
            return CameraView {
                mvp: third_person_mvp(transform.apply(eye_world), transform.apply(target_world), aspect, transform.scale),
            };
        }
        let mode = if self.cutscene.is_some() || self.runtime_follow_camera() {
            CameraMode::Player
        } else {
            self.mode
        };
        match mode {
            CameraMode::Orbit => {
                self.orbit.tick(self.last_dt);
                self.sight = Sight::Closed;
                CameraView {
                    mvp: self.orbit.mvp(aspect),
                }
            }
            CameraMode::Fly => {
                let (forward, strafe, rise) = self.keys.axes();
                self.sight = Sight::Free;
                self.fly
                    .fly(forward, strafe, rise, self.last_dt, self.keys.fast);
                CameraView {
                    mvp: self.fly.mvp(aspect),
                }
            }
            CameraMode::Player => {
                // Where it stands is part of the simulation; only the mouse
                // turns it from here.
                let view = self.frame.follow_view().unwrap_or_default();
                let (eye_world, target_world) = (view.eye, view.target);
                let eye_world = self.shaken(eye_world);
                let transform = self.assets.transform();
                let whole = |point: [f32; 3]| point.map(|value| value.round() as i32);
                self.sight = Sight::Follow { player: whole(target_world), eye: whole(eye_world) };
                let tilt = self.cutscene.as_ref().map_or(0.0, |cutscene| match &cutscene.camera {
                    SceneCamera::Script(script) => script.tilt(self.cutscene_tick()),
                    SceneCamera::Shots(_) | SceneCamera::Chain(_) => 0.0,
                });
                CameraView {
                    mvp: third_person_mvp_tilt_roll(
                        transform.apply(eye_world),
                        transform.apply(target_world),
                        aspect,
                        tilt,
                        0.0,
                        transform.scale,
                    ),
                }
            }
        }
    }

    fn set_mode(&mut self, mode: CameraMode) {
        self.mode = mode;
        self.frame.forgets_ring();
        for button in InputButton::ALL {
            self.frame.queue_input(InputEvent::release(button));
        }
        self.hold_mouse();
    }

    /// The title and the main menu fill the window.
    fn draw_title(&mut self, window: &Window) -> Result<(), RenderError> {
        let size = window.inner_size();
        let (Some(backend), Some(title), 1.., 1..) = (&mut self.backend, &self.title_menu, size.width, size.height) else { return Ok(()) };
        let view = self.title_view.get_or_insert_with(|| TitleView::new(backend, &self.bigfile));
        let size = [size.width, size.height];
        if let Some(ending) = &self.ending {
            return backend.draw_page(&mut view.show_ending(backend, ending, size), 0.0);
        }
        let mut layer = view.show(backend, title, None, None, size);
        backend.draw_page(&mut layer, title.black())
    }

    /// Speak a line of a scene.
    fn say(&mut self, path: &Path) {
        let mute = self.mute;
        let voice = self.scene_voice.get_or_insert_with(|| {
            let (voice, warning) = VoicePlayer::new(mute);
            if let Some(reason) = warning {
                outln!("scene audio unavailable: {reason}");
            }
            voice
        });
        voice.set_level(loudness(self.settings.speech), false);
        if let Some(error) = voice.play_line(path) {
            outln!("scene audio: {error}");
        }
    }

    /// The game is over: its ending goes over the title that comes next.
    fn end(&mut self) -> Result<(), RunError> {
        self.to_title()?;
        let chance = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.subsec_millis() as usize);
        self.ending = Some(Ending::open(&self.bigfile, chance));
        Ok(())
    }

    fn tick_ending(&mut self, seconds: f32) {
        let pad = self.pad.state().up_and_down();
        let held = [self.keys.menu[0] || pad[0], self.keys.menu[1] || pad[1]];
        let Some(ending) = &mut self.ending else { return };
        let (heard, over) = ending.tick(seconds, held);
        for sound in heard {
            match sound {
                Sound::Voice(path) => self.say(&path),
                Sound::Hush => self.scene_voice = None,
                Sound::Song(side, path) => self.songs()[side].play_song(path),
                Sound::Level(side, level) => {
                    let level = level * loudness(self.settings.music);
                    self.songs()[side].set_level(level, false);
                }
            }
        }
        if over {
            (self.ending, self.songs, self.scene_voice) = (None, None, None);
        }
    }

    fn songs(&mut self) -> &mut [VoicePlayer; 2] {
        let mute = self.mute;
        self.songs.get_or_insert_with(|| [(); 2].map(|()| VoicePlayer::new(mute).0))
    }

    /// A key while the menu shows.
    fn press_title(&mut self, key: &Key) {
        let press = match key {
            Key::Named(NamedKey::ArrowUp) => Press::Up,
            Key::Named(NamedKey::ArrowDown) => Press::Down,
            Key::Named(NamedKey::ArrowLeft) => Press::Left,
            Key::Named(NamedKey::ArrowRight) => Press::Right,
            Key::Named(NamedKey::Enter | NamedKey::Space) => Press::Accept,
            Key::Named(NamedKey::Escape) => Press::Back,
            _ => return,
        };
        self.press_menu(press);
    }

    fn press_menu(&mut self, press: Press) {
        if let Some(ending) = &mut self.ending {
            if press == Press::Accept {
                ending.press();
            }
            return;
        }
        let Some(title) = &mut self.title_menu else { return };
        let heard = title.press(press);
        self.keep_settings();
        if heard && let Some(sounds) = &mut self.sounds {
            sounds.menu();
        }
    }

    /// Keep what changed in the options.
    fn keep_settings(&mut self) {
        let Some(title) = &mut self.title_menu else { return };
        if title.take_change() {
            self.settings = title.settings.clone();
            if let Err(error) = self.settings.save(&Settings::file()) {
                outln!("cannot keep the options: {error}");
            }
            // Their texts and letters may be of another language now.
            (self.advice, self.title_view) = (None, None);
            self.apply_settings();
        }
    }

    /// Give the volumes of the options to what plays; a game that waits is
    /// silent, but for its music.
    fn apply_settings(&mut self) {
        self.hold_mouse();
        let held = self.title_menu.is_some();
        let Settings { sound, music, speech, .. } = self.settings;
        if let Some(sounds) = &mut self.sounds {
            sounds.set_level(loudness(sound), loudness(music), held);
        }
        if let Some(voice) = &self.scene_voice {
            voice.set_level(loudness(speech), held);
        }
    }

    /// Hold the game under its menu.
    fn pause(&mut self) {
        if self.frame.turned().is_some() {
            return;
        }
        self.set_mode(self.mode);
        self.let_go();
        let can_save = self.frame.can_save();
        self.title_menu = Some(Title::pause(&self.bigfile, self.settings.clone(), shelf(&self.options), can_save));
        self.apply_settings();
        if let Some(sounds) = &mut self.sounds {
            sounds.menu();
        }
    }

    /// Leave the game for the title, with a new one ready behind it.
    fn to_title(&mut self) -> Result<(), RunError> {
        self.begin(None)?;
        self.title_menu = Some(Title::open(&self.bigfile, self.settings.clone(), shelf(&self.options)));
        self.apply_settings();
        Ok(())
    }

    /// Begin a game where they all begin: a new one, or one that was saved.
    fn begin(&mut self, memory: Option<Memory>) -> Result<(), RunError> {
        let experience = self.options.experience.clone();
        let world = World::load_with(&self.bigfile, PlayOptions::DEFAULT_UNIT, experience).map_err(RunError::World)?;
        self.assets.reload(&self.bigfile, &world.level).map_err(RunError::scene)?;
        self.frame = new_frame(world, &self.options, &mut self.assets);
        boot_saved(&mut self.frame, &self.bigfile, &memory)?;
        self.region = Region::of(memory.unwrap_or_default());
        self.rooms.clear();
        self.actors = ActorAnimations::default();
        self.flames = Default::default();
        self.head = Head::default();
        (self.spiral, self.glyphs, self.spiral_frame) = (Spiral::default(), GlyphDisplay::default(), 0);
        (self.spoken, self.cutscene, self.scene_voice) = (None, None, None);
        self.reload_actors();
        self.unit_changed();
        self.reload_vmo_table();
        if self.sounds.is_some() {
            self.sounds = Some(Soundscape::open(&self.bigfile).0);
        }
        Ok(())
    }

    /// Whether the keys move Raziel.
    fn plays(&self) -> bool {
        self.control_mode() == CameraMode::Player && !self.script_camera_active()
    }

    /// A key or a button of the mouse that the player chose for Raziel. False
    /// when it does nothing with him.
    fn play_key(&mut self, key: KeyId, down: bool) -> bool {
        let Some(button) = self.settings.keys.button(key).filter(|_| self.plays()) else { return false };
        self.play_button(button, down);
        true
    }

    fn play_button(&mut self, button: InputButton, down: bool) {
        // The activation is logged; `about_to_wait` drains and prints it once.
        // The original has one button: with nothing to use near him, Raziel
        // attacks.
        let used = button == InputButton::Action
            && down
            && !self.frame.player_held()
            && self.frame.activate_nearest(InteractTrigger::Key).is_some();
        if !used {
            self.frame.queue_input(if down { InputEvent::press(button) } else { InputEvent::release(button) });
        }
    }

    /// Everything that is held is let go.
    fn let_go(&mut self) {
        self.keys = CameraKeys::default();
        self.frame.set_stick([0; 2]);
        self.frame.forgets_ring();
        for button in InputButton::ALL {
            self.frame.queue_input(InputEvent::release(button));
        }
    }

    /// Make the pad feel what happened. What the menus stop still dies away.
    fn shake_pad(&mut self, seconds: f32) {
        let eye = self.frame.view().eye;
        let shocks = self.frame.take_shocks().into_iter().chain(self.flames.take_shocks(eye));
        for shock in shocks.filter(|_| self.settings.vibration) {
            self.rumble.take(shock);
        }
        self.rumble.advance(seconds);
        let feels = self.settings.vibration && self.window.as_ref().is_some_and(|window| window.has_focus());
        self.pad.shake(if feels { self.rumble.levels() } else { [0; 2] });
    }

    /// What the player does on the pad, `seconds` after the last time.
    fn play_pad(&mut self, seconds: f32) {
        if self.window.as_ref().is_some_and(|window| window.has_focus()) { self.pad.poll() } else { self.pad.rest() }
        self.by_pad |= self.pad.is_used();
        if let Some(title) = &mut self.title_menu {
            if title.waits() {
                for (button, _) in self.pad.changes().filter(|change| change.1) {
                    self.bind(KeyId::of_pad(button));
                }
                return;
            }
            for button in self.pad.menu_presses() {
                self.press_menu(match button {
                    PadButton::Up => Press::Up,
                    PadButton::Down => Press::Down,
                    PadButton::Left => Press::Left,
                    PadButton::Right => Press::Right,
                    PadButton::A | PadButton::Menu => Press::Accept,
                    PadButton::B => Press::Back,
                    _ => continue,
                });
            }
            return;
        }
        if !self.plays() || self.inspect.is_some() {
            return;
        }
        for (button, down) in self.pad.changes() {
            if (button, down) == (PadButton::Menu, true) {
                return self.pause();
            }
            if let Some(button) = KeyId::of_pad(button).and_then(|key| self.settings.pad.button(key)) {
                self.play_button(button, down);
            }
        }
        let state = self.pad.state();
        self.frame.set_stick(state.left);
        if self.frame.player_held() {
            return;
        }
        let looks = self.frame.look().is_some();
        let turn = if looks { pad::look_turn(state.right, self.settings.sensitivity) } else { pad::camera_turn(state.right, self.settings.sensitivity) };
        let back = [!self.settings.invert_across, self.settings.invert_up];
        let whole = [0, 1].map(|axis| {
            let turned = turn[axis] * seconds * 30.0;
            self.pad_turn[axis] += if back[axis] { -turned } else { turned };
            let whole = self.pad_turn[axis].trunc();
            self.pad_turn[axis] -= whole;
            whole as i32
        });
        if whole != [0; 2] {
            self.frame.camera_by_mouse(false);
            self.turn_view(i64::from(whole[0]), whole[1]);
        }
    }

    /// The player turns his look, or the camera behind him. `tilt` goes down.
    fn turn_view(&mut self, yaw: i64, tilt: i32) {
        if self.frame.look().is_some() {
            self.frame.turn_look(yaw, -i64::from(tilt));
        } else {
            self.frame.turn_camera(yaw, tilt);
        }
    }

    /// The snow and the rain of this moment.
    fn let_fall(&mut self, scene: &mut crate::engine::scene::RenderScene, size: [u32; 2]) {
        let world = self.frame.world();
        let (name, tick) = (&world.level.name, self.frame.ticks());
        if !name.eq_ignore_ascii_case(&self.weather_in) {
            match self.region.places().iter().find(|place| place.name.eq_ignore_ascii_case(&self.weather_in)) {
                Some(place) => self.weather.shift(place.shift),
                None => self.weather.clear(),
            }
            self.weather_in.clone_from(name);
        }
        let Some(eye) = Eye::of(scene, size) else { return };
        self.weather.follow(self.frame.air(), self.frame.realm(), &eye, world.level.water, tick);
        scene.beams.extend(self.weather.drops(tick).map(|shape| Beam { shape, part: None }));
        if let Some(flake) = self.flames.flake(&self.assets) {
            scene.sprites.extend(self.weather.flakes(tick, flake));
        }
    }

    /// The new key of the action that waits for one in the options.
    fn bind(&mut self, key: Option<KeyId>) {
        let taken = self.title_menu.as_mut().zip(key).is_some_and(|(title, key)| title.take_key(key));
        if taken {
            self.keep_settings();
        }
        if taken && let Some(sounds) = &mut self.sounds {
            sounds.menu();
        }
    }

    /// Take the mouse to turn the camera, or give it back.
    fn hold_mouse(&self) {
        if let Some(window) = &self.window {
            let playing = self.title_menu.is_none() && self.inspect.is_none() && self.mode == CameraMode::Player;
            render::set_fly_cursor(window, self.title_menu.is_none() && self.mode == CameraMode::Fly || playing);
        }
    }

    /// Track held keys, cycle camera mode with `F`, move the player in player
    /// mode, and exit on `Esc`.
    fn handle_key(&mut self, window: &Window, event: &KeyEvent) -> bool {
        self.keys.update(event);
        self.by_pad = false;
        if let Some(title) = &self.title_menu {
            if event.state == ElementState::Pressed && !event.repeat {
                if title.waits() {
                    self.bind(key_id(event));
                } else {
                    self.press_title(&event.logical_key);
                }
            }
            return false;
        }
        let known = key_id(event).is_some_and(|key| event.repeat && self.plays() || self.play_key(key, event.state == ElementState::Pressed));
        if known && self.inspect.is_none() {
            return false;
        }
        if event.state == ElementState::Pressed && !event.repeat && self.inspect.is_some() {
            if matches!(&event.logical_key, Key::Named(NamedKey::Enter)) {
                self.save_inspect(window);
            } else {
                self.handle_inspect_key(window, &event.logical_key);
            }
        }
        if event.state == ElementState::Pressed && !event.repeat {
            match &event.logical_key {
                Key::Named(NamedKey::Escape) if self.mode == CameraMode::Player && self.inspect.is_none() => {
                    self.pause();
                    return false;
                }
                Key::Named(NamedKey::Escape) => return true,
                Key::Character(text) if text.eq_ignore_ascii_case("f") => {
                    self.set_mode(self.mode.next());
                }
                Key::Character(text) if text.eq_ignore_ascii_case("r") => {
                    self.orbit.reset();
                    self.fly = self.start;
                }
                Key::Character(text) if text.eq_ignore_ascii_case("g") => {
                    if self.cycle_warp() {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// Inspector keys, ignored when `--clip-inspect` is absent. `[`/`]` clamp to
    /// the target file's clip count, `1`..`5` assign the current clip to a
    /// state, `Z`/Backspace clear pending assignments and `Tab` cycles the
    /// target `.SRA`. Saving is Enter, handled by the caller.
    fn handle_inspect_key(&mut self, window: &Window, key: &Key) {
        let changed = {
            let Some(inspect) = self.inspect.as_mut() else {
                return;
            };
            let mut changed = false;
            match key {
                Key::Character(text) if text.as_str() == "[" => {
                    inspect.previous_clip();
                    changed = true;
                }
                Key::Character(text) if text.as_str() == "]" => {
                    inspect.next_clip();
                    changed = true;
                }
                Key::Character(text) if text.eq_ignore_ascii_case("z") => {
                    inspect.clear();
                    changed = true;
                }
                Key::Named(NamedKey::Backspace) => {
                    inspect.clear();
                    changed = true;
                }
                Key::Named(NamedKey::Tab) => {
                    inspect.next_file();
                    changed = true;
                }
                Key::Character(text) => {
                    let state = match text.as_str() {
                        "1" => Some(MotionState::Idle),
                        "2" => Some(MotionState::Moving),
                        "3" => Some(MotionState::Ascending),
                        "4" => Some(MotionState::Falling),
                        "5" => Some(MotionState::Landing),
                        _ => None,
                    };
                    if let Some(state) = state {
                        inspect.assign(state);
                        changed = true;
                    }
                }
                _ => {}
            }
            changed
        };
        if changed {
            self.refresh_inspect(window);
        }
    }

    /// Mouse orbit/pan/zoom in orbit mode, look in fly mode, and orbit the
    /// third-person boom in player mode.
    fn handle_mouse(&mut self, event: &WindowEvent) -> bool {
        let mode = self.control_mode();
        match event {
            WindowEvent::MouseInput { state, button, .. } => {
                if mode == CameraMode::Orbit {
                    if *state == ElementState::Pressed {
                        self.drag = Some(*button);
                    } else if self.drag == Some(*button) {
                        self.drag = None;
                    }
                } else if let Some(key) = KeyId::of_mouse(*button) {
                    self.play_key(key, *state == ElementState::Pressed);
                }
                true
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(previous) = self.mouse_last {
                    let (dx, dy) = ((position.x - previous.x) as f32, (position.y - previous.y) as f32);
                    match mode {
                        CameraMode::Fly => self.fly.look(dx, dy),
                        CameraMode::Orbit => match self.drag {
                            Some(MouseButton::Left) => self.orbit.apply_orbit(dx, dy),
                            Some(MouseButton::Right) => self.orbit.apply_pan(dx, dy),
                            _ => {}
                        },
                        // The mouse is held there: `device_event` has how it moves.
                        CameraMode::Player => {}
                    }
                }
                self.mouse_last = Some(*position);
                true
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if mode == CameraMode::Orbit {
                    let notches = match delta {
                        MouseScrollDelta::LineDelta(_, y) => *y,
                        MouseScrollDelta::PixelDelta(pixel) => (pixel.y / 50.0) as f32,
                    };
                    self.orbit.apply_zoom(notches);
                }
                true
            }
            _ => false,
        }
    }
}

impl ApplicationHandler for PlayApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Poll);
        let screen = event_loop.primary_monitor().map_or(1920, |monitor| monitor.size().width);
        let wide = (screen * 4 / 5).clamp(640, 1280);
        let window = match event_loop.create_window(
            Window::default_attributes()
                .with_title(&self.title)
                .with_inner_size(PhysicalSize::new(wide, wide * 9 / 16)),
        ) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                self.init_error = Some(format!("cannot create window: {error}"));
                event_loop.exit();
                return;
            }
        };
        let Some(bank) = self.bank.take() else {
            self.init_error = Some("texture bank missing".to_string());
            event_loop.exit();
            return;
        };
        match WgpuBackend::new(window.clone(), bank) {
            Ok(backend) => {
                self.backend = Some(backend);
                self.window = Some(window);
                self.hold_mouse();
            }
            Err(error) => {
                self.init_error = Some(error.to_string());
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(window) = self.window.clone() else {
            return;
        };
        if window_id != window.id() {
            return;
        }
        if let (Some(title), WindowEvent::MouseInput { state: ElementState::Pressed, button, .. }) = (&self.title_menu, &event)
            && title.waits()
        {
            return self.bind(KeyId::of_mouse(*button));
        }
        if matches!(event, WindowEvent::MouseInput { .. }) {
            self.by_pad = false;
        }
        if self.title_menu.is_none() && self.handle_mouse(&event) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(backend) = &mut self.backend {
                    backend.resize(size.width, size.height);
                }
                window.request_redraw();
            }
            WindowEvent::RedrawRequested if self.title_menu.as_ref().is_some_and(|title| !title.over_game()) => {
                if let Err(error) = self.draw_title(&window) {
                    self.init_error = Some(error.to_string());
                    event_loop.exit();
                }
            }
            WindowEvent::RedrawRequested => {
                let aspect = self.aspect();
                let camera = self.camera_view(aspect);
                let poses = self.actor_poses();
                let own = std::iter::once((self.frame.world().level.name.to_ascii_lowercase(), &mut self.frame));
                let others = self.region.units_mut().map(|(name, unit)| (name.clone(), unit));
                for (name, unit) in own.chain(others) {
                    self.flames.wound(&name, unit.take_wounds());
                    self.flames.light_up(&name, unit.take_touched());
                    let (waves, breaths) = unit.take_wet();
                    self.flames.wet(&name, waves, breaths);
                    if let Some(player) = unit.take_grasp() {
                        self.flames.grasp(&name, player);
                    }
                    for (id, number) in unit.take_effect_orders() {
                        self.flames.start_listed(&self.assets, &name, unit, id, number);
                    }
                }
                self.assets.apply_realm(self.frame.world(), self.frame.realm(), self.frame.day());
                let own = SceneAssets::own_fog(self.frame.world(), self.frame.realm(), self.frame.day());
                self.assets.set_fog(self.frame.air().fog(self.frame.world().level.unit_id, own));
                self.assets.set_back(self.frame.back());
                self.assets.set_shine(self.frame.live().iter().map(|(id, _)| (id, self.frame.shine(id))).collect());
                self.assets.set_skins(self.flames.skins(&self.frame.world().level.name.to_ascii_lowercase()));
                self.rooms.apply_realm(&self.region, self.frame.day());
                let seen = next_rooms::seen(self.region.places(), &camera.mvp, &self.assets.transform(), self.sight);
                let airs = {
                    let fog = |unit: &FrameState| self.frame.air().fog(unit.world().level.unit_id, SceneAssets::own_fog(unit.world(), unit.realm(), self.frame.day()));
                    let own = |name: &str| {
                        let unit = self.region.unit(name)?;
                        let [material, spectral] = SceneAssets::own_back(unit.world(), self.frame.day());
                        Some((unit.realm().back_color(material, spectral), fog(unit)))
                    };
                    next_rooms::airs(&seen, (self.frame.back(), fog(&self.frame)), own, &camera.mvp, &self.assets.transform())
                };
                self.next_backs = seen.iter().zip(&airs).map(|((place, _), air)| (place.name.clone(), air.back)).collect();
                let seen: Vec<_> = seen
                    .into_iter()
                    .map(|(place, part)| (place.name.clone(), place.shift, Some(part)))
                    .collect();
                let (seen, visitors) = next_rooms::with_visitors(&self.region, &self.frame, seen);
                let mut around = BTreeMap::new();
                for (name, ..) in &seen {
                    if !around.contains_key(name) {
                        around.insert(name.clone(), self.poses_beside(name));
                    }
                }
                let beside: Vec<Beside> = seen
                    .iter()
                    .filter_map(|(name, shift, part)| {
                        let unit = self.region.unit(name)?;
                        let live = unit.live();
                        let visitors = visitors.get(name).cloned().unwrap_or_default();
                        let shine = live.iter().map(|(id, _)| (id, unit.shine(id))).collect();
                        Some(Beside { name, shift: *shift, part: *part, visitors, live, poses: &around[name], shine, skins: self.flames.skins(name) })
                    })
                    .collect();
                let nobody = Vec::new();
                let lit = match self.region.shining() {
                    Some((place, unit)) if self.frame.shining().is_none() => (unit, around.get(&place.name).unwrap_or(&nobody), Some(place.shift)),
                    _ => (&self.frame, &poses, None),
                };
                let glow = torch_glow(&mut self.assets, lit.0, lit.1, lit.2, self.frame.ticks());
                self.assets.set_glow(glow);
                if let Some(sounds) = &mut self.sounds {
                    sounds.clips(&self.frame, [0; 3], &poses);
                    for (name, poses) in &around {
                        let shift = seen.iter().find(|(seen, ..)| seen == name).map_or([0; 3], |(_, shift, _)| *shift);
                        if let Some(unit) = self.region.unit(name) {
                            sounds.clips(unit, shift, poses);
                        }
                    }
                }
                // How the one he finishes stands, until its body breaks.
                if let Some(torn) = self.frame.torn()
                    && let Some(pose) = poses.iter().find(|pose| pose.actor == torn)
                {
                    self.torn = Some(pose.clone());
                }
                // What else breaks keeps the pose that it had then.
                let wrecks = self.frame.wrecks();
                self.broken.retain(|pose| wrecks.iter().any(|wreck| wreck.id == pose.actor));
                for wreck in wrecks {
                    if !self.broken.iter().any(|pose| pose.actor == wreck.id) {
                        let found = |poses: &[ActorPose]| poses.iter().find(|pose| pose.actor == wreck.id).cloned();
                        self.broken.extend(found(&self.last_poses).or_else(|| found(&poses)));
                    }
                }
                self.last_poses.clone_from(&poses);
                let (torn, kept) = (&self.torn, &self.broken);
                let debris = |frame: &FrameState, unit: Option<&str>, shift: [i32; 3], part| {
                    let shines: Vec<_> = frame.wrecks().iter().map(|wreck| frame.shine(wreck.id)).collect();
                    let wrecks = frame.wrecks().to_vec().into_iter().zip(shines);
                    let unit = unit.map(str::to_string);
                    let (flying, here) = (frame.flying(), unit.clone());
                    wrecks
                        .map(move |(wreck, shine)| {
                            let pose = torn.clone().filter(|pose| pose.actor == wreck.id && wreck.object.class == RenderClass::Monster);
                            let pose = pose.or_else(|| kept.iter().find(|pose| pose.actor == wreck.id && unit.is_none()).cloned());
                            Debris { wreck, unit: unit.clone(), shift, part, pose, shine }
                        })
                        .chain(flying.into_iter().map(move |wreck| Debris { wreck, unit: here.clone(), shift, part, pose: None, shine: Shine::default() }))
                        .collect::<Vec<_>>()
                };
                let mut broken = debris(&self.frame, None, [0; 3], None);
                for unit in beside.iter().filter(|unit| unit.part.is_some()) {
                    broken.extend(self.region.unit(unit.name).into_iter().flat_map(|frame| debris(frame, Some(unit.name), unit.shift, unit.part)));
                }
                self.assets.set_debris(broken);
                self.assets.set_count((self.frame.ticks() / 2) as u32);
                let live = self.frame.live();
                let mut scene = self.assets.build_region(live, camera, &poses, &self.rooms, &beside);
                let (here, tick) = (&self.frame.world().level.name.to_ascii_lowercase(), self.frame.ticks());
                let victim = self.frame.player().and_then(|id| {
                    let object = live.get(id).ok().filter(|object| object.visible)?;
                    self.assets.bones_in_world(object, poses.iter().find(|pose| pose.actor == id))
                });
                let victim = victim.unwrap_or_default();
                self.flames.see_victim(victim.clone());
                self.flames.follow(&mut self.assets, here, &self.frame, &poses, tick);
                scene.sprites.extend(self.flames.sprites(here, tick, [0; 3], None));
                scene.beams.extend(self.flames.beams(here, tick, [0; 3], None));
                scene.beams.extend(force_light(&mut self.assets, &self.frame, &poses, [0; 3], None));
                scene.shadows.extend(shadows(&mut self.assets, &self.frame, &poses, [0; 3], |_| Some(None)));
                let (squares, light) = self.flames.reaver(&mut self.assets, &self.frame, &poses, [0; 3], None);
                scene.sprites.extend(squares);
                scene.beams.extend(light);
                let mut flash = self.flames.flash(here);
                for unit in &beside {
                    if let Some(frame) = self.region.unit(unit.name) {
                        // The lights are not told apart: they show where a visitor does.
                        let part = unit.visitors.values().next().copied().unwrap_or(unit.part);
                        self.flames.see_victim(victim.iter().map(|at| [0, 1, 2].map(|axis| at[axis] - unit.shift[axis])).collect());
                        self.flames.follow(&mut self.assets, unit.name, frame, unit.poses, tick);
                        scene.sprites.extend(self.flames.sprites(unit.name, tick, unit.shift, part));
                        scene.beams.extend(self.flames.beams(unit.name, tick, unit.shift, part));
                        scene.beams.extend(force_light(&mut self.assets, frame, unit.poses, unit.shift, part));
                        scene.shadows.extend(shadows(&mut self.assets, frame, unit.poses, unit.shift, |id| unit.visitors.get(&id).copied().or(unit.part.map(Some))));
                        let other = self.flames.flash(unit.name);
                        flash = [0, 1, 2].map(|part| flash[part] + other[part]);
                    }
                }
                self.let_fall(&mut scene, window.inner_size().into());
                scene.flash = flash;
                scene.airs = airs;
                scene.gate = next_rooms::gate_cut(self.region.places(), &scene.camera.mvp, &self.assets.transform());
                let sheet = self.frame.gate_grey().and_then(|grey| next_rooms::gate_sheet(self.region.places(), &scene.camera.mvp, &self.assets.transform(), grey));
                if let Some(sheet) = sheet {
                    scene.add(sheet);
                }
                if let Some(backend) = &mut self.backend {
                    backend.set_black(self.frame.fade().black());
                    backend.set_turned(self.frame.turned());
                    let tick = self.frame.ticks();
                    let text = match (&self.cutscene, &self.spoken) {
                        _ if !self.subtitles || !self.settings.subtitles => "",
                        (Some(cutscene), _) if tick < cutscene.end_tick => cutscene.timeline.active_text(cutscene::elapsed_ms(tick)),
                        (None, Some(spoken)) => spoken.at(tick),
                        _ => "",
                    };
                    let advice = self.frame.hint().filter(|_| self.settings.hints).and_then(|hint| {
                        let texts = self.advice.get_or_insert_with(|| Advice::load(&self.bigfile));
                        let keys = if self.by_pad { &self.settings.pad } else { &self.settings.keys };
                        Some((texts.text(hint.number, keys)?, hint.risen()))
                    });
                    let size = window.inner_size();
                    let bar = self.frame.health_bar().filter(|_| self.mode == CameraMode::Player && self.inspect.is_none());
                    // The display moves 30 times in a second.
                    let frames = (tick / 2).saturating_sub(self.spiral_frame).min(60);
                    self.spiral_frame = tick / 2;
                    if let Some(bar) = bar {
                        (0..frames).for_each(|_| self.spiral.tick(bar));
                        let realm = self.frame.realm();
                        (0..frames).for_each(|_| self.compass.tick(realm.morph_time(), realm.morph_type() != 0));
                        (0..frames).for_each(|_| self.glyphs.tick(self.frame.ring(), self.frame.took_energy()));
                        (0..self.menu_frames as u32).for_each(|_| self.glyphs.tick_pause());
                    }
                    self.menu_frames = self.menu_frames.fract();
                    let health = bar.map(|_| &self.spiral);
                    let turn = self.frame.follow_view().map_or(0.0, |view| compass::turn(view.eye, view.target));
                    let compass = bar.filter(|_| self.settings.compass).map(|_| (self.compass, turn, self.glyphs.compass()));
                    let skin = self.glyph_skin.get_or_insert_with(|| self.assets.object_bytes(glyph_display::OBJECT).and_then(|bytes| glyph_display::Skin::read(&bytes)).unwrap_or_default());
                    let glyphs = bar.map_or(Vec::new(), |_| self.glyphs.icons(&self.frame, skin));
                    let light = bar.map_or(0.0, |_| self.glyphs.sheet(&self.frame, skin));
                    scene.flash = scene.flash.map(|part| part + light);
                    let over = self.frame.player_position().map(|[x, y, z]| [x, y, z + glyph_display::OVER]);
                    let over = over.and_then(|at| next_rooms::in_window(at, &scene.camera.mvp, &self.assets.transform())).unwrap_or_default();
                    let glyphs_at = glyph_display::middle(over, 240.0 * size.width as f32 / size.height.max(1) as f32);
                    let energy = bar.and_then(|_| self.glyphs.counter(&self.frame));
                    let mark = bar.filter(|_| self.settings.near_hints && self.cutscene.as_ref().is_none_or(|cutscene| tick >= cutscene.end_tick)).and_then(|_| self.frame.to_use());
                    let mark = mark.and_then(|at| next_rooms::in_window(at, &scene.camera.mvp, &self.assets.transform()));
                    let shown = Shown { health, compass, black: self.frame.fade().black(), spoken: text, advice, mark, glyphs, glyphs_at, energy };
                    let drawn = if let (Some(title), 1.., 1..) = (&self.title_menu, size.width, size.height) {
                        let view = self.title_view.get_or_insert_with(|| TitleView::new(backend, &self.bigfile));
                        let mut layer = view.show(backend, title, health, shown.energy.as_ref(), [size.width, size.height]);
                        backend.draw_under(&scene, [0.0, 0.0, size.width as f32, size.height as f32], &mut layer)
                    } else if shown.is_empty() || size.width == 0 || size.height == 0 {
                        backend.draw(&scene)
                    } else {
                        let view = self.title_view.get_or_insert_with(|| TitleView::new(backend, &self.bigfile));
                        let mut layer = view.over_game(backend, &shown, [size.width, size.height]);
                        backend.draw_under(&scene, [0.0, 0.0, size.width as f32, size.height as f32], &mut layer)
                    };
                    if let Err(error) = drawn {
                        self.init_error = Some(error.to_string());
                        event_loop.exit();
                    }
                }
            }
            WindowEvent::Focused(false) => self.let_go(),
            WindowEvent::Focused(true) => self.hold_mouse(),
            WindowEvent::KeyboardInput { event, .. } => {
                if self.handle_key(&window, &event) {
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    /// The mouse turns the camera behind Raziel.
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let DeviceEvent::MouseMotion { delta: (dx, dy) } = event else { return };
        if self.title_menu.is_some() || self.inspect.is_some() || !self.plays() || self.frame.player_held() {
            return;
        }
        let turning = if self.frame.look().is_some() { PLAYER_LOOK_SENSITIVITY } else { [PLAYER_ORBIT_SENSITIVITY; 2] };
        let speed = turning.map(|speed| speed * f64::from(self.settings.sensitivity) / 5.0);
        let turned = |pixels: f64, back: bool, speed: f64| ((if back { -pixels } else { pixels }) * speed).round();
        let (across, up) = (turned(-dx, self.settings.invert_across, speed[0]), turned(dy, self.settings.invert_up, speed[1]));
        self.frame.camera_by_mouse(true);
        self.turn_view(across as i64, up as i32);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.last_dt = dt;
        self.frame.day_mut().set_days(self.settings.days);
        self.play_pad(dt);
        self.shake_pad(dt);
        if let Some(title) = &mut self.title_menu {
            title.by_pad = self.by_pad;
        }
        if self.ending.is_some() {
            self.last_dt = 0.0;
            self.tick_ending(dt);
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            return;
        }
        if let Some(title) = &mut self.title_menu {
            let mut order = title.tick(dt);
            self.menu_frames += dt * 30.0;
            self.last_dt = 0.0;
            if let Some(Order::Load(slot)) = order {
                let memory = Memory::load(&shelf(&self.options).file(slot));
                order = Some(if memory.is_some() { Order::Start } else { Order::ToTitle });
                if let Err(error) = memory.map_or(Ok(()), |memory| self.begin(Some(memory))) {
                    self.init_error = Some(error.to_string());
                    event_loop.exit();
                    return;
                }
            }
            match order {
                Some(Order::Quit) => event_loop.exit(),
                Some(Order::Save(slot)) => {
                    let saved = self.region.remember(&self.frame).save(&shelf(&self.options).file(slot));
                    if let Err(error) = saved {
                        outln!("cannot save the game: {error}");
                    }
                }
                Some(Order::ToTitle) => {
                    if let Err(error) = self.to_title() {
                        self.init_error = Some(error.to_string());
                        event_loop.exit();
                        return;
                    }
                }
                Some(Order::Start | Order::Resume) => {
                    (self.title_menu, self.mouse_last) = (None, None);
                    self.apply_settings();
                    if order == Some(Order::Start) {
                        self.set_mode(CameraMode::Player);
                    }
                }
                Some(Order::Load(_)) | None => {}
            }
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            return;
        }
        let ticks = self.frame.frame(Duration::from_secs_f32(dt));
        let around = ticks.and_then(|ticks| (0..ticks).try_for_each(|_| self.region.tick(&mut self.frame)));
        if let Err(error) = around {
            self.init_error = Some(format!("simulation tick failed: {error}"));
            event_loop.exit();
            return;
        }
        if self.frame.ended() {
            if let Err(error) = self.end() {
                self.init_error = Some(error.to_string());
                event_loop.exit();
            }
            return;
        }
        let cutscene_tick = self.cutscene_tick();
        if let Some(cutscene) = self.cutscene.as_mut() {
            cutscene.update(cutscene_tick);
        }
        if !self.cutscene_restored
            && self.cutscene.is_some()
            && self.script_camera_finished()
        {
            self.cutscene = None;
            self.mode = CameraMode::Player;
            self.cutscene_restored = true;
        }
        self.follow_roamers();
        self.apply_script_anim();
        self.show_scenes();
        self.sound_around();
        print_interaction_lines(&mut self.frame);
        if let Some(door) = self.frame.take_crossing()
            && let Err(error) = self.walk_through(&door)
        {
            self.init_error = Some(error.to_string());
            event_loop.exit();
            return;
        }
        if self.frame.ticks() > 0
            && let Err(error) = self.load_around()
        {
            self.init_error = Some(error.to_string());
            event_loop.exit();
            return;
        }
        // One-shot `--warp-to`: swap after the first completed tick, so the
        // normal boot path runs first instead of being bypassed.
        if self.warp_to.is_some() && self.frame.ticks() >= 1 {
            let target = self.warp_to.take().expect("checked above");
            if let Err(error) = self.perform_warp(&target, WarpReason::Flag) {
                self.init_error = Some(error.to_string());
                event_loop.exit();
                return;
            }
        }
        // What came in later needs its clips too.
        if self.newcomers != self.frame.newcomers() {
            self.newcomers = self.frame.newcomers();
            self.actors_loaded = false;
        }
        // Reload per-actor animations only after the swapped unit's boot actors
        // have materialized in stage 18 of a real tick.
        if let Some(since) = self.actor_reload_after {
            if self.frame.ticks() > since {
                self.actor_reload_after = None;
                self.actors_loaded = false;
            }
        }
        if let Err(error) = self.load_actors_if_ready() {
            self.init_error = Some(error);
            event_loop.exit();
            return;
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::engine::daytime::Daytime;
    use super::{
        CameraMode, CinematicCamera, ClipAssignment, ClipInspector, CullReport, InputScript,
        
        PlayError, PlayOptions, RunError, apply_script_tick, authored_frame,
        campath_placement, clip_assign_lines, cull_report, format_utc, load_cinematic,
        resolve_clip_assignments, run_script_ticks, third_person_mvp,
        write_clip_assign,
    };
    use crate::campath::Campath;
    use crate::engine::clock::ObjectTick;
    use crate::engine::collision::CollisionMesh;
    use crate::engine::actors::{ActorAnimation, LabelStore};
    use crate::engine::frame::FrameState;
    use crate::engine::input::InputButton;
    use crate::engine::live::LiveId;
    use crate::engine::world::World;
    use crate::level::{ObjectRecord, ObjectReport};
    use crate::sra::{
        ClipError, ClipMap, MotionState, SraAnimation, synthetic_multi_clip_container,
    };
    use std::path::PathBuf;

    fn argv(input: &[&str]) -> Vec<String> {
        input.iter().map(|token| token.to_string()).collect()
    }

    fn parse(input: &[&str]) -> Result<PlayOptions, PlayError> {
        PlayOptions::parse(&argv(input))
    }

    fn report(objects: Vec<ObjectRecord>) -> ObjectReport {
        ObjectReport {
            room_offset: 0,
            count: objects.len() as u32,
            array_offset: 0,
            unit_id: None,
            objects,
        }
    }

    #[test]
    fn one_authored_frame_is_two_engine_ticks() {
        // The sampler clock is 1/30 s per authored frame and the engine ticks at
        // 60 Hz, so the campath must advance one frame every two ticks.
        assert_eq!(authored_frame(0), 0);
        assert_eq!(authored_frame(1), 0);
        assert_eq!(authored_frame(2), 1);
        assert_eq!(authored_frame(11), 5);
    }

    #[test]
    fn cam_path_is_rejected_when_the_unit_places_no_campath() {
        let world = World::from_report(
            "empty".to_string(),
            1,
            &report(vec![record("raziel", [0, 0, 0])]),
        );
        let error = campath_placement(&world, 0).expect_err("no campath is an error");
        assert!(
            matches!(&error, RunError::CamPath(detail) if detail.contains("places no campath")),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn cam_path_index_past_the_placed_campaths_is_a_clear_error() {
        let world = World::from_report(
            "under1".to_string(),
            1,
            &report(vec![record("campath", [1, 2, 3])]),
        );
        let error = campath_placement(&world, 1).expect_err("index 1 of 1");
        assert!(
            matches!(&error, RunError::CamPath(detail) if detail.contains("out of range")),
            "unexpected error: {error:?}"
        );
    }

    /// A synthetic campath keyed by `(frame delta, position)`, with zero
    /// tangents so the spline degenerates to straight segments.
    fn synthetic_campath(keys: &[(i16, [i16; 3])]) -> Campath {
        const BLOCK: u32 = 0x40;
        const STRIDE: usize = 0x20;
        let count = keys.len();
        let mut bytes = vec![0u8; BLOCK as usize + 0x38 + count * STRIDE];
        let block = BLOCK as usize;
        bytes[block..block + 4].copy_from_slice(&(BLOCK + 0x30).to_le_bytes());
        bytes[block + 0x30..block + 0x34].copy_from_slice(&(BLOCK + 0x38).to_le_bytes());
        bytes[block + 0x34..block + 0x36].copy_from_slice(&(count as u16).to_le_bytes());
        bytes[block + 0x36] = 0;
        bytes[block + 0x37] = 1;
        for (index, &(delta, position)) in keys.iter().enumerate() {
            let at = block + 0x38 + index * STRIDE;
            bytes[at..at + 2].copy_from_slice(&delta.to_le_bytes());
            for axis in 0..3 {
                let field = at + 0x02 + 2 * axis;
                bytes[field..field + 2].copy_from_slice(&position[axis].to_le_bytes());
            }
        }
        Campath::parse(&bytes, BLOCK).expect("synthetic campath is valid")
    }

    #[test]
    fn two_track_chain_hands_over_at_the_boundary_tick() {
        // The first track is 10 authored frames (20 ticks) from [0,0,0] to
        // [100,0,0]; the second is 4 frames (8 ticks) from [500,0,0] to
        // [900,0,0].
        let first = synthetic_campath(&[(10, [0, 0, 0]), (0, [100, 0, 0])]);
        let second = synthetic_campath(&[(4, [500, 0, 0]), (0, [900, 0, 0])]);
        let camera = CinematicCamera::from_campaths(vec![first, second]).expect("two tracks");
        // The boundary tick belongs to the first track and shows its last key.
        assert_eq!(camera.eye(20), [100.0, 0.0, 0.0]);
        // One tick later the second track begins and shows its first key.
        assert_eq!(camera.eye(21), [500.0, 0.0, 0.0]);
    }

    #[test]
    fn chain_total_duration_is_the_sum_of_frames_times_two() {
        let first = synthetic_campath(&[(10, [0, 0, 0]), (0, [100, 0, 0])]);
        let second = synthetic_campath(&[(4, [500, 0, 0]), (0, [900, 0, 0])]);
        let camera = CinematicCamera::from_campaths(vec![first, second]).expect("two tracks");
        assert_eq!(camera.total_ticks, (10u64 + 4) * 2);
    }

    #[test]
    fn zero_key_track_is_skipped_and_consumes_no_ticks() {
        let first = synthetic_campath(&[(10, [0, 0, 0]), (0, [100, 0, 0])]);
        let empty = synthetic_campath(&[]);
        let second = synthetic_campath(&[(4, [500, 0, 0]), (0, [900, 0, 0])]);
        let camera = CinematicCamera::from_campaths(vec![first, empty, second]).expect("tracks");
        assert_eq!(camera.tracks.len(), 2, "the empty track is skipped");
        assert_eq!(camera.total_ticks, 28, "the empty track consumes no ticks");
        // The second playable track starts where the first ended, not later.
        assert_eq!(camera.tracks[1].start_tick, 20);
        assert_eq!(camera.eye(21), [500.0, 0.0, 0.0]);
    }

    #[test]
    fn past_the_end_the_camera_holds_the_last_position() {
        let first = synthetic_campath(&[(10, [0, 0, 0]), (0, [100, 0, 0])]);
        let second = synthetic_campath(&[(4, [500, 0, 0]), (0, [900, 0, 0])]);
        let camera = CinematicCamera::from_campaths(vec![first, second]).expect("two tracks");
        // The total tick is the last track's last key.
        assert_eq!(camera.eye(camera.total_ticks), [900.0, 0.0, 0.0]);
        // Far past the end the same position is held.
        assert_eq!(camera.eye(camera.total_ticks + 10_000), [900.0, 0.0, 0.0]);
    }

    #[test]
    fn cinematic_with_no_campath_is_a_clear_error() {
        let world = World::from_report(
            "empty".to_string(),
            1,
            &report(vec![record("raziel", [0, 0, 0])]),
        );
        let error = load_cinematic(&world, std::path::Path::new("unused"))
            .expect_err("no campath is an error");
        assert!(
            matches!(&error, RunError::Cinematic(detail) if detail.contains("places no campath")),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn cinematic_together_with_cam_path_is_rejected() {
        let error = parse(&["--bigfile", "B", "--cinematic", "--cam-path", "0"])
            .expect_err("the two camera sources are mutually exclusive");
        assert_eq!(error, PlayError::CinematicWithCamPath);
    }

    #[test]
    fn cutscene_implies_the_cinematic_camera_and_owns_one_loaded_unit() {
        let cutscene = parse(&[
            "--bigfile", "B", "--cutscene", "ORC", "--lang", "en",
        ])
        .expect("a cutscene token parses");
        assert_eq!(cutscene.cutscene.as_deref(), Some("ORC"));
        assert_eq!(cutscene.lang, "EN", "--lang is canonicalised");
        assert!(!cutscene.mute);

        assert_eq!(
            parse(&["--bigfile", "B", "--cutscene", "ORC", "--cinematic"]),
            Err(PlayError::CutsceneWithCinematic)
        );
        assert_eq!(
            parse(&["--bigfile", "B", "--cutscene", "ORC", "--cam-path", "0"]),
            Err(PlayError::CutsceneWithCamPath)
        );
        assert_eq!(
            parse(&["--bigfile", "B", "--cutscene", "ORC", "--group", "oracle"]),
            Err(PlayError::CutsceneWithGroup)
        );
        assert_eq!(
            parse(&[
                "--bigfile", "B", "--headless", "--cutscene", "ORC", "--warp-at", "1:under2",
            ]),
            Err(PlayError::CutsceneWithWarp)
        );

        let muted = parse(&["--bigfile", "B", "--cutscene", "ORC", "--mute"])
            .expect("--mute parses");
        assert!(muted.mute && muted.subtitles);
        assert!(!parse(&["--bigfile", "B", "--no-subtitles"]).expect("--no-subtitles parses").subtitles);
        assert_eq!(parse(&["--bigfile", "B", "--time", "18:30"]).expect("--time parses").time, Some(Daytime::at(18, 30)));
        assert!(parse(&["--bigfile", "B", "--time", "24:00"]).is_err() && parse(&["--bigfile", "B", "--time", "9"]).is_err());
    }

    #[test]
    fn a_window_without_a_level_begins_at_the_title() {
        let begins = |more: &[&str]| parse(&[&["--bigfile", "B"], more].concat()).expect("parses").title;
        assert!(begins(&[]) && begins(&["--camera", "player", "--mute"]));
        assert!(!begins(&["--unit", "under1"]) && !begins(&["--headless"]) && !begins(&["--scene", "6"]));
    }

    fn record(name: &str, position: [i16; 3]) -> ObjectRecord {
        ObjectRecord {
            name: name.to_string(),
            position,
            object_type: 4,
            archetype: 0,
            instance_id: 1,
            flags: 0,
            rotation: [0; 3],
            spectral_offset: [0; 3],
            params: Vec::new(),
            spline_offset: 0,
            light_groups: [0; 2],
        }
    }

    /// A world that places the player but carries no collision mesh.
    fn free_world() -> World {
        World::from_report(
            "under1".to_string(),
            1,
            &report(vec![record("raziel", [0, 0, 0])]),
        )
    }

    /// A world with one constant-Y wall triangle in front of the player, so the
    /// horizontal sweep has no room to step along +Y.
    fn wall_world() -> World {
        let mut world = free_world();
        world.collision = CollisionMesh::from_room_triangles(
            &[[-100, 16, -100], [100, 16, -100], [0, 16, 100]],
            &[[0, 1, 2]],
        );
        world
    }

    fn playerless_world() -> World {
        World::from_report("under1".to_string(), 1, &report(Vec::new()))
    }

    #[test]
    fn defaults_fill_unit_camera_and_ticks() {
        let options = parse(&["--bigfile", "BIGFILE.DAT"]).expect("defaults must parse");
        assert_eq!(options.bigfile, PathBuf::from("BIGFILE.DAT"));
        assert_eq!(options.textures, None);
        assert_eq!(options.unit, "under1");
        assert_eq!(options.ticks, None);
        assert!(!options.headless);
        assert_eq!(options.camera, CameraMode::Fly);
        assert_eq!(options.sra, None);
        assert_eq!(options.sra_dir, None);
        assert_eq!(options.labels_store, None);
        assert_eq!(
            options.labels_store_path(),
            PathBuf::from(PlayOptions::REPO_LABELS_STORE),
            "the versioned repository copy wins over the home path"
        );
        assert!(
            options
                .labels_store_path_with(std::path::Path::new("missing-labels.json"))
                .ends_with(".sr1_clip_labels.json"),
            "a missing repository copy falls back to the probe's home path"
        );
        assert_eq!(options.anim_fps, super::ANIMATION_FPS);
        assert!(!options.anim_once);
        assert_eq!(
            (
                options.clip,
                options.clip_idle,
                options.clip_walk,
                options.clip_jump,
                options.clip_jump_up,
                options.clip_fall,
                options.clip_land
            ),
            (None, None, None, None, None, None, None)
        );
        assert_eq!(options.input_script, None);
        assert_eq!(options.player_pos, None);
        assert_eq!(options.cam_distance, None);
        assert_eq!(options.cam_height, None);
        assert_eq!(options.clip_inspect, None);
    }

    #[test]
    fn every_option_is_parsed() {
        let options = parse(&[
            "--bigfile",
            "BIGFILE.DAT",
            "--textures",
            "TEXTURES.BIG",
            "--unit",
            "under2",
            "--ticks",
            "120",
            "--headless",
            "--camera",
            "player",
            "--sra",
            "RAZIEL.SRA",
            "--sra-dir",
            "OBJECT",
            "--labels-store",
            "labels.json",
            "--anim-fps",
            "20",
            "--anim-once",
        ])
        .expect("full argv must parse");
        assert_eq!(options.bigfile, PathBuf::from("BIGFILE.DAT"));
        assert_eq!(options.textures, Some(PathBuf::from("TEXTURES.BIG")));
        assert_eq!(options.unit, "under2");
        assert_eq!(options.ticks, Some(120));
        assert!(options.headless);
        assert_eq!(options.camera, CameraMode::Player);
        assert_eq!(options.sra, Some(PathBuf::from("RAZIEL.SRA")));
        assert_eq!(options.sra_dir, Some(PathBuf::from("OBJECT")));
        assert_eq!(options.labels_store, Some(PathBuf::from("labels.json")));
        assert_eq!(options.anim_fps, 20);
        assert!(options.anim_once);
    }

    #[test]
    fn group_is_parsed_and_is_mutually_exclusive_with_unit() {
        let options = parse(&["--bigfile", "B", "--group", "cathy"])
            .expect("a group prefix must parse");
        assert_eq!(options.group.as_deref(), Some("cathy"));
        assert_eq!(
            options.unit, "under1",
            "the default unit stays unset; the group selects the rooms"
        );

        assert_eq!(
            parse(&[
                "--bigfile", "B", "--group", "cathy", "--unit", "under1"
            ]),
            Err(PlayError::UnitAndGroup),
            "the two selectors are mutually exclusive"
        );
        assert!(
            PlayError::UnitAndGroup
                .to_string()
                .contains("mutually exclusive")
        );

        let explicit = parse(&["--bigfile", "B", "--unit", "under2"]).expect("unit parses");
        assert_eq!(explicit.group, None);
    }

    #[test]
    fn warp_flags_parse_into_a_sorted_schedule() {
        let options = parse(&[
            "--bigfile", "B", "--headless", "--warp-at", "60:cathy28", "--warp-at",
            "120:skinnr4",
        ])
        .expect("warp-at schedule parses");
        assert_eq!(options.warp_to, None);
        assert_eq!(options.warp_at.len(), 2);
        assert!(options.has_warp_schedule());
        let schedule = options.headless_warp_schedule();
        assert_eq!(
            schedule.iter().map(|warp| warp.tick).collect::<Vec<_>>(),
            vec![60, 120]
        );
        assert_eq!(schedule[0].reason.as_str(), "script");

        let one_shot = parse(&["--bigfile", "B", "--headless", "--warp-to", "cathy28"])
            .expect("warp-to parses");
        let schedule = one_shot.headless_warp_schedule();
        assert_eq!(schedule.len(), 1);
        assert_eq!(
            schedule[0].tick, 1,
            "--warp-to must fire after the first completed tick, not before it"
        );
        assert_eq!(schedule[0].reason.as_str(), "flag");
    }

    #[test]
    fn warp_flags_enforce_their_mode_and_exclusivity() {
        assert_eq!(
            parse(&["--bigfile", "B", "--warp-at", "1:under2"]),
            Err(PlayError::WarpAtRequiresHeadless)
        );
        assert_eq!(
            parse(&["--bigfile", "B", "--headless", "--warp-cycle", "a,b"]),
            Err(PlayError::WarpCycleRequiresWindow)
        );
        assert!(matches!(
            parse(&[
                "--bigfile", "B", "--headless", "--warp-to", "a", "--warp-at", "1:b"
            ]),
            Err(PlayError::WarpConflict { .. })
        ));
        assert!(matches!(
            parse(&[
                "--bigfile", "B", "--headless", "--input-script", "forward:10",
                "--warp-to", "a",
            ]),
            Err(PlayError::WarpConflict { .. })
        ));
        assert!(matches!(
            parse(&["--bigfile", "B", "--headless", "--warp-at", "x:under2"]),
            Err(PlayError::InvalidWarpAt(_))
        ));
        let windowed = parse(&["--bigfile", "B", "--textures", "T", "--warp-cycle", "a,b"])
            .expect("warp-cycle parses without --headless");
        assert_eq!(
            windowed.warp_cycle.as_deref(),
            Some(&["a".to_string(), "b".to_string()][..])
        );
        assert!(!windowed.has_warp_schedule(), "the browse tool has no tick schedule");
    }

    #[test]
    fn label_store_lookup_is_explicit_then_repo_then_home() {
        let dir = tempfile::tempdir().expect("temp dir");
        let repo = dir.path().join("clip-labels.json");
        std::fs::write(&repo, "{}").expect("write the repository copy");

        let explicit = parse(&["--bigfile", "B", "--labels-store", "mine.json"])
            .expect("explicit store parses");
        assert_eq!(
            explicit.labels_store_path_with(&repo),
            PathBuf::from("mine.json"),
            "an explicit --labels-store wins even over an existing repo copy"
        );

        let default = parse(&["--bigfile", "B"]).expect("defaults parse");
        assert_eq!(
            default.labels_store_path_with(&repo),
            repo,
            "an existing repository copy is second in the lookup"
        );

        let missing = dir.path().join("absent.json");
        assert!(
            default
                .labels_store_path_with(&missing)
                .ends_with(".sr1_clip_labels.json"),
            "a missing repository copy falls through to the home path"
        );
    }

    #[test]
    fn label_store_sources_merge_repo_and_home_by_default() {
        let dir = tempfile::tempdir().expect("temp dir");
        let repo = dir.path().join("clip-labels.json");
        std::fs::write(&repo, "{}").expect("write the repository copy");

        let explicit = parse(&["--bigfile", "B", "--labels-store", "mine.json"])
            .expect("explicit store parses");
        assert_eq!(
            explicit.labels_store_sources_with(&repo),
            vec![PathBuf::from("mine.json")],
            "an explicit --labels-store is the only source"
        );

        let default = parse(&["--bigfile", "B"]).expect("defaults parse");
        let sources = default.labels_store_sources_with(&repo);
        assert_eq!(sources.len(), 2, "both copies are read and merged");
        assert_eq!(sources[0], repo, "the repository copy is the base");
        assert!(
            sources[1].ends_with(".sr1_clip_labels.json"),
            "the probe's home copy is the overlay"
        );

        let missing = dir.path().join("absent.json");
        let home_only = default.labels_store_sources_with(&missing);
        assert_eq!(home_only.len(), 1, "no repository copy means home only");
        assert!(home_only[0].ends_with(".sr1_clip_labels.json"));
    }

    #[test]
    fn clip_options_parse_and_resolve_against_the_clip_count() {
        let options = parse(&[
            "--bigfile",
            "B",
            "--sra",
            "R.SRA",
            "--clip-idle",
            "2",
            "--clip-walk",
            "4",
            "--clip-jump",
            "6",
        ])
        .expect("clip map must parse");
        let selection = options.clip_selection(10).expect("indices are in range");
        assert_eq!(
            selection.map,
            ClipMap {
                idle: 2,
                walk: 4,
                jump_up: 6,
                fall: 6,
                land: 6,
            },
            "--clip-jump is the all-three shortcut"
        );
        assert_eq!(selection.fixed, None);

        let fixed = parse(&["--bigfile", "B", "--clip", "7"]).expect("fixed clip parses");
        assert_eq!(fixed.clip_selection(10).expect("in range").fixed, Some(7));

        let defaults = parse(&["--bigfile", "B"]).expect("defaults parse");
        assert_eq!(
            defaults.clip_selection(10).expect("in range").map,
            ClipMap {
                idle: 0,
                walk: 2,
                jump_up: 9,
                fall: 9,
                land: 9,
            },
            "the measured defaults clamp to the last decoded clip"
        );
        assert_eq!(
            defaults.clip_selection(230).expect("in range").map,
            ClipMap {
                idle: 0,
                walk: 2,
                jump_up: 35,
                fall: 36,
                land: 37,
            },
            "the shipped player resolves the five measured indices"
        );

        let bad_map = parse(&["--bigfile", "B", "--clip-walk", "10"]).expect("parses");
        assert_eq!(
            bad_map.clip_selection(10),
            Err(ClipError::OutOfRange {
                clip: 10,
                clip_count: 10
            })
        );
        let bad_fixed = parse(&["--bigfile", "B", "--clip", "11"]).expect("parses");
        assert_eq!(
            bad_fixed.clip_selection(10),
            Err(ClipError::OutOfRange {
                clip: 11,
                clip_count: 10
            })
        );
        assert_eq!(
            parse(&["--bigfile", "B", "--clip", "x"]),
            Err(PlayError::InvalidClip("x".to_string()))
        );
    }

    #[test]
    fn each_clip_override_replaces_only_its_own_default() {
        let defaults = ClipMap::for_clip_count(230);
        assert_eq!(
            defaults,
            ClipMap {
                idle: 0,
                walk: 2,
                jump_up: 35,
                fall: 36,
                land: 37,
            },
            "the documented default map"
        );

        let idle = parse(&["--bigfile", "B", "--clip-idle", "64"])
            .expect("parses")
            .clip_selection(230)
            .expect("in range")
            .map;
        assert_eq!(
            idle,
            ClipMap {
                idle: 64,
                walk: 2,
                jump_up: 35,
                fall: 36,
                land: 37,
            }
        );

        let walk = parse(&["--bigfile", "B", "--clip-walk", "8"])
            .expect("parses")
            .clip_selection(230)
            .expect("in range")
            .map;
        assert_eq!(
            walk,
            ClipMap {
                idle: 0,
                walk: 8,
                jump_up: 35,
                fall: 36,
                land: 37,
            }
        );

        let jump = parse(&["--bigfile", "B", "--clip-jump", "30"])
            .expect("parses")
            .clip_selection(230)
            .expect("in range")
            .map;
        assert_eq!(
            jump,
            ClipMap {
                idle: 0,
                walk: 2,
                jump_up: 30,
                fall: 30,
                land: 30,
            },
            "--clip-jump sets ascending, falling and landing together"
        );
    }

    #[test]
    fn per_state_airborne_flags_override_the_jump_shortcut_individually() {
        let resolve = |argv: &[&str]| {
            parse(argv)
                .expect("parses")
                .clip_selection(230)
                .expect("in range")
                .map
        };

        let fall_only = resolve(&["--bigfile", "B", "--clip-jump", "30", "--clip-fall", "12"]);
        assert_eq!(
            (fall_only.jump_up, fall_only.fall, fall_only.land),
            (30, 12, 30)
        );

        let mixed = resolve(&[
            "--bigfile",
            "B",
            "--clip-jump",
            "30",
            "--clip-jump-up",
            "21",
            "--clip-land",
            "20",
        ]);
        assert_eq!((mixed.jump_up, mixed.fall, mixed.land), (21, 30, 20));

        let land_only = resolve(&["--bigfile", "B", "--clip-land", "40"]);
        assert_eq!(
            (land_only.jump_up, land_only.fall, land_only.land),
            (35, 36, 40),
            "a per-state flag alone leaves the other defaults intact"
        );

        for flag in ["--clip-jump-up", "--clip-fall", "--clip-land"] {
            assert_eq!(
                parse(&["--bigfile", "B", flag, "10"])
                    .expect("parses")
                    .clip_selection(10),
                Err(ClipError::OutOfRange {
                    clip: 10,
                    clip_count: 10
                }),
                "{flag} is validated strictly"
            );
        }
    }

    #[test]
    fn default_map_falls_back_when_the_animation_has_fewer_clips() {
        let container = crate::sra::synthetic_animation_container(
            &[0x001, 0x001],
            2,
            100,
            &[1024.0, 0.0, 0.0, 0.0],
        );
        let animation = crate::sra::SraAnimation::load(container, 2).expect("one synthetic table");
        assert_eq!(animation.clips().len(), 1, "the fixture has one clip");

        let options = parse(&["--bigfile", "B", "--sra", "R.SRA"]).expect("defaults parse");
        let selection = options
            .clip_selection(animation.clips().len())
            .expect("a default past the clip count must still resolve");
        assert_eq!(
            selection.map,
            ClipMap {
                idle: 0,
                walk: 0,
                jump_up: 0,
                fall: 0,
                land: 0,
            },
            "every default falls back to the only decoded clip"
        );
        assert_eq!(selection.fixed, None);
    }

    #[test]
    fn headless_defaults_to_sixty_ticks() {
        let options = parse(&["--bigfile", "B", "--headless"]).expect("headless must parse");
        assert_eq!(options.ticks, Some(60));
    }

    #[test]
    fn interaction_options_parse_and_require_headless() {
        let options = parse(&[
            "--bigfile",
            "B",
            "--headless",
            "--no-interactions",
            "--interact-at",
            "5:nearest",
        ])
        .expect("interaction options parse");
        assert!(!options.interactions);
        assert_eq!(options.interact_at.len(), 1);
        assert_eq!(options.interact_at[0].tick, 5);
        assert_eq!(
            options.interact_at[0].target,
            crate::engine::interaction::ActivateTarget::Nearest
        );

        assert_eq!(
            parse(&["--bigfile", "B", "--interact-at", "5:nearest"]),
            Err(PlayError::InteractAtRequiresHeadless)
        );
        assert_eq!(
            parse(&["--bigfile", "B", "--headless", "--interact-at", "bad"]),
            Err(PlayError::InvalidInteractAt(
                "expected TICK:TARGET, got 'bad'".to_string()
            ))
        );

        let defaults = parse(&["--bigfile", "B", "--headless"]).expect("defaults");
        assert!(defaults.interactions, "interactions are on by default");
        assert!(defaults.interact_at.is_empty());
    }

    #[test]
    fn zero_ticks_is_allowed_in_windowed_mode() {
        let options = parse(&["--bigfile", "B", "--ticks", "0"]).expect("0 is unlimited");
        assert_eq!(options.ticks, Some(0));
        assert!(!options.headless);
    }

    #[test]
    fn unknown_flag_is_a_typed_error() {
        assert_eq!(
            parse(&["--bigfile", "B", "--bogus"]),
            Err(PlayError::UnknownOption("--bogus".to_string()))
        );
        assert_eq!(
            parse(&["--bigfile", "B", "--bogus"]).unwrap_err().to_string(),
            "unknown option '--bogus' for --play"
        );
    }

    #[test]
    fn missing_values_are_typed_errors() {
        for option in [
            "--bigfile",
            "--textures",
            "--unit",
            "--ticks",
            "--camera",
            "--anim-fps",
        ] {
            assert_eq!(
                parse(&[option]),
                Err(PlayError::MissingValue(option)),
                "option {option}"
            );
        }
    }

    #[test]
    fn missing_archive_is_reported() {
        assert_eq!(parse(&[]), Err(PlayError::MissingArchive));
        assert_eq!(
            parse(&["--unit", "under1"]),
            Err(PlayError::MissingArchive)
        );
        assert_eq!(
            PlayError::MissingArchive.to_string(),
            "--play requires --bigfile <BIGFILE.DAT>"
        );
    }

    #[test]
    fn ticks_and_camera_validate() {
        assert_eq!(
            parse(&["--bigfile", "B", "--ticks", "abc"]),
            Err(PlayError::InvalidTicks("abc".to_string()))
        );
        assert_eq!(
            parse(&["--bigfile", "B", "--ticks", "-1"]),
            Err(PlayError::InvalidTicks("-1".to_string()))
        );
        assert_eq!(
            parse(&["--bigfile", "B", "--headless", "--ticks", "0"]),
            Err(PlayError::ZeroTicksHeadless)
        );
        assert_eq!(
            parse(&["--bigfile", "B", "--camera", "top"]),
            Err(PlayError::InvalidCamera("top".to_string()))
        );
    }

    #[test]
    fn anim_fps_out_of_range_is_a_typed_error() {
        for raw in ["0", "241", "abc", "-1"] {
            assert_eq!(
                parse(&["--bigfile", "B", "--anim-fps", raw]),
                Err(PlayError::InvalidAnimFps(raw.to_string())),
                "value {raw}"
            );
        }
        assert!(
            PlayError::InvalidAnimFps("241".to_string())
                .to_string()
                .contains("1..=240")
        );
        for raw in ["1", "240"] {
            let options = parse(&["--bigfile", "B", "--anim-fps", raw])
                .expect("bounds are inclusive");
            assert_eq!(options.anim_fps.to_string(), raw);
        }
    }

    #[test]
    fn windowed_runs_require_textures_before_any_file_read() {
        let options = parse(&["--bigfile", "definitely-not-a-file.dat"])
            .expect("the parser stays pure");
        let error = super::run(&options).expect_err("windowed play needs textures");
        assert!(matches!(error, RunError::MissingTextures));
        assert_eq!(error.exit_code(), 1);
        assert!(error.to_string().contains("--textures"));
    }

    #[test]
    fn archive_world_and_texture_failures_are_exit_two() {
        use crate::engine::world::WorldError;

        assert_eq!(RunError::Texture("missing page".to_string()).exit_code(), 2);
        assert_eq!(RunError::Asset("bad archive".to_string()).exit_code(), 2);
        assert_eq!(
            RunError::World(WorldError::EmptyReport).exit_code(),
            2,
            "world load/parse errors are archive errors"
        );
        assert_eq!(RunError::Scene("bad scene".to_string()).exit_code(), 1);
        assert_eq!(RunError::MissingTextures.exit_code(), 1);
        assert_eq!(RunError::Window("no window".to_string()).exit_code(), 1);
        assert_eq!(
            RunError::Invariant("full tracker".to_string()).exit_code(),
            4
        );
    }

    #[test]
    fn windowed_seed_failure_returns_before_the_window_continuation() {
        use super::{FrameState, boot_before_window};
        use crate::engine::world::World;
        use crate::level::ObjectReport;
        use std::path::Path;

        let world = World::from_report(
            "under1".to_string(),
            1,
            &ObjectReport {
                room_offset: 0,
                count: 0,
                array_offset: 0,
                unit_id: None,
                objects: Vec::new(),
            },
        );
        let frame = FrameState::new(world);
        let mut continuation_ran = false;
        let error = boot_before_window(
            frame,
            Path::new("definitely-not-an-archive.dat"),
            &None,
            None,
            |_frame| {
                continuation_ran = true;
                Ok(())
            },
        )
        .expect_err("a missing archive must fail the boot pass");

        assert!(matches!(error, RunError::Asset(_)), "got {error:?}");
        assert_eq!(error.exit_code(), 2);
        assert!(
            !continuation_ran,
            "the window continuation ran after a seed failure; the window would exist"
        );
    }

    #[test]
    fn buttons_of_a_script_can_be_held_together() {
        let script = InputScript::parse("forward+jump:2,forward:1").expect("script must parse");
        let mut frame = FrameState::new(free_world());
        let held: Vec<_> = (0..4u64)
            .map(|index| {
                apply_script_tick(&mut frame, &script, index);
                frame.run_tick(ObjectTick::step(index)).expect("synthetic tick");
                (frame.current_input().is_held(InputButton::Forward), frame.current_input().is_held(InputButton::Jump))
            })
            .collect();
        assert_eq!(held, [(true, true), (true, true), (true, false), (false, false)]);
        assert_eq!(InputScript::parse("forward+:2"), None);
    }

    #[test]
    fn a_script_steers_him_to_a_place_and_he_stays_there() {
        let script = InputScript::parse("-900/600:80,wait:5").expect("script must parse");
        let mut frame = FrameState::new(free_world());
        for index in 0..85u64 {
            apply_script_tick(&mut frame, &script, index);
            frame.run_tick(ObjectTick::step(index)).expect("synthetic tick");
        }
        let [x, y, _] = frame.player_position().expect("player");
        assert!((x + 900).abs() < 150 && (y - 600).abs() < 150, "{x},{y}");
        assert_eq!(script.step_at(79).map(|(step, _, last)| (step, last)), Some((0, true)));
        assert_eq!((script.step_at(80).map(|(step, _, _)| step), script.step_at(85)), (Some(1), None));
        assert_eq!(InputScript::parse("5/:3"), None);
    }

    #[test]
    fn input_script_applies_presses_and_releases_for_exactly_its_ticks() {
        let script = InputScript::parse("forward:3,right:2").expect("script must parse");
        assert_eq!(script.total_ticks(), 5);

        let mut frame = FrameState::new(free_world());
        let mut held = Vec::new();
        let mut edges = Vec::new();
        for index in 0..6u64 {
            apply_script_tick(&mut frame, &script, index);
            frame
                .run_tick(ObjectTick::step(index))
                .expect("synthetic tick");
            let input = frame.current_input();
            held.push((
                input.is_held(InputButton::Forward),
                input.is_held(InputButton::Right),
            ));
            edges.push((
                input.is_pressed(InputButton::Forward),
                input.is_released(InputButton::Forward),
                input.is_pressed(InputButton::Right),
                input.is_released(InputButton::Right),
            ));
        }

        assert_eq!(
            held,
            vec![
                (true, false),
                (true, false),
                (true, false),
                (false, true),
                (false, true),
                (false, false),
            ],
            "each step holds its button for exactly its tick count"
        );
        assert_eq!(
            edges,
            vec![
                (true, false, false, false),
                (false, false, false, false),
                (false, false, false, false),
                (false, true, true, false),
                (false, false, false, false),
                (false, false, false, true),
            ],
            "one press edge at the first tick and one release edge at the boundary"
        );
    }

    #[test]
    fn blocked_ticks_counts_a_sweep_that_cannot_commit_any_delta() {
        let script = InputScript::parse("forward:30").expect("script must parse");
        let mut frame = FrameState::new(wall_world());
        let report = run_script_ticks(&mut frame, &script, 30, &mut |_, _| Ok(())).expect("scripted run");

        assert_eq!(report.ticks, 30);
        assert_eq!(report.start, [0, 0, 0]);
        assert_eq!(report.end, [0, 0, 0], "the wall refuses every step");
        assert_eq!(report.blocked_ticks, 30, "every moving tick was blocked");
        assert!(report.player_bound);
    }

    #[test]
    fn blocked_ticks_is_zero_when_the_player_moves() {
        let script = InputScript::parse("forward:30").expect("script must parse");
        let mut frame = FrameState::new(free_world());
        let report = run_script_ticks(&mut frame, &script, 30, &mut |_, _| Ok(())).expect("scripted run");

        assert_eq!(report.blocked_ticks, 0);
        assert_eq!(report.start, [0, 0, 0]);
        assert_eq!(
            report.end,
            [0, 30 * crate::engine::frame::PLAYER_SPEED_UNITS_PER_TICK, 0],
            "an empty mesh commits the full direct translation on +Y"
        );
        assert!(report.end[1] > report.start[1]);
    }

    #[test]
    fn player_bound_reflects_the_binding() {
        let script = InputScript::parse("forward:1").expect("script must parse");

        let mut bound = FrameState::new(free_world());
        assert!(run_script_ticks(&mut bound, &script, 1, &mut |_, _| Ok(()))
            .expect("scripted run")
            .player_bound);

        let mut unbound = FrameState::new(playerless_world());
        let report = run_script_ticks(&mut unbound, &script, 1, &mut |_, _| Ok(())).expect("scripted run");
        assert!(!report.player_bound, "no raziel record means no bound player");
    }

    #[test]
    fn the_scripted_run_length_never_truncates_the_sequence() {
        let options = parse(&[
            "--bigfile",
            "B",
            "--headless",
            "--ticks",
            "10",
            "--input-script",
            "forward:30",
        ])
        .expect("script must parse");
        assert_eq!(options.ticks, Some(30), "the script owns its own ticks");

        let options = parse(&[
            "--bigfile",
            "B",
            "--headless",
            "--ticks",
            "120",
            "--input-script",
            "forward:30",
        ])
        .expect("script must parse");
        assert_eq!(options.ticks, Some(120), "--ticks may extend the idle tail");
    }

    #[test]
    fn raziel_is_drawn_looking_where_he_goes() {
        for (right, forward) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
            let movement = crate::engine::player_physics::direction_angle([right, forward]);
            let yaw = super::player_model_yaw(movement.map(|angle| angle as f32));
            let looks = crate::engine::perception::turned([0, -1, 0], yaw as i64);
            assert_eq!(looks, [i64::from(right) << 12, i64::from(forward) << 12]);
        }
        assert_eq!(super::player_model_yaw(None), 2048.0, "away from the camera");
    }

    #[test]
    fn he_is_steered_around_a_place() {
        let script = InputScript::parse("-10/20/-300:5").unwrap();
        assert_eq!(script.step_at(0).unwrap().1.toward, Some(super::Goal::Around([-10, 20], -300)));
        assert_eq!(super::ahead_around([0, 0], 1000, [500, 0, 0]), [707, 707]);
        assert_eq!(super::ahead_around([0, 0], -1000, [500, 0, 0]), [707, -707]);
    }

    #[test]
    fn input_script_and_player_pos_validate() {
        assert_eq!(
            parse(&["--bigfile", "B", "--headless", "--input-script", "forward:0"]),
            Err(PlayError::InvalidInputScript("forward:0".to_string()))
        );
        assert_eq!(
            parse(&["--bigfile", "B", "--headless", "--input-script", "walk:4"]),
            Err(PlayError::InvalidInputScript("walk:4".to_string()))
        );
        assert!(matches!(
            parse(&["--bigfile", "B", "--input-script", "forward:4"]),
            Err(PlayError::InputScriptRequiresHeadless)
        ));

        let options = parse(&["--bigfile", "B", "--player-pos", "-10,20,30"])
            .expect("player position must parse");
        assert_eq!(options.player_pos, Some([-10, 20, 30]));
        assert_eq!(options.abilities, 0);
        assert_eq!(
            parse(&["--bigfile", "B", "--player-pos", "1,2"]),
            Err(PlayError::InvalidPlayerPos("1,2".to_string()))
        );
    }

    /// A zone whose spawn sits far from the world origin, like the real
    /// `cathy28` (`raziel` at `-2849,5455,11510`).
    fn offset_world() -> World {
        World::from_report(
            "cathy28".to_string(),
            1,
            &report(vec![
                record("raziel", [9000, -7000, 11510]),
                record("monster_wallcr", [9600, -7000, 11510]),
            ]),
        )
    }

    #[test]
    fn camera_distance_and_height_overrides_move_the_eye() {
        let options = parse(&["--bigfile", "B"]).expect("no overrides");
        assert_eq!(super::boom(&options), (1600, 57));
        let options = parse(&["--bigfile", "B", "--cam-distance", "1200", "--cam-height", "700"])
            .expect("overrides must parse");
        assert_eq!(options.cam_distance, Some(1200.0));
        assert_eq!(options.cam_height, Some(700.0));
        assert_eq!(super::boom(&options), (1200, 192), "the eye is 700 over his feet");

        for raw in ["99", "5001", "abc", "-1"] {
            assert_eq!(
                parse(&["--bigfile", "B", "--cam-distance", raw]),
                Err(PlayError::InvalidCamDistance(raw.to_string())),
                "distance {raw}"
            );
        }
        for raw in ["5001", "abc", "-1"] {
            assert_eq!(
                parse(&["--bigfile", "B", "--cam-height", raw]),
                Err(PlayError::InvalidCamHeight(raw.to_string())),
                "height {raw}"
            );
        }
    }

    #[test]
    fn cull_report_line_is_the_documented_contract() {
        let report = CullReport {
            eye: [-2849, 5455, 11505],
            radius: 4096,
            live: 8,
            visible: 8,
            activated: 8,
            culled: 0,
        };
        assert_eq!(
            report.line(),
            "cull eye=-2849,5455,11505 radius=4096 live=8 visible=8 activated=8 culled=0"
        );
    }

    #[test]
    fn cull_report_is_a_headless_only_diagnostic() {
        assert_eq!(
            parse(&["--bigfile", "B", "--cull-report"]),
            Err(PlayError::CullReportRequiresHeadless)
        );
        let options = parse(&["--bigfile", "B", "--headless", "--cull-report"])
            .expect("headless accepts the diagnostic");
        assert!(options.cull_report);
        assert!(
            !parse(&["--bigfile", "B", "--headless"])
                .expect("plain headless")
                .cull_report
        );
    }

    #[test]
    fn scripted_ticks_cull_from_the_player_so_an_offset_zone_is_visible() {
        let mut frame = FrameState::new(offset_world());
        frame.queue_spawn("monster_wallcr", [9600, -7000, 11510]);
        let report =
            run_script_ticks(&mut frame, &InputScript::default(), 2, &mut |_, _| Ok(())).expect("script ticks");
        assert!(report.player_bound);
        assert_eq!(
            frame.view().eye,
            frame.player_position().expect("the player is bound"),
            "the cull eye follows the player, not the world origin"
        );
        assert_eq!(frame.view().radius, crate::engine::frame::DEFAULT_CULL_RADIUS);
        let rendered = frame
            .live()
            .iter()
            .filter(|(_, object)| object.visible)
            .count();
        assert_eq!(rendered, 2, "the player body and the nearby enemy are drawn");
        let diagnostic = cull_report(&frame);
        assert_eq!(diagnostic.visible, 2);
        assert_eq!(diagnostic.culled, 0);
    }

    #[test]
    fn the_player_camera_keeps_the_target_in_front_and_uses_world_z_up() {
        let (eye, target) = ([0.0, -2240.0, 550.0], [0.0, 0.0, 352.0]);
        let m = third_person_mvp(eye, target, 1.0, 1.0);
        let point = [target[0], target[1], target[2], 1.0];
        let clip: Vec<f32> =
            (0..4).map(|row| (0..4).map(|col| m[col][row] * point[col]).sum()).collect();
        assert!(clip[3] > 0.0, "the player target is in front of the camera");
        assert!(clip.iter().all(|value| value.is_finite()));

        // World +Z must map to screen up: a point above the target has a larger
        // clip-space y than the target itself.
        let above = [target[0], target[1], target[2] + 100.0, 1.0];
        let clip_above: Vec<f32> =
            (0..4).map(|row| (0..4).map(|col| m[col][row] * above[col]).sum()).collect();
        assert!(
            clip_above[1] / clip_above[3] > clip[1] / clip[3],
            "world +Z points toward screen up"
        );
    }

    #[test]
    fn clip_inspect_parses_but_refuses_headless_and_a_missing_sra_dir() {
        let options = parse(&[
            "--bigfile", "B.DAT", "--sra-dir", "OBJECT", "--clip-inspect", "2",
        ])
        .expect("the inspector flags must parse");
        assert_eq!(options.clip_inspect, Some(2));

        let headless = parse(&[
            "--bigfile", "B.DAT", "--sra-dir", "OBJECT", "--clip-inspect", "2", "--headless",
        ]);
        assert!(
            matches!(headless, Err(PlayError::ClipInspectRequiresWindow)),
            "the inspector requires a window: {headless:?}"
        );

        let no_dir = parse(&["--bigfile", "B.DAT", "--clip-inspect", "2"]);
        assert!(
            matches!(no_dir, Err(PlayError::ClipInspectRequiresSraDir)),
            "the inspector requires --sra-dir: {no_dir:?}"
        );
    }

    #[test]
    fn inspector_navigation_clamps_to_each_file_and_pending_is_per_file() {
        let mut inspector = ClipInspector::new(
            2,
            PathBuf::from("home-labels.json"),
            PathBuf::from("repo-labels.json"),
        );
        inspector.configure(vec![
            ("HUNTER.SRA".to_string(), 10),
            ("SLUAGH.SRA".to_string(), 3),
        ]);
        assert_eq!(inspector.clip, 2);

        inspector.next_clip();
        assert_eq!(inspector.clip, 3);
        for _ in 0..20 {
            inspector.next_clip();
        }
        assert_eq!(inspector.clip, 9, "next clamps at the target's last clip");
        for _ in 0..20 {
            inspector.previous_clip();
        }
        assert_eq!(inspector.clip, 0, "previous clamps at clip 0");

        inspector.clip = 9;
        inspector.next_file();
        assert_eq!(inspector.target_file(), Some("SLUAGH.SRA"));
        assert_eq!(inspector.clip, 2, "switching target clamps to its clip count");

        inspector.assign(MotionState::Idle);
        assert_eq!(
            inspector.pending_summary(),
            "SLUAGH.SRA:idle= 2",
            "the assignment belongs to the target .SRA"
        );
        inspector.clear();
        assert_eq!(inspector.pending_summary(), "none");
    }

    #[test]
    fn epoch_seconds_format_as_iso8601_utc() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    fn inspector_with_targets(clip: usize, dir: &std::path::Path) -> ClipInspector {
        ClipInspector::new(
            clip,
            dir.join("home").join(".sr1_clip_labels.json"),
            dir.join("repo").join("data").join("clip-labels.json"),
        )
    }

    #[test]
    fn inspector_save_dual_writes_home_and_repo_with_equivalent_fields() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut inspector = inspector_with_targets(2, dir.path());
        inspector.configure(vec![("HUNTER.SRA".to_string(), 10)]);
        inspector.assign(MotionState::Idle);
        inspector.clip = 7;
        inspector.assign(MotionState::Moving);

        let report = inspector.save();
        let lines = report.lines();
        assert_eq!(
            inspector.pending_summary(),
            "none",
            "both writes succeeding clears pending"
        );
        assert!(inspector.saved.is_some(), "a complete save sets the saved marker");

        let home = LabelStore::load(&inspector.home_path).expect("home store parses");
        let repo = LabelStore::load(&inspector.repo_path).expect("repo store parses");
        assert_eq!(
            home, repo,
            "dual write produces equivalent field content and stamps in both stores"
        );
        for store in [&home, &repo] {
            let labels = store.for_sra("HUNTER.SRA");
            assert_eq!((labels.idle, labels.walk), (Some(2), Some(7)));
        }

        assert!(
            lines.iter().any(|line| line
                .contains("clip-inspect saved file=HUNTER.SRA fields=idle=2,walk=7")),
            "the save line names the file and its fields: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("home=") && line.contains("repo=")),
            "the save line names both written targets: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line
                .starts_with("clip-inspect version-control repo=")
                && line.contains("commit it to keep the measurement")),
            "a written repo copy is flagged as uncommitted: {lines:?}"
        );
    }

    #[test]
    fn inspector_save_writes_the_healthy_target_and_reports_the_failed_one() {
        let dir = tempfile::tempdir().expect("temp dir");
        let blocked = dir.path().join("blocked");
        std::fs::write(&blocked, "not a directory").expect("block the home parent");
        let home = blocked.join(".sr1_clip_labels.json");
        let repo = dir.path().join("repo.json");
        let mut inspector = ClipInspector::new(2, home.clone(), repo.clone());
        inspector.configure(vec![("HUNTER.SRA".to_string(), 10)]);
        inspector.assign(MotionState::Idle);

        let report = inspector.save();
        let lines = report.lines();

        let store = LabelStore::load(&repo).expect("the healthy target is still written");
        assert_eq!(store.for_sra("HUNTER.SRA").idle, Some(2));
        assert!(!home.exists(), "the blocked target stays unwritten");
        assert!(
            lines.iter().any(|line| line.contains(&format!(
                "clip-inspect save failed path={}",
                home.display()
            ))),
            "the failed target is named: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.contains("clip-inspect saved file=HUNTER.SRA")
                && line.contains(&format!("repo={}", repo.display()))),
            "the healthy target is reported as saved: {lines:?}"
        );
        assert!(
            !lines.iter().any(|line| line.contains(&format!("home={}", home.display()))),
            "the failed target is never claimed as saved: {lines:?}"
        );
        assert_eq!(
            inspector.pending_summary(),
            "HUNTER.SRA:idle= 2",
            "a partial save keeps pending so Enter can retry"
        );
        assert!(
            inspector.saved.is_none(),
            "a partial save is not recorded as complete"
        );
    }

    #[test]
    fn inspector_save_with_nothing_pending_is_loud_and_writes_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut inspector = inspector_with_targets(2, dir.path());
        inspector.configure(vec![("HUNTER.SRA".to_string(), 10)]);

        let report = inspector.save();
        assert_eq!(
            report.lines(),
            vec!["clip-inspect save skipped: no pending assignments".to_string()],
            "an empty Enter is never silent"
        );
        assert!(
            !inspector.home_path.exists() && !inspector.repo_path.exists(),
            "nothing may be written with no pending assignments"
        );
        assert!(inspector.pending.is_empty());
        assert!(inspector.saved.is_none());
    }

    fn clip_assign_targets(dir: &std::path::Path) -> (PathBuf, PathBuf) {
        (
            dir.join("home").join(".sr1_clip_labels.json"),
            dir.join("repo").join("data").join("clip-labels.json"),
        )
    }

    fn assignment(file: &str, fields: &[(MotionState, usize)]) -> ClipAssignment {
        ClipAssignment {
            file: file.to_string(),
            fields: fields.to_vec(),
        }
    }

    #[test]
    fn clip_assign_spec_parses_every_state_and_accumulates_flags() {
        let spec = ClipAssignment::parse("HUNTER.SRA:idle=2,walk=7,jump_up=3,fall=4,land=5")
            .expect("a full spec parses");
        assert_eq!(spec.file, "HUNTER.SRA");
        assert_eq!(
            spec.fields,
            vec![
                (MotionState::Idle, 2),
                (MotionState::Moving, 7),
                (MotionState::Ascending, 3),
                (MotionState::Falling, 4),
                (MotionState::Landing, 5),
            ]
        );

        let options = parse(&[
            "--bigfile", "B.DAT", "--sra-dir", "OBJECT", "--headless",
            "--clip-assign", "HUNTER.SRA:idle=2,walk=7",
            "--clip-assign", "SLUAGH.SRA:walk=1",
        ])
        .expect("repeating the flag accumulates files");
        assert_eq!(options.clip_assign.len(), 2);
        assert_eq!(options.clip_assign[0].file, "HUNTER.SRA");
        assert_eq!(options.clip_assign[1].file, "SLUAGH.SRA");
    }

    #[test]
    fn clip_assign_refuses_an_anonymous_or_repeated_or_unknown_spec() {
        let anonymous = ClipAssignment::parse(":idle=2").expect_err("no file means no write");
        assert!(
            anonymous.to_string().contains("anonymous assignment is refused"),
            "{anonymous}"
        );

        let repeated = ClipAssignment::parse("HUNTER.SRA:idle=2,idle=3")
            .expect_err("a repeated state is ambiguous");
        assert!(repeated.to_string().contains("state 'idle' is repeated"));

        let unknown = ClipAssignment::parse("HUNTER.SRA:run=2")
            .expect_err("only the five store fields are accepted");
        assert!(
            unknown.to_string().contains("unknown state 'run'"),
            "{unknown}"
        );
        assert!(unknown.to_string().contains("idle, walk, jump_up, fall or land"));
    }

    #[test]
    fn clip_assign_refuses_a_non_numeric_clip_and_a_missing_sra_suffix() {
        let numeric = ClipAssignment::parse("HUNTER.SRA:idle=walk")
            .expect_err("a clip must be an integer");
        assert!(numeric.to_string().contains("non-negative integer"));

        let suffix =
            ClipAssignment::parse("HUNTER:idle=2").expect_err("the file must be a .SRA name");
        assert!(suffix.to_string().contains("must end with .SRA"));
    }

    #[test]
    fn clip_assign_refuses_an_unknown_file_and_lists_the_available_names() {
        let resolved = [
            ("HUNTER.SRA".to_string(), 10),
            ("SLUAGH.SRA".to_string(), 3),
        ];
        let error = resolve_clip_assignments(
            &[assignment("NOPE.SRA", &[(MotionState::Idle, 2)])],
            &resolved,
        )
        .expect_err("an unknown file is refused");
        assert!(error.contains("not a resolved .SRA"), "{error}");
        assert!(error.contains("HUNTER.SRA"), "{error}");
        assert!(error.contains("SLUAGH.SRA"), "{error}");
    }

    #[test]
    fn clip_assign_refuses_a_clip_outside_the_file_count() {
        let error = resolve_clip_assignments(
            &[assignment("HUNTER.SRA", &[(MotionState::Idle, 10)])],
            &[("HUNTER.SRA".to_string(), 10)],
        )
        .expect_err("clip 10 is the first index past a 10-clip file");
        assert!(error.contains("idle=10"), "{error}");
        assert!(error.contains("outside its 10 decoded clips"), "{error}");
    }

    #[test]
    fn clip_assign_requires_sra_dir_and_refuses_the_interactive_inspector() {
        assert!(matches!(
            parse(&["--bigfile", "B.DAT", "--clip-assign", "HUNTER.SRA:idle=2"]),
            Err(PlayError::ClipAssignRequiresSraDir)
        ));
        assert!(matches!(
            parse(&[
                "--bigfile", "B.DAT", "--sra-dir", "OBJECT",
                "--clip-assign", "HUNTER.SRA:idle=2", "--clip-inspect", "2",
            ]),
            Err(PlayError::ClipAssignWithInspect)
        ));
    }

    #[test]
    fn clip_assign_without_headless_still_gets_the_headless_tick_default() {
        let options = parse(&[
            "--bigfile", "B.DAT", "--sra-dir", "OBJECT",
            "--clip-assign", "HUNTER.SRA:idle=2",
        ])
        .expect("clip-assign is a windowless one-shot");
        assert!(!options.headless, "the flag itself is what makes it windowless");
        assert_eq!(options.ticks, Some(60), "the assignment run gets the headless default");
    }

    #[test]
    fn clip_assign_writes_both_stores_with_visual_method() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (home, repo) = clip_assign_targets(dir.path());
        let resolved = resolve_clip_assignments(
            &[assignment(
                "HUNTER.SRA",
                &[(MotionState::Idle, 2), (MotionState::Moving, 7)],
            )],
            &[("HUNTER.SRA".to_string(), 10)],
        )
        .expect("resolves");
        assert_eq!(
            clip_assign_lines(&resolved),
            vec!["clip-assign file=HUNTER.SRA idle=2 walk=7".to_string()]
        );

        let report = write_clip_assign(&resolved, &home, &repo);
        for store in [&home, &repo] {
            let loaded = LabelStore::load(store).expect("the written store parses");
            let labels = loaded.for_sra("HUNTER.SRA");
            assert_eq!((labels.idle, labels.walk), (Some(2), Some(7)));
            let text = std::fs::read_to_string(store).expect("store text");
            assert!(text.contains("\"field_method\""), "per-field method");
            assert!(text.contains("\"visual\""), "visual evidence class");
            assert!(text.contains("\"field_assigned_at\""), "per-field stamp");
        }
        assert!(
            report
                .lines()
                .iter()
                .any(|line| line.contains("clip-inspect saved file=HUNTER.SRA fields=idle=2,walk=7")),
            "the shared save report names the file and fields: {:?}",
            report.lines()
        );
    }

    #[test]
    fn headless_clip_assign_writes_through_the_shared_save_path() {
        let options = parse(&[
            "--bigfile", "B.DAT", "--headless", "--sra-dir", "OBJECT",
            "--clip-assign", "HUNTER.SRA:idle=2,walk=7",
        ])
        .expect("headless accepts clip-assign");
        assert!(options.headless);

        let dir = tempfile::tempdir().expect("temp dir");
        let (home, repo) = clip_assign_targets(dir.path());
        let resolved = resolve_clip_assignments(
            &options.clip_assign,
            &[("HUNTER.SRA".to_string(), 10)],
        )
        .expect("resolves against the headless actor set");
        let report = write_clip_assign(&resolved, &home, &repo);
        assert!(home.exists(), "the home target is written");
        assert!(repo.exists(), "the repository target is written");
        assert!(
            report
                .lines()
                .iter()
                .any(|line| line.contains("clip-inspect saved file=HUNTER.SRA")),
            "{:?}",
            report.lines()
        );
    }

    #[test]
    fn clip_assign_round_trips_through_the_normal_merge() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (home, repo) = clip_assign_targets(dir.path());
        let resolved = resolve_clip_assignments(
            &[assignment(
                "HUNTER.SRA",
                &[(MotionState::Idle, 2), (MotionState::Moving, 7)],
            )],
            &[("HUNTER.SRA".to_string(), 10)],
        )
        .expect("resolves");
        write_clip_assign(&resolved, &home, &repo);

        let merged = LabelStore::merge(
            LabelStore::load(&home).expect("home store parses"),
            LabelStore::load(&repo).expect("repo store parses"),
        );
        let animation = SraAnimation::load(
            synthetic_multi_clip_container(&[0x001], &[(2, 100); 10]),
            1,
        )
        .expect("ten synthetic clips");
        let hunter = ActorAnimation::new(
            LiveId {
                index: 0,
                generation: 0,
            },
            "hunter".to_string(),
            "HUNTER.SRA".to_string(),
            animation,
            merged.for_sra("HUNTER.SRA"),
        );
        assert_eq!(hunter.labels().idle, Some(2));
        assert_eq!(hunter.labels().walk, Some(7));
        assert!(
            hunter
                .label_line()
                .contains("labels=idle=2,walk=7,jump_up=-,fall=-,land=-"),
            "{}",
            hunter.label_line()
        );
    }
}

#[cfg(test)]
#[path = "play_acceptance.rs"]
mod acceptance;

