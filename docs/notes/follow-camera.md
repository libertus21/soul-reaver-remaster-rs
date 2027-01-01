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
2000 and begins with the second. Nothing ever changes that choice, so the player
has no closer or farther place. 2250 is the second of another mode, which nothing
chooses by itself.

The eye is the focus point moved back by the distance, against the yaw and up by
the tilt. The same lens serves the scenes.

**Where it looks up and down is another angle** than that tilt: it goes to his real
height, and the focus point is behind him while he moves.

- It closes a quarter, at most `0x18` a frame, and goes along with the tilt.
- While he goes up in a jump it goes to the tilt: it does not look up after him.
- While he falls it looks two steps ahead of him, at the ground at the farthest, and
  only ever farther down.
- In a glide it goes up by 4 a frame, faster only when it is more than `0x50` off.
- In the water it is the tilt.

## 3. How it moves

- **It is dragged.** While he moves, it turns to where he is seen from the eye:
  three quarters of the difference, a half while he sneaks. It does not turn to his
  back. Running sideways makes it swing round slowly, and running at it leaves it
  looking at his face. Gliding, holding a block or facing an enemy he does not drag it.
- **After 10 s without moving or turning** it goes round behind him, 32 per
  frame. When the player has turned it himself, or it has slid round something
  (§4), it stays there until Raziel moves.
- **Yaw** closes half of what is left, at most 160 per frame (a quarter and 32
  while it goes round behind him).
- **The focus point** closes a quarter of the gap. Its speed limit follows the
  gap, with a slack of a hundredth of the distance (20 or more).
- **Height** closes a quarter, limited to a sixth of the gap on the way up. On
  the way down it waits until he lands or falls below where he stood, so a jump
  does not shake it. A glide it follows at once, and up a ledge it goes `0x32` a frame
  at least.
- **Tilt** closes a quarter, at most `0x20` per frame, or `0x80` with a mouse. It is the
  sum of what a script asked (57 at first), what the player adds (up 400, down 800) and
  what the ground or a glide add, and stays within `0x300`.
- **Distance**: with less room it comes nearer at once (half of the difference,
  at most 512 per frame) and it grows back slowly (an eighth, at most 64).
- **Looking ahead**: while he runs across the picture (between 35° and 140° from
  the direction of the view) the picture turns up to 80 toward where he goes.
  The stick does not notice it.

- **The ground tilts it** where the texture record of the face he stands on has the bit
  `0x8000` at `+0xA` and its normal points up by less than `0xF6E` of 4096 (15°): up
  uphill and down downhill, by 10/16 of how steep it is along the view, at most `0x100`.
  At most 8 a frame on, and `0x18` off. Not from `0xB60` away, and less in the last
  `0x200` before that. 122 units have such slopes, many of them under stairs.
- **A glide tilts it** down by `0x180` once he is lower than where he last stood, at most
  `0xC` a frame. Rising `0x47` in an update counts as standing there.
- **A block**: as he takes hold of one it goes to the nearest right angle, when that is
  more than `0x80` off.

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

While the player turns it, it only comes nearer. In the water it goes round what is
beside it. What is over or under it there brings it nearer, by 150 more, down to 400.

Its lines meet only the terrain, not the objects: it does go into a block or a monster, in the
original too. From inside nothing of them is seen, because faces are drawn from the front only
([render](engine-render.md)). One that stands between it and him does hide him.

## 5. The button that looks around

It is the button of [look](look.md). When he cannot look, because he runs, jumps, holds
something and so on, it is for this camera (CONFIRMED):

- **Pressed and let go, it goes behind him**: a quarter of what is left, at most `0x90` a
  frame, until it is less than 8 off. What the player tilted is forgotten. Meanwhile he
  cannot turn it. It does nothing when he is turning it as he lets go.
- The same when he ends to look around.
- **Facing an enemy** it goes to the nearer side of him instead, a quarter turn from
  where he faces. Something near in the way ends it.
- **Held for 15 updates in a jump, a fall or a glide**, it goes round him by itself, 16
  an update, until the player turns it, left and right only. Let go, it stays there.
- While it is held otherwise, he cannot turn the camera.

In the water he cannot turn it either.

## 6. Facing an enemy

While he faces an enemy, standing or stepping ([player-combat](player-combat.md)), it shows
them both (CONFIRMED):

- **The point it looks at** goes from him to the middle between them: `0x30` of 4096 an
  update as long as his feet are over the line 280 of the picture, and back when they
  are under 320. The picture has its middle at 256, 160 and the lens of §2.
- **Its distance** is two and a half times how far he is from the middle of the view
  across, between the usual one and 3000.
- **It looks down** by `0xAA` at least, and by an eighth of the angle more that the line
  between them has in the picture: `0x80` more when one is right over the other.
- With less room than 600 the point goes back to him by `0x90` an update. Only when it is
  there does the camera come nearer.
- Afterwards the point is his own again at once, and the camera goes there as always.

## 7. At a warp gate

While he looks through one it stands at 2000, looks down `0x6C` at a point `0x100` higher,
and turns to the axis of the gate, by a quarter and at most `0x200` a frame (CONFIRMED).

## 8. In the engine

- `FrameState::follow_player` starts it, for the window and for headless runs.
  A frame without it reads the stick in the axes of the world; tests use that.
- It starts right behind him: when a level opens, after a warp, and when he is
  more than 8000 away. A doorway only shifts its coordinates.
- While a scene has its own camera, the stick is read from that one. Afterwards
  this one goes on from there.
- The mouse and the right stick of a pad ([pad](pad.md) §4) turn it. `--cam-distance` and `--cam-height` choose
  another place.

- In the water it changes as the original's does (`swimming.md` §5).
- `Followed` says what he does, and `World::slopes` are the floors that tilt it.

Tried headless, with the numbers of each tick: the button and the jumps in `cliff1`, slopes in
`city4` and `skinnr17`, an enemy in `huba3`, a block in `gasrm1`, swimming in `aluka3`. The
gate only in a test.

## 9. Not the same yet

- The nearest face that a line meets says whether it was a back. The original
  remembers any back that it came to on the way. It only counts within 100 of him.
- The other modes that scripts ask for are only recorded.
