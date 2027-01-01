# How a monster lies in wait and springs

States 20 and 21, read in the original (CONFIRMED). Code: `src/engine/monster_ambush.rs`.
The commands are those of `monster-params.md` §2.

## 1. Waiting (state 20)

A monster placed with behaviour **4** begins here, and so does one whose triggered behaviour is 8
(command 2), whatever its first one. 48 are placed so, most of them `ronin` and `wallcr`.

- It plays its rest clips one by one, each once, by weight (`monster-wander.md` §1). If it draws the one
  that it has just played, it stays as that ended.
- One that is placed in the air falls first (state 4), and waits standing.
- It notices an enemy as others do, without the alert of states 24 and 25. Then the triggered behaviour
  begins: 2 → state 5, 4 and 8 → 20, 9 → 19, others → 1. With none (`-1`) nothing changes.
- In any state, to notice **Raziel** sets the triggered behaviour again (`monster-perception.md` §4). One that has
  sprung, lost him and sees him again goes back to hide, and springs once more.

**With behaviour 8** it stays until he is near:

- within the distance of command 22, and in its cone if commands 23 or 24 gave it one;
- or, without a cone of its own and in its own unit, when he is within that distance of the **mark**
  of command 12.

Then command 25 says how it comes out:

| Command 25 | |
|---|---|
| 0, or none | it turns to him at once and goes to state 21 |
| 1 | it plays action 40 once and fights (state 13) |
| another | the same with action 41 |

## 2. Springing (state 21)

An attack like those of state 6, with the record at `+0x1F` of the variant's combat block. It does not set
the time for which an attack follows him (`monster-combat.md` §8j), so one in the stance can step aside from
the start. After it the monster fights as any other. Its behaviour becomes that of command 20, or else its first one.

## 3. Kinds with their own rule

- **`skinner`**, but not its first variant, waits under the ground (`monster-burrow.md`; modelled).
- **`wallcr`** has its own state 21, with leaps from a wall (`monster-cling.md`) and to the ceiling (not modelled).
- **Behaviour 16** (state 26): it is hidden in an object of the level (`monster-lurk.md`; modelled).

## 4. Checked

Without a window, with Raziel put 400 to 1100 from each of the 48 that are placed so.

- `ronin`, `morlock`, `aluka` and `skinner` wait, and then spring or come out and fight, `nightb9`, `hubb2`, `hubb3` and
  `huba2` among their levels. `wallcr` fall and then hunt him.
- In `huba6` and `piston1` the scene that begins the level takes him away. When he walks back, the two `ronin` come
  out near him, and the `morlock` sees him and hides.
- The two `ronin` of `huba4` belong to a scene. The `hunter` of `out1` leaves him alone until he strikes a human.
