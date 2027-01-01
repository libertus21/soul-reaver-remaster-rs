# How the skinners go under the ground

Read in the original (CONFIRMED). Code: `src/engine/monster_burrow.rs` and
`src/engine/frame/burrow.rs`. Only the kind `0x42` (`skinner`) does it, and not its first variant
(command 6 not 0).

## 1. Soft ground

A face of the room is soft when its texture record has the bit `0x0100` at `+0xA`, the bit that also
marks where the sting of Zephon comes out (`zephon.md`). Besides `cathy55` only five levels have it:
`out1`, `out4`, `out5`, `stone1` and `stone5`. `tools/py/shade_census.py <DAT> 0x100` lists them.

## 2. Waiting (state 20)

On soft ground it plays clip 23 once and goes down. Then it is under the ground, and is not drawn. With
behaviour 8 it turns to its enemy at its usual rate, and springs (state 21) when he is within the
distance of command 22. The mark of command 12, the cone and command 25 do not count. Nothing of this
happens while it does not know of Raziel: a human that passes does not bring it out.

On hard ground it does not wait: it goes to state 5 and walks about (`monster-wander.md`). So do those
of `stone3` and `stone7`.

## 3. Chasing (state 1)

It runs as others do, except while all of this is true. Then it goes down (clip 23):

- its enemy is 0x801 to 0x27FF away and it stands on soft ground;
- a place drawn at random by him, 0x80 to 0xCB away, has a soft floor within 0x155 of his height and
  over the water.

Under the ground it is at that place at once, looking at him, but it takes 1 s for each 0xA00 of way
(x and y added). If he has gone from it by then, 0xCD to 0x27FF, it draws another place and goes on. If
not, or if that place is not good, it springs.

## 4. Coming out (state 21)

It is drawn again, the pad vibrates (strength 0x40, 30 frames), and it plays the attack of its spring
(`monster-ambush.md` §2). From when it begins to go down until that attack is over nothing touches it.

While it goes down and while it comes out, what is under the plane of the face that it stands on is cut off. The
plane is taken when it begins, and does not follow it.

## 5. Differences

- In the original one that loses its enemy under the ground goes to rest there, unseen and out of reach, until it
  chases somebody again. It looks like a mistake. Here it comes out.

## 6. Checked

Without a window, with Raziel 3000 away: they go down, come up 140 to 190 from him and spring, in
`out1`, `stone1` and `stone5`. With him 700 away from the one that waits in `stone5`, it springs from
under the ground.

In the window, in `stone5` with him 2200 from one: its hands, head and body come out of the floor beside him, cut
clean at the ground.
