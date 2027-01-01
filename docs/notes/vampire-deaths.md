# Vampires killed by the world

A vampire with no health is only stunned (`monster-combat.md` §8). It dies when
the world reaches it, usually after Raziel throws it (`vampire-grab.md`). This
note covers what each monster fears, the death that follows, and the water, the
sun and the fire that bring it. Read from the PC binary; the names are those of KAIN2
(`MON_CheckEnvironment`, `MON_DefaultMessageHandler`, `MON_GeneralDeath`).

## 1. What each monster fears (CONFIRMED)

Each variant has these bytes:

| Offset | Byte |
|---|---|
| `+0x38` | sun |
| `+0x39` | fire |
| `+0x3A` | water |
| `+0x3B` | impaling |
| `+0x3C` | the glyph of sound ([glyphs](glyphs.md)) |

The census prints them (`vulns=sun/fire/water/impale`).

| Monster | Sun | Fire | Water | Impaling |
|---|---|---|---|---|
| `skinner`, `morlock`, `ronin`, `wallcr` (variant 0, the fledglings) | 2 | 2 | 3 | 2 |
| the same (variants 1 and 2, the adults) | 0 | 2 | 3 | 2 |
| `aluka` | 2 | 2 | 0 | 2 |
| `hunter`, `vlgra`/`b`/`c`, `wrshp` (humans) | 0 | 2 | 2 | 0 |
| `sluagh`, `vwraith`, `soul`, the bosses, `kain` | 0 | 0 | 0 | 0 |

## 2. The message (CONFIRMED)

The world posts `0x100000C` with `0x10` (water), `0x20` (fire) or `0x40` (sun).

- A thrown monster (state 11) ignores it only until the entry of that state has
  run. After that the world reaches it in flight: fire and sun as in §3b, and the water
  kills it at once, also one that is already in flames.
- Fire is ignored in the water.
- By the monster's byte for that cause:
  - 0: nothing;
  - 1: state 17, whose entry and state are empty;
  - 2 or 3: state 16, the general death.

## 3. The general death (CONFIRMED)

State 16's entry, for the world's causes:

| Cause | Clip | Falls over after |
|---|---|---|
| water | `AGONY` (`0x1B`) in a loop | 3000 ms |
| fire, sun | `AGONY` in a loop; a human plays `FALLOVER` (`0x24`) at once | 2000 ms |

- When the time has passed and the clip has come to the end of its round, it plays
  `FALLOVER` once. When that ends it is dead
  (state 23), and the dead state's entry births its soul (`souls.md`).
- A vampire's soul carries the default `0x1000`.
- In water it also makes a sound, `0x23` (`sounds.md` §5), until it is dead.
- It falls out of Raziel's hand if he held it.

## 3b. Flames, steam and the burnt body (CONFIRMED)

**In the air.** Fire or sun that reaches a body while it falls, flies, hits a wall or
lands sets it alight and leaves it in that state. It flies on in flames. When it has
landed, the general death starts.

**The flames** last 10000 ms, counted again from the general death's entry. The bones
are bytes of the monster's own record:

| What | Bones | Values |
|---|---|---|
| five glows, each along two bones (`particles.md` §5) | `+0x1D` to `+0x20`, `+0x1D` to `+0x21`, `+0x1B` to `+0x23`, `+0x1C` to `+0x24`, `+0x19` to `+0x1D` | colour `60 49 00`; half width 160, 160, 128, 128, 192 |
| five bursts of flame in every frame | `+0x1B` to `+0x1F` | two particles in each of two frames, the colour of the glow, size 48, spread 50, 4 frames |

When the time is over, the glows fade in 64 frames. Water puts the flames out.

**The steam.** A vampire that the water kills gives off steam for 12000 ms from the
death's entry: in every frame one particle (sprite 0 of `particle`, `04 04 04`, size 80,
32 frames) at each bone but the first, up to 64 away on each axis. It goes up 24 a frame
and grows by a sixteenth of its size in each one.

**The burnt body.** Once it lies dead, the body of what fire, sun or water killed is
drawn with its colours times 16/255, so it is nearly black. Of a human, only fire does
that.

## 4. The water (CONFIRMED, the point INFERRED)

The monster's additional-collide function runs `MON_CheckEnvironment` every
frame:
- not in state 29 (impaled on terrain);
- not for a model flagged `4`.

It runs the swim check, with depths 256 and 160:
- The monster is in the water while its bone 1, as its clip has it, is at or under the
  unit's water surface.
- As it goes in, it loses its way across. In the water it goes at most 20 a frame along each
  axis, and 400 out of it. Its weight is the same, so it sinks straight down, writhing, and
  goes on sinking when it is dead, until it is on the ground.
- A drowned body gets up again when no water is over it any more and its soul has not been eaten.
- In the water it posts `0x100000C` with `0x10`. It is gated by a mask that
  is not read here; it is taken to be the water byte (INFERRED).

The engine reads bone 1's rest height from the model (`MonsterMoves.pelvis`).
It checks material monsters while the world is not morphing, like Raziel's
deep water (`water.md`).

## 5. Sun and fire (CONFIRMED)

Out of the water, and while nobody holds it, the check reads the flags of the
terrain group of the ground under the monster. It looks 100 down, and 400 for a
monster in the air:
- `0x80`: water;
- `0x20`: fire;
- `0x40` or `0x10`: sun;
- `8`: shade, no sun.

The sun also needs:
- either the unit's flag `2` (`unitFlags`, file `+0xCC`, set in 47 units) or
  the group's sun bit;
- and a time of day other than night (1900). Without the
  option of day and night, the time of day is always 725 (`daytime.md`).

A monster that touches a wall gets the same message, thrown or not, if the group of the wall
has one of the bits `0x80`, `0x40` and `0x20` itself. The flag of the unit alone is not enough
for a wall.

**Objects.** A physical object of class 3 (`physical-objects.md`) does the same to
every monster by it. Its record says what, in the low byte of `+0x08`: `0x40` fire, `8`
sun, `0x10` water. It reaches half of `+0x1E` across, between the heights `+0x20` and
`+0x22` of the object over the monster.

| Object | Does | Placed in |
|---|---|---|
| `blaze`, `flameq`, `flamed`, `walfire`, `flamblk` | fire | 26 units, 1 to 5 in each |
| `mlight` | sun | `skinnr1` |
| `mwater` | water | `tower1` |

The flames of a wall torch (`flameh`) have none of the bits. They burn nobody.

**Who is in the sun.** No shipped terrain group has the fire or the water bit: the
ground only gives sun. `tools/py/deadly_ground.py` lists it, with what is under each
placed monster. The vampires placed in the sun are adults, which do not fear it
(§1). The `aluka` fear it in every variant, but they are in the water, where the
ground does not count. So only a fledgling burns: one that Raziel throws into the
light.

**Walking.** A monster does not walk onto ground whose flags it fears. It treats it as
an edge.

## 6. Impaling markers (CONFIRMED)

The spikes are `marker` records carrying the flag `0x8000` (108 in the
archive).
- In every shipped unit their tilt is 0: a spike out of a wall, facing along
  its rotation.
- A marker that holds a body loses the flag until the body is gone, so it
  takes no other.

**The aim.** A throw or a drop of a vampire (not a human) first looks for a
free marker. It measures from the monster's widest body sphere (the first of two alike), where
the clip in his grip has it: up to 480 lower than at rest. It uses each
variant's six spike values (file `+0x42`, all monsters alike):

| Value | Shipped |
|---|---|
| nearest and farthest | 640 and 3200 |
| widest turn | 300 |
| slowest and fastest across | 90 and 500 |
| fastest up | 200 |

- The marker must be between the nearest and farthest distance.
- The throw's direction must be within the widest turn of the marker.
- An upright marker (tilt within `0x80` of a quarter turn back) is fallen on
  at the slowest speed.
- Another marker must face the body within the widest turn. Then the fastest
  speed is used, and less for a marker tilted down.
- When falling to the marker needs less speed, the speed drops to that.
- The upward speed is the one that reaches the marker under the throw's
  gravity (-8 a frame). Past the fastest up, the marker is skipped.
- The body flies straight at it. An upright marker turns the body to 0;
  another turns it to face back.
- With no marker found, it looks for the first object of the level that gives fire, sun
  or water (§5), also for a monster that does not fear it. The distances and the widest
  turn are the same. It flies there at the slowest speed, or less, and is not turned.
- With nothing found, the throw is the usual one (`vampire-grab.md`).

**The impaling.** Flying, when the body lands, or hits a face of the level,
within three radii of its widest body sphere of a free marker, the sphere being where the clip
of the flight has it and the distance being reckoned without a root (`grip::about`):
- `0x100001C` puts it in state 29.
- Its bone 3, as the flight has it, goes to the marker's point, and it turns as the marker is.
  Then its own clip begins, whose bone 3 is somewhere else (an `aluka`'s is some 200 away), and
  nothing puts it back on the point.

**State 29:**
- it plays clip `0x20` on a level marker (tilt within `0x2AA`), else `0x1F`,
  once;
- when the clip ends it is dead and its soul comes out;
- without a soul, or once it is eaten, the body burns away for 4096 ms (`particles.md` §14) and the marker is freed.

## 7. In the engine

- `MonsterMoves` reads `Spikes` and where bone 3 is in each clip (`spines`) and at rest
  (`impaled_at`). `MonsterBrain::widest_sphere` and `spine` give both as it is posed.
- `grip::aim` is the aim at a marker, and `grip::aim_at` at a fire, sun or water.
- `FrameState::throw_monster` tries the unit's free markers first.
- `FrameState::impale_on_marker` runs when a flying body lands or is blocked.
- `MonsterBrain::impale` is state 29. The body goes 246 ticks after its clip
  ends, and the marker with it.
- `MonsterMoves` reads `Vulns` and the bone 1 height.
- `MonsterBrain::exposed` is the message.
- `DYING` with a cause runs §3.
- `FrameState::tick_monsters` checks the water, the ground, the walls and the objects after each
  monster's step, and `tick_flights` the faces that a thrown body hits.
- `MonsterBrain::hip` is the height of bone 1. `Flight::wades` slows a body in the water, and
  `MonsterBrain::sinks_drowned` lets a dead one sink on. `dries` says that it gets up.
- `CollisionMesh::ground` and `line_flags` give the flags of the terrain group, and
  `Exposure::of_ground` what they do. `LevelData::sunny` is the unit's flag.
- `switch_data::Hazard` is what an object does to the monsters by it.
- `MonsterBrain::bleeding` says that a body burns or steams, `engine::flames` shows it,
  and `Shine::charred` makes the body black. While it burns, `Skin::burn` and
  `Skin::darken` mark its skin (`particles.md` §16).
- Tests:
  - `the_water_kills_a_vampire_that_writhes_falls_and_gives_its_soul`;
  - `a_burning_human_falls_over_at_once_and_a_harmless_world_does_nothing`;
  - `in_flight_the_water_drowns_it_and_it_gets_up_when_the_water_goes`;
  - `in_the_water_it_goes_straight_down_and_slowly`;
  - `a_vampire_thrown_into_the_water_sinks_and_gets_up_when_it_is_gone`;
  - `a_body_caught_by_the_sun_in_flight_burns_on_and_dies_where_it_lands`;
  - `shade_keeps_the_sun_of_a_unit_away`;
  - `the_sun_and_the_fires_of_a_level_kill_its_vampires`.
- Headless, the 375 units for 20 s each with a temporary trace: the sun reached
  monsters in many units and no placed monster died of sun, fire or water.
- Tests (spikes):
  - `a_throw_toward_a_spike_is_aimed_to_fall_on_it`;
  - `a_spike_too_near_far_or_aside_is_not_aimed_at`;
  - `on_a_spike_it_dies_when_its_clip_ends_and_its_body_goes`, once its soul is eaten.
- Headless `chapel4`, with a temporary probe that stunned a `morlock` 1500 from
  a wall marker and threw it at it:
  - the throw was aimed (147 across, 87 up);
  - it hit the wall by the marker and hung there with its bone 3 at the
    marker's point;
  - clip `0x20` played and its soul came out. (Its body then went after about 4 s; now it waits
    for the soul to be eaten.)
- Headless `fill1`, with a temporary probe that put a `morlock` 400 under the
  water:
  - it writhed 3 s, fell over, lay dead after about 6.6 s, and its soul came
    out;
  - no other monster of the unit died.

- Headless, with a temporary probe that threw a vampire over the water of `cathy3`, `fill1` and
  `out5`: it drowned as its bone 1 went under, sank 22 a frame, and died on the way or on the
  bottom. In 20 s of each of the 326 units no placed monster died of water or sun. Ten die of
  fire in seven units, as they did before this.
- Headless, with a temporary probe that threw each vampire at the free markers of `chapel4`,
  `stone5`, `out1`, `add3`, `oracle16`, `cathy13` and `aluka4`: 33 throws, 23 of them impaled.

## Limits

- Impaling with a held weapon (state 7) is in `weapons.md` §6.
- The body on a marker only turns. The original tilts it too, but all its markers are level (§6).
- A monster without a soul to give fades at once in the original. That is one whose soul was
  sucked out while it lived, which is not done yet (`souls.md`).
