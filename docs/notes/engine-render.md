# Engine render scene and backend (T9)

T9 is the first slice that produces something visible. It splits rendering into
two pieces that meet at a CPU contract:

- `engine::scene` builds a `RenderScene` from the live list and the loaded
  level. It never imports `wgpu` or `winit`.
- `engine::render_backend` defines `RenderBackend` and the headless
  `NullBackend`.
- `engine::backend_wgpu` implements the trait with wgpu, merging one CPU mesh
  per frame and reusing the existing textured shader/pipeline.

`engine::play` owns the window loop, the camera modes and the headless tick
loop. `main` maps a texture-page failure to exit code 2.

## Scene contract

`RenderScene` carries:

- `camera: CameraView` - a column-major MVP already in render space;
- `transform: SceneTransform` - the unit-extent normalisation;
- `items: Vec<DrawItem>` - draw order, each with `mesh`, integer `world`
  translation, `visible` and `class`;
- `meshes: Vec<MeshData>` - shared source meshes with scene-wide material
  indices and a per-vertex `r, g, b` buffer parallel to `positions` (empty when
  the room authors no colour lists);
- `material_pages: Vec<Option<u16>>` - material 1 is the flat fallback
  (`None`), later entries are `TEXTURES.BIG` pages in first-use order;
- `background: [u8; 3]` and `fog: Option<Fog>` - the realm-blended clear colour
  and, when the unit authors a usable `[far, near]` range, its linear fog.

## Vertex colour and fog

The shared `TVertex` keeps stride 24. The former 4-byte pad slot at offset 20 is
now the vertex colour: `wgpu::VertexFormat::Unorm8x4` at `shader_location 2`,
holding `[r, g, b, 255]` little-endian. `merge_scene` builds it from each mesh's
`colors` (white when the room authors no colour lists), and the textured viewer
fills it with opaque white so its output is unchanged. The vertex shader passes
it through as a varying and the fragment shader multiplies it into the final
colour: `lit * color.rgb`.

**Brightness (2026-12-18).** What carries the level's light (`MeshData::lit`,
alpha 0 in the vertex) is drawn as `texture * color * 255 / 128`: 128 is the
texture as it is. That is the original's `texture * color * 2`, for rooms and
for objects. All of it is mixed and stored in the values that are shown; the
original asks for no sRGB surface and no sRGB texture. Before, a light of the
viewer's shader darkened the rooms and the surface's sRGB encoding lightened
everything. Only a mesh without colours (the editor's) keeps that older look.

The window asks for a second view of its surface, one that does not encode. OpenGL has none, and
wgpu falls back to it on old cards (an Intel HD 4000 here). Until 2026-12-26 everything was then drawn
too light: a byte of `10` came out as `47` and `80` as `BC`. There the surface itself now takes the values
as they are.

The fog uniform travels with the MVP in the same buffer and in the same WGSL
`Uniforms` block: `fog_color` (`vec4<f32>`) followed by `fog_params`
(`near`, `far`, `enabled`, unused). The buffer is 96 bytes (64 + 16 + 16), which
satisfies the 16-byte alignment rule. The vertex stage computes
`fog = clamp((far - distance) / (far - near), 0, 1)` and the fragment shader
`mix(fog_color, lit, fog)`. As in the original (CONFIRMED in its shader for the classic
graphics), `distance` is the one from the eye to the corner, not the depth, so there is more
fog at the sides of the picture; and the fog goes evenly from corner to corner of a face. The
distance is worked out from the clip space, whose sides are divided by the lengths of the first
two rows of the matrix. It is in **render** units, so the level-unit `near`/`far`
are multiplied by `SceneTransform.scale` when the uniform is written; the fog
factor is therefore independent of the scene transform. The fog colour is the
realm-blended back colour (INFERRED), in the values that are shown. A unit with no fog range sets `enabled` to
`0`, which keeps the factor at `1.0`.

Handles are stable: the room is handle 0, live-object names get `1..` in
first-use live order, and duplicate names share one handle. The level mesh is
the room geometry; live objects are resolved by name through the existing
object parser and textured-mesh builder. An unresolved name gets a stable empty
handle rather than changing the handle numbering.

## Faces seen from behind

The game draws only the front of a face: of the rooms, the objects, the monsters and Raziel. A face
to be seen from both sides is twice in its file, once each way round
([object models](object-models.md)). The files of the rooms and of the models go round a face the
same way. This is CONFIRMED: the original asks for it once, and each of its shaders says whether it
wants it.

What it does draw from behind are the flat particles of the effects, and the pieces of something
that broke are among them (INFERRED from the shape of their record). Here
`MeshData::both_sides` marks the pieces and the grey sheet of a warp gate, and `merge_scene` adds
their faces a second time, the other way round. The viewers of single files and the editor go on
drawing both sides of everything.

It shows most when the camera goes into something: from inside a pushable block nothing of the block
is drawn. Until 2026-12-28 its inside filled the screen, as when Raziel drops into the pit of `push1`.

## Determinism

Scene construction is a pure function of the live state and the static assets:

- the live arena is walked in live order, never in hash order;
- name-to-handle and page-to-material maps are `BTreeMap`s used for lookup
  only, never iterated to produce order;
- the material table is filled in first-use order;
- no wall clock, RNG or `Instant` participates.

`the_same_live_state_builds_the_same_scene_twice` builds the same state twice
and compares the whole scene (items, handles, meshes, material pages). It fails
if the live walk becomes unordered; the PR evidence records the temporary
`HashMap` perturbation and its failure.

The scene does not change the canonical `WorldState` fold. **All seven existing
determinism goldens are untouched by T9.** The new check is a separate,
independent gate in `scene.rs` tests.

## Reuse, not a fork

The room mesh, object meshes, page decoding and camera math come from the
existing asset layer and `src/render.rs`:

- `level::read_entry_room_mesh_textured` / `read_entry_room_mesh`;
- `object::ModelResolver::textured`;
- `object_texture::{PageBank, scene, flat_textures}`;
- `render::{fit_bounds, OrbitCamera, FlyCamera, view_proj, mat_bytes,
  open_core, upload_rgba_texture}`;
- `render::{textured_uniform_layout, textured_texture_layout,
  build_textured_pipeline}`.

The last three functions were extracted from the viewer's textured setup so the
viewer and the engine call one pipeline definition. The extraction is
mechanical: the shader source, vertex layout, depth state, blend state and
texture layout are identical, and the viewer's argument handling and output are
unchanged.

## Fail-fast texture pages

`SceneAssets::load` decodes every room page before a window exists. The play
driver then builds the initial scene and decodes every page it references,
including the player model. A missing or out-of-range page is a
`RunError::Texture` (exit code 2) reported before the event loop is created.

## Runtime coverage

Verified in the development environment:

- headless `under1` run completes the fixed tick loop through `NullBackend`;
- a two-page synthetic `TEXTURES.BIG` with the real archive exits 2 with the
  exact out-of-range page, before any window;
- the four legacy CLI argument-parsing outputs are byte-identical before and
  after;
- headless player movement is measured, not assumed (see below).

Not verified on the development machine (no interactive display):

- the actual window presentation and the visible textured frame;
- mouse orbit/pan/zoom in the window;
- camera drag orbit and the visual frame in player mode.

These remain manual playtest items for the milestone report.

## Player movement diagnostic

`--play --headless --input-script <SPEC>` (`button:ticks`, and `forward+jump:20` for buttons together) runs a bounded, deterministic input
sequence and prints one parseable line. `SPEC` is a comma-free sequence of
`button:ticks` pairs applied from tick 0, where `button` is `forward`, `back`,
`left`, `right`, `jump`, `action`, `crouch`, `shift` and so on, `wait` for none,
or a place of the level as `x/y`: the stick then points there whatever the camera
does (`-9000/-15200+jump:20` jumps that way). `x/y/r` runs around it at the distance `r`,
against the clock, or with it when `r` is negative. And `enemy` steers him to the nearest
monster. `--player-pos x,y,z` puts him there, also in a unit that has no `raziel` record. The end
of each step prints a line
`step=N unit=... at=x,y,z grounded=...`, and the nearest monster with `left=`, how many are not beaten yet. Each step presses at its first tick and
releases at the boundary tick, so the run length is exact. A script always runs
to its own end; an explicit `--ticks` may only extend the idle tail.

```
movement ticks=60 start=0,0,0 end=0,240,0 dx=0 dy=240 dz=0 blocked_ticks=0 grounded=1 player_bound=1
```

- `start`/`end`/`dx dy dz` are integer world units (`Z` is up).
- `blocked_ticks` counts ticks where the sampled movement axis was non-zero but
  the committed horizontal delta was zero. It separates "input never arrived"
  (zero, player moves) from "collision refused the step" (equal to the moving
  ticks).
- `player_bound` is `FrameState::player()` presence; `grounded` is the vertical
  resolver's last result.
- `--abilities HEX` gives him those ability bits (`abilities.md`), with a window too.
- `--player-pos X,Y,Z` overrides the authored record before the first tick. It
  is a test aid, not gameplay, and is the escape hatch for a bad spawn without
  editing level data.

The diagnostic deliberately measures the same fixed ticks as the acceptance
run: text can only come from stdout, and no wall clock, RNG or window is
involved. It runs only with `--headless`.

### The `under1` finding

The authored `raziel` record is the only one in the real archive and sits at
`0,0,0`. Before the fix, `forward:60` printed:

```
movement ticks=60 start=0,0,0 end=-13,33,0 dx=-13 dy=33 dz=0 blocked_ticks=0 grounded=1 player_bound=1
```

A 300-tick run ended at the same `(-13, 33)`: the input reached the simulation,
but the horizontal sweep slid back and forth inside a pocket of walls. The
cause was not the spawn point. The collision mesh projected every near-vertical
triangle to the horizontal plane without keeping its vertical extent, so walls
from the rooms stacked above and below `0,0,0` became phantom barriers at that
`X`/`Y`.

`WallTriangle` now keeps `min_up`/`max_up`, and `first_contact` skips a wall
whose source triangle does not overlap the body span
of the player. After the fix the same command prints:

```
movement ticks=60 start=0,0,0 end=0,240,0 dx=0 dy=240 dz=0 blocked_ticks=0 grounded=1 player_bound=1
```

The full 4-units-per-tick translation now commits from the authored spawn in
every direction, and the default headless digest is unchanged because no input
is applied without a script.

The span is now the one of his own model, 212 to 515 units over the feet
(`player-physics.md` §7).

## Player camera contract

`CameraMode::Player` shows what `FrameState::follow_view` gives. Where that
camera stands and how it moves is in `follow-camera.md`; it is part of the
simulation, because his stick is read from it.

- `--cam-distance <N>` (100..=5000) and `--cam-height <N>` (0..=5000, over his
  feet) override where it stands; out-of-range and non-numeric values are typed
  parse errors.
- Dragging with the mouse calls `FrameState::turn_camera`.
- The near plane of this camera and of the scenes' is 16 world units away. It
  was a part of the level's size before, and cut walls open in big levels.
