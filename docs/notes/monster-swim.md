# Vampires that swim

The rules of `aluka` (kind `0x82`) in the water, read in the original (CONFIRMED) unless it says otherwise.
Code: `src/engine/monster_swim.rs`, and `src/engine/monster_vault.rs` for the leaps. On dry land it is a vampire like the others.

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

- **Senses.** In the water it feels him within 12000, also behind it and behind walls. On land it has only the
  senses of the others.
- **The sun** does not reach it there, but by full day above its limit (§2).
- **Blows.** A push moves it, but after the first frame no faster than 20 a frame, while it is slowed as on land:
  so it rocks back a little. A bolt does `0x4000` of damage (4 health), whatever its kind but fire, and a
  thrown weapon twice as much as on land.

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
| `0x33` | 11 | frames of its clip before it leaps off the shore |
| `0x36` | 3000 | × 4: in the water it feels who is this near |

The clips are a list at `+8`. The deeper limit counts only in units with the sun (`daytime.md`), and it
moves from one to the other through dawn and dusk.

## 3. The hunt

- **Far**, it swims fast along the way of the planner (`path-planner.md`), whose lines may cross water here.
  A grown one does the same when he is out of the water and it is not day.
- **Near**, it goes round him on the ring, a place about 36° ahead, and 640 or 320 short of a wall.
  Now and then it turns the other way, and also when another of its kind comes nearer than 640.
- It **goes to bite** when he is in front of it (45°), it sees him, the place 300 above him is under its
  limit, and he looks its way (45°) or its patience is over.

By day the limit is 1280 deep, so he is safe near the surface; at night he is not.

## 4. Bite and spit

- Within 400 it plays its bite. It strikes with the **first** strike sphere of the model, in the frames of
  the last attack of its list, for that attack's damage. Then it goes round him again.
- A **young** one spits at him when he is out of the water, not by day, once its patience is nearly over
  (5 s before): it stands upright in the water, turns to him, and the bolt leaves in frame 7.

## 5. Leaps

A swimmer leaps at him out of the water, and from the shore into it. The way comes from the planner: one that leads
it from water to a floor, or back, goes over an arc (`path-planner.md` §2). No mark is needed: the start and the
end of a path are tried with each other first, so it leaps wherever the arc to him is free.

**Out**, only a grown one, and not by day:

1. It stops, gets upright in the water and turns to the place.
2. It leaps with clip 4 of its list, in state 1.
3. It comes down as after a throw (state 20), without a wound, and hunts on land.

**In**, any of them: it turns to the place, plays clip 6, and 11 frames later it leaps. It goes under at up to 20 a
frame (state 18).

The speed of a leap, per frame, with 16 a frame² of gravity:

| | Up | Frames in the air |
|---|---|---|
| out | `sqrt(32 × (rise + 640))` | up / 16 + 8.94 |
| in | 143 | `sqrt(32 × (drop + 640))` / 16 + 8.94 |

Across it goes the whole way in those frames, however far. So it rises 640 over the higher end.
Into the water it goes only once it was out of it or has begun to fall.

**Where.** The original takes the height of the top of the arc for a height in Raziel's unit, though it is
the height over the other end. So with the water near zero, he is reached on shores up to about 290 high; where
the water is far under zero the arc is far above, and free unless something is over it; where it
is far over zero no leap is found. That is the original's fault, kept here.
The way is looked for from him back to it, so it is his end that counts: when he is deep in the water right behind the
edge, the arc runs under the shore, and it waits there.

On land it fights like the others: while he is within reach it stays on the shore, and it spits at him when he is off it.

## 6. Measured in the engine

`aluka27` and `aluka3`, one minute, with Raziel still in the water at 23:00: they bite him one to four times,
for 25 of his 200 (12.5 the young one). At noon, with Raziel near the surface of `aluka27`, none does. The one
that hides in an egg of `aluka3` (`monster-lurk.md`) falls in, follows him and bites too.

`aluka27` at 23:00, Raziel on the shore at 5440, 3520, 40: it swims 5500 to him, leaps 2900 and comes down next to him
five seconds after he is placed there, and strikes him. When he swims away it spits at him, leaps in after him and
hunts him to 3000 deep.

It swims through doorways too. From `aluka3` it follows him into `aluka7`, which is all water ([water](water.md)). In a unit
without water it stands up on the floor: that is looked for from its middle, since its feet were under it. In the water it does not ask whether it
may be in a unit (command 14). On land it does, and those of `aluka3` may only be there. Their way back to
where they were placed, 24000 away, is too long for the planner, so they wait at the doorway.

## Limits

- That the ground stops its body is ours; the original only looks ahead.
