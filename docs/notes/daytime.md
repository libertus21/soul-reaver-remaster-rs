# The time of day

Status: CONFIRMED (static read of the PC build, and a census of the 375 units with
`tools/py/hours_census.py`).

## 1. The clock

- A new game begins at 7:00. Ten minutes of a day are one minute of ours, so a day
  lasts 144 minutes.
- It does not go on in the menus, nor while the player is in a unit with the flag
  `0x2000` (only `aluka6`).
- A saved game keeps it.
- The option "day and night" (on at first) stops nothing: without it the game takes
  the time for 7:25, and the clock goes on behind.
- The time is read as four parts of the day: **dawn** from 6:01, **day** from 7:00,
  **dusk** from 18:00 and **night** from 19:00. At 6:00 sharp it is still night.
- The scripts have a way to read the time (`game.3D`) and another to set it. No script
  of any level uses them.

## 2. The levels with light for each hour

47 units have the flag `2` (`0xCC` of the header) and a table (`level-format.md` §3). Each
list is in the order night, dawn, day, dusk:

| Offset | What | In most units |
|---|---|---|
| `0x13C` | 4 × 3 `u16`, the light `r, g, b`, 4096 for all | a third; `4096 3072 2048`; 4096; `2048 1365 4096` |
| `0x154` | 4 × 3 bytes, the back colour | the day's is the level's own, but for `cathy1` |
| `0x160` | 4 × (`u16 near, u16 far`), the fog | |

- At night it takes the first entry, with the light **1.7 times** stronger. The back
  colour and the fog stay as they are.
- By day, the third.
- Dawn has two halves of 30 minutes: night to dawn, then dawn to day. Dusk the same:
  day to dusk, then dusk to night. The mix goes in a straight line, a step each minute.
- So the light jumps when the night begins and ends, by those 1.7 times.

The light multiplies the material colour of each corner of the room. The spectral
colours are not touched, and the realm shift mixes the two (`realm-morph.md`).

It also dims the lights of the objects of the unit (`object-lighting.md`), but in an odd
way that is kept: the **first light** takes the red part, the second the green and the
third the blue one, each for all its colours.

## 3. The places where the sun comes in

The corners of the terrain groups with the flag `0x40` (`terrain-groups.md`), in every
unit, take the light of the sun in place of the one of §2: all by day, none at night, and
a straight line over the hour of dawn and the hour of dusk. This one also dims their
spectral colours.

## 4. What else asks for the hour

- **The sun on the vampires** (`vampire-deaths.md` §5) burns at any hour but night. A
  monster also stops keeping away from the ground in the sun then.
- **The sounds** of objects and places can ask for some of the four parts of the day
  (`sounds.md`). Only one in the whole game does: `eyef`, placed in two levels, is silent
  by day.
- **The music** gets a modifier for the day and another for the night in the 47 units.
  Neither sets a variable (`music.md` §8), so nothing is heard of it.
- **The swimming vampires** (`aluka`) dive deeper by day than at night in the 47 units,
  and come closer to the surface or the shore when it is not day.
- There is code for **rays of sun** that fade at night, but nothing calls its setup, and
  every object of the game that was read has 0 where it looks for its number. No
  object is one.

## 5. In the engine

`engine::daytime` has the clock and works out the light. The frame state carries it from
unit to unit, `morph_room` gives it to the rooms and `Lights` to the objects. `--time
HH:MM` begins a game at another hour.

## Limits

- The swimming of the `aluka` is missing, and with it what the hour does to them.
- In the spectral realm the original keeps the light of objects of the moment of the
  shift. Here it goes on with the clock.
