# Kain at the Pillars (`kain`)

The fight of `pillars1`, after which Raziel gets the Soul Reaver. Read in the binary
(CONFIRMED) unless it says otherwise. `tools/py/boss_kain.py` prints the data.

He is placed in `pillars10`, a unit without a room of its own (its lists of vertices,
faces and textures are empty) that is one doorway from `pillars1`. The scripts of
`pillars1` put him in their level (`monster.4C`), which also makes him one of that unit
(`live-scenes.md`): he is not seen through the doorway of `pillars10`. The marks and the player that count are those of
`pillars1`.

## 1. Data

His kind (`monster record +0x10`) is `0x10002`, in `chrono1` too. When the weapon
`matsrevr` exists as he is made, he follows the rules below. In `chrono1` it does not,
and the same functions take other ways (§5).

| Block | Offset | Value | Meaning |
|---|---|---|---|
| numbers (`+0x04`) | `+0x00` | 3 | blows that beat him |
| `i16`, frames of 1/30 s | `+0x02`, `+0x04`, `+0x06` | 30, 30, 30 | he fades out, is gone, fades in |
| | `+0x08` | 60 | how long he fires |
| | `+0x0A` | 30 | how long the light from afar flies |
| | `+0x0C` | 1280 | nearer than this he fires three lights |
| | `+0x0E` | 6400 | with Raziel this far from mark 1, he goes there |
| | `+0x10` | 12000 | length of the light from afar |
| | `+0x12` | 120, 90, 65 | how long he charges after 0, 1 and 2 blows |
| | `+0x18` | 45, 120, 180 | the same in `chrono1` |
| clips (`+0x08`) | `+0x00` | `i8` × 10 | 0 a blow that does not count, 1 stands, 2 comes and 3 goes in `chrono1`, 4 to 6 the blows here, 7 to 9 there |

His attacks (`monster-params.md`), by number:

| Attack | | Bone | Damage `+0x07` | Clips |
|---|---|---:|---:|---|
| 0 | near | 46 | 98 | 2, 4 |
| 1 | from afar | 26 | 49 | 1, 3 |
| 2, 3 | the same in `chrono1` | 26 | 64, 32 | 6, 8 and 5, 7 |
| 4 | for a scene | 26 | 0 | 2 |

The light leaves 10 frames after the clip begins (`+0x09`). The damage is that byte
times `0x200`, twice what it is for other monsters.

## 2. His states

- **Vanishing (1).** He fades, is gone, and comes back at one of the marks 1 to 4: the
  farthest from Raziel. Mark 1 is the middle. He looks at Raziel as he comes.
- **Charging (13).** A light closes around his hand. When the time is over he turns to
  Raziel, and fires once he looks at him.
- **Firing (6).** He looks at Raziel all the time. Then he vanishes.
  - Nearer than 1280, three lights go to Raziel's body and always reach it, in 5 frames.
  - From afar, one light. When Raziel moves more than 10 units in the frame in which
    this state begins, it follows him. If he stands still, it goes to where he is when
    it leaves, and burns him within 300 of it. So he has to wait for it and step aside.
  - A light that reaches him holds him until it ends and then takes its damage, once.
    One blow is more than a bar of the material realm.
- **Struck (8).** A blow only counts while he charges or fires. After its clip he
  vanishes. After the third he is beaten and stands (2) for the scripts.
- He only acts with Raziel in the same unit.

A weapon in Raziel's hand would not count (the blow has to be his own); there are none
in the level.

## 3. The scripts

| Order | |
|---|---|
| `monster.33 = 0` | he fades out and is gone for good, with his sword |
| `monster.33 = 2` | he holds the sword in his hand (bone 26) and not at bone 14 |
| `monster.A3 = object`, `monster.33 = 3` | he fires three lights at it, or at Raziel, without harm |
| `monster.A4`, `monster.33 = 4` | he stops |

`monster.38` answers `1` when he is beaten. The first two work while a scene holds him.

`pillars1` runs so: event −5 is the first meeting and −12 the later ones. Once he is
beaten, one of the events −1 to −4 begins, by which mark Raziel is near. In −1 the
sword breaks and Kain leaves, and −6 gives the Soul Reaver (`player.6F = 3`).

## 4. The lights

The first four effects of his model are bolts (`particles.md` §7): entry 44 near, 43
from afar, 46 and 45 in `chrono1`. Each goes from the hand to its end. Near, the ends
are bones of Raziel that change by chance every 5 frames. The light of the charge has
the colour `1F 1F BF`; its radii go from 128 and 1024 to 0 and 64.

## 5. In the engine

`engine::kain`; `frame::lair` gives him the marks, hangs the sword and holds Raziel, and
`Flames::lights_of_kain` draws the lights.

- INFERRED: Raziel stops as if no button was pressed. In the original his clip goes on
  at half speed.
- The hand is taken where the clip of the shot has it.
- The three near lights end at three heights of his body, not at bones.
- He does not fade: he is drawn until he is gone. His sounds are missing.
- The ways of `chrono1` (`monster.33 = 1`, `5`, `6`, `7`, other targets of `.A3`) are
  not done. There he is a common monster.
