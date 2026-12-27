# The level editor

The goal is Soul Reaver 1 as it was first planned: the cut levels back in the
game, with their design faults repaired. `docs/level-format.md` is the
reference for the files. This document is the plan and the state of the tools.

## Using it

```text
cargo run --release -- --level-edit --bigfile <BIGFILE.DAT>
```

This opens a window on the **Plus** experience: the released game and the cut
levels, to be changed and made longer. The game files are only read; what you
change is saved as text in `experiences/plus/<level>.level`.

| Option | Meaning |
|---|---|
| `--experience <NAME>` | another folder under `experiences/`, such as `original`, or a path (default `plus`) |
| `--unit <NAME>` | open this level at once |
| `--textures <TEXTURES.BIG>` | when it is not beside `BIGFILE.DAT` |

The level is in the middle. The left panel lists every level: new, released, cut
and 1998 demo. The right panel has the chosen object, the changes and all the
objects. The window's text is in Spanish.

| Control | Action |
|---|---|
| Click | choose an object |
| Double click on a level beside | open it |
| Drag an object | move it along the ground; with `Shift`, up and down |
| Drag the background | look around |
| `W` `A` `S` `D`, `Q` `E`, wheel | fly; `Shift` is faster |
| `F` | go to the chosen object |
| `R`, `Shift`+`R` | turn it by 45 degrees |
| `Ctrl`+`D`, `Del` | duplicate it, remove it |
| `Ctrl`+`Z`, `Ctrl`+`Y`, `Ctrl`+`S` | undo, redo, save |
| `F5` | save and play the level in the game |

**Connected levels:** the levels that the doors join to the open one are drawn
around it, where they lie in the game. Point at one to see its name and its door;
a double click opens it and the camera stays where it is. `Conectados`, in the
bar, switches them off and sets how many doors away they reach (2 at first, up to
5). Only the open level can be changed.

**Adding objects:** the `Añadir` tab lists every object of the released game, the
cut levels and the demo. Choose one and click on the ground; with `Shift` you
place several, `Esc` stops.

**Textures:** in the `Texturas` tab, click on a wall or the floor and choose what
it shows instead, only there (`Solo aquí`) or in the whole level
(`En todo el nivel`). Every texture of the released game, the cut levels and the
demo is there; write the name of a level, such as `lair`, to see only its own.

**Walls, corridors and rooms:** the `Geometría` tab copies parts of any level into
another.

1. Open the level that has the part and click on it. `Shift`+click adds more,
   `Ampliar` takes what is beside it, `Superficie` the whole wall or floor,
   `Todo lo unido` the whole room.
2. `Ctrl`+`C`.
3. Open your level. To join the part to a wall, choose that wall and press
   `Borrar` (`Del`): it opens a gap to walk through.
4. `Ctrl`+`V`, then click where it goes. `R` turns it by 90 degrees, and its
   nearest corner joins the room's.

A part that was added can be dragged, turned, duplicated and removed like an
object.

**Doors to other levels:** the `Puertas` tab lists the doors of the level and
makes new ones. A door has two sides, one in each level.

1. Click on the wall where the door goes. If the corridor ends open, click on its
   last piece of floor while looking out.
2. Write the level it leads to and press `Crear puerta`. The gap opens by itself.
3. Press `Poner el otro lado`. That level opens, looking the way the door needs.
4. Click on the wall, press `Poner aquí` and save.

A door marked `falta el otro lado` stays shut in the game until it has both.

**A new level:** right-click a level in the list and give it a name. It starts as
a copy; the original stays as it is. The levels of the demo can be opened to copy
from them, but not changed.

What it cannot do yet is in §8.

## 1. Two experiences

| Experience | Content |
|---|---|
| **Original** | the released game plus the cut levels, repaired |
| **Plus** | the Original one plus longer and new levels |

Both run on the same engine. The plain game stays as released: nothing here
changes it unless an experience is chosen.

## 2. Rules

- **The game's files are never changed or copied.** An experience stores only
  what this project wrote: the changes to a level, not the level. The player's
  own installation provides the rest.
- **Every material is available.** A texture page is one global number over the
  released game, the cut levels and the 1998 demo (`notes/loose-levels.md` §2).
  Models are found by name in all three. So a repaired cut level can use a
  released level's materials and the other way round.

## 3. The checker

```text
cargo run -- --level-check --bigfile <BIGFILE.DAT> [--set <cut|demo|archive>] [--experience <NAME>]
```

It lists the faults of every unit in a set, `cut` by default, then the groups
of units that links join. With an experience it checks its changed units too, as
they are after the changes.

| Line | Meaning |
|---|---|
| `unreadable` | the unit does not decode |
| `dead-link` | the link's target exists nowhere |
| `link-out` | the target is a released unit: a place where the cut level joined the game |
| `one-way` | the target has no link back |
| `isolated` | no link in or out |
| `no-start` | no `raziel` record, so the player has no place to appear |
| `start-without-floor` | nothing under that record |
| `missing-model` | an object without a model file |
| `bad-page` | a texture page beyond the last archive |

A fault is not always a mistake. 45 released units have no start either: the
player walks into them. `campath`, `marker`, `splob` and `eye` have no model in
the released game and are not listed.

## 4. What the cut levels need (CONFIRMED by the checker)

66 of the 89 units have no fault. All decode, and no model or page is missing.

| Group | Units | What is wrong |
|---|---|---|
| Turel's fortress and the Smokestack | `lair1..33`, `mrlock3..13` (39) | No link to the released game. `lair32` and `lair33` have no start; `lair31`'s start has no floor; `mrlock3` links to `lair9`, which does not link back |
| the Undercity | `undrct*` (20) | `undrct25` links to the released `city9`, which has no link back. `undrct11`, `24`, `25` and `26` have no start |
| Kain's Retreat | `retreat*`, `treat*`, `lair35` (15) | No link to the released game. `lair35` has no start, links to `lair34`, which does not exist, and twice to `retreat6` without a link back. The real way down is in `lair33` (§7) |
| the way to the Smokestack | `mrlock1`, `2`, `14` (3) and `mrlock7` | Nothing. They link to `hubb3`, `oracle2`, `city20` and `mrlock8`, and those link back |
| the forges | `aluka13`, `cathy44`, `forge6`, `huba12`, `city4` | No links at all |
| the cutscene sets | `movie1..6` | No links. They are not places to visit |

The four units of the fourth group also exist in the released game with the same
links, so the cut versions should be able to take their place (INFERRED).

**Where the first three groups joined the game** is known only for the
Undercity (`city9`). For the others it is UNKNOWN. The released `mrlock8` has a
single link, back to `mrlock7`, so the Smokestack may have gone on from there
(INFERRED).

## 5. Changing a level

An experience is a folder under `experiences/`. Play one with
`--play --experience original`; a path to any other folder works too.

`experience.txt`:

| Line | Meaning |
|---|---|
| `title <text>` | its name |
| `levels cut` | a cut level takes the place of a released one with the same name |
| `keep <unit>` | except this one, which stays as released |
| `from <folder>` | continue the experience in the folder beside it: its settings and changes come first, then these |

`<unit>.level` holds the changes to one unit, one per line. `#` starts a
comment.

| Line | Change |
|---|---|
| `base <unit>` | start from another level; `lost:` and `e3:` pick its set |
| `add <name> <x> <y> <z> <facing>` | place one more object |
| `move <object> <x> <y> <z>` | move an object; they count from 0, in the order `--level-objects` prints |
| `turn <object> <facing>` | 4096 units per turn |
| `remove <object>` | take an object away; the ones after it count one less in the lines that follow |
| `link <unit> <number> <own> <id>` | one more link: the partner's connection number, this end's, and the partner's unit id (`level-format.md` §7) |
| `door <unit> <number> <own> <id> <x> <y> <z> <facing> <width> <height>` | a way through to another level, with its link. The first four words are those of `link`. The point is the middle of the threshold, and the door faces out of this level |
| `exit <faces> <unit> <number> <own> <id>` | two trigger faces that the level already has lead to another level. What had the same own number is changed, so it mends a doorway with a wrong name too |
| `texture <from> <to>` | every face that shows one texture shows another, from any of the sets |
| `paint <face> <texture>` | one face shows another texture; faces count from 0, as they are stored |
| `piece <unit> <faces> <x> <y> <z> <facing>` | copy faces of a level, a wall or a whole corridor, with their textures and colours. The middle of their underside goes to the point. `lost:` and `e3:` pick the set |
| `erase <faces>` | these faces are neither drawn nor solid any more. They keep their numbers |
| `page <from> <to>` | every face on one texture page uses another page. It fits only pages with the same layout |

A **texture** is a rectangle of a page, written `page:u,v,u,v` with the low
corner first, such as `1026:64,0,126,62`. A page is 256 by 256 texels and holds
several: in the released game 93% of the faces show one of 64 by 64
(`level-format.md` §4.3). A face keeps its way round when its texture changes.

**Faces** are written `3,8-12`. A piece comes from the level as it shipped. Its
faces get the numbers after those that are there, so later lines can paint or
erase them. When both levels change in the spectral realm the piece does too; in
a level with one realm it keeps its material shape.

**Doors** come in pairs, one line in each level. Each names the other's own
number, both have the same size, and they face opposite ways, because the two
levels are not turned when the player goes through. A door without its other half
stays shut. It does not open the wall: `erase` does.

The changes are applied in memory. The result is a whole unit in the original
format: when an array grows it moves to the end of the data, and the relocation
directory follows it. A change that does not fit is an error, never skipped.

**Limits for now:** an added object has no parameters, type or archetype, so it
suits the player's start and scenery, not a monster that needs settings. Pieces are not in the original
game's BSP tree, which this engine does not use: an edited unit is for this
engine only.

## 6. The window

```text
cargo run --release -- --level-edit --bigfile <BIGFILE.DAT> [--experience <NAME>] [--unit <NAME>]
```

The controls are in the README. How it behaves:

- It shows each level **as the experience has it**: a cut level in the place of
  the released one, with the changes of the experiences it continues. Only the
  changes of the chosen experience can be edited, and only its folder is
  written.
- Moving the same object again rewrites its line, so a file stays short. A whole
  drag is one undo step. Comments in a file are kept.
- `Añadir` offers the names that the levels of the three sets place and the
  loose models. The model follows the pointer until it is placed. An added
  object has no parameters (§5), a duplicate neither: a monster then acts with
  the defaults of its kind.
- `Texturas` offers the textures that the faces of all levels show, without the
  parts of others and the specks. A click on the level takes both triangles of a
  rectangle. `Solo aquí` writes `paint` lines, `En todo el nivel` a `texture`
  line. Two textures made equal cannot be told apart later, except with undo.
- `Geometría` writes `piece` and `erase` lines. What is copied is the part as the
  level shipped, without this experience's changes to it. A piece that was added
  is chosen and moved whole. `Encajar con las esquinas` joins the two nearest
  corners that are less than 250 units apart. Taking a piece away renumbers the
  later lines about faces.
- `Puertas` writes a `door` line in each of the two levels, and an `erase` line
  for the gap. The second side takes its size and its way from the first, so only
  its place is chosen; a wall that looks another way does not serve, because the
  levels are not turned. On a floor the door stands on the edge that is farthest
  the way the camera looks. The list tells which doors are open and which lack
  their other side.
- The levels around the open one are read one at a time, the nearest first, as
  they were last saved. They are placed by the same walk over the doorways as in
  the game (`engine::region::around`), but each has only its nearest place. In a
  level of the demo they come from the demo. A door whose other side is missing
  shows nothing behind it.
- A level opens at its player's start, or over its largest floor without one.
- A level of the demo opens as a sample: it can be copied from, not changed.
- A moved object keeps its height over the floor. `Seguir el suelo` turns that
  off.
- A level made from another one has a `base` line. It copies the level as it
  shipped and does not follow later changes to the other.
- An object without a model (`marker`, `campath`...) is a plain box.
- `Probar` saves, then starts the game in a second window. It needs a `raziel`
  object in the level.

The code is in `src/editor/`: `document` (changes, undo, files), `view` (what is
drawn and hit), `library` (the list), `nearby` (the levels around), `materials`,
`geometry` and `doors` (three of the tabs), `viewport` and `panels` (the interface)
and `window` (the system). The panels use `egui`, over the same renderer as the
game.

## 7. The Original experience so far

| Unit | Change |
|---|---|
| `undrct11`, `undrct24`, `undrct25`, `undrct26` | a start, in the middle of a large floor found with `tools/py/floor_points.py` |
| `lair32`, `lair33` | a start in the air: they are a shaft without a floor, and one falls to `lair2` |
| `lair31` | its start was 200 units under the floor; moved to the nearest floor |
| `city9` | the door to the Undercity that `undrct25` still has the other end of |
| `lair9` | the door to the Smokestack, which `mrlock3` still has the other end of |
| `retreat6`, `lair33` | the two ways between Kain's Retreat and the Smokestack's shaft |
| `city4` | kept as released: the cut one is a lone forge without links |

**Where the doors are** (`tools/py/room_gaps.py` finds what a lost link left):

- `lair9` still has the hole, at the same coordinates as the doorway of
  `mrlock3` and with its size (CONFIRMED).
- `retreat6` still has both holes and their trigger faces, without a link.
  `lair33` has two doorways at the same coordinates, with the unit id of
  `retreat6`, but named `lair33,52` (CONFIRMED). So the way down from Kain's
  Retreat goes into the Smokestack.
- `lair35` has those two doorways with the right names at other coordinates, and
  lies over `lair34`, which was never shipped. It is taken for an older version
  of `lair33` (INFERRED) and is not used. It has no floor, so it has no start.
- `city9` has no hole left. The door is this project's choice: a wall behind a
  trigger that lost its link, which faces the way `undrct25` needs and has a gap
  of its size (INFERRED).

The starts are this project's choice: the original ones are UNKNOWN. The
Undercity is joined to the released game, and Turel's fortress, the Smokestack
and Kain's Retreat are one region of 54 units. Still open: where that region
joins the released game, and the forges.

## 8. Next steps

1. Joining Turel's fortress with Kain's Retreat, and the forges, to the released
   game.
2. Settings for added monsters.
3. The checker in the window, and exits that lost their link in `Puertas`.
4. The Plus experience.
