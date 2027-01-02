# Water

Status: the water height and the deep-water rule are **CONFIRMED** from the
binary's swim check and its call; the meaning of a zero height and the
ability bits are read from the KAIN2 decompilation (Gh0stBlade/KAIN2,
`STREAM.C`, `PHYSICS.C`, `RAZIEL/RAZLIB.C`, `RAZIEL/SWIM.C`). Swimming itself
is not reproduced.

## 1. The water of a unit

Each unit has a single water surface, one height for the whole unit.

| Where | What |
|---|---|
| unit header `+0x38` (`waterZLevel`) | the height of the surface |
| face byte `+6`, bit `0x08` | a face of the water surface |

- A non-zero header word is the height.
- `0` means the game works the height out when the unit loads:
  - the first water face whose three corners are at one height gives it;
  - the game then adds the z of the first terrain group's global offset,
    which is `0` in every shipped unit;
  - a unit flag (`unitFlags & 1`, file `+0xCC`) makes the whole unit water
    instead (`0x7FFF`), before any face is looked at. 25 units have it, the
    tunnels and shafts between drowned rooms: `aluka7` to `aluka12`, `aluka21`,
    `aluka33`, `aluka40`, `aluka46`, `conectg1` to `conectg5`, `cathy71` to
    `cathy73`, `cityout2`, `fire1`, `out8`, `out9`, `out16`, `tower4` and
    `tower5`. None of them has a face of water.
- With neither, the unit has no water (`-32767`).
- Census (`tools/py/water_levels.py`): 76 of the 375 archive units have
  water. In 12 of them the height is stored; `aluka3` and `out11` store a
  height and have no water faces. In 39 it comes from the faces, and 25
  are all water.
- While the world morphs (`morph_time != 1000`) the water is not reported.
  One instance flag inverts that test; Raziel does not carry it.

## 2. The depth check

Raziel's collision step runs the swim check each frame, while his control
flag `0x100` is set.

- The swim data it passes: **SwimDepth `256`**, **WadeDepth `416`**,
  **TreadDepth `112`**, plus "check depth" while he swims (mode bit 18).
- `Depth` is his **bone 1** (the pelvis, 317 above the root at rest)
  minus the water height. `WaterDepth` is his root minus the water height,
  or a line check down from the surface while he swims.
- The answer bits:
  - `0x80`: wading, `WaterDepth > -416`;
  - `0x40`: treading, `-112 < Depth < 0`;
  - **`0x10`: deep, `Depth < -256`**;
  - `0x20`: above the surface;
  - `0x100`/`0x200`: in or out of the water this frame. Each runs a list of the level's
    own commands (level header `+0xC4` and `+0xC8`, the same commands as other signals).
    11 units have them, and all but one are empty: `fill1`'s only name a light group. No
    splash comes from them (§6);
  - `0x400`/`0x800`: crossing the surface up, or down past the swim depth.

## 3. Deep water without the swim ability

On the deep bit, in the material realm (plane `1`) and without the swim
ability (ability bit `0x10`), the game sets his health to `100000`: one
bar. The material update then drains it below one bar on the next frame,
which forces the shift to spectral (`player-health.md` §2). That is the
same as the health running out: he comes out in spectral with the
"partial" health.

In the spectral realm the water does nothing to him.

With the ability he enters the swim state, with his own physics (damping
and the `RazielData` swim fields): `swimming.md`.

## 4. Scripts set the height

`unit.41 = height` writes the height of a unit's water, at once. Eight units use it, on
themselves or on the next one: `cliff1`, `cathy3`, `cityout1`, `aluka29`, `city9`,
`city19`, `city20` and `htorm1`; the height comes from a marker (`marker.05.08`, its z).
In `cityout1` the moat is at -2285 for who comes from `cityout2` or sets off signal 98,
and signal 99 takes it down to -6123. If the unit is not loaded the action waits for it.

## 5. In the engine

- `level::water_level` reads the height and `World.level.water` keeps it.
- `PlayerMoves.pelvis` is bone 1's height at rest, from the model.
- `EventRuntime::take_water` gives the height that a script has set.
- `FrameState::in_deep_water` runs the rule of §3 before the health update.
  `Health::drown` sets the one bar.
- Tests: `the_water_level_is_stored_or_read_from_a_level_water_face`,
  `deep_water_in_material_forces_the_shift`,
  `shallow_water_and_the_spectral_realm_do_nothing`.

## 6. What the water shows (CONFIRMED)

The pictures are of the object `waterfx`: model 0 is a ring, model 1 a larger ring
(120 to each side), and model 2 a bubble with three pictures, the records 1 to 3 after
that of its second face. A frame is 1/30 s.

**At the surface.** The game draws a line through whoever stands on the ground or falls,
and keeps the water face that it crosses (face attribute `8`), if nothing solid is before it:

| Who | From | To |
|---|---|---|
| Raziel | his bone 1 | `0x80` under his root, or as far as he fell in the frame |
| Raziel swimming | 112 over his bone 1 | 1664 under it |
| a monster not under water | 100 over its root, 400 in the air | 100 under it |

While there is one, in material and with no morph, each frame leaves a flat light there:
model 1, at full light, 8 frames, each time 7/8 of its size. Raziel on the ground leaves two,
because his state asks twice.

If his root went up or down more than 20 in that frame, there are also eight drops with each
light: sprite 0 of `particle`, light `40 40 40`, size `0x18`, 20 frames. They start 32 from the
middle and go 11 to 14 outward and 18 up, and fall by 2 a frame. The sound `1` plays at
Raziel, whoever splashed (pitch 0, volume 75, reach 3500), unless it still sounds.
A monster that goes under plays the same sound itself: pitch -200, volume 120, reach 10000.

**The bubbles.** Only Raziel has them. Each time, a bone leaves two: one where it was in the
last frame and one halfway to where it is.

| When | Bones | Times | Rises |
|---|---|---|---|
| his feet go under as he falls, once | 9, 13 | 4 | by itself |
| he begins to swim, once | 9, 13, 31, 41 | 1 | by itself |
| he sinks more than 96 in a frame | 32, 42, 8, 12 | 3 | by itself |
| the kick (clip 68), 300 to 1100 and to 3000 | 8, 12 | 1 and 2 | with the bone |
| the surface kick (clip 66), 100 to 800 | 32, 42, 8, 12 | 1 | with the bone |
| the dive (clip 64), 1200 to 2400 | 32, 42, 8, 12 | 1 | with the bone |
| he coils, for 5 frames | 32, 42, 8, 12 | 3 | by itself |
| the dart (clip 67), 100 to 1300 | 32, 42, 8, 12 | 6 | by itself |

The times of the clips are events of theirs (type 2, commands 5 and 6).

- *By itself*: 6 to 25 up a frame, 1 to 4 faster in each, until it goes 24 to 47; first
  scale 1.0 to 1.5. *With the bone*: up as fast as the bone went, at least 1; 0.75 to 0.81.
- Sideways it goes with the bone, up to 10 more or less, for 5 frames.
- Half its side is 13 times its scale, which loses 32 to 47 of 4096 a frame. Under 128 it is gone.
- Over the surface it is gone too. If its scale is more than half, it leaves a ring there:
  model 0, flat, 8 to each side and 8 more in each of 16 frames, from twice its light to none.

In the engine: `frame::wet` finds who goes through a surface, `Swim::breath` says when he
leaves bubbles, and `engine::ripples` has the lights and bubbles, which `flames` draws.
Tests: `the_surface_shows_who_goes_through_it`, `he_leaves_bubbles_when_his_clips_say`, and
those of `ripples`.

## Limits

- Depth is measured at bone 1's rest height, not the animated bone.
- Swimming and treading are in `swimming.md`.
- The bubbles and lights of §6 were not compared with a capture of the original.
- A monster's reach around the surface has two small additions in its record, not read here.
- The swim ability comes from `aluka6`'s script, or with the Lost Levels
  and the demo (`abilities.md`).
- He changes units where his bone 1 does, so a surface that is also the way into
  a dry unit holds him, and he goes through with the leap of a dart (`swimming.md`).
- A saved game does not keep the height that a script set.
- Scripts raise or lower the water with a part of the level
  ([terrain groups](terrain-groups.md)); how the original draws its surface
  meanwhile was not read.
