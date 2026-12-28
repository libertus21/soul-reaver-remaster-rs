//! DDS texture viewer (`dds-texture-viewer` + `bc7-cpu-decode` +
//! `texture-gallery` + `bigfile-index` + `models-3d` + `mesh-textures`
//! + `mesh-batch`).
//!
//! Usage: `cargo run -- <path-to-DDS | path-to-directory>` — a file opens
//! a window showing that texture; a directory opens a gallery browsing
//! its sorted `*.DDS` files one at a time (ArrowRight/ArrowLeft, Esc to
//! exit). `cargo run -- --bigfile <BIGFILE.DAT> --list` prints the
//! archive index (one line per entry); `--show <index|hash>` decodes
//! that entry IN MEMORY (never written to disk) and shows it through
//! the same window when it is a DDS texture. `cargo run -- --textures
//! <TEXTURES.BIG> --tlist` parses the remaster `.BIG` header (a custom
//! layout, NOT the SR1PC bigfile layout), prints the header report, and
//! exits 0 when it validates; the entry table stays UNKNOWN. `--tshow <i>`
//! decodes one slot as its raw 256x256 A1R5G5B5 image (headerless, not
//! compressed) and shows it; `empty`/`zero` slots stay loud. A trailing
//! `--map <TEX_HD.MAP>` pair adds the engine's alias names to `--tlist`
//! lines and lets `--tshow` accept a texture name, refusing to guess when a
//! name is shared.
//! `cargo run -- --mesh <FILE.SRM>` parses one SR1-remaster mesh
//! (positions + triangle indices only) and shows it as a flat-shaded
//! auto-rotating solid (Esc or window close to exit).
//! `cargo run -- --mesh <FILE.SRM> --pose <bone>:<degrees>` additionally
//! rotates exactly one decoded `extra = 0` bone's weighted vertices in
//! mesh space and shows the deformed mesh through the same path.
//! `cargo run -- --object-mesh --bigfile <DAT> --entry <INDEX> --pose <FILE>`
//! deforms an archived object model with one 13-float slot pose per bone
//! (bone-local vertices, so each bone's range is placed by its own pose) and
//! prints the skinned bounds before the window opens.
//! `cargo run -- --mesh-textured <FILE.SRM> --tex-dir <TEX>` parses the
//! same mesh plus UVs, material indices, and material records, loads
//! the three DDS textures per material from `<TEX>`, and shows it
//! textured and lit (Esc or window close to exit).
//! `cargo run -- --mesh-all <OBJECT_dir> --tex-dir <TEX>` browses every
//! `.SRM` in a directory as a textured mesh gallery (ArrowLeft /
//! ArrowRight step, Esc exits 0).
//! Game paths arrive via CLI arg at runtime only and are never
//! committed. Gallery mode skips undecodable entries loud and
//! continues; single-file and `--show` modes die loud on the first
//! error (an archive index must be exact, not best-effort). Every
//! [`dds::ViewerError`], [`bigfile::BigfileError`],
//! [`textures::TexturesError`], [`srm::SrmError`],
//! [`textures_object::TextureError`], and [`mesh_entry::MeshEntryError`]
//! maps to a clear stderr message + `ExitCode(1)`; closing the window
//! exits `0`.

mod actor;
// Offline actor-type bestiary: render only; `--actor-bestiary` supplies the data.
mod bestiary;
mod bigfile;
// Bone hierarchy parsed from the descriptor `+18` word; the census command and
// `--object-mesh --hierarchy` consume it. Some pure accessors stay test-only.
#[allow(dead_code)]
mod bone_hierarchy;
mod campath;
mod cinematic_header;
mod cli_argv;
mod cli_catalog;
mod cli_out;
// Offline heuristic ranking for identifier-less `.SRA` clips; read by
// `--animate --rank-clips` only.
mod clip_rank;
// Offline motion metrics and locomotion-state ranking; read by `--clip-metrics`.
mod clip_metrics;
// Launcher CLI arg parser (pure). Viewer only strips three no-op flags.
#[allow(dead_code)]
mod launcher_cli;
mod dds;
mod editor;
mod engine;
mod event_arm;
mod event_decode;
mod event_script;
mod event_vm;
mod gallery;
mod level;
mod vmo;
mod level_check;
mod level_edit;
mod loose;
mod menu;
mod mesh_entry;
mod monster_anim;
mod monster_data;
// Attacks, combat distances and clip travel (`docs/notes/monster-combat.md`).
mod monster_moves;
mod player_moves;
mod object_path;
mod switch_data;
mod object;
mod object_texture;
// Pure packed-channel frame-table decoder; the `.SRA` loader and `--animate`
// decode one frame through it.
#[allow(dead_code)]
mod packed_channel;
mod pe_read;
// Read-only whole-archive census of the placed-object `flags` word; the
// `--flag-census` arm supplies the per-unit reports.
mod placed_census;
// Pure one-bone pose math, wired into the `--mesh --pose` arm below.
mod pose;
// Pure procedural-slot rotation composition; not wired into the viewer yet.
#[allow(dead_code)]
mod pose_slot;
mod render;
// Pure descriptor-array parser; the `--bone-hierarchy` arm and the hierarchical
// pose path use the locator and parser, the aim helpers stay test-only.
#[allow(dead_code)]
mod slot_descriptor;
mod slot_texture;
mod tex_hd_map;
// Transitional: Task 2 wires the mesh arm; until then the parser is
// test-only so dead-code warnings are allowed here, nowhere else.
#[allow(dead_code)]
mod srm;
mod srl;
// Read-only `.SRA` container parser plus the packed animation-table locator.
// `--animate` and `--play --sra` consume the frame decode; the older key-shape
// detectors stay test-only for now.
#[allow(dead_code)]
mod sra;
mod sfx;
mod snd;
mod spu;
mod reverb;
mod music;
mod textures;
mod textures_object;
mod voice_table;
mod wav;

use std::collections::{BTreeMap, BTreeSet};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cli_out::outln;

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    // Compatibility no-ops: stripped before dispatch, no output, no exit
    // change. (Parser-only flags are never wired into the viewer.)
    let args = strip_launcher_noops(raw);
    let interactive = std::io::stdout().is_terminal();
    match cli_argv::route_with_terminal(&args, interactive) {
        cli_argv::Route::Help(group) => run_help(group.as_deref()),
        cli_argv::Route::Menu => run_menu(interactive),
        cli_argv::Route::Dispatch(argv) => dispatch(&argv),
        cli_argv::Route::Error(message) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
    }
}

/// Interactive picker: collect argv, then run it through `dispatch`.
/// A non-terminal stdout is a loud exit 1, never a blocking read.
fn run_menu(interactive: bool) -> ExitCode {
    if !interactive {
        eprintln!("error: the interactive menu needs a terminal; pass arguments or use --help");
        return ExitCode::from(1);
    }
    let (stdin, stdout) = (std::io::stdin(), std::io::stdout());
    match menu::run(&mut stdin.lock(), &mut stdout.lock()) {
        Ok(menu::Outcome::Dispatch(argv)) => dispatch(&argv),
        Ok(menu::Outcome::Cancelled) => ExitCode::SUCCESS,
        Ok(menu::Outcome::Exhausted) => ExitCode::from(1),
        Err(error) => { eprintln!("error: menu: {error}"); ExitCode::from(1) }
    }
}

/// `--help|-h|help [group]`: the existing help surface, moved out of `main`.
fn run_help(group: Option<&str>) -> ExitCode {
    let text = cli_catalog::render_help(group);
    if group.is_none_or(cli_catalog::is_known_group) {
        for line in text.lines() {
            outln!("{line}");
        }
        return ExitCode::SUCCESS;
    }
    eprintln!("{text}");
    ExitCode::from(1)
}

/// The existing linear dispatch chain, moved here verbatim.
fn dispatch(args: &[String]) -> ExitCode {
    if args.first().is_some_and(|a| a == "--play") {
        return run_play(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--facing") {
        return run_facing(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--animate") {
        return run_animate(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--clip-metrics") {
        return run_clip_metrics(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--match-unmapped") {
        return run_match_unmapped(&args[1..]);
    }
    if let Some(message) = pose_mode_conflict(args) {
        eprintln!("{message}");
        return ExitCode::from(1);
    }
    if args.first().is_some_and(|a| a == "--bigfile") {
        return run_bigfile(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--textures") {
        return run_textures(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--mesh") {
        return run_mesh(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--mesh-textured") {
        return run_mesh_textured(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--mesh-all") {
        return run_mesh_all(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--audio") {
        return run_audio(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--music") {
        return run_music(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--pmf") {
        return run_pmf(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--level-info") {
        return run_level_info(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--level-records") {
        return run_level_records(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--level-structure") {
        return run_level_structure(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--level-links") {
        return run_level_links(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--level-reach") {
        return run_level_reach(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--level-edit") {
        return run_level_edit(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--level-check") {
        return run_level_check(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--level-objects") {
        return run_level_objects(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--flag-census") {
        return run_flag_census(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--param-census") {
        return run_param_census(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--pe-read") {
        return run_pe_read(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--level-geometry") {
        return run_level_geometry(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--level-render") {
        return run_level_render(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--actor-census") {
        return run_actor_census(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--actor-bestiary") {
        return run_actor_bestiary(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--bone-hierarchy") {
        return run_bone_hierarchy(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--object-info") {
        return run_object_info(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--srl-info") {
        return run_srl_info(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--cine-census") {
        return run_cine_census(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--event-census") {
        return run_event_census(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--event-decode") {
        return run_event_decode(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--event-run") {
        return run_event_run(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--voice-table") {
        return run_voice_table(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "--object-mesh") {
        return run_object_mesh(&args[1..]);
    }
    let Some(arg) = args.first() else {
        eprintln!("usage: soul-reaver-remaster-rs <path-to-DDS | path-to-directory>");
        eprintln!("   or: soul-reaver-remaster-rs --bigfile <BIGFILE.DAT> --list");
        eprintln!("   or: soul-reaver-remaster-rs --bigfile <BIGFILE.DAT> --show <index|hash>");
        eprintln!("   or: soul-reaver-remaster-rs --textures <TEXTURES.BIG> --tlist");
        eprintln!("   or: soul-reaver-remaster-rs --textures <TEXTURES.BIG> --tlist --map <TEX_HD.MAP>");
        eprintln!("   or: soul-reaver-remaster-rs --textures <TEXTURES.BIG> --tshow <entry|name>");
        eprintln!("   or: soul-reaver-remaster-rs --textures <TEXTURES.BIG> --tshow <entry|name> --map <TEX_HD.MAP>");
        eprintln!("   or: soul-reaver-remaster-rs --mesh <FILE.SRM>");
        eprintln!("   or: soul-reaver-remaster-rs --mesh <FILE.SRM> --pose <bone>:<degrees>");
        eprintln!("   or: soul-reaver-remaster-rs --mesh-textured <FILE.SRM> --tex-dir <TEX>");
        eprintln!("   or: soul-reaver-remaster-rs --mesh-all <OBJECT_dir> --tex-dir <TEX>");
        eprintln!("   or: soul-reaver-remaster-rs --audio <FILE.SND> --alist");
        eprintln!("   or: soul-reaver-remaster-rs --audio <FILE.SND> --wave <n> --out <FILE.wav>");
        eprintln!("   or: soul-reaver-remaster-rs --level-info <.PCM file | room directory>");
        eprintln!("   or: soul-reaver-remaster-rs --level-records <.PCM file | room directory>");
        eprintln!("   or: soul-reaver-remaster-rs --level-structure <.PCM file | room directory>");
        eprintln!("   or: soul-reaver-remaster-rs --level-links <.PCM file | room directory>");
        eprintln!("   or: soul-reaver-remaster-rs --level-links --bigfile <BIGFILE.DAT> --entry <INDEX>");
        eprintln!("   or: soul-reaver-remaster-rs --level-links --bigfile <BIGFILE.DAT> --group <PREFIX>");
        eprintln!("   or: soul-reaver-remaster-rs --level-reach --bigfile <BIGFILE.DAT> [--start <UNIT>]");
        eprintln!("   or: soul-reaver-remaster-rs --level-check --bigfile <BIGFILE.DAT> [--set <cut|demo|archive>]");
        eprintln!("   or: soul-reaver-remaster-rs --level-geometry <.PCM file | room directory>");
        eprintln!("   or: soul-reaver-remaster-rs --level-render <.PCM file> [--textures <TEXTURES.BIG>]");
        eprintln!("   or: soul-reaver-remaster-rs --level-geometry --bigfile <BIGFILE.DAT> --entry <INDEX>");
        eprintln!("   or: soul-reaver-remaster-rs --level-render --bigfile <BIGFILE.DAT> --entry <INDEX> [--textures <TEXTURES.BIG>]");
        eprintln!("   or: soul-reaver-remaster-rs --level-geometry --bigfile <BIGFILE.DAT> --group <PREFIX>");
        eprintln!("   or: soul-reaver-remaster-rs --level-render --bigfile <BIGFILE.DAT> --group <PREFIX> [--textures <TEXTURES.BIG>]");
        eprintln!("   or: soul-reaver-remaster-rs --level-objects <.PCM file>");
        eprintln!("   or: soul-reaver-remaster-rs --level-objects --bigfile <BIGFILE.DAT> --entry <INDEX>");
        eprintln!("   or: soul-reaver-remaster-rs --level-objects --bigfile <BIGFILE.DAT> --group <PREFIX>");
        eprintln!("   or: soul-reaver-remaster-rs --flag-census --bigfile <BIGFILE.DAT> [--name <NAME>]");
        eprintln!("   or: soul-reaver-remaster-rs --level-render <.PCM file> --objects [--textures <TEXTURES.BIG>]");
        eprintln!("   or: soul-reaver-remaster-rs --actor-census --bigfile <BIGFILE.DAT> [--objects-dir <DIR>]");
        eprintln!("   or: soul-reaver-remaster-rs --actor-bestiary --bigfile <BIGFILE.DAT> [--objects-dir <DIR>] [--json]");
        eprintln!("   or: soul-reaver-remaster-rs --bone-hierarchy --bigfile <BIGFILE.DAT> [--entry <INDEX>]");
        eprintln!("   or: soul-reaver-remaster-rs --object-info --bigfile <BIGFILE.DAT> --entry <INDEX> [--actors]");
        eprintln!("   or: soul-reaver-remaster-rs --object-mesh --bigfile <BIGFILE.DAT> --entry <INDEX>");
        eprintln!("   or: soul-reaver-remaster-rs --object-mesh --bigfile <BIGFILE.DAT> --entry <INDEX> --textures <TEXTURES.BIG>");
        eprintln!("   or: soul-reaver-remaster-rs --object-mesh --bigfile <BIGFILE.DAT> --entry <INDEX> --pose <FILE> [--hierarchy] [--bounds]");
        eprintln!("   or: soul-reaver-remaster-rs --facing --bigfile <BIGFILE.DAT> --entry <INDEX> --direction <DX>:<DY>");
        eprintln!("   or: soul-reaver-remaster-rs --animate --sra <FILE.SRA> --bigfile <BIGFILE.DAT> --entry <INDEX> [--frame <N>] [--time <T>] [--anim-fps <N>] [--anim-once]");
        eprintln!("   or: soul-reaver-remaster-rs --animate --sra <FILE.SRA> --rank-clips --slots <N> [--top <N>]");
        eprintln!("   or: soul-reaver-remaster-rs --clip-metrics --sra <FILE.SRA> [--slots <N>] [--bigfile <DAT> --entry <INDEX>] [--top <N>] [--validate]");
        eprintln!("   or: soul-reaver-remaster-rs --clip-metrics --sra-dir <DIR> [--slots <N>] [--top <N>] [--validate]");
        eprintln!("   or: soul-reaver-remaster-rs --srl-info <FILE.SRL>");
        eprintln!("   or: soul-reaver-remaster-rs --cine-census <AREA_DIR>");
        eprintln!("   or: soul-reaver-remaster-rs --event-census <AREA_DIR>");
        eprintln!("   or: soul-reaver-remaster-rs --event-decode <FILE.PCM>");
        eprintln!("   or: soul-reaver-remaster-rs --event-run <FILE.PCM>");
        eprintln!("   or: soul-reaver-remaster-rs --voice-table <SR1_DLL> [--id <N>]");
        eprintln!("`--textures ... --tlist` lists slot classes; `--tshow <entry>` shows");
        eprintln!("one slot's raw 256x256 A1R5G5B5 image.");
        eprintln!("Opens a window showing one .DDS texture file, or browses a");
        eprintln!("directory of .DDS files as a gallery (ArrowRight/ArrowLeft to");
        eprintln!("step, Esc or window close to exit).");
        return ExitCode::from(1);
    };
    if args.len() != 1 {
        eprintln!("error: expected exactly one path argument, got {}", args.len());
        return ExitCode::from(1);
    }
    let path = Path::new(&arg);
    if path.is_dir() {
        let entries = match gallery::collect_dds_entries(path) {
            Ok(entries) => entries,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
        };
        if let Err(e) = render::show_gallery(&entries) {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
        return ExitCode::SUCCESS;
    }
    if !path.is_file() {
        eprintln!("error: no such file or directory: {arg}");
        return ExitCode::from(1);
    }
    let texture = match dds::load_texture(path) {
        Ok(texture) => texture,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = show_texture(&texture) {
        eprintln!("error: {e}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

/// `--play [options]`: parse the engine options, then run the engine.
/// Texture-page failures fail fast with exit code 2 before a window opens.
fn run_play(args: &[String]) -> ExitCode {
    let options = match engine::play::PlayOptions::parse(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    match engine::play::run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

/// `--facing --bigfile <DAT> --entry <INDEX> --direction <DX>:<DY>`: produce the
/// root yaw the engine derives from a movement direction, skin the container
/// with it and print the yaw plus the first three posed vertices.
///
/// This is the headless witness for the world-driven pose path. It consumes the
/// same [`pose::pose_from_yaw`] + [`pose::skin_positions_hierarchical`] pair the
/// render scene uses, so the produced rotation is checkable without a window.
fn run_facing(args: &[String]) -> ExitCode {
    let (dat, index, direction) = match facing_input(args) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let (dx, dy) = match parse_direction(direction) {
        Ok(direction) => direction,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let bytes = match object::read_entry_bytes(Path::new(dat), index) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let model = match object::parse_object(&bytes) {
        Ok(model) => model,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    match facing_report(&model, dx, dy) {
        Ok(line) => {
            outln!("{line}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
    }
}

fn facing_input(args: &[String]) -> Result<(&str, usize, &str), String> {
    let usage = "expected --facing --bigfile <DAT> --entry <INDEX> --direction <DX>:<DY>";
    let (mut dat, mut index, mut direction) = (None, None, None);
    let mut at = 0;
    while at + 1 < args.len() {
        match args[at].as_str() {
            "--bigfile" => dat = Some(args[at + 1].as_str()),
            "--entry" => {
                index = Some(args[at + 1].parse::<usize>().map_err(|_| usage.to_string())?)
            }
            "--direction" => direction = Some(args[at + 1].as_str()),
            _ => return Err(usage.to_string()),
        }
        at += 2;
    }
    if at != args.len() {
        return Err(usage.to_string());
    }
    match (dat, index, direction) {
        (Some(dat), Some(index), Some(direction)) => Ok((dat, index, direction)),
        _ => Err(usage.to_string()),
    }
}

fn parse_direction(text: &str) -> Result<(f32, f32), String> {
    let mut parts = text.split(':');
    let (Some(dx), Some(dy), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(format!("direction must be <DX>:<DY>, got {text:?}"));
    };
    let dx: f32 = dx
        .parse()
        .map_err(|_| format!("direction X must be a number, got {dx:?}"))?;
    let dy: f32 = dy
        .parse()
        .map_err(|_| format!("direction Y must be a number, got {dy:?}"))?;
    if !dx.is_finite() || !dy.is_finite() {
        return Err(format!("direction must be finite, got {text:?}"));
    }
    Ok((dx, dy))
}

/// The pure core of `--facing`: direction -> binary yaw -> root pose -> skinned
/// positions. No window, no clock, no game state: the same input always produces
/// the same line.
fn facing_report(model: &object::ObjectModel, dx: f32, dy: f32) -> Result<String, String> {
    let yaw_binary = pose::binary_yaw_from_direction(dx, dy)
        .ok_or_else(|| "direction must have a non-zero horizontal length".to_string())?;
    let parents: Vec<i16> = model
        .bones
        .iter()
        .map(|bone| if bone.parent == u16::MAX { -1 } else { bone.parent as i16 })
        .collect();
    let hierarchy = bone_hierarchy::BoneHierarchy::from_parents(parents);
    let poses = pose::pose_from_yaw(model.bones.len(), yaw_binary, [0.0; 3]);
    let positions = pose::skin_positions_hierarchical(model, &hierarchy, &poses)?;
    let rest = object::rest_positions(model);
    let moved = positions
        .iter()
        .zip(&rest)
        .filter(|(posed, rest)| posed != rest)
        .count();
    let first: Vec<String> = positions
        .iter()
        .take(3)
        .map(|position| {
            format!(
                "{:.3},{:.3},{:.3}",
                position[0], position[1], position[2]
            )
        })
        .collect();
    Ok(format!(
        "facing model={} bones={} yaw_binary={:.3} yaw_deg={:.3} moved={} first={}",
        model.name,
        model.bones.len(),
        yaw_binary,
        yaw_binary * 360.0 / pose::BINARY_ANGLE_UNITS_PER_TURN,
        moved,
        first.join(";")
    ))
}

/// Which frame `--animate` decodes: an explicit palette index, a frame-time
/// unit, or the divisor-aware playback clock (which `--anim-fps`/`--anim-once`
/// shape; `--anim-fps` counts frames per second for a divisor-100 clip).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameChoice {
    Index(usize),
    Time(u16),
    Playback {
        tick: u64,
        fps: u32,
        policy: sra::PlaybackLoop,
    },
}

struct AnimateInput<'a> {
    sra: &'a str,
    dat: Option<&'a str>,
    entry: Option<usize>,
    frame: Option<usize>,
    time: Option<u16>,
    clip: Option<usize>,
    list_clips: bool,
    list_events: bool,
    dump_unmapped: Option<&'a str>,
    anim_fps: u32,
    anim_once: bool,
    rank_clips: bool,
    top: usize,
    slots: Option<usize>,
}

/// `--animate --sra <FILE> (--bigfile <DAT> --entry <INDEX> | --slots <N>)
/// [--frame <N> | --time <T>] [--clip <N>] [--anim-fps <N>] [--anim-once]
/// [--list-clips] [--rank-clips [--top <N>]]`: decode one frame, skin the
/// archived model and print a bounded acceptance line, or rank every clip.
/// The slot count is the model's bone count, not a file field; `--slots` states
/// it directly for offline ranking without a model. An explicit `--frame` wins
/// over the divisor-aware playback clock; `--anim-fps` counts frames per second
/// for a divisor-100 clip. `--clip` selects the table, `--list-clips` prints the
/// full enumeration, and `--rank-clips` prints the heuristic shortlist instead
/// of decoding one frame.
fn run_animate(args: &[String]) -> ExitCode {
    let input = match animate_input(args) {
        Ok(input) => input,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let sra_bytes = match std::fs::read(Path::new(input.sra)) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("error: cannot read {}: {error}", file_label(Path::new(input.sra)));
            return ExitCode::from(1);
        }
    };
    if input.rank_clips {
        return run_rank_clips(&input, sra_bytes);
    }
    // An offline mode (`--list-clips`, `--dump-unmapped`) can stand on an
    // explicit `--slots`; the decode mode needs the model to skin vertices.
    let offline = input.list_clips || input.list_events || input.dump_unmapped.is_some();
    let model = match (input.dat, input.entry) {
        (Some(dat), Some(entry)) => {
            let entry_bytes = match object::read_entry_bytes(Path::new(dat), entry) {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("error: {error}");
                    return ExitCode::from(error.exit_code());
                }
            };
            match object::parse_object(&entry_bytes) {
                Ok(model) => Some(model),
                Err(error) => {
                    eprintln!("error: {error}");
                    return ExitCode::from(error.exit_code());
                }
            }
        }
        _ if offline && input.slots.is_some() => None,
        _ => {
            eprintln!("error: --animate needs --bigfile <DAT> --entry <INDEX> (or --slots <N> for --list-clips/--dump-unmapped)");
            return ExitCode::from(1);
        }
    };
    let slot_count = match (&model, input.slots) {
        (Some(model), _) => model.bones.len(),
        (None, Some(slots)) => slots,
        (None, None) => unreachable!("the model or an explicit slot count was required above"),
    };
    let animation = match sra::SraAnimation::load_beside(Path::new(input.sra), sra_bytes, slot_count) {
        Ok(animation) => animation,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let sra_label = file_label(Path::new(input.sra));
    if let Some(path) = input.dump_unmapped {
        if let Err(error) = write_unmapped_report(Path::new(path), &animation, &sra_label) {
            eprintln!("error: cannot write {}: {error}", file_label(Path::new(path)));
            return ExitCode::from(1);
        }
    }
    if input.list_clips {
        outln!("{}", clip_listing(&animation, &sra_label));
        return ExitCode::SUCCESS;
    }
    if input.list_events {
        let mut total = 0;
        for clip in 0..animation.clip_count() {
            for event in animation.events_of(clip) {
                total += 1;
                let data: String = event.data.iter().map(|byte| format!("{byte:02x}")).collect();
                outln!(
                    "event clip={clip} section={} type={} key={} time={} data={data}",
                    event.section, event.kind, event.key, event.time
                );
            }
        }
        outln!("sra events={total} clips={} ({sra_label})", animation.clip_count());
        return ExitCode::SUCCESS;
    }
    let Some(model) = model else {
        eprintln!("error: --animate needs --bigfile <DAT> --entry <INDEX> to decode a frame");
        return ExitCode::from(1);
    };
    let clip = input.clip.unwrap_or(0);
    if let Err(error) = animation.validate_clip(clip) {
        eprintln!("error: {error}");
        return ExitCode::from(1);
    }
    let choice = match animate_choice(input.frame, input.time, input.anim_fps, input.anim_once) {
        Ok(choice) => choice,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    match animate_report(
        &model,
        &animation,
        clip,
        &sra_label,
        choice,
    ) {
        Ok(line) => {
            outln!("{line}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
    }
}

/// `--rank-clips`: decode every located clip and print a bounded heuristic
/// shortlist. The slot count comes from `--slots` or from the archived model's
/// bone count; it is not an `.SRA` field.
fn run_rank_clips(input: &AnimateInput<'_>, sra_bytes: Vec<u8>) -> ExitCode {
    let slot_count = match input.slots {
        Some(slots) => slots,
        None => {
            let (Some(dat), Some(entry)) = (input.dat, input.entry) else {
                eprintln!("error: --rank-clips needs --slots or --bigfile/--entry");
                return ExitCode::from(1);
            };
            let entry_bytes = match object::read_entry_bytes(Path::new(dat), entry) {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("error: {error}");
                    return ExitCode::from(error.exit_code());
                }
            };
            match object::parse_object(&entry_bytes) {
                Ok(model) => model.bones.len(),
                Err(error) => {
                    eprintln!("error: {error}");
                    return ExitCode::from(error.exit_code());
                }
            }
        }
    };
    let animation = match sra::SraAnimation::load_beside(Path::new(input.sra), sra_bytes, slot_count) {
        Ok(animation) => animation,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let report = match clip_rank::rank_animation(&animation) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let text = clip_rank::report_text(
        &file_label(Path::new(input.sra)),
        &report,
        input.top,
    );
    outln!("{text}");
    ExitCode::SUCCESS
}

/// `--clip-metrics`: decode every clip of one `.SRA` (or a directory) and print
/// the offline motion table plus a per-state shortlist.
fn run_clip_metrics(args: &[String]) -> ExitCode {
    let input = match clip_metrics_input(args) {
        Ok(input) => input,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    match (input.sra, input.sra_dir) {
        (Some(path), None) => run_clip_metrics_file(&input, Path::new(path)),
        (None, Some(dir)) => run_clip_metrics_dir(&input, Path::new(dir)),
        _ => {
            eprintln!("error: --clip-metrics needs exactly one of --sra <FILE> or --sra-dir <DIR>");
            ExitCode::from(1)
        }
    }
}

fn run_clip_metrics_file(input: &ClipMetricsInput<'_>, path: &Path) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("error: cannot read {}: {error}", file_label(path));
            return ExitCode::from(1);
        }
    };
    let label = file_label(path);
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let model = match (input.bigfile, input.entry) {
        (Some(dat), Some(index)) => match object::read_entry(Path::new(dat), index) {
            Ok(model) => Some(model),
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(error.exit_code());
            }
        },
        _ => None,
    };
    let (slots, expected) = match validation_expectations(&stem) {
        Some((slots, expected)) if input.validate => (slots, Some(expected)),
        _ => (match input
            .slots
            .or_else(|| model.as_ref().map(|model| model.bones.len()))
            .or_else(|| infer_slot_count(&bytes))
        {
            Some(slots) => slots,
            None => {
                eprintln!(
                    "error: cannot infer a slot count for {}; pass --slots <N>",
                    file_label(path)
                );
                return ExitCode::from(1);
            }
        }, None),
    };
    let animation = match sra::SraAnimation::load(bytes, slots) {
        Ok(animation) => animation,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let regions = model.as_ref().map_or(clip_metrics::RegionPlan::Proxy, |model| {
        clip_metrics::RegionPlan::from_model(model, animation.slot_count())
    });
    let report = match clip_metrics::analyze_animation_with_regions(&animation, &regions) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    outln!("{}", clip_metrics::report_text(&label, slots, &report, input.top));
    if let Some(expected) = expected {
        let expectations = clip_metrics::Expectation::from_labels(expected);
        let (_, text) = clip_metrics::validate(&report, &expectations);
        outln!("{text}");
    }
    ExitCode::SUCCESS
}

fn run_clip_metrics_dir(input: &ClipMetricsInput<'_>, dir: &Path) -> ExitCode {
    let mut files = match sra_files_in(dir) {
        Ok(files) => files,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    files.sort();
    if input.validate {
        return run_clip_metrics_validation(input, &files);
    }
    let mut failed = false;
    for path in &files {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("error: cannot read {}: {error}", file_label(path));
                failed = true;
                continue;
            }
        };
        let slots = match input.slots.or_else(|| infer_slot_count(&bytes)) {
            Some(slots) => slots,
            None => {
                eprintln!(
                    "error: cannot infer a slot count for {}; pass --slots <N>",
                    file_label(path)
                );
                failed = true;
                continue;
            }
        };
        match sra::SraAnimation::load(bytes, slots).and_then(|animation| {
            clip_metrics::analyze_animation(&animation)
        }) {
            Ok(report) => outln!(
                "{}",
                clip_metrics::report_text(&file_label(path), slots, &report, input.top)
            ),
            Err(error) => {
                eprintln!("error: {}: {error}", file_label(path));
                failed = true;
            }
        }
    }
    if failed { ExitCode::from(1) } else { ExitCode::SUCCESS }
}

fn run_clip_metrics_validation(input: &ClipMetricsInput<'_>, files: &[std::path::PathBuf]) -> ExitCode {
    let mut passed = 0usize;
    let mut total = 0usize;
    let mut blocks = Vec::new();
    let mut shortlists = Vec::new();
    for path in files {
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some((slots, expected)) = validation_expectations(&stem) else {
            continue;
        };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("error: cannot read {}: {error}", file_label(path));
                return ExitCode::from(1);
            }
        };
        let animation = match sra::SraAnimation::load(bytes, slots) {
            Ok(animation) => animation,
            Err(error) => {
                eprintln!("error: {}: {error}", file_label(path));
                return ExitCode::from(1);
            }
        };
        let report = match clip_metrics::analyze_animation(&animation) {
            Ok(report) => report,
            Err(error) => {
                eprintln!("error: {}: {error}", file_label(path));
                return ExitCode::from(1);
            }
        };
        let expectations = clip_metrics::Expectation::from_labels(expected);
        let (file_passed, text) = clip_metrics::validate(&report, &expectations);
        passed += file_passed;
        total += expectations.len();
        blocks.push(text.replacen(
            "CLASSIFIER VALIDATION",
            &format!("CLASSIFIER VALIDATION {} ", file_label(path)),
            1,
        ));
        shortlists.push(format!(
            "{}: {}",
            file_label(path),
            clip_metrics::shortlist_text(&report, input.top)
        ));
    }
    if total == 0 {
        eprintln!("error: --validate found no RAZIEL.SRA or SLUAGH.SRA under the directory");
        return ExitCode::from(1);
    }
    outln!("CLASSIFIER VALIDATION pass={passed}/{total} heuristic");
    for block in blocks {
        outln!("{block}");
    }
    for shortlist in shortlists {
        outln!("{shortlist}");
    }
    ExitCode::SUCCESS
}

fn sra_files_in(dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    if !dir.is_dir() {
        return Err(format!("not a directory: {}", file_label(dir)));
    }
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|error| format!("cannot read {}: {error}", file_label(dir)))? {
        let path = entry
            .map_err(|error| format!("cannot read {}: {error}", file_label(dir)))?
            .path();
        let is_sra = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("sra"));
        if is_sra && path.is_file() {
            files.push(path);
        }
    }
    Ok(files)
}

struct ClipMetricsInput<'a> {
    sra: Option<&'a str>,
    sra_dir: Option<&'a str>,
    slots: Option<usize>,
    top: usize,
    validate: bool,
    bigfile: Option<&'a str>,
    entry: Option<usize>,
}

fn clip_metrics_input(args: &[String]) -> Result<ClipMetricsInput<'_>, String> {
    let usage = "expected --clip-metrics (--sra <FILE.SRA> | --sra-dir <DIR>) [--slots <N>] [--bigfile <DAT> --entry <INDEX>] [--top <N>] [--validate]";
    let (mut sra, mut sra_dir, mut slots, mut top, mut validate) =
        (None, None, None, None, false);
    let (mut bigfile, mut entry) = (None, None);
    let mut at = 0;
    while at < args.len() {
        match args[at].as_str() {
            "--validate" => {
                validate = true;
                at += 1;
            }
            token => {
                let Some(value) = args.get(at + 1).map(String::as_str) else {
                    return Err(usage.to_string());
                };
                match token {
                    "--sra" => sra = Some(value),
                    "--sra-dir" => sra_dir = Some(value),
                    "--bigfile" => bigfile = Some(value),
                    "--entry" => {
                        entry = Some(
                            value
                                .parse::<usize>()
                                .map_err(|_| format!("invalid value '{value}' for --entry: expected an integer"))?,
                        );
                    }
                    "--top" => {
                        let count = value.parse::<usize>().map_err(|_| usage.to_string())?;
                        if !(1..=64).contains(&count) {
                            return Err(format!(
                                "invalid value '{value}' for --top: expected an integer in 1..=64"
                            ));
                        }
                        top = Some(count);
                    }
                    "--slots" => {
                        let count = value.parse::<usize>().map_err(|_| usage.to_string())?;
                        if count == 0 {
                            return Err("--slots must be at least 1".to_string());
                        }
                        slots = Some(count);
                    }
                    _ => return Err(usage.to_string()),
                }
                at += 2;
            }
        }
    }
    if sra.is_some() == sra_dir.is_some() {
        return Err(usage.to_string());
    }
    if bigfile.is_some() != entry.is_some() {
        return Err("--bigfile and --entry must be given together".to_string());
    }
    if bigfile.is_some() && sra_dir.is_some() {
        return Err("--bigfile/--entry apply to one --sra file, not --sra-dir".to_string());
    }
    Ok(ClipMetricsInput {
        sra,
        sra_dir,
        slots,
        top: top.unwrap_or(clip_metrics::DEFAULT_TOP),
        validate,
        bigfile,
        entry,
    })
}

/// The largest slot count that decodes the most clips.
///
/// `.SRA` has no slot-count field, so this is a best-effort default only. It
/// can over-count trailing empty slots; pass `--slots <N>` when the model's
/// bone count is known. The validation gate always passes explicit counts.
const MAX_INFERRED_SLOTS: usize = 128;

fn infer_slot_count(bytes: &[u8]) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None;
    for slots in 1..=MAX_INFERRED_SLOTS {
        if let Ok(animation) = sra::SraAnimation::load(bytes.to_vec(), slots) {
            let clips = animation.clip_count();
            if best.is_none_or(|(best_clips, best_slots)| {
                clips > best_clips || (clips == best_clips && slots > best_slots)
            }) {
                best = Some((clips, slots));
            }
        }
    }
    best.map(|(_, slots)| slots)
}

/// Runtime-measured validation fixtures, keyed by `.SRA` stem.
///
/// These are the gate's expectations (`docs/notes/clip-label-store.md`), used
/// only to score the classifier. They never feed the classifier itself and are
/// not written anywhere.
fn validation_expectations(
    stem: &str,
) -> Option<(usize, &'static [(&'static str, usize)])> {
    match stem.to_ascii_uppercase().as_str() {
        "RAZIEL" => Some((
            66,
            &[
                ("idle", 0),
                ("walk", 2),
                ("jump_up", 35),
                ("fall", 36),
                ("land", 37),
            ],
        )),
        "SLUAGH" => Some((24, &[("idle", 8), ("walk", 1)])),
        _ => None,
    }
}

/// Resolve the frame `--animate` prints. An explicit `--frame` wins, then an
/// explicit `--time`; only when neither is present does the playback clock
/// apply (at tick 0, so the default frame is still the first palette frame).
fn animate_choice(
    frame: Option<usize>,
    time: Option<u16>,
    anim_fps: u32,
    anim_once: bool,
) -> Result<FrameChoice, String> {
    match (frame, time) {
        (Some(index), None) => Ok(FrameChoice::Index(index)),
        (None, Some(time)) => Ok(FrameChoice::Time(time)),
        (None, None) => Ok(FrameChoice::Playback {
            tick: 0,
            fps: anim_fps,
            policy: if anim_once {
                sra::PlaybackLoop::Once
            } else {
                sra::PlaybackLoop::Loop
            },
        }),
        (Some(_), Some(_)) => Err("--animate accepts --frame or --time, not both".to_string()),
    }
}

fn animate_input(args: &[String]) -> Result<AnimateInput<'_>, String> {
    let usage = "expected --animate --sra <FILE> --bigfile <DAT> --entry <INDEX> [--frame <N> | --time <T>] [--clip <N>] [--anim-fps <N>] [--anim-once]; or --animate --sra <FILE> (--bigfile <DAT> --entry <INDEX> | --slots <N>) --list-clips|--list-events|--rank-clips|--dump-unmapped <FILE> [--top <N>]";
    let (mut sra, mut dat, mut entry, mut frame, mut time, mut clip, mut dump_unmapped) =
        (None, None, None, None, None, None, None);
    let mut anim_fps = sra::ANIMATION_FPS;
    let mut anim_once = false;
    let mut list_clips = false;
    let mut list_events = false;
    let mut rank_clips = false;
    let mut top = None;
    let mut slots = None;
    let mut at = 0;
    while at < args.len() {
        match args[at].as_str() {
            "--anim-once" => {
                anim_once = true;
                at += 1;
            }
            "--list-clips" => {
                list_clips = true;
                at += 1;
            }
            "--list-events" => {
                list_events = true;
                at += 1;
            }
            "--rank-clips" => {
                rank_clips = true;
                at += 1;
            }
            token => {
                let Some(value) = args.get(at + 1).map(String::as_str) else {
                    return Err(usage.to_string());
                };
                match token {
                    "--sra" => sra = Some(value),
                    "--bigfile" => dat = Some(value),
                    "--entry" => {
                        entry = Some(value.parse::<usize>().map_err(|_| usage.to_string())?);
                    }
                    "--frame" => {
                        frame = Some(value.parse::<usize>().map_err(|_| usage.to_string())?);
                    }
                    "--time" => {
                        time = Some(value.parse::<u16>().map_err(|_| usage.to_string())?);
                    }
                    "--clip" => {
                        clip = Some(value.parse::<usize>().map_err(|_| usage.to_string())?);
                    }
                    "--dump-unmapped" => dump_unmapped = Some(value),
                    "--top" => {
                        let count = value.parse::<usize>().map_err(|_| usage.to_string())?;
                        if !(1..=64).contains(&count) {
                            return Err(format!(
                                "invalid value '{value}' for --top: expected an integer in 1..=64"
                            ));
                        }
                        top = Some(count);
                    }
                    "--slots" => {
                        let count = value.parse::<usize>().map_err(|_| usage.to_string())?;
                        if count == 0 {
                            return Err("--slots must be at least 1".to_string());
                        }
                        slots = Some(count);
                    }
                    "--anim-fps" => {
                        let fps = value
                            .parse::<u32>()
                            .map_err(|_| usage.to_string())?;
                        if !(1..=240).contains(&fps) {
                            return Err(format!(
                                "invalid value '{value}' for --anim-fps: expected an integer in 1..=240"
                            ));
                        }
                        anim_fps = fps;
                    }
                    _ => return Err(usage.to_string()),
                }
                at += 2;
            }
        }
    }
    // `--animate` needs an `.SRA`. Offline modes (`--list-clips`, `--rank-clips`,
    // `--dump-unmapped`) accept EITHER a model (`--bigfile` + `--entry`) OR an
    // explicit `--slots`, never both and never a frame selector. The decode mode
    // always needs the model.
    let Some(sra) = sra else {
        return Err(usage.to_string());
    };
    if dat.is_some() != entry.is_some() {
        return Err(usage.to_string());
    }
    let have_model = dat.is_some() && entry.is_some();
    let have_slots = slots.is_some();
    let offline = rank_clips || list_clips || list_events || dump_unmapped.is_some();
    if offline {
        if have_model == have_slots {
            return Err(usage.to_string());
        }
        if frame.is_some() || time.is_some() {
            return Err(usage.to_string());
        }
    } else if !have_model {
        return Err(usage.to_string());
    }
    Ok(AnimateInput {
        sra,
        dat,
        entry,
        frame,
        time,
        clip,
        list_clips,
        list_events,
        dump_unmapped,
        anim_fps,
        anim_once,
        rank_clips,
        top: top.unwrap_or(clip_rank::DEFAULT_TOP),
        slots,
    })
}

/// The `--list-clips` enumeration: one line per located packed table.
///
/// The tables carry no name or id, so the structural fields (file order, payload
/// record, record-relative offset, frame count, divisor, channel count, plane
/// flags and content fingerprint) are the whole identity a human can map a clip
/// by. The `sra` line also reports how the extended scan classified the file:
/// base tables, appended additional tables, dropped duplicates and rejected
/// header aliases.
fn clip_listing(animation: &sra::SraAnimation, sra_label: &str) -> String {
    let stats = animation.scan_stats();
    let mut lines = vec![format!(
        "sra clips={} slots={} base={} additional={} duplicates={} distinct={} rejected_aliases={} rejected_invalid={} ({sra_label})",
        animation.clip_count(),
        animation.slot_count(),
        stats.base_count,
        stats.additional_distinct,
        stats.additional_duplicates,
        stats.distinct_fingerprints,
        stats.rejected_aliases.len(),
        stats.rejected_invalid
    )];
    for clip in animation.clips() {
        let additional = if clip.additional { " additional=1" } else { "" };
        lines.push(format!(
            "clip index={} record={} offset={} frames={} divisor={} channels={} flags=0x{:02X} fp={} legacy={}{}",
            clip.index,
            clip.record,
            clip.offset,
            clip.frame_count,
            clip.divisor,
            clip.channel_count,
            clip.flags,
            clip.fingerprint_text(),
            clip.legacy_fingerprint_text(),
            additional
        ));
    }
    lines.join("\n")
}

/// The `--dump-unmapped` report: appended tables, dropped duplicates and the
/// rejected header aliases. Every line carries the frame count, divisor, stream
/// count and the 8-hex fingerprint hash, so a runtime probe can diff tables.
fn unmapped_report(animation: &sra::SraAnimation, sra_label: &str) -> String {
    let stats = animation.scan_stats();
    let mut lines = vec![format!(
        "unmapped sra={sra_label} clips={} base={} additional={} duplicates={} distinct={} rejected_aliases={} rejected_invalid={}",
        animation.clip_count(),
        stats.base_count,
        stats.additional_distinct,
        stats.additional_duplicates,
        stats.distinct_fingerprints,
        stats.rejected_aliases.len(),
        stats.rejected_invalid
    )];
    for clip in animation.clips().into_iter().filter(|clip| clip.additional) {
        lines.push(format!(
            "unmapped index={} record={} offset={} frames={} divisor={} channels={} fp={} legacy={}",
            clip.index,
            clip.record,
            clip.offset,
            clip.frame_count,
            clip.divisor,
            clip.channel_count,
            clip.fingerprint_text(),
            clip.legacy_fingerprint_text()
        ));
    }
    for rejected in &stats.rejected_aliases {
        lines.push(format!(
            "rejected kind=header-alias record={} offset={} frames={} divisor={} channels={}",
            rejected.record,
            rejected.offset,
            rejected.frame_count,
            rejected.divisor,
            rejected.channel_count
        ));
    }
    lines.join("\n")
}

fn write_unmapped_report(path: &Path, animation: &sra::SraAnimation, label: &str) -> std::io::Result<()> {
    std::fs::write(path, format!("{}\n", unmapped_report(animation, label)))
}

/// One located table that matched a probe fingerprint.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FingerprintHit {
    key: String,
    file: String,
    index: usize,
    record: usize,
    offset: usize,
    frames: usize,
    divisor: i16,
    channels: usize,
}

/// Result of enumerating one directory of `.SRA` files.
#[derive(Debug, Default)]
struct MatchScan {
    hits: Vec<FingerprintHit>,
    files_scanned: usize,
    files_skipped: usize,
}

/// Parse the labelling probe's `frame_count:divisor:hash` key.
///
/// Accepts an optional `fp=` prefix and a `u`/`i` decimal pair plus an 8-hex
/// hash. Any other token is not a fingerprint.
fn parse_fingerprint_key(token: &str) -> Option<String> {
    let token = token.strip_prefix("fp=").unwrap_or(token);
    let mut parts = token.split(':');
    let frames = parts.next()?.parse::<u16>().ok()?;
    let divisor = parts.next()?.parse::<i16>().ok()?;
    let hash = u32::from_str_radix(parts.next()?, 16).ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(format!("{frames}:{divisor}:{hash:08x}"))
}

/// Every distinct fingerprint key in a probe dump, preserving input order.
///
/// Blank lines and `#` comments are ignored; the first fingerprint-shaped
/// token on each line wins.
fn fingerprint_keys(text: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut keys = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(key) = line.split_whitespace().find_map(parse_fingerprint_key) {
            if seen.insert(key.clone()) {
                keys.push(key);
            }
        }
    }
    keys
}

/// Enumerate every `.SRA` in `dir` and index every located table's fingerprint.
fn scan_sra_directory(dir: &Path, slots: usize) -> Result<MatchScan, String> {
    let read = std::fs::read_dir(dir)
        .map_err(|error| format!("cannot read {}: {error}", file_label(dir)))?;
    let mut paths: Vec<PathBuf> = read
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("sra"))
        })
        .collect();
    paths.sort();
    let mut scan = MatchScan::default();
    for path in paths {
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => {
                scan.files_skipped += 1;
                continue;
            }
        };
        let animation = match sra::SraAnimation::load(bytes, slots) {
            Ok(animation) => animation,
            Err(_) => {
                scan.files_skipped += 1;
                continue;
            }
        };
        scan.files_scanned += 1;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        for clip in animation.clips() {
            scan.hits.push(FingerprintHit {
                key: clip.fingerprint_text(),
                file: name.clone(),
                index: clip.index,
                record: clip.record,
                offset: clip.offset,
                frames: clip.frame_count,
                divisor: clip.divisor,
                channels: clip.channel_count,
            });
        }
    }
    Ok(scan)
}

/// Build the matcher report. Returns the text plus located/absent key counts.
fn match_report(keys: &[String], scan: &MatchScan) -> (String, usize, usize) {
    const PER_KEY_LIMIT: usize = 8;
    let mut lines = Vec::new();
    let mut located = 0usize;
    let mut absent = 0usize;
    for key in keys {
        let matches: Vec<&FingerprintHit> = scan.hits.iter().filter(|hit| &hit.key == key).collect();
        if matches.is_empty() {
            absent += 1;
            lines.push(format!("match fp={key} absent"));
            continue;
        }
        located += 1;
        lines.push(format!("match fp={key} found={}", matches.len()));
        for hit in matches.iter().take(PER_KEY_LIMIT) {
            lines.push(format!(
                "  file={} record={} index={} offset={} frames={} divisor={} channels={}",
                hit.file, hit.record, hit.index, hit.offset, hit.frames, hit.divisor, hit.channels
            ));
        }
        if matches.len() > PER_KEY_LIMIT {
            lines.push(format!("  more={}", matches.len() - PER_KEY_LIMIT));
        }
    }
    lines.push(format!(
        "match summary files={} skipped={} fingerprints={} located={} absent={}",
        scan.files_scanned,
        scan.files_skipped,
        keys.len(),
        located,
        absent
    ));
    (lines.join("\n"), located, absent)
}

struct MatchInput<'a> {
    file: &'a str,
    dir: &'a str,
    out: Option<&'a str>,
    slots: usize,
}

fn match_input(args: &[String]) -> Result<MatchInput<'_>, String> {
    let usage = "expected --match-unmapped <FILE> --sra-dir <DIR> [--slots <N>] [--out <FILE>]";
    let (mut file, mut dir, mut out) = (None, None, None);
    let mut slots = 66usize;
    let mut at = 0;
    while at < args.len() {
        match args[at].as_str() {
            "--sra-dir" => {
                let Some(value) = args.get(at + 1).map(String::as_str) else {
                    return Err(usage.to_string());
                };
                dir = Some(value);
                at += 2;
            }
            "--slots" => {
                let Some(value) = args.get(at + 1).map(String::as_str) else {
                    return Err(usage.to_string());
                };
                slots = value.parse::<usize>().map_err(|_| usage.to_string())?;
                if !(1..=packed_channel::MAX_SLOT_COUNT).contains(&slots) {
                    return Err(format!(
                        "invalid value '{value}' for --slots: expected 1..={}",
                        packed_channel::MAX_SLOT_COUNT
                    ));
                }
                at += 2;
            }
            "--out" => {
                let Some(value) = args.get(at + 1).map(String::as_str) else {
                    return Err(usage.to_string());
                };
                out = Some(value);
                at += 2;
            }
            token if token.starts_with("--") => return Err(usage.to_string()),
            token => {
                if file.is_some() {
                    return Err(usage.to_string());
                }
                file = Some(token);
                at += 1;
            }
        }
    }
    match (file, dir) {
        (Some(file), Some(dir)) if slots > 0 => Ok(MatchInput {
            file,
            dir,
            out,
            slots,
        }),
        _ => Err(usage.to_string()),
    }
}

/// `--match-unmapped <FILE> --sra-dir <DIR> [--slots <N>]`: search every
/// `.SRA` in `DIR` for the probe fingerprints in `FILE`.
///
/// An absent fingerprint is a documented result (exit 0), not a failure: it
/// says the runtime table is not a static table in any scanned file.
fn run_match_unmapped(args: &[String]) -> ExitCode {
    let input = match match_input(args) {
        Ok(input) => input,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let text = match std::fs::read_to_string(input.file) {
        Ok(text) => text,
        Err(error) => {
            eprintln!(
                "error: cannot read {}: {error}",
                file_label(Path::new(input.file))
            );
            return ExitCode::from(1);
        }
    };
    let keys = fingerprint_keys(&text);
    if keys.is_empty() {
        eprintln!(
            "error: no frame_count:divisor:hash fingerprints in {}",
            file_label(Path::new(input.file))
        );
        return ExitCode::from(1);
    }
    let scan = match scan_sra_directory(Path::new(input.dir), input.slots) {
        Ok(scan) => scan,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(1);
        }
    };
    let (report, _, _) = match_report(&keys, &scan);
    if let Some(path) = input.out {
        if let Err(error) = std::fs::write(path, format!("{report}\n")) {
            eprintln!("error: cannot write {}: {error}", file_label(Path::new(path)));
            return ExitCode::from(1);
        }
    }
    outln!("{report}");
    ExitCode::SUCCESS
}

/// The pure core of `--animate`: one decoded frame, the slot poses it produces
/// and the same hierarchical skin the facing path uses. No window; the optional
/// playback clock is integer-only and tick-driven.
fn animate_report(
    model: &object::ObjectModel,
    animation: &sra::SraAnimation,
    clip: usize,
    sra_label: &str,
    choice: FrameChoice,
) -> Result<String, String> {
    let animation = &animation.clone().with_rest(model);
    let frame_count = animation
        .frame_count_of(clip)
        .map_err(|error| error.to_string())?;
    let frame = match choice {
        FrameChoice::Index(index) => {
            if index >= frame_count {
                return Err(format!(
                    "--frame {index} is outside the {frame_count}-frame table"
                ));
            }
            animation.decode_clip_index(clip, index)?
        }
        FrameChoice::Time(time) => animation.decode_clip_time(clip, time)?,
        FrameChoice::Playback { tick, fps, policy } => {
            animation.decode_clip_tick(clip, tick, sra::units_per_second_for_fps(fps), policy)?
        }
    };
    let poses = animation.poses(&frame);
    let parents: Vec<i16> = model
        .bones
        .iter()
        .map(|bone| if bone.parent == u16::MAX { -1 } else { bone.parent as i16 })
        .collect();
    let hierarchy = bone_hierarchy::BoneHierarchy::from_parents(parents);
    let positions = pose::skin_positions_hierarchical(model, &hierarchy, &poses)?;
    let rest = object::rest_positions(model);
    let moved = positions
        .iter()
        .zip(&rest)
        .filter(|(posed, rest)| posed != rest)
        .count();
    let mut angles = Vec::new();
    for (slot, angle) in frame.angles.iter().enumerate() {
        if angle.iter().any(|value| *value != 0.0) {
            angles.push(format!(
                "{slot}:{:.3},{:.3},{:.3}",
                angle[0], angle[1], angle[2]
            ));
            if angles.len() == 3 {
                break;
            }
        }
    }
    if angles.is_empty() {
        for (slot, angle) in frame.angles.iter().enumerate().take(3) {
            angles.push(format!(
                "{slot}:{:.3},{:.3},{:.3}",
                angle[0], angle[1], angle[2]
            ));
        }
    }
    let verts: Vec<String> = positions
        .iter()
        .take(3)
        .map(|position| {
            format!(
                "{:.3},{:.3},{:.3}",
                position[0], position[1], position[2]
            )
        })
        .collect();
    Ok(format!(
        "animate sra={} slots={} channels={} clip={} frame={}/{} angles={} moved={} verts={}",
        sra_label,
        animation.slot_count(),
        frame.channel_count,
        clip,
        frame.frame_index,
        frame.frame_count,
        angles.join(";"),
        moved,
        verts.join(";")
    ))
}

/// Render one decoded texture through the EXISTING window (CPU BC7 or
/// RGBA8 upload). Shared tail of single-file mode and `--show`.
fn show_texture(texture: &dds::LoadedTexture) -> Result<(), String> {
    match texture {
        dds::LoadedTexture::Rgba8(image) => {
            render::show_rgba8(image.width, image.height, &image.rgba8)
        }
        dds::LoadedTexture::Bc7(compressed) => {
            let image = dds::decode_bc7_to_rgba8(compressed);
            render::show_rgba8(image.width, image.height, &image.rgba8)
        }
    }
}

/// `--bigfile <path> --list | --show <selector>`: index the SR1PC
/// archive and show ONE archived DDS texture from process memory.
/// Corrupt input, unknown selectors, and non-DDS entries fail LOUD
/// (stderr + exit 1); extracted bytes are never written anywhere.
fn run_bigfile(args: &[String]) -> ExitCode {
    let Some(path_arg) = args.first() else {
        eprintln!("usage: soul-reaver-remaster-rs --bigfile <BIGFILE.DAT> --list");
        eprintln!("   or: soul-reaver-remaster-rs --bigfile <BIGFILE.DAT> --show <index|hash>");
        return ExitCode::from(1);
    };
    let path = Path::new(path_arg);
    match args.get(1).map(String::as_str) {
        Some("--list") if args.len() == 2 => {
            let entries = match bigfile::load_index(path) {
                Ok(entries) => entries,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(1);
                }
            };
            for (index, entry) in entries.iter().enumerate() {
                outln!(
                    "{index} {:08X} {} {}",
                    entry.name_hash, entry.offset, entry.length
                );
            }
            ExitCode::SUCCESS
        }
        Some("--show") if args.len() == 3 => {
            let entries = match bigfile::load_index(path) {
                Ok(entries) => entries,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(1);
                }
            };
            let selector = &args[2];
            let index = match bigfile::resolve_selector(&entries, selector) {
                Ok(index) => index,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(1);
                }
            };
            let entry = entries[index];
            let bytes = match bigfile::read_entry(path, &entry) {
                Ok(bytes) => bytes,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(1);
                }
            };
            if !dds::has_dds_magic(&bytes) {
                eprintln!(
                    "error: {}",
                    bigfile::BigfileError::NotDds(format!(
                        "entry {index} (hash {:08X}) is not a DDS texture (listed, not decoded)",
                        entry.name_hash
                    ))
                );
                return ExitCode::from(1);
            }
            let texture = match dds::decode_memory(&bytes) {
                Ok(texture) => texture,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(1);
                }
            };
            if let Err(e) = show_texture(&texture) {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: soul-reaver-remaster-rs --bigfile <BIGFILE.DAT> --list");
            eprintln!("   or: soul-reaver-remaster-rs --bigfile <BIGFILE.DAT> --show <index|hash>");
            eprintln!("`--list` prints the entry index (`index hash offset length` per line);");
            eprintln!("`--show` renders one DDS entry in a window (close/Esc exits 0).");
            ExitCode::from(1)
        }
    }
}

/// `--textures <path> --tlist`: a valid header and exact slot geometry
/// print the preserved header report plus one class line per slot and a
/// per-class footer (stdout, exit 0). `--tshow <i>` validates the selector,
/// reads exactly that one slot, and shows a `data` payload as raw 256x256
/// A1R5G5B5 converted to RGBA8 through the existing window (close/Esc exits
/// 0); `empty`/`zero` slots stay loud (exit 1) with no window.
/// The optional trailing `--map <TEX_HD.MAP>` pair adds the engine's slot
/// names (`--tlist`) or a name selector (`--tshow`); everything without it
/// stays byte-for-byte unchanged.
fn run_textures(args: &[String]) -> ExitCode {
    let Some(path_arg) = args.first() else {
        eprintln!("usage: soul-reaver-remaster-rs --textures <TEXTURES.BIG> --tlist");
        return ExitCode::from(1);
    };
    let path = Path::new(path_arg);
    let tlist = matches!(args.get(1).map(String::as_str), Some("--tlist") if args.len() == 2 || (args.len() == 4 && args.get(2).map(String::as_str) == Some("--map")));
    let tshow = matches!(args.get(1).map(String::as_str), Some("--tshow") if args.len() == 3 || (args.len() == 5 && args.get(3).map(String::as_str) == Some("--map")));
    if !tlist && !tshow {
        eprintln!("usage: soul-reaver-remaster-rs --textures <TEXTURES.BIG> --tlist");
        eprintln!("   or: soul-reaver-remaster-rs --textures <TEXTURES.BIG> --tlist --map <TEX_HD.MAP>");
        eprintln!("   or: soul-reaver-remaster-rs --textures <TEXTURES.BIG> --tshow <entry|name>");
        eprintln!("   or: soul-reaver-remaster-rs --textures <TEXTURES.BIG> --tshow <entry|name> --map <TEX_HD.MAP>");
        return ExitCode::from(1);
    }
    let map_arg = match (args.get(1).map(String::as_str), args.len()) {
        (Some("--tlist"), 4) => Some(Path::new(&args[3])),
        (Some("--tshow"), 5) => Some(Path::new(&args[4])),
        _ => None,
    };
    let layout = match textures::describe(path) {
        Ok(layout) => layout,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    let map_context = match map_arg {
        Some(map_path) => match load_map(map_path, path) {
            Ok(context) => Some(context),
            Err(message) => {
                eprintln!("error: {message}");
                return ExitCode::from(1);
            }
        },
        None => None,
    };
    if tlist {
        outln!("{}", layout.summary());
        let scan = match textures::scan_slots(path, &layout.header) {
            Ok(scan) => scan,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
        };
        let named = map_context.as_ref().map(|(bytes, group)| {
            let map = tex_hd_map::TextureMap::parse(bytes)
                .expect("map length was validated when the context was loaded");
            (map, *group)
        });
        return match list_report(&scan, named.as_ref()) {
            Ok(report) => {
                outln!("{report}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }
        };
    }
    let selector = &args[2];
    let index = match selector.parse::<usize>() {
        Ok(index) => index,
        Err(_) => {
            if let Some((bytes, group)) = map_context.as_ref() {
                let map = tex_hd_map::TextureMap::parse(bytes)
                    .expect("map length was validated when the context was loaded");
                match resolve_texture_name(
                    &map,
                    *group,
                    layout.header.entry_count,
                    path,
                    selector,
                ) {
                    Ok(index) => index,
                    Err(message) => {
                        eprintln!("error: {message}");
                        return ExitCode::from(1);
                    }
                }
            } else if tex_hd_map::TextureName::parse(selector).is_some() {
                eprintln!("error: texture names require --map <TEX_HD.MAP>");
                return ExitCode::from(1);
            } else {
                eprintln!(
                    "error: {}",
                    textures::TexturesError::SlotSelectorInvalid {
                        selector: selector.clone(),
                        count: layout.header.entry_count,
                    }
                );
                return ExitCode::from(1);
            }
        }
    };
    if index >= usize::from(layout.header.entry_count) {
        eprintln!(
            "error: {}",
            textures::TexturesError::SlotIndexOutOfRange {
                index,
                count: layout.header.entry_count,
            }
        );
        return ExitCode::from(1);
    }
    let name_suffix = match map_context.as_ref() {
        Some((bytes, group)) => {
            let map = tex_hd_map::TextureMap::parse(bytes)
                .expect("map length was validated when the context was loaded");
            let slot = match u16::try_from(index) {
                Ok(slot) => slot,
                Err(_) => {
                    eprintln!(
                        "error: {}",
                        tex_hd_map::MapError::SlotOutOfCapacity {
                            slot: u16::MAX,
                            group: *group
                        }
                    );
                    return ExitCode::from(1);
                }
            };
            match tshow_suffix(&map, *group, slot) {
                Ok(suffix) => suffix,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(1);
                }
            }
        }
        None => String::new(),
    };
    match textures::decode_slot_at(path, &layout.header, index as u16) {
        Ok((offset, rgba)) => {
            outln!(
                "slot {index} (offset {offset}) decoded: {}x{} A1R5G5B5 -> RGBA8; showing image{name_suffix}",
                slot_texture::WIDTH,
                slot_texture::HEIGHT,
            );
            match render::show_rgba8(
                slot_texture::WIDTH as u32,
                slot_texture::HEIGHT as u32,
                &rgba,
            ) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

/// Read and validate the explicit `--map` path, then select the block from
/// the container stem. Wrong length, unreadable files, and unknown stems are
/// loud; no implicit discovery happens anywhere.
fn load_map(
    map_path: &Path,
    container: &Path,
) -> Result<(Vec<u8>, tex_hd_map::Group), String> {
    let bytes = std::fs::read(map_path)
        .map_err(|e| format!("cannot read TEX_HD.MAP: {e}"))?;
    tex_hd_map::TextureMap::parse(&bytes).map_err(|e| e.to_string())?;
    let stem = container
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let group = tex_hd_map::Group::from_container_stem(&stem).ok_or_else(|| {
        format!(
            "cannot map names for '{}': expected TEXTURES.BIG, MOVIES.BIG, or BONUS.BIG",
            file_label(container)
        )
    })?;
    Ok((bytes, group))
}

/// Container name for messages (never an absolute install path).
fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// `--tlist` body: the preserved report, with `; names ...` appended to
/// each slot line when a map is present. Without a map this is exactly
/// `scan.report()`.
fn list_report(
    scan: &textures::SlotScan,
    named: Option<&(tex_hd_map::TextureMap<'_>, tex_hd_map::Group)>,
) -> Result<String, tex_hd_map::MapError> {
    let Some((map, group)) = named else {
        return Ok(scan.report());
    };
    let mut suffixes = Vec::with_capacity(scan.classes.len());
    for slot in 0..scan.classes.len() {
        let slot16 = u16::try_from(slot).unwrap_or(u16::MAX);
        let names = map.names(*group, slot16)?;
        suffixes.push(join_names(&names));
    }
    Ok(append_name_suffixes(&scan.report(), &suffixes))
}

/// Display form of one slot's names: deduped comma list, or `-` when the
/// row is all sentinel.
fn join_names(names: &[tex_hd_map::TextureName]) -> String {
    if names.is_empty() {
        return "-".to_string();
    }
    names
        .iter()
        .map(tex_hd_map::TextureName::display)
        .collect::<Vec<_>>()
        .join(",")
}

/// Append `; names <suffix>` to every per-slot line, leaving the addressing
/// line, summary, and footer untouched.
fn append_name_suffixes(report: &str, suffixes: &[String]) -> String {
    let mut out = String::with_capacity(report.len() + suffixes.len() * 16);
    let mut slot = 0usize;
    for (line_index, line) in report.lines().enumerate() {
        if line_index > 0 {
            out.push('\n');
        }
        out.push_str(line);
        if line.starts_with("slot ") {
            let suffix = suffixes.get(slot).map(String::as_str).unwrap_or("-");
            out.push_str("; names ");
            out.push_str(suffix);
            slot += 1;
        }
    }
    out
}

/// Resolve a `--tshow` texture-name selector to exactly one slot. Zero
/// matches and shared names are loud; the first match is never chosen
/// silently.
fn resolve_texture_name(
    map: &tex_hd_map::TextureMap<'_>,
    group: tex_hd_map::Group,
    slot_count: u16,
    container: &Path,
    selector: &str,
) -> Result<usize, String> {
    let name = tex_hd_map::TextureName::parse(selector).ok_or_else(|| {
        format!(
            "invalid texture name '{selector}': expected <id>_<sub>, M\\<id>_<sub>, or B\\<id>_<sub>"
        )
    })?;
    let matches = map.slots_for_name(group, slot_count, &name);
    match matches.as_slice() {
        [] => Err(format!(
            "texture name '{}' is not referenced by any slot in {}",
            name.display(),
            file_label(container)
        )),
        [only] => Ok(usize::from(*only)),
        many => {
            let shown = many
                .iter()
                .take(8)
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            Err(format!(
                "texture name '{}' is referenced by {} slots (e.g. {shown}); select one by index",
                name.display(),
                many.len()
            ))
        }
    }
}

/// `--tshow <index> --map` stdout suffix for one row.
fn tshow_suffix(
    map: &tex_hd_map::TextureMap<'_>,
    group: tex_hd_map::Group,
    slot: u16,
) -> Result<String, tex_hd_map::MapError> {
    let names = map.names(group, slot)?;
    Ok(format!("; names {}", join_names(&names)))
}

/// Distinguish a pose argument-shape error from the generic mesh usage
/// error. `--pose` is only valid directly after `--mesh <FILE.SRM>`.
fn parse_mesh_args(args: &[String]) -> Result<(&Path, Option<&str>), String> {
    match args {
        [path] => Ok((Path::new(path), None)),
        [path, flag, spec] if flag == "--pose" => Ok((Path::new(path), Some(spec.as_str()))),
        _ => Err(mesh_usage_error(args)),
    }
}

fn mesh_usage_error(args: &[String]) -> String {
    let usage = "usage: soul-reaver-remaster-rs --mesh <FILE.SRM> [--pose <bone>:<degrees>]";
    if args.iter().any(|a| a == "--pose") {
        if let Some(flag) = args
            .iter()
            .skip(1)
            .find(|a| is_mode_flag(a) && a.as_str() != "--pose")
        {
            return format!(
                "{usage}\nerror: --pose cannot be combined with {flag}; run one mode at a time"
            );
        }
    }
    format!(
        "{usage}\nerror: --mesh expects <FILE.SRM> or <FILE.SRM> --pose <bone>:<degrees>, got {} arg(s)",
        args.len()
    )
}

/// Refuse `--pose` anywhere except the mesh modes, before any file is opened
/// or any window is created. `--mesh` takes `<bone>:<degrees>`; `--object-mesh`
/// takes a pose file (one 13-float slot pose per bone).
fn pose_mode_conflict(args: &[String]) -> Option<String> {
    if args
        .first()
        .is_some_and(|a| a == "--mesh" || a == "--object-mesh")
        || !args.iter().any(|a| a == "--pose")
    {
        return None;
    }
    let other = args
        .iter()
        .skip(1)
        .find(|a| is_mode_flag(a))
        .or_else(|| args.first().filter(|a| is_mode_flag(a)));
    Some(match other {
        Some(flag) => format!(
            "error: --pose cannot be combined with {flag}; --pose is only valid as `--mesh <FILE.SRM> --pose <bone>:<degrees>` or `--object-mesh --bigfile <DAT> --entry <INDEX> --pose <FILE>`"
        ),
        None => "error: --pose is only valid as `--mesh <FILE.SRM> --pose <bone>:<degrees>` or `--object-mesh --bigfile <DAT> --entry <INDEX> --pose <FILE>`".to_string(),
    })
}

fn is_mode_flag(arg: &str) -> bool {
    matches!(
        arg,
        "--bigfile"
            | "--textures"
            | "--tlist"
            | "--tshow"
            | "--show"
            | "--list"
            | "--mesh-textured"
            | "--mesh-all"
            | "--tex-dir"
            | "--map"
            | "--audio"
            | "--alist"
            | "--wave"
            | "--out"
    )
}

/// Prepare the pose path shared by the CLI and its tests: refuse the
/// `extra > 0` class, parse the spec, map joints to mesh space, and apply
/// the one-bone blend. Returns the parsed spec for the stdout line.
fn prepare_pose(
    mesh: &srm::Mesh,
    spec: &str,
) -> Result<(pose::PoseSpec, pose::PoseOutcome), String> {
    mesh.poseable_bones().map_err(|e| e.to_string())?;
    let spec = pose::parse_spec(spec)?;
    let joints = pose::mesh_space_joints(&mesh.bones.joints);
    let outcome = pose::apply(
        &mesh.positions,
        &mesh.bone_indices,
        &mesh.bone_weights,
        &joints,
        spec,
    )?;
    Ok((spec, outcome))
}

/// `--mesh <FILE.SRM> [--pose <bone>:<degrees>]`: parse one SR1-remaster
/// mesh and show it as a flat-shaded auto-rotating solid. With `--pose`,
/// exactly one decoded `extra = 0` bone's weighted vertices are rotated
/// in mesh space before the existing render path. Any parse, class, or
/// pose failure is a loud stderr error + exit 1 with no window; Esc/window
/// close exits 0.
fn run_mesh(args: &[String]) -> ExitCode {
    run_mesh_with(args, |positions, indices, title| {
        // `.SRM` mesh: object-model local space, confirmed Z-up
        // (`docs/notes/object-up-axis.md`), the same vertical as the world.
        render::show_mesh(positions, indices, title, None, render::SceneUp::object_local())
    })
}

fn run_mesh_with(
    args: &[String],
    show: impl FnOnce(&[[f32; 3]], &[u32], &str) -> Result<(), String>,
) -> ExitCode {
    let (path, pose_spec) = match parse_mesh_args(args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(1);
        }
    };
    if !path.is_file() {
        eprintln!("error: no such file: {}", path.display());
        return ExitCode::from(1);
    }
    let mesh = match srm::load(path) {
        Ok(mesh) => mesh,
        Err(e) => {
            eprintln!("error: {}: {e}", path.display());
            return ExitCode::from(1);
        }
    };
    let (positions, pose_line) = match pose_spec {
        Some(spec) => match prepare_pose(&mesh, spec) {
            Ok((parsed, outcome)) => (
                outcome.positions,
                Some(format!(
                    "pose bone {}, {} deg, {} vertices moved",
                    parsed.bone, parsed.degrees, outcome.moved_vertices
                )),
            ),
            Err(e) => {
                eprintln!("error: {}: {e}", path.display());
                return ExitCode::from(1);
            }
        },
        None => (mesh.positions.clone(), None),
    };
    outln!(
        "{} vertices, {} triangles, skeleton: {} matrices, {} joints",
        mesh.positions.len(),
        mesh.indices.len() / 3,
        mesh.bones.matrices.len(),
        mesh.bones.joints.len()
    );
    if let Some(line) = pose_line {
        outln!("{line}");
    }
    let title = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    if let Err(e) = show(&positions, &mesh.indices, &title) {
        eprintln!("error: {}: {e}", path.display());
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

/// `--mesh-textured <FILE.SRM> --tex-dir <TEX>`: parse one SR1-remaster
/// mesh (positions + UVs + material indices + material records +
/// triangle indices), load the three DDS textures per material from
/// `<TEX>`, and show it textured and lit. Any parse/load failure is a
/// loud stderr error + exit 1 with no window; Esc/window close exits 0.
fn run_mesh_textured(args: &[String]) -> ExitCode {
    if args.len() != 3 || args[1] != "--tex-dir" {
        eprintln!("usage: soul-reaver-remaster-rs --mesh-textured <FILE.SRM> --tex-dir <TEX>");
        eprintln!(
            "error: --mesh-textured expects exactly <SRM> --tex-dir <TEX>, got {} arg(s)",
            args.len()
        );
        return ExitCode::from(1);
    }
    let srm_path = Path::new(&args[0]);
    let tex_dir = Path::new(&args[2]);
    if !srm_path.is_file() {
        eprintln!("error: no such file: {}", srm_path.display());
        return ExitCode::from(1);
    }
    if !tex_dir.is_dir() {
        eprintln!("error: no such directory: {}", tex_dir.display());
        return ExitCode::from(1);
    }
    let entry = match mesh_entry::load(srm_path, tex_dir) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("error: {}: {e}", srm_path.display());
            return ExitCode::from(1);
        }
    };
    outln!(
        "{} vertices, {} triangles, {} materials",
        entry.positions.len(),
        entry.indices.len() / 3,
        entry.materials.len()
    );
    if let Err(e) = render::show_mesh_textured(
        &entry.positions,
        &entry.uvs,
        &entry.indices,
        &entry.material_indices,
        &entry.materials,
        &entry.textures,
        &entry.title,
        None,
        // `.SRM` mesh: object-model local space, confirmed Z-up
        // (`docs/notes/object-up-axis.md`).
        render::SceneUp::object_local(),
    ) {
        eprintln!("error: {}: {e}", srm_path.display());
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

/// `--mesh-all <OBJECT_dir> --tex-dir <TEX>`: browse every `.SRM` in a
/// directory as a textured mesh gallery. ArrowLeft / ArrowRight step
/// (clamped, no wrap), unloadable entries are skipped LOUD, Esc / close
/// exits 0. Zero loadable entries exits 1 with no window.
fn run_mesh_all(args: &[String]) -> ExitCode {
    if args.len() != 3 || args[1] != "--tex-dir" {
        eprintln!("usage: soul-reaver-remaster-rs --mesh-all <OBJECT_dir> --tex-dir <TEX>");
        eprintln!(
            "error: --mesh-all expects exactly <OBJECT_dir> --tex-dir <TEX>, got {} arg(s)",
            args.len()
        );
        return ExitCode::from(1);
    }
    let obj_dir = Path::new(&args[0]);
    let tex_dir = Path::new(&args[2]);
    if !obj_dir.is_dir() {
        eprintln!("error: no such directory: {}", obj_dir.display());
        return ExitCode::from(1);
    }
    if !tex_dir.is_dir() {
        eprintln!("error: no such directory: {}", tex_dir.display());
        return ExitCode::from(1);
    }
    let entries = match srm::collect_srm_entries(obj_dir) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("error: {}: {e}", obj_dir.display());
            return ExitCode::from(1);
        }
    };
    outln!(
        "{} .SRM files in {}",
        entries.len(),
        obj_dir.display()
    );
    if let Err(e) = render::show_mesh_gallery(&entries, tex_dir) {
        eprintln!("error: {e}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

/// `--audio <FILE.SND> --alist` lists every wave; `--audio <FILE.SND>
/// --wave <n> --out <FILE.wav>` decodes exactly one wave to a scratch
/// WAV outside any git working tree. Anything else is a usage error.
fn run_audio(args: &[String]) -> ExitCode {
    let usage = || {
        eprintln!("usage: soul-reaver-remaster-rs --audio <FILE.SND> --alist");
        eprintln!(
            "   or: soul-reaver-remaster-rs --audio <FILE.SND> --wave <n> --out <FILE.wav>"
        );
    };
    let Some(snd_arg) = args.first() else {
        usage();
        return ExitCode::from(1);
    };
    let list = args.len() == 2 && args[1] == "--alist";
    let decode = args.len() == 5 && args[1] == "--wave" && args[3] == "--out";
    if !list && !decode {
        usage();
        return ExitCode::from(1);
    }
    let wave_index = if decode {
        match args[2].parse::<usize>() {
            Ok(index) => Some(index),
            Err(_) => {
                usage();
                return ExitCode::from(1);
            }
        }
    } else {
        None
    };

    let snd_path = Path::new(snd_arg);
    let track = track_name(snd_path);
    let snd_bytes = match std::fs::read(snd_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("audio: cannot read {}: {error}", snd_path.display());
            return ExitCode::from(1);
        }
    };
    let bank = match snd::Bank::parse(&snd_bytes) {
        Ok(bank) => bank,
        Err(error) => {
            eprintln!("audio: {error}");
            return ExitCode::from(1);
        }
    };
    let smp_path = snd_path.with_extension("SMP");
    let smp_bytes = match std::fs::read(&smp_path) {
        Ok(bytes) => bytes,
        Err(_) => {
            eprintln!(
                "audio: sibling sample bank not found: expected {}",
                smp_path.display()
            );
            return ExitCode::from(1);
        }
    };
    let body = match snd::bank_body(&smp_bytes) {
        Ok(body) => body,
        Err(error) => {
            eprintln!("audio: {error}");
            return ExitCode::from(1);
        }
    };
    let spans = match bank.spans(body.len()) {
        Ok(spans) => spans,
        Err(error) => {
            eprintln!("audio: {error}");
            return ExitCode::from(1);
        }
    };

    if list {
        outln!(
            "track {track} programs {} zones {} waves {} sequences {} bank {} sample-rate {} (chosen)",
            bank.programs(),
            bank.zones(),
            bank.waves(),
            bank.sequences(),
            bank.bank_version(),
            snd::PLAYBACK_RATE
        );
        for span in &spans {
            let info = match bank.info(body, span.index) {
                Ok(info) => info,
                Err(error) => {
                    eprintln!("audio: {error}");
                    return ExitCode::from(1);
                }
            };
            let loop_text = match (info.loop_start, info.loop_end) {
                (Some(start), Some(end)) => format!("{start}..{end}"),
                _ => "-".to_string(),
            };
            let duration = info.samples as f64 / f64::from(snd::PLAYBACK_RATE);
            outln!(
                "wave {} offset {} bytes {} frames {} samples {} duration {duration:.3}s loop {loop_text}",
                info.span.index,
                info.span.offset,
                info.span.len,
                info.frames,
                info.samples
            );
        }
        return ExitCode::SUCCESS;
    }

    let index = wave_index.expect("decode shape parsed the index");
    if index >= bank.waves() {
        eprintln!("audio: wave {index} out of range (0..{})", bank.waves());
        return ExitCode::from(1);
    }
    let pcm = match bank.decode(body, index) {
        Ok(pcm) => pcm,
        Err(error) => {
            eprintln!("audio: {error}");
            return ExitCode::from(1);
        }
    };
    let out_path = Path::new(&args[4]);
    let parent = out_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !parent.is_dir() {
        eprintln!(
            "audio: output directory does not exist: {}",
            parent.display()
        );
        return ExitCode::from(1);
    }
    if let Err(message) = wav::ensure_outside_git_tree(out_path) {
        eprintln!("audio: {message}");
        return ExitCode::from(1);
    }
    if let Err(error) = wav::write_mono_pcm16(out_path, &pcm, snd::PLAYBACK_RATE) {
        eprintln!("audio: cannot write {}: {error}", out_path.display());
        return ExitCode::from(1);
    }

    let peak = pcm.iter().map(|sample| sample.unsigned_abs()).max().unwrap_or(0);
    let sum_squares: f64 = pcm
        .iter()
        .map(|&sample| f64::from(sample) * f64::from(sample))
        .sum();
    let rms = if pcm.is_empty() {
        0.0
    } else {
        (sum_squares / pcm.len() as f64).sqrt()
    };
    let nonzero = pcm.iter().filter(|&&sample| sample != 0).count();
    let nonzero_pct = if pcm.is_empty() {
        0.0
    } else {
        nonzero as f64 * 100.0 / pcm.len() as f64
    };
    let duration = pcm.len() as f64 / f64::from(snd::PLAYBACK_RATE);
    outln!(
        "wrote {}: {track} wave {index}, {} samples @ {} Hz (chosen), {duration:.3}s, peak {peak}, rms {rms:.0}, nonzero {nonzero_pct:.1}%",
        out_path.display(),
        pcm.len(),
        snd::PLAYBACK_RATE
    );
    ExitCode::SUCCESS
}

/// `--music <SND> --out <OUT> [--seconds <N>] [--set <VAR>=<VALUE>@<SECONDS>]...`:
/// play a track through the original's music driver, as the game starts it
/// (sequence 0 in slot 0), and write the first seconds to a stereo `.wav`.
/// List a `.PMF` sound bank, or write one of its sounds to a `.wav`.
fn run_pmf(args: &[String]) -> ExitCode {
    let usage = || {
        eprintln!("usage: soul-reaver-remaster-rs --pmf <FILE.PMF> [--sound <N> --out <FILE.wav>]");
        ExitCode::from(1)
    };
    let Some(bank_arg) = args.first() else { return usage() };
    let (mut sound, mut out) = (None, None);
    for pair in args[1..].chunks(2) {
        let [flag, value] = pair else { return usage() };
        match flag.as_str() {
            "--sound" => match value.parse::<u16>() {
                Ok(number) => sound = Some(number),
                Err(_) => return usage(),
            },
            "--out" => out = Some(Path::new(value)),
            _ => return usage(),
        }
    }
    let sounds = std::fs::read(bank_arg).map_err(|error| format!("cannot read {bank_arg}: {error}")).and_then(|bytes| sfx::bank_sounds(&bytes));
    let sounds = match sounds {
        Ok(sounds) => sounds,
        Err(error) => {
            eprintln!("pmf: {error}");
            return ExitCode::from(1);
        }
    };
    match (sound, out) {
        (None, None) => {
            outln!("{bank_arg}: {} sounds", sounds.len());
            for sound in &sounds {
                let turns = sound.turns.map_or("none".to_string(), |(first, last)| format!("{first}..{last}"));
                outln!(
                    "sound {} wave {:#x} rate {} volume {} pan {} samples {} ({:.2}s) loop {turns}",
                    sound.number,
                    sound.wave,
                    sound.rate,
                    sound.volume,
                    sound.pan,
                    sound.samples.len(),
                    sound.samples.len() as f64 / f64::from(sound.rate.max(1))
                );
            }
            ExitCode::SUCCESS
        }
        (Some(number), Some(out_path)) => {
            let Some(sound) = sounds.iter().find(|sound| sound.number == number) else {
                eprintln!("pmf: no sound {number} in {bank_arg}");
                return ExitCode::from(1);
            };
            if let Err(error) = wav::ensure_outside_git_tree(out_path) {
                eprintln!("pmf: {error}");
                return ExitCode::from(1);
            }
            match wav::write_mono_pcm16(out_path, &sound.samples, sound.rate) {
                Ok(()) => {
                    outln!("wrote {}: sound {number}, {} samples @ {} Hz", out_path.display(), sound.samples.len(), sound.rate);
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("pmf: cannot write {}: {error}", out_path.display());
                    ExitCode::from(1)
                }
            }
        }
        _ => usage(),
    }
}

fn run_music(args: &[String]) -> ExitCode {
    let usage = || {
        eprintln!(
            "usage: soul-reaver-remaster-rs --music <FILE.SND> --out <FILE.wav> [--seconds <N>] [--set <VAR>=<VALUE>@<SECONDS>]..."
        );
        ExitCode::from(1)
    };
    let Some(snd_arg) = args.first() else { return usage() };
    let mut out = None;
    let mut seconds = 30.0f64;
    let mut sets: Vec<(usize, usize, u8)> = Vec::new();
    for pair in args[1..].chunks(2) {
        let [flag, value] = pair else { return usage() };
        match flag.as_str() {
            "--out" => out = Some(Path::new(value)),
            "--seconds" => match value.parse::<f64>() {
                Ok(value) if value > 0.0 && value <= 3600.0 => seconds = value,
                _ => return usage(),
            },
            "--set" => {
                let parsed = value.split_once('=').and_then(|(variable, rest)| {
                    let (number, at) = rest.split_once('@')?;
                    let at = at.parse::<f64>().ok().filter(|at| *at >= 0.0)?;
                    Some(((at * f64::from(spu::RATE)) as usize, variable.parse().ok()?, number.parse().ok()?))
                });
                match parsed {
                    Some(set @ (_, variable, _)) if variable < music::VARIABLES => sets.push(set),
                    _ => return usage(),
                }
            }
            _ => return usage(),
        }
    }
    let Some(out_path) = out else { return usage() };
    let snd_path = Path::new(snd_arg);
    let read = |path: &Path| std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()));
    let song = read(snd_path)
        .and_then(|snd| read(&snd_path.with_extension("SMP")).map(|smp| (snd, smp)))
        .and_then(|(snd, smp)| music::Song::parse(snd, &smp));
    let song = match song {
        Ok(song) => song,
        Err(error) => {
            eprintln!("music: {error}");
            return ExitCode::from(1);
        }
    };
    if let Err(message) = wav::ensure_outside_git_tree(out_path) {
        eprintln!("music: {message}");
        return ExitCode::from(1);
    }
    let sequences = song.sequences();
    let mut player = music::Music::default();
    player.load(0, std::sync::Arc::new(song));
    if !player.start(0, 0, 0) {
        eprintln!("music: the bank has no sequence 0");
        return ExitCode::from(1);
    }
    player.play(0);
    sets.sort_unstable();
    let total = (seconds * f64::from(spu::RATE)) as usize;
    let mut samples = Vec::with_capacity(total * 2);
    let mut pending = sets.iter().peekable();
    let mut ended = 0u8;
    for at in 0..total {
        while let Some(&(_, variable, value)) = pending.next_if(|(when, ..)| *when <= at) {
            player.variables[variable] = value;
        }
        samples.extend_from_slice(&player.next());
        ended |= player.take_ended();
    }
    if let Err(error) = wav::write_pcm16(out_path, &samples, spu::RATE, 2) {
        eprintln!("music: cannot write {}: {error}", out_path.display());
        return ExitCode::from(1);
    }
    let peak = samples.iter().map(|sample| sample.unsigned_abs()).max().unwrap_or(0);
    let squares: f64 = samples.iter().map(|&sample| f64::from(sample) * f64::from(sample)).sum();
    let rms = (squares / samples.len().max(1) as f64).sqrt();
    let tally = player.tally;
    let playing: Vec<String> = (0..music::SLOTS).filter(|&slot| player.playing(slot)).map(|slot| slot.to_string()).collect();
    outln!(
        "wrote {}: {} sequences, {seconds:.1}s stereo @ {} Hz, notes {}, dropped {}, jumps {}, variable writes {}, ended slots {ended:#06b}, playing slots [{}], peak {peak}, rms {rms:.0}",
        out_path.display(),
        sequences,
        spu::RATE,
        tally.notes,
        tally.dropped,
        tally.jumps,
        tally.variables,
        playing.join(" ")
    );
    ExitCode::SUCCESS
}

/// Read-only `--level-info` arm: one line per unit, then one per link.
fn run_level_info(args: &[String]) -> ExitCode {
    let result = match args {
        [path] if !path.starts_with('-') => level::read_path(Path::new(path)),
        _ => Err(level::LevelError::Usage("expected --level-info <path>")),
    };
    let units = match result {
        Ok(units) => units,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    for line in units.iter().flat_map(level::report_lines) {
        outln!("{line}");
    }
    ExitCode::SUCCESS
}

/// Read-only `--level-records` arm: per-unit block shape-class census.
/// Every unit is read before the first line is printed, so a failure on any
/// unit exits without partial output.
fn run_level_records(args: &[String]) -> ExitCode {
    let result = match args {
        [path] if !path.starts_with('-') => level::read_path(Path::new(path)),
        _ => Err(level::LevelError::Usage("expected --level-records <path>")),
    };
    let units = match result {
        Ok(units) => units,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    for line in units.iter().flat_map(level::record_lines) {
        outln!("{line}");
    }
    ExitCode::SUCCESS
}

/// Read-only `--level-structure` arm: header sanity, relocation-directory
/// integrity, and header offset slots. Any out-of-range entry fails the run.
fn run_level_structure(args: &[String]) -> ExitCode {
    let result: Result<Vec<Vec<String>>, level::LevelError> = match args {
        [path] if !path.starts_with('-') => level::read_path(Path::new(path))
            .and_then(|units| units.iter().map(level::structure_lines).collect()),
        _ => Err(level::LevelError::Usage("expected --level-structure <path>")),
    };
    match result {
        Ok(lines) => {
            for line in lines.iter().flatten() {
                outln!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

/// Read-only `--level-links` arm: per unit, the decoded link-table count and
/// one line per record. Prelude values print raw; no field is interpreted.
fn run_level_links(args: &[String]) -> ExitCode {
    let usage = "expected --level-links <path> or --level-links --bigfile <DAT> --entry <INDEX> or --level-links --bigfile <DAT> --group <PREFIX>";
    let result = level_input(args, usage).and_then(|input| match input {
        LevelInput::Path(path) => level::read_path(Path::new(path)),
        LevelInput::Entry { dat, index } => level::read_entry_links(Path::new(dat), index),
        LevelInput::Group { dat, prefix } => level::read_group_links(Path::new(dat), prefix),
    });
    let units = match result {
        Ok(units) => units,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    for line in units.iter().flat_map(level::link_lines) {
        outln!("{line}");
    }
    ExitCode::SUCCESS
}

/// Headless `--level-reach`: discover every archived `.PCM`, BFS the link graph
/// from `--start` (default `under1`), and print both group sets. `--names`
/// also lists the individual island units.
fn run_level_reach(args: &[String]) -> ExitCode {
    let usage = "expected --level-reach --bigfile <DAT> [--start <UNIT>] [--names]";
    let (mut dat, mut start, mut names) = (None, "under1".to_string(), false);
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--names" {
            names = true;
            index += 1;
            continue;
        }
        match (args[index].as_str(), args.get(index + 1).map(String::as_str)) {
            ("--bigfile", Some(value)) => dat = Some(value),
            ("--start", Some(value)) => start = value.to_string(),
            _ => {
                eprintln!("error: {usage}");
                return ExitCode::from(1);
            }
        }
        index += 2;
    }
    let Some(dat) = dat else {
        eprintln!("error: {usage}");
        return ExitCode::from(1);
    };
    match level::read_reach(Path::new(dat), &start) {
        Ok(report) => {
            for line in level::reach_lines(&report, &start, names) {
                outln!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

/// `--level-edit`: the level editor window (`docs/level-editor.md`).
fn run_level_edit(args: &[String]) -> ExitCode {
    let usage = "expected --level-edit --bigfile <DAT> [--textures <BIG>] [--experience <NAME|DIR>] [--unit <NAME>]";
    let (mut dat, mut textures, mut experience, mut unit) = (None, None, "plus", None);
    for pair in args.chunks(2) {
        match pair {
            [flag, value] if flag == "--bigfile" => dat = Some(Path::new(value)),
            [flag, value] if flag == "--textures" => textures = Some(PathBuf::from(value)),
            [flag, value] if flag == "--experience" => experience = value.as_str(),
            [flag, value] if flag == "--unit" => unit = Some(value.clone()),
            _ => {
                eprintln!("error: {usage}");
                return ExitCode::from(1);
            }
        }
    }
    let Some(dat) = dat else {
        eprintln!("error: {usage}");
        return ExitCode::from(1);
    };
    let options = editor::Options {
        dat: dat.to_path_buf(),
        // The game ships its textures beside the archive.
        textures: textures.unwrap_or_else(|| dat.with_file_name("TEXTURES.BIG")),
        folder: level_edit::Experience::folder(experience),
        unit,
    };
    match editor::window::run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
    }
}

/// Headless `--level-check`: what keeps the units of one set from being
/// playable (`docs/level-editor.md`).
fn run_level_check(args: &[String]) -> ExitCode {
    let usage = "expected --level-check --bigfile <DAT> [--set <cut|demo|archive>] [--experience <NAME|DIR>]";
    let (mut dat, mut set, mut experience) = (None, level_check::Set::Cut, None);
    for pair in args.chunks(2) {
        match pair {
            [flag, value] if flag == "--bigfile" => dat = Some(value.as_str()),
            [flag, value] if flag == "--experience" => match level_edit::Experience::open(value) {
                Ok(loaded) => experience = Some(loaded),
                Err(error) => {
                    eprintln!("error: {error}");
                    return ExitCode::from(1);
                }
            },
            [flag, value] if flag == "--set" && level_check::Set::parse(value).is_some() => {
                set = level_check::Set::parse(value).unwrap_or(set);
            }
            _ => {
                eprintln!("error: {usage}");
                return ExitCode::from(1);
            }
        }
    }
    let Some(dat) = dat else {
        eprintln!("error: {usage}");
        return ExitCode::from(1);
    };
    match level_check::run(Path::new(dat), set, experience.as_ref()) {
        Ok(lines) => {
            for line in lines {
                outln!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

enum LevelInput<'a> {
    Path(&'a str),
    Entry { dat: &'a str, index: usize },
    Group { dat: &'a str, prefix: &'a str },
}

/// Parse a loose `<path>` or the `--bigfile <DAT> --entry <INDEX>` pair.
/// Mixing one flag with a loose path, or omitting either flag, is a loud usage
/// error; an entry index must be a non-negative decimal integer.
fn level_input<'a>(
    args: &'a [String],
    usage: &'static str,
) -> Result<LevelInput<'a>, level::LevelError> {
    if !args.iter().any(|arg| arg == "--bigfile" || arg == "--entry" || arg == "--group") {
        let mut paths = Vec::new();
        let mut at = 0;
        while at < args.len() {
            match args[at].as_str() {
                "--objects" => at += 1,
                "--textures" if at + 1 < args.len() => at += 2,
                other => {
                    paths.push(other);
                    at += 1;
                }
            }
        }
        return match paths.as_slice() {
            [path] if !path.starts_with('-') => Ok(LevelInput::Path(path)),
            _ => Err(level::LevelError::Usage(usage)),
        };
    }
    let (mut dat, mut entry, mut group, mut index) = (None, None, None, 0);
    while index < args.len() {
        if args[index] == "--objects" {
            index += 1;
            continue;
        }
        if args[index] == "--textures" && index + 1 < args.len() {
            index += 2;
            continue;
        }
        let value = args.get(index + 1).map(String::as_str);
        match (args[index].as_str(), value) {
            ("--bigfile", Some(value)) => dat = Some(value),
            ("--entry", Some(value)) => entry = Some(value),
            ("--group", Some(value)) => group = Some(value),
            _ => return Err(level::LevelError::Usage(usage)),
        }
        index += 2;
    }
    if entry.is_some() && group.is_some() {
        return Err(level::LevelError::GroupWithEntry);
    }
    match (dat, entry, group) {
        (Some(dat), Some(raw), None) => {
            let index = raw
                .parse::<usize>()
                .map_err(|_| level::LevelError::Usage("expected --entry <index>"))?;
            Ok(LevelInput::Entry { dat, index })
        }
        (Some(dat), None, Some(prefix)) => Ok(LevelInput::Group { dat, prefix }),
        (Some(_), None, None) => Err(level::LevelError::ArchiveWithoutEntry),
        (None, _, Some(_)) => Err(level::LevelError::GroupWithoutArchive),
        _ => Err(level::LevelError::EntryWithoutArchive),
    }
}

/// Read-only `--level-geometry` arm: counts, offsets, vertex box and
/// face-index validation. A record or array outside the data region fails.
fn run_level_geometry(args: &[String]) -> ExitCode {
    let usage = "expected --level-geometry <path> or --level-geometry --bigfile <DAT> --entry <INDEX> or --level-geometry --bigfile <DAT> --group <PREFIX>";
    let input = level_input(args, usage);
    let prefix = match &input {
        Ok(LevelInput::Group { prefix, .. }) => Some((*prefix).to_string()),
        _ => None,
    };
    let result = input.and_then(|input| match input {
        LevelInput::Path(path) => level::read_geometry_path(Path::new(path)),
        LevelInput::Entry { dat, index } => level::read_entry_geometry(Path::new(dat), index),
        LevelInput::Group { dat, prefix } => level::read_group_geometry(Path::new(dat), prefix),
    });
    let rows = match result {
        Ok(rows) => rows,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    for (name, geometry) in &rows {
        for line in level::geometry_lines(name, geometry) {
            outln!("{line}");
        }
    }
    if let Some(prefix) = prefix {
        let vertices: u32 = rows.iter().map(|(_, geometry)| geometry.vertices).sum();
        let faces: u32 = rows.iter().map(|(_, geometry)| geometry.faces).sum();
        outln!("group {prefix} rooms={} vertices={vertices} faces={faces}", rows.len());
    }
    ExitCode::SUCCESS
}

/// Read-only `--level-objects` arm: per room, the object count and one line per
/// record. The archive arms reuse the same in-memory reader as the other level
/// modes; a group prints its object total.
fn run_level_objects(args: &[String]) -> ExitCode {
    let usage = "expected --level-objects <path> or --level-objects --bigfile <DAT> --entry <INDEX> or --level-objects --bigfile <DAT> --group <PREFIX>";
    let input = level_input(args, usage);
    let prefix = match &input {
        Ok(LevelInput::Group { prefix, .. }) => Some((*prefix).to_string()),
        _ => None,
    };
    let result = input.and_then(|input| match input {
        LevelInput::Path(path) => level::read_objects_path(Path::new(path)),
        LevelInput::Entry { dat, index } => level::read_entry_objects(Path::new(dat), index),
        LevelInput::Group { dat, prefix } => level::read_group_objects(Path::new(dat), prefix),
    });
    let rows = match result {
        Ok(rows) => rows,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    for (name, report) in &rows {
        for line in level::object_lines(name, report) {
            outln!("{line}");
        }
    }
    if let Some(prefix) = prefix {
        let objects: u32 = rows.iter().map(|(_, report)| report.count).sum();
        outln!("group {prefix} rooms={} objects={objects}", rows.len());
    }
    ExitCode::SUCCESS
}

/// `--param-census --bigfile <DAT>`: every placed record's per-instance
/// parameter list, counted per command (`docs/notes/monster-params.md`).
fn run_param_census(args: &[String]) -> ExitCode {
    let usage = "expected --param-census --bigfile <DAT>";
    let [flag, dat] = args else {
        eprintln!("error: {usage}");
        return ExitCode::from(1);
    };
    if flag != "--bigfile" {
        eprintln!("error: {usage}");
        return ExitCode::from(1);
    }
    let rows = match level::scan_archive_objects(Path::new(dat)) {
        Ok(rows) => rows,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let mut census = placed_census::ParamsCensus::default();
    for (_, report) in &rows {
        census.record_unit(report);
    }
    for line in census.render() {
        outln!("{line}");
    }
    ExitCode::SUCCESS
}

/// `--pe-read --dll <FILE> --va <HEX> [--count <N>]`: print 8-byte words of a
/// PE image at a virtual address (`docs/tools/reverse-engineering.md`).
fn run_pe_read(args: &[String]) -> ExitCode {
    let usage = "expected --pe-read --dll <FILE> --va <HEX> [--count <N>]";
    let (mut dll, mut va, mut count) = (None, None, 16usize);
    for pair in args.chunks(2) {
        match pair {
            [flag, value] if flag == "--dll" => dll = Some(value.as_str()),
            [flag, value] if flag == "--va" => {
                va = u64::from_str_radix(value.trim_start_matches("0x"), 16).ok();
            }
            [flag, value] if flag == "--count" => match value.parse::<usize>() {
                Ok(parsed) if (1..=4096).contains(&parsed) => count = parsed,
                _ => va = None,
            },
            _ => {
                eprintln!("error: {usage}");
                return ExitCode::from(1);
            }
        }
    }
    let (Some(dll), Some(va)) = (dll, va) else {
        eprintln!("error: {usage}");
        return ExitCode::from(1);
    };
    let bytes = match std::fs::read(dll) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(3);
        }
    };
    let Some(image) = pe_read::PeImage::parse(&bytes) else {
        eprintln!("error: not a PE32+ image");
        return ExitCode::from(2);
    };
    for line in image.words(&bytes, va, count) {
        outln!("{line}");
    }
    ExitCode::SUCCESS
}

/// `--flag-census --bigfile <DAT> [--name <NAME>]`: a read-only, deterministic
/// census of every placed record's `flags` word. It reports distinct values,
/// per-name constancy and the name x bit cross-tab; it never interprets a bit.
/// `--name` appends one line per matching record so a varying bit can be traced
/// to concrete placements.
fn run_flag_census(args: &[String]) -> ExitCode {
    let usage = "expected --flag-census --bigfile <DAT> [--name <NAME>]";
    let mut dat = None;
    let mut wanted = None;
    let mut index = 0;
    while index < args.len() {
        let value = args.get(index + 1).map(String::as_str);
        match (args[index].as_str(), value) {
            ("--bigfile", Some(value)) => dat = Some(value),
            ("--name", Some(value)) => wanted = Some(value),
            _ => {
                eprintln!("error: {usage}");
                return ExitCode::from(1);
            }
        }
        index += 2;
    }
    let Some(dat) = dat else {
        eprintln!("error: {usage}");
        return ExitCode::from(1);
    };
    let rows = match level::scan_archive_objects(Path::new(dat)) {
        Ok(rows) => rows,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let mut census = placed_census::FlagsCensus::new();
    for (unit, report) in &rows {
        census.record_unit(unit, report);
    }
    for line in census.render() {
        outln!("{line}");
    }
    if let Some(wanted) = wanted {
        for (unit, report) in &rows {
            for object in &report.objects {
                if object.name == wanted {
                    outln!(
                        "record name={} unit={} pos={},{},{} type={} archetype={} instance={} flags={:#010x}",
                        object.name,
                        unit,
                        object.position[0],
                        object.position[1],
                        object.position[2],
                        object.object_type,
                        object.archetype,
                        object.instance_id,
                        object.flags
                    );
                }
            }
        }
    }
    ExitCode::SUCCESS
}

/// `--level-render` arm: one `.PCM` unit through the existing mesh viewer.
/// The geometry line prints before the window opens. `--objects` appends one
/// small cube per object to the same buffers.
fn run_level_render(args: &[String]) -> ExitCode {
    let usage = "expected --level-render <path> or --level-render --bigfile <DAT> --entry <INDEX> or --level-render --bigfile <DAT> --group <PREFIX>";
    let markers = args.iter().any(|arg| arg == "--objects");
    if let Some(bank_path) = args
        .iter()
        .position(|arg| arg == "--textures")
        .and_then(|at| args.get(at + 1))
    {
        return run_level_render_textured(args, usage, markers, bank_path);
    }
    let input = level_input(args, usage);
    let mut resolver = match &input {
        Ok(LevelInput::Entry { dat, .. }) | Ok(LevelInput::Group { dat, .. }) if markers => {
            match object::ModelResolver::load(Path::new(dat)) {
                Ok(resolver) => Some(resolver),
                Err(error) => {
                    eprintln!("error: {error}");
                    return ExitCode::from(error.exit_code());
                }
            }
        }
        _ => None,
    };
    let result = input.and_then(|input| {
        let mut source = |name: &str| resolver.as_mut().and_then(|resolver| resolver.mesh(name));
        match input {
            LevelInput::Path(path) => level::read_room_mesh(Path::new(path), markers),
            LevelInput::Entry { dat, index } => level::read_entry_room_mesh(
                Path::new(dat), index, markers, Some(&mut source),
            ),
            LevelInput::Group { dat, prefix } => level::read_group_room_mesh(
                Path::new(dat), prefix, markers, Some(&mut source),
            ),
        }
    });
    let (name, mesh) = match result {
        Ok(unit) => unit,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    if markers {
        outln!(
            "objects {} ({} meshes, {} markers)",
            mesh.objects.total, mesh.objects.meshes, mesh.objects.markers
        );
    }
    outln!(
        "level {name} vertices={} faces={} showing room geometry",
        mesh.vertices.len(), mesh.indices.len() / 3
    );
    let title = format!("level {name}");
    // Room geometry is CONFIRMED Z-up world space. `--objects` also appends
    // placed object models, whose local up is confirmed Z too, so they are
    // translated to their world record position without any rotation. The scene
    // as a whole is world space, so the camera is Z-up.
    if let Err(error) = render::show_mesh(
        &mesh.vertices,
        &mesh.indices,
        &title,
        mesh.spawn,
        render::SceneUp::world(),
    ) {
        eprintln!("error: {error}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

/// `--level-render --textures`: room geometry is drawn per face from the
/// room's `+0x34` records, exactly like an object model. `--objects` also
/// textures placed models; markers and unresolved room faces stay flat.
fn run_level_render_textured(
    args: &[String],
    usage: &'static str,
    markers: bool,
    bank_path: &str,
) -> ExitCode {
    let input = level_input(args, usage);
    let mut resolver = match &input {
        Ok(LevelInput::Entry { dat, .. }) | Ok(LevelInput::Group { dat, .. }) if markers => {
            match object::ModelResolver::load(Path::new(dat)) {
                Ok(resolver) => Some(resolver),
                Err(error) => {
                    eprintln!("error: {error}");
                    return ExitCode::from(error.exit_code());
                }
            }
        }
        _ => None,
    };
    let bank = match object_texture::PageBank::open(Path::new(bank_path)) {
        Ok(bank) => bank,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(2);
        }
    };
    let result = input.and_then(|input| {
        let mut source = |name: &str| resolver.as_mut().and_then(|resolver| resolver.textured(name));
        match input {
            LevelInput::Path(path) => level::read_room_mesh_textured(Path::new(path), markers),
            LevelInput::Entry { dat, index } => level::read_entry_room_mesh_textured(
                Path::new(dat), index, markers, Some(&mut source),
            ),
            LevelInput::Group { dat, prefix } => level::read_group_room_mesh_textured(
                Path::new(dat), prefix, markers, Some(&mut source),
            ),
        }
    });
    let (name, mesh) = match result {
        Ok(unit) => unit,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let (materials, textures) = match object_texture::scene(&bank, &mesh.pages) {
        Ok(scene) => scene,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(2);
        }
    };
    if markers {
        outln!(
            "objects {} ({} meshes, {} markers)",
            mesh.objects.total, mesh.objects.meshes, mesh.objects.markers
        );
    }
    outln!(
        "level {name} vertices={} faces={} pages={} textured_faces={} unresolved_faces={} showing textured room{}",
        mesh.vertices.len(),
        mesh.indices.len() / 3,
        mesh.pages.len(),
        mesh.textured_faces,
        mesh.unresolved_faces,
        if markers { " and objects" } else { "" }
    );
    let title = format!("level {name}");
    // Same mixed scene as the flat path: confirmed Z-up rooms plus placed
    // object models translated (not rotated) to world positions.
    if let Err(error) = render::show_mesh_textured(
        &mesh.vertices,
        &mesh.uvs,
        &mesh.indices,
        &mesh.material_indices,
        &materials,
        &textures,
        &title,
        mesh.spawn,
        render::SceneUp::world(),
    ) {
        eprintln!("error: {error}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

/// `--object-mesh` arm: one archived object container rendered through the
/// existing mesh viewer. With `--textures`, the same container is drawn with
/// its bank pages through the existing textured pipeline. Refusals happen
/// before any window is created.
fn run_object_mesh(args: &[String]) -> ExitCode {
    if args.iter().any(|arg| arg == "--textures") {
        return run_object_mesh_textured(args);
    }
    run_object_mesh_with(args, |positions, indices, title| {
        // Archived object container: object-model local space, confirmed Z-up
        // (`docs/notes/object-up-axis.md`), the same vertical as the world.
        render::show_mesh(positions, indices, title, None, render::SceneUp::object_local())
    })
}

/// `--pose` routes the archived, bone-local vertices through the skinning path
/// instead of the plain rest translation (see [`pose::skin_positions`]).
fn run_object_mesh_with(
    args: &[String],
    render: impl Fn(&[[f32; 3]], &[u32], &str) -> Result<(), String>,
) -> ExitCode {
    let usage = "expected --object-mesh --bigfile <DAT> --entry <INDEX> [--pose <FILE>] [--hierarchy] [--bounds]";
    let (dat, index, pose_file, hierarchical, bounds_only) = match object_input(args, usage) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let bytes = match object::read_entry_bytes(Path::new(dat), index) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let model = match object::parse_object(&bytes) {
        Ok(model) => model,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let positions = match (pose_file, hierarchical) {
        (None, false) => object::rest_positions(&model),
        (None, true) => {
            eprintln!("error: --hierarchy needs a --pose <FILE>");
            return ExitCode::from(1);
        }
        (Some(path), false) => match posed_positions(&model, Path::new(path)) {
            Ok(positions) => positions,
            Err(message) => {
                eprintln!("error: {message}");
                return ExitCode::from(1);
            }
        },
        (Some(path), true) => match posed_positions_hierarchical(&model, &bytes, Path::new(path)) {
            Ok(positions) => positions,
            Err(message) => {
                eprintln!("error: {message}");
                return ExitCode::from(1);
            }
        },
    };
    let indices = object::polygon_indices(&model);
    outln!("object {} vertices={} faces={}", model.name, positions.len(), indices.len() / 3);
    if bounds_only {
        if let Some((minimum, maximum)) = pose::bounds(&positions) {
            outln!(
                "bounds min=({},{},{}) max=({},{},{})",
                minimum[0], minimum[1], minimum[2],
                maximum[0], maximum[1], maximum[2]
            );
        }
        return ExitCode::SUCCESS;
    }
    let title = format!("object {}", model.name);
    match render(&positions, &indices, &title) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
    }
}

/// Read, parse and skin one archived object container with a pose file. The
/// printed bounds are the runtime witness for the deformation: they equal the
/// rest-pose bounds for an identity pose and change for a rotation or
/// translation. No window has been created yet when this line is emitted.
fn posed_positions(model: &object::ObjectModel, path: &Path) -> Result<Vec<[f32; 3]>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read pose file {}: {error}", path.display()))?;
    let poses = pose::parse_pose_lines(&text)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let positions = pose::skin_positions(model, &poses);
    let moved = pose::skin(model, &poses)
        .iter()
        .zip(pose::skin(model, &[]))
        .filter(|(posed, rest)| posed.0 != rest.0)
        .count();
    if let Some((minimum, maximum)) = pose::bounds(&positions) {
        outln!(
            "pose bones={} supplied={} moved={} bbox min=({},{},{}) max=({},{},{})",
            model.bones.len(),
            poses.len(),
            moved,
            minimum[0], minimum[1], minimum[2],
            maximum[0], maximum[1], maximum[2]
        );
    }
    Ok(positions)
}

/// `--pose --hierarchy`: compose the descriptor parent tree and skin each bone
/// with its composed world matrix. The printed line names the validated tree
/// and the resulting bounds; a missing tree or a structurally invalid one is a
/// loud error before any window opens.
fn posed_positions_hierarchical(
    model: &object::ObjectModel,
    entry_bytes: &[u8],
    path: &Path,
) -> Result<Vec<[f32; 3]>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read pose file {}: {error}", path.display()))?;
    let poses = pose::parse_pose_lines(&text)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let base = slot_descriptor::locate_descriptor_array(entry_bytes, model.bones.len())
        .ok_or_else(|| format!("no per-slot descriptor array for {} bones", model.bones.len()))?;
    let descriptors =
        slot_descriptor::parse_descriptor_array(entry_bytes, base, model.bones.len())
            .ok_or("the per-slot descriptor array is truncated")?;
    let raw = bone_hierarchy::BoneHierarchy::from_descriptors(&descriptors);
    let hierarchy = raw
        .validate()
        .map_err(|error| format!("bone hierarchy: {error}"))?;
    let positions = pose::skin_positions_hierarchical(model, &raw, &poses)?;
    let rest = object::rest_positions(model);
    let moved = positions.iter().zip(&rest).filter(|(posed, rest)| posed != rest).count();
    if let Some((minimum, maximum)) = pose::bounds(&positions) {
        outln!(
            "hierarchy bones={} root={} depth={} topological={} supplied={} moved={} bbox min=({},{},{}) max=({},{},{})",
            hierarchy.len(),
            hierarchy.root(),
            hierarchy.depth(),
            hierarchy.topological(),
            poses.len(),
            moved,
            minimum[0], minimum[1], minimum[2],
            maximum[0], maximum[1], maximum[2]
        );
    }
    Ok(positions)
}

/// `--bigfile <DAT> --entry <INDEX> --textures <BIG>`, in any order.
fn object_textured_input<'a>(
    args: &'a [String],
    usage: &'static str,
) -> Result<(&'a str, usize, &'a str), object::ObjectError> {
    let (mut dat, mut index, mut textures) = (None, None, None);
    let mut at = 0;
    while at + 1 < args.len() {
        match args[at].as_str() {
            "--bigfile" => dat = Some(args[at + 1].as_str()),
            "--textures" => textures = Some(args[at + 1].as_str()),
            "--entry" => {
                index = Some(
                    args[at + 1].parse().map_err(|_| object::ObjectError::Usage(usage))?,
                )
            }
            _ => return Err(object::ObjectError::Usage(usage)),
        }
        at += 2;
    }
    match (dat, index, textures, at == args.len()) {
        (Some(dat), Some(index), Some(textures), true) => Ok((dat, index, textures)),
        _ => Err(object::ObjectError::Usage(usage)),
    }
}

/// `--object-mesh --textures`: decode each used bank page and feed the
/// per-face UV mesh into the existing textured pipeline. One line reports the
/// page count and the first face's texels before the window opens.
fn run_object_mesh_textured(args: &[String]) -> ExitCode {
    let usage = "expected --object-mesh --bigfile <DAT> --entry <INDEX> --textures <TEXTURES.BIG>";
    let (dat, index, bank_path) = match object_textured_input(args, usage) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let model = match object::read_entry(Path::new(dat), index) {
        Ok(model) => model,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let bank = match object_texture::PageBank::open(Path::new(bank_path)) {
        Ok(bank) => bank,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(2);
        }
    };
    let mesh = object::textured_mesh(&model);
    let (materials, textures) = match object_texture::scene(&bank, &mesh.pages) {
        Ok(scene) => scene,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(2);
        }
    };
    outln!(
        "object {} faces={} textured={} pages={}",
        model.name,
        mesh.indices.len() / 3,
        model.textures.iter().filter(|texture| texture.is_some()).count(),
        mesh.pages.len()
    );
    if let Some(record) = model.textures.iter().flatten().next() {
        let slot = mesh.pages.iter().position(|entry| entry & object::TEXTURE_PAGE_MASK == record.page).unwrap_or(0) + 1;
        let diffuse = &textures[slot].diffuse.rgba8;
        let rgb: Vec<String> = (0..3)
            .map(|corner| {
                let [r, g, b, _] =
                    object_texture::sample(diffuse, record.uvs[corner][0], record.uvs[corner][1]);
                format!("{r},{g},{b}")
            })
            .collect();
        outln!(
            "texture page={} uvs=({},{}) ({},{}) ({},{}) rgb=({}) ({}) ({})",
            record.page,
            record.uvs[0][0], record.uvs[0][1],
            record.uvs[1][0], record.uvs[1][1],
            record.uvs[2][0], record.uvs[2][1],
            rgb[0], rgb[1], rgb[2]
        );
    }
    let title = format!("object {}", model.name);
    if let Err(error) = render::show_mesh_textured(
        &mesh.positions,
        &mesh.uvs,
        &mesh.indices,
        &mesh.material_indices,
        &materials,
        &textures,
        &title,
        None,
        // Archived object container: object-model local space, confirmed Z-up
        // (`docs/notes/object-up-axis.md`).
        render::SceneUp::object_local(),
    ) {
        eprintln!("error: {error}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn run_actor_census(args: &[String]) -> ExitCode {
    let usage = "expected --actor-census --bigfile <DAT> [--objects-dir <DIR>]";
    let (dat, directory) = match actor_census_input(args, usage) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let mut rows: Vec<Row> = Vec::new();
    let outcome = census_bigfile(dat, &mut rows)
        .and_then(|()| directory.map_or(Ok(()), |directory| census_directory(directory, &mut rows)));
    if let Err(error) = outcome {
        eprintln!("error: {error}");
        let code = if matches!(error, object::ObjectError::ArchiveUnreadable(_)) { 3 } else { error.exit_code() };
        return ExitCode::from(code);
    }
    rows.sort_by(|left, right| match (left.0, right.0) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => left.1.cmp(&right.1),
    });
    let (mut distinct, mut entries) = (BTreeSet::new(), 0);
    for (index, name, block, attributes) in &rows {
        outln!("{}", actor::census_line(name, *index, block));
        // The variant records the AI reads (`docs/notes/monster-params.md` §6).
        if let Some(attributes) = attributes {
            for line in attributes.lines(name).iter().skip(1) {
                outln!("{line}");
            }
        }
        if block.entry_array == actor::EntryArrayKind::Clean {
            entries += block.entries.len();
            distinct.extend(block.entries.iter().map(|entry| entry.id));
        }
    }
    outln!("{}", actor::census_summary(rows.len(), entries, distinct.len()));
    ExitCode::SUCCESS
}

type Row = (Option<usize>, String, actor::ActorBlock, Option<monster_data::MonsterAttributes>);

fn push_actor(dat: Option<&Path>, bytes: &[u8], index: Option<usize>, rows: &mut Vec<Row>) -> Result<(), object::ObjectError> {
    let Some(block) = actor::parse_actor_block(bytes)? else { return Ok(()) };
    if block.kind != actor::ActorKind::Monster {
        return Ok(());
    }
    let model = object::parse_object(bytes)?;
    let monster = monster_data::MonsterAttributes::parse(bytes).map(|monster| monster.with_eye(bytes));
    let monster = match dat {
        Some(dat) => monster.map(|monster| monster.with_moves(dat, bytes, &model)),
        None => monster,
    };
    rows.push((index, model.name, block, monster));
    Ok(())
}

fn census_bigfile(dat: &str, rows: &mut Vec<Row>) -> Result<(), object::ObjectError> {
    let entries = bigfile::load_index(Path::new(dat)).map_err(|error| object::ObjectError::ArchiveUnreadable(error.to_string()))?;
    for index in 0..entries.len() {
        push_actor(Some(Path::new(dat)), &object::read_entry_bytes(Path::new(dat), index)?, Some(index), rows)?;
    }
    Ok(())
}

fn census_directory(directory: &str, rows: &mut Vec<Row>) -> Result<(), object::ObjectError> {
    let mut files = Vec::new();
    let mut stack = vec![PathBuf::from(directory)];
    while let Some(current) = stack.pop() {
        for entry in std::fs::read_dir(&current).map_err(|error| object::ObjectError::ArchiveUnreadable(error.to_string()))? {
            let path = entry.map_err(|error| object::ObjectError::ArchiveUnreadable(error.to_string()))?.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pcm")) {
                files.push(path);
            }
        }
    }
    files.sort();
    for path in files {
        push_actor(None, &std::fs::read(&path).map_err(|error| object::ObjectError::ArchiveUnreadable(error.to_string()))?, None, rows)?;
    }
    Ok(())
}

fn actor_census_input<'a>(args: &'a [String], usage: &'static str) -> Result<(&'a str, Option<&'a str>), object::ObjectError> {
    let (mut dat, mut directory) = (None, None);
    let mut at = 0;
    while at < args.len() {
        let value = || args.get(at + 1).map(String::as_str).ok_or(object::ObjectError::Usage(usage));
        match args[at].as_str() {
            "--bigfile" => dat = Some(value()?),
            "--objects-dir" => directory = Some(value()?),
            _ => return Err(object::ObjectError::Usage(usage)),
        }
        at += 2;
    }
    dat.map(|dat| (dat, directory)).ok_or(object::ObjectError::Usage(usage))
}

struct BestiaryInput<'a> {
    dat: &'a str,
    objects_dir: Option<&'a str>,
    json: bool,
}

fn actor_bestiary_input<'a>(
    args: &'a [String],
    usage: &'static str,
) -> Result<BestiaryInput<'a>, object::ObjectError> {
    let (mut dat, mut objects_dir, mut json) = (None, None, false);
    let mut at = 0;
    while at < args.len() {
        match args[at].as_str() {
            "--json" => {
                json = true;
                at += 1;
            }
            token => {
                let value = args
                    .get(at + 1)
                    .map(String::as_str)
                    .ok_or(object::ObjectError::Usage(usage))?;
                match token {
                    "--bigfile" => dat = Some(value),
                    "--objects-dir" => objects_dir = Some(value),
                    _ => return Err(object::ObjectError::Usage(usage)),
                }
                at += 2;
            }
        }
    }
    dat.map(|dat| BestiaryInput { dat, objects_dir, json })
        .ok_or(object::ObjectError::Usage(usage))
}

/// Distinct actor types from the census: name, container index and bone count.
/// A duplicate name keeps its lowest entry so the table stays deterministic.
fn bestiary_actors(dat: &Path) -> Result<Vec<(String, usize, usize)>, object::ObjectError> {
    let entries = bigfile::load_index(dat)
        .map_err(|error| object::ObjectError::ArchiveUnreadable(error.to_string()))?;
    let mut by_name: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for index in 0..entries.len() {
        let bytes = object::read_entry_bytes(dat, index)?;
        let Some(block) = actor::parse_actor_block(&bytes)? else { continue };
        if block.kind != actor::ActorKind::Monster {
            continue;
        }
        let model = object::parse_object(&bytes)?;
        by_name.entry(model.name).or_insert((index, model.bones.len()));
    }
    let mut actors: Vec<(String, usize, usize)> =
        by_name.into_iter().map(|(name, (entry, bones))| (name, entry, bones)).collect();
    actors.sort_by_key(|(_, entry, _)| *entry);
    Ok(actors)
}

/// Decode one `.SRA` with the model's bone count. Any failure to produce a clip
/// table is the documented `no-table` outcome, never a guess.
fn bestiary_outcome(path: &Path, bones: usize) -> bestiary::SraOutcome {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("warning: cannot read {}: {error}", file_label(path));
            return bestiary::SraOutcome::NoTable;
        }
    };
    let Ok(animation) = sra::SraAnimation::load(bytes, bones) else {
        return bestiary::SraOutcome::NoTable;
    };
    match clip_metrics::analyze_animation(&animation) {
        Ok(report) => bestiary::SraOutcome::Decoded(report),
        Err(_) => bestiary::SraOutcome::NoTable,
    }
}

/// Best-effort placement scan over the level units the archive index declares.
/// Returns `(actor -> sorted units, units scanned, units that failed to read)`.
fn bestiary_sites(
    dat: &Path,
    actor_names: &BTreeSet<String>,
) -> Result<(BTreeMap<String, Vec<String>>, usize, usize), level::LevelError> {
    let scan = level::scan_archive_levels(dat)?;
    let mut sites: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut failed = 0usize;
    for unit in &scan.units {
        match level::read_entry_objects(dat, unit.entry) {
            Ok(rows) => {
                for (_, report) in &rows {
                    for object in &report.objects {
                        let name = object.name.to_ascii_lowercase();
                        if actor_names.contains(&name) {
                            sites.entry(name).or_default().push(unit.name.clone());
                        }
                    }
                }
            }
            Err(_) => failed += 1,
        }
    }
    for units in sites.values_mut() {
        units.sort();
        units.dedup();
    }
    Ok((sites, scan.units.len(), failed))
}

/// `--actor-bestiary`: one row per actor type with its `.SRA`, clip count, the
/// top heuristic idle/walk candidates, the units that place it and the known
/// fixture check. Offline, deterministic, read-only; never writes a label.
fn run_actor_bestiary(args: &[String]) -> ExitCode {
    let usage = "expected --actor-bestiary --bigfile <DAT> [--objects-dir <DIR>] [--json]";
    let input = match actor_bestiary_input(args, usage) {
        Ok(input) => input,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let dat = Path::new(input.dat);
    let actors = match bestiary_actors(dat) {
        Ok(actors) => actors,
        Err(error) => {
            eprintln!("error: {error}");
            let code =
                if matches!(error, object::ObjectError::ArchiveUnreadable(_)) { 3 } else { error.exit_code() };
            return ExitCode::from(code);
        }
    };
    let directory = match input.objects_dir {
        Some(dir) => match engine::actors::SraDirectory::load(Path::new(dir)) {
            Ok(directory) => Some(directory),
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(1);
            }
        },
        None => None,
    };
    let mut rows = Vec::with_capacity(actors.len());
    let mut reports: BTreeMap<String, clip_metrics::ClipMetricsReport> = BTreeMap::new();
    for (name, entry, bones) in &actors {
        let resolved = directory.as_ref().and_then(|directory| directory.resolve(name));
        let (sra_file, outcome) = match resolved {
            Some((file, path)) => {
                let outcome = bestiary_outcome(path, *bones);
                if let bestiary::SraOutcome::Decoded(report) = &outcome {
                    reports.insert(name.clone(), report.clone());
                }
                (Some(file.to_string()), outcome)
            }
            None => (None, bestiary::SraOutcome::Missing),
        };
        rows.push(bestiary::Row::new(
            name.clone(),
            *entry,
            *bones,
            sra_file.as_deref(),
            &outcome,
        ));
    }
    let actor_names: BTreeSet<String> = actors.iter().map(|(name, _, _)| name.clone()).collect();
    let (sites, units_scanned, units_failed) = match bestiary_sites(dat, &actor_names) {
        Ok((sites, scanned, failed)) => (sites, scanned, failed),
        Err(error) => {
            eprintln!("warning: level scan failed, there is no placement table: {error}");
            (BTreeMap::new(), 0, 0)
        }
    };
    let summary = bestiary::Summary::of(&rows, units_scanned);
    let order: Vec<String> = rows.iter().map(|row| row.actor.clone()).collect();
    let checks = bestiary::check_text(&reports);
    if input.json {
        let check_lines: Vec<String> = checks.lines().map(str::to_string).collect();
        outln!(
            "{}",
            bestiary::json_text(&rows, &sites, &summary, &check_lines)
        );
    } else {
        outln!("{}", bestiary::table_text(&rows));
        outln!("{}", bestiary::scan_line(units_scanned, units_failed));
        outln!("{}", bestiary::sites_text(&order, &sites));
        outln!("{checks}");
        outln!("{}", summary.render());
    }
    ExitCode::SUCCESS
}

fn bone_hierarchy_input<'a>(
    args: &'a [String],
    usage: &'static str,
) -> Result<(&'a str, Option<usize>), object::ObjectError> {
    let (mut dat, mut entry) = (None, None);
    let mut at = 0;
    while at < args.len() {
        let value = || {
            args.get(at + 1)
                .map(String::as_str)
                .ok_or(object::ObjectError::Usage(usage))
        };
        match args[at].as_str() {
            "--bigfile" => {
                dat = Some(value()?);
                at += 2;
            }
            "--entry" => {
                entry = Some(value()?.parse().map_err(|_| object::ObjectError::Usage(usage))?);
                at += 2;
            }
            _ => return Err(object::ObjectError::Usage(usage)),
        }
    }
    dat.map(|dat| (dat, entry)).ok_or(object::ObjectError::Usage(usage))
}

/// Locate and parse one object container's descriptor hierarchy. `None` means
/// the entry carries no locatable per-slot array; the caller decides whether
/// that is a census skip or a loud error.
fn hierarchy_of(
    bytes: &[u8],
    model: &object::ObjectModel,
) -> Option<bone_hierarchy::BoneHierarchy> {
    if model.bones.is_empty() {
        return None;
    }
    let base = slot_descriptor::locate_descriptor_array(bytes, model.bones.len())?;
    let descriptors = slot_descriptor::parse_descriptor_array(bytes, base, model.bones.len())?;
    Some(bone_hierarchy::BoneHierarchy::from_descriptors(&descriptors))
}

/// `--bone-hierarchy --bigfile <DAT> [--entry <INDEX>]`: one entry's validated
/// tree, or the corpus-wide validate/fail census. Read-only; prints counts only.
fn run_bone_hierarchy(args: &[String]) -> ExitCode {
    let usage = "expected --bone-hierarchy --bigfile <DAT> [--entry <INDEX>]";
    let (dat, entry) = match bone_hierarchy_input(args, usage) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let entries = match bigfile::load_index(Path::new(dat)) {
        Ok(entries) => entries,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(3);
        }
    };
    if let Some(index) = entry {
        let Some(entry) = entries.get(index) else {
            eprintln!(
                "error: entry index {index} is out of range (archive has {} entries)",
                entries.len()
            );
            return ExitCode::from(1);
        };
        let bytes = match bigfile::read_entry(Path::new(dat), entry) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(3);
            }
        };
        let model = match object::parse_object(&bytes) {
            Ok(model) => model,
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(error.exit_code());
            }
        };
        let Some(raw) = hierarchy_of(&bytes, &model) else {
            eprintln!("error: object {} has no per-slot descriptor array", model.name);
            return ExitCode::from(2);
        };
        match raw.validate() {
            Ok(hierarchy) => outln!(
                "hierarchy object={} entry={} bones={} roots={} root={} depth={} topological={} valid",
                model.name,
                index,
                hierarchy.len(),
                hierarchy.roots().len(),
                hierarchy.root(),
                hierarchy.depth(),
                hierarchy.topological()
            ),
            Err(error) => outln!(
                "hierarchy object={} entry={} bones={} invalid: {error}",
                model.name,
                index,
                model.bones.len()
            ),
        }
        return ExitCode::SUCCESS;
    }
    let mut census = bone_hierarchy::HierarchyCensus::default();
    for entry in &entries {
        let bytes = match bigfile::read_entry(Path::new(dat), entry) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(3);
            }
        };
        let Ok(model) = object::parse_object(&bytes) else {
            continue;
        };
        if model.bones.is_empty() {
            continue;
        }
        census.record(hierarchy_of(&bytes, &model).as_ref());
    }
    outln!("{}", census.summary_line());
    ExitCode::SUCCESS
}

fn run_object_info(args: &[String]) -> ExitCode {
    match object_info_input(args, object::USAGE).and_then(|(dat, index, actors)| {
        let bytes = object::read_entry_bytes(Path::new(dat), index)?;
        let model = object::parse_object(&bytes)?;
        let block = if actors { actor::parse_actor_block(&bytes)? } else { None };
        Ok((model, block, actors))
    }) {
        Ok((model, block, actors)) => {
            for line in object::info_lines(&model) {
                outln!("{line}");
            }
            if actors {
                for line in actor::object_lines(block.as_ref()) {
                    outln!("{line}");
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

fn run_srl_info(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("usage: soul-reaver-remaster-rs --srl-info <FILE.SRL>");
        return ExitCode::from(1);
    };
    if args.len() != 1 {
        eprintln!("usage: soul-reaver-remaster-rs --srl-info <FILE.SRL>");
        return ExitCode::from(1);
    }
    let path = Path::new(path);
    match srl::load(path) {
        Ok((clip, bytes)) => {
            let name = path
                .file_stem()
                .map_or_else(|| "?".to_string(), |stem| stem.to_string_lossy().into_owned());
            for line in srl::summary_lines(&name, &clip, bytes) {
                outln!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

/// `--cine-census <AREA_DIR>`: read-only header census over
/// `<AREA_DIR>/<FAMILY>/BIN/*.PCM`, counts only.
fn run_cine_census(args: &[String]) -> ExitCode {
    if args.len() != 1 {
        eprintln!("usage: soul-reaver-remaster-rs --cine-census <AREA_DIR>");
        return ExitCode::from(1);
    }
    let dir = Path::new(&args[0]);
    let census = match cinematic_header::scan(dir) {
        Ok(census) => census,
        Err(error) => {
            eprintln!("error: cannot read AREA directory {}: {error}", file_label(dir));
            return ExitCode::from(1);
        }
    };
    for line in census.lines() {
        outln!("{line}");
    }
    if census.units == 0 {
        eprintln!("error: no .PCM units found under {}", file_label(dir));
        return ExitCode::from(1);
    }
    if census.failed == 0 && census.names_ok == census.magic_ok {
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "error: cine census failed: failed={} names_ok={} magic_ok={}",
            census.failed, census.names_ok, census.magic_ok
        );
        ExitCode::from(1)
    }
}

/// `--event-census <AREA_DIR>`: read-only event-script container census over
/// `<AREA_DIR>/<FAMILY>/BIN/*.PCM`, counts only.
fn run_event_census(args: &[String]) -> ExitCode {
    if args.len() != 1 {
        eprintln!("usage: soul-reaver-remaster-rs --event-census <AREA_DIR>");
        return ExitCode::from(1);
    }
    let dir = Path::new(&args[0]);
    let census = match event_script::scan(dir) {
        Ok(census) => census,
        Err(error) => {
            eprintln!("error: cannot read AREA directory {}: {error}", file_label(dir));
            return ExitCode::from(1);
        }
    };
    for line in census.lines() {
        outln!("{line}");
    }
    if census.units == 0 {
        eprintln!("error: no .PCM units found under {}", file_label(dir));
        return ExitCode::from(1);
    }
    if census.failed == 0 {
        ExitCode::SUCCESS
    } else {
        eprintln!("error: event census failed: failed={}", census.failed);
        ExitCode::from(1)
    }
}

/// `--event-decode <FILE.PCM>`: read-only decoder for the unit's event bytecode.
fn run_event_decode(args: &[String]) -> ExitCode {
    if args.len() != 1 {
        eprintln!("usage: soul-reaver-remaster-rs --event-decode <FILE.PCM>");
        return ExitCode::from(1);
    }
    let path = Path::new(&args[0]);
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("error: cannot read {}: {error}", file_label(path));
            return ExitCode::from(1);
        }
    };
    let header = match cinematic_header::parse(&bytes) {
        Ok(header) => header,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let data = &bytes[header.base..];
    let script = match event_script::parse(data) {
        Ok(script) => script,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let stem = path.file_stem().map_or_else(|| "?".to_string(), |s| s.to_string_lossy().into_owned());
    let (lines, decoded, failed) = event_decode::render(&stem, data, &script);
    for line in &lines {
        outln!("{line}");
    }
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        eprintln!("error: event decode failed: failed={failed} decoded={decoded}");
        ExitCode::from(1)
    }
}

/// `--event-run <FILE.PCM>`: dry-run evaluator for armed event-script action records.
fn run_event_run(args: &[String]) -> ExitCode {
    if args.len() != 1 {
        eprintln!("usage: soul-reaver-remaster-rs --event-run <FILE.PCM>");
        return ExitCode::from(1);
    }
    let path = Path::new(&args[0]);
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("error: cannot read {}: {error}", file_label(path));
            return ExitCode::from(1);
        }
    };
    let header = match cinematic_header::parse(&bytes) {
        Ok(header) => header,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let data = &bytes[header.base..];
    let script = match event_script::parse(data) {
        Ok(script) => script,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let stem = path.file_stem().map_or_else(|| "?".to_string(), |s| s.to_string_lossy().into_owned());
    let armed = script.signals.iter().filter(|signal| signal.is_armed()).count();
    outln!("event run: file={stem} signals={} armed={armed}", script.signals.len());
    let (mut records, mut actions, mut ticks, mut failed) = (0usize, 0usize, 0u64, 0usize);
    for (si, signal) in script.signals.iter().enumerate() {
        if !signal.is_armed() {
            continue;
        }
        for record in signal.actions.iter().flatten() {
            records += 1;
            outln!("signal={si} id={} ctrl={} record=0x{:X} words={}", signal.id, signal.control, record.record_offset, record.length_words);
            match event_decode::decode(data, signal, record) {
                Ok(steps) => match event_vm::run(signal.id, &steps) {
                    Ok(run) => {
                        for action in &run.actions {
                            outln!("  tick={} {}", action.tick, event_vm::action_line(action));
                        }
                        actions += run.actions.len();
                        ticks = ticks.max(run.ticks);
                    }
                    Err(error) => {
                        failed += 1;
                        outln!("  error: {error}");
                    }
                },
                Err(error) => {
                    failed += 1;
                    outln!("  error: {error}");
                }
            }
        }
    }
    outln!("run: records={records} actions={actions} ticks={ticks} failed={failed}");
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        eprintln!("error: event run failed: failed={failed} records={records} actions={actions}");
        ExitCode::from(1)
    }
}

/// `--voice-table <SR1_DLL> [--id <N>]`: read-only runtime voice-name table resolver.
fn run_voice_table(args: &[String]) -> ExitCode {
    let usage = "usage: soul-reaver-remaster-rs --voice-table <SR1_DLL> [--id <N>]";
    let Some(path) = args.first() else {
        eprintln!("{usage}");
        return ExitCode::from(1);
    };
    let id = match &args[1..] {
        [] => None,
        [flag, value] if flag == "--id" => match value.parse::<i64>() {
            Ok(id) => Some(id),
            Err(_) => {
                eprintln!("{usage}");
                return ExitCode::from(1);
            }
        },
        _ => {
            eprintln!("{usage}");
            return ExitCode::from(1);
        }
    };
    let table = match voice_table::VoiceTable::from_dll(Path::new(path)) {
        Ok(table) => table,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let unique: BTreeSet<&str> = table.names().iter().map(String::as_str).collect();
    outln!("voice table: entries={} unique={}", table.len(), unique.len());
    if let Some(id) = id {
        match table.name(id) {
            Some(name) => outln!("voice id {id} = {}", name.to_ascii_uppercase()),
            None => {
                eprintln!("error: voice id {id} is out of range (entries={})", table.len());
                return ExitCode::from(1);
            }
        }
    }
    ExitCode::SUCCESS
}

fn object_info_input<'a>(args: &'a [String], usage: &'static str) -> Result<(&'a str, usize, bool), object::ObjectError> {
    let (mut dat, mut index, mut actors) = (None, None, false);
    let mut at = 0;
    while at < args.len() {
        if args[at] == "--actors" {
            actors = true;
            at += 1;
            continue;
        }
        let value = args.get(at + 1).map(String::as_str).ok_or(object::ObjectError::Usage(usage))?;
        match args[at].as_str() {
            "--bigfile" => dat = Some(value),
            "--entry" => index = Some(value.parse().map_err(|_| object::ObjectError::Usage(usage))?),
            _ => return Err(object::ObjectError::Usage(usage)),
        }
        at += 2;
    }
    dat.zip(index).map(|(dat, index)| (dat, index, actors)).ok_or(object::ObjectError::Usage(usage))
}

/// `--bigfile <DAT> --entry <INDEX>` plus the optional `--pose <FILE>`,
/// `--hierarchy` and `--bounds` flags, in any order. Any other shape is the
/// arm's own usage error.
fn object_input<'a>(
    args: &'a [String],
    usage: &'static str,
) -> Result<(&'a str, usize, Option<&'a str>, bool, bool), object::ObjectError> {
    let (mut dat, mut index, mut pose_file) = (None, None, None);
    let (mut hierarchical, mut bounds_only) = (false, false);
    let mut at = 0;
    while at < args.len() {
        let value = || {
            args.get(at + 1)
                .map(String::as_str)
                .ok_or(object::ObjectError::Usage(usage))
        };
        match args[at].as_str() {
            "--bigfile" => {
                dat = Some(value()?);
                at += 2;
            }
            "--entry" => {
                index = Some(value()?.parse().map_err(|_| object::ObjectError::Usage(usage))?);
                at += 2;
            }
            "--pose" => {
                pose_file = Some(value()?);
                at += 2;
            }
            "--hierarchy" => {
                hierarchical = true;
                at += 1;
            }
            "--bounds" => {
                bounds_only = true;
                at += 1;
            }
            _ => return Err(object::ObjectError::Usage(usage)),
        }
    }
    match (dat, index) {
        (Some(dat), Some(index)) => Ok((dat, index, pose_file, hierarchical, bounds_only)),
        _ => Err(object::ObjectError::Usage(usage)),
    }
}

/// Track label for messages: the file stem, never an install path.
fn track_name(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "<unknown>".to_string())
}

/// Strip launcher compatibility no-op flags before dispatch. Pure helper,
/// testable without spawning a process or opening a window.
fn strip_launcher_noops(args: Vec<String>) -> Vec<String> {
    args.into_iter()
        .filter(|a| {
            !matches!(
                a.as_str(),
                "--nosteam" | "-nosteam" | "-nocheck" | "--nocheck" | "-skipintro" | "--skipintro"
            )
        })
        .collect()
}

#[cfg(test)]
mod cli_tests {
    use super::run_level_info;
    use super::{
        animate_choice, animate_input, animate_report, bone_hierarchy_input, clip_listing,
        clip_metrics_input, facing_input,
        facing_report, fingerprint_keys, list_report, match_report, object_input,
        parse_direction, parse_fingerprint_key, pose_mode_conflict,
        resolve_texture_name, run_actor_census, run_audio, run_bigfile, dispatch, run_level_links,
        run_level_records, run_level_structure, run_mesh, run_mesh_all, run_level_geometry,
        run_level_objects, run_flag_census, run_level_render, run_mesh_textured, run_mesh_with, run_object_info,
        run_object_mesh, run_object_mesh_with, run_textures, scan_sra_directory,
        strip_launcher_noops, tshow_suffix, validation_expectations, FrameChoice, MatchScan,
    };
    use std::process::ExitCode;
    use std::rc::Rc;

    fn write_tmp(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> String {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).expect("synthetic mesh file must be writable");
        path.to_string_lossy().into_owned()
    }

    /// Synthetic `.BIG` with EXACT slot geometry: two header words then
    /// zeros in `4096 + count * 131072` bytes. Values are invented.
    fn synthetic_big(header_size: u16, count: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 4096 + usize::from(count) * 131072];
        bytes[0..2].copy_from_slice(&header_size.to_le_bytes());
        bytes[2..4].copy_from_slice(&count.to_le_bytes());
        bytes
    }

    /// Header-only bytes for cases rejected before geometry validation.
    fn synthetic_header(header_size: u16, count: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 1024];
        bytes[0..2].copy_from_slice(&header_size.to_le_bytes());
        bytes[2..4].copy_from_slice(&count.to_le_bytes());
        bytes
    }

    /// Synthetic texture bank: one `data` slot per page (value `0x8001`).
    fn synthetic_texture_bank(count: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 4096 + usize::from(count) * 131072];
        bytes[0..2].copy_from_slice(&512u16.to_le_bytes());
        bytes[2..4].copy_from_slice(&count.to_le_bytes());
        for pixel in bytes[4096..].chunks_exact_mut(2) {
            pixel.copy_from_slice(&0x8001u16.to_le_bytes());
        }
        bytes
    }

    /// All-sentinel `TEX_HD.MAP` (every slot "no reference" until overridden).
    fn synthetic_map() -> Vec<u8> {
        vec![0xFF; crate::tex_hd_map::MAP_BYTES]
    }

    /// Write one 16-code row of the synthetic map; missing codes stay sentinel.
    fn put_map_row(map: &mut [u8], row: usize, codes: &[u32]) {
        let start = row * crate::tex_hd_map::ROW_BYTES;
        for i in 0..crate::tex_hd_map::ROW_CODES {
            let code = codes
                .get(i)
                .copied()
                .unwrap_or(crate::tex_hd_map::SENTINEL);
            let at = start + i * 4;
            map[at..at + 4].copy_from_slice(&code.to_le_bytes());
        }
    }

    #[test]
    fn level_info_maps_the_exit_matrix() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let mut pcm = 2u32.to_le_bytes().to_vec();
        pcm.extend_from_slice(&0u32.to_le_bytes());
        pcm.extend_from_slice(&4u32.to_le_bytes());
        pcm.resize(crate::level::data_base(2), 0);
        pcm.extend_from_slice(b"lair5\0\0\0\0\0\0\0\0\0");
        let pcm_path = write_tmp(&tmp, "lair5.PCM", &pcm);
        let pmf_path = write_tmp(&tmp, "notes.PMF", &[0u8; 44]);
        let empty = tmp.path().join("EMPTY");
        std::fs::create_dir(&empty).expect("EMPTY must be creatable");
        let empty = empty.to_string_lossy().into_owned();
        assert_eq!(run_level_info(&[]), ExitCode::from(1));
        assert_eq!(run_level_info(&["--other".to_string()]), ExitCode::from(1));
        assert_eq!(run_level_info(&[pcm_path.clone(), pcm_path.clone()]), ExitCode::from(1));
        assert_eq!(run_level_info(&[pmf_path]), ExitCode::from(3));
        assert_eq!(run_level_info(&[empty]), ExitCode::from(2));
        assert_eq!(run_level_info(&[pcm_path]), ExitCode::SUCCESS);
    }

    #[test]
    fn level_links_maps_the_exit_matrix() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let mut body = vec![0u8; 300];
        body[4 * 0x34..4 * 0x34 + 4].copy_from_slice(&256u32.to_le_bytes());
        body[276..285].copy_from_slice(b"lair29,66");
        body[294..299].copy_from_slice(b"lair5");
        let pcm_path = write_tmp(&tmp, "lair5.PCM", &level_pcm(&[vec![0u8; 4], body]));
        let pmf_path = write_tmp(&tmp, "notes.PMF", &[0u8; 44]);
        let empty = tmp.path().join("EMPTY");
        std::fs::create_dir(&empty).expect("EMPTY must be creatable");
        let empty = empty.to_string_lossy().into_owned();
        assert_eq!(run_level_links(&[]), ExitCode::from(1));
        assert_eq!(run_level_links(&["--other".to_string()]), ExitCode::from(1));
        assert_eq!(
            run_level_links(&[pcm_path.clone(), pcm_path.clone()]),
            ExitCode::from(1)
        );
        assert_eq!(run_level_links(&[pmf_path]), ExitCode::from(3));
        assert_eq!(run_level_links(&[empty]), ExitCode::from(2));
        assert_eq!(run_level_links(&[pcm_path]), ExitCode::SUCCESS);
        let dir = tmp.path().to_string_lossy().into_owned();
        assert_eq!(run_level_links(&[dir]), ExitCode::SUCCESS);
    }

    /// Minimal ascending `.PCM` whose block 0 is 4 bytes and whose name
    /// lives inside the last block, so the shape classes stay deterministic.
    fn level_pcm(blocks: &[Vec<u8>]) -> Vec<u8> {
        let mut offsets = Vec::with_capacity(blocks.len());
        let mut body = Vec::new();
        for block in blocks {
            offsets.push(body.len() as u32);
            body.extend_from_slice(block);
        }
        let mut bytes = (blocks.len() as u32).to_le_bytes().to_vec();
        for offset in offsets {
            bytes.extend_from_slice(&offset.to_le_bytes());
        }
        bytes.resize(crate::level::data_base(blocks.len() as u32), 0);
        bytes.extend_from_slice(&body);
        bytes
    }

    #[test]
    fn level_records_census_maps_the_exit_matrix() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let mut last = vec![0x01u8; 72];
        last[..5].copy_from_slice(b"lair5");
        let pcm = level_pcm(&[vec![0u8; 4], vec![0x02u8; 40], last]);
        let pcm_path = write_tmp(&tmp, "lair5.PCM", &pcm);
        let pmf_path = write_tmp(&tmp, "notes.PMF", &[0u8; 44]);
        let empty = tmp.path().join("EMPTY");
        std::fs::create_dir(&empty).expect("EMPTY must be creatable");
        let empty = empty.to_string_lossy().into_owned();
        assert_eq!(run_level_records(&[]), ExitCode::from(1));
        assert_eq!(run_level_records(&["--other".to_string()]), ExitCode::from(1));
        assert_eq!(
            run_level_records(&[pcm_path.clone(), pcm_path.clone()]),
            ExitCode::from(1)
        );
        assert_eq!(run_level_records(&[pmf_path]), ExitCode::from(3));
        assert_eq!(run_level_records(&[empty]), ExitCode::from(2));
        assert_eq!(run_level_records(&[pcm_path]), ExitCode::SUCCESS);
        let dir = tmp.path().to_string_lossy().into_owned();
        assert_eq!(run_level_records(&[dir]), ExitCode::SUCCESS);
    }

    #[test]
    fn level_structure_maps_the_exit_matrix() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let mut body = vec![0u8; 64];
        body[0..4].copy_from_slice(&16u32.to_le_bytes());
        body[4..8].copy_from_slice(&20u32.to_le_bytes());
        body[58..63].copy_from_slice(b"lair5");
        let mut pcm = 2u32.to_le_bytes().to_vec();
        pcm.extend_from_slice(&0u32.to_le_bytes());
        pcm.extend_from_slice(&4u32.to_le_bytes());
        pcm.resize(crate::level::data_base(2), 0);
        pcm.extend_from_slice(&body);
        let pcm_path = write_tmp(&tmp, "lair5.PCM", &pcm);
        let pmf_path = write_tmp(&tmp, "notes.PMF", &[0u8; 44]);
        let empty = tmp.path().join("EMPTY");
        std::fs::create_dir(&empty).expect("EMPTY must be creatable");
        let empty = empty.to_string_lossy().into_owned();
        assert_eq!(run_level_structure(&[]), ExitCode::from(1));
        assert_eq!(run_level_structure(&["--other".to_string()]), ExitCode::from(1));
        assert_eq!(
            run_level_structure(&[pcm_path.clone(), pmf_path.clone()]),
            ExitCode::from(1)
        );
        assert_eq!(run_level_structure(&[pmf_path]), ExitCode::from(3));
        assert_eq!(run_level_structure(&[empty]), ExitCode::from(2));
        assert_eq!(run_level_structure(&[pcm_path.clone()]), ExitCode::SUCCESS);
        let dir = tmp.path().to_string_lossy().into_owned();
        assert_eq!(run_level_structure(&[dir]), ExitCode::SUCCESS);
        let other = tempfile::tempdir().expect("tempdir must succeed");
        let mut bad = pcm;
        let base = crate::level::data_base(2);
        bad[base..base + 4].copy_from_slice(&999u32.to_le_bytes());
        assert_eq!(
            run_level_structure(&[write_tmp(&other, "lair5.PCM", &bad)]),
            ExitCode::from(2)
        );
    }

    #[test]
    fn list_report_with_map_appends_names_and_keeps_the_footer() {
        use crate::tex_hd_map::{Group, TextureMap};
        use crate::textures::{SlotClass, SlotScan};

        let mut bytes = synthetic_map();
        put_map_row(&mut bytes, 0, &[0, 32_000, 64_000, 0]);
        let map = TextureMap::parse(&bytes).expect("synthetic map must parse");
        let scan = SlotScan {
            classes: vec![SlotClass::Data, SlotClass::Zero, SlotClass::Data],
        };
        let report = list_report(&scan, Some(&(map, Group::Textures)))
            .expect("row reads must be in capacity");
        assert!(
            report.contains("slot 0 offset 4096 data; names 0_0,M\\0_0,B\\0_0"),
            "got: {report}"
        );
        assert!(
            report.contains("slot 1 offset 135168 zero; names -"),
            "got: {report}"
        );
        assert!(
            report.contains("slots: 3 total, 0 empty, 1 zero, 2 data"),
            "got: {report}"
        );
        assert!(
            report.starts_with("addressing: fixed 131072-byte slots"),
            "got: {report}"
        );
        assert_eq!(
            list_report(&scan, None).expect("no-map report is infallible"),
            scan.report(),
            "without a map the body must be byte-for-byte unchanged"
        );
    }

    #[test]
    fn list_report_with_map_never_writes_an_out_of_capacity_row() {
        use crate::tex_hd_map::{Group, MapError, TextureMap};
        use crate::textures::{SlotClass, SlotScan};

        let bytes = synthetic_map();
        let map = TextureMap::parse(&bytes).expect("synthetic map must parse");
        let scan = SlotScan {
            classes: vec![SlotClass::Data; crate::tex_hd_map::GROUP_ROWS + 1],
        };
        let err = list_report(&scan, Some(&(map, Group::Bonus)))
            .expect_err("row 2000 must be rejected");
        assert_eq!(
            err,
            MapError::SlotOutOfCapacity {
                slot: 2_000,
                group: Group::Bonus
            }
        );
    }

    #[test]
    fn textures_tlist_with_map_names_a_valid_container() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "TEXTURES.BIG", &synthetic_big(512, 3));
        let mut map_bytes = synthetic_map();
        put_map_row(&mut map_bytes, 1, &[16]);
        let map = write_tmp(&tmp, "TEX_HD.MAP", &map_bytes);
        assert_eq!(
            run_textures(&[big, "--tlist".to_string(), "--map".to_string(), map]),
            ExitCode::SUCCESS
        );
    }

    #[test]
    fn textures_tlist_with_bad_map_length_exits_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "TEXTURES.BIG", &synthetic_big(512, 2));
        for len in [
            crate::tex_hd_map::MAP_BYTES - 1,
            crate::tex_hd_map::MAP_BYTES + 1,
        ] {
            let map = write_tmp(&tmp, "TEX_HD.MAP", &vec![0xFF; len]);
            assert_eq!(
                run_textures(&[big.clone(), "--tlist".to_string(), "--map".to_string(), map]),
                ExitCode::from(1)
            );
        }
    }

    #[test]
    fn textures_tlist_with_map_unknown_stem_exits_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "E3.BIG", &synthetic_big(512, 2));
        let map = write_tmp(&tmp, "TEX_HD.MAP", &synthetic_map());
        assert_eq!(
            run_textures(&[big, "--tlist".to_string(), "--map".to_string(), map]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn textures_tlist_with_missing_map_exits_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "TEXTURES.BIG", &synthetic_big(512, 2));
        let absent = tmp
            .path()
            .join("absent.map")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            run_textures(&[big, "--tlist".to_string(), "--map".to_string(), absent]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn resolve_texture_name_is_unique_or_loud() {
        use crate::tex_hd_map::{Group, TextureMap};
        use std::path::Path;

        let mut bytes = synthetic_map();
        put_map_row(&mut bytes, 1, &[64]);
        put_map_row(&mut bytes, 2, &[64]);
        put_map_row(&mut bytes, 3, &[32_016]);
        put_map_row(&mut bytes, 4, &[80]);
        let map = TextureMap::parse(&bytes).expect("synthetic map must parse");
        let container = Path::new("TEXTURES.BIG");

        assert_eq!(
            resolve_texture_name(&map, Group::Textures, 8, container, "5_0"),
            Ok(4)
        );
        assert_eq!(
            resolve_texture_name(&map, Group::Textures, 8, container, "m\\1_0"),
            Ok(3),
            "bank prefixes are case-insensitive"
        );
        let ambiguous =
            resolve_texture_name(&map, Group::Textures, 8, container, "4_0")
                .expect_err("a shared name must never resolve silently");
        assert!(
            ambiguous.contains("2 slots")
                && ambiguous.contains("1, 2")
                && ambiguous.contains("select one by index"),
            "got: {ambiguous}"
        );
        let unknown =
            resolve_texture_name(&map, Group::Textures, 8, container, "9_9")
                .expect_err("an absent name must be loud");
        assert!(
            unknown.contains("not referenced") && unknown.contains("TEXTURES.BIG"),
            "got: {unknown}"
        );
        let invalid =
            resolve_texture_name(&map, Group::Textures, 8, container, "abc")
                .expect_err("invalid syntax must be loud");
        assert!(
            invalid.contains("invalid texture name 'abc'")
                && invalid.contains("<id>_<sub>"),
            "got: {invalid}"
        );
    }

    #[test]
    fn resolve_texture_name_lists_at_most_eight_candidates() {
        use crate::tex_hd_map::{Group, TextureMap};
        use std::path::Path;

        let mut bytes = synthetic_map();
        for row in 0..10 {
            put_map_row(&mut bytes, row, &[16]);
        }
        let map = TextureMap::parse(&bytes).expect("synthetic map must parse");
        let err = resolve_texture_name(&map, Group::Textures, 12, Path::new("TEXTURES.BIG"), "1_0")
            .expect_err("ten matches must be loud");
        assert!(
            err.contains("referenced by 10 slots")
                && err.contains("0, 1, 2, 3, 4, 5, 6, 7"),
            "got: {err}"
        );
    }

    #[test]
    fn tshow_suffix_formats_names_or_dash() {
        use crate::tex_hd_map::{Group, TextureMap};

        let mut bytes = synthetic_map();
        put_map_row(&mut bytes, 0, &[0, 32_000, 64_000, 0]);
        let map = TextureMap::parse(&bytes).expect("synthetic map must parse");
        assert_eq!(
            tshow_suffix(&map, Group::Textures, 0).expect("row must read"),
            "; names 0_0,M\\0_0,B\\0_0"
        );
        assert_eq!(
            tshow_suffix(&map, Group::Textures, 1).expect("row must read"),
            "; names -"
        );
    }

    #[test]
    fn textures_tshow_name_without_map_exits_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "TEXTURES.BIG", &synthetic_big(512, 3));
        assert_eq!(
            run_textures(&[big.clone(), "--tshow".to_string(), "4_0".to_string()]),
            ExitCode::from(1)
        );
        // A selector that is neither an index nor a name keeps its message.
        assert_eq!(
            run_textures(&[big, "--tshow".to_string(), "abc".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn textures_tshow_name_with_map_resolves_before_any_window() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "TEXTURES.BIG", &synthetic_big(512, 3));
        let mut map_bytes = synthetic_map();
        put_map_row(&mut map_bytes, 1, &[64]);
        let map = write_tmp(&tmp, "TEX_HD.MAP", &map_bytes);
        // Unique name resolves to slot 1, which is zero here: payload error,
        // no window (the resolution did run).
        assert_eq!(
            run_textures(&[
                big.clone(),
                "--tshow".to_string(),
                "4_0".to_string(),
                "--map".to_string(),
                map.clone()
            ]),
            ExitCode::from(1)
        );
        assert_eq!(
            run_textures(&[
                big.clone(),
                "--tshow".to_string(),
                "9_9".to_string(),
                "--map".to_string(),
                map
            ]),
            ExitCode::from(1)
        );
        put_map_row(&mut map_bytes, 2, &[64]);
        let ambiguous = write_tmp(&tmp, "ambiguous.map", &map_bytes);
        assert_eq!(
            run_textures(&[
                big,
                "--tshow".to_string(),
                "4_0".to_string(),
                "--map".to_string(),
                ambiguous
            ]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn textures_map_shape_errors_exit_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "TEXTURES.BIG", &synthetic_big(512, 2));
        let map = write_tmp(&tmp, "TEX_HD.MAP", &synthetic_map());
        // `--map` without a value.
        assert_eq!(
            run_textures(&[big.clone(), "--tlist".to_string(), "--map".to_string()]),
            ExitCode::from(1)
        );
        // Trailing junk after the map pair.
        assert_eq!(
            run_textures(&[
                big.clone(),
                "--tlist".to_string(),
                "--map".to_string(),
                map.clone(),
                "extra".to_string()
            ]),
            ExitCode::from(1)
        );
        // `--map` in any other position.
        assert_eq!(
            run_textures(&[
                big.clone(),
                "--map".to_string(),
                map.clone(),
                "--tlist".to_string()
            ]),
            ExitCode::from(1)
        );
        // `--tshow` map shapes: missing value, then trailing junk.
        assert_eq!(
            run_textures(&[
                big.clone(),
                "--tshow".to_string(),
                "0".to_string(),
                "--map".to_string()
            ]),
            ExitCode::from(1)
        );
        assert_eq!(
            run_textures(&[
                big.clone(),
                "--tshow".to_string(),
                "0".to_string(),
                "--map".to_string(),
                map.clone(),
                "extra".to_string()
            ]),
            ExitCode::from(1)
        );
        // Valid shape on a zero slot stays loud after resolution.
        assert_eq!(
            run_textures(&[big, "--tshow".to_string(), "0".to_string(), "--map".to_string(), map]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn textures_tlist_valid_header_exits_0() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "valid.big", &synthetic_big(512, 3));
        assert_eq!(
            run_textures(&[big, "--tlist".to_string()]),
            ExitCode::SUCCESS
        );
    }

    #[test]
    fn textures_tlist_each_invalid_header_class_exits_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let truncated = write_tmp(&tmp, "trunc.big", &[0u8; 100]);
        assert_eq!(
            run_textures(&[truncated, "--tlist".to_string()]),
            ExitCode::from(1)
        );
        let wrong = write_tmp(&tmp, "wrong.big", &synthetic_header(256, 3));
        assert_eq!(
            run_textures(&[wrong, "--tlist".to_string()]),
            ExitCode::from(1)
        );
        let zero = write_tmp(&tmp, "zero.big", &synthetic_header(512, 0));
        assert_eq!(
            run_textures(&[zero, "--tlist".to_string()]),
            ExitCode::from(1)
        );
        let huge = write_tmp(&tmp, "huge.big", &synthetic_header(512, 32769));
        assert_eq!(
            run_textures(&[huge, "--tlist".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn textures_tlist_geometry_mismatch_exits_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let exact = synthetic_big(512, 2);
        let mut short = exact.clone();
        short.pop();
        let mut long = exact;
        long.push(0);
        for (name, bytes) in [("short.big", short), ("long.big", long)] {
            let path = write_tmp(&tmp, name, &bytes);
            assert_eq!(
                run_textures(&[path.clone(), "--tlist".to_string()]),
                ExitCode::from(1)
            );
            // Header/geometry errors win over any selector problem.
            assert_eq!(
                run_textures(&[path, "--tshow".to_string(), "0".to_string()]),
                ExitCode::from(1)
            );
        }
    }

    #[test]
    fn textures_tlist_eight_slots_exits_0() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "eight.big", &synthetic_big(512, 8));
        assert_eq!(
            run_textures(&[big, "--tlist".to_string()]),
            ExitCode::SUCCESS
        );
    }

    #[test]
    fn textures_tshow_rejects_selector_and_range() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "valid.big", &synthetic_big(512, 3));
        assert_eq!(
            run_textures(&[big.clone(), "--tshow".to_string(), "abc".to_string()]),
            ExitCode::from(1)
        );
        assert_eq!(
            run_textures(&[big.clone(), "--tshow".to_string(), "3".to_string()]),
            ExitCode::from(1)
        );
        assert_eq!(
            run_textures(&[big, "--tshow".to_string(), "-1".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn textures_tshow_no_payload_slots_stay_loud_exit_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let zero = write_tmp(&tmp, "zero.big", &synthetic_big(512, 3));
        assert_eq!(
            run_textures(&[zero, "--tshow".to_string(), "0".to_string()]),
            ExitCode::from(1)
        );
        let mut empty_bytes = synthetic_big(512, 3);
        empty_bytes[4096..].fill(0xFF);
        let empty = write_tmp(&tmp, "empty.big", &empty_bytes);
        assert_eq!(
            run_textures(&[empty, "--tshow".to_string(), "2".to_string()]),
            ExitCode::from(1)
        );
        let invalid = write_tmp(&tmp, "invalid.big", &synthetic_header(256, 3));
        assert_eq!(
            run_textures(&[invalid, "--tshow".to_string(), "0".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn textures_tshow_data_slot_decodes_one_slot_without_a_window() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let mut bytes = synthetic_big(512, 2);
        bytes[4096] = 0xFF; // one non-zero byte makes slot 0 `data`
        let path = write_tmp(&tmp, "data.big", &bytes);
        let header = crate::textures::BigHeader {
            header_size: 512,
            entry_count: 2,
        };
        let (offset, rgba) =
            crate::textures::decode_slot_at(std::path::Path::new(&path), &header, 0)
                .expect("data slot must decode");
        assert_eq!(offset, 4096);
        assert_eq!(rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn textures_usage_errors_exit_1() {
        assert_eq!(run_textures(&[]), ExitCode::from(1));
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "valid.big", &synthetic_big(512, 3));
        assert_eq!(run_textures(&[big.clone()]), ExitCode::from(1));
        assert_eq!(
            run_textures(&[big.clone(), "--tlist".to_string(), "extra".to_string()]),
            ExitCode::from(1)
        );
        assert_eq!(
            run_textures(&[big, "--unknown".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn bigfile_list_missing_and_truncated_files_exit_1() {
        // Failure paths only — no window opens. Synthetic bytes in a
        // temp dir; the real archive is never touched.
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let absent = tmp.path().join("absent.big").to_string_lossy().into_owned();
        assert_eq!(run_bigfile(&[absent, "--list".to_string()]), ExitCode::from(1));
        let trunc = tmp.path().join("trunc.big");
        std::fs::write(&trunc, [0x02u8, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04])
            .expect("synthetic file must be writable");
        assert_eq!(
            run_bigfile(&[trunc.to_string_lossy().into_owned(), "--list".to_string()]),
            ExitCode::from(1)
        );
        // S2 HELD rows keep the loud-nonzero contract on the --show path too.
        let absent_show = tmp.path().join("absent-show.big").to_string_lossy().into_owned();
        assert_eq!(
            run_bigfile(&[absent_show, "--show".to_string(), "0".to_string()]),
            ExitCode::from(1)
        );
    }

    /// Archive whose entries start right after the `4 + 16N` header.
    fn synthetic_archive(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut dat = (entries.len() as u32).to_le_bytes().to_vec();
        let mut offset = 4 + 16 * entries.len();
        for (index, entry) in entries.iter().enumerate() {
            dat.extend_from_slice(&(index as u32).to_le_bytes());
            dat.extend_from_slice(&(entry.len() as u32).to_le_bytes());
            dat.extend_from_slice(&(offset as u32).to_le_bytes());
            dat.extend_from_slice(&[0u8; 4]);
            offset += entry.len();
        }
        for entry in entries {
            dat.extend_from_slice(entry);
        }
        dat
    }

    /// Minimal in-memory `.PCM`: header name at word `0x26`, no room record.
    fn synthetic_entry_pcm(name: &str) -> Vec<u8> {
        let name_at = 0xA0usize;
        let mut body = vec![0u8; name_at + name.len() + 1];
        body[4 * 0x26..4 * 0x26 + 4].copy_from_slice(&(name_at as u32).to_le_bytes());
        body[name_at..name_at + name.len()].copy_from_slice(name.as_bytes());
        let mut bytes = 2u32.to_le_bytes().to_vec();
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&4u32.to_le_bytes());
        bytes.resize(crate::level::data_base(2), 0);
        bytes.extend_from_slice(&body);
        bytes
    }

    #[test]
    fn level_archive_entry_reads_the_entry_bytes() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let dat = write_tmp(
            &tmp,
            "BIGFILE.DAT",
            &synthetic_archive(&[synthetic_entry_pcm("under1")]),
        );
        let args = ["--bigfile".to_string(), dat, "--entry".to_string(), "0".to_string()];
        assert_eq!(run_level_geometry(&args), ExitCode::SUCCESS);
    }

    #[test]
    fn level_archive_entry_errors_are_loud_and_distinct() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let dat = write_tmp(
            &tmp,
            "BIGFILE.DAT",
            &synthetic_archive(&[b"not a pcm entry".to_vec()]),
        );
        let entry = |index: &str| {
            vec!["--bigfile".to_string(), dat.clone(), "--entry".to_string(), index.to_string()]
        };
        assert_eq!(run_level_geometry(&entry("9")), ExitCode::from(1));
        assert_eq!(run_level_render(&entry("9")), ExitCode::from(1));
        assert_eq!(run_level_geometry(&entry("0")), ExitCode::from(1));
        assert_eq!(run_level_geometry(&["--bigfile".to_string(), dat.clone()]), ExitCode::from(1));
        assert_eq!(run_level_render(&["--entry".to_string(), "0".to_string()]), ExitCode::from(1));
        assert_eq!(
            run_level_geometry(&["--bigfile".to_string(), dat, "--entry".to_string(), "x".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn object_info_archive_errors_are_loud_and_distinct() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let dat = write_tmp(&tmp, "BIGFILE.DAT", &synthetic_archive(&[b"not an object".to_vec()]));
        let entry = |index: &str| {
            vec!["--bigfile".to_string(), dat.clone(), "--entry".to_string(), index.to_string()]
        };
        assert_eq!(run_object_info(&entry("9")), ExitCode::from(1));
        assert_eq!(run_object_info(&entry("0")), ExitCode::from(2));
        assert_eq!(run_object_info(&[]), ExitCode::from(1));
    }

    #[test]
    fn actor_census_and_actor_info_read_synthetic_actor_blocks() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let trios = [[0u8; 3]; 8];
        let actor = crate::actor::synthetic_actor("skinner", &[0x25, 0x26], trios);
        let dat = write_tmp(
            &tmp,
            "BIGFILE.DAT",
            &synthetic_archive(&[actor.clone(), crate::object::synthetic_model()]),
        );
        assert_eq!(run_actor_census(&["--bigfile".to_string(), dat.clone()]), ExitCode::SUCCESS);
        assert_eq!(run_actor_census(&[]), ExitCode::from(1));
        assert_eq!(run_actor_census(&["--objects-dir".to_string(), tmp.path().to_string_lossy().into_owned()]), ExitCode::from(1));
        let entry = |extra: &[&str]| {
            let mut args = vec!["--bigfile".to_string(), dat.clone(), "--entry".to_string(), "0".to_string()];
            args.extend(extra.iter().map(|token| token.to_string()));
            args
        };
        assert_eq!(run_object_info(&entry(&[])), ExitCode::SUCCESS);
        assert_eq!(run_object_info(&entry(&["--actors"])), ExitCode::SUCCESS);
        assert_eq!(run_object_info(&entry(&["--bogus"])), ExitCode::from(1));

        let directory = tmp.path().join("OBJECT");
        std::fs::create_dir(&directory).expect("OBJECT must be creatable");
        std::fs::write(directory.join("SKINNER.PCM"), actor).expect("synthetic PCM must be writable");
        let with_dir = vec![
            "--bigfile".to_string(),
            dat.clone(),
            "--objects-dir".to_string(),
            directory.to_string_lossy().into_owned(),
        ];
        assert_eq!(run_actor_census(&with_dir), ExitCode::SUCCESS);
        let missing = tmp.path().join("MISSING");
        let missing = vec![
            "--bigfile".to_string(),
            dat,
            "--objects-dir".to_string(),
            missing.to_string_lossy().into_owned(),
        ];
        assert_eq!(run_actor_census(&missing), ExitCode::from(3));
    }

    #[test]
    fn object_mesh_reaches_render_with_polygon_triangles() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let dat = write_tmp(
            &tmp,
            "BIGFILE.DAT",
            &synthetic_archive(&[crate::object::synthetic_model()]),
        );
        let reached = Rc::new(std::cell::Cell::new(false));
        let sink = Rc::new(std::cell::RefCell::new(None));
        let (seen, captured) = (Rc::clone(&reached), Rc::clone(&sink));
        let args = vec![
            "--bigfile".to_string(),
            dat.clone(),
            "--entry".to_string(),
            "0".to_string(),
        ];
        let code = run_object_mesh_with(&args, move |positions, indices, title| {
            seen.set(true);
            *captured.borrow_mut() = Some((positions.to_vec(), indices.to_vec(), title.to_string()));
            Ok(())
        });
        assert_eq!(code, ExitCode::SUCCESS);
        let (positions, indices, title) =
            sink.borrow_mut().take().expect("render must be reached");
        assert_eq!((positions.len(), indices.len(), title.as_str()), (3, 6, "object raziel"));
        let missing = vec!["--bigfile".to_string(), dat, "--entry".to_string(), "9".to_string()];
        assert_eq!(run_object_mesh(&missing), ExitCode::from(1));
        assert_eq!(run_object_mesh(&[]), ExitCode::from(1));
    }

    #[test]
    fn hierarchy_and_object_inputs_accept_the_new_flags() {
        let argv = |items: &[&str]| items.iter().map(|item| item.to_string()).collect::<Vec<_>>();
        assert_eq!(
            bone_hierarchy_input(&argv(&["--bigfile", "A.DAT"]), "u"),
            Ok(("A.DAT", None))
        );
        assert_eq!(
            bone_hierarchy_input(&argv(&["--entry", "7", "--bigfile", "A.DAT"]), "u"),
            Ok(("A.DAT", Some(7)))
        );
        assert!(bone_hierarchy_input(&argv(&["--entry", "7"]), "u").is_err());
        assert_eq!(
            object_input(
                &argv(&["--bigfile", "A.DAT", "--entry", "3", "--pose", "P", "--hierarchy", "--bounds"]),
                "u"
            ),
            Ok(("A.DAT", 3, Some("P"), true, true))
        );
        assert_eq!(
            object_input(&argv(&["--bigfile", "A.DAT", "--entry", "3"]), "u"),
            Ok(("A.DAT", 3, None, false, false))
        );
    }

    #[test]
    fn animate_reports_one_decoded_frame_and_skinned_vertices() {
        let model = crate::object::parse_object(&crate::object::synthetic_bone_model())
            .expect("the synthetic bone model must parse");
        let container = crate::sra::synthetic_animation_container(
            &[0x007, 0x007],
            2,
            100,
            &[1024.0, 0.0, 0.0, 0.0, 0.0, 1024.0],
        );
        let animation = crate::sra::SraAnimation::load(container, model.bones.len())
            .expect("synthetic animation must locate");

        let line = animate_report(&model, &animation, 0, "SYNTH.SRA", FrameChoice::Index(0))
            .expect("frame 0");
        assert!(
            line.starts_with(
                "animate sra=SYNTH.SRA slots=2 channels=3 clip=0 frame=0/2 angles=0:1024.000,0.000,0.000;1:0.000,0.000,1024.000 moved="
            ),
            "{line}"
        );
        let verts = line.split(" verts=").nth(1).expect("verts field");
        assert_eq!(verts.split(';').count(), 3, "three vertices: {line}");

        let time = animate_report(&model, &animation, 0, "SYNTH.SRA", FrameChoice::Time(100))
            .expect("frame 1");
        assert!(time.contains("frame=1/2"), "{time}");
        assert!(
            animate_report(&model, &animation, 0, "SYNTH.SRA", FrameChoice::Index(2)).is_err(),
            "a frame past the table must be loud"
        );
    }

    #[test]
    fn clip_listing_reports_the_structural_identity_of_each_table() {
        let container = crate::sra::synthetic_animation_container(
            &[0x001, 0x001],
            2,
            100,
            &[1024.0, 0.0, 0.0, 0.0],
        );
        let animation = crate::sra::SraAnimation::load(container, 2).expect("synthetic table");
        let listing = clip_listing(&animation, "SYNTH.SRA");
        let lines: Vec<&str> = listing.lines().collect();
        assert_eq!(
            lines[0],
            "sra clips=1 slots=2 base=1 additional=0 duplicates=0 distinct=1 rejected_aliases=2 rejected_invalid=0 (SYNTH.SRA)"
        );
        assert!(
            lines[1].starts_with(
                "clip index=0 record=0 offset=0 frames=2 divisor=100 channels=3 flags=0x01 fp=2:100:"
            ),
            "{}",
            lines[1]
        );
    }

    #[test]
    fn fingerprint_keys_parse_the_probe_format_and_ignore_noise() {
        let keys = fingerprint_keys(
            "# comment\nfp=6:580:deadbeef extra\n6:580:DEADBEEF\nnot a key\n",
        );
        assert_eq!(keys, vec!["6:580:deadbeef".to_string()]);
        assert_eq!(
            parse_fingerprint_key("1:100:00abcdef"),
            Some("1:100:00abcdef".to_string())
        );
        assert_eq!(parse_fingerprint_key("1:100"), None);
        assert_eq!(parse_fingerprint_key("x:100:zz"), None);
        assert_eq!(parse_fingerprint_key("1:100:00abcdef:9"), None);
    }

    #[test]
    fn match_report_reports_absent_as_a_result_not_an_error() {
        let scan = MatchScan::default();
        let (report, located, absent) = match_report(&["1:100:deadbeef".to_string()], &scan);
        assert_eq!((located, absent), (0, 1));
        assert!(report.contains("match fp=1:100:deadbeef absent"), "{report}");
        assert!(
            report.contains("match summary files=0 skipped=0 fingerprints=1 located=0 absent=1"),
            "{report}"
        );
    }

    #[test]
    fn scan_sra_directory_indexes_every_located_table_by_file_and_record() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let container = crate::sra::synthetic_animation_container(&[0x001], 2, 100, &[10.0, 20.0]);
        std::fs::write(tmp.path().join("A.SRA"), &container).expect("write A.SRA");
        std::fs::write(tmp.path().join("BAD.SRA"), b"not a container").expect("write BAD.SRA");
        std::fs::write(tmp.path().join("IGNORE.SRM"), b"x").expect("write IGNORE.SRM");

        let scan = scan_sra_directory(tmp.path(), 1).expect("scan must succeed");
        assert_eq!(scan.files_scanned, 1);
        assert_eq!(scan.files_skipped, 1, "a non-container .SRA is skipped, not fatal");
        assert_eq!(scan.hits.len(), 1);
        let hit = &scan.hits[0];
        assert_eq!(hit.file, "A.SRA");
        assert_eq!((hit.record, hit.index, hit.offset), (0, 0, 0));
        assert_eq!((hit.frames, hit.divisor, hit.channels), (2, 100, 3));

        let (report, located, absent) = match_report(&[hit.key.clone()], &scan);
        assert_eq!((located, absent), (1, 0));
        assert!(report.contains("file=A.SRA record=0 index=0"), "{report}");
        assert!(
            report.contains("match summary files=1 skipped=1 fingerprints=1 located=1 absent=0"),
            "{report}"
        );
    }

    #[test]
    fn animate_input_requires_sra_archive_and_entry() {
        let argv = |items: &[&str]| items.iter().map(|item| item.to_string()).collect::<Vec<_>>();
        let parsed_argv = argv(&[
            "--sra", "R.SRA", "--bigfile", "B.DAT", "--entry", "66", "--frame", "24",
        ]);
        let parsed = animate_input(&parsed_argv).expect("full argv must parse");
        assert_eq!(
            (parsed.sra, parsed.dat, parsed.entry, parsed.frame, parsed.time),
            ("R.SRA", Some("B.DAT"), Some(66), Some(24), None)
        );
        assert_eq!((parsed.anim_fps, parsed.anim_once), (crate::sra::ANIMATION_FPS, false));
        assert_eq!(
            (parsed.clip, parsed.list_clips, parsed.rank_clips),
            (None, false, false)
        );
        assert_eq!((parsed.top, parsed.slots), (crate::clip_rank::DEFAULT_TOP, None));

        let clip_argv = argv(&[
            "--sra", "R.SRA", "--bigfile", "B.DAT", "--entry", "66", "--clip", "7",
            "--list-clips",
        ]);
        let clip = animate_input(&clip_argv).expect("clip flags must parse");
        assert_eq!((clip.clip, clip.list_clips), (Some(7), true));

        let dump_argv = argv(&[
            "--sra", "R.SRA", "--bigfile", "B.DAT", "--entry", "66",
            "--dump-unmapped", "UNMAPPED.TXT",
        ]);
        let dump = animate_input(&dump_argv).expect("dump flag must parse");
        assert_eq!(dump.dump_unmapped, Some("UNMAPPED.TXT"));

        let flagged_argv = argv(&[
            "--sra", "R.SRA", "--bigfile", "B.DAT", "--entry", "66", "--anim-fps", "20",
            "--anim-once",
        ]);
        let flagged = animate_input(&flagged_argv).expect("playback flags must parse");
        assert_eq!((flagged.anim_fps, flagged.anim_once), (20, true));

        assert!(matches!(
            animate_input(&argv(&[
                "--sra", "R.SRA", "--bigfile", "B.DAT", "--entry", "66", "--anim-fps", "241",
            ])),
            Err(message) if message.contains("1..=240")
        ));
        assert!(animate_input(&argv(&["--sra", "R.SRA", "--bigfile", "B.DAT"])).is_err());
        assert!(
            animate_input(&argv(&["--sra", "R.SRA", "--bigfile", "B.DAT", "--entry", "x"])).is_err()
        );
        assert!(
            animate_input(&argv(&[
                "--sra", "R.SRA", "--bigfile", "B.DAT", "--entry", "1", "--bogus", "2",
            ]))
            .is_err()
        );

        let rank_argv = argv(&[
            "--sra", "R.SRA", "--rank-clips", "--slots", "66", "--top", "4",
        ]);
        let rank = animate_input(&rank_argv).expect("rank mode accepts an explicit slot count");
        assert_eq!((rank.rank_clips, rank.slots, rank.top), (true, Some(66), 4));
        assert_eq!((rank.dat, rank.entry), (None, None));

        let ranked_model_argv = argv(&[
            "--sra", "R.SRA", "--rank-clips", "--bigfile", "B.DAT", "--entry", "66",
        ]);
        let ranked_model =
            animate_input(&ranked_model_argv).expect("rank mode derives slots from a model");
        assert_eq!(
            (ranked_model.slots, ranked_model.dat, ranked_model.entry),
            (None, Some("B.DAT"), Some(66))
        );

        assert!(animate_input(&argv(&["--sra", "R.SRA", "--rank-clips"])).is_err());
        assert!(
            animate_input(&argv(&[
                "--sra", "R.SRA", "--rank-clips", "--slots", "66", "--frame", "1",
            ]))
            .is_err()
        );
        assert!(animate_input(&argv(&["--sra", "R.SRA", "--top", "4"])).is_err());
        assert!(
            animate_input(&argv(&[
                "--sra", "R.SRA", "--rank-clips", "--slots", "66", "--bigfile", "B.DAT",
                "--entry", "66",
            ]))
            .is_err()
        );
    }

    #[test]
    fn clip_metrics_input_requires_exactly_one_source_and_honours_top() {
        let argv = |items: &[&str]| items.iter().map(|item| item.to_string()).collect::<Vec<_>>();
        let file_argv = argv(&["--sra", "HUNTER.SRA", "--slots", "44", "--top", "3"]);
        let parsed =
            clip_metrics_input(&file_argv).expect("file form must parse");
        assert_eq!(
            (parsed.sra, parsed.sra_dir, parsed.slots, parsed.top, parsed.validate),
            (Some("HUNTER.SRA"), None, Some(44), 3, false)
        );
        let dir_argv = argv(&["--sra-dir", "OBJECT", "--validate"]);
        let scan = clip_metrics_input(&dir_argv).expect("directory form must parse");
        assert_eq!((scan.sra, scan.sra_dir, scan.validate), (None, Some("OBJECT"), true));
        assert_eq!(scan.top, crate::clip_metrics::DEFAULT_TOP);

        assert!(clip_metrics_input(&argv(&[])).is_err());
        assert!(clip_metrics_input(&argv(&["--sra", "A.SRA", "--sra-dir", "B"])).is_err());
        assert!(clip_metrics_input(&argv(&["--sra", "A.SRA", "--slots", "0"])).is_err());
        assert!(clip_metrics_input(&argv(&["--sra", "A.SRA", "--top", "65"])).is_err());

        let skeleton_argv = argv(&[
            "--sra", "HUNTER.SRA", "--bigfile", "BIGFILE.DAT", "--entry", "231",
        ]);
        let skeleton =
            clip_metrics_input(&skeleton_argv).expect("skeleton form must parse");
        assert_eq!(
            (skeleton.bigfile, skeleton.entry, skeleton.slots),
            (Some("BIGFILE.DAT"), Some(231), None)
        );
        assert!(clip_metrics_input(&argv(&["--sra", "A.SRA", "--bigfile", "B.DAT"])).is_err());
        assert!(clip_metrics_input(&argv(&["--sra", "A.SRA", "--entry", "1"])).is_err());
        assert!(clip_metrics_input(&argv(&[
            "--sra-dir", "OBJECT", "--bigfile", "B.DAT", "--entry", "1",
        ]))
        .is_err());
    }

    #[test]
    fn validation_expectations_are_the_measured_gate_only() {
        let (slots, expected) = validation_expectations("raziel").expect("raziel fixture");
        assert_eq!(slots, 66);
        assert_eq!(expected.len(), 5);
        let (slots, expected) = validation_expectations("SlUaGh").expect("sluagh fixture");
        assert_eq!(slots, 24);
        assert_eq!(expected, &[("idle", 8), ("walk", 1)]);
        assert!(validation_expectations("HUNTER").is_none());
    }

    #[test]
    fn animate_frame_override_wins_over_the_playback_clock() {
        assert_eq!(animate_choice(Some(24), None, 1, true), Ok(FrameChoice::Index(24)));
        assert_eq!(animate_choice(None, Some(100), 1, true), Ok(FrameChoice::Time(100)));
        assert_eq!(
            animate_choice(None, None, 1, false),
            Ok(FrameChoice::Playback {
                tick: 0,
                fps: 1,
                policy: crate::sra::PlaybackLoop::Loop,
            })
        );
        assert_eq!(
            animate_choice(None, None, 1, true),
            Ok(FrameChoice::Playback {
                tick: 0,
                fps: 1,
                policy: crate::sra::PlaybackLoop::Once,
            })
        );
        assert!(animate_choice(Some(1), Some(2), 50, false).is_err());
    }

    #[test]
    fn facing_reports_the_produced_yaw_and_the_first_skinned_vertices() {
        let model = crate::object::parse_object(&crate::object::synthetic_bone_model())
            .expect("the synthetic bone model must parse");

        let forward = facing_report(&model, 0.0, 1.0).expect("+Y is a direction");
        assert!(forward.contains("yaw_binary=1024.000"), "{forward}");
        assert!(forward.contains("yaw_deg=90.000"), "{forward}");
        assert!(
            forward.contains("moved=2"),
            "the two upper vertices rotate; the one on the Z axis is yaw-invariant: {forward}"
        );
        assert!(forward.contains("first="), "{forward}");

        let identity = facing_report(&model, 1.0, 0.0).expect("+X is a direction");
        assert!(identity.contains("yaw_binary=0.000"), "{identity}");
        assert!(identity.contains("moved=0"), "zero yaw is the rest pose: {identity}");

        assert!(
            facing_report(&model, 0.0, 0.0).is_err(),
            "a zero-length direction must be loud, not an invented facing"
        );
    }

    #[test]
    fn facing_input_and_direction_are_validated_before_any_file_read() {
        let argv = |items: &[&str]| items.iter().map(|item| item.to_string()).collect::<Vec<_>>();
        assert_eq!(
            facing_input(&argv(&[
                "--bigfile", "A.DAT", "--entry", "3", "--direction", "0:1"
            ])),
            Ok(("A.DAT", 3, "0:1"))
        );
        assert!(facing_input(&argv(&["--bigfile", "A.DAT", "--entry", "3"])).is_err());
        assert!(facing_input(&argv(&[
            "--bigfile", "A.DAT", "--entry", "x", "--direction", "0:1"
        ]))
        .is_err());
        assert_eq!(parse_direction("0:1"), Ok((0.0, 1.0)));
        assert!(parse_direction("0").is_err());
        assert!(parse_direction("0:1:2").is_err());
        assert!(parse_direction("nan:1").is_err());
    }

    #[test]
    fn object_mesh_pose_file_skins_the_bone_ranges() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let dat = write_tmp(
            &tmp,
            "BIGFILE.DAT",
            &synthetic_archive(&[crate::object::synthetic_bone_model()]),
        );
        let pose = write_tmp(
            &tmp,
            "POSE.TXT",
            b"1 0 0 0 1 0 0 0 1 1 0 0 0\n1 0 0 0 0 -1 0 1 0 1 0 0 0\n",
        );
        let captured = Rc::new(std::cell::RefCell::new(None));
        let sink = Rc::clone(&captured);
        let args = vec![
            "--bigfile".to_string(),
            dat.clone(),
            "--entry".to_string(),
            "0".to_string(),
            "--pose".to_string(),
            pose,
        ];
        let code = run_object_mesh_with(&args, move |positions, indices, _| {
            *sink.borrow_mut() = Some((positions.to_vec(), indices.len()));
            Ok(())
        });
        assert_eq!(code, ExitCode::SUCCESS);
        let (positions, indices) = captured.borrow_mut().take().expect("render must be reached");
        assert_eq!(indices, 15, "a pose never changes topology");
        assert_eq!(&positions[..2], &[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]]);
        assert_eq!(positions[2], [0.0, 10.0, 20.0], "bone 1 rotates about its rest origin");
        let bad = write_tmp(&tmp, "BAD.TXT", b"1 2 3\n");
        let args = vec![
            "--bigfile".to_string(),
            dat,
            "--entry".to_string(),
            "0".to_string(),
            "--pose".to_string(),
            bad,
        ];
        assert_eq!(
            run_object_mesh_with(&args, |_, _, _| Ok(())),
            ExitCode::from(1),
            "a short pose line must be loud, not a window"
        );
    }

    #[test]
    fn textured_arms_refuse_before_a_window() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let dat = write_tmp(
            &tmp,
            "BIGFILE.DAT",
            &synthetic_archive(&[crate::object::synthetic_model()]),
        );
        let bank = write_tmp(&tmp, "TEXTURES.BIG", &synthetic_texture_bank(1));
        let object = vec![
            "--bigfile".to_string(),
            dat.clone(),
            "--entry".to_string(),
            "0".to_string(),
            "--textures".to_string(),
            bank.clone(),
        ];
        assert_eq!(
            run_object_mesh(&object),
            ExitCode::from(2),
            "page 0x3AB is outside the one-page bank"
        );
        assert_eq!(
            run_object_mesh(&["--textures".to_string(), bank.clone()]),
            ExitCode::from(1)
        );
        assert_eq!(
            run_level_render(&["--textures".to_string(), bank.clone()]),
            ExitCode::from(1),
            "--textures requires --objects"
        );
        assert_eq!(
            run_level_render(&[
                "--bigfile".to_string(),
                dat,
                "--entry".to_string(),
                "0".to_string(),
                "--objects".to_string(),
                "--textures".to_string(),
                bank,
            ]),
            ExitCode::from(1),
            "an object container is not a PCM unit"
        );
    }

    #[test]
    fn level_objects_lists_archive_entries_and_totals_a_group() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let dat = write_tmp(
            &tmp,
            "BIGFILE.DAT",
            &synthetic_archive(&[
                synthetic_entry_pcm("under1"),
                synthetic_entry_pcm("under2"),
            ]),
        );
        let entry = vec![
            "--bigfile".to_string(),
            dat.clone(),
            "--entry".to_string(),
            "0".to_string(),
        ];
        assert_eq!(run_level_objects(&entry), ExitCode::SUCCESS);
        let group = vec![
            "--bigfile".to_string(),
            dat.clone(),
            "--group".to_string(),
            "under".to_string(),
        ];
        assert_eq!(run_level_objects(&group), ExitCode::SUCCESS);
        assert_eq!(
            run_level_objects(&["--bigfile".to_string(), dat]),
            ExitCode::from(1)
        );
        assert_eq!(run_level_objects(&[]), ExitCode::from(1));
    }

    #[test]
    fn flag_census_counts_a_synthetic_archive_and_rejects_bad_shapes() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let dat = write_tmp(
            &tmp,
            "BIGFILE.DAT",
            &synthetic_archive(&[synthetic_entry_pcm("under1"), synthetic_entry_pcm("under2")]),
        );
        let args = vec!["--bigfile".to_string(), dat.clone()];
        assert_eq!(run_flag_census(&args), ExitCode::SUCCESS);
        let named = vec![
            "--bigfile".to_string(),
            dat.clone(),
            "--name".to_string(),
            "nobody".to_string(),
        ];
        assert_eq!(run_flag_census(&named), ExitCode::SUCCESS);
        assert_eq!(run_flag_census(&["--bigfile".to_string()]), ExitCode::from(1));
        assert_eq!(run_flag_census(&[]), ExitCode::from(1));
        assert_eq!(
            run_flag_census(&["--name".to_string(), "x".to_string()]),
            ExitCode::from(1)
        );
        let missing = tmp.path().join("missing.DAT").to_string_lossy().into_owned();
        assert_eq!(
            run_flag_census(&["--bigfile".to_string(), missing]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn level_group_discovers_a_family_and_refuses_bad_shapes() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let dat = write_tmp(
            &tmp,
            "BIGFILE.DAT",
            &synthetic_archive(&[
                synthetic_entry_pcm("under1"),
                synthetic_entry_pcm("under2"),
                synthetic_entry_pcm("underx"),
            ]),
        );
        let group = |prefix: &str| {
            vec!["--bigfile".to_string(), dat.clone(), "--group".to_string(), prefix.to_string()]
        };
        assert_eq!(run_level_geometry(&group("under")), ExitCode::SUCCESS);
        assert_eq!(run_level_geometry(&group("nosuch")), ExitCode::from(1));
        assert_eq!(run_level_geometry(&group("")), ExitCode::from(1));
        assert_eq!(run_level_render(&group("under")), ExitCode::from(1));
        assert_eq!(
            run_level_geometry(&[
                "--bigfile".to_string(),
                dat.clone(),
                "--entry".to_string(),
                "0".to_string(),
                "--group".to_string(),
                "under".to_string(),
            ]),
            ExitCode::from(1)
        );
        assert_eq!(
            run_level_geometry(&["--group".to_string(), "under".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn mesh_missing_and_extra_args_are_loud_exit_1() {
        assert_eq!(run_mesh(&[]), ExitCode::from(1));
        assert_eq!(run_mesh(&["a.srm".to_string(), "b.srm".to_string()]), ExitCode::from(1));
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let absent = tmp.path().join("absent.srm").to_string_lossy().into_owned();
        assert_eq!(run_mesh(&[absent]), ExitCode::from(1));
    }

    #[test]
    fn mesh_bad_magic_and_truncated_files_are_loud_exit_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let bad = write_tmp(&tmp, "bad.srm", b"NOPE-not-a-mesh-at-all-....");
        assert_eq!(run_mesh(&[bad]), ExitCode::from(1));
        let mut short = b"SRM\x01".to_vec();
        short.extend_from_slice(&[0u8; 8]);
        let cut = write_tmp(&tmp, "cut.srm", &short);
        assert_eq!(run_mesh(&[cut]), ExitCode::from(1));
    }

    /// Identity 3x4 affine that passes the `extra > 0` orthonormality check.
    const IDENTITY_AFFINE: [f32; 12] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
    ];

    /// Minimal synthetic `.SRM` (no shaders, no materials, sentinel arm)
    /// with a caller-chosen matrix pool, joint prefix, and weighted vertices.
    fn synthetic_srm(
        extra: &[[f32; 12]],
        joints: &[[f32; 3]],
        verts: &[([f32; 3], [u8; 3], [u8; 3])],
    ) -> Vec<u8> {
        use crate::srm::{
            FLAG_BYTES, JOINT_SLOTS, MAGIC, OFF_MATERIAL, OFF_V, SENTINEL, VERTEX_STRIDE,
        };
        let mut b = Vec::new();
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&(extra.len() as u32).to_le_bytes());
        for m in extra {
            for v in m {
                b.extend_from_slice(&v.to_le_bytes());
            }
        }
        let mut pool = [[0.0f32; 3]; JOINT_SLOTS];
        pool[..joints.len()].copy_from_slice(joints);
        for j in pool.iter().flatten() {
            b.extend_from_slice(&j.to_le_bytes());
        }
        b.extend_from_slice(&SENTINEL.to_le_bytes());
        b.extend(std::iter::repeat_n(0u8, FLAG_BYTES as usize));
        b.extend_from_slice(&(verts.len() as u32).to_le_bytes());
        b.extend_from_slice(&3u32.to_le_bytes());
        for (pos, idx, weights) in verts {
            for x in pos {
                b.extend_from_slice(&x.to_le_bytes());
            }
            b.extend(std::iter::repeat_n(0u8, OFF_MATERIAL - 12));
            b.push(0);
            b.extend_from_slice(idx);
            b.push(0);
            b.extend_from_slice(weights);
            b.push(0);
            b.extend(std::iter::repeat_n(
                0u8,
                VERTEX_STRIDE as usize - OFF_V - 1,
            ));
        }
        for f in [0u16, 1, 2] {
            b.extend_from_slice(&f.to_le_bytes());
        }
        b
    }

    /// Joint 0 at the origin with its tail at `+Y`, so the derived swing
    /// axis is `+X` and 45 degrees maps `[0, 0, 1]` to `[0, -s, c]`.
    fn pose_joints() -> [[f32; 3]; 2] {
        [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    }

    fn weighted_verts() -> [([f32; 3], [u8; 3], [u8; 3]); 3] {
        [
            ([0.0, 0.0, 1.0], [0, 0, 0], [255, 0, 0]),
            ([2.0, 0.0, 0.0], [0, 0, 0], [255, 0, 0]),
            ([0.0, 0.0, 0.0], [0, 0, 0], [255, 0, 0]),
        ]
    }

    fn rest_positions() -> Vec<[f32; 3]> {
        weighted_verts().iter().map(|(pos, _, _)| *pos).collect()
    }

    fn pose_args(path: &str, spec: &str) -> Vec<String> {
        vec![path.to_string(), "--pose".to_string(), spec.to_string()]
    }

    /// Run the mesh CLI with a capturing renderer, so tests prove whether
    /// the render call was reached without ever opening a window.
    fn run_mesh_capture(args: &[String]) -> (ExitCode, bool, Option<Vec<[f32; 3]>>) {
        let reached = Rc::new(std::cell::Cell::new(false));
        let captured = Rc::new(std::cell::RefCell::new(None));
        let (seen, sink) = (Rc::clone(&reached), Rc::clone(&captured));
        let code = run_mesh_with(args, move |positions, _, _| {
            seen.set(true);
            *sink.borrow_mut() = Some(positions.to_vec());
            Ok(())
        });
        let rendered = reached.get().then(|| captured.borrow_mut().take()).flatten();
        (code, reached.get(), rendered)
    }

    fn assert_mesh_refused(args: &[String], why: &str) {
        let (code, reached, positions) = run_mesh_capture(args);
        assert_eq!(code, ExitCode::from(1), "{why}: must exit 1");
        assert!(!reached, "{why}: must not reach the render call");
        assert!(positions.is_none(), "{why}: must not render positions");
    }

    #[test]
    fn mesh_rest_path_reaches_render_unchanged() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let path = write_tmp(&tmp, "rest.srm", &synthetic_srm(&[], &pose_joints(), &weighted_verts()));
        let (code, reached, positions) = run_mesh_capture(&[path]);
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(reached, "rest --mesh must still reach the render call");
        assert_eq!(positions.expect("render positions"), rest_positions());
    }

    #[test]
    fn mesh_pose_valid_spec_reaches_render_with_deformed_positions() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let path = write_tmp(&tmp, "pose.srm", &synthetic_srm(&[], &pose_joints(), &weighted_verts()));
        let (code, reached, positions) = run_mesh_capture(&pose_args(&path, "0:45"));
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(reached, "a valid --pose spec must reach the render call");
        let rendered = positions.expect("render must receive posed positions");
        let moved = rendered[0];
        let diag = std::f32::consts::FRAC_1_SQRT_2;
        assert!((moved[1] + diag).abs() < 1e-4, "expected a -45-degree X swing, got {moved:?}");
        assert!((moved[2] - diag).abs() < 1e-4);
        assert_eq!(rendered[1], [2.0, 0.0, 0.0], "pivot vertices stay put");
        let (code, reached, positions) = run_mesh_capture(&pose_args(&path, "0:0"));
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(reached, "zero angle still reaches the render call");
        assert_eq!(positions.expect("render positions"), rest_positions());
    }

    #[test]
    fn mesh_pose_refusals_exit_1_without_a_window() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let rest = write_tmp(&tmp, "rest.srm", &synthetic_srm(&[], &pose_joints(), &weighted_verts()));
        let hd = write_tmp(&tmp, "hd.srm", &synthetic_srm(&[IDENTITY_AFFINE], &pose_joints(), &weighted_verts()));
        assert_mesh_refused(&pose_args(&hd, "0:45"), "extra > 0 model");
        for spec in ["7", ":45", "7:", "7:45:0", "x:45", "7:nan", "7:361", "128:45"] {
            assert_mesh_refused(&pose_args(&rest, spec), &format!("bad spec {spec:?}"));
        }
        assert_mesh_refused(&pose_args(&rest, "5:45"), "bone with no weighted vertex");
        let mut mixed = pose_args(&rest, "0:45");
        mixed.push("--tshow".to_string());
        assert_mesh_refused(&mixed, "--pose with an incompatible mode");
        let mut cut = synthetic_srm(&[], &pose_joints(), &weighted_verts());
        cut.truncate(20);
        let cut = write_tmp(&tmp, "cut.srm", &cut);
        assert_mesh_refused(&pose_args(&cut, "0:45"), "truncated bone block");
    }

    #[test]
    fn pose_outside_the_mesh_mode_is_refused() {
        let args = ["--textures", "TEXTURES.BIG", "--tshow", "0", "--pose", "7:45"].map(String::from);
        let err = pose_mode_conflict(&args).expect("--pose in another mode must be refused");
        assert!(err.contains("--tshow"), "{err}");
        assert!(pose_mode_conflict(&["--mesh", "a.srm", "--pose", "7:45"].map(String::from)).is_none());
        let bare = pose_mode_conflict(&["--pose", "7:45"].map(String::from));
        assert!(bare.expect("bare --pose must be refused").contains("--pose"));
    }

    #[test]
    fn mesh_textured_wrong_arg_count_or_order_exit_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let srm = write_tmp(&tmp, "x.srm", b"NOPE");
        assert_eq!(run_mesh_textured(&[srm.clone()]), ExitCode::from(1));
        assert_eq!(
            run_mesh_textured(&[srm.clone(), "--wrong".to_string(), tmp.path().to_string_lossy().into_owned()]),
            ExitCode::from(1)
        );
        assert_eq!(
            run_mesh_textured(&[srm.clone(), "--tex-dir".to_string(), tmp.path().to_string_lossy().into_owned(), "extra".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn mesh_textured_missing_files_exit_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let absent_srm = tmp.path().join("absent.srm").to_string_lossy().into_owned();
        let tex_dir = tmp.path().to_string_lossy().into_owned();
        assert_eq!(
            run_mesh_textured(&[absent_srm, "--tex-dir".to_string(), tex_dir]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn mesh_textured_missing_tex_dir_exit_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let srm = write_tmp(&tmp, "x.srm", b"NOPE");
        let absent_dir = tmp.path().join("no-such-dir").to_string_lossy().into_owned();
        assert_eq!(
            run_mesh_textured(&[srm, "--tex-dir".to_string(), absent_dir]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn mesh_all_wrong_args_exit_1() {
        assert_eq!(run_mesh_all(&[]), ExitCode::from(1));
        assert_eq!(run_mesh_all(&["dir".to_string()]), ExitCode::from(1));
        assert_eq!(
            run_mesh_all(&["dir".to_string(), "wrong".to_string(), "tex".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn mesh_all_missing_dirs_exit_1() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let real = tmp.path().to_string_lossy().into_owned();
        let absent = tmp
            .path()
            .join("no-such")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            run_mesh_all(&[absent.clone(), "--tex-dir".into(), real.clone()]),
            ExitCode::from(1)
        );
        assert_eq!(
            run_mesh_all(&[real, "--tex-dir".into(), absent]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn mesh_all_empty_srm_dir_exit_1() {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::write(tmp.path().join("notes.txt"), b"x").unwrap();
        let dir = tmp.path().to_string_lossy().into_owned();
        assert_eq!(
            run_mesh_all(&[dir.clone(), "--tex-dir".into(), dir]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn strip_noops_removes_compat_flags() {
        let input = vec![
            "--nosteam".to_string(),
            "-nocheck".to_string(),
            "-skipintro".to_string(),
            "--bigfile".to_string(),
            "x.big".to_string(),
        ];
        assert_eq!(
            strip_launcher_noops(input),
            vec!["--bigfile".to_string(), "x.big".to_string()]
        );
    }

    #[test]
    fn strip_noops_preserves_unknown_and_paths() {
        let input = vec!["foo.dds".to_string(), "-foo".to_string()];
        assert_eq!(strip_launcher_noops(input.clone()), input);
    }

    /// Synthetic 16-byte frame with all nibbles 7 (filter 0, shift 0).
    fn audio_frame(flag: u8) -> Vec<u8> {
        let mut frame = vec![0u8; crate::snd::FRAME_BYTES];
        frame[1] = flag;
        for byte in &mut frame[2..] {
            *byte = 0x77;
        }
        frame
    }

    /// Synthetic `.SND`: one program, one zone (wave 0), given offsets.
    fn audio_snd(waves: &[u32]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"DNSa");
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(&0x0106u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&(waves.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 4]);
        let mut zone = [0u8; crate::snd::ZONE_BYTES];
        zone[7] = 127;
        bytes.extend_from_slice(&zone);
        for &offset in waves {
            bytes.extend_from_slice(&offset.to_le_bytes());
        }
        bytes
    }

    fn audio_smp(body: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"PMSa");
        bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
        bytes.extend_from_slice(body);
        bytes
    }

    fn write_audio_pair(dir: &tempfile::TempDir, waves: &[u32], body: &[u8]) -> String {
        let snd = write_tmp(dir, "TRACK.SND", &audio_snd(waves));
        write_tmp(dir, "TRACK.SMP", &audio_smp(body));
        snd
    }

    #[test]
    fn audio_alist_lists_every_wave_and_exits_0() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let body = [audio_frame(0), audio_frame(0)].concat();
        let snd = write_audio_pair(&tmp, &[0, 16], &body);
        assert_eq!(
            run_audio(&[snd, "--alist".to_string()]),
            ExitCode::SUCCESS
        );
    }

    #[test]
    fn audio_wave_decode_writes_a_canonical_wav() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let body = [audio_frame(0), audio_frame(7)].concat();
        let snd = write_audio_pair(&tmp, &[0], &body);
        let out = tmp.path().join("one.wav");
        assert_eq!(
            run_audio(&[
                snd,
                "--wave".to_string(),
                "0".to_string(),
                "--out".to_string(),
                out.to_string_lossy().into_owned(),
            ]),
            ExitCode::SUCCESS
        );
        let bytes = std::fs::read(&out).expect("wav must exist");
        assert_eq!(bytes.len(), crate::wav::WAV_HEADER_BYTES + 28 * 2);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(
            u32::from_le_bytes(bytes[24..28].try_into().expect("rate field")),
            44_100
        );
        assert_eq!(
            u32::from_le_bytes(bytes[40..44].try_into().expect("data size")),
            28 * 2
        );
    }

    #[test]
    fn audio_decode_refuses_an_out_of_range_wave() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let snd = write_audio_pair(&tmp, &[0], &audio_frame(0));
        let out = tmp.path().join("one.wav");
        assert_eq!(
            run_audio(&[
                snd,
                "--wave".to_string(),
                "999".to_string(),
                "--out".to_string(),
                out.to_string_lossy().into_owned(),
            ]),
            ExitCode::from(1)
        );
        assert!(!out.exists(), "a refused run must leave no WAV behind");
    }

    #[test]
    fn audio_refuses_a_bad_magic_and_a_foreign_header_size() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let body = audio_frame(0);
        write_tmp(&tmp, "TRACK.SMP", &audio_smp(&body));

        let mut bad_magic = audio_snd(&[0]);
        bad_magic[0..4].copy_from_slice(b"DNSb");
        let snd = write_tmp(&tmp, "TRACK.SND", &bad_magic);
        assert_eq!(
            run_audio(&[snd, "--alist".to_string()]),
            ExitCode::from(1)
        );

        let mut bad_size = audio_snd(&[0]);
        bad_size[4..8].copy_from_slice(&28u32.to_le_bytes());
        let snd = write_tmp(&tmp, "TRACK.SND", &bad_size);
        assert_eq!(
            run_audio(&[snd, "--alist".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn audio_refuses_a_missing_bank_and_a_size_mismatch() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let snd = write_tmp(&tmp, "TRACK.SND", &audio_snd(&[0]));
        assert_eq!(
            run_audio(&[snd.clone(), "--alist".to_string()]),
            ExitCode::from(1)
        );

        let mut smp = audio_smp(&audio_frame(0));
        smp[4..8].copy_from_slice(&15u32.to_le_bytes());
        write_tmp(&tmp, "TRACK.SMP", &smp);
        assert_eq!(
            run_audio(&[snd, "--alist".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn audio_refuses_an_output_inside_a_git_tree() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let snd = write_audio_pair(&tmp, &[0], &audio_frame(0));
        std::fs::create_dir(tmp.path().join(".git")).expect("synthetic .git dir");
        let out = tmp.path().join("refused.wav");
        assert_eq!(
            run_audio(&[
                snd,
                "--wave".to_string(),
                "0".to_string(),
                "--out".to_string(),
                out.to_string_lossy().into_owned(),
            ]),
            ExitCode::from(1)
        );
        assert!(!out.exists(), "the git guard must refuse before writing");
    }

    #[test]
    fn audio_refuses_a_missing_output_parent() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let snd = write_audio_pair(&tmp, &[0], &audio_frame(0));
        let out = tmp.path().join("absent").join("one.wav");
        assert_eq!(
            run_audio(&[
                snd,
                "--wave".to_string(),
                "0".to_string(),
                "--out".to_string(),
                out.to_string_lossy().into_owned(),
            ]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn audio_usage_shapes_exit_1() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let snd = write_audio_pair(&tmp, &[0], &audio_frame(0));
        assert_eq!(
            run_audio(&[snd.clone(), "--wave".to_string(), "1".to_string()]),
            ExitCode::from(1)
        );
        assert_eq!(
            run_audio(&[snd, "--alist".to_string(), "extra".to_string()]),
            ExitCode::from(1)
        );
    }

    #[test]
    fn routed_archive_list_matches_the_legacy_exit_code() {
        let tmp = tempfile::tempdir().expect("tempdir must succeed");
        let big = write_tmp(&tmp, "BIGFILE.DAT", &[0u8; 4]);
        let legacy = dispatch(&["--bigfile".to_string(), big.clone(), "--list".to_string()]);
        let routed = match crate::cli_argv::route(&[
            "archive".to_string(),
            "list".to_string(),
            big,
        ]) {
            crate::cli_argv::Route::Dispatch(argv) => argv,
            other => panic!("expected Dispatch, got {other:?}"),
        };
        assert_eq!(legacy, dispatch(&routed));
    }
}