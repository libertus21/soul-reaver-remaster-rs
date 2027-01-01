# Rahab in `aluka6` (`alukabss`)

The fight in the drowned chapel, after which Raziel can swim. Read in the binary
(CONFIRMED) unless it says otherwise. `tools/py/boss_rahab.py` prints the data. The names
of the states are ours.

Rahab has no health: no blow hurts him. The way to win is to break the eight windows
with the [force bolt](force.md). Each one lets a beam of light in, and with all of them the
last scene begins, where the sun burns him.

## 1. Data

Kind flags `0x10082`. Counts are of 33 ms unless it says ms. Angles are 4096 to a turn,
speeds are in angle per frame of 1/30 s. The monster record points at them:

| Where | Value | Meaning |
|---|---|---|
| `+0x04`, `i16` 0 | 56 | he is aimed when his waist is less than this off |
| 1, 2, 3 | 17, 34, 68 | how fast he circles: as he sets off, once he swims, at most |
| 4 | 2 | what he gains a frame |
| 5 | 1000 | the victim stands on a mark within this |
| 6 | 500 | how long he lets it stand there |
| 7 | 240 | how long he is aimed before he shoots |
| 8 | 313 | UNKNOWN, nothing that was read uses it |
| `+0x08`, `i8` × 4 | 5, 1, 0, 3 | clips: coils, sets off, swims fast, comes back |
| `+0x3C` | | his shot: speed 100, frame 14 (`+4`), bone 30 (`+6`), row 10 of the bolts (`+9`), clip 6 (`+0xE`) |

- One attack: clip 2, damage `0x4000`, bone 30, from frame 30 to 46.
- Spheres: bones 2 (264) and 8 (218) take blows, bone 30 (260) strikes.
- The marks of the level with the bit `0x1000` are the places that he watches: eight, one by
  each platform.

## 2. He does not leave his place

He turns towards his victim, or rather a quarter of a turn from it: he keeps his side to it,
and leaps to that side. The body turns `0x30` a frame. The waist goes ahead of
it, `0x60` a frame and at most 400 off, half of it on bone 6 and half on bone 8.

He sees with his root bone, which his clips turn that quarter of a turn. (All monsters
do. With the others the body looks the same way, so the engine uses that.)

| State | What he does |
|---|---|
| 2 | stands, and aims |
| 28 | shoots |
| 13 | circles: coils, sets off, swims, comes back |
| 6 | strikes |
| 3, 8, 9 | go back to the state before |
| 23 | dead: his vertex colours turn to `0x101010` |

**The shot.** After 240 counts aimed he throws a bolt at bone 1 of Raziel, wherever he is. It takes
`0x1000`, goes 150 frames, has a sphere of 105, the blue effects 40 and 41, and ends with
sound 13 at pitch −120. The marks that `object.6A` reads are only for bolts of Raziel, so his
own do not break the windows.

**The strike.** When the victim stands 500 counts over the water and within 1000 of a mark,
he goes for that mark: coils, swims, and once he has gone a whole turn and his bone 1 is within
`0x500` of the angle of the mark he leaps over the platform. So Raziel must change platforms
every 16 s. Another mark, or the water, begins the count again.

**The cry.** Sound `0x181`, once in `0x1356` ms, when something thrown at him or a power of a
glyph hits him.

He only acts in the material realm, and does not aim while the world changes. The water does
nothing to him, nor do fire, the sun or sound: his bytes for them are 0. He burns only in the
last scene, and a burning blow is a plain one to him.

**A scene** that holds him (`.4E`) makes him stand, and both counts begin anew after it. But a
circle he swims to its end; he comes to the mark and does not strike.

## 3. The scripts of `aluka6`

- −3 is the first scene, when Raziel comes in; −4 follows it, and then the fight begins.
- `stnglsa` to `stnglsh` are the windows. `6A == 1` of one breaks it, shows its beam (a
  terrain group) and puts 1 in `event 1.03(0..3)` or `event 2.03(0..3)`.
- With the eight, `event 1.03(4) = 4` and the scene −1: the dome opens, he burns and is
  removed, and Raziel gets the bit `0x10`.
- Signal −4 makes the windows whole again, each time that the unit is loaded and he is alive:
  `.04 = 0`, `.3E = 1`, `.0B` ([event runtime](event-runtime.md)).
- The scene sets `alukabss.5E`, the message that sets fire to a physical object. A monster
  does not answer it in this version, so the fire is that of the scene.

In front of each window there is an invisible wall (terrain group 10), 2 units nearer. The
original moves a bolt a whole frame, meets objects first and the level afterwards, so the
window takes it.

## 4. In the engine

`engine::rahab` has his states. `play` turns the waist (`bend_monsters`). `frame::fly_bolt`
has the bolts of both.

- He has no blood. A blow flashes and sounds as on any boss.
- The glyphs do nothing to him, and he does not cry for them: their waves pass the bosses by.

Tests: `he_turns_from_the_waist_first`, `he_shoots_at_one_in_the_water_every_time_he_has_aimed`,
`one_that_stays_on_a_mark_is_struck_after_a_whole_turn`, `weapons_only_make_him_cry`,
`a_scene_makes_him_begin_anew`, `a_scene_lets_him_end_his_circle_but_not_strike` and
`he_does_not_aim_while_the_world_changes`.
