# The force bolt

`src/engine/force.rs`, `engine::frame`. With empty hands Raziel throws a bolt that
breaks windows and doors, pushes blocks from afar and hurts monsters. Status: read
in the binary (CONFIRMED) unless a line says otherwise.

## When

- He needs the ability bit `0x4`, which `boss2` gives ([abilities](abilities.md)).
- Only with empty hands and in the material realm. With the Soul Reaver out he
  throws [its own bolt](soul-reaver.md) instead.
- The throw button aims while it is held and throws when it is let go, as with a
  weapon ([weapons](weapons.md)). It costs nothing.
- `game.9A == 10` says that he can, and `game.9B == 10` that he has. `boss2` asks for
  the second.

## The throw

The fifth of the throw records of his data block:

| Aim clip, blend | Throw clip, blend | Leaves his hand | Speed |
|---|---|---|---|
| 110, 20 | 109, 2 | frame 8 | 344 a frame of 1/30 s, no fall |

It flies at the monster that a thrown weapon would, or level, for 150 frames.

## What it does

Its sphere (radius 107) is what meets things, and the first thing ends it.

| It meets | What happens |
|---|---|
| a monster | a blow of `0x1000` that pushes it 200 in 4 frames |
| a block to push | it slides a square ([push-blocks](push-blocks.md), path 6), if there is a way, and Raziel is not on it |
| another object | the mark that `object.6A` reads |
| a part of the level | the mark that `group.6A` reads, on its terrain group |

- The block goes along the longer axis of the flight, only if the other one is less
  than half of it.
- Asking for a mark clears it, as with a blow ([struck things](struck-things.md)).
- Scripts of ten levels ask: `aluka6`, `aluka12`, `aluka20`, `aluka25`, `aluka32`,
  `bonus1`, `cathy8`, `cathy52`, `soundg3` and `tower2`. They often ask for the
  window and for the invisible wall in front of it, whichever is hit.

The original moves the bolt a whole frame, 344, meets the objects there and only then
the level (CONFIRMED). So a window just behind an invisible wall takes it, as those of
`aluka6` do. The engine looks as far ahead as the end of that frame when the level stops
the bolt. Else it takes the nearest face that the sphere touches and goes towards. That a
face along its way does not count is INFERRED.

Monsters throw bolts too: [Rahab](rahab.md), and `morlock`, `aluka` and others ([monster-combat](monster-combat.md) §8c). Theirs hurt Raziel and leave no mark.

## Its light

A ring that faces the camera, bright at its outer edge (radius 120) and black at the
inner one, `120 - (32 + 16 cos p)`, where `p` goes round once in 32 frames. It fades in over
32 frames. The engine draws it in his hand while he aims, and as it flies.

It ends in a ring that grows from 20 to 512 (effect 23 of the rings) and sound 13.

## Limits

- He cannot throw it while he swims, as he can in the original.
- Some monsters are also knocked in a way of their own; not done.
- The door of `aluka20` wants a bolt that he throws from another unit. Bolts do go
  through doorways, but the place to throw it from was not found: from `aluka33` a
  grate stops it, from `aluka21` a pillar.
- The other kind of bolt, which no level gives, is not done.
