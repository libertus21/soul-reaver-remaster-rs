# player-physics - Raziel's gravity, jump and fall

**Status:** implemented in `src/engine/player_physics.rs` and stage 9 of
`src/engine/frame.rs`. Evidence classes: **CONFIRMED** (binary and data agree),
**INFERRED** (one side only), **UNKNOWN**. Role names, constants and file field
offsets only. No addresses, no decompiled text. The Ghidra pass used the
read-only project; its output stayed in scratch.

## 1. The integrator (CONFIRMED)

Every physics-driven instance has a velocity triple, an acceleration triple and
a per-axis maximum speed. Once per frame, with the frame's time multiplier `t`
(`0x1000` for one 1/30 s frame), the original:

1. computes `a' = acceleration * t >> 12` per axis;
2. moves the position by `(a' * t >> 13) + (velocity * t >> 12)`;
3. sets `velocity = clamp(velocity + a', -max, max)`.

Each shift is a truncating C division. The horizontal pair is in the instance's
local frame and is rotated to world space by the root segment's matrix; the
vertical one is world up. So velocities are **world units per 1/30 s frame**,
and accelerations are units per frame squared.

The engine ticks at 60 Hz, so it uses `t = 0x800`. With gravity that gives
`a' = -8` and a position term of `-2` per tick.

## 2. Constants (CONFIRMED)

| Value | Meaning | Where it comes from |
|---|---|---|
| `-16` | gravity | the acceleration every airborne player state sets, and the generic set-physics call |
| `256` | per-axis speed clamp | set when the player instance is created |
| `154` | take-off vertical velocity | standing jump and running jump |
| `83` | running-jump forward velocity | jump taken from the move state |
| `195` / `21` | high-jump vertical / forward velocity | jump taken from a third entry mode (not reproduced) |
| `40` / `21` | in-air forward speed while the stick is held | the standing jump's air-control mode (`40` after a standing jump) |

The gliding states read further pairs from the player data block (the
attribute block at instance `+0x40`, the same block that holds the held-object
animation tables): a target vertical speed and an acceleration toward it. They
are not reproduced.

## 3. The jump sequence (CONFIRMED, tick alignment INFERRED)

1. **Press.** The jump button on the ground sends the jump message to the
   current state.
   - The **idle** state plays the crouch clip `34` (start 0, 2 interpolation
     frames, once) and enters the jump state.
   - The **move** state plays clip `26` (no interpolation) and enters the jump
     state in running mode.
2. **Take-off** happens when the crouch clip's **done** message arrives. The
   done message is section callback kind 1, which the player relays as its own
   animation-done message. A clip played once ends at
   `(keys - 1) * time_per_key + keylist[+1]`:
   - clip `34`: 6 keys at 100 units, so 600, plus 200 of interpolation: 800
     units = 8 original frames = **16 engine ticks**;
   - clip `26`: 2 keys at 100 units, so 200 units = **4 engine ticks**.

   On that message the jump state sets gravity `-16`, the vertical velocity
   `154` and the forward velocity (`83` for the running jump, `0` for the
   standing one). It also plays the jump-up clip (`35`; `27` running).
3. **Air control.** After a standing jump, holding the stick sets the forward
   velocity to `40` and turns Raziel toward the stick. A running jump keeps its
   `83`.
4. **Landing.** The fall state hands over to idle when the ground is hit
   (`raziel-animation.md` §3b).

The standing jump peaks **741 units** after 19 rising ticks. The running jump
covers about 1,560 units forward before landing on flat ground.

## 4. What the engine does

- `player_physics::integrate` is the per-axis step above. `vertical_step` uses
  it for the player's vertical motion: gravity, clamp, truncation.
- Stage 9 runs the jump: crouch ticks without horizontal motion, take-off, a
  constant horizontal speed in the air, and the end on landing.
- The headless digests do not change. Both spawns rest on the ground and
  nothing jumps without input: `under1` `ede39c540a10ee39`, `skinnr1`
  `3ec0f457b5b1d0b4`, `cathy28` `3e8293c0e38afac1`.
- `--input-script "forward:5,jump:1,forward:30"` on `under1` moves the player
  1,619 units forward in 80 ticks, most of it in the air.

## 5. Not reproduced / UNKNOWN

- **Ground speed.** Walking and running on the ground are animation root
  motion in the original (the clip's root translation moves the instance).
  The engine still walks at a synthetic 4 units per tick, so the ground and
  air speeds do not match yet. Root motion is the next slice.
- **Turning.** Air control turns toward the stick at a turn rate; the engine
  takes the stick direction at once. The turn rate is UNKNOWN.
- **Other jumps and moves.** The high jump (`195`/`21`, entered from a third
  mode), gliding, wall grab, swimming, and the short hop (a two-thirds vertical
  velocity in one branch) are not reproduced.
- **Player height.** The collision height (48) and radius are still synthetic.
  The jump clears 741 units, so some fixtures' walls were raised.
- **Message order.** Whether take-off lands on the 16th or the 17th tick
  depends on the order of the animation and state passes within a frame
  (INFERRED: the 16th).
