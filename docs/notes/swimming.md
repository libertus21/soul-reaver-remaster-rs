# Swimming

Status: the states, their clips, the physics and the tuning are
**CONFIRMED** from the binary's swim states and Raziel's data block. They
are checked against the KAIN2 decompilation. How his tilt turns his body
is **INFERRED**: see §4.

Raziel swims with the swim ability (`0x10`, `abilities.md`) in the
material realm. Without it, deep water forces the shift (`water.md`).

## 1. The water checks

Each frame his collision step measures the water at bone 1 (the pelvis).
It uses SwimDepth `256`, WadeDepth `416` and TreadDepth `112`.

| Bit | When |
|---|---|
| `0x10` | bone 1 deeper than SwimDepth: deep water |
| `0x40` | bone 1 less than TreadDepth under the surface: at the surface |
| `0x20` | bone 1 above the surface |
| `0x80` | the floor is less than WadeDepth under the surface: he can stand |

While he swims, the floor is found with a line from TreadDepth above bone
1 down to four WadeDepths under it. No floor on that line counts as the
line's end.

## 2. The tuning

These are most of the 23 swim words, from `+0x44` of the player data
block. Speeds are units per 1/30 s frame.

| Word | Name | Value |
|---|---|---|
| 0 | fall damping | 320 |
| 1, 2 | the rocking of the water: step, strength | 24, 8 |
| 3 | under: deceleration | 2 |
| 4, 5 | under: kick velocity, acceleration | 48, 8 |
| 6, 7 | under: swim velocity, its deceleration | 36, 3 |
| 9, 10, 11 | coil: velocity, deceleration in, out | -65, 24, 5 |
| 12, 13, 14 | dart (shot): velocity, acceleration in, out | 150, 40, 3 |
| 15, 16, 17 | surface: velocity, acceleration in, out | 24, 8, 2 |
| 18, 19 | surface kick and dive: velocity, acceleration | 54, 24 |
| 20, 21 | surface: least and most tilt | 256, 512 |
| 22 | surface: kick deceleration | 3 |

Word 8 (2560) is how fast he goes with the sneak button, of 4096.

## 3. The states

**Going in.** The fall into deep water is damped:

- every axis's acceleration becomes `-(velocity * 320) >> 12`;
- each velocity stops when it reaches zero.

A fall slower than 13 a frame would give no acceleration and never stop. There he always falls by 16
at least. Here half a frame gives 8, so the least acceleration is 1.

When he no longer falls, the swim state starts. His tilt starts at `0`.

**Under water.**

- The water rocks him up and down, in this state only (not at the surface, in a dive nor in a
  coil). Each 1/30 s frame:
  - an angle that begins at 0 goes on by 24, of 4096 for a whole turn: 5.7 s;
  - `far = depth of bone 1 * 8 / 3072`, a whole number, with 3072 as the deepest that counts;
  - he goes up by `cos(angle) * far`, a whole number too. So less than 384 under the surface he
    does not move, and from 3072 on he sways about 400 in all.
- He floats with clip 63 (the head plays 61), blend 16.
- A jump press is a kick:
  - speed toward 48 at 8 a frame;
  - clip 68 (loop, blend 5).
- At the kick's alarm (time 1500) the speed goes:
  - toward 36 at 3 a frame with the button held;
  - toward 0 at 2 a frame without it.
- A press during the kick queues one more kick, given when the clip loops.
- When the kick's clip loops with no kick queued:
  - with the button held, the stroke follows: clip 60, blend 12;
  - without it, he floats again (clip 63, blend 8) and slows at 2.
- The stroke ends at a loop without the button: he floats and slows.
- He moves along his body at that speed (physics mode 5).
- The stick steers (`SteerSwim`):
  - each 1/30 s frame it turns him 32 by the sine of its angle;
  - it tilts him 48 by the cosine;
  - the tilt stays in `0..0x800`.
  - Forward tilts him head down; right turns him to the right.
- Rising with bone 1 at the surface starts the surface state.
- Bone 1 above the water is the fall state (clip 35).

- The sneak button slows him to word 8 of 4096, 62 %: his clips at once, and his speed from
  the next kick, stroke or coil on. Letting go under water ends it, and so does floating
  again after the surface or a coil; at the surface it stays as it was.

**At the surface.**

- He treads with clip 61 (blend 9).
- His tilt starts at 128 and stays between 256 and 512.
- Bone 1 is held 96 under the water. His speed carries him only along the
  water (physics mode 6).
- A jump press is a surface kick:
  - speed toward 24 at 8;
  - clip 66 (loop, blend 5);
  - while the clip's event bit 1 is set (time 500 to 600), speed goes
    toward 54 at 24.
- At the kick clip's loop:
  - a queued kick repeats it;
  - with the button held, the stroke follows: clip 62, blend 3;
  - without it, he treads and slows at 3.
- The stroke ends at a loop without the button: he treads and slows at 2.
- Where the floor comes within WadeDepth, the idle state takes him: he
  stands.

**The dive.**

- At the surface, forward with the jump button held dives:
  - clip 64 (once, blend 3);
  - speed toward 54 at 24.
- Clip 64's own events set bits 0 and 1 at time 200 and clear bit 1 at
  1200.
- Every frame of the dive he sinks 16.
- With bit 0 set, he tilts `0x30` a frame while bit 1 is set or forward
  is held.
- His speed carries him only along the water until his tilt is past level
  (`0x400`). After that it moves him along his body.
- At the clip's end:
  - with the button held, the next state kicks at once;
  - at the surface he treads again;
  - otherwise he swims.
- Where the floor comes within WadeDepth, he stands.

**The coil and the dart.**

- Under water, the crouch button coils him once the clip is past its
  second frame (time 200):
  - clip 65 (loop, blend 9);
  - speed toward -65 at 24: he draws back. At -65 it slows to 0 at 5.
- A jump press darts:
  - clip 67 (once, blend 3);
  - at its alarm (time 300) speed goes toward 150 at 40;
  - at 150 it slows to 0 at 3.
- Letting go of crouch before a dart, or the dart's end, ends the coil:
  - he treads at the surface, otherwise he floats;
  - speed slows to 0 at 3.
- Out of the water while coiled or darting, he leaps:
  - gravity, with 21 forward and 195 up;
  - clip 35, and the jump state.

**Into another unit.** Where bone 1 crosses the doorway he goes on from the same place, as
everywhere ([level format](../level-format.md)). In a unit without water he is over it, whatever his
height: he leaps or falls. So he comes out of the pool of `tower6` into `tower7`, whose doorway is
the surface.

## 3b. What he does with his hands (CONFIRMED unless marked)

| Button | Under water, also while he sinks | At the surface | Dive, coil |
|---|---|---|---|
| throw | aims, and throws when it is let go | nothing | nothing |
| suck souls | sucks, and his legs swim on | nothing | ends it |
| glyphs | the ring, where only the shift works | the same | nothing |
| look | looks around, and swims on | the same | nothing |
| action, attack | nothing | nothing | nothing |

**The throw.** A weapon, the force bolt or that of the Soul Reaver, each with its record
(`look.md` §3).

- He hangs where he is: neither his speed nor the water moves him.
- His legs play clip 63 (blend 16) and his head 61 (blend 3). Only his chest plays the clips of
  the throw.
- The camera goes to his shoulder by itself, without the look button, and he aims by hand. His
  body turns to lie as the camera looked: upright when it looked level, at most straight
  down or up (`0x400`). Which sign is down is INFERRED.
- The limits of the aim count from there, and what he throws goes where the camera looks.
  With a staff or a torch the camera looks `0xB8` (16°) higher than his chest (record `+0x1C`).
- Crouching gives up a weapon. A bolt he cannot give up, on the ground neither.
- At the end he has the tilt of before and floats.

**The souls.** Only his chest plays the clips of `souls.md` §3, so he can kick and steer
meanwhile. The surface, a dive and a coil end it. The ring does not open during it.

**The ring.** He floats while it is open, and after it: also at the surface, where he has to come
up again.

## 4. His tilt (INFERRED)

The original turns bone 1 with a rotation controller by the tilt. It moves
him along bone 1's z axis. Here the whole body turns about bone 1:

- `0` is upright;
- `0x400` is level, head forward;
- `0x800` is head down.

He moves along that axis.

## 5. The camera

The swim states switch the follow camera into the water. In the binary it
is a camera flag (`0x10000`).

- Going in (`CAMERA_ChangeToUnderWater`):
  - its distance becomes 1600;
  - it looks at his bone 1;
  - it follows him up and down as it does across;
  - it no longer goes round behind him on its own when he stands still.
- Under water and at the surface it goes behind him: the angle it wants by `0x40` a frame,
  and after that by a sixteenth of what is left, `8` to `0x20` a frame, or `0x40` when a
  quarter turn is left and nothing is beside it. The player cannot turn it.
- Its tilt follows his (`CAMERA_FollowPlayerTilt`; KAIN2 has it only as a
  stub, the binary has its body):
  - under water it goes to `his tilt - 0x380`;
  - at the surface it goes to `0xAB` (looking down);
  - it moves a sixteenth of what is left a frame, at most `0x20`;
  - under water the eye is not let higher than `0xA0` under the surface.
- Coming out (`CAMERA_ChangeToOutOfWater`): its distance and tilt go back.
- How the tilt's sign and zero match the engine's camera is INFERRED: level
  swimming looks down `0x80`, a dive looks down along him, rising looks up.
- Tests: `in_the_water_it_comes_nearer_and_tilts_with_him`,
  `under_water_the_eye_stays_under_the_surface`.

## 6. In the engine

- `PlayerMoves.swims` holds the tuning and the seven clips.
- `swim::Swim` is the state; `Swim::tick` runs one tick and says whether he
  swims on, falls or stands.
  - Velocities are kept in 1/4096 units, so the half frames of the 60 Hz
    tick add up.
- `FrameState::tick_swim`:
  - takes him in;
  - places his root below his tilted bone 1;
  - tilts the model with him (`player_tilt`, drawn by his root bone);
  - hands him to the fall or the idle state.
- Tests:
  - `the_water_damps_his_fall_then_he_floats`;
  - `a_kick_takes_him_along_his_body`;
  - `forward_tilts_him_head_down_and_right_turns_him`;
  - `rising_near_the_surface_he_treads_and_over_a_shallow_floor_he_stands`;
  - `with_the_ability_he_swims_up_to_the_surface`;
  - `forward_with_the_button_held_dives_from_the_surface`;
  - `a_coil_and_a_dart_shoot_him_along_his_body`;
  - `a_dart_out_of_the_water_is_a_leap`;
  - `the_surface_kick_pushes_at_its_event`;
  - `with_the_sneak_button_he_swims_slower`;
  - `under_water_he_aims_as_his_camera_looks_and_throws_from_where_he_hangs`;
  - `his_legs_swim_on_while_he_sucks_souls`;
  - `he_looks_around_as_he_swims`;
  - `however_slowly_he_falls_in_he_comes_to_a_stop`;
  - `in_a_unit_without_water_he_falls_or_leaps`;
  - `at_a_surface_between_two_units_he_stays_till_he_leaps`.
- Headless:
  - `lost:aluka13`: walking into the pool, he sinks, kicks up, treads and
    swims along the surface.
  - `e3:aluka3`: he starts under water and swims along his tilt.
  - `lost:aluka13`: a coil draws him down, a dart shoots him up and out of
    the water, and he falls back in.

## With something in his hand

CONFIRMED in the binary:

- He swims with a weapon in his hand, and it stays there. A torch goes out.
- With one of class 3 (urns, boulders) he does not swim. On the bottom
  his clips go at half their speed, and his walk takes him as far as ever. Here only the clip of
  his walk does.
- He can throw it from the water (§3b).
- The action button does nothing while he swims: he cannot pick anything up.

Tried headless from `fire2` with a torch: he swims up, leaps out into `fire3`, opens its
door and reaches `fire5` with the torch still in his hand, and out.

## Limits

- With the sneak button his hands go as fast as ever while he sucks souls.
- What he throws leaves from his hand without the bend of his chest, as on the ground.
- The original does not colour the picture under water. The levels have a fog for it
  (`level-format.md` §3), which its code never reads, and only the camera, the bodies, the
  bubbles and the monsters ask for the height of the water. The bubbles and the splashes are in
  `water.md` §6.
- His body is the two spheres of `player-physics.md` §7, tilted with him about bone 1, as they
  are at rest: the clip does not move them here. What they run into pushes him along it, the
  level, the next units, doors and blocks alike.
- The kick's alarm is counted from the clip's start, after its blend.
- The swim state does not end when the realm changes in the original (it
  cannot shift there); here leaving material drops him into the fall
  state.
