# Hanging from ledges

Status: the lines, the hang position and the hang state are **CONFIRMED**
from the binary's edge-grab check, the routine that places him on the
ledge, and the hang state. Names come from the KAIN2 decompilation
(Gh0stBlade/KAIN2, `PHYSICS.C`: `PhysicsCheckEdgeGrabbing`).

## 1. When

The edge-grab check runs in the states that set control flag `0x400`: the
jump, the fall and the glide. It does not run while he holds a weapon of
class 3. It needs no ability and works in both realms.

The fall that follows letting go of a ledge does not set the flag, so he
cannot take hold again before he lands. Climbing a wall uses the same check
(`wall-climbing.md` §3); a climbable face at the first line makes it a wall,
not a ledge.

## 2. The lines

All lines are in Raziel's frame (`-y` ahead, `+z` up from his root). The
check's data is `400, -256, 144, 0, -196, 498`.

1. `(0, 0, 544)` to `(0, -256, 544)` meets nothing: it is open above the
   ledge.
2. `(0, 0, 144)` to `(0, 0, 672)` meets nothing: nothing above him.
3. `(0, 0, 400)` to `(0, -256, 400)` meets a steep face (normal's up part
   under `0x800` of `0x1000`): the wall.
4. From 16 past that hit, the way he faces, a line from 144 above the hit down
   to the hit meets a level face (normal's up part over `0xB50`): the top.

A wall that leans over him will do in 3: its normal's up part is below zero. Neither
the wall nor the top may be marked:

| What it is of | The mark |
|---|---|
| the level | its texture's attribute `0x80`, or its terrain group's flag `0x8000` |
| the model of an object | bit `0x80` of the face's byte `+6` |
| a physical object (blocks and the like) | it moves: bit `0x1` of its state, which it has from the start, is off |

In the released levels 2355 faces of 12 units have the mark of the group: 1041 in `cityout1`,
501 in `oracle17`, 367 in `out5`, 124 in `cathy1`. One face, in `pillars10`, has that of the
texture. No object of the game has the mark on a face.

So the top must be between 400 and 544 over his root, within 256 ahead.

The lines meet the level he is in, then any other level that is loaded, and the
objects (CONFIRMED). So he can hang from the sill of a doorway above him, whose
floor is of the next level, and from the edge of a block.

## 3. Hanging

He stops, faces into the wall (along its normal), and is placed with the
check's last three numbers:
- his root goes **196** out from the wall's plane;
- and **498** under the top.

The hang state then plays:

| Clip | Blend | Mode | When |
|---|---|---|---|
| 7 | 3 | once | taking hold; from frame 4 when he was on his way down |
| 6 | 3 | loop | hanging; nothing on the third section |
| 8 | 2 | once | pulling up: its root goes 324 ahead and 511 up |

- Ahead and back are measured from his own facing, not from the camera: within
  `0x1FF` of it is ahead, up to `0x5FF` a side, the rest back. Walls he climbs
  and blocks he holds use the same split.
- **The stick ahead** (or a button with bit `1`) plays clip 8. When it
  ends he is idle on the top, or starting a walk if the stick is held.
  511 up from 498 under the top leaves him 13 over it, and the ground
  probe sets him down.
- **The stick back**, while hanging, lets go: clip 36 (4 blend frames,
  once) and the fall state.

**What he hangs from takes him along** when it is an object that moves.

**A hit does not knock him off** (CONFIRMED): the state drops the hit's message, and only his
health changes.

## 4. In the engine

- `climb::ledge` runs the four lines, over the level, what is solid in it,
  the closed doors, and the same of the levels around (`FrameState::grab_ledge_beyond`). It returns
  where he hangs, his facing, and what he hangs from. `climb::Hang` is the state.
- `PlayerMoves.ledges` holds clips 7, 6 and 8, and 7 from its frame 4.
- `FrameState::grab_ledge` runs after the vertical step of the jump, fall
  and glide, before the wall grab. `FrameState::tick_ledge` replaces the
  walk and the gravity while he hangs. The jump button pulls up too.
- After letting go he cannot take hold again until he stands; this is the
  same flag as for walls.
- Tests: `a_ledge_ahead_between_the_two_heights_is_hung_from`,
  `falling_by_a_ledge_hangs_from_it_and_pulls_up_onto_it`,
  `the_stick_back_lets_go_of_a_ledge`, `a_face_that_is_marked_is_not_taken_hold_of`,
  `a_wall_that_leans_over_him_has_a_ledge_and_a_slope_has_none`,
  `he_takes_hold_further_into_the_clip_when_he_falls`,
  `he_goes_with_what_he_hangs_from_and_not_from_a_block_that_moves`.

## Limits

- A thing of a level around that moves does not take him along.
