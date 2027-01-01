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
  - Between `100000` and `150000` his heart beats (CONFIRMED): the pad vibrates
    (`pad.md` §5). The next beat comes after `health - 100000` units, at least
    `18750`, at 1000 a frame; a hit takes off what it costs. It also sends a ring
    of light down him (`particles.md` §15).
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

### 3b. Damage, dying and death (CONFIRMED)

**A hit** (the player's hit state on message `0x100001`) carries a damage
value at the hit record's `+0x14`, fixed point with `0x1000` per unit.
- It is applied only when all of these hold:
  - no pause is running;
  - an invulnerability flag of the player is clear;
  - health is above `0x20D`.
- It removes `damage * 20000 >> 12`: one unit is 20000, a fifth of a bar.
  The same amount is subtracted from a second accumulator (INFERRED: the
  HUD's trailing bar).
- It starts a pause of `+0x50` (1) × `0x1E000` time units: 60 ticks with no
  further hit and no regeneration.
- What it does to him besides: §3c.
- In material it also restarts an effect object (INFERRED: the material-bar
  flash).

### 3c. He reels (CONFIRMED)

A blow that counts sends his whole body to the hit state, out of nearly
everything else: idle, walk, attack, jump, glide, aiming, sucking in a soul.

- He plays clip 56 for damage above `0x1000`, else 125: once, with 2 frames of
  interpolation. The next clip comes in with 3.
- He turns to what struck him, `0x100` in a frame. A bolt counts as itself, not
  as who threw it.
- The root travel of the clip carries him: 269 back in clip 125, nothing in 56. The
  push that comes with the blow is not used on him, only on monsters.
- His velocity is cleared and gravity is `-16`. In the air he falls from there,
  and the fall state takes over.
- The stick and the buttons to attack and to use do nothing. The crouch button
  ends it.
- Holding on to a wall he lets go of it.

What does not send him there:

| Doing | A blow |
|---|---|
| finishing a monster, or a power of a glyph | does nothing |
| using an object, holding a block | waits until he is done |
| in the water | only takes health |

In the engine it is `frame::flinch`. Ours: picking up a weapon also makes the blow
wait, at a ledge it only takes health, and nobody reels while a script holds him.

### 3d. Damage from around him

**Environmental damage** (message `0x40006`, and every frame in material while
a per-instance pointer at `+0x1C8` is set, with amount `0xA000`):
- in material it adds `rate(-5) * t * (amount >> 12) >> 12`;
- in spectral it subtracts the spectral rate scaled the same way, outside the
  pause and at health above `0x20D`.
- `Health::environment` models it. Nothing in the engine calls it yet: the
  `+0x1C8` source is UNKNOWN.

**Dying.** Below `0x20E`, spectral health drains at 5 per tick.
- The first time it drops below `0x20D`:
  - the dying flag is set;
  - health is set to `0x20D`;
  - the idle state restarts with clip `0xD6` (214), 3 interpolation frames.
- The flag clears when the follow-up clip `0xD7` (215) ends. The engine
  clears it at death instead (INFERRED close: 214 then 215 last about as long
  as the 106-tick drain).

**Death** happens when health goes below `0`:
- health becomes `50000`;
- the world realm is set to spectral (`morph_type = 1`);
- two player flags request the respawn;
- four sounds play where he is (`sounds.md` §5). There is no other effect.

A script does the same at once, in any realm, with `player.6E`.

**In the engine:**
- `Health::hit`, `Health::tick`, which returns `HealthEvent::Dying` or
  `HealthEvent::Died`, and `FrameState::hit_player`.
- The dying clip is reported by `FrameState::player_clip`.
- Monsters hit him (`monster-combat.md` §7).

### 3c. Where he wakes (CONFIRMED)

It is always `under1`, before the Elder God, at the `raziel` of that unit: the place
where a new game begins. There is no checkpoint.
- The game stands still. The other units go away, snow and rain stop.
- The last picture turns and burns out until `under1` is there, for 66 steps of a
  clock at least. That clock has 30 steps in a second: 2.2 s.
- Each time the screen is drawn:
  - the last picture is drawn as it is;
  - it is drawn again over that, turned clockwise and grown, with `16 / 255` of its
    colours added. `t` ms after his death the turn is `t / 4096` of half a turn
    and the size `1 + t / 8192`. The shape of the screen is not corrected, and
    corners that it does not reach get nothing;
  - what is on the screen now is the last picture of the next time.
- So the light parts are white long before the end, and black stays black.
- He stands at the start and the picture comes out of black in 32 frames.
- He keeps his abilities and has the `50000` of health.
- The scripts of `under1` do the rest. After the first death (`game.9B == 15`) the Elder
  God speaks to him about it, once. The warp gate behind takes him back.

**In the engine** (`engine::frame::death`):
- `take_crossing` gives a `Doorway` with `home`, once he is away; `Region::cross` loads
  `under1` and `FrameState::wake` puts him there. The unit where he died is kept as
  any other that he leaves.
- The way he looks is that of the `raziel` record (INFERRED).
- `engine::turning` turns the picture, once for each tick, for 132 ticks. The original
  does it once for each picture it shows, so its speed of burning out is that of
  the screen: ours is that of 60 in a second.
- The display is part of the picture that turns, and the scaling is smooth (INFERRED).
- What dying changes is done at the end, when nothing of it is seen. The game cannot
  be paused meanwhile (ours).
- Without `under1` in the archive he wakes where he died.

## 4. Units named `under*` (CONFIRMED)

At creation, and on the unit's load message, a unit whose name starts with
`under` leaves a global flag clear:
- the health update is skipped entirely, and health is set to `100`;
- the realm is forced to spectral.

The return to material is therefore never allowed there.

The flag is set by the first soul he eats, wherever that is, or at the start when
the game begins in any other unit. Until then his health stays at `100` in the
next units too.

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
- Health is global: entering a unit keeps it, frozen or not.
- The `realm` diagnostic line after `--input-script` ends with `health=N`.
- Measured on `cathy28`: `forward:150,shift:1,forward:200` over 400 ticks.
  The shift comes from a material bar that is no longer full, so it gives
  83334, and 250 spectral ticks then give `health=84584`.
- No-input digests are unchanged. Health is not folded into the state hash.

## 5b. What he picks up (CONFIRMED)

An object whose physical record (`+0x1C`, marker `0xB00B`) has family 5 is taken
by walking up to it: its kind is at `+8`, its amount at `+0xA` and its reach at
`+0xC`. It counts from his position or his bones 1 and 18.

| Kind | Objects | What it does |
|---|---|---|
| 1 | `healthu` (15 levels), `healths` | a fifth of one more material bar: at 5, 10 and 15 pieces the bar is added and he is full |
| 2 | `saggot` (1), `saggots` (5), `eaggot` (1), `eaggots` (4) | so much energy for the glyphs, up to its most |
| 3 | `gstone`, `gforce`, `gfire`, `gsnlght`, `gwater`, `gsound`, `soulb` | the glyph or reaver itself |
| 4 | `fkefrce` | nothing of its own |
| 5 | `eaggotu` | more room for energy |
| 6 | `healthr` (`pillars1`, `aluka47`), `mealthr` (`chrono1`) | full health; it stays |
| 7 | `eaggotr` | full energy; it stays |

`tools/py/pickup_census.py` lists them. `pickups.rs` does them all, from his feet and bone 1.

- **A glyph** (kind 3) carries both halves in its amount: the low byte shifted left by
  17 are its ability bits, and the high byte is how much more energy he has room for.
  He is full of energy then. One that he already has gives nothing, but goes away.
- The most energy is 52. Before his first glyph he has room for none, and leaves the
  `saggot` where it is, as he does when he is full.
- Kinds 1 to 5 go away when he takes them; 6 and 7 stay.
- While he has none of the glyphs (ability bits 18 to 23), the things of kind 2 are taken away
  as they appear.
- He takes nothing while the world morphs, nor below 100100 of health in the material
  realm or 100 in the spectral one. During a scene he does.

| Glyph | Level | Ability bit | Room |
|---|---|---:|---:|
| `gforce` | `out15` | 18 | 2 |
| `gstone` | `stone11` | 19 | 2 |
| `gsound` | `soundg5` | 20 | 4 |
| `gwater` | `tower8` | 21 | 6 |
| `gfire` | `fire4` | 22 | 8 |
| `gsnlght` | `sunrm1` | 23 | 10 |

The level's script makes the glyph appear when its puzzle is solved, asks for the bit
(`player.89`) and then plays the scene in which it goes into him. The flash in the
colour of the glyph is for the light of a pad. What the glyphs do is in
[glyphs](glyphs.md).

**What monsters leave.** Levels place `eaggot` and `eaggots` too. A monster leaves one at its bone 1, one
time in four: when its number from 0 to 99, a new one each second, is under 25. One in five of these
is an `eaggots`. It happens when
- a `sluagh` or a `vwraith` loses its last health, the first time;
- a human lies dead;
- the soul of a dead body is eaten.

It is of the realm of the monster. It falls, 10 a frame faster each frame. It comes bit by bit in 64 frames, is there for
10 s and fades in the last one. He takes it from 300. In the engine: `frame/maggots.rs`.

- A body that its level placed dead leaves none as it appears (ours: not followed in the original).
- It begins at the rest height of bone 1, not where the clip has it.

**`train2`**: its way out opens when he is full. The first soul leaves him at
40100, and 10 a frame then need 200 s. The `saggot` there does not help.

## 5c. The health on the screen (CONFIRMED)

A spiral of light, in the lower right corner. `src/engine/spiral.rs` has its shape
and `src/engine/display.rs` draws it. Points are 1/240 of the height, in both
directions.

| Fact | Value |
|---|---|
| Middle | 40 points from the right side, 200 from the top |
| Band | 64 pieces. The radius begins at 2 points and grows 1088/4096 with each. The band reaches 1.75 points to each side. It ends in a point |
| Turn | 128/4096 of a turn for each piece; 32 more for each bar after the first (up to 224), 4 for each frame |
| Spectral realm | it has corners: straight sides of 6 pieces. The side grows or shrinks by one piece a frame when he shifts. Only then the new bar shows |
| Value | the pieces up to `value / (full / 64)` are lit, the next one in part |
| Colours, lit | (105,127,126), (93,112,110), (78,96,93), (93,112,110), 4 pieces each, edges (11,24,36). They move one piece a frame |
| Colours, spectral and not full | green (0,127,0), (0,112,0), (0,95,0), edges (0,34,0). They stand still |
| Colours, empty | (10,21,0) material, (5,10,0) spectral |
| Light behind it | 16 sides, from (0,32,0) in the middle to nothing. Radius 1.8 times (half its width * 320/512 + 2). Not in the spectral realm unless it is full |
| Drawing | colours count double and are added; the band hides 58/255 of the picture |

A script hides it with `game.4A(11, n)`, n < 0, and shows it with n > 0. A new
game begins with it hidden, until the opening scene of `under1` ends. It stays in
a pause.

Not done: with more than one bar, the original goes back to the shape of one while
a shift to the material realm runs.

## 6. Not reproduced / UNKNOWN

- The planar portal's script-message alternative (ability bit `0x40`), the
  disabled-instance test and the exact measuring point.
- The `+0x1C8` environmental source.
- The sound of a low bar.
