# cutscene-script-animation - host animation cues from an armed event script

`--cutscene` also reads the unit's armed event script for animate actions
(`docs/notes/event-binding.md`) and schedules them on the player's actor, using
the script's host as the animation source (`UNDHOST.SRA` on Raziel's skeleton).

## Timeline rules
- Walk the VM actions on the shared 60 Hz script clock (`script_clock.rs`):
  `game 0x31` adds `2 * n`; `game 0x76` resolves the voice id through the
  runtime voice table (`sr1.dll`) to `<root>/TRACKS/<lang>/<NAME>.OGG`
  (case-insensitive), blocks one tick to confirm playback starts and only waits
  for a previous voice to end. Timers run concurrently with voice playback.
- Animate actions (`Kind::Animate`): `0x65` sets the host descriptor
  (`ObjId::Desc`), `0x1E` the clip index, `0x66` the end frame; each play
  attribute emits a cue at the current clock when a clip is known: `0x29`
  (mode 1) -> once, `0x2A` (mode 2) -> loop. `0x6B` (commit, mode 0) only
  holds the section at its start in the original and emits no cue; `0x0E`
  stop is ignored. The script sets host/clip/frame before the play.
- Host: descriptor table entry -> type-1 instance id at `+8` -> placed slot
  whose `level::authored_instance_id` matches -> record name (`undhost`).
- Token gate: like `script_voice`, the script's voice ids resolve to stems and
  `parse_voice_name` scene tokens; if the script has voices and none matches
  `token` (case-insensitive) -> `None`. A script with cues and no voices is
  accepted. Any parse, table, file or host failure -> `None`.

## Game-start intro (`under1`, token `EGL`)
`--unit under1 --cutscene EGL` uses under1's primary `control == -1` signal:
host descriptor 3 -> `undhost`, with cues at ticks 0 (clip 2, once, end 0),
337 (3, end 0), 497 (0, end 20), 1460 (0, loop, end 0), 1641 (5), 2095 (1, end
12), 2239 (12, loop, end 3), 2847 (6), 3747 (7), 4387 (8). The same signal
carries the player PuppetShow (`P 0x4E` / `P 0x20 = 3` / `P 0x4F`) and the
marker placement (`P 0x4C/0x4D`).

## MOVIE1 (signal 0, host descriptor 3 -> placed `undhost`)
Headless `--unit movie1 --cutscene ORC --ticks 4000` prints:
- `tick=380 clip=2 mode=once end_frame=12` (timers 90 + 100)
- `tick=581 clip=3 mode=once end_frame=12` (timer 100 after the one-tick voice)
- `tick=781 clip=0 mode=once end_frame=12`
- `tick=981 clip=1 mode=once end_frame=12`
- `tick=1102 clip=12 mode=loop end_frame=3`

## Who plays: the player's skeleton
The script's host is the animation **source**; the cues play on **Raziel**:
- the host `.SRA` (`UNDHOST.SRA`) is loaded on the player's bone count (66):
  it decodes 13 clips there (0 = 101 frames / divisor 150; 1 = 49/150;
  2 = 151/150; 3 = 61/300; 12 = 49/150). With the placed `undhost` model's
  1-bone count the same file is flat garbage.
- `P 0x4E` / `P 0x20 = 3` start PuppetShow: RAZIEL clip 0 loop with a 3-frame
  blend. Each cue swaps the player actor to the host animation and forces its
  clip; `P 0x4F` restores the player's own animation and the normal idle
  (clip 55).
- `P 0x4C = desc.pos` / `P 0x4D = desc.rot` are **timed placement updates**:
  each writes the marker's position (or facing) to the **simulation** player
  when its statement runs (`FrameState::place_player` / `face_player`). The
  placement persists into gameplay and physics grounds the player, so the
  render position and the player camera agree. Headless mode never applies
  them, so the headless digest does not change.

## Applying cues
- `VmObject 0xD/0x0E` actions: the target is a type-7 descriptor name
  (`vmoface05`, `vmounder02`, ...). In the original `0x0E` sets bit 2 of the
  VMO flags and `0x0D` clears it (enable/disable). The script timeline records
  them and headless prints `script-vmo object=<name> tick=<tick> enabled=<bool>`;
  windowed logs `script-vmo applied ...` when the tick arrives. The scene draws
  these parts by themselves (`vmo-table.md`); these cues are only diagnostics.
- Headless prints `script-anim host=<host> tick=<tick> clip=<clip> mode=<once|loop> end_frame=<end_frame>`
  per cue before the tracker lines; the digest is unchanged (presentation only).
- Windowed (`PlayApp::apply_script_anim`, after `cutscene.update`): at
  `puppet.start_tick` the player actor gets RAZIEL clip 0 loop (blend = the
  `0x20` value); each due cue swaps the player actor to the host `.SRA` loaded
  on Raziel's slot count and forces the clip (`interp_frames = end_frame`, the
  G2 crossfade, `leave_frames: 0`, `torso: false`); at `puppet.end_tick` the
  player's own animation is restored. While a cutscene clip is held the normal
  player state clips (`follow_player`) do not clear it; the placed `undhost`
  actor is no longer forced.

## Playback semantics (confirmed against the original's G2 path)
- Section time: 3000 units/s (100 per authored 1/30 s frame), so the 60 Hz
  `ActorAnimation` clock (50 units per tick) matches; frame =
  `floor(time / divisor)`; fps = `3000 / divisor`.
- Mode 1 (once) clamps on the last frame and holds; mode 2 (loop) wraps the
  whole clip; that matches `PlaybackLoop::Once`/`Loop` in the engine.
- The script `end` value (`0x66`) is a **crossfade duration**, not a playback
  limit: the original blends from the previous pose into the new clip over
  `end * 100` units (end 12 = 0.4 s, end 3 = 0.1 s), then plays the full clip.
  The windowed cue maps it to the engine's `interp_frames` (`end` frames of
  100 units each).
- The script `start` value (`0x28`) is the start time in frame units
  (`start * keylist[+1]`); every cutscene script sets start 0 and the port
  plays from frame 0.
- Packed playback uses the clip's own frame count for its end, so no end clamp
  is applied. `UNDHOST.SRA` clips: 0 = 101 frames / divisor 150; 1 = 49/150;
  2 = 151/150; 3 = 61/300; 12 = 49/150.

## Limits
- Placement updates go to the simulation in windowed play (the player camera
  follows them from the restore tick and Raziel walks camera-relative after
  the intro); the section count/range machinery (`host+0x194`/+0x1B8) is not
  ported; a nonzero script `start` (none in the cutscene scripts) is not
  applied.
- VMO enable/disable cues are data and diagnostics only. What draws those parts
  is in `vmo-table.md`.
- Camera/voices are unchanged; `undhost` itself is no longer animated by the
  script; windowed diagnostics print `script-anim applied actor=raziel
  host=<h> tick=<t> clip=<c>` when a cue is forced (first MOVIE1 cue at tick
  380, about 6.3 s in).

## Sound actions
- Script `Kind::Sound` actions (`0x0D` start, `0x0E` stop, `0x7F` volume, `0x80` pitch) are scheduled as `SoundCue` entries with the target sound descriptor index and value. Headless prints `script-sound sound=<n> tick=<t> action=<start|stop|volume|pitch> value=<v>` per cue; windowed logs `script-sound applied ...` when due. No SFX mixer/playback yet.

- PlayApp keeps mo_active: object -> enabled updated from the script-vmo applied cues, for the diagnostics.
- `PlayApp` mantiene `sound_state: descriptor -> (playing, volume, pitch)` desde los `SoundCue` aplicados; el mezclador real de SFX sigue pendiente.
- Host animation cues are also forced on the placed actor whose name matches the script host (`ActorAnimations::force_clip_by_name`) so non-player host models play the same clip timeline; the override is cleared at the PuppetShow end.
