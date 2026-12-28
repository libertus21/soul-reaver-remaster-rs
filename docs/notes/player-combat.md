# Raziel's attacks

How Raziel attacks with bare hands: where the attacks are stored, how a combo
goes on and what moves him. CONFIRMED in the binary and the shipped data unless
marked otherwise. Print the table with `tools/py/player_attacks.py`.

## 1. The attack table

The data block of `raziel__` (object header `+0x1C`) has at `+0x10` a list of
combos that ends where `+0x14` points. A combo is a list of pointers to 36-byte
records, ended by `0`; an unused combo is `0`.

| Offset | Meaning |
|---|---|
| `+0x00` u8 | clip of `RAZIEL.SRA` |
| `+0x01`, `+0x02` u8 | interpolation frames into it and its curve |
| `+0x03` u8 | interpolation frames into the idle clip after it |
| `+0x04` u8 | frame a queued next attack starts at |
| `+0x05` u8 | first frame a press counts for the next attack |
| `+0x08` u8 | hands that draw blood from what they hit (bits 0, 1; `particles.md` §11) |
| `+0x0B`, `+0x0C` u8 | bones of the trail of light that the blow leaves (`particles.md` §9) |
| `+0x0D`, `+0x0E` u8 | frames it is made for, and frames each piece of it stays |
| `+0x12` i16 | how much of its light is gone from the start, of `0x1000` |
| `+0x14`, `+0x18` | its first and last colour |
| `+0x0F` u8 | frames the push back takes |
| `+0x20` i16 | distance of the push back |
| `+0x22` u16 | damage, `0x1000` = 1 |

`+0x06`, `+0x07`, `+0x09`, `+0x0A`, `+0x10`, `+0x11` and `+0x1C` are UNKNOWN. A frame is 100 time units of
the clip, 1/30 s.

Which combo plays: `0` standing, `10` on the run, plus 1, 2, 4 or 3 with a held
weapon of type 1, 2, 3 or the Soul Reaver. `5` to `9` are the same for the lunge at an
enemy that he faces (`facing-an-enemy.md` §3). They push it 500 to 900 away.

Bare hands:

| Combo | Step | Clip | Next at | Accepts from | Push | Damage |
|---|---:|---:|---:|---:|---|---|
| standing | 1 | 132 | 11 | 1 | 120 in 13 frames | `0x7D0` |
| | 2 | 133 | 12 | 2 | 200 in 10 | `0x1000` |
| | 3 | 134 | 15 | 20 | 300 in 4 | `0x1770` |
| running | 1, 3 | 139 | 16 | 1 | 200 in 4 | `0x1000` |
| | 2 | 223 | 16 | 1 | 200 in 4 | `0x1000` |
| lunge | all | 135 | 16 | 16 | 900 in 8 | `0x1000` |

## 2. The attack state

- A press within the accepted frames queues the next attack. It starts at the
  record's frame, or when the clip ends. Other presses are lost.
- After the last record a combo goes on with its **second** one. The standing
  one never does: clip 134 ends at frame 12, before it accepts a press.
- When a clip ends without a queued press, standing Raziel returns to idle. On
  the run he goes on running, and a queued attack also needs the stick held.
- **On the run only the torso** (section 1) attacks. The legs stay in the move
  state, so he keeps running and turning. The first blow takes him toward an enemy
  (`facing-an-enemy.md` §5).
- **Standing**, the stick does nothing until the hands are done. Then it turns
  him, but he does not walk.
- A jump press is kept until the hands are done and becomes the running jump.
- The root travel of the clip moves him: clip 133 lunges 497 units ahead and
  clip 134 another 473.

## 3. When the hands can hit

It is not in the record. The clips have events of type 2 whose payload is two
`u16`: an action and a mask of hands (bit 0 bone 31, bit 1 bone 41). Action 1
switches the hands on, 2 off.

| Clip | Hand | On | Off | Length |
|---|---|---:|---:|---:|
| 132 | 31 | 0 | 5 | 12 frames |
| 133 | 41 | 1 | 8 | 12 |
| 134 | 31 | 2 | 8 | 12 |
| 139 | 31 | 7 | 10 | 18 |
| 223 | 41 | 7 | 10 | 18 |

## 4. The spheres

Contact is sphere against sphere. A bone record (24 bytes) may point at `+0x14`
to its shapes: `+0x08` the sphere count and `+0x0C` the list, 20 bytes each.

| Offset | Meaning |
|---|---|
| `+0x04` u8 | `8` = a body that gets hit, `9` = what hits |
| `+0x08` i16[3] | centre, in the bone's frame |
| `+0x0E` u16 | radius |
| `+0x10` u32 | radius squared |

Raziel's hands have a radius of 47, his body two of 108 and 107 on bone 1.
Monsters have one or two body spheres of 85 to 157; bosses up to 850. The first
body a hand touches takes the blow, and that attack hits no one else.
`tools/py/body_spheres.py` prints them all.

## 5. In the engine

- `player_moves` reads the table, and the clips from `OBJECT/RAZIEL.SRA` beside
  the archive. Without that file the attack button does nothing.
- `engine::player_attack` is the state, `FrameState::tick_swing` moves him and
  `FrameState::strike_monsters` tests the hands, at their place in the clip,
  against the monsters of his plane.
- What the blow does: `monster-combat.md` §8. He stops 150 units from a standing
  monster instead of going through it.
- The window uses the action button, which is also the button to use things, as in the
  original: it attacks when there is nothing to use. Scripts use `action`.
- The window shows his jump, fall and glide clips too; until now only `--sra` did.

**For a level editor or a modder.** Damage, push and combo timing are in the
table. Reach is not a number anywhere: it is the path of the hands in the clip
plus its root travel.

Held weapons: `weapons.md` §5. The Soul Reaver: `soul-reaver.md` §5.

**Not modelled:** the glow, attacks from the crouch, and the original's blend when
only the torso changes its clip.
