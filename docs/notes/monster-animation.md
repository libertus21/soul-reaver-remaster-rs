# monster-animation - which clip a monster plays, from its own tables

**Status:** idle and walk implemented (`src/monster_anim.rs`,
`src/engine/actors.rs`). Evidence class per claim: **CONFIRMED** (binary and
shipped data agree), **INFERRED**, **UNKNOWN**. Behaviour notes only: role
names, file offsets and counts. No addresses, no decompiled text, no game bytes.

## Why the earlier search stalled

`actor-behaviour-data.md` read the 24 bytes at actor block `+0x18` as "8 rows x
3 clip-set ids" and found no consumer that indexes them by state. They are not
clip ids: the block has the PS1 `MonsterAttributes` shape, and those bytes are
its **counts** (number of sub-attributes, attacks, animations, idles,
behaviours, ...). Byte `+0x18 + 20` is `numAnims` and equals the size of the
animation list in every actor (`skinner` 55, `sluagh` 25, `aluka` 66, ...).
The clip selection lives in three lists the pointer table at `+0x30` addresses.

## 1. The data (CONFIRMED on the 15 animated actors)

| Block field | Meaning |
|---|---|
| `+0x30` | pointer to the sub-attribute pointer list |
| `+0x40` | animation list: `numAnims` 16-byte records |
| `+0x44` | idle list: `numIdles` 4-byte records |
| `+0x48` | behaviour list |
| `+0x18 + 20` / `+21` | `numAnims` / `numIdles` |

Animation record (16 bytes): `+4` play speed (`0x1000` = authored rate), `+6`
interpolation frames, `+7` start frame, `+9` alpha curve, `+0xC..+0xE` one clip
per animation section (`-1` = reuse the section-0 clip).

Idle record (4 bytes): `+0` animation index, `+2` random weight.

Sub-attribute record: `+0x00` pointer to the **enum map** (one signed animation
index per `MON_PlayAnim` enum), `+0x2A` number of animation sections,
`+0x2B..` last bone of each section (`0` = the model's last bone).

Clip indices are the model's own animation indices. The object header `+0x0A`
word is that count, and it is exactly the largest referenced clip + 1 in all 15
actors. The `.SRA` records are that animation list, and entries can borrow
another object's animation (`sra-anim-list.md`). With references resolved,
`hunter` has 30 of 30 and `wrshp` 39 of 39. `kain` has 20 of 21; its entry 20
is a 66-bone animation for Raziel.

Sections match the skeletons: `sluagh` `[0..7] [8..23]` (24 bones), `skinner`
`[0..11] [12..34]` (35), `hunter`/`wrshp` `[0..14] [15..30] [31..43]` (44).

## 2. The player in the binary (CONFIRMED)

- `MON_PlayAnim(instance, enum, mode)` reads the current sub-attribute's enum
  map and calls the per-index player.
- The per-index player reads the 16-byte record; the section-0 clip falls back
  to `0` when negative or past the model's count, every `-1` section reuses it.
  It switches each section to its clip with the record's start frame,
  interpolation frames and alpha curve, then sets the record's play speed.
- Modes: `2` loops, `1` plays once, `0` stops.
- The monster state table has 31 (entry, process) pairs. The **idle** state's
  entry plays the first idle-list record looping; its process then draws
  weighted random idles through the behaviour list, or the stand animation
  (enum `10`, `11` when alerted). The **wander** state turns on the moving flag
  and, in its looping branch, plays enum `2`. Enums `0`/`1` are the turn-left /
  turn-right pair played once; enum `3` is the faster loop of the alert state.
- Section ranges are set when the monster's animation is initialised, from the
  sub-attribute's section bytes.

Clip motion agrees (`--clip-metrics` with the real skeleton): clips 0/1 have
root displacement and mostly leg motion (walk and the faster run); the derived
idles (`skinner` 8, `ronin` 33, `sluagh` 10 + 8) have almost no root motion and
mostly upper-body motion.

## 3. Playback (CONFIRMED in the binary)

- Each frame every unpaused section advances by the frame interval
  `timeMult * 100 >> 12` units, and `timeMult` is `0x1000` for one 1/30 s
  frame. A section therefore advances **100 units per 1/30 s, 3000 units per
  second**; a divisor-100 clip plays 30 key frames per second. (The previous
  presentation rate, 5000 units/s, was a guess.)
- The interval is scaled by the section speed: `time += interval * speed >> 12`
  (`0x1000` = 1.0). Switching to an animation record sets the speed from the
  record's `+4` word.
- A clip played once clamps at its end time and raises the section's
  "finished" flag; a looping clip wraps to its loop start.
- Sampling blends each lane with the next key frame:
  `out = cur + fraction * (next - cur) / 4096`, the delta wrapped to half a
  turn, `fraction = (time % divisor) * 4096 / divisor`
  (`packed-channel-format.md`).
- A record switch with interpolation frames does not cut: the section blends
  from the pose on screen to the new clip at the record's start frame over
  `interpFrames * 100` units, by quaternion. The new clip's clock starts after
  that interpolation.

## 3a. Alpha curves and out-interpolation (CONFIRMED in the binary)

- The alpha byte indexes a table of curves that the animation system builds at
  start-up. Each curve is `n` control points in `0..=0x1000`:

  | Alpha | Points | Shape |
  |---|---|---|
  | 0 | none | linear |
  | 1 | `0, 0x100, 0x400, 0x1000` | ease in |
  | 2 | `0, 0xC00, 0xF00, 0x1000` | ease out |
  | 3 | `0x1000` | snap to the target |
  | 4 | `0, 0x100, 0xF00, 0x1000` | ease in and out |
  | 5 | `0, 0x80, 0x200, 0x1000` | strong ease in |
  | 6 | `0, 0xE00, 0xF80, 0x1000` | strong ease out |

- During an interpolation, `t = time * 4096 / duration`, `u = (n - 1) * t`,
  and the weight is `p[u >> 12] + (p[(u >> 12) + 1] - p[u >> 12]) * (u & 0xfff) >> 12`.
  The interpolation time advances at the section speed. When it reaches the
  duration, the section jumps to the record's start frame.
- **Out-interpolation:** when the anim record being *left* has a non-zero
  `+8` byte, that byte (interpolation frames) and its `+10` byte (alpha)
  replace the new record's own `+6`/`+9` for the switch.
- The engine applies both (`alpha_weight`, `ActorAnimation::poses`).

## 3b. Idle rotation (CONFIRMED in the binary and the data)

- The actor block's count byte `[22]` is the number of **behaviour records**.
  The pointer `+0x48` holds 8-byte records: `[0]` id, `[2]` count, `[3..]`
  idle-list indices (a negative index ends the list).
- The idle chooser draws `rand() % 100` and walks the behaviour's idles,
  subtracting each idle record's weight (`[2]`) until the roll falls inside
  one; the last idle wins if the weights sum below the roll. It plays that
  idle record **once** (mode 1). When the instance's "animation finished" flag
  is raised, the idle state calls the chooser again. Wander calls it with mode
  2 (loop).
- The weights of every behaviour sum to 100 in the shipped data. For example,
  `skinner` behaviour 0 is anims `2/4/5/3` at `50/10/20/20`, and `ronin` is
  `27/28/29` at `50/25/25`.
- The chooser picks the behaviour record through a per-sub-attribute map
  indexed by the monster's behaviour state. In one state it takes the idle at a
  stored position instead of rolling.

## 4. What the engine does

- `MonsterAnimTable::parse` reads the lists from the model container.
- Actor binding sets **idle** = first idle record's section-0 clip and **walk**
  = enum `2`'s section-0 clip, replacing any stored visual label for that file.
- `ActorAnimation::with_sections` plays each section's own clip on its bone
  range for those two states (same local time, each clip at its own divisor).
- `ActorAnimation::poses` applies §3: the 3000 units/s clock, the record
  speed and start frame, key-frame blending, and the slerp from the shown pose
  over `interpFrames * 100` units when the state's clip changes.
- In the idle state `ActorAnimation` plays behaviour 0's weighted rotation
  (§3b): it draws on entering the state and again whenever the drawn idle's
  time (interpolation plus keys) runs out. Each idle plays once. The roll uses
  the C runtime `rand()` step (`seed*214013+2531011`, bits 16..30), seeded per
  actor from its live index, so playback stays deterministic.
- Presentation only: the canonical digests do not change.

## 5. Not reproduced / UNKNOWN

- The **AI itself**: monsters still move with the synthetic patrol
  (`synthetic-locomotion.md`), so only idle (with its rotation) and walk are
  selected. Turns, alert stand, attacks, hits and deaths need perception,
  combat and the state machine, which the engine does not have yet.
- Which behaviour record applies: the engine always uses record 0. The
  per-sub-attribute behaviour map and the behaviour-state values are not
  decoded.
- The game's RNG state is shared and global; the per-actor seed reproduces the
  distribution, not the exact draw sequence of a live session.
- Speed and interpolation are applied to monster idle/walk records and to
  Raziel's confirmed switches (`raziel-animation.md`).
- The wander state's non-alert branch plays behaviour-selected idle-list
  records; the engine always uses the looping enum `2` branch.
- (`vlgr*` decode through their references to `human`/`vlgr`,
  `sra-anim-list.md`. `soul` has no skeletal animation at all: see
  `sra-anim-list.md` §6c.)
