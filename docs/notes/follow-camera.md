# follow-camera - the camera that follows Raziel, and his stick

Status: CONFIRMED where nothing else is said. Angles are 4096 per turn, times
are frames of 1/30 s.

## 1. Why it is part of the game's logic

While a direction is held, the angle Raziel turns to is the angle of the stick
**plus the yaw of the camera**. So "up" is always away from the camera. Without
a direction the last target stays. How fast he turns is in
`player-physics.md` §5b.

The camera therefore lives in the simulation (`engine::follow_camera`), it
moves once a tick, and a headless run has it too. A replay gives the same path.

## 2. Where it stands

| | Value |
|---|---|
| Distance to the point it looks at | 1600 |
| Tilt | 57 (5°), from above |
| Point it looks at | 352 over his feet |
| Lens | projects from 320 units onto a picture 240 tall (41° from top to bottom) |

The distance goes with the mode. The one that follows him has 1200, 1600 and
2000 and begins with the second. 2250 is the second of another mode, which
nothing chooses by itself.

The eye is the focus point moved back by the distance, against the yaw and up by
the tilt. The same lens serves the scenes.

## 3. How it moves

- **It is dragged.** While he moves, it turns to where he is seen from the eye:
  three quarters of the difference. It does not turn to his back. Running
  sideways makes it swing round slowly, and running at it leaves it looking at
  his face.
- **After 10 s without moving or turning** it goes round behind him, 32 per
  frame. When the player has turned it himself, or it has slid round something
  (§4), it stays there until Raziel moves.
- **Yaw** closes half of what is left, at most 160 per frame (a quarter and 32
  while it goes round behind him).
- **The focus point** closes a quarter of the gap. Its speed limit follows the
  gap, with a slack of a hundredth of the distance (20 or more).
- **Height** closes a quarter, limited to a sixth of the gap on the way up. On
  the way down it waits until he lands or falls below where he stood, so a jump
  does not shake it.
- **Distance**: with less room it comes nearer at once (half of the difference,
  at most 512 per frame) and it grows back slowly (an eighth, at most 64).
- **Looking ahead**: while he runs across the picture (between 35° and 140° from
  the direction of the view) the picture turns up to 80 toward where he goes.
  The stick does not notice it.

- **Scripts** move it, mostly after a scene: `game.42.47` is the distance (512 to
  4096; 1600 and 1200 are the most common), `game.42.46` the degrees it looks
  down, `game.42.09` the degrees of its yaw, `0` along world `+Y`. With
  `game.42.43` at 0 it is there at once, otherwise it goes there little by
  little. It stays so, also in the next levels, until a script changes it.

## 4. How it keeps off walls

The times here are updates of the camera, one a tick in the engine.

**It feels with four lines** (`engine::camera_feelers`) from the point he is at,
not the one it looks at, to where the eye would be at its full distance:

| Line | Off the line of view, at him | At the eye |
|---|---|---|
| Right, left | 32 | 290 |
| Over, under | 32 | 180 |

- The side he moves to is felt farther out: his speed across more at him, five
  and a half times that at the eye. The other side gets twice his speed at him.
- While it turns, the side it turns to gets 5 x 72 more at the eye.
- Over and under are tried by turns, both when something was in the way.
- The side lines also meet the backs of faces, but not one within 100 of him.
- His own unit is tried first and then the others that are loaded.
- **The room** is what the shortest line has, less 100, and never less than 220.

**What it does about it**, when the player is not turning it:

- *One side*: it turns away from it, as far as the edge of the face is, a quarter
  of that at a time. Where he goes across the picture to the other side by more
  than 10 a tick it comes nearer instead.
- *Both sides*, or *over* or *under*: it comes nearer, once that has lasted
  three times in a row.
- *All four*: it comes nearer at once.
- *Both sides alike* (more than 120 each and less than 600 apart): it comes nearer
  and does not turn.
- *A worst side while all others have 800 or more*: only that side counts.
- For 30 updates after that, with him still, it does not turn back.

**No room**: he stands still, the room is less than 400, and all four lines meet
something or the eye no longer moves. After 2 updates (11 while the stick is held
away) it tries every 11° to both sides, until three places on one side are free,
and turns to the best, a quarter of the way and at most 112 a frame. If none is
better it stays.

While the player turns it, it only comes nearer. In the water it only comes nearer
too, and under water by 150 more, down to 400.

Its lines meet only the terrain, not the objects: it does go into a block or a monster, in the
original too. From inside nothing of them is seen, because faces are drawn from the front only
([render](engine-render.md)). One that stands between it and him does hide him.

## 5. In the engine

- `FrameState::follow_player` starts it, for the window and for headless runs.
  A frame without it reads the stick in the axes of the world; tests use that.
- It starts right behind him: when a level opens, after a warp, and when he is
  more than 8000 away. A doorway only shifts its coordinates.
- While a scene has its own camera, the stick is read from that one. Afterwards
  this one goes on from there.
- The mouse and the right stick of a pad ([pad](pad.md) §4) turn it. `--cam-distance` and `--cam-height` choose
  another place.

## 6. Not the same yet

- Under water the original also slides round what is beside it.
- The nearest face that a line meets says whether it was a back. The original
  remembers any back that it came to on the way.
- There is no button to put it behind him, and no closer or farther presets.
- The other modes that scripts ask for are only recorded.
- In the water it changes as the original's does (`swimming.md` §5).
