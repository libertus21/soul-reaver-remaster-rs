# Push blocks

Raziel pushes, pulls and flips blocks. They are physical objects
(`physical-objects.md`). This is how the original moves them, from its
library and the shipped data. `tools/py/block_census.py` prints the census
below.

## 1. The record

The object header points at its tuning (`+0x1C`), 12 bytes:

| Offset | Meaning |
|---|---|
| `+0x00` `u16` | version, `0x2FE3` |
| `+0x02` `u16` | family: 1 for every block |
| `+0x04` `u16` | `0xB00B` |
| `+0x06` `u16` | type bits: `0x8` it can be pushed, `0x2` it can be flipped, `0x4` on all of them |
| `+0x08`, `+0x0A` `u16` | 3 and 1 (`gasblk`: 3 and 2), not read yet |

- **Census.** 37 objects have the push bit. The retail levels place 89 of
  them, in 35 levels.
- **Push only** (type `0x0C`): `chpblk`, `firblk`, `gasblk` and `pshuba`.
- **Push and flip** (type `0x0E`): all the others, such as `pshblk`,
  `stnblk`, `orblka`–`d`, `pshsca`–`g`, `tubsca`–`c` and `nigblk`.

## 2. The clips

- **Where they are.** Every block's `.SRA` has 15 entries. Entry 0 is its
  own: one key, its rest pose. Entries 1 to 14 refer to the same entries of
  `paths` (`sra-anim-list.md`). So all blocks move with the 14 clips of
  `PATHS.SRA`.
- **Keys.** The time per key is 50 in all of them.

| Path | Keys | Used for |
|---|---|---|
| 1 | 104 | flip |
| 2, 3 | 102 | sideways, one each way |
| 4 | 82 | pull |
| 5 | 92 | push |
| 6 | 62 | pushed over an edge |
| 7 | 104 | tipped down a drop |
| 8–13 | 1–2 | rests |
| 14 | 80 | flipped off an edge, falling (it starts with a fall speed of −50) |

A block moves with its clip: the clip carries it one square, and it does not
slide by itself. In each key bone 0 goes along by the value of the key (−y is ahead, z up)
and bone 1, the middle, is turned about x to the angle of the key. The sums are 639 ahead for
paths 1 to 7, 639 up too for path 7, and a quarter turn for 1, 7 and 14. The clips are for a
body of 3 to 5 bones: with 2 their masks do not read.

## 3. A push

**Taking hold.** The button starts clip 21 (blend 6) and puts him at his
distance. What he does at its end depends on the button and the block:

| At the end of clip 21 | What he does |
|---|---|
| The button is held, and the block is less than 640 away and at most 15 above or below | he leans on it: clip 20 once (blend 3, 78 ticks), then holds with clip 22 (blend 2) |
| Otherwise | he shoves it: clip 23 (blend 3), and when the clip is at 400 the block goes a square with path 6, over an edge too. If it cannot go he stops at once |

All of this is for the material realm: a spectral Raziel cannot take hold of a block or
roll it ([object-paths](object-paths.md#the-other-realm-stands-still)).

So a tap of the button moves a block one square, and one that is 15 to 255
above or below him can only be shoved. He moves a block only from clip 22.
Letting go of the button in clip 20 or 22 lets go of the block, and so does a
block that is no longer at his height, as one that fell. His head plays its own
clip as he holds, pushes, pulls or shoves with a tap.

**Raziel's side.** In his push state, the direction pressed asks the block
for a path:

| Direction | Path | His clip |
|---|---|---|
| Forward | 5 | `0x2E` on both halves |
| Forward, but the block goes over an edge | 5, then 6 | `0x17` |
| Back | 4 | `0x1F` on both halves |
| Across: path 2 along (−t₁, t₀), path 3 along (t₁, −t₀) | 2 / 3 | `0x1E` / `0x2D` |

t is the axis from the block to Raziel; the push goes along −t and the pull
along t. Looking at the block, (−t₁, t₀) is his right, so path 2 goes right
and path 3 left. Which button sends which message is not read; the engine
goes by the axis.

Before a sideways or backward move, a probe from the middle of his body, where
he stands, goes 704 the way of the move and then 640 down. Nothing may be in
the way and there must be a floor.

**Over an edge.** A push answered with bit `0x2` but not `0x4` is an edge:
he plays clip 23 (`0x17`) and asks the block for path 6. When clip 23 ends
he leaves the push state, also when the block still falls.

**The block's side.** A block takes the push message (direction, path,
who):
1. It refuses if it is not a block (`0xB00B` and type `0x8`), if it is busy
   (mode `0x214A`) or if any block is moving.
2. The direction is reduced to an axis: each part is −1, 0 or 1, cut at
   ±1024 of 4096.
3. It checks the move:
   - The push message clears the flip mode (bit `0x8` of its state); only a
    flip sets it.
   - Blocks stacked on it must be free to go too: a line from the middle of each, 320
     above its base, to 704 ahead.
   - A line goes from its middle, 160 above its base, to 704 ahead (`0x2C0` a
     square of the axis). A face or object there is a wall. Otherwise a second line
     goes 640 down from that end, for a floor. The wall of a room may so stand up to
     256 short of the far side of the square: in `train9` it is 11 short.
   - These lines meet a face only from its front, of the level and of objects alike. So some
     walls let a block in and not out again, as those of `oracle8`.
   - The probe sorts the result. Normals are compared ± 6:
     - A face ahead that is neither floor (`0xFFD`) nor slope (`0xE4C`) is
       a wall. A block in the flip mode may then tip over it (path 7). The
       answer is `0xB`.
     - No floor there: a second probe looks 2560 down. With no floor
       there either, or with a flat one (normal up above `0xF3C`):
       - a push (path 5) is answered `0x2`, an edge;
       - a side move (paths 2, 3) is refused;
       - in the flip mode the block goes over the edge with path 14;
       - any other path starts as asked.
       A steeper floor below refuses the move.
     - A floor, up to 480 under the base: the move goes on if it is level (`0xFFD` to
       `0x1003`). Where it is lower, the block falls after its path.
   - Some objects can stand in the square ahead, ±320 around: those with
     the object flag `0x80000` (the monsters, and the souls), not hidden, and whose query 0
     lacks bit 30. A line 1344 (`0x540`) ahead from the block's middle then refuses
     the move if it hits.
   - A block that stands on a slope of 26 degrees does not go along it.
   - Which of these branches each retail puzzle takes is not checked.
4. A good move:
   - keeps where it started (`+0x12`..`+0x16` of its state);
   - sets mode `0x1000` and the instance's "moving" flag;
   - answers with bits `0x1` (accepted), `0x2` (moving) and `0x4` (a plain
     move) or `0x8` (over an edge).
5. While it moves, the clip runs. When its section pauses, the block is put
   back on the grid (640 across, 160 up and down) and is free again (mode `0x1`).
6. With no floor under it, it falls by 10 a frame² from a stand, or from 50 a frame after
   path 14 and for the objects with the flag `0x400` (`tubblka` and `tubsca`). Its top speed
   is 640 a frame.

## 4. A roll

**Raziel's side.** A block whose type has bit `0x2` is rolled over by a
blow, not by a hold:
- He sees it in slot 2 of his engagement mask (bit `0x4`) when it is nearer
  than 640, at most 15 above or below, within the `0x3C7` angle and with the
  terrain line 320 ahead clear. Type bit `0x4` uses slot 1 the same way; a
  push block (bit `0x8`) uses slot 0 within 525 and ±255.
- In his attack state, when a blow lands (event `0x2000000`) on such a block
  and the combo is not at its third attack, he sends `0x800001` along the
  push axis (away from him).
- If the block takes it, he is put at his distance from it and plays clip 5,
  or clip 85 (`0x55`) when the answer has bit `0x8`. When that clip ends he
  is free again.

**The block's side** (`0x800001`):
- It refuses unless its type has bit `0x2`, nothing stands on top of it, it
  is not locked (state bit `0x2000`) and no block moves.
- It cuts the axis as for a push, sets the flip mode (state bit `0x8`) and
  path 1, then runs the same check as a push:
  - a floor ahead: path 1, a quarter turn onto the next square;
  - no floor within 160 but a flat one within 2560, or none: path 14, the
    roll over the edge, then a fall (`zVel` −50 in KAIN2's `ExecuteFlip`);
  - a wall it can tip against: path 7, answered `0xB`. The first face ahead is no floor
    and no slope, the floor 704 ahead is 640 higher (631 to 649), and a level line 640 over
    its middle is clear for 704 ahead.
- Paths 1 and 14 need the 640 over its middle clear, and path 1 also that level line.
- The turn is on bone 1, the block's middle (z 320); the instance stays on
  the grid.

## 5. Scripts

- The scripts read the blocks through where they are and how they are
  turned: `Instance.05` and `Instance.09` on blocks and `marker` objects,
  and `Place.19` on markers. `cathy13` asks, for each of four blocks, that
  it stands on its marker and is turned as the marker is.
- `Instance.09` reads the rotation the object's query 7 gives, else its own
  rotation. For a block, query 7 is the Euler angles of its bone 1 matrix:
  its rolls.
- `==` between two turns (KAIN2 `EVENT_CompareRotationVectors`) builds both
  matrices and takes the dot product of an axis turned by each, in units of
  4096:
  - with no axis named, x and y must both give 3968 to 4224;
  - `.06`, `.07`, `.08` name x, y or z alone;
  - `.60`, `.61`, `.62` name x, y or z and also take −4224 to −3968.
- The physical-object query `47` tells whether a block is moving or on.

## 6. In the engine

`src/engine/blocks.rs` and the player's step in `src/engine/frame.rs`:

- An object is a block when its record says family 1, `0xB00B` and type bit
  `0x8`. It spawns with its solid triangles, or a 640 cube without them, and
  Raziel and the other blocks collide with it.
- Taking hold: the button, with a block nearer than 525, at most 255 above or
  below, and within `0x3C7` of his facing. He stands 461 from its centre on
  the nearest side, faces it and plays clip 21. Then he leans on it, holds it or
  shoves it as in §3 (`blocks::Doing`).
- Forward, from his own facing (`ledges.md`), pushes it (clip 46), back pulls
  it (clip 31). Some walls stop only blocks, or only him while he moves one
  (`terrain-groups.md`). Right and left
  move it across with paths 2 and 3 (clips 30 and 45). It goes one square
  of 640 in its clip's keys as ticks (92, 82, 102), and he goes with it. A
  move starts when:
  - the level, or the top of another block, has a floor 704 ahead of the
    block's base, level and at most 480 below. From more than 80 down it falls there after its
    path, and he lets go;
  - the original's line, 160 above its base to 704 ahead, meets no wall and no
    other block;
  - no block is moving;
  - no live monster stands in the next square, or there is room behind it;
  - unless he pushes, his own way is free and has a floor: other blocks
    stop him there, and he can stand on them.
- A push where that floor is more than 480 down, however far, goes over the edge:
  he plays clip 23 and stays, and the block goes one square in 62 ticks
  (path 6), then falls to the floor. He is free when the clip ends. He cannot move one
  sideways over an edge.
- Each move follows its clip of `PATHS.SRA`, a key a tick (`blocks::Paths`).
- What is stacked on a block goes along as it moves, also over an edge and down. In the
  original each thing remembers the object that it rests on and follows it. Every block of
  the pile needs its way free, or none moves.
- What a script took away stops no block, and he cannot take hold of it.
- A blow of his attack, not the last of a combo, on a block that rolls (type
  bit `0x2`) between 525 and 640 ahead, at his height, rolls it a square
  away in 104 ticks (path 1), or over an edge and down (path 14). Nothing
  may stand on it. He is put at his distance and plays clip 5. The block
  turns a quarter about the axis across its way, its top going ahead, and
  is drawn turned about its middle. Against a wall with a floor 640 higher it tips up there
  in 104 ticks (path 7), and he plays clip 85. The level and the other blocks count for the
  room that a roll needs.
- The scripts see a block at its base and with its rolls, and compare turns
  as the original does.
- A block can leave its unit through a doorway (`src/engine/frame/strays.rs`), as the
  sixth one of `stone11` has to, which starts in `stone10` (id 2054):
  - where the floor ahead is not of his unit, that of the units one doorway away
    counts, with their walls and blocks;
  - the block that he holds goes with him through the doorway;
  - one that stands where its unit has no floor and his has one comes into his;
  - the scripts of every unit read it and order it where it is now, by its number. In `stone11`
    that is how the scene begins as soon as the sixth block is pushed onto its mark. A saved
    game keeps it by its own unit.
- Only a face that looks up is a floor for a block. In `oracle18` the walls that keep the blocks in
  (`0x100`) are boxes that look inward, and blocks fall in through the lid.
- `stone1` has one block (`frcblk`) and `nighta5` has six. With the level's
  own geometry each of them has at least one free side.

## Limits

- **Edges:** with no floor at all below, in his unit or the next ones, the original lets
  the block go, out of the level; ours refuses.
- **Not checked:** the line 320 ahead of Raziel before he takes hold. A soul that is not a
  monster's body does not count as a creature in the next square, and what query 0 says with
  bit 30 was not read: here a dead monster does not count.
- **Slopes:** the rule for a block that itself stands on a slope is not done. At the start
  of the released levels, none of the ways of the 89 blocks is refused for a slope.
- **Between units** is ours: how the original hands a block over was not read. A blow
  does not roll one through a doorway, and a script does not draw, hide or move one
  that came from another unit.
- **Not done, and not needed:** `object.26 = 1` locks a block and `object.27 = 1` unlocks it (state
  bit `0x2000`). No script of the released levels, the cut ones or the demo does it to a block.
- **Not read yet:** the record's two words.
