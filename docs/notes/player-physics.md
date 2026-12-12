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
| `195` / `21` | high-jump vertical velocity / in-air forward speed while the stick is held | the high jump (§5d) |
| `40` / `21` | in-air forward speed while the stick is held | the standing jump's air-control mode (`40` after a standing jump) |

Gliding (§5c) does not read the player data block: its speeds are constants in
the glide state itself.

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

## 5. Ground speed: the move state's gaits (CONFIRMED)

The analog walk clips (`123`, `124`, `2`) carry **no** forward root translation;
their root slot only bobs the pelvis. The move state pushes Raziel instead. For
section 0, every frame, it:

1. picks the gait from the stick magnitude (`0..0x1000`; a non-zero magnitude
   below `0x400` is raised to `0x400`);
2. sets the animation speed by linear interpolation over the gait's stick
   range, clamped at both ends;
3. adds a root-segment translation of `speed * t * forward >> 24` along the
   local forward axis.

| Gait | Stick | Clip | `forward` per frame | Speed range | Stick range |
|---|---|---|---|---|---|
| slow | `< 0xADF` | 123 | 16 | `0x1000..0x1C00` | `0x8FC..0xADF` |
| medium | `0xADF..0xEB8` | 124 | 35 | `0xCCC..0x1800` | `0xADF..0xEB8` |
| full | `>= 0xEB9` | 2 | 60 | `0xDDB..0x1000` | `0xEB8..0x1000` |

The root translation moves the instance, rotated by its facing. A keyboard
direction is always full magnitude, so the engine walks the full gait:
**60 units per frame, 30 per 60 Hz tick**, at animation speed `0x1000`.
Diagonals keep the same speed (`181/256` per axis, 21 units).

Two other move-state records use **keyframed** root motion instead: clip `1`
(the button run, 36 units per 177-unit key) and clip `74` (57 per 322-unit
key). The running-jump crouch `26` also moves (176 then 65). These need root
translation from the animation, which the engine does not apply yet.

Effect on the engine:
- `frame::PLAYER_SPEED_UNITS_PER_TICK` is 30 (was a synthetic 4).
- The determinism script's golden hash moved to `0x0cb5_aa34_06e7_7722`.
- The headless no-input digests are unchanged.
- `--input-script forward:30` on `under1` walks 900 units.

## 5b. Turning (CONFIRMED)

The forward push is along Raziel's **facing** (the root segment's local
forward axis), not along the stick. While the stick is held, the move state
turns the facing (`instance +0xD2`, binary angle) toward the stick direction
(stick angle plus camera yaw) every frame:

- `diff` = shortest signed difference, wrapped into `-2047..=2048`;
- `s = |diff * t| >> 12`;
- `rate = 0x70` when `s <= 0x300`, else `s / 4 + 0x70`;
- turn by `rate * t >> 12` toward the target, landing on it when closer.

At 60 Hz that is 56 units (about 4.9 degrees) per tick for small turns, and
faster for large ones. A quarter turn takes 19 ticks.

In the engine:

- Stage 9 keeps `player_facing`, turns it with `turn_step`/`approach`, and
  walks along it with `step_along` (`f64` cosine and sine, rounded to whole
  units; deterministic on one platform).
- The running jump flies along the facing. The standing jump's air control
  takes the input direction at once.
- The model faces `player_facing` on the ground.
- The first move snaps the facing to the input, because the start facing is
  UNKNOWN (the placed record has no rotation).
- The determinism script's golden hash moved to `0xfc7c_8e71_e00f_e5e1`.
- `--input-script "forward:20,right:20"` on `under1` ends at `416, 934`.
- The headless digests are unchanged.

## 5c. Gliding (CONFIRMED, entry timing INFERRED)

**Entry.**
- The fall state takes a jump-button **press** and enters the glide state. A
  fall state is a ledge fall, or a jump once its vertical speed drops below
  `-32`.
- During the rising part of a jump the jump state does not handle the press.
  It queues it, and the fall state then receives it.
- A release queued the same way ends the glide at once, so a press made while
  rising glides only if the button is still held when the fall begins.

**Glide physics.** On entry, if Raziel is descending, the state sets:

| Field | Value |
|---|---|
| vertical acceleration | `0` (no gravity) |
| side speed | `0` |
| forward speed | `52` per 1/30 s frame (26 per tick), along the facing |
| vertical speed | `-24` per frame (-12 per tick), constant |

The state also selects physics mode 8. While the stick is held, mode 8 turns
the facing toward the stick at `0x60` per frame (`0x60 * t >> 12` = 48 per
tick, with no large-turn boost). An exactly opposite target is nudged by one
unit so that the turn picks a side. With no stick the facing keeps turning
toward the last target.

**Exit.**
- **Release:** the jump button's release message returns to the fall state
  with vertical acceleration `-16` (gravity), forward `0` and vertical speed
  `0`. The release is deferred while the opening clip (`16`) is in its first
  13 frames (not reproduced).
- **Landing:** the floor-contact message hands over to the fall state, which
  lands.

**Animation.**
- Entry plays clip `16`. When it ends, clip `18` loops.
- Clips `43` / `44` lean right / left while the turn difference is non-zero.
- The animation is not reproduced: the engine has no player clip switch yet.

**Air control (standing jump).** Physics mode 4 sets the facing to the stick
target directly; there is no turn rate. The engine's instant air-control turn
is therefore the original's. Forward speed is `40` after a standing jump, or
`21` in the high-jump mode.

**In the engine.**
- `PlayerJump::Glide`.
- `collision::vertical_step_with` takes the acceleration, so the glide uses
  `0`.
- A press in the air is remembered (`player_glide_requested`) until the fall
  state, and dropped on release.
- Gliding test: 12 units down and 26 forward per tick. Releasing restores
  gravity, with no forward speed.
- `--input-script "jump:30,forward:1,jump:60"` on `under1` glides 1629 units
  forward and lands.
- The headless digests and the determinism hash are unchanged.

## 5d. The high jump (CONFIRMED, clip-38 tail INFERRED)

**Buttons.** The input pass turns each button edge into a message. The jump
button sends `0x80000001` / `0x20000001` (press / release); the crouch button
sends `0x80000008` / `0x20000008`.

**Entry, two ways.** Both select jump mode `0x20` and enter the jump state.
- **From the crouch state.** A crouch press enters the crouch state (through
  the shared handler). A jump press there is the high jump: crouch clip `38`
  with 1 interpolation frame. The crouch's own entry and exit clips are
  excluded.
- **From the move state.** A jump press while the crouch button is held is
  the high jump: clip `26` with 1 interpolation frame. Without crouch it is the
  running jump (mode 8).
  - The move state ignores the crouch press itself, so Raziel keeps walking.

**Take-off** comes on the crouch clip's done message, with:

| Field | Value |
|---|---|
| gravity | `-16` |
| side speed | `0` |
| vertical speed | `195` |
| forward speed | set to `0` after the `21` the setter writes |

**In the air.** Physics mode 4 (as for the standing jump) applies while the
stick is held: the facing snaps to the stick and the forward speed becomes
`21` (the standing jump: `40`).

**The fall** is the jump's. A press later in the air glides (§5c) as usual.

| | Ticks to take-off | Clip and interpolation | Peak |
|---|---|---|---|
| crouch state | 12 | `38`: 5 keys at 100, end 500 (tail assumed 100), plus 1 interpolation frame | 1176 units |
| move state | 6 | `26`: end 200, plus 1 interpolation frame | 1176 units |

**In the engine.**
- `InputButton::Crouch`: window key `C` (our binding), script name `crouch`.
- `JumpKind::High { moving }`. Holding crouch on the ground does not stop
  walking.
- The crouch state itself (its clips, and standing up when the stick is
  pushed) is not reproduced. The engine treats "crouch held and jump pressed
  while standing" as the crouch-state high jump.

## 5e. Clips of the jump states

The crouch, take-off, fall and glide clips are listed in
`raziel-animation.md` §4a. They follow these states (presentation only; the
digests do not change).

## 5f. The crouch state (CONFIRMED, stick hand-over INFERRED)

**Entry.** A crouch press (`0x80000008`) in the idle state enters the crouch
state through the shared handler. The move state ignores the press (§5d). On
entry the crouch state:
- selects physics mode 0 (no push, no turn);
- sets jump mode `0x40`;
- plays clip `4` looping, with 8 interpolation frames. The entry with an
  argument plays clip `3` once first; not reproduced.

**Every frame.** If the crouch button is no longer held, the state queues its
own release message.

**Exits:**
- **Release** (`0x20000008`): back to the previous state (idle). The engine's
  motion map plays the idle switch (`55`, 6).
- **Stick** (`0x10000000`): the same pop to the previous state. Walking then
  starts from the idle state's next stick message: in the engine, from the
  next tick (INFERRED: one tick).
- **Jump press:** the high jump (§5d).
- Leaving the ground ends it in the engine (the fall state takes over).

**In the engine:** `player_crouching` in stage 9. `player_clip` names clip
`4` while crouching. The digests are unchanged.

## 6. Not reproduced / UNKNOWN

- **Ground speed and turning** are now the original's (§5, §5b). The
  keyframed root motion of the button gaits (§5) is not reproduced. A large
  reversal may enter a turn-around state in the original (not traced); the
  engine just turns while walking.
- **Gliding extras.** The glide's opening-clip release delay, its animation,
  and wall hits during a glide (a message that ramps the speeds over 10
  frames) are not reproduced.
- **Other jumps and moves.** Wall grab, swimming, the crouch state's own
  animation, and the short hop (a two-thirds vertical velocity in one branch)
  are not reproduced.
- **Player height.** The collision height (48) and radius are still synthetic.
  The jump clears 741 units, so some fixtures' walls were raised.
- **Message order.** Whether take-off lands on the 16th or the 17th tick
  depends on the order of the animation and state passes within a frame
  (INFERRED: the 16th).
