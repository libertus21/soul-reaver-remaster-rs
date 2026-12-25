# The vertex objects of a unit

Parts of the level whose vertices move or change colour, frame by frame: water, the
light of torches, a beam of sun. The game calls them vertex morph objects, and their
names begin with `vmo`. Status: read in the binary (CONFIRMED) unless a line says
otherwise. Reader: `src/vmo.rs`.

216 of the 375 units of the archive have them, 735 in all (`tools/py/vertex_objects.py`).

## The data

Header `+0x08` is how many there are and `+0x0C` where they are. Each takes `0x3C` bytes:

| At | Size | What |
|---|---|---|
| `+0x00` | u16 | flags |
| `+0x02` | s16 | the terrain group it goes with |
| `+0x04` | s16 | its table in the material realm, or the first of those for the times of the day |
| `+0x06` | s16 | its table in the spectral realm |
| `+0x08` | s16 | the table it uses |
| `+0x0A` | s16 | `0x1000` in those looked at; its use was not seen |
| `+0x0C` | s32 | the frame |
| `+0x10` | 3 × s16, u16 | centre and radius of the sphere it is in: what the camera does not see is not worked out |
| `+0x1C` | u32 | how many tables |
| `+0x20` | ptr | their pointers |
| `+0x24` | ptr | the table it uses; the game sets it |
| `+0x28` | u32 | how many vertices |
| `+0x2C` | ptr | the vertices |
| `+0x30` | u32 | how many vertices between others |
| `+0x34` | ptr | those |
| `+0x38` | ptr | its name |

Flags:

| Bit | What | Objects |
|---|---|---|
| `0x02` | stopped | scripts set it |
| `0x04` | the vertices change colour | 682 |
| `0x08` | they move, when `0x04` is not set | 53 |
| `0x10` | only the vertices under a height, which goes with its terrain group | 2 |
| `0x80` | four tables for the times of the day, which go over into each other | none in the archive |
| `0x100` | in the spectral realm red and blue change places | 222 |

A table is a s32, how many frames it has, and then the frames: three s8 (red, green,
blue) for colours, three s16 (x, y, z) for places.

A vertex of a colour object is two s16: its number in the unit's vertices and the frame
it is ahead by. One that moves is five: the number, its x, y, z at rest, and the frame it
is ahead by. The number of a frame is `(ahead + frame) % frames`, and its values are added
to the colour, or to the place at rest.

One between others is four s16: its number, those of two others, and how far it is from
the first to the second, of `0x1000`.

## Time

The frame goes on by one every 1/30 s and round, unless it is stopped.

What is drawn goes in a straight line from the frame before to this one. The sum of a
colour is kept from 0 to 255.

## The realms

52 colour objects have a table for each realm, and those of flag `0x100` change with
them too.

- When the world settles in a realm they take its table (`+0x04` or `+0x06`), whatever a
  script had set.
- While it shifts, each value goes from the material table to the spectral one in a
  straight line of time, not with the ease of the room. With `0x100` the spectral one has
  red and blue in each other's place.

The light of the hour (`daytime.md` §2) multiplies the values of the colours, and the
result is kept in a signed byte: a high value at night goes round to a negative one.

## Scripts

A descriptor of type 7 names one: unit at `+4`, name at `+8`. All 319 in the archive
name one of their own unit.

| Attribute | Do | Ask |
|---|---|---|
| `0D` | goes on (`0`: stops) | it goes on |
| `0E` | stops (`0`: goes on) | it is stopped |
| `63` | uses this table | the table |
| `64` | this frame; `-1` does nothing | the frame |

`sunrm1` asks for the frame. Once the rooms of the gas and the steam run
(`gasrm1:event 1` and `htorm1:event 1`, both 2 in variable 1), the beam of the sun goes
around in 180 frames. If he comes back to the material realm while it is at frame 71 to
108 it stays on the mirror, and the altar gives him the glyph of sunlight. How to make
the two rooms run is in [gas-and-steam-rooms](gas-and-steam-rooms.md).

## In the engine

- `engine::event_runtime::morphs` has the state, for the scripts.
- `vmo::Motion` has what each does, and `engine::scene` puts it on the room after the
  colours of the realm and the hour, in his unit and in those around it.
- Only the picture moves: collision has the vertices at rest. Whether the original meets
  the moved ones was not looked at.
- The original gives the values the light of the hour again some time after a shift,
  when the minute changes. Here they have it as soon as it ends.
- A saved game does not keep them. The scripts that need them set them when the unit
  is loaded.
