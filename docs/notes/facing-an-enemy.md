# facing-an-enemy - the stance, the steps around it, dodging and lunging

Status: CONFIRMED where nothing else is said. Angles are 4096 per turn, times
are frames of 1/30 s. The clips are of `RAZIEL.SRA`.

## 1. Which enemy

The button is the one for sneaking. With an enemy near he faces it instead.

- It counts when it is nearer than `0x780` along the floor and less than `0x200`
  over or under him. One that lies dead does not.
- Its unit does not matter: everybody is in one list.
- The nearest one is taken. While the button is held it stays the same one, until
  it does not count any more.
- When the button is let go he keeps facing it for 6 frames. A press in that time
  takes another enemy than the one before.

## 2. The stance

It begins from standing, walking, running and sneaking, and after a blow.

| Doing | Clip | Blend | Goes |
|---|---:|---:|---|
| standing | 55, loop | 6 | turns to the enemy, `0x80` in a frame |
| stepping toward it | 12, loop | 4 | 768 in 20 frames |
| to his right | 15, loop | 4 | 576 in 20 |
| back | 13, loop | 4 | 576 in 20 |
| to his left | 14, loop | 4 | 576 in 20 |

- **Which one** depends on the angle from the enemy to the stick: up to `0x180` to
  each side is toward it, from `0x600` on is back, and between them to a side.
- **The clips all walk ahead.** He goes where the stick points, and his hips are
  turned by `0`, `0x400`, `0x800` or `-0x400` from there. His chest (bone 14) turns
  the rest of the way to the enemy. While the same clip goes on, his way follows the
  stick by `0x40` in a frame. A new clip starts right in the way of the stick.
- With a weapon his chest plays another clip than his legs: the row at `+0x2A0` of
  the table at `block +0x18`, by class (`raziel-animation.md` §3a). They are 127, 126, 98
  and, with the Soul Reaver, 137.
- He makes no sound for the monsters.
- The others do not attack him while he faces one (`monster-combat.md` §8j).

## 3. The jump button

He does not jump while he faces an enemy. When the clip of a step plays, the button does
this:

| Step | Does | Clip | Goes |
|---|---|---:|---|
| toward it | lunges: combo 5 of `player-combat.md` §1, or the one of his weapon | 135 | its clip |
| to his right | dodges | 93 | 649 to the right in 8 frames |
| back | dodges | 91 | 670 back |
| to his left | dodges | 92 | 649 to the left |

A dodge has no blend. He looks at the enemy all the time, and nothing but a blow ends
it before its clip does.

## 4. Other buttons

- The attack button starts the standing combo. While the button of the stance is
  held, he turns to the enemy during it, `0x80` in a frame. Then he is back in the
  stance.
- The crouch button makes him crouch.
- A blow makes him reel (`player-health.md` §3c), then he is back in the stance.

## 5. A blow on the run

The first blow of the combo on the run turns him to an enemy, without the button of the
stance. A blow that follows in the same combo does not.

- For 4 frames the stick only keeps him running: it does not steer him.
- If the nearest enemy that counts (§1) is less than 60° (`0x2AB`) from his front, his whole
  body turns to it by `0x80` in a frame. Otherwise he goes straight on.
- Then the stick steers him again.

## 6. In the engine

- `player_moves::Stances` has the clips, `frame::stance` is the state.
- `FrameState::body_facing` is where his body looks, and what the monsters see as his
  front. `player_facing` stays where he goes. `chest_turn` is what the window adds
  to his chest.
- `FrameState::homing` turns him in a blow on the run.
- `frame::afar` tells every loaded unit of the monsters of the others, also for the fight music, the
  tutorial marks, the bodies in his way, and what he can grab or run through. He goes on facing the same one
  when he crosses a doorway.
