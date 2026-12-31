# Play mode

How to play is in the [README](../README.md#play). This page has the details.

`--play` runs the deterministic engine on one archive unit, or on a
whole multi-room level family with `--group <PREFIX>`. What it has and lacks is in
[state.md](state.md). Raziel walks from one level unit to the
next through its doorways, and the units around him stay loaded, alive and
visible (`docs/notes/unit-doorways.md`). From `under1`, where a new game starts,
the doorways join 369 of the 373 units of the archive. The close-out and the
post-milestone consolidation are in
`docs/changes/engine-skeleton/milestone-report.md`. Room collision runs on the
horizontal `X`/`Y` plane of the **Z-up** world, with gravity and the player
camera on `Z` (`docs/notes/up-axis.md`, `docs/notes/engine-collision.md`).

`--group` loads every archived unit named `PREFIX` + digits (ASCII
case-insensitive, numeric-suffix order), the same selection as
`--level-objects --group` and `--level-render --group`. All rooms' placed
records share one world, all room triangles share one collision mesh, and the
player binds the first `raziel` record in family order. `--unit` and `--group`
are mutually exclusive. See `docs/notes/play-group.md`, including the fixed
48-slot tracker limit that a very large family such as `cathy` exceeds.

The per-actor animation store is versioned at `data/clip-labels.json`; a
monster's idle and walk come from its own animation tables instead (see
`docs/notes/monster-animation.md`), so the store matters for the player and
the other states. Lookup
order is `--labels-store <FILE>`, then that repository copy, then the probe's
`~/.sr1_clip_labels.json`. A missing copy falls through; a malformed one fails
loudly with its path. See `docs/notes/clip-label-store.md`.

`--clip-inspect <N> --sra-dir <DIR>` opens a window where every resolved actor
plays clip `N` looped. `[`/`]` change the clip (clamped to the file), `Tab`
cycles the target `.SRA`, `1`..`5` assign the current clip to
idle/walk/jump_up/fall/land, `Z`/Backspace clears pending assignments and Enter
saves them as `visual` evidence to both the probe's home store and
`data/clip-labels.json`, with one reported line per written target and an
explicit `save failed` line per broken one. An empty Enter prints a skip line
and writes nothing. `capture > visual > motion`, and motion never overwrites
visual. It requires a window: `--headless` refuses it with a typed error.

`--clip-assign <SPEC> --sra-dir <DIR>` records the same visual assignment with
no window, so identifying a clip never depends on keyboard focus. `SPEC` is
`HUNTER.SRA:idle=2,walk=7`; the file name is mandatory (`:idle=2` is refused)
and the flag may be repeated for more files. It validates the file against the
resolved actor set and each clip against that file's decoded count, prints
`clip-assign file=HUNTER.SRA idle=2 walk=7`, then writes both stores and prints
the same `saved`/`failed`/version-control lines. A later normal run consumes the
stored labels; playback is never special-cased. It is incompatible with
`--clip-inspect`.

A monster that has not noticed Raziel rests, walks about or goes round by the marks
of its level, as it was placed to do. See `docs/notes/monster-wander.md`.

Windowed mode needs `--textures` and a display:

```text
cargo run -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG>
cargo run -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG> --camera player
cargo run -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG> --unit lost:undrct17
cargo run -- --play --bigfile <BIGFILE.DAT> --textures <TEXTURES.BIG> --unit e3:tower1
```

The window draws the unit's room geometry and the player's live model. The
authored placed-object seed pass is shared by both modes and runs before the
window opens, so the window shows the same live world as the headless run.
Camera mode is set with `--camera`: `fly` is the default, `orbit` circles the
unit, and `player` is a third-person camera behind and above `raziel` that
follows it. `Esc` pauses with `player` and exits 0 with the others. A missing texture page fails loud before the window
opens.

In player camera, `W`/`A`/`S`/`D` drive `raziel` as the camera sees it: `W` is
away from it. The mouse turns the camera. Walls
from the loaded room triangles are solid: the movement is a deterministic
fixed-point swept circle that stops before a wall and slides along it. It is not
the original's four-step solver; see `docs/notes/engine-collision.md`.

Headless mode runs the fixed 60 Hz clock without a window and prints exactly one
line, then exits 0:

```text
engine unit=<name> rooms=<R> placed=<P> admitted=<A> tracked=<T> skipped_markers=<M> inert=<I> unresolved=<U> live=<L> ticks=<N> digest=<16-lowercase-hex>
```

Two read-only 60-tick runs on the shipped corpus print exactly these lines and
repeat byte for byte on a second run:

```text
cargo run -- --play --headless --bigfile <BIGFILE.DAT> --unit under1 --ticks 60
engine unit=under1 rooms=1 placed=95 admitted=3 tracked=3 skipped_markers=92 inert=0 unresolved=0 live=3 ticks=60 digest=cc806bbc7fbad465

cargo run -- --play --headless --bigfile <BIGFILE.DAT> --unit skinnr1 --ticks 60
engine unit=skinnr1 rooms=1 placed=83 admitted=41 tracked=15 skipped_markers=42 inert=0 unresolved=0 live=41 ticks=60 digest=88a35738be61ae20
```

A digest changes whenever the rules that move something in its level do.

Add `--cull-report` (headless only) to print a second, read-only line with the
cull eye, radius and the number of live objects the last tick left visible:
`cull eye=<X>,<Y>,<Z> radius=<R> live=<L> visible=<V> activated=<A> culled=<C>`.

`digest` is FNV-1a 64 over the tick count and, in live-list order, each live
object's class byte, integer position and visible byte, plus, when the object
carries an actor runtime, its relation and four state bytes (`current`,
`queued`, `alternate`, entry/action). It does not include the tracker slot,
wall-clock time, GPU state or hash-map order. It is a
same-platform, same-build gate: the path fold uses the OS-native encoding, so
non-ASCII paths are out of scope across platforms. `--unit` defaults to
`under1`; `--ticks` defaults to 60 in headless mode.

## Finding the way (`--route`)

`--headless --route <PLAN>` looks for a way through the levels and prints it as an input script. It
copies the whole game, tries a move in each copy and goes on from the places that come nearest to
the goal (`src/engine/route.rs`). It is a tool to test the levels; the game itself never uses it.

| Line of the plan | What he does |
|---|---|
| `do SCRIPT` | input as for `--input-script` |
| `go x,y,z NEAR [TRIES] [stay]` | comes within `NEAR` of a place of the unit where he is |
| `unit NAME x,y,z [TRIES] [stay]` | walks into a unit, whose doorway is about there |
| `# ...` | nothing |

- `TRIES` is how many moves it may try (4000 if not said). With `stay` he keeps to the realm where he
  is: doors and lifts stand still in the spectral one.
- All the legs are one game. `script=` is what he pressed; the same script with `--input-script`, from the
  same start, ends at the same place.
- It uses half of the processor's cores. A way that it does not find may still be there: it knows
  walking, jumping, gliding, climbing, swimming, bars and the action button, not fights nor puzzles.

## What the engine does each run

Without a level it opens at the title and the main menu (`docs/notes/menus.md`); with `--unit`
it opens a deterministic engine window (orbit, fly or player camera; player mode is `WASD`,
`Space` jumps, `Ctrl` crouches, `Ctrl`+`Space` high-jumps, the left button of the mouse uses
what is near him (a warp gate too), takes a stunned monster (again: throws it) or attacks, `E`
held sucks souls in, `Q` held aims the weapon in his hand and throws it when let go, `Tab`
shifts between the material and spectral realms (back to material only at full spectral health
and at a `portal`/`wportal`; material health drains and forces the shift; hits remove health and
spectral health running out leads through the dying state to death,
`docs/notes/player-health.md`), `F` cycles the camera, `Esc` pauses with the player camera and
exits 0 with the others), or prints one headless acceptance line with the FNV-1a 64 state
digest.

Fixed 60 Hz clock, 48-slot tracker, name-keyed spawning, 18-stage frame loop, solid room walls,
Z-up gravity with ground/landing, ceiling blocking, the original jump (gravity `-16`, take-off
`154` after the crouch, running jump `83` forward, air control `40`, high jump `195` with crouch
held, gliding; `docs/notes/player-physics.md`) and a Z-up third-person player camera.

The authored placed-object seed pass runs in both windowed and headless modes. `--sra <FILE>`
optionally animates the player mesh from the shipped packed-channel table (presentation only;
each clip plays at a constant time-unit clock rate divided by its own divisor, default 30 fps
for a divisor-100 clip, the original 3000 units/s, `--anim-fps <N>`, `--anim-once`).

The state map follows Raziel's confirmed switches — idle `0`, walk `2`, jump-up `35`, fall `36`,
and landing that hands over to the idle loop; the jump states play their own crouch, take-off,
fall and glide clips (`docs/notes/raziel-animation.md` §4a) — with
`--clip-idle/--clip-walk/--clip-jump-up/--clip-fall/--clip-land` overrides and the `--clip-jump`
all-three shortcut.

Placed monsters get their original creation settings and first AI state (`monsters` line after
`--input-script`, `docs/notes/monster-params.md` §8), and notice Raziel by sight (cone and line
of sight), hearing (not while he stands still or crouches) and proximity, then turn toward him
(`docs/notes/monster-perception.md`; `aware=N` in the same line).

Then they chase him at the speed of their own clips (`docs/notes/monster-combat.md`). They
attack, dodge and circle him with their own clips, and their hits take his health.

He attacks with his own combos, standing and on the run (`docs/notes/player-combat.md`), and the
hand that touches a monster hurts it: it loses health, is thrown back, and without health a
vampire is stunned and a human dies (`docs/notes/monster-combat.md` §8); the window plays the
sound effects (`docs/notes/sounds.md`).

Distance culling follows the player, so offset zones draw their actors
(`docs/notes/play-culling.md`). Current 60-tick digests: `under1` `cc806bbc7fbad465`, `skinnr1`
`cbca714c738af5a8`.
