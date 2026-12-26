//! T10 synthetic-archive acceptance tests.
//!
//! Builds a minimal `BIGFILE.DAT` in a temporary directory (one valid `.PCM`
//! room plus synthetic model containers) and runs the production
//! `headless_run` path. No game bytes are read or written.

use super::{
    HeadlessReport, PlayOptions, RunError, boot_world, headless_run, headless_warp_plan,
    swap_unit,
};
use crate::engine::clock::MAX_CATCH_UP;
use crate::engine::frame::FrameState;
use crate::engine::scene::SceneAssets;
use crate::engine::warp::WarpReason;
use crate::engine::world::World;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn suffix(name: &str) -> [u8; 4] {
    let bytes = name.as_bytes();
    let mut suffix = [0u8; 4];
    suffix.copy_from_slice(&bytes[bytes.len() - 4..]);
    suffix.make_ascii_uppercase();
    suffix
}

/// Minimal archive: count, index entries, then the payloads.
fn synthetic_archive(entries: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let table_len = 4 + entries.len() * 16;
    let mut bytes = (entries.len() as u32).to_le_bytes().to_vec();
    let mut offset = table_len;
    for (index, (suffix, payload)) in entries.iter().enumerate() {
        bytes.extend_from_slice(&(index as u32 + 1).to_le_bytes());
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(offset as u32).to_le_bytes());
        bytes.extend_from_slice(suffix);
        offset += payload.len();
    }
    for (_, payload) in entries {
        bytes.extend_from_slice(payload);
    }
    bytes
}

/// Rename the shared synthetic object container in place.
fn named_model(name: &str) -> Vec<u8> {
    let mut bytes = crate::object::synthetic_model();
    let base = crate::level::data_base(1);
    bytes[base + 0x4C..base + 0x58].fill(0);
    bytes[base + 0x4C..base + 0x4C + name.len()].copy_from_slice(name.as_bytes());
    bytes
}

/// Minimal valid `.PCM` room: one triangle plus the given placed records.
fn pcm_room(name: &str, objects: &[(&str, [i16; 3])]) -> Vec<u8> {
    const NAME_AT: usize = 0x80;
    const ROOM_AT: usize = 0x100;
    const VERTEX_AT: usize = 0x200;
    const FACE_AT: usize = 0x240;
    const OBJECT_AT: usize = 0x300;

    let mut body = vec![0u8; OBJECT_AT + objects.len() * 0x4C + 16];
    body[0..4].copy_from_slice(&(ROOM_AT as u32).to_le_bytes());
    body[4 * 0x26..4 * 0x26 + 4].copy_from_slice(&(NAME_AT as u32).to_le_bytes());
    body[NAME_AT..NAME_AT + name.len()].copy_from_slice(name.as_bytes());

    body[ROOM_AT + 0x08..ROOM_AT + 0x0C].copy_from_slice(&(objects.len() as u32).to_le_bytes());
    body[ROOM_AT + 0x0C..ROOM_AT + 0x10].copy_from_slice(&(OBJECT_AT as u32).to_le_bytes());
    body[ROOM_AT + 0x10..ROOM_AT + 0x14].copy_from_slice(&3u32.to_le_bytes());
    body[ROOM_AT + 0x14..ROOM_AT + 0x18].copy_from_slice(&1u32.to_le_bytes());
    body[ROOM_AT + 0x1C..ROOM_AT + 0x20].copy_from_slice(&(VERTEX_AT as u32).to_le_bytes());
    body[ROOM_AT + 0x20..ROOM_AT + 0x24].copy_from_slice(&(FACE_AT as u32).to_le_bytes());

    for (index, vertex) in [[0i16, 0, 0], [100, 0, 0], [0, 100, 0]].iter().enumerate() {
        let at = VERTEX_AT + index * 12;
        for axis in 0..3 {
            body[at + 2 * axis..at + 2 * axis + 2].copy_from_slice(&vertex[axis].to_le_bytes());
        }
    }
    for (slot, index) in [0u16, 1, 2].iter().enumerate() {
        let at = FACE_AT + 2 * slot;
        body[at..at + 2].copy_from_slice(&index.to_le_bytes());
    }
    body[FACE_AT + 0x0A..FACE_AT + 0x0C].copy_from_slice(&u16::MAX.to_le_bytes());

    for (index, (object, position)) in objects.iter().enumerate() {
        let at = OBJECT_AT + index * 0x4C;
        body[at..at + object.len()].copy_from_slice(object.as_bytes());
        for axis in 0..3 {
            body[at + 0x20 + 2 * axis..at + 0x20 + 2 * axis + 2]
                .copy_from_slice(&position[axis].to_le_bytes());
        }
        body[at + 0x28..at + 0x2C].copy_from_slice(&4u32.to_le_bytes());
    }

    let mut bytes = 2u32.to_le_bytes().to_vec();
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&4u32.to_le_bytes());
    bytes.resize(crate::level::data_base(2), 0);
    bytes.extend_from_slice(&body);
    bytes
}

fn fixture(objects: &[(&str, [i16; 3])], models: &[&str]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut entries: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    entries.push((suffix("under1"), pcm_room("under1", objects)));
    for model in models {
        entries.push((suffix(model), named_model(model)));
    }
    let path = dir.path().join("BIGFILE.DAT");
    std::fs::write(&path, synthetic_archive(&entries)).expect("synthetic archive");
    (dir, path)
}

fn run_report(path: &Path, ticks: u32) -> HeadlessReport {
    let world = World::load(path, "under1").expect("the synthetic world must load");
    let mut frame = FrameState::new(world);
    headless_run(&mut frame, path, ticks).expect("the synthetic world must tick")
}

fn run_report_with_motion(path: &Path, ticks: u32, motion: bool) -> HeadlessReport {
    let world = World::load(path, "under1").expect("the synthetic world must load");
    let mut frame = FrameState::new(world);
    frame.set_npc_motion(motion);
    headless_run(&mut frame, path, ticks).expect("the synthetic world must tick")
}

/// One room with a placed `monster_` model that carries the bit-19 class flag.
/// The actor spawns safely inside the room fence so its patrol can move.
fn monster_fixture() -> (tempfile::TempDir, PathBuf) {
    let trios = [
        [13, 31, 31],
        [25, 16, 12],
        [9, 5, 11],
        [7, 13, 27],
        [19, 2, 11],
        [20, 3, 2],
        [9, 0, 55],
        [19, 8, 1],
    ];
    let room = pcm_room("under1", &[("monster_wal", [50, 50, 0])]);
    let mut model = crate::actor::synthetic_actor("monster_wal", &[0x18, 0x25], trios);
    let base = crate::level::data_base(1);
    model[base + 0x2C..base + 0x30].copy_from_slice(&0x0008_0000u32.to_le_bytes());

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("BIGFILE.DAT");
    let bytes = synthetic_archive(&[
        (suffix("under1"), room),
        (suffix("monster_wal"), model),
    ]);
    std::fs::write(&path, bytes).expect("synthetic archive");
    (dir, path)
}

// Moved deliberately by the engine-actor-tick slice when the actor presence and
// relation/state bytes entered the canonical fold: `0x8dd6_3315_4e26_f1c4` ->
// `0x490c_8582_c297_df18`. The engine-actor-refresh slice moved it from
// `0x490c_8582_c297_df18` to `0x56d6_79ea_3c48_6e14` when the single actor
// `state` byte became the four state bytes. The live set and tick count are
// unchanged.
const GOLDEN_HEADLESS_DIGEST: u64 = 0x56d6_79ea_3c48_6e14;

#[test]
fn windowed_boot_matches_the_headless_live_count_and_digest() {
    let (_dir, path) = fixture(
        &[
            ("raziel", [0, 0, 0]),
            ("capsule0", [10, 0, 0]),
            ("capsule1", [5000, 0, 0]),
            ("marker", [1, 0, 0]),
            ("ghost1", [4, 0, 0]),
        ],
        &["capsule0", "capsule1"],
    );

    // Headless reference: the production run seeds and ticks this input.
    let world = World::load(&path, "under1").expect("the synthetic world must load");
    let mut headless = FrameState::new(world);
    let report = headless_run(&mut headless, &path, 60).expect("headless run");

    // Windowed boot: the same shared boot function, then the same tick order.
    let world = World::load(&path, "under1").expect("the synthetic world must load");
    let mut windowed = FrameState::new(world);
    let counts = boot_world(&mut windowed, &path).expect("windowed boot");
    for index in 0..60u64 {
        windowed
            .run_tick(crate::engine::clock::ObjectTick::step(index))
            .expect("windowed tick");
    }

    assert_eq!(counts.placed, report.placed);
    assert_eq!(counts.admitted, report.admitted);
    assert_eq!(counts.skipped_markers, report.skipped_markers);
    assert_eq!(counts.inert, report.inert);
    assert_eq!(counts.unresolved, report.unresolved);
    assert_eq!(
        windowed.live().len(),
        report.live,
        "windowed boot must produce the same live count as headless"
    );
    assert_eq!(
        crate::engine::determinism::world_state_hash(&windowed.world_state()),
        report.digest,
        "windowed boot must produce the same canonical digest as headless"
    );
}

#[test]
fn headless_line_has_the_documented_contract_and_counts() {
    let (_dir, path) = fixture(
        &[
            ("raziel", [0, 0, 0]),
            ("capsule0", [10, 0, 0]),
            ("marker", [1, 0, 0]),
            ("marker", [2, 0, 0]),
            ("campath", [3, 0, 0]),
            ("ghost1", [4, 0, 0]),
        ],
        &["capsule0"],
    );
    let report = run_report(&path, 3);
    assert_eq!(report.unit, "under1");
    assert_eq!(report.rooms, 1);
    assert_eq!(report.placed, 6);
    assert_eq!(report.admitted, 3);
    assert_eq!(report.tracked, 2);
    assert_eq!(report.skipped_markers, 3);
    assert_eq!(report.inert, 0);
    assert_eq!(report.unresolved, 1);
    assert_eq!(report.live, 2);
    assert_eq!(report.ticks, 3);
    assert_eq!(
        report.placed,
        report.admitted + report.skipped_markers + report.inert,
        "the four counters partition the placed records"
    );
    assert!(
        report.tracked + report.unresolved <= report.admitted,
        "tracked and unresolved are distinct admitted names"
    );
    let expected = format!(
        "engine unit=under1 rooms=1 placed=6 admitted=3 tracked=2 skipped_markers=3 inert=0 unresolved=1 live=2 ticks=3 digest={:016x}",
        report.digest
    );
    assert_eq!(report.line(), expected);
}

#[test]
fn group_loads_every_member_room_and_reports_rooms() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("BIGFILE.DAT");
    let bytes = synthetic_archive(&[
        (
            suffix("under1"),
            pcm_room(
                "under1",
                &[("raziel", [1, 0, 0]), ("marker", [2, 0, 0])],
            ),
        ),
        (
            suffix("under2"),
            pcm_room(
                "under2",
                &[("capsule0", [50, 0, 0]), ("marker", [3, 0, 0])],
            ),
        ),
        (suffix("capsule0"), named_model("capsule0")),
    ]);
    std::fs::write(&path, bytes).expect("synthetic archive");

    let world = World::load_group(&path, "under").expect("the family must load");
    assert_eq!(world.level.name, "group-under");
    assert_eq!(world.level.rooms, 2, "both archived rooms are loaded");
    assert_eq!(world.placed.len(), 4, "records from both rooms share one world");

    let mut frame = FrameState::new(world);
    assert_eq!(
        frame.player_position(),
        Some([1, 0, 0]),
        "the player binds the first room's raziel record"
    );

    let report = headless_run(&mut frame, &path, 3).expect("the family must tick");
    assert_eq!(report.unit, "group-under");
    assert_eq!(report.rooms, 2);
    assert_eq!(report.placed, 4);
    assert_eq!(report.admitted, 2, "raziel and capsule0 are admitted");
    assert_eq!(report.tracked, 2, "the bound player and capsule0 are tracked");
    assert_eq!(report.skipped_markers, 2, "one marker per room");
    assert_eq!(report.inert, 0);
    assert_eq!(report.unresolved, 0);
    assert_eq!(report.live, 2, "the player plus the second room's actor");
    assert_eq!(report.ticks, 3);
    let expected = format!(
        "engine unit=group-under rooms=2 placed=4 admitted=2 tracked=2 skipped_markers=2 inert=0 unresolved=0 live=2 ticks=3 digest={:016x}",
        report.digest
    );
    assert_eq!(report.line(), expected, "the contract line format is unchanged");
}

#[test]
fn markers_never_enter_the_tracker() {
    let (_dir, path) = fixture(
        &[
            ("raziel", [0, 0, 0]),
            ("capsule0", [10, 0, 0]),
            ("marker", [1, 0, 0]),
            ("campath", [2, 0, 0]),
            ("splob", [3, 0, 0]),
        ],
        &["capsule0"],
    );
    let world = World::load(&path, "under1").expect("the synthetic world must load");
    let mut frame = FrameState::new(world);
    let report = headless_run(&mut frame, &path, 1).expect("the synthetic world must tick");
    assert_eq!(report.skipped_markers, 3);
    assert_eq!(report.tracked, 2);
    let names: Vec<&str> = frame
        .tracker()
        .slots()
        .iter()
        .filter_map(|slot| slot.name())
        .collect();
    for marker in ["marker", "campath", "splob"] {
        assert!(!names.contains(&marker), "{marker} must never be tracked");
    }
}

#[test]
fn the_49th_distinct_live_name_is_engine_exit_four() {
    let names: Vec<String> = (0..49).map(|index| format!("capsule{index:02}")).collect();
    let objects: Vec<(&str, [i16; 3])> = names
        .iter()
        .map(|name| (name.as_str(), [0, 0, 0]))
        .collect();
    let models: Vec<&str> = names.iter().map(String::as_str).collect();
    let (_dir, path) = fixture(&objects, &models);

    let world = World::load(&path, "under1").expect("the synthetic world must load");
    let mut frame = FrameState::new(world);
    let error = headless_run(&mut frame, &path, 1).expect_err("the tracker cap must bite");
    assert!(matches!(error, RunError::Invariant(_)));
    assert_eq!(error.exit_code(), 4);
    assert!(error.to_string().contains("MAX_OBJECTS=48"));
}

#[test]
fn the_same_run_twice_yields_the_same_digest_and_golden() {
    let (_dir, path) = fixture(
        &[
            ("raziel", [0, 0, 0]),
            ("capsule0", [10, 0, 0]),
            ("capsule1", [5000, 0, 0]),
            ("ghost1", [4, 0, 0]),
        ],
        &["capsule0", "capsule1"],
    );
    let first = run_report(&path, 60);
    let second = run_report(&path, 60);
    assert_eq!(first, second, "the whole acceptance report must replay");
    assert_eq!(first.digest, second.digest);
    assert_eq!(
        first.digest, GOLDEN_HEADLESS_DIGEST,
        "headless digest moved: admitted set, live order, fold or FNV changed (observed {:#018x})",
        first.digest
    );
}

// The digest before synthetic locomotion existed, for the capsule fixture. The
// fixture has no `monster_` live object, so it must not move at all.
const GOLDEN_CAPSULE_DIGEST_BEFORE_SYNTHETIC_MOTION: u64 = 0x56d6_79ea_3c48_6e14;

#[test]
fn the_capsule_fixture_is_unchanged_by_the_motion_stage() {
    let (_dir, path) = fixture(
        &[
            ("raziel", [0, 0, 0]),
            ("capsule0", [10, 0, 0]),
            ("capsule1", [5000, 0, 0]),
            ("ghost1", [4, 0, 0]),
        ],
        &["capsule0", "capsule1"],
    );
    let with_motion = run_report_with_motion(&path, 60, true);
    let without_motion = run_report_with_motion(&path, 60, false);
    assert_eq!(
        with_motion.digest, without_motion.digest,
        "no eligible non-player monster exists, so the stage must change nothing"
    );
    assert_eq!(
        without_motion.digest, GOLDEN_CAPSULE_DIGEST_BEFORE_SYNTHETIC_MOTION,
        "the pre-locomotion capsule digest must replay exactly"
    );
}

// Static digest of the monster fixture, pinned while the locomotion stage is
// off. Re-pin only with a deliberate acceptance-contract change. The last one:
// the monster is of the material realm and the unit is spectral, so it is hidden.
const GOLDEN_STATIC_MONSTER_DIGEST: u64 = 0x073d_c8c0_cde1_7ed4;

#[test]
fn disabling_synthetic_motion_restores_the_static_monster_digest() {
    let (_dir, path) = monster_fixture();
    let with_motion = run_report_with_motion(&path, 60, true);
    let without_motion = run_report_with_motion(&path, 60, false);
    assert_ne!(
        with_motion.digest, without_motion.digest,
        "the monster fixture must observe actor movement"
    );
    assert_eq!(
        without_motion.digest, GOLDEN_STATIC_MONSTER_DIGEST,
        "the stage-off digest must match the pinned pre-locomotion bytes (observed {:#018x})",
        without_motion.digest
    );
}

#[test]
fn changing_the_tick_count_changes_the_digest() {
    let (_dir, path) = fixture(&[("raziel", [0, 0, 0])], &[]);
    let sixty = run_report(&path, 60);
    let sixty_one = run_report(&path, 61);
    assert_ne!(sixty.digest, sixty_one.digest);
    assert_eq!((sixty.ticks, sixty_one.ticks), (60, 61));
}

#[test]
fn fixed_step_bound_holds_on_the_synthetic_world() {
    let (_dir, path) = fixture(&[("raziel", [0, 0, 0])], &[]);
    let world = World::load(&path, "under1").expect("the synthetic world must load");
    let mut frame = FrameState::new(world);
    assert_eq!(
        frame.frame(Duration::from_secs(10)).expect("advance"),
        MAX_CATCH_UP as usize,
        "a ten-second stall is capped"
    );
    let mut total = MAX_CATCH_UP as usize;
    loop {
        let executed = frame.frame(Duration::ZERO).expect("drain");
        if executed == 0 {
            break;
        }
        total += executed;
    }
    assert_eq!(total, 600, "ten seconds at 60 Hz is 600 ticks, none lost");
    assert_eq!(frame.ticks(), 600);
}

#[test]
fn boot_carries_a_loaded_actor_profile_into_the_live_object() {
    let trios = [
        [13, 31, 31],
        [25, 16, 12],
        [9, 5, 11],
        [7, 13, 27],
        [19, 2, 11],
        [20, 3, 2],
        [9, 0, 55],
        [19, 8, 1],
    ];
    let room = pcm_room("under1", &[("monster_wal", [0, 0, 0])]);
    let mut model = crate::actor::synthetic_actor("monster_wal", &[0x18, 0x25], trios);
    // Real data marks the actor family with bit 19 of the class-flags word; the
    // classifier reads that word at load-complete, not the actor block.
    let base = crate::level::data_base(1);
    model[base + 0x2C..base + 0x30].copy_from_slice(&0x0008_0000u32.to_le_bytes());

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("BIGFILE.DAT");
    let bytes = synthetic_archive(&[
        (suffix("under1"), room),
        (suffix("monster_wal"), model),
    ]);
    std::fs::write(&path, bytes).expect("synthetic archive");

    let world = World::load(&path, "under1").expect("the synthetic world must load");
    let mut frame = FrameState::new(world);
    let counts = boot_world(&mut frame, &path).expect("boot");
    assert_eq!(counts.admitted, 1);

    frame
        .run_tick(crate::engine::clock::ObjectTick::step(0))
        .expect("stage 18 applies the deferred spawn");
    let object = frame
        .live()
        .iter()
        .find(|(_, object)| object.name == "monster_wal")
        .map(|(_, object)| object)
        .expect("the model must spawn");
    let actor = object
        .actor
        .as_ref()
        .expect("boot must carry the loaded actor profile");
    assert_eq!(
        object.class,
        crate::engine::class::RenderClass::Monster,
        "bit 19 of the load-time flags word selects the monster row"
    );
    assert_eq!(actor.profile().trios, trios);
    assert_eq!(
        actor
            .profile()
            .entries
            .iter()
            .map(|entry| entry.id)
            .collect::<Vec<_>>(),
        vec![0x18, 0x25]
    );

    frame
        .run_tick(crate::engine::clock::ObjectTick::step(1))
        .expect("tick");
    assert_eq!(
        frame.stats().actor_ticks,
        1,
        "the monster class reaches the carrier on the next per-object pass"
    );
}

/// Two synthetic units with distinct `raziel` spawns and actor sets, so a warp
/// observes both the unit change and the live-actor rebuild.
fn warp_fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("BIGFILE.DAT");
    let bytes = synthetic_archive(&[
        (
            suffix("under1"),
            pcm_room(
                "under1",
                &[("raziel", [0, 0, 0]), ("capsule0", [10, 0, 0])],
            ),
        ),
        (
            suffix("cathy28"),
            pcm_room(
                "cathy28",
                &[("raziel", [100, 0, 0]), ("capsule1", [110, 0, 0])],
            ),
        ),
        (suffix("capsule0"), named_model("capsule0")),
        (suffix("capsule1"), named_model("capsule1")),
    ]);
    std::fs::write(&path, bytes).expect("synthetic archive");
    (dir, path)
}

fn warp_options(path: &Path, extra: &[&str]) -> PlayOptions {
    let mut argv: Vec<String> = vec![
        "--bigfile".to_string(),
        path.display().to_string(),
        "--unit".to_string(),
        "under1".to_string(),
        "--headless".to_string(),
    ];
    argv.extend(extra.iter().map(|token| token.to_string()));
    PlayOptions::parse(&argv).expect("warp options must parse")
}

fn run_warp_plan(path: &Path, options: &PlayOptions) -> (super::WarpRunReport, FrameState) {
    let ticks = options.ticks.unwrap_or(60);
    let world = World::load(path, &options.unit).expect("the start unit must load");
    let mut frame = FrameState::new(world);
    let (mut assets, _bank) =
        SceneAssets::load(path, &frame.world().level, None).expect("start assets");
    let report = headless_warp_plan(&mut frame, ticks, options, &mut assets)
        .expect("the warp schedule must run");
    (report, frame)
}

#[test]
fn a_scripted_warp_changes_the_unit_its_actors_and_keeps_the_player() {
    let (_dir, path) = warp_fixture();
    let options = warp_options(&path, &["--warp-at", "30:cathy28"]);
    let (report, frame) = run_warp_plan(&path, &options);

    assert_eq!(report.segments.len(), 2, "one segment per unit");
    assert_eq!(report.swaps.len(), 1, "one swap between them");
    assert_eq!(report.segments[0].unit, "under1");
    assert_eq!(report.segments[1].unit, "cathy28");
    assert_eq!(report.swaps[0].from, "under1");
    assert_eq!(report.swaps[0].to, "cathy28");
    assert_eq!(report.swaps[0].reason, WarpReason::Script);
    assert_eq!(
        report.segments[0].ticks + report.segments[1].ticks,
        60,
        "the segments partition the fixed tick schedule"
    );

    assert_eq!(frame.world().level.name, "cathy28");
    let names: Vec<&str> = frame.live().iter().map(|(_, object)| object.name.as_str()).collect();
    assert!(names.contains(&"capsule1"), "the new unit's actor is live");
    assert!(
        !names.contains(&"capsule0"),
        "the old unit's actor must not leak into the new unit"
    );
    let position = frame.player_position().expect("the player survives the swap");
    assert_eq!(
        (position[0], position[1]),
        (100, 0),
        "the player lands on the target unit's raziel spawn"
    );
}

#[test]
fn warp_to_fires_after_the_first_completed_tick() {
    let (_dir, path) = warp_fixture();
    let options = warp_options(&path, &["--warp-to", "cathy28"]);
    let (report, _frame) = run_warp_plan(&path, &options);

    assert_eq!(report.segments.len(), 2);
    assert_eq!(report.segments[0].unit, "under1");
    assert_eq!(report.segments[0].ticks, 1, "the swap happens after tick 0");
    assert_eq!(report.segments[1].unit, "cathy28");
    assert_eq!(report.swaps[0].reason, WarpReason::Flag);
}

#[test]
fn the_same_warp_script_replays_identical_segments_and_digests() {
    let (_dir, path) = warp_fixture();
    let options = warp_options(&path, &["--warp-at", "20:cathy28", "--warp-at", "40:under1"]);
    let (first, _) = run_warp_plan(&path, &options);
    let (second, _) = run_warp_plan(&path, &options);
    assert_eq!(first, second, "the audit lines and digests must replay byte for byte");
    assert_eq!(
        first.segments.iter().map(|segment| segment.digest).collect::<Vec<_>>(),
        second.segments.iter().map(|segment| segment.digest).collect::<Vec<_>>()
    );
}

#[test]
fn an_unknown_warp_target_is_a_typed_error_with_examples() {
    let (_dir, path) = warp_fixture();
    let world = World::load(&path, "under1").expect("the start unit must load");
    let mut frame = FrameState::new(world);
    let (mut assets, _bank) =
        SceneAssets::load(&path, &frame.world().level, None).expect("start assets");
    let error = swap_unit(&mut frame, &mut assets, &path, "does-not-exist", WarpReason::Script)
        .expect_err("an unknown unit must be refused");
    match &error {
        RunError::WarpUnitNotFound { name, examples } => {
            assert_eq!(name, "does-not-exist");
            assert!(!examples.is_empty(), "the error lists valid examples");
            assert!(examples.iter().any(|unit| unit == "under1"));
            assert!(examples.iter().any(|unit| unit == "cathy28"));
        }
        other => panic!("expected a typed unknown-unit error, got {other:?}"),
    }
    assert_eq!(error.exit_code(), 1);
    assert!(error.to_string().contains("valid examples"));
    assert_eq!(
        frame.world().level.name, "under1",
        "a refused swap leaves the current unit loaded"
    );
}

