# Sounds

How the sound effects of the original work, and what the engine does with them.
The data was matched with `tools/py/sound_census.py`; the rules come from the
original's own code and are written here in our words.

## 1. Banks

- The archive has a bank for each object that sounds and for each level:
  `\kain2\sfx\object\<name>\<name>` and `\kain2\area\<level without digits>\bin\<level>`,
  each as a pair `.pnf` (`FNPa`, the list of numbers) and `.pmf` (`FMPa`, the sounds).
- The archive index keeps no names. Its first word is a hash of the path:
  backwards, without `\`, in capitals, with `v = letter - 0x1A`; a count `k`, a
  sum of `v` and an exclusive or of `v * k`, joined as
  `((((k << 12) + sum) << 12) | xor) << 3 | type`. The type is the place of the
  extension in `pcm crm tim smp snd smf snf`; with any other, the extension is
  hashed too and the type is 0. `path_hash` of the tool does it.
- `FMPa`: `u16` count at `+8`, entries from `+16`:

| Offset | Field |
|---|---|
| `+0` | `u16` sound number, the one that everything asks for |
| `+2` | `u16` wave number |
| `+4` | priority, parent, volume, pan, centre note, fine (signed, 1/128), note, highest note, mode, padding: 16 bytes |
| `+20` | `u32` size; the samples are 12 bytes less |
| `+24` | `u32` rate: 22050 in the archive, 11025 in seven loose copies. The remaster plays wave `0xD3` at 7358 |
| `+28`, `+32` | `u32` loop start and end, in samples; both 0 for none |
| `+36` | mono 16-bit samples; the next entry starts after them |

- There are 433 numbers in 1081 copies. Only 5 and 177 differ between copies, and
  no number that the data asks for is missing. So the engine keeps one index of
  all the banks, and reads the samples when a sound is first played.
- **Loose banks.** The game folder also has 23 banks as loose files, every
  one in `AREA\<area>\BIN\<level>.PMF` next to its `.PNF`. None of them has
  an entry in the archive.
  - The original asks for a file by its `\kain2\...` path. When the archive
    index has no entry for that path, it reads the file from the disk
    instead. So these banks are what those levels load.
  - 18 of the 23 levels exist only as loose files too: `lair`, `undrct`,
    `movie`, `retreat9` and others.
  - Their 49 sounds all use numbers the archive already has. 42 are
    identical copies.
  - The other 7 are older takes of the same sounds: sounds 326, 184 and 425
    at 11025 Hz, with 425's loop halved.
- **Which copy plays.** When a bank loads, the original registers each of its
  sounds only if the number is not registered yet, so the first bank loaded
  keeps a number. The engine reads the archive's banks first and the loose
  ones after, in name order, so the 11025 Hz takes are never heard. The
  original would play them only if their level's bank were the first to bring
  the number. Banks that always stay loaded, like Raziel's, make that unlikely.
- `--pmf <FILE.PMF>` lists a bank's sounds. `--sound <N> --out <FILE.wav>`
  writes one of them. `sound_census.py --loose` compares the loose banks with
  the archive.

## 2. Pitch, volume and side

- A pitch of 0 is the sound's own. The rate is
  `22050 * (pitch / (4096 * 2^((note - centre + fine/128) / 12)) + 1)`.
- Volumes go from 0 to 127 and count by their square, `(v + 1)^2 - 1`. The volume
  asked for, the tone's, and both pans multiply each other. A pan of 63 or 64 is
  the middle; away from it only the other side gets quieter.
- 24 voices at most. A new one takes the place of the least important one.

## 3. Sounds of an object or a place

An object's data has at `+0x28` a pointer to its sounds. A level has at
`+0xE8`/`+0xEC` the count and the list of its places with sounds, 36 bytes each:
pointer to the sounds, id, 12 bytes of the running game, `i16` position (`+20`),
"one realm only" (`+28`) and "spectral" (`+32`). 114 levels have them.

The sounds start with `BE EF`, a count and a padding byte. Each one:

| Offset | Field |
|---|---|
| `+0` | kind: 0 by itself, 1 asked by a script, 2 object destroyed, 3 hit, 4 thrown |
| `+1` | how many numbers; one is taken at random |
| `+3` | when: bits 0 to 3 dawn, day, dusk, night; 4 spectral; 5 material; 6 only while drawn; 7 only while burning |
| `+4` | `u16` reach |
| `+6`, `+8` | `i16` pitch, `u16` spread |
| `+10`, `+11` | volume, spread |
| `+12` | kind 0: first wait, time on, time off, each with its spread, in frames of 1/30 s. Others: wait and spread |
| `+18` / `+14` | the numbers, `u16` (kind 0 / others) |

The lists of `oracle4`, `cathy8` and `cathy18` count one more than they have; the
reading stops there.

- Kind 0 waits, plays for its time on, stops for its time off, and starts again. With
  no time off it never stops: the time on is then how often its volume and pitch
  change. Out of its realm, its hours or its reach it stops and waits.
- Kinds 2, 3 and 4 play once when that happens to the object. A weapon is hit when it
  falls to the floor and when it flies into something. Staffs then play sound
  `21`, torches and stakes `41`. A torch that burns also plays `45` when thrown.
- "Only while burning" is a torch (type bit `0x20`) that burns, as in
  `torch-light.md`. The two `always` sounds of `hndtrch` are its crackle.
- The scripts name a sound as `object.7E(n)`: `.0D` starts it, `.0E` stops it,
  `.7F(change, frames)` moves its volume and `.80(change, frames)` its pitch. A
  place is named by its id.
- 16 of these sound at once, besides everything else.
- The volume falls in a straight line to 0 at `reach`. A reach of 0 is heard
  everywhere. Sounds are heard from the player, or from the camera while a scene
  has one, and the side comes from where the camera looks. What is near goes
  to the middle.

## 4. Sounds of the clips

An event of type 0 in a clip (`sra-anim-list.md` §6b) is a sound: number, volume,
pitch and reach, four `i16`. From volume 1000 on it needs a state of the one who
plays it, and is skipped for now. Sound `45` in Raziel's clips is heard only with a
burning torch in his hand. Steps and the swing of the blows come from here.

## 5. Sounds that code plays

Some sounds are not in any data: the game's code plays them with a number, pitch,
volume and reach at a place. They use the same distance and side as a clip sound.

| When | Sound | Pitch | Volume | Reach | Where |
|---|---|---|---|---|---|
| A monster takes a blow | `0x15` | 650 | 80 | 15500 | the monster |
| somebody goes through the water fast (`water.md` §6); not while it still sounds | `1` | 0 | 75 | 3500 | Raziel |
| a monster goes under the water | `1` | -200 | 120 | 10000 | the monster |
| a monster drowns, until it is dead (`vampire-deaths.md` §3) | `0x23` | 600 | 80 | 10000 | the monster |
| a soul or a weak ghost reaches the one that sucks it in | `8` | -450 | 80 | 3500 | where it was |
| a villager cowers (`monster-combat.md` §8k) | `0x1CA` | -100 | 92 | 3500 | the villager |
| the same, a `vlgrb` | `0x1CB` | 0 | 88 | 3500 | the villager |
| Raziel shifts between the realms, also when his material health runs out | `0x1D9` | 0 | 127 | 32767 | Raziel |
| Raziel dies; the hum of what he does stops | `0x1D9`, `0x1D9`, `0x12`, `0x1D9` | 50, 25, -220, 50 | 120 | 3500 | Raziel |

Blows of two special kinds (`0x10` and `0x20`) play no sound in the original. Their
meaning is not known, and the engine's blows are not of those kinds.

**The hum of the powers** (CONFIRMED). Raziel has two voices for sounds that change while
they last. In each frame they take his place, and a pitch and a volume between the first and
the last. All reach 3500. Two powers of the glyphs start a row of them when he begins:

| Power | Frame | Voice | Sound | Pitch | Volume | Frames |
|---|---|---|---|---|---|---|
| force | 0 | 1 | `0x0C`, a loop | 0 to 125 | 80 | 77 |
| force | 77, 87, 94, 102, 112, 117 | 1 and 2 by turns | `0x0D`, a clap | 0, 50, -20, 100, -100, 30 | 100, 95, 80, 75, 65, 60 | each until the next of its voice; the rest is cut at 127 |
| sound | 0 | 1 | `0x13`, a loop | 600 to 750 | 60 to 120 | 50 |
| sound | 50 | 1 and 2 | the same goes on, and `0x14`, a loop | 1000 and 1030 | 120 | 30 |
| sound | 80 | 1 and 2 | the same | 1000 and 1030 | 120 to 0 | 60 |

Water and fire have none. Stone and sunlight have theirs from their clips: these have commands
(`sra-anim-list.md` §6b, type 2), and command `0xB` starts a sound from a table of four:

| Index | Sound | Pitch | Volume | Fade | When |
|---|---|---|---|---|---|
| 0 | `51`, a loop | -100 | 120 to 0 | 90 frames | stone, clip `113` at key 59 |
| 1 | `353`, a loop | 0 | 80 to 0 | 90 frames | sunlight, clip `206` at key 1 |
| 2 | `8` | -260 | 90 | none: it plays to its end | blows with the Soul Reaver of the spectral realm |
| 3 | `418` | -200 | 95 | none: it plays to its end | blows with the Soul Reaver of fire |

The clips of the blows have both of the last two, and the kind of the blade picks one. That of the
material realm has none.

**What he does** (CONFIRMED) also sounds on his first voice:

| When | Sound | Pitch | Volume | How long | Reach |
|---|---|---|---|---|---|
| he gathers a force bolt with bare hands | `0x0C`, a loop | -100 to 0 | 40 to 90 | 45 frames, then it stays until the throw is over or he gives up | 10000 |
| the same with the Soul Reaver | `0x0C`, a loop | -100 to 0 | 50 to 85 | the same | 10000 |
| he slides down a slope too steep to stand on | `0x1E`, a loop | 0 | 60 | until he stands; it does not follow him | 3500 |
| Dumah stamps and Raziel cannot move | `0x33` | -200 | 120 | 60 frames; it does not follow him | 3500 |
| he has gone twice around something | `0x30` | 100 | 100 | to its end | 3500 |

The numbers of the bare hands are in his data block, from `+0x38`: `i16` pitch from and to,
`i16` volume from and to, and at `+0x40` an `i32` time: 6144, where 4096 is a
second.

`engine::hum` has all of these but the last, which is a sound of §5's first table in the engine.

Other sounds of the code wait for what they belong to: the gliding wind, a soul
being drunk, the death of a monster whose soul flies away, and the voices of each
kind of monster when it is stunned or burns.

## 6. The engine

`sfx` reads the data. `engine::noises` decides what each object and place does,
`engine::speakers` mixes, and `engine::soundscape` joins them with the units around
the player. It only listens: the simulation and its digest do not know of it, and
`--mute` or a headless run open nothing.

## Limits

- Kinds 2, 3 and 4 play for weapons or when a script asks, but not when something
  happens to other objects.
- Monsters and other objects on fire do not count as burning.
- Of the sounds that code plays, only those of §5 are in. Reverb and music are
  missing.
- The original seems to exchange left and right for these sounds. Here what
  is on the right sounds on the right. It was not compared with the running game.
