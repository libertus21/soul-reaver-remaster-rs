# The ending

What comes after the last scene, `chrono1 -5`. Observed in the remaster; role names,
constants and data formats only. Code: `engine::ending`, `engine::ending_view`.

## 1. Order

`game.91 = 1` ends the game. Then come a verse, "to be continued", the credits, and the
title with a new game behind it. The accept key (`Enter`, `Space`, A or start on a pad)
leaves the pictures for the credits, and the credits for the title. CONFIRMED

## 2. The two pictures

`PIX/VERSE_<language>_HD.DDS` and `PIX/TBC_<language>_HD.DDS`; Chinese is `CH`. They fill
the 16:9 screen, and their light goes from 0 to 255. CONFIRMED

| Seconds | What happens |
|---|---|
| 0.63 | the verse comes, 80 of light a second |
| 1.5 | voice 436 speaks it |
| 19.49 | it goes, as fast |
| 23.15 | "to be continued" comes, 128 a second |
| 28.1 | it goes, as fast |
| 31.0 | the credits |

## 3. The credits

The lines are a list of texts in the game's program, `SRX.exe`, in the folder over the
one of the level data: one pointer after another, 1304 in the copy studied. We look for
the longest list that has the lines `?` and `@`, and keep nothing of it. Without it the
title comes after the pictures.

- The first line starts at 240, the foot of a screen of 240 lines. All go up by 2 in each
  frame of 1/30 s, and are 18 apart. A line is drawn while it is over −18 and up to 258.
- Down held goes on by 16 a frame, and up goes back by 16, never past the start.
- They are centred, in the serif letters of the menus. The first letter is not drawn, and
  says how the line looks:

| First letter | Size | Colour |
|---|---|---|
| `#` | 0.65 | `D0E020` |
| `$` | 0.95 | `D0E020` |
| `%` | 0.85 | `D0E020` |
| `&`, `?`, `@` | 0.6 | white |
| another, which is drawn | 0.68 | white |

- One of twenty tracks of `EXTRA/MUSIC`, by chance, opens them. As the first line with `?`
  comes, `TRACKS/CREDITS_1` begins; with `@`, `TRACKS/CREDITS_2`; with `&` the music goes.
  A song comes and goes in 3 s, and its volume is the square of how far it is.
- They end when no line is left to draw. CONFIRMED

## 4. Limits

- Ours reads a song as it starts to grow, so a slow disk takes a part of those 3 s. The
  original waits until it sounds.
- Whether a song starts over when it ends is OPEN: ours does not.
