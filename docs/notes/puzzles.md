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

## 3. The mosaic (`cathy48`)

Eight blocks with a picture go into eight niches around the room, each one turned as its
niche is.

- **First half.** The three corner blocks (`pshscg`) and one `pshscf` can move; 27 moves.
  With the four in place, four columns fall in the middle of the room and four more
  blocks stand there. The first time that he comes near them, the script puts him at the
  doorway in the south, once.
- **Second half.** The three `pshsce` and the other `pshscf`; 22 moves. The shrine behind
  the bars in the south opens, by its four corners, and in it is a health upgrade.
- **Played:** both halves, one run a move, without the four enemies of the room. Then he
  walked into the shrine by two of its corners and took the upgrade.

**What was wrong.** The columns that fall are taken away by the script once the blocks
show, but they still stopped the blocks, so none of the four could be moved. What a script
takes away no longer stops a block, nor can he take hold of it.

## 4. The two pipe rooms (`cathy59`, `cathy60`)

Blocks with a piece of pipe that close the gaps of the pipes in the walls.

- **`cathy59`**: four blocks in one pile. He pushes the pile to the east wall, under a
  ledge as high as one block. From the ledge he pushes what is above the lowest block
  off it, and so on, three times. Then each goes to its gap: 16 moves for the pile and
  25 for the gaps.
- **`cathy60`**: six blocks on the floor; 37 moves.
- **Played:** all the moves of both, one run a move, without the enemies. The scripts
  count both rooms as solved.

**What was wrong.** A block pushed from under a pile left the others in the air. Now
the pile goes along, also over an edge ([push-blocks](push-blocks.md) §6).

## 5. The way to the fans (`cathy13`, `cathy18`, `cathy8`)

Two weights in `cathy8` start the fans at the bottom of its shaft, and their wind carries
him up to `cathy15`.

| Step | Where | What he does | What it opens |
|---|---|---|---|
| 1 | `cathy13` | puts four blocks in their niches, each turned as its niche is; 26 moves | a step comes out under the switch in `cathy18` |
| 2 | `cathy18` | climbs the step and pushes the switch | the south hatch of `cathy8` |
| 3 | `cathy8`, north ledge | pushes the switch | the north hatch |
| 4 | `cathy8`, both ends | jumps onto the weight under each hatch | it goes down for good; with both, the fans blow |
| 5 | `cathy8`, shaft | glides in the wind | `cathy15` |

- One niche of `cathy13` (16003, 551) is 640 over the floor. The block gets there by a blow
  that rolls it at the wall: it tips up onto the ledge ([push-blocks](push-blocks.md) §4).
- The switch of `cathy8` is one to turn on and off: a second push closes the hatch.
- **Played:** the blocks one run a move, without the enemies; then the scene of `cathy13`,
  the climb and the switch of `cathy18`, the switch and the first weight of `cathy8` in one
  run, the second weight, and the flight, also from the bottom of the shaft. Each new run
  began from the saved game of the one before. The ways between these places were not walked.

**What was wrong.** A block could not be tipped up a wall, so `cathy13` had no solution and
the south hatch never opened.

## 6. The three airs (`cathy36`, `cathy33`, `cathy38`, `cathy42`, `cathy46`)

Three pipes blow into the shaft of `cathy36`. Each one that is connected and open makes
the wind there stronger. With one he rises some 1100, with two about 4500, and with the
three he comes out at the top, in `cathy47`.

| Air | Pipe that he turns | Valve that he opens |
|---|---|---|
| 1 | `cathy33`, at (490, -802) | `cathy38`, on the floor |
| 2 | `cathy33`, at (-3230, 448) | `cathy42`, 640 up a wall |
| 3 | `cathy46`, at (-1881, 19738) | `cathy46`, on its ledge |

- The pipe is turned with the action button at its mark. Pipe and valve go in any order.
- **`cathy42`**: the block in the south-east corner is the step to the valve. Moving it the
  first time brings down the ceiling behind it. Then 6 rolls take it to (-4156, -318).
- **`cathy38`**: three hatches on the top floor. With the three shut, the steam kills the
  two monsters of the walls that are still alive, and a source of glyph energy appears.
- **`cathy36`**: two switches in the floor, each opens a leaf of the door to `cathy37`.
- **Played:** all of it, each place from the saved game of the one before, and he was put beside
  each thing. The enemies were
  taken out of `cathy36`, `cathy42` and `cathy46`, not of `cathy38`. The ways between the
  rooms and the climb to the top floor of `cathy38` were not walked.

**What was wrong.** The order that kills the monsters did nothing
([struck-things](struck-things.md)). And after a saved game was loaded, the unit where
he begins forgot what other units had written for it, so an air could count twice
([saved-games](saved-games.md)).

## 7. The four floor switches (`cathy19`, `cathy22`, `cathy25`)

`cathy19` has four switches in the floor, each under a dome. A room solved breaks the dome
of its switch, and the scene of the room shows it.

| Room | Switch in `cathy19` | How it is solved |
|---|---|---|
| `cathy59` | (1516, 13026) | §4 |
| `cathy60` | (1506, 12574) | §4 |
| `cathy22` | (2629, 12311) | the hatches at x -3963 and -2654 shut, the one at -1350 open |
| `cathy25` | (2621, 13299) | the hatches at x -1639 and -2926 shut, the one at -4240 open |

- All the hatches begin open, with steam over them. One is shut or opened again with the
  action button. Any order will do, and a wrong one can be undone.
- With the four switches down the fan of `cathy19` starts, and its wind carries him up to
  `cathy33`. With three it does nothing. A switch under its dome cannot be used.
- **Played:** `cathy22` and `cathy25` whole, with a wrong try; then the four switches and the
  flight. That `cathy59` and `cathy60` were solved was written into the saved game, and he
  was put beside each thing, without the enemies.

**What was wrong.** The puzzles worked. But the advice "to operate" came and went at the
foot of the picture during the scene: `cathy19`, two doorways away, was told that he stood by
a hatch ([event-runtime](event-runtime.md)).

## 8. The bells (`cathy40`, `cathy49`, `cathy68`)

- **`cathy40`**: the bell brings out the two monsters that hide in the eggs near it. Nothing
  else depends on it.
- **`cathy68` and `cathy49`**: a blow on the bell of `cathy68` starts a count of 420 in
  `cathy49`, one each 1/30 s: 14 seconds. If he strikes the bell of `cathy49` before its end,
  a scene breaks the window of `cathy69`, at (-2687, -4234), and leaves it open. If not, he
  has to begin again.
- **The way**: from the platform of the bell he runs west, leaps through the window at
  (2750, 0), glides over the shaft in the middle and lands on the ledge at (-2200, 0). Then
  straight on to the bell. He has to strike as he runs. The nearest side of the first bell is
  the best to begin.
- **Played:** `cathy40` with the blow and without it. The run from bell to bell in one go, with
  the Soul Reaver; his last blow counted at each of the three moments that were tried, 866, 870
  and 874 ticks after the start. A run where the count ends does nothing.

**What was wrong.** The count took 21 seconds, for each wait lost a tick
([event-runtime](event-runtime.md)). That was so in all the levels.

## 9. The slab (`cathy69`, `cathy17`) and the door of `cathy7`

- **`cathy69`**: once its window is broken (§8) he reaches the crank at (176, -4063). It slides
  the slab in the way into `cathy17` for a while, and a scene shows it on a copy of the place.
  If he shifts to the spectral realm before the end, the slab stays open
  ([object-paths](object-paths.md)). After the scene he has some 2.3 seconds for it.
- **`cathy17`**: he comes in spectral from (-11200, 2700) of `cathy49`, eats a soul and comes back
  at the portal (-3104, -786). The slab shuts behind him. The valve at (3902, -1134) opens it for
  good and breaks.
- **`cathy7`**: he uses the mechanism at (5656, 0), with his hands or the Soul Reaver. The door
  opens and he walks through it into `cathy8`.
- **Played:** from the crank to the portal in one go; the shift too late, which finds the slab
  shut; the valve from the saved game of the one before, with him put beside it; `cathy7`
  with both.

**What was wrong.** For the scripts he was still in the material realm until the change was
over ([event-runtime](event-runtime.md)). That left 0.6 seconds for the shift.

## 10. The first of the Oracle's caves (`oracle5`, `oracle6`, `oracle3`, `oracle4`)

He needs to run around things ([constrict](constrict.md)) and to go through bars
([bars](bars.md)).

- **`oracle5`, the dial** at (-7361, 284): two laps close the way west to the pit and open
  the two side ways, or the other way round.
- **`oracle5`, the blocks.** Both start in the north. The north door of the pit is open while a
  block is on (-14396, 4154) or (-14396, -3516); the south one while a block is on
  (-11841, 4154) or (-11873, -3516). The great door wants a block on (-14396, 6080) and one
  on (-14396, -5441).
  1. The east block goes two squares west and two south, into the pit. The west one keeps
     the north door open.
  2. The west block goes to where the east one was, which opens the south door. The north
     one shuts.
  3. The one in the pit goes south, and a blow tips it up the step. Then to its place.
  4. The other goes to its place, and the way to `oracle9` opens.
- **`oracle5`, the platforms.** The side ways end at bars: he goes through in the spectral
  realm, eats a soul and comes back at a portal, one on each platform.
- **`oracle6`**: two laps turn a pillar a quarter. Against the clock adds one, with it takes one
  away. They want 1, 2, 1 and 3, in the order (-2239, 1586), (1603, 1586), (1603, -2232),
  (-2239, -2232), and him in the material realm. That opens the door of `oracle3`.
- **`oracle3`**: he walks to the door, and the scene of the Oracle's cave takes him into
  `oracle4`.
- **`oracle4`**: two laps around the fire (-262, 6719) turn the wall, and the way to `oracle11`
  is open; two more turn it back.
- **Played:** the four pillars of `oracle6` in one go, and its door from the saved game of that. The blocks of `oracle5` with 30 moves one after another, with
  him put beside the block before each.
  The dial and the bars as far as the pit, on both sides. The great door as far as `oracle9`, and
  shut before. `oracle4` before and after. Nothing was wrong.

## 11. More of the Oracle's caves (`oracle9`, `oracle8`, `oracle10`)

- **`oracle9`**: two laps against the clock around the pillar at (-20797, 6088) open the door
  at (-19040, 6080). Behind it is what fills his energy (`eaggotr`).
- **`oracle8`**: a block goes into each niche beside the door, at (-9282, 1592) and
  (-9282, -2246), and he is in the material realm.
  1. On the ledge he pulls each block one square, until it stands before its niche.
  2. There is a pit behind them and no place to push from. From the other side of the pit,
     which he glides over, the [force bolt](force.md) pushes each one in.
- **`oracle10`**: from the clock, each pull of a lever moves a hand and a beam by 30. The left
  one wants 3 pulls and the right one 2, or 7 and 6. The hole at (2874, 0) opens, down to
  `oracle13`.
- **Played:** `oracle8` whole in one go, from the ledge to the open door, and the way into
  `oracle7` from a saved game. `oracle9` both ways round. `oracle10` from the end of its first
  scene, with him put beside the first lever: both answers, a wrong one, and the hole before and
  after.

**What was wrong.** A wall that keeps the blocks in (`0x100`) stood before the niches of
`oracle8` and stopped them from both sides. The line of a block meets a face only from its front
([push-blocks](push-blocks.md)): they go in and do not come out.

## 12. The last of the Oracle's caves (`oracle13`, `oracle15`, `oracle17`)

- **`oracle13`**: the hole of `oracle10` drops him here, and the middle piece `bounce` is hidden
  until then. Every piece turns only with the clock, two laps each time. All three lights lit,
  and him in the material realm, open the way to `oracle14`.
  1. The lens at (2881, 2914) once and the one at (2881, 4665) once: the first light.
  2. The middle piece once, then the lens at (5550, -925) once: the second.
  3. The middle piece once more, then the lens at (661, -1083) once: the third.
- **`oracle15`**: three pillars, eight places each, all to 0. With the clock adds one. From the
  start of the level that is 5 times with it or 3 against for (-271, 335), 2 with it for
  (891, -1162) and 1 against for (865, 1963). The way to `oracle16` opens.
- **`oracle17`**: a block at (0, -962) holds the gears.
  1. The middle block goes one square aside, and the one that holds the gears is pushed south.
     The gears run, the pendulum swings and a column rises to 2220 at (-4480, 640).
  2. A blow from the north rolls that block onto the third one. Off the pile, 1280 high, a high
     jump reaches the way in from `oracle16` again, 2560 high.
  3. From there he glides to the column, and goes by the west ledge to the one at
     (-2300, 4800).
  4. He jumps on the pendulum as it comes, and from its middle through the doorway to `oracle20`.
- The wall at (6000, -3200) can be climbed, to the ledge with what fills his energy.
- **Played:** `oracle13` whole in one go, from a saved game with the clock of `oracle10` solved.
  `oracle15` whole in one go without its monsters, and shut before. `oracle17`: the moves of the
  blocks one after another; the climb from the floor to the way in, in three pieces; from there
  to `oracle20` in one go, without monsters. With the gears held the glide ends on the floor. The
  block back in its place stops the pendulum. Nothing was wrong.

### The last rooms before Kain (`oracle18`, `oracle21`, `oracle22`)

The census did not list these two puzzles.

- **`oracle18`**: four pieces go to the four marks in the middle of the floor, each turned upright
  again, and he is in the material realm. A scene opens the double door at y -4800 of `oracle21`.

  | Piece | From | To | Moves |
  |---|---|---|---|
  | `orblkd` | (960, 320), at 5760 | (-319, 320) | pushed -x twice, over the edge |
  | `orblkc` | (-961, 319), at 1920 | (-321, -320) | pushed -y, rolled -y, +x and +y |
  | `orblka` | (-319, 960) | (320, 320) | rolled +y, pushed -y, rolled +x and -y |
  | `orblkb` | (320, -960) | (318, -320) | pushed +y |

- **`oracle22`**: three dials, two laps each time. They go back to their first places whenever he
  comes in, so all three are for one visit.
  1. `ordiala` at (2, 4612) once against the clock, `ordialb` at (5017, -4350) once with it and
     `ordialc` at (-5006, -4348) twice with it. Then the platforms and the pendulums move.
  2. Up on each arm is a switch: (24, 9072), (8254, -7406) and (-8262, -7400). With the three on, a
     scene shows the door of `oracle21` that leads to `chrono2`, the last room before Kain.
- **Played:** `oracle18` with one run a move and without its monsters; from the saved game of the
  last one he walks into `oracle21`, and without it the door stops him. `oracle22` in one game from
  the dials to `chrono2`, without its four monsters.

**What was wrong.** The two high pieces of `oracle18` stayed in the air, at 1330. A wall for blocks
is there a box that looks inward, and its lid counted as a floor. Now only what looks up does
([push-blocks](push-blocks.md)). Without this the end of the game could not be reached.

## 13. Single rooms

- **`mrlock2`**: two laps against the clock around the dial at (-6560, -14640), or six with it,
  open the way to `mrlock14`.
- **`mrlock7`**: the switch at (3952, 2176) lifts the gate to `mrlock8`.
- **`huba10`**: the dial in the middle has four places, and starts at 2. The switch at
  (-2219, 240) lowers the bridge of the place where it is, and turning the dial lifts it again:
  0 to `huba14`, 1 to `huba16`, 2 to `huba20`, 3 to `huba11`. The end of a bridge lies 220 over
  the floor: he jumps onto it.
- **`nighta3`**: the lever at (473, -832), at the top, turns the bridge into place. Without it he
  falls short of the doorway to `nightb1`.
- **`nighta5`**: the crank at (-18888, -16183) lets the water out, 1900 deep. The way on to
  `nighta10` does not need it: he glides by the two platforms to the ledges in the east.
- **`nightb5`**: the dial has four places and starts at 0, with the way to `nightb4` open. 1 opens
  the dead end in the west, 2 `nightb11` and 3 `nightb10`. In each a gate shuts behind him until the
  two enemies there are dead.
- **`nightb8`**: he breaks the door at (-18202, 3721) with the Soul Reaver.
- **`out15`**: he pushes the three obelisks, from outside. The face opens its eyes, and in the
  middle he gets the glyph of force.
- **`city2`**: the switch at (-2245, 0), at the top, opens the gate at (-4293, 0).
- **Done earlier:** `aluka6` is the fight with [Rahab](rahab.md), and `cityout1` its
  [moat](water.md).
- **Played:** each from the thing that moves to the next room, with him put before it, and the
  way shut before, except `nightb8` (only that his hands do not break it) and the ways of the
  dial of `nightb5`, of which one was tried shut. `nighta5` in
  pieces, from the way in to the crank and from there to the way out. `mrlock2` with the clock for
  one turn only. `out15` whole in one go. In `nightb5` one
  enemy was marked as dead by hand. Nothing was wrong.

With these, every puzzle of the list of `puzzle_census.py` has a note; those that it left out are in
§12 and §14. What it also lists are
plain doors. Eight levels have one that opens when he uses it (`sugate` or `sugatea` in
`aluka38`, `aluka39`, `city7`, `city13`, `huba19`, `out3` and `out5`, `sudoor` in `train12`):
each was tried from both sides, opens, and holds him until then.

## 14. Rooms with blocks that the census left out

The census looks for some answers of the scripts only, so it missed these.

- **`conecta1`**: a block stands in the way into `boss2`. Pushed out it falls into the moat there.
- **`stone1`**: the block at (12144, 3892) goes one square on, by hand or with the
  [force bolt](force.md).
- **`skinnr7`**, the upper block: over the step at (6407, 3630) and on to (6407, 1070), from
  where it is a step for him.
- **`skinnr7`**, the lower one: down into the pit at y -6632, north to its end, and up again by
  blows, three steps of 640, to (5765, 1068). A lift of the level goes up.
- **`tomb1`**: the first push of the plug begins the scene of the tomb.
- **`tower10`, `tower11`**: the block of `tower10` goes over the edge, through the doorway into
  `tower11`, and there into the hollow at (-932, -4142). The water rises 1830, and he leaps out of
  it back into `tower10`.
- **`skinnr14`**: the two blocks stand one on the other. Pushed to (-1600, 1600) together, the
  upper one goes off the lower from the ledge at y 960. One goes to (-2240, 1600) and the other to
  (2240, 1600), each with its picture upright: turned by 0 or 180 degrees about the vertical and not
  lying. The upper one starts turned by 90, and only blows change that. The grate lifts 1280 as he
  comes near, and the way to `skinnr16` is open.
- **`huba5`**: for the `eaggotu` on the ledge at 8960. The block at (19120, 11840) goes to
  (15920, 11840), the one at (14640, 16320) onto it with a blow, and the third is pushed over them
  from its own ledge. The lowest carries the other two to (15920, 15680). From the plinth in the
  middle he jumps onto the pile, and from there to the ledge.
- **`aluka29`**: he runs around the plug at (0, 2560), at the top, and the pool runs dry. A block
  stands in each of the ways to `aluka30` and `aluka31`; he pulls it out from inside.
- **Only steps:** `chapel4`, `city20`, `cityout4`, `huba4`, `nighta1`, `nighta2`, `nightb1`, `out1`
  and `out4`. Each block moves from its first place. What they are for was not played. That of
  `pillar3` stands alone on a column, out of his reach, and was not tried with the force bolt.
- **Played:** the blocks one move after another, with him put beside them. `tomb1` in one go.

**What was wrong.** `tower11` did not count the block, because it came from `tower10`
([event-runtime](event-runtime.md)).

## 15. The ways between the rooms

Each stretch is one game, walked from doorway to doorway by the search of `--route`
([play mode](../play-mode.md)), with the monsters there. Ways that need a puzzle solved were
not walked.

| Zone | Stretches |
|---|---|
| Cathedral, its outer part | `cathy3`, `cathy4`, `cathy5`, `cathy6`, `cathy7`, `cathy8`, `cathy51`, `cathy52`, `cathy53` and back into `cathy5`: from behind the door of `cathy3`, which opens with the Soul Reaver |
| Cathedral | `cathy52` to `cathy8`, `cathy10` to `cathy8`, `cathy11` to `cathy13`, `cathy31` to `cathy30`, `cathy65`, `cathy27` and `cathy28`, `cathy40` to `cathy42`, `cathy45` and `cathy46` |
| Cathedral, one room each | `cathy1` to `cathy3`, `cathy17` to `cathy31`, `cathy37` to `cathy38`, `cathy39` to `cathy40`, `cathy47` to `cathy61`, `cathy65` to `cathy19`, `cathy69` to `cathy76`, `cathy74` to `cathy49`, `cathy67` to `cathy75`, `cathy75` to `cathy59`, `cathy76` to `cathy60`, `cathy21` to `cathy22`, `cathy24` to `cathy25`, `cathy54` to `cathy55` |
| Oracle's caves | `oracle23` to `oracle2` and `oracle3`, `oracle14` to `oracle24` and `oracle15`, `oracle22` to `oracle21` and `chrono2` |
| Oracle's caves, one room each | `oracle1` to `oracle23`, `oracle3` to `oracle5`, `oracle7` to `oracle6`, `oracle9` to `oracle8`, `oracle11` to `oracle10`, `oracle16` to `oracle17`, `oracle20` to `oracle19`, `oracle19` to `oracle18`, `oracle18` to `oracle21` |
| Tower | `tower12` to `tower7`, `tower8`, `tower9`, `tower10` and `tower11`; `tower5` to `tower6` |

**What was wrong.** Bars that belong to the next unit did not let him through, only those of his own.
So he could not come into `oracle18` from `oracle19` or `oracle20` ([bars](bars.md)).

### Ways that are not plain

[`floor_map.py`](../tools/reverse-engineering.md) shows the floors of both realms, which is how these were found.

| Way | How |
|---|---|
| `cathy3` to `cathy4` | a high jump up the step of 1280 at y -2700 |
| `cathy5` to `cathy6` | see below |
| `cathy37` to `cathy38`, `cathy39` to `cathy40` | through bars, in the spectral realm |
| `cathy69` to `cathy76` | through the door on the ledge of the crank |
| `cathy8` to `cathy51` | down to the floor of the shaft, at 5388, and west into the tunnel |
| `cathy52` to `cathy53` and `cathy5` | a short cut back, only downwards |
| `oracle9` to `oracle8` | spectral: through the bars at (-30400, 2559), up the slope to the ledge at (-24700, -300), and a glide to the ledge of the portal at (-20800, -3750); then a glide to the doorway |
| `oracle16` to `oracle17` | down the steps, past the slope and up out of the pit |

**`cathy5`**, from the floor to the doorway of `cathy6` at 1398:

1. Spectral. Onto a foot of the statue, at (-2830, -2400), and up its round top. In the material
   realm that is out of his reach.
2. South to (-2480, -3780), (-2500, -4500) at -2165 and (-2300, -6000) at -841.
3. A glide east to the block with the portal (1870, -4174). There he waits until his energy is
   full and comes back.
4. North to (2000, -1500) at -841, up the pillar in the middle, and a glide to the ramp in the east.

## Limits

- Not compared side by side with the original running.
- The run of the moves put Raziel beside the block before each one; the walks between
  the blocks were not played, nor the way up to the ledge of `cathy59`.
