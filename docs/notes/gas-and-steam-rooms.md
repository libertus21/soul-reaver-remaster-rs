# The rooms of the gas and the steam

Status: CONFIRMED (the scripts, read with `tools/py/event_attributes.py`, and both rooms
played headless). The beam of the sun in `sunrm1` only goes around when both run: variable 1
of `gasrm1:event 1` and of `htorm1:event 1` is 2 ([vmo-table](vmo-table.md)). It then gives
the glyph of sunlight ([glyphs](glyphs.md)).

## `gasrm1`: the wheel

- The crank (`gcrank`) lets the gas out and the big wheel turns, 960 frames.
- There are four places for the block (`gasblk`) around the wheel, at 640 of the grid:
  (-960, 1600), (-1600, -960), (960, -1600) and (1600, 960). Walls that stop only blocks close
  three sides of each. The fourth is closed too while the wheel lets nothing in: the
  script opens and closes that terrain group by the frame of the wheel.
- With the block pushed in while the wheel turns, the wheel stops and the gas stays on. This is the
  answer.
- With no block, the wheel ends its turns and the gas goes off.
- With the block there before the crank, the wheel only jerks and the gas goes off.

The block begins on a ledge at 942, 3520 over the floor, and only goes down over its east or
west edge. Raziel gets up there with three high jumps: from the floor onto the wheel (-1937), to the platform over
it (-337), and to the ledge.

## `htorm1`: the pipe

Four blocks lie in a pit and make a pipe:

| Place | Block | Turn |
|---|---|---|
| (3799, -7995) and (3799, -7355) | any straight one (`tubblka`) | along y, either way |
| (3159, -6715) | any straight one | along x, either way |
| (3799, -6715) | the elbow (`tubblkb`) | none, or (-2048, 0, 1024) |

- With the pipe whole, the valve sends the water through it, and the water wheel and the bellows
  begin. This is the answer.
- Without it, the valve floods the pit. Turned back, it empties it.
- The straight blocks have to be rolled to turn, so a push is not enough.

One way to do it, found with `tools/py/solve_blocks.py` (18 steps):

```
start htorm1
buttons htorm1 forward back left right
block htorm1 8 to 3799 -7995 -4352 along 0
block htorm1 7 to 3799 -7355 -4352 along 0
block htorm1 5 to 3799 -6715 -4352 turn 0
block htorm1 6 to 3159 -6715 -4352 along 1024
```

He leaves the pit by the step at -3518 on its side at x 5751.

## How far it was played

- `gasrm1` in one go, from its doorway to the wheel stopped by the block, with its two
  monsters dead from the start.
- `htorm1`: he was put beside each block for the 18 steps. From the last one he walked out
  of the pit to the valve in one go.
- With the saved game of both rooms done, the beam goes around in `sunrm1`, and a shift at the
  right time fixes it.
- The walk between the three rooms was not done.
