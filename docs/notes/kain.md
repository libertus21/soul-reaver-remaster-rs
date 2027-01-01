# Kain (`kain`)

The fight of `pillars1`, after which Raziel gets the Soul Reaver, and the last one, in
`chrono1` (§5). Read in the binary (CONFIRMED) unless it says otherwise. `tools/py/boss_kain.py` prints the data.

He is placed in `pillars10`, a unit without a room of its own (its lists of vertices,
faces and textures are empty) that is one doorway from `pillars1`. The scripts of
`pillars1` put him in their level (`monster.4C`), which also makes him one of that unit
(`live-scenes.md`): he is not seen through the doorway of `pillars10`. The marks and the player that count are those of
`pillars1`.

## 1. Data

His kind (`monster record +0x10`) is `0x10002`, in `chrono1` too. When the weapon
`matsrevr` exists as he is made, he follows the rules of §2. In `chrono1` it does not,
and the same functions take the ways of §5.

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
  - A light that reaches him takes its damage one frame later, once, and holds him until
    it ends. One blow is more than a bar of the material realm. He does not reel: he
    drops what he does and plays clip 20 of the model of Kain, over and over at half
    speed, and then goes back to standing in 12 frames.
- **Struck (8).** A blow only counts while he charges or fires. After its clip he
  vanishes. After the third he is beaten and stands (2) for the scripts.
- He only acts with Raziel in the same unit.
- When a change of realm begins he drops what he does and stands.
- A scene that takes him (`4E`) makes him stop charging or going from place to place. It
  stops neither the light nor state 8.

A weapon in Raziel's hand would not count (the blow has to be his own); there are none
in the level.

## 3. The scripts

| Order | |
|---|---|
| `monster.33 = 0` | he fades out and is gone for good, with his sword |
| `monster.33 = 2` | he holds the sword in his hand (bone 26) and not at bone 14 |
| `monster.33 = 1`, `5`, `6`, `7` | only of use in `chrono1` (§5) |
| `monster.A3 = object`, `monster.33 = 3` | he fires three lights at it, or at Raziel, without harm |
| `monster.A4`, `monster.33 = 4` | he stops, if the light is out; or else as soon as it is |

`monster.38` answers `1` when he is beaten. The first two work while a scene holds him.

`pillars1` runs so: event −5 is the first meeting and −12 the later ones. Once he is
beaten, one of the events −1 to −4 begins, by which mark Raziel is near. In −1 the
sword breaks and Kain leaves, and −6 gives the Soul Reaver (`player.6F = 3`).

## 4. The lights

The first four effects of his model are bolts (`particles.md` §7): entry 44 near, 43
from afar, 46 and 45 in `chrono1`. Each goes from the hand to its end. The light of the
charge has the colour `1F 1F BF`; its radii go from 128 and 1024 to 0 and 64.

Near, the ends are bones of Raziel, or of the object that a scene names: by chance any but
the first, or the only one. The first light comes at once and the others 5 and 10 frames
later. From then on every 5 frames one of them, by turns, goes to another bone. The one
that follows him from afar goes to bone 1.

## 4b. What is heard and felt (CONFIRMED)

| When | Sound | Pitch | Volume | Reach |
|---|---|---:|---:|---:|
| he charges, as long as it lasts; it begins again if it runs out | `0x18E` | -200 to 100 | 30 to 100 | 32000 |
| the light is out, until he stops firing | `0x18D` | 0 | 100 | 32762 |
| he goes | `0x196` | 0 | 90 | 32000 |
| he comes | `0x195` | 0 | 90 | 32000 |
| he shrugs | `0x193` and `0x15` | 0 and 650 | 100 and 70 | 15500 |

Every blow draws the white flash of the bosses from him (`particles.md`), also one that he
shrugs off.

The small motor of the pad turns for 2 frames as the light leaves and as he is struck. The
big one turns from when the light reaches Raziel until it ends, at `0x80` from near and
`0xC4` from afar.

## 5. The last fight, in `chrono1`

He uses the same states, without the sword.

- **What counts** is only the Soul Reaver in Raziel's hand: a blow of its blade, or
  the finishing blow of the special button, which he can always be tried with. It does
  not count when the blade burns (the finishing blow only). His claws, what he throws
  and the bolt of the Soul Reaver make Kain shrug: clip 0 for 40 frames, a sound, and
  then he vanishes. As before, he must be charging or firing.
- **Where he goes.** The level has twelve marks at three heights, four at each. In
  round `n` (from 0) he goes to the farthest from Raziel of the marks `4n + 1` to
  `4n + 4`. No mark is a middle.
- **He charges** for 45, 120 and 180 frames in the three rounds, and fires attack 2 from
  near and 3 from afar.
- **He goes** with clip 3 and comes with clip 2, which he keeps until he fires.
- **After a blow that counts** he plays clip 7, 8 or 9, fades out and **stays away until
  a scene calls him**. The third one beats him.

| Order | |
|---|---|
| `monster.33 = 5` | he comes back where he is now |
| `monster.33 = 6` | he fades out and waits for the next 5 |
| `monster.33 = 1` | the scripts have answered the blow: he fights on, at the next four marks |
| `monster.33 = 7` | everything from the start. `chrono1` does not use it |

`monster.38` has bit 0 once he is beaten and bit 1 from a blow that counted until the
order 1. A scene that holds him (`4E`) does not stop state 8 or his leaving.

The scripts of `chrono1` run so:

1. `chrono18`: the action button at its last door opens it and lets the fight begin.
   Event −1 is the long talk; Kain is let go at its end.
2. Each blow arms one of the events 2, 3 and 4. By which mark he is near, he is told 5, put
   beside a dial and told to fire at it (`c_dialc`, `c_dialb`, `c_diala`). Then the event
   −2, −3 or −4 shows the machine, tells him 4, 6, puts him elsewhere and tells him 5 and 1.
3. −4 ends with Kain gone through the portal, and begins −5: Raziel follows him, and
   `game.91` ends the game ([the ending](ending.md)).
4. When Raziel died and comes back through the door of `chrono18`, −6 is a short talk and
   the variables of the events are as at the start.

## 6. In the engine

`engine::kain`; `frame::lair` gives him the marks, hangs the sword and holds Raziel, and
`Flames::lights_of_kain` draws the lights.

- In the frame between the touch of the light and its damage Raziel stops as if no button
  was pressed. In the original his own clip goes on for that frame at half speed.
- Whether the light from afar touches him is told with the hand where the clip has it, without
  the blend into the clip.
