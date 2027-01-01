# pad - the pad

`engine/pad.rs` reads it through Windows' own XInput, as the original does, and
nothing has to be installed. `engine/pace.rs` has the walk.

## 1. What is read

| Fact | Status |
|---|---|
| Four pads are looked at in every frame. The last one touched is the one that plays | CONFIRMED |
| A trigger counts as pressed over `0x1E` of `0xFF`, all or nothing | CONFIRMED |
| An axis: its high byte times 1.1, cut to `-0x80..0x7F` | CONFIRMED |
| The dead middle is 3 tenths of the half of its end: 18 of 127 or 19 of 128. What is left goes from 0 to the end again. The 3 is a setting without a line in the menus | CONFIRMED |
| Up is turned round in a way that makes it a whole `0x80`. Down and right stay at `0x7F` | CONFIRMED |
| An axis of the left stick is a direction from `0x38` on, as if the cross were pressed: in the menus, on a wall, with a block | CONFIRMED |
| A key, or the cross, is an axis at `0x80` and goes before the stick | CONFIRMED |

A pad that is not there is looked for once in 60 frames, because Windows takes
long to say no. Without the focus of the window the pad does nothing (both ours).

## 2. The buttons as they come

| Button | Action |
|---|---|
| cross, left stick | walk |
| `A`, `X`, `B`, `Y` | jump, action, devour, aim |
| `LT`, view | crouch, the ring of the [glyphs](glyphs.md) |
| `RB` | sneak |
| `RT` | [look around](look.md) |
| `LB` | map: the engine has none yet. With the button of the glyphs held, it shifts realm |
| menu | pause |

In the menus `A` accepts and `B` goes back. That the menu button accepts there
too is ours.

The options have a page to change them, like the one of the keys (`menus.md` §7):

| Fact | Status |
|---|---|
| Heading `CTRL_CONF_CONTROLLER` of `COMMON.TXT`, and the same lines without the four directions | CONFIRMED |
| The cross, both sticks and the menu button cannot be chosen. `Esc` leaves the old one | CONFIRMED |
| A button is written `<joy-a>`, without brackets, and the serif letters show its picture: from character `0x120000` on, home, `A`, `B`, `X`, `Y`, cross, its four sides from the top clockwise, `LB`, `RB`, `LT`, `RT`, the two sticks, view, menu | CONFIRMED |
| While the pad was used last, the prompts, the advice and the title show its buttons. The title has one line then, at y = 158 | CONFIRMED |
| Here a key or a button of the mouse brings the keys back; moving the mouse does not | ours |

The game has pictures for the PlayStation and Nintendo pads too. XInput does not
tell which one it is, so the Xbox ones show, as in the original without Steam.

## 3. The left stick

How far it is pushed goes from 0 to `0x1000`: 32 times a quick length of its two
axes, at least `0x400`, and all the way when an axis is at `0x80`. It picks the
gait and its speed (`player-physics.md` §5). Right alone gives `0xF80`, so he is
a little slower than with a key, as in the original.

| Fact | Status |
|---|---|
| From standing, a stick not at its end walks at once (3 blend frames) and has no start clip. A turn of more than `0x200` still comes first | CONFIRMED |
| During the start clip, such a stick goes over to the walk from the clip's mark 0, without a blend | CONFIRMED |
| Letting go in the slow and the medium gait stands him still at once (3 blend frames). Only the full one has the stop clip | CONFIRMED |
| He changes gait only after a foot has come down in the present one, with 3 blend frames, or none with the stick at its end | CONFIRMED |

The feet are marks in the clips: events of type 2 with the action 5 and a number.
The new clip goes on from the key of the same foot:

| Clip | Marks, in time units | Key it goes on from, by foot |
|---|---|---|
| 123 (slow) | 0 to 3 at 1200, 2000, 3200, 0 | 20, 32, 0, 12 |
| 124 (medium) | 4 to 7 at 700, 1300, 2000, 2500 | 13, 20, 25, 7 |
| 2 (full) | 8 to 11 at 500, 1100, 1700, 2300 | 23, 17, 11, 5 |

The angle of the stick is not rounded to eight directions. The clip runs at the
speed of the gait, so its steps sound faster or slower too.

## 4. The right stick

It turns the camera behind him. With `s` the sensitivity, `v = axis * 2s / 10`,
and in a frame of 1/30 s:

- across: `32 * clamp(2v / 128, -8, 8)`, 63 of 4096 at the end with 5;
- up and down: `16 * clamp(v / 128, -4, 4)`.

The numbers are CONFIRMED. The side it goes to is the mouse's (INFERRED for
across), and the options that turn the axes round count for both.

## 5. Vibration

`engine/rumble.rs`. A request names a motor, how fast it rises and a time `t`. The
motors move 30 times a second:

| Fact | Status |
|---|---|
| The motor rises by its step from where it is, stops at `0x1000`, holds 2 steps and falls by `0x1000000 / t`, or `0x800` without a time | CONFIRMED |
| The strength is only in the rise: `0x1000` times it in the small motor, 8 times it in the big one. The top is always the same | CONFIRMED |
| Windows gets twice the level, so a motor never turns at more than an eighth | CONFIRMED |
| It is on from the start. The options turn it off (`CTRL_VIBRATION`) | CONFIRMED |
| It works while he plays with the keys too, if there is a pad | CONFIRMED |
| Without the focus of the window it stops | ours |

What asks for it (a frame is `0x1000`):

| Event | Motor, strength, time | Status |
|---|---|---|
| A blow that lands on Raziel | small, 1, 9000 | CONFIRMED |
| The world changes realm, in every frame of it | big, `0x40`, 15 frames | CONFIRMED |
| Something that he sucked in is his (`souls.md` §3) | big, `0x80`, 5 frames | CONFIRMED |
| He sucks at a living human (`souls.md` §5) | big, harder the less is left, 15 frames | CONFIRMED |
| His heart, under half a bar in material (`player-health.md` §2) | big, `0x80`, 5 frames | CONFIRMED |
| The camera shakes (`game.42.5D`) | big, half of the strength of 4096 but at most `0xFF`; its time, at least 4 frames | CONFIRMED |
| `game.A2(a, b, c, d)`, 102 times in 19 units | small, a, b frames; big, c, d frames | CONFIRMED |
| Effect 19 of a clip `(19, a, b)` | small, a, b frames | CONFIRMED |
| Effect 20 | big, a, b frames | CONFIRMED |
| Effect 21, only `skinbos` | as 20, weaker with the distance to the eye and nothing from 8000 on | CONFIRMED |

Raziel's clips have 37 of these effects: mostly his blows and his spells.
`tools/py/clip_effects.py` lists them.

## 6. Not there yet

- The vibration of things that the engine does not have: the special attacks of
  some monsters, and the Soul Reaver while it gathers its force.
- The colour of the light of a PlayStation pad.
- `A` and `B` the other way round.
- Whether he jumps in another way from the slow gait is not read.
- A real pad has not been tried: the tests give the numbers of one.
