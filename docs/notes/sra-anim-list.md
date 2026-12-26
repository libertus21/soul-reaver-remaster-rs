# `.SRA` records are the object's animation list

Status: CONFIRMED from the shipped files and the binary's keylist loader.

## 1. Layout

- The container's records (payload at `0x800`, offset list ending in
  `0xFFFFFFFF`) are the object's animation list, in order. The record index
  **is** the animation index that the monster tables and the player state
  machine pass to the animation system. The object header `+0x0A` word is the
  count.
- A record is one of two things:
  - a **keylist**: `+0` section count, `+1..+3` tail times, `+4` key count,
    `+6` time per key (the divisor), then the frame table;
  - an **external reference** (12 bytes): `+0` `u32 0x0FACE0FF`, `+4` `u16`
    animation index, `+6` NUL-terminated object name.

## 2. What the original does with a reference (CONFIRMED)

When the animation list is linked, an entry whose first word is `0x0FACE0FF`
looks up the named object. Once that object is loaded, the entry is replaced by
the named object's `animList[index]`. Animations are shared, not copied: the
`hunter` walks with `human`'s locomotion.

## 3. Census (shipped `OBJECT/`)

43 files hold references:

| Files | Entries | References | Borrowed from |
|---|---|---|---|
| `HUNTER` | 30 | 20 | `human`, `xbow`, `fthrow` |
| `WRSHP` | 39 | 25 | `human`, `knife`, `stick` |
| `VLGRA/B/C` | 26 | 26 | `human`, `vlgr` |
| 37 push/pull blocks (`*BLK*`, `PSH*`, `TUB*`) | 15 | 14 | `paths` |
| `BABAR` | 3 | 1 | `raziel` |

## 4. What was wrong

The structural scan kept the first valid table per record and **compacted** the
list, skipping references. In `HUNTER.SRA` "clip 0" was animation 1 and
"clip 8" was animation 17. Every index past the first reference pointed at the
wrong animation, and the referenced animations were absent:

| File | Before | After |
|---|---|---|
| `HUNTER` | 10 clips, shifted | 30 of 30 |
| `WRSHP` | 14 clips, shifted | 39 of 39 |
| `VLGRA` (44 bones) | no table | 26 of 26 |
| `KAIN` | 20 | 20 of 21 (see §5) |
| `RAZIEL` | 230 | 230, unchanged |

## 5. Kain's entry 20

`KAIN.SRA` entry 20 is a 3-section keylist that decodes only at **66** bones,
Raziel's skeleton (sections `[0..13] [14..49] [50..65]`). It is an animation
for Raziel kept in Kain's list, so it cannot play on Kain's 50 bones. It is
kept as a missing index, not a decoder failure.

## 6. Engine

- `SraAnimation::load_with_references` indexes clips by list entry when the
  file has references or entries that do not decode for the skeleton. It
  resolves each reference from the named file (`load_beside` reads the sibling
  `<NAME>.SRA`, up to 4 levels deep) and keeps unresolved or foreign-skeleton
  entries as `ClipError::Missing`, so later indices never shift.
- A file whose every record decodes in place indexes identically under the old
  scan, which is kept for its alias and extra-table diagnostics.
- Stored visual labels written against the compacted numbering were remapped
  to the same records: `HUNTER` idle `2→9`, walk `7→14`; `WRSHP` idle
  `5→17`, walk `11→26`.

## 6b. Events (CONFIRMED in the binary and the data)

- Keylist `+0x10` points (relative to the payload base) to an event list.
- Entry layout:
  - `byte0` low nibble = section, and `(byte0 >> 4) * 4` = entry size;
  - `byte1` = type (`0xFF` ends the list);
  - `u16 +2` = key;
  - then the payload.
- The event time is `key * keylist[+1]`. While a section's clock advances
  (not while it interpolates), the original fires every event of that section
  with `prev < time <= cur`, and an event at time 0 when the clock starts. It
  delivers each one to the instance's animation callback with the type and
  payload.
- Shipped counts (`--animate --list-events`): `RAZIEL` 619 (types 0/1/2),
  `HUNTER` 132, `SKINNER` 2, `KAIN` 1. Type 0 is a sound (`sounds.md` §4):
  Raziel's walk (clip 2) has his step at key 2.
- The engine parses the lists, including borrowed clips, and fires them per
  frame into `ActorPose::events` with the same crossing rule (a loop wrap fires
  the events past the old time and up to the new one). The window plays those of
  type 0 and starts the effects of type 1 (`particles.md` §1b); type 2 is a
  command to Raziel, a `u16` number and a `u16` value. Only `0xB`, a sound, is used so far
  (`sounds.md` §5).

## 6c. `soul` has no skeletal animation (CONFIRMED in the data)

`SOUL.SRA` and `SOULB.SRA` are byte-identical (2084 bytes). Their list holds one
entry: a keylist with one section, key unit `100`, a single frame per segment,
and a data pointer (`+0x14`) at the last 4 bytes of the file, which are padding.
There are no bone tracks, so the shipped data drives no bone and the soul shows
its model's rest pose. The engine does that too: the loader finds no decodable
table and the actor keeps the rest mesh. Any motion the soul has in the game
comes from its own code (position, effects), not from this file.

## 6d. Clips that turn no bone (CONFIRMED in the data)

Bit 0 of the flags says that the clip has angles. 23 files have entries with moves
(bit 2) or sizes (bit 1) and no angles: `SKGATE` opens and closes that way, and so do
the flames, `MOUND`, `SPHINCA` and `WALBOSE`. The list takes them; only the byte scan
for further tables still asks for angles, to tell a table from chance. An entry with
flags 0 has no values at all and is a missing clip, but its length counts: the "off"
clip of `LNGSWCH` is one (`physical-objects.md`).

## 7. UNKNOWN

- What most commands of event type 2 do.

- The original resolves a reference only once the named object is loaded, and
  a reference to an object that never loads stays unresolved in-game. The
  remaster reads the sibling file eagerly.
