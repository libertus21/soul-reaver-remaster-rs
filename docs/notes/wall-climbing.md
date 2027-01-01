# Climbing walls

Status: the grab, the wall states, their clips and the lines they cast are
**CONFIRMED** from the binary (the edge-grab check, the wall grab and wall
idle states, the side check), with names from the KAIN2 decompilation
(Gh0stBlade/KAIN2, `PHYSICS.C`, `RAZIEL/SPIDER.C`). The ability grants of the
story are not decoded.

## 1. Climbable faces

| Where | What |
|---|---|
| face `+0x0A` | byte offset of its texture record (room record `+0x34` array, 12 bytes each) |
| texture record `+0x0A` | attribute word; **bit `0x200`**: Raziel can climb the face |

A trigger face (byte `+6` bit `0x40`) has a signal in that word, not a
texture. Census (`tools/py/climbable_walls.py`): 34 archive units have
climbable faces. The most are in `tower7` (228), `cathy38` (96) and
`soundg3` (64).

## 2. Who may climb

- The ability bit **`0x2`** (wall crawling). The script of `cathy55` gives
  it (`abilities.md`). The Lost Levels and the demo start with the fixed
  set `0x1FFFC7F`, which has it (and `0x10`, swimming).
- Only in the material realm, with no weapon of class 3 in hand, and only by
  the first section's state.
- The check runs in the states that set control flag `0x400`: the jump,
  the fall and the glide. Raziel takes hold of a wall by jumping or falling
  against it, not by walking into it.

## 3. Taking hold

Lines in Raziel's frame (`+x` his left, `-y` ahead, `+z` up from his root):

1. `(0, 0, 544)` to `(0, -256, 544)` must meet a climbable face first.
2. `(0, 0, 400)` to `(0, -256, 400)` must meet a climbable face that is
   steep (its normal's up part under `0x800` of `0x1000`).
3. Both side checks (§5) must pass, at `+128` and at `-128`.

He then turns to face the wall (along its normal), stops, and plays
**clip 75** (3 blend frames, once). When it ends he holds still with
**clip 76** (3 blend frames, loop). His third section plays nothing.

## 4. On the wall

A steering mode turns the stick into one of four moves. Each move is a
record of the walk record table (`block +0x1C`, §3c of
`raziel-animation.md`):

| Way | Record | Clip | Blend | Mode | Travel (root) |
|---|---|---|---|---|---|
| up | `+0xC8` | 104 | 3 | loop | 640 up in 70 ticks |
| down | `+0xD0` | 149 | 3 | loop | 654 down in 70 ticks |
| to his left | `+0xD8` | 145 | 3 | once | 208 to `+x` in 46 ticks |
| to his right | `+0xE0` | 146 | 3 | once | 208 to `-x` in 46 ticks |

The clip's root motion is what moves him. Before a move starts, and on
every tick of it, lines check that the wall goes on:

- **up**: `(0, 0, 160)` to `(0, -320, 160)` meets a climbable face;
- **down**: first `(0, 0, 0)` to `(0, 0, -320)`; any face there is ground,
  and he leaves the wall for the idle state. Otherwise
  `(0, 0, -320)` to `(0, -320, -320)` must meet a climbable face. When it
  meets nothing, the move may still start;
- **to a side** `s` (`+128` left, `-128` right): `(s, 0, 192)` to
  `(s, -320, 192)` and `(s, 0, 0)` to `(s, -320, 0)` both meet climbable
  faces.

The heights of these lines are over his **raised root**: on a wall the original puts his root 318
higher and his bone 1 as much lower, so his body stays (CONFIRMED). The line of `up` is so 478
over his feet, and that of `down` ends 2 under them. Those of §3 count from his feet.

When a check fails, or the stick is let go, he plays **clip 106** (3 blend
frames, once), then holds with clip 76. A side clip that ends goes back to
the hold as well.

**Following the wall** (CONFIRMED). In each frame, also while clip 75 plays:

1. A line `(0, 64, 0)` to `(0, -448, 0)`, from the raised root, finds the wall.
2. His whole body turns about that root until his back is along the wall's normal: to the side,
   and forward or back as the wall slopes.
3. He belongs 186 out from the hit, along the normal. When he is more than 10 away from there,
   he goes there, but only level: his height stays.
4. When the line `(0, 64, 160)` to `(0, -541, 160)` meets the wall too, and he is not at the top,
   his chest (bone 14) goes back by the angle between the two faces, a third of the way in each
   frame.
5. When neither line meets anything, he leaves the wall and falls.

The lines of this section, and the way the clip carries him, turn and lean with his body. In the
released levels most climbable faces are upright. Some lean, by up to 20 degrees in `tower1`,
`tower7`, `stone1` and `cathy8`, and in `cathy38`, `cathy5`, `cathy1` and others the wall turns by
5 to 10 degrees from one face to the next.

**The top.** Also in each frame, but not while clip 75 plays (CONFIRMED):

1. `(0, 64, 160)` to `(0, -541, 160)` meets any face;
2. from 32 past that point into the wall, a line from 64 over it down to it meets something: the
   top is there;
3. the line from 64 over the raised root to the upper end of that one meets nothing.

Then he hangs from the edge, put there by the lines of a ledge: the state of [ledges](ledges.md) §3, with its clip 7, and the stick
ahead pulls him up. So he needs no button to come over the top.

**Letting go** (CONFIRMED). The jump button lets go of the wall, and so does a blow:

- clip 35, no blend, once. He is thrown back at 80 a frame (`-2 × 40`), with no speed up or down,
  and gravity takes him;
- he faces again as he did when he took hold, and his body follows within 3 frames;
- while the clip plays he takes hold of nothing and does not glide. Then comes the fall state,
  which keeps the speed and can do both.

## 5. In the engine

- `level::RoomTriangles.climbable` holds the climbable faces, and
  `World.climbable` builds a mesh of them. `CollisionMesh::line_face`
  gives a line's first face and its normal.
- `climb.rs` has the lines (`grab`, `goes_on`, `side_clear`, `follow`), the `Climb` state and
  `Turn`, how his body is turned. `PlayerMoves.climbs` holds the clips and records.
- `FrameState::leaves_wall` lets go. `gaze::Tilt` is what the picture turns his root bone and his
  chest by; the tilt of a swimmer is drawn the same way.
- `FrameState::grab_wall` runs after the vertical step of the jump, fall
  and glide. `FrameState::tick_climb` replaces the walk and the gravity
  while he is on a wall.
- The abilities start at `0` in the archive units and at `0x1FFFC7F` in a
  loose (Lost Levels or demo) unit. With the swim bit, deep water no longer
  forces the shift (`water.md`).
- Tests: `a_climbable_wall_ahead_is_taken_hold_of_facing_it`,
  `the_wall_goes_on_up_down_and_to_the_sides_while_it_is_there`,
  `a_jump_at_a_climbable_wall_takes_hold_and_climbs_it`,
  `letting_go_or_a_blow_throws_him_back_from_the_wall`,
  `he_turns_with_a_wall_that_bends_and_leans`,
  `without_the_ability_or_in_spectral_he_does_not_take_hold`.

## Limits

- When he lands while clip 35 still plays, he is down at once; the original plays it to its end.
- He also climbs the walls of the units next to his (CONFIRMED that the lines ask every loaded
  unit).
- In the released levels he climbs once `cathy55`'s script has given the
  ability; a [saved game](saved-games.md) keeps it.
