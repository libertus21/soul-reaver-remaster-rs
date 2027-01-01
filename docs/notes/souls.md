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

- **Walls** and floors push its sphere out, whatever it does, and its speed stays: it goes along them.
- **Bobbing**: every frame its vertical acceleration is `+4`, or `-4` when
  its frame counter `& 31` is 16 or more.
- **Idle** (state 2): across, it brakes by at most 3 a frame.
  - After 3000 ms plus a random part of 3000 ms it strolls (state 5).
- **Strolling** (state 5): to a place at random up to 1000 from where the level put it, or from where it
  is if a body gave it. It needs no floor there. Its largest speeds are 10, 10 and 17, and it gains at most 2 a frame. Within 100
  it rests again.
- **Keeping away** (state 19): its enemy mask has Raziel's bit, so while it knows of him it goes straight
  away from him, at most 15 a frame on each axis, gaining 2. If 500 that way are not free it takes the
  nearest of eight ways that is. It notices him all round: seen from 2400, heard from 1200, near
  from 640, and remembers him for 1 s (`monster-perception.md` §1). A `sluagh` is its enemy too.
  Ghosts eat souls (`monster-combat.md` §8h). One that he drew and let go knows him.
- **Fading**: 6500 ms after its creation it fades out in 100 frames of 1/30 s. The
  6500 ms begin again while Raziel sucks.
  - Then it gets the instance flag that puts it in the **spectral realm**.
    `MORPH_SetupInstanceFlags` makes it active only while the world is
    spectral.
  - A soul already in the spectral realm does not fade.
- **Going back** (state 23): when the weapon is pulled out of a vampire, or the water leaves a drowned
  one, the body calls its soul.
  - One that is in the other realm by then is gone at once, and the body gets up.
  - Else it flies to 160 over the body, gaining at most 16 a frame, with the largest speeds that it had. On its way it
    does not fade or answer to his suck. Within 250 across it is gone, and the body gets up.

## 3. The soul suck (CONFIRMED)

**The button.** In the standing and crouching states it starts the soul suck state.
- As he walks or runs it stops him. He hears no other button or stick until he stands, and then sucks if
  it is still held.
- Turning on the spot, or with the sneak button held, he does not take it.
- As he swims only his upper body goes into the state: his legs swim on.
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
- After every 11 frames in a row in which it touches a wall, if it goes away from him, a line is drawn from his bone 2 to its own. When a wall is in
  between, it is put there, on his side. A soul has only two bones, so what is read for its own is
  not its own; the engine takes its middle.
- A frame without a call sends it back to idle, or away from him: it knows him by now.

**When it touches him** (its collision message): its sphere, 65, meets one of the two of his body, 107 and 108
(`player-combat.md` §4). It rises and falls at most 17 a frame, so a fast one that is higher than him
passes over him and comes back.
- The soul sends him its whole juice and is gone. Sound 8 plays where it was, and the pad shakes
  (`sounds.md`, `pad.md`).
- Its body may leave a maggot (`player-health.md` §5b).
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
  - bobs, rests, strolls, keeps away from him, fades into the spectral realm, flies to him, and
    goes back to its body (`wake_body`).
- A soul is drawn and ticked only in its own realm.
- `soul::Devour` is his state.
  - `PlayerMoves.devours` holds its clips, and his bones 15 and 2 at their keys. His legs have a
    clip of their own, so the two are put together as he plays them.
- `Health::devour` adds the juice.
- The window binds `E` to the button, as the original; `--input-script` calls it
  `devour`.
- Tests:
  - `it_rises_above_the_body_and_bobs`;
  - `left_alone_it_fades_into_the_spectral_realm`;
  - `drawn_to_him_it_flies_to_his_bone_and_is_his`;
  - `holding_the_button_he_sucks_in_a_soul_and_gains_health`;
  - `on_his_way_he_stops_before_he_sucks_and_only_if_the_button_is_held`;
  - `what_souls_fly_to_follows_his_chest_and_his_legs`;
  - `drawn_through_a_wall_it_stays_at_its_side_of_it`;
  - `it_strolls_about_its_place`, `it_keeps_away_from_him_and_from_walls`,
    `it_flies_back_to_its_body_and_he_does_not_draw_it`;
  - `he_runs_a_stunned_vampire_through_and_wakes_it_by_taking_the_staff_back`, with its soul on the way.
- Headless `city9`, with a temporary probe that killed the nearest villager
  at the start: it lay dead after about 1.8 s, and its soul rose.
  - Raziel held the button 1300 away. The soul reached him about 1.5 s after
    he raised his hands, and his health went back to full.

- A soul that a level has (143 levels) floats where it is, in the spectral realm,
  and keeps to that place.
  The one of `train2` waits for the scene that makes it (flag `8` of its record).

## 5. The soul of a human that is alive (CONFIRMED)

**Who.** Villagers, `hunter` and `wrshp`. One whose health is `0x1000` or less, which is every villager, or
one that kneels before him (`monster-combat.md` §8k). Not one that is dead or dying, or stone.

**Where.** The nearest of them nearer than 512 across, from `0x63` below his feet to `0x280` above, and at
most 60 degrees aside, up or down, as he presses the button. Not with something heavy in his hands.

**Raziel.** He goes to 220 from it at once and faces it, and raises his hands with clip 94, whatever he
holds. In all else it is the state of §3, and souls near him come too. What he gets plays no clip.

**The human**, state 27:
- It plays action `0x25` once and looks at him.
- Its juice goes into him, `n * 0x1000 * 33 / 5000` a frame, `n` being its thousands as he began. So
  whatever it had is his in 5 s. The `0x4000` of a villager is four fifths of a bar.
- The pad shakes harder the less is left: big, `0x80 - 0x80 * left / (n * 0x1000)`, 15 frames.
- With nothing left it falls over, dead, and sound 8 plays as for a soul. No soul rises, and its body
  disappears. He closes his hands.
- A blow that hits it ends it too. Of one killed then a soul rises with a quarter of what was left,
  `0x1000` at most.

**Let go** before that it collapses (state 9): action `0x1E`, and then action 5 over and over. After 60 s
its juice is `0x4000`, and it gets up. Until then he can suck again, and if less than `0x2000` is left
it dies at once and he gets nothing.

In the engine: `monster_sip.rs`.

## Limits

- A vampire's soul comes out when the water, the sun, fire or a spike kills it
  (`vampire-deaths.md`) or a weapon runs it through (`weapons.md` §6).
- While a clip blends into the next, his bone 15 is already where the next has it.
- Without his model on disk, it reaches him within 150 of that point.
- It looks for him every 4 ticks (ours). In the original each monster has its turn.
- In the original, a body whose weapon is gone takes the nearest one within 1000 that nobody holds, so one laid
  down there before the soul is back kills it again. Not here.
- The green lights that wind in to him are in `particles.md` §21.
