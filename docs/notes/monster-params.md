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
| 4 | 1 | `B+0x248` (i16) | UNKNOWN, distance-like | 1500..10000 |
| 5 | 1 | `B+0x250` (i16) | a distance. With behaviour 7, state 2 moves on to state 13 only while the target is within it (CONFIRMED use) | 1000..3200 |
| 6 | 1 | `B+0x272` (byte). Default: the model data's `+0x26` | UNKNOWN | 0, 1, 2 |
| 7 | 0 | AI flag `0x100000` | UNKNOWN (one `sluagh`) | — |
| 8 | 1 | `B+0x258` = `arg × 256` (i16) | a timer or range compared against `0x2000` in the attack test (`sluagh` only) | 7..96 |
| 9 | 0..1 | instance flag `0x20000`, AI flag `0x1000000`, `B+0x25E` = arg (or 0) | **leaves a soul on death**. The arg is added as `arg × 1000` to the soul record's timer (CONFIRMED use) | none, 5..140 |
| 10 | n | `n` × i16 copied to `B+0x2AC`, zero-terminated, pointer at `B+0x2C8` | UNKNOWN list | 1..8 values |
| 11 | 1 | `B+0x274` (byte) | UNKNOWN | 0 |
| 12 | 1 | `B+0x26A` (byte) | UNKNOWN | 1, 2 |
| 13 | 1 | `B+0x240` (i16) | UNKNOWN | 1 |
| 14 | n | `n` × i16 copied to `B+0x298`, zero-terminated | **allowed-zone list**. The pursue state drops the chase when the instance's zone id is not in it (CONFIRMED use) | 1..3 ids, e.g. `-4796` |
| 15 | 1 | `B+0x1E4` (u32) | UNKNOWN | 1654..3287 |
| 16 | 1 | `B+0x26C` (byte). Sets `B+0x1E4 = 0x7FFFFFFF` when cmd 15 left it 0 | UNKNOWN | 0, 2, 3 |
| 17 | 0 | clears AI word-1 bit `0x80000000` (set by default) | UNKNOWN | — |
| 20 | 1 | `B+0x271` (byte) | UNKNOWN | 7 |
| 22 | 1 | `B+0x252` (i16). Default: the model data's `+0x2C` | **sense radius**. The target is noticed only inside it (CONFIRMED use) | 640..11000 |
| 23 | 1 | `B+0x254` = `arg × 4096 / 360`. Default `0x800` | **vision cone**, horizontal, in degrees (CONFIRMED use with cmd 22) | — |
| 24 | 1 | `B+0x256` = `arg × 4096 / 360`. Default `0x400` | vision cone, vertical, in degrees | — |
| 25 | 1 | `B+0x26B` (byte) | UNKNOWN | 0, 1, 2 |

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

**Example: state 2**, from its process. With a target, it:
- switches to 19 when the target is inside the model's close range (model
  data `+0x2E`);
- else switches to 25 when the target is flagged `0x100`;
- else switches to 13 when the target's zone is in the allowed list (cmd 14;
  with behaviour 7, also only within the cmd-5 distance);
- else turns toward the target at the model's turn rate (model data
  `+0x30`).

It falls back to state 1 when the monster itself leaves its zones.

The remaining state roles are the subject of the next slices. Do not name a
state from this table without reading its entry and process.

## 4. For a level editor

- **Placing a monster.** Give it a parameter list, or none for the model
  defaults. Keep the terminator word `0` and list the pointer in the
  relocation directory (`level-format.md` §2).
- **Cmd 14 confines a monster.** A monster whose list carries cmd 14 only
  chases inside the listed zones. The zone id source is still UNKNOWN.
- **Cmd 22–24 set how far and how wide it notices Raziel.**
- **Cmd 9 makes it drop a soul.**

## 5. UNKNOWN

- The behaviour numbers' meanings (cmd 1 and 2).
- The zone id that cmd 14 lists, and where an instance's own zone comes from.
- The roles of cmds 4, 6, 7, 10–13, 15–17, 20 and 25.
- The model-data record the defaults come from (`+0x26`, `+0x2C`, `+0x2E`,
  `+0x30`), and the monster data signature `0xACE00065`'s full layout.
