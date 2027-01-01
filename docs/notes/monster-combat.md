# monster-combat - how monsters chase and attack (2026-12-12)

Read-only static pass on the shipped module, the archive's monster records and
the `.SRA` clips. Role names, constants, runtime field offsets and file offsets
only. No addresses, no listings, no game bytes.

Reproduce the tables with `python monster_attacks.py <BIGFILE.DAT>`
(run it inside `tools/py`) and with `--actor-census --bigfile <BIGFILE.DAT>`,
which adds the speeds.

## 1. The attack record (CONFIRMED)

The monster record's `+0x38` points to a list of 32-byte attacks.

| File | Field |
|---|---|
| `+0x00` i16 | distance it is thrown from, scaled by the variant's scale |
| `+0x02` i16 | height it aims at, above the monster |
| `+0x04` i16, `+0x06` u8 | how far the hit pushes back, and in how many frames |
| `+0x07` i8 | damage × `0x100`. `0x1000` is one unit, a fifth of a health bar |
| `+0x08` u8 | the bone whose collision sphere hits |
| `+0x09`, `+0x0A` | the hit starts at this frame, of this clip of the chain |
| `+0x0B`, `+0x0C` | the hit ends at this frame, of this clip. Past the clip's end, it lasts until the attack ends |
| `+0x0D` i8 | × 33 ms: how long it surely keeps turning toward the enemy |
| `+0x0E` u8 | clips in the chain |
| `+0x0F` i8[12] | chance in percent, one per thing the enemy is doing (§3) |
| `+0x1B` i8[5] | the chain, as animation records |

Frames count the clip's tail byte (§4), 100 or 150 time units, so one is usually
1/30 s. They are not key numbers.

Higher variants hit harder: `skinner` 3..5 → 5..10, `morlock` 7..15 → 15..25,
`wallcr` 5..7 → 5..15 (in `0x100`).

## 2. The combat block (CONFIRMED)

A variant's third pointer. `vlgra`, `vlgrb` and `vlgrc` have one without
attacks; the soul has none.

| File | Field | Values |
|---|---|---|
| `+0x00`, `+0x02`, `+0x04` i16 | stun, weakness and healing (§8) | |
| `+0x0A` i16 | reach: closer it fights, farther it chases | 1200..2000, 5000 (`walboss`). `0` is replaced at load by the longest attack distance + 200 |
| `+0x0E` i16 | distance kept behind an ally while low on health | 700, 3000 or 9600 |
| `+0x10`, `+0x12` i16 | how near Raziel's attack worries it, standing and running | 750, 1000 |
| `+0x14` i16 | crowded: closer it steps back | 500 |
| `+0x16`, `+0x18`, `+0x1A` i16 | how it drinks from Raziel: how much, from how near, how long (§8d) | |
| `+0x1C` i8 | health, × `0x100` (§8) | 0..96 |
| `+0x1D` u8 | attack count | 0..7 |
| `+0x1E` i8 | projectile record, `-1` = none | |
| `+0x20` i8[12] | dodge chances (§3) | |
| `+0x2C` i8[] | attack indices | |

The variant itself has the turn rates: `+0x1C` standing, `+0x1E` walking,
`+0x20` running.

## 3. Chances (CONFIRMED)

Every monster holds a number from 0 to 99, rolled again once per second. An
attack or a dodge happens when the number is below the combined chance of what
the enemy is doing. Positive entries combine as independent chances
(`1 - product of (1 - p)`); a negative entry lowers the total by its percent.

| Entry | The enemy |
|---|---|
| 0 | is moving |
| 1 | has its back turned (beyond 90°) |
| 2 | stopped attacking without hitting it |
| 3 | is inside the reach |
| 4 | has stood still for 4.95 s |
| 5 | attacks while moving, close and facing the monster |
| 6, 7 | escaped a grab (INFERRED) |
| 9 | was just missed by this monster |
| 10 | hit it |
| 11 | attacks, close and facing the monster |

So a `skinner` (close 70, back turned 50) attacks 70% of the seconds Raziel
stands in front of it, and 85% when he turns his back. Attacking or dodging
clears what the enemy was doing until the next sense refresh.

## 4. Speed is the clip's root travel (CONFIRMED)

The animation records leave their first two fields at `0` in the file. The
loader fills them: `+0` ground speed, `+2` travel of one pass. They come from
the root bone (bone 0) of the record's first clip.

- A root key holds the **travel of the interval it opens**, not a position. The
  travel is spread evenly over the interval. The last key covers the tail.
- A clip lasts `(keys - 1) × key time + tail` units. The tail is byte `+1` of
  the clip (100 or 150). At speed `0x1000` a section plays 100 units per 1/30 s.
- Speed = `play speed × travel × 100 / (duration << 12)`.

While a clip with root travel plays, that travel moves the body, turned by its
facing. Units per 1/30 s:

| Monster | Walk | Run |
|---|---:|---:|
| `skinner` | 14 | 37 |
| `sluagh` | 10 | 36 |
| `ronin` | 13 | 51 |
| `wallcr` | 17 | 29 |
| `morlock` | 15 | 68 |
| `hunter`, `vlgra` | 10 | 47 |
| `vwraith` | 18 | 18 |
| `aluka` on land | 6 | 6 |

Lunges agree with the records: `wallcr` attack 2 is thrown from 1000 and travels
1056; `vwraith` attack 1 from 950 and travels 750.

**For a level editor or a modder.** A monster's speed is changed in its walk and
run clips, or with the play speed of their animation records. There is no speed
field to edit.

## 5. State 1: the chase (CONFIRMED)

In this order:
1. Its own unit is not allowed: it goes back to the last allowed place, or to where it was placed.
2. Behaviour 7 and farther than distance B from where it was placed: it goes
   back there, then to state 2.
3. No enemy: state 2.
4. A projectile is possible: state 28.
5. The enemy's unit is not allowed, or behaviour 7 and the enemy is farther than
   distance B from the monster's home: state 2.
6. Otherwise it goes to the enemy, around obstacles with a path of planner
   nodes (`path-planner.md`). Closer than reach - 200 it enters state 13.

It runs (action 3), or walks (action 2) when one more pass of the walk clip
reaches the goal. It turns at that gait's rate, or twice as fast when
`(speed << 12) / rate > distance * 3`.

**State 22** plays action 9 once, a step to the right, and goes to 13: a finishing blow came too
soon ([Soul Reaver](soul-reaver.md) §5).

**State 25** plays action `0x1D` once and ends with it. With allies around it
plays `0x2A` and calls them.

## 6. State 13: the decision (CONFIRMED)

It always turns toward the enemy at the standing rate. In this order:
1. No enemy: state 2. Own unit not allowed: state 1. Fleeing: state 19.
2. At the reach or beyond: state 1 (5 with behaviour 9).
3. **Dodge.** The enemy faces the monster within 60° and the dodge chance (§3)
   holds: it plays action `0x28` or `0x29`, and does not attack until that ends.
4. **Choice.** Of the attacks aimed within 100 units of Raziel's bone 1, the one
   whose distance is closest to his.
5. **Evaluation**, first match:

| Condition | Result |
|---|---|
| behaviour 7 and he is beyond distance B + `0x280` from home | wait |
| the attack's chance (§3) fails | wait |
| he is more than 150 farther than the attack's distance | step in |
| he is more than 150 closer | step back |
| he is more than 45° off its front, or out of sight | wait |
| the nearest ally is in its attack (§8e) | wait |
| the way to him is clear of walls | attack: state 6 |

6. **Repositioning**, when no step is playing. One clip, once: action 6 ahead,
   7 back, 8 and 9 to the sides.
   - With an ally closer than 700 (§8e): to the side that the ally is not on, before anything else.
   - Waiting and closer than the crowded distance: step back.
   - Waiting otherwise: circle him, but only while he looks at the monster. It
     goes to the side he is not looking at, then to the side free of walls, and
     otherwise keeps its side and changes it one time in four.
   - The direction turns by eighths until there are 750 free units, and the step
     needs ground 200 above to 400 below.

## 7. State 6: the attack (CONFIRMED)

The clips of the chain play one after the other while the monster keeps turning
toward the enemy, and the root travel carries the lunge. After the chain it
returns to state 13.

- **What strikes.** While the hit window is open, the striking spheres (id 9) of
  the attack's bone, where the clip has that bone.
- **With a weapon in its hands** only the weapon strikes, with the spheres of its
  two edges, and only if it is in the hand of that bone. A `hunter` and a `wrshp`
  strike like this.
- **What it touches.** The body spheres (id 8) of any body, not only Raziel's. He
  has two, both on bone 1: `(-4, 2, 90)` of radius 108 and `(-4, 10, 2)` of 107.
- The first body takes the damage and the push, and the window closes. A window that
  closes without a hit sets chance entry 9.
- **Each variant has its own model** (`+0x26` of the variant), with its own bones
  and spheres. Attack 3 of `ronin` uses bone 14: the adult's model has a sphere there and the
  fledgling's has none.
- The variant's scale (`+0x14`) also scales the spheres.

## 8. Hits on a monster (CONFIRMED)

A hit takes its damage from the health and sends the monster to a state. It is
ignored by a dead one, and only one counts per frame.

| Health left | Monster | State |
|---|---|---|
| some | all | 8, reeling |
| none | vampires | 9, stunned |
| none | humans (model flag `8`) | 16, then 23: dead |
| none | `sluagh`, `vwraith` | 16, their own version (§8b): they flee |

So **bare hands never kill a vampire**. They stun it, and something else has to
finish it: a staff (`weapons.md`), the Soul Reaver (`soul-reaver.md` §5) or the world
(`vampire-deaths.md`).

- **The blow.** From the front the monster turns to the attacker, plays action 0
  and is pushed back. From behind it plays action 1 and is pushed ahead. The
  push covers its distance in its frames, fast at first and at rest at the end.
- **State 8** ends with the push, then it fights on (13).
- **State 9** plays action 5 until the stun ends (`+0x00` ms), then action
  `0x0C` once and fights on.
- **Healing**: `+0x04` per 1/30 s, up to the start value. It stops for `+0x02`
  ms after the blow that stunned it. Humans never heal.
- **States 16 and 23**: the clip of the blow, action `0x24`, and the body
  disappears 4096 ms after it fell.
- A hit also tells the monster where the attacker is.
- It draws blood (`particles.md` §11).

| Monster | Health (variant 0 / others) | Stunned | No healing |
|---|---|---|---|
| `skinner` | `0x1E00` / `0x3C00` | 5000 / 4500 ms | 7500 / 7000 ms |
| `ronin` | `0x1E00` / `0x3C00` | 6000 / 5500 | 8500 / 8000 |
| `wallcr` | `0x1E00` / `0x3C00` | 3000 / 2500 | 5500 / 5000 |
| `morlock` | `0x1E00` / `0x3C00` | 2000 / 1500 | 4500 / 4000 |
| `aluka` | `0x1E00` / `0x3C00` | 4000 / 3500 | 6500 / 6000 |
| `hunter` | `0x2000` | - | - |
| `vlgra`, `vlgrc` / `vlgrb` | `0x800` / `0x600` | - | - |
| `wrshp` | `0x2000` / `0x3000` | - | - |

Raziel's whole standing combo is `0x2F40`: it stuns variant 0, the others need a
second one.

## 8b. Running away, and the sluagh's end (CONFIRMED)

**When it runs** (states 2, 5 and 13 ask): the enemy is closer than the close
range, and one of these holds.
- Its behaviour is 9.
- It is a `sluagh` with less than `0x2000` health, and no ally is near it (§8e).
- It is a `sluagh` or a `vwraith` without health.

**State 19** plays action 3 in a loop.
- It turns away from the enemy at the variant's fourth turn rate (`+0x22`),
  to the nearest eighth that is 1000 free of walls.
- Farther than the close range it goes to state 5. Without an enemy, to 2.

**State 5** plays action 2 in a loop. For 1000 ms it looks for a place within
distance A of its home, or of itself when home is near the enemy; it never takes
one that is near the enemy. It ends within 300 of it.

**`sluagh` and `vwraith` are not finished, they are eaten:**
- They never heal.
- A blow that takes the last of their health sends them to state 16. They play
  the clip of the blow, then action `0x18` once, turn to behaviour 9 and run.
- The first time, they may leave a maggot (`player-health.md` §5b).
- From then on no blow reaches them, and they are what he can suck in (`souls.md`
  §3) with the same rules as a soul: from 7000, with the same pull. A `sluagh` stays at
  its height.
- Within `0x500`, and 200 in height, they turn to him and play action `0x2D` once. Their speed is
  what is left of the way over what is left of the clip. When it ends they are
  gone and he gets `0x2000`, two fifths of a bar, and `0x3000` for a `vwraith`.
- A `vwraith` also comes to the height of his mouth, at most 17 a frame, and bobs as a soul does. Its
  distance counts the height too.
- What goes away from him behind a wall is put on his side of it, as a soul is (`souls.md` §3).
- When he lets go they run on.

## 8c. Striking from far (CONFIRMED)

The monster record's `+0x3C` points to a list of 16-byte records. The combat block's
`+0x1E` (i8) is the one that a variant uses; `-1` is none.

| Offset | Size | Field |
|---|---|---|
| `+0x00` | i16 | speed of what it throws |
| `+0x02` | u16 | its enemy is nearer than this |
| `+0x04` | u8 | the frame in which it is thrown |
| `+0x05` | u8 | the clip of the chain that has this frame |
| `+0x06` | u8 | the bone it leaves; for flames, a bone of the weapon |
| `+0x07` | u8 | damage of the flames, `0x100` per count; what flies has its own |
| `+0x08` | u8 | kind; `3` throws what is in its hand |
| `+0x09` | u8 | what it throws: a row of the table of bolts (`soul-reaver.md` §6) |
| `+0x0B` | u8 | only once |
| `+0x0C` | i8 | percent chance |
| `+0x0D` | u8 | clips in the chain |
| `+0x0E` | u8 × n | the chain: animation records |

| Monster | Record | Reach | Thrown | Chance | `+0x07` |
|---|---|---|---|---|---|
| `hunter`, variant 0 | 0 | 4000 | clip 1, frame 11 | 25 | `0x700` |
| `hunter`, the others | 1 | 4000 | clip 1, frame 5 | 100 | `0xA00` |
| `morlock` | 0, 1 | 4000 | clip 0, frame 11 | 50 | `0x800`, `0xA00` |
| `aluka` | 0, 1 | 4500 | clip 0, frame 10 | 50 | `0x800`, `0xA00` |
| `wrshp` | 0 | 4000 | clip 0, frame 5 | 50 | `0xA00` |
| `alukabss` | 0 | 1 | clip 0, frame 14 | 100 | `0x2000` |

**When.** Chasing, and with behaviour 10 also in state 13, it goes to state 28 when it
sees its enemy, the enemy is nearer than the record says, its number of the second is
under the chance, and nobody it knows of is in the way (§8g). In state 13 it first sees whether it
dodges. One with behaviour 10 makes no other attack there: when it cannot throw, it only steps.

**What flies** leaves the bone of the record, where it is in that frame. It goes 100 in every
frame of 1/30 s and does not fall. Level it goes at the feet of its enemy, and up or down so that it comes to the
enemy's bone 1. It ends at the first thing it meets, or after 5000 ms. While the clips play the
monster turns to its enemy, and after the last one it goes to state 13.

| Monster | What it throws | Row | Sphere | Looks |
|---|---|---|---|---|
| `hunter` 0 | an arrow | 13 | 62 | model 2 of `force`, along its way; nothing at the end |
| `morlock` | a bolt | 11 | 107 | like the force bolt of Raziel |
| `aluka` | a bolt | 12 | 105 | flies with clip 9, ends with clip 10 and sound 13 at pitch -120 |
| `alukabss` | a bolt | 10 | 105 | `rahab.md` |
| `wrshp` 1 | the knife in its right hand | | its own | it turns `0x111` over in every frame, from how the hand held it |

Every row has the same weapon record: damage `0x1000` and push 200 in 4 frames. The knife has
its own, with the same numbers.

**One knife at a time.** After its throw a `wrshp` cannot throw until it is in state 13 with its
enemy within its reach. Then the knife of its left hand goes to the right one, and if that is
gone too it gets a new one. A `wrshp` of variant 0, with the `stick`, has no record.

**The hunter with flames.** A `hunter` of variant 0 has an `xbow` in its hand and any
other variant an `fthrow` (`weapons.md` §1b). The second has no attacks and a reach of
200, so it stands and throws flames as long as it sees its enemy. Its state 28:

1. It plays the first clip once and the second over and over.
2. At frame 5 of the second the flames start. They go on for 90 frames of 33 ms (the first
   i32 of what the record's `+0x04` points to), and longer while its enemy is within 1200.
   It turns to its enemy at its standing rate.
3. Then, or without an enemy, no more flames come out, but those in the air still fly and
   burn. When the last one is gone it goes to state 13.

**The jet** is a ring of 16 slots. In every frame of 1/30 s the first slot takes the way in
which the weapon points now, and all the others are 75 farther. The oldest is dropped, so
the jet is at most 15 slots, 1125, long. In the second clip its hand swings about 27° to
each side, and the jet waves after it. The way is read from the second row of the turn of
the weapon, not from a column, so it is not quite where the model points.

**What it burns.** In every frame, its enemy takes the damage of the record when:
- the enemy's bone 1 is less than 200 over or under the weapon;
- the enemy is nearer than 1200 to it;
- the slot at that distance is not empty, and its way is within `0x50` (7°) of the way
  from the hunter to the enemy.

Raziel's second without hits after each one still counts. Other enemies catch fire.
The picture is in `particles.md` §22.

## 8d. Drinking from Raziel (CONFIRMED)

A vampire (model flag 2) of variant 2 can drink. When a `vwraith` enters the body of a dead
vampire with three or more variants, the body rises as variant 2. So these are vampires that a wraith has taken, and the levels also place them:
`ronin`, `morlock`, `wallcr`, `aluka` and `skinner`, in 27 units.

- When a blow of it lands on its enemy, it keeps that in mind.
- In state 1 or 13 it then goes to **state 27**: action `0x1E` over and over, turning to its
  enemy at its standing rate.
- It goes on for `+0x1A` ms, while it sees its enemy and that one is not farther than `+0x18`.
- In every frame the enemy loses `+0x16` / 16 times as much as Raziel loses by himself in a
  frame (`player-health.md`), and the vampire gets `+0x16` / 8 of health, up to `0x6000`,
  which is more than it is made with.
- Then it goes to state 13. Whatever ends the state, also a blow, ends the thirst. It needs
  another blow that lands.

The light and the sparks are in `particles.md` §13. Raziel can move and strike meanwhile.

| Variant 2 of | `+0x16` | `+0x18` | `+0x1A` |
|---|---|---|---|
| `skinner` | 750 | 2560 | 3000 |
| `ronin` | 500 | 3000 | 3000 |
| `wallcr` | 1000 | 2560 | 3000 |
| `morlock` | 1500 | 2560 | 3000 |
| `aluka` | 1250 | 2560 | 3000 |

In the engine: `src/engine/drinking.rs`.

## 8e. Allies (CONFIRMED)

The second type mask of a variant says who its allies are.

| Kind | Allies |
|---|---|
| `skinner`, `wallcr`, `morlock`, `aluka`, `sluagh` | its own kind |
| `hunter` | villagers |
| villagers | hunters and villagers |
| `wrshp` | hunters |
| `ronin`, `vwraith`, `soul`, `kain`, most bosses | none |

**The call.** State 25, which begins when it notices an enemy beyond the notice range (1920),
calls its allies, in all the loaded units. It plays action `0x2A` for it, and `0x1D` if it has none. Command 17 of a
placed monster makes it call nobody.

**Who hears it.** Every ally closer than senses `+0x0E` (7680) to the **enemy**, not to the one
that calls. If it does not know of that enemy it takes it for one, whatever its mask says, and
goes to state 25 with its triggered behaviour: so it calls too.

**Company.** An ally closer than senses `+0x10` (9600) is known, and closer than combat `+0x0E`
(700, 3000 for `sluagh`) it is near, until it is 300 farther than that. Any monster steps aside for its nearest ally and waits while that one is in state 6 (§6), so
those of a kind attack in turns. Only `sluagh` does more:
- Alone, it does not chase an enemy that is beyond its reach: it runs away (state 19).
- With an ally that is not near, state 1 goes to that ally first.
- Running away, it comes back (state 1) when an ally is closer than the enemy.
- Hurt, it stays while an ally is near (§8b).

## 8f. Bodies that meet (CONFIRMED)

When a body sphere (id 8) of a monster overlaps one of another monster, each is moved away
from the other by the whole overlap: the two radii less the distance, along the line between
the centres. One that has not moved in that frame stays where it is. The spheres are switched
off while it is dead, impaled, held or thrown.

Raziel gives way too, and even when he stands still: he moves by the whole overlap, and a
monster that ran into him moves by it the other way. Nothing pushes him while bit `0x1000`
of his state word is set: finishing or holding a monster, sucking a soul in, holding a
block, on a wall or a ledge, casting a glyph's power, using a switch, or led by a scene
(which states these are is INFERRED from their clips and messages).
All body spheres of the monsters and bosses have the flag (`0x2000`) that this needs.

## 8g. A blow hurts whom it touches (CONFIRMED)

- The sphere that strikes hurts the first body that it touches, also that of another monster and of one
  of its kind, and then the blow is over. It pushes as its record says (§1).
- The one struck reels, is stunned or dies as from a blow of Raziel, and takes who struck
  it for an enemy (`monster-perception.md` §9). One that Raziel holds feels nothing.
- An arrow, a bolt or a knife hurts the first one it meets, but not who threw it.
- Flames burn only the enemy of the hunter: Raziel loses health, and a monster catches fire.
- Nobody throws while another one that it knows is nearer than its enemy, **behind** it and with a
  place to the side, which has a sign, under 200. It looks like a mistake of the original: who
  stands in front of it stops nothing, and is hit.
- With a wall between the monster and its knife, the knife is lost. An arrow or a bolt is made in the
  frame in which it flies, and the original cannot ask that of something new: it flies from the hand.

In the engine: `MonsterBrain::swipe`, `FrameState::hurts`, and `Region::pass_hits` for those of other units.

## 8h. Eating souls (CONFIRMED)

`sluagh` and `vwraith` have souls in their third mask: what they feed on.
- Raziel comes first for them. Without health they take the nearest of all, and a soul does not
  scare them: they run to it.
- They eat when the soul is less than 1000 from the distance of their attack. They play action `0x1E`
  and draw it as Raziel does (`souls.md` §3), from less than 7000.
- When it touches their body it is gone. They gain its juice, up to a health of `0x6000`, and go to
  state 2. One that had no health gets its glow and its behaviour back.
- They go for the souls of the units around too. In the engine the unit of the soul draws it, and hears
  of it a tick later.
- The soul knows a `sluagh` for an enemy and keeps away from it, but not from a `vwraith`.

## 8i. The wraith flies, and swoops (CONFIRMED)

A `vwraith` does not stand on the floor. Its own data has these numbers, per frame of 1/30 s.

| At | Value | What |
|---:|---:|---|
| `+0x02` | 325 | so high over its enemy it swoops |
| `+0x04` | 25 | its height changes so much on the way |
| `+0x06` | 8 | the same as it chases |
| `+0x08` | 15 | the same as it fights |
| `+0x0A` | 2500 | nearer than this it strikes |
| `+0x0C` | 2499 | farther than this it swoops |
| `+0x0E`, `+0x0F` | | the clips of how it begins and goes on |
| `+0x10` | 2 | the attack at the end |

- It swoops in state 1, when its enemy is not higher than it. Else it chases, and comes to the height
  of its enemy.
- The root of the second clip stays where it is. The clip's record says how fast it goes: 80 a frame.
- In states 6 and 13 it comes to the height of its enemy. Where it is not level with it, it does
  not strike.

## 8j. When Raziel is left alone (CONFIRMED)

- Nobody begins an attack on him while he faces another one (`facing-an-enemy.md` §2), while he
  finishes one, or in the pause after a blow.
- An attack turns to him as it goes on. Once it has gone on for the frames at `+0x0D` of its record it
  turns no more to him if he is in the stance: then he can step aside.

## 8k. Humans kneel, and villagers cower (CONFIRMED)

The record of a human has a list of clips of its own at `+0x08`: the first is kneeling and the second
rising. A villager has a third, cowering. A `hunter` has the first two, and a `wrshp` none.

**Kneeling** is in state 2, before all else that it does.
- Raziel has to be its friend (`monster-perception.md` §3), and the nearest that it knows of its
  allies, hunters and villagers among them, dead or not.
- Nearer than 2000, with no enemy as near, it plays the first clip over and over. The first time
  through it turns to him at its standing rate.
- From then on, when he is 2000 away or an enemy is nearer than that, it plays the second clip once and rests again.
- Meanwhile it takes no account of an enemy farther away. When he is no longer the nearest friend, it does
  what it always does in state 2.

**Cowering** is in state 19, of villagers only.
- With its enemy nearer than `0x280` it plays the third clip over and over, and turns to it at its standing rate.
- As it begins it cries: sound `0x1CA`, or `0x1CB` for a `vlgrb` (`sounds.md`).
- When the enemy is farther or gone, it begins state 19 again and runs.

In the engine: `monster_manners.rs`. What the original does besides, an achievement the first time that
somebody kneels in the city, is left out.

## 9. In the engine

- `monster_moves`: attacks, combat blocks and clips, read when a model loads.
  The clips come from `OBJECT/<NAME>.SRA` beside the archive; without the file
  the monster has no clip data.
- `--actor-census` prints them per model.
- `monster_hurt`: health, the blow and states 8, 9, 16 and 23.
- `soul_eater` and `swoop`: §8h and §8i.
- `flame_thrower`: state 28 of a hunter with flames, and the jet.
- `thrown`: state 28 of the others. `force::Bolt` flies, `FrameState::flying` has the arrows and
  knives to draw, and `frame::arms` the hands of a `wrshp`.
- `monster_ghost`: states 5 and 19, and how he sucks in a weak `sluagh`.
- `monster_fight`: the clip that moves the body, the chase, the decision and the
  attack.
- `actors`: a monster is drawn facing where its AI faces, with the clip its
  state plays, on the monster's own clock. The window reads the clips from the
  `OBJECT` folder beside the archive unless `--sra-dir` names another.
- A hit goes to Raziel's health (`player-health.md` §3b) and makes him reel (§3c), with its pause of one
  second without further hits.
- `FrameState::tick_monsters` moves the body: walls stop it, the floor carries
  it within 128 units per step, and at an edge it goes down or stops (`monster-wander.md` §4).
- What it does before it notices Raziel is in `monster-wander.md`.

**Differences from the original:**
- While a clip blends in, Raziel's spheres go straight from where they were to where the
  clip has them, instead of by the turn of the bones.
- A boss does not give way to him.
- Of two bodies only the spheres that overlap most count. Bosses, their parts and those
  that a scene leads are not moved. The original has its own functions for some bosses.
- Without the clips on disk, a blow lands when he is within the attack's distance
  + 150, 45° of its front and 250 of its height.
- The room around it is measured when it is needed. The original refreshes one
  of eight directions per frame.
- Each monster has its own random sequence. The original shares one.
- Chance entries 6 and 7 stay off: nothing grabs him yet.
- Running, it also leaves a way its body does not fit. State 5 goes straight to
  its place and gives up after 4000 ms.
- The bodies that Raziel, his weapons and his bolts hit are where the clip of the
  monster has them, without the blend from the clip before. One that stands idle has them as
  its first idle clip begins.
  The walls that stop its body do too, except for bosses (`engine-collision.md`).
- Bodies do not burn or break. A dead human's soul comes out (`souls.md`).
- A possessed vampire that drinks from another monster grows stronger, but that one loses nothing.
- Behind a warp gate nobody hears a call or counts as an ally.
- A monster knows of its allies at every tick, not at its turn, and takes no account
  of those without health.
- The soul lists no clip for its actions, so its state 25 still does not end.


**Measured**, 15 s in the spectral realm in the 69 units with ghosts and souls: in 41 of them one went for
a soul, and in 14 a health of `0x2800` had become `0x4800`. Wraiths swooped in 15.

**Measured**, 10 s standing at the start: Raziel is hit in 19 of the game's
units. With him 1100 from a monster for 500 ticks, `aluka` threw bolts in eight units, `morlock`
in four and a `wrshp` its knife in `cathy25`; none had a wall at its hand. In `fill1` a `morlock` hits for 18750 (`0xF00`) about once per second.

## 10. UNKNOWN

- Chance entry 8.
- Which grab messages set chance entries 6 and 7.
