# Doorways between level units

How a level unit says where it ends, what lies behind, and when the player has
left it. Checked on the archive, the cut levels and the 1998 demo levels with
`tools/py/unit_portals.py`; the rules come from reading the original's code and
are **CONFIRMED** unless marked.

This settles the question `level-transitions.md` left open. Placed `portal`
objects never were the way between units: they shift realms. The way out is in
the room record.

## 1. The data

Room record `+0x30` points at the doorway list: a `u32` count, then records of
`0x5C` bytes.

| Offset | Field |
|---|---|
| `+0x00` | `"<unit>,<number>"`: the unit behind and that unit's number for the same doorway (16 bytes) |
| `+0x10` | own number (`i32`) |
| `+0x14` | the other unit's id (`i32`, its header slot `0x3E`) |
| `+0x18` | low corner of the opening (three `i16`) |
| `+0x20` | high corner |
| `+0x28` | two words, 0 in the files |
| `+0x2C` | two triangles that close the opening (three points of four `i16` each) |

Twin doorways name each other: 821 of the 855 pairs in the archive, 170 of 172
in the cut levels, all 158 in the demo.

Room faces with bit `0x40` in byte `+6` are **trigger faces**. They form the BSP
tree with id -1, which holds every one of them and, in the archive and the cut
levels, nothing else. They are not drawn and do not collide. Their last `u16`,
the texture offset of a normal face, is a byte offset into the signal table that
the room record names at `+0x50` (`0xFFFF` = no signal). The record there starts
`count, 0, signal`; signal 18 changes the unit, and its values are the link
record of `level-format.md` §7 (own number, unit id, name).

So a link record belongs to a doorway through its trigger faces: 894 of the 903
doorways in the archive have them, all 185 in the cut levels.

## 2. Crossing

Every tick the original takes the step of each object's bone 1 (its place in the
last frame and in this one) and tests it against the trigger faces. A face fires
when the step goes from its front, or from the face itself, to behind it, and
through the triangle. The front of all 1800 unit-changing faces is inside the
unit, so only leaving fires them.

For the player, signal 18 asks for the change, which happens one tick later. Any other
object that nothing holds is of the unit behind the face at once, if that is loaded. If it is
not, the object is hidden and stops (CONFIRMED).

## 3. Arriving

The original keeps the neighbours loaded. Each unit has its own coordinates, and
a neighbour is placed by the difference between the low corners of the twin
doorways (the average, when two units share several). After the change everything
is shifted so that the new unit is back in its own coordinates. The player keeps
moving: nothing is reset.

## 4. This engine

- `engine/doorway.rs` reads the doorways and tests the step;
  `FrameState::take_crossing` reports one, and `Region::cross` makes the two
  units trade places and shifts the player by the twin corners.
- Speed, jump, facing, held buttons, camera and Raziel's clip go on.
- Both the window and `--headless --input-script` follow doorways. The console
  line is `warp from=under1 to=under2 player=... reason=walk`.
- A doorway whose unit or twin is missing is shut: the player stays on this side
  and the console says `doorway to=... closed`.
- The name index of the archive is kept in memory, so loading a unit takes about
  a hundredth of a second instead of 0.4 s.

### The units around

`engine/region.rs` keeps every unit up to two doorways away loaded and running,
each with its own monsters, doors and collision. `--headless` loads those one
doorway away.

- They take the realm from the player's unit and morph with it.
- Their monsters notice Raziel through the doorway, and hits go both ways.
- A unit is kept for the whole session once it was loaded. When Raziel comes
  back, its monsters, their wounds and its doors are as he left them. The
  original keeps less: it reloads a unit that is far away and remembers only
  some objects. A saved game
  keeps it on disk ([saved-games](saved-games.md)).
- The scripts of the units one doorway away see him and can command him and the
  camera ([event-runtime](event-runtime.md)).
- The window loads one unit per frame, the nearest first.
- `region units=4 near=city3,city5,city7` is the headless line.

### Things thrown through a doorway

A weapon he throws, a force bolt and the bolt of the Soul Reaver go on in the unit
behind the doorway (`src/engine/frame/passing.rs`, `Region::pass_throws`), from his
unit and into it, or between two around it.

- It starts there from where it was a tick before the doorway, so what stands right
  behind is still met. What it hits belongs to that unit, whose scripts can ask.
- A torch goes on shining.
- It has no number in the new unit, as a weapon that he carries there, so the
  scripts of its own unit do not see it any more.
- If that unit is not loaded, it flies on in its own and is lost there, as before.
- The original changes the unit of any object that crosses a face (§2).

### Monsters that go through a doorway

A monster walks, swims or flies into the next unit, whichever unit Raziel is in. Near a
doorway it is stopped and held by the terrain and the closed doors of the units behind it
(`Region::tell_doorsteps`, `src/engine/frame/passing.rs`).

- It keeps its record in its own unit, so scripts and saved games still know it.
- Raziel goes on facing it.
- Only its own steps and flights take it through. Bodies that push each other do not.
- Command 14 says which units it may be in (`monster-combat.md` §5).

Differences from the original: bosses stay in their rooms, except Dumah once he is free, and a
monster stays on this side of a doorway whose unit is not loaded. It is told that terrain again
every 16 ticks or 64 units, so for that long a door that has just moved still counts as it was.

### Shafts

A unit with walls and ways out but no floor (`lair32`, `lair33`) is a stretch of
a shaft. The player falls through it and out of its lower doorway, with the same
gravity as in any fall. Rising in one is not implemented.

### Walls and doors of the next unit

In the original all the loaded units lie in one world. A move is tried against the terrain of
his own unit first, then against that of every other loaded one, then against the solid objects
(CONFIRMED). A face counts only from its front: an invisible wall that closes the way out of a
unit, as in `soundg3` and `train9`, lets him in from outside. So a door that belongs to the unit behind a doorway stops him from both sides, and he
can use it from both.

`dblgate` between `htotun1` and `htorm1` shows it. The gate has no shape of its own; an
invisible terrain group of `htotun1` closes the way. The script of `htotun1` has a case for each side:
it opens the group when he uses the gate and closes it when he is through.

His own walls and those of the next units go into one sweep. Tested one after the other they
pushed him to and fro over a slanted doorway when he leaned on its side (`oracle12` and `oracle10`).

Here `FrameState::take_solids_beyond` gives him the walls, closed doors and solid objects near him
of the units one doorway away, and `look_at_switches` their doors and switches. What he does to one
of those goes back to its unit (`put_switch`). A door does not close while he stands in the
doorway, whichever unit he is in.

Differences from the original: units two doorways away do not stop him, and neither does what lies
behind a warp gate. An object of the next unit holds him, but does not carry him.

### Seeing the next unit

`engine/next_rooms.rs` draws each of those units with its objects only inside the
screen rectangle of its opening, as the original does, and only when the camera
sees the opening from inside. Behind a second doorway it is the part that both
openings leave. When the follow camera has stayed
behind a doorway the player came through, the room it stands in is drawn whole.
The orbit camera shows the unit alone.

Each room is in its own fog, as in the original: `next_rooms::airs` has how far it goes, by the unit and
the hour, and its colour. That is the back colour of the unit behind the opening. If the opening is itself in the fog of
the room before it (its farthest corner and 128 more), the colour is mixed with that of this one, by as much
as the fog hides there. The opening is first filled with it, so it shows where the next room has nothing.
Behind a warp gate all fades to black. The back colour of a unit he walks into goes on from the
one it had.

When the player goes through, the two rooms change places: what draws the next one, already in memory,
becomes the loaded one, and the one he left stays to be seen behind him, with the animations of its
objects as they were (`NextRooms::enter`). Nothing is read again.

Differences from the original:

- Bone 1 is taken at its rest height, not from the animated pose.
- The air of a room is known by its part of the screen. Two rooms with the very same part have that of the first.
- The corners of one doorway give the shift, not the average over several.
- Of the monsters only Dumah crosses ([dumah.md](dumah.md) §2). The others stop at the threshold.
- An object in the doorway is cut at its edge while the player is on the other
  side.

## 5. Exits that lost their link

A trigger face can name a signal record whose count is 0: the exit is there and
does nothing. `retreat6` has two, whose other sides are in `lair33`
(`level-editor.md` §7). `tools/py/room_gaps.py` lists them, with the holes of the
room. The `exit` line of a `.level` file gives them their way back.

## 6. UNKNOWN

- `warpgate` doorways belong to the warp gates (`warp-level-selection.md`).
- The other signals of trigger faces. Reached from a face, only **2** of the 896
  actions in 1,180 records carry a signal other than 18, and both are signal 0
  with an empty name (`event-system.md` section 1). The earlier figure of 1,100
  counted signal ids present in the table, not actions reachable from a face.
- The 15 archive doorways whose twin does not exist.
