# Raziel's health and the realm shift

Status: the per-frame update and the shift gates are **CONFIRMED** from the
binary's player health update and the two shift routines. Damage, death and
the upgrade pick-ups are not reproduced. Engine: `src/engine/player_health.rs`.

## 1. One value, two bars (CONFIRMED)

A single integer holds Raziel's health (soul energy). The game also keeps:
- the player's realm: `1` material, `2` spectral;
- an **upgrade count**, `1` in a new game.

| Realm | Range | Full | Bar shown |
|---|---|---|---|
| spectral | `0..=100000` | `100000` | `value` of `100000` |
| material | `100000..=(upgrades+1)*100000` | `200000` with one upgrade | `value - 100000` of `upgrades*100000` |

When a new game starts in spectral, health is `100000`. When it starts in
material, health is `200000`.

## 2. Per-frame update (CONFIRMED)

The update runs once per frame. It is skipped while a **pause** is non-zero;
during the skip, the pause counts down by the time multiplier. The rates come
from Raziel's player data block, at runtime offsets and their `RAZIEL` file
offsets (runtime − `0x1C`):

| Field | Runtime | File | Value |
|---|---|---|---|
| material rate per frame | `+0x4C` | `+0x30` | `-5` |
| spectral rate per frame | `+0x4E` | `+0x32` | `10` |
| pause after a forced shift (×`0x1E000` time units) | `+0x52` | `+0x36` | `2` |

Each step is `rate * t >> 12`, truncated toward zero. At 60 Hz
(`t = 0x800`) that is −2 per tick in material and +5 in spectral.

- **Material:**
  - health += −5 per frame. The drain is skipped when health is full while
    a particular player-linked object is set (which object is UNKNOWN).
  - When an instance field (`+0x1C8`) is set, an extra damage call with
    `0xA000` runs first. Its cause (water or sunlight?) is UNKNOWN; not
    reproduced.
  - If health is now below `100000`, the shift to spectral is **forced** and
    the pause becomes `2 * 0x1E000` (120 ticks).
  - Between `100000` and `150000` a timed effect repeats (INFERRED: the
    low-health warning sound and vibration); not reproduced.
- **Spectral:**
  - Below `0x20E` (526) health *drains* by the spectral rate (the dying
    range). Below `0x20D` the player is forced into a dying state (clip
    `214`), and below `0` the death and respawn path runs (health `50000`).
    Only damage can reach this range, and damage is not reproduced.
  - Below `100000` it **regenerates** by +10 per frame.
  - Otherwise it is clamped to `100000`. The last regeneration step can
    overshoot by up to 4 for one frame, before the clamp.

## 3. Shift gates (CONFIRMED)

- **Material → spectral** (always allowed unless a global lock is set):
  - from full material health, the new health is `100000` (full spectral);
  - otherwise it is `0x14586` (83334).
- **Spectral → material:**
  - only at exactly `100000`, or with a cheat flag;
  - the new health is `(upgrades+1)*100000`, full material.
  - The player must also stand at a **planar portal** (§3a).

### 3a. The planar portal (CONFIRMED, position source INFERRED)

**The ability gate.** The player's ability query masks the shift ability (bit
`0x1000000`) with a check that is always true in material. In spectral it is
true only when health is `100000` (or the cheat flag is set) **and** a
"portal" bit is set. With the alternative ability bit `0x40` of the
progress-flag word, a second bit set by a script message is used instead; not
reproduced.

**When the portal bit is set.** It is cleared every frame (message
`0x200000`). The per-frame proximity query then sends one record per nearby
instance (message `0x200001`), and the bit is set when all of these hold:
- the instance's **object class flags** (file `+0x2C`, runtime `+0x48`) have
  bit `0x1000000`;
- the instance is not disabled (instance flags `+0x24` bit `0x800`);
- `morph_type != 0`: the world is spectral, or a morph started from
  spectral. The global sits next to `morph_time`, is flipped when a morph
  completes, and is saved per unit. An earlier revision of this note read it
  as a save-progress flag; that was wrong;
- the player is in spectral;
- the record's approximate horizontal distance is below `0x1C2` (450). The
  distance is `(30 * max + 12 * min) >> 5` of `|dx|, |dy|`;
- the record's height difference is within `-63..=63`.

**Which objects.** A census of every object container in `BIGFILE.DAT` finds
the bit on exactly **`portal`** (`0x3040004`) and **`wportal`** (`0x3040000`).

**In the engine.** `FrameState::player_at_planar_portal`:
- matches live objects by those two names, case-insensitively;
- uses their live positions. The original measures to the instance's
  collision/bone point (INFERRED close to the position).

Measured on `add1` (portal at `-2884,1,797`), `--player-pos -2884,100,797`,
`shift:1,action:120,shift:1`:
- the return succeeds, with `health=199842` after 79 material ticks;
- 800 units away it is refused.

## 4. Units named `under*` (CONFIRMED)

At creation, and on the unit's load message, a unit whose name starts with
`under` leaves a global flag clear:
- the health update is skipped entirely, and health is set to `100`;
- the realm is forced to spectral.

The return to material is therefore never allowed there.

**The world realm** follows the player's. At creation the original aligns
them: a material world (`morph_type == 0`) makes the player material, a
spectral one makes him spectral. For the `under*` units the engine therefore
starts **settled in spectral**, player and world alike
(`Realm::settled_spectral`). That world part is INFERRED from that alignment
together with the forced player realm.
- `under1` has no morph vertices; `under2`, `under3` and `under4` have 130,
  53 and 142. Those vertices now start at their spectral positions.
- The no-input digests of `under1` (`ede39c540a10ee39`) and `under2`
  (`da7dc48389b18ac1`) do not change.

## 5. In the engine

- `FrameState` owns a `Health`.
- In stage 9:
  - the `Shift` press is honoured only when `can_shift_from(plane)`, then
    `shifted_from(plane)` applies the new value;
  - `tick(plane)` runs the per-frame update, and a forced shift calls
    `Realm::request_shift`.
- Health is global: `enter_unit` keeps it. It re-initialises only between an
  `under*` unit and another one.
- The `realm` diagnostic line after `--input-script` ends with `health=N`.
- Measured on `cathy28`: `forward:150,shift:1,forward:200` over 400 ticks.
  The shift comes from a material bar that is no longer full, so it gives
  83334, and 250 spectral ticks then give `health=84584`.
- No-input digests are unchanged. Health is not folded into the state hash.

## 6. Not reproduced / UNKNOWN

- The planar portal's script-message alternative (ability bit `0x40`), the
  disabled-instance test and the exact measuring point.
- Damage, the dying state, death and respawn, soul pick-ups (which add
  health), health upgrades, and the low-health warning.
- The health HUD.
