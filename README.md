# soul-reaver-remaster-rs

Unofficial fan-project Rust rewrite of Legacy of Kain: Soul Reaver 1&2
Remastered (2024, Aspyr). Not affiliated with or endorsed by Aspyr or
Crystal Dynamics. Written with AI coding-agent assistance.

The engine reads data from the player's OWN installed copy of the game
at runtime. This repo contains only our code — never game assets,
extracted files, decompiled code, or database files.

## State of the game

Soul Reaver 1 only. *Like the original* means that the rule was read from the
game and its numbers are the same. Where something differs, the note says how.

| Part | State | Detail |
|---|---|---|
| Levels, textures, models, objects | **done** | all 373 levels of the archive, the cut ones and the 1998 demo; glass, water, light and textures with holes are see-through as in the original ([notes](docs/notes/transparent-faces.md)) |
| Going from level to level | **done** | the levels around Raziel are loaded, alive and visible. Doorways join 369 of the 373 from `under1` ([notes](docs/notes/unit-doorways.md)) |
| Raziel: walk, sneak, jump, high jump, crouch, glide, fall, hang from ledges | **like the original** | [notes](docs/notes/player-physics.md); rising air carries him up in a glide; a jump or fall by a ledge, the edge of a block or the sill of a doorway hangs from it, and he pulls himself up or lets go ([notes](docs/notes/ledges.md)) |
| Camera behind Raziel, steering | **like the original** | `W` goes away from the camera, the mouse or the right stick of a pad turns it; how it keeps off walls is ours ([notes](docs/notes/follow-camera.md)) |
| Raziel against walls, steps and slopes | **works** | his real size, as one simple shape; he slides along walls and round corners, and down what is steeper than 45 degrees with the original's speed and gestures, and passes under what leans over him ([notes](docs/notes/engine-collision.md)). He pushes against a wall that he walks into, and with Melchiah's ability goes through bars in the spectral realm, with their green light on him, as on Melchiah ([notes](docs/notes/bars.md)) |
| Animations | **like the original** for what each one already does | Raziel starts and stops his walk and turns on the spot with the game's clips ([notes](docs/notes/raziel-animation.md)); [how they were deciphered](docs/how-it-was-deciphered.md) |
| Material and spectral realm, deformation, colours and fog | **like the original** | [how they were deciphered](docs/how-it-was-deciphered.md) |
| Light on rooms and objects | **like the original** in its data | rooms are as bright as their vertex colours say, with no light added ([notes](docs/notes/engine-render.md)); each object takes its group of the level's three lights in each realm, and Raziel and the monsters the colour of the floor under them; the scripts change both. The models' own normals are not used ([notes](docs/notes/object-lighting.md)). Torchlight flickers, water and glyph rooms glow and ripple, and beams of light come and go, frame by frame, with a table for each realm ([notes](docs/notes/vmo-table.md)). The days go by, and 47 levels have their own light, sky and fog at night, dawn, day and dusk ([notes](docs/notes/daytime.md)); at night the sun does not burn the vampires |
| Health, damage, dying | **like the original**, without coming back to life; souls and the health objects give what they should | [notes](docs/notes/player-health.md) |
| Fighting with claws | **like the original** | combos standing and running, without the special moves that end a fight ([notes](docs/notes/player-combat.md)) |
| Monsters: see, hear, chase, attack, dodge, be stunned, die | **mostly** | Melchiah can be fought and beaten in `skinnr9` ([notes](docs/notes/melchiah.md)), and Kain at the Pillars, who leaves the Soul Reaver ([notes](docs/notes/kain.md)), and Zephon in `cathy55`, whose eggs burn him and who leaves the climb ([notes](docs/notes/zephon.md)), and Rahab in `aluka6`, whom the light of eight broken windows burns and who leaves the swimming ([notes](docs/notes/rahab.md)). Dumah can be freed and fought in `nightb3`, follows Raziel through the eight doorways to `nighta4`, and dies in its furnace, which leaves the constricting ([notes](docs/notes/dumah.md)); those that chase find a way around what is between ([notes](docs/notes/path-planner.md)). Humans leave Raziel alone until he strikes them or kills one, which turns them all against him ([notes](docs/notes/monster-perception.md)). Hunters and worshippers hold their weapons and let them fall when they die, and the hunters with flames throw them at Raziel. From far, the other hunters shoot arrows, morlocks and alukas throw bolts, and worshippers their knives ([notes](docs/notes/monster-combat.md)); projectiles and grabs are missing ([notes](docs/notes/monster-combat.md)) |
| Doors, gates and switches | **partial** | doors, gates, hatches, cranks, valves and levers work as in the original, with Raziel's gesture, the scripts' conditions and their camera ([notes](docs/notes/physical-objects.md)). Lifts, bridges and sliding doors move when the scripts say so, and carry him ([notes](docs/notes/object-paths.md)). He pushes, pulls and rolls blocks ([notes](docs/notes/push-blocks.md)); blocks that lock in a place do not work yet |
| Level editor, Original and Plus experiences | **works** | [Level editor](#level-editor) |
| Event scripts and puzzles | **partial** | the scripts of every level run inside the simulation and react to places, buttons, signals, the realm and their own variables; they also push blocks and say how steep a floor Raziel stands on ([notes](docs/notes/event-runtime.md)). They hide, show, open and move parts of the level, with whoever stands on them and the water: gates, lifts and pistons ([notes](docs/notes/terrain-groups.md)). They know what Raziel stands on, does and has eaten: the platforms of the warp gates start their scenes, and the soul that teaches him to eat opens the way in `train2`. The scripts of the rooms next to Raziel's see him too, and can take him and the camera for their scenes. They read and change what is in the rooms next to theirs, also before those are loaded ([notes](docs/notes/event-runtime.md)). They can say "this or that", ask whether a monster is dead or dying, and whether he holds a block. They see whether blocks are on their marks, and with the ability from `nighta4` two laps at a run around a dial turn it and around a monster stun it ([notes](docs/notes/constrict.md)). They hear Raziel strike a bell, and break doors, windows and valves into pieces ([notes](docs/notes/struck-things.md)). With the ability from `boss2` he throws a force bolt that hurts, pushes blocks and sets off what waits for it ([notes](docs/notes/force.md)). With the Soul Reaver he opens the doors that ask for it, and it takes fire in the forge of `aluka47`; with it burning he lights the brazier of `fire4` and wins the fire glyph, and with the mallet of `soundg3` he strikes the bell that gives the glyph of sound ([notes](docs/notes/glyphs.md)). In `sunrm1` he comes back to the material realm while the turning beam is on the mirror, and wins the glyph of sunlight ([notes](docs/notes/vmo-table.md)). Scripts also flood and drain rooms. They make it snow and rain, and set how far the fog is ([notes](docs/notes/weather.md)). While he is in the spectral realm the doors, lifts and bridges of the material one stand still, which is how he gets through a door that shuts too soon ([notes](docs/notes/object-paths.md)); the obelisks of `out15` and the mechanisms of `cathy7` and `pillars1` answer, and he reaches a door that stands in the next room ([notes](docs/notes/soul-reaver.md)). Some walls stop only blocks, monsters or the camera, as in the original. Each of the training rooms `train1` to `train9` can be passed, with the jumps, the glide, the fights and the first block to push ([first rooms](docs/notes/new-game-path.md)). The advice of the tutorial is written on the screen with the keys you chose, in the language of `--lang` ([notes](docs/notes/advice.md)), also when a door, a block, a weapon, a monster, a portal or a warp gate is near him; many puzzles are still missing |
| Pushing blocks, climbing walls, swimming | **partial** | Raziel takes hold of a block and pushes, pulls or moves it across one square with his own clips. Walls and other blocks stop it, and a push where the floor ends sends it over the edge to the floor below, however deep ([notes](docs/notes/push-blocks.md)). The wheel of `gasrm1` and the pipe of `htorm1` can be solved with them, and start the beam of the glyph of sunlight ([notes](docs/notes/gas-and-steam-rooms.md)). What is solid stops and holds him where its clip has it: the bellow of `htorm1` lifts him to the way back. The walls and doors of the next unit stop him too, and he opens a door from both sides ([notes](docs/notes/unit-doorways.md)). He can also push one through a doorway into the next unit. A blow rolls a block a square over, and the scripts see how it is turned. Each unit's water is read; deep water in the material realm forces the shift to spectral, as it does before Raziel can swim ([notes](docs/notes/water.md)). With the ability (given by the script of `cathy55`, or by the Lost Levels and the demo; [abilities](docs/notes/abilities.md)), a jump against a climbable wall takes hold of it; he climbs up, down and to the sides with the game's clips and lets go with the jump button ([notes](docs/notes/wall-climbing.md)). With the swim ability (from `aluka6`) he swims: the water damps his fall, he floats, kicks and strokes along his body with the jump button, the stick turns and tilts him, and at the surface he treads and swims along it until he can stand. The game's clips and speeds are used. The water shows light where somebody goes through it, with drops and a splash as they jump in, and he leaves bubbles that end in a ring on the surface ([notes](docs/notes/water.md)). Forward with the button held dives from the surface; under water, crouch coils him and jump darts him out of the coil, leaping out of the water if he reaches it. In the water the camera comes nearer, follows him up and down, and tilts with his body as the original's does ([notes](docs/notes/swimming.md)). |
| Finishing vampires, eating souls, the Soul Reaver, glyphs | **partial** | a dead human's soul rises, floats, fades into the spectral realm, and flies to Raziel while he holds `E`, with green lights that wind in to him; it gives him a fifth of a bar. Monsters, souls and portals are only seen in their realm, and come and go bit by bit when it changes ([notes](docs/notes/particles.md)). A beaten sluagh runs away until he sucks it in the same way. The action button (left click) by a stunned monster lifts it over his head, where it struggles in his hand until it breaks free, and the action button again throws it from there; a vampire in water writhes, dies in its steam and gives its soul; the sun kills the young vampires he throws into it and the fires of the levels burn those that come near, in flames from head to foot until the body is black; a throw is aimed at a spike in reach, which impales it, or else at a fire, a ray of sun or falling water. The Soul Reaver is on his right arm while his hands are empty: in the material realm only at full health, which it keeps, and always in the spectral one, in another colour ([notes](docs/notes/soul-reaver.md)). He fights with it, with its own blows, damage and trail, and the aim button (`Q`) finishes a weak vampire or a human, with sparks and bolts along the blade, and the body breaks into pieces. With the ability of the force bolt it throws bolts of its own, in both realms and in the colour of its kind He takes the glyphs that the puzzles leave, with their scenes, and their energy ([notes](docs/notes/player-health.md)). `Tab` opens the ring of the glyphs, where he chooses a power: each has its gesture, its cost, its wave, what it does to monsters and the light that water and sunlight leave on them ([notes](docs/notes/glyphs.md)) ([notes](docs/notes/souls.md), [grab](docs/notes/vampire-grab.md), [deaths](docs/notes/vampire-deaths.md)) |
| Weapons | **partial** | the action button by a staff, spear, torch or urn on the floor picks it up, with an orange light in his hand, and he carries it; with empty hands, the action button also pulls the staffs, pipes and stakes out of the walls; urns and boulders break into pieces when he throws them; a burning torch he leaves goes on lighting the rooms around it, also from the next level; crouching puts it down. The action button with it in hand attacks with its own combo, reach and damage. By a stunned vampire, or one that has not noticed him, the action button runs it through and leaves the staff in the body; pulling it out wakes the vampire, and the corpses of the levels too. Hold `Q` to aim and let go to throw, and hold the right button of the mouse too to aim by hand, up, down and to the sides ([notes](docs/notes/look.md)): a staff stays in a wall, or in a stunned or unaware monster, and any other throw hurts. A burning torch sets fire to a vampire and goes out; the action button at some fires lights it again, and water puts it out. Fires, torches and souls burn with the original's flames, and animations and scripts throw their sparks, fire, smoke, streaks, glows, rings, bolts and flashes, his blows leave their trail of light, and blows draw blood, of a colour that depends on the victim, and leave red marks on its skin that go as it heals; a weapon that goes through a vampire makes its blood burst out and then run; fire turns it black; the glow of a sluagh or a wraith shows its health, and without health it turns half transparent ([notes](docs/notes/weapons.md), [particles](docs/notes/particles.md)). A torch he takes or lights throws its flickering light on the room, on him and on the monsters ([notes](docs/notes/torch-light.md)) |
| Travelling by warp gate | **partial** | The action button in the middle of a gate looks through it, left and right choose one of the 14 rooms, forward walks there when both gates are on ([notes](docs/notes/warp-level-selection.md)). The surface that fades while the room changes is missing |
| Coming back after dying, saving | **partial** | a saved game keeps what Raziel is and how he left each level: its events, its dead, its doors, lifts, blocks and monsters ([notes](docs/notes/saved-games.md)). The pause saves in 32 slots, and the main menu loads them: he wakes up in the Elder God's room, as in the original. `--load-save` and `--write-save` do it with a file. When he dies the picture turns and burns out to white, and he wakes there too, with all he has ([notes](docs/notes/player-health.md)) |
| Bosses and scenes | **stand-in** | Kain in `chrono1` uses the rules of common monsters. The 156 scenes of the levels run live, with a window and headless: their own scripts start them, take Raziel, walk and turn him, turn his head toward what he looks at, play his clips, move the camera, fade and shake the picture, speak, and then give him back ([notes](docs/notes/live-scenes.md)). The other characters act too: Kain, the bosses and the enemies take their places, walk where the scene sends them, turn, play their clips, appear and disappear. `--scene <N>` opens a level at one of its scenes. The window writes subtitles; `--lang ES` chooses the language of voices and text (`EN`, `ES`, `FR`, `DE`, `IT`, `PT`, `RU`, `JA`, `CN`), and `--no-subtitles` hides them. `--cutscene <TOKEN>` still plays one scene by name, with subtitles ([camera](docs/notes/cutscene-script-camera.md), [voices](docs/notes/cutscene-script-voice.md), [clips](docs/notes/cutscene-script-animation.md)) |
| Sound, music, effects, health on screen, menus | **partial** | the voices of the scenes and the sound effects play in the window: steps and blows of every clip, objects and places of each level, and what the scripts ask for, with distance and side, the weapons when they fall, are thrown or hit something, the crackle of a burning torch, the hum of the powers of the glyphs, of the bolts that he gathers and of a slide down a slope, and the sounds the code plays when a blow lands and when Raziel shifts realm or is thrown to the spectral one ([notes](docs/notes/sounds.md)). `--mute` turns them off. The music plays too: the window plays each level's track as the original does, through its sequence driver and a copy of the PlayStation sound chip with its reverb, bridges one track into the next and fades to the other realm's version on a shift ([notes](docs/notes/music.md)). The level's flags and the scripts' modifiers set the music's variables. Missing: the other sounds of the code (gliding, souls, monster voices when stunned or burning), the sound effects' reverb, the music variables that two of Raziel's mode bits set, saved games. Raziel's health (a spiral, round in the material realm and with corners in the spectral one, [notes](docs/notes/player-health.md)), the compass ([notes](docs/notes/compass.md)) the mark over what he can use ([notes](docs/notes/advice.md)) and the letters of the advice and the subtitles are the original's. The title, the main menu, the pause (`Esc`) and the options (volumes, language, subtitles, hints, day and night, camera) are the original's, with its pictures, letters, fades and the faces that open their eyes ([notes](docs/notes/menus.md)). `--music` renders one track to a WAV |

So you can walk through the world, shift between realms and fight. You cannot
finish it yet.

To play from the title screen, where `Enter` goes on and the arrows choose:

```text
cargo run --release -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG>
```

With `--unit under1 --camera player` it goes straight to where a new game starts.

`WASD` moves and the mouse turns the camera. An Xbox pad works too: how far its stick is
pushed makes him walk slowly, walk or run, it vibrates as in the original
([notes](docs/notes/pad.md)), and the options change its buttons.
`Space` jumps (again in the air, and held, it glides), `Ctrl`
crouches, `Shift` held sneaks, a left click uses or attacks, `E` held sucks souls in, `Q` held aims, the right button of the mouse held looks around from his shoulder, `Tab` opens the ring of the glyphs, where `A` and `D` turn it and a left click uses the power (it begins at the shift between realms), and `Esc` pauses. These are the original's keys;
the options change them.

## What works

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
| **Level editor** | `cargo run --release -- --level-edit --bigfile <BIGFILE.DAT>` | Opens the level editor on the **Plus** experience. See [Level editor](#level-editor). |
| Experiences | `cargo run -- --play --experience original --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG> --unit undrct25` | Plays a level with this project's changes, which are text files under `experiences/` applied in memory. `original` puts the cut levels back, with eight missing or broken starts and three lost links repaired. The game files are only read (`docs/level-editor.md` §5). |
| `--level-render` (orbit + fly) | `cargo run -- --level-render <PATH>` / `cargo run -- --level-render --bigfile <BIGFILE.DAT> --entry <INDEX>` / `cargo run -- --level-render --bigfile <BIGFILE.DAT> --group under [--objects] [--textures <TEXTURES.BIG>]` | Renders room geometry, flat or textured from `TEXTURES.BIG`. Orbit, wheel zoom, pan, `R` reset; `F` enters a first-person fly camera. `--objects` adds each placed object's real archived model at its world position; `--textures` textures both rooms and models. |
| Level reachability | `cargo run -- --level-reach --bigfile <BIGFILE.DAT> [--start <UNIT>] [--names]` | BFS from `under1` over the decoded link graph, then groups reachable, in-degree islands and inbound-but-unreachable units. `--names` lists each island unit. Corrected reader: 372 discovered / 334 reachable / 38 unreachable / 1 island (`push1`). |
| Engine play mode | `cargo run -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG>` / `cargo run -- --play --headless --bigfile <BIGFILE.DAT> --ticks <N>` | Without a level it opens at the title and the main menu (`docs/notes/menus.md`); with `--unit` it opens a deterministic engine window (orbit, fly or player camera; player mode is `WASD`, `Space` jumps, `Ctrl` crouches, `Ctrl`+`Space` high-jumps, the left button of the mouse uses what is near him (a warp gate too), takes a stunned monster (again: throws it) or attacks, `E` held sucks souls in, `Q` held aims the weapon in his hand and throws it when let go, `Tab` shifts between the material and spectral realms (back to material only at full spectral health and at a `portal`/`wportal`; material health drains and forces the shift; hits remove health and spectral health running out leads through the dying state to death, `docs/notes/player-health.md`), `F` cycles the camera, `Esc` pauses with the player camera and exits 0 with the others), or prints one headless acceptance line with the FNV-1a 64 state digest. Fixed 60 Hz clock, 48-slot tracker, name-keyed spawning, 18-stage frame loop, solid room walls, Z-up gravity with ground/landing, ceiling blocking, the original jump (gravity `-16`, take-off `154` after the crouch, running jump `83` forward, air control `40`, high jump `195` with crouch held, gliding; `docs/notes/player-physics.md`) and a Z-up third-person player camera. The authored placed-object seed pass runs in both windowed and headless modes. `--sra <FILE>` optionally animates the player mesh from the shipped packed-channel table (presentation only; each clip plays at a constant time-unit clock rate divided by its own divisor, default 30 fps for a divisor-100 clip, the original 3000 units/s, `--anim-fps <N>`, `--anim-once`). The state map follows Raziel's confirmed switches — idle `0`, walk `2`, jump-up `35`, fall `36`, and landing that hands over to the idle loop; the jump states play their own crouch, take-off, fall and glide clips (`docs/notes/raziel-animation.md` §4a) — with `--clip-idle/--clip-walk/--clip-jump-up/--clip-fall/--clip-land` overrides and the `--clip-jump` all-three shortcut. Placed monsters get their original creation settings and first AI state (`monsters` line after `--input-script`, `docs/notes/monster-params.md` §8), and notice Raziel by sight (cone and line of sight), hearing (not while he stands still or crouches) and proximity, then turn toward him (`docs/notes/monster-perception.md`; `aware=N` in the same line). Then they chase him at the speed of their own clips (`docs/notes/monster-combat.md`). They attack, dodge and circle him with their own clips, and their hits take his health. He attacks with his own combos, standing and on the run (`docs/notes/player-combat.md`), and the hand that touches a monster hurts it: it loses health, is thrown back, and without health a vampire is stunned and a human dies (`docs/notes/monster-combat.md` §8); the window plays the sound effects (`docs/notes/sounds.md`). Distance culling follows the player, so
offset zones draw their actors (`docs/notes/play-culling.md`). Current 60-tick
digests: `under1` `cc806bbc7fbad465`, `skinnr1` `4ad395fd0ad3d5e6`. |

| Unified CLI | `cargo run -- --help` / `cargo run -- menu` / `cargo run -- texture list <BIG>` | `--help` lists the 52 capabilities in six groups (`texture` 4, `archive` 3, `mesh` 10, `audio` 5, `level` 25, `game` 5); grouped commands rewrite to the exact legacy argv; `menu` is a numbered terminal picker (`q` quits). |

`<PATH>` accepts a `.PCM` file or a room directory. The level arms also accept
`--bigfile <DAT> --entry <INDEX>` or `--bigfile <DAT> --group <PREFIX>`.

## Level editor

```text
cargo run --release -- --level-edit --bigfile <BIGFILE.DAT>
```

This opens a window on the **Plus** experience: the released game and the cut
levels, to be changed and made longer. The game files are only read; what you
change is saved as text in `experiences/plus/<level>.level`.

| Option | Meaning |
|---|---|
| `--experience <NAME>` | another folder under `experiences/`, such as `original`, or a path (default `plus`) |
| `--unit <NAME>` | open this level at once |
| `--textures <TEXTURES.BIG>` | when it is not beside `BIGFILE.DAT` |

The level is in the middle. The left panel lists every level: new, released, cut
and 1998 demo. The right panel has the chosen object, the changes and all the
objects. The window's text is in Spanish.

| Control | Action |
|---|---|
| Click | choose an object |
| Double click on a level beside | open it |
| Drag an object | move it along the ground; with `Shift`, up and down |
| Drag the background | look around |
| `W` `A` `S` `D`, `Q` `E`, wheel | fly; `Shift` is faster |
| `F` | go to the chosen object |
| `R`, `Shift`+`R` | turn it by 45 degrees |
| `Ctrl`+`D`, `Del` | duplicate it, remove it |
| `Ctrl`+`Z`, `Ctrl`+`Y`, `Ctrl`+`S` | undo, redo, save |
| `F5` | save and play the level in the game |

**Connected levels:** the levels that the doors join to the open one are drawn
around it, where they lie in the game. Point at one to see its name and its door;
a double click opens it and the camera stays where it is. `Conectados`, in the
bar, switches them off and sets how many doors away they reach (2 at first, up to
5). Only the open level can be changed.

**Adding objects:** the `Añadir` tab lists every object of the released game, the
cut levels and the demo. Choose one and click on the ground; with `Shift` you
place several, `Esc` stops.

**Textures:** in the `Texturas` tab, click on a wall or the floor and choose what
it shows instead, only there (`Solo aquí`) or in the whole level
(`En todo el nivel`). Every texture of the released game, the cut levels and the
demo is there; write the name of a level, such as `lair`, to see only its own.

**Walls, corridors and rooms:** the `Geometría` tab copies parts of any level into
another.

1. Open the level that has the part and click on it. `Shift`+click adds more,
   `Ampliar` takes what is beside it, `Superficie` the whole wall or floor,
   `Todo lo unido` the whole room.
2. `Ctrl`+`C`.
3. Open your level. To join the part to a wall, choose that wall and press
   `Borrar` (`Del`): it opens a gap to walk through.
4. `Ctrl`+`V`, then click where it goes. `R` turns it by 90 degrees, and its
   nearest corner joins the room's.

A part that was added can be dragged, turned, duplicated and removed like an
object.

**Doors to other levels:** the `Puertas` tab lists the doors of the level and
makes new ones. A door has two sides, one in each level.

1. Click on the wall where the door goes. If the corridor ends open, click on its
   last piece of floor while looking out.
2. Write the level it leads to and press `Crear puerta`. The gap opens by itself.
3. Press `Poner el otro lado`. That level opens, looking the way the door needs.
4. Click on the wall, press `Poner aquí` and save.

A door marked `falta el otro lado` stays shut in the game until it has both.

**A new level:** right-click a level in the list and give it a name. It starts as
a copy; the original stays as it is. The levels of the demo can be opened to copy
from them, but not changed.

What it cannot do yet is in `docs/level-editor.md` §8.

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

## Play mode (engine skeleton)

`--play` runs the deterministic engine skeleton on one archive unit, or on a
whole multi-room level family with `--group <PREFIX>`. What it has and lacks is in
[State of the game](#state-of-the-game). Raziel walks from one level unit to the
next through its doorways, and the units around him stay loaded, alive and
visible (`docs/notes/unit-doorways.md`). From `under1`, where a new game starts,
the doorways join 369 of the 373 units of the archive. The close-out and the
post-milestone consolidation are in
`docs/changes/engine-skeleton/milestone-report.md`. Room collision runs on the
horizontal `X`/`Y` plane of the **Z-up** world, with gravity and the player
camera on `Z` (`docs/notes/up-axis.md`, `docs/notes/engine-collision.md`).

`--group` loads every archived unit named `PREFIX` + digits (ASCII
case-insensitive, numeric-suffix order), the same selection as
`--level-objects --group` and `--level-render --group`. All rooms' placed
records share one world, all room triangles share one collision mesh, and the
player binds the first `raziel` record in family order. `--unit` and `--group`
are mutually exclusive. See `docs/notes/play-group.md`, including the fixed
48-slot tracker limit that a very large family such as `cathy` exceeds.

The per-actor animation store is versioned at `data/clip-labels.json`; a
monster's idle and walk come from its own animation tables instead (see
`docs/notes/monster-animation.md`), so the store matters for the player and
the other states. Lookup
order is `--labels-store <FILE>`, then that repository copy, then the probe's
`~/.sr1_clip_labels.json`. A missing copy falls through; a malformed one fails
loudly with its path. See `docs/notes/clip-label-store.md`.

`--clip-inspect <N> --sra-dir <DIR>` opens a window where every resolved actor
plays clip `N` looped. `[`/`]` change the clip (clamped to the file), `Tab`
cycles the target `.SRA`, `1`..`5` assign the current clip to
idle/walk/jump_up/fall/land, `Z`/Backspace clears pending assignments and Enter
saves them as `visual` evidence to both the probe's home store and
`data/clip-labels.json`, with one reported line per written target and an
explicit `save failed` line per broken one. An empty Enter prints a skip line
and writes nothing. `capture > visual > motion`, and motion never overwrites
visual. It requires a window: `--headless` refuses it with a typed error.

`--clip-assign <SPEC> --sra-dir <DIR>` records the same visual assignment with
no window, so identifying a clip never depends on keyboard focus. `SPEC` is
`HUNTER.SRA:idle=2,walk=7`; the file name is mandatory (`:idle=2` is refused)
and the flag may be repeated for more files. It validates the file against the
resolved actor set and each clip against that file's decoded count, prints
`clip-assign file=HUNTER.SRA idle=2 walk=7`, then writes both stores and prints
the same `saved`/`failed`/version-control lines. A later normal run consumes the
stored labels; playback is never special-cased. It is incompatible with
`--clip-inspect`.

A monster that has not noticed Raziel walks with our own **synthetic** patrol,
not the original's: an eight-way heading, a walk/dwell cycle and a turn when a
wall blocks the step. `--no-npc-motion` turns it off. See
`docs/notes/synthetic-locomotion.md`.

Windowed mode needs `--textures` and a display:

```text
cargo run -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG>
cargo run -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG> --camera player
cargo run -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG> --unit lost:undrct17
cargo run -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG> --unit e3:tower1
```

The window draws the unit's room geometry and the player's live model. The
authored placed-object seed pass is shared by both modes and runs before the
window opens, so the window shows the same live world as the headless run.
Camera mode is set with `--camera`: `fly` is the default, `orbit` circles the
unit, and `player` is a third-person camera behind and above `raziel` that
follows it. `Esc` pauses with `player` and exits 0 with the others. A missing texture page fails loud before the window
opens.

In player camera, `W`/`A`/`S`/`D` drive `raziel` as the camera sees it: `W` is
away from it. The mouse turns the camera. Walls
from the loaded room triangles are solid: the movement is a deterministic
fixed-point swept circle that stops before a wall and slides along it. It is not
the original's four-step solver; see `docs/notes/engine-collision.md`.

Headless mode runs the fixed 60 Hz clock without a window and prints exactly one
line, then exits 0:

```text
engine unit=<name> rooms=<R> placed=<P> admitted=<A> tracked=<T> skipped_markers=<M> inert=<I> unresolved=<U> live=<L> ticks=<N> digest=<16-lowercase-hex>
```

Two read-only 60-tick runs on the shipped corpus print exactly these lines and
repeat byte for byte on a second run:

```text
cargo run -- --play --headless --bigfile <BIGFILE.DAT> --unit under1 --ticks 60
engine unit=under1 rooms=1 placed=95 admitted=3 tracked=3 skipped_markers=92 inert=0 unresolved=0 live=3 ticks=60 digest=cc806bbc7fbad465

cargo run -- --play --headless --bigfile <BIGFILE.DAT> --unit skinnr1 --ticks 60
engine unit=skinnr1 rooms=1 placed=83 admitted=41 tracked=15 skipped_markers=42 inert=0 unresolved=0 live=41 ticks=60 digest=4ad395fd0ad3d5e6
```

`skinnr1` moves eligible `monster_` actors, so its digest changed when the
synthetic locomotion stage landed; `under1` has no eligible non-player actor and
is unchanged. `--no-npc-motion` restores the pre-locomotion digest.

Add `--cull-report` (headless only) to print a second, read-only line with the
cull eye, radius and the number of live objects the last tick left visible:
`cull eye=<X>,<Y>,<Z> radius=<R> live=<L> visible=<V> activated=<A> culled=<C>`.

`digest` is FNV-1a 64 over the tick count and, in live-list order, each live
object's class byte, integer position and visible byte, plus, when the object
carries an actor runtime, its relation and four state bytes (`current`,
`queued`, `alternate`, entry/action). It does not include the tracker slot,
wall-clock time, GPU state or hash-map order. It is a
same-platform, same-build gate: the path fold uses the OS-native encoding, so
non-ASCII paths are out of scope across platforms. `--unit` defaults to
`under1`; `--ticks` defaults to 60 in headless mode.

## How the realm shift works (material ↔ spectral)

Raziel moves between two versions of every place: the **material realm** and
the **spectral realm**. In the game files they are **not two levels**. Each
unit is built once, in its material shape, and the file says how to deform it
into the spectral one. The full format and the rules for editing it are in
`docs/level-format.md` §5–§6; the evidence is in `docs/notes/realm-morph.md`.

**What the unit stores:**

- **Morph list.** For each vertex that changes: its index, its material
  ("home") position and a delta. The spectral position is `home + delta`.
  51 of 89 area units have one (11,386 vertices in total).
- **Spectral colours.** One extra vertex colour per vertex.
- **Two back colours and two fogs.** One pair per realm, in the level header.
- **A spectral offset on placed objects.** A torch, a monster or a portal can
  sit somewhere else in the spectral realm (177 records use it).

**What happens when you shift** (`Tab` and a left click in player mode):

1. **Request.** Going to the spectral realm is always allowed. Going back to
   the material realm needs full spectral health and a planar portal
   (`docs/notes/player-health.md`).
2. **Timer.** A timer runs from 0 to 1000 over **1.667 s** (50 original
   frames, 100 engine ticks).
3. **Weight.** The timer becomes a weight `w` with a cubic ease-in/ease-out:
   slow, then fast, then slow.
4. **Every frame**, with that weight:
   - every listed vertex moves to `home + delta·w`;
   - the walls and floors you collide with move with it;
   - every placed object with an offset moves to `position + offset·w`, unless
     it has already moved by itself (then the morph leaves it alone, as the
     original does);
   - vertex colour, fog and the background colour blend between the realms.
5. **End.** Positions snap exactly, and the original swaps in the spectral
   face normals and BSP spheres.

This "distortion" of walls and objects is the whole visible effect. There is
no screen shader: the remaster's hooks for one are empty in this build.

**In this engine:**

- Reproduced 1:1: geometry, collision, placed objects, timing, the back
  colour, per-vertex colour and linear distance fog. In a level entered in
  the spectral realm the blue of the back and of the fog comes in slowly, as in the original.

To author your own spectral variant, see `docs/level-format.md` §5.1 (morph
rules) and §6.1 (object offsets).

## Known limits in detail

The summary is in [State of the game](#state-of-the-game).

- **Monsters play their original idle and walk clips.** With `--sra-dir`,
  each monster's idle (first idle-list record) and walk (`MON_PlayAnim` enum 2)
  come from its own animation tables, per animation section, and replace the
  stored visual labels (`docs/notes/monster-animation.md`). Their chase, attacks,
  hits and deaths play their own clips too (`docs/notes/monster-combat.md`). An
  idle monster cycles its weighted idles as the original does. Playback
  follows the original clock (3000 units/s), the record's speed and start frame,
  key-frame blending and the slerp into a new clip over its interpolation
  frames, shaped by the record's alpha curve (and the left record's
  out-interpolation).
- **Raziel's sections and confirmed switches.** With `--sra-dir`, Raziel plays
  on his three animation sections (bones `0..13`, `14..49`, `50..65`). Idle
  (55, loop, 6 interpolation frames), move (2, loop, 11), jump-up (35, once,
  0) and fall (36, once, 4) switch as the original's state handlers do.
  Landing has no clip of its own: it hands over to the idle loop with 10
  frames. Analog gaits, held objects and the rest of the player state machine
  are not ported (`docs/notes/raziel-animation.md`).
- **`.SRA` clips are indexed by the object's animation list.** Entries that
  borrow another object's animation (`0x0FACE0FF` + index + name) are resolved
  from the sibling file, so `hunter` (30/30), `wrshp` (39/39) and the villagers
  (26/26) get every animation at its true index. The old scan compacted the
  list and shifted indices (`docs/notes/sra-anim-list.md`). Each clip's
  keyed event list (sound cues and effects) is read and fired per frame as the
  original does (`--animate --list-events`); the window plays those that are sounds.
- **Body animation beyond that is from the packed channel only.** The original SR1
  spline system does not drive actors in the remaster: a read-only Frida capture
  on the live game armed its hooks with zero failures, the spline set selector
  fired 53 times across the live objects, and the sampler fired **zero** times
  for the whole session; `font` was the only object with a non-null spline set,
  while every actor (`raziel`, `sluagh`, `soul`, ...) resolved an empty set with
  clip ids populated but ranges stuck at `0..0`
  (`docs/changes/engine-skeleton/milestone-report.md`, "Post-milestone"). The
  file-side census agrees: zero spline
  descriptors in all 21 actor containers
  (`docs/notes/actor-spline-census.md`). `.SRA` is now read for its
  **packed-channel frame table**: `cargo run -- --animate --sra <FILE>
  --bigfile <DAT> --entry <INDEX>` decodes one frame, and `--play ... --sra
  <FILE>` skins the player mesh from the canonical tick count through an
  explicit integer playback clock (default 30 fps, the original rate; `--anim-fps <N>`,
  `--anim-once`). Non-player
  actors and the spline/keyed producers remain unwired; `.SRM` has no
  hierarchy, so `--pose` is a local cluster rotation only and the
  mesh tears at cluster seams. `.SRL` is a confirmed **voice-line animation
  container** (header, frame count, fps, duration and 48-byte per-frame 3x4
  cells; `docs/notes/srl-animation.md`) but has no channel-to-bone table. `.PMF`
  is decoded: it is a sound bank (`docs/notes/sounds.md`). The consolidated verdict - what was searched, every carrier
  ruled out with its counts, and why the authored data simply does not exist - is
  in `docs/notes/animation-conclusion.md`. The decoder keeps the conservative
  named `Saturate` policy; playback chooses `Loop`/`Once` explicitly because the
  authored wall-clock rate is UNKNOWN (`docs/notes/packed-channel-format.md`).
- **Body-angle provenance is mode-dependent.** The per-slot constructor input is
  a per-frame staging record filled by the animation sampler from the
  object-container animation record; the root uses the object's live aim words.
  The staging array is not loadable at rest, and the per-slot producer split is
  still UNKNOWN; see `docs/notes/angle-array-source.md`.
- **Some puzzles do not answer yet** (`docs/notes/event-runtime.md`).
- **The way is not always open.** In a random walk through 326 levels Raziel fell
  out of 15 of them; he is put back where he last stood
  (`docs/notes/player-physics.md` §7). There is no lava.
- **The realm shift moves geometry, collision, placed objects, the back
  colour, per-vertex colour and distance fog.** The original morph
  (`docs/notes/realm-morph.md`) is reproduced 1:1 for room vertices, placed
  objects with a spectral offset, timing, collision, the clear colour, the
  vertex colour and the fog, but `--group` worlds do not morph.
- **Music reacts to the level and to nearby monsters.** The window plays
  each level's track with the original's driver and chip, and follows level
  and realm changes. The level's flags, the scripts' `game.87`/`game.88`
  modifiers and a monster within 7680 of Raziel set the pieces' variables.
  Two of his mode bits also set them in the original; the engine does not
  model those yet (`docs/notes/music.md` §8).
  The music has its reverb; the sound effects do not have theirs yet.
- **Objects are real archived models, not markers.** `--level-render --objects`
  resolves 375/378 placed names to their `.PCM` OBJECT containers; only
  `campath`, `marker` and `splob` keep a flat marker. Object `type` is authoring
  metadata: the engine keys runtime behaviour on the object name, not on the
  type or the `+0x26` code (see `docs/notes/object-behaviour.md`). The
  `TextureFT3` attribute and colour-blend meanings remain UNKNOWN.
- **Room textures are implemented, with a small unresolved tail.** 99.76% of
  faces address their 12-byte UV record; the 214 `0xFFFF` and 1,160 non-aligned
  tails are counted and drawn flat, never dropped. Face attribute `+0x08` stays
  UNKNOWN.
- **`--group` scans the whole archive per run** (no cached index).
- **Level geometry gaps.** Array C, the face attribute words, the room-local
  group records and the dominant 143,872-byte block stay UNKNOWN; no normal,
  BSP or culling claim is made.
- **Cut content: 30 `Test` levels.** The engine's debug/media load list names
  `Test 1` .. `Test 30`, but no shipped file or archive entry backs them. That
  is the concrete target list for restoration work; absence from the archive
  alone is not proof, because many levels ship loose under `AREA\`.
- **BC7 sRGB (`dxgiFormat` 99) fails loud.** sRGB correctness, resize handling
  and a full mip-chain UI are deferred.
- **Binary startup beyond `run` stays UNKNOWN**, and the loader's post-open error
  rows remain HELD with their existing prefixes pinned by regression tests.
- **The SR2 side is unscoped.**
- **Menu prompts show only the operand token** (no path hint), so a menu-style
  number typed as a path fails downstream by design.

## Reverse-engineering toolkit

`docs/how-it-was-deciphered.md` tells the story for the animations, the spectral
realm and the deformation, with a table of which clip every character plays.
`docs/tools/reverse-engineering.md` documents the tools and how the game's behaviour is worked out. The tools themselves are committed:
- `tools/py/`: the Python research scripts (`level_params.py`, `param_census.py`, `monster_variants.py`, `pe_va_read.py`, `pe_find_refs.py`, `placed_rotation.py`, `unit_ids.py`, `loose_levels.py`, `floor_points.py`, `unit_portals.py`, `room_gaps.py`, `foreign_objects.py`), standard library only, read-only, run with `python -I`;
- `tools/ghidra/`: generic `DumpAll.java` and `Refs.java`.
- `tools/py/monster_attacks.py`: the monsters' attack records, their strikes from far and the bones they bleed from. It imports another script, so run it inside `tools/py` without `-I`.
- `tools/py/player_attacks.py`: Raziel's attack combos. It imports another script, so run it inside `tools/py` without `-I`.
- `tools/py/character_animations.py`: which animation every character plays for every action. Run it inside `tools/py` without `-I`.
- `tools/py/weapon_census.py`: every weapon and wall-mounted weapon record. Run it inside `tools/py` without `-I`.
- `tools/py/corpse_census.py`: every monster placed dead, how it died, its soul and what lies near it. Run it inside `tools/py` without `-I`.
- `tools/py/paint_census.py`: how many faces are solid, have holes, cover half or add light, and the texels that prove it. Run it inside `tools/py` without `-I`.
- `tools/py/realm_objects.py`: the models that are only there in one realm, and those of both.
- `tools/py/wound_marks.py`: the colour that blows leave on the skin of every monster, with its health and healing. Run it inside `tools/py` without `-I`.
- `tools/py/effect_census.py`: the particle effects of every object and, with an object's name, its emitters, glows, rings, bolts, flashes and trails decoded. Run it inside `tools/py` without `-I`.
- `tools/py/find_way.py`: finds the buttons that take Raziel from room to room, to see where a new game gets stuck ([first rooms](docs/notes/new-game-path.md)). Run it inside `tools/py` without `-I`.
- `tools/py/solve_blocks.py`: finds how to push, pull and roll blocks to their places by trying each step in the game, and leaves a saved game after each (`docs/notes/glyphs.md`). Run it inside `tools/py` without `-I`.
- `tools/py/pickup_census.py`: what Raziel takes by walking up to it, what it gives and the levels that have it. Run it inside `tools/py` without `-I`.
- `tools/py/wall_weapon_census.py`: the weapons stuck in walls, their records and their levels. Run it inside `tools/py` without `-I`.
- `tools/py/glyph_powers.py`: what each power of a glyph costs, how far its wave goes and what Raziel does for it. Run it inside `tools/py` without `-I`.
- `tools/py/clip_effects.py`: the effects that each object's animation clips start, and at which key. Run it inside `tools/py` without `-I`.
- `tools/py/airborne_monsters.py`: the monsters placed in the air, how high they are and what they land on. Run it inside `tools/py` without `-I`.
- `tools/py/deadly_ground.py`: the ground of each level that is in the sun, in the shade, on fire or under water, and what is under each vampire placed there. Run it inside `tools/py` without `-I`.
- `tools/py/torch_census.py`: every weapon that burns and its light, the fires that light it and their levels. Run it inside `tools/py` without `-I`.
- `tools/py/unit_reach.py`, `tools/py/roam_levels.py`: which levels can be reached, and a random walk through all of them. Run them inside `tools/py` without `-I`.
- `tools/py/object_paths.py`: the paths along which lifts, bridges and other objects move. Run it inside `tools/py` without `-I`.
- `tools/py/physical_objects.py`: the records that make an object a door, a switch or a block. Run it inside `tools/py` without `-I`.
- `tools/py/doors_in_walls.py`: whether doors, turned as their records say, fit their walls. Run it inside `tools/py` without `-I`.
- `tools/py/torches_in_walls.py`: in which order a placed object's three angles turn it, proved by the torches and their walls. Run it inside `tools/py` without `-I`.
- `tools/py/terrain_groups.py`: the groups of faces that scripts hide and open, per level, and which one closes each door. Run it inside `tools/py` without `-I`.
- `tools/py/win_fight.py`: looks for an input script that wins a fight against vampires.
- `tools/py/vertex_objects.py`: the parts of the levels whose vertices move or change colour, such as water and torchlight (`docs/notes/vmo-table.md`). Run it inside `tools/py` without `-I`.
- `tools/py/level_marks.py` and `tools/py/line_between.py`: the marks where monsters walk, and the terrain that a line between two places meets. Run them inside `tools/py` without `-I`.
- `tools/py/event_attributes.py`: what the event scripts of every level read and do, or one level's scripts as text, with where the objects of one name are. Run it inside `tools/py` without `-I`.
- `tools/py/scripts_by_unit.py`: the script conditions that ask in which other level Raziel is. Run it inside `tools/py` without `-I`.
- `tools/py/block_census.py`: the blocks Raziel pushes: their record, their clips (all from `PATHS.SRA`) and the levels that place them (`docs/notes/push-blocks.md`). Run it inside `tools/py` without `-I`.
- `tools/py/water_levels.py`: the height of the water in each unit, stored or worked out from its water faces (`docs/notes/water.md`). Run it inside `tools/py` without `-I`.
- `tools/py/solid_objects.py`: the placed objects that stop Raziel with a shape of their own (`docs/notes/object-paths.md`). Run it inside `tools/py` without `-I`.
- `tools/py/updrafts.py`: the columns of rising air and where the levels have them (`docs/notes/player-physics.md`). Run it inside `tools/py` without `-I`.
- `tools/py/climbable_walls.py`: how many faces of each unit Raziel can climb (`docs/notes/wall-climbing.md`). Run it inside `tools/py` without `-I`.
- `tools/py/boss_kain.py`: Kain's record, the marks of the Pillars and the lights he throws (`docs/notes/kain.md`). Run it inside `tools/py` without `-I`.
- `tools/py/boss_zephon.py`: the records of Zephon, his legs, the egg and the sting, and the faces of `cathy55` that sting (`docs/notes/zephon.md`). Run it inside `tools/py` without `-I`.
- `tools/py/boss_dumah.py`: Dumah's record and the marks of the two levels where he fights (`docs/notes/dumah.md`). Run it inside `tools/py` without `-I`.
- `tools/py/boss_rahab.py`: Rahab's record, his shot and the marks of his lair (`docs/notes/rahab.md`). Run it inside `tools/py` without `-I`.
- `tools/py/boss_melchiah.py`: Melchiah's record, the marks of his level and the bars he passes (`docs/notes/melchiah.md`). Run it inside `tools/py` without `-I`.
- `tools/py/script_gaps.py`: the levels whose scripts ask or do something, by a pattern. Run it inside `tools/py` without `-I`.
- `tools/py/bars_census.py`: the bars of each level that Raziel can go through (`docs/notes/bars.md`). Run it inside `tools/py` without `-I`.
- `tools/py/ability_grants.py`: the level scripts that give Raziel an ability, and which bit (`docs/notes/abilities.md`). Run it inside `tools/py` without `-I`.
- `tools/py/sound_census.py`: the sound banks, and what objects and levels play from them; `--loose` compares the loose `.PMF` banks with the archive. Run it inside `tools/py` without `-I`.
- `tools/py/hours_census.py`: the light, back colour and fog of the levels that have them for each hour of the day. Run it inside `tools/py` without `-I`.
- `tools/py/light_census.py`: the light groups of every level and of Raziel, and the groups the placed objects name. Run it inside `tools/py` without `-I`.
- `tools/py/music_census.py`: every music sequence's events and the instrument zones, one sequence as text, a check of the chip and reverb tables against the executable, every level's track with `--levels`, and the variables each track tests with `--variables`.
- `tools/py/carried_effects.py`: the effects that work on the Soul Reaver and not on who carries it, and the clips that start them. Run it inside `tools/py` without `-I`.
- `tools/py/bolt_kinds.py`: the bolts of the Soul Reaver and of Raziel's bare hands. Run it inside `tools/py` without `-I`.
- `tools/py/fixtures.py`: what Raziel works with a torch, the Soul Reaver or his bare hands. Run it inside `tools/py` without `-I`.
- `tools/py/hit_shapes.py`: what can be struck of an object and how it breaks. Run it inside `tools/py` without `-I`.
- `tools/py/body_spheres.py`: collision spheres of every model and the monsters' health. Run it inside `tools/py` without `-I`.

The guide covers:
- the census commands above and how to use them to confirm a guessed data layout;
- the headless Ghidra workflow, with the generic `DumpAll.java` and `Refs.java` scripts;
- the shell helpers over the decompiler dump;
- the recipes behind the current notes.

Dumps, databases and addresses always stay outside the repository.

## Repository rules

- `.gitignore` is a whitelist: only `*.rs`, `Cargo.toml`, `Cargo.lock`, `*.md`,
  `.gitignore` and `.gitattributes` can be committed; `/target/` stays ignored.
- No game bytes, extracted files, decompiled listings, Ghidra databases, hashes
  or absolute install paths. Game data is read-only at runtime from the user's
  own single-player/offline copy.
- Evidence lives in `docs/notes/` as behavior paraphrases, field offsets and
  counts; tests use synthetic bytes only.
- Community work is credited in `THIRD-PARTY-NOTICES.md`; no community code is
  vendored without a notice.
- The repository is private.
- Process: small chained slices (≤400 changed lines each), proposal → spec →
  tasks → code → playtest report.

## Details

| Topic | Decision |
|---|---|
| Stack | Rust 2024 (cargo 1.99.0): winit 0.30, wgpu 30, image 0.25, bytemuck, pollster; pinned `bcdec_rs` 0.2.0 (MIT) for CPU BC7. No game-logic ECS. |
| Game data | Read-only at runtime from the user's install; paths via CLI args/env only, never committed. |
| Legal guardrails | Whitelist `.gitignore` verified every commit; single-player/offline owned copy only; community work credited in `THIRD-PARTY-NOTICES.md` once reuse starts. |
| Process | Small chained slices (≤400 changed lines each); proposal → spec → tasks → code → playtest report. |
| Tests | `cargo test` — 1035 tests on synthetic bytes only; no game files in the suite. |

## Further reading

- `docs/level-editor.md` — the level editor: the two experiences (Original and
  Plus), the level checker and what each cut level needs.
- `docs/level-format.md` — **the level format reference for level tools and
  mods**: archive, unit container and relocation, header, rooms, vertices,
  faces, textures, morph data, placed objects, links, a validity checklist and
  how to add or restore units.
- `docs/how-it-was-deciphered.md` — **how the animations, the spectral realm and
  the deformation were deciphered**, and which animation belongs to which character.
- `docs/notes/` — evidence notes: formats, field offsets, counts and UNKNOWN lists.
- `docs/changes/` — per-slice proposal/spec/design/tasks and archives.
- `AGENTS.md` — repository rules and the session log.
