# weather - snow, rain and the fog of scripts (2026-12-25)

What was read from the original's code is CONFIRMED unless it says otherwise. Ours is
`engine::weather`.

## 1. What scripts ask for

| Order | What it does |
|---|---|
| `game.58 = percent` | snow, from the next frame on. 20 levels use it, with 40 to 200 |
| `game.59 = percent` | rain. 30 levels, with 50 to 200 |
| `unit.70 = distance`, `unit.71 = distance` | how far and how near the fog of a unit is. `cathy48`, `cathy55`, `chrono1`, `htorm1`, `skinnr5` |

Snow and rain belong to the whole game, not to a unit: they go on until a script says
another number. So the levels inside set both to 0. Dying does too.

## 2. Snow

One flake at most begins in a frame (1/30 s), and only when the world is in the material
realm or on its way there. The chance of it is `percent × 15.36 × width / 512` in 2048,
where `width` is the picture's in pixels.

A flake falls 13 to 16 a frame and lives 150 frames. The wind takes it along with a part
of its strength by chance, from half to all. It is sprite 1 of the object `particle`,
half a side of 5, with twice its light. Nothing stops it: floors only hide it.

## 3. Rain

- `width / 512` drops can begin in a frame, each with a chance of `percent × 10.24` in 1024.
  At 100 it is all of them.
- When it starts to rain the chance grows for 128 frames. While he shifts it goes with the
  weight of the material side. In the spectral realm it does not rain.
- A drop falls 112 to 136 a frame and lives 20 frames, or until it reaches the water of the
  unit. It is a line as long as its way in a frame: `40 40 40` where it goes, and black
  behind.

## 4. Where they begin

A place by chance before the camera, as deep as 4095, as high as the picture and twice as
wide, in level units for pixels. From there it goes back along its speed to the first side of
the box that holds the near corner at one side and the far corner at the other. So what
begins outside goes through what the camera sees.

## 5. The wind

One for all. Its strength changes by up to 3 a frame between 40 and 80. Its direction changes
by up to 7 between `0x300` and `0x500` of 4096, so it always blows to about +y.

## 6. The fog

An order sets the distance at once. The fog of a picture goes to the one the unit should
have by 500 a frame. In the material realm the original works that one out again in every
frame, from the unit and the hour, so the fog of a script goes back in a few frames. In the
spectral realm nothing does, and it stays until he shifts.

## In the engine

`weather::Air` has the orders. It is part of what the scripts of all units share
(`event_runtime::stage`) and is not saved. `weather::Weather` has the drops and the flakes
and only the window has it, so the simulation and its digests do not change. A run without a
window prints the orders in its `realm` line.

## Limits

- The original adds a speed of the camera to the drops. What sets it was not found, and
  it is 0 here.
- Two effects of objects (types 10 and 11) also set snow and rain. No object starts with
  them, and clips that ask for them were not looked for.
- The fog of a unit seen through a doorway is the one of the player's unit, as before.
- Not compared with a capture of the original.
