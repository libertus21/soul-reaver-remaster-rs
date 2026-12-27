# Transparent faces - holes, glass, water and light (2026-12-18)

The three highest bits of a face's texture word say how the face goes into the
picture. Read from the PC game: the routines that draw rooms, objects and
effects, and the shaders that receive them.

## 1. The bits

The texture word is at `+0x02` of a texture record (`room-textures.md`,
`object-textures.md`). Its low 11 bits are the page.

| Bit | Meaning |
|---|---|
| `0x2000` | the texture has holes: a texel without its alpha bit is not drawn |
| `0x4000` | the face adds its light to what is behind |
| `0x8000` | the face covers half of what is behind; `0x4000` goes first |

Rooms and objects differ a little:

| | Room | Object |
|---|---|---|
| `0x4000` | adds half its light | adds all its light |
| `0x8000` | half and half | half and half |
| `0x2000` | holes | holes, and it adds all its light when the two lowest bits of the record's last byte (`+0x0F`) are 1 |

Solid faces are drawn first, then those that cover half, then those that add.

## 2. The data agree

`tools/py/paint_census.py` samples the texels of every room face:

| Bits | Faces | With a hole seen |
|---|---:|---:|
| none | 79,505 | 0 |
| `0x2000` | 4,922 | 2,583 |
| `0x4000` | 1,295 | 0 |
| `0x6000` | 266 | 44 |
| `0x8000` | 115 | 0 |
| `0xA000` | 119 | 71 |

Holes are only where the bit is. The sample is of 12 texels a face, so the last
column is a lower bound.

## 3. Particles

Particles do not use these bits. They always add light: a quarter of it with bit
`0x40` of the attribute word (`+0x06`), all of it with `0x20` alone
(`particles.md`).

## In the engine

`object::Paint` names the ways. A mesh's list of pages carries one in the two
highest bits of each entry, with the bit of the holes, so a page drawn in two
ways is two materials. `render::Faces` has the pipelines. Faces that mix are
drawn after the solid ones, in the values that are shown; what is nearer hides
them and they hide nothing.

In the original (CONFIRMED in its code) the faces that cover half and those that add do not hide what is
behind either, and the fog colours all faces alike. So far away a face that adds still adds the colour of
the fog, or half of it.

## Check

Rendered without a window, before and after: the black triangle in the fire of
`stone10` is gone, the waterfall of `cliff1` and the water of `aluka2` let what is
behind through, the railings of `intvaly1` are open, the round floor of
`pillars1` has no black corners and Raziel's wings have their torn edge.

## Limits

- The holes are cut where the filtered alpha is below one half. The original's
  shaders cut at 0.9 in most cases, which eats a little more of the edge.
- The viewers of the command line draw all faces solid.
