# The powers of the glyphs

`src/engine/glyphs.rs`, `src/engine/frame/powers.rs`. A glyph gives an ability bit and
room for energy ([player-health](player-health.md) §5b). This is how he uses them and
what they do. Status: read in the binary and in the game's data (CONFIRMED) unless a
line says otherwise. `tools/py/glyph_powers.py` prints the tables.

## 1. The seven powers

| Place | Power | Ability bit | Costs | Wave goes to | A frame |
|---|---|---|---:|---:|---:|
| 1 | force | 18 | 1 | 5120 | 512 |
| 2 | stone | 19 | 2 | 6400 | 320 |
| 3 | sound | 20 | 4 | 5120 | 256 |
| 4 | water | 21 | 6 | 6400 | 256 |
| 5 | fire | 22 | 8 | 5120 | 256 |
| 6 | sunlight | 23 | 10 | 9600 | 256 |
| 7 | the shift between the realms | 24 | 0 | - | - |

The data block of the `glphicon` object has the costs (bytes from `+0x04`), the sizes
(`i16` from `+0x0C`) and colours for the light of a pad (from `+0x1C`).

## 2. The ring

- The button of the glyphs opens a ring over him, and closes it, when it is let go. The world
  stands still meanwhile.
- Walking or running he comes to a stop first, and hears no button until he stands, as when he
  sucks a [soul](souls.md). Turning on the spot, using a power or while the world changes realm
  he does not hear it.
- It opens at place 7. Left and right turn it to the next power that he has:
  `0x249` for each place, `0x40` a frame, and only when it is nearer than `0x40` to
  where it goes.
- Action uses the power if he has it and its energy, and no wave goes on. Otherwise
  a sound says no, and the ring stays.
- In the spectral realm and while he swims only the shift is allowed.
- Sounds: `0x11` opens, `0x0F` closes, `0x12` turns, `0x10` refuses.

**The shortcuts.** While the button is held and the ring is closed, another button uses a power
at once, if he has it and its energy, it works here and no wave goes on. Otherwise that
button does what it always does. The first one of this list counts:

| Button | Power | Status |
|---|---|---|
| aim | fire | CONFIRMED |
| action | stone | CONFIRMED |
| devour | sound | CONFIRMED |
| jump | force | CONFIRMED |
| crouch | water | CONFIRMED |
| map | the shift | INFERRED: it is the only action left |
| look around | sunlight | CONFIRMED |

Whatever he does ends for it. Off the ground he falls on while he uses the power, and he lets
go of a wall or a ledge. Letting the button of the glyphs go afterwards still opens the ring, if he is done by then.

## 3. What he does

The table at `+0x20` of Raziel's data block has a list of records for each power,
in the order shift, force, stone, fire, sound, water, sunlight:

| Offset | Meaning |
|---|---|
| `+0x00` | his clips, as in the other tables of gaits |
| `+0x04` | the next record, or 0 |
| `+0x08` `i16` | how it ends: 1 with its clip, 2 after a time |
| `+0x0A` `i16` | that time, in frames |
| `+0x0C` `i16` | speed, `0x1000` is 1. Clip 194 goes at 1.98 and 195 at 1.24 |

| Power | Clips |
|---|---|
| force | 112, 194 (30 frames), **195**, 196 (30 frames) |
| stone | **113** |
| sound | **179** |
| water | 218, 219, **220** (15 frames), 37 |
| fire | 114, 201, **202** (15 frames), 37 |
| sunlight | 111, **206** (15 frames), 208 (20 frames), 37 |
| shift | 181 |

In the bold one an effect of type 8 ([particles](particles.md)) lets the wave go. The
energy goes then, not before. What he holds is not seen until he is done, and nothing
hurts him. Force, sound, stone and sunlight have a hum of their own ([sounds](sounds.md) §5).

## 4. The wave

It begins at his feet and does its work once on every monster of his realm that it
comes to, in all the units that are loaded, if that is less than 7/8 of its whole size above or below him. Walls do not
stop it. The speed falls by half a unit a frame. The wave of stone also shakes the
camera: 60 frames at half strength.

| Message | What a monster does |
|---|---|
| force `0x80001` | it is lifted by 120 and flies away from him as when he throws it (100 across, 70 up), so walls, spikes and fire do their work ([vampire-deaths](vampire-deaths.md)) |
| stone `0x80002` | state 30: it stands as stone for 7000 ms and turns back in the last 1000. Only a blow with a weapon, or the end that the Soul Reaver gives, does anything: it dies |
| sound `0x80003` | with the byte `+0x3C` of its variant: no health left, clip `0x2B`, stunned |
| water `0x80004` | with the byte for water, and not a human: it writhes (clip `0x1B`) as long as it would lie stunned, and gets up |
| fire `0x80005` | with the byte for fire: it burns to death, humans too |
| sunlight `0x80006` | not a human: it burns to death, also the adults that walk in the sun of the world. A human only notices him |

- The byte for sound is 1 in `skinner`, `ronin`, `wallcr` and `aluka`, 2 in
  `morlock`, 0 in the others.
- `aluka` has no byte for water, so water does nothing to it.
- The bosses ignore all of them. Humans feel force, stone and fire.
- **The light on it** (CONFIRMED). Water leaves a blue light (`00 00 FF`) on the monster and
  sunlight a white one (`FF FF FF`): 70 frames, 10 to come and 20 to go. It goes along
  the same five pairs of bones as the light of a burning body, with the same widths
  ([particles](particles.md)). Fire leaves none of its own: the burning body has its firelight,
  which what the sun burns has too, under the white.
- In the original, fire on a monster without the byte for fire is as sunlight. All shipped
  monsters that burn in the sun have the byte, so it is never seen.
- A vampire that waits hidden (state 26) with the byte for the sun is
  only stunned by sunlight, with the same white light ([monster-lurk](monster-lurk.md) §4).
- Fire also burns the two objects with the flag `0x4000` at `+0x06` of their physical
  record: the eggs `eggsac` and `wcegg`.

## 5. On the screen

Lengths are lines, 240 to the height of the picture. `src/engine/glyph_display.rs`
has what shows, `src/engine/display.rs` draws it.

| Fact | Status |
|---|---|
| The ring's middle is 448 units over Raziel's feet, but never over line 72 nor under 168 | CONFIRMED |
| It grows by 512 of 4096 a frame and closes as fast. Its size is the square of that | CONFIRMED |
| 150 to each side, and an eighth of that up and down. The chosen one is in front, below | CONFIRMED |
| Half the size of a picture: the first `i16` of `glphicon` (31) times `max(0x600, 2 * (0x800 - angle to the front))`, over `0x2000`: 15 in front, 5 at the back | CONFIRMED |
| Pictures: `TEX/34002.DDS` has the shift, stone and water, `34003.DDS` sound, fire, sunlight and force, four squares in each | CONFIRMED; which files: OBSERVED |
| Each has four colours, for its corners, from `+0x1C` of the block, 16 bytes for each. They are light that is added to the picture | CONFIRMED |
| One that he cannot use now, for the realm or the energy, is (32, 32, 32) | CONFIRMED |
| One that he does not have is the round light of the particles, half as big, in the eighth colours | CONFIRMED |
| His energy comes in from the left to 24 from the side: `TEX/34001.DDS`, 32 to each side, on line 23, and the number 38 on from there on line 32. The cost of the chosen power goes before it: `4/20` | CONFIRMED |
| It goes half of the way in a frame, at most 12 | CONFIRMED |
| The number is dark, (32, 32, 48) of 128, when he has all the energy that he can have | CONFIRMED |
| In a pause it comes in the same way, beside the health, and goes when the game goes on | CONFIRMED |
| It also shows for 30 frames when he takes energy, or room for it | CONFIRMED |
| The compass is hidden while the ring is open and in those 30 frames. After them it comes back by 16 of 255 a frame | CONFIRMED |

**The sheet** (CONFIRMED). While the ring is there, a light is added to the whole picture, under the pictures of the
glyphs. It is the grey `(24 - size / d) / 4` of 255, twice, as a strong flash (`particles.md` §8). `size` is what the
ring has grown of 4096, before the square, and `d` the second `i16` of the block, 170. The first size that is drawn is
512, so it goes from 5 to 0 as the ring opens, and back to 5 as it closes. In code: `GlyphDisplay::sheet`.

## 6. Where they are won

The scripts read from the levels (`tools/py/event_attributes.py`):

| Glyph | Level | What opens it |
|---|---|---|
| fire | `fire4` | He uses the brazier `babar` with a torch that burns, or with the Soul Reaver on fire ([below](#fire4-step-by-step)) |
| sound | `soundg5` | He strikes `msounda` with the mallet `gong` of `soundg3` ([below](#soundg5-step-by-step)) |
| water | `tower8` | A block from `tower10` on its mark in `tower11` raises the water there, and the far side of the door `sudoor` is reached ([below](#tower8-step-by-step)) |
| force | `out15` | He pushes three obelisks ([puzzles](puzzles.md)) |
| stone | `stone11` | Six blocks `stnblk` stand on six places, each also turned the right way. Five start there; the sixth (id 2054) starts in `stone10` and comes through the doorway |
| sunlight | `sunrm1` | He comes back to the material realm while the beam is on the mirror. It goes around once the gas of `gasrm1` and the steam of `htorm1` run ([step by step](gas-and-steam-rooms.md#played-in-one-go)) |

Then a scene leaves the glyph where he can reach it. Taking it gives the power, and a
second scene plays.

### `fire4`, step by step

- The big door between `fire3` and `fire4` is two terrain groups on one `spldum`. The crank
  `Mmcrank` inside `fire4` opens it for good. He gets in from `fire5`, over the balcony.
- The four fires `flamed` of `fire4` and the four of `fire3` are hidden and out until the
  brazier burns: they light nothing before that. The one of `fire6` always burns.
- So he sets the Soul Reaver on fire in `fire6` and carries it through `fire7`, `fire8` and
  `fire3`. A torch that burns does it too.
- The two torches of `fire2` lie at the bottom of its water, where he cannot take them
  ([swimming](swimming.md)).

Tried in the game, in parts: the crank opens the door and a saved game keeps it open; the
fire of `fire6` answers the Soul Reaver; one that burns still burns in the next unit; with it
the brazier plays its scene (variables 1 and 2 of event 1 are 1); he climbs to the middle,
takes the glyph and has the ability bit 22 (`0x400000`).

**In one go**, headless, with the door open from a saved game and without the two `ronin` of
`fire8`: he lights the Soul Reaver in `fire6`, goes down into the pit, climbs the wall in the
north to `fire7`, and through `fire8` and `fire3` to the brazier, which he uses from (0, -10979).
Then he takes the glyph. A blow on the way puts the fire out, as in the original.

The way in is the timed door of `fire5`. Its crank opens a door 8,100 units away for some
5 seconds, and its clip holds him for more than half of them: nobody gets there on foot. He
works the crank, shifts, and the open door stays where it is
([the other realm stands still](object-paths.md#the-other-realm-stands-still)). He walks
through, comes back at the portal behind it, and there the door shuts. Tried in the game
from the crank to the portal.

### `soundg5`, step by step

- `gong` hangs on the back wall of `soundg3`, 528 above the floor, within reach. It is a
  weapon of the type of a torch, without a light. So a fixture takes it for a torch that is
  out, which is what `msounda` asks for ([Soul Reaver](soul-reaver.md) §3).
- The window `sgwindw` between `soundg3` and `soundg4` is terrain group 1. A force bolt breaks
  it, from one of the alcoves at the height 3254. The script also breaks it when the mallet lies
  behind it and he does not, so that it is never lost there.
- The three pillars of `soundg3` come nearer to each other in the spectral realm.
- He strikes the bell, a scene breaks it, and he walks into the glyph in the middle.

Tried in the game, in parts: he takes the mallet; the bolt breaks the window; with the mallet
in his hand, put before the window, he climbs in, goes through `soundg4`, strikes the bell and
takes the glyph, and has the ability bit 20 (`0x100000`).

**In one go**, headless, 160 steps of a script without a saved game:

1. He climbs the wall in the west of `soundg3` to the ledge at 2609, shifts, glides to the first
   pillar, which leans to him in that realm, and comes back at the portal on it. The next two are
   within a glide.
2. From the third the force bolt breaks the window.
3. On the floor he takes the mallet and throws it from (4200, 1500) through the window, aimed up. He
   cannot keep it through the shift.
4. The same way up again. On the third pillar he shifts, which makes it higher, and glides through
   the window into `soundg4`.
5. At the portal there he comes back, and the mallet lies beside it. With it he strikes the bell of
   `soundg5` and takes the glyph.

### `tower8`, step by step

The way in, with the swim ability and the force bolt:

1. In `tower2`, under water, he lies level before the gate in the north and throws the bolt at it. The
   gate opens for good.
2. He swims through to `tower4` and up its shaft, through `tower3` and its opening in the west, under
   the surface, and down `tower5`. `tower4` and `tower5` are all water ([water](water.md)).
3. Along the tunnel of `tower6` he comes up in a pool. Near its west side he coils under water and
   darts up: he leaps over the edge into `tower7`, and walks up to `tower8`.

The puzzle:

1. In `tower10` he pulls the block out of its niche, two squares to the east, goes round it and pushes
   it over the edge.
2. He pushes it seven squares to the south, through the doorway: it falls into `tower11`. He drops
   after it.
3. There he pulls it one square and pushes it two, onto the mark at (-932, -4142). The water rises by
   1,830.
4. He swims up and leaves over the edge with a dart. With a high jump he gets to the door of `tower9`,
   goes down the ramps and opens `sudoor` of `tower8` from behind.
5. A scene runs and the glyph comes down into the fountain. He walks in, takes it and has the ability
   bit 21 (`0x200000`).

**In one go**, headless: the puzzle from the door of `tower10` to the glyph, 10,929 ticks without a
saved game. The way in was swum from the gate to `tower5`, and from there to `tower8` in three parts.

### `stone11`, step by step

`tools/py/solve_blocks.py` found the moves in the game with this plan (records of the unit; the
seventh block, 4, has no place of its own). With two more that he needs to get round a block,
it is 99 moves:

```
start stone11
side stone10 x less 4625
out 6865 4299
block stone11 7 to 8785 2699 -975 turn 1024
block stone11 6 to 8145 -4020 -175 turn -1024
block stone11 4 to 14545 -3380 -175 turn any
block stone11 3 to 13905 -3380 -175 turn any
step stone11 5 move -1 0
step stone11 5 move -1 0
step stone11 5 move -1 0
block stone11 5 to 6865 4299 -175 turn 1024
block stone11 3 to 10065 -4020 -175 turn -1024
block stone11 2 to 11345 4300 -175 turn 1024
block stone10 0 to 7505 -2420 -975 turn -1024
```

- Block 5 starts on a pillar with no floor around it. Two others in a row beside the pillar
  carry him: he climbs on them and pulls 5 onto the first, jumps over it, and pushes it on from the
  pillar and down.
- Block 2 lies on a ledge. Behind it the ledge is 160 higher: from there he pushes it down.
- The niches are low: a block goes in pushed, and already turned. A blow does not roll it in.
  Nor can he stand in a niche behind a block that closes it.
- A block in the narrow south passage closes it for him too. He goes round through the pit in the
  middle and the north side.
- With the last one in place the scene plays and the variable 0 of event 1 is 1. He climbs to
  the middle in a few jumps, touches the glyph and has the ability bit 19 (`0x80000`).

**In one go**, headless, without a saved game: from the door of `stone10` to the glyph, walking to
every block, 48,651 ticks.

## 7. In the engine

- `Ring`, `Rite` (what he does) and `Wave`. The light of the wave is a ring of
  [particles](particles.md) §6 with its own numbers.
- `FrameState::tick_ring` runs before everything else of a tick, and ends the tick
  while the ring is open.
- `MonsterBrain::enchant` is the table of §4. `Shine::stone` makes a body grey.
- `FrameState::shortcut` is the list of §2. `told` is the button that he comes to a stop for.
- `FrameState::wave_beside` takes the wave over each unit around. It remembers what it has
  reached by unit, and goes on when he walks through a doorway.
- `Tab`, or the view button of a pad, opens and closes the ring. `--input-script` has
  the button `glyphs`, and `glyphs+action` is a shortcut.

## Limits

- The clip of the shift comes after the shift has begun, as there. The `shift` button
  of `--input-script` still shifts without it.
- A pad through XInput has no light, so the colours do nothing.
- A shortcut does not work while he holds a block or a monster, takes something up or uses a
  thing. The original takes it there too.
- After a shortcut in the air he falls straight down: what is left of his way forward was not read.
- That the ring is deaf to a sneaking Raziel is taken from the soul's button, not read.
- Aimed up [by hand](look.md), the mallet flies from the floor of `soundg3` through the broken
  window and comes to lie in the next unit, `soundg4`
  ([unit-doorways](unit-doorways.md)).
- From a ledge of `stone11` he can jump over the wall into `stone10` beside the doorway. He is then
  still in `stone11`, and cannot take hold of the block there. What the original does was not seen.
