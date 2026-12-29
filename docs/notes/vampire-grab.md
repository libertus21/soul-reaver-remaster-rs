# Grabbing and throwing a stunned monster

Bare hands only stun a vampire (`monster-combat.md` §8). To finish it,
Raziel takes it while it is stunned and throws it.
- Into water, sunlight, fire or onto spikes, it dies. That part is the next
  step.

KAIN2 has `MON_GrabbedEntry`, `MON_Thrown*`, `MON_Impact*`,
`MON_LandOnFeet*` and `StateHandlerGrab` only as stubs. This is read from
the PC binary. The monster states are the KAIN2 `MonsterState` numbers.

## 1. Taking it (CONFIRMED, the arc INFERRED)

- The attack button goes through `StateHandlerDecodeHold`. With an engaged
  grab target and nothing in his hand, the button posts `0x1000002` instead
  of an attack.
  - The data is 1 when the target's query 0 is negative, that is when it is
    stunned. With 0, the monster only notes it.
- With the Soul Reaver out his hands are not free: he cannot take it
  (`soul-reaver.md` §5).
- The target is taken when it is:
  - within 640 across;
  - within 256 in height;
  - in front of him, at most `0x555` to each side (CONFIRMED).
- `MON_DefaultMessageHandler` on `0x1000002` with data:
  - the player becomes its enemy;
  - it goes to state 10.

## 2. His grab state (CONFIRMED)

- His data block's pointer at file `+0x14` is a table of throw records. The
  seventh is a held monster's: `57, 6, …, 10`.
  - He plays clip 57 with blend 6 (section 2 stands, clip 0 with blend 3).
  - When it ends, clip 55 loops with blend 3, on his legs only (section 0). His torso
    (section 1) stays at the end of clip 57, so he holds the monster over his head.
  - Byte 9 (10) is the blend back to the idle state.
- A blow that lands on him makes him let go: it falls at power 10.
- The attack button while he holds it throws it at power 100 (the binding is
  INFERRED; the original posts the throw from its pad decoder).
- The stick turns him while he holds it (INFERRED).

## 3. The monster

**State 10, in his grip:**
- action 4, then action 14 (struggling) in a loop;
- it hangs from his hand (CONFIRMED), linked to him at his bone 49 like a weapon:
  - its bone 2 is turned as his bone 49 is;
  - its bone 3 is where his bone 49 is. So its clip moves the body around the hand;
- it breaks free when its combat block's `+0x08` ms have passed (state 14,
  action 15). It hangs from the hand until that clip ends. Then he lets go, and it
  falls from there (state 4). He can still throw it in state 14.

| Monster | Grip (variant 0 / others), ms |
|---|---|
| `skinner` | 6000 / 5500 |
| `ronin` | 7000 / 6500 |
| `wallcr` | 4000 / 3500 |
| `morlock` | 3000 / 2500 |
| `aluka` | 5000 / 4500 |
| `hunter`, `wrshp` | 6500 |
| `vlgra`, `vlgrc` / `vlgrb` | 7000 / 8000 |
| bosses | 4000 |
| `sluagh`, `vwraith`, `kain` | 0: never taken |

**`0x1000003`, the throw:**
- it leaves from where it hangs, upright;
- across at the power along his facing, up at 50;
- falling by 8 a frame;
- it turns back toward him;
- state 11, action 16 in a loop.

**State 12, against a wall:** action 17 and `0x3000` damage. It stays where it hit until
the clip ends, and then goes to state 4.

**State 4, falling:** action 19 in a loop, or 20 after breaking free (state 14 also ends
here). It drops from rest, 16 faster a frame.

**The floor.** A body in the air has landed when the floor is within 100 under its feet, or
as near as it moves across in a frame. It is put on the floor.

**State 15, landing:**
- action 21 after a throw, otherwise action 18 (so also after a wall or his grip);
- only its clip moves it. The clips after a throw differ (CONFIRMED in the data):

| Model | Clip of action 21 | Travel of its root |
|---|---|---|
| `skinner` | 28 | 610 |
| `morlock` | 28 | 576 |
| `ronin` | 27 | 0 |
| `wallcr` | 38 | 0 |

  So a `skinner` thrown at a fire rolls into it, and a `ronin` stops short of it. The aim
  (`vampire-deaths.md` §6) goes from its body sphere, so its feet land before the target;
- a hard landing hurts by its fall speed (per frame):

| Fall speed | Damage |
|---|---|
| -101 or slower | 0 |
| -102 to -246 | `0x1000` |
| -247 to -349 | `0x2000` |
| faster | `0x3000` |

- Without health afterwards it is stunned again; otherwise it fights on (13).

## 4. In the engine

- `grip::Grip` is his state, and `PlayerMoves.grips` reads the record.
- `grip::Flight` is the throw.
- `MonsterBrain::grab`, `throw`, `hit_wall`, `land` run states 10, 11, 12,
  14 and 15.
- `FrameState::tick_grip`:
  - takes a stunned monster on the attack button, before the attack;
  - hangs it from his hand (`Grips::held_at`, `MonsterBrain::hung_by`) in states 10 and 14.
- `play::hang_body` draws it turned with his hand (`weapons::clutched`).
- `PlayerClip.kept` keeps his torso at the end of the grab.
- `FrameState::tick_flights` moves the thrown body:
  - a wall stops it, and it drops when the clip of the blow ends (`MonsterBrain::falls`);
  - the floor lands it (`Flight::lands`).
- Tests:
  - `a_stunned_vampire_in_his_grip_breaks_free_after_its_time`;
  - `a_body_he_holds_hangs_from_his_hand_until_it_breaks_free`;
  - `a_body_in_his_hand_turns_with_it_and_hangs_by_its_bone_3`;
  - `thrown_against_a_wall_it_is_hurt_and_lands`;
  - `a_throw_flies_about_twelve_hundred_across`;
  - `a_body_lands_a_little_above_the_floor_once_it_left_it`.
- Headless `skinnr1`, with a temporary probe that stunned a `skinner` in
  front of him:
  - he took it; clip 57 then 55;
  - the button threw it 1250 across, up to 136 above the floor;
  - it landed, rolled with its clip, and was stunned again.
- Headless `huba17`, `huba16` and `cathy22`, with a temporary probe that put a `skinner`, a
  `ronin` and a `wallcr` in his grip:
  - the root of each hangs 280 to 415 above his feet;
  - thrown, they fly from there, and land or hit a wall;
  - left alone, they struggle, drop from the hand and land.
- Headless `fill1`: a blow landed on him while he held a stunned `morlock`, and it fell at power 10 (the drop).

## Through a doorway

He takes hold of a monster whatever unit it stands in, to throw it or to run it through
(`FrameState::takes_hold`). Here one of another unit first comes into his (`Region::fetch`),
in the tick when he presses the button. One that he lets go of beyond the doorway belongs to
the unit there from then on, and one that he is running through crosses the doorway with him.

## Limits

- A monster without the bones or clips to hang by is held 200 in front of him (ours).
- In the simulation the place of the hand changes at once from the grab to the hold. Only
  the picture blends.
- The flight's travel is truncated to whole units each tick, as in the original.
- The 100 of the floor only count once the body has been higher than that (ours). It matters
  only for a body let go lower.
- A monster placed in the air starts in state 4 too (`monster-params.md` §8).
