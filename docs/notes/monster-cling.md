# Vampires that hold on to a wall

The rules of `wallcr` (kind `0x102`), read in the original (CONFIRMED) unless it says otherwise.
Code: `src/engine/monster_cling.rs`.

## 1. In the shipped levels

21 units place a `wallcr`, `cathy3` to `cathy60`. **Only the one of `cathy10` begins on a wall.** The others stand,
fall from where they are placed, or hide in an egg (`monster-lurk.md`).

The other rules need marks or faces that no level with a `wallcr` has:

| Needs | For | Where it exists |
|---|---|---|
| marks with `0x8000` | climbing a wall on its way (§4) | `cathy2` and `cathy55`, without a `wallcr` |
| marks with `0x2000` | the leap to the ceiling (§4) | `tower6`, without a `wallcr` |
| faces with the texture bit `0x800` | holding on when thrown at a wall | `pillars10`, without a `wallcr` |

So a level editor can use all three, and no shipped level shows them.

## 2. On the wall

- When it is created it looks for a wall behind it (`monster-params.md` §8). It goes to 150 from the
  face and turns its back to it.
- It holds on with its own clip 6, and in 1 of 300 frames looks around once with clip 7 (state 2).
- With Raziel nearer than command 22, or on its mark (command 12), it **leaps at him** (state 21).
- When it notices an enemy first, it hunts (state 1): it looks for a way to him, for 100 frames. No
  way begins on a wall (§4), so there is none, and it lets go.
- A blow, a grab or any other state takes it off the wall. It falls.

Its own clips are a list at `+8` of its kind's data; the numbers here are places in that list.

## 3. Leaving it

Per frame of 1/30 s, with a gravity of 16:

| | Clip | Across | Up |
|---|---|---|---|
| at him | 11 | a 15th of what is between them | a 15th of the height between them, and 2236 more |
| lets go | 3 | 20, away from the wall | 42 |

Its middle, 436 above its feet, is what leaps, and no axis is faster than 400. It lands with clip 5
without being hurt, and then hunts him.

In the air it turns half round, 136 a frame for 15 frames, and gets upright meanwhile.

## 4. Climbing

Its path (`path-planner.md`) may cross floors, marks and the goal on walls, and marks and the goal on ceilings. No way
**begins** on a wall: if it loses its path there, it looks for 100 frames and lets go.

1. **To the wall.** When the next place is on a wall it turns to it as fast as when it runs. Once it faces it, four lines
   of 320 to each side of the mark look for the face. If that is higher than its feet, it leaps:

   | ms | |
   |---|---|
   | 0 | its clip 0 |
   | 98 | it turns its back to the wall, a 13th of the turn a frame |
   | 164 | it moves: a 13th of the way a frame across, up at 42, and 3 less each frame |
   | 428 | its clip 1 |
   | 461 | it feels for the wall (below). If there is one: its clip 2, and then it is on it |
   | 593 | without one it lets go |

2. **On the wall** it goes head first. It turns about its back toward the next place as fast as when it runs, and its clip 8
   moves it, 21 in two frames.
3. **It feels for the wall** with lines between three points: its middle, and 250 behind it, 250 up and down. The first
   face counts. If there is a second, another one, it takes the mean of both: each counts 100 within 100 of it, one less for
   each unit farther, at least 1. Its spine bends by what is between. Then it goes to 150 from what lies
   behind it, at most 300 away. So it goes round corners and over on to the ceiling.
4. **To a floor** it leaps when the next place is on one: a 15th of the way a frame, and 2236 more up, with its clip 3.

**The ceiling.** While it hunts, with one chance in 91 a frame, it chooses the mark `0x2000` of its unit that is nearest to its
enemy across, and runs there. Within 300 of it, it drops at its enemy with its clip 11, if the mark is under
it, or else just lets go: from the ceiling itself it always does. Without a way it hunts on.

**Thrown at a wall** whose texture has the bit `0x800`, it holds on with its clip 2, takes no harm, and stays there as in §2.

For a level:

- It chases to the **floor** under its enemy (this goes for all monsters), so a wall is only a way to another floor, such
  as a ledge. The marks go: on the floor, on the wall less than 800 higher and at most 800 aside, along the wall, and a floor
  less than 800 under the last one.
- The way ahead has to be free 256 over and under it, and a ceiling stops a line that comes from under it. So to get from
  a wall to a level ceiling, the last mark on the wall is between 256 and 265 under it: nearer, it does not get to the
  mark, and farther, not from there to the ceiling.
- Two places with nothing between are joined whatever they lie on, if they are its own and the goal. It runs under a mark on the
  ceiling that it can see, and never gets up there.

## 5. Differences

- On the wall, while it looks for a new path, it holds still. In the original its last clip goes on.

## 6. Checked

Without a window, in `cathy10`: it leaps from the wall when the level begins, lands 55 from Raziel after
half a second and fights him. The others of the 21 units stand, fall or hide as before.

No shipped level shows the climbing, so a `wallcr` was put into `cathy2`, which has four marks on a wall, in a build for the test
that takes the highest of them for the goal. With Raziel at three places it runs to the wall, leaps and climbs, 10 a
frame. From two of them it gets to the mark, lets go, lands on its feet and tries again: seen in the window too. From the
third it gets on to the wall beside the marks, behind a bulge. There it stays more than 400 from the next mark, which so never
counts as passed, and it gets no farther. So for a level, no bulge between the floor in front of a wall and its marks.

The ceiling, and holding on when thrown, are only in the tests.
