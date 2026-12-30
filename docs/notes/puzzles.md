# The puzzles, one by one (2026-12-30)

How each puzzle is solved, and how far it was played here. "Played" means with the
input of a player, in the headless game. Where a room was not done in one go, it says
where a new run began.

`tools/py/puzzle_census.py` lists what the scripts of each level wait for, and
`tools/py/solve_blocks.py` tries the moves of the blocks.

## 1. Before this list

Solved earlier, each with its own note: the tutorial (`under1` to `train9`), the
`pillars` door, `stone11`, `fire4`, `fire5`, `soundg5`, `sunrm1`, `gasrm1`, `htorm1`,
the way back through `piston1` and `litein1`, and the bosses.

## 2. Melchiah's machine (`skinnr5`, `skinnr10`, `skinnr1`)

| Step | Where | What he does | What it opens | Played |
|---|---|---|---|---|
| 1 | `skinnr5`, west ledge | pushes the switch | the gear moves, the crank can turn | yes |
| 2 | `skinnr5`, east ledge | turns the crank | the gears start; `skinnr1` has power | yes, with step 1 in one run |
| 3 | `skinnr10` | works the lift | it goes down, and up again | yes |
| 4 | `skinnr1`, west balcony | pulls the lever | the floor goes down 1920 and four blocks show | yes |
| 5 | `skinnr1` | walks down | see below | yes, in two runs |
| 6 | `skinnr1`, outer ring | pushes each block to its mark | a plank falls for each; after the four the middle goes down to -5120 | yes, one run a move |
| 7 | `skinnr1`, inner floor | pushes each block to its socket | the core goes down to -7040 | yes, one run a move |
| 8 | `skinnr1` | jumps to the way out in the core | `skinnr11`, and Melchiah | yes |

**The way down (step 5).** The ring of the blocks is at -5120, under the floor that the
lever lowers. He leaves that floor by the north-west, follows the spiral passage down to
the pit at -8000, comes in by the west ramp at -6720 and climbs the ledges, 320 to 640
high, up to the ring.

**The blocks.** Each one has its own way: walls that only stop blocks keep it there
(flag `0x100`, [terrain-groups](terrain-groups.md)). The scripts open the walls between
the ring and the middle when the four planks have fallen.

| Block | Starts | Mark in the ring | Moves | Socket in the middle | Moves |
|---|---|---|---|---|---|
| 4327 | (1600, 4159) | (320, 4159) | 2 | (-960, 1599) | 6 |
| 4332 | (-3520, 3519) | (-3520, 319) | 5 | (-960, -961) | 6 |
| 4337 | (-960, -3519) | (320, -3519) | 2 | (1600, -959) | 6 |
| 4342 | (4159, -2881) | (4159, 319) | 5 | (1599, 1599) | 6 |

**What was wrong.** Block 4332 has a small spectral offset in its record (0, -46, -16).
A thing with one kept the place of its record when its unit came back from memory or
from a saved game, so the block that he had pushed was at its start again. The realm goes
on moving only what is where the realm alone puts it; anything else keeps its saved place
([realm-morph](realm-morph.md) §5).

## 3. Still to play

- Cathedral: `cathy48`, `cathy59`, `cathy60`, `cathy18`, `cathy8`, `cathy38`, `cathy36`,
  `cathy22`, `cathy25`, `cathy40`, `cathy49`, `cathy69`, `cathy7`.
- Oracle's caves: `oracle4`, `oracle5`, `oracle6`, `oracle8`, `oracle9`, `oracle10`,
  `oracle13`, `oracle15`, `oracle17`.
- Others: `mrlock2`, `mrlock7`, `huba10`, `nighta3`, `nighta5`, `nightb5`, `nightb8`,
  `aluka6`, `out15`, `city2`, `cityout1`.

## Limits

- Not compared side by side with the original running.
- The run of the moves put Raziel beside the block before each one; the walks between
  the blocks were not played.
