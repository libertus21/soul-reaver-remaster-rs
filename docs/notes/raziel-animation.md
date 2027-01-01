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
| Idle | 0 | 0 | 3 (from most states) | loop |
| Idle, every 900 frames | 24 | 0 | 3 | once |
| Facing an enemy he has locked on to | 55 | 0 | 6 | loop |
| Jump up | 35 | 0 | 0 | once |
| Fall | 36 | 0 | 4 | once |
| Move (full magnitude) | 2 | 0 | 11 | loop |
| Landing (into idle) | 0 | 0 | 10 | loop |

`55` is a combat stance, not his idle ([facing-an-enemy](facing-an-enemy.md)). An early
capture found it in three of four runs where he stood still, and it was taken for the
idle clip.

The start and the end of a walk and the turns on the spot are in §3c. The
clips `140`, `141` and `142` end a walk with a weapon in hand.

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
  gait (`7/13/20/25` or `5/11/17/23`), so changing gait keeps the stride
  ([pad](pad.md) §3).
- **Two input modifiers** select fixed records instead: a data record
  (`[1, 1, 0]`, i.e. clip 1 on sections 0-1 and clip 0 on section 2,
  3 frames, loop), or anim `74` (3 frames, loop).
- The interpolation frames come with the switch into the move state:
  start-move passes **11** once it has run more than 10 frames, or 0 when
  it hands over mid-stride.

Keyboard input is always full magnitude, so the engine's move state is anim
`2`, loop, 11 frames.

## 3a. With something in hand (CONFIRMED)

The player data block points (`block +0x18`) to groups of four 8-byte rows, laid
out as the gait records of §3c. Each group is for one clip of his legs, and each row
for what he holds: class 1 (staff, spear), class 2 (torch), class 3 (heavy), and the Soul
Reaver or any other class. His legs keep the clip they have with nothing in hand. His
chest and head take the ones of the row:

| Group | Legs | Chest: 1, 2, 3, Reaver | Head | When |
|---|---:|---|---:|---|
| code | 0 | 50, 84, 98, 117 | 0 | idle, 3 frames, loop |
| `+0x000` | 26 | 150, 26, 154, 26 | 26 | crouch of a running jump |
| `+0x020` | 27 | 151, 27, 155, 27 | 27 | running take-off |
| `+0x040` | 28 | 152, 28, 156, 28 | 28 | what follows it |
| `+0x080` | 34 | 162, 34, 158, 34 | 34 | crouch of a standing jump |
| `+0x0A0` | 35 | 163, 35, 159, 35 | 35 | standing take-off |
| `+0x0C0` | 36 | 164, 36, 160, 36 | 36 | fall |
| `+0x100` | 38 | 166, 172, 175, 38 | 38 | crouch of a high jump |
| `+0x120` | 39 | 167, 39, 176, 39 | 39 | high take-off |
| `+0x140` | 40 | 168, 40, 177, 40 | 40 | what follows it |
| `+0x180` | 42 | 182, 183, 184, 42 | 0 | start of a walk |
| `+0x1A0` | 1 | 227, 1, 98, 1 | 0 | sneaking |
| `+0x1C0` | 74 | 171, 171, 170, 74 | 74 | walking crouched |
| `+0x1E0` | 123 | 50, 84, 98, 123 | 0 | slow gait |
| `+0x200` | 124 | 217, 124, 216, 124 | 124 | medium gait |
| `+0x220` | 2 | 33, 86, 131, 119 | 2 | full gait |
| `+0x240` | 3 | 105, 105, 221, 3 | 3, 3, 69, 3 | going down to the crouch |
| `+0x260` | 4 | 174, 172, 173, 4 | 0 | crouched |
| `+0x280` | 4 | 83, 222, 99, 4 | 0 | laying it down |
| `+0x2A0` | 55 | 127, 126, 98, 137 | 0 | facing an enemy |
| `+0x2C0` | 32 | 198, 199, 210, 32 | 70 | end of a walk |
| `+0x2E0` | 25 | 198, 199, 210, 25 | 70 | the other end |
| `+0x300`.. | 140, 141, 142 | 191, 188, 185, 140.. | same | not identified |

The groups `+0x060`, `+0x0E0` and `+0x160` (legs 29, 37 and 41) are read by no state.
The turn on the spot has no row, so his arms are bare in it.

In the engine:
- `player_moves::armed` reads them into a map from the clip of his legs, one for each
  class. `FrameState::in_hand` gives the one of what he holds, `player_clip` applies it to
  walking, jumping and crouching, and `ActorAnimation` to the clips of the motion map (idle
  and falling off an edge).
- When he takes or loses something and his legs go on, only his chest blends, in 3
  frames.
- Idle with something in hand he does not make the small move of every 900 frames.
- The blends of the rows are not read. They are the ones of bare hands, but for class 3 in
  the crouch of a running jump (1 frame and not 0).

## 3b. Landing (CONFIRMED)

The engine takes "on the ground" and "walking" from the simulation
(`FrameState::player_footing`), not from the change in height: that changes at
every step on a slope. Off the ground without a jump, the fall clip waits until
he falls faster than `-32` (4 ticks), so that a crack or a low step does not
show it; the wait is ours.

There is no landing clip. When the fall state touches ground it switches to
the idle state, passing the jump record's landing interpolation (`[9]`, **10**
frames in every shipped record). The idle animation starts there and keeps
looping when the idle state proper begins. The stored `land = 37` label is
not what the game plays.

## 3c. Starting, stopping and turning on the spot (CONFIRMED)

**Gait records.** The player data block points (`RAZIEL` file `block +0x1C`)
to 8-byte records with nothing in hand: the clip of each of the three
sections, the blend-in, the mode (`1` once, `2` loop), the alpha, and a
16-bit start frame. With a weapon in hand the states read the held-object
rows instead (§3a). The shipped records:

| Offset | Clips | Blend | Mode | Alpha | Use |
|---|---|---|---|---|---|
| `+0x00` | `42 42 0` | 2 | once | 4 | start of a walk |
| `+0x08` | `1 1 0` | 3 | loop | 0 | the button run (§3) |
| `+0x10` | `32 32 70` | 0 | once | 4 | end of a walk |
| `+0x18` | `25 25 70` | 0 | once | 4 | end of a walk, the other branch |

**The idle state**, with the stick held, compares the stick's angle with
his facing (`target − facing`, wrapped, positive counter-clockwise):
- more than `0x200` to his left: clip `53` (2 blend frames, once) and the
  turn state; more than `0x200` to his right: clip `54`;
- otherwise: the start state.

**The turn state** stays in place and turns him toward the stick. When he
faces it, or the clip ends, it goes back to the idle state (3 frames), which
starts the walk. So it does in the frame in which the stick is let go. He turns `0x100` a frame, half a
circle in 8, and goes on at that rate when he jumps or falls out of it.

**The start state** plays the start record (`42` on sections 0 and 1, `0`
on section 2). Its clip carries him: 740 units over its 10 keys of 222
time units (40 engine ticks). When it ends the move state takes over (§3,
11 frames). Letting go of the stick before then goes back to the idle state
(5 frames).

**The move state**, when the stick is let go, enters the stop state with
`0x3C` (it always set that flag when it began), which plays the `+0x10`
record: `32` on sections 0 and 1 and `70` on section 2, carrying him 124
units over 26 ticks. The `0x1E` branch plays `+0x18`. When the clip ends
he is idle (5 frames); the stick during the stop starts a new walk at once.
While he stops he goes on turning to where the stick was.

In the engine (`player_moves::Gaits`, `frame::Stride`):
- the records are read from the data block, the turn clips are `53`/`54`;
- jumping out of them is in `player-physics.md` §3;
- the start and stop clips move him by their root motion, as attacks do;
- `blocked_ticks` of `--input-script` counts the ticks of a turn on the spot.

## 3d. Sneaking and walking crouched (CONFIRMED)

Every frame with the stick held, the move state looks at two buttons before
the magnitude of the stick:

| Held | Clips | Blend | Goes forward |
|---|---|---|---|
| sneak | the `+0x08` record: `1 1 0`, loop | 3 | 36 a key of 177 time units, about 19 a frame |
| crouch, without sneak | `74` on all three, loop | 3 | 57 a key of 322, about 17 a frame |
| neither | the gait of the stick (§3) | 0, or 3 with the stick not at its end | §3 |

- The root motion of the clip carries him, at one speed however far the stick
  is pushed. He turns at the move state's rate.
- **Standing**, with the sneak button the stick goes to the move state at once:
  no turn on the spot and no start. Pressing it cuts the start short too.
- **From the crouch**, the stick goes to the move state with 3 blend frames, so
  he walks crouched and does not stand up first.
- **Letting go of the stick**: from sneaking to idle (3 frames), from walking
  crouched to the crouch state. Neither has a clip to stop.
- **Attacks**: only the full gait strikes with the running combo. The slow
  gaits and sneaking use the standing one. Walking crouched with empty hands
  he does not strike.
- **Monsters** do not hear him in either ([monster-perception](monster-perception.md)).
- With something in hand his chest has other clips (§3a).

With an enemy near, the same button faces it ([facing-an-enemy](facing-an-enemy.md)).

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

## 4a. Jump, fall and glide clips (CONFIRMED, timing INFERRED)

These are the switches the jump-related states make. In the engine they come
from the jump state, not from the motion signals. Each row gives the clip,
its interpolation frames and the play mode.

| State moment | Clip | Interp. | Mode | Source |
|---|---|---|---|---|
| crouch hold (crouch state) | 4 | 8 | loop | crouch state |
| standing crouch (idle state, jump press) | 34 | 2 | once | idle state |
| running crouch (move state) | 26 | 0 | once | move state |
| high jump from the move state (crouch held) | 26 | 1 | once | move state |
| high jump from the crouch state | 38 | 1 | once | crouch state |
| standing take-off (crouch done) | 35 | 0 | once | jump state, mode `0x10` |
| running take-off | 27 | 0 | once | jump state, mode 8 |
| high take-off | 39 | 0 | once | jump state, mode `0x20` |
| fall (jump below `-32`, glide release, ledge fall) | 36 | 4 | once | fall state |
| glide entry | 16 | 5 | once | glide state |
| glide loop (when 16 is done) | 18 | 5 | loop | glide state |
| glide lean (stick held, turn difference > 0 / < 0) | 43 / 44 | 6 | once | glide state |

How the engine applies them:
- `FrameState::player_clip` names the clip for the current jump state:
  - `JumpKind::crouch_clip` and `air_clip`;
  - the fall clip from the take-off until the speed drops below `-32`;
  - the glide clips.
- `ActorAnimation::force_clip` plays it over the motion map, with the same
  interpolation blend. A `--clip N` selector is never overridden, and only
  Raziel's 66-slot section plan accepts it.
- When the state ends (landing), the motion map's landing/idle takes over.
- A ledge fall keeps the map's fall (`36`, 4).

The glide loop starts after `GLIDE_OPEN_TICKS` = 66 ticks:
`(5 * 100 + (28 - 1) * 100 + 100) / 50`. The keylist tail of 100 is INFERRED.
The original starts it on clip 16's done message.

Leaning is simplified. In the original, a lean clip played once is followed
by the loop (the done message), and the lean re-enters on the next stick
frame. The engine instead holds the lean clip while the turn difference is
non-zero.

## 5. Not reproduced

- The full player state machine (glyphs, swim, climb, soul-reaver
  states, per-section divergence such as section 2 holding animation `0` while
  idle in some branches).
- Analog magnitude (keyboard is always full), the two move modifiers and
  held objects (§3a).
- The idle and landing blends after a stop or a broken-off start (5 frames
  in the original, 3 here), and the `0x1E` stop.
