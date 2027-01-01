# look - looking around and aiming by hand

`engine/frame/look.rs`. The button is the right one of the mouse, or `RT`.

## 1. When (CONFIRMED)

- Only while the button is held.
- He stands on the floor, in his idle clip, or he aims something he throws.
  Swimming he can too, under water and at the surface, and then he swims on. What he throws
  there is always aimed this way ([swimming](swimming.md) §3b).
- When he cannot look, the button puts the camera behind him
  ([follow-camera](follow-camera.md) §5).
- While he looks he does not walk. The aim button takes him straight to aiming, and
  he goes on looking.

## 2. The camera (CONFIRMED unless marked)

| Fact | Value |
|---|---|
| from the point it looks at to the eye | 650 |
| that point | `0x200` over his feet; with a weapon ready, the weapon |
| its angles | his own angle and the look's, added |
| a wall behind him | the eye comes nearer |
| when he lets go | the distance and the tilt it had before, and behind him ([follow-camera](follow-camera.md) §5) |

So it is no view through his eyes: he stays in the picture, from the back.
Our camera goes a quarter of the way to its place in each tick (INFERRED). The
original turns with a growing speed.

## 3. How far and how fast (CONFIRMED)

| | down, up | right, left |
|---|---|---|
| looking | `-0x300`, `0x200` | `-0x400`, `0x400` |
| aiming: throw record `+0x12`, `+0x10`, `+0x16`, `+0x14` | `-0x200`, `0x200` | `-0x300`, `0x300` |

All the records of Raziel have the same limits. The mouse turns it by its way times 1
up and down and times 4/3 across, at most 30 and 40 a frame (we do not limit it). The stick
of a pad turns it by a quarter and a third of its axis a frame.

## 4. The throw (CONFIRMED)

What he throws flies along the middle of the picture with the speed of its record,
344 a frame, and nothing pulls it down. He does not aim at a monster by himself then. It
is the same for a weapon, the force bolt and the one of the Soul Reaver.

## 5. His body

Looking, three bones bend with it: his chest (14) by a half, 16 by three tenths and his head
(17) by a fifth. Aiming, his chest takes it all (CONFIRMED). How each bone turns is about its own
place, in the axes of his body (INFERRED).

## 6. Trying it

`--input-script` knows `look`, and `up`, `down`, `lookleft` and `lookright`, which turn it
by 8 a tick: `throw:30,look+throw:30,look+throw+up:8,look+throw:20,look:30`.

Tried headless with the force bolt:

- `bonus1`: its mark is a wall at the heights 5698 to 6978, between the floor and the ledge. A level
  throw misses it from both. From the floor it is hit with 38 to 55 ticks of `up`, from the ledge with
  18 to 25 of `down`, and the script that opens the door runs.
- `soundg3`: from the top of the first pillar the bolt breaks the window with 4 to 12 ticks of `up`.
- `soundg3`: thrown from the floor with 64 ticks of `up`, the mallet passes the broken window at the
  height 4667.

## Limits

- With a monster in his hand he throws it as before.
- What leaves his hand starts where the clip has it, without the bend.
