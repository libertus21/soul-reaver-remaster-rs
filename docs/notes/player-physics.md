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
     state in running mode. So do the **start** of a walk and the **turn on the spot**, with the
     crouch button too.
   - The **stop** state plays clip `26` as well, but the jump is the standing one.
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
   velocity to `40` and sends Raziel toward the stick. A running jump keeps its
   `83` and turns ("Facing in a jump", §5b).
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
  `583b275204a239f2` (since the ground probe, §5g), `cathy28` `3e8293c0e38afac1`.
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
| slow | `<= 0xADF` | 123 | 16 | `0x1000..0x1C00` | `0x8FC..0xADF` |
| medium | `0xAE0..0xEB8` | 124 | 35 | `0xCCC..0x1800` | `0xADF..0xEB8` |
| full | `>= 0xEB9` | 2 | 60 | `0xDDB..0x1000` | `0xEB8..0x1000` |

The root translation moves the instance, rotated by its facing. The stick of a
pad gives the other magnitudes ([pad](pad.md) §3). A keyboard direction is always
full magnitude, so with it the engine walks the full gait:
**60 units per frame, 30 per 60 Hz tick**, at animation speed `0x1000`.
Diagonals keep the same speed (`181/256` per axis, 21 units).

Two other move-state records use **keyframed** root motion instead: clip `1`
(the button run, 36 units per 177-unit key) and clip `74` (57 per 322-unit
key). They are sneaking and walking crouched, and the clip's motion carries him
(`raziel-animation.md` §3d). The crouch clip `26` also moves: 240 units in its 4
ticks, before the jump takes off. The other crouches, the jumps, the fall and the
plain glide do not.

Effect on the engine:
- `frame::PLAYER_SPEED_UNITS_PER_TICK` is 30 (was a synthetic 4).
- The determinism script's golden hash moved to `0x0cb5_aa34_06e7_7722`.
- The headless no-input digests are unchanged.
- `--input-script forward:30` on `skinnr1` goes 362 units: the start clip's
  root motion carries him before the walk (`raziel-animation.md` §3c).
  `under1`'s scripts hold him at the start.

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
- Jumps are in "Facing in a jump" below, and falling off an edge after it.
- The model faces `player_facing`. It is drawn a quarter turn
  further, because the models look along their own `-y` and this angle's `0` is
  world `+x`.
- The camera is the one of `follow-camera.md`, also in headless runs.
- The first move snaps the facing to the input, because the start facing is
  UNKNOWN (the placed record has no rotation).
- The determinism script's golden hash moved to `0xfc7c_8e71_e00f_e5e1`.
- The headless digests are unchanged.

### Facing in a jump (CONFIRMED)

- **Running jump.** The move state's turning goes on through the crouch, the jump and the
  fall, with the same rate. He flies where he faces, so his way bends to the stick.
  Without the stick he goes on turning to where it last was.
- **Standing and high jump** (physics mode 4). He goes to the stick at once, but his body
  is drawn facing where he took off. That is his facing again when he lands or
  glides, and the camera takes it all the while. Ledges and walls are looked for where he goes.
- **The leap out of the water** is of the second kind, with `40` forward from the stick.

In the engine: `FrameState::turn_in_jump` and `flies_to`. In the fall after a glide he goes on turning
as in the glide.

**The button in a running jump.** Once it is let go, before or after he takes off, he gains `4`
units a frame, every frame, on top of his `83` (CONFIRMED). In the standing and the high jump it does nothing in
the air.

### Off an edge (CONFIRMED)

Falling off an edge is not a jump. As soon as nothing holds him:

- gravity pulls him, and he gains `4` forward a frame, from `0`;
- he **goes on with what he was doing**: walking he walks on in the air, with its full step, and the
  jump button is still a jump from the ground. While he crouches for it he does not go down;
- once he goes down faster than `32` a frame the **fall state** begins, with clip 36 (4 blend
  frames). His walk ends there, so of his speed only what he has gained is left: he drops almost
  straight down. In this state the jump button glides;
- in the fall he turns to the stick at the rate of a walk. When he stood still he does not turn.

After his first attack the limit is `96` and no longer `32`: leaving the attack state sets it, and
only making his object sets it back. So he then walks on for four frames more.

**The clip that starts a walk** is different. In its first 7 keys he ignores that nothing holds him, so he
does not go down at all. After them the limit is always `32`.

In the engine: `FrameState::goes_off_an_edge`. An attack or a use of his hands in the air goes on
to its end before the fall; which of them the original cuts short was not compared. In a level without any floor
none of this is done.

### The short jump (CONFIRMED)

When the button is let go before a standing jump takes off, its speed up is two thirds: `102` in
place of `154`. The high and the running jump have no such thing.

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
  `0`. The release waits until the opening clip (`16`) has played 13 frames
  after its 5 of blend, and does nothing if the button is held again by then.
- **Landing:** the floor-contact message hands over to the fall state, which
  lands.

**Animation.**
- Entry plays clip `16`. When it ends, clip `18` loops.
- Clips `43` / `44` lean right / left while the turn difference is non-zero, and then `18` again.

**The sneak button** slows the glide (CONFIRMED), once the opening clip is over: in 4 frames the
forward speed goes to `24`, and back to `52` when it is let go. He sinks as before. Clip `17`
loops meanwhile. Not done: as he leaves a glide the six bones of his wings follow the next clip late, over 3, 6
and 9 frames.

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
  - The move state ignores the crouch press itself, but while the button is held
    he walks crouched (`raziel-animation.md` §3d).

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
- `InputButton::Crouch`: window key `Ctrl`, script name `crouch`.
- `JumpKind::High { moving }`. Holding crouch on the ground does not stop
  walking.
- The crouch state itself (its clips, and standing up when the stick is
  pushed) is not reproduced. The engine treats "crouch held and jump pressed
  while standing" as the crouch-state high jump.

## 5e. Clips of the jump states

The crouch, take-off, fall and glide clips are listed in
`raziel-animation.md` §4a. They follow these states (presentation only; the
digests do not change).

## 5f. The crouch state (CONFIRMED)

**Entry.** A crouch press (`0x80000008`) in the idle state enters the crouch
state through the shared handler. The move state ignores the press (§5d). On
entry the crouch state:
- selects physics mode 0 (no push, no turn);
- sets jump mode `0x40`;
- plays clip `3` once with 3 interpolation frames, and when it ends clip `4`
  looping with 8. With something in his hand, both come from the groups `+0x240` and
  `+0x260` of `raziel-animation.md`.
- From a crouched walk, whose entry has no argument, he goes to clip `4` at once.

**Every frame.** If the crouch button is no longer held, the state queues its
own release message.

**Exits:**
- **Release** (`0x20000008`): back to the previous state (idle). The engine's
  motion map plays the idle switch (`0`, 3).
- **Stick** (`0x10000000`): the move state with 3 blend frames, where the
  button still held makes him walk crouched (`raziel-animation.md` §3d).
- **Jump press:** the high jump (§5d).
- Leaving the ground ends it in the engine (the fall state takes over).

**In the engine:** `player_crouching` in stage 9, and `FrameState::sink` with
`player_sinks` for clip `3`. `player_clip` names clip `4` after it. The digests are unchanged.

## 5g. The ground probe (CONFIRMED)

Every state whose physics flags include bit `0x8` looks for a floor each frame,
along a vertical segment through Raziel's origin:

| | Distance from the feet |
|---|---|
| top | height of bone 1 over bone 0 (317 units in the rest pose) |
| bottom | `128`, or the distance moved vertically this frame if larger (64 in a debug fly mode) |

- A floor in that range grounds him and moves him onto it: down by any amount,
  up by at most `128` per frame.
- Without one he leaves the ground and the fall starts.
- A surface only holds him when its normal's up component is at least
  `0xb50 / 0x1000` (45 degrees); steeper ones make him slide. Scripts change that
  number (`player.6C`, [event runtime](event-runtime.md)).
- The **jump state** clears the bit, so nothing pulls him down at take-off. The
  fall state sets it again.

This is why shipped start positions work: the `raziel` records sit up to 99
units under their floor. With a 4-unit tolerance he fell forever in 34 of the
325 units that place him, and reached a lower storey in 3 more.

**In the engine:** `GroundProbe` in `engine::collision`. The top uses the rest
pose. Surfaces above the feet must face up, so a ceiling never counts.
A floor holds him from its front only, so he does not stand on the back of a ceiling.
A jump has no probe, so the ground that rose over it in one tick lifts it
(`CollisionMesh::risen_ground`). Without it the slope before him counted as a ceiling:
it ended every running jump uphill, and he fell under the slope.
**Slides.** Slopes over 45 degrees slide him down (CONFIRMED). It is a state of its own:

- He starts from rest and falls with a gravity of 16. Each frame he is moved by that speed,
  or by 48 if it is less, straight down and then flattened onto the slope. On a slope of angle
  `a` the 48 are `48 sin a` along it, `48 sin a cos a` seen from above.
- On entering he turns to the way down with clip `73`, or, if that is a quarter turn or
  more behind him, away from it with clip `77`. Both loop, with a blend of 6.
- He hears no button until he is off the slope: he stands on the first floor that is less
  steep, or falls on where the floor ends.
- When the first 48 already put him on a floor that he can stand on, he is only moved there: no
  slide begins.
- It has a sound ([sounds](sounds.md) §5).

In the engine it is `FrameState::tick_slide`. A scene, or something he was already doing with his
hands, goes on there; the slope takes him along with the 48. The original does that too: it moves
him first, and the state he is in then takes the slide or does not. Scenes, swimming, ledges and
sucking souls do not; which of his other acts do was not compared one by one.

Faces over 60 degrees are walls here; the original has no such limit, every face that points up at
all slides him. When he comes down on one, his feet slide along it to the floor at its foot
(`CollisionMesh::slid_off`), at the speed he falls with, and he is in the slide state as on any
slope. Without
it he went through the raised middle of `stone11`. `tower11` has a two-sided
sheet 161 units over its start and Raziel is lifted onto it; whether the
original skips such faces is UNKNOWN.

**Edges (CONFIRMED).** While he slides he takes hold of ledges and of walls he can climb, as in a
fall.

The vertical line is tested in his own unit first. When nothing is there, every
other loaded unit is tried, except those behind a warp gate. **In the engine:**
the floors of the units around him, up to 512 units away, hold him where his
own unit has none (`FrameState::tell_floors_beyond`). Without it he fell through the
slanted doorway between `litrndb1` and `litein1`, whose floors do not meet.

## 5h. Rising air (CONFIRMED, its end INFERRED)

An `updraft` is a column of air that carries him up while he glides. Its physical
record is of family 4 with type bit `0x100`, and the model has 13 of them, `0x14` bytes
each. The placed parameter `0x13` picks one (none: the first).

| Record | Field |
|---|---|
| `+0x08` | push, 4 or 8 |
| `+0x0A` | radius |
| `+0x0C` | how much of the push weakens toward the side (of `0x1000`); the rest weakens toward the top |
| `+0x0E` | speed over which it does not push, 100 or 192 per frame |
| `+0x10` | height over the object |

- It works while he is over the object's origin, inside the radius and under the height, and
  the scripts have not hidden it.
- Toward the top the push is `push * (1 - above / height)`, toward the side
  `push * (1 - away / radius)`; the two are mixed by `+0x0C`.
- Only the glide state listens to it. Each frame the push becomes a vertical acceleration of
  its own. It then loses `4 / 0x1000`, rounded down, so it dies in a few frames.
- In the column his forward speed is `52` with the stick held and `0` without it: he
  hangs in place, and goes up and down around the top.
- Out of it, the vertical speed goes to `-24` in 10 frames, and the forward speed to 52 or 0
  by the stick at that moment. What is left of the push and the rounding of the tenths stay in
  his speed: he sinks a little slower than before, and out of the low part of a strong column he
  may hardly sink at all (from the rules as read; not compared with the running original).

Eleven are placed (`tools/py/updrafts.py`): three in `cathy36`, two in `cathy8`, one each in
`cathy15`, `cathy19`, `cathy33` and `oracle13`, and three in `htorm1`
([gas-and-steam-rooms](gas-and-steam-rooms.md)).

**In the engine:** `engine::updraft`. A frame is two ticks; the ten frames of the way
back are counted so too. That the original counts them in frames at 60 pictures a second was
not checked. Its dust (`dusta`) is an object of its own.

## 6. Not reproduced / UNKNOWN

- **Ground speed and turning** are now the original's (§5, §5b). There
  is no state for turning round: walking he only turns faster when there is more to turn.
- **Other moves.** Swimming is in `swimming.md`, hanging from ledges in `ledges.md` and climbing
  walls in `wall-climbing.md`.
- **Body against walls.** His two body spheres meet them where the clip of his legs has
  them (§7). On the ground only the part of the push along the ground counts.
- **Message order.** Whether take-off lands on the 16th or the 17th tick
  depends on the order of the animation and state passes within a frame
  (INFERRED: the 16th).

## 7. His body (CONFIRMED data, simplified use)

His model has two body spheres on bone 1 (`player-combat.md` §4). At rest, with
the bone 317 units over the feet, they make a body of:

| | Units |
|---|---|
| radius | 108 |
| lower end | 212 over the feet |
| upper end | 515 over the feet |

At rest walls that end under 212 do not touch him and the ground probe lifts him onto
what is behind them, so he walks up kerbs and steps. Ceilings stop him at 515.

**The clip moves them** (CONFIRMED): walls, closed doors, blocks and the walls of the next units
push each sphere out as they do those of monsters (`engine-collision.md`), from where the clip
had it in the tick before to where it has it now, also when he only turns or sways. Running he
stops a bit farther from a wall, and crouching he fits under more. `FrameState::body_swept` is that,
and `top` is what the ceilings stop. In the air floors and ceilings push too, up and down,
so he does not drop into a wall whose top he just clears.

Ours, where the search for the ground of the original does more than the engine's:

- Walls that lean far back (upward part of the normal from 0.3 to 0.5) and end over 212 also
  stop a sphere of 108 at his feet. His body would let the feet under them, where there is no
  floor (`cathy47`).
- The walls are asked up to 4 times in a step. If they do not agree, in a corner narrower than he
  is, he stays where he was (behind the pillar of `stone5`). The original asks once a frame.

Without the clips on disk the resting cylinder (`engine::collision::Body`) stops him.

**Falls out of a level.** Nothing lies under the floors of a unit. When he is
2000 units under the lowest point of its walls and floors, the engine puts him
back where he last stood, unless a floor of the next unit lies under him: that of `fire6` is 3800
under `fire7`. This is ours: what the original does is UNKNOWN. A
headless run prints `raziel fell out=N`.

It has to be the lowest point and not the lowest floor. In `cathy15` a scene
lets go of him far under the last floor, to fall on through the doorway at the
bottom of the shaft to `cathy8`. In `cliff1` a script kills him under its last
marker, deep in the chasm.

Where two units meet, a wall that leans may go on in the next one. Its faces make
him slide too, when he comes to them from the front (`stone2` to `stone1`).

`tools/py/roam_levels.py` walks him at random through every level to find such
places. With seeds 1 and 2 and 900 ticks these are left, and none is reached so in the game:

| Level | Why he falls |
|---|---|
| `huba14` | `huba10` hides the whole unit until its bridge is down, and the walk starts inside it |
| `skinnr11` | its doorway leads to the lower storey of `skinnr1`, which is hidden until its switch is pulled; there is no other way to `skinnr11` |
| `chrono19` | the stage of the scene with Moebius: a flat floor without walls |

With the bridge down and the switch pulled, the same walks in `huba14` and `skinnr11` have none.
