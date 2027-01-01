# Zephon in `cathy55` (`walboss`, `walbosb`)

The fight at the end of the Silenced Cathedral, after which Raziel can climb walls.
Read in the binary (CONFIRMED) unless it says otherwise. `tools/py/boss_zephon.py`
prints the data. The names of the messages and states are ours.

Zephon does not leave his place. His four legs are monsters of their own, so the fight
has five: `walboss` (kind `0x10102`) and four `walbosb` (kind `0x410002`). They are
in both realms, but only act in the material one. Two more objects are in no placed record: the egg
`walbose`, and the sting `walbosc` that comes out of the floor.

The way to win: hit a leg and he lays an egg. Take it, light it at `walfire`, by the way
in, and throw it at him before it hatches. Three burns kill him.

## 1. Data

Counts are of 33 ms unless it says ms. Angles are 4096 to a turn. `+0x04` of the monster
record has the numbers of each kind and `+0x08` its list of clips.

### The body

| Offset | Value | Meaning |
|---|---|---|
| `u8 +0x00` | 35 | the bone the egg hangs from |
| `u8 +0x01`, `+0x02` | 40, 66 | frames of the second clip of laying: the egg comes out, it falls |
| `u8 +0x03` | 3 | burns that kill him |
| `i16 +0x04` | 1024 | how far his upper body turns to each side |
| `+0x06` | 60 | how long he burns |
| `+0x08` | 3 | the bone that turns, by 600/1024 of that angle, about `z` |
| `+0x0A`, `+0x0C` | 300, 30 | between two stings, and from when one aims to when it comes |
| `+0x0E`, `+0x10`, `+0x12` | 250, 150, 150 | the egg lies, hatches, and holds Raziel when it opens in his hand |
| `+0x14` | 640 | a fire this near lights the egg |
| `+0x16`, `+0x18` | 768, 6 | with his body turned less than this he uses the first 6 attacks, else the rest |
| `+0x1C` | 7 × 3 | per attack: how much farther than its distance the victim may be, how much nearer (negative), and the health it needs |
| clips (`+0x08`) | 8, 9, 14, 15, 23 | lays, goes on laying, hurt, hurt with one life left |

Every attack needs `0x3000` of health, which is all he has. So after a blow he does not
attack until his health is back (150 per frame of 1/30 s).

### A leg

| Offset | Value | Meaning |
|---|---|---|
| `i16 +0x00` | 1024 | how far it turns from where it was placed |
| `+0x02` | 512 | how far it leans, about `x` of bone 0 |
| `+0x04`, `+0x0A` | 60, 30 | the first attack aims, and then waits, before it strikes |
| `+0x08`, `+0x06` | 60, 90 | the second attack aims, and stays stuck after it |
| `+0x0C` | 4 | how often in all the legs leave a blow to a nearer one |
| `+0x10` | 2 × 2 | per attack: how much farther and nearer the victim may be |

Health `0x1700`.

### Attacks

| | From | Bone | Damage `+0x07` | Strikes, clip:frame | Clips |
|---|---:|---:|---:|---|---|
| body 0 | 1200 | 34 | 32 | 0:5 to 0:10 | 11 |
| 1, 3 | 2200, 1600 | 33, 30 | 32 | 0:10 to 0:25 | 6 |
| 2, 4 | 1600, 1300 | 26, 23 | 32 | 0:10 to 0:25 | 5 |
| 5 | 2400 | 11 | 42 | 1:19 to 1:36 | 2, 3 |
| 6 | 1200 | 34 | 32 | 0:5 to 0:15 | 27 |
| leg 0 | 3000 | 3 | 48 | 0:5 to 0:20 | 5, 3 |
| leg 1 | 2000 | 3 | 24 | 1:5 to 1:10 | 1, 2, 4, 10 |

A blow opens when the clip that plays passes the first frame and closes when it passes
the second or when it lands. A leg does not use the bone of the record: the first of its
striking spheres does it, that of bone 2. The clip in which the first attack of a leg
aims opens it, and the blow comes in the next one.

## 2. Messages

`0x1000017` goes between them and also from the scripts (`monster.33`).

| To the body | |
|---|---|
| 0 | the legs get 0, and he is dead |
| 1 | he lays an egg, unless there is one |
| 2 | a burning egg met him: he loses a life, and the legs get 1 |
| 3 | a leg is gone: unless he lays or burns, he suffers, and the legs get 1 |

| To a leg | |
|---|---|
| 0 | dead, but it stays in sight |
| 1 | it draws back (clip of action 0, over and over) |
| 2 | it goes on |

`monster.38` of the body answers 1 when he has no life left. A message is not queued: who gets
it changes its state at once.

**A change of realm** (`0x1000020`) stops both as it begins: they go to state 2, and he forgets a
burn or an egg, begun or not. He does not forget that he lost a leg. The legs that drew back for
a burn are then never told to go on, so a blow sends each back again until he tells them 2 once more.

In the spectral realm they do nothing, whatever befalls them. Both show themselves now and then
(`particles.md` §18), and back in the material realm they still wait until they have done so to the end.

**A scene** that holds them makes them stand in state 2, the body not turned, and the legs as
they were placed.

## 3. The body

- **2, stands.** His body turns back. He rests with a clip that chance picks by its weight each time
  one ends (4, 1 and 7 of his list, by 50, 10 and 10). What waits comes first: a burn, then an egg, then
  the loss of a leg.
  - Burn: a life less. If one is left he plays the clip of the pain for 60 counts. Then
    the legs get 2.
  - Loss of a leg: the same clip for 1485 ms, the legs get 2 and he tells himself 1.
  - Egg: the clip 8, then the 9. The egg comes out at frame 40 on bone 35 and falls at 66.
  - Otherwise he goes to 25 when he has just noticed his victim, and to 13 with it nearer
    than 5000.
- **25, notices.** The clip of action `0x1D` once, and 13.
- **13, fights.** His body follows the victim. Among the attacks he may use, the one whose
  distance, with the scale of his variant, is nearest to the victim's. It needs its
  chance, and the victim inside its window.
- **6, attacks.** The clips in a row. He goes on turning. Then 13.
- **8, struck.** While he lays, burns or suffers nothing happens. With a leg alive he
  flinches. With none he lays an egg.

A weapon does nothing to him but this: his health always comes back.

## 4. A leg

It turns with its *back* to the victim if that is within 1024 of its place, and leans
backwards over it; on the other side it faces it. With the victim at the angle `s`
below it, it leans `0x400 - s + 0x80`, or `s - 0x400 + 0x80` when it faces it, at most
512 each way.

- **2** back to its place. **13**, with a victim nearer than 5000: it turns, and attacks
  when it is aimed and no other leg is nearer to the victim.
- **6.** The first attack aims for 60 counts, waits 30 and strikes. The second aims for 60,
  comes down, stays stuck for 90 and gets loose: the moment to hit it. While it aims, a
  leg with another one nearer to the victim leaves it the blow, until they have done so
  four times. That count goes back to 0 when one strikes.
- **8, struck.** It flinches, and he lays an egg.
- **Facing it.** Raziel can turn to an enemy whose model has the header flag `0x20000000`, and that of a
  leg has not. An object that nobody sees (`autoface`) has it: for as long as the leg is stuck it lies at
  the sphere of the leg, of those that take blows, that was nearest to him.
- **16**, without health: it tells him 3 and breaks in pieces.

## 5. The egg

A weapon of the heavy class that burns, with damage `0x3000`. It is not lit when it comes
out. It lies for 250 counts and hatches for 150 more, and the time begins again when
Raziel picks it up. Any burning weapon nearer than 640 lights it, and so does `walfire`,
which can also be used like any fire.

- It falls 60 ahead of him and 40 up in a frame, and 16 less in each. Meanwhile it points the way that
  it goes, and a quarter turn from it. What it touches first stops it, as it is then.
- Thrown at the body it breaks open there. If it burns he gets 2.
- When its time is over it opens. If Raziel has it in his hand, what comes out holds him
  for 150 counts, in which he plays clip 6 of the file of the egg.
- Frame 3 of the clip with which it opens (3, or 4 while it burns) throws the pieces of
  its shell, and the scale of the clip shrinks what is left. The flame goes out at its end.
- It leaves 3960 ms after it began to open. Until then he lays no other.

## 6. The sting

Only in the spectral realm: while the body is in state 2, Raziel on a face with the texture attribute `0x100` starts
the count of 300. After it the sting aims: 30 counts later it comes out where the victim
was, looking at the body, plays its clip once and hurts with `0x2000`. Leaving those
faces starts the count again. 116 faces of `cathy55` have the attribute.

The released game never shows it (CONFIRMED). All 116 are in the terrain group 4, far to
both sides of the lair, which is hidden and open from the start, and no script of
any level turns it on. The code and the model are left over. A level that shows the
group, or paints other faces with the attribute, gets the sting back.

## 7. The scripts

Event 3 begins the first scene (−1) when Raziel comes near enough, which lets the five go.
When he has no life left, event 4 begins −4: there he gets 0, and Raziel the climb
(`player.6F = 1`). −6 plays when Raziel comes back to the fight.

## 8. In the engine

`engine::zephon` has the body, the legs and the sting, `frame::brood` the messages, the
egg and the floor. `play` turns the waist and leans the legs (`bend_monsters`), and loads
the egg and the sting with a unit that places `walboss`.

- He and his legs are 1.2 times the size of their models (`monster-params.md`), and so are
  the spheres that strike and that are struck. From too near, a blow at a leg meets his body.
- What a leg and the body tell each other arrives at the end of the tick of 1/60 s, not in the middle of it.
- The pieces of the shell start from the pose that it has as it breaks, with the sound `0x2A4` of its record.
- A blow on him makes a white flash, and no blood. His legs bleed and keep the marks as other monsters do.
- Against a wall the egg goes on falling. In the original it would stay in the air, but no wall is that near.
