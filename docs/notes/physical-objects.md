# Doors and switches

A door, a gate, a hatch, a crank, a valve and a lever are one kind of object in
the original: the record of the object says how it is used, and the object's own
`.SRA` has both its clips and Raziel's.

## Record

The object's header points at its tuning (`+0x1C`). A physical object has
`0xB00B` at `+0x04` of it, and its class at `+0x02`. Class 2 is a switch:

| Offset | Meaning |
|---|---|
| `+0x08` `i16` | where Raziel stands to use it, on its y axis |
| `+0x0A` | kind: 9 door, 7 turns a quarter each time, 6 lever that he holds, others |
| `+0x0C`, `+0x0D` | its clip when it goes on and off |
| `+0x0E`, `+0x0F` | its clip when it is disabled and stays off or on (`0xFF` none) |
| `+0x10` | its clip when a door closes |
| `+0x11`, `+0x12` | how long he walks on through a door left on and off, in 1/30 s, plus 6 |
| `+0x14` to `+0x17` | Raziel's clip: off, on, off and disabled, on and disabled |
| `+0x18` | state it starts with: 1 on, 2 enabled |
| `+0x19` | clip whose first pose it rests in |
| `+0x1A` `i16` | how near he has to be |
| `+0x1C`, `+0x1D` `i8` | between which heights |
| `+0x1E`, `+0x1F` | how far it may be from where he looks, around and up, in degrees |

Raziel's clips have his 66 bones, so the same file is read with two sizes.

## Using one

1. The action button looks for the nearest one within those limits.
2. For a door, the side he comes from decides its state first, so that it opens
   on the right one.
3. He is put at his distance, looking at it. Both clips start together.
4. A door starts to close when his clip ends. He walks on with clip 123, 16 units
   every 1/30 s.
5. A held lever goes back when he lets go of the button, or when something hurts him.
   A blow in any other use waits until he is done. The clip with which
   `lngswch` does has one key and moves nothing, and lasts 1/30 s.

A disabled one plays its refusal, or does nothing.

What decides whether he uses it (CONFIRMED in the binary):

- The button looks for a block to hold first, then a door or a switch, and then what
  he works with what he holds (`soul-reaver.md`). With none of them it is an attack.
- Something heavy in his hands keeps him from blocks, doors and switches.
- Walking, he comes to a stop first, and hears no button and no stick until he stands.
  Without a sound he does not use it. A weapon at his feet he takes as he walks.
- One that still moves can be used again: a door that closes opens once more.
- One that turns (kind 7) is used from a quarter farther on after each time, because its
  own turn counts once more. If a level starts it on, its first turn moves nothing.

## Scripts

| Attribute | True when | Doing it |
|---|---|---|
| `0x24`, `0x25` | on, off, with its clip over | works it if it is not so |
| `0x26`, `0x27` | disabled, enabled | makes it so (CONFIRMED in the binary) |
| `0x8F`, `0x90` | going on, going off | |
| `0x79` | it was worked; asking resets it | |

The scripts name an object by its number, not by where it is: the two `spldum` of the
double doors of `city2`, `aluka32`, `fire5` and `oracle21` are in one place, and so are
the two gears of `oracle17`.

The doorway itself is closed by a terrain group that the script opens
(`terrain-groups.md`). The script also holds a fixed camera: `0x44` is the object
it stands at, `0x45` the one it looks at, and mode 5 starts it.

Code: `src/switch_data.rs` reads the record, `src/engine/switches.rs` has the state
and Raziel's use, and `event_runtime.rs` joins them to the scripts.

## Check

Raziel was put on both sides of each placed door, in 58 levels, and pressed the
button: 110 tries.

- 101 used the door, and 95 of them took him through.
- Four more (`out3`, `cathy67`, `cathy69`, `htotun1`) lead into the next level. The
  check had not loaded it; with it he gets through.
- In `stone14` he enters the next level and stops at its edge.
- In `tower8`, from one side, the script asks for something else first.
- Nine could not use it. In seven the level has no floor on that side, and in
  `clfpil1` and `filtunb1` the floor is 11 and 9 below the door, where the record
  allows 8.

## Limits

- The use from a quarter farther on and the use while it moves are only checked in
  tests, not seen in the original game.

The other classes have their own notes: 0 in `push-blocks.md`, 3 in `weapons.md` and
`soul-reaver.md`, and what moves along a path in `object-paths.md`. The cameras of the
scripts are in `live-scenes.md`.
