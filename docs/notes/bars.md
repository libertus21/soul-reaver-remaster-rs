# Pushing against a wall, and going through bars

Status: **CONFIRMED** from the binary, except where it says otherwise.
Raziel gets the ability (bit `0x1`) in `skinnr9`, after Melchiah
([abilities](abilities.md)). It works only in the spectral realm.

## 1. The bars

A face of the room is of bars when its texture record has the attribute `0x1000`.
`tools/py/bars_census.py` finds them in 54 units. The same faces stop Melchiah in his
lair ([melchiah](melchiah.md)).

## 2. The wall ahead

While he walks, a level line goes from his hips 256 ahead. A wall counts when he faces
it straight enough: the cosine between his way and its normal is at least

- 3784/4096 (22 degrees) for bars;
- 4033/4096 (10 degrees) for any other wall.

The 16th frame in a row starts the push. A pause of more than two frames starts the
count again.

## 3. The push

| Clip | Blend | What |
|---|---|---|
| 81 | 10 | he pushes, against any wall |
| 82 | 3 | he steps back, when nothing gave way |
| 108 | 5 | he goes through |

- He does not turn, and hears no button. Letting go of the stick ends it, except in
  clip 108. Another direction does not.
- During clip 81, bars let him in when he has the ability, is in the spectral realm and
  no object is within 320 ahead of his hips.
- When clip 81 ends he turns straight into the bars. Clip 108 then moves him by its own
  travel, and neither walls nor the floor hold him.
- At the end he has "gone through a gate": bit 16 of what the scripts ask about
  ([event runtime](event-runtime.md)). Standing before bars that he could go through
  gives the same bit for "near".

## 4. The effect

From the moment that the bars let him in until he leaves the state, 7000 ms at most, the
plane of the bars cuts his body. It stays where the bars are, and he moves through it.

- A ring of light on his body where the plane cuts it, drawn like the ring of a heartbeat
  ([particles](particles.md) §15), in `40 FF 20`.
- Sparks from each face that the plane crosses, every frame, with the numbers of a body
  that burns away (§14), in the same colour.

Melchiah gets the same light as a ghost ([melchiah](melchiah.md) §2). No other monster does.

## 5. In the engine

- `src/engine/frame/bars.rs` has the state, `World::gratings` the faces.
- Bars of the next unit count as his own (`FrameState::take_solids_beyond`). The original takes
  the attribute from the level of the face that the line meets.
- `dissolve::Sieve` is the plane: `lighting::Shine` takes it to the ring, and `flames.rs`
  to the sparks.
- Tests: `he_goes_through_bars_in_the_spectral_realm_with_the_ability` and
  `he_finds_the_bars_of_the_next_unit`.
- Played: into `oracle18` from `oracle19` and `oracle20`, and out to `oracle19`. Without the
  ability or in the material realm they stay shut.

## Limits

- The 7000 ms are not counted: his clips end long before.
- Clip 108 passes objects too (ours): only those within 320 are looked for, before it.
- The camera does not go through bars. It comes close to him while he does.
