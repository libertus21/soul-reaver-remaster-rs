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
actors; for 12 of them it also equals the clip count the `.SRA` decoder
recovers. `hunter` (10 of 30), `wrshp` (14 of 39) and `kain` (20 of 21) decode
fewer clips than the model has: a decoder gap, not a table mismatch.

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

## 4. What the engine does

- `MonsterAnimTable::parse` reads the lists from the model container.
- Actor binding sets **idle** = first idle record's section-0 clip and **walk**
  = enum `2`'s section-0 clip, replacing any stored visual label for that file.
- `ActorAnimation::with_sections` plays each section's own clip on its bone
  range for those two states (same local time, each clip at its own divisor).
- `ActorAnimation::poses` applies §3: the 3000 units/s clock, the record
  speed and start frame, key-frame blending, and the slerp from the shown pose
  over `interpFrames * 100` units when the state's clip changes.
- Presentation only: the canonical digests do not change.

## 5. Not reproduced / UNKNOWN

- The **AI itself**: monsters still move with the synthetic patrol
  (`synthetic-locomotion.md`), so only idle and walk are selected. Turns,
  alert stand, attacks, hits, deaths and the weighted idle rotation need the
  state machine and are not played.
- The interpolation's **alpha curve**: the original reshapes the blend factor
  through a curve chosen by the record's `+9` byte. The engine blends
  linearly; the curve table was not decoded.
- Speed and interpolation are applied for monster idle/walk records only. The
  player has no record table and keeps speed 1.0 with instant switches.
- The wander state's non-alert branch plays behaviour-selected idle-list
  records; the engine always uses the looping enum `2` branch.
- The `.SRA` decoder gap for `hunter`, `wrshp` and `kain` clips past the
  decoded count (those clips stay at rest).
- `soul` and the `vlgr*` models have no decodable `.SRA` table.
