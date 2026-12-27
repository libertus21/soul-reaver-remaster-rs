# Commands

Every command of the program besides [playing](play-mode.md) and the
[level editor](level-editor.md). `cargo run -- --help` lists them too.

Every row is backed by the exact command shown. Replace `<...>` with a path from
your own install; nothing is bundled.

| Capability | Command | What you get |
|---|---|---|
| Loose DDS textures (DXT1 + BC7) | `cargo run -- <FILE.DDS>` | Shows one texture. Legacy DXT1/DX10 files the `image` crate decodes; BC7 (`dxgiFormat` 98) is CPU-decoded. Bad input fails loud. |
| DDS gallery | `cargo run -- <DIR>` | Browses sorted direct-child `*.DDS` one at a time (`←`/`→`, Esc). Undecodable entries are skipped loud. |
| `.BIG` container textures | `cargo run -- --textures <TEXTURES.BIG> --tlist` / `--tshow <SEL>` | Validates the 512-byte header and fixed 131072-byte slots; `--tshow` decodes one 256×256 A1R5G5B5 slot. Works on `TEXTURES.BIG`, `MOVIES.BIG`, `BONUS.BIG`, `E3.BIG`. |
| `.BIG` texture names | `cargo run -- --textures <TEXTURES.BIG> --tlist --map <TEX_HD.MAP>` / `--tshow <NAME> --map <TEX_HD.MAP>` | Decodes the engine alias matrix (1287/1287 `TEXTURES.BIG` slots named). `--tshow` accepts `<id>_<sub>`, `M\<id>_<sub>`, `B\<id>_<sub>`; shared names are refused. |
| `.SRM` meshes | `cargo run -- --mesh <FILE.SRM>` | Parses one loose mesh (positions + triangle indices) and draws a flat-shaded auto-rotating solid. Left-drag orbit, wheel zoom, right/middle-drag pan, `R` reset, `F` fly. |
| One-bone pose | `cargo run -- --mesh <FILE.SRM> --pose <BONE>:<DEG>` | Rotates exactly one decoded weighted bone slot (`0..=127`, `\|deg\| <= 360`) and shows the deformed mesh. A local cluster rotation, not a full pose. |
| Textured meshes + mesh gallery | `cargo run -- --mesh-textured <FILE.SRM> --tex-dir <DIR>` / `cargo run -- --mesh-all <OBJECT_DIR> --tex-dir <DIR>` | Loads UVs, material indices and the three DDS textures per material; renders lit. `--mesh-all` browses a directory (`←`/`→`, Esc). |
| `.SND`/`.SMP` audio → WAV | `cargo run -- --audio <FILE.SND> --alist` / `cargo run -- --audio <FILE.SND> --wave <N> --out <FILE.wav>` | Lists each wave's offset, bytes, frames, duration and loop span; decodes one wave as Sony 4-bit ADPCM to a canonical PCM16 mono WAV (44100 Hz chosen). The writer refuses paths inside a git work tree. |
| Sound bank (`.PMF`) → list / WAV | `cargo run -- --pmf <AREA/LAIR/BIN/LAIR10.PMF> [--sound <N> --out <FILE.wav>]` | Lists the sounds of a bank (number, wave, rate, volume, pan, length, loop), or writes one as mono 16-bit at its own rate, outside the repository. The engine also plays the 23 loose banks under `AREA\` that the archive lacks, after the archive's own (`docs/notes/sounds.md`). |
| Music track → WAV | `cargo run -- --music <MUSIC/ALMA/ALMA.SND> --out <FILE.wav> [--seconds <N>] [--set <VAR>=<VALUE>@<SECONDS>]` | Plays a track the way the game starts it: sequence 0, the conductor, in slot 0, which starts the others. It goes through the original's driver (tempo, loops, jumps, 128 variables, mutes) and a copy of the PlayStation sound chip (gaussian interpolation, ADSR), and writes stereo 44100 Hz. `--set 127=1@20` asks the piece to end at second 20, as the game does when the area changes. Prints notes, jumps and variable writes. Voices of zones with mode 4 go through the chip's "studio medium" reverb (`docs/notes/music.md`). |
| `BIGFILE.DAT` index | `cargo run -- --bigfile <BIGFILE.DAT> --list` / `--show <SEL>` | Prints `index hash offset length` per entry; `--show` reads one entry in memory and shows it if it is a DDS. |
| Archive-entry and group level access | `cargo run -- --level-geometry --bigfile <BIGFILE.DAT> --entry 115` / `cargo run -- --level-geometry --bigfile <BIGFILE.DAT> --group under` | Reads one entry slice in memory as a `.PCM` unit (entry 115 is `under1`, 1,468 V / 2,922 F), or resolves every matching entry in a group. `--level-objects`, `--level-links` and `--level-render` accept both forms. No extraction, no temp file. |
| Level structure | `cargo run -- --level-structure <PATH>` | Reports header sanity, relocation-directory integrity (`entries`/`valid`/`zero`/`out_of_range`), non-null header slots and the 36-byte table. |
| Level links | `cargo run -- --level-links <PATH>` | Prints the decoded link table (`target`, `index`, `target_id`, five raw prelude words). The corrected parser accepts mixed-case targets and gates the prologue on the observed prelude; dumps keep stored case and graph work folds it. |
| Level geometry | `cargo run -- --level-geometry <PATH>` | Prints vertex/face counts, both offsets, the position axis box and centre, and face-index validation. |
| Level objects | `cargo run -- --level-objects <PATH>` / `cargo run -- --level-objects --bigfile <BIGFILE.DAT> --entry <INDEX>` / `cargo run -- --level-objects --bigfile <BIGFILE.DAT> --group under` | Prints each placed object's name, world position, type, flags and rotation (`rot=x,y,z`, 4096 per turn, `docs/notes/object-rotation-field.md`), plus its per-instance parameter list when it has one (`params=command:args ...`; monster behaviour, sense radius, zones and soul drop, `docs/notes/monster-params.md`). |
| Parameter census | `cargo run -- --param-census --bigfile <BIGFILE.DAT>` | Counts every placed record's per-instance parameter list per command: uses, names and the most common argument lists (6142 records, 729 lists, 22 commands). |
| Module pointer reader | `cargo run -- --pe-read --dll <sr1.dll> --va <HEX> [--count <N>]` | Prints 8-byte words of the game module at a virtual address through its section table, read-only. For pointer tables a decompiler shows as one symbol. Addresses are never committed. |
| Archived object model info | `cargo run -- --object-info --bigfile <BIGFILE.DAT> --entry 66` | Reads one object container in memory and prints vertex/polygon/material counts, both array-boundary identities and the out-of-range index count. Entry 66 is `raziel` (299 V / 640 P). No extraction. |
| Archived object model render | `cargo run -- --object-mesh --bigfile <BIGFILE.DAT> --entry 66` / `cargo run -- --object-mesh --bigfile <BIGFILE.DAT> --entry 66 --textures <TEXTURES.BIG>` / `cargo run -- --object-mesh --bigfile <BIGFILE.DAT> --entry 66 --pose <FILE> --hierarchy [--bounds]` | Parses the same container, applies the 24-byte bone rest pose and draws its triangles through the flat-shaded viewer. `--textures` draws each face with its `TextureFT3` page. `--pose` skins the bone ranges; `--hierarchy` first composes the descriptor parent tree so a root rotation carries its children; `--bounds` prints the box without opening a window. Louder refusals happen before any window opens. |
| Bone hierarchy | `cargo run -- --bone-hierarchy --bigfile <BIGFILE.DAT> [--entry <INDEX>]` | Reads the descriptor `+18` signed parent index, validates exactly one `-1` root, in-range parents and acyclicity, then prints one entry's tree (`raziel`: 1 root, depth 9, topological) or the corpus census (199/394 = 50.5% valid; the 195 failures are 194 one-bone self-parent props and one two-root model). |
| Actor behaviour census | `cargo run -- --actor-census --bigfile <BIGFILE.DAT> [--objects-dir <DIR>]` / `cargo run -- --object-info --bigfile <BIGFILE.DAT> --entry 129 --actors` | Reads the object-header `+0x1C` actor block, prints each actor's 0x20-byte entry count, entry ids (hex) and the eight 8x3 state trios, plus one `variant` line per monster variant record (scale, sense radius, close range, turn rate, distances, behaviours, spectral byte; `docs/notes/monster-params.md` §6), then a corpus summary. Partial actors report `variant`/`none` and never contribute to the totals. Real corpus: 21 actors / 75 entries / 37 distinct ids (19 archive + `morboss`/`priests` loose). |
| `.SRL` clip summary | `cargo run -- --srl-info <FILE.SRL>` | Parses the 20-byte `.SRL` header and prints track count, frame count, fps and derived duration, asserting `len = 20 + tracks*frames*48`. The cells are per-frame 48-byte 3x4 transforms; the track-to-bone binding stays UNKNOWN (`docs/notes/srl-animation.md`). |
| Cinematic header census | `cargo run -- --cine-census <AREA_DIR>` | Read-only walk of `AREA/<FAMILY>/BIN/*.PCM`: checks the aligned data base, the `+0xF0` magic `0x3C20413B` and the `+0x98` name pointer against the file stem; prints counts only (89/89 on the owned install, `docs/notes/cinematic-header.md`). Camera and character animation remain stand-in. |
| Event script census | `cargo run -- --event-census <AREA_DIR>` | Read-only walk of `AREA/<FAMILY>/BIN/*.PCM`: reads the `+0xDC` signal array, per-signal condition/action record tables and 8-byte records (bytecode length and offsets only, no bytecode interpretation); counts units, signals, slots and records (`docs/notes/event-script.md`). Playback remains stand-in. |
| Event bytecode decode | `cargo run -- --event-decode <FILE.PCM>` | Read-only clean-room decode of one unit's event-script bytecode words with a stack-kind simulation; prints signal/slot headers and one indented step per instruction, or per-record errors (`docs/notes/event-decode.md`). Playback unchanged. |
| Event script dry run | `cargo run -- --event-run <FILE.PCM>` | Read-only clean-room dry-run evaluation of armed event-script action records: prints timer/camera/animate/voice actions at virtual ticks (`docs/notes/event-vm.md`). Playback unchanged. |
| One scene of a level | `cargo run --release -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG> --unit chrono1 --scene 6` | Opens the level and begins with its scene 6. With a number it does not have, it lists the ones there are (`docs/notes/live-scenes.md`). |
| Cutscene script camera | `cargo run -- --play --headless --bigfile <BIGFILE.DAT> --unit movie1 --cutscene ORC --ticks <N>` | Runs the unit's armed mode-5 camera script: prints the engine line, cutscene lines and the `script-camera mode=5 ...` eye/target line (`docs/notes/cutscene-script-camera.md`). |
| Voice name table | `cargo run -- --voice-table <SR1_DLL> [--id <N>]` | Read-only runtime scan of the executable's longest pointer-to-name run; prints `entries`/`unique` counts, or one id's OGG stem (`docs/notes/voice-table.md`). |
| Level check | `cargo run -- --level-check --bigfile <BIGFILE.DAT> [--set <cut\|demo\|archive>] [--experience <NAME>]` | Lists what keeps the cut levels from being playable: dead, one-way and missing links, no start, no floor under the start, missing models. 66 of the 89 cut units have no fault. It is the first tool of the level editor (`docs/level-editor.md`). |
| **Level editor** | `cargo run --release -- --level-edit --bigfile <BIGFILE.DAT>` | Opens the level editor on the **Plus** experience. See [level-editor.md](level-editor.md). |
| Experiences | `cargo run -- --play --experience original --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG> --unit undrct25` | Plays a level with this project's changes, which are text files under `experiences/` applied in memory. `original` puts the cut levels back, with eight missing or broken starts and three lost links repaired. The game files are only read (`docs/level-editor.md` §5). |
| `--level-render` (orbit + fly) | `cargo run -- --level-render <PATH>` / `cargo run -- --level-render --bigfile <BIGFILE.DAT> --entry <INDEX>` / `cargo run -- --level-render --bigfile <BIGFILE.DAT> --group under [--objects] [--textures <TEXTURES.BIG>]` | Renders room geometry, flat or textured from `TEXTURES.BIG`. Orbit, wheel zoom, pan, `R` reset; `F` enters a first-person fly camera. `--objects` adds each placed object's real archived model at its world position; `--textures` textures both rooms and models. |
| Level reachability | `cargo run -- --level-reach --bigfile <BIGFILE.DAT> [--start <UNIT>] [--names]` | BFS from `under1` over the decoded link graph, then groups reachable, in-degree islands and inbound-but-unreachable units. `--names` lists each island unit. Corrected reader: 372 discovered / 334 reachable / 38 unreachable / 1 island (`push1`). |
| Engine play mode | `cargo run -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG>` / `cargo run -- --play --headless --bigfile <BIGFILE.DAT> --ticks <N>` | Plays, in a window or without one. See [play-mode.md](play-mode.md). |
| Unified CLI | `cargo run -- --help` / `cargo run -- menu` / `cargo run -- texture list <BIG>` | `--help` lists the 52 capabilities in six groups (`texture` 4, `archive` 3, `mesh` 10, `audio` 5, `level` 25, `game` 5); grouped commands rewrite to the exact legacy argv; `menu` is a numbered terminal picker (`q` quits). |

`<PATH>` accepts a `.PCM` file or a room directory. The level arms also accept
`--bigfile <DAT> --entry <INDEX>` or `--bigfile <DAT> --group <PREFIX>`.

## Opening level quick-start

The new-game opening unit is `under1`, reached through the archive (entry 115),
not the loose `UNDRCT1.PCM`. Render the whole tutorial family with these commands:

```text
cargo run -- --level-objects --bigfile <BIGFILE.DAT> --group under
cargo run -- --level-render  --bigfile <BIGFILE.DAT> --group under
cargo run -- --level-render  --bigfile <BIGFILE.DAT> --group under --objects
cargo run -- --level-render  --bigfile <BIGFILE.DAT> --group under --textures <TEXTURES.BIG>
cargo run -- --level-render  --bigfile <BIGFILE.DAT> --group under --objects --textures <TEXTURES.BIG>
```

The first prints the four rooms' object counts and placements. The next opens
one window with the merged `under` geometry, flat or textured from
`TEXTURES.BIG`. Adding `--objects` places each object's real archived model at
its world position, also flat or textured; only `campath`, `marker` and `splob`
keep a flat cube marker because they have no mesh.

Fly camera keys: `F` toggles orbit/fly; `W`/`A`/`S`/`D` move relative to the
view; the mouse looks around; `Space`/`E` rise; `C`/`Q` sink; `Shift` flies
faster; `R` resets the camera; `Esc` exits.

The legacy **level** viewers (`--level-render`, flat and textured) render on the
confirmed **Z-up** world. The legacy **object-model** viewers (`--object-mesh`,
`--mesh`, `--mesh-textured`, `--mesh-all`) are also **Z-up**: the object-model
local vertical is confirmed to be `+Z`, the same as the world
(`docs/notes/object-up-axis.md`); see `docs/notes/legacy-viewers-up-axis.md`.
