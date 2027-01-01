# Weapons Raziel picks up

Staffs, spears, torches and heavy urns or boulders lie in the world. Raziel
picks one up with the action button, carries it, fights with it, and puts it
down from the crouch. He runs vampires through with it, burns them with a torch
and throws it.

## 1. The record

A weapon is a physical object. The pointer at `+0x1C` of its object data
leads to the physical-object record:

| Offset | Size | Field |
|---|---|---|
| `+0x00` | u16 | version |
| `+0x02` | u16 | family: `0` weapon, `1` block, `2` switch, `3` interactive, `5` collectible, `6` animated |
| `+0x04` | u16 | `0xB00B`, the marker of a physical object |
| `+0x06` | u16 | type bits; bit `1` means Raziel can pick it up |
| `+0x08` | i32 | damage |
| `+0x0C` | i32 | other damage |
| `+0x10` | i16 | knock-back distance |
| `+0x12` | i8 | knock-back frames |
| `+0x13` | i8 | not read by the game; 3 in `boldasc` to `boldasf`, 0 in the others |
| `+0x14` | i8 | class: `1` staff or spear, `2` torch or other one-hand weapon, `3` heavy |
| `+0x15` | i8 | throw sphere |
| `+0x16` | i8 | left-hand sphere |
| `+0x17` | i8 | right-hand sphere |
| `+0x18` | ptr | light (a torch has one, `torch-light.md`) |
| `+0x1C` | u32 | 1 in what breaks; its use was not followed |
| `+0x20` | ptr | how it breaks (§10) |

An interactive object (family `3`) keeps a weapon record pointer at `+0x28`:
the staffs and pipes in walls (`lstaff`, `cstaff`, `catpipe`, `pipestk`) and
the stakes of `nightb3`. Raziel pulls those out with his own animation (§9).

`tools/py/weapon_census.py` prints every record. All weapons knock back
200 units over 4 frames.

| Class | Type | Damage | Weapons |
|---|---|---|---|
| 1 | `0x201` | `0x2000` | `staff`, `hubstaff`, `stdaluk`, `stdcath`, `stdorac`, `stdskin`, `stdtomb`, `lukpoon`, `prong`, `stnaff` |
| 1 | `0` | `0x1000` | `stick` (not liftable) |
| 2 | `0x21` | `0x2000` | `hndtrch` (with a light), `gong`, `matsrevr` |
| 2 | `0` | `0x1000` | `knife`, `xbow`, `fthrow`: what humans hold (not liftable) |
| 3 | `0x1001` | `0x4000` | `urnx`, `urny`, `urnz`, `boldasc`–`boldasf` |
| 3 | `0x8021` | | `walbose` (with a light) |

The most placed are `hndtrch` (54), `boldasd` (37), `urnz` (19), `urnx` (14)
and `prong` (10).

### 1b. What humans hold (CONFIRMED)

Two kinds of humans are made with a weapon, which no record of a level places. It hangs
from a hand like Raziel's, by its bone 3 (§3). The monster record's `+0x23` and `+0x24` are the bones of
the right and the left hand.

| Monster | Variant | Right | Left |
|---|---|---|---|
| `hunter` | 0 | `xbow` | |
| `hunter` | others | `fthrow` | |
| `wrshp` | 0 | | `stick` |
| `wrshp` | others | `knife` | `knife` |

When they die the weapon leaves the hand and falls. It cannot be picked up.

## 2. Reaching one

Raziel's senses look at every instance near him each frame. A liftable
weapon (type bit `1`) is engaged when:

- it is nearer than `0x200` across;
- it is from `0xFF` below his feet to `0x280` above them;
- no one else holds it.

There is no angle check. With several in reach we take the nearest.

A weapon in a dead body can be pulled out, and the body gets up (§6).

## 3. Picking up

The action button picks up the engaged weapon if:

- he holds nothing;
- he is in the material plane;
- he is not already picking one up.

Switches, blocks and grabbing a stunned monster come first. Otherwise the
same press would start an attack.

The weapon is attached to his hand at once. The torso plays the pick-up clip
of the weapon's class, with blend 3, while the legs go on walking. The clips
come from a table in the game code:

| Class | Pick up | Put down |
|---|---|---|
| 1 | 11 | `0x53` |
| 2 | 11 | `0x69` |
| 3 | 97 | 99 |
| 4 | 16 | |

A held weapon hangs from bone 49 of his model. The original starts a linked
object's transform from the matrix of its holder's bone, so the weapon takes
the bone's place and turn. Its own angles do not count while it is held.

**It hangs by its bone 3** (CONFIRMED): that point of the weapon, not its foot, is in
his hand. In the staffs it is 419 to 440 up, in `stick` 392, in `hndtrch` 46, in the
urns 178 to 200. Thrown, the weapon leaves from there too.

## 4. Putting it down

Crouching does not put it down: he crouches with it in his hand. The action button does
(CONFIRMED). With empty hands it does nothing there, so he has no blow from the crouch.

- **Crouched and still.** The group `+0x280` of the clips of what he holds
  (`raziel-animation.md`), once: legs 4, chest 83, 222 or 99, or 4 for any other class,
  with blend 7, 7, 2 or 3. He stays crouched.
  - Letting go of the crouch button does not stand him up until it is over.
  - The stick or a jump cuts it short, and the weapon stays in his hand.
- **Walking crouched.** He stops. Legs 3, head 69 and the chest's clip of the table in §3,
  once with blend 3. The stick does nothing meanwhile, and then he stands.

When the clip of his chest ends, the weapon leaves his hand. A blow cuts both
short, and the weapon stays in his hand.

**Letting go** (CONFIRMED). The same for him and for a human that dies with one:

- The weapon is where the hand of the clip has it, 20 higher.
- From his place, 100 over the height of its bone 0, a line goes to 1.46 times as far as that
  bone, and the same for bone 2. If a face is in the way whose normal is under `0xED9` high, the
  weapon stands upright at his feet instead.
- With a floor within 900 below it is there at once. Otherwise it falls.

**Lying down** (CONFIRMED). Bone 0 and the bones that have a sphere look for the floor, from 300
over them. The weapon goes so high that the lowest of them touches it. Then it turns from the way
its first and last ones lie toward the way the floor lies under them: 200 of 4096 a frame at
most, for up to 10 frames, unless a wall is in the way. Two that are over each other look a
little apart along +x, so a staff that stands tips to that side. Urns and boulders have only
bone 0 and stay as the hand leaves them.

## 5. Fighting with it

- **Combo.** The bare-hand combo (`player-combat.md` §1: `0` standing, `10` on
  the run) plus 1, 2 or 4 for class 1, 2 or 3.
- **What strikes.** The weapon's spheres (id `9`) instead of his hands. The
  clip's hand events turn on a segment of the weapon model: bit `1` the
  right-hand one (`+0x17`), bit `2` the left-hand one (`+0x16`), bit `4` the
  throw one (`+0x15`). Every sphere of that segment strikes.
- **Damage.** The weapon's damage times the attack record's, `0x1000` = 1. A
  weapon with type bit `0x20` strikes with its other damage while it does not
  burn.
- **Push.** The attack record's, not the weapon's.

A staff (`0x2000`) deals `0x7D0`, `0x1388` and `0x2000` in its standing combo
(clips 48, 136, 49).

The heavy class names segment 2, which an urn's model gives no sphere, so its
swing touches nothing.

## 6. Running a vampire through (CONFIRMED unless marked)

**When.** The action button, holding a weapon that is not of class 3 and does
not burn (type bit `0x20`). In front of him there must be a vampire:

- nearer than 960, from `0xFF` below to `0x100` above, and at most `0x555` to
  each side. (The grab uses the same cone and 640.)
- stunned, in state 24, or with no enemy noticed.

It comes before grabbing, which needs empty hands. Humans cannot be run
through.

**Too soon.** The throw button does it too. If the nearest one in reach is a vampire that is
neither stunned nor unaware he plays clip 72 with his whole body, blend 3, where he stands, and
does not aim. The vampire steps aside ([Soul Reaver](soul-reaver.md) §5).

**Raziel.** Clip 59 on the legs and torso, blend 3. He is turned to it and
placed 520 from it.

| When | What |
|---|---|
| the blend ends (6 ticks) | the vampire is placed 520 ahead facing him, state 7 |
| clip time 4500 | the weapon leaves his hand for the vampire's bone 3 |
| the clip ends | he is free |

**The vampire.** State 7 stops it and plays action `0x0D`. When the weapon
goes in it plays `0x16`, and at its end it is dead (state 23) and its soul
comes out. Its blood is in `particles.md` §11. If the weapon never goes in, it is let go 1000 ms after the clip.

**The body.** A dead monster with a weapon in it stays. Pulling the weapon out
calls its soul, which flies back (`souls.md` §2). Then it plays action `0x17` and fights again.

**Corpses.** A monster with initial behaviour 13 is placed dead, 13 in all
(`tools/py/corpse_census.py`):

- Command 16 is how it died. `0`, or no command, is run through: it takes the
  nearest weapon within 1000. `2` and `3` have none; `3` is drowned.
- It falls to the floor if it was placed over it, with the weapon in it: `oracle5` (694 units).
- What wakes it (CONFIRMED): for `0`, its weapon pulled out; for `3`, the surface of the
  water under its feet. `2` (`skinnr7`) stays dead.
- Command 15 is the id (record `+0x14`) of a soul placed elsewhere that belongs to it. In all 11
  it is a `vwraith` of the same unit. When the body wakes the wraith is gone from where it was,
  and the body rises as variant 2 (`monster-combat.md` §8d). If Raziel ate it before, the
  body rises as it was (INFERRED). The two without it (`nighta1`, `nightb9`) have their soul in the spectral realm.

## 7. Throwing it (CONFIRMED unless marked)

**What else the button does.** With a human nearest in the reach of §6, and without the Soul
Reaver, he strikes as with the action button, with bare hands too. With a heavy weapon he strikes
at a vampire there, and by a human nothing happens. In the spectral realm he strikes at any
monster there.

**Aiming**, he turns to the target: bones 14, 16 and 17 by 50, 30 and 20 % of the way, left and
up. How fast is INFERRED.

**Button.** While the special button is held he aims; when it is let go he
throws. Crouching gives up what he holds, but not a bolt. It is `Q`, as in the original. By a
vampire he can run through, both buttons do §6.

**The records.** His data block's `+0x14` points at a table of throw records,
one for each class (index class − 1; index 6 is a held monster's):

| Offset | Meaning | Class 1, 2 | Class 3 |
|---|---|---|---|
| `+0x00` | first clip (0: none), blend | | 129, 2 |
| `+0x03` | aiming clip, blend | 10, 20 | 96, 20 |
| `+0x06` | throwing clip, blend | 9, 2 | 95, 2 |
| `+0x08` | frame at which it leaves his hand | 4 | 10 |
| `+0x09` | blend back to standing | 10 | 10 |
| `+0x18` i16 | speed per frame | 344 | 344 |
| `+0x1A` i16 | its fall per frame | 0 | 0 |

**The target.** The nearest monster of any loaded unit farther than 640, at most `0x2AA` to each
side and up or down. The weapon flies straight at its bone 1. Without a target
it flies level, the way he faces. While he [looks around by hand](look.md) it
flies where he looks instead. After 150 frames it is gone.

**What it meets:**

| What | Result |
|---|---|
| a monster that is stunned or has noticed no enemy, by a class 1 weapon | state 3: the weapon hangs from its bone 3, it plays action `0x19` and is dead |
| any other monster | a blow with the weapon's damage, pushing `+0x10` in `+0x12` frames; the weapon falls |
| a wall (normal under `0xB50` high), by a weapon with type bit `0x200` | it stays in the wall, and can be taken again |
| anything, by a weapon with type bit `0x1000` | it breaks (§10); a monster takes the blow first |
| anything else | it goes back as far as it flies in a frame, and falls, 10 per frame |

The sphere that counts is the one of the throw segment (`+0x15`). On a staff that is bone 0,
the end away from its striking head, which flies first.

**At a wall that he is near.** As it leaves his hand a line goes from its bone 2 three times as
far as to the bone of the throw segment, at the height of that one. If bone 2 is behind him the
line starts beside him. If it meets something (surfaces with the flag `0x1000` do not count):

- A staff is moved until that end is there. It stays in the wall at once, unless it met an
  object or a surface with the flag 1: then it falls.
- Anything else is moved until a place two times as far as that end is there, and falls or
  breaks.

**In flight**, a staff stays in a wall of the level that it would reach within 4 frames. Its
sphere just touches it.

**Falling**, it lands on a floor within 158 below, or as far as it falls in that frame, and
lies down as in §4.

## 8. Torches (CONFIRMED unless marked)

A weapon with type bit `0x20` burns. One that has a light (`+0x18`) starts
burning, unless command `0x15` of its placement has bit 0; no shipped
`hndtrch` has it.

**Burning**, it strikes with its damage (`+0x08`). **Out**, it strikes with the
other one (`+0x0C`).

**Setting fire to a vampire.** The button, range and cone are those of §6. He
plays clip 138 on two sections, without a blend, and ends 486 from the vampire
in 20 frames. The vampire is not taken. At clip time 900 it gets the world's
fire (`0x100000C` with `0x20`, `vampire-deaths.md`), and the torch goes out.

**Too soon.** As in §6, with clip 138 on his whole body, blend 3. With a torch that is out it
always ends so.

**Thrown**, it does the same to a monster that is stunned or has noticed no
enemy. Any other gets a blow.

**Going out.** The flame fades in 30 frames. Below the water of the unit a
torch goes out at once.

**Lighting it again.** Fires are family 3, the same as the stakes in the walls
([all of the record](soul-reaver.md)):

| Offset | Meaning | `flamed`, `blaze`, `flamblk` |
|---|---|---|
| `+0x08`, `+0x0A` u16 | what he must hold: `0x200` a burning torch, `0x400` one that is out, `0x800` nothing | `0x40`, `0x400` |
| `+0x0C`, `+0x0E` u16 | what it does for each; 2 lights the torch | 6, 2 |
| `+0x12`, `+0x13` | his clip for each, from the fire's own `.SRA` | 1, 2 |
| `+0x14` | clip frame at which it happens | 20 |
| `+0x16` u16 | how far he stands | 320 |
| `+0x1E` u16 | how near he must be | 500 |
| `+0x20`, `+0x22` i16 | between which heights | −640, 384 |
| `+0x24`, `+0x25` | cone, in degrees | 120, 90 |

`flameq` and `walfire` are the same at other heights. `flamej` (`aluka47`)
lights it as the clip starts, 330 from it and from as far as 700. The other flames
(`flameh`, `flameb`, `flamec`, `flamegs`) light nothing.

## 9. Weapons stuck in a wall (CONFIRMED)

Some staffs, pipes and stakes start in a wall or a floor. They are family 3, with
the fields of §8 and these:

| Offset | Meaning | `cstaff`, `lstaff`, `pipestk`, `catpipe` | `stake_f` | `stake_l`, `stake_r` |
|---|---|---|---|---|
| `+0x08` u16 | `0x800`: his bare hands | `0x800` | same | same |
| `+0x0C` u16 | 1: he pulls it out | 1 | same | same |
| `+0x10`, `+0x11` | its own clip in the wall and out of it | none | 1, 0 | same |
| `+0x12` | his clip, from its own `.SRA` | 1 | 2 | 2 |
| `+0x14` | clip frame at which it comes out | 24 | 21 | 47, 27 |
| `+0x16` u16 | how far he stands | 208 | 141 | 300, 141 |
| `+0x18` u16 | its type (§1) once it is out | `0x201` | same | same |
| `+0x1C` u16 | 0: he turns to it where he is; 1: he stands where its front is | 0 | 1 | 1 |
| `+0x1E` u16 | how near he must be | 320 | 600 | 450 |
| `+0x20`, `+0x22` i16 | between which heights | ±128 | ±500 | ±128 |
| `+0x24`, `+0x25` | cone, in degrees | 60, 60 | 180, 90 | 120, 60 |
| `+0x28` ptr | the weapon's record from its damage (`+0x08`) on | a staff's | same | same |

The button works only with nothing in his hand and in the material realm. From
that frame on it is a staff like any other: he fights with it, drops it, throws
it and takes it again.

With `0x8000` in its type (`+0x06`) it plays its own clip `+0x10` while stuck. Only
the stakes do, and theirs is a single pose.

What a weapon sounds like when it falls or flies is in `sounds.md` §3.

`tools/py/wall_weapon_census.py` lists them and their levels.

## 10. Weapons that break (CONFIRMED)

The urns `urnx`, `urny` and `urnz` and the boulders `boldasc` to `boldasf` have type
bit `0x1000`. Thrown, they break on the first thing they meet: wall, floor or
monster. They also break at once when his hand is beyond a wall as he throws. Put
down, they do not break. The weapon is gone and its faces fly apart. Nothing
breaks in the spectral realm.

The record at `+0x20` says how. Speeds are per frame of 1/30 s:

| Offset | Meaning | Urns | Boulders |
|---|---|---|---|
| `+0x00` u16 | bit `0x20`: four groups of faces, otherwise one for each bone; bit `0x10`: the floor does not stop them | `0x30` | same |
| `+0x02` i16 | a sound, 0 for none | 0 | same |
| `+0x04`, `+0x06` i16 | speed of a group away from the middle, and up | 30, 0 | same |
| `+0x08` i16 | chance added to a group: from −n to n − 1 | 4 | same |
| `+0x0A` i16 | the same for each face | 10 | 0 |
| `+0x0C` i16 | frames they last | 40 | same |
| `+0x0E` i16 | most faces used | 1000 | same |
| `+0x10` i16 | the most a face turns, 4096 a turn | 4 | same |
| `+0x12` i16 | added to the speed up | −8 | same |

The groups go along +x, −x, +y and −y. A face belongs to the side of the middle of
the model's box it is on. It keeps its texture and the light it had.

**Between the bones.** A model with four bones or more, whose record is without bit `0x20`, breaks into its bones:
all vampires and humans that can burst, `skgate`, `ariel`, `mound` and `moebius`.

- A face goes with the lowest bone of its three corners, and turns about the place that bone had.
- The bone flies away from the middle of the box: that direction by `+0x04` along x and y and by `+0x06` along z, each
  with the chance `+0x08`. It never starts downwards.
- Without a record: 26 to 33 along x and y, 46 to 53 along z, and nothing more for each face.

**The floor.** Without bit `0x10` a piece stops where the point of its group goes under the floor, and is gone 6 frames
later. For a bone that is 50 under the floor, or 50 under itself if it was lower or the object has no class flag `0x200`.
For the four groups it is as far under the object's place as the model reaches (`+0x24` of the model). Bit 2 of the first
byte of the tuning of what is not physical also says that the floor does not stop them.

**What starts it**, besides a thrown weapon: a script that takes an object away, a monster that bursts, and effect 17 of
an object's list (`particles.md` §1). That one only makes the pieces: the script hides the object itself.

`urnx` and the boulders sound as a hit, `urny` and `urnz` as destroyed
(`sounds.md` §3).

## 11. In the engine

- `src/engine/weapons.rs`:
  - `Weapon` and `weapon_of` read the record;
  - `Lift` is a pick-up or put-down clip;
  - `in_hand` places a held weapon;
  - `Weapon::with_edges`, `combo` and `damage` are what it does in a fight.
- `PlayerMoves.lifts`, `.drops` and `.hand` hold the clips and bone 49's rest
  position.
- `FrameState::tick_lift` runs after switches and blocks and before attacks:
  - an action press picks up the nearest liftable weapon;
  - `tick_put_down` is §4, and `Hands` which of the clips it is;
  - each tick the held weapon follows his hand.
- `AttackClip.held` is bone 49 at every key of an attack clip, and
  `Swing::edges` puts the weapon's spheres on it.
- `FrameState::tick_stab` is §6 and `weapons::Stab` its clock. `skewers` maps
  each weapon in a body to that body; `skewer_corpses` fills it for corpses and
  `pull_out` empties it.
- `MonsterBrain::skewer`, `pierce` and `pull_out` are the vampire's side, and
  `soulless` lets the body go once its soul is eaten.
- `FrameState::tick_toss` is §7: `weapons::Toss` is his part, `launch` lets the
  weapon go and `tick_missiles` moves each `weapons::Missile`. The sphere is
  tested four times a tick.
- `MonsterBrain::spear` is state 3.
- `Weapon::lit` says whether a torch burns. `Stab::torch` is §8's finisher, and
  `switch_data::Fixture` a fire that lights one; `Use::work` plays his clip.
- `Weapon::splinters` is §10. `FrameState::shatter` leaves a `Wreck`, and
  `engine::shatter` makes its pieces from its age alone.
- A `Fixture` with a `weapon` is §9. `tick_use` moves that weapon to his hand.
- `FrameState::walk_into_unit` takes the weapon in his hand to the next unit.
- `frame::thrown` is what happens when it leaves a hand: `throw_weapon`, `fly_missile`,
  `drop_missile`, `open_hand` (letting go) and `touches_floor` (lying down). `special_button`
  and `tick_eyes` are the rest of §7. `Shape` has the bones they need, and
  `PlayerMoves::opens` and `MonsterMoves::grips` the hands.
- A thrown one flies on there by itself ([unit-doorways](unit-doorways.md) §4).
- `frame::arms` makes what humans hold, takes it to other units with them and drops it.
- `hang_weapons` draws a weapon at the animated bone it hangs from, 49 or 3,
  through `weapons::grasped`.

## Check

`add7` from `-2324,-5400,930`, beside an `stdtomb` and 600 units from a
`ronin`: he picks the spear up, its combo plays clips 48, 136 and 49, and on
three of nine scripted walks a swing hits a monster.

From the same place, with a temporary probe that let him run through a vampire
that is not stunned, three scripted walks all ended alike: the `ronin` stood
520 from him in state 7, the spear went in at clip time 4500, and it lay dead
in state 23.

In `skinnr4` and `nighta2` the corpse stays in state 23 while its weapon is in
it, and after he pulls it out it is chasing him (state 13).

Throwing, on fourteen scripted walks in `add7`, `skinnr4` and `nighta2`, with a
temporary probe that printed each event:

- the staff left his hand every time, and flew level since no monster was in
  range for aiming;
- ten stayed in a wall, one met something else and fell, and one was still in
  the air when the walk ended;
- two hit the `skinner`. It was fighting, so the first only hurt it. For the
  second the probe skipped that condition: it died with the staff in it.

Aiming at a monster, what a dead human lets go of and the throw button by a human are covered by
the unit tests only.

In the window: in `skinnr4` the staff taken out of the body and thrown stays in the wall ahead. In
`add7` the spear laid down from the crouch lies flat on the floor by his hand.

Torches, with a temporary probe that moved him next to the target:

- in `stone10` he held a torch that was out in a `flamed`, 320 from it, and it
  burned again when the clip was over;
- in `aluka28` he set fire to an `aluka` that had not noticed him: state 16,
  and the torch went out.

Weapons in walls, with the script `left:12,action:2` from 230 units away: he ends
with the weapon in his hand in `chapel4` (`cstaff`), `city2` (`lstaff`),
`skinnr5` (`pipestk`), `cathy42` (`catpipe`) and `nightb3` (`stake_f`,
`stake_l`, `stake_r`). From most other sides, not facing it, he does not take it.

`tools/py/torch_census.py` lists the weapons that burn, the fires and their
levels.

Picking up was checked in `skinnr4` with the script
`devour:10,action:2,forward:60,crouch:2,forward:60`:

- Raziel starts 414 units from an `stdskin`.
- At tick 10 he picks it up and clip 11 plays on his torso.
- He walks 900 units with it in his hand.
- That was before §4 was right: the crouch press alone put it down. Now he crouches with
  the staff in his hand, and the action button leaves it on the floor (seen in the window).

## Limits

- What breaks takes the height of its own place as that of the floor under it. A monster that breaks in the air
  may drop its pieces to another height than in the original.
- What breaks in another room than Raziel's does it in its resting pose.
- A broken urn is back when its level is loaded again (INFERRED).
- The game state keeps a held weapon at his hand's rest position turned with
  him. When he dies with it, it falls from there. Its drawing, its spheres, a throw and laying
  it down follow the animated bone.
- A weapon that comes out of a body that is gone falls with the angles it had before.
- Command `0x15` is not read. No torch of the game has its bit 0 (§8).
- Steep faces do not push a falling weapon out as they push a body: it slides along them.
- The soul of a human killed by a throw comes out. Once it is eaten, its body burns
  away and drops the weapon (INFERRED).
- `walbose`, the egg of the boss of `cathy55`, also burns and lights in
  `walfire`. The boss that makes them is not reproduced.
