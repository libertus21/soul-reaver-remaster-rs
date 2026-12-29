# Monsters that hide in an object

State 26 (behaviour 16), read in the original (CONFIRMED). Code: `src/engine/monster_lurk.rs` and
`src/engine/frame/lurk.rs`. Twelve are placed so, in nine levels: `out4`, `skinnr1`,
`skinnr7`, `aluka3`, `aluka8`, `cathy18`, `cathy31`, `cathy40` and `tower5`.

## 1. The object

The byte at `+0x17` of the monster record says which object of the level it hides in, `-1` for none:

| Byte | Object | Whose model has it |
|---|---|---|
| 0 | `moregg` | `morlock` |
| 1 | `eggsac` | `aluka` |
| 2 | `wcegg` | `wallcr` |
| 3 | `mound` | `skinner` |

## 2. Hidden

- It is not drawn and nothing touches it.
- Each frame it goes to the one of those objects that is nearest to Raziel, of those nearer than the
  distance of command 4 to its first place. So it can come out of any of them.
- Now and then it makes one play its clip 0, a shake. The first time is 2 to 6 s after it began, and so
  is each next one after the last. From then on every object in reach has one chance in 16 a frame.
- When none is left it is gone, without a soul. In a unit that never had any (`tower5`) it waits where
  it was placed.

## 3. Out

It comes out when Raziel is within the distance of command 22, measured from the object, and it
**hears** him: who stands still or goes on tiptoe can pass. It can also have a cone or a mark, as in
`monster-ambush.md` §1. The object ends in pieces.

- It plays action 28 once, turning to him, and then its triggered behaviour begins.
- A `skinner` springs at once (state 21), as from under the ground (`monster-burrow.md` §4).
- With nothing under it, it falls (state 4).

## 4. For a level

Place the monster with command 1 = 16, commands 4 and 22, and some objects of its kind within the
distance of command 4. The more there are, the harder it is to guess where it is.

## 5. Differences

- In the original the light of the sun, or of its glyph, stuns it where it hides, if its variant feels
  it. Here nothing does.
- Its `wallcr` first look for the wall. Here they fall.

## 6. Checked

Without a window, with Raziel walking by up to two objects of each monster (in `tower5`, by it), all twelve came out. Those of the
walls fell to the ground, and the `aluka` of `aluka3` came out under water.
