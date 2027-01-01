# Constrict: running in circles around something

`src/engine/constrict.rs`. With this ability Raziel runs two laps around a dial, a
valve or a pillar to turn it, and one around a vampire to stun it. Status: read in the
binary (CONFIRMED) unless a line says otherwise.

## When it counts

- He needs the ability bit `0x20`, which `nighta4` gives ([abilities](abilities.md)).
- Only his plain run counts: on the ground, not sneaking or crouching. Anything
  else, or standing still, starts over.
- What can be circled has the bit `0x4000000` in the flags of its model header
  (`+0x2C`): `bellsc`, `bounce`, `dial`, `diala`, `dialc`, `lensrck`, `mrdial`,
  `nitvalv`, `ocpill`, `ocpilla`, `ocvwall`, `ordiala`, `ordialb`, `ordialc`,
  `plugz`, `winder`, and the vampires, humans and bosses.

## What a lap is

His place is noted 30 times a second, and the last 32 are kept.

1. Their middle is the mean of the 32.
2. Each must be less than about 905 from the middle (square under `0xC8000`), and
   none on it.
3. The first and the last must be nearer than 1200 (square under `0x15F901`). Then
   the lap is closed and the next one starts.
4. The object must be nearer than 640 to the middle (square under `0x64000`), and
   inside one of the triangles of the middle and two places in a row.
5. The turns to the left, less those to the right, give the way: positive is
   against the clock seen from above.

A lap the other way starts the count at one again; a window that is not a lap sets
it to 0. A lap counts for one thing only, the first that it has gone around. Things of all
the units that are loaded count, and his places move with him through a doorway.

| Lap | What happens |
|---|---|
| first | the light begins. A vampire is stunned at once, with the health that it has: it wakes up with it. A human takes a hit of `0x3000`. Bosses feel nothing |
| second, the same way | the object is told, a monster takes a hit of `0x3000`, the light winds in, and the count starts over |

## What scripts ask

| Question | True for one frame when |
|---|---|
| `object.39` | he has just run around it twice |
| `object.39.3A` | with the clock |
| `object.39.3B` | against the clock |

Twelve levels use it (`tools/py/script_gaps.py <DAT> "\.39" if`): `oracle4`,
`oracle5`, `oracle6`, `oracle9`, `oracle13`, `oracle15`, `oracle22`, `mrlock2`,
`huba10`, `aluka29`, `nighta4` and `nightb5`. The usual answer keeps a number from
0 to 3 and turns the dial along its path to `number * 60`, forwards or backwards
([object paths](object-paths.md)).

## Tried in the levels

Headless, with `--abilities 20` and an input script that runs in circles (`x/y/r`,
[engine-render](engine-render.md); 310 is a good distance): the dials
of `huba10`, `mrlock2` and `oracle5` turn both ways. Without the ability `huba10`'s
does not.

Window, `huba10`: the light follows him on the second lap and winds into the dial.

## Limits

- The light behind him and its end on the second lap are in `particles.md` §12, its sound
  in `sounds.md` §5. The camera does nothing of its own: an earlier version of this note
  said that it does.
- While the light winds in or the world changes realm, the player cannot save. The original
  also forbids it in some of Raziel's states, as when he holds a monster. Not done.
- The stun of a vampire on the first lap and a lap around something of the next unit were not seen in a real level.
- `oracle4`, `oracle5`, `oracle6`, `oracle9`, `oracle13`, `oracle15`, `oracle22`, `mrlock2`, `huba10` and
  `nightb5` are solved
  ([puzzles](puzzles.md) §10 to §13). The whole
  puzzles of the others were not played from start to end.
