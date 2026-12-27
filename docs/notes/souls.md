# Souls and the soul suck

How a soul comes out of a dead body, what it does, and how Raziel sucks it in.
Read from the PC binary. In KAIN2, `MON_BirthSoul`, `SOUL_SoulSuck` and
`StateHandlerSoulSuck` are only stubs, so the binary is the source.

Time is in milliseconds. Speeds are per 1/30 s frame, as in the original.

## 1. Birth (CONFIRMED)

- Every monster keeps a soul value, its **juice**. `MON_DefaultInit` sets it
  to `0x1000`.
- A soul that a level has sets its own to `0x2000`, two fifths of a bar.
- The human families set their own:
  - villagers (`vlgra`, `vlgrb`, `vlgrc`, model flags `0x8008`): `0x4000`;
  - `hunter` (`0x4008`) and `wrshp` (`0x2008`): `0x5000`, or `0x6000` for
    the variant that carries a second weapon.
- The humans' dead state (23) quarters the juice and caps it at `0x1000`,
  then runs `MON_DeadEntry`. So every dead human gives `0x1000`.
- `MON_DeadEntry` calls `MON_BirthSoul` when the juice is not 0 and no soul
  is linked to the body yet. `MON_BirthSoul`:
  - creates a `soul` object at the body's bone 1;
  - gives it the body's juice;
  - links the soul and the body to each other.
- The soul's birth state raises it 120. Its largest speeds become 15, 15 and
  17, and the state lasts 1500 ms.

## 2. Floating and fading (CONFIRMED)

- **Bobbing**: every frame its vertical acceleration is `+4`, or `-4` when
  its frame counter `& 31` is 16 or more.
- **Idle** (state 2): across, it brakes by at most 3 a frame.
  - After 3000 ms plus a random part of 3000 ms it wanders (state 5).
- **Fading**: 6500 ms after its creation it fades out in 100 frames of 1/30 s. The
  6500 ms begin again while Raziel sucks.
  - Then it gets the instance flag that puts it in the **spectral realm**.
    `MORPH_SetupInstanceFlags` makes it active only while the world is
    spectral.
  - A soul already in the spectral realm does not fade.
- A soul with a body to go back to can return to it (state 23). Within 250
  of the body it posts the body a message and is gone. That is how a vampire
  that was not finished comes back.

## 3. The soul suck (CONFIRMED, contact INFERRED)

**The button.** In the standing, crouching and walking states it starts the
soul suck state.
- His upper body plays clip 78 (blend 4), then clip 79 in a loop.
- The other two sections stand.
- With the Soul Reaver out, or something in his hand, the draw is clip 94,
  whose event is at time 765.

**Sucking.** Clip 78's event (type 2, value 3) at time 450 sets the sucking
bit.
- While it is set, each frame his senses send every sensed soul his bone 15's
  position.

**The soul flies to him** (state 10):
- It ignores a call from 7000 or farther.
- Otherwise each axis accelerates by `delta * k / distance`. `k` is 16 when
  the soul moves away on that axis and 5 otherwise (`SOUL_CalcAccel`).
- Its largest speeds become 600, 600 and 17, and it still bobs.
- A frame without a call sends it back to idle.

**When it touches him** (its collision message):
- The soul sends him its whole juice and is gone.
- The scripts count one more soul eaten.
- If it had a body, the body learns that its soul is gone, and burns away
  (`particles.md` §14). Until then it stays where it is.

**His health.** He gains `juice * 20000 >> 12`. `0x1000` is 20000, a fifth
of a bar.
- In material his health stops at full. There it also brings the Soul Reaver
  out.

**His clips:**
- a soul reaching him plays clip 80 (blend 2), then clip 79 again (blend 8);
- letting the button go during clip 79 plays clip 47 (blend 3), then he
  stands;
- letting it go during the other clips stands him at once.

## 4. In the engine

- `soul::Soul`:
  - is born from `MonsterBrain::soul`, once, when a human lies dead;
  - bobs, comes to rest, fades into the spectral realm and flies to him.
- A soul is drawn and ticked only in its own realm.
- `soul::Devour` is his state.
  - `PlayerMoves.devours` holds its clips and his bone 15's rest height.
- `Health::devour` adds the juice.
- The window binds `E` to the button, as the original; `--input-script` calls it
  `devour`.
- Tests:
  - `it_rises_above_the_body_and_bobs`;
  - `left_alone_it_fades_into_the_spectral_realm`;
  - `drawn_to_him_it_flies_to_his_bone_and_is_his`;
  - `holding_the_button_he_sucks_in_a_soul_and_gains_health`.
- Headless `city9`, with a temporary probe that killed the nearest villager
  at the start: it lay dead after about 1.8 s, and its soul rose.
  - Raziel held the button 1300 away. The soul reached him about 1.5 s after
    he raised his hands, and his health went back to full.

- A soul that a level has (143 levels) floats where it is, in the spectral realm.
  The one of `train2` waits for the scene that makes it (flag `8` of its record).

## Limits

- A vampire's soul comes out when the water, the sun, fire or a spike kills it
  (`vampire-deaths.md`) or a weapon runs it through (`weapons.md` §6). The Soul
  Reaver does not finish them yet.
- The soul is born at the body's feet, not at its bone 1. It is his rest
  bone 15 it flies to, not the animated one.
- It reaches him within 150 of that point (INFERRED). The original waits for
  its sphere to touch his.
- Not reproduced:
  - wandering (state 5) and fleeing (state 19);
  - a soul flying back to its body (pulling the weapon out returns it at
    once);
  - the controller rumble. The green lights that wind in to him are in
    `particles.md` §21.
- Sucking humans alive (their state 27) is not reproduced.
- He stands while he sucks. Started from the walk, the original keeps his
  legs going.
