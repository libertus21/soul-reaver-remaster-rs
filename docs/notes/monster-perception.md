# monster-perception - how a monster notices Raziel (2026-12-12)

Read-only static pass on the shipped module plus the archive's monster
records. Role names, constants, runtime field offsets and file offsets only.
No addresses, no listings, no game bytes.

## 1. The senses block (CONFIRMED)

A variant record (`monster-params.md` §6) opens with five pointers. The second
leads to the senses. All values are `i16`; angles are **half** cones in 4096
units per turn.

| File | Field | Most monsters | Soul | `roninbss`, `alukabss`, `kain` |
|---|---|---:|---:|---:|
| `+0x00` | sight, horizontal half cone | 796 (70°) | 2048 | 683 (60°) |
| `+0x02` | sight range | 5000 (3200 `sluagh`, 4000 villagers) | 2400 | 6000 |
| `+0x04` | sight, vertical half cone | 398 (35°) | 1024 | 1024 |
| `+0x06` | hearing, horizontal half cone | 2048 (all round) | 2048 | 2048 |
| `+0x08` | hearing range | 4000 (2560 `wrshp`) | 1200 | 2560 |
| `+0x0A` | hearing, vertical half cone | 1024 (90°) | 1024 | 1024 |
| `+0x0C` | near range | 300..400 | 640 | 0 or 13000 |
| `+0x0E` | how far from the enemy a call is heard (`monster-combat.md` §8e) | 7680 | 7680 | 7680 |
| `+0x10` | ally range | 9600 (0 for villagers) | 9600 | 9600 |

Ranges are compared unsigned, so the `-1` of `skinbos` means no limit.

Other fields the perception reads:

| Where | Field | Values |
|---|---|---|
| third pointer, `+0x06` | how long state 24 lasts, ms | 500 or 1000 |
| third pointer, `+0x0C` | notice range: state 24 closer than this, else 25 | 1920 (0 for `kain`) |
| fourth pointer, 4 × `u32` | type masks: enemies, allies, prey, fourth UNKNOWN | see §3 |
| variant `+0x24` | memory, in seconds | 5 or 10 (1 for the soul) |

The soul has no third block and always takes state 25.

## 2. One refresh (CONFIRMED)

**Turns.** Only one monster refreshes its senses per frame. Each takes one turn
per round; a frame with nobody left then starts the next round, so `N` monsters
refresh every `N + 1` frames.

**The measure.** The target's offset is turned into the monster's own frame.
Models look along `-y`. The distance is the approximate horizontal one,
`(30·max + 12·min) >> 5`. Beyond 12000 nothing is sensed.

**The tests**, each setting one bit:

| Bit | Sense | Condition |
|---|---|---|
| `0x80` | near | closer than the near range, in any direction |
| `0x20` | sight | inside the range and the cone, and for Raziel a clear line from the monster's look-from bone (record `+0x19`) to his bone 1 |
| `0x40` | hearing | inside the range and the cone, and Raziel is not silent |

- **Close up the sight cone widens.** Neither half angle is ever smaller than
  `atan(500 / distance)`.
- **Cone limits are strict.** A half cone of 2048 excludes the exact opposite
  direction.

**Stealth.** Raziel's state word decides whether he is silent. These bits
silence him: `0x1` (standing still), `0x2` (sneaking), `0x40` (crouching),
`0x1000000` (walking crouched), and `0x100`, `0x10000`, `0x20000` and
`0x80000`, whose states are not all identified. Bit `0x200000` (attacking)
cancels the silence. Moving (`0x4`) is not silent.

**Memory.** A sense that fires creates or renews the record of the target, with
an expiry of the memory time. While the record exists, every refresh updates
the position even if no sense fires. At the monster's turn, a record without
sense bits whose time has passed is dropped.

## 3. Who is an enemy (CONFIRMED)

Every object answers with a type word; Raziel's is `1`. The record is an enemy
when the type meets the first mask:

| Monster | Enemy mask | Attacks Raziel on sight |
|---|---|---|
| vampires, `sluagh`, `vwraith`, `wrshp`, bosses, soul | includes `1` | yes |
| `hunter` | `0x2002` | no |
| villagers | `0x2` | no |

**A blow** makes Raziel an enemy of whoever takes it, whatever its mask says, until it
forgets him.

**What humans think of him** is a number of the saved game. It begins at 1. While it is
less than 1, hunters and villagers have `1` in their enemy mask.

| What happens | The number |
|---|---|
| a hunter or a villager falls dead, and Raziel is its enemy | from -40 up it becomes -40; less than that, 5 less |
| any other monster falls dead, and Raziel is its enemy | 2 more |
| a hunter or a villager goes: its body, or its unit is unloaded | 1 more |

- When it falls from over 0, all the humans that are loaded turn against him at once and
  notice him anew.
- When it rises over 0 again, those that are made from then on are his friends. Those
  that were his enemies stay so.
- `wrshp` is not one of them: it attacks him always, and its death counts as that of a vampire.

In the engine: `FrameState::goodwill` (that number less 1), `MonsterBrain::turns_on_him` and
`killed_by_him`. Units stay loaded here, so only bodies that go give the 1, and hostile humans of a visited
unit stay hostile. The message `0x100000D` about a death was not followed.

## 4. The reaction (CONFIRMED, partial)

**State 2.** In this order:
1. its own unit is not in its allowed zones → state 1;
2. no enemy → keep idling (behaviours 2 and 3 move on to state 5 when the idle
   clip ends);
3. fleeing → state 19: closer than the close range, and behaviour 9 or a
   low-health condition;
4. the enemy's zone is allowed and, with behaviour 7, it is within distance B →
   state 13; otherwise turn toward it.

**The notice message.** A new enemy record sends one message before the state
runs. States 2 and 5 answer it after the steps above, so it wins over them: the state becomes 24 (closer than
the notice range) or 25.

**Of Raziel**, and of no other monster, the message does more, whatever the state is: the current behaviour
becomes the **triggered behaviour** (command 2), if there is one. When one that runs away has lost its enemy,
its first behaviour comes back.

**States 24 and 25.** Both turn toward the enemy at the variant's turn rate.
State 24 lasts the alert time; state 25 lasts one clip. Both go to state 13, or
to 20 with behaviour 8.

**State 13** returns to 2 when there is no enemy. The rest of it, and the chase,
are in `monster-combat.md`.

## 5. The zone id is the unit id (CONFIRMED)

The "zones" of command 14 are unit ids. A unit's own id is the dword in header
slot `0x3E`, compared as `i16`:
- all 375 units have different ids;
- 68 units have monsters with a zone list, and 67 of those list their own id.

Reproduce with `python -I tools/py/unit_ids.py <BIGFILE.DAT> [unit ...]`.

**For a level editor.** Give every new unit an unused id, and list that id in
command 14 of the monsters that must not leave it. A monster whose list misses
its own unit drops out of state 2 at once.

## 6. The other plane (CONFIRMED time, INFERRED skip)

Each realm has its own clock, and the one the player is not in advances by
zero. The engine skips the monsters of that plane completely, which is the
same outcome for turning and timers.

## 7. In the engine

- `engine::perception`: the arctangent, the cone, one refresh and the turns.
- `MonsterBrain::refresh_senses` and `MonsterBrain::think`: the record, state 2
  and states 24 and 25.
- `FrameState::tick_monsters`, at the end of the per-object stage.
- `CollisionMesh::line_clear`: the line of sight against every room face.
- `--input-script` runs print `monsters count=N states=... aware=N`.

**Differences from the original:**
- The look-from bone uses the model's rest pose, and the monster's frame uses
  only its facing. The original reads the animated bones.
- The line of sight tests room faces only, not doors or objects.
- The silent states known to the engine are standing still, sneaking, crouching
  and walking crouched.
- States other than 1, 2, 6, 13, 24 and 25 do nothing yet (`monster-combat.md`).
- Monster state is still not part of the determinism hash.

**Measured** (10 s standing at the start):

| Unit | Result |
|---|---|
| `fill1` | a `morlock` 1831 units away notices Raziel through state 24 and reaches 13; a soul takes 25 |
| `cathy57` | two `hunter` hear Raziel and stay in state 2: he is not their enemy |
| `city2` | a villager sees Raziel and stays in state 2 |
| `aluka3` | a soul takes 25; an `aluka` in state 26 senses him, hidden in an egg (`monster-lurk.md`) |

## 9. Monsters as enemies of one another (CONFIRMED)

A monster keeps a record of each one it senses, five at most, Raziel's among them. Its type word
is its model flags. It takes notice of vampires (`2`), humans (`8`), Raziel (`1`) and of what is in
its own masks.

- **An enemy** is one whose type meets the first mask when the record is made, unless it is dead
  or hidden then.
- **Who has other monsters for enemies**: `hunter` (`0x2002`), the villagers (`0x2`), `skinner`
  (`0xC001`: hunters and villagers), `ronin` and `soul` (`0x801`: the `sluagh`, which is in the other plane).
- **Food**: what meets the third mask is an enemy too. Only `sluagh` and `vwraith` have one, and it is
  souls (`monster-combat.md` §8h).
- **Its current enemy** is Raziel when he is one, and otherwise the nearest. A ghost without health takes
  the nearest, whoever it is.
- **The senses** are those of §2. Only the line to Raziel is stopped by walls. One that only
  stands makes no noise. An ally nearer than the ally range is always sensed.
- **Who strikes it** becomes an enemy, whatever the mask says. For a weapon, or something thrown,
  it takes Raziel.
- **A call** (`monster-combat.md` §8e) names the enemy of the caller.

In the engine: `monster_rivals.rs`. `FrameState::tick_monsters` gives each monster what it hunts
as a `Prey`, so chase, fight and flight are the same for Raziel and for a monster.

**Differences from the original:**
- What an enemy is doing (`monster-combat.md` §3) is known of the current one only.
- With five records, one that strikes it replaces the last. The fourth mask is only used for whom humans kneel to
  (`monster-combat.md` §8k): it is 0 in every file, and Raziel is added while he is their friend.
- One forgets at once a monster that is unloaded or removed.
- Bosses never go for another monster.

**Measured**: in `huba17`, once the scene of `huba13` has made them, and in `out1` beside it, two `skinner` run after a villager, who flees through
the doorways. Both burn in the camp fire on their way. With that fire out and a villager
who does not flee, one kills it with two blows and goes on to Raziel. In the other units with
humans no pair of enemies shares a plane and senses each other in the first 12 s.

## 10. Where its head looks (CONFIRMED)

The head of a monster follows what it looks at, to the sides only:

- The place that a script gives it (`monster.53`), in any state and in a scene too.
- Else its enemy, in states 1, 2, 5, 13, 24 and 25. In state 1, in a unit where it may not be, the
  place it goes back to.

It turns as far as `0x31C` (70 degrees) from where its body faces, `0x111` a frame, and with nothing
to look at it goes back 100 a frame. The head bone (attribute record `+0x1A`) does 70 % of it and the neck
(`+0x22`) the rest; when both are one bone, that one does it all. The soul has none. While Raziel sucks
one in, it does not.

| | head, neck | | head, neck |
|---|---|---|---|
| `skinner`, `morlock` | 31, 13 | `hunter` and villagers | 17, 15 |
| `sluagh` | 23, 9 | `vwraith` | 21, 10 |
| `ronin` | 18, 10 | `aluka` | 20, 18 |
| `wallcr` | 41, 19 | `kain` | 36, 12 |

In the engine: `monster_head.rs`.

## 8. UNKNOWN

- The fourth type mask.
- The player states behind the silent bits `0x100`, `0x10000`, `0x20000` and
  `0x80000`.
- How line-of-sight treats transparent or special surfaces.
