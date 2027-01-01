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
| 11, 12 | 1, 3 | the bones of the light behind him on his circle |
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

He is in both realms. As soon as a change of realm begins he drops what he does and stands until
it is over, free or not. While he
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

### From unit to unit

- Bound, his ghost keeps to its unit. Free he goes after Raziel anywhere.
- When his unit changes he takes the nearest of its marks. They go on leading home: number 1 of
  `nightb8` lies behind the doorway, in `nightb3`. In a unit without marks he stands.
- `object.97` is the number of the unit where he is, and 0 while that is not loaded. This is how
  `nighta4` knows that he has come.
- The way to the furnace has eight doorways: `nightb3`, `nightb8`, `nightb2`, `nightb1`, `nighta3`,
  `nighta2`, `nighta7`, `nighta8`, `nighta4`.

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
shakes, as with the Stone glyph, and Raziel cannot move for three seconds (§3a).

**The blow.** When it lands Raziel cannot move for three seconds either. Dumah turns his side to him
and runs once around the place where he was. Then he squeezes: it hurts if Raziel is within
`0x140` of that place. He gives up if something stops him for 20 counts.

**The drain.** Afterwards he calls, and drinks for as long as he sees Raziel within 6400. It
goes through the rate at which Raziel loses health by himself, 46 times as fast. The Soul Reaver goes
out.

**Blows to him.** One makes him reel, and no other counts for `0x1356` ms. This is the way out of
the drain. While his body is bound nothing moves it, but his ghost reels also before it hunts.

- His health is `0x3000`. A blow takes `0x1000`, and it comes back long before the next one counts.
- **The Soul Reaver** takes all of it, with its blade, its bolt or the blow that finishes others. He lets go of his
  victim and begins again what he did, but does not reel. A thrown weapon and the force bolt are plain blows.
- Free, he can be "finished" with it as a weak vampire can, and that is all it does. Bound he cannot.

**A scene** that holds him makes him stand, and he begins anew after it.

### 3a. How he holds Raziel

Raziel drops what he does and plays his own clip 128 over and over at half its speed, with 3 frames
into it and 12 out of it. He hears no button. Blows hurt him but he does not reel.

- Held already, he is not held longer.
- As he takes off, jumps or glides it does nothing.
- Falling, only a ghost feels it: it stops in the air for a frame and falls on.
- With a monster in his hands or as he pushes something, it waits until he is done.
- Looking into a warp gate he does not feel it.

## 4. The scripts

- `nightb3`: with `stake_l`, `stake_r` and `stake_f` pulled out of him a scene plays, and at the end of it
  `.33 = 4`. In the spectral realm, when Raziel comes near, a scene ends with `.33 = 5`.
- `nighta4`: the furnace. A valve lets the gas in, or running in circles around `nitvalv`, and a
  lever lights it.
  - The first fire blows a hole in the wall, `exdoor`. It is the way to `nighta8`, so it comes
    before he can be led there.
  - With gas and him in the unit the lever plays the last scene. It takes him to `marker#4010`,
    wherever he was, and `.33 = 0`.
  - At its end Raziel gets the ability 5, to constrict, and `object.04 = 1` takes Dumah away for good.
    `under1` and `pillars1` get a variable each.

## 5. In the engine

`engine::dumah` has his states. `MonsterAct::drains` and `shakes` take the drain and the
stamp to `frame`.

- `frame/passing.rs` has him walk through a doorway, and `frame/strays.rs` keeps which unit and
  record he is of. The scripts of any unit reach him there by his number, 4009.
- The terrain of the units around stops and holds him too (`Region::tell_roamers`): in `nightb1` the floor
  before the doorway to `nighta3` belongs to `nighta3`.
- A saved game keeps him with his own unit, and the line `in <record> <unit>` says where he is.
- He looks for a way around what is between them (`path-planner.md`). While he looks he stands and
  turns toward Raziel, which can take some seconds in a room with few places.
- He stays on his side of a doorway if the unit behind it is not loaded.
- `.33 = 3` does nothing.
- The light of his circle and of the drain are in `particles.md` §12 and §13.
- **Played from beginning to end** without a window, by a script of keys: from the throne through eight
  doorways to the furnace, where he burns. The path planner can leave him behind a fence until Raziel goes back
  for him. The valve of the gas is a toggle: used twice, it is shut again.
- When the realm changes he fades out, goes to his other place unseen and fades in (`particles.md` §18).
- `FrameState::stun_him` holds Raziel. It also waits while he uses, lifts or lays down a thing, and does
  nothing while he climbs, hangs, swims or uses the power of a glyph (ours).
- A scene also ends his circle and his drain (ours): the original lets them go on.
