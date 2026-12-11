# Raziel's animation switches

Status: PARTLY. Sections, idle, move, jump, fall and landing are CONFIRMED. The rest of
the player state machine is not ported.

## 1. Sections (CONFIRMED)

The player instance's animation sections are set to bones `0..=13`,
`14..=49` and `50..=65` (66 bones). Each section has its own state in the
player state machine: the handler runs once per section, and every switch
names the section it changes.

## 2. The switch call

Raziel's state handlers change animation through one per-section switch:
`(section, animation, start frame, interpolation frames, mode)`. Mode `1`
plays once and `2` loops. Interpolation frames become `frames * 100` section
time units, as for monsters (`monster-animation.md` §3).

Constant calls give these confirmed parameters:

| State | Animation | Start | Interp frames | Mode |
|---|---|---|---|---|
| Idle (entering) | 55 | 0 | 6 (3 from some transitions) | loop |
| Jump up | 35 | 0 | 0 | once |
| Fall | 36 | 0 | 4 | once |
| Move (full magnitude) | 2 | 0 | 11 | loop |
| Landing (into idle) | 55 | 0 | 10 | loop |

Other constant switches seen in the handlers include anims `0x12/0x11`
(interp 5, loop), `0x3d` (interp 3 or 9, loop) and `0x3f` (interp 16, loop).
Their states are not identified yet.

## 3. Locomotion (CONFIRMED)

The move state's entry picks the animation from input:

- **Stick magnitude** (`0..0x1000`) with hysteresis:

  | Magnitude | Animation |
  |---|---|
  | below `0xADF` | `123` (slow walk) |
  | `0xADF..0xEB8` | `124` (walk) |
  | from `0xEB9` | `2` |

  All loop. The start frame is chosen from the footstep phase of the previous
  gait (`7/13/20/25` or `5/11/17/23`), so changing gait keeps the stride.
- **Two input modifiers** select fixed records instead: a data record
  (`[1, 1, 0]`, i.e. clip 1 on sections 0-1 and clip 0 on section 2,
  3 frames, loop), or anim `74` (3 frames, loop).
- The interpolation frames come with the switch into the move state:
  start-move passes **11** once it has run more than 10 frames, or 0 when
  it hands over mid-stride.

Keyboard input is always full magnitude, so the engine's move state is anim
`2`, loop, 11 frames.

## 3a. Held objects (CONFIRMED layout, not used yet)

With an object in hand (a held-object type `1..=4`), the idle, move and other
states read 8-byte records from the player data block (the attribute block's
second-level table): `[0..2]` animation per section, `[3]` interpolation
frames, `[4]` mode, `[5]` alpha, `+6` `u16` start frame, one row per type.
For example, idle-with-object plays `55` on the legs and `127/126/98/137` on
the torso. The engine has no held objects yet.

## 3b. Landing (CONFIRMED)

There is no landing clip. When the fall state touches ground it switches to
the idle state, passing the jump record's landing interpolation (`[9]`, **10**
frames in every shipped record). The idle animation starts there and keeps
looping when the idle state proper begins. The stored `land = 37` label is
not what the game plays.

## 4. Engine

- `SectionPlan::raziel` binds the three sections and the per-state table in
  §2 to the player actor (66-bone skeleton). Each motion state switches with
  its interpolation and mode, and landing then idle keeps one idle loop
  running.
- The single-file `--sra` player path uses the same `ActorAnimation`: it
  takes the engine's exact grounded/moving/vertical signals and the
  `--clip-*` map. A state switch applies only when the state's clip is the
  switch's clip, so an explicit override keeps its clip (with an instant
  switch); landing always hands over to idle.
- Presentation only: digests do not change.

## 5. Not reproduced

- The full player state machine (attacks, glyphs, swim, climb, soul-reaver
  states, per-section divergence such as section 2 holding animation `0` while
  idle in some branches).
- Analog magnitude (keyboard is always full), the two move modifiers and
  held objects (§3a).
