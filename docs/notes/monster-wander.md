# What a monster does while it knows of nobody

States 2 (it rests) and 5 (it walks about). Read in the original, except where noted.
Code: `src/engine/monster_wander.rs`. Data: commands 1, 4 and 10 of `monster-params.md`, and the
rest clips of `monster-animation.md` §3b. `tools/py/monster_routes.py` lists who walks and where.

## 1. Resting (state 2)

- Each time its clip ends or laps it draws another one by weight, `random % 100` over the list of its
  behaviour. The variant's map at `+0x10` (one `i8` per behaviour, `-1` for none) names the list; without
  it the first is used. If it draws the clip that it plays, that goes on without starting again.
- With **behaviour 2 or 3** the end of a clip sends it to state 5 instead. No others wander from here.
- In a unit that is not one of its own (command 14) it goes to state 1.

58 monsters are placed with behaviour 2 and 21 with 3.

## 2. Where to (state 5)

It has 1000 ms to find a place, resting, and goes back to state 2 without one.

| Behaviour | Place |
|---|---|
| 3 | the next **mark** of its route (command 10: numbers of marks, over and over) |
| others | a random one, at any angle, up to command 4 from where it was placed, or up to 800 from the nearest of its kind, with a floor under it |
| 9, 10 | the same, but not within the close range of its enemy; if its home is, around itself |

The marks are those of the level (`level-format.md` §3, `0xE0`). When a level loads, the original
**puts them on the floor**, from 128 over each to 1024 under it, except those with `0x1000` or `0x4000`.
That matters: in `city9` they are 800 over the floor, and a monster would never be within 100 of them.

## 3. On its way

- It asks the planner for a path (`path-planner.md`). While that looks, it turns to the place; if there is
  none, state 2.
- It walks with action 2 and turns at the variant's rate for walking, twice that when
  `speed * 4096 / rate` is over three times the distance.
- It looks 8 steps ahead, at least 100 units: where it may not go (§4), it goes back to state 2.
- **Within 100** it is there. Behaviour 4 goes to state 20 (`monster-ambush.md`). Of the others, one in four goes to
  another place at once, and the rest go to state 2.
- If it notices Raziel it takes its triggered behaviour and goes to state 24 or 25, as from state 2.

## 4. Where it may go

Code: `src/engine/monster_ground.rs`. The same rule holds while it hunts, and in any state at an edge.

A line down from 25 over the place looks for a floor, first in its own unit and then in the loaded ones
around. A place is no good:

- without a floor within the depth. That is `+0x16` of its variant (1200; 1500 for `sluagh`, 1800 for
  `skinner` variants 1 and 2), and 320 on its way in state 5;
- where the floor does something to it: fire, water or sun by the flags of the terrain group and of the unit
  (`vampire-deaths.md` §5), if its byte for that is not 0. At night there is no sun. For the ones that
  water hurts, the line ends at the surface.

| When | What it does |
|---|---|
| it looks for a random place (state 5) | tries another one in the next frame |
| its enemy is there (state 1) | forgets its path and stands until the enemy is somewhere else |
| it is ahead on its way (states 1 and 5) | stops, but turns to its goal first if it has not begun to walk. State 5 goes to 2. State 1 goes to 13 with the enemy within its reach, or else to 2 |
| the floor ends under it (any state) | **goes over the edge** if the floor below is good, or else stays where it was |

It goes over an edge in state 4, a fall. From states 1, 5, 13 and 19 it leaves at 40 ahead and 40 up per
frame, from the others it just drops. Then it lands in state 15, hurt by the speed (`monster-combat.md`).

Sweep of 140 units, 500 ticks each with Raziel near a monster: those of `conectg2` and `oracle22`
that stand on something come down from it. In `tompil5` one that walks about goes through a doorway.

## 5. Limits

- Pushed by another body, or led by a scene, it does not go over an edge.
- It never steps onto ground that hurts it, unless a blow or a scene takes it there. The original only looks
  ahead.
- Waiting for an enemy that it cannot reach, it stands at once. In the original the clip it plays goes on.
- Objects are not floors for it here, so an enemy on a block over a deep hole counts as out of reach.
- While it falls, the original moves one that hangs still for two seconds a little at random.
- No shipped level was seen where it waits for an enemy in the sun or in water; tests cover it.
- Each monster has its own random sequence. The original shares one.
