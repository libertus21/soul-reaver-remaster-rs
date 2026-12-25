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
- The way between them: next section.

## The way between the rooms

`gasrm1`, `gastunb1`, `gastuna1`, `intvaly1`; from there

- to `sunrm1`: `suntnl1`, `suntnlb1`;
- to `htorm1`: `litrnda1`, `litrndb1`, `litein1`, `litetun1`, `piston1`, `pistunl1`,
  `pistair1`, `htotun1`.

Played headless, in pieces that start where the one before ended:

| Part | How |
|---|---|
| `gasrm1` to `intvaly1`, and back | walking, opening the doors |
| `suntnl1` to `sunrm1` | walking, opening the doors |
| `intvaly1` to `litrnda1` | from the ledge by the door of `suntnl1`, jumps and glides west over three round platforms in the water, then over the gap of the broken bridge |
| `litein1` | off the ring, where it has no railing, to the floor |
| `piston1`, no steam yet | under the piston that is down, in the spectral realm, where the floor there sinks; the planar portal of `pistunl1` brings him back |
| `pistunl1` to `htorm1` | walking, opening the doors |

With the steam on, the bellows of `htorm1` blow three columns of air
([player-physics](player-physics.md) §5h). Gliding from one to the next takes him from the floor
(-2878) to the platform at -318, in one go.

**The way back** from that platform, played in pieces:

| Part | How |
|---|---|
| the `bellow` | it fills the hole of the platform, 358 higher: a jump. With the steam on its paddle goes up and down with its clip and takes him along, from 654 to 1689 |
| to the ramp | from the paddle a high jump and a glide east, to 1798 |
| to the upper door | up the ramp to 2228, a high jump over the gap to 2995, up to 4161 |
| `pisairb1` | walking, opening its door |
| `pisaira1` | off the upper floor on its open side, to 2240 |
| `piston1` | west along its upper floor, off it, and along the floor (22) to `litetun1` |
| `litein1` | up the spiral ledge along its wall, from the floor to 8330: below |
| `litrndb1`, `litrnda1`, `intvaly1` | walking, opening the doors |

By the doorway of `htotun1` the gate stops him from both sides and he opens it from both
([unit-doorways](unit-doorways.md), "Walls and doors of the next unit").

The ledge of `litein1` goes round two and a half times. A high jump takes him from the floor to its low end,
and it is broken in six places; each takes a high jump and a glide of about 1200:

| From | To |
|---|---|
| 0, at (630, -2160) | 570 |
| 2013, at (-1430, 1380) | 2510, at (250, 1820) |
| 3794, at (1040, -1580) | 4214, at (-270, -1940) |
| 4425, at (-1200, -1550) | 4863, at (-1980, -620) |
| 5201, at (-1890, 650) | 5579, at (-770, 1630) |
| 5900, at (150, 1800) | 6341, at (1380, 1280) |
| 6841, at (1750, -610) | 7267, at (780, -1640) |

The whole climb was played in one go. The first visits of `piston1` and `litein1` start scenes that
place him; a test that puts him there needs a saved game that has seen them.
