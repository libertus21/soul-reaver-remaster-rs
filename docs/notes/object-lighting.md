# How objects are lit

Status: CONFIRMED for the data and the choice of groups. The shading is the
PlayStation light model. The PC remaster's shader doubles the vertex colour, as
the last formula of §4 does.

Rooms carry their light in their vertex colours (`realm-morph.md`). Objects do
not: each one is lit by a **group** of three lights from the level, and by a back
colour.

## 1. The level's lights

| Header | What |
|---|---|
| `0x04` | pointer to the material **light list** |
| `0x54` | pointer to the spectral light list |
| `0x180` | pointer to Raziel's own group in the material realm |
| `0x184` | pointer to his own group in the spectral realm |

A light list is an ambient colour `r, g, b, pad` (`88 88 88` in every level, and
not used to light objects), a `u32` count and a pointer to that many groups.

A group is 64 bytes, two 32-byte matrices:

| Offset | What |
|---|---|
| `0x00` | 3 × 3 `i16`: a row per light, where it shines from, of length 4096 |
| `0x12` | padding |
| `0x14` | 3 × `i32`, always 0 |
| `0x20` | 3 × 3 `i16`: a row per light, its colour `r, g, b`, 4096 for full |
| `0x32` | padding (`CD CD` in Raziel's groups, which shows they are such matrices) |
| `0x34` | 3 × `i32`, always 0 |

`tools/py/light_census.py` reads them all. 315 levels have one material group and
356 one spectral group; the most is 7. Every direction is a unit vector. 367 levels give
Raziel his material group and 366 his spectral one.

Reading the colour rows as lights, not as channels, is what makes Raziel pale
green in the spectral realm. Read the other way he turns yellow, with no blue at
all.

## 2. The group of an object

A placed record names a group in each list: byte `0x1E` for the material list
and byte `0x40` for the spectral one (`level-format.md` §6). 6021 of 6142 records
use group 0 in both.

- A number past the end of the list goes back to 0. One equal to the length
  takes a fixed group (three white lights, `0x808` each).
- Without a spectral list the material group serves in both realms.
- Raziel takes the level's groups for him (`0x180`/`0x184`) when they are
  there, whatever his numbers say.
- During a realm shift the material and the spectral group mix by the morph
  weight.

Scripts change the numbers: `5B` sets the material group, `5C` the spectral one
(never used), and `67 = 0` stops the floor from colouring the object, `67 = 1`
lets it again (`live-scenes.md`). Nearly all of their uses are on the player in
the scenes.

## 3. The back colour

Raziel and the monsters take a back colour from the floor under them. The other
objects keep a black one.

- The floor is the triangle under the object, from 256 above its feet to 1280
  below. The colours of its corners are mixed at the point, then made grey:
  `(r·0x4C8 + g·0x964 + b·0x1D3) >> 12`. Above `0x44` the grey counts half.
- The back colour moves a quarter of the way to that grey each frame.
- Without a floor, or after `67 = 0`, it moves a sixteenth of the way to `0x30`
  each frame.
- The light of a torch nearby is added to what it moves to (`torch-light.md`).
- A frame is 1/30 s. Every object of the loaded units has its back colour moved, seen or not, and Raziel
  takes his with him through a doorway.

## 4. The light of a vertex

This is the light model of the PlayStation, but the PC version halves the
colours of the lights and adds the back colour whole (2026-12-18; until then the
engine added half of it). With the normal `n` of the vertex
(length 4096):

```
facing[j] = clamp(direction[j] · n / 4096, 0, 0x7FFF)
light[c]  = Σ_j colour[j][c] · facing[j] / 4096
shown[c]  = clamp(back[c] + 128 · light[c] / 4096, 0, 255)
```

In the units with light for each hour, the colours of the three lights are first
dimmed by it (`daytime.md` §2).

A shown value of 128 draws the texture as it is, so light can make a texture up
to twice as bright.

### A floor in the shade (2026-12-27)

A face of a room whose texture record has the bit `0x4000` at `+0x0A` is in the shade. The three lights
of whoever is over it count half; the back colour does not change. CONFIRMED in the code.

- The original looks for it in the frames that did not already find the floor for a step: in the air, or
  just after coming. On his feet Raziel keeps the light that he landed with, wherever he walks.
- It looks at the floor from 256 above the feet to 1280 below. An object under them is no shade, and
  with nothing there it stays as it was.
- Six levels have such faces, 9889 in all: `tower1`, `intvaly1`, `pillar3`, `litein1` and `litetun1`, and
  `stone8`, where none is a floor (`tools/py/shade_census.py`).

### The normals (2026-12-27)

A model does not hold its normals. It names them by number in a table of 244 vectors of length
4096 in the program (`sr1.dll`), the first of them `0, 0, 4096`; after the last come other numbers.
The flags of a face (`+0x07`, `object-models.md` 2.3) say how it takes the light:

| Bit | Meaning |
|---|---|
| `0x01` | each corner has the normal of its vertex (`+0x06` of the vertex), turned with its bone. Without it the whole face has one, `+0x06` of the face |
| `0x02` | it has a texture. Without it `+0x08` is its colour, and the light is multiplied by it: `light · colour / 256` |
| `0x08` | it takes no light: it is drawn with the colour at `+0x0C` of its texture record |
| `0x10` | it is not drawn (no model has it) |

In the first models of the archive, some 23,900 faces are smooth and some 12,600 have one normal. The
normals that follow from the shape are off by 10 degrees in half of the vertices and by more than
37 in a tenth. The normal of a whole face turns with one bone of the object: the first, as far as was
seen (INFERRED).

## 5. In the engine

`engine::lighting` reads the lists and computes groups, back colours and vertex
colours. The scene lights every object with those of its own level, and the
shader draws those vertices without its own light. The normals come from
`sr1.dll`, which `ModelResolver` looks for beside the archive and finds by its form. Without it they are worked
out from the mesh, joining the faces at each place. Where the two sides of a pane undo each other, each
has its own.

## Limits

- The half light of the shade is for Raziel and the monsters. The original has it for whatever object looks
  for its floor, and which others do was not seen. A monster looks when it comes and when it falls (INFERRED).
- A realm shift mixes the light directions in a straight line. The original turns
  them when they are far apart.
- The back colour moves only while the object is drawn. After a pause it catches up, as if it had been
  over the same floor. One of another unit begins with the colour of its floor, not black.
