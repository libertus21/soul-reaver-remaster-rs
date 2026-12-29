# Vampires that swim

The rules of `aluka` (kind `0x82`) in the water, read in the original (CONFIRMED) unless it says otherwise.
Code: `src/engine/monster_swim.rs`. On dry land it is a vampire like the others.

## 1. In the water

It is in the water while its middle is under the surface, 450 above its feet (400 for the youngest, variant 0).
There that middle is its place, and the whole body turns about it: it swims belly down, head first.
Times are per frame of 1/30 s, angles in 4096ths of a turn.

| State | In the water |
|---|---|
| 18 | falls in, no faster than 20 a frame, and lies down at 103 a frame; under its limit and level, it hunts (1) |
| 2 | floats; at each end of the clip, 1 in 3 begins to roam (5) |
| 5 | swims to random places around its first one, the next one from 640 on; 163 in 32768 a frame floats again |
| 1 | hunts (§3) |
| 6 | bites (§4) |
| 28 | spits (§4) |
| 8 | drinks: stops first |

A blow, a daze, a fire and its death have clips of their own there. After a grab (24, 25) it hunts at once.
In 1, 5 and 6, a line 400 ahead that meets anything sends it to state 5, so near walls it changes often
between 1 and 5.

## 2. Its numbers

The record at `+4` of its kind's data (`monster-params.md`):

| At | Value | Is |
|---|---|---|
| `0x00` | 30 | patience, × 990 ms |
| `0x02`, `0x04`, `0x06` | 30, 53, 20 | speed near, far and biting |
| `0x08`, `0x34` | 50, 1280 | how deep it stays under the surface, at night and by day |
| `0x0A` | 1920 | far |
| `0x0C` | 1500 | the ring it swims around him |
| `0x0E` | 2000 | how far it roams, without a command 4 |
| `0x12` | 400 | bites from |
| `0x14` | 300 | aims this much above him |
| `0x18`, `0x1A`, `0x1C` | 8, 8, 5 | how quickly turn, pitch and speed follow |
| `0x1E`..`0x24` | 40, 137, 40, 40 | turn a frame: near, far, biting, spitting |
| `0x26`..`0x2C` | 20, 68, 20, 20 | pitch a frame, the same |
| `0x32` | 7 | the frame in which it spits |

The clips are a list at `+8`. The deeper limit counts only in units with the sun (`daytime.md`), and it
moves from one to the other through dawn and dusk.

## 3. The hunt

- **Far**, it swims fast along the way of the planner (`path-planner.md`), whose lines may cross water here.
  A grown one does the same when he is out of the water and it is not day.
- **Near**, it goes round him on the ring, a place about 36° ahead, and 640 or 320 short of a wall.
  Now and then it turns the other way.
- It **goes to bite** when he is in front of it (45°), it sees him, the place 300 above him is under its
  limit, and he looks its way (45°) or its patience is over.

By day the limit is 1280 deep, so he is safe near the surface; at night he is not.

## 4. Bite and spit

- Within 400 it plays its bite. It strikes with the **first** strike sphere of the model, in the frames of
  the last attack of its list, for that attack's damage. Then it goes round him again.
- A **young** one spits at him when he is out of the water, not by day, once its patience is nearly over
  (5 s before): it stands upright in the water, turns to him, and the bolt leaves in frame 7.

## 5. Measured in the engine

`aluka27` and `aluka3`, one minute, with Raziel still in the water at 23:00: they bite him one to four times,
for 25 of his 200 (12.5 the young one). At noon, with Raziel near the surface of `aluka27`, none does. The one
that hides in an egg of `aluka3` (`monster-lurk.md`) falls in, follows him and bites too.

## Limits

- Leaping out of the water and back in needs a mark with `0x4000`. Of the units with an `aluka` only `tower6`
  has one. Not modelled.
- It does not keep 640 away from the others of its kind.
- What pushes it on land when it is hit does not move it in the water.
- That the ground stops its body is ours; the original only looks ahead.
