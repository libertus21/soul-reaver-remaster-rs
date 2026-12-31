# Known limits in detail

What is done and what is missing is in [state.md](state.md).

- **Monsters play their original idle and walk clips.** With `--sra-dir`,
  each monster's idle (first idle-list record) and walk (`MON_PlayAnim` enum 2)
  come from its own animation tables, per animation section, and replace the
  stored visual labels (`docs/notes/monster-animation.md`). Their chase, attacks,
  hits and deaths play their own clips too (`docs/notes/monster-combat.md`). An
  idle monster cycles its weighted idles as the original does. Playback
  follows the original clock (3000 units/s), the record's speed and start frame,
  key-frame blending and the slerp into a new clip over its interpolation
  frames, shaped by the record's alpha curve (and the left record's
  out-interpolation).
- **Raziel's sections and confirmed switches.** With `--sra-dir`, Raziel plays
  on his three animation sections (bones `0..13`, `14..49`, `50..65`). Idle
  (55, loop, 6 interpolation frames), move (2, loop, 11), jump-up (35, once,
  0) and fall (36, once, 4) switch as the original's state handlers do.
  Landing has no clip of its own: it hands over to the idle loop with 10
  frames. Analog gaits, held objects and the rest of the player state machine
  are not ported (`docs/notes/raziel-animation.md`).
- **`.SRA` clips are indexed by the object's animation list.** Entries that
  borrow another object's animation (`0x0FACE0FF` + index + name) are resolved
  from the sibling file, so `hunter` (30/30), `wrshp` (39/39) and the villagers
  (26/26) get every animation at its true index. The old scan compacted the
  list and shifted indices (`docs/notes/sra-anim-list.md`). Each clip's
  keyed event list (sound cues and effects) is read and fired per frame as the
  original does (`--animate --list-events`); the window plays those that are sounds.
- **Body animation beyond that is from the packed channel only.** The original SR1
  spline system does not drive actors in the remaster: a read-only Frida capture
  on the live game armed its hooks with zero failures, the spline set selector
  fired 53 times across the live objects, and the sampler fired **zero** times
  for the whole session; `font` was the only object with a non-null spline set,
  while every actor (`raziel`, `sluagh`, `soul`, ...) resolved an empty set with
  clip ids populated but ranges stuck at `0..0`
  (`docs/changes/engine-skeleton/milestone-report.md`, "Post-milestone"). The
  file-side census agrees: zero spline
  descriptors in all 21 actor containers
  (`docs/notes/actor-spline-census.md`). `.SRA` is now read for its
  **packed-channel frame table**: `cargo run -- --animate --sra <FILE>
  --bigfile <DAT> --entry <INDEX>` decodes one frame, and `--play ... --sra
  <FILE>` skins the player mesh from the canonical tick count through an
  explicit integer playback clock (default 30 fps, the original rate; `--anim-fps <N>`,
  `--anim-once`). Non-player
  actors and the spline/keyed producers remain unwired; `.SRM` has no
  hierarchy, so `--pose` is a local cluster rotation only and the
  mesh tears at cluster seams. `.SRL` is a confirmed **voice-line animation
  container** (header, frame count, fps, duration and 48-byte per-frame 3x4
  cells; `docs/notes/srl-animation.md`) but has no channel-to-bone table. `.PMF`
  is decoded: it is a sound bank (`docs/notes/sounds.md`). The consolidated verdict - what was searched, every carrier
  ruled out with its counts, and why the authored data simply does not exist - is
  in `docs/notes/animation-conclusion.md`. The decoder keeps the conservative
  named `Saturate` policy; playback chooses `Loop`/`Once` explicitly because the
  authored wall-clock rate is UNKNOWN (`docs/notes/packed-channel-format.md`).
- **Body-angle provenance is mode-dependent.** The per-slot constructor input is
  a per-frame staging record filled by the animation sampler from the
  object-container animation record; the root uses the object's live aim words.
  The staging array is not loadable at rest, and the per-slot producer split is
  still UNKNOWN; see `docs/notes/angle-array-source.md`.
- **The puzzles were played room by room, not as one game**: some in parts, or without
  their monsters (`docs/notes/puzzles.md`). Some orders of the scripts are not carried
  out yet (`docs/notes/event-runtime.md`).
- **The way is not always open.** In a random walk through 326 levels Raziel fell
  out of 2 of them (`tools/py/roam_levels.py`); he is put back where he last stood
  (`docs/notes/player-physics.md` §7).
- **The realm shift moves geometry, collision, placed objects, the back
  colour, per-vertex colour and distance fog.** The original morph
  (`docs/notes/realm-morph.md`) is reproduced 1:1 for room vertices, placed
  objects with a spectral offset, timing, collision, the clear colour, the
  vertex colour and the fog, but `--group` worlds do not morph.
- **Music reacts to the level and to nearby monsters.** The window plays
  each level's track with the original's driver and chip, and follows level
  and realm changes. The level's flags, the scripts' `game.87`/`game.88`
  modifiers and a monster within 7680 of Raziel set the pieces' variables.
  Two of his mode bits also set them in the original; the engine does not
  model those yet (`docs/notes/music.md` §8).
  The music has its reverb; the sound effects do not have theirs yet.
- **Objects are real archived models, not markers.** `--level-render --objects`
  resolves 375/378 placed names to their `.PCM` OBJECT containers; only
  `campath`, `marker` and `splob` keep a flat marker. Object `type` is authoring
  metadata: the engine keys runtime behaviour on the object name, not on the
  type or the `+0x26` code (see `docs/notes/object-behaviour.md`). The
  `TextureFT3` attribute and colour-blend meanings remain UNKNOWN.
- **Room textures are implemented, with a small unresolved tail.** 99.76% of
  faces address their 12-byte UV record; the 214 `0xFFFF` and 1,160 non-aligned
  tails are counted and drawn flat, never dropped. Face attribute `+0x08` stays
  UNKNOWN.
- **`--group` scans the whole archive per run** (no cached index).
- **Level geometry gaps.** Array C, the face attribute words, the room-local
  group records and the dominant 143,872-byte block stay UNKNOWN; no normal,
  BSP or culling claim is made.
- **Cut content: 30 `Test` levels.** The engine's debug/media load list names
  `Test 1` .. `Test 30`, but no shipped file or archive entry backs them. That
  is the concrete target list for restoration work; absence from the archive
  alone is not proof, because many levels ship loose under `AREA\`.
- **BC7 sRGB (`dxgiFormat` 99) fails loud.** sRGB correctness, resize handling
  and a full mip-chain UI are deferred.
- **Binary startup beyond `run` stays UNKNOWN**, and the loader's post-open error
  rows remain HELD with their existing prefixes pinned by regression tests.
- **The SR2 side is unscoped.**
- **Menu prompts show only the operand token** (no path hint), so a menu-style
  number typed as a path fails downstream by design.
