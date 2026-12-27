# particles - flames, smoke and souls (2026-12-18)

Objects throw particles: small squares that face the camera and add their
light to the picture. Fires, torches, souls, dust and the health pick-ups all
work this way. Read from the PC game and its data.

## 1. What an object starts with

| Object header | Meaning |
|---|---|
| `+0x36` u16 | how many effects it has |
| `+0x38` u32 | pointer to them, 4 bytes each: a type and three arguments |

| Type | Effect | Arguments |
|---:|---|---|
| 1 | a torch (§4) | bone |
| 5 | an emitter of the shared table (§2) | entry, bone if not 0, frames it works if not 0 |
| 7 | a glow of the shared table (§5) | entry, bone, second bone |
| 14 | a bolt of the shared table (§7) | entry, first bone if not 0, second bone if not 0 |
| 15 | a ring of the shared table (§6), only when something starts it | entry, bone if not 0, bone it follows if not 0 |
| 18 | the same ring, also from the start | as 15 |
| 16 | a flash of the whole screen (§8), only when something starts it | entry |
| 6 | a trail of the shared table (§9) | entry |
| 13 | a cone of light between two bones (§10), for ever | first bone, second bone, colour of table 6 |
| 2 | a glow of 50 by 100 about a bone, for ever | bone, colour |
| 3 | a glow of 65 along bones that follow each other, for ever | first bone, how many, colour |

No object starts with types 2 and 3. Their colours, from 1: `10 C8 10`, `10 10 C8`,
`A0 00 18`, `E4 93 00`, `10 10 A0`; any other value is `80 40 00`.

The other types, read only as far as how they start:

| Type | Effect |
|---:|---|
| 12 | an emitter of the table, its box taken from the object's placement. No object or clip uses it |
| 17 | the object breaks into pieces (`weapons.md` §10) |
| 8 | it lets the wave of a glyph go (`glyphs.md` §3). Only Raziel's clips use it |
| 10, 11 | snow and rain, as the scripts start them (`weather.md`): how much, in percent. No object or clip uses them |
| 4, 9 | nothing |

Types 19–21 make the pad vibrate (`pad.md` §5).

A weapon that burns starts its effects when it is lit and ends them when it
goes out. `tools/py/effect_census.py` lists the effects of every object, and with
an object's name it decodes its emitters.

## 1b. Effects that start later (CONFIRMED)

- **Clips.** An event of type 1 in the list of a clip (`sra-anim-list.md` §6b)
  holds the same four bytes as an effect of the object. Raziel has 207 of them in
  28 clips, mostly for his glyph spells and the Soul Reaver. `tools/py/clip_effects.py`
  lists them all.
- **Scripts.** Object attribute `0x37` starts the effect with that number in the
  object's own list, or all of them without a value. 17 units set it, 235 times:
  explosions (`comblst`), the burning beams of `skinnr1` (`skplank`), the blood of
  the mashers of `skinnr9`.

Started this way, an emitter also works when `+0x02` of its entry is 0. It ends
after its time, or with its object. While the object is hidden it throws
nothing, but its time goes on.

## 2. The shared table

The object `particle` of `BIGFILE.DAT` holds it. Its object data (`+0x1C`)
starts with eight pointers, numbered from 0 here. The first is the table of
emitters, `0x30` bytes each:

| Offset | Type | Meaning |
|---|---|---|
| `+0x00` | i16 | size: half of the side is size + 1 |
| `+0x02` | i8 | 1: it works from the start; 0: something has to start it |
| `+0x03` | i8 | 0 free, 1 repeats the moves of its bone, 2 appears between two bones, 3 a streak |
| `+0x04` | i16 | spread about the bone, on each axis |
| `+0x06`, `+0x07` | i8 | bone, and the other end for 2 |
| `+0x08` | i16×3 | speed a frame |
| `+0x0E` | i8 | 1: red and blue change places in the spectral realm; 2: with the Soul Reaver of fire (§19) |
| `+0x0F` | i8 | not 0: the speed is exact; otherwise each axis takes from −1 to 1 of it by chance |
| `+0x10` | i8×3 | added to the speed every frame |
| `+0x13` | i8 | 0: the sprite is of `particle`; otherwise of the object itself |
| `+0x14`, `+0x18` | u8×3 | first and last colour; 128 leaves the sprite as it is |
| `+0x17`, `+0x1B` | i8 | model and sprite (§3); sprite −1 is none |
| `+0x1C` | i16 | frames the emitter works, −1 for ever |
| `+0x1E` | u8 | frames a particle lives |
| `+0x1F` | i8 | not 0: it is on what this object carries (§19) |
| `+0x24` | i8 | particles a frame; −n is one every n frames on average |
| `+0x25` | u8 | sway of the height where they start, 0 to 4 |
| `+0x26` | i16 | taken from the scale every frame |
| `+0x28` | i16×3 | offset from the bone |
| `+0x2E` | i16 | first scale, 4096 is 1.0 |

A frame is 1/30 s. A particle dies at the end of its life or when its scale
reaches 0. Particle `i` of the `n` that an emitter makes in a frame, from 0, is not in the picture
until `1 + i / n` frames after that frame began: by then the picture has the bones where they were when it was
made, and they come out one after another. The drops of blood, the flashes and the sparks wait one frame. Its colour goes evenly from the first to the last. `+0x20` and `+0x22`
are copied to the emitter but do not reach its particles.

## 3. Sprites

A sprite is a 16-byte face record (`object-textures.md`). The second face of
the model points at its own record, and sprite `n` is `n + 1` records after that
one. Only the corners of its square count.

Every particle adds its light. With bit `0x40` of its attribute word (`+0x06`)
it adds a quarter, with `0x20` alone all of it. Nearly all flames have the second.

## 4. The torch

It has no entry. Two emitters use sprites 0 and 1 of the torch's own model 1:
size 48, life 16, shrink 100, orange (`F0 40 00`) to black, rising by 1.

| | Spread | Speed | Count |
|---|---:|---|---|
| flame | 16 | 48, 32, 56 | one every 5 frames |
| core | 8 | 24, 16, 16 | one a frame |

A third throws a spark a frame with sprite 1 of `particle`: size 10, spread 20,
speed 128, life 15.

The flame repeats 110/128 of the moves of the torch, so it lags. When that is
41 or more in a frame, it stops rising and loses 3/2 of the way in scale: a
swing makes the flame smaller.

## 4b. Streaks

An emitter with `+0x03` = 3 throws lines. Each starts by chance in the box of kind
2, about its bone or up to the bone of `+0x07`, and its speed is the way to the bone
divided by its life, so it ends there. The line goes from where it is to where its
speed takes it in a frame. It is 2 units wide and has the first colour at its tail and
the second at its head. They do not change in its life, and the sprite and the size do
not count.

## 5. Glows (CONFIRMED)

Table 2, `0x18` bytes each:

| Offset | Type | Meaning |
|---|---|---|
| `+0x00` | i8 | 1: it works from the start |
| `+0x01`, `+0x02` | u8 | bone and second bone, when the effect names none |
| `+0x03` | i8 | 0 or 1: about one bone; 2: from one bone to the other; more: along that many bones from the first |
| `+0x04` | u8 | its first colour in table 6 |
| `+0x05` | i8 | not 0: it is on what this object carries (§19) |
| `+0x06` | i8 | how many colours |
| `+0x08` | u32 | frames that all its colours but one take |
| `+0x0C`, `+0x0E` | i16 | half of its width and of its height; only the first counts along bones |
| `+0x10` | i32 | frames it lasts, −1 for ever |
| `+0x14`, `+0x16` | i16 | frames to come and to go, when it ends |

All 40 entries are about one bone. Table 6 has 16 colours of 4 bytes. With several,
the glow goes evenly from each to the next and from the last to the first.

It is light without a texture, added to the picture: a fan of 16 triangles, with the
colour in the middle and black at the rim.

- **About one bone** it is an oval that faces the camera and turns half a turn a
  second. It fades in the fog.
- **Along bones** there is one for each pair, and it goes on past both bones by half
  the way between them. Its middle line is that of the bones on the screen, and it is never
  wider than long. The fog does not change it.

An effect of `n` frames is in the picture `n` times: the original removes it at the
start of the next frame.

## 6. Rings (CONFIRMED)

Table 4, `0x30` bytes each:

| Offset | Type | Meaning |
|---|---|---|
| `+0x01` | i8 | not 0: it is on what this object carries (§19) |
| `+0x02` | i16 | frames it lasts; −1 until its size reaches the end, −99 for ever |
| `+0x04` | i16×3 | offset from the bone, only when it follows none |
| `+0x0A` | i16 | bone it follows, −1 none |
| `+0x0C` | i8 | bone where it starts |
| `+0x0E`, `+0x14` | i16 | radius at the start and at the end |
| `+0x10`, `+0x12` | i16 | added to the radius for the middle circle and for the outer one |
| `+0x16` | i16 | radius from which its colour changes |
| `+0x18` | i32 | added to the radius every frame |
| `+0x1C` | i32 | added to that speed every frame, 4096 to the unit |
| `+0x20`, `+0x22`, `+0x24` | i16 | heights of the inner, the middle and the outer circle |
| `+0x26` | i8 | not 0: it flickers |
| `+0x27` | i8 | kept by the original, which does not use it |
| `+0x28`, `+0x2C` | colour | at the start, and what it turns into |

It is two bands of 32 parts, from the inner circle to the middle one and on to the
outer one. The middle circle has the colour and the others are black. It fades in the
fog. One that follows a bone also turns with it; any other stays level where the bone
was when it started, 11 units higher.

Past the radius of `+0x16` the colour goes to the second one, which it has at the end
radius, or at the start radius when it shrinks. Beyond that it is black.

One that flickers has its middle circle at the outer width and height, and each of
its colours goes from 1/8 to 3/8 of itself and back, at its own pace: 256 steps, of
which red does 11/16, green 7/16 and blue 5/16 in a frame.

## 7. Bolts (CONFIRMED)

Table 3, `0x28` bytes each:

| Offset | Type | Meaning |
|---|---|---|
| `+0x00` | i8 | 1: red and blue change places with the Soul Reaver of fire (36 to 38 only, §19) |
| `+0x01` | i8 | not 0: it is on what this object carries (§19) |
| `+0x02` | i16 | frames it lasts |
| `+0x04`, `+0x06` | i16 | phase of its wave, and what each frame adds |
| `+0x08`, `+0x10` | i16×3 | offsets of its ends, turned as their bones |
| `+0x0E`, `+0x0F` | u8 | bones of its ends, when the effect names none |
| `+0x16` | i8 | bone in whose space it winds, −1 none (48 and 50 only) |
| `+0x17` | u8 | steps |
| `+0x18`, `+0x24` | i16, colour | half of the width of its wide light, and its colour |
| `+0x1A`, `+0x20` | i16, colour | the same of its narrow light |
| `+0x1C` | i16 | height of its wave |
| `+0x1E` | i16 | jitter |

Its points are evenly along the line between its ends. Each is moved up by a wave that
is 0 at both ends, and by chance on the three axes up to half of the jitter. The moves
in x and y also follow a wave, four to the length. One that winds is a spiral along z
of the bone instead, an eighth of a turn for each step.

The chances are new in every frame, and the half frame between two has the middle of
both. Each light is a band that faces the camera, with twice its colour along the
middle and black at both edges. It starts as a point. The fog does not change it.

## 8. Flashes (CONFIRMED)

Table 5, `0x0C` bytes each: i16 `+0x02`, `+0x08` and `+0x0A` are the frames it comes,
stays and goes. `+0x04` is its colour, with twice the light when `+0x07` is 1. It is
added to the whole picture.

## 9. Trails (CONFIRMED)

Table 1, 16 entries of `0x14` bytes:

| Offset | Type | Meaning |
|---|---|---|
| `+0x01` | i8 | 1: it works from the start |
| `+0x02`, `+0x03` | i8 | bones; the second has to be the higher number |
| `+0x04` | i8 | 1: along all the bones from one to the other. Only 2 and 7 have it, with bones that follow each other, where it is the same |
| `+0x05` | i8 | not 0: it is on what this object carries (§19) |
| `+0x06` | i16 | frames it is made for, −1 for ever |
| `+0x08` | i16 | frames that each piece stays |
| `+0x0A` | i16 | how much of its light is gone from the start, of `0x1000` |
| `+0x0C`, `+0x10` | colour | first and last |

Every frame it leaves the piece that the line between its bones swept since the last
one. The middle of the line has the colour and both bones are black. A piece loses its
light evenly until its time is over, its older edge one frame ahead, and goes from the
first colour to the last. It is added to the picture and fades in the fog.

Only two of Raziel's clips start entries, 12 to 15. Most trails are those of **his
blows**: each attack record has its own bones, times and colours (`player-combat.md`
§1). The bones are his, or those of the weapon in his hand. One that burns takes its
two colours from `+0x04` and `+0x08` of his data block. The records:

| Combo | Bones | Colours |
|---|---|---|
| bare hands | 30 → 33 and 40 → 43 | `10 80 FF` |
| staff | 0 → 1 and 4 → 5 | `25 28 2F` |
| torch | 4 → 5 | `FF C8 4B` |
| Soul Reaver | 0 → 1 | `10 80 FF` |
| heavy | 0 → 3 | `64 64 64` |

The Soul Reaver takes its own colour instead, and ends in black.

## 10. Cones of light (CONFIRMED)

Two objects start with two each, `lbfill` (`fill1`) and `lbintv` (`intvaly1`). A cone
is a band of 32 parts that faces the camera, with the colour along its middle and
black edges. Half of its width is 96 at the first bone and 0.129 of its length more at
the second. Its light grows from nothing to its middle and goes again. It fades in the
fog.

## 11. Blood (CONFIRMED)

A blow that lands tells its victim, apart from the damage, where it struck and how
fast that point moves: the place of a bone of the attacker and how far it went since
the last frame. It also says how many drops, and what kind of wound it is.

| What strikes | Bone | Drops |
|---|---|---:|
| Raziel's bare hands | 31 and 41, those of the record's `+0x08` | 32 each |
| a weapon in his hand | the one of the sphere that touched | 50 |
| a thrown weapon | 1 | 50 |
| a monster's attack | its record's `+0x08` | 2 for each `0x100` of damage |
| a marker that impales | the victim's own, `+0x22` of its data | 16 |
| fire, water or sun that kills | the same | 1 |
| a wall it is thrown against | the same | 0 |

Every monster answers with its own colour. Raziel always answers with 64 drops,
whatever the blow asks for.

| Victim | Colour | Size | Falls | Flash |
|---|---|---:|---:|---|
| most monsters | `D0 00 18` | 16 | 2 | yes |
| `sluagh`, `vwraith` | `00 80 30` | 16 | 2 | yes |
| `kain`, `skinbos`, `alukabss`, `roninbss`, `walboss` | none | | | yes |
| Raziel | `10 80 FF` | 8 | 0 | no |
| the soul | none | | | no |

Drop `i` of `n`, counted from 1, leaves with `i / 128` of the blow's movement per frame,
plus a chance of -4 to 3 on each axis. So the fastest of 32 takes a quarter of it, and
they stretch into a line. They use sprite 1 of `particle`, live 16 frames and turn black
over them. The flash is sprite 0, white, of size 96, for 8 frames.

Two more things happen by themselves, only to the monsters of the first row:

- Thrown against a wall without any health left, it loses 4 drops in every frame from
  the bone `+0x18` of its data, for as long as it does not heal.
- A vampire of variant 2 has a blue spark (`28 28 FF`, sprite 2, size 24, 16 frames) come
  out of one of its bones, any of them, in every frame while it is not dead.

**A weapon through the body** draws more, always in `FF 00 18`, with sprite 1, falling 2 more each frame. It comes from the
bone `+0x25` of the monster's data (2 for all that can be run through), at two frames of its clip: that of
action `0x0D` while Raziel pushes the weapon in, or the one of state 3 for a thrown staff. A frame is `+1` of the clip, 100
for these: 1/30 s.

| When | What |
|---|---|
| frame `+0x26`, 11 | a burst of 63 drops of size 16 that live 22 frames. Drop `i`, from 1, leaves with `i / 64` of how far the bone went in the last frame, and from -7 to 8 on each axis |
| frame `+0x27`, 20 | it runs for 80 frames: 10 drops each of size 14 that live 10, within 10 of the bone, with a speed up to 16 on each axis |
| a marker impales it | the same as at frame 20, at once |

A monster that burns, or that the water killed, throws flames or steam of its own:
`vampire-deaths.md` §3b.

## 12. The light of a circle (CONFIRMED)

One that runs in circles leaves a band of light: Raziel between his bones 1 and 18 from the
first lap around something (`constrict.md`), and Dumah between his 1 and 3 while he runs around
his victim (`dumah.md`). There is one band at a time.

- Every frame adds what the line between the bones swept, in two halves. The colour is
  `40 40 E8`, whole along the middle and half of it at both bones.
- A piece loses 76/4096 of its light in a frame and is gone after 40. The rim goes out first.
- If the circle is broken off, what there is just fades.

**Closed**, on Raziel's second lap or when Dumah has gone round, every piece begins again. Its
older side stands in the middle of the circle, three times as tall. Its newer side is a quarter as
tall and 896 from the middle, in the direction where the piece was. It comes nearer by 40
and turns back by 64/4096 of a turn in a frame, so all of it winds into the middle in 23 frames.
The colour goes from `80 80 80` back to its own, and the light goes by 102/4096 in a frame. Here
the rim is black.

## 13. The light of the drain (CONFIRMED)

While a monster drinks somebody's life:

- a band as those of §7 goes from the bone it looks from (`+0x19` of its data) to Raziel's bone
  14: 24 steps, half as wide as 96, colour `60 60 D0`, a wave of 80 that moves on by 80/4096 of a
  turn in a frame, and no jitter;
- every frame a spark (sprite 0, `60 60 FF`, size 24, 20 frames) leaves one of Raziel's bones,
  from the 14th on, for the same bone of the monster, and goes 1/48 of the way in a frame.

Dumah does so, and the monsters that hold somebody. Those holds are not modelled yet. A victim that is
not Raziel gives only sparks, from any bone.

## 14. A body that burns away (CONFIRMED)

A dead body lies where it is while its soul is out. Once Raziel has eaten the soul, or if there was none, a
plane goes through it in 4096 ms and nothing is left behind it. The body is then gone. That of a human does
not burn: in the same 4096 ms it only turns transparent (§18).

- The plane goes from the monster's bone `+0x19` to its bone `+0x21`, at a right angle to the way
  between them. It starts an eighth of that way before the first and ends as much after the second.
- What is less than 4 units ahead of it is drawn in plain `FF 80 00`, without texture or light.
- Every face that the plane goes through throws a spark in each frame, five times of eight: from where
  the plane leaves the side of the face, up to 2 away. It has sprite 1, size 10, the same colour, and goes black
  in 7 frames. It leaves with -15 to 16 across and 0 to 15 up a frame, and falls by 1.

The remaster cuts the body in its shader. The same shader can draw a ring of light 2 wide along a plane
without cutting; Raziel has one (§15).

## 15. The ring of a heartbeat (CONFIRMED)

With less than half a bar in the material realm, each beat of Raziel's heart (`player-health.md`)
shows a ring of light on him: his skin is plain `10 80 FF` where it is less than 1 from a plane.

- The plane starts 512 over his feet and goes down to them at an even speed, in
  `((beat - 50000) * 300 / 31250 + 750) * 1000 / 1200` ms, where `beat` is the time to the next one: 375 to
  625 ms. A frame counts 33.
- It leans 200/4096 of a turn, and where it leans to goes round once in 1000 ms, from a random start.

## 16. The marks on the skin (CONFIRMED)

A monster with red blood that is not a boss keeps up to four marks. Each is a place on the model at rest, a
reach, a colour and a strength. For every pixel of the skin

`texture *= mix(1, colour, clamp((reach - distance) / reach, 0, 1) * strength)`

with the distance on the model at rest, so that a mark moves with the skin. The strength may be over 1.

**A blow** lands where the bone that strikes is. `lost` is the health that is gone after it, of 256.

- The mark is at the vertex nearest to it, by the largest side in the space of its bone; bone 0 does not
  count. It reaches 100, with a strength of `lost / 128`. Its colour is at `+0x3F` of the variant, three bytes:
  `FF 00 00`, and `FF 19 00` for `morlock` and `aluka`.
- A blow less than 50 from a mark renews its colour and strength. Otherwise it takes the slot after the last one.
  The first goes in slot 1, and only as many slots as there are marks are looked through from slot 0. So the newest
  is not found until there are four, and two equal blows make two marks.
- The white flash (§11) is where the blow landed, or at that vertex if it is 51 away or more; for fire, over 300.
  A blow on one that has lost no health yet does not flash.
- The vertices have a colour too. Nearer than 100 it goes over to that of the mark by
  `min(256, (100 - distance) * lost * 2 / 100)` of 256. If the nearest vertex is 51 away or more, the same
  is done again from that vertex. This picture only uses the colour of vertex 0, which the whole body takes.

**Fire** (contacts `0x10`, `0x20` and `0x40`, and catching fire) makes one mark that reaches 2400, with strength 1,
in grey 128, half as light each further time down to 64. The vertices turn `(distance << 12) / 600 >> 4` grey, at
most `FE`. If the nearest is over 300 away it counts from that vertex. A blow does not take its slot.

**In flames** every frame takes 2 from each channel, of the vertices and of the marks.

**Healing** takes them off. In a frame in which health comes back, if the darkest channel of the last vertex
struck is under `(255 - colour) * (256 - lost) / 256`, the marks and the vertices gain 8. A white mark
is gone, and with full health all are.

**Melchiah** has one more for every gate that wounds him, at the vertex nearest to 640 over his feet: it reaches 200 for
each wound, with strength 2, and stays.

## 17. The glow of the ghosts, and transparent bodies (CONFIRMED)

**The glow.** A `sluagh` and a `vwraith` have one from birth, of the kinds of §5, in one colour:

- `sluagh`: an oval about its bone `+0x19` (its head), `0x68` by `0x70`;
- `vwraith`: along its bones `1A` and `21`. Its half width is the first number of the data that only its model has.

The colour is that of its health in 4096ths, rounded down:

| under 2 | 2 | 3 | 4 | 5 | 6 and more |
|---|---|---|---|---|---|
| `7C 00 00` | `7C 40 00` | `7C 7C 00` | `00 7C 00` | `00 40 40` | `00 00 7C` |

When the health changes, in every frame each channel goes toward the new colour: down all the way at once,
up by 4. Without health the glow goes out at once.

**Transparency.** Every body has a number from 0, solid, to 4096, not seen. It goes to a new one in a given number of
frames. Without health a `sluagh` or a `vwraith` goes to `0x800` in 20, and with health again it comes back in 20.
Melchiah has his own as a ghost (`melchiah.md`).

A body that is not solid is drawn after the solid ones, over what is behind it, with `1 - number / 4096` of its
own colour. It still writes its depth, so it hides the particles behind it and its own far side where that is
drawn later.

## 18. Who comes and goes bit by bit (CONFIRMED)

It is the number of §17. A step is the way divided by the frames, in whole numbers and at least 1.

- **Born in sight.** A monster nearer to the camera than where the fog of the unit begins starts at 4096 and is
  solid 20 frames later. Those of both realms do not.
- **A soul** goes to 4096 in 100 frames, 6500 ms after its birth (`souls.md` §2). Then it is one of the spectral realm.
- **A dead human**: the milliseconds since it is dead, up to 4096.
- **Kain** goes in 30 frames, is gone for 30 and comes back in 30, and his sword with him. A blow makes him solid.

**The change of realm.** 38 models have the class flag `0x2000000`: the monsters, their eggs, souls, birds, the portals of
the spectral realm, dust, some pipes. They are of one realm. The header flag 8, the variant of a monster or the life of
a soul tell which. During the change those of both are drawn. With `w` the part of the time that has passed, those of the new realm show
`(4096 - number) * w` and those of the old one the rest. It is even, unlike the change of the rooms. At its end those of the
old realm are not drawn any more.

23 models have the header flag `0x80000` and are in both. Of these the bosses fade out in the first third of
the change, are gone in the second and come back in the last, each to its number in that realm:

| | material | spectral |
|---|---|---|
| Dumah | 0 | 0; while he is gone he goes from his body to his ghost, or back |
| Melchiah | that of his ghost | the same |
| the body of Zephon | 0 | 4096 |
| a leg of Zephon | 0 | 4096, but it shows itself: after 1980 ms it comes in 990, stays 1980 and goes in 990. 9900 ms later it begins again |

`tools/py/realm_objects.py` lists them all.

**What a transparent body gives off.** With `n` the number of its body in that moment:

- **Particles** (§2) are born `n / 4096` on their way from the first colour to the last, and both colours have
  only `1 - n / 4096` of their light. They keep that while they live. Those of Raziel do not change.
- **Glows** (§5, §17) have `1 - n / 4096` of their light during a change of realm. Once it is over, a glow has all of its own if `n` is 0,
  and else `n / 4096`: it grows as its body goes. That looks like a mistake of the original, and it is kept.
  In both cases the time that a glow takes to come and to go does not count.
- **Rings** (§6) have `1 - n / 4096` during a change of realm, and all their light after it.
- Bolts, flashes, trails and cones do not change.

## 19. What is on the Soul Reaver (CONFIRMED)

An effect with the mark "on what this object carries" takes its bones from the first of the objects linked to the
one that starts it, which is the last one that was linked. If it carries nothing, there is no effect. Earlier notes had it the wrong way
round, as the one that holds it.

No ring and no trail has the mark. These do, and by their bones all are for the Soul Reaver (`sreavr`, bones 0 to 8):

| Entries | Started by |
|---|---|
| emitters 223 to 225, bolts 36 to 38 | clip 212 of Raziel, the one that finishes a monster with it |
| emitters 228, 229 and 231, glow 16, bolts 41 and 42 | the clips `PRTHSTR.SRA`, a host of scenes that no level places |
| emitter 230, bolt 39 | nobody |

In clip 212, by its keys: at 2 streaks come from far to the blade; at 12 sparks fall from its end; at 13 and 16 three bolts go
along it, for 5, 20 and 20 frames; at 28 a cloud comes out along it.

Bolts 36 to 38 and emitters 223 to 225 are blue. With the Soul Reaver of fire (kind 6) red and blue change places in both of their colours.
`tools/py/carried_effects.py` lists all this.

## 20. The light of a grasp (CONFIRMED)

As Raziel begins to pick up a weapon ([weapons](weapons.md)), his bone 41, in the hand, gets
a glow like those of §5: half its size 75 × 75, colour `FF 54 00`, for 10 frames. It neither comes
nor goes bit by bit. The end of the clip would put it out too. Pulling a weapon out of a wall
has another state, without it. `Glow::grasp` is the light, `FrameState::take_grasp` starts it.

## 21. The lights of the soul suck (CONFIRMED)

While Raziel is in the state that sucks souls in ([souls](souls.md) §3), from raising his hands to
closing them, green lights wind in to him. They do not need a soul near him.

- Every fourth frame each of the three sections of his body has a try, and 65 of 256 succeed: about six
  lights a second.
- A light is sprite 0, half its side 25. It stays around his bone 16 as that moves.
- It starts 320 to 383 away, and comes nearer by 1/16 of that in a frame. Under 32 it is gone, after 15
  or 16 frames.
- It turns to either side, 128 to 1023 of 4096 in all, 1/16 of it in a frame, so it ends before him.
- It starts up to 160 over or under the bone, and goes to its height as a cosine, 64/4096 of a turn in a frame.
- In a frame it loses 144/4096 of its size, and its colour goes as much of the way from black to `60 FF 60`. So it
  begins large and dark, and is gone at about half its size and half its light.

`engine::swirl` has them, and `FrameState::sucks_toward` says when they come. Tests: `a_light_winds_in_and_brightens`,
`they_come_only_while_he_sucks`.

## 22. The flames of a hunter (CONFIRMED)

The jet of a hunter's `fthrow` (`monster-combat.md` §8c) is drawn anew in every frame of
1/30 s, slot by slot from the weapon outward. Along the jet there is a flame every
`max(18, far / 8) / 2`, where `far` is how far the slot begins: every 9 near the weapon and
every 65 at its end. An empty slot takes no place, so the flames behind it close up.

Each flame is the drop of `particle` (model 0, record 0), stands still for 3 frames and
goes dark. It is 0 to 15 off on each axis, its colour is `E4 93 00` and its size
`max(37, d / 6)`, with `d` its distance from the weapon. A hunter that comes or goes bit by bit throws
flames as faint as itself.

## In the engine

`engine::fading` has the numbers of §18, also that of a glow. `Burner::haze` takes them to the particles, and `FrameState::haze` says which one an object has now. `elsewhere` hides
those of the other realm, and the fog that counts for a birth is seen from Raziel, as for all that is far.

`MonsterBrain::haunt` keeps the colour and the transparency of a ghost, `MonsterBrain::aura` is its glow and
`faint` how transparent it or Melchiah is. `Shine` takes that to the mesh, `merge_scene` puts the solid faces of such a
body in ranges of their own (`MergedMesh::faint`) and `fs_faint` draws them.

`engine::marks` has the marks. `Flames::bleed` puts them on, as only the picture knows them:
a `Wound` says which body it is `on` and whether it `burns`. `Skin::show` gives them to the mesh, `TVertex` has the
place at rest, and the shader does the rest. A picture has room for 64.

`engine::dissolve` cuts the body and throws the sparks; `MonsterBrain::dissolving` says when. Its `Pulse` is
the ring, and `Health::beat_shows` its time. It starts at a place that depends on the tick, not at random.

`engine::whirl` has the light of a circle and the numbers of the sparks. `FrameState::circle` and
`FrameState::drinkers` say who makes them.

`engine::flames` reads the effects and moves the particles, `scene::Sprite` is
one in the picture, and the renderer draws them after everything else: hidden by
what is nearer, hiding nothing, added in the values that are shown. Only the
window has them, so the simulation and its digests do not change. The units seen
through doorways have theirs. A unit that comes into sight starts with a second of
fire already done.

`engine::glows` reads the glows and turns them and the streaks into triangles for the
camera (`scene.beams`). A glow follows its bone in every tick.

`engine::trails` reads the trails and the cones. `FrameState::player_trail` is the trail
of the attack in progress, and each new attack starts its own.

`engine::blood` has the colours and the amounts. The simulation lists each wound with the
body and the bone that struck (`FrameState::take_wounds`), and `Flames::bleed` finds where
that bone is and how it moves from the poses that are shown. `Flow` says how it comes out: the drops of a blow, the
burst of a weapon through the body, or the blood that runs then (`MonsterBrain::take_flow`).

`engine::spells` reads the rings, the bolts and the flashes. `SceneAssets::bone_places`
gives them how the bones are turned, and `scene.flash` is the light over the whole picture.

What is on the Soul Reaver (§19) belongs to an id that no object has, as the bolts in the air do, and `Flames::blade_places` has its bones.
It is drawn while he has the blade out.

The events of the clips come with the poses (`ActorPose::events`), and the orders
of the scripts as `CastOrder::Effect`. `Burning::started` keeps what they started,
also while its unit is out of sight.

## Check

Rendered without a window: the fires of `stone10` and `tomb1`, the campfire of
`out1` with its smoke and the souls of `oracle10`. Also glows and streaks of the
table on Raziel in `nightb3`, with rings and bolts. The flashes were only tested by
their numbers. Blood of every colour was rendered on three of Raziel's attacks, with
the wound put in by hand. A fight was not watched on screen.

The change of realm was watched in a window in `chapel4`, whose vampires go while its wraiths come, and by the numbers
in `train5` and in the fights with Dumah and Zephon.

A human was finished with the Soul Reaver in a window in `cathy28`, once with the natural one and once with that of fire.
A temporary probe put the human before him and pressed the button.

## Limits

- Type 17 only works for weapons. The object `skgate` starts with it, and one clip of `walbose` uses it.
- The effects of `PRTHSTR.SRA` on the Soul Reaver were not seen, because no level places it.
- The marks are not saved, and those of a unit out of sight wait. A dead body that gets up keeps them until it heals.
  A blow through a doorway to the next unit leaves none.
- Melchiah and Zephon do nothing while Raziel is in the spectral realm. In the original Melchiah may.
- The vertex colours of a mark other than that of vertex 0 are not kept.
- `kain`, `sluagh` and `vwraith` answer another way in some moments of their fights, which
  were not followed.
- The chances of the bolts are not the original's numbers.
- Not compared with a capture of the original. A glow along bones is drawn as near as
  its nearer end; that it is the nearer one was not confirmed.
- The original's fog on particles was not read. Here they fade with it.
- A sprite without `0x20` and `0x40` is solid in the original. None was looked
  for.
