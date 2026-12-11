# Raziel's animation switches

Status: PARTLY. Sections and three state switches are CONFIRMED. The rest of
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

Other constant switches seen in the handlers include anims `0x12/0x11`
(interp 5, loop), `0x3d` (interp 3 or 9, loop) and `0x3f` (interp 16, loop).
Their states are not identified yet.

## 3. Locomotion comes from data (UNKNOWN layout)

The move state does not pass constants. It reads an 8-byte record per speed
tier (four tiers): one animation per section (`[0..2]`), interpolation frames
(`[3]`), two further bytes (`[4]`, `[5]`) and a `u16` start frame (`+6`). The
table lives in a player data block that has not been located in the shipped
`raziel` object yet. The object's actor block, signature `0x00BB0630`, is a
different structure. Walk therefore keeps animation `2`, the stored label,
with an instant switch.

Landing (`37`) is reached through a computed switch, and its parameters are
not confirmed.

## 4. Engine

- `SectionPlan::raziel` binds the three sections and the table in §2 to the
  player actor (`--sra-dir` path; 66-bone skeleton only). A switch into idle,
  jump-up or fall blends from the shown pose over its interpolation frames,
  plays in its mode, and every section plays the state's animation.
- The legacy single-file `--sra` player path is unchanged.
- Presentation only: digests do not change.

## 5. Not reproduced

- The full player state machine (attacks, glyphs, swim, climb, soul-reaver
  states, per-section divergence such as section 2 holding animation `0` while
  idle in some branches).
- The locomotion speed-tier table (§3) and landing parameters.
