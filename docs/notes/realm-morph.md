# realm-morph - the material/spectral plane shift

**Status:** implemented (`src/engine/realm.rs`, reader in `src/level.rs`).
Evidence class per claim: **CONFIRMED** (binary and real level bytes agree),
**INFERRED** (one side only), **UNKNOWN**. Behaviour notes only: role names,
file field offsets and constants. No addresses, no decompiled text, no game
bytes. The Ghidra pass used the existing read-only `sr1.dll` project; its
output stayed in scratch.

## Why the realm-diff probe found no flag

`docs/notes/realm-diff.md` looked for a realm bit in the placed records and in
live memory. The answer is static: the shift is not a per-object flag but two
16-bit globals of the morph module, read by the terrain, fog, background,
instance and music code:

- `morph_time`, `0..=1000`; `1000` means settled;
- `morph_type`, the realm the **current** morph started from (`0` material,
  `1` spectral). It flips only when a morph completes.

The spectral geometry itself is authored in every unit, which is why no placed
record names a realm.

## 1. File data (CONFIRMED on all 89 units)

The room record behind header slot `0x00` continues past the fields
`docs/notes/level-geometry.md` decoded:

| Room field | Meaning |
|---|---|
| `+0x3C` | data-base-relative offset of the **morph list**, `0` = none |
| `+0x40` | offset of the **spectral colour list**, one `u16` `rgb15` per room vertex, `0` = none |

A morph record is 14 bytes, seven `i16`: `dx, dy, dz, vertex, hx, hy, hz`. A
negative `vertex` ends the list. Corpus check: 51 of 89 units morph, 11,386
records; in **every** record `(hx, hy, hz)` equals the material position of the
room vertex it names; no index is out of range, none repeats, all ascend.
`UNDRCT25` carries null pointers. The spectral position is `home + delta`.

The trailing vertex triple left UNKNOWN in `level-geometry.md` is now read in
part: vertex `+6` is the material `rgb15` and the next three bytes are the lit
`r, g, b` copy of it (each channel close to `channel << 3` in the sampled units).

The level header holds the realm colours:

| Level field | Meaning |
|---|---|
| `+0x3C` | material back colour `r, g, b, pad` |
| `+0x40` | spectral back colour `r, g, b, pad` |
| `+0x44` | material fog `u16 far, u16 near` |
| `+0x48` | spectral fog `u16 far, u16 near` |
| `+0x4C` | water fog `far, near` (not used here) |

Sample: `cathy` units are black in material and `0, 0x28, 0x3C` in spectral.

## 2. The morph step (CONFIRMED in the binary)

The frame coordinator calls the morph continue routine **before** the per-unit
`Processing unit %s` pass, and only when an instant shift is pending or
`morph_time < 1000`. The engine runs it at the head of stage 3.

1. `morph_time += (timeMult * 1000) / 0x32000` (unsigned), then clamp to `1000`
   (or jump to `1000` when instant). `timeMult` is `0x1000` per `1/30 s`
   frame (`frames << 12`, with `ms = frames * 1000 / 30`), so a shift lasts 50
   frames = **1.667 s**; at the engine's 60 Hz it is `+10` per tick, 100 ticks.
2. For every loaded unit with a morph list:
   - **mid-morph**, `t = (float) morph_time`: cubic ease
     `k = (int)(2t)`, `e = k^3 / 2000000` when `t <= 500.0`, otherwise
     `k = (int)(2(1000 - t))`, `e = 1000 - k^3 / 2000000`. The weight is
     `w = (int)(e * 4096.0 / 1000.0)` towards spectral, or
     `w = (int)((1000.0 - e) * 4096.0 / 1000.0)` on the way back;
     every record sets `vertex = home + (delta * w >> 12)` (16-bit);
   - **final step** (`morph_time == 1000`): positions are set exactly
     (`home + delta` or `home`), the face normal indices are swapped with the
     room's `+0x4C` list, the BSP bounding spheres are swapped with their
     spectral copies, and the vertex colours are set to the end colour.
3. Fog per unit, linear: `m = (morph_time << 12) / 1000`, `m = 0x1000 - m`
   when leaving material; `fog = spectral + (material - spectral) * m / 0x1000`.
4. After the units, `morph_time == 1000` flips `morph_type`, clears the instant
   flag and updates the instances' realm flags.

Vertex colours use the same `w`: the start colour is
`(rgb15 channel << 3) * light_scale >> 12` (`light_scale = 0x1000` unless the
unit has time-of-day lighting, `daytime.md`) and the end colour is the spectral
`rgb15 channel << 3`; `c = start + ((end - start) * w >> 12)`.

The background colour is blended every frame by the render path with the GTE
two-term blend: `w = (morph_time << 12) / 1000` (`0x1000 - w` when leaving
spectral), `c = (spectral * w >> 12) + (material * (0x1000 - w) >> 12)`.
Settled, it is simply the current realm's colour.

**What is shown runs behind it (CONFIRMED).** Each loaded unit keeps a colour of its own, which starts as its
material one. In every frame in which Raziel is in the unit it becomes `(goal >> 3) + (now * 7 >> 3)`, part by part,
and the goal itself if all three parts are then less than 5 from it. This is the colour of the empty
picture and also the one the fog fades to.

- In a change of realm the goal moves so little in a frame that the colour is always at it.
- After a jump it takes about a second. So it is when he comes into a unit in the spectral realm.
  Because both terms are rounded down, a part that rises then stops 7 or more short: the `0, 40, 60` of the
  `cathy` units, coming from black, stays at `0, 33, 49`. A part that falls arrives.

The remaster's two hooks a modern renderer could have used (a per-frame morph
amount and a screen effect) are **empty functions** in this build: the visible
"distortion" is the geometry morph, the colour/fog blend and nothing else.

## 3. Who starts a shift (CONFIRMED)

The player's realm (material/spectral) and the spectral health are separate
from the morph globals:

- **to spectral**: allowed from material (unless a global lock bit is set);
  the player realm becomes spectral and, if `morph_type == 0`, the morph starts
  (`morph_time = 0` unless instant);
- **to material**: allowed from spectral only with full spectral health
  (`100000`) or the instant flag; if `morph_type != 0` the morph starts.

Because `morph_type` flips only at the end, a second request mid-morph flips
the player realm but does not restart the world; the engine keeps that.

## 4. What the engine does

| Piece | Where | Notes |
|---|---|---|
| Reader | `level::room_morph` via `read_entry_world` | errors on an out-of-room vertex or a list running off the data |
| State and arithmetic | `engine::realm::Realm` | integer/`f32` steps as above; tests pin the curve, the 100-tick timeline and the colours |
| Step | stage 3 | rebuilds the room collision from the morphed vertices every step, like the original's in-place vertex list |
| Request | stage 9, `Shift` button (`shift` in `--input-script`) | In player mode `Tab` opens the ring of the [glyphs](glyphs.md), and the action button shifts from there |
| Render | `SceneAssets::apply_realm` | moves every render copy of a morphed vertex and takes the blended back colour and fog; the clear colour is the blended back colour |
| Vertex colour | `engine::realm::vertex_color` via `scene::morph_room` | per-vertex `Unorm8x4` at offset 20, multiplied into the lit texture. The material side is the scaled material colour and the level carries no light-scale field, so `scale` is always `realm::ONE` |
| Fog | `engine::realm::fog` via `RenderScene::fog_params` | linear distance fog toward the back colour; depth is clip-space `w`, `near`/`far` are level units scaled by `SceneTransform.scale` |
| Diagnostic | `realm ...` line after `--input-script` runs | player plane, world plane, `morph_time`, weight, fog, back colour |

Measured on `cathy28` (322 morph records): `shift:1,forward:99` ends mid-morph
at `morph_time=990`; `shift:1,forward:100` settles spectral with back colour
`0,40,60`; a second shift 150 ticks later returns through `morph_time=250,
weight=3842` (the reversed ease) and settles material after 100 more ticks.
The documented digests do not change without a shift: `under1` 60 ticks
`ede39c540a10ee39`, `cathy28` 60 ticks `3e8293c0e38afac1`.

## 5. Placed objects (CONFIRMED)

The placed record (`0x4C` bytes) carries the spectral offset as three `i16` at
`+0x44, +0x46, +0x48`. Census over the 371 units of the archive: 177 records
have a non-zero offset (torches, eggs, monsters, portals, markers, ...).

- **Morph step.** In the same per-unit step as the room vertices (so only in a
  unit with a morph list), every instance whose intro has a non-zero offset is
  set to `intro + (offset * w >> 12)` (16-bit), with the vertex weight `w`.
- **Sticky skip.** An instance is skipped once it has moved by itself: applying
  a non-zero motion or linking it to another instance sets a flag that is never
  cleared. The engine detects the same fact by comparing the live position with
  the last one the morph assigned (`RealmAnchor`).
- **Coming back.** A thing from memory or a saved game keeps its anchor only where the
  realm alone could have put it, in either realm. Elsewhere it had moved by itself: it
  keeps its saved place.
- **Creation.** An instance created while `morph_type == 1` starts at
  `intro + offset`.
- The player is bound before the realm exists and is never anchored; it moves
  on its first ticks, so the original skips it too (INFERRED).

Measured after `shift:1,forward:100`: `fill1` and `add1` move 5 objects each,
`out1` 2, `aluka2` 1; in `aluka3` both actors had already walked
(an invented patrol, since removed), so the morph leaves them (`displaced=2`).

**Whom one sees.** Monsters, souls and some objects are only there in their realm. They come and go during the
change (`particles.md` §18).

## 6. Not reproduced / UNKNOWN

- **Health gate.** Now modelled (`player-health.md`): the return to material
  needs full spectral health, and material health running out forces the shift.
  The planar-portal requirement is modelled too (`player-health.md` §3a).
- **Vertex colours and fog are drawn.** The engine shader multiplies the texture
  by twice the per-vertex `rgb15` colour (`engine-render.md`) and applies linear
  distance fog.
  A room without colour lists draws white and a unit without a usable fog range
  draws no fog, so nothing changes there. The material side is the scaled
  material colour; the level has no light-scale field, so the scale is always
  `realm::ONE` (CONFIRMED: the original multiplies by a unit light scale, but
  no such field is read here).
- **There is no other blue light.** Earlier notes named a "spectral blue light" that was not drawn. It is the second
  colour of each vertex, with the spectral lights of the objects (`object-lighting.md`), and both are drawn.
- **The remaster's dense models** of `doorh`, `alkwnd`, `sgwindw`, `stngls`, `nodoora` and `nodoorb` have a light of their own instead of the level's.
  In the spectral realm its red, green and blue are multiplied by 0.2, 1 and 1.5 (by 0.3, 1.5 and 2.25 for `sgwindw`, by 1 for `stngls`).
  The engine draws the models of the archive, and with those the original does not do it.
- **Normals and BSP spheres** are swapped by the original at the end of a
  morph; this engine derives collision from triangles and does not use either.
- **Instances** are now reproduced (section 5). The original also moves the
  instances linked to a moved one; the engine has no instance links.
- **VM objects, texture animations, music cross-fade and the shift sound** run
  from the same module and are not reproduced.
- **Group worlds** (`--group`) merge rooms and do not morph.
