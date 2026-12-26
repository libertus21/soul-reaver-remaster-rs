# live-scenes - the scenes of the levels, played by the simulation

A scene is an event signal with a negative control word. 61 levels have 156 of
them. They are ordinary scripts: they take the player, move him, place the camera
and speak, and give everything back. So the simulation runs them, like any other
script (`event-runtime.md`), and the window only shows and plays what they ask.
They run the same with `--headless`.

## How one starts and goes on

- Another script starts a scene (`event N.1A`). The control word `-1` starts
  nothing: the introduction of `under1` begins because a monitor of
  that level starts it when the level is loaded. Eleven scenes have no script in
  their own level that starts them.
- The exception is the levels that are only a movie (`MOVIE1` to `MOVIE6`): the
  game itself starts their `-1` scene when it loads them.
- The parts of a scene run one after another. A part waits until its condition is
  true; the turn passes to the next as soon as its action starts, not when it
  ends. `pillars9` walks Raziel to a mark in the first part, and the second one
  waits for him to be there.
- To start a scene that still runs does nothing.
- An action waits with `game.31(n)`, 2n ticks. A voice (`game.76`) waits for the
  line before it, and `game.A8` for the end of the last one, so the voices set the
  pace: their length is read from the voice files of the game.
- `0x1F` lets an action run only once.

## What a scene orders

| Order | What it does |
|---|---|
| `player.4E` / `4F` | take the player from the pad / give him back |
| `player.4C` / `4D` | put him at a place / facing an angle, at once |
| `player.50` / `7B` | turn to an angle / toward a place, 256 (of 4096) a frame |
| `player.4B` | walk to a place: clip 123, 16 units a frame |
| `player.72` | go to a place with the clip he plays: 16, 35 or 60 units a frame for clips 123, 124 and 2, none for the rest |
| `player.1D.65` / `1E` / `66` | whose clips / which clip / frames to blend |
| `player.1D.2A` / `29` / `0D` | play it over and over / once |
| `game.42.44` / `45` | the path of the camera / of the place it looks at |
| `game.42.49` | what it looks at without a `45`; the player if nothing is said |
| `game.42.10 = 5` | start the shot, from the start of its paths |
| `game.42.48` | back to the camera before the shots |
| `game.42.68` / `69` | roll at once / in so many ticks |
| `game.42.75` | the shot is at the end of its paths |
| `player.53` / `54` | turn his head to a place / keep it as it is until he is given back |
| `player.5B` / `5C` / `67` | his group of the level's lights in the material / spectral realm; whether the floor under him colours him (`object-lighting.md`) |
| `game.52` / `51` | take every monster from its own mind, as `4E` does / give them back |

He has arrived when he is within two frames of the place. The camera looks at a
place that follows the real one by an eighth each tick; without `45` it watches
352 over the feet of the player, or 512 over another object.

## The other characters

Every placed object and monster of the level can take part. `obj` is one a
script names.

| Order | What it does |
|---|---|
| `obj.0A` / `0B` | hide it, out of everybody's way / show it again |
| `obj.34` / `35` | only not drawn / only not in the way; `= 0` undoes it |
| `obj.4C` / `4D` | put it at a place / turn it like another object, at once. It is in the unit of that place from then on, and drawn with it (CONFIRMED) |
| `obj.4E` / `4F` | keep a monster from acting by itself / let it |
| `obj.4B`, `obj.72` / `obj.50` | a monster walks to a place with its walk clip / turns to an angle |
| `obj.1D.65` / `1E` / `66` / `28` | whose clips / which clip / frames to blend / the frame of 1/30 s where it begins |
| `obj.1D.2A` / `29` / `0D` / `6B` | play it over and over / once / once / stay at that start |
| `obj.1D.0E` | stop at the frame it is at |
| `obj.5B` / `5C` / `67` | its group of the level's lights in each realm; whether the floor under it colours it |

- The orders before the last one put a clip together. Playing it leaves nothing
  for the next one: each begins again with clip 0, no host and no blend. This is
  also true for the player.
- A monster without a host takes `1E` as a record of its own animation table,
  with the clips of every part of the body and the blend of that record. With a
  host it is a clip of the host.
- The flag `0x80` of a placed record hides the object from the start. The class
  flag `0x80` of a model only keeps it from being drawn: the hosts, which lend
  their clips, have it.
- An object that no script touches stays at the first frame of its first clip.
  Flags and banners wave because a script of the level starts them. Only things
  with the flags `0x8040` in their physical record, and pickups that name a clip,
  move by themselves.

`src/engine/cast.rs` keeps how each one is; the window follows it. The scripts of
a level begin when all of its objects are there.

`--scene N` begins with one of the scenes of the level, to look at it:

```
cargo run --release -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG> --unit chrono1 --scene 6
```

## What the voices say

The text of a voice is in serif letters ([menus](menus.md) §2) of size 0.5, white,
around the middle. Its last base line is 224 of 240, each line is 10 over the next
and none is wider than 320. One dark strip goes behind them all (CONFIRMED). Text
that those letters cannot write (Japanese, Chinese) uses a font of the system.

## The whole picture

- `game.4A(10, n)` is a fade of |n| frames. With n < 0 the picture goes to black
  and stays black; with n > 0 it comes back from black. The grey level is
  subtracted from the colours as they are shown, not blended with them.
- `game.4A(11, n)` draws nothing in this version: n < 0 hides the health display
  and forbids the pause, n > 0 allows them. It takes the place of a fade that
  runs, so it also ends a black picture.
- `game.42.5D(a, b)` shakes the eye for a frames: b percent of one of 16 random
  offsets (-128 to 127 on each axis), the next one each frame. A second order
  while it shakes keeps the longer time and the larger strength. The original
  draws the offsets when it starts; here they are always the same.
- A shot can name a camera of the next level: 104 of them do, always one doorway
  away (`tools/py/foreign_objects.py`). The camera stands there, and that level is
  drawn whole. Five more, in `cathy69`, name cameras that no level has.
- A scene can belong to the level next to his ([event-runtime](event-runtime.md)). Its
  places and its orders to him are changed into the coordinates of his.
- `game.42.43 = n` is how slowly the camera goes to the next shot. With 0 it cuts.
  Otherwise the eye and the look go a quarter of the way each frame, at most
  4096 / n units, and the paths of the shot start when both are within 8 on each
  axis. The camera behind the player leaves an 8.

Fades and shakes belong to `src/engine/picture.rs`, the way to a shot to
`src/engine/scenes.rs`.

## The head and the legs

- `player.53` turns his head (bone 17) to a place. It is seen from his place: up to
  3200 away, and less than 967 (of 4096) to a side, up or down. The neck turns at
  most 512 to a side or down and 658 up, from the way he faces. The head goes a third
  of the way there each frame, and keeps its turn in the world while his clip moves
  the rest of him. When it cannot see the place, it goes back to his clip in 9 frames.
- `player.54` keeps the head as it is; it goes back when the scene gives him back.
- `obj.4B` and `obj.72` put a monster in state 5 with its walk clip. Its clip carries
  it, and it turns at its walking rate toward the place. Within 300 it stands (state
  2). `obj.50` turns it to an angle at its own rate. A clip from a script stops the
  walk, because the clip moves it from then on.
- `game.52` is the order `4E` sent to every monster at once. Monsters held so still
  obey a scene that sends them somewhere: the `morlock` of `boss2` walks to Raziel
  and turns to him.

## Checked

Every one of the 156 scenes was started by itself. 155 come to their end;
`train9 -6` waits for that level to be loaded again, in its own script. A few
leave the player held or the camera fixed at the end because another scene
gives them back (`huba4`), or because the level's own scene runs at the same time
(`pillars9`).

## Limits

- The souls and the flames of the bosses' rooms are effects in the original. Here
  they are the one triangle of their models.
- When a clip that a monster plays once ends, it goes back to what it does by
  itself. That is how the idle state seems to work; it was not compared with the
  running game.
- Back from a scene the camera behind Raziel goes on from where the last shot was
  (`follow-camera.md`).
- `chrono1 -5` ends in black on purpose: `game.91` then ends that part of the game,
  which is not done, so the picture stays black there.
- The sounds that scenes ask of objects and places play in the window (`sounds.md`).
- The window writes what the voices say (`engine::subtitles`): the cues of
  `TEXT/<language>/<name>.TXT`, next to `TRACKS/<language>/<name>.OGG`, each until
  the next one or the end of the voice. The letters and their place are ours.
  Chinese and Japanese take the letters of the Windows fonts.
- Two scenes (`cathy55`, `nighta4`) stop an action where it counts in a variable of
  a level that is not loaded.
