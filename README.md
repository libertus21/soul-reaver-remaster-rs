# Soul Reaver Remaster in Rust

A new engine for **Legacy of Kain: Soul Reaver**, written from zero in Rust. It reads
the data of the *Soul Reaver 1&2 Remastered* (2024) that you own, and its aim is to play
**1:1 like the original**: the same rules, the same numbers, the same scripts.

> Unofficial fan project, not affiliated with or endorsed by Aspyr or Crystal Dynamics.
> **It has no game files**: you need your own copy. Written with the help of AI coding agents.

**Contents:** [How much is done](#how-much-is-done) · [What you can do today](#what-you-can-do-today) ·
[What is missing](#what-is-missing) · [Play](#play) · [Controls](#controls) ·
[Original and Plus](#original-and-plus) · [Level editor](#level-editor) ·
[How it is made](#how-it-is-made) · [Documents](#documents) · [Rules](#rules-of-the-repository)

## How much is done

Soul Reaver 1:

<!-- progress -->
**Playable: 91%** `█████████░` · **1:1 with the original: 87%** `████████░░`

| Part | Playable | | 1:1 | Done · with differences · missing |
|---|---|---:|---:|---|
| [World and levels](docs/state.md#world-and-levels) | `████████░░` | 87% | 75% | 6 · 2 · 0 |
| [Realms](docs/state.md#realms) | `██████████` | 100% | 100% | 5 · 0 · 0 |
| [Raziel's movement](docs/state.md#raziels-movement) | `██████████` | 100% | 100% | 11 · 0 · 0 |
| [Animation](docs/state.md#animation) | `█████████░` | 90% | 80% | 4 · 1 · 0 |
| [Combat and weapons](docs/state.md#combat-and-weapons) | `██████████` | 100% | 100% | 15 · 0 · 0 |
| [Monsters](docs/state.md#monsters) | `██████████` | 100% | 100% | 26 · 0 · 0 |
| [Bosses](docs/state.md#bosses) | `██████████` | 100% | 100% | 7 · 0 · 0 |
| [Souls, glyphs and abilities](docs/state.md#souls-glyphs-and-abilities) | `██████████` | 100% | 100% | 7 · 0 · 0 |
| [Doors, machines and puzzles](docs/state.md#doors-machines-and-puzzles) | `███████░░░` | 75% | 60% | 6 · 3 · 1 |
| [Scenes and voices](docs/state.md#scenes-and-voices) | `███████░░░` | 70% | 60% | 3 · 1 · 1 |
| [Effects and light](docs/state.md#effects-and-light) | `█████████░` | 97% | 94% | 17 · 1 · 0 |
| [Sound and music](docs/state.md#sound-and-music) | `██████░░░░` | 60% | 40% | 2 · 2 · 1 |
| [Screen, menus and saving](docs/state.md#screen-menus-and-saving) | `██████░░░░` | 68% | 62% | 5 · 1 · 2 |
| **All 130 lines** | | **91%** | **87%** | 114 · 11 · 5 |
<!-- /progress -->

- **Playable**: how much of what the original does is there, even with differences.
- **1:1**: how much follows rules and numbers that were read from the original.

The percentages are an estimate. They count the lines of [the list of what is done](docs/state.md),
where every line weighs the same. "1:1" does not mean that both games were compared
side by side: that was done for few things.

**Soul Reaver 2** is not started: 0%.

**Can it be finished?** Nobody has gone through the whole game in one go yet, so we do not know.
What was checked, with scripted input and without a window:

- a new game, from the first room to the end of the tutorial;
- the puzzles, room by room: the cathedral, the Oracle's caves, the machine rooms, the glyphs and the rest
  ([how each one is solved](docs/notes/puzzles.md)). Some were done in parts, or with the monsters taken away;
- each boss by itself, the last fight and the credits.

The way from one of those rooms to the next is what remains to be played.

## What you can do today

- **Travel through the world.** 373 levels, joined by their doorways and warp gates, without
  loading screens, by day and by night, with snow, rain and fog.
- **Shift between the two realms**, with the walls and floors that bend as you go.
- **Move like Raziel**: walk, sneak, jump, glide, hang from ledges, climb walls and over their
  top, swim, and pass through bars.
- **Solve the puzzles**: push, pull and roll blocks, turn dials and cranks, strike bells, throw the
  force bolt, and shift realm so that a door stands still.
- **Fight** with claws, staffs, spears, torches and the Soul Reaver. Impale, burn and
  drown vampires, throw them into the sun, and drink their souls.
- **Meet monsters that rest, make their rounds and lie in wait**, and that see, hear, chase, dodge and
  shoot. Some burst out of eggs or the ground, hold on to walls or swim after you, and hunters and
  vampires fight one another. Humans leave you alone until you strike them.
- **Beat** Melchiah, Kain, Zephon, Rahab and Dumah, and win their powers.
- **End the game**: the last fight with Kain, the last scene, and the credits.
- **Use the glyphs**: seven powers, each with its cost, its wave and its light.
- **Open doors and work machines** as the scripts of each level ask.
- **See the 156 scenes** with their voices, cameras and subtitles.
- **Hear the music** change with the place and the realm.
- **Save and load** from the menus of the original.
- **Edit the levels**, and play those that were cut from the released game.

## What is missing

The most important things, from the most to the least urgent:

1. Playing the whole game from start to end, one zone after another.
2. Some orders of the scripts, and the small differences of the bosses.
3. Some sounds that the code plays (gliding, souls, some voices), and the reverb of the sound effects.
4. The films: the intro, the logos and the ending.
5. The map, the photo mode, and the switch between old and new graphics.
6. Sucking the soul of a human that is alive.

The whole list is in [docs/state.md](docs/state.md), and the technical limits in
[docs/known-limits.md](docs/known-limits.md).

## Play

You need [Rust](https://rustup.rs), a graphics card that `wgpu` supports, and your
installed copy of the game. It is only tested on Windows 10. The game's files are only read.

```powershell
cargo build --release

$game = "C:\path\to\Soul Reaver I-II\1"
.\target\release\soul-reaver-remaster-rs.exe --play --bigfile "$game\BIGFILE.DAT" --textures "$game\TEXTURES.BIG" --sra-dir "$game\OBJECT"
```

It opens at the title. `--sra-dir` gives the characters their animations.

| Option | What it does |
|---|---|
| `--unit under1 --camera player` | goes straight to a level, here the first one |
| `--lang ES` | voices and text: `EN` `ES` `FR` `DE` `IT` `PT` `RU` `JA` `CN` |
| `--abilities 0x3c` | begins with some abilities, to try things |
| `--unit chrono1 --scene 6` | opens a level at one of its scenes |
| `--experience original` | plays with the changes of an [experience](#original-and-plus) |
| `--mute`, `--no-subtitles` | no sound, no subtitles |

More options, and how to run it without a window: [docs/play-mode.md](docs/play-mode.md).

## Controls

These are the keys of the original. The options of the game change them, and an Xbox pad works too.

| Key | Action |
|---|---|
| `W` `A` `S` `D` | move |
| Mouse | turn the camera |
| `Space` | jump; again in the air and held, glide |
| `Ctrl` | crouch; with the attack button, put down the weapon; with `Space`, high jump |
| `Shift` | sneak |
| Left click | attack, or use what is near: a door, a block, a weapon, a stunned vampire |
| `Q` held | aim; let go to throw, or finish a weak vampire with the Soul Reaver |
| Right click held | look around from his shoulder |
| Right click on the run | put the camera behind him; held in the air, go round him |
| `E` held | drink souls |
| `Tab` | the ring of the glyphs: `A` and `D` turn it, a left click uses the power. It begins at the shift between realms |
| `Tab` held, and another | a power at once: `Space` force, left click stone, `E` sound, `Ctrl` water, `Q` fire, right click sunlight, `C` the shift |
| `Esc` | pause, options and saving |

## Original and Plus

Besides the released game, there are two experiences under `experiences/`. They hold
only our changes, as text, and never the levels themselves.

| Experience | What it is |
|---|---|
| **Original** | the game as it was first planned, with the cut levels back and repaired |
| **Plus** | the Original one, made longer with new levels |

Both have only just begun. In Original the Undercity is joined to the released game
again. Turel's fortress and the Smokestack can be walked through, but no door of the
released game leads to them yet.

## Level editor

```powershell
.\target\release\soul-reaver-remaster-rs.exe --level-edit --bigfile "$game\BIGFILE.DAT"
```

It moves, adds and removes objects, copies walls and rooms from any level into another,
changes textures, makes doors and new levels, and `F5` plays the result. It has every
object and texture of the released game, the cut levels and the 1998 demo.
The guide is in [docs/level-editor.md](docs/level-editor.md).

## How it is made

- **Stack:** Rust 2024, `winit`, `wgpu`, `egui` for the editor, `cpal` for the sound. No game engine.
- **A fixed clock** of 60 ticks a second. The same input gives the same game, with or without a window.
- **Tests:** `cargo test --release`. They use invented data only, never files of the game.
- **A walk through all the levels** (`tools/py/roam_levels.py`) finds places where Raziel falls out or gets stuck.
- **Research:** the behaviour is read in the installed game, and written down in our own words.
  Each rule has a note, which says what is CONFIRMED, INFERRED or UNKNOWN.

Besides playing, the program lists and shows textures, models, sounds, levels and scripts:
[docs/commands.md](docs/commands.md).

## Documents

| Document | What it has |
|---|---|
| [docs/state.md](docs/state.md) | the list behind the percentages, with a link to each note |
| [docs/features.md](docs/features.md) | what each part of the game does today, in detail |
| [docs/known-limits.md](docs/known-limits.md) | technical limits in detail |
| [docs/play-mode.md](docs/play-mode.md) | the play mode, its options, and running without a window |
| [docs/commands.md](docs/commands.md) | every command of the program |
| [docs/level-editor.md](docs/level-editor.md) | the editor and the two experiences |
| [docs/level-format.md](docs/level-format.md) | the format of the levels, for tools and mods |
| [docs/realm-shift.md](docs/realm-shift.md) | how the shift between realms works |
| [docs/how-it-was-deciphered.md](docs/how-it-was-deciphered.md) | how the animations and the realms were deciphered |
| [docs/tools/reverse-engineering.md](docs/tools/reverse-engineering.md) | the research tools and how to use them |
| [docs/notes/](docs/notes/) | a note for each part of the game |
| [AGENTS.md](AGENTS.md) | rules for those who write code here |

## Rules of the repository

- **Nothing of the game is here**: no files, no extracted data, no decompiled code, no
  databases. `.gitignore` lets in only our code, our documents and our changes to levels.
- The game's files are never written. Use your own copy, offline and for one player.
- The work of others is credited in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
- One small pull request for each thing, with what was checked and what was not.
