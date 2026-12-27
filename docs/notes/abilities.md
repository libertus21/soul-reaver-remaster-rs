# Raziel's abilities

Status: the way they are given is **CONFIRMED** from the binary's instance
attribute handler and the event scripts. The meaning of each bit is
confirmed only where the binary tests it.

## 1. How they are given

- The abilities are a bit field (`Raziel.Abilities` in the KAIN2
  decompilation).
- An event script action `player.6F = n` posts message `0x40015` with
  `1 << n`, and Raziel adds that bit.
- They stay for the rest of the game. A second copy is kept beside them,
  probably for the save (INFERRED).
- The Lost Levels and the demo start with the fixed set `0x1FFFC7F`.
- The cheat codes give other sets. They are not reproduced.

## 2. The grants in the levels

From `tools/py/ability_grants.py`:

| Unit | `n` | Bit | Used for |
|---|---|---|---|
| `skinnr9` | 0 | `0x1` | **going through bars** in the spectral realm (`bars.md`) |
| `cathy55` | 1 | `0x2` | **climbing walls** (`wall-climbing.md`) |
| `boss2` | 2 | `0x4` | **the force bolt** (`force.md`) |
| `pillars1` | 3 | `0x8` | **the Soul Reaver**, which opens the doors `srdoor` (`soul-reaver.md`) |
| `aluka47` | 3, 11, 15 | `0x8`, `0x800`, `0x8000` | the Soul Reaver and its kinds; 15 is **fire** (`soul-reaver.md`) |
| `aluka6` | 4 | `0x10` | **swimming** (`swimming.md`) |
| `nighta4` | 5 | `0x20` | **running in circles** to turn dials and stun (`constrict.md`) |

Bits 18 to 23 are the glyphs of force, stone, sound, water, fire and sunlight. No
script gives them: he takes them from the object (`player-health.md` §5b).
[glyphs](glyphs.md) says what they do.

## 3. In the engine

- `PlayerOrder::Ability(n)` is the runtime's order for `player.6F = n`.
- The frame keeps the bits in `player_abilities` across units.
- A loose unit (the Lost Levels or the demo) adds the fixed set when it is
  loaded or entered.
- Tests:
  - `setting_the_players_6f_gives_an_ability`;
  - `a_script_gives_the_ability_to_climb`.

## Limits

- A [saved game](saved-games.md) keeps the abilities. Starting in a later
  level (`--unit`) begins with none; `--abilities <HEX>` gives him some, to try things.
  With a glyph's bit he also gets energy, as much as the six glyphs give (32).
- Bits that no table above names change nothing here.
