# Objects that move along a path

Lifts, bridges, sliding doors, swings, gears and dials move along a path that the
level stores for each one. 355 placed objects have one. Scripts start, stop and
send them.

## Path

`+0x38` of the placed record points at four offsets: position, rotation, scale and
an extra channel. Each leads to 8 bytes: the offset of its keys, how many (`u16`),
whether they are turns (`u8`) and how it repeats (`u8`). An object without one uses
the `+0x2C` of its first model, but none of the placed ones does.

| Key | Fields |
|---|---|
| Position, 32 bytes | frames to the next (`i16`), x, y, z (`i16`), the way it leaves and the way it arrives (3 `i32` each) |
| Rotation, 10 bytes | frames to the next (`i16`), quaternion x, y, z, w (`i16`, 4096 = 1) |

A frame is 1/30 s. Positions are in the level's own coordinates and replace the
place of the record. Rotations come on top of the record's rotation.

Placed record flags: `0x10000` is a camera path, `0x100` never moves.

## At the end

Repeat bits: 1 goes back and forth, 2 and 4 start again. Without 4 it also turns
round at the end, so the next order to play brings it back.

Object header flags, at `+0x00`:

| Flag | Meaning |
|---|---|
| `0x01000800` | stands still until a script starts it |
| `0x01001000` | stops at the end |
| `0x10002000` | stops at the end for good |
| `0x50` | its own shapes stop Raziel |
| `0x8` | it belongs to the spectral realm |
| `0x80000` | it is in both realms |

## The other realm stands still

CONFIRMED in the binary. When the world has finished its change to a realm, the original
marks every object of the other one, unless its header has `0x80000`. A marked object does
not go along its path. Without `0x8` an object belongs to the material realm, so a
spectral Raziel stops the doors, lifts and bridges where they are.

- During the 50 frames of the change they still move; back in their realm they go on when
  the change is over.
- Orders of scripts still arrive, and scripts go on counting their waits. A door that was
  told to close closes when he is back.
- `spldum` moves in the material realm only; `spldus`, which does the same work, in both.

A few puzzles are made of this: he works a door that shuts too soon, shifts, goes
through, and comes back at a portal behind it (`fire5`, [glyphs](glyphs.md) §6).

## Scripts

The path is attribute `0x0C` of an object.

| Attribute | Reads | Does |
|---|---|---|
| `0x0D`, `0x29` | it is moving | start, or stop with 0 |
| `0x0E` | it is not moving | the opposite |
| `0x0F`, `0x28` | frame | be at that frame and stay |
| `0x10` | how it repeats | 1 back and forth, others from the start again |
| `0x11` | direction, 1 or -1 | backwards when less than 1 |
| `0x16` | length | |
| `0x1C` | | go to that frame |
| `0x1F` a, b | | stay between two frames; -1, -1 ends that |
| `0x22`, `0x23` | | after `0x1C`: go there over the end, forwards or backwards |

## Solid objects

A bone's shapes (`+0x14` of its record) are three lists of a count and an offset:
faces (`+0x00`, 12 bytes: three vertex numbers first), spheres (`+0x08`) and boxes
(`+0x10`, 28 bytes: lowest corner at `+4`, highest at `+10`). 62 of the moving
objects have faces or boxes. Bridges have none: the script closes a terrain group
under them (`terrain-groups.md`).

Raziel is carried by what he stands on, and turns with it.

An object without a path is solid too when its header has `0x50` and a bone has faces or
boxes. `tools/py/solid_objects.py` lists the 97 kinds that levels place. Some 50 placed ones are
neither on a path nor a block, a door, a switch or a portal: covers, windows and gates of the
cathedral, anvils, the `bellow` of `htorm1`. They stop him where they stand.

- **The shape goes with the bones.** Only the `bellow` has solid bones that a clip moves: bone 8
  is a paddle that goes up and down. Here its shape is made for each key of a clip, and what lies
  between two keys is blended.
- **Header flag `0x400`** (CONFIRMED in the binary): who stands on it is tied to the bone
  under his feet. Each frame he gets the place that he had in that bone's own axes, and turns
  about z as far as it does. Without the flag the floor only moves under him. Here the triangle
  under his feet stands for the bone.

Code: `src/object_path.rs` reads the path, `src/engine/movers.rs` moves along it.
`tools/py/object_paths.py` lists them all.

## Limits

- Scale keys (11 objects) are not applied.
- What is solid along a clip of another object's file stays at rest.
- A moving object does not push Raziel or crush him. It only stops him.
- Monsters are not stopped or carried.
- What an object does after its end for other header flags is not read.
- An object of the material realm whose second flag word has `0x2000000` starts again when
  the way back begins, not when it ends. Ours waits for the end.
