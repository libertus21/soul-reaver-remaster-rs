# event-runtime - the event scripts, run live

`src/engine/event_runtime.rs` runs the event scripts of the player's unit and of
the units around him, once per tick, inside the simulation: with a window and
`--headless` alike. It covers the gameplay trigger subset without a full VM.

## Model
- Every positive-control signal (`control > 0`) is a per-tick monitor. For
  each slot in order: a null condition passes; otherwise the condition record
  is decoded and evaluated as ANDed comparisons (`apply` of a false compare
  fails the slot). When the condition passes, the slot's action record runs.
- `Event.attr 3 idx` is the target signal's saved `i16` variable, written on assignment.
  `Game.attr 0x1B` is the word of the held buttons: 1 forward, 2 back, 4 left, 8 right, `0x20`
  action, `0x10` shift, `0x80` jump, `0x40` crouch; the last two of `0x90` together count as none.
  What no script of a level reads, and this engine does not know, makes a condition false.
- Action `Event.attr 0x1A` on a type-3 Event descriptor arms the target signal
  (`current_stream 0 -> 1`). Targets resolve by the descriptor's control word
  against the unit's signals; held probe vars are read/written at signal
  `+6 .. +0xF`. Monitor   supports timer suspension: a monitor action applying `Game.attr 0x31 <n>`
  pauses that slot for `2 * n` polls and then resumes the remaining bytecode
  (a second timer pauses again).
- A started signal (`control < 0`) is a scene: `live-scenes.md`.

## How a condition is gone through (CONFIRMED)

Clause by clause, and it stops at the first one that is not true. This matters for what is told
only once: a blow, the force bolt, a use of a thing (`3C`, `6A`, `79`, `7A`). Reading it takes it
off, so a clause after a false one does not, and what he did still counts when the earlier clauses
become true. Until then the mark stays, however long it takes.

For the mark over what he could use, the original goes through all the clauses in a second pass
that takes nothing off. Here one pass does both: after the first false clause it only looks.

## An object that is not there (CONFIRMED)

It is dead, broken, or not made yet. Only its record is left, and little can be asked or said of it:

| Attribute | |
|---|---|
| `04` | with 0, forget that it is gone |
| `3E` | make it |
| `09` | how it was placed |
| `3F`, `8A`, `92`, `A0`, `A6` | 0; its flag; it was there and is gone; 0; it is dead |

Anything else, its place too, makes a condition false, and an action **waits**: it begins that
statement again each frame until the object is there.

20 objects have the flag `8` in their record: they are not made with the unit, a script makes them
with `3E`. They are the `soul` of `train2`, `skinner` ×2 in `out1` and in `huba17`, `vwraith` in
`cathy55` (2), `skinnr7`, `aluka6` and `pillars1`, `ronin` in `conecta1`, `train9` (2), `huba11` and
`huba14`, `wallcr` ×2 in `cathy40`, `vlgra` in `huba17`, `Kain` in `chrono1` and `skinbos` in
`skinnr9`. In this engine such a one is loaded with its unit, and `Part::waits` keeps it out of
everything. In the original it is made only then, which nobody can tell apart.

## The engine's own signals

Scripts name room signal blocks by number. Four negative numbers are sent by the
engine, and the level header points at the block of each:

| Signal | Header | When | Units that have it |
|---|---|---|---|
| `-2` | `0xB4` | the world settles in the material realm | 25 |
| `-3` | `0xB8` | the world settles in the spectral realm | 23 |
| `-4` | `0xBC` | the unit was loaded: his own, or one next to it | 286 |
| `-5` | `0xC0` | Raziel entered the unit | 312 |

A signal is true for one evaluation, and so is the one of a trigger face. `-4` is
how a level puts things back as he left them: "a saved variable is 1 and the unit
was just loaded: the door is open".

## Places

`==` between two places is not exact. The left one says how near is enough:

| Attribute | Numbers after it | Same place |
|---|---|---|
| none | | within 160 on each axis |
| `0x17` | radius | in a ball |
| `0x18` | radius, height | in a cylinder |
| `0x19` | x, y, z | in a box, sizes to each side |

Attributes `6`, `7` and `8` of a place are its x, y and z. In the scripts of the
game these are the zones that start nearly everything.

Doors and switches answer scripts and obey them (`physical-objects.md`), and so do
the groups of faces of a level (`terrain-groups.md`) and the objects that move
along a path (`object-paths.md`).

A button word equals a number when it holds all the bits of it. `0x14` and `0x15`
of the player tell whether the world is settled in the spectral or the material
realm; while it changes both are 0 (CONFIRMED). A clause may be a bare attribute, true when it is not 0. Each signal numbers
its objects on its own, so a value belongs to the object's authored id.

## "Or": a slot without an action

A slot whose condition holds and that has no action runs the next action of its
signal, and the conditions up to that slot are not asked (CONFIRMED, for monitors
and for scenes). So the scripts say "this or that": `train9` notes a vampire as
beaten when it is dead (slot 0, no action) or dying (slot 1, with the action). There
are 304 such slots in 100 units (`event_attributes.py`). An action that already ran
its once, or that still runs, is not run again.

## Other units

Everything that a script names has the number of its unit next to it (CONFIRMED). In
the table of names a record begins with its kind (`i16`), its own number (`+0x02`,
`i16`) and the unit's (`+0x04`, `i32`); an object has its id at `+0x08`. 112 units
name something of another: a puzzle solved in one room opens a way in the next.

| It names | When that unit is loaded | When it is not |
|---|---|---|
| a variable of an event | it is that one | what is written is kept, and the unit has it as soon as it is loaded; 0 until then |
| an object, its path, clip or sound; a terrain group; a signal | it is that one | a condition is false, and an action waits until it is loaded |

Places are the same for all: they are changed into the coordinates of the other
unit. A signal lasts for one evaluation of the units that ask.

In this engine the scripts of the units around rest in the `Abroad` of Raziel's
(`src/engine/event_runtime/abroad.rs`), and each takes its own out for its tick. A
unit without scripts is there too. One that is kept but more than two doorways away
counts as not loaded, except for its variables.

### The order in a frame (CONFIRMED)

First, every action whose wait is over goes on, and the slots after it in its event have
their turn. Then all the events are gone through from their first slot. So an action that
ends can begin again in the same frame: one with `game.31(1)` in it runs once a frame. The
count of `cathy49` falls by one each 1/30 s for that reason ([puzzles](puzzles.md) §8).

The slots after a wait of a scene (a negative number) are not gone through here at once.
They have their turn with the others.

### The units next to his (CONFIRMED)

The original has only the units behind the doorways of Raziel's loaded, and runs the
scripts of all of them each frame, by the same rules as those of his own:

- They know where he is, what he does and which buttons are held, so a scene can begin
  before he walks into its unit. `cityout5` takes him, speaks and shows itself while he
  stands before its doorways in `cityout3`.
- There is one Raziel, one camera and one voice for all of them. The mode of the camera,
  the modes it goes back to, its shot, slowness, tilt, roll and distance are the same
  whichever unit asks or sets them (`src/engine/event_runtime/stage.rs`).
- When he walks into another unit, a scene that holds him goes on, in the coordinates
  of the new one.
- A unit that he leaves behind is dropped, and hears `-4` again when it is next to his
  again. `tools/py/scripts_by_unit.py` lists the nine conditions that ask in which other
  unit he is; six of them do it at that moment. `oracle4` puts its wall on the side he
  comes from: 155 from `oracle11`. Its other condition names `oracle2`, which is two
  doorways away; when the original finds it true is UNKNOWN.

This engine keeps more units than the original. Those beyond the next ones still run,
but they do not see him nor what he has near him, their `-4` comes when they are next to his, and what they ask
of him or of the camera is dropped.

- `pillars1` shuts the door of `pillars2` and opens it when he uses it
  ([Soul Reaver](soul-reaver.md)).
- `huba10`, the room of the bridges, hides `huba11`, `huba14` and `huba20` whole
  while their bridge is up: they lie in the same place.

## Blocks on their marks

Ten levels ask whether any of several blocks stands on a mark: `sublist == marker`
is true when it holds for one of the objects of that name in the unit, and `!=`
when it holds for all of them (CONFIRMED). The usual 160 on each axis is near
enough, whatever the mark says.

The descriptor of the list has the number of a unit at `+4`, and only the objects of that unit
count. 0 or `?` (`0x3F`) there means those of all units (CONFIRMED). Every list names its own
unit, except that of `tower11`, whose block comes from `tower10`.

Each comparison remembers the objects it found, by its number in the condition.
`list n` in a later comparison or in the action means those: `list 0.0A = 1` hides
the block that is on the mark.

In `oracle5` a door shuts when a block is pulled off its mark (tried headless).

## What scripts ask about a monster

| Question | Answer | Class |
|---|---|---|
| `monster.8B` | it lies dead | CONFIRMED |
| `monster.38` | what `skinbos` is in: 1 in the cage, 2 under a gate, 8 held by it ([Melchiah](melchiah.md)). 1 when `kain` is beaten at the Pillars ([Kain](kain.md)), and when `walboss` has no life left ([Zephon](zephon.md)). 1 when `roninbss` is free ([Dumah](dumah.md)) | CONFIRMED |
| `monster.A7` | it is dying: with a weapon in it, on a marker, or from the last blow | CONFIRMED |

| `monster.A6` | it is dead, whether its body is still there or not. `huba4` asks it of its two ronin | CONFIRMED |
| `monster.A0` | it is a `sluagh` or a `vwraith` without health, that he can suck in: the original then counts it as a soul. `train5` asks it to say how to feed | CONFIRMED |

When the monster is gone `8B` and `A7` have no answer, so the slot fails.

`object.97` is the number of the unit where the object is, and 0 when it is not loaded. Dumah can be in
another unit than his own ([dumah.md](dumah.md) §2).

## What scripts ask about Raziel

| Question | Answer | Class |
|---|---|---|
| `player.2B == group` | he stands on that terrain group. Every warp gate starts so: its platform is a group | CONFIRMED |
| `player.97 == unit` | he is in that unit, asked by the units around too | CONFIRMED |
| `player.13 == n` | bit `n` of what he does now: 5 the start of a running jump, 9 takes hold of a block, 10 holds or moves it, 17 aims what he holds, 18 swims, 25 faces an enemy, 29 strikes, 31 looks through a warp gate | CONFIRMED |
| `player.9F` | his health is full | CONFIRMED |
| `player.89 == n` | he has ability `n` ([abilities](abilities.md)). The six levels of the glyphs ask it, and `nightb5` for the running in circles | CONFIRMED |
| `player.12 == n` | how deep he is: `64` at the surface, `16` deep under it, `32` over it ([swimming](swimming.md) §1). `aluka6` and `aluka27` ask it to teach him to dive | CONFIRMED |
| `player.A1` | he has something in his hand, besides the Soul Reaver. The original gives 1, 2 or 3 by its kind, but only `pillars9` asks, and only whether it is 0 | CONFIRMED |
| `game.9B == n` | bit `n` of what he did at least once: 12 ate a soul (also set when the game does not start in an `under*` unit), 15 ran out of spectral health; the rest below | CONFIRMED |
| `game.9A == n` | bit `n` of what he could do here (below) | CONFIRMED |
| `game.9D == n` | the number of the advice on the screen, `-1` without one | CONFIRMED |
| `object.39` | he has just run around it twice ([constrict](constrict.md)) | CONFIRMED |
| `object.3C` | he struck it with his hands or the weapon in them ([struck things](struck-things.md)) | CONFIRMED |
| `object.79`, `object.7A` | he used it with what he held, in its first or second way ([Soul Reaver](soul-reaver.md)); of a switch, `79` says that it was worked | CONFIRMED |
| `object.6A`, `group.6A` | his [force bolt](force.md) hit it | CONFIRMED |
| `object.92` | it was there and is no more: dead, broken or eaten | CONFIRMED |

- For the three with bits, `==` and `!=` test one bit; they do not compare numbers.
- `game.91 = 1` ends the game: what follows is in `ending.md`.
- `game.8E = n` shows an advice and `game.9C = n` takes that one away, once it is
  all there. See [advice](advice.md).
- `object.04 = n` ends an object, with 2 or 5 in pieces. See
  [struck things](struck-things.md). `object.04 = 0` does not end it: it takes off the mark
  that it is gone for good (CONFIRMED).
- `object.3E = 1` makes an object that is not there: one whose record has the flag `8`,
  which waits for it, or one that is gone and has lost that mark (CONFIRMED). `aluka6` makes
  its broken windows whole with both. It does nothing if the object is there. With one that
  still has the mark nothing is made, and the line waits there as it does for any object that
  is not there. The value is not looked at (CONFIRMED).

The two words `game.9A` and `game.9B` share their bits. The first is worked out
again every frame. The second only grows (`engine::frame::near`):

| Bit | He could, or he did |
|---|---|
| 0 | hold a block, standing |
| 1 | roll a block over, crouching |
| 2, 3 | work a switch; work a door |
| 4 | pick up a weapon, with empty hands, in the material realm |
| 5 | a monster nearer than 1920 and 512 up or down; he has attacked |
| 6 | grab a stunned monster, with empty hands |
| 7, 8 | run a stunned vampire through; set it on fire with the torch in his hand |
| 9 | aim the weapon in his hand; he has thrown it |
| 11 | use a warp gate: nearer than 256 to its `warpg` mark |
| 13 | shift at a portal, from the spectral realm |
| 10 | throw his [force bolt](force.md); he has thrown it |
| 16 | go [through bars](bars.md); he has gone through |
| 14 | slow a glide: he glides; he has slowed one |

All CONFIRMED. Bits 0 to 4 and 16 are for the ways he
stands or walks, so they are off while a scene has him (CONFIRMED).

Two levels at the start depend on this. In `under3` Raziel steps on the platform of
the warp gate; its scene opens the invisible wall in front of the way out. In
`train2` a scene makes a soul; once he has eaten it and his health is full, the
invisible wall goes.

## What scripts ask about any object

All CONFIRMED. Those that no level reads are marked with *; they work, for levels to come.

| Question | Answer |
|---|---|
| `object.0A`*, `34`*, `0B`* | it is hidden, hidden, or not |
| `object.35`* | it is in nobody's way |
| `object.5B`*, `5C`* | its group of the level's lights, in each realm |
| `object.67`* | the floor colours it |
| `object.1D.1E` | the number of the clip it plays, among all of its file. `boss2` waits for 31 of the `morlock`, `pillars6` for 28 of its two ronin |
| `object.1D.0F`*, `28`* | the frame of that clip |
| `object.1D.0D`*, `29`*, `0E`* | always 0, 0 and 1 |
| `group.3C`* | he struck that part of the level |
| `game.01`* | the time, in 1/30 s |
| `game.02`* | the hour: 1 dawn, 2 day, 3 dusk, 4 night. To set it puts the clock at 6, 7, 18 or 19 |
| `game.5A(a, b)`* | a number by chance, from `a` to under `b` |
| `game.78`* | no voice speaks |

## What scripts order, beyond scenes

| Order | What it does | Class |
|---|---|---|
| `player.6C = degrees` | he stands on floors up to that steep, and slides on others. It lasts until another order, in other units too. 22 levels, from 15 (`out4`) to 90 (`oracle12`) | CONFIRMED |
| `player.6D` | back to the usual 45 degrees | CONFIRMED |
| `player.6E` | he dies at once: `cliff1`, when he is below its last marker ([health](player-health.md)) | CONFIRMED |
| `player.20 = 1` | his hands work at what is before him: clip 23 once, and his head goes on with clip 0. `cathy33`, `cathy46`, `out15`, `tomb1` | CONFIRMED |
| `player.20 = 3` | he stands | CONFIRMED |
| `player.20 = 2`, `4` | he lets go of what he holds; his health is over. No level does | CONFIRMED |
| `player.14`, `player.15` | he goes to the spectral realm (`pillars1`), or to the material one if all his health is there, away from any portal | CONFIRMED |
| `player.A5 = 1`, `0` | his buttons do nothing, and advice goes away, without a scene that holds him. `tower11`, as its water rises | CONFIRMED |
| `monster.53 = place`, `monster.54` | it looks there, whatever it does, and no more ([heads](monster-perception.md)). `chrono1`, `nighta4`, `nightb3` | CONFIRMED |
| `game.93` | any advice goes away. No level does | CONFIRMED |
| `block.36 = n` | the block goes a square by path 6, over an edge too: 0 to +y, 1 to +x, 2 to -y, 3 to -x. `tomb1` | CONFIRMED |
| `monster.33 = n` | tells `skinbos` what a gate or the masher does ([Melchiah](melchiah.md)), and `kain` to draw his sword (2), to go (0) and how his last fight goes on (1, 5, 6, 7) ([Kain](kain.md)). 0 kills `walboss` and his legs ([Zephon](zephon.md)). To `roninbss`: 0 burns him, 4 frees him, 5 lets his ghost hunt ([Dumah](dumah.md)) | CONFIRMED |
| `monster.A3 = object`, `monster.A4` | `kain` fires at Raziel or at an object without harm, and stops ([Kain](kain.md)) | CONFIRMED |
| `monster.40 = 1`, `0` | doubles the health it has, or halves it again. The `morlock` of `boss2` | CONFIRMED |
| `game.58 = percent`, `game.59 = percent` | how much snow and rain falls ([weather](weather.md)) | CONFIRMED |
| `unit.70`, `unit.71` | how far and how near the fog of a unit is ([weather](weather.md)) | CONFIRMED |

Read and with nothing to do here:

- `object.55 = 0` keeps a physical object from falling, and any other number lets it fall
  again (INFERRED: its state bit skips the search for a floor). `skinnr1` uses it on
  its blocks while the floor under them is hidden. Ours only fall after a push.
- `game.9E` is 1 while the ring of the glyphs is open (CONFIRMED). The scripts stand
  still then.
- `game.86` tells a bit that nothing sets in the code that was read; it is 0.

- `game.96 = n` plays a film by its number and holds the script until it is over: the six films of
  `chrono3` to `chrono13`. Not done here yet.

## Census

`tools/py/event_attributes.py` counts what all the scripts read and do: 4110
records. With a unit it prints that unit's scripts as text.

In 326 levels walked at random for 20 seconds (`roam_levels.py`), the scripts of
185 acted.

## Limits
- A trigger face of a unit that he is not in does not notice him.
- `nighta4` names objects of `nightb3`, and `skinnr5` some of `skinnr1`, which are not
  loaded from there: those actions wait. Whether the original has them loaded then is
  not known.
- `object.5E` is for the light of a physical object. `alukabss` is told it, and monsters do not know it.
- Not done, as no level has them: `game.74`, `77`, `7C`, `85`, `8A`, `8C`, `8D`, the clock `game.3D`,
  `object.84`, and the textures of an object (`21`), to start, stop or put at a frame.
