# Terrain groups

A room divides its faces in groups. Level scripts hide, show and open them, which
is how a doorway stops Raziel until its door is used, how a wall breaks and how a
room changes after a scene.

## Records

The room record has the count at `+0x44` and the place of the records at `+0x48`.
A record has 36 bytes:

| Offset | Meaning |
|---|---|
| `+0x00` | root of the group's tree, which begins with the sphere around it: `i16 x, y, z`, `u16` radius |
| `+0x04`, `+0x08` | its leaves and where they end; a leaf has 48 bytes |
| `+0x0C`, `+0x14` | how far it is moved, in all and by the level itself; always 0 in the file |
| `+0x12` | flags, `u16` |
| `+0x1A` | id, `i16`; scripts name the group by it |
| `+0x1C` | the id of the placed object it moves with, or `0` or `-1` |

A leaf has the place of its first face (`u32`, `+0x08`) and how many follow it
(`i16`, `+0x0C`). In the 372 levels of the archive every face is in exactly one
leaf. Group `-1` has the trigger faces (`unit-doorways.md`).

The lowest place that the leaves name is face 0. The engine counts from there,
because an edited level may have moved its faces. Faces that the editor added are
in no group: they are drawn and they block.

## Flags

| Bit | Meaning | Class |
|---|---|---|
| `1` | not drawn | CONFIRMED |
| `2` | open: nothing collides with it | CONFIRMED |
| `0x40` | the light of a torch does not reach it (`torch-light.md`); some bodies treat it in another way (partly read, not used) | CONFIRMED |
| `0x100` | only pushed blocks collide with it: the walls that keep a block in its puzzle. From behind they let it through | CONFIRMED |
| `0x4000` | it stops only Raziel's own way while he moves a block | CONFIRMED |
| `0x100` and `0x4000` | only the camera collides with it, and the lines of the monsters' paths (`path-planner.md`) | CONFIRMED |
| `0x2000` | only monsters collide with it | CONFIRMED |
| `0x1000` | the camera goes through it | CONFIRMED |
| `0x8000` | he does not take hold of its edges ([ledges](ledges.md)) | CONFIRMED |
| others | `0x80`, `0x20`, `0x10`: what it does to a monster on it (`vampire-deaths.md`) | partly UNKNOWN |

Two marks of a single face also let everybody through, whatever its group:

- bit `0x08` of the face's attributes (`+6`): the surface of water, which is
  only noted as such;
- bit `0x2000` of the attributes of its texture record (`+0x0A`).

The released levels have some 18,900 faces of water and 6,400 with such a
texture, in 37 levels. 38 groups are for blocks, 9 for monsters, and 70 let the
camera through.

All four combinations occur when a level starts: 1 alone is an invisible wall, 2
alone a curtain, and 3 is something that is not there yet. Each of the 63 doors
that stand in a doorway has an invisible wall in it.

## What scripts do

| Attribute | True when | Doing it |
|---|---|---|
| `0x0A` | hidden and open | sets both bits; `= 0` clears them |
| `0x0B` | the opposite | clears both bits; `= 0` sets them |
| `0x34` | not drawn | sets or clears bit 1 |
| `0x35` | open | sets or clears bit 2 |
| `0x73` | | sets or clears bit `0x40` |
| `0x95` | | sets or clears bit `0x20`: it burns |
| `0x2C(z, n)` | | moves it to `z` over where the level has it, evenly in `n` frames of 1/30 s |
| `0x2E(z, n)` | | the same, and the water of the unit as far |
| `0x2D(z)`, `0x2F(z)` | | the same two, at once |

## Groups that move

All CONFIRMED in the binary.

- **With an object.** 68 groups in 28 levels name a `spldum` or `spldus`, an
  object that is not seen and goes along a path ([object paths](object-paths.md)). In each
  frame the group moves as far as it did. These are gates, lifts and pistons made of
  the level's own faces. They only move; they do not turn. Those of a `spldum` stand still
  while the world is spectral.
- **By a script**, with `0x2C` to `0x2F`: `skinnr1`, `skinnr14`, `oracle17`, `tower11`
  and `nighta5`. In the last two the water goes with it.
- Who stands on it goes along: Raziel, the monsters and the blocks. In the original
  that is only for the groups of an object; on the others he is lifted by the floor
  under his feet, which comes to the same.

Here a group has an `offset`. A corner of a group that moved counts as one more
vertex (`RoomTriangles::moved`), because its neighbours may stay. The walls are built
again in each tick in which one that is not open moves. A saved game keeps where
scripts put a group.

Tried headless: in `oracle5`, two laps around the dial turn it, one gate comes down
1906 and the other goes up 1903.

`src/level.rs` reads the groups with the faces and tells whom each face stops
(`RoomTriangles::faces_that_stop`), `world.rs` builds the walls of Raziel, and
those of the monsters and the camera where they differ. `event_runtime.rs` changes
the flags, and the frame rebuilds the walls when a group opens or closes. The
window leaves hidden faces out, in the levels around too.

## Tool

`tools/py/terrain_groups.py <BIGFILE.DAT> [unit]` checks the numbers above, or
lists the groups of one level, the object each one moves with and which one closes
each door. The line `terrain group=5 moved=x,y,z` of a headless run says which ones are
not where the level has them.

## Limits

- Some monsters of the original still touch a group that burns or wets them when it
  is open or only for blocks. Here they do not.
- The climbable walls of a group stay where the level has them.
- The original moves at most five groups by script at once. Here there is no limit.
- Showing an object together with a group (`0x0B` with an object) also changes the
  shade of its corners in the original. Here it does not.
- `player.2B` is the group of the floor Raziel stands on. The original also gives
  the object he stands on, if it is one. Here it is always the level's floor.
- The editor shows and picks the faces of every group, hidden or not.
- When Raziel leaves a level and it is dropped, its groups start again.
