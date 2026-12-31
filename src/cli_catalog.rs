//! Static capability catalog for the grouped CLI.
//!
//! This module is data only: it describes every existing mode, the legacy
//! argv shape it maps to, and whether it opens a window. It performs no
//! filesystem access and no execution, so the help surface is unit-testable
//! without a terminal, a process, or game bytes.

/// One existing capability. `legacy` is the argv shape `main` already
/// accepts; `window` says whether the handler opens a window or only prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capability {
    pub group: &'static str,
    pub name: &'static str,
    pub legacy: &'static str,
    pub summary: &'static str,
    pub window: bool,
}

impl Capability {
    /// Whether this capability emits `token` as a bare flag with no value.
    pub fn takes_flag(&self, token: &str) -> bool {
        if token == "--anim-once" {
            return matches!(self.name, "animate" | "play");
        }
        if token == "--cull-report" {
            return self.name == "play";
        }
        if token == "--cinematic" {
            return self.name == "play";
        }
        if token == "--mute" {
            return self.name == "play";
        }
        if token == "--validate" {
            return self.name == "clip-metrics";
        }
        if token == "--json" {
            return self.name == "actor-bestiary";
        }
        token == "--list-clips" && self.name == "animate"
    }

    /// Whether this capability emits `token` as a named option with a value
    /// instead of a literal token followed by its operand placeholder.
    pub fn takes_value(&self, token: &str) -> bool {
        if token == "--textures" {
            return matches!(
                self.name,
                "object-mesh" | "render-objects" | "render-entry" | "render-group" | "play"
            );
        }
        matches!(token, "--map" | "--pose" | "--tex-dir" | "--out")
            || (self.name == "facing"
                && matches!(token, "--bigfile" | "--entry" | "--direction"))
            || (self.name == "animate"
                && matches!(
                    token,
                    "--sra" | "--bigfile" | "--entry" | "--frame" | "--time" | "--anim-fps"
                        | "--dump-unmapped"
                ))
            || (self.name == "match-unmapped" && matches!(token, "--sra-dir" | "--slots"))
            || (self.name == "music" && token == "--seconds")
            || (self.name == "bank" && token == "--sound")
            || (self.name == "clip-metrics"
                && matches!(token, "--sra" | "--sra-dir" | "--slots" | "--top"))
            || (self.name == "play"
                && matches!(
                    token,
                    "--bigfile"
                        | "--unit"
                        | "--group"
                        | "--ticks"
                        | "--camera"
                        | "--sra"
                        | "--sra-dir"
                        | "--experience"
                        | "--labels-store"
                        | "--clip-inspect"
                        | "--anim-fps"
                        | "--input-script"
                        | "--route"
                        | "--player-pos"
                        | "--abilities"
                        | "--cam-distance"
                        | "--cam-height"
                        | "--cull-report"
                        | "--warp-to"
                        | "--warp-at"
                        | "--warp-cycle"
                        | "--cam-path"
                        | "--cutscene"
                        | "--scene"
                        | "--lang"
                        | "--time"
                ))
            || ((self.name.ends_with("-entry")
                || matches!(self.name, "object-info" | "object-info-actors" | "object-mesh" | "bone-hierarchy"))
                && matches!(token, "--bigfile" | "--entry"))
            || (self.name.ends_with("-group")
                && matches!(token, "--bigfile" | "--group"))
            || (self.name == "reach" && matches!(token, "--bigfile" | "--start"))
            || (self.name == "check" && matches!(token, "--bigfile" | "--set" | "--experience"))
            || (self.name == "flag-census" && matches!(token, "--bigfile" | "--name"))
            || (self.name == "param-census" && token == "--bigfile")
            || (self.name == "pe-read" && matches!(token, "--dll" | "--va" | "--count"))
            || (self.name == "actor-census" && matches!(token, "--bigfile" | "--objects-dir"))
            || (self.name == "actor-bestiary" && matches!(token, "--bigfile" | "--objects-dir"))
            || (self.name == "voice-table" && token == "--id")
    }
}

/// Display order for the grouped help.
pub const GROUPS: [&str; 6] = ["texture", "archive", "mesh", "audio", "level", "game"];

/// Every existing mode, exactly once. This is the single source for help.
pub const CAPABILITIES: [Capability; 52] = [
    Capability { group: "texture", name: "list", legacy: "--textures <BIG> --tlist [--map <MAP>]", summary: "List the remaster .BIG header and slot classes.", window: false },
    Capability { group: "texture", name: "show", legacy: "--textures <BIG> --tshow <SEL> [--map <MAP>]", summary: "Show one slot as its raw 256x256 image.", window: true },
    Capability { group: "texture", name: "file", legacy: "<FILE.DDS>", summary: "Show one .DDS texture file.", window: true },
    Capability { group: "texture", name: "gallery", legacy: "<DIR>", summary: "Browse a directory of .DDS files.", window: true },
    Capability { group: "archive", name: "list", legacy: "--bigfile <DAT> --list", summary: "Print the archive index, one line per entry.", window: false },
    Capability { group: "archive", name: "show", legacy: "--bigfile <DAT> --show <SEL>", summary: "Show one archived DDS entry from memory.", window: true },
    Capability { group: "mesh", name: "show", legacy: "--mesh <SRM> [--pose <BONE>:<DEG>]", summary: "Show one .SRM mesh as a flat-shaded solid.", window: true },
    Capability { group: "mesh", name: "textured", legacy: "--mesh-textured <SRM> --tex-dir <TEX>", summary: "Show one .SRM with its material textures.", window: true },
    Capability { group: "mesh", name: "gallery", legacy: "--mesh-all <DIR> --tex-dir <TEX>", summary: "Browse a directory of .SRM meshes.", window: true },
    Capability { group: "mesh", name: "object-info", legacy: "--object-info --bigfile <DAT> --entry <INDEX>", summary: "Print one archived object container's counts and validation.", window: false },
    Capability { group: "mesh", name: "object-mesh", legacy: "--object-mesh --bigfile <DAT> --entry <INDEX> [--textures <BIG>] [--pose <FILE>]", summary: "Show one archived object container's model, optionally skinned by a slot-pose file.", window: true },
    Capability { group: "mesh", name: "object-info-actors", legacy: "--object-info --bigfile <DAT> --entry <INDEX> --actors", summary: "Print one object container's counts and actor block.", window: false },
    Capability { group: "mesh", name: "actor-census", legacy: "--actor-census --bigfile <DAT> [--objects-dir <DIR>]", summary: "Print every actor container's entries, ids and state trios, plus each monster variant record (scale, sense radius, turn rate, behaviours, spectral).", window: false },
    Capability { group: "mesh", name: "actor-bestiary", legacy: "--actor-bestiary --bigfile <DAT> [--objects-dir <DIR>] [--json]", summary: "One row per actor type with its model entry and bones, the .SRA clip count, the top heuristic idle/walk candidates, the units that place it, and the hunter/sluagh fixture check; --objects-dir is scanned for <NAME>.SRA and nothing is written.", window: false },
    Capability { group: "mesh", name: "bone-hierarchy", legacy: "--bone-hierarchy --bigfile <DAT> [--entry <INDEX>]", summary: "Print the descriptor bone hierarchy census, or one entry's tree.", window: false },
    Capability { group: "mesh", name: "srl-info", legacy: "--srl-info <FILE.SRL>", summary: "Print one .SRL clip's tracks, frames, fps and duration.", window: false },
    Capability { group: "audio", name: "list", legacy: "--audio <SND> --alist", summary: "List the waves in a .SND bank.", window: false },
    Capability { group: "audio", name: "wave", legacy: "--audio <SND> --wave <N> --out <OUT>", summary: "Write one .SND wave to a .wav file.", window: false },
    Capability { group: "audio", name: "music", legacy: "--music <SND> --out <OUT> [--seconds <N>]", summary: "Play a music track's sequences through the original's driver and write the first seconds to a stereo .wav file; --set <VAR>=<VALUE>@<SECONDS> changes a music variable on the way.", window: false },
    Capability { group: "audio", name: "bank", legacy: "--pmf <PMF> [--sound <N>] [--out <OUT>]", summary: "List the sounds of a .PMF sound bank (number, wave, rate, loop, length), or write one sound to a mono .wav file.", window: false },
    Capability { group: "audio", name: "voice-table", legacy: "--voice-table <SR1_DLL> [--id <N>]", summary: "Resolve the remaster voice-name table from the executable at runtime (longest pointer-to-name run) and print its entry count, or one id's OGG stem; read-only.", window: false },
    Capability { group: "level", name: "info", legacy: "--level-info <PATH>", summary: "Print the level header summary.", window: false },
    Capability { group: "level", name: "records", legacy: "--level-records <PATH>", summary: "Print the per-unit block census.", window: false },
    Capability { group: "level", name: "structure", legacy: "--level-structure <PATH>", summary: "Print header and relocation-directory integrity.", window: false },
    Capability { group: "level", name: "links", legacy: "--level-links <PATH>", summary: "Print the decoded link table.", window: false },
    Capability { group: "level", name: "geometry", legacy: "--level-geometry <PATH>", summary: "Print room vertex and face counts with a box.", window: false },
    Capability { group: "level", name: "objects", legacy: "--level-objects <PATH>", summary: "Print one unit's placed objects: name, position, type, flags and per-instance parameters.", window: false },
    Capability { group: "level", name: "render", legacy: "--level-render <PATH> [--textures <BIG>]", summary: "Show one unit's room geometry, flat or textured.", window: true },
    Capability { group: "level", name: "render-objects", legacy: "--level-render <PATH> --objects [--textures <BIG>]", summary: "Show one unit's room geometry plus one cube per object.", window: true },
    Capability { group: "level", name: "geometry-entry", legacy: "--level-geometry --bigfile <DAT> --entry <INDEX>", summary: "Print one archive entry's room vertex and face counts.", window: false },
    Capability { group: "level", name: "objects-entry", legacy: "--level-objects --bigfile <DAT> --entry <INDEX>", summary: "Print one archive entry's placed objects.", window: false },
    Capability { group: "level", name: "render-entry", legacy: "--level-render --bigfile <DAT> --entry <INDEX> [--textures <BIG>]", summary: "Show one archive entry's room geometry.", window: true },
    Capability { group: "level", name: "geometry-group", legacy: "--level-geometry --bigfile <DAT> --group <PREFIX>", summary: "Print every room in an archive level family with totals.", window: false },
    Capability { group: "level", name: "objects-group", legacy: "--level-objects --bigfile <DAT> --group <PREFIX>", summary: "Print every room's objects in an archive level family with a total.", window: false },
    Capability { group: "level", name: "param-census", legacy: "--param-census --bigfile <DAT>", summary: "Count every placed record's per-instance parameter list per command: uses, names and the most common argument lists.", window: false },
    Capability { group: "archive", name: "pe-read", legacy: "--pe-read --dll <FILE> --va <HEX> [--count <N>]", summary: "Print 8-byte words of a PE image at a virtual address (read-only; for pointer tables a decompiler shows as one symbol).", window: false },
    Capability { group: "level", name: "flag-census", legacy: "--flag-census --bigfile <DAT> [--name <NAME>]", summary: "Count every placed record's flags word: distinct values, per-name constancy and the name x bit cross-tab; --name appends one line per matching record; no bit is interpreted.", window: false },
    Capability { group: "level", name: "render-group", legacy: "--level-render --bigfile <DAT> --group <PREFIX> [--textures <BIG>]", summary: "Show a merged archive level family as one solid.", window: true },
    Capability { group: "level", name: "links-entry", legacy: "--level-links --bigfile <DAT> --entry <INDEX>", summary: "Print one archive entry's decoded link table.", window: false },
    Capability { group: "level", name: "links-group", legacy: "--level-links --bigfile <DAT> --group <PREFIX>", summary: "Print every archive level family member's link table.", window: false },
    Capability { group: "level", name: "reach", legacy: "--level-reach --bigfile <DAT> [--start <UNIT>]", summary: "BFS the archived level graph, then group reachable, island and inbound-but-unreachable units.", window: false },
        Capability { group: "level", name: "edit", legacy: "--level-edit --bigfile <DAT> [--textures <BIG>] [--experience <NAME>] [--unit <NAME>]", summary: "Open the level editor window on an experience (plus by default): browse the released, cut and demo levels, move, turn and remove objects, start new levels, save and play.", window: true },
        Capability { group: "level", name: "check", legacy: "--level-check --bigfile <DAT> [--set <cut|demo|archive>] [--experience <NAME>]", summary: "List what keeps each unit of a set from being playable: broken or one-way links, no start, no floor under the start, missing models, bad pages.", window: false },
        Capability { group: "level", name: "cine-census", legacy: "--cine-census <AREA_DIR>", summary: "Read-only census of cinematic headers in AREA/<FAMILY>/BIN/*.PCM: checks base, magic and unit name; counts only.", window: false },
        Capability { group: "level", name: "event-census", legacy: "--event-census <AREA_DIR>", summary: "Read-only census of the area event-script containers: signal array at +0xDC, signals, streams and bytecode offsets; counts only.", window: false },
        Capability { group: "level", name: "event-decode", legacy: "--event-decode <FILE.PCM>", summary: "Read-only decode of one unit's event-script bytecode words into stack-kinded steps; no playback.", window: false },
    Capability { group: "level", name: "event-run", legacy: "--event-run <FILE.PCM>", summary: "Read-only dry-run evaluation of armed event-script action records: actions and virtual ticks; no playback.", window: false },
    Capability { group: "game", name: "play", legacy: "--play --bigfile <DAT> [--textures <BIG>] [--unit <NAME>] [--experience <NAME>] [--group <PREFIX>] [--ticks <N>] [--camera <MODE>] [--cam-path <N>] [--cinematic] [--cutscene <TOKEN>] [--scene <N>] [--lang <CODE>] [--time <HH:MM>] [--mute] [--sra <FILE>] [--sra-dir <DIR>] [--labels-store <FILE>] [--clip-inspect <N>] [--anim-fps <N>] [--anim-once] [--headless --input-script <SPEC> [--player-pos <X,Y,Z>]] [--headless --route <FILE>] [--abilities <HEX>] [--cam-distance <N>] [--cam-height <N>] [--headless --cull-report] [--warp-to <UNIT>] [--headless --warp-at <TICK>:<UNIT> ...] [--warp-cycle <U1,U2,...>]", summary: "Run the engine on an archive: a deterministic headless acceptance line with --headless, or a textured window; --group loads a whole level family (all `PREFIX`+digits rooms) instead of one --unit, and --sra animates the player mesh from a constant time-unit clock whose clips honor their divisors, and --anim-fps sets frames per second for a divisor-100 clip; --input-script prints the measured movement line; --route finds the way of a plan by trying moves and prints it as such a script; --cam-distance/--cam-height shape the player boom; --abilities gives him those ability bits from the start; --cull-report adds the read-only per-object visibility line; --sra-dir resolves per-actor files and --clip-inspect <N> plays clip N on every actor for visual labelling; --warp-to/--warp-at swap units at a deterministic tick, and the windowed --warp-cycle walks a room list on the G key, through one shared world-swap seam; --cam-path <N> follows the N-th placed campath object's authored spline (headless prints a campath line), and --cinematic chains every placed campath object in placed order as one continuous move (headless prints a cinematic line); --cutscene <TOKEN> plays one scene's shipped voice timeline (optional --lang, default EN) over that same chain, with --mute keeping it silent; --time sets the time of day it begins at; --scene <N> begins with one of the level's own scenes.", window: true },
    Capability { group: "game", name: "facing", legacy: "--facing --bigfile <DAT> --entry <INDEX> --direction <DX>:<DY>", summary: "Print the yaw produced for a movement direction and the first skinned vertices.", window: false },
    Capability { group: "game", name: "animate", legacy: "--animate --sra <FILE> --bigfile <DAT> --entry <INDEX> [--frame <N>] [--time <T>] [--anim-fps <N>] [--anim-once] [--list-clips] [--dump-unmapped <FILE>]", summary: "Decode one .SRA frame and print the first slot angles and skinned vertices; --frame overrides the divisor-aware playback clock, and --anim-fps sets frames per second for a divisor-100 clip; --list-clips prints the extended enumeration and --dump-unmapped writes the appended and rejected tables.", window: false },
    Capability { group: "game", name: "clip-metrics", legacy: "--clip-metrics --sra <FILE.SRA> [--slots <N>] [--bigfile <DAT> --entry <INDEX>] [--top <N>] [--validate]", summary: "Decode every clip offline and print root-arc, angular, periodicity and region metrics plus a heuristic idle/walk/jump_up/fall/land shortlist; --bigfile/--entry derive leg/hip/upper from the archived skeleton, --sra-dir scans a directory and --validate scores the RAZIEL/SLUAGH known labels.", window: false },
    Capability { group: "game", name: "match-unmapped", legacy: "--match-unmapped <FILE> --sra-dir <DIR> [--slots <N>] [--out <FILE>]", summary: "Search every .SRA in a directory for the runtime probe fingerprints in a file and report which file and record contains each; absent is a documented result.", window: false },
];

/// The capability table.
pub fn catalog() -> &'static [Capability] {
    &CAPABILITIES
}

/// Whether `group` is one of [`GROUPS`].
pub fn is_known_group(group: &str) -> bool {
    GROUPS.contains(&group)
}

/// Render grouped help. `None` renders every group; an unknown group renders
/// only an error line so callers can tell it apart and exit non-zero.
pub fn render_help(group: Option<&str>) -> String {
    if let Some(group) = group {
        if !is_known_group(group) {
            return format!(
                "error: unknown group '{group}'\nknown groups: {}",
                GROUPS.join(", ")
            );
        }
    }
    let mut text = String::from("soul-reaver-remaster-rs capabilities\n\n");
    text.push_str("usage: soul-reaver-remaster-rs --help [group]\n\n");
    for name in GROUPS {
        if group.is_some_and(|wanted| wanted != name) {
            continue;
        }
        text.push_str(&format!("[{name}]\n"));
        for cap in catalog().iter().filter(|cap| cap.group == name) {
            let window = if cap.window { " (opens a window)" } else { "" };
            text.push_str(&format!(
                "  {} {} -> {} - {}{}\n",
                cap.group, cap.name, cap.legacy, cap.summary, window
            ));
        }
        text.push('\n');
    }
    text.push_str("Every legacy flag form is still accepted unchanged.\n");
    text
}

#[cfg(test)]
mod tests {
    use super::{catalog, is_known_group, render_help, GROUPS};

    const EXPECTED: [(&str, &str); 52] = [
        ("texture", "list"),
        ("texture", "show"),
        ("texture", "file"),
        ("texture", "gallery"),
        ("archive", "list"),
        ("archive", "show"),
        ("archive", "pe-read"),
        ("mesh", "show"),
        ("mesh", "textured"),
        ("mesh", "gallery"),
        ("mesh", "object-info"),
        ("mesh", "object-mesh"),
        ("mesh", "object-info-actors"),
        ("mesh", "actor-census"),
        ("mesh", "actor-bestiary"),
        ("mesh", "bone-hierarchy"),
        ("mesh", "srl-info"),
        ("audio", "list"),
        ("audio", "wave"),
        ("audio", "music"),
        ("audio", "bank"),
        ("audio", "voice-table"),
        ("level", "info"),
        ("level", "records"),
        ("level", "structure"),
        ("level", "links"),
        ("level", "geometry"),
        ("level", "objects"),
        ("level", "render"),
        ("level", "render-objects"),
        ("level", "geometry-entry"),
        ("level", "objects-entry"),
        ("level", "render-entry"),
        ("level", "geometry-group"),
        ("level", "objects-group"),
        ("level", "flag-census"),
        ("level", "param-census"),
        ("level", "render-group"),
        ("level", "links-entry"),
        ("level", "links-group"),
        ("level", "reach"),
        ("level", "edit"),
        ("level", "check"),
        ("level", "cine-census"),
        ("level", "event-census"),
        ("level", "event-decode"),
        ("level", "event-run"),
        ("game", "play"),
        ("game", "facing"),
        ("game", "animate"),
        ("game", "clip-metrics"),
        ("game", "match-unmapped"),
    ];

    #[test]
    fn every_existing_mode_appears_exactly_once() {
        let caps = catalog();
        assert_eq!(caps.len(), EXPECTED.len(), "catalog size changed");
        for cap in caps {
            assert!(
                GROUPS.contains(&cap.group),
                "ungrouped capability: {}/{}",
                cap.group,
                cap.name
            );
        }
        for expected in EXPECTED {
            let count = caps
                .iter()
                .filter(|cap| (cap.group, cap.name) == expected)
                .count();
            assert_eq!(count, 1, "expected exactly one {expected:?}");
        }
    }

    #[test]
    fn help_without_group_lists_every_group_and_mode() {
        let text = render_help(None);
        for group in GROUPS {
            assert!(text.contains(&format!("[{group}]")), "missing group {group}");
        }
        for cap in catalog() {
            assert!(
                text.contains(&format!("{} {} ->", cap.group, cap.name)),
                "missing capability {}/{}",
                cap.group,
                cap.name
            );
        }
    }

    #[test]
    fn group_help_contains_only_that_group() {
        let text = render_help(Some("level"));
        assert!(text.contains("[level]"));
        for cap in catalog() {
            let line = format!("{} {} ->", cap.group, cap.name);
            if cap.group == "level" {
                assert!(text.contains(&line), "missing {line}");
            } else {
                assert!(!text.contains(&line), "leaked {line}");
            }
        }
        for other in GROUPS.into_iter().filter(|group| *group != "level") {
            assert!(!text.contains(&format!("[{other}]")), "leaked group {other}");
        }
    }

    #[test]
    fn game_group_lists_its_commands() {
        let text = render_help(Some("game"));
        assert!(text.contains("[game]"));
        assert!(text.contains("game play -> --play"));
        assert!(text.contains("game facing -> --facing"));
        assert!(text.contains("game animate -> --animate"));
        for cap in catalog().iter().filter(|cap| cap.group != "game") {
            assert!(!text.contains(&format!("{} {} ->", cap.group, cap.name)));
        }
    }

    #[test]
    fn unknown_group_is_a_distinguishable_error() {
        let text = render_help(Some("bogus"));
        assert!(text.starts_with("error: unknown group 'bogus'"));
        assert!(text.contains("known groups: texture, archive, mesh, audio, level, game"));
        assert!(!is_known_group("bogus"));
        assert_ne!(text, render_help(Some("level")));
        assert_ne!(text, render_help(None));
    }
}
