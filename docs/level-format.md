# Level format reference (for level tools and mods)

This is the single reference for anyone who wants to read, fix, edit, add or
restore Soul Reaver 1 levels (for example, the cut units in the archive). It
collects what the research notes in `docs/notes/` proved. It says what each
field is, what the game does with it, and which rules an edited file must keep
so that the original engine and this one still load it.

Every claim carries its evidence class:

- **CONFIRMED**: the binary and the shipped bytes agree.
- **INFERRED**: only one side supports it.
- **UNKNOWN**: not proven.

Offsets are hexadecimal bytes. All values are little-endian. The note that
holds the full evidence is linked in each section.

## 0. Quick map

```text
BIGFILE.DAT
 └─ index: (name hash, length, offset, suffix) per entry
     └─ level unit (.PCM)                         one "unit" = one area piece
         ├─ relocation directory (N dwords)
         └─ data base ── level header
              ├─ +0x00 → room record
              │    ├─ vertices (12 B)  ← morph list moves them
              │    ├─ faces (12 B) → texture records (12 B)
              │    ├─ placed objects (0x4C B)  ← spectral offset moves them
              │    ├─ morph list (14 B)        material → spectral
              │    ├─ spectral colour list (u16 per vertex)
              │    └─ BSP groups, spectral normal list, ...
              ├─ realm back colours and fog
              ├─ +0x98 → unit name
              └─ +0xD0 → link table (exits to other units)
```

Inspect any unit with the tools of this repo (read-only; nothing is written):

| Command | Shows |
|---|---|
| `--level-info --bigfile <DAT> --entry <I>` | header, name, counts |
| `--level-structure ...` | relocation directory check, header slots |
| `--level-geometry ...` | vertex/face counts, bounds, index check |
| `--level-objects ...` | every placed object |
| `--level-links ...` | the link table (exits) |
| `--level-reach --bigfile <DAT>` | which units link to which |
| `--flag-census --bigfile <DAT>` | the placed-flags census |
| `--level-render ...` | a window with the textured unit |
| `--play --bigfile <DAT> --unit <name>` | the engine, with realm shift on `Q` |

## 1. The archive: `BIGFILE.DAT` (CONFIRMED)

Evidence: `src/bigfile.rs`, `docs/changes/bigfile-index/design.md`.

- At byte 0 is a `u32` entry count (at most 32768). Then come `count` entries
  of 16 bytes: `[name_hash u32, length u32, offset u32, suffix 4 bytes]`.
- `offset` is a raw byte offset from the start of the file, and the entry is
  `[offset, offset + length)`. There is no global magic and no compression.
- `name_hash` is the hash of the asset path. **The hash algorithm is UNKNOWN
  to this project.** A tool that adds a new entry to the archive has to find
  it first; until then, see the loose-file route in §9.
- `suffix` holds, for object containers, the last four characters of the
  asset name in uppercase.

The game asks for an area unit by path, `\kain2\area\<family>\bin\<unit>.pcm`,
where `<family>` is the unit name without its trailing digits (`undrct1` →
`undrct`). The read queue looks in the archive first and then for a loose
file (CONFIRMED, `docs/notes/pcm-loader.md` L4).

## 2. The unit container: `.PCM` (CONFIRMED)

Evidence: `docs/notes/pcm-loader.md` (L13), `docs/notes/level-builder.md`.

```text
[ u32 N ][ N × u32 offsets ][ zero padding ][ level data … ]
^0                                          ^data base = 4 * ((N + 512) & ~511)
```

- **Data base.** Every offset inside the unit is relative to the data base,
  not to the file start. With `N < 512` the base is 2048. The base grows in
  2048-byte steps with N.
- **The N offsets form a relocation directory.** Each one is the position
  (data-base-relative) of a dword that holds a pointer. The loader turns each
  of those dwords from an offset into an address. In 5 of 5 checked units,
  every non-zero pointer slot of the header is listed and every zero slot is
  left out (CONFIRMED, `level-builder.md` B2).
- **Editing rule.** If you move, insert or resize data, you must:
  1. fix every pointer that pointed past the change;
  2. keep the directory listing every non-zero pointer;
  3. never list a zero pointer (it would be relocated into a bogus address);
  4. recompute N and the padding up to the data base.

  A pointer that is missing from the directory stays a raw offset in the
  original engine, which then reads garbage (INFERRED from the loader shape).
- Record 0 (offset 0) is the level header.

## 3. Level header (data base + 0)

Header fields are dwords, often called "slots" (slot `k` is byte `4k`).

| Byte | Slot | Meaning | Class |
|---|---|---|---|
| `0x00` | `0x00` | pointer to the **room record** (§4) | CONFIRMED |
| `0x04` | `0x01` | pointer to the material **light list**: ambient `r, g, b, pad`, `u32` count, pointer to that many 64-byte groups (`notes/object-lighting.md`) | CONFIRMED |
| `0x08` / `0x0C` | `0x02` / `0x03` | count / pointer of `0x3C`-byte records: the **vertex objects**, whose vertices move or change colour frame by frame, such as water and torchlight (`notes/vmo-table.md`) | CONFIRMED |
| `0x3C` | | material back colour `r, g, b, pad` | CONFIRMED |
| `0x54` | `0x15` | pointer to the spectral light list, the same shape | CONFIRMED |
| `0x40` | | spectral back colour `r, g, b, pad` | CONFIRMED |
| `0x44` | | material fog `u16 far, u16 near` | CONFIRMED |
| `0x48` | | spectral fog `u16 far, u16 near` | CONFIRMED |
| `0x4C` | | water fog `far, near`, which the original never reads | CONFIRMED |
| `0x78` | `0x1E` | placed-object count (equals the room's count) | CONFIRMED |
| `0x7C` | `0x1F` | pointer to the placed objects, the same as the room's (364 of 364 units that have any) | CONFIRMED |
| `0x98` | `0x26` | pointer to the unit's own NUL-terminated name | CONFIRMED |
| `0x180` / `0x184` | `0x60` / `0x61` | pointers to Raziel's own light group in the material / spectral realm (367 / 366 units) | CONFIRMED |
| `0xF8` | `0x3E` | the unit's own **id**, different in all 375 units (compared as `i16`). Monsters' allowed-zone lists name it (`notes/monster-perception.md` §5) | CONFIRMED |
| `0xC4` / `0xC8` | | pointers to the commands that run as somebody goes into / comes out of the water, `0` = none. Only 11 units have them, and only those of `fill1` do something (`notes/water.md` §2) | CONFIRMED |
| `0xCC` | | the unit's flags: `1` all of it is water, if `0x38` is 0 (`notes/water.md`), `2` it has light for each hour and its sun burns vampires, `0x2000` the clock stands still in it (`notes/daytime.md`) | CONFIRMED |
| `0x13C` | | with the flag `2`: light of night, dawn, day, dusk, 4 × 3 `u16` `r, g, b`, 4096 for all | CONFIRMED |
| `0x154` | | the same: back colours, 4 × 3 bytes | CONFIRMED |
| `0x160` | | the same: fogs, 4 × (`u16 near, u16 far`) | CONFIRMED |
| `0xD0` / `0xD4` | `0x34` / `0x35` | start / end of the **link table** (§7) | CONFIRMED |
| `0xE0` / `0xE4` | `0x38` / `0x39` | count / pointer of the **marks**, 8 bytes each: `i16 x, y, z`, `u16` number. With `0x1000` in the number they are places for the rules of one monster, else where monsters walk (`notes/melchiah.md`), places of the net their paths go through (`notes/path-planner.md`): with `0x8000` on a wall, `0x2000` on a ceiling, `0x4000` in water, else on the floor; in `aluka6`, the platforms that Rahab goes for (`notes/rahab.md`). In `nightb3` and `nighta4`, Dumah's way home is from the highest number to 1, and `0x1009` is where his ghost stands (`notes/dumah.md`) | CONFIRMED |
| `0xE8` / `0xEC` | `0x3A` / `0x3B` | count / pointer of the places with sounds, 36 bytes each (114 units; `notes/sounds.md` §3) | CONFIRMED |

The other header slots are only known as pointers (see
`--level-structure`). **Copy them unchanged** unless you know what they do.

## 4. Room record (CONFIRMED)

Evidence: `docs/notes/level-geometry.md`, `docs/notes/realm-morph.md`,
`docs/notes/room-textures.md`.

| Room field | Meaning |
|---|---|
| `+0x08` / `+0x0C` | placed-object count / pointer (§6) |
| `+0x10` / `+0x1C` | vertex count / pointer (§4.1) |
| `+0x14` / `+0x20` | face count / pointer (§4.2) |
| `+0x18` / `+0x24` | count / pointer of an 8-byte array (role UNKNOWN; copy it) |
| `+0x28` | pointer to the **textures that move** (§4.3), `0` = none |
| `+0x30` | pointer to the **doorways** to other units (`docs/notes/unit-doorways.md`), `0` = none |
| `+0x34` / `+0x38` | start / end pointer of the 12-byte texture records (§4.3). Both the same: none (`pillars10`, which only holds objects) |
| `+0x3C` | pointer to the **morph list** (§5.1), `0` = the room does not morph |
| `+0x40` | pointer to the **spectral colour list** (§5.2), `0` = none |
| `+0x44` / `+0x48` | count / pointer of the 36-byte terrain groups: their faces, flags, id and the object they move with ([terrain-groups.md](notes/terrain-groups.md)) |
| `+0x50` | pointer to the signal table that trigger faces index. It is a point inside the link table (§7), at most 464 bytes long with it: when the table moves or a record goes in, this pointer and the faces' offsets must follow |
| `+0x4C` | pointer to the spectral face-normal index list, swapped in at the end of a morph |
| `+0x54` | pointer to the list of the texture records that move (§4.3); only with `+0x28` |

### 4.1 Vertex (12 bytes)

| Offset | Meaning |
|---|---|
| `+0, +2, +4` | `i16` x, y, z in world units (**material** position). Z is up. |
| `+6` | `u16` material vertex colour, `rgb15` |
| `+8, +9, +A` | lit `r, g, b` copy of that colour (about `channel << 3`) |

### 4.2 Face (12 bytes)

| Offset | Meaning |
|---|---|
| `+0, +2, +4` | `u16` vertex indices, each `< vertex count` (139,877 of 139,877 shipped faces) |
| `+6, +8` | attributes (UNKNOWN; copy them), except bit `0x40` of the byte at `+6`: a trigger face, neither drawn nor solid (`notes/unit-doorways.md`) |
| `+A` | `u16` byte offset into the texture records, a multiple of 12, or `0xFFFF` = untextured |

### 4.3 Texture record (12 bytes)

`u, v` of corner 0 at `+0, +1`; at `+2` a `u16` whose low 11 bits
(`& 0x07FF`) are the texture page; corner 1 at `+4, +5`; corner 2 at
`+8, +9`. In the `u16` at `+0xA` the bit `0x1000` marks bars, which Melchiah passes
(`notes/melchiah.md`), and `0x0100` the faces of `cathy55` out of which the sting of
Zephon comes (`notes/zephon.md`) and the ground that skinners go under (`notes/monster-burrow.md`), and `0x4000` the faces in the shade, which halve the light of
whoever comes down on them (`notes/object-lighting.md` 4), and `0x8000` the ground that tilts the camera where it is steep
(`notes/follow-camera.md` §3), and `0x0800` a wall that a wall crawler holds on to when it is thrown there
(`notes/monster-cling.md`; only in `pillars10`). The rest is UNKNOWN; copy it.

**A page is a mosaic.** The box around a face's corners is the texture it shows.
In the 372 released units 529,000 of 571,000 faces show one of 64 by 64 texels,
whose corners are stored 62 apart and start at a multiple of 64, so 16 fit in a
page. All 64 texels show: the highest `u` and `v` of a face count two more when it is
drawn (`notes/room-textures.md` 5.4). There are 12,493 different boxes on 888 pages. The space between them is
plain blue or red filler.

**Faces share records:** 86,000 records for those 571,000 faces, at most 1104 in
one unit. To change a single face, add a record and point the face at it. The
face's field allows 5461 of them.

**Some of them move** (114 textures in 52 units: whirlpools, waterfalls, running
water). Room `+0x28` says over which places of which page, and room `+0x54` which
records go along, by their number. Records that change their number must change it
there too. Format: `docs/notes/room-textures.md` §5.3.

## 5. The realm shift: material ↔ spectral

Evidence: `docs/notes/realm-morph.md`, implemented in `src/engine/realm.rs`.

**Each unit is built once, in the material realm, and the file stores how to
deform it into the spectral realm.** No placed record and no flag says "this
belongs to the spectral realm". The spectral world is the material world with
some vertices and objects moved, other colours and other fog.

### 5.1 Morph list (14-byte records, CONFIRMED on all 89 area units)

Seven `i16` per record: `dx, dy, dz, vertex, hx, hy, hz`.

- `vertex` is the index of the room vertex to move. **A negative `vertex` ends
  the list.**
- `(hx, hy, hz)` is the vertex's **material position** ("home"). In every
  shipped record it equals the vertex array entry exactly.
- `(dx, dy, dz)` is the delta. The spectral position is `home + delta`.
- Shipped data: 51 of 89 units morph, with 11,386 records. Indices ascend,
  never repeat and never go out of range.

**Rules for an edited unit:**

- Keep `home` equal to the vertex's material position. The game writes
  `home + delta·w` over the vertex every morph frame, so a wrong `home` makes
  the vertex jump.
- List each vertex at most once, in ascending order, and end with a negative
  index.
- If you move a material vertex, update its record's `home` too.
- To make geometry that exists **only in the spectral realm**, author it
  collapsed (or hidden) in material and give it deltas that open it out. For
  geometry **only in the material realm**, do the reverse. The game has no
  other mechanism for it (INFERRED from the absence of any realm flag).

### 5.2 Spectral colour list

One `u16` `rgb15` per room vertex: the vertex colour in the spectral realm.
`0` as the room pointer means there is no list.

### 5.3 What happens during a shift (CONFIRMED in the binary)

Two global values drive it: `morph_time` (`0..=1000`, `1000` = settled) and
`morph_type` (the realm the current morph started from).

1. **Start.** The player asks to shift.
   - Material → spectral is always allowed (unless a global lock is set).
   - Spectral → material needs full spectral health (`100000`).

   The player's realm flips at once. If the world is not already morphing
   that way, `morph_time` goes to `0`.
2. **Every frame, before the units update:**
   - `morph_time += timeMult·1000 / 0x32000`, where `timeMult = 0x1000` per
     1/30 s. A shift therefore lasts **50 original frames = 1.667 s**.
   - The weight `w` (`0..4096`) follows a **cubic ease-in/ease-out**:
     - `t = morph_time`;
     - if `t ≤ 500`: `e = (2t)³ / 2,000,000`;
     - otherwise: `e = 1000 − (2(1000 − t))³ / 2,000,000`;
     - `w = e·4096/1000` (reversed on the way back).
   - **Each morph record:** `vertex = home + (delta·w >> 12)`.
   - **Vertex colour:** blended from material to spectral with the same `w`.
   - **Fog:** blended linearly with `morph_time`.
   - **Placed objects:** each one with a spectral offset moves the same way
     (§6.1).
3. **End** (`morph_time == 1000`):
   - positions are set exactly;
   - face normals and BSP spheres are swapped for their spectral copies;
   - `morph_type` flips.
4. **Back colour:** the clear colour blends linearly with `morph_time`.

That is the whole visible "distortion": geometry morph plus colour and fog
blend. The remaster's two hooks for an extra screen effect are empty
functions in this build.

### 5.4 Health and the unit name (CONFIRMED)

The shift is also gated by Raziel's health (`notes/player-health.md`):
- Returning to material needs full spectral health (`100000`), with the
  player at a planar portal. A planar portal is a `portal` or `wportal`
  placed object: within 450 units horizontally and 63 vertically.
- Material health drains at 2 per 60 Hz tick and forces the shift to
  spectral when the material bar empties.

**The unit name matters.** A unit whose name starts with `under` freezes
health at `100` and forces the realm to spectral: it loads already settled in
the spectral realm, so its morph list's spectral positions are the ones in
play. The player can never return to material there.

**For a level editor:**
- A new or renamed unit must not start with `under` unless it is meant to be
  an underworld (spectral-only) unit.
- A unit meant for the material realm needs a reachable `portal` or
  `wportal` placed object for the return. These are the only objects whose
  class flags carry the planar-portal bit `0x1000000`.

## 6. Placed objects (`0x4C` bytes, CONFIRMED)

Evidence: `docs/notes/level-geometry.md` §2, `docs/notes/placed-flags.md`,
`docs/notes/object-types.md`, `docs/notes/realm-morph.md` §5.

| Offset | Meaning | Class |
|---|---|---|
| `0x00` | name, 12 bytes NUL-padded (`raziel`, `portal`, `hunter`, ...). It loads `\kain2\object\<name>\<name>.pcm` and the `.sra` animation list | CONFIRMED |
| `0x0C` | always `0` | CONFIRMED |
| `0x10` | small ordinal | INFERRED |
| `0x14` | per-unit instance serial | INFERRED |
| `0x18` | 3 × `i16` **rotation** about x, y, z, 4096 units per turn; the third (`0x1C`) is the facing. Copied to the live object when it is created (`docs/notes/object-rotation-field.md`) | CONFIRMED |
| `0x20` | 3 × `i16` **position** x, y, z | CONFIRMED |
| `0x26` | `u16` per-name code ("archetype") | INFERRED |
| `0x28` | `u32`: low 16 = instance id, high 16 = type (0..1376, an enum) | CONFIRMED split |
| `0x2C` | flags: always a single bit (`0x8`, `0x20`, `0x80`, `0x8000`, `0x10000` = campath) | CONFIRMED values |
| `0x30` | pointer to the **per-instance parameter list**, or 0: `u16 command, u16 count, count × i32`, ended by command `0`. On all 6142 shipped records it is null (5413) or such a list (729). Monsters read their initial behaviour, sense radius, vision cone, allowed zones and soul drop from it (`docs/notes/monster-params.md`) | CONFIRMED |
| `0x38` | pointer to a sub-object block | CONFIRMED shape |
| `0x44` | 3 × `i16` **spectral offset** (§6.1) | CONFIRMED |
| `0x1E` / `0x40` | `u8` light group in the material / spectral list (`notes/object-lighting.md`) | CONFIRMED |

The engine decodes the rotation (`--level-objects` prints `rot=x,y,z`) but does
not turn the drawn models with it yet. The player is placed at the unit's `raziel` record when it arrives (this engine's rule,
`docs/notes/unit-warp.md`; the original's arrival point for portals is
UNKNOWN), so give a playable unit one. The `0x30`/`0x38` pointers must be in the relocation directory (§2).

### 6.1 Object distortion between realms

- In the spectral realm an object sits at `position + offset`. During the
  shift it moves with the same `w` as the vertices:
  `pos = intro + (offset·w >> 12)`.
- 177 records in the archive use it: torches, eggs, monsters, portals,
  markers, and so on.
- **The morph only runs in a unit that has a morph list.** An object offset in
  a unit with no morph list never moves.
- **Sticky skip.** Once an object has moved by itself (it walked, was pushed
  or was linked to another object), the morph never touches it again.
- An object created while the world is spectral starts at
  `position + offset`.
- Use the offset to keep a torch on a wall that moves, or to place something
  that should only be reachable in one realm.

## 7. Links between units (CONFIRMED)

Evidence: `docs/notes/level-transitions.md`,
`docs/notes/warp-level-selection.md`.

- The link table sits between header slots `0x34` and `0x35`. Its records are
  40 bytes:
  - five `i32` (a "prelude" `1, own, 18, own, unit`: `own` is this end's
    connection number, which the partner's link names after the comma, and
    `unit` is the **target unit's own id** (header slot `0x3E`; 875 of 875
    released links agree);
  - a 12-byte name `"<target unit>,<number>"`;
  - two `u32` (UNKNOWN; copy them).
- An ordinary portal's destination is the **target name string** in the link
  data. Unit names compare **case-insensitively**.
- Warp gates are different. They choose from a fixed 14-name table in the
  executable (`under3 … chrono17`), so you cannot add a warp destination
  through level data.
- Links work in both directions: the unit you go to has a matching record back
  with the same connection id.
- The way through is not a placed object. Each link belongs to a **doorway** in
  the room record, with an opening and invisible trigger faces that point at the
  link record (`docs/notes/unit-doorways.md`). A link without a doorway exists
  in the table only: nobody can walk through it.

## 8. Checklist for a valid unit

A tool should check all of these before writing a unit:

1. The directory lists every non-zero pointer and no zero one; N and the
   padding match the data base (§2).
2. The header name pointer points at the unit's own name, and the name
   matches the file name (case-insensitive).
3. Every face index is `< vertex count`; every texture offset is `0xFFFF` or a
   multiple of 12 inside the texture span.
4. The morph list is ascending, has unique indices `< vertex count`, uses
   `home` equal to the material position, and ends with a negative index.
5. The spectral colour list holds one entry per vertex.
6. The header object count equals the room object count, and there is a
   `raziel` record.
7. Every link target names a unit that exists, and that unit links back with
   the same connection id.
8. The realm colours and fog are set for both realms.

This engine already fails loudly on several of these (out-of-range arrays,
morph vertices, faces). Use `--level-structure` and `--level-geometry` on the
result.

## 9. Adding or restoring units

- **Cut units.** The archive holds units the shipped game never links to.
  With case-insensitive names, `--level-reach` finds only `push1` with no
  inbound link (`warp-level-selection.md`). To restore one:
  1. add a link record to a reachable neighbour and a matching record back in
     the restored unit (§7);
  2. make sure every object it names exists in `OBJECT/`.
- **Which cut levels are broken, and where:** `docs/level-editor.md` §4, from
  `--level-check`.
- **New units.**
  - Option 1: write a loose file at `\kain2\area\<family>\bin\<unit>.pcm`.
    The read queue falls back to loose files after the archive (CONFIRMED
    order; that a loose-only unit loads end to end is INFERRED and untested).
  - Option 2: add an entry to `BIGFILE.DAT`, which needs the UNKNOWN name hash.
- This engine loads a unit from `BIGFILE.DAT` first and then from the loose
  files under `AREA` and `AREA_E3` beside it (`notes/loose-levels.md`).
- **The Lost Levels and the 1998 demo.** 89 cut units and 74 demo units ship as
  loose files in this same format, with 51 models of their own. They are the
  museum's levels. Read them like any archived unit.
- **Materials are shared by all levels.** The page number in a texture word is
  global over `TEXTURES.BIG`, `MOVIES.BIG`, `BONUS.BIG` and `E3.BIG`
  (`notes/loose-levels.md` §2). A face of any unit can use a page of any other,
  so reusing a cut level's material in a released level only means writing its
  page number and UVs.

## 10. Still UNKNOWN (worth a probe before a full editor)

- The archive name-hash algorithm.
- The face attribute words, the room's 8-byte array, the `0x3C`-byte header
  records, and the nodes of the trees of the terrain groups. A tool can rebuild
  those trees only once the nodes are decoded. Until then, added faces
  work in this engine, which reads the face array and not the BSP, but not in
  the original.
- The two tail words of a link record.
- The placed record's `0x10`, `0x14`, `0x26` fields, the sub-object block, and
  the roles of several parameter commands (`docs/notes/monster-params.md` §5).
