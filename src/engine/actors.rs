//! Per-actor `.SRA` resolution and stored clip labels.
//!
//! This module is presentation-only. It reads the actor names the live list
//! already carries, resolves each name to `<UPPERNAME>.SRA` in a caller-supplied
//! directory, and binds that file to the actor's own model slot count. Clips are
//! selected from the persistent label store, one state at a time.
//!
//! A resolved actor with a missing label for a state keeps its **rest pose** for
//! that state. It never borrows the player's indices and never guesses a table:
//! a stored index that falls outside the file's decoded clips is dropped to rest
//! as well. An actor with no store entry therefore animates nothing, and an
//! actor with no `.SRA` file is reported once as unresolved.
//!
//! None of this enters `FrameState` or the canonical fold, so headless digests
//! and goldens cannot move.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::engine::cast::{Cast, Playing};
use crate::engine::class::RenderClass;
use crate::engine::frame::{Chest, FrameState, PlayerClip};
use crate::engine::live::{LiveArena, LiveId};
use crate::engine::switches::Switch;
use crate::engine::monster::MonsterBrain;
use crate::engine::monster_fight::Shown;
use crate::engine::scene::{ActorPose, SceneAssets};
use crate::monster_anim::MonsterAnim;
use crate::player_moves::Armed;
use crate::pose::SlotPose;
use crate::switch_data::Fixture;
use crate::sra::{
    ClipLabels, ClipSelector, MotionState, PlaybackLoop, SraAnimation, SraClipInfo,
    units_per_second_for_fps,
};

/// Case-insensitive index of `<NAME>.SRA` files in one directory.
///
/// Keys are the uppercase file stems, so `sluagh`, `SLUAGH` and `Sluagh` all
/// resolve the same file. Two files whose stems differ only by case are
/// resolved by sorted file name, which keeps the choice deterministic.
#[derive(Debug, Clone, Default)]
pub struct SraDirectory {
    by_name: BTreeMap<String, (String, PathBuf)>,
}

impl SraDirectory {
    /// Index every `.SRA` file directly inside `dir`.
    pub fn load(dir: &Path) -> Result<Self, String> {
        let reader = std::fs::read_dir(dir)
            .map_err(|error| format!("cannot read SRA directory {}: {error}", dir.display()))?;
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        for entry in reader {
            let entry = entry
                .map_err(|error| format!("cannot read SRA directory {}: {error}", dir.display()))?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let (Some(name), Some(extension)) = (
                path.file_name().and_then(|name| name.to_str()),
                path.extension().and_then(|extension| extension.to_str()),
            ) else {
                continue;
            };
            if extension.eq_ignore_ascii_case("SRA") {
                files.push((name.to_string(), path));
            }
        }
        files.sort_by(|left, right| left.0.cmp(&right.0));
        let mut by_name = BTreeMap::new();
        for (name, path) in files {
            let stem = Path::new(&name)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("")
                .to_ascii_uppercase();
            by_name.entry(stem).or_insert((name, path));
        }
        Ok(Self { by_name })
    }

    /// Resolve one actor name to its file name and path.
    ///
    /// Resolution is the exact case-insensitive stem match; a miss is `None`.
    pub fn resolve(&self, actor_name: &str) -> Option<(&str, &Path)> {
        let key = actor_name.to_ascii_uppercase();
        self.by_name
            .get(&key)
            .map(|(name, path)| (name.as_str(), path.as_path()))
    }

    /// Number of distinct stems indexed.
    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    /// Whether the directory held no `.SRA` file.
    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }
}

/// One per-actor label entry, keyed by uppercase `.SRA` file name.
///
/// The store schema is the probe's: `{"entries": {"FILE.SRA": {...}}}` with
/// optional `idle`, `walk`, `jump_up`, `fall` and `land` fields. A value may be
/// a JSON string (`"55"` or `"unknown"`) or a JSON number; anything else is a
/// missing label. Extra fields (`agreement`, `runs`, `samples`, ...) are
/// ignored by this consumer. `field_method` and `field_assigned_at` carry the
/// per-field evidence class and, for a visual assignment, its timestamp.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LabelStore {
    entries: BTreeMap<String, StoredLabels>,
}

/// How one stored field was obtained. The ordering is the precedence:
/// `motion < visual < capture`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LabelMethod {
    Motion = 0,
    Visual = 1,
    Capture = 2,
}

impl LabelMethod {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "motion" => Some(Self::Motion),
            "visual" => Some(Self::Visual),
            "capture" => Some(Self::Capture),
            _ => None,
        }
    }

    /// Resolve a legacy entry-level evidence tag when no `field_method` exists.
    fn from_evidence(raw: Option<&str>) -> Option<Self> {
        match raw {
            Some("visual") => Some(Self::Visual),
            Some("runtime-capture") => Some(Self::Capture),
            Some(other) if !other.is_empty() => Some(Self::Motion),
            _ => None,
        }
    }
}

/// The five label fields, in store order.
const STATES: [MotionState; 5] = [
    MotionState::Idle,
    MotionState::Moving,
    MotionState::Ascending,
    MotionState::Falling,
    MotionState::Landing,
];

fn field_index(state: MotionState) -> usize {
    match state {
        MotionState::Idle => 0,
        MotionState::Moving => 1,
        MotionState::Ascending => 2,
        MotionState::Falling => 3,
        MotionState::Landing => 4,
    }
}

fn state_for_field(field: &str) -> Option<MotionState> {
    STATES
        .into_iter()
        .find(|state| state.label_field() == field)
}

/// The labels of one store entry plus its per-field evidence metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredLabels {
    labels: ClipLabels,
    updated: Option<String>,
    methods: [Option<LabelMethod>; 5],
    assigned_at: [Option<String>; 5],
}

impl Default for StoredLabels {
    fn default() -> Self {
        Self {
            labels: ClipLabels::NONE,
            updated: None,
            methods: [None; 5],
            assigned_at: [None, None, None, None, None],
        }
    }
}

impl LabelStore {
    /// Read and parse the store. A missing file is an empty store (every state
    /// at rest); a malformed file is a loud error.
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text)
                .map_err(|error| format!("cannot parse labels store {}: {error}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!(
                "cannot read labels store {}: {error}",
                path.display()
            )),
        }
    }

    /// Parse the probe's JSON store.
    pub fn parse(text: &str) -> Result<Self, String> {
        let json = JsonParser::parse(text)?;
        let Json::Object(root) = json else {
            return Err("the labels store must be a JSON object".to_string());
        };
        let entries = root
            .into_iter()
            .find(|(key, _)| key == "entries")
            .map(|(_, value)| value);
        let Some(Json::Object(entries)) = entries else {
            return Ok(Self::default());
        };
        let mut by_name = BTreeMap::new();
        for (file, value) in entries {
            let Json::Object(fields) = value else {
                continue;
            };
            let mut stored = StoredLabels::default();
            let mut evidence = None;
            let mut top_assigned = None;
            let mut global_method = None;
            let mut methods = Vec::new();
            let mut assigned = Vec::new();
            for (field, value) in fields {
                match field.as_str() {
                    "updated" => stored.updated = json_string(&value),
                    "assigned_at" => top_assigned = json_string(&value),
                    "evidence" => evidence = json_string(&value),
                    "field_method" => match value {
                        Json::Object(pairs) => methods = pairs,
                        other => {
                            global_method =
                                json_string(&other).and_then(|raw| LabelMethod::parse(&raw));
                        }
                    },
                    "field_assigned_at" => match value {
                        Json::Object(pairs) => assigned = pairs,
                        other => top_assigned = top_assigned.or_else(|| json_string(&other)),
                    },
                    other => {
                        if let Some(state) = state_for_field(other) {
                            stored.labels.set(state, label_index(&value));
                        }
                    }
                }
            }
            let evidence_method = LabelMethod::from_evidence(evidence.as_deref());
            for state in STATES {
                let index = field_index(state);
                let field = state.label_field();
                stored.methods[index] = methods
                    .iter()
                    .find(|(key, _)| key == field)
                    .and_then(|(_, value)| json_string(value))
                    .and_then(|raw| LabelMethod::parse(&raw))
                    .or(global_method)
                    .or(evidence_method);
                stored.assigned_at[index] = assigned
                    .iter()
                    .find(|(key, _)| key == field)
                    .and_then(|(_, value)| json_string(value))
                    .or_else(|| top_assigned.clone());
            }
            by_name.insert(file.to_ascii_uppercase(), stored);
        }
        Ok(Self { entries: by_name })
    }

    /// Merge two stores field by field.
    ///
    /// The field's method decides first: `motion < visual < capture`. A
    /// `motion` value never replaces a `visual` or `capture` value, and a
    /// `visual` value never replaces a `capture` value. Within one method the
    /// newer field stamp wins (`assigned_at`, else the entry's `updated`).
    /// A field only present in one source is taken from it, so a partial entry
    /// cannot erase an older measured state. Ties keep the base (the repository
    /// copy, passed first), which keeps the merge deterministic.
    pub fn merge(base: Self, overlay: Self) -> Self {
        let mut entries = base.entries;
        for (file, incoming) in overlay.entries {
            match entries.get_mut(&file) {
                None => {
                    entries.insert(file, incoming);
                }
                Some(current) => merge_entry(current, &incoming),
            }
        }
        Self { entries }
    }

    /// The stored labels for one `.SRA` file name, or no labels.
    pub fn for_sra(&self, file_name: &str) -> ClipLabels {
        self.entries
            .get(&file_name.to_ascii_uppercase())
            .map(|stored| stored.labels)
            .unwrap_or(ClipLabels::NONE)
    }

    /// Number of files with a stored entry.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the store held no entry.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn merge_entry(current: &mut StoredLabels, incoming: &StoredLabels) {
    for state in STATES {
        let index = field_index(state);
        let Some(incoming_clip) = incoming.labels.clip_for(state) else {
            continue;
        };
        if current.labels.clip_for(state).is_none() {
            current.labels.set(state, Some(incoming_clip));
            current.methods[index] = resolved_method(incoming, index);
            current.assigned_at[index] = incoming.assigned_at[index].clone();
            continue;
        }
        let current_method = resolved_method(current, index).unwrap_or(LabelMethod::Capture);
        let incoming_method = resolved_method(incoming, index).unwrap_or(LabelMethod::Capture);
        let take = match incoming_method.cmp(&current_method) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => field_stamp(incoming, index) > field_stamp(current, index),
        };
        if take {
            current.labels.set(state, Some(incoming_clip));
            current.methods[index] = Some(incoming_method);
            current.assigned_at[index] = incoming.assigned_at[index].clone();
        }
    }
    if is_newer(incoming.updated.as_deref(), current.updated.as_deref()) {
        current.updated = incoming.updated.clone();
    }
}

/// A labelled field with no recorded method is legacy evidence, protected as a
/// capture; an unlabelled field has no method at all.
fn resolved_method(stored: &StoredLabels, index: usize) -> Option<LabelMethod> {
    stored.methods[index].or_else(|| {
        STATES
            .get(index)
            .and_then(|state| stored.labels.clip_for(*state))
            .map(|_| LabelMethod::Capture)
    })
}

fn field_stamp(stored: &StoredLabels, index: usize) -> String {
    let stamp = stored.assigned_at[index]
        .as_deref()
        .or(stored.updated.as_deref())
        .unwrap_or("");
    stamp_key(stamp)
}

/// Compare two ISO-8601 UTC stamps. A digits-only key ignores separators and
/// keeps the format's ordering; a missing or empty stamp is the oldest.
fn is_newer(incoming: Option<&str>, base: Option<&str>) -> bool {
    let incoming = incoming.map(stamp_key).unwrap_or_default();
    let base = base.map(stamp_key).unwrap_or_default();
    !incoming.is_empty() && incoming > base
}

fn stamp_key(stamp: &str) -> String {
    stamp.chars().filter(char::is_ascii_digit).collect()
}

/// A JSON string or number is a label; `"unknown"`, `null` and other types are
/// missing evidence, not a negative and not a zero.
fn label_index(value: &Json) -> Option<usize> {
    match value {
        Json::Number(text) | Json::String(text) => text.parse::<usize>().ok(),
        Json::Null | Json::Bool(_) | Json::Array(_) | Json::Object(_) => None,
    }
}

fn json_string(value: &Json) -> Option<String> {
    match value {
        Json::String(text) | Json::Number(text) => Some(text.clone()),
        Json::Null | Json::Bool(_) | Json::Array(_) | Json::Object(_) => None,
    }
}

impl LabelStore {
    /// Write visual assignments into the store at `path`, preserving every
    /// existing field.
    ///
    /// Each assigned field becomes a JSON string label with
    /// `field_method: "visual"` and an `assigned_at` stamp in
    /// `field_assigned_at`. `runs`/`samples` are never fabricated: a visual
    /// field simply carries no such metadata. An entry whose labelled fields
    /// are all visual gets `evidence: "visual"`; a mixed entry keeps its
    /// existing evidence tag. The file is written as UTF-8 with no BOM.
    pub fn save_visual(
        path: &Path,
        assignments: &[(String, MotionState, usize)],
        assigned_at: &str,
    ) -> Result<(), String> {
        let mut root = match std::fs::read_to_string(path) {
            Ok(text) => JsonParser::parse(&text)
                .map_err(|error| format!("cannot parse labels store {}: {error}", path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Json::Object(vec![
                ("conflicts".to_string(), Json::Array(Vec::new())),
                ("entries".to_string(), Json::Object(Vec::new())),
                ("version".to_string(), Json::Number("1".to_string())),
            ]),
            Err(error) => {
                return Err(format!(
                    "cannot read labels store {}: {error}",
                    path.display()
                ));
            }
        };
        let Json::Object(members) = &mut root else {
            return Err("the labels store must be a JSON object".to_string());
        };
        let entries = object_field(members, "entries");
        for (file, state, clip) in assignments {
            let fields = entry_fields(entries, &file.to_ascii_uppercase());
            set_field(fields, state.label_field(), Json::String(clip.to_string()));
            let methods = object_field(fields, "field_method");
            set_field(methods, state.label_field(), Json::String("visual".to_string()));
            let stamps = object_field(fields, "field_assigned_at");
            set_field(stamps, state.label_field(), Json::String(assigned_at.to_string()));
            set_field(fields, "updated", Json::String(assigned_at.to_string()));
            set_field(fields, "assigned_at", Json::String(assigned_at.to_string()));
        }
        for (file, _, _) in assignments {
            let fields = entry_fields(entries, &file.to_ascii_uppercase());
            if entry_is_visual(fields) {
                set_field(fields, "evidence", Json::String("visual".to_string()));
            }
        }
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| {
                format!(
                    "cannot create labels store directory {}: {error}",
                    parent.display()
                )
            })?;
        }
        std::fs::write(path, root_text(&root).into_bytes())
            .map_err(|error| format!("cannot write labels store {}: {error}", path.display()))
    }
}

fn root_text(root: &Json) -> String {
    let mut out = String::new();
    root.write(&mut out, 0);
    out.push('\n');
    out
}

/// Find or create an object-valued field and return its members.
fn object_field<'a>(fields: &'a mut Vec<(String, Json)>, key: &str) -> &'a mut Vec<(String, Json)> {
    let position = match fields.iter().position(|(name, _)| name == key) {
        Some(position) => position,
        None => {
            fields.push((key.to_string(), Json::Object(Vec::new())));
            fields.len() - 1
        }
    };
    if !matches!(fields[position].1, Json::Object(_)) {
        fields[position].1 = Json::Object(Vec::new());
    }
    match &mut fields[position].1 {
        Json::Object(members) => members,
        _ => unreachable!("the field was just replaced with an object"),
    }
}

/// Find or create one entry object and return its members.
fn entry_fields<'a>(
    entries: &'a mut Vec<(String, Json)>,
    file: &str,
) -> &'a mut Vec<(String, Json)> {
    let position = match entries.iter().position(|(name, _)| name == file) {
        Some(position) => position,
        None => {
            entries.push((file.to_string(), Json::Object(Vec::new())));
            entries.len() - 1
        }
    };
    if !matches!(entries[position].1, Json::Object(_)) {
        entries[position].1 = Json::Object(Vec::new());
    }
    match &mut entries[position].1 {
        Json::Object(members) => members,
        _ => unreachable!("the entry was just replaced with an object"),
    }
}

fn set_field(fields: &mut Vec<(String, Json)>, key: &str, value: Json) {
    match fields.iter_mut().find(|(name, _)| name == key) {
        Some((_, slot)) => *slot = value,
        None => fields.push((key.to_string(), value)),
    }
}

/// Whether every labelled field in the entry carries a `visual` method.
fn entry_is_visual(fields: &[(String, Json)]) -> bool {
    let methods = fields
        .iter()
        .find(|(name, _)| name == "field_method")
        .and_then(|(_, value)| match value {
            Json::Object(members) => Some(members),
            _ => None,
        });
    let mut any = false;
    for state in STATES {
        let field = state.label_field();
        if !fields.iter().any(|(name, _)| name == field) {
            continue;
        }
        any = true;
        let method = methods
            .and_then(|members| members.iter().find(|(name, _)| name == field))
            .and_then(|(_, value)| json_string(value));
        if method.as_deref() != Some("visual") {
            return false;
        }
    }
    any
}

impl Json {
    fn write(&self, out: &mut String, indent: usize) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Self::Number(text) => out.push_str(text),
            Self::String(text) => write_json_string(text, out),
            Self::Array(values) => {
                out.push('[');
                if !values.is_empty() {
                    out.push('\n');
                    for (index, value) in values.iter().enumerate() {
                        indent_into(out, indent + 1);
                        value.write(out, indent + 1);
                        if index + 1 < values.len() {
                            out.push(',');
                        }
                        out.push('\n');
                    }
                    indent_into(out, indent);
                }
                out.push(']');
            }
            Self::Object(members) => {
                let mut ordered: Vec<&(String, Json)> = members.iter().collect();
                ordered.sort_by(|left, right| left.0.cmp(&right.0));
                out.push('{');
                if !ordered.is_empty() {
                    out.push('\n');
                    for (index, (key, value)) in ordered.iter().enumerate() {
                        indent_into(out, indent + 1);
                        write_json_string(key, out);
                        out.push_str(": ");
                        value.write(out, indent + 1);
                        if index + 1 < ordered.len() {
                            out.push(',');
                        }
                        out.push('\n');
                    }
                    indent_into(out, indent);
                }
                out.push('}');
            }
        }
    }
}

fn indent_into(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push_str("  ");
    }
}

fn write_json_string(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if (other as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", other as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

/// One live actor whose `.SRA` could not be resolved or bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedActor {
    pub id: LiveId,
    pub name: String,
}

/// A monster's animation sections: the bone range of each section and the clip
/// each section plays for the idle and walk states (`docs/notes/monster-animation.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionPlan {
    pub ranges: Vec<std::ops::RangeInclusive<usize>>,
    pub idle: Option<[usize; 3]>,
    pub walk: Option<[usize; 3]>,
    /// The animation records behind `idle` and `walk`: speed, start frame and
    /// interpolation frames.
    pub idle_anim: Option<MonsterAnim>,
    pub walk_anim: Option<MonsterAnim>,
    /// Behaviour 0's weighted idles, each played once, then chosen again.
    pub idle_rotation: Vec<([usize; 3], MonsterAnim, u8)>,
    /// Per-motion-state switches: per-section clips, the record (speed, start
    /// frame, interpolation frames, alpha) and the play mode. They take
    /// precedence over the clip-keyed idle/walk records.
    pub by_state: Vec<(MotionState, [usize; 3], MonsterAnim, PlaybackLoop)>,
}

/// Raziel's animation sections (bones `0..=13`, `14..=49`, `50..=65`), as the
/// player's section ranges are set when the player instance is created.
pub const RAZIEL_SECTIONS: [std::ops::RangeInclusive<usize>; 3] = [0..=13, 14..=49, 50..=65];

/// Raziel's state switches with nothing in hand (`docs/notes/raziel-animation.md`):
/// `(state, animation, interpolation frames, mode)`.
///
/// - idle: the idle state's entry, `0`, 3 frames, loop (`55` is the stance in
///   front of an enemy he has locked on to);
/// - moving: the move state's full-magnitude walk, `2`, loop, entered from
///   start-move with 11 interpolation frames;
/// - jump-up `35` (0, once) and fall `36` (4, once);
/// - landing: the fall state hands over to the idle state with the jump
///   record's landing interpolation (10 frames); there is no landing clip.
pub const RAZIEL_SWITCHES: [(MotionState, usize, u8, PlaybackLoop); 5] = [
    (MotionState::Idle, 0, 3, PlaybackLoop::Loop),
    (MotionState::Moving, 2, 11, PlaybackLoop::Loop),
    (MotionState::Ascending, 35, 0, PlaybackLoop::Once),
    (MotionState::Falling, 36, 4, PlaybackLoop::Once),
    (MotionState::Landing, 0, 10, PlaybackLoop::Loop),
];

impl SectionPlan {
    /// Raziel's plan: three sections all playing the state's animation, with
    /// the confirmed switch parameters.
    pub fn raziel(slots: usize) -> Option<Self> {
        if slots != 66 {
            return None;
        }
        let by_state = RAZIEL_SWITCHES
            .iter()
            .map(|&(state, anim, interp_frames, mode)| {
                let record = MonsterAnim {
                    speed: 0x1000,
                    interp_frames,
                    start_frame: 0,
                    alpha: 0,
                    out_interp: 0,
                    out_alpha: 0,
                    clips: [anim as i8, -1, -1],
                };
                (state, [anim; 3], record, mode)
            })
            .collect();
        Some(Self {
            ranges: RAZIEL_SECTIONS.to_vec(),
            idle: None,
            walk: None,
            idle_anim: None,
            walk_anim: None,
            idle_rotation: Vec::new(),
            by_state,
        })
    }

    /// The switch for one motion state.
    fn for_state(
        &self,
        state: MotionState,
    ) -> Option<([usize; 3], MonsterAnim, PlaybackLoop)> {
        self.by_state
            .iter()
            .find(|entry| entry.0 == state)
            .map(|&(_, clips, record, mode)| (clips, record, mode))
    }
}

/// The C runtime `rand()` step the original draws idles with.
fn crt_rand(seed: &mut u32) -> u32 {
    *seed = seed.wrapping_mul(214_013).wrapping_add(2_531_011);
    (*seed >> 16) & 0x7fff
}

/// The original's weighted idle pick: `rand() % 100`, then subtract each
/// candidate's weight until the roll falls inside one; the last candidate wins
/// when the weights sum below the roll.
fn pick_weighted(weights: &[u8], roll: u32) -> usize {
    let mut roll = roll % 100;
    for (index, &weight) in weights.iter().enumerate() {
        if roll < u32::from(weight) {
            return index;
        }
        roll -= u32::from(weight);
    }
    weights.len().saturating_sub(1)
}

impl SectionPlan {
    /// Per-section clips for the state whose section-0 clip is `clip`.
    fn clips_for(&self, clip: usize) -> Option<[usize; 3]> {
        [self.idle, self.walk]
            .into_iter()
            .flatten()
            .find(|clips| clips[0] == clip)
    }

    /// The animation record for the state whose section-0 clip is `clip`.
    fn record_for(&self, clip: usize) -> Option<MonsterAnim> {
        [(self.idle, self.idle_anim), (self.walk, self.walk_anim)]
            .into_iter()
            .find_map(|(clips, record)| (clips?[0] == clip).then_some(record).flatten())

    }
}

/// An interpolation from the pose shown at a clip switch to the new clip.
#[derive(Debug, Clone)]
struct Blend {
    from: Vec<SlotPose>,
    units: u64,
    alpha: u8,
}

/// The blend of his chest alone: 3 frames, as for standing idle.
const CHEST_BLEND: u64 = 300;

/// The interpolation alpha curves the original builds at start-up, indexed by
/// a record's alpha byte: piecewise-linear control points in `0..=0x1000`.
/// Alpha `0` (and any index without a curve) is linear.
const ALPHA_CURVES: [&[i32]; 7] = [
    &[],
    &[0, 0x100, 0x400, 0x1000],
    &[0, 0xC00, 0xF00, 0x1000],
    &[0x1000],
    &[0, 0x100, 0xF00, 0x1000],
    &[0, 0x80, 0x200, 0x1000],
    &[0, 0xE00, 0xF80, 0x1000],
];

/// The blend weight (`0..=0x1000`) at `t` (`0..=0x1000`) through an alpha
/// curve: `u = (n - 1) * t`, then a linear step between points `u >> 12` and
/// `(u >> 12) + 1` by `u & 0xfff`.
fn alpha_weight(alpha: u8, t: i32) -> i32 {
    let Some(points) = ALPHA_CURVES.get(usize::from(alpha)).filter(|points| !points.is_empty())
    else {
        return t;
    };
    let u = (points.len() as i32 - 1) * t;
    let segment = (u >> 12) as usize;
    let Some(&low) = points.get(segment) else {
        return *points.last().unwrap_or(&0x1000);
    };
    let high = points.get(segment + 1).copied().unwrap_or(low);
    low + (((high - low) * (u & 0xfff)) >> 12)
}

/// Section time units one 60 Hz tick advances at a record's speed.
fn per_tick(fps: u32, record: Option<MonsterAnim>) -> u64 {
    let speed = record.map_or(0x1000, |record| u64::from(record.speed));
    (units_per_second_for_fps(fps) / 60 * speed) >> 12
}

/// The scale of a pose along each axis of its parent.
fn row_lengths(pose: &SlotPose) -> [f32; 3] {
    [0, 3, 6].map(|row| {
        let length = pose[row..row + 3].iter().map(|value| value * value).sum::<f32>().sqrt();
        // A turn alone is a hair off 1: that is no scale.
        if (length - 1.0).abs() < 1e-3 { 1.0 } else { length.max(f32::EPSILON) }
    })
}

fn unscaled(pose: &SlotPose, sizes: [f32; 3]) -> SlotPose {
    let mut pose = *pose;
    for (row, size) in pose.chunks_exact_mut(3).zip(sizes) {
        row.iter_mut().for_each(|value| *value /= size);
    }
    pose
}

/// Unit quaternion `[w, x, y, z]` of a row-major rotation.
fn quaternion(pose: &SlotPose) -> [f32; 4] {
    let m = |row: usize, col: usize| pose[row * 3 + col];
    let trace = m(0, 0) + m(1, 1) + m(2, 2);
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [0.25 * s, (m(2, 1) - m(1, 2)) / s, (m(0, 2) - m(2, 0)) / s, (m(1, 0) - m(0, 1)) / s]
    } else if m(0, 0) > m(1, 1) && m(0, 0) > m(2, 2) {
        let s = (1.0 + m(0, 0) - m(1, 1) - m(2, 2)).sqrt() * 2.0;
        [(m(2, 1) - m(1, 2)) / s, 0.25 * s, (m(0, 1) + m(1, 0)) / s, (m(0, 2) + m(2, 0)) / s]
    } else if m(1, 1) > m(2, 2) {
        let s = (1.0 + m(1, 1) - m(0, 0) - m(2, 2)).sqrt() * 2.0;
        [(m(0, 2) - m(2, 0)) / s, (m(0, 1) + m(1, 0)) / s, 0.25 * s, (m(1, 2) + m(2, 1)) / s]
    } else {
        let s = (1.0 + m(2, 2) - m(0, 0) - m(1, 1)).sqrt() * 2.0;
        [(m(1, 0) - m(0, 1)) / s, (m(0, 2) + m(2, 0)) / s, (m(1, 2) + m(2, 1)) / s, 0.25 * s]
    };
    let norm = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(f32::EPSILON);
    q.map(|v| v / norm)
}

/// Spherical interpolation of the rotation, linear for scale and translation.
pub(crate) fn slerp_pose(from: &SlotPose, to: &SlotPose, t: f32) -> SlotPose {
    let (sizes, sizes_to) = (row_lengths(from), row_lengths(to));
    let (a, mut b) = (quaternion(&unscaled(from, sizes)), quaternion(&unscaled(to, sizes_to)));
    let mut dot: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    if dot < 0.0 {
        b = b.map(|v| -v);
        dot = -dot;
    }
    let (wa, wb) = if dot > 0.9995 {
        (1.0 - t, t)
    } else {
        let angle = dot.acos();
        let sin = angle.sin();
        (((1.0 - t) * angle).sin() / sin, (t * angle).sin() / sin)
    };
    let q: [f32; 4] = [0, 1, 2, 3].map(|i| a[i] * wa + b[i] * wb);
    let norm = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(f32::EPSILON);
    let [w, x, y, z] = q.map(|v| v / norm);
    let mut out = *to;
    out[..9].copy_from_slice(&[
        1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y),
        2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x),
        2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y),
    ]);
    for (i, value) in out[..9].iter_mut().enumerate() {
        *value *= sizes[i / 3] + (sizes_to[i / 3] - sizes[i / 3]) * t;
    }
    for i in 9..13 {
        out[i] = from[i] + (to[i] - from[i]) * t;
    }
    out
}

/// Whether the player stands on something, and whether he walks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Footing {
    pub grounded: bool,
    pub moving: bool,
}

/// A clip the player's state asks for instead of the motion map's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateClip {
    pub clip: usize,
    pub interp_frames: u8,
    /// The time within the clip where it begins.
    pub first: u16,
    pub mode: PlaybackLoop,
    /// Interpolation frames into what follows; `0` leaves it to that.
    pub leave_frames: u8,
    /// Tells a repeat of the same clip apart.
    pub serial: u64,
    /// Only the torso (section 1) plays it.
    pub torso: bool,
    /// A clip for each section when they differ; `None` plays `clip` on all.
    pub sections: Option<[usize; 3]>,
    /// The torso stays at the end of its clip.
    pub kept: bool,
    /// The time units it has gone, its blend with them, when it does not go at
    /// the speed of the ticks.
    pub clock: Option<u64>,
    /// What his chest plays by itself over the sections.
    pub chest: Option<Chest>,
}

impl From<PlayerClip> for StateClip {
    fn from(clip: PlayerClip) -> Self {
        Self {
            clip: clip.clip,
            interp_frames: clip.interp_frames,
            first: clip.paced.map_or(0, |paced| paced.first),
            clock: clip.paced.map(|paced| paced.clock),
            mode: if clip.looping { PlaybackLoop::Loop } else { PlaybackLoop::Once },
            leave_frames: clip.leave_frames,
            serial: clip.serial,
            torso: clip.torso,
            sections: clip.sections,
            kept: clip.kept,
            chest: clip.chest,
        }
    }
}

/// A clip that his chest plays by itself, and the pose that it comes from.
#[derive(Debug, Clone)]
struct Apart {
    chest: Chest,
    start: u64,
    from: Option<Vec<SlotPose>>,
}

/// One resolved live actor with its own animation, selector and observed pose.
#[derive(Debug, Clone)]
pub struct ActorAnimation {
    id: LiveId,
    name: String,
    sra_file: String,
    animation: Arc<SraAnimation>,
    /// The actor's own animation set while a cutscene swaps in another source
    /// (the original plays the host's keylist on the player's skeleton).
    base_animation: Option<Arc<SraAnimation>>,
    /// True while a cutscene holds this actor's forced clip; the normal player
    /// state clips must not clear it.
    cutscene_held: bool,
    labels: ClipLabels,
    selector: ClipSelector,
    last_position: [i32; 3],
    /// The player's, by the simulation.
    footing: Option<Footing>,
    last_tick: Option<u64>,
    sections: Option<SectionPlan>,
    /// Section-0 clip shown by the last `poses` call, the pose it produced and
    /// the interpolation running into the current clip.
    playing: Option<(usize, u64)>,
    /// The record behind the clip that was playing, for its out-interpolation.
    playing_record: Option<MonsterAnim>,
    shown: Option<Vec<SlotPose>>,
    blend: Option<Blend>,
    /// The clips of his chest and his head with what the player holds.
    armed: Option<Arc<Armed>>,
    /// The clip of his chest, and the pose and the tick at which it changed while his
    /// legs went on.
    chest: Option<usize>,
    chest_blend: Option<(Vec<SlotPose>, u64)>,
    apart: Option<Apart>,
    /// The `(clip, start)` the event clock follows and its last section time.
    event_clock: Option<((usize, u64), u64)>,
    /// Events crossed by the last `poses` call.
    fired: Vec<crate::sra::AnimEvent>,
    /// The idle-rotation entry playing and the tick it started.
    rotation: Option<(usize, u64)>,
    seed: u32,
    /// A state clip that overrides the motion map (the player's jump, fall,
    /// glide and attack states) and its start.
    forced: Option<(StateClip, u64)>,
    /// The monster model's animation records with the clip of every section.
    records: Vec<Option<([usize; 3], MonsterAnim)>>,
    /// The clip this monster's state plays, which overrides everything else.
    acting: Option<Shown>,
    /// The clip and the time a door or switch is at.
    held: Option<(usize, u64)>,
    /// The clip a script gave this object, and whose it is when not its own.
    given: Option<(Playing, Option<Arc<SraAnimation>>)>,
    /// Where this monster faces (`0` along the model's `-y`).
    facing: Option<f32>,
}

impl ActorAnimation {
    /// Play `clip` instead of the motion map's choice, or return to the map
    /// with `None`. The same clip keeps playing; a new one starts at `tick`.
    /// A `--clip` selector and a clip outside the file are never overridden.
    pub fn force_clip(&mut self, tick: u64, clip: Option<StateClip>) {
        let clip = clip.filter(|clip| {
            !self.selector.is_fixed() && clip.clip < self.animation.clip_count()
        });
        self.forced = match (self.forced, clip) {
            // Taking or losing a weapon changes his chest, and his legs go on.
            (Some((current, start)), Some(next)) if (StateClip { clock: next.clock, sections: next.sections, chest: next.chest, ..current }) == next => Some((next, start)),
            (_, Some(next)) => Some((next, tick)),
            (_, None) => None,
        };
    }

    /// Swap this actor onto another animation set for a cutscene: the original
    /// plays the host's keylist on the player's skeleton. The first swap keeps
    /// the actor's own set; `None` restores it and clears the forced clip.
    pub fn use_cutscene_animation(&mut self, animation: Option<Arc<SraAnimation>>) {
        match animation {
            Some(animation) => {
                if self.base_animation.is_none() {
                    self.base_animation = Some(self.animation.clone());
                }
                if !Arc::ptr_eq(&self.animation, &animation) {
                    self.animation = animation;
                }
                self.cutscene_held = true;
            }
            None => {
                if let Some(base) = self.base_animation.take() {
                    self.animation = base;
                }
                self.forced = None;
                self.cutscene_held = false;
            }
        }
    }

    /// Play another object's clips with this body, as long as a state of the
    /// player asks for it. A cutscene goes first.
    fn lend(&mut self, animation: Option<Arc<SraAnimation>>) {
        if self.cutscene_held {
            return;
        }
        match animation {
            Some(animation) if !Arc::ptr_eq(&self.animation, &animation) => {
                let own = std::mem::replace(&mut self.animation, animation);
                self.base_animation.get_or_insert(own);
            }
            Some(_) => {}
            None => {
                if let Some(own) = self.base_animation.take() {
                    self.animation = own;
                }
            }
        }
    }

    /// Force a cutscene clip (the PuppetShow base or a host cue) and keep the
    /// normal player state clips from clearing it until the cutscene releases it.
    pub fn force_cutscene_clip(&mut self, tick: u64, clip: StateClip) {
        self.cutscene_held = true;
        self.force_clip(tick, Some(clip));
    }

    /// Name the records the monster's states play.
    pub fn with_records(mut self, records: Vec<Option<([usize; 3], MonsterAnim)>>) -> Self {
        self.records = records;
        self
    }

    /// Show what the monster's AI is doing: the clip of its state and the
    /// direction it faces.
    pub fn follow(&mut self, brain: &MonsterBrain) {
        self.acting = brain.shown();
        self.facing = Some(brain.facing() as f32);
    }

    /// The pose of the clip a script gave it. A monster's own ones are records of
    /// its table, and when one ends it goes back to what it does by itself.
    fn given_pose(&mut self, fps: u32) -> Option<Vec<SlotPose>> {
        let (playing, host) = self.given.clone().filter(|_| !self.selector.is_fixed())?;
        let clip = playing.clip;
        let mode = if clip.looping { PlaybackLoop::Loop } else { PlaybackLoop::Once };
        let start = playing.serial << 32;
        let tick = start + playing.ticks;
        if host.is_none() && !self.records.is_empty() {
            let (clips, record) = (*self.records.get(clip.clip)?)?;
            let frames = self.animation.frame_count_of(clips[0]).ok()? as u64;
            let units = frames * self.animation.divisor_of(clips[0]).ok()?.max(1) as u64 + u64::from(record.interp_frames) * 100;
            if !clip.looping && playing.ticks * per_tick(fps, Some(record)) >= units {
                return None;
            }
            return self.pose_clip(tick, fps, clips, Some(record), start, mode);
        }
        let own = host.map(|host| std::mem::replace(&mut self.animation, host));
        let record = MonsterAnim {
            speed: 0x1000,
            // Nothing runs while it stays at the start.
            interp_frames: if clip.still { 0 } else { clip.blend },
            start_frame: 0,
            alpha: 0,
            out_interp: 0,
            out_alpha: 0,
            clips: [-1; 3],
        };
        let pose = if clip.clip < self.animation.clip_count() {
            self.pose_from(tick, fps, [clip.clip; 3], Some(record), start, mode, u64::from(clip.start))
        } else {
            None
        };
        if let Some(own) = own {
            self.animation = own;
        }
        pose
    }

    /// The pose of the clip the monster's state plays.
    fn acting_pose(&mut self, fps: u32) -> Option<Vec<SlotPose>> {
        let shown = self.acting.filter(|_| !self.selector.is_fixed())?;
        let (clips, record) = (*self.records.get(shown.anim)?)?;
        let mode = if shown.looping { PlaybackLoop::Loop } else { PlaybackLoop::Once };
        // The clip runs on the monster's own clock. Starting each one far past
        // any real tick keeps it apart from the other clips and from a repeat.
        let start = shown.serial << 32;
        self.pose_clip(start + shown.ticks, fps, clips, Some(record), start, mode)
    }

    /// `true` when the actor plays a section plan (Raziel's 66-slot plan for
    /// the player), the only case whose clip indices the states name.
    pub fn has_sections(&self) -> bool {
        self.sections.is_some()
    }

    /// Play each animation section's own clip on its bone range.
    /// Drive this actor from an existing selector (the `--sra` player's map
    /// with its command-line overrides).
    pub fn with_selector(mut self, selector: ClipSelector) -> Self {
        self.selector = selector;
        self
    }

    /// Observe the engine's own motion signals once per tick (the player has
    /// exact grounded/moving/vertical-velocity signals; others use deltas).
    pub fn observe_signals(&mut self, tick: u64, grounded: bool, moving: bool, vertical: i64) {
        if self.last_tick != Some(tick) {
            self.selector.observe_signals(tick, grounded, moving, vertical);
            self.last_tick = Some(tick);
        }
    }

    pub fn with_sections(mut self, plan: SectionPlan) -> Self {
        self.sections = Some(plan);
        self
    }

    /// Bind one resolved animation to one live actor.
    ///
    /// Stored labels outside the file's clip count are dropped to rest. The
    /// selector starts on the actor's idle label (or rest when it has none).
    pub fn new(
        id: LiveId,
        name: String,
        sra_file: String,
        animation: impl Into<Arc<SraAnimation>>,
        labels: ClipLabels,
    ) -> Self {
        let animation = animation.into();
        let labels = labels.validated(animation.clip_count());
        let landing_ticks = labels.landing_window(&animation);
        Self {
            id,
            name,
            sra_file,
            selector: ClipSelector::from_labels(labels, landing_ticks),
            animation,
            base_animation: None,
            cutscene_held: false,
            labels,
            last_position: [0; 3],
            footing: None,
            last_tick: None,
            sections: None,
            playing: None,
            playing_record: None,
            shown: None,
            blend: None,
            armed: None,
            chest: None,
            chest_blend: None,
            apart: None,
            rotation: None,
            seed: id.index,
            forced: None,
            records: Vec::new(),
            acting: None,
            held: None,
            given: None,
            facing: None,
            event_clock: None,
            fired: Vec::new(),
        }
    }

    pub fn id(&self) -> LiveId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn sra_file(&self) -> &str {
        &self.sra_file
    }

    pub fn labels(&self) -> ClipLabels {
        self.labels
    }

    pub fn clip_count(&self) -> usize {
        self.animation.clip_count()
    }

    /// The clip selected for the current state, or `None` for rest.
    pub fn current_clip(&self) -> Option<usize> {
        self.selector.clip_opt()
    }

    /// Descriptor of one clip of this actor's file.
    pub fn clip_info(&self, clip: usize) -> Option<SraClipInfo> {
        self.animation.clip_info(clip).ok()
    }

    /// The clip an inspector plays: the requested index clamped to this file.
    pub fn inspect_clip(&self, clip: usize) -> Option<usize> {
        let count = self.clip_count();
        (count > 0).then(|| clip.min(count - 1))
    }

    /// Observe the actor's position once per simulation tick.
    ///
    /// Consecutive renders of the same tick reuse the cached state, so a static
    /// actor cannot flicker between idle and moving. The player's footing is
    /// the simulation's (`follow_player`). For the others the position tells: a horizontal delta is
    /// the walk signal, and a vertical delta that is no slope is
    /// ascending/falling.
    pub fn observe(&mut self, tick: u64, position: [i32; 3]) -> Option<usize> {
        if self.last_tick == Some(tick) {
            return self.selector.clip_opt();
        }
        match self.last_tick {
            None => {
                self.selector.observe_signals(tick, true, false, 0);
            }
            Some(_) => {
                let dx = position[0] - self.last_position[0];
                let dy = position[1] - self.last_position[1];
                let dz = position[2] - self.last_position[2];
                // The height changes at every step on a slope too.
                let slope = dz.abs() <= dx.abs() + dy.abs();
                let Footing { grounded, moving } = self.footing.unwrap_or(Footing { grounded: slope, moving: dx != 0 || dy != 0 });
                self.selector
                    .observe_signals(tick, grounded, moving, i64::from(dz));
            }
        }
        self.last_position = position;
        self.last_tick = Some(tick);
        self.selector.clip_opt()
    }

    /// Pose the current clip at the selector's local tick, as the original's
    /// animation sections do (`docs/notes/monster-animation.md`, "Playback"):
    ///
    /// - the section clock advances `rate / 60 * speed >> 12` units per tick
    ///   from the record's start time;
    /// - key frames are blended ([`SraAnimation::poses_at_time`]);
    /// - a clip switch with interpolation frames slerps from the pose shown at
    ///   the switch to the new clip's start pose over `frames * 100` units, and
    ///   the new clip only starts advancing once that interpolation ends;
    /// - sections after the first play their own clip on their bone range.
    pub fn poses(&mut self, tick: u64, fps: u32, policy: PlaybackLoop) -> Option<Vec<SlotPose>> {
        if let Some((clip, time)) = self.held {
            return self.clip_poses(clip, time, PlaybackLoop::Once);
        }
        if self.forced.is_none()
            && let Some(poses) = self.given_pose(fps)
        {
            return Some(poses);
        }
        // In a scene of puppets the scene moves it.
        if !self.cutscene_held
            && let Some(poses) = self.acting_pose(fps)
        {
            return Some(poses);
        }
        if let Some((state, start)) = self.forced {
            if state.torso {
                let legs = self.map_poses(tick, fps, policy)?;
                return Some(self.with_torso(legs, state, tick.saturating_sub(start), fps));
            }
            let record = MonsterAnim {
                speed: 0x1000,
                interp_frames: state.interp_frames,
                start_frame: 0,
                alpha: 0,
                out_interp: state.leave_frames,
                out_alpha: 0,
                clips: [state.clip as i8, -1, -1],
            };
            let clips = state.sections.unwrap_or([state.clip; 3]);
            return self.pose_from(tick, fps, clips, Some(record), start, state.mode, u64::from(state.first));
        }
        self.map_poses(tick, fps, policy)
    }

    /// Put a clip on the torso of a pose whose legs do something else.
    fn with_torso(&self, mut poses: Vec<SlotPose>, state: StateClip, ticks: u64, fps: u32) -> Vec<SlotPose> {
        let torso = self.sections.as_ref().and_then(|plan| plan.ranges.get(1).cloned());
        let time = ticks * per_tick(fps, None);
        if let Some((torso, clip)) = torso.zip(self.clip_poses(state.clip, time, state.mode)) {
            for slot in torso {
                if let (Some(target), Some(source)) = (poses.get_mut(slot), clip.get(slot)) {
                    *target = *source;
                }
            }
        }
        poses
    }

    /// The pose of the motion map's clip.
    fn map_poses(&mut self, tick: u64, fps: u32, policy: PlaybackLoop) -> Option<Vec<SlotPose>> {
        let state_clip = self.selector.clip_opt()?;
        let state_start = tick.saturating_sub(self.selector.local_tick(tick));
        let (clips, record, start, policy) = match self.idle_pick(state_clip, state_start, tick, fps) {
            Some((clips, record, start)) => (Some(clips), Some(record), start, PlaybackLoop::Once),
            None => {
                let plan = self.sections.as_ref();
                // A state switch applies to the clip it names (so an explicit
                // clip override keeps its own clip), except landing, which in
                // the original has no clip of its own.
                let switch = plan
                    .zip(self.selector.state())
                    .and_then(|(p, s)| p.for_state(s).map(|switch| (s, switch)))
                    .filter(|(s, switch)| *s == MotionState::Landing || switch.0[0] == state_clip)
                    .map(|(_, switch)| switch);
                match switch {
                    Some((clips, record, mode)) => {
                        // A looping switch into the clip already looping is no
                        // switch at all: it keeps running (landing into idle).
                        let start = match self.playing {
                            Some((clip, start))
                                if clip == clips[0] && mode == PlaybackLoop::Loop =>
                            {
                                start
                            }
                            _ => state_start,
                        };
                        (Some(clips), Some(record), start, mode)
                    }
                    None => {
                        let clips = plan.and_then(|plan| plan.clips_for(state_clip));
                        let record = plan.and_then(|plan| plan.record_for(state_clip));
                        (clips, record, state_start, policy)
                    }
                }
            }
        };
        let clips = clips.unwrap_or([state_clip; 3]);
        let row = self.armed.as_ref().and_then(|armed| armed.get(&clips[0]));
        let clips = row.map_or(clips, |&[chest, head]| [clips[0], chest, head]);
        self.pose_clip(tick, fps, clips, record, start, policy)
    }

    /// Pose `clips` (section 0 drives the clock) from `start` with `record`'s
    /// speed and interpolation, blending from the pose last shown.
    fn pose_clip(
        &mut self,
        tick: u64,
        fps: u32,
        clips: [usize; 3],
        record: Option<MonsterAnim>,
        start: u64,
        policy: PlaybackLoop,
    ) -> Option<Vec<SlotPose>> {
        let first = record.map_or(0, |record| u64::from(record.start_frame));
        self.pose_from(tick, fps, clips, record, start, policy, first)
    }

    /// [`Self::pose_clip`] from a time within the clip.
    #[allow(clippy::too_many_arguments)]
    fn pose_from(
        &mut self,
        tick: u64,
        fps: u32,
        mut clips: [usize; 3],
        record: Option<MonsterAnim>,
        start: u64,
        policy: PlaybackLoop,
        first: u64,
    ) -> Option<Vec<SlotPose>> {
        let clip = clips[0];
        let apart = self.forced.filter(|(state, at)| (state.clip, *at) == (clip, start)).and_then(|(state, _)| state.chest);
        self.apart = match (self.apart.take(), apart) {
            (Some(apart), Some(chest)) if apart.chest == chest => Some(apart),
            (_, Some(chest)) => Some(Apart { chest, start: tick, from: self.shown.clone() }),
            (_, None) => None,
        };
        if let Some(chest) = apart {
            clips[1] = chest.clip;
        }
        let chest = self.chest.replace(clips[1]);
        if self.playing == Some((clip, start)) {
            if self.apart.is_some() {
                self.chest_blend = None;
            } else if chest.is_some_and(|chest| chest != clips[1]) {
                self.chest_blend = self.shown.clone().map(|from| (from, tick));
            }
        } else {
            self.chest_blend = None;
            // The record being left overrides the switch when it names its own
            // out-interpolation (`docs/notes/monster-animation.md` §3).
            let (frames, alpha) = match self.playing_record {
                Some(old) if old.out_interp != 0 => (old.out_interp, old.out_alpha),
                _ => record.map_or((0, 0), |record| (record.interp_frames, record.alpha)),
            };
            self.blend = match self.shown.take() {
                Some(from) if frames > 0 => {
                    Some(Blend { from, units: u64::from(frames) * 100, alpha })
                }
                _ => None,
            };
            self.playing = Some((clip, start));
            self.playing_record = record;
        }
        let paced = self.forced.filter(|(state, at)| (state.clip, *at) == (clip, start)).and_then(|(state, _)| state.clock);
        let elapsed = paced.unwrap_or_else(|| tick.saturating_sub(start).saturating_mul(per_tick(fps, record)));
        let interp = self.blend.as_ref().map_or(0, |blend| blend.units);
        let time = first + elapsed.saturating_sub(interp);
        let prev = match self.event_clock {
            Some((key, prev)) if key == (clip, start) => Some(prev),
            _ => None,
        };
        self.fired = if elapsed < interp {
            // The clock does not run while the switch interpolates.
            Vec::new()
        } else {
            self.event_clock = Some(((clip, start), time));
            self.animation.events_crossed(clip, prev, time, policy).into_iter().cloned().collect()
        };
        let mut poses = self.clip_poses(clip, time, policy)?;
        if let Some(plan) = &self.sections {
            let kept = self.forced.is_some_and(|(state, at)| state.kept && (state.clip, at) == (clip, start));
            for (section, (range, &section_clip)) in plan.ranges.iter().zip(clips.iter()).enumerate().skip(1) {
                if section_clip == clip || section == 1 && self.apart.is_some() {
                    continue;
                }
                let (time, policy) = if kept && section == 1 { (u64::MAX, PlaybackLoop::Once) } else { (time, policy) };
                let Some(other) = self.clip_poses(section_clip, time, policy) else {
                    continue;
                };
                for slot in range.clone() {
                    if let (Some(target), Some(source)) = (poses.get_mut(slot), other.get(slot)) {
                        *target = *source;
                    }
                }
            }
        }
        if let Some(blend) = &self.blend {
            if elapsed < blend.units {
                let t = (elapsed * 0x1000 / blend.units) as i32;
                let t = alpha_weight(blend.alpha, t) as f32 / 4096.0;
                for (pose, from) in poses.iter_mut().zip(&blend.from) {
                    *pose = slerp_pose(from, pose, t);
                }
            } else {
                self.blend = None;
            }
        }
        if let (Some(apart), Some(range)) = (&self.apart, self.sections.as_ref().and_then(|plan| plan.ranges.get(1))) {
            let (gone, units) = (tick.saturating_sub(apart.start) * per_tick(fps, None), u64::from(apart.chest.blend) * 100);
            let policy = if apart.chest.looping { PlaybackLoop::Loop } else { PlaybackLoop::Once };
            if let Some(own) = self.clip_poses(apart.chest.clip, gone.saturating_sub(units), policy) {
                for slot in range.clone() {
                    let (Some(pose), Some(own)) = (poses.get_mut(slot), own.get(slot)) else { continue };
                    *pose = match apart.from.as_ref().and_then(|from| from.get(slot)).filter(|_| gone < units) {
                        Some(from) => slerp_pose(from, own, gone as f32 / units as f32),
                        None => *own,
                    };
                }
            }
        }
        if let (Some((from, at)), Some(range)) = (&self.chest_blend, self.sections.as_ref().and_then(|plan| plan.ranges.get(1))) {
            let gone = tick.saturating_sub(*at) * per_tick(fps, None);
            if gone < CHEST_BLEND {
                for slot in range.clone() {
                    if let (Some(pose), Some(from)) = (poses.get_mut(slot), from.get(slot)) {
                        *pose = slerp_pose(from, pose, gone as f32 / CHEST_BLEND as f32);
                    }
                }
            } else {
                self.chest_blend = None;
            }
        }
        self.shown = Some(poses.clone());
        Some(poses)
    }

    /// The idle state's weighted rotation (`docs/notes/monster-animation.md`,
    /// "Idle rotation"): entering the state draws an idle; each one plays once
    /// and, when it ends, the next one is drawn.
    fn idle_pick(
        &mut self,
        state_clip: usize,
        state_start: u64,
        tick: u64,
        fps: u32,
    ) -> Option<([usize; 3], MonsterAnim, u64)> {
        let plan = self.sections.as_ref()?;
        if plan.idle_rotation.is_empty() || plan.idle.map(|clips| clips[0]) != Some(state_clip) {
            self.rotation = None;
            return None;
        }
        let weights: Vec<u8> = plan.idle_rotation.iter().map(|entry| entry.2).collect();
        let finished = |(index, start): (usize, u64)| {
            let (clips, record, _) = plan.idle_rotation[index];
            let frames = self.animation.frame_count_of(clips[0]).unwrap_or(1) as u64;
            let divisor = self.animation.divisor_of(clips[0]).unwrap_or(100).max(1) as u64;
            let length = u64::from(record.interp_frames) * 100
                + (frames * divisor).saturating_sub(u64::from(record.start_frame));
            tick.saturating_sub(start) * per_tick(fps, Some(record)).max(1) >= length
        };
        let next_start = match self.rotation {
            Some((_, start)) if start < state_start => Some(state_start),
            None => Some(state_start),
            Some(current) if finished(current) => Some(tick),
            Some(_) => None,
        };
        if let Some(start) = next_start {
            let index = pick_weighted(&weights, crt_rand(&mut self.seed));
            self.rotation = Some((index, start));
        }
        let (index, start) = self.rotation?;
        let (clips, record, _) = self.sections.as_ref()?.idle_rotation[index];
        Some((clips, record, start))
    }

    fn clip_poses(&self, clip: usize, time: u64, policy: PlaybackLoop) -> Option<Vec<SlotPose>> {
        self.animation.poses_at_time(clip, time, policy).ok()
    }

    /// The bounded per-actor diagnostic line.
    pub fn label_line(&self) -> String {
        let field = |clip: Option<usize>| {
            clip.map_or_else(|| "-".to_string(), |index| index.to_string())
        };
        format!(
            "actor name={} sra={} clips={} labels=idle={},walk={},jump_up={},fall={},land={}",
            self.name,
            self.sra_file,
            self.animation.clip_count(),
            field(self.labels.idle),
            field(self.labels.walk),
            field(self.labels.jump_up),
            field(self.labels.fall),
            field(self.labels.land),
        )
    }
}

/// Where the animations of the actors come from: the clip files of a folder and
/// the merged label stores.
#[derive(Debug, Clone)]
pub struct ActorSources {
    directory: SraDirectory,
    store: LabelStore,
}

impl ActorSources {
    pub fn directory(&self) -> &SraDirectory {
        &self.directory
    }

    pub fn read(sra_dir: &Path, labels_stores: &[PathBuf]) -> Result<Self, String> {
        let directory = SraDirectory::load(sra_dir)?;
        let store = labels_stores.iter().try_fold(LabelStore::default(), |store, path| {
            Ok::<LabelStore, String>(LabelStore::merge(store, LabelStore::load(path)?))
        })?;
        Ok(Self { directory, store })
    }
}

/// Every live actor's presentation animation, plus the unresolved names.
#[derive(Debug, Clone, Default)]
pub struct ActorAnimations {
    resolved: Vec<ActorAnimation>,
    unresolved: Vec<UnresolvedActor>,
}

impl ActorAnimations {
    /// Load and bind every live actor from `sra_dir`.
    ///
    /// Without `sra_dir` this is an empty set and performs no I/O, so the
    /// single-file `--sra` path and the default headless run are unchanged.
    /// `labels_stores` is only read when a directory was supplied; the stores
    /// are merged per field with the newer `updated` stamp winning. A missing
    /// store file contributes nothing, so every state stays at rest when no
    /// store exists.
    pub fn load(
        frame: &FrameState,
        assets: &mut SceneAssets,
        sra_dir: Option<&Path>,
        labels_stores: &[PathBuf],
        exclude: Option<LiveId>,
    ) -> Result<Self, String> {
        let Some(sra_dir) = sra_dir else {
            return Ok(Self::default());
        };
        Self::load_from(frame, assets, &ActorSources::read(sra_dir, labels_stores)?, exclude)
    }

    /// [`Self::load`] with the folder and the stores already read.
    pub fn load_from(
        frame: &FrameState,
        assets: &mut SceneAssets,
        ActorSources { directory, store }: &ActorSources,
        exclude: Option<LiveId>,
    ) -> Result<Self, String> {
        let mut resolved = Vec::new();
        let mut unresolved = Vec::new();
        for (id, object) in frame.live().iter() {
            if exclude == Some(id) {
                continue;
            }
            // An actor is a live object that carries an actor block, plus the
            // two classes whose tick hook is the actor path. The carrier is the
            // data key; the class keeps the player (whose block is attached
            // after load) in the set even when its model profile is absent.
            // A placed object that has its own `.SRA` in the directory is an
            // actor too: cutscene speakers such as `undhost` are plain placed
            // objects with an animation file, and they perform with the rest.
            let directory_has = directory.resolve(&object.name).is_some();
            let is_actor = object.actor.is_some()
                || matches!(object.class, RenderClass::Raziel | RenderClass::Monster)
                || directory_has;
            if !is_actor {
                continue;
            }
            let Some((file_name, path)) = directory.resolve(&object.name) else {
                unresolved.push(UnresolvedActor {
                    id,
                    name: object.name.clone(),
                });
                continue;
            };
            let Some(slots) = assets.bone_count(&object.look()) else {
                // The file exists, but the actor's model did not resolve, so the
                // slot count the bit planes need is unknown. Count it as
                // unresolved rather than guessing a slot count.
                unresolved.push(UnresolvedActor {
                    id,
                    name: object.name.clone(),
                });
                continue;
            };
            // A file that cannot be read or decoded for this actor's slot count
            // cannot play a clip either. It is reported as unresolved (rest),
            // not as a hard failure: one unreadable body must not stop the
            // window, and a wrong slot count is a reason to stay at rest.
            let Some(animation) = assets.clips(path, &object.look()) else {
                unresolved.push(UnresolvedActor {
                    id,
                    name: object.name.clone(),
                });
                continue;
            };
            let mut labels = store.for_sra(file_name);
            // An actor whose labels were never measured still has an animation:
            // its first clip plays as the idle instead of leaving it in rest.
            if labels.idle.is_none() {
                labels.idle = Some(0);
            }
            // A monster's idle and walk come from its own animation tables, the
            // data the original's idle and wander states play; they replace any
            // stored visual guess (`docs/notes/monster-animation.md`).
            let mut sections = None;
            let mut records = Vec::new();
            if let Some(table) = assets.monster_anims(&object.name) {
                labels.idle = table.idle_clip().or(labels.idle);
                labels.walk = table.walk_clip().or(labels.walk);
                records = (0..table.anims.len())
                    .map(|index| Some((table.clips(index)?, table.anims[index])))
                    .collect();
                sections = Some(SectionPlan {
                    ranges: table.section_ranges(slots),
                    idle: table.idle_clips(),
                    walk: table.walk_clips(),
                    idle_anim: table.idle_record(),
                    walk_anim: table.walk_record(),
                    idle_rotation: table.idle_rotation(0),
                    by_state: Vec::new(),
                });
            } else if object.class == RenderClass::Raziel {
                sections = SectionPlan::raziel(slots);
            }
            let actor = ActorAnimation::new(
                id,
                object.name.clone(),
                file_name.to_string(),
                animation,
                labels,
            )
            .with_records(records);
            resolved.push(match sections {
                Some(plan) => actor.with_sections(plan),
                None => actor,
            });
        }
        Ok(Self {
            resolved,
            unresolved,
        })
    }

    /// Drop every actor but this one.
    pub fn keep_only(&mut self, id: Option<LiveId>) {
        self.resolved.retain(|actor| Some(actor.id) == id);
        self.unresolved.clear();
    }

    /// Take out the animation of an actor that goes to another unit, as it plays.
    pub fn take(&mut self, id: LiveId) -> Option<ActorAnimation> {
        let index = self.resolved.iter().position(|actor| actor.id == id)?;
        Some(self.resolved.swap_remove(index))
    }

    /// Go on with it here, where the actor has another id.
    pub fn put(&mut self, id: LiveId, actor: ActorAnimation) {
        self.resolved.push(ActorAnimation { id, ..actor });
    }

    /// Move the player's animation, as it plays, to the set of another unit,
    /// where he has another id.
    pub fn move_player(&mut self, from: Option<LiveId>, to: &mut Self, id: Option<LiveId>) {
        if let Some((from, id)) = from.zip(id)
            && let Some(actor) = self.take(from)
        {
            to.put(id, actor);
        }
    }

    /// Go on with the actors of `before` that are still in this set, so their
    /// clips do not start again.
    pub fn take_playing(&mut self, before: Self) {
        for actor in before.resolved {
            if let Some(slot) = self.resolved.iter_mut().find(|slot| slot.id == actor.id) {
                *slot = actor;
            }
        }
    }

    pub fn resolved(&self) -> &[ActorAnimation] {
        &self.resolved
    }

    /// The resolved actor for `id`, for cutscene animation overrides.
    pub fn actor_mut(&mut self, id: LiveId) -> Option<&mut ActorAnimation> {
        self.resolved.iter_mut().find(|actor| actor.id == id)
    }

    pub fn unresolved(&self) -> &[UnresolvedActor] {
        &self.unresolved
    }

    pub fn is_empty(&self) -> bool {
        self.resolved.is_empty() && self.unresolved.is_empty()
    }

    /// One bounded summary line plus one line per distinct unresolved name and
    /// one per distinct resolved name. Duplicate instances of the same name do
    /// not repeat a line; the summary counts instances.
    pub fn diagnostic_lines(&self) -> Vec<String> {
        let labelled = self
            .resolved
            .iter()
            .filter(|actor| actor.labels.labelled() > 0)
            .count();
        let total = self.resolved.len() + self.unresolved.len();
        let mut lines = vec![format!(
            "actors resolved={} unresolved={} labelled={} rest={}",
            self.resolved.len(),
            self.unresolved.len(),
            labelled,
            total.saturating_sub(labelled),
        )];
        let mut seen = BTreeSet::new();
        for actor in &self.resolved {
            if seen.insert(actor.name.as_str()) {
                lines.push(actor.label_line());
            }
        }
        seen.clear();
        for actor in &self.unresolved {
            if seen.insert(actor.name.as_str()) {
                lines.push(format!(
                    "actor name={} sra=unresolved rest=1",
                    actor.name
                ));
            }
        }
        lines
    }

    /// Pass every monster's state on to the actor that draws it.
    pub fn follow_monsters<'a>(&mut self, monsters: impl Iterator<Item = (&'a LiveId, &'a MonsterBrain)>) {
        let monsters: BTreeMap<_, _> = monsters.collect();
        for actor in &mut self.resolved {
            if let Some(brain) = monsters.get(&actor.id) {
                actor.follow(brain);
            }
        }
    }

    /// Force `clip` on every resolved actor whose placed name matches `name`
    /// (case-insensitive). Returns true when at least one actor matched.
    pub fn force_clip_by_name(&mut self, name: &str, tick: u64, clip: Option<StateClip>) -> bool {
        let mut matched = false;
        for actor in &mut self.resolved {
            if actor.name().eq_ignore_ascii_case(name) {
                matched = true;
                actor.force_clip(tick, clip);
            }
        }
        matched
    }

    /// Pass on the clips that the scripts gave to the objects. `lend` finds the
    /// clips of a host for the body of another object, by their names.
    pub fn follow_cast(&mut self, cast: &Cast, mut lend: impl FnMut(&str, &str) -> Option<Arc<SraAnimation>>) {
        for actor in &mut self.resolved {
            let playing = cast.part(actor.id).and_then(|part| part.playing.clone());
            actor.given = playing.and_then(|playing| match &playing.clip.host {
                Some(host) => lend(host, &actor.name).map(|host| (playing, Some(host))),
                None => Some((playing, None)),
            });
        }
    }

    /// Pass the doors' and switches' clips on to the actors that draw them.
    pub fn follow_switches(&mut self, switches: &BTreeMap<LiveId, Switch>) {
        for actor in &mut self.resolved {
            actor.held = switches.get(&actor.id).map(|switch| {
                let (clip, time) = switch.shown();
                (clip, time.max(0) as u64)
            });
        }
    }

    /// Show what is stuck in a wall in its own clip, held at its end, and what
    /// he used, so many ticks ago, in the one that it plays then. After
    /// [`Self::follow_switches`].
    pub fn follow_fixtures(&mut self, fixtures: &BTreeMap<LiveId, Arc<Fixture>>, used: &BTreeMap<LiveId, u32>) {
        for actor in &mut self.resolved {
            let Some(fixture) = fixtures.get(&actor.id) else { continue };
            let plays = used.get(&actor.id).and_then(|ticks| Some((fixture.used.filter(|_| !fixture.repeats)?, u64::from(*ticks) * 50)));
            if let Some((clip, time)) = plays.or(fixture.rest.map(|rest| (rest, u64::from(u32::MAX)))) {
                actor.held = Some((usize::from(clip), time));
            }
        }
    }

    /// Let the player play another object's clips.
    pub fn lend_player(&mut self, player: Option<LiveId>, animation: Option<Arc<SraAnimation>>) {
        if let Some(actor) = self.resolved.iter_mut().find(|actor| Some(actor.id) == player) {
            actor.lend(animation);
        }
    }

    /// Pass the clip of the player's state on to the actor that draws him.
    pub fn follow_player(&mut self, player: Option<LiveId>, tick: u64, clip: Option<StateClip>, footing: Footing) {
        let mut actor = self.resolved.iter_mut().find(|actor| Some(actor.id) == player);
        if let Some(actor) = &mut actor {
            actor.footing = Some(footing);
        }
        if let Some(actor) = actor.filter(|actor| actor.has_sections() && !actor.cutscene_held) {
            actor.force_clip(tick, clip);
        }
    }

    /// What the player holds, for the clips of the motion map.
    pub fn arm_player(&mut self, player: Option<LiveId>, armed: Option<&Arc<Armed>>) {
        if let Some(actor) = self.resolved.iter_mut().find(|actor| Some(actor.id) == player) {
            actor.armed = armed.cloned();
        }
    }

    /// Observe each resolved actor and return the poses the scene should apply.
    ///
    /// The player turns on its own yaw and a monster on its facing; every other
    /// actor keeps yaw zero.
    pub fn poses(
        &mut self,
        live: &LiveArena,
        tick: u64,
        fps: u32,
        policy: PlaybackLoop,
        player: Option<LiveId>,
        player_yaw: Option<f32>,
    ) -> Vec<ActorPose> {
        let mut poses = Vec::new();
        for actor in &mut self.resolved {
            let Ok(object) = live.get(actor.id) else {
                continue;
            };
            actor.observe(tick, object.position);
            let animation = actor.poses(tick, fps, policy);
            let is_player = Some(actor.id) == player;
            let yaw = if is_player {
                player_yaw.unwrap_or(0.0)
            } else {
                actor.facing.unwrap_or(0.0)
            };
            if animation.is_some() || actor.facing.is_some() || (is_player && player_yaw.is_some()) {
                poses.push(ActorPose {
                    actor: actor.id,
                    yaw_binary: yaw,
                    animation,
                    events: std::mem::take(&mut actor.fired),
                    position: None,
                    rotation: None,
                });
            }
        }
        poses
    }

    /// Every resolved actor plays one inspected clip, looped from the global
    /// tick. Each actor clamps the request to its own file, so a shorter file
    /// never errors while a longer one still shows the requested clip.
    pub fn inspect_poses(
        &self,
        live: &LiveArena,
        tick: u64,
        fps: u32,
        clip: usize,
        player: Option<LiveId>,
        player_yaw: Option<f32>,
    ) -> Vec<ActorPose> {
        let mut poses = Vec::new();
        for actor in &self.resolved {
            if live.get(actor.id).is_err() {
                continue;
            }
            let Some(clip) = actor.inspect_clip(clip) else {
                continue;
            };
            let animation = actor
                .animation
                .poses_for_clip_tick(
                    clip,
                    tick,
                    units_per_second_for_fps(fps),
                    PlaybackLoop::Loop,
                )
                .ok();
            let is_player = Some(actor.id) == player;
            poses.push(ActorPose {
                actor: actor.id,
                yaw_binary: if is_player {
                    player_yaw.unwrap_or(0.0)
                } else {
                    0.0
                },
                animation,
                events: Vec::new(),
                position: None,
                rotation: None,
            });
        }
        poses
    }

    /// Distinct `.SRA` files with their clip counts, in file-name order.
    pub fn files(&self) -> Vec<(String, usize)> {
        let mut files = BTreeMap::new();
        for actor in &self.resolved {
            files
                .entry(actor.sra_file.clone())
                .or_insert(actor.clip_count());
        }
        files.into_iter().collect()
    }

    /// The descriptor of `clip` in one distinct file.
    pub fn file_clip_info(&self, file: &str, clip: usize) -> Option<SraClipInfo> {
        self.resolved
            .iter()
            .find(|actor| actor.sra_file == file)
            .and_then(|actor| actor.clip_info(clip))
    }

    /// The one-time `--clip-inspect` startup lines.
    ///
    /// The first line names the inspected clip and, from the first resolved
    /// file, its frame count, divisor and duration. One line per distinct file
    /// then makes every file's clip count visible.
    pub fn inspect_lines(&self, clip: usize) -> Vec<String> {
        let files = self.files();
        let mut per_file = Vec::new();
        let mut summary = None;
        for (file, count) in &files {
            let index = clip.min(count.saturating_sub(1));
            let info = self
                .resolved
                .iter()
                .find(|actor| &actor.sra_file == file)
                .and_then(|actor| actor.clip_info(index));
            let (frames, divisor, duration) = info.map_or((0, 0, 0.0), |info| {
                (
                    info.frame_count,
                    info.divisor,
                    duration_seconds(info.frame_count, info.divisor),
                )
            });
            summary.get_or_insert((frames, divisor, duration));
            per_file.push(format!(
                "clip-inspect sra={file} clips={count} clip={index} frames={frames} divisor={divisor} dur={duration:.3}"
            ));
        }
        let (frames, divisor, duration) = summary.unwrap_or((0, 0, 0.0));
        let mut lines = vec![format!(
            "clip-inspect clip={clip} frames={frames} divisor={divisor} dur={duration:.3} actors={}",
            self.resolved.len()
        )];
        lines.extend(per_file);
        lines
    }
}

fn duration_seconds(frames: usize, divisor: i16) -> f64 {
    frames as f64 * f64::from(divisor) / crate::sra::ANIMATION_UNITS_PER_SECOND as f64
}

/// A deliberately small JSON value, enough for the probe's store.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Json {
    Null,
    Bool(bool),
    /// Raw numeric token: the store carries floating-point evidence fields
    /// (`agreement`), so the parser keeps the token and only a label field asks
    /// whether it is a non-negative integer.
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

/// Recursive-descent parser for the label store. No dependency is added for a
/// file this small, and the parser is strict: malformed JSON is a loud error.
struct JsonParser<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(text: &'a str) -> Result<Json, String> {
        let mut parser = Self {
            bytes: text.as_bytes(),
            position: 0,
        };
        let value = parser.value()?;
        parser.skip_whitespace();
        if parser.position != parser.bytes.len() {
            return Err(format!(
                "trailing data at byte {}",
                parser.position
            ));
        }
        Ok(value)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.position += 1;
        Some(byte)
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.position += 1;
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.skip_whitespace();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string().map(Json::String),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'n') => self.literal("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(byte) => Err(format!(
                "unexpected byte {byte:?} at {}",
                self.position
            )),
            None => Err("unexpected end of JSON".to_string()),
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.position..].starts_with(word.as_bytes()) {
            self.position += word.len();
            Ok(value)
        } else {
            Err(format!("expected '{word}' at {}", self.position))
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.bump();
        let mut entries = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.position += 1;
            return Ok(Json::Object(entries));
        }
        loop {
            self.skip_whitespace();
            let key = self.string()?;
            self.skip_whitespace();
            if self.bump() != Some(b':') {
                return Err(format!("expected ':' at {}", self.position));
            }
            entries.push((key, self.value()?));
            self.skip_whitespace();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => break,
                _ => return Err(format!("expected ',' or '}}' at {}", self.position)),
            }
        }
        Ok(Json::Object(entries))
    }

    fn array(&mut self) -> Result<Json, String> {
        self.bump();
        let mut values = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.position += 1;
            return Ok(Json::Array(values));
        }
        loop {
            values.push(self.value()?);
            self.skip_whitespace();
            match self.bump() {
                Some(b',') => continue,
                Some(b']') => break,
                _ => return Err(format!("expected ',' or ']' at {}", self.position)),
            }
        }
        Ok(Json::Array(values))
    }

    fn string(&mut self) -> Result<String, String> {
        if self.bump() != Some(b'"') {
            return Err(format!("expected a string at {}", self.position));
        }
        let mut out = Vec::new();
        loop {
            let start = self.position;
            while let Some(byte) = self.peek() {
                if byte == b'"' || byte == b'\\' {
                    break;
                }
                self.position += 1;
            }
            out.extend_from_slice(&self.bytes[start..self.position]);
            match self.bump() {
                Some(b'"') => break,
                Some(b'\\') => self.escape(&mut out)?,
                _ => return Err("unterminated string".to_string()),
            }
        }
        String::from_utf8(out).map_err(|_| "invalid UTF-8 in JSON string".to_string())
    }

    fn escape(&mut self, out: &mut Vec<u8>) -> Result<(), String> {
        let escaped = self
            .bump()
            .ok_or_else(|| "unterminated escape".to_string())?;
        let byte = match escaped {
            b'"' => b'"',
            b'\\' => b'\\',
            b'/' => b'/',
            b'b' => 0x08,
            b'f' => 0x0c,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'u' => {
                let code = self.hex4()?;
                let character = char::from_u32(code)
                    .ok_or_else(|| format!("invalid unicode escape {code:04x}"))?;
                let mut buffer = [0u8; 4];
                out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
                return Ok(());
            }
            other => return Err(format!("invalid escape '\\{}'", other as char)),
        };
        out.push(byte);
        Ok(())
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..4 {
            let byte = self
                .bump()
                .ok_or_else(|| "short unicode escape".to_string())?;
            let digit = (byte as char)
                .to_digit(16)
                .ok_or_else(|| format!("invalid hex digit '{}'", byte as char))?;
            value = value * 16 + digit;
        }
        Ok(value)
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.position;
        while matches!(
            self.peek(),
            Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        ) {
            self.position += 1;
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.position])
            .map_err(|_| "invalid number bytes".to_string())?;
        Ok(Json::Number(raw.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ActorAnimation, ActorAnimations, LabelStore, SraDirectory, UnresolvedActor,
    };
    use crate::engine::live::LiveId;
    use crate::sra::{
        ClipLabels, MotionState, SraAnimation, synthetic_animation_container,
        synthetic_multi_clip_container,
    };

    fn animation(frames: u16, values: &[f32]) -> crate::sra::SraAnimation {
        let container = synthetic_animation_container(&[0x001], frames, 100, values);
        crate::sra::SraAnimation::load(container, 1).expect("one synthetic table")
    }

    #[test]
    fn sra_resolution_is_case_insensitive_and_reports_a_miss() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("SLUAGH.SRA"), b"x").expect("write");
        std::fs::write(dir.path().join("Raziel.sra"), b"x").expect("write");
        std::fs::write(dir.path().join("ignore.txt"), b"x").expect("write");

        let index = SraDirectory::load(dir.path()).expect("index must load");
        assert_eq!(index.len(), 2);
        assert_eq!(
            index.resolve("sluagh").map(|(name, _)| name),
            Some("SLUAGH.SRA")
        );
        assert_eq!(
            index.resolve("raziel").map(|(name, _)| name),
            Some("Raziel.sra")
        );
        assert_eq!(
            index.resolve("SLUAGH").map(|(name, _)| name),
            Some("SLUAGH.SRA")
        );
        assert!(index.resolve("missing").is_none(), "a miss is None");
    }

    #[test]
    fn a_partial_store_entry_leaves_missing_states_at_rest() {
        let text = r#"{
            "entries": {
                "SLUAGH.SRA": {
                    "idle": "8",
                    "walk": "1",
                    "jump_up": "unknown",
                    "fall": null
                }
            }
        }"#;
        let store = LabelStore::parse(text).expect("store must parse");
        let labels = store.for_sra("sluagh.sra");
        assert_eq!(labels.idle, Some(8));
        assert_eq!(labels.walk, Some(1));
        assert_eq!(labels.jump_up, None);
        assert_eq!(labels.fall, None);
        assert_eq!(labels.land, None, "a missing field is rest");
        assert_eq!(labels.labelled(), 2);
    }

    #[test]
    fn an_actor_with_no_store_entry_is_rest_and_is_reported() {
        let animation = animation(2, &[0.0]);
        let id = LiveId {
            index: 0,
            generation: 0,
        };
        let actor = ActorAnimation::new(
            id,
            "sluagh".to_string(),
            "SLUAGH.SRA".to_string(),
            animation,
            ClipLabels::NONE,
        );
        let set = ActorAnimations {
            resolved: vec![actor],
            unresolved: vec![UnresolvedActor {
                id: LiveId {
                    index: 1,
                    generation: 0,
                },
                name: "unbound".to_string(),
            }],
        };
        assert_eq!(
            set.resolved()[0].current_clip(),
            None,
            "no label means no clip even though the file resolved"
        );
        let lines = set.diagnostic_lines();
        assert_eq!(lines[0], "actors resolved=1 unresolved=1 labelled=0 rest=2");
        assert!(
            lines
                .iter()
                .any(|line| line.contains("actor name=sluagh") && line.contains("sra=SLUAGH.SRA"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line == "actor name=unbound sra=unresolved rest=1")
        );
    }

    #[test]
    fn two_actors_with_different_maps_do_not_share_state() {
        let idle_only = ClipLabels {
            idle: Some(0),
            ..ClipLabels::NONE
        };
        let walk_only = ClipLabels {
            walk: Some(0),
            ..ClipLabels::NONE
        };
        let mut first = ActorAnimation::new(
            LiveId {
                index: 0,
                generation: 0,
            },
            "first".to_string(),
            "FIRST.SRA".to_string(),
            animation(1, &[0.0]),
            idle_only,
        );
        let mut second = ActorAnimation::new(
            LiveId {
                index: 1,
                generation: 0,
            },
            "second".to_string(),
            "SECOND.SRA".to_string(),
            animation(1, &[0.0]),
            walk_only,
        );

        assert_eq!(first.observe(0, [0, 0, 0]), Some(0));
        assert_eq!(second.observe(0, [0, 0, 0]), None, "no idle label is rest");

        assert_eq!(first.observe(1, [4, 0, 0]), None, "no walk label is rest");
        assert_eq!(
            second.observe(1, [4, 0, 0]),
            Some(0),
            "the walk label starts its own clip"
        );
        assert_eq!(
            first.observe(2, [4, 0, 0]),
            Some(0),
            "one step later the actor has stopped, so its idle clip is back"
        );
        assert_eq!(
            second.observe(2, [8, 0, 0]),
            Some(0),
            "the other actor keeps its own walk clip"
        );
        assert_eq!(second.observe(3, [12, 0, 3]), Some(0), "up a slope it still walks");
    }

    #[test]
    fn a_player_who_walks_on_uneven_ground_does_not_jump() {
        let labels = ClipLabels { idle: Some(0), walk: Some(1), jump_up: Some(2), fall: Some(3), land: Some(4) };
        let id = LiveId { index: 0, generation: 0 };
        let actor = ActorAnimation::new(id, "raziel".to_string(), "RAZIEL.SRA".to_string(), multi_clip_animation(&[(2, 100); 5]), labels);
        let mut actors = super::ActorAnimations { resolved: vec![actor], unresolved: Vec::new() };
        let mut clip_at = |tick, position, grounded, moving| {
            actors.follow_player(Some(id), tick, None, super::Footing { grounded, moving });
            actors.resolved[0].observe(tick, position)
        };
        clip_at(0, [0; 3], true, false);
        for (tick, height) in [(1, 9), (2, 40), (3, 12), (4, 12)] {
            assert_eq!(clip_at(tick, [4 * tick as i32, 0, height], true, true), Some(1), "tick {tick}");
        }
        assert_eq!(clip_at(5, [16, 0, 12], true, true), Some(1), "against a wall");
        assert_eq!(clip_at(6, [16, 0, 0], false, true), Some(3), "off a ledge");
    }

    #[test]
    fn a_label_past_a_short_animation_is_rest_not_an_arbitrary_clip() {
        let labels = ClipLabels {
            idle: Some(5),
            walk: Some(0),
            ..ClipLabels::NONE
        };
        let actor = ActorAnimation::new(
            LiveId {
                index: 0,
                generation: 0,
            },
            "short".to_string(),
            "SHORT.SRA".to_string(),
            animation(1, &[0.0]),
            labels,
        );
        assert_eq!(actor.clip_count(), 1);
        assert_eq!(actor.labels().idle, None, "the stale index is dropped");
        assert_eq!(actor.labels().walk, Some(0));
        assert_eq!(actor.current_clip(), None);
    }

    #[test]
    fn malformed_json_is_a_loud_error() {
        assert!(LabelStore::parse("{").is_err());
        assert!(LabelStore::parse("[]").is_err());
        assert!(LabelStore::parse(r#"{"entries": []}"#).is_ok());
    }

    #[test]
    fn a_malformed_store_reports_the_failing_path() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("clip-labels.json");
        std::fs::write(&path, "{").expect("write a malformed store");

        let error = LabelStore::load(&path).expect_err("a malformed store must fail");
        assert!(error.contains("cannot parse labels store"));
        assert!(
            error.contains(&path.display().to_string()),
            "the error must name the resolved path: {error}"
        );
    }

    #[test]
    fn the_versioned_store_parses_to_the_measured_labels() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("clip-labels.json");
        let bytes = std::fs::read(&path).expect("the committed store must be readable");
        assert_ne!(
            bytes.first().copied(),
            Some(0xEF),
            "the committed store must be UTF-8 without a BOM"
        );

        let store = LabelStore::load(&path).expect("the committed store must parse");
        // The store grows every time a type is measured, so this asserts a lower
        // bound rather than an exact count: adding a measurement must never
        // break the suite, while losing a confirmed entry still must.
        assert!(
            store.len() >= 3,
            "the committed store must keep every confirmed entry, got {}",
            store.len()
        );

        let raziel = store.for_sra("RAZIEL.SRA");
        assert_eq!(
            (
                raziel.idle,
                raziel.walk,
                raziel.jump_up,
                raziel.fall,
                raziel.land
            ),
            (Some(0), Some(2), Some(35), Some(36), Some(37)),
            "the confirmed Raziel capture must survive version control"
        );

        let sluagh = store.for_sra("SLUAGH.SRA");
        assert_eq!((sluagh.idle, sluagh.walk), (Some(8), Some(1)));
        assert_eq!(sluagh.jump_up, None, "unmeasured states stay at rest");

        let hunter = store.for_sra("HUNTER.SRA");
        assert_eq!((hunter.idle, hunter.walk), (Some(9), Some(14)), "animation-list indices");
        assert_eq!(
            (hunter.jump_up, hunter.fall, hunter.land),
            (None, None, None),
            "the visual pass covered locomotion only"
        );
    }

    #[test]
    fn label_stores_merge_per_field_with_the_newer_updated_winning() {
        let repo = LabelStore::parse(
            r#"{
                "entries": {
                    "RAZIEL.SRA": {
                        "idle": "55", "walk": "2",
                        "updated": "2026-11-15T16:50:24Z"
                    },
                    "SLUAGH.SRA": {
                        "idle": "8", "walk": "1",
                        "updated": "2026-11-22T03:24:01Z"
                    }
                }
            }"#,
        )
        .expect("the repository store parses");
        let home = LabelStore::parse(
            r#"{
                "entries": {
                    "RAZIEL.SRA": {
                        "idle": "60", "updated": "2026-11-22T20:20:38Z"
                    },
                    "SLUAGH.SRA": {
                        "walk": "9", "updated": "2026-11-01T00:00:00Z"
                    },
                    "HUMAN.SRA": {
                        "idle": "17", "updated": "2026-11-22T05:21:23Z"
                    }
                }
            }"#,
        )
        .expect("the home store parses");

        let merged = LabelStore::merge(repo, home);
        let raziel = merged.for_sra("raziel.sra");
        assert_eq!(
            raziel.idle,
            Some(60),
            "the newer home field must reach the renderer"
        );
        assert_eq!(
            raziel.walk,
            Some(2),
            "a state missing from the newer entry keeps the older measured value"
        );

        let sluagh = merged.for_sra("SLUAGH.SRA");
        assert_eq!(sluagh.idle, Some(8), "the newer repository idle is kept");
        assert_eq!(
            sluagh.walk,
            Some(1),
            "an older home field must not override the repository copy"
        );

        assert_eq!(
            merged.for_sra("HUMAN.SRA").idle,
            Some(17),
            "a home-only file is admitted by the merge"
        );
    }

    #[test]
    fn a_visual_assignment_writes_method_and_assigned_at_without_run_metadata() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("clip-labels.json");
        std::fs::write(
            &path,
            r#"{"version":1,"conflicts":[],"entries":{"HUNTER.SRA":{"slots":24}}}"#,
        )
        .expect("write a base store");

        LabelStore::save_visual(
            &path,
            &[
                ("HUNTER.SRA".to_string(), MotionState::Idle, 2),
                ("HUNTER.SRA".to_string(), MotionState::Moving, 7),
            ],
            "2026-11-22T12:00:00Z",
        )
        .expect("the visual save must succeed");

        let text = std::fs::read_to_string(&path).expect("read the store");
        let store = LabelStore::parse(&text).expect("the written store must parse");
        let labels = store.for_sra("hunter.sra");
        assert_eq!((labels.idle, labels.walk), (Some(2), Some(7)));
        assert_eq!((labels.jump_up, labels.fall, labels.land), (None, None, None));
        assert!(text.contains("\"field_method\""), "the method is per field");
        assert!(text.contains("\"visual\""), "the method name is visual");
        assert!(text.contains("\"field_assigned_at\""));
        assert!(text.contains("2026-11-22T12:00:00Z"));
        assert_eq!(
            text.matches("\"runs\"").count(),
            0,
            "visual evidence must not fabricate run counts"
        );
        assert_eq!(
            text.matches("\"samples\"").count(),
            0,
            "visual evidence must not fabricate sample counts"
        );
        assert_eq!(
            text.matches("\"slots\"").count(),
            1,
            "unrelated entry metadata is preserved"
        );
    }

    fn store_with(file: &str, clip: usize, method: &str, stamp: &str) -> LabelStore {
        LabelStore::parse(&format!(
            r#"{{"entries":{{"{file}":{{"idle":"{clip}","field_method":{{"idle":"{method}"}},"updated":"{stamp}"}}}}}}"#
        ))
        .expect("the synthetic store parses")
    }

    #[test]
    fn precedence_is_motion_then_visual_then_capture() {
        let motion = store_with("HUNTER.SRA", 1, "motion", "2026-11-01T00:00:00Z");
        let visual = store_with("HUNTER.SRA", 2, "visual", "2026-11-02T00:00:00Z");
        let capture = store_with("HUNTER.SRA", 3, "capture", "2026-11-03T00:00:00Z");

        let visual_over_motion = LabelStore::merge(motion, visual.clone());
        assert_eq!(
            visual_over_motion.for_sra("HUNTER.SRA").idle,
            Some(2),
            "visual evidence may replace a motion label"
        );
        let capture_over_visual = LabelStore::merge(visual.clone(), capture.clone());
        assert_eq!(
            capture_over_visual.for_sra("HUNTER.SRA").idle,
            Some(3),
            "capture evidence outranks visual"
        );
        let visual_over_capture = LabelStore::merge(capture, visual);
        assert_eq!(
            visual_over_capture.for_sra("HUNTER.SRA").idle,
            Some(3),
            "visual evidence never replaces capture"
        );
        let motion_over_visual = LabelStore::merge(
            store_with("HUNTER.SRA", 2, "visual", "2026-11-02T00:00:00Z"),
            store_with("HUNTER.SRA", 1, "motion", "2026-11-09T00:00:00Z"),
        );
        assert_eq!(
            motion_over_visual.for_sra("HUNTER.SRA").idle,
            Some(2),
            "motion evidence never replaces visual, even when newer"
        );
    }

    #[test]
    fn a_visual_entry_without_run_metadata_is_tolerated() {
        let store = LabelStore::parse(
            r#"{
                "entries": {
                    "HUNTER.SRA": {
                        "idle": "2", "walk": "7",
                        "field_method": {"idle": "visual", "walk": "visual"},
                        "field_assigned_at": {
                            "idle": "2026-11-22T12:00:00Z",
                            "walk": "2026-11-22T12:00:00Z"
                        },
                        "assigned_at": "2026-11-22T12:00:00Z",
                        "evidence": "visual",
                        "updated": "2026-11-22T12:00:00Z"
                    }
                }
            }"#,
        )
        .expect("a visual-only entry parses without runs or samples");
        let labels = store.for_sra("HUNTER.SRA");
        assert_eq!((labels.idle, labels.walk), (Some(2), Some(7)));
        assert_eq!(labels.labelled(), 2);
    }

    fn multi_clip_animation(clips: &[(u16, i16)]) -> SraAnimation {
        let container = synthetic_multi_clip_container(&[0x001], clips);
        SraAnimation::load(container, 1).expect("one synthetic table per clip")
    }

    #[test]
    fn clip_inspect_selects_clip_n_for_every_actor_and_clamps_shorter_files() {
        let long = multi_clip_animation(&[(1, 100), (2, 100), (3, 100)]);
        let short = multi_clip_animation(&[(1, 100), (2, 100)]);
        let actors = ActorAnimations {
            resolved: vec![
                ActorAnimation::new(
                    LiveId { index: 0, generation: 0 },
                    "hunter".to_string(),
                    "HUNTER.SRA".to_string(),
                    long,
                    ClipLabels::NONE,
                ),
                ActorAnimation::new(
                    LiveId { index: 1, generation: 0 },
                    "sluagh".to_string(),
                    "SLUAGH.SRA".to_string(),
                    short,
                    ClipLabels::NONE,
                ),
            ],
            unresolved: Vec::new(),
        };
        assert_eq!(actors.resolved()[0].inspect_clip(2), Some(2));
        assert_eq!(
            actors.resolved()[1].inspect_clip(2),
            Some(1),
            "a shorter file clamps to its own last clip"
        );
        assert_eq!(actors.resolved()[0].inspect_clip(9), Some(2));
        let lines = actors.inspect_lines(2);
        assert!(
            lines[0].starts_with("clip-inspect clip=2 frames=3 divisor=100"),
            "the startup line names the requested clip: {lines:?}"
        );
        assert!(lines.iter().any(|line| {
            line.contains("sra=HUNTER.SRA") && line.contains("clips=3")
        }));
        assert!(lines.iter().any(|line| {
            line.contains("sra=SLUAGH.SRA") && line.contains("clips=2")
        }));
    }

    #[test]
    fn a_section_plan_picks_the_clips_of_the_state_being_played() {
        let plan = super::SectionPlan {
            ranges: vec![0..=7, 8..=23],
            idle: Some([10, 8, 10]),
            walk: Some([0, 0, 0]),
            idle_anim: None,
            walk_anim: None,
            idle_rotation: Vec::new(),
            by_state: Vec::new(),
        };
        assert_eq!(plan.clips_for(10), Some([10, 8, 10]));
        assert_eq!(plan.clips_for(0), Some([0, 0, 0]));
        assert_eq!(plan.clips_for(5), None, "an unmapped clip plays on every bone");
    }

    #[test]
    fn slerp_pose_keeps_the_endpoints_and_halves_a_quarter_turn() {
        let identity: crate::pose::SlotPose =
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0];
        let mut quarter = identity;
        quarter[..9].copy_from_slice(&[0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        quarter[10] = 8.0;
        let close = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        assert!(close(&super::slerp_pose(&identity, &quarter, 0.0), &identity));
        assert!(close(&super::slerp_pose(&identity, &quarter, 1.0), &quarter));
        let half = super::slerp_pose(&identity, &quarter, 0.5);
        let c = std::f32::consts::FRAC_1_SQRT_2;
        assert!(close(&half[..9], &[c, -c, 0.0, c, c, 0.0, 0.0, 0.0, 1.0]), "{half:?}");
        assert!((half[10] - 4.0).abs() < 1e-6, "translation is linear");
        let mut large = quarter;
        large[..3].iter_mut().for_each(|value| *value *= 3.0);
        let half = super::slerp_pose(&identity, &large, 0.5);
        assert!(close(&half[..9], &[2.0 * c, -2.0 * c, 0.0, c, c, 0.0, 0.0, 0.0, 1.0]), "and so is the scale: {half:?}");
    }

    #[test]
    fn a_section_plan_returns_the_record_of_the_state_being_played() {
        let walk = crate::monster_anim::MonsterAnim {
            speed: 0x1388,
            interp_frames: 4,
            start_frame: 0,
            alpha: 0,
            out_interp: 0,
            out_alpha: 0,
            clips: [0, -1, -1],
        };
        let plan = super::SectionPlan {
            ranges: vec![0..=34],
            idle: Some([8, 8, 8]),
            walk: Some([0, 0, 0]),
            idle_anim: None,
            walk_anim: Some(walk),
            idle_rotation: Vec::new(),
            by_state: Vec::new(),
        };
        assert_eq!(plan.record_for(0), Some(walk));
        assert_eq!(plan.record_for(8), None, "idle has no record here");
    }

    #[test]
    fn the_crt_rand_step_matches_the_c_runtime_sequence() {
        let mut seed = 1;
        let values: Vec<u32> = (0..3).map(|_| super::crt_rand(&mut seed)).collect();
        assert_eq!(values, [41, 18467, 6334]);
    }

    #[test]
    fn a_weighted_pick_subtracts_each_weight_from_the_roll() {
        let weights = [50, 10, 20, 20];
        assert_eq!(super::pick_weighted(&weights, 49), 0);
        assert_eq!(super::pick_weighted(&weights, 50), 1);
        assert_eq!(super::pick_weighted(&weights, 199), 3, "the roll is taken modulo 100");
        assert_eq!(super::pick_weighted(&[30, 30], 99), 1, "a short sum keeps the last idle");
    }

    #[test]
    fn the_idle_state_draws_a_new_weighted_idle_each_time_one_ends() {
        let record = crate::monster_anim::MonsterAnim {
            speed: 0x1000,
            interp_frames: 0,
            start_frame: 0,
            alpha: 0,
            out_interp: 0,
            out_alpha: 0,
            clips: [1, -1, -1],
        };
        let mut actor = ActorAnimation::new(
            LiveId { index: 7, generation: 0 },
            "skinner".to_string(),
            "SKINNER.SRA".to_string(),
            multi_clip_animation(&[(1, 100), (2, 100), (2, 100)]),
            ClipLabels { idle: Some(1), ..ClipLabels::NONE },
        )
        .with_sections(super::SectionPlan {
            ranges: vec![0..=0],
            idle: Some([1, 1, 1]),
            walk: None,
            idle_anim: Some(record),
            walk_anim: None,
            idle_rotation: vec![([1, 1, 1], record, 50), ([2, 2, 2], record, 50)],
            by_state: Vec::new(),
        });
        let mut seed = 7;
        let mut expected = Vec::new();
        let mut seen = Vec::new();
        for tick in 0..12 {
            actor.observe(tick, [0, 0, 0]);
            actor.poses(tick, crate::sra::ANIMATION_FPS, crate::sra::PlaybackLoop::Loop).expect("a pose");
            // 2 keys x 100 units at 50 units per tick: each idle lasts 4 ticks.
            if tick % 4 == 0 {
                expected.push((super::pick_weighted(&[50, 50], super::crt_rand(&mut seed)), tick));
            }
            seen.push(actor.rotation.expect("the idle state rotates"));
        }
        let starts: Vec<(usize, u64)> = seen.into_iter().fold(Vec::new(), |mut acc, entry| {
            if acc.last() != Some(&entry) {
                acc.push(entry);
            }
            acc
        });
        assert_eq!(starts, expected);
    }

    #[test]
    fn raziel_plays_the_confirmed_switches_on_his_three_sections() {
        use crate::sra::{MotionState, PlaybackLoop};
        assert!(super::SectionPlan::raziel(44).is_none(), "only Raziel's 66-bone skeleton");
        let plan = super::SectionPlan::raziel(66).expect("Raziel's plan");
        assert_eq!(plan.ranges, vec![0..=13, 14..=49, 50..=65]);
        let switch = |state| {
            plan.for_state(state).map(|(clips, record, mode)| (clips[0], record.interp_frames, mode))
        };
        assert_eq!(switch(MotionState::Idle), Some((0, 3, PlaybackLoop::Loop)));
        assert_eq!(switch(MotionState::Moving), Some((2, 11, PlaybackLoop::Loop)));
        assert_eq!(switch(MotionState::Ascending), Some((35, 0, PlaybackLoop::Once)));
        assert_eq!(switch(MotionState::Falling), Some((36, 4, PlaybackLoop::Once)));
        assert_eq!(
            switch(MotionState::Landing),
            Some((0, 10, PlaybackLoop::Loop)),
            "landing hands over to idle; there is no landing clip"
        );
    }

    #[test]
    fn a_forced_state_clip_overrides_the_map_and_hands_back() {
        let mut actor = ActorAnimation::new(
            LiveId { index: 0, generation: 0 },
            "raziel".to_string(),
            "RAZIEL.SRA".to_string(),
            multi_clip_animation(&[(2, 100); 60]),
            ClipLabels { idle: Some(0), walk: Some(2), jump_up: None, fall: None, land: None },
        );
        let plan = super::SectionPlan::raziel(66).expect("Raziel's plan");
        actor.sections = Some(super::SectionPlan { ranges: vec![0..=0], ..plan });
        let loop_ = crate::sra::PlaybackLoop::Loop;
        let fps = crate::sra::ANIMATION_FPS;
        actor.selector.observe(0, crate::sra::MotionState::Idle);
        actor.poses(0, fps, loop_);
        assert_eq!(actor.playing.map(|(clip, _)| clip), Some(0));

        let once = crate::sra::PlaybackLoop::Once;
        let state = |clip, interp_frames| super::StateClip { clip, interp_frames, first: 0, mode: once, leave_frames: 0, serial: 0, torso: false, sections: None, kept: false, clock: None, chest: None };
        actor.force_clip(3, Some(state(34, 2)));
        actor.poses(3, fps, loop_);
        assert!(actor.blend.is_some(), "the switch interpolates from the idle pose");
        actor.force_clip(9, Some(state(34, 2)));
        actor.poses(9, fps, loop_);
        assert_eq!(actor.playing, Some((34, 3)), "the same state clip keeps its start");

        actor.force_clip(9, Some(super::StateClip { serial: 1, ..state(34, 2) }));
        assert_eq!(actor.forced.map(|(_, start)| start), Some(9), "a repeat starts again");
        actor.force_clip(10, Some(state(99, 0)));
        assert_eq!(actor.forced, None, "a clip outside the file is ignored");
        actor.poses(10, fps, loop_);
        assert_eq!(actor.playing.map(|(clip, _)| clip), Some(0), "back on the map");
    }

    #[test]
    fn what_he_takes_in_his_hand_changes_his_chest_and_his_legs_go_on() {
        let mut actor = ActorAnimation::new(
            LiveId { index: 0, generation: 0 },
            "raziel".to_string(),
            "RAZIEL.SRA".to_string(),
            multi_clip_animation(&[(2, 100); 60]),
            ClipLabels { idle: Some(0), walk: Some(2), jump_up: None, fall: None, land: None },
        );
        let plan = super::SectionPlan::raziel(66).expect("Raziel's plan");
        actor.sections = Some(super::SectionPlan { ranges: vec![0..=0, 0..=0], ..plan });
        let (loop_, fps) = (crate::sra::PlaybackLoop::Loop, crate::sra::ANIMATION_FPS);
        actor.selector.observe(0, crate::sra::MotionState::Idle);
        actor.poses(0, fps, loop_);
        let legs = actor.playing;
        actor.armed = Some(std::sync::Arc::new([(0, [50, 0])].into()));
        actor.poses(20, fps, loop_);
        assert_eq!((actor.chest, actor.playing), (Some(50), legs));
        assert!(actor.chest_blend.is_some());
        actor.poses(26, fps, loop_);
        assert!(actor.chest_blend.is_none(), "3 frames");
        // The same with a clip of its own.
        let crouch = |sections| super::StateClip { clip: 4, interp_frames: 8, first: 0, mode: loop_, leave_frames: 0, serial: 0, torso: false, sections, kept: false, clock: None, chest: None };
        actor.force_clip(30, Some(crouch(None)));
        actor.force_clip(40, Some(crouch(Some([4, 17, 0]))));
        assert_eq!(actor.forced.map(|(clip, start)| (clip.sections, start)), Some((Some([4, 17, 0]), 30)));
        // A clip that his chest has for itself goes by its own clock.
        let own = |serial| Some(super::Chest { clip: 78, blend: 4, looping: false, serial });
        actor.force_clip(50, Some(super::StateClip { chest: own(1), ..crouch(None) }));
        actor.poses(50, fps, loop_);
        actor.force_clip(60, Some(super::StateClip { chest: own(2), ..crouch(None) }));
        actor.poses(60, fps, loop_);
        assert_eq!((actor.forced.map(|(_, start)| start), actor.apart.as_ref().map(|apart| apart.start)), (Some(30), Some(60)));
        actor.force_clip(70, Some(crouch(None)));
        actor.poses(70, fps, loop_);
        assert!(actor.apart.is_none() && actor.chest_blend.is_some(), "and then it goes back");
    }

    #[test]
    fn a_forced_clip_can_target_an_actor_by_placed_name() {
        let actor = |name: &str, index: u32| {
            ActorAnimation::new(
                LiveId { index, generation: 0 },
                name.to_string(),
                format!("{}.SRA", name.to_ascii_uppercase()),
                multi_clip_animation(&[(2, 100); 4]),
                ClipLabels::NONE,
            )
        };
        let mut actors = super::ActorAnimations {
            resolved: vec![actor("undhost", 0), actor("other", 1)],
            unresolved: Vec::new(),
        };
        let clip = super::StateClip {
            clip: 2,
            interp_frames: 0,
            first: 0,
            mode: crate::sra::PlaybackLoop::Once,
            leave_frames: 0,
            serial: 1,
            torso: false,
            sections: None,
            kept: false,
            clock: None,
            chest: None,
        };
        assert!(actors.force_clip_by_name("UNDHOST", 5, Some(clip)));
        assert_eq!(actors.resolved()[0].forced, Some((clip, 5)));
        assert_eq!(actors.resolved()[1].forced, None);
        assert!(!actors.force_clip_by_name("missing", 5, Some(clip)));
    }

    #[test]
    fn a_monster_shows_the_clip_of_its_state_and_hands_back() {
        let mut actor = ActorAnimation::new(
            LiveId { index: 0, generation: 0 },
            "morlock".to_string(),
            "MORLOCK.SRA".to_string(),
            multi_clip_animation(&[(2, 100); 9]),
            ClipLabels { idle: Some(8), walk: Some(0), jump_up: None, fall: None, land: None },
        )
        .with_records(vec![None, Some(([4; 3], super::MonsterAnim {
            speed: 0x1000, interp_frames: 2, start_frame: 0, alpha: 0, out_interp: 0, out_alpha: 0, clips: [4, -1, -1],
        }))]);
        let (fps, loop_) = (crate::sra::ANIMATION_FPS, crate::sra::PlaybackLoop::Loop);
        actor.selector.observe(0, crate::sra::MotionState::Idle);
        actor.poses(0, fps, loop_);
        let attack = |serial, ticks| Some(super::Shown { anim: 1, looping: false, serial, ticks });
        actor.acting = attack(1, 1);
        actor.poses(1, fps, loop_);
        let first = actor.playing;
        assert_eq!(first.map(|(clip, _)| clip), Some(4));
        assert!(actor.blend.is_some(), "it blends from the idle pose");
        // Time stands still for it: the same clip goes on.
        actor.poses(50, fps, loop_);
        assert_eq!(actor.playing, first);
        actor.acting = attack(2, 1);
        actor.poses(51, fps, loop_);
        assert_ne!(actor.playing, first, "the same attack again starts over");
        actor.acting = None;
        actor.poses(52, fps, loop_);
        assert_eq!(actor.playing.map(|(clip, _)| clip), Some(8));
    }

    #[test]
    fn a_monster_is_drawn_looking_where_it_walks() {
        for facing in [0, 0x400, 0x800, 0x123] {
            let turn = crate::pose::rotation_from_binary_angles(0.0, 0.0, facing as f32);
            // The model looks along -y.
            let drawn = [-turn[0][1], -turn[1][1]];
            let walked = crate::engine::perception::turned([0, -1, 0], facing).map(|part| part as f32 / 4096.0);
            assert!(drawn.iter().zip(walked).all(|(a, b)| (a - b).abs() < 1e-3), "{facing}: {drawn:?} {walked:?}");
        }
    }

    #[test]
    fn landing_into_idle_keeps_the_idle_loop_running() {
        let mut actor = ActorAnimation::new(
            LiveId { index: 0, generation: 0 },
            "raziel".to_string(),
            "RAZIEL.SRA".to_string(),
            multi_clip_animation(&[(2, 100); 60]),
            ClipLabels {
                idle: Some(0),
                walk: Some(2),
                jump_up: Some(35),
                fall: Some(36),
                land: Some(37),
            },
        );
        let plan = super::SectionPlan::raziel(66).expect("Raziel's plan");
        actor.sections = Some(super::SectionPlan { ranges: vec![0..=0], ..plan });
        // Fall, touch down (landing), then the landing window ends in idle.
        actor.selector.observe(0, crate::sra::MotionState::Falling);
        actor.poses(0, crate::sra::ANIMATION_FPS, crate::sra::PlaybackLoop::Loop);
        actor.selector.observe(5, crate::sra::MotionState::Landing);
        actor.poses(5, crate::sra::ANIMATION_FPS, crate::sra::PlaybackLoop::Loop);
        let landed = actor.playing;
        actor.selector.observe(12, crate::sra::MotionState::Idle);
        actor.poses(12, crate::sra::ANIMATION_FPS, crate::sra::PlaybackLoop::Loop);
        assert_eq!(landed.map(|(clip, _)| clip), Some(0));
        assert_eq!(actor.playing, landed, "idle continues the loop the landing started");
    }

    #[test]
    fn alpha_curves_shape_the_interpolation_weight() {
        assert_eq!(super::alpha_weight(0, 0x800), 0x800, "no curve is linear");
        assert_eq!(super::alpha_weight(1, 0x800), 0x280, "ease-in: 0x100 + 0x300 / 2");
        assert_eq!(super::alpha_weight(2, 0x555), 0xBFF, "ease-out rises fast");
        assert_eq!(super::alpha_weight(3, 0), 0x1000, "a one-point curve snaps");
        for alpha in 0..7 {
            assert_eq!(super::alpha_weight(alpha, 0x1000), 0x1000, "alpha {alpha} ends at 1");
        }
        assert_eq!(super::alpha_weight(9, 0x400), 0x400, "an unknown index is linear");
    }

    #[test]
    fn an_explicit_clip_override_keeps_its_clip_but_landing_still_goes_to_idle() {
        use crate::sra::{MotionState, PlaybackLoop, ANIMATION_FPS};
        let labels = ClipLabels {
            idle: Some(0),
            walk: Some(7),
            jump_up: Some(35),
            fall: Some(36),
            land: Some(37),
        };
        let plan = super::SectionPlan::raziel(66).expect("Raziel's plan");
        let mut actor = ActorAnimation::new(
            LiveId { index: 0, generation: 0 },
            "raziel".to_string(),
            "--sra".to_string(),
            multi_clip_animation(&[(2, 100); 60]),
            ClipLabels::NONE,
        )
        .with_selector(crate::sra::ClipSelector::from_labels(labels, 6))
        .with_sections(super::SectionPlan { ranges: vec![0..=0], ..plan });
        actor.observe_signals(0, true, true, 0);
        actor.poses(0, ANIMATION_FPS, PlaybackLoop::Loop);
        assert_eq!(actor.selector.state(), Some(MotionState::Moving));
        assert_eq!(actor.playing.map(|(clip, _)| clip), Some(7), "the override wins");
        actor.observe_signals(1, false, false, -5);
        actor.observe_signals(2, true, false, 0);
        actor.poses(2, ANIMATION_FPS, PlaybackLoop::Loop);
        assert_eq!(actor.selector.state(), Some(MotionState::Landing));
        assert_eq!(actor.playing.map(|(clip, _)| clip), Some(0), "landing plays idle");
    }
}
