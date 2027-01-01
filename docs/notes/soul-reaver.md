# The Soul Reaver and what he works with it

How Raziel gets the Soul Reaver, when it is on his arm, what it opens and how it is
drawn. Code: `src/engine/reaver.rs`, `src/switch_data.rs` (`Fixture`),
`src/engine/frame.rs` (`tick_reaver`, `holds`, `work_fixture`, `tick_stab`).

## 1. Having it (CONFIRMED)

- Ability bit 3 (`0x8`, [abilities](abilities.md)) gives it: the object `sreavr`
  hangs from his bone 41. He also gets bits 10 and 11, its two first kinds, and all
  the health of the realm he is in.
- It has kinds. Kind `n` is ability bit `9 + n`. Level scripts give 1, 2 and 6.

| Kind | Bit | When |
|---:|---|---|
| 1 | `0x400` | in the spectral realm, always |
| 2 | `0x800` | in the material realm |
| 6 | `0x8000` | fire: `aluka47` gives it, and later the fires of the levels. Water at his bone 41, a blow or the spectral realm end it |

- A script that gives a kind (`player.6F = 10` to `17`) also puts it on his arm.

## 2. When it is out (CONFIRMED)

- Nothing else is in his hand, and
- he is in the spectral realm, or his health is full in the material one.

A blow in the material realm takes it away until he is whole again. While he has it,
full health does **not** drain in the material realm; health that is not full does.

## 3. What he works with what he holds (CONFIRMED)

Fires, weapons stuck in a wall, doors of the Soul Reaver and a few mechanisms are
objects of family 3. Their record gives **two ways** to use them, and
`tools/py/fixtures.py` lists them all. [Weapons](weapons.md) §8 and §9 have the rest
of the fields.

| Offset | Meaning |
|---|---|
| `+0x06` u16 | `0x80`: he can use it; `0x8000`: it has clips of its own |
| `+0x08`, `+0x0A` u16 | what he must hold for the first and for the second way |
| `+0x0C`, `+0x0E` u16 | what each does: 1 a weapon comes out, 2 his torch burns, 6 the Soul Reaver takes fire, 0 nothing else |
| `+0x10`, `+0x11` | its own clip before and after |
| `+0x12`, `+0x13` | his clip for each, from its `.SRA`; `FF`: none, he waits `+0x14` and one frame more |
| `+0x14` | the frame of his clip at which it happens |
| `+0x15` | bits `0x30`: `0x10` its clip plays once |
| `+0x18` u16 | what `+0x06` becomes: without `0x80` it works only once |
| `+0x1C` u16 | 1: he stands where its front is; 2: nobody can use it |

What he must hold is a set of bits:

| Bit | He holds |
|---|---|
| `0x1` | anything or nothing |
| `0x2`, `0x4`, `0x40` | the Soul Reaver of kind 1, 2 or 6, by his **abilities** and with full health |
| `0x200` | a torch that burns, or the Soul Reaver on fire |
| `0x400` | a torch that is out |
| `0x800` | his bare hands |

The Soul Reaver counts as bare hands too. The first way goes before the second.

| Object | Takes | Where a script waits for it |
|---|---|---|
| `srdoor` | `0x4` or `0x40` | `skinnr6`, `skinnr18`, `cathy3`, `pillars1` with the door of `pillars2` |
| `flamej` | `0x4`; a torch that is out | `aluka47`: the forge that sets the Soul Reaver on fire |
| `opndoor` | anything | `pillars1` |
| `mobelis` | anything | `out15`: the three obelisks |
| `mcat` | anything | `cathy7` |
| `stake_f`, `stake_l`, `stake_r` | his bare hands | `nightb3` |
| `babar` | a torch that burns | `fire4` |
| `msounda` | a torch that is out; the mallet `gong` counts as one | `soundg5` |

**The marks.** When it happens, the object gets mark `object.79` if what it did is
that of the first way, and `object.7A` if it is that of the second; `srdoor` gets
both. Asking for a mark clears it. The script then moves the door.

**From the next room.** The object can stand in the unit behind a doorway. The door of
`pillars2` looks at `pillars1`, and the script that shuts and opens it is there
([other units](event-runtime.md)). He uses it from his side; the mark is left in its
unit. A weapon stuck in a wall is only taken out in its own unit.

## 4. How it looks (CONFIRMED)

The tuning of `sreavr` (`+0x1C`) is three lists of eight colours, one of each kind:
the blade, the narrow light and the wide light.

- **The lights** wind around a line as the bolts of the spells do
  ([particles](particles.md)): along bones 40 (128 long) and 39 (96), in 16 parts, 6
  and 30 to each side; and along the blade (380), in 4 parts, 18 to each side. The
  one of the blade of kind 1 is always `D3 FF FC`.
- **The blade** is 39 squares of the first sprite of `particle`. Half of a side goes
  from 78 down to 2, each lies a quarter of that further, and they wind 32 around the
  line at his hand and less towards the tip.
- All of it turns by 256 to 287 (of 4096) a frame.
- It grows from his hand in 16 frames and disappears at once.
- **Its length** changes besides, by 128 of 4096 a frame: to 2800 while he stands idle with it, to nothing
  while he climbs a wall or has something in his hand, and back to the whole otherwise. All of it goes out
  when nothing is left.
- As it changes, a ring closes from 320 to nothing in 20 frames.

## 5. Fighting with it (CONFIRMED)

**His blows** are combos of their own ([table](player-combat.md)): 3 standing (clips
115, 116, 115) and 13 on the run (205, 225, 205).

- **What strikes** are the two spheres of the first bone of `sreavr`, radii 82 and
  113, 116 and 317 down the blade. Either hand of the clip switches both on, and the
  first thing hit switches them off.
- **The object hangs by its bone 3**, 344 up: that point is in the place of his bone
  41 and turns with it. Weapons hang the same way ([weapons](weapons.md) §3).
- **The trail** goes from its bone 0 to its bone 1, in the colour of the blade.
- **What they take** does not depend on the step of the combo:

| Kind | Monster of the material realm | Of the spectral one |
|---|---|---|
| 1, 2 | `0x3000` | `0x2000` |
| 6, fire | `0x6000`, and it burns | the same |

They still only stun a vampire.

**Finishing.** The special button (`Q`, the one that aims) with it out and a monster
in reach plays clip 212. Record `+0xC0` of his table of sections: 212, 212, 0, blend 5.

- A human can be finished at any time. A vampire only while it cannot heal after a
  stun, which lasts 2 to 2.5 s longer than the stun itself. Only in the material realm.
- The monster stands stunned from the start. He slides in 20 frames to 486 from it.
- At time 3500 the blow comes. With fire the monster burns as in any fire.
- Otherwise it plays action `0x24` and is dead a frame later. The soul comes out and
  **the body breaks**, with the record at `+0x4C` of the monster's own data and the
  sound of a thing destroyed:

| Speed | Rise | Spread | Scatter | Frames | Turn | Fall |
|---:|---:|---:|---:|---:|---:|---:|
| 50 | 80 | 8 | 0 | 22 | 4 | −4 |

  All vampires and humans have these numbers. The pieces are those of the
  [broken things](weapons.md): one for each bone.

**Too soon.** The button takes the nearest monster in reach, whatever it does, unless it is dead or
burns. A vampire that is well is tried all the same, and he does not aim the bolt then:

- He goes to it and plays the whole of clip 212, with its light. At 3500 nothing happens.
- The vampire turns to him at once and goes to its state 22: action 9 once, a step to the right,
  then state 13. Only one in state 1, 2, 5 or 13 does so; another goes on with what it does.

A weapon in his hand does the same with that button ([weapons](weapons.md) §6 and §8).

The clip also throws light along the blade: streaks, sparks, three bolts and a cloud
([particles](particles.md) §19). They are blue, and red with the one of fire.

**Stone.** A vampire or human that a glyph turned to stone can be finished with it at any time, and breaks. With
another weapon he does not try.

**Bosses.** Their models have the same mark as the vampires', so he tries them too.

| Boss | What comes of it |
|---|---|
| Kain | it works whenever he can be seen ([Kain](kain.md)) |
| Dumah, free | it works, but he does not die: it counts as any blow of the Soul Reaver ([Dumah](dumah.md)) |
| Dumah, bound | no target at all |
| others | never weak, so it is always too soon; the boss takes no notice |

**With it out** his hands are not free: he does not lift a stunned vampire, and he
sucks in souls with clip 94, which begins to suck at time 765.

## 6. Its bolt (CONFIRMED unless it says otherwise)

With ability bit `0x4`, the one of the [force bolt](force.md), and the Soul Reaver
out, the special button aims while it is held and throws when it is let go. It works
in **both realms**: his spectral blade is always out. A monster in reach to finish
goes first (§5). `tools/py/bolt_kinds.py` prints the data.

- **The throw** is the sixth record of his throws: aim clip 120 (blend 20), throw clip
  121 (blend 0). It leaves at once, at 344 a frame of 1/30 s, without falling, at the
  monster that a thrown weapon would fly at. It ends by itself after 150 frames.
- **Where it leaves** is 400 up from the first bone of `sreavr`, so 56 up from his
  hand.
- **While he aims** a ring closes around his hand every 15 frames, in the colour of
  the blade: radius 360 to 0 at 16 a frame, out of the dark, from 224 to 320 up from
  that first bone. The ring as the blade changes is the same kind: 320 to 0, whole from
  240 on, from 0 to 320 up.
- **The pad** shakes on its big motor in every frame that he aims, for 5 frames each time: strength 50, and one
  more each frame up to 110.
- **Under the water** a bolt of fire goes through everything.
- **Its sphere** has radius 105. The engine puts it in the middle of the bolt; in the
  data it is up to 25 off.

| It meets | What happens |
|---|---|
| a monster | what a blow of the blade takes; fire sets it alight. In the material realm it is thrown as by the force bolt ([force](force.md)) |
| an object | the mark of a blow (`object.3C`), in both realms |
| the same, or a part of the level, in the material realm | what the force bolt does: the mark `6A`, and a block slides |

**How it looks.** All bolts are the object `force`. Its data has a table of 14: model,
clip as it appears, as it flies and as it ends. Kind `n` is row `n + 2`; row 0 is the
force bolt. The clips start effects of the shared tables and sounds:

| Kind | Flies | Ends | Effects | Sounds at the end |
|---:|---:|---:|---|---|
| 1 | 5 | 8 | green | 13 (pitch 100), 13 (−200) |
| 2 | 4 | 6 | blue | 13 (−120) |
| 6 | 3 | 7 | fire | 418 (−120), 13 (0) |

The flying clip has 9 frames and starts its effects again each time. The end takes 20
frames where the bolt stopped, with a ring across its way.

## Limits

- A monster that it sets on fire burns for 10 s, as one that dies of fire does (INFERRED for one that lives on).
- The water is measured at his bone 41 as it is at rest, not as the clip moves it.
- While he aims, the original also sends a message to the things around him. Nothing in the game answers it.
- The pieces take the pose of the body as it was drawn; without `OBJECT/` they take
  the rest pose.
- By itself it makes no sound; its blows and the bolt that he gathers do ([sounds](sounds.md) §5). Its light does not shine on the room in the original either: only a torch and
  the egg of `cathy55` do ([torch-light](torch-light.md)). That is with the classic graphics, which this engine
  follows. With its new graphics the remaster has a point of light at his bone 40, in the colour of the wide light.
- Eggs (`eggsac`, `wcegg`) cannot be used until something in the game allows it; that
  is not read.
