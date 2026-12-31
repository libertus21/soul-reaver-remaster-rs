# Saved games

What the original writes in a saved game, how it goes on from one, and what this
engine keeps. `src/engine/memory.rs` has the data and its text,
`src/engine/frame/remember.rs` takes it from a unit and gives it back.

## 1. The original

| Fact | Status |
|---|---|
| There are 32 games. Each is the same block of memory, of `0x6000` bytes, that the engine uses while playing to remember the units it has thrown out | CONFIRMED |
| A saved game always starts again in `under1`. Raziel wakes up in the spectral realm with all its health | CONFIRMED |
| A slot shows how long the game was played: `N: HH:MM:SS` | CONFIRMED |
| When the block is full, the oldest thing marked as expendable is forgotten | CONFIRMED |

The block is a list of records:

| Kind | What it keeps |
|---|---|
| 1, 7 | An object: place, angles, flags and the data of its class. 7 is for one in the unit that places it |
| 2, 9 | The five variables of an event, when one is not 0. 9 is for those that fit in bytes |
| 3 | The terrain groups of a unit: how far they moved, their flags and the height of the water |
| 4 | A bit for each placed object that is dead, broken or taken |
| 5 | The data of a class alone, for one that is dead |
| 6 | The options, the hour and how long it was played |
| 8 | Where an object is on its path |

Which objects get a record depends on their model: Raziel, the monsters and what
can be pushed, carried or worked have all of 1 or 7. Any other has only 8.

Raziel's data: abilities, realm, bars of health, pieces of the next, energy of
the glyphs and its limit, and what he has done at least once. His health is not
there, so he wakes up full. A monster's: flags, behaviour, state, health and what
it was showing. Some of its states come back as others: a fight goes back to
standing, and a dead one lies dead.

## 2. This engine

- A game is a text with a fact in each line. It has no data of the original: only
  numbers of records and events, and what changed.
- `Region` holds the game that this one goes on from. A unit takes its part when
  it is loaded, before its objects appear, and a new save writes the units that
  were loaded over the older ones.
- An event's variables are kept when they differ from the file of the level. The
  scripts then put the level as he left it, as the original's do
  ([event-runtime](event-runtime.md)).
- `far <unit> <event> <five numbers>` has the same variables by the number of the unit
  and of the event, for what others wrote for a unit that was not loaded. They are newer than
  the `event` lines of that unit, and win over them when it is loaded.
- `in <record> <unit>` after a `thing` says that it is in another unit, and that the place is one of that
  unit. Only Dumah has it ([dumah.md](dumah.md) §2). His own unit makes him, and he is put there once both
  units are loaded (`Region::settle`).
- `goodwill <number>` is what humans think of him ([monster-perception](monster-perception.md) §3), when it is
  not as at the start.
- A file that is cut or changed is refused whole.
- The menus keep the games in `.sr1_save_NN.txt`, in the user's folder, from 01 to
  32. An experience has its own, `.sr1_save_<title>_NN.txt`: its levels are others.
- A file that is not a saved game shows as an empty slot, but saving there asks.
- `--load-save <FILE>` goes on from a saved game in the chosen unit, and `--write-save <FILE>`
  writes one at the end of a run with `--input-script`.

Differences from the original:

- There is no limit of memory, so nothing is forgotten.
- A weapon he holds, or left in another unit, goes back to where the level has it,
  and a torch that he lit is out.
- A soul that is loose comes out of its body again.
- What the scripts did to an object that only has its path is done again by the
  scripts, or not at all, as in the original.
