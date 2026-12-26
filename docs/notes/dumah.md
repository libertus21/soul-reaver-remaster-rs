# Dumah in `nightb3` (`roninbss`)

The fight in the throne room. Read in the binary (CONFIRMED) unless it says otherwise.
`tools/py/boss_dumah.py` prints the data. The names of the states are ours.

Weapons do not hurt him. Raziel frees him from the three stakes that bind him to his
throne, and has to be followed by him to the furnace of `nighta4`, whose fire kills him.

## 1. Data

Kind flags `0x10202`. Counts are of 33 ms, frames are of 1/30 s, angles are 4096 to a turn.
The monster record points at them:

| Where | Value | Meaning |
|---|---|---|
| `+0x04`, `i16` 0 | 3100 | he goes after an enemy nearer than this |
| 1, 2 | 2500, 3900 | he stamps when his enemy is between these |
| 3 | 20 | counts that something may stop him on his circle |
| 4 | 96 | how much he turns a frame on it |
| 5 | 6400 | he drains within this |
| 6 | 640 | how near he goes to the object `intvalu` |
| 7, 8 | 6, 90 | frame of the clip at which the stamp lands, and frames that it holds Raziel |
| 9 | 240 | counts between two stamps |
| 10 | 90 | frames that a blow holds Raziel |
| 11, 12 | 1, 3 | of the effects of his circle |
| 13 | 9 | the mark of his ghost, with `0x1000` more |
| 14 | 32 | damage when he squeezes, times 256 |
| 15 | 750 | what he drains a frame, times 256 |
| 16 | 30 | counts from his roar to the stamp |
| then | `intvalu_` | the name of that object |
| `+0x08`, `i8` × 9 | 14, 12, 13, 15, 6, 1, 2, 3, 18 | clips: squeezes, calls, drinks, roars, bound, lifts his head, breaks free (two), stamps |

- One attack: from 275, height 200. Bone 28 strikes, with a sphere of 213.
- The marks of the level under `0x1000` are his way home. `nightb3` has 1 to 3, from the
  throne towards the door, and `0x1009` in front of the throne.

## 2. His body and his ghost

He is in both realms. Each time that Raziel changes realm he drops what he does. While he
is bound his body is on the throne, and his ghost stands at the mark `0x1009`.

He hunts when he is free, or as a ghost once a script has said so and the change of realm is
over. He goes on being free in a saved game.

| `object.33` | What it does |
|---|---|
| 0 | he burns to death |
| 1 | he lifts his head |
| 2 | he breaks free, with two clips |
| 3 | he goes to the object `intvalu`. No level has it |
| 4 | he is free |
| 5 | his ghost hunts |

The scripts only use 0, 4 and 5. `object.38` is 1 once he is free.

## 3. The fight

| State | What he does |
|---|---|
| 2 | stands, bound or not |
| 5 | goes home: the nearest mark, then each lower one, down to 1. There he looks as he did when he was placed |
| 1 | follows |
| 13 | is in reach |
| 6 | strikes |
| 8 | reels |
| 23 | dead |

**Home.** On his way, and once there, he goes after an enemy that he knows when it is
within 3100.

**The stamp.** When the enemy is far enough he roars, waits a second and stamps. The picture
shakes, as with the Stone glyph, and Raziel cannot move for three seconds.

**The blow.** When it lands Raziel cannot move for three seconds either. Dumah turns his side to him
and runs once around the place where he was. Then he squeezes: it hurts if Raziel is within
`0x140` of that place. He gives up if something stops him for 20 counts.

**The drain.** Afterwards he calls, and drinks for as long as he sees Raziel within 6400. It
goes through the rate at which Raziel loses health by himself, 46 times as fast. The Soul Reaver goes
out.

**Blows to him.** One makes him reel, and no other does for `0x1356` ms. This is the way out of
the drain. While he is bound nothing moves him.

## 4. The scripts

- `nightb3`: with `stake_l`, `stake_r` and `stake_f` pulled out of him a scene plays, and at the end of it
  `.33 = 4`. In the spectral realm, when Raziel comes near, a scene ends with `.33 = 5`.
- `nighta4`: the furnace. A valve lets the gas in, a lever lights it, and with him inside `.33 = 0`.
  Raziel gets the ability 5, to constrict.

## 5. In the engine

`engine::dumah` has his states. `MonsterAct::drains` and `shakes` take the drain and the
stamp to `frame`.

- He does not go through doorways yet, so he stays in `nightb3`. Between it and `nighta4`
  there are ten.
- `.33 = 3` does nothing.
- Not drawn: the ribbon of light of his circle, the beam of the drain, and how he fades when the
  realm changes.
- The original does not hold Raziel in some states in the air. Which ones is UNKNOWN; here
  he is held in all.
