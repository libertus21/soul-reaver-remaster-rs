# The paths of the monsters

How a monster that runs after Raziel gets around what is between them. Read in the binary
(CONFIRMED) unless it says otherwise. Names are ours. In the code: `src/engine/planner.rs`
and `src/engine/frame/ways.rs`.

There are two parts. A **net** of places around Raziel grows and forgets a little every
1/30 s, for all the monsters together. A **path** of one monster is looked for in it.

## 1. The net

At most 32 places, each on a surface: floor, wall, ceiling, or water. It is in the water when it is under the water of
any loaded unit and in the sphere at the root of the tree of that unit's first terrain group (`terrain-groups.md`),
which also takes in some of the rooms around. A place is one of:

- where Raziel is;
- the start and the end of a monster's path;
- a **mark** of the level (`level-format.md`, header `0xE0`), 549 in 89 levels;
- a place found by chance.

Each step does one thing, in turn:

1. **Begin**: Raziel's place (ground looked for from 256 above him to 1024 below) and the marks.
2. **Gather**: if he is more than 500 from his place, it moves to him, the marks are taken
   again, and chance, start and end places more than 12000 away are dropped. Else, or
   besides, one place is added by chance: within 12000 of him, more than 1000 from every other,
   on ground no steeper than 60°, with five tries. Chance places are added up to 16 places in
   all, and over that the first one is dropped.
3. **Try a line** between two places. The start and the end of the same path go first; then the
   place with the fewest joins and the nearest one that was not tried with it. Places 6000 or
   more apart are not joined.
4. **Try it back**, and gather again. The two ways are joined separately.

Marks are taken within 8000 across and 4000 up of Raziel, and dropped past 10000 and 5000.
Those with `0x1000` belong to the rules of one monster and are skipped.

## 2. A line

A line from floor to floor is tried twice, 256 above the ground and 256 below. The one below
runs under a flat floor and meets what drops away; the one above meets walls and high steps.
Other lines are tried once, where they are.

Between a floor and water the line is an **arc**, and only the vampires that swim use it (`monster-swim.md` §5). Its
highest place is between the two ends, and both ends must see it. Its height is that of the one end over the
other plus 640, taken as a height in Raziel's unit.

A face stops a line only from its front. What stops it:

- the terrain of all the loaded units, with the exceptions of `terrain-groups.md` and
  water and the surfaces that let bodies through;
- the objects that stop bodies.

Terrain groups with both `0x100` and `0x4000`, which no body collides with, do stop it. So a level
can close a way to the monsters without an invisible wall. Groups only for monsters (`0x2000`)
do not.

## 3. A path

Ten monsters have one at a time, of up to 8 places. An 11th is told that there is no way, and asks
again in each frame.

| Step | What happens |
|---|---|
| start | the monster's place and the target's enter the net |
| look | each 1/30 s, the shortest way through the net. After 100 without one, it fails |
| follow | it goes to the next place, while the 1280 ahead are free |
| straight | nothing between it and the target: it goes to it |
| fail | the caller decides |

- A place is passed within 50 of it, or within 400 when the monster goes away from it.
- A place that would need a turn of more than 45° right away is left out.
- The path stays good while the target is within 1024 of where it was, or of the monster.
- A path that ends or starts again takes every start and end out of the net, also those of other
  monsters. Several that look at once delay each other.

Each kind of monster names the surfaces it may use. Those that walk use floors.

## 4. Who asks

- **The chase** (`monster-combat.md` §5). It stands until there is a way, turning toward the
  target. Once it runs, it keeps running at him while the next way is looked for. When it fails and
  he is within reach it fights, else it starts again.
- **Dumah** (`dumah.md`). The same, with his own turn rates.
- **Wandering** (`monster-wander.md`). While it looks, the monster turns to its place; without a way it
  rests again.
- **The vampires that swim** (`monster-swim.md`). Their lines may cross water, and leap between it and a floor.
- **Melchiah** (`melchiah.md`). While he exists a line may pass bars: when the first thing in its way is bars it is free,
  whatever comes after them. In the net this holds only between a mark and Raziel, the start or the end of a path; for
  the way ahead of a monster, always.
- **The vampires that climb** (`monster-cling.md`). Their paths may cross walls and ceilings, but not begin there.

## 5. What this means in play

A monster no longer slides along a wall until it finds its end. With an open way it comes at
once. With a wall between, it can stand for seconds until the net has a way, and with few places
around it may not find one at all: chance decides. That is the original's rule, not a fault here.

`tools/py/level_marks.py` counts the marks, and `tools/py/line_between.py` lists the faces that
a line between two places meets.

## 6. In the engine

- There is one net for all the units. It is that of Raziel's unit, and each unit around it gets it for
  its own tick, in its own coordinates (`FrameState::borrows_net`). It goes with him through a doorway.
- `Region::share_paths` counts the paths of all the units. Where ten are taken, `MonsterBrain::lead` says
  that there is no way.
- The objects and closed doors of every unit around stop a line (`Near::solids`).
- What lies behind a warp gate is not around, so it has a net of its own.
- Checked headless: 400 ticks in each of the 326 units take the same time as with a net for each unit, and
  in seven of them a monster walks about elsewhere, because chance goes on differently.
