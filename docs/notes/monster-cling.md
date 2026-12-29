# Vampires that hold on to a wall

The rules of `wallcr` (kind `0x102`), read in the original (CONFIRMED) unless it says otherwise.
Code: `src/engine/monster_cling.rs`.

## 1. In the shipped levels

21 units place a `wallcr`, `cathy3` to `cathy60`. **Only the one of `cathy10` begins on a wall.** The others stand,
fall from where they are placed, or hide in an egg (`monster-lurk.md`).

What the original also knows needs marks or faces that no level with a `wallcr` has:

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
- When it notices an enemy first, it hunts (state 1): it looks for a way to him, for 100 frames. The
  place where it holds on is joined to nothing without marks on the wall, so there is none, and it lets go.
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

## 4. The leap to a wall and to the ceiling

Read, and not modelled:

- when its path (`path-planner.md`) goes over a wall, it leaps to it in 13 frames, holds on and moves
  along it. Its middle is what moves. It holds while one of two lines across its body, 250 around its
  middle, meets a face; over an edge it takes the mean of both faces. The place after a wall that is on a
  floor makes it leap there, and no way at all makes it let go;

The way up a wall goes from a mark on the floor to one on the wall, less than 800 higher and at most 800
aside, and the places that the net takes by chance are only on floors (`path-planner.md`). Down again is the
same way. So a wall leads to an enemy only if that enemy is on the wall. In `cathy2`, four marks
go up from one on the floor, none on a floor above, and the nearest `wallcr` is two units away in
`cathy3`. That is why this is not modelled.

- While it hunts, with one chance in 91 a frame, it runs to the mark `0x2000` nearest to its enemy.
  Within 300 of it, it drops on the enemy as in §3.

## 5. Differences

- §4, and holding on when thrown at a wall.
- One that comes out of an egg on a wall falls; the original's looks for the wall first.

## 6. Checked

Without a window, in `cathy10`: it leaps from the wall when the level begins, lands 55 from Raziel after
half a second and fights him. The others of the 21 units stand, fall or hide as before.
