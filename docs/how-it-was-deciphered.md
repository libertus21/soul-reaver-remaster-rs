# How the animations and the spectral realm were deciphered

This guide tells how three systems of Soul Reaver 1 were worked out, what they
are, and how this engine rebuilds them:

1. [Animations](#2-animations-the-chain-from-a-file-to-a-pose), and [which one belongs to which character](#3-which-animation-belongs-to-which-character)
2. [The spectral realm](#4-the-spectral-realm)
3. [The deformation of rooms and objects](#5-the-deformation)

It is the story in one place. The evidence, with each claim marked CONFIRMED,
INFERRED or UNKNOWN, is in the notes it links to. The tools are described in
`tools/reverse-engineering.md`. No address, listing or game byte is in this
repository.

## 1. The method

Every finding here went through the same four steps.

| Step | What it gives | Example |
|---|---|---|
| **1. Read the code that uses the data** | which fields exist and what they do | the routine that plays a monster's animation reads a 16-byte record |
| **2. Read that layout from every file** | a wrong guess fails at once | all 15 animated monsters point at clips that exist, and the largest clip + 1 is the model's own count |
| **3. Measure the running game**, when reading is not enough | numbers that cannot be argued with | 336 pairs of angles and matrices taken from the same call |
| **4. Rebuild it and compare** | proof that nothing is missing | the same shift takes 100 ticks and ends on the exact positions |

Two rules saved the most time:

- **The files keep the 32-bit layout of the PlayStation game.** The remaster
  widens every pointer to 64 bits when it loads them. An offset seen in the
  code is brought back to the file by taking away 4 bytes for each pointer
  before it.
- **One file proves nothing.** A layout counts only when it holds for the whole
  archive, or when the exceptions are listed.

## 2. Animations: the chain from a file to a pose

```text
action ("walk")
  └─ action map of the monster's variant ......... → animation record
       └─ record: speed, blend, start, 1 clip per part of the body
            └─ clip N = record N of OBJECT/<MODEL>.SRA  (or of another model)
                 └─ key frames: packed channels, 3 angles per bone
                      └─ rotation of each bone → composed along the skeleton
                           └─ skinned mesh
```

### 2.1 The bones

A model container lists its bones, 24 bytes each: the range of vertices that
follow it, its position from its parent, and the parent's number. Exactly one
bone has no parent. A vertex belongs to one bone only, so the skin is rigid and
there are no weights to look for (`notes/bone-hierarchy.md`).

### 2.2 What a pose is

The first searches looked for matrices in the files and found none. The answer
came from the running game: a read-only probe on the routine that builds a
bone's orientation showed

- one slot of **13 floats** per bone: a 3×3 rotation, a marker, a position
  (`notes/pose-format-confirmed.md`);
- that the rotation is made from **three angles** that go in with the same call.

336 pairs of "angles in, matrix out" were then tried against all 192 ways to
combine three rotations. One fitted every row: `Rz · Ry · Rx`, with **4096 units
in a full turn** (`notes/rotation-model.md`). So the files had to hold angles,
not matrices.

### 2.3 The clips

`.SRA` is a container: a table of offsets, then one record for each animation of
the model, **in order**. Record N is animation N. That sounds obvious, and it
was missed at first:

- some records are 12 bytes that start with a marker and say *"use animation 7
  of `human`"*. The first reader skipped them, so every later number was shifted
  and the hunter walked with the wrong clip;
- with the references resolved, `hunter` went from 10 clips to all 30, and the
  villagers from none to 26 (`notes/sra-anim-list.md`).

A clip has key frames and up to three **parts of the body**. Each part stores its
channels packed: a channel that does not change takes no space per frame
(`notes/packed-channel-format.md`). Between two keys every angle goes the short
way round, in proportion to the time.

### 2.4 Time

Also from the code, not from watching:

- the clock runs at **3000 units per second**; a clip says how many units a key
  lasts, usually 100, which gives 30 keys per second;
- the record multiplies that speed (`0x1000` = 1);
- changing to another clip is a blend by quaternion over the record's number of
  frames, along one of seven curves (`notes/monster-animation.md` §3 and §3a).

### 2.5 What was ruled out

It is worth knowing what **not** to search again:

| Idea | Why it is wrong |
|---|---|
| the spline system of the PlayStation game moves the actors | the probe saw it called 0 times for them, and no actor has spline data (`notes/animation-conclusion.md`) |
| the 24 bytes of the actor block are 8 states × 3 clips | they are counts: how many animations, idles, attacks... This misreading hid the real tables |
| `.SRL` holds the actors' movements | it is the animation of the voice lines (`notes/srl-animation.md`) |
| the Soul has an animation | its file has no bone track at all; it moves by code |

## 3. Which animation belongs to which character

A clip has no name. The number is all there is, and the same number means
something else in every model. There are three ways to know what it is for, from
the best to the worst.

**1. The monster's own tables.** The state machine never asks for "clip 18". It
asks for an **action**: 2 to walk, 5 to be stunned. Each variant of a monster has
a map from the action to a record. So the action is named once, by reading the
state that asks for it, and every monster follows:

| Action | Meaning | Read from |
|---:|---|---|
| 0, 1 | hit from the front, from behind | the state after a blow |
| 2, 3 | walk, run | wandering and chasing |
| 5, `0x0C` | stunned, and getting up again | the stunned state |
| 6, 7, 8, 9 | step ahead, back, left, right | the dodge |
| `0x1D` | on guard | fighting |
| `0x24` | fall dead | the dying states |

Idles are a list of their own, with a chance for each, and attacks a chain of
records inside the attack (`notes/monster-combat.md` §1).

**2. The player's code.** Raziel has no action map. His states call the switch
with the number written in them, so each number was read from the state it is in:

| What he does | Clip | What he does | Clip |
|---|---:|---|---:|
| stand | 55 | fall | 36 |
| run | 2 | glide: open, hold | 16, 18 |
| walk, walk slowly | 124, 123 | lean to either side in the glide | 43, 44 |
| crouch | 4 | high jump: from the crouch, in the air | 38, 39 |
| gather, take off standing | 34, 35 | claws, standing | 132, 133, 134 |
| gather, take off running | 26, 27 | dying | 214, 215 |

Landing has no clip: it goes back to 55 over 10 frames. His attacks are in a
table of the model, for every weapon (`tools/py/player_attacks.py`,
`notes/player-combat.md`).

**3. Looking at it.** `--clip-inspect` plays a clip on every model and stores the
choice. It is only for what the first two cannot name yet, and a label made that
way never replaces a confirmed one (`notes/clip-label-store.md`).

### 3.1 The table

Made by `tools/py/character_animations.py` from the player's own copy:

```text
cd tools/py
python character_animations.py "<game data dir>" --markdown
python character_animations.py "<game data dir>" hunter      # one, with every record
```

`10/8` means that the parts of the body play different clips, in their order (§3.2).
`4+10` is an attack of two clips in a row. The numbers are those of the first,
weakest variant.

| Character | Clips | Borrowed from | Idle | Walk | Run | Hit | Stunned | Dead | Attacks |
|---|---|---|---|---|---|---|---|---|---|
| `aluka` | 55 | - | 8 | 0 | 0 | 20 | 12/22 | 33 | 14, 16, 15, 17, 17 |
| `alukabss` | 12 | - | 4 | 4 | 4 | 4 | 4 | 8 | 2 |
| `hunter` | 30 | `human` 18, `xbow` 1, `fthrow` 1 | 8 | 0 | 1 | 17 | 23 | 27 | 13, 13, 12, 14 |
| `kain` | 21 | - | 5 | 1 | 7 | 5 | 5 | 5 | 4+10, 3+9, 12+14, 11+13, 4 |
| `morlock` | 41 | - | 8 | 0 | 1 | 19 | 21 | 29 | 14, 15, 17, 16 |
| `ronin` | 44 | - | 33 | 0 | 1 | 14 | 16 | 19 | 8, 9, 13, 12 |
| `roninbss` | 20 | - | 6 | 0 | 1 | 9 | 6 | 11 | 7 |
| `skinbos` | 19 | - | 6 | 1 | 0 | 3 | 6 | 12 | 5, 16 |
| `skinner` | 42 | - | 8 | 0 | 1 | 18 | 20 | 30 | 14, 15, 16, 17 |
| `sluagh` | 23 | - | 10/8 | 0 | 1 | 12 | 14 | 14 | 16, 17, 18+19+20 |
| `soul` | 1 | - | 0 | 0 | 0 | 0 | 0 | - | - |
| `vlgra` | 26 | `human` 24, `vlgr` 2 | 8 | 0 | 7 | 12 | 17 | 21 | - |
| `vlgrb` | 26 | `human` 24, `vlgr` 2 | 8 | 0 | 7 | 13 | 18 | 22 | - |
| `vlgrc` | 26 | `human` 24, `vlgr` 2 | 8 | 0 | 7 | 13 | 18 | 22 | - |
| `vwraith` | 24 | - | 7 | 0 | 0 | 14 | 7 | 21 | 11, 13 |
| `walbosb` | 9 | - | 1 | 1 | 1 | 7 | 1 | 8 | 2+4, 3+5+6+1 |
| `walboss` | 20 | - | 4 | 1 | 1 | 1 | 1 | 10 | 12, 6, 5, 6, 5, 2+3, 19 |
| `wallcr` | 53 | - | 9 | 0 | 1 | 20 | 27 | 32 | 17, 15, 16, 17 |
| `wrshp` | 39 | `human` 23, `knife` 1, `stick` 1 | 10 | 0/1/0 | 3/2/3 | 28/29/28 | 34 | 38 | 21, 23, 27, 25 |

How to read it:

- `hunter`, `wrshp` and the villagers are **human bodies that share one set of
  movements**. "`human` 18" means that 18 of the clips are stored in
  `HUMAN.SRA`. To change how all of them walk, that is the file to change.
- The bosses have few clips, and many actions lead to the same one: in `alukabss`
  nearly all to clip 4. Those are probably the actions it never does (INFERRED).
- `morboss` and `priests` exist only as loose files. The tool reads the archive,
  so they are not listed.

### 3.2 The parts of the body

The skeleton is cut in two or three ranges of bones, and each plays its own clip:
that is how a monster walks and looks around at once. For `hunter` they are bones
0 to 14, 15 to 30 and 31 to 43; for Raziel 0 to 13, 14 to 49 and 50 to 65.

## 4. The spectral realm

### 4.1 How it was found

The first try was to compare the memory of the running game in both realms. It
found 11 MB of differences, nearly all of them clocks (`notes/realm-diff.md`).
The mistake was to look for **a mark on each object**. There is none.

The second try went from the other end: which data of a level does nobody read
yet? Two lists of the room were left. One had 14 bytes per entry, and in all
11,386 entries of the first 89 levels checked, three of the numbers were **the exact position of the
vertex that the entry names**. The other three were then the way to somewhere
else. The code that walks that list confirmed it and showed two global values
beside it (`notes/realm-morph.md`):

- how far the change has gone, from 0 to 1000;
- which realm it started from.

### 4.2 The rules

| Rule | Value |
|---|---|
| how long a shift takes | 50 frames of 1/30 s: 1.667 s |
| into the spectral realm | always allowed. With a full material bar the spectral one starts full, else at 83% |
| back to the material realm | only with a full spectral bar, beside a `portal` or `wportal`: within 450 units, and 63 in height |
| health | the material realm drains 5 per frame, the spectral one gives 10 |
| the material bar runs out | the shift is forced |
| who is there | each monster belongs to one realm, which its variant says |
| the first levels (`under*`) | always spectral, without health |

Health is one number for both bars: under 100000 is the spectral one, above it
the material one (`notes/player-health.md`).

## 5. The deformation

The twisted rooms are not a filter on the screen. Each level is stored once, in
its material shape, with the way to the other one.

### 5.1 What a level stores

| Data | What it does |
|---|---|
| list of vertices that move | vertex, its material place, and the way to its spectral place |
| second colour for each vertex | the blue light of the spectral realm |
| two back colours and two fogs | one for each realm |
| a spectral offset on a placed object | a torch or a platform that is elsewhere in the other realm: 177 objects |

### 5.2 What happens in each frame

1. The time goes on, from 0 to 1000.
2. It becomes a weight `w` with a soft start and end. With `t` up to 500,
   `(2t)³ / 2000000`; after that the same curve turned round.
3. Each listed vertex goes to `material + way × w`.
4. **The floor and the walls move with it**, so a way that is closed in one realm
   is open in the other. Raziel and the monsters stand on the moving floor.
5. Each object with an offset goes to `place + offset × w`, unless it has already
   been moved by hand or by itself.
6. The back colour goes from one realm's to the other's.
7. At the end the positions are set exactly, so nothing drifts after many shifts.

### 5.3 How it was checked

- All 89 levels: every list names existing vertices, none twice.
- In numbers, `cathy28`: after 99 ticks the shift is at 990 of 1000; after 100 it
  is spectral and the back colour is 0, 40, 60, as its file says.
- On the way back the curve runs the other way, with the same numbers.

### 5.4 What is missing

Only the sound and the music of the shift. The colours of the vertices, the back
colour and the fog are drawn too, and change with the same weight as the shape.

## 6. Do it yourself

| Question | Command |
|---|---|
| Which clips does this character use? | `python character_animations.py <dir> skinner` |
| Let me see clip 14 | `--play ... --clip-inspect 14 --sra-dir <dir>/OBJECT` |
| How long is each clip, which bones move? | `--clip-metrics` |
| What sounds and hits are inside a clip? | `--animate ... --list-events` |
| Which attacks does Raziel have? | `python player_attacks.py <DAT>` |
| What does a shift do in this level? | `--play --headless --unit cathy28 --input-script "shift:1,forward:100"` prints a `realm` line |

To go on with something that is still unknown, start from the action or the state
that uses it, not from the clip: find who asks, and the number gets its name.
