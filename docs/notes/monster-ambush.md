# How a monster lies in wait and springs

States 20 and 21, read in the original (CONFIRMED). Code: `src/engine/monster_ambush.rs`.
The commands are those of `monster-params.md` §2.

## 1. Waiting (state 20)

A monster placed with behaviour **4** begins here, and so does one whose triggered behaviour is 8
(command 2), whatever its first one. 48 are placed so, most of them `ronin` and `wallcr`.

- It plays its rest clips one by one, each once, by weight (`monster-wander.md` §1). If it draws the one
  that it has just played, it stays as that ended.
- One that is placed in the air falls first (state 4), and waits standing.
- It notices Raziel as others do, without the alert of states 24 and 25. Then the triggered behaviour
  begins: 2 → state 5, 4 and 8 → 20, 9 → 19, others → 1.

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

An attack like those of state 6, with the record at `+0x1F` of the variant's combat block. After it the
monster fights as any other. Its behaviour becomes that of command 20, or else its first one.

## 3. Kinds with their own rule (not modelled)

- **`skinner`**, but not its first variant, sinks into the floor and waits there unseen. It can also go
  under the floor to him while it chases. Here it waits standing.
- **`wallcr`** has its own state 21, with jumps to the ceiling and back.
- **Behaviour 16** (state 26): it is hidden in an object of the level.

## 4. Checked

Without a window, with Raziel put 400 to 1100 from each: `ronin`, `morlock`, `aluka` and `skinner` wait,
spring and fight in 14 levels, and `wallcr` fall and then hunt him in 10. In `huba6` and `piston1` the
scene that begins the level holds them. Not checked: `nightb9`, `hubb2`, `hubb3` and `huba2`, where
Raziel only comes in from another unit.
