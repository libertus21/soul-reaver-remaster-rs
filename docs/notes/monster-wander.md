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
- It looks 8 steps ahead, at least 100 units: without a floor there, or with one more than 320 lower, it
  goes back to state 2.
- **Within 100** it is there. Behaviour 4 goes to state 20. Of the others, one in four goes to
  another place at once, and the rest go to state 2.
- If it notices Raziel it takes its triggered behaviour and goes to state 24 or 25, as from state 2.

## 4. Limits

- A floor of the unit next door does not count when it looks ahead, so it does not cross a doorway.
- It does not avoid the kinds of ground that its monster may not step on.
- State 20 (waiting in ambush) is not modelled.
- Each monster has its own random sequence. The original shares one.
