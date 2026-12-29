# monster-params - per-instance monster parameters and the state table

Read-only static pass on the shipped module plus an archive census. The note
records role names, constants, runtime field offsets and file offsets only. No
addresses, no listings, no game bytes.

This note answers where a placed monster's own settings come from, which
`actor-parameter-program.md` left UNKNOWN. It also pins the monster state
table that the coming AI slices build on.

## 1. The list lives in the level, not in the monster file (CONFIRMED)

The placed-object record's `+0x30` pointer (`docs/level-format.md` §6) points
at a **parameter list**:

```text
repeat { u16 command; u16 count; i32 args[count]; }   until command == 0
```

**Census.** All 364 area units, 6142 placed records:

| `+0x30` | Records |
|---|---:|
| null | 5413 |
| parameter list, terminated within 64 commands | 729 |
| anything else (including a `0xBE 0xEF` blob) | 0 |

The 729 lists belong to 24 names:
- monsters: `aluka`, `hunter`, `morlock`, `ronin`, `skinner`, `sluagh`,
  `vwraith`, `wallcr`, `wrshp`, plus the `vlgra`/`vlgrb`/`vlgrc` villagers;
- `soul`;
- scenery handlers: `banner`, `flagall`, `flamblk`, `lensrck`, `orface`,
  `stnblk`, `tubsca`/`tubscb`/`tubscc`, `updraft`, `winder`.

**The record's pointer.** At load the record's pointer becomes the live
instance's parameter pointer. The monster initialiser walks it only when the
instance does not carry a "skip parameters" flag. Its argument-count
encoding matches the earlier static reading of the applier
(`actor-parameter-program.md`). That note searched the monster containers
and found nothing, because the lists are in the units.

`--level-objects` prints them as `params=command:arg,arg ...`.

## 2. What each command sets (CONFIRMED stores, roles as marked)

The monster initialiser applies every command in order to the monster's AI
block. `B` means the AI block (the per-monster runtime record).

| Cmd | Args | Effect | Role | Shipped values |
|---:|---:|---|---|---|
| 1 | 1 | `B+0x26E` and `B+0x26F` (byte) | **initial behaviour** (current and remembered), CONFIRMED store / INFERRED name | 0..4, 11, 13, 16 |
| 2 | 1 | `B+0x270` (byte) | **triggered behaviour**. If it is `8` and the initial one is not `4` or `16`, both bytes of cmd 1 become `4`. INFERRED name | 0, 1, 7..11 |
| 3 | 0 | toggles instance flag `0x8000000` | the realm flag the death path checks (INFERRED: spectral-only monster) | — |
| 4 | 1 | `B+0x248` (i16) | how far from its place it wanders (`monster-wander.md`) | 1500..10000 |
| 5 | 1 | `B+0x250` (i16) | a distance. With behaviour 7, state 2 moves on to state 13 only while the target is within it (CONFIRMED use) | 1000..3200 |
| 6 | 1 | `B+0x272` (byte). Default: the model data's `+0x26` | which variant it is (CONFIRMED) | 0, 1, 2 |
| 7 | 0 | AI flag `0x100000` | UNKNOWN (one `sluagh`) | — |
| 8 | 1 | `B+0x258` = `arg × 256` (i16) | a timer or range compared against `0x2000` in the attack test (`sluagh` only) | 7..96 |
| 9 | 0..1 | instance flag `0x20000`, AI flag `0x1000000`, `B+0x25E` = arg (or 0) | **leaves a soul on death**. The arg is added as `arg × 1000` to the soul record's timer (CONFIRMED use) | none, 5..140 |
| 10 | n | `n` × i16 copied to `B+0x2AC`, zero-terminated, pointer at `B+0x2C8` | the numbers of the marks it goes round by, with behaviour 3 (`monster-wander.md`) | 1..8 values |
| 11 | 1 | `B+0x274` (byte) | the rest clip that behaviour 0 keeps to | 0 |
| 12 | 1 | `B+0x26A` (byte) | the mark that it watches from its hiding place (`monster-ambush.md`) | 1, 2 |
| 13 | 1 | `B+0x240` (i16) | UNKNOWN | 1 |
| 14 | n | `n` × i16 copied to `B+0x298`, zero-terminated | **allowed-zone list**. The ids are unit ids (`monster-perception.md` §5). State 2 gives up when the monster's own unit is not in it (CONFIRMED use) | 1..3 ids, e.g. `-4796` |
| 15 | 1 | `B+0x1E4` (u32) | **id of the placed soul** that belongs to a monster placed dead (CONFIRMED use, `weapons.md` §6) | 1654..5601 |
| 16 | 1 | `B+0x26C` (byte). Sets `B+0x1E4 = 0x7FFFFFFF` when cmd 15 left it 0 | **how it died**: 0 run through by the nearest weapon (CONFIRMED use) | 0, 2, 3 |
| 17 | 0 | clears AI word-1 bit `0x80000000` (set by default) | it calls nobody (`monster-combat.md` §8e, CONFIRMED) | — |
| 20 | 1 | `B+0x271` (byte) | its behaviour once it has sprung (`monster-ambush.md`) | 7 |
| 22 | 1 | `B+0x252` (i16). Default: the model data's `+0x2C` | **trigger radius**: a range test some behaviours make on an already noticed target, with the cone of cmds 23 and 24. The senses themselves use the model's own block (`monster-perception.md` §1) (CONFIRMED use) | 640..11000 |
| 23 | 1 | `B+0x254` = `arg × 4096 / 360`. Default `0x800` | **vision cone**, horizontal, in degrees (CONFIRMED use with cmd 22) | — |
| 24 | 1 | `B+0x256` = `arg × 4096 / 360`. Default `0x400` | vision cone, vertical, in degrees | — |
| 25 | 1 | `B+0x26B` (byte) | how it comes out of its hiding place (`monster-ambush.md`) | 0, 1, 2 |

**Not applied by the monster initialiser.** Commands 18, 19 and 26 appear
only on the scenery names. They belong to those objects' own handlers.
`soul` uses cmd 4 and cmd 9 through its own handler.

## 3. The monster state table (CONFIRMED)

**The table.** Every monster has a state number in the instance:
- `-1` before the first state is set;
- `0..=29` afterwards.

A default table holds 30 pairs of (entry, process). A monster kind may override
single states: its function table carries a list of `(state, entry,
process)` triples ended by `-1`. The lookup tries that list first, then the
default pair.

**Per frame** (the monster process), unless the AI flag `0x80000` freezes it:
1. clear two per-frame contact pointers;
2. the combat timers and the sense pass run;
3. the current state's **process** runs;
4. if the process switched state, the new state's **entry** runs at once;
5. then the animation and the movement steps run.

**Switching state:**
- remembers the previous state in `B+0x26D`;
- sets the "entry pending" bit `1`;
- releases a held attack slot.

States 1 and 13 also set a one-shot byte. A second switch path calls the
entry immediately. The initialiser uses it for the first state.

**How often each state is targeted** (switch sites in the code):

| State | Sites | | State | Sites |
|---:|---:|---|---:|---:|
| 2 | 57 | | 16 | 14 |
| 13 | 25 | | 19 | 7 |
| 1 | 17 | | 23 | 6 |
| 9 | 10 | | 21 | 5 |

**Example: state 2** and the reaction to a newly noticed enemy are described
in `monster-perception.md` §4. (Corrected 2026-12-12: state 19 is fleeing. It
needs behaviour 9 or a low-health condition, not only the close range.)

The remaining state roles are the subject of the next slices. Do not name a
state from this table without reading its entry and process.

## 4. For a level editor

- **Placing a monster.** Give it a parameter list, or none for the model
  defaults. Keep the terminator word `0` and list the pointer in the
  relocation directory (`level-format.md` §2).
- **Cmd 14 confines a monster.** A monster whose list carries cmd 14 only
  chases inside the listed units. The ids are the units' own ids, header slot
  `0x3E` (`monster-perception.md` §5).
- **Cmd 22–24 set a trigger range and cone**, not the senses: how far a
  monster sees and hears comes from its model (`monster-perception.md` §1).
- **Cmd 9 makes it drop a soul.**

## 5. UNKNOWN

- The behaviour numbers' meanings (cmd 1 and 2).
- The roles of cmds 4, 6, 7, 10–13, 15–17, 20 and 25.
- The model-data record the defaults come from (`+0x26`, `+0x2C`, `+0x2E`,
  `+0x30`), and the monster data signature `0xACE00065`'s full layout.

## 6. The model's attribute record (CONFIRMED)

**Pointer widening.** The object container's `+0x1C` pointer leads to a
record that starts with `0xACE00065`. The file keeps the original 32-bit
layout, and the loader widens each pointer to 8 bytes. A runtime offset
therefore maps back to the file by removing 4 bytes per pointer before it:
the runtime `+0x20` is file `+0x10`, and the runtime `+0x40` is file `+0x30`.

**Census of all 16 monster models.** Every field below gives sensible values:
- only `sluagh` and `vwraith` (spectral creatures) carry the spectral byte;
- only the bosses carry `0x10000`;
- the default behaviours (2 and 11) also appear as placed commands 1 and 2;
- a sense radius of 640 appears as a placed command 22 value.

| File | Field | Read by |
|---|---|---|
| `+0x10` | model flags (`0x10000` boss: no instance flag `0x100`) | initialiser |
| `+0x16` | default variant index | command-6 default |
| `+0x18` | the bone it bleeds from without health (`particles.md` §11) | thrown against a wall |
| `+0x19` | the bone the monster looks from | line of sight |
| `+0x20`, `+0x21` | the bones of its feet, for its shadow (`shadows.md`) | drawing |
| `+0x22` | the bone of the wounds that no body made | markers, walls, fire, water, sun |
| `+0x28` | variant count (1..3 shipped) | variant clamp |
| `+0x30` | pointer to the variant pointer array | variant lookup |

**Correction to `actor-behaviour-data.md`.** The 24 bytes at `+0x18` are not
an 8×3 clip table. They are the record's counters, and byte 16 (`+0x28`) is
the variant count: "row 5, column 1" in the old reading.

**One variant record.** It opens with five pointers, so the runtime adds
`0x14` to each offset from `0x14` on:

| File | Field | Default for |
|---|---|---|
| `+0x04` | pointer to the senses block (`monster-perception.md` §1); for the kinds `0x10042`, `0x10002`, `0x10102`, `0x410002`, `0x10082` and `0x10202` their own numbers (`melchiah.md`, `kain.md`, `zephon.md`, `rahab.md`, `dumah.md`) | perception |
| `+0x08` | pointer to the combat block, null for the soul | perception, combat |
| `+0x0C` | pointer to the type masks (enemies, allies, prey) | perception |
| `+0x24` | memory, in seconds | perception |
| `+0x14` | scale, `0x1000` = 1 (3500..4946 shipped) | instance scale: the whole body below its root grows, not the ground it covers in a step. What hangs from a bone keeps its own size (CONFIRMED) |
| `+0x18` | sense radius (640, or 0 for `kain`/`soul`) | command 22 |
| `+0x1A` | close range (3840 everywhere) | the flee test of states 2 and 13 |
| `+0x1C` | turn rate (48..256) | state 2's turn |
| `+0x26` | which model of its object it is, with its own body and spheres (CONFIRMED) | body |
| `+0x30` | distance A (1000..8000) | command 4 |
| `+0x32` | distance B (100..1280) | command 5 |
| `+0x34` | initial behaviour (1 or 2) | command 1 |
| `+0x35` | triggered behaviour (6, 9 or 11) | command 2 |
| `+0x37` | spectral byte | realm flag, toggled by command 3 |

`--actor-census` prints the variants under each actor line.

## 7. The creation order (CONFIRMED)

1. **The command walk.** Some commands store at once:
   - the variant selector (6);
   - the vision cone (23/24, `arg × 4096 / 360`, truncated);
   - the lists (10, 14);
   - the soul (9).

   The others are held.
2. **The variant defaults.**
   - The selector is clamped to `count - 1`.
   - The variant then writes both behaviours, distances A and B, the sense
     radius and the realm flag.
3. **The held commands.**
   - Commands 1, 2 and 20 always apply.
   - Command 3 toggles the realm flag.
   - Commands 4, 5 and 22 apply only when non-zero.
4. **Triggered behaviour 8.** It forces the behaviour to 4, unless the
   behaviour is 4 or 16.

`engine::monster::MonsterSetup::new` follows these steps. Live monsters
use it (§8).

## 8. Kinds and the first state (CONFIRMED, probe INFERRED)

**Kind tables.** A registry in the module maps the model flags word (§6, file
`+0x10`) to a kind's function table. The match is exact. A kind without an
entry, or whose table leaves the creation slot null, uses the default one.

| Flags | Kind | | Flags | Kind |
|---|---|---|---|---|
| `0x4` | `soul` | | `0x82` | `aluka` |
| `0x802` | `sluagh` | | `0x102` | `wallcr` |
| `0x1002` | `vwraith` | | `0x10002` | `kain` |
| `0x2008` | `wrshp` | | `0x10042` | `skinbos` |
| `0x8008` | `vlgra`/`vlgrb`/`vlgrc` | | `0x10202` | `roninbss` |
| `0x4008` | `hunter` | | `0x10082` | `alukabss` |
| `0x42` | `skinner` (all slots null) | | `0x10102` | `walboss` |

The registry also lists `0x12008`, `0x10402` and `0x410002`. No shipped
archive model carries `0x12008` or `0x10402`; `0x410002` is the
`walbosb` record. `morlock` (`0x402`) and `ronin` (`0x202`) have no entry
and use the defaults.

**The default creation routine** sets these AI flags first:
- `2`, "on ground", from a ground probe under the monster;
- the soul flag, from command 9.

It then switches to the first state by behaviour:

| Behaviour | First state |
|---|---|
| 4 | 20 |
| 16 | 26 |
| 13 | 23 (also clears a counter) |
| otherwise, on ground | 2 |
| otherwise, in the air | 4 |
| an instance restored from a save | 0 |

**Kind routines.** Every kind's own creation routine calls the default one
first.
- **Switch to 2 afterwards:** the soul and the four bosses `0x10202`,
  `0x10082`, `0x410002` and `0x10102` always do. The wall crawler (`0x102`)
  does only when its wall probe succeeds (below).
- **The pending entry.** The deferred switch keeps the first remembered
  previous state, so the final state is 2 with previous state `-1`. The
  entry then runs once, immediately.

**The probe** (INFERRED extent). The original runs a box query around the
monster:
- vertical extent at least 400 while flag 2 is clear, plus the variant's
  `+0x4E` (0, or 300/320 on two bosses);
- horizontal extent at least 100, plus `+0x50`.

**The wall probe of `wallcr`** (CONFIRMED):
- it is skipped with a floor within 320 under it, and in behaviour 16;
- it takes three points in the monster's frame: itself, and 250 behind it with 250 up or
  down. A face on a line between two of them holds it (a second line toward the face
  confirms it);
- it then starts in state 2, on the wall.

In the levels it holds one `wallcr` in `cathy10` and one in `cathy53`. The others
that are placed high have no wall that near, and most hang 400 to 750
under a ceiling.
They fall when their room is there, those of behaviour 4 too: nothing in state 20 holds them up.

**State 4 falls** (CONFIRMED): action 19 in a loop, 16 faster a frame, until the floor
(`vampire-grab.md` §3). Only `wallcr` has its own entry, which lets go of the wall and
then runs the common one.
- In the water an `aluka` goes from it to state 18, swimming.
- The original also shakes a body that has not moved for 2000 ms; not modelled.

The engine takes "a floor within 400 + `+0x4E` above or below the origin",
because shipped `sluagh` sit up to about 50 units under their floor.

**In the engine:**
- `FrameState::queue_spawn_monster` carries the setup from the boot pass;
- stage 18 creates a `MonsterBrain`, by its `Footing` (`FrameState::footing`);
- one in the air falls when its plane is up and no scene holds it (`FrameState::tick_flights`);
- ours: one with no floor under it stays where it is; one on a wall waits there, and lets
  go when it notices Raziel (the original climbs or jumps at him);
- a swimmer in state 18 does not act yet;
- `--input-script` runs print `monsters count=N states=state:count,...`.

**Measured:**

| Unit | States |
|---|---|
| `cathy57` | `2:3` |
| `fill1` | `2:8` |
| `out4` | `2:5,26:1` |
| `aluka3` | `2:8,26:1` |
| `stone2` | `2:3,4:1` |

The `stone2` exception is a `skinner` 464 units above its floor.

**Not yet:**
- most state entries and processes (done: `monster-perception.md` §7);
- monster state in the determinism hash.

## The body of each variant (CONFIRMED)

The variant picks the model of the object (`+0x26`) and its size (`+0x14`). The
models of one object have the same bones, so they play the same clips.

| Monster | Variant 0 | Variants 1 and 2 |
|---|---|---|
| `skinner`, `ronin` | model 0, 0.85 | model 1, 1 |
| `morlock`, `hunter`, `wrshp`, `vlgra`, `vlgrb` | model 0, 1 | model 1, 1 |
| `wallcr` | model 0, 1 | model 1, 1.21 |
| `aluka` | model 0, 1 | model 1, 1.2 |
| `walboss`, `walbosb` (Zephon and his legs) | model 0, 1.2 | the same |

Everything else has one model of size 1. `hunter` and those of its line have no variant 2.

In the engine a live object has a `Form` with both. It is drawn, marked, broken, held
and lit with them, and its eye and its body spheres follow.
