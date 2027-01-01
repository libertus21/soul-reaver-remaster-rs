# Melchiah (`skinbos`)

The fight of `skinnr9`. No blow hurts him: two gates have to fall on him, and then
the masher of the hall kills him in the cage. Read in the binary (CONFIRMED) unless
it says otherwise. `tools/py/boss_melchiah.py` prints the data.

## 1. Data

His kind (`monster record +0x10`) is `0x10042`. The record's pointers at `+0x04` and
`+0x08`, senses and combat for a common monster, are for him:

| Block | Offset | Value | Meaning |
|---|---|---|---|
| numbers | `+0x00` | 500 | a gate this near his depth falls on him |
| | `+0x02`, `+0x04` | 600, 800 | this much more on the side of the hall, or beyond: it closes beside him |
| | `+0x06` | 2 | gates that must have caught him |
| | `+0x08` | 3072 | how transparent a ghost is, of 4096 |
| | `+0x0A` | 60 | how long he stays a ghost without touching anything, in 1/30 s |
| | `+0x0C`.. | 6, 12, 18 | how much he flickers after one, two and three gates |
| | `+0x12` | `i8` × 10 | marks: gate A 1 to 4, gate B 5 to 8 (middle, both ends, a point beyond), the cage's middle 9 and edge 10 |
| | `+0x1C` | 11 | the mark that is far from the cage |
| clips | `+0x00` | `i8` × 13 | turn right, turn left, two small turns, ..., 6 shut in, 7 struggles, 8 breaks out, 9 melts, 11 and 12 the ends of the turns |

The marks are places of the level (`level-format.md` §3, `0xE0`). Those with
`0x1000` in their number are for the rules of a monster; the others are where
monsters walk.

## 2. The ghost

Bars have the texture attribute `0x1000`: in `skinnr9` 160 faces, the round cage and
the grate of the entrance. When he walks into bars or a gate (`skgate`) he plays
"melts", and a level from 0 to 7 goes up or down at random every 1/30 s. At 7 he goes
through. When he has touched nothing for 60 frames he hardens the same way, whatever he is in the middle of. Each gate
that has caught him makes it slower and more uneven.

**The light.** When he is all ghost, the light of Raziel's way through bars
([bars](bars.md) §4) begins on him, and it ends when he is solid again or after 7000 ms. Its
plane is that of the first face that one of his spheres touched. For a gate it goes through the gate's middle mark and
faces the point beyond, at whichever gate is nearer. What he touches later does not move it.

On turning solid he looks whether he is in the cage: nearer to its middle than the
edge is.

**In the spectral realm** he is the other way round: his ghost is what is there.

| | material | spectral |
|---|---|---|
| how transparent he is | `3072 * level / 7` | `3072 * (7 - level) / 7` |
| blows reach him | at level 0 | at level 7 |
| to strike | he has to be solid | he begins solid, and turns into a ghost during the blow; after it he hardens |

As a change of realm begins he drops what he does, even under a gate, and stands until he has faded out. Until the
change is over he does not strike.

## 3. What he does

- **Unaware of Raziel** he walks from mark to mark at random.
- **Hunting.** He goes by the common path ([planner](path-planner.md)), to which bars are no walls. While it is looked for
  he stands. A shut gate does stop it: with Raziel behind one he waits. He turns by quarters with a clip when Raziel is more than 120 degrees
  aside of the next place, else on the spot, and then walks straight.
- **Fighting.** He strikes only when solid and aimed within 5 units of 4096.
- **In the cage**, with Raziel far from it, he runs around in it. After two gates the
  bars throw him back.
- **Blows** never hurt him. Each one that reaches him flashes and sounds (`0x15`); he does not bleed. At most every 6.93 s one makes him flinch, not as a ghost,
  in an attack or under a gate.
- **Dying** leaves no soul.

## 4. The scripts

| Order | |
|---|---|
| `monster.33 = 1`, `2` | gate A or gate B is open |
| `monster.33 = 3` | the gate was let go |
| `monster.33 = 4` | the gate broke: he is free |
| `monster.33 = 0` | the masher fell: he dies |

`monster.38` answers `1` he is solid in the cage after enough gates, `2` the gate has
him, `8` it holds him and he has struggled.

At order 3, a solid Melchiah under the gate is shut in and counts it. On the side of
the hall he waits 1.98 s.

So: hold the long switch in one end of the hall (`5715`, `5716`) until he is under the
gate, and let go. The gate breaks and that switch is dead. After both, the crank turns
the masher; with him in the cage the scene of his death starts.

As a gate breaks, effect 17 sends its bars flying, one group for each of its four bones (`weapons.md` §10).

The gates move with the two clips of `SKGATE.SRA`, and so does the box that stops
whoever walks into them. By each gate there is a low wall that Raziel clears with a
high jump: that is his way in and out while the gate is shut.

A long switch goes off with a clip of one key that moves nothing. It lasts its 1/30 s
all the same, and that is when `switch.90` is true: without it no gate ever closed.

**Played from beginning to end** without a window, by a script of keys: both gates catch him, he follows
Raziel into the cage and hardens there, and the crank ends him.
Across the cage from Raziel, Melchiah comes through it by himself.

## 5. Limits

- The bars of the units around his are walls to his path. In the original no bars are, as long as he exists.
- The vibration of the controller when he strikes with his bone 8 is missing.
- After his rules were completed the fight was tried in parts: his way through the cage, a gate that catches him, and
  his blows in both realms. It was not played again from beginning to end, nor compared with a capture of the original.
