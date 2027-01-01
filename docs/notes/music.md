# Music

How the original plays the music tracks in `MUSIC\<TRACK>\<TRACK>.SND/.SMP`,
and what the engine does of it. The container itself (header, programs,
zones, waves, ADPCM) is in [`s9-audio-snd.md`](s9-audio-snd.md). The census
behind the numbers here is `tools/py/music_census.py`.

The `EXTRA\MUSIC\*.OGG` files are recordings for the extras menu's music
player. In the game the music is always these sequences, played live by a
small driver over an emulated PlayStation sound chip. That is how it can
change with what happens: the sequences read variables that the game sets.

## 1. Sequences

A sequence starts with `QSMa`.

| Offset | Type | Field |
|---|---|---|
| `+0x04` | u32 | microseconds a quarter note |
| `+0x08` | u16 | ticks a quarter note (480 in all 155) |
| `+0x0A` | u8 | 6 |
| `+0x0C` | u16 | tracks, up to 16 |
| `+0x10` | u32 × tracks | where each track starts, from the start of the sequence |

A track is a run of MIDI-like events: a variable-length wait in ticks, then a
status. Channel events use running status. Their data is two bytes, except
`0xC0` and `0xD0`, which have one. Only `0x90` (note on, velocity 0 lets go),
`0xB0` (controller), `0xC0` (program) and `0xE0` (pitch bend) occur.
`0xFF kind length data` is a meta event of the driver's own (§3).

The `.SND` label table holds places to jump to. A label is counted from the
start of the track that jumps, not from the sequence.

Every one of the 1364 tracks ends with event `0x44`. In 1311 of them it waits
more than 1,000,000 ticks, and the driver never plays an event that far off,
so those tracks just loop for ever.

## 2. Slots, banks and the conductor

- **Banks.** Two `.SND/.SMP` pairs can be loaded at once: bank 0 holds the
  area's track, bank 1 a transition track (`uwtr`).
- **Slots.** Four sequences can play at once, one in each slot. Each slot has
  16 tracks and 16 channels. Notes are tagged with slot × 16 + channel.
- **Sequence 0 is the conductor.** The game loads it in slot 0 and plays it.
  Its single track:
  - sets the starting variables;
  - gives each slot its tempo and volume, then loads sequences 1 to 3 into
    slots 1 to 3 and plays them;
  - loops, reading the 128 shared variables to decide which slots and
    channels to mute or unmute.

Channels start with no program (`0xFF`, silent), volume 127, pan 63 and bend
`0x2000`. Loading a sequence keeps the slot's tempo once it has one. Playing it
again starts its tracks over.

Controllers go by their low four bits:
- `7` sets the channel volume and `10` its pan. Notes already sounding change
  only on channels marked live (`0x49`).
- `11` calls back into the game. The engine does not use it.

## 3. Meta events

| Kind | Bytes | What it does |
|---|---|---|
| `00` | channel | later channel meta events change this channel |
| `01` | slot | later slot meta events change this slot |
| `02` | sequence | load a sequence of this slot's bank into the chosen slot |
| `05` | tempo (3, big end first) | chosen slot's tempo |
| `06` | sequence | chosen slot takes that sequence's tempo |
| `07` | percent | chosen slot's tempo × 100 / percent |
| `08` / `09` | — | play / stop the chosen slot |
| `0E` | volume | chosen slot's volume; sounding notes follow |
| `10` | volume | chosen channel's volume; sounding notes follow |
| `14` / `15` | mask (2) | mute / unmute channels of the chosen slot; a mute lets go of their notes |
| `1A` | program | chosen channel's program |
| `1C` | keys | chosen channel's transpose (pitch only; the zone is chosen by the written key) |
| `24` | variable | variable = whether the chosen slot plays |
| `2E` | count | loop start; 0 loops for ever; up to 4 deep |
| `2F` | — | loop end |
| `31` | — | nothing (a mark next to labels) |
| `32` | label | jump |
| `33` | value, variable | set |
| `34` | from, to | copy |
| `35` / `36` | amount, variable | add / subtract |
| `39`–`3E` | variable, value, label | jump if `==`, `!=`, `<`, `>`, `<=`, `>=` |
| `3F` | variable, bits, label | jump if any of the bits is set |
| `41`–`43` | — | the next meta event takes its byte 0, 1 or 2 from the variable it names |
| `44` | — | end: the slot stops, lets go of its notes and tells the game |
| `49` | — | chosen channel becomes live (volume changes reach sounding notes) |
| `4C` / `4D` | mask (2) | hold / release mutes of channels; held mutes and unmutes wait until released |

`2E` and `44` also stop the driver reading ahead until they are played. Events
are read in passes. In each pass every track plays up to three events that are
due, and passes repeat until none is due.

## 4. Time

The driver steps once every 1024 output samples. Its step is worked out in
whole numbers:

- a step lasts 1,024,000,000 / rate microseconds;
- a tick lasts tempo / ticks-a-quarter microseconds, also cut to a whole number;
- the leftover is added up in units of 1/65536 of a tick.

The step is cut to a whole number of ticks. What is cut off is then added back
against a tick 65,536 times too large, so almost none of it ever comes back.

At 44100 Hz and 600,000 µs a quarter, that is 18 ticks a step instead of 18.58,
so the music plays about 3% slower than written. The engine copies this.

## 5. Notes and voices

A note on a channel with a program goes through the program's zones. Every
zone whose key range holds the written key starts a voice.

**Voices.** 24 voices are kept for music, apart from the sound effects. To
find a voice the driver takes:
1. a free one;
2. else the let-go voice of lowest priority, if it is not above the new zone's
   priority;
3. else the playing voice of lowest priority, on the same condition.

Otherwise the note is dropped.

**Volume.** Every part goes by squares: (v + 1)² − 1, from 0 to 16383.
1. Start from the velocity.
2. Pan by the channel's pan: left (pan > 64) scales down the left side,
   right (pan < 63) the right side.
3. Scale by the zone volume.
4. Pan by the zone's pan. Here each side is worked from the other side.
5. Scale, one after the other, by the channel volume, the program volume, the
   slot volume and the master volume, each `>> 14`.

When a live channel changes later, the velocity counts as v² instead.

**Pitch.**
- Look up (written key + transpose − zone root) in a table running from −60 to
  +24 semitones. Each semitone multiplies the pitch by 2^(1/12), and the root
  is 4096: one sample of the wave for each output sample.
- Add the zone's fine tune: fine × 100 × (the step to the next semitone) ×
  2²³ / 12800, then `>> 23`. That is about fine/128 of a semitone.
- When the channel is bent and the zone has a bend range, the bend
  (0..`0x3FFF`, middle `0x2000`) moves the key by whole semitones of
  `0x2000 / range`, plus a share of the next step.

The tables are in `src/music.rs`. `music_census.py --dll` finds them in the
executable by their values.

## 6. The chip

The game library carries a sound chip emulator of its own for the music. It
renders the music into a buffer that the executable then streams. The
emulator runs at the output rate.
Pitch is scaled by 44100 / rate, so 4096 means 44100 samples a second, which
answers the rate question in `s9-audio-snd.md`. `src/spu.rs` does the same
work at 44100.

- **Blocks.** A voice reads 16-byte ADPCM blocks from the bank. The flags of
  each block work as on the PlayStation:
  - 4 marks the repeat point;
  - 1 ends the block, and with 2 the voice goes back to the repeat point;
  - 1 without 2 silences the voice.
- **Interpolation.** Four samples go through the chip's 512 gaussian weights,
  by the counter's bits 4–11. The emulator keeps the weights four a phase;
  they are the PlayStation's own table.
- **Envelope.** The ADSR envelope follows the two zone words:
  - **attack:** linear or exponential, shift and step from bits 8–15 of the
    first word;
  - **decay:** exponential, shift from bits 4–7, down to (low nibble + 1) × `0x800`;
  - **sustain:** shift, step, direction and mode from bits 6–15 of the second word;
  - **release:** shift from bits 0–4, linear or exponential by bit 5.

  A shift above 11 waits 2^(shift−11) samples between steps, and a rising
  exponential envelope waits four times as long above `0x6000`. A falling
  exponential envelope steps by step × level `>> 15`. The shift rounds down,
  so the level always reaches 0. A division would stall it above 0, and the
  voices would never free.
- **Mixing.** A voice's value is sample × level `>> 15`.
  - **Volume.** The chip keeps a volume register v doubled, and on each side
    takes value × 2v `>> 16`.
  - **Dry mix.** All voices add up into the dry mix.
  - **Reverb send.** Voices whose zone mode is exactly 4 also add up into the
    reverb send.
  - **Output.** Each side is dry × 2 × main volume `>> 13` plus reverb ×
    reverb volume `>> 13`, clamped to ±`0x7FFF`.
  - **Volumes the game sets.** Main volume `0x3FFF` (the options' music
    volume; this is its default) and reverb volume 10000.

  At full volume a voice is therefore about value × v `>> 13`, twice what
  the first version of `src/spu.rs` played. Loud passages clip a little:
  0.13% of ALMA's samples over its first minute.
- **Reverb** (`src/reverb.rs`). The library's reverb is the PlayStation's,
  with the "studio medium" registers of the PlayStation library (mode 3).
  The work area runs from `0xF6F8` × 8 to the end of the chip's 512 KiB.
  `music_census.py --dll` finds both by value. It works like this:
  - Every other sample, a 39-tap filter halves the last 64 samples of the
    send. Two thirds of that go into the reverb taps.
  - The taps are the PlayStation's: same-side and cross reflections, four
    combs, two all-pass stages. Every product is cut to 32 bits, then
    shifted.
  - The output is the two all-pass taps added. It is brought back to full
    rate by a 4-tap filter on odd samples and another on even ones.

  `src/reverb.rs` matches the library's routine sample for sample. The check
  ran that routine on an emulated CPU and fed both the same impulse and
  50,000 samples of noise, several turns of the work area. It is not
  committed because it needs the routine's addresses. The impulse test in
  `reverb.rs` keeps the first echo's values.

## 7. The game

`src/engine/score.rs` plays the first four points in the window; the rest are
read but not yet played.

- **Which track.** Every 30 frames the game looks at the current level:
  - The header pointer at `0xF4` names a two-letter track. In the retail
    archive 371 levels name one of 11 tracks, and 4 name none.
    `music_census.py --levels` finds both realm versions of every one.
  - It adds `ma` or `sp` for the realm the music was started in (`ALMA`,
    `ALSP`, ...).
  - If no name is given, the music fades out with step −1. Then the game
    stops and empties every slot, unloads bank 0 and fades back to 127 with
    step 1, so the next track starts at full volume.
- **Changing track.**
  - Nothing loaded: load the track into bank 0, load sequence 0 in slot 0
    and play it.
  - Another track loaded:
    1. Load the transition bank `uwtr` into bank 1 and set variable `0x7F` to 1.
    2. The conductor plays its way to an end event; every conductor sets
       `0x7F` back to 0 just before it.
    3. On that end, start sequence 0 of bank 1, the bridge, then load the new
       track into bank 0 and set `0x7F` to 1 again.
    4. When the bridge ends, start the new track and unload bank 1.
- **Realm shift.** Shifts are queued (at most three). Each one fades the music
  out with step −3, then stops every slot and unloads bank 0. The next look
  comes at once and loads the other realm's version as a first track.
- **Fades.** A fade moves its level by its step every other driver step, and
  calls back when it reaches the target. The music's master volume is that
  level times the options' music volume over 127; the remaster takes the
  options' volume as 127.
- **Variables from the game.** The game sets the pieces' variables through
  16 *music modifiers* (§8). A `0x5D` message also writes a variable
  directly, but nothing in the levels sends it. The level scripts'
  `game.42.5D(…)` is a camera shake, not this message.
- **Reverb.** The music's chip reverb is set once (§6):
  - mode 3 ("studio medium" of the PlayStation library), volume 10000 on
    both sides, on;
  - every voice is taken off it, and each note puts its voice back on when
    the zone's mode is 4 (1790 of 2486 zones).

  The `.SND` header's reverb mode and depth (`+0x20`, `+0x24`) are never read.
  The executable keeps a second reverb, for the sound effects. It uses the
  same presets, set the same way, but a simpler routine, and is not done.

## 8. Music modifiers

Turning a modifier on writes one variable. Turning it off writes 0 to the
same variable.

| Modifier | Variable = value when on |
|---|---|
| 0, 1, 2, 3, 4 | `0` = 0, 1, 3, 4, 2 ("mood": 0 calm … 4 fight) |
| 5 | `1` = 1 |
| 6 | `2` = 1 |
| 9, 10, 11 | `0x7D`, `0x7E`, `0x7C` = 1 |
| 13 | `0x78` = 1 |
| 14 | `3` = 1 |
| 15 | `0x77` = 1 |
| 7, 8, 12 | none |

`music_census.py --variables` lists what each track tests. All of these
variables are tested by the area tracks. Raising variable 0 to 3 in
`ALMA` roughly doubles the notes played.

**Every frame**, Raziel's own update sets the modifiers from the level he
is in and from his state:

- The level header's flags (`+0xCC`) turn modifiers on and off. They are
  switched only when they change; the game keeps one bit a modifier.

  | Flag | Modifier |
  |---|---|
  | `0x2` | 6 |
  | `0x200` | 9 |
  | `0x100` | 10 |
  | `0x400` | 11 |
  | `0x4000` | 14 |
  | `0x40` | 7 |
  | `0x80` | 8 |

  Flag `0x2` without `0x40` or `0x80` also picks 7 by day and 8 at night
  (`daytime.md`). Neither sets a variable.
- His mode bit `0x40000` → modifier 5. Being in the spectral plane →
  modifier 12.
- The mood is set every frame, first match wins:
  1. flag `0x10`, or his mode bit `0x2000000` → 3;
  2. flag `0x8`, or his senses' flag `0x20` → 2;
  3. flag `0x4` → 1;
  4. flag `0x20` → 4;
  5. otherwise 0.

**The bosses.** Modifier 15 is on as long as Kain or one of Raziel's four brothers that he
fights (Melchiah, Zephon, Rahab, Dumah) exists in the loaded units, alive or not.

**His senses' flag `0x20`.**
- Each frame the flag is cleared.
- Then every instance in his engagement list is looked at. The flag is set
  if one is under `0x1E00` (7680) away and answers query `0x25`. Every
  monster answers 1 to that query.
- The list is looked at only while his health is at least `0x18704` in the
  material realm, or 100 in the spectral one, and not in some of his states.
- The engine takes any monster that is not dying or dead within 7680 of
  him, in 3D. What else enters the original's engagement list is not
  checked.

**Scripts.**
- `game.87 = n` turns modifier n on and `game.88 = n` turns it off.
- In the retail levels only `game.87 = 13` appears: 24 times, in 13 boss and
  puzzle levels, such as `cathy55`, `boss2`, `skinnr9`, `aluka6`.
- `game.77 = n` sets the music volume to n²·2. No level uses it.

**A full reset** sets all 128 variables to 0 and stops the music. It happens
on loading a game, on a new game and on going back to the menu.

The retail levels use flags `0x4` (145 levels), `0x20` (48), `0x2` (47),
`0x200`, `0x400`, `0x4000` and `0x8`. One level each uses `0x40` and
`0x100`.

## Limits

- The window plays the level's track, changes it and follows the realm (§7),
  and sets the variables from the level's flags and the scripts' modifiers
  (§8). A monster close by sets the fight mood (2) as his senses do. The
  engine does not model his mode bits, so modifiers 5 and 3 never come
  from the player. The time-of-day and
  plane modifiers set no variable and are left out. `--music` plays one
  track to a `.wav`, and `--set` changes a variable at a given second.
- The options' music volume is not read; the fades run on the full 127.
- The envelope (§6) follows the PlayStation's steps. The library's
  emulator counts its level in 31 bits with a table of rates; whether the
  two meet at every sample is not checked.
- The driver steps on 1024 samples at 44100 Hz. The remaster steps on 1024
  samples at the device rate, so at 48000 Hz its steps are shorter and hold
  17 ticks instead of 18.
- The music has its own 24 voices and its own mix, apart from the effects.
- Controller 11 (a call into the game) and the pause flag are not used.
