# The shadow under a body

Status: CONFIRMED in the PC remaster's code and in the data, except what *Limits* says.

Raziel and most monsters darken the floor under them. It is an oval between their two feet, not a picture of the body.

## 1. Who has one

A body has a shadow while a bit of its own is set, and draws it only when it says which two bones are its feet.

| Body | Bones | When it has none |
|---|---|---|
| Raziel | 12 and 8 | while he hangs from a ledge or climbs a wall |
| monsters | bytes `+0x20` and `+0x21` of their record (`monster-params.md`) | while Raziel holds them, when they were placed dead, and in a fall of more than 160 |

A monster needs the flag `0x200` in the first word of its object. `soul`, `walboss`, `walbosb` and `alukabss` do not have
it. `tools/py/shadow_census.py` lists the bones; they are the feet in every model. `eaggot`, `healthu`, `hc`, `hw`, `dn`
and `astat` have the flag too, but do not say any bones: the round shadow that they had is an empty function in the
remaster.

## 2. Where it lies

- The floor is looked for from 256 over the body's place to 1280 under it. Without one there is no shadow.
- A body that stands on the floor uses its own height.
- The oval is level, 2 over the floor, also on a slope.

## 3. The oval

| | |
|---|---|
| Middle | halfway between the feet |
| Along the feet, from the middle to the rim | as far as the feet are apart, at least 64 |
| Across | the same, at most 100 |
| Shape | 16 triangles around the middle |
| Colour | black: 192 of 255 in the middle, nothing at the rim |

So it grows and turns with each step.

## In the engine

- `src/engine/shadows.rs` has the oval, `FrameState::shadow_under` says who has one and how high the floor is.
- The window draws them after the solid faces and before those that are seen through.

## Limits

- The original's fog on the shadow was not read. Here the shadow is lost in it.
- With the new graphics the original also has shadows that show the body. They belong to that mode, which is not done.
- A body that comes from the next unit has its shadow at the floor of its own unit.
