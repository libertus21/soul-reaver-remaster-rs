//! CPU render scene: a pure description of what a backend should draw.
//!
//! This module deliberately does not import `wgpu` or `winit`. It turns the
//! live list plus the loaded level into [`RenderScene`], which a backend turns
//! into GPU work. The split keeps the simulation deterministic and testable
//! without a window.
//!
//! Scene construction is a pure function of the live state and the static
//! assets: it walks the live arena in live order (never a hash map), assigns
//! mesh handles in first-use order and remaps every local material page into
//! one scene-wide table in first-use order. The same state therefore produces
//! the same draw order, the same handles and the same material table.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::engine::class::RenderClass;
use crate::engine::collision::CollisionMesh;
use crate::engine::interaction;
use crate::engine::lighting::{self, Floors, Lights, Shine, Whose};
use crate::engine::live::{LiveArena, LiveId, LiveObject};
use crate::engine::next_rooms::{Look, NextRooms, ScreenPart};
use crate::engine::realm::{self, Realm};
use crate::engine::shatter::{Debris, Seams};
use crate::engine::torchlight::{self, Glow};
use crate::engine::spells::Place;
use crate::engine::weapons::turned_point;
use crate::engine::daytime::Daytime;
use crate::engine::dissolve::{Cut, Dissolving};
use crate::engine::marks::{Body, Mark, Skin};
use crate::engine::world::World;
use crate::level::{self, LevelError, TerrainGroup};
use crate::engine::world::LevelData;
use crate::object::{self, ModelResolver, ObjectError};
use crate::object_texture::{self, PageBank};
use crate::render;
use crate::sra::SraAnimation;
use crate::textures::TexturesError;
use crate::vmo::{self, Air, Moment};

/// Stable identity of one mesh inside a [`RenderScene`].
///
/// Handles are assigned deterministically: the level mesh is always `0` when a
/// room is present, then live-object meshes get `1..` in first-use live order.
/// Duplicate names share one handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MeshHandle(pub u32);

impl MeshHandle {
    /// The level/room mesh handle.
    pub const LEVEL: Self = Self(0);

    pub const fn index(self) -> u32 {
        self.0
    }
}

/// One source mesh in model space (objects) or world space (the room).
///
/// `material_indices` are 1-based into this mesh's own `pages`; value `1` is
/// the flat fallback. The scene builder remaps them into the scene-wide table.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SourceMesh {
    pub positions: Vec<[f32; 3]>,
    /// How each vertex takes the light, or empty.
    pub corners: Vec<object::Corner>,
    pub uvs: Vec<[u8; 2]>,
    pub indices: Vec<u32>,
    pub material_indices: Vec<u16>,
    pub pages: Vec<u16>,
    /// Per-render-vertex `r, g, b`, parallel to `positions` and filled by
    /// [`morph_room`] from the room's material/spectral colour lists. Empty
    /// when the room authors no colour lists; the shader then draws white.
    pub colors: Vec<[u8; 3]>,
    /// The faces whose texture moves; each has three vertices.
    pub moving: Arc<Vec<object::MovingFace>>,
    /// Of a room: each three vertices are a face, and its texture goes on past its corners.
    pub room: bool,
}

impl SourceMesh {
    /// The same, `size` times as big.
    fn sized(mut self, size: [f32; 3]) -> Self {
        if size != [1.0; 3] {
            self.positions.iter_mut().for_each(|at| *at = [0, 1, 2].map(|axis| at[axis] * size[axis]));
        }
        self
    }

    pub(crate) fn from_room(room: level::RoomMesh) -> Self {
        let count = room.vertices.len();
        let uvs = if room.uvs.len() == count {
            room.uvs
        } else {
            vec![[0, 0]; count]
        };
        let material_indices = if room.material_indices.len() == count {
            room.material_indices
                .iter()
                .map(|&material| u16::from(material))
                .collect()
        } else {
            vec![1; count]
        };
        Self {
            positions: room.vertices,
            corners: Vec::new(),
            uvs,
            indices: room.indices,
            material_indices,
            pages: room.pages,
            colors: Vec::new(),
            moving: Arc::new(room.moving),
            room: true,
        }
    }

    pub(crate) fn from_textured(mesh: object::TexturedMesh) -> Self {
        Self {
            positions: mesh.positions,
            corners: mesh.corners,
            uvs: mesh.uvs,
            indices: mesh.indices,
            material_indices: mesh
                .material_indices
                .iter()
                .map(|&material| u16::from(material))
                .collect(),
            pages: mesh.pages,
            colors: Vec::new(),
            moving: mesh.moving,
            room: false,
        }
    }

    /// Turn it as a placed record says.
    fn turn_placed(&mut self, rotation: [i16; 3]) {
        let normals = self.corners.iter_mut().map(|corner| &mut corner.normal);
        crate::pose::turn_placed(self.positions.iter_mut().chain(normals), rotation);
    }

    /// It with the textures its faces have `count` frames of 1/30 s after the
    /// game began.
    pub(crate) fn moved(mut self, count: u32) -> Self {
        self.turn_to(count);
        self
    }

    fn turn_to(&mut self, count: u32) {
        for moving in self.moving.iter() {
            let corners = 3 * moving.face..3 * moving.face + 3;
            let (Some(record), Some(uvs)) = (moving.at(count), self.uvs.get_mut(corners.clone())) else { continue };
            uvs.copy_from_slice(&record.uvs);
            let known = self.pages.iter().position(|&known| known == record.entry).unwrap_or_else(|| {
                self.pages.push(record.entry);
                self.pages.len() - 1
            });
            if let Some(materials) = self.material_indices.get_mut(corners) {
                materials.fill(known as u16 + 2);
            }
        }
    }
}

/// One mesh after the scene-wide material remap. `material_indices` are
/// 1-based into [`RenderScene::material_pages`].
#[derive(Debug, Default, Clone, PartialEq)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    /// How each vertex takes the light, until it is lit.
    pub corners: Vec<object::Corner>,
    pub uvs: Vec<[u8; 2]>,
    pub indices: Vec<u32>,
    pub material_indices: Vec<u16>,
    /// Per-vertex `r, g, b`, parallel to `positions`; empty draws white.
    pub colors: Vec<[u8; 3]>,
    /// The colours are the light of the level, 128 for the texture as it is: the shader adds no light of its own.
    pub lit: bool,
    /// From this vertex on, the colours are drawn as they are, without the texture.
    pub plain_from: Option<usize>,
    /// The marks on its skin, and where each vertex is on the model at rest. Both are empty without marks.
    pub marks: Vec<Mark>,
    pub rest: Vec<[f32; 3]>,
    /// How transparent it is, `0x1000` for all.
    pub faint: u16,
    /// Of a room: each three vertices are a face, and its texture goes on past its corners.
    pub room: bool,
    /// Its faces are drawn from behind too, as those of what flies apart.
    pub both_sides: bool,
}

/// One draw submission: a mesh plus its integer world translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawItem {
    pub mesh: MeshHandle,
    pub world: [i32; 3],
    pub visible: bool,
    pub class: u8,
    /// Draw only inside this part of the screen; `None` is all of it.
    pub part: Option<ScreenPart>,
}

/// One particle: a square of a texture page that faces the camera, or lies flat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sprite {
    /// Its middle in level units, and half of its side.
    pub at: [f32; 3],
    pub half: f32,
    pub page: u16,
    /// The square of the page: left, top, right, bottom.
    pub uv: [u8; 4],
    /// 128 leaves the texture as it is.
    pub colour: [u8; 3],
    pub part: Option<ScreenPart>,
    pub flat: bool,
}

/// Uniform transform that normalises the merged scene into the same unit
/// extent the legacy viewer frames. Applying it to a world point yields render
/// space, where the reused orbit/fly cameras operate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneTransform {
    pub center: [f32; 3],
    pub scale: f32,
}

impl SceneTransform {
    pub const fn identity() -> Self {
        Self {
            center: [0.0; 3],
            scale: 1.0,
        }
    }

    pub fn apply(&self, point: [f32; 3]) -> [f32; 3] {
        [
            (point[0] - self.center[0]) * self.scale,
            (point[1] - self.center[1]) * self.scale,
            (point[2] - self.center[2]) * self.scale,
        ]
    }
}

impl Default for SceneTransform {
    fn default() -> Self {
        Self::identity()
    }
}

/// Linear distance fog read from the level, in **level units**.
///
/// `near` and `far` are the blended `[far, near]` pair (`engine::realm::fog`).
/// A pair with `far <= near` is not a usable range and is dropped, so a unit
/// without fog data draws with no fog term.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fog {
    pub near: f32,
    pub far: f32,
}

impl Fog {
    /// Fog from the level's `[far, near]` pair, or `None` when the range is
    /// degenerate (`far <= near`, which includes the zero pair of a unit with
    /// no fog data).
    pub fn new(far: u16, near: u16) -> Option<Self> {
        (f32::from(far) > f32::from(near)).then_some(Self {
            near: f32::from(near),
            far: f32::from(far),
        })
    }

    /// Fog factor for a distance from the eye in render units.
    ///
    /// Render space scales
    /// every level point by `scale` ([`SceneTransform::apply`]), so the
    /// level-unit `near`/`far` are scaled by the same factor here. `1.0` is no
    /// fog (at or before the near plane) and `0.0` is full fog (at or past the
    /// far plane).
    pub fn factor(&self, depth: f32, scale: f32) -> f32 {
        let near = self.near * scale;
        let far = self.far * scale;
        if far <= near {
            return 1.0;
        }
        ((far - depth) / (far - near)).clamp(0.0, 1.0)
    }
}

/// Camera view consumed by a backend. The matrix is column-major and already
/// in render space; the scene never reads a clock or a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraView {
    pub mvp: [[f32; 4]; 4],
}

impl CameraView {
    pub const fn identity() -> Self {
        Self {
            mvp: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }
}

impl Default for CameraView {
    fn default() -> Self {
        Self::identity()
    }
}

/// The complete CPU scene: draw order, shared meshes, material table, camera.
///
/// `material_pages[0]` is the flat fallback (`None`); every later entry is a
/// decoded page from `TEXTURES.BIG` and how it is drawn ([`object::Paint::of`]). Material index `m` (1-based) is
/// `material_pages[m - 1]`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct RenderScene {
    pub camera: CameraView,
    pub transform: SceneTransform,
    pub items: Vec<DrawItem>,
    pub meshes: Vec<MeshData>,
    pub material_pages: Vec<Option<u16>>,
    /// Frame clear colour: the level's back colour blended by the realm.
    pub background: [u8; 3],
    /// Linear distance fog blended by the realm, in level units; `None` when the
    /// unit authors no usable fog range.
    pub fog: Option<Fog>,
    /// The particles, drawn over everything else.
    pub sprites: Vec<Sprite>,
    /// Light without a texture.
    pub beams: Vec<crate::engine::glows::Beam>,
    /// The shadows on the floor.
    pub shadows: Vec<crate::engine::shadows::Shadow>,
    /// Light over the whole picture; 1 is white.
    pub flash: [f32; 3],
    /// The warp gate that shows another room.
    pub gate: Option<crate::engine::next_rooms::GateCut>,
    /// The air of the rooms seen through doorways.
    pub airs: Vec<crate::engine::next_rooms::RoomAir>,
}

impl RenderScene {
    /// Number of materials, including the flat fallback.
    pub fn material_count(&self) -> usize {
        self.material_pages.len()
    }

    /// Put a mesh in it whose corners are where they go.
    pub fn add(&mut self, mesh: MeshData) {
        self.items.push(DrawItem { mesh: MeshHandle(self.meshes.len() as u32), world: [0; 3], visible: true, class: RenderClass::Unclassified.code(), part: None });
        self.meshes.push(mesh);
    }

    /// Visible draw items in scene order.
    pub fn visible_items(&self) -> impl Iterator<Item = &DrawItem> + '_ {
        self.items.iter().filter(|item| item.visible)
    }

    /// Resolve `handle` to its mesh.
    pub fn mesh(&self, handle: MeshHandle) -> Option<&MeshData> {
        self.meshes.get(handle.index() as usize)
    }

    /// Fog factor for a view depth in render units; `1.0` (no fog) when the
    /// unit authors no fog range.
    pub fn fog_factor(&self, depth: f32) -> f32 {
        match self.fog {
            Some(fog) => fog.factor(depth, self.transform.scale),
            None => 1.0,
        }
    }

    /// Uniform fog values: `near` and `far` in render units, an enable flag and
    /// one unused slot. The flag is `0.0` when there is no fog, so the shader
    /// keeps the factor at `1.0` regardless of depth.
    pub fn fog_params(&self, fog: Option<Fog>) -> [f32; 4] {
        match fog {
            Some(fog) => [
                fog.near * self.transform.scale,
                fog.far * self.transform.scale,
                1.0,
                0.0,
            ],
            None => [0.0; 4],
        }
    }
}

/// Why a scene could not be loaded or built.
#[derive(Debug)]
pub enum SceneError {
    Level(LevelError),
    Object(ObjectError),
    Textures(TexturesError),
    Empty,
}

impl SceneError {
    /// A texture-page failure must exit 2 before a window opens.
    pub fn is_texture(&self) -> bool {
        matches!(self, Self::Textures(_))
    }
}

impl From<LevelError> for SceneError {
    fn from(error: LevelError) -> Self {
        Self::Level(error)
    }
}

impl From<ObjectError> for SceneError {
    fn from(error: ObjectError) -> Self {
        Self::Object(error)
    }
}

impl From<TexturesError> for SceneError {
    fn from(error: TexturesError) -> Self {
        Self::Textures(error)
    }
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Level(error) => write!(f, "{error}"),
            Self::Object(error) => write!(f, "{error}"),
            Self::Textures(error) => write!(f, "{error}"),
            Self::Empty => write!(f, "the selected unit produced no renderable room geometry"),
        }
    }
}

impl std::error::Error for SceneError {}

/// The per-frame root facing the scene builder applies to the player mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerFacing {
    /// The live player whose mesh is re-skinned this frame.
    pub player: LiveId,
    /// The binary yaw (`4096` units per turn) the frame produced.
    pub yaw_binary: f32,
    /// Decoded animation slot poses for this tick, when `--sra` is active.
    pub animation: Option<Vec<crate::pose::SlotPose>>,
}

/// One live actor's presentation pose for this frame.
///
/// `yaw_binary` is the produced root yaw (zero when the record carries none)
/// and `animation` is the decoded clip for this tick, or `None` for the rest
/// pose. The pose is keyed by [`LiveId`], so two instances of the same model
/// with different motion maps never share a re-skinned mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct ActorPose {
    pub actor: LiveId,
    pub yaw_binary: f32,
    pub animation: Option<Vec<crate::pose::SlotPose>>,
    /// Animation events the actor's clip crossed this frame (sounds and
    /// other keyed effects; the window plays the sounds).
    pub events: Vec<crate::sra::AnimEvent>,
    /// Presentation-only world position override (cutscene placement); `None`
    /// draws the actor at its live object's position.
    pub position: Option<[i32; 3]>,
    /// The same for the angles it is placed with (a weapon in a hand).
    pub rotation: Option<[i16; 3]>,
}

/// A unit seen through a doorway: where it lies, the part of the screen it
/// shows in and its objects. One that is not seen has no part, but some of its
/// objects are elsewhere.
pub struct Beside<'a> {
    pub name: &'a str,
    pub shift: [i32; 3],
    pub part: Option<ScreenPart>,
    /// Its objects that scripts put in other units, and the part of the screen
    /// those show in: none for the unit of the player, which is all of it.
    pub visitors: BTreeMap<LiveId, Option<ScreenPart>>,
    pub live: &'a LiveArena,
    pub poses: &'a [ActorPose],
    pub shine: HashMap<LiveId, Shine>,
    pub skins: HashMap<LiveId, Skin>,
}

/// Static scene assets plus the memoized object-model cache.
///
/// The cache is memoization only: it never changes the scene produced by the
/// same live state, so scene construction stays deterministic.
pub struct SceneAssets {
    level: SourceMesh,
    transform: SceneTransform,
    spawn: Option<[f32; 3]>,
    resolver: Option<ModelResolver>,
    cache: BTreeMap<String, Option<SourceMesh>>,
    /// Where each object that broke comes apart, without its bones.
    seams: BTreeMap<String, Option<Seams>>,
    /// Morph weight the room positions were last evaluated at (`None` = never).
    room_shown: RoomShown,
    background: [u8; 3],
    fog: Option<Fog>,
    /// Clip files already read, by path. One that does not decode is `None`.
    clips: BTreeMap<(PathBuf, String), Option<Arc<SraAnimation>>>,
    /// The level's lights, how far into the spectral realm they are, the back
    /// colours the floor gives Raziel and the monsters, and how the scripts
    /// have each object lit. Without lights objects keep the shader's light.
    lights: Option<Lights>,
    weight: i32,
    floors: Floors,
    /// The unit of the player, in small letters.
    unit: String,
    shine: HashMap<LiveId, Shine>,
    skins: HashMap<LiveId, Skin>,
    debris: Vec<Debris>,
    glow: Option<Glow>,
    /// The frames of 1/30 s since the game began, for the textures that move.
    count: u32,
}

impl SceneAssets {
    /// Load the room geometry and, when requested, validate its texture pages.
    ///
    /// Page validation happens here, before any window exists: a missing or
    /// out-of-range page is a [`SceneError::Textures`] (exit 2). The returned
    /// bank is moved to the wgpu backend once the window opens.
    pub fn load(
        path: &Path,
        unit: &LevelData,
        textures: Option<&Path>,
    ) -> Result<(Self, Option<PageBank>), SceneError> {
        let room = load_room(path, unit)?;
        let spawn = room.spawn;
        let level = SourceMesh::from_room(room);
        if level.positions.is_empty() || level.indices.is_empty() {
            return Err(SceneError::Empty);
        }
        let (center, scale) =
            render::fit_bounds(&level.positions).map_err(|_| SceneError::Empty)?;
        let bank = match textures {
            Some(path) => {
                let bank = PageBank::open(path)?;
                // Decode every room page now, before the event loop exists.
                let _ = object_texture::scene(&bank, &level.pages)?;
                Some(bank)
            }
            None => None,
        };
        let resolver = ModelResolver::load(path)?;
        let lights = load_lights(path, unit);
        Ok((
            Self {
                level,
                transform: SceneTransform { center, scale },
                spawn,
                resolver: Some(resolver),
                cache: BTreeMap::new(),
                seams: BTreeMap::new(),
                room_shown: RoomShown::default(),
                background: [0; 3],
                fog: None,
                clips: BTreeMap::new(),
                lights,
                weight: 0,
                floors: Floors::default(),
                unit: unit.name.to_ascii_lowercase(),
                shine: HashMap::new(),
                skins: HashMap::new(),
            debris: Vec::new(),
                glow: None,
                count: 0,
            },
            bank,
        ))
    }

    /// Replace the room geometry with another unit's, keeping the model resolver.
    ///
    /// This is the geometry half of a world swap: the render room, its fitted
    /// transform and its raw spawn become the new unit's, and the per-name
    /// object-mesh cache is cleared so no mesh from the old unit survives. The
    /// archive-wide [`ModelResolver`] is reused because object models are keyed
    /// by name, not by unit; nothing unit-specific is cached in it. Texture pages
    /// are decoded lazily by the backend, so no page bank is touched here.
    pub fn reload(&mut self, path: &Path, unit: &LevelData) -> Result<(), SceneError> {
        let room = load_room(path, unit)?;
        let spawn = room.spawn;
        let level = SourceMesh::from_room(room);
        if level.positions.is_empty() || level.indices.is_empty() {
            return Err(SceneError::Empty);
        }
        let (center, scale) =
            render::fit_bounds(&level.positions).map_err(|_| SceneError::Empty)?;
        self.level = level;
        self.transform = SceneTransform { center, scale };
        self.spawn = spawn;
        self.cache.clear();
        self.room_shown = RoomShown::default();
        self.fog = None;
        self.lights = load_lights(path, unit);
        self.unit = unit.name.to_ascii_lowercase();
        if self.resolver.is_none() {
            self.resolver = Some(ModelResolver::load(path)?);
        }
        Ok(())
    }

    /// Take the room of `look`, the unit `name`, and leave it the one that was here:
    /// neither is read again, so both are there to draw at once.
    pub fn trade(&mut self, look: &mut Look, name: &str) {
        std::mem::swap(&mut self.level, &mut look.mesh);
        std::mem::swap(&mut self.lights, &mut look.lights);
        std::mem::swap(&mut self.room_shown, &mut look.shown);
        std::mem::swap(&mut self.transform, &mut look.fit);
        std::mem::swap(&mut self.spawn, &mut look.spawn);
        self.fog = None;
        self.unit = name.to_ascii_lowercase();
    }

    pub fn transform(&self) -> SceneTransform {
        self.transform
    }

    /// Move the room vertices to the realm's morph weight, blend the per-vertex
    /// colours and take the realm's back colour and fog.
    ///
    /// `world` must be the unit this room was loaded from. A textured room mesh
    /// repeats each face's three vertices, so render vertex `k` is room vertex
    /// `faces[k / 3][k % 3]`; an untextured one is the room vertex list itself.
    /// Positions and colours are only rewritten when the weight changes, and
    /// the colour blend uses [`realm::ONE`] because the level carries no
    /// light-scale field.
    pub fn apply_realm(&mut self, world: &World, realm: &Realm, day: &Daytime) {
        let [material, spectral] = Self::own_back(world, day);
        self.background = realm.back_color(material, spectral);
        self.set_fog(Self::own_fog(world, realm, day));
        morph_room(&mut self.level, &mut self.room_shown, world, realm, day);
        self.weight = realm.vertex_weight();
    }

    /// The back colour of the unit in each realm.
    pub fn own_back(world: &World, day: &Daytime) -> [[u8; 3]; 2] {
        let morph = &world.morph;
        [day.look(morph.hours.as_ref()).air.map_or(morph.back_color, |(back, _)| back), morph.spectral_back_color]
    }

    /// The colour behind all and of the fog, on its way to that of the unit.
    pub fn set_back(&mut self, back: [u8; 3]) {
        self.background = back;
    }

    /// The fog, `[far, near]`, that a script has instead of the unit's.
    pub fn set_fog(&mut self, [far, near]: [u16; 2]) {
        self.fog = Fog::new(far, near);
    }

    /// The fog the unit has now, `[far, near]`.
    pub fn own_fog(world: &World, realm: &Realm, day: &Daytime) -> [u16; 2] {
        let morph = &world.morph;
        realm.fog(day.look(morph.hours.as_ref()).air.map_or(morph.fog, |(_, fog)| fog), morph.spectral_fog)
    }

    /// How the scripts have each object of the unit lit, for the next scenes.
    pub fn set_shine(&mut self, shine: HashMap<LiveId, Shine>) {
        self.shine = shine;
    }

    /// The marks on the skins of the unit, for the next scenes.
    pub fn set_skins(&mut self, skins: HashMap<LiveId, Skin>) {
        self.skins = skins;
    }

    /// The light of a torch in the unit, for the next scenes.
    pub fn set_glow(&mut self, glow: Option<Glow>) {
        self.glow = glow;
    }

    /// The frames of 1/30 s since the game began, for the next scenes.
    pub fn set_count(&mut self, count: u32) {
        self.count = count;
    }

    /// What broke and still has pieces, for the next scenes.
    pub fn set_debris(&mut self, debris: Vec<Debris>) {
        self.debris = debris;
    }

    /// The colours of a level's light on an object, posed and placed as `mesh`
    /// and standing at `at`: in this unit, or in one beside it. One with a `home`
    /// is of that unit, wherever it is.
    fn light(&mut self, id: LiveId, home: Option<&str>, shine: Shine, class: RenderClass, at: [i32; 3], mesh: &mut MeshData, beside: Option<(&Look, [i32; 3])>) {
        let (lights, room) = beside.map_or((&self.lights, &self.level), |(look, _)| (&look.lights, &look.mesh));
        let Some(lights) = lights else { return };
        let own = Some(id).filter(|_| home.is_none());
        let shown = beside.map_or(&self.room_shown, |(look, _)| &look.shown);
        let hour = shown.light.map_or([realm::ONE; 3], |(scale, _)| scale);
        let hour = if shine.shaded { hour.map(|scale| scale / 2) } else { hour };
        let group = lights.group(shine.groups, class == RenderClass::Raziel, self.weight).dimmed(hour);
        let back = if matches!(class, RenderClass::Raziel | RenderClass::Monster) {
            let floor = lighting::floor_under(&room.positions, &room.indices, at).filter(|_| shine.floor);
            let colour = |index: usize| room.colors.get(index).copied().unwrap_or([255; 3]);
            let floor = floor.map(|(corners, weights)| (corners.map(colour), weights));
            let shed = match beside {
                Some((_, shift)) => self.glow.map(|glow| glow.beside(shift).shed(at)),
                None => self.glow.filter(|glow| own.is_none() || glow.owner != own).map(|glow| glow.shed(at)),
            }
            .unwrap_or_default();
            let whose = match class {
                RenderClass::Raziel if own.is_some() => Whose::Raziel,
                _ => Whose::Of(home.unwrap_or(&self.unit).to_ascii_lowercase(), id),
            };
            self.floors.follow(whose, floor, shed, self.count, home.is_some())
        } else {
            [0; 3]
        };
        let corners = std::mem::take(&mut mesh.corners);
        let lit: Vec<_> = if corners.len() == mesh.positions.len() {
            corners.iter().map(|corner| group.colour(corner, back)).collect()
        } else {
            lighting::vertex_normals(&mesh.positions, &mesh.indices).into_iter().map(|normal| group.shade(normal, back)).collect()
        };
        mesh.colors = lit
            .into_iter()
            .map(|colour| if shine.charred { lighting::char(colour) } else { lighting::petrified(colour, shine.stone) })
            .collect();
        mesh.lit = true;
    }

    /// The clips of one `.SRA` file for the body of `name`, read once.
    pub fn clips(&mut self, path: &Path, name: &str) -> Option<Arc<SraAnimation>> {
        let key = (path.to_path_buf(), name.to_ascii_lowercase());
        if let Some(clips) = self.clips.get(&key) {
            return clips.clone();
        }
        let mut read = || {
            let slots = self.bone_count(name)?;
            let animation = SraAnimation::load_beside(path, std::fs::read(path).ok()?, slots).ok()?;
            Some(Arc::new(self.fitted(animation, name)))
        };
        let clips = read();
        self.clips.insert(key, clips.clone());
        clips
    }

    /// `animation` for the body of `name`.
    pub fn fitted(&mut self, animation: SraAnimation, name: &str) -> SraAnimation {
        match self.resolver.as_mut() {
            Some(resolver) => resolver.fitted(animation, name),
            None => animation,
        }
    }

    /// Bone count of `name`'s archived model, when it resolves.
    pub fn bone_count(&mut self, name: &str) -> Option<usize> {
        self.resolver.as_mut().and_then(|resolver| resolver.bone_count(name))
    }

    /// The original's monster animation tables for `name`'s model, if any.
    pub fn monster_anims(&mut self, name: &str) -> Option<crate::monster_anim::MonsterAnimTable> {
        self.resolver.as_mut().and_then(|resolver| resolver.monster_anims(name).cloned())
    }

    /// Raw (pre-transform) first `raziel` position, when the unit places one.
    pub fn spawn(&self) -> Option<[f32; 3]> {
        self.spawn
    }

    /// Fitted spawn position in render space.
    pub fn render_spawn(&self) -> Option<[f32; 3]> {
        self.spawn.map(|point| self.transform.apply(point))
    }

    /// Per-placement closed-door collision meshes for every **blocking**
    /// interactable record.
    ///
    /// Each blocking name resolves to its own archived model (see the
    /// classification and gate in `docs/notes/interactions.md`). The model's
    /// rest-pose triangles are translated by the record position and rounded to
    /// integer world units, then classified by the same
    /// [`CollisionMesh::from_room_triangles`] the room uses. The result is keyed
    /// by `(lowercase name, position)` so the live object the boot pass spawns
    /// attaches the exact mesh its placement owns.
    ///
    /// `Passive` names are deliberately absent: they are activatable but never a
    /// barrier, so no mesh is built for them at all. Unresolved blocking names are
    /// simply absent too: the object still interacts and hides, it just
    /// contributes no barrier, which the note records.
    pub fn interaction_collision(
        &mut self,
        world: &World,
    ) -> BTreeMap<(String, [i32; 3]), CollisionMesh> {
        let mut map = BTreeMap::new();
        for record in world.placed.records_for_boot() {
            let name = record.name.to_ascii_lowercase();
            if !interaction::is_blocking(&name) {
                continue;
            }
            let position = [
                i32::from(record.position[0]),
                i32::from(record.position[1]),
                i32::from(record.position[2]),
            ];
            if map.contains_key(&(name.clone(), position)) {
                continue;
            }
            let Some(mesh) = self.object_mesh(&name) else {
                continue;
            };
            let mut mesh = mesh;
            crate::pose::turn_placed(mesh.positions.iter_mut(), record.rotation);
            let vertices: Vec<[i32; 3]> = mesh
                .positions
                .iter()
                .map(|point| {
                    [
                        point[0].round() as i32 + position[0],
                        point[1].round() as i32 + position[1],
                        point[2].round() as i32 + position[2],
                    ]
                })
                .collect();
            let faces: Vec<[u32; 3]> = mesh
                .indices
                .chunks_exact(3)
                .map(|face| [face[0], face[1], face[2]])
                .collect();
            if faces.is_empty() {
                continue;
            }
            map.insert(
                (name, position),
                CollisionMesh::from_room_triangles(&vertices, &faces),
            );
        }
        map
    }

    /// Build the deterministic scene for `live`.
    pub fn build(&mut self, live: &LiveArena, camera: CameraView) -> RenderScene {
        self.build_with_poses(live, camera, &[])
    }

    /// [`SceneAssets::build`] plus the player's produced root facing.
    ///
    /// Only the live object named by [`PlayerFacing::player`] is re-skinned with
    /// a root yaw (through the same [`crate::pose::skin_positions_hierarchical`]
    /// path the hierarchy viewer uses). Every other object is the rest mesh,
    /// turned as its record places it.
    ///
    /// Passing `None`, an unresolved model or a non-player id is the rest mesh,
    /// so the same state always builds the same scene.
    pub fn build_with_facing(
        &mut self,
        live: &LiveArena,
        camera: CameraView,
        facing: Option<PlayerFacing>,
    ) -> RenderScene {
        let poses: Vec<ActorPose> = facing
            .map(|facing| ActorPose {
                actor: facing.player,
                yaw_binary: facing.yaw_binary,
                animation: facing.animation,
                events: Vec::new(),
                position: None,
                rotation: None,
            })
            .into_iter()
            .collect();
        self.build_with_poses(live, camera, &poses)
    }

    /// [`SceneAssets::build`] plus one pose per live actor that has one.
    ///
    /// A posed actor always gets its own mesh handle because the pose is keyed
    /// by live id: two instances of the same model can be in different motion
    /// states. Unposed actors keep the per-name rest-mesh cache and share a
    /// handle exactly as before. Passing an empty slice is the plain build, and
    /// an unresolved model falls back to the rest mesh, so the scene remains a
    /// pure function of the live state plus this frame's poses.
    pub fn build_with_poses(
        &mut self,
        live: &LiveArena,
        camera: CameraView,
        poses: &[ActorPose],
    ) -> RenderScene {
        self.build_region(live, camera, poses, &NextRooms::default(), &[])
    }

    /// [`SceneAssets::build_with_poses`] plus the units seen through doorways.
    pub fn build_region(
        &mut self,
        live: &LiveArena,
        camera: CameraView,
        poses: &[ActorPose],
        rooms: &NextRooms,
        beside: &[Beside],
    ) -> RenderScene {
        let mut material_pages: Vec<Option<u16>> = vec![None];
        let mut page_indices: BTreeMap<u16, u16> = BTreeMap::new();
        self.level.turn_to(self.count);
        let mut meshes = vec![remap_mesh(
            &self.level,
            &mut material_pages,
            &mut page_indices,
        )];
        if let Some(glow) = &self.glow {
            lighten(&mut meshes[0], &self.room_shown, glow);
        }
        let mut items = vec![DrawItem {
            mesh: MeshHandle::LEVEL,
            world: [0, 0, 0],
            visible: true,
            class: RenderClass::Unclassified.code(),
            part: None,
        }];
        for unit in beside.iter().filter(|unit| unit.part.is_some()) {
            let Some(look) = rooms.get(unit.name) else { continue };
            let mesh = MeshHandle(meshes.len() as u32);
            let mesh_now = match look.mesh.moving.is_empty() {
                true => Cow::Borrowed(&look.mesh),
                false => Cow::Owned(look.mesh.clone().moved(self.count)),
            };
            let mut room = remap_mesh(&mesh_now, &mut material_pages, &mut page_indices);
            if let Some(glow) = self.glow {
                lighten(&mut room, &look.shown, &glow.beside(unit.shift));
            }
            meshes.push(room);
            let class = RenderClass::Unclassified.code();
            items.push(DrawItem { mesh, world: unit.shift, visible: true, class, part: unit.part });
        }

        let mut handles: BTreeMap<(String, [[i16; 3]; 2], [u8; 2], u16, Option<&str>), MeshHandle> = BTreeMap::new();
        let here = (live, poses, [0; 3], None);
        let around = beside.iter().map(|unit| (unit.live, unit.poses, unit.shift, Some(unit)));
        for (live, poses, shift, from) in std::iter::once(here).chain(around) {
            let posed_by_id: HashMap<LiveId, &ActorPose> =
                poses.iter().map(|pose| (pose.actor, pose)).collect();
            for (id, object) in live.iter() {
                // What is too far away in another unit costs nothing.
                if from.is_some() && !object.visible {
                    continue;
                }
                let visits = from.and_then(|unit| unit.visitors.get(&id).copied());
                let part = visits.unwrap_or_else(|| from.and_then(|unit| unit.part));
                if part.is_none() && visits.is_none() && from.is_some() {
                    continue;
                }
                let unit = from.map(|unit| unit.name);
                // Raziel and the monsters are posed facing where they look,
                // but not a body that hangs from his hand.
                let hangs = posed_by_id.get(&id).is_some_and(|pose| pose.rotation.is_some());
                let turns = matches!(object.class, RenderClass::Raziel | RenderClass::Monster) && !hangs;
                let mut posed = posed_by_id.get(&id).and_then(|pose| {
                    self.posed_mesh(object, pose.yaw_binary, pose.animation.as_deref())
                });
                let placed = posed_by_id.get(&id).and_then(|pose| pose.position).unwrap_or(object.position);
                let rotation = posed_by_id.get(&id).and_then(|pose| pose.rotation).unwrap_or(object.rotation);
                if let Some(mesh) = posed.as_mut().filter(|_| !turns) {
                    mesh.turn_placed(rotation);
                }
                let mut shine = from.map_or(&self.shine, |unit| &unit.shine).get(&id).copied().unwrap_or_default();
                let skin = from.map_or(&self.skins, |unit| &unit.skins).get(&id).filter(|_| posed.is_some()).cloned();
                // Its marks are as black as the fire made them.
                shine.charred &= skin.is_none();
                let key = (object.look(), [rotation, object.form.stretch], shine.groups, shine.faint, unit);
                let known = if posed.is_none() { handles.get(&key).copied() } else { None };
                let handle = known.unwrap_or_else(|| {
                    let handle = MeshHandle(meshes.len() as u32);
                    let data = match &posed {
                        Some(mesh) => remap_mesh(mesh, &mut material_pages, &mut page_indices),
                        None => {
                            handles.insert(key, handle);
                            self.body_mesh(object)
                                .map(|mut mesh| {
                                    mesh.turn_placed(rotation);
                                    mesh
                                })
                                .map(|mesh| remap_mesh(&mesh.moved(self.count), &mut material_pages, &mut page_indices))
                                .unwrap_or_default()
                        }
                    };
                    let mut data = data;
                    let look = unit.and_then(|name| rooms.get(name)).map(|look| (look, shift));
                    if visits == Some(None) {
                        self.light(id, unit, shine, object.class, [0, 1, 2].map(|axis| placed[axis] + shift[axis]), &mut data, None);
                    } else if unit.is_none() || look.is_some() {
                        self.light(id, unit, shine, object.class, placed, &mut data, look);
                    }
                    if let Some((skin, rest)) = skin.as_ref().zip(self.body_mesh(object)) {
                        skin.show(&mut data, &rest.positions);
                    }
                    if let Some(cut) = shine.dissolving.and_then(|body| self.cut(object, posed_by_id.get(&id).copied(), body)) {
                        data = cut.leaves(&data);
                    }
                    if let Some(ground) = shine.sunk {
                        data = ground.cut(placed).over_it(&data);
                    }
                    if let Some(sieve) = shine.sieve {
                        data = sieve.shows(&data, placed);
                    } else if let Some(pulse) = shine.pulse {
                        data = pulse.shows(&data);
                    }
                    data.faint = shine.faint;
                    meshes.push(data);
                    handle
                });
                items.push(DrawItem {
                    mesh: handle,
                    world: [0, 1, 2].map(|axis| placed[axis] + shift[axis]),
                    visible: object.visible,
                    class: object.class.code(),
                    part,
                });
            }
        }

        let debris = std::mem::take(&mut self.debris);
        for Debris { wreck, unit, shift, part, pose, shine } in &debris {
            // A body already looks where it looked.
            let posed = pose.as_ref().and_then(|pose| self.posed_mesh(&wreck.object, pose.yaw_binary, pose.animation.as_deref()));
            let turns = matches!(wreck.object.class, RenderClass::Raziel | RenderClass::Monster) && pose.as_ref().is_none_or(|pose| pose.rotation.is_none());
            let posed = posed.map(|mut mesh| {
                if !turns {
                    let rotation = pose.as_ref().and_then(|pose| pose.rotation).unwrap_or(wreck.object.rotation);
                    mesh.turn_placed(rotation);
                }
                mesh
            });
            let Some(mesh) = posed.or_else(|| {
                let mut mesh = self.body_mesh(&wreck.object)?.moved(self.count);
                mesh.turn_placed(wreck.object.rotation);
                Some(mesh)
            }) else {
                continue;
            };
            let mut whole = remap_mesh(&mesh, &mut material_pages, &mut page_indices);
            let look = unit.as_ref().and_then(|name| rooms.get(name)).map(|look| (look, *shift));
            if unit.is_none() || look.is_some() {
                self.light(wreck.id, unit.as_deref(), *shine, wreck.object.class, wreck.object.position, &mut whole, look);
            }
            items.push(DrawItem {
                mesh: MeshHandle(meshes.len() as u32),
                world: [0, 1, 2].map(|axis| wreck.object.position[axis] + shift[axis]),
                visible: true,
                class: wreck.object.class.code(),
                part: *part,
            });
            let seams = self.seams(&wreck.object, pose.as_ref());
            meshes.push(wreck.pieces(&whole, seams.as_ref()));
        }
        self.debris = debris;

        RenderScene {
            camera,
            transform: self.transform,
            items,
            meshes,
            material_pages,
            background: self.background,
            fog: self.fog,
            sprites: Vec::new(),
            beams: Vec::new(),
            shadows: Vec::new(),
            flash: [0.0; 3],
            gate: None,
            airs: Vec::new(),
        }
    }

    fn posed_mesh(
        &mut self,
        object: &LiveObject,
        yaw_binary: f32,
        animation: Option<&[crate::pose::SlotPose]>,
    ) -> Option<SourceMesh> {
        let mesh = self.resolver.as_mut().and_then(|resolver| {
            resolver.posed_textured_with_poses(&object.look(), yaw_binary, animation)
        })?;
        Some(SourceMesh::from_textured(mesh).moved(self.count).sized(object.form.sides()))
    }

    /// [`ModelResolver::bones_of`] of a body as big as it is.
    pub fn bones_of(&mut self, object: &LiveObject, poses: &[crate::pose::SlotPose], bone: usize) -> Option<(Vec<crate::pose::PoseMatrix>, usize)> {
        let (mut bones, parent) = self.resolver.as_mut()?.bones_of(&object.look(), poses, bone)?;
        let size = object.form.size();
        bones.iter_mut().for_each(|bone| bone.translation = bone.translation.map(|side| side * size));
        Some((bones, parent))
    }

    /// The archived bytes of an object.
    pub fn object_bytes(&self, name: &str) -> Option<Vec<u8>> {
        self.resolver.as_ref()?.read_bytes(name)
    }

    /// Where the bones of an object are in its level, in this pose.
    pub fn bones_in_world(&mut self, object: &LiveObject, pose: Option<&ActorPose>) -> Option<Vec<[i32; 3]>> {
        Some(self.bone_places(object, pose)?.iter().map(|bone| bone.at).collect())
    }

    /// The plane that goes through a body that burns away, seen from its place.
    pub fn cut(&mut self, object: &LiveObject, pose: Option<&ActorPose>, body: Dissolving) -> Option<Cut> {
        let at = pose.and_then(|pose| pose.position).unwrap_or(object.position);
        let bones = self.bones_in_world(object, pose)?;
        let end = |bone: usize| bones.get(bone).map(|bone| [0, 1, 2].map(|axis| (bone[axis] - at[axis]) as f32));
        Cut::between(end(body.ends[0])?, end(body.ends[1])?, body.time)
    }

    /// The corners of a monster in this pose, in its level.
    pub fn skin(&mut self, object: &LiveObject, pose: Option<&ActorPose>) -> Option<Body> {
        let bones = self.bone_places(object, pose)?;
        let size = object.form.size();
        let mut body = Body { bones, ..self.resolver.as_mut()?.skin(&object.look())? };
        body.corners.iter_mut().for_each(|corner| *corner = corner.map(|side| (side as f32 * size).round() as i32));
        body.rest.iter_mut().for_each(|corner| *corner = corner.map(|side| side * size));
        Some(body)
    }

    /// The faces of a monster in this pose, in its level.
    pub fn body(&mut self, object: &LiveObject, pose: &ActorPose) -> Option<(Vec<[f32; 3]>, Vec<u32>)> {
        let mut mesh = self.posed_mesh(object, pose.yaw_binary, pose.animation.as_deref())?;
        if let Some(rotation) = pose.rotation {
            crate::pose::turn_placed(mesh.positions.iter_mut(), rotation);
        }
        Some((mesh.positions, mesh.indices))
    }

    /// Where a body that breaks comes apart.
    fn seams(&mut self, object: &LiveObject, pose: Option<&ActorPose>) -> Option<Seams> {
        let look = object.look();
        let known = match self.seams.get(&look) {
            Some(known) => known.clone(),
            None => {
                let found = self.resolver.as_mut().and_then(|resolver| resolver.seams(&look));
                self.seams.insert(look, found.clone());
                found
            }
        };
        let at = pose.and_then(|pose| pose.position).unwrap_or(object.position);
        let bones = self.bones_in_world(object, pose)?;
        let known = known?;
        Some(Seams { bones: bones.iter().map(|bone| [0, 1, 2].map(|axis| (bone[axis] - at[axis]) as f32)).collect(), radius: known.radius * object.form.size(), ..known })
    }

    /// The same, with how they are turned.
    pub fn bone_places(&mut self, object: &LiveObject, pose: Option<&ActorPose>) -> Option<Vec<Place>> {
        let slots = pose.and_then(|pose| pose.animation.as_deref()).unwrap_or_default();
        let (bones, _) = self.bones_of(object, slots, 0)?;
        let at = pose.and_then(|pose| pose.position).unwrap_or(object.position);
        let turn = match pose {
            Some(pose) if pose.rotation.is_none() && matches!(object.class, RenderClass::Raziel | RenderClass::Monster) => [0, 0, pose.yaw_binary as i16],
            pose => pose.and_then(|pose| pose.rotation).unwrap_or(object.rotation),
        };
        let body = crate::pose::placed_turn(turn);
        let place = |bone: &crate::pose::PoseMatrix| Place {
            at: turned_point(at, turn, bone.translation.map(|side| side.round() as i32)),
            turn: [0, 1, 2].map(|row| [0, 1, 2].map(|column| (0..3).map(|axis: usize| body[row][axis] * bone.rotation[axis][column]).sum::<f32>())),
        };
        Some(bones.iter().map(place).collect())
    }

    /// The mesh of an object at rest, as big as it is.
    fn body_mesh(&mut self, object: &LiveObject) -> Option<SourceMesh> {
        Some(self.object_mesh(&object.look())?.sized(object.form.sides()))
    }

    fn object_mesh(&mut self, name: &str) -> Option<SourceMesh> {
        if let Some(cached) = self.cache.get(name) {
            return cached.clone();
        }
        let mesh = self
            .resolver
            .as_mut()
            .and_then(|resolver| resolver.textured(name))
            .map(SourceMesh::from_textured);
        self.cache.insert(name.to_string(), mesh.clone());
        mesh
    }

    #[cfg(test)]
    fn for_test(level: SourceMesh, objects: &[(&str, SourceMesh)]) -> Self {
        let mut cache = BTreeMap::new();
        for (name, mesh) in objects {
            cache.insert((*name).to_string(), Some(mesh.clone()));
        }
        Self {
            level,
            transform: SceneTransform::identity(),
            spawn: None,
            resolver: None,
            cache,
            seams: BTreeMap::new(),
            room_shown: RoomShown::default(),
            background: [0; 3],
            fog: None,
            clips: BTreeMap::new(),
            lights: None,
            weight: 0,
            floors: Floors::default(),
            unit: String::new(),
            shine: HashMap::new(),
            skins: HashMap::new(),
            debris: Vec::new(),
            glow: None,
            count: 0,
        }
    }
}

/// The lights of the unit's level, when it reads.
pub(crate) fn load_lights(path: &Path, unit: &LevelData) -> Option<Lights> {
    let bytes = unit.source.bytes(path).ok()?;
    level::unit_region(&bytes).map(Lights::read)
}

/// Read the unit's room mesh, textured when it has textures and flat geometry
/// otherwise.
///
/// Shared by [`SceneAssets::load`] and [`SceneAssets::reload`] so the two cannot
/// pick different room meshes for the same entry.
pub(crate) fn load_room(path: &Path, unit: &LevelData) -> Result<level::RoomMesh, SceneError> {
    Ok(level::unit_room_mesh(unit.source.bytes(path)?)?)
}

/// What a room mesh was last made for.
#[derive(Debug, Default)]
pub(crate) struct RoomShown {
    weight: Option<i32>,
    /// The scale of its colours and that of the sun.
    light: Option<([i32; 3], i32)>,
    groups: Vec<TerrainGroup>,
    /// Where its groups are.
    offsets: Vec<[i32; 3]>,
    /// The vertices of the groups no torch lights; empty when there are none.
    unlit: Vec<bool>,
    /// Its colours before those that change frame by frame.
    still: Vec<[u8; 3]>,
    moments: Vec<Moment>,
    shifting: Option<i32>,
    /// Where the mesh has each vertex that moves or changes colour, with its face.
    copies: HashMap<u16, Vec<(usize, usize)>>,
}

/// Add the light of a torch to the colours of a room.
fn lighten(mesh: &mut MeshData, shown: &RoomShown, glow: &Glow) {
    for (index, (colour, point)) in mesh.colors.iter_mut().zip(&mesh.positions).enumerate() {
        if !shown.unlit.get(index).copied().unwrap_or(false) {
            *colour = torchlight::under(*colour, glow.shed(point.map(|axis| axis as i32)));
        }
    }
}

/// Move a room mesh to the realm's morph weight and recolor its vertices; see
/// [`SceneAssets::apply_realm`].
///
/// The weight gates both positions and colours: nothing is recomputed while the
/// mesh already has it. Faces of a hidden terrain group are left out. Colours are written whenever the room authors both
/// colour lists, even at weight 0, because [`realm::vertex_color`] at weight 0
/// is the original's scaled material colour. A room without colour lists keeps
/// an empty buffer and the shader draws white.
pub(crate) fn morph_room(mesh: &mut SourceMesh, shown: &mut RoomShown, world: &World, realm: &Realm, day: &Daytime) {
    let was = (shown.weight, shown.light, shown.offsets.clone(), shown.groups.clone());
    settle_room(mesh, shown, world, realm, day);
    let recoloured = was.0 != shown.weight || was.1 != shown.light;
    if recoloured {
        shown.still.clone_from(&mesh.colors);
    }
    if recoloured || was.2 != shown.offsets || was.3 != shown.groups || shown.shifting != realm.shifting() || shown.moments != world.morph.moments {
        shown.shifting = realm.shifting();
        shown.moments.clone_from(&world.morph.moments);
        move_room(mesh, shown, world);
    }
}

/// Move and colour the vertices that the unit has frame by frame
/// (`docs/notes/vmo-table.md`).
fn move_room(mesh: &mut SourceMesh, shown: &mut RoomShown, world: &World) {
    let (room, morph) = (&world.room, &world.morph);
    if morph.motions.is_empty() || shown.weight.is_none() {
        return;
    }
    let flat = mesh.positions.len() == room.vertices.len();
    if shown.copies.is_empty() {
        for motion in &morph.motions {
            let between = motion.between.iter().flat_map(|(vertices, _)| *vertices);
            shown.copies.extend(motion.corners.iter().map(|corner| corner.vertex).chain(between).map(|vertex| (vertex, Vec::new())));
        }
        for (face, corners) in room.faces.iter().enumerate() {
            for (corner, vertex) in corners.iter().enumerate() {
                if let Some(copies) = u16::try_from(*vertex).ok().and_then(|vertex| shown.copies.get_mut(&vertex)) {
                    copies.push((if flat { *vertex as usize } else { 3 * face + corner }, face));
                }
            }
        }
    }
    let copies = |vertex: u16| shown.copies.get(&vertex).map_or(&[][..], Vec::as_slice);
    let shift = |face: usize| room.face_groups.get(face).and_then(|group| room.groups.get(usize::from(*group))).map_or([0; 3], |group| group.offset);
    let light = shown.light.map_or([realm::ONE; 3], |(scale, _)| scale);
    let air = Air { shifting: shown.shifting, light };
    for (motion, moment) in morph.motions.iter().zip(&morph.moments) {
        if motion.flags & vmo::COLOURS != 0 {
            let swaps = motion.flags & vmo::TURNS_BLUE != 0 && shown.shifting.is_none() && shown.weight == Some(realm::ONE);
            let water = world.level.water.unwrap_or(i32::MIN) - room.groups.get(motion.group).map_or(0, |group| group.offset[2]);
            for corner in &motion.corners {
                let dry = motion.flags & vmo::UNDER_WATER != 0 && room.vertices.get(usize::from(corner.vertex)).is_none_or(|at| at[2] > water);
                let mut more = if dry { [0; 3] } else { motion.at(*moment, corner.ahead, &air) };
                if swaps {
                    more.swap(0, 2);
                }
                for &(index, _) in copies(corner.vertex) {
                    if let (Some(still), Some(colour)) = (shown.still.get(index), mesh.colors.get_mut(index)) {
                        *colour = [0, 1, 2].map(|part| (i32::from(still[part]) + more[part]).clamp(0, 255) as u8);
                    }
                }
            }
            for (vertices, far) in &motion.between {
                let colour = |vertex: u16| copies(vertex).first().and_then(|(index, _)| mesh.colors.get(*index)).copied();
                let (Some(from), Some(to)) = (colour(vertices[1]), colour(vertices[2])) else { continue };
                let new = [0, 1, 2].map(|part| ((i32::from(to[part]) - i32::from(from[part])) * far >> 12) as u8).map(i32::from);
                let new = [0, 1, 2].map(|part| (new[part] + i32::from(from[part])) as u8);
                for &(index, _) in copies(vertices[0]) {
                    mesh.colors.get_mut(index).into_iter().for_each(|colour| *colour = new);
                }
            }
        } else if motion.flags & vmo::MOVES != 0 {
            let mut places = HashMap::new();
            for corner in &motion.corners {
                let more = motion.at(*moment, corner.ahead, &air);
                places.insert(corner.vertex, [0, 1, 2].map(|axis| i32::from(corner.rest[axis]) + more[axis]));
            }
            for (vertices, far) in &motion.between {
                let place = |vertex: u16| places.get(&vertex).or_else(|| room.vertices.get(usize::from(vertex))).copied();
                let (Some(from), Some(to)) = (place(vertices[1]), place(vertices[2])) else { continue };
                places.insert(vertices[0], [0, 1, 2].map(|axis| ((to[axis] - from[axis]) * far >> 12) + from[axis]));
            }
            for (vertex, place) in places {
                for &(index, face) in copies(vertex) {
                    let shift = shift(face);
                    if let Some(position) = mesh.positions.get_mut(index) {
                        *position = [0, 1, 2].map(|axis| (place[axis] + shift[axis]) as f32);
                    }
                }
            }
        }
    }
}

fn settle_room(mesh: &mut SourceMesh, shown: &mut RoomShown, world: &World, realm: &Realm, day: &Daytime) {
    let weight = realm.vertex_weight();
    let look = day.look(world.morph.hours.as_ref());
    let light = (look.scale, look.sun);
    if shown.weight == Some(weight) && shown.light == Some(light) && shown.groups == world.room.groups {
        return;
    }
    let room = &world.room;
    let morph = &world.morph;
    let flat = mesh.positions.len() == room.vertices.len();
    if !flat && mesh.positions.len() != room.faces.len() * 3 {
        return;
    }
    if shown.groups != world.room.groups {
        mesh.indices = room
            .faces_without(TerrainGroup::HIDDEN)
            .flat_map(|(face, corners)| if flat { corners } else { [0, 1, 2].map(|corner| 3 * face as u32 + corner) })
            .collect();
        shown.groups.clone_from(&room.groups);
        shown.unlit.clear();
        if !flat && room.groups.iter().any(|group| group.flags & TerrainGroup::UNLIT != 0) {
            shown.unlit.resize(mesh.positions.len(), true);
            for (face, _) in room.faces_without(TerrainGroup::UNLIT) {
                shown.unlit[3 * face..][..3].fill(false);
            }
        }
    }
    let offsets: Vec<_> = room.groups.iter().map(|group| group.offset).collect();
    if shown.weight != Some(weight) || shown.offsets != offsets {
        place_room(mesh, world, weight, flat);
        shown.offsets = offsets;
    }
    if shown.weight == Some(weight) && shown.light == Some(light) {
        return;
    }
    (shown.weight, shown.light) = (Some(weight), Some(light));
    let source = |index: usize| if flat { index } else { room.faces[index / 3][index % 3] as usize };

    if morph.material_colors.len() == room.vertices.len()
        && morph.spectral_colors.len() == room.vertices.len()
    {
        // A corner of a place with sun has it for the faces around it too.
        let mut sunny = vec![false; room.vertices.len()];
        for (corners, group) in room.faces.iter().zip(&room.face_groups) {
            if room.groups.get(usize::from(*group)).is_some_and(|group| group.flags & TerrainGroup::UNLIT != 0) {
                corners.iter().for_each(|corner| sunny[*corner as usize] = true);
            }
        }
        mesh.colors.resize(mesh.positions.len(), [255, 255, 255]);
        for (index, color) in mesh.colors.iter_mut().enumerate() {
            let vertex = source(index);
            let scale = if sunny[vertex] { [realm::ONE; 3] } else { look.scale };
            *color = realm::vertex_color(morph.material_colors[vertex], morph.spectral_colors[vertex], weight, scale);
            if sunny[vertex] {
                *color = color.map(|part| (i32::from(part) * look.sun >> 12) as u8);
            }
        }
    }

}

/// Put the vertices of a room where the realm and its terrain groups have them.
fn place_room(mesh: &mut SourceMesh, world: &World, weight: i32, flat: bool) {
    let room = &world.room;
    let mut vertices = room.vertices.clone();
    for record in &world.morph.vertices {
        if let Some(vertex) = vertices.get_mut(usize::from(record.vertex)) {
            *vertex = realm::morph_position(record, weight).map(i32::from);
        }
    }
    let shift = |face: usize| room.face_groups.get(face).and_then(|group| room.groups.get(usize::from(*group))).map_or([0; 3], |group| group.offset);
    let corners = room.faces.iter().enumerate().flat_map(|(face, corners)| {
        corners.iter().enumerate().map(move |(corner, vertex)| (face, 3 * face + corner, *vertex as usize))
    });
    for (face, corner, vertex) in corners {
        let (Some(place), shift) = (vertices.get(vertex), shift(face)) else { continue };
        if let Some(position) = mesh.positions.get_mut(if flat { vertex } else { corner }) {
            *position = [0, 1, 2].map(|axis| (place[axis] + shift[axis]) as f32);
        }
    }
}

/// Remap one source mesh's local material indices into the scene-wide table.
///
/// First use wins, so the flat fallback is always material 1 and pages follow
/// in mesh-order first-use order. `BTreeMap` lookup is fine; its iteration is
/// never used.
pub(crate) fn remap_mesh(
    source: &SourceMesh,
    material_pages: &mut Vec<Option<u16>>,
    page_indices: &mut BTreeMap<u16, u16>,
) -> MeshData {
    let material_indices = source
        .material_indices
        .iter()
        .map(|&local| {
            if local <= 1 {
                1
            } else {
                let page = source
                    .pages
                    .get(usize::from(local) - 2)
                    .copied()
                    .unwrap_or(0);
                match page_indices.get(&page) {
                    Some(&global) => global,
                    None => {
                        material_pages.push(Some(page));
                        let global = material_pages.len() as u16;
                        page_indices.insert(page, global);
                        global
                    }
                }
            }
        })
        .collect();
    MeshData {
        positions: source.positions.clone(),
        corners: source.corners.clone(),
        uvs: source.uvs.clone(),
        indices: source.indices.clone(),
        material_indices,
        colors: source.colors.clone(),
        // The colours of a room are the light of the level in it.
        lit: !source.colors.is_empty(),
        plain_from: None,
        marks: Vec::new(),
        rest: Vec::new(),
        faint: 0,
        room: source.room,
        both_sides: false,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use crate::object;
    use crate::engine::daytime::Daytime;
    use super::{
        ActorPose, CameraView, Fog, MeshHandle, PlayerFacing, RenderScene, SceneAssets,
        SceneTransform, SourceMesh,
    };
    use crate::engine::class::{RenderClass, classify};
    use crate::engine::live::{LiveArena, LiveObject};

    fn mesh(page: u16) -> SourceMesh {
        SourceMesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [2.0, 0.0, 0.0],
            ],
            corners: Vec::new(),
            uvs: vec![[0, 0], [255, 0], [0, 255], [255, 255]],
            indices: vec![0, 1, 2, 1, 2, 3],
            material_indices: vec![1, 1, 1, 2],
            pages: vec![page],
            colors: Vec::new(),
            moving: Arc::default(),
            room: false,
        }
    }

    fn object(name: &str, position: [i32; 3]) -> LiveObject {
        LiveObject {
            name: name.to_string(),
            class: classify(name),
            position,
            rotation: [0; 3],
            visible: true,
            slot: None,
            anim_index: 0,
            form: Default::default(),
            actor: None,
        }
    }

    fn arena() -> LiveArena {
        let mut live = LiveArena::new();
        live.spawn(object("monster_wallcr", [10, 0, 0]));
        live.spawn(object("raziel__player", [0, 0, 0]));
        live.spawn(object("monster_wallcr", [20, 0, 0]));
        live
    }

    #[test]
    fn a_texture_that_moves_changes_with_the_frames() {
        let record = |page: u16| object::FaceFrame { uvs: [[page as u8; 2]; 3], entry: page };
        let moving = object::MovingFace { face: 1, frames: Arc::new(vec![record(7), record(9)]), speed: 5 };
        let fountain = SourceMesh {
            positions: vec![[0.0; 3]; 6],
            uvs: vec![[0; 2]; 6],
            indices: (0..6).collect(),
            material_indices: vec![2; 6],
            pages: vec![7],
            moving: Arc::new(vec![moving]),
            ..SourceMesh::default()
        };
        let mut assets = SceneAssets::for_test(fountain.clone(), &[("ftain", fountain)]);
        let mut live = LiveArena::new();
        live.spawn(object("ftain", [0; 3]));
        let mut face = |count: u32| {
            assets.set_count(count);
            let scene = assets.build(&live, CameraView::identity());
            let mesh = scene.mesh(scene.items[1].mesh).expect("the fountain");
            assert_eq!(scene.meshes[0].uvs, mesh.uvs, "a room moves the same");
            assert_eq!(scene.meshes[0].material_indices, mesh.material_indices);
            let page = |vertex: usize| scene.material_pages[usize::from(mesh.material_indices[vertex]) - 1];
            assert_eq!((page(0), mesh.uvs[0]), (Some(7), [0; 2]), "the face that does not move");
            (page(3), mesh.uvs[3], page(5))
        };
        assert_eq!(face(4), (Some(7), [7; 2], Some(7)));
        assert_eq!(face(5), (Some(9), [9; 2], Some(9)));
        assert_eq!(face(10), (Some(7), [7; 2], Some(7)));
    }

    #[test]
    fn the_room_he_leaves_stays_beside_the_one_he_enters() {
        use super::{Look, NextRooms, RoomShown};
        let room = |side: f32| SourceMesh { positions: vec![[0.0; 3], [side, 0.0, 0.0], [0.0, side, 0.0]], indices: vec![0, 1, 2], ..SourceMesh::default() };
        let mut assets = SceneAssets::for_test(room(1.0), &[]);
        let fit = SceneTransform { center: [5.0; 3], scale: 2.0 };
        let mut rooms = NextRooms::default();
        rooms.put("next", Look { mesh: room(7.0), lights: None, shown: RoomShown::default(), fit, spawn: None, actors: Default::default() });
        assert!(!rooms.enter(&mut assets, "first", "far"), "it is not ready");
        assert!(rooms.enter(&mut assets, "first", "next"));
        assert_eq!((&assets.level, assets.transform, assets.unit.as_str()), (&room(7.0), fit, "next"));
        assert!(rooms.get("next").is_none() && rooms.get("first").is_some_and(|look| look.mesh == room(1.0)));
        assert!(rooms.enter(&mut assets, "next", "first"), "and back");
        assert_eq!((&assets.level, assets.transform), (&room(1.0), SceneTransform::identity()));
    }

    #[test]
    fn apply_realm_moves_every_render_copy_of_a_morphed_room_vertex() {
        use crate::engine::realm::Realm;
        use crate::level::MorphVertex;
        let textured = SourceMesh {
            positions: vec![[0.0; 3]; 6],
            ..SourceMesh::default()
        };
        let mut assets = SceneAssets::for_test(textured, &[]);
        let mut world = crate::engine::world::World::default();
        world.room.vertices = vec![[0, 0, 0], [10, 0, 0], [0, 10, 0], [10, 10, 0]];
        world.room.faces = vec![[0, 1, 2], [1, 2, 3]];
        world.morph.vertices = vec![MorphVertex { vertex: 2, delta: [0, 0, 7], home: [0, 10, 0] }];
        world.morph.spectral_back_color = [4, 0x30, 0x50];
        let mut realm = Realm::default();
        assets.apply_realm(&world, &realm, &Daytime::default());
        assert_eq!(assets.level.positions[2], [0.0, 10.0, 0.0], "material is the home position");
        realm.set_instant();
        realm.request_shift();
        realm.step(crate::engine::realm::TICK_TIME_MULT);
        assets.apply_realm(&world, &realm, &Daytime::default());
        assert_eq!(assets.level.positions[2], [0.0, 10.0, 7.0]);
        assert_eq!(assets.level.positions[4], [0.0, 10.0, 7.0], "face 1 corner 1 is vertex 2");
        assert_eq!(assets.level.positions[0], [0.0; 3], "unmorphed vertices are untouched");
        assert_eq!(assets.background, [4, 0x30, 0x50]);
    }

    #[test]
    fn a_hidden_terrain_group_is_not_drawn_until_it_is_shown() {
        use crate::level::TerrainGroup;
        use crate::engine::realm::Realm;
        for (points, shown, all) in [(6, vec![3, 4, 5], vec![0, 1, 2, 3, 4, 5]), (4, vec![1, 2, 3], vec![0, 1, 2, 1, 2, 3])] {
            let mesh = SourceMesh { positions: vec![[0.0; 3]; points], indices: all.clone(), ..SourceMesh::default() };
            let mut assets = SceneAssets::for_test(mesh, &[]);
            let mut world = crate::engine::world::World::default();
            world.room.vertices = vec![[0; 3]; 4];
            world.room.faces = vec![[0, 1, 2], [1, 2, 3]];
            world.room.groups = vec![TerrainGroup::new(1, TerrainGroup::HIDDEN)];
            world.room.face_groups = vec![0];
            assets.apply_realm(&world, &Realm::default(), &Daytime::default());
            assert_eq!(assets.level.indices, shown);
            world.room.groups[0].flags = 0;
            assets.apply_realm(&world, &Realm::default(), &Daytime::default());
            assert_eq!(assets.level.indices, all);
        }
    }

    #[test]
    fn a_terrain_group_is_drawn_where_it_moved() {
        use crate::engine::realm::Realm;
        use crate::level::TerrainGroup;
        let mesh = SourceMesh { positions: vec![[0.0; 3]; 6], indices: (0..6).collect(), ..SourceMesh::default() };
        let mut assets = SceneAssets::for_test(mesh, &[]);
        let mut world = crate::engine::world::World::default();
        world.room.vertices = vec![[0, 0, 0], [10, 0, 0], [0, 10, 0], [10, 10, 0]];
        world.room.faces = vec![[0, 1, 2], [1, 3, 2]];
        (world.room.groups, world.room.face_groups) = (vec![TerrainGroup::new(0, 0), TerrainGroup::new(5, 0)], vec![0, 1]);
        let mut heights = |offset| {
            world.room.groups[1].offset = offset;
            assets.apply_realm(&world, &Realm::default(), &Daytime::default());
            assets.level.positions.iter().map(|at| at[2]).collect::<Vec<_>>()
        };
        assert_eq!(heights([0, 0, 40]), [0.0, 0.0, 0.0, 40.0, 40.0, 40.0]);
        assert_eq!(heights([0; 3]), [0.0; 6], "and back");
    }

    #[test]
    fn the_places_with_sun_fade_at_night() {
        use crate::engine::realm::Realm;
        use crate::level::TerrainGroup;
        let mesh = SourceMesh { positions: vec![[0.0; 3]; 6], indices: (0..6).collect(), ..SourceMesh::default() };
        let mut assets = SceneAssets::for_test(mesh, &[]);
        let mut world = crate::engine::world::World::default();
        world.room.vertices = vec![[0; 3]; 6];
        world.room.faces = vec![[0, 1, 2], [3, 4, 5]];
        world.room.groups = vec![TerrainGroup::new(1, TerrainGroup::UNLIT), TerrainGroup::new(2, 0)];
        world.room.face_groups = vec![0, 1];
        world.morph.material_colors = vec![0x7FFF; 6];
        world.morph.spectral_colors = vec![0; 6];
        for (hour, sun) in [(12, 248), (18, 248), (23, 0)] {
            assets.apply_realm(&world, &Realm::default(), &Daytime::at(hour, 0));
            assert_eq!((assets.level.colors[0], assets.level.colors[3]), ([sun; 3], [248; 3]), "at {hour}");
        }
        assets.apply_realm(&world, &Realm::default(), &Daytime::at(18, 30));
        assert_eq!(assets.level.colors[1], [124; 3]);
    }

    #[test]
    fn vertices_change_colour_and_move_frame_by_frame() {
        use crate::engine::realm::Realm;
        use crate::vmo::{COLOURS, Corner, MOVES, Moment, Motion};
        let mut assets = SceneAssets::for_test(SourceMesh { positions: vec![[0.0; 3]; 6], ..SourceMesh::default() }, &[]);
        let mut world = crate::engine::world::World::default();
        world.room.vertices = vec![[0, 0, 0], [10, 0, 0], [0, 10, 0], [10, 10, 0]];
        world.room.faces = vec![[0, 1, 2], [1, 2, 3]];
        world.morph.material_colors = vec![0x0C63; 4];
        world.morph.spectral_colors = vec![0; 4];
        let corner = |vertex, rest, ahead| Corner { vertex, rest, ahead };
        world.morph.motions = vec![
            Motion { flags: COLOURS, tables: vec![vec![[-100, 0, 8], [0; 3]]], corners: vec![corner(1, [0; 3], 0)], between: vec![([2, 0, 1], 0x800)], ..Motion::default() },
            Motion { flags: MOVES, tables: vec![vec![[0, 0, 5], [0, 0, 9]]], corners: vec![corner(3, [10, 10, 1], 1)], ..Motion::default() },
        ];
        let mut show = |frame| {
            world.morph.moments = vec![Moment { table: 0, frame, part: 0x1000 }; 2];
            assets.apply_realm(&world, &Realm::default(), &Daytime::default());
            (assets.level.colors.clone(), assets.level.positions[5])
        };
        let (colours, place) = show(0);
        assert_eq!([colours[1], colours[3]], [[0, 24, 32]; 2], "every copy of the corner");
        assert_eq!((colours[0], colours[2]), ([24; 3], [12, 24, 28]), "one between two others");
        assert_eq!(place, [10.0, 10.0, 10.0]);
        let (colours, place) = show(1);
        assert_eq!((colours[1], colours[2], place), ([24; 3], [24; 3], [10.0, 10.0, 6.0]), "nothing adds up");
    }

    #[test]
    fn room_vertex_colours_blend_to_the_raw_spectral_value_at_full_weight() {
        use crate::engine::realm::{ONE, Realm, TICK_TIME_MULT, vertex_color};
        let mut assets = SceneAssets::for_test(
            SourceMesh {
                positions: vec![[0.0; 3]; 3],
                ..SourceMesh::default()
            },
            &[],
        );
        let mut world = crate::engine::world::World::default();
        world.room.vertices = vec![[0, 0, 0], [1, 0, 0], [0, 1, 0]];
        world.room.faces = vec![[0, 1, 2]];
        world.morph.material_colors = vec![0x0C63, 0x0C63, 0x0C63];
        world.morph.spectral_colors = vec![0x2841, 0x2841, 0x2841];

        let mut realm = Realm::default();
        assets.apply_realm(&world, &realm, &Daytime::default());
        assert_eq!(
            assets.level.colors,
            vec![[24, 24, 24]; 3],
            "weight 0 is the scaled material colour"
        );

        realm.set_instant();
        realm.request_shift();
        realm.step(TICK_TIME_MULT);
        assets.apply_realm(&world, &realm, &Daytime::default());
        assert_eq!(
            assets.level.colors,
            vec![[8, 16, 80]; 3],
            "full weight lands on the raw spectral value"
        );
        assert_eq!(
            assets.level.colors[0],
            vertex_color(0x0C63, 0x2841, ONE, [ONE; 3]),
            "the production path is the tested blend with scale ONE"
        );
    }

    #[test]
    fn fog_is_clear_at_the_near_plane_and_white_at_the_far_plane() {
        let scene = RenderScene {
            fog: Some(Fog {
                near: 100.0,
                far: 1000.0,
            }),
            ..RenderScene::default()
        };
        assert_eq!(scene.fog_factor(100.0), 1.0, "the near plane is unfogged");
        assert_eq!(scene.fog_factor(1000.0), 0.0, "the far plane is fully fogged");
        assert_eq!(
            RenderScene::default().fog_factor(5000.0),
            1.0,
            "a unit without fog data keeps the factor at one"
        );
    }

    #[test]
    fn fog_depth_is_in_render_units_so_the_scene_scale_cancels() {
        let fog = Fog {
            near: 100.0,
            far: 1000.0,
        };
        let level = 550.0;
        let one = RenderScene {
            fog: Some(fog),
            transform: SceneTransform {
                center: [0.0; 3],
                scale: 1.0,
            },
            ..RenderScene::default()
        };
        let three = RenderScene {
            fog: Some(fog),
            transform: SceneTransform {
                center: [0.0; 3],
                scale: 3.0,
            },
            ..RenderScene::default()
        };
        assert!((one.fog_factor(level) - 0.5).abs() < 1e-6);
        assert_eq!(
            one.fog_factor(level),
            three.fog_factor(level * 3.0),
            "the same level-space distance fogs the same at any scene scale"
        );
    }

    fn assets() -> SceneAssets {
        SceneAssets::for_test(
            mesh(7),
            &[
                ("monster_wallcr", mesh(11)),
                ("raziel__player", mesh(13)),
            ],
        )
    }

    #[test]
    fn the_level_is_handle_zero_and_live_handles_follow_live_order() {
        let live = arena();
        let mut assets = assets();
        let scene = assets.build(&live, CameraView::identity());

        assert_eq!(scene.items.len(), 4, "room plus three live objects");
        assert_eq!(scene.items[0].mesh, MeshHandle::LEVEL);
        assert_eq!(scene.items[1].mesh, MeshHandle(1), "first live name");
        assert_eq!(scene.items[2].mesh, MeshHandle(2), "second live name");
        assert_eq!(
            scene.items[3].mesh,
            MeshHandle(1),
            "a duplicate name reuses its mesh handle"
        );
        assert_eq!(scene.items[1].world, [10, 0, 0]);
        assert_eq!(scene.items[3].world, [20, 0, 0]);
        assert_eq!(
            scene.items[0].class,
            RenderClass::Unclassified.code(),
            "room geometry is not a live class"
        );
        assert_eq!(scene.items[1].class, RenderClass::Monster.code());
    }

    #[test]
    fn material_one_is_the_flat_fallback_and_pages_follow_first_use() {
        let live = arena();
        let mut assets = assets();
        let scene = assets.build(&live, CameraView::identity());

        assert_eq!(
            scene.material_pages[0], None,
            "material 1 is always the flat fallback"
        );
        assert_eq!(scene.material_pages[1], Some(7), "level page first");
        assert_eq!(scene.material_pages[2], Some(11), "first live page");
        assert_eq!(scene.material_pages[3], Some(13), "second live page");
        assert_eq!(scene.material_count(), 4);

        assert_eq!(
            scene.meshes[0].material_indices,
            vec![1, 1, 1, 2],
            "level vertices keep flat then page 7"
        );
        assert_eq!(
            scene.meshes[1].material_indices,
            vec![1, 1, 1, 3],
            "the second page seen becomes global material 3"
        );
        assert_eq!(
            scene.meshes[2].material_indices,
            vec![1, 1, 1, 4],
            "the third page seen becomes global material 4"
        );
    }

    #[test]
    fn objects_are_drawn_the_way_they_were_placed() {
        let plank = SourceMesh { positions: vec![[100.0, 0.0, 0.0]], ..SourceMesh::default() };
        let mut assets = SceneAssets::for_test(SourceMesh::default(), &[("plank", plank)]);
        let mut live = LiveArena::new();
        for facing in [0, 1024, 1024] {
            live.spawn(LiveObject { rotation: [0, 0, facing], ..object("plank", [0; 3]) });
        }
        let camera = CameraView { mvp: [[0.0; 4]; 4] };
        let scene = assets.build(&live, camera);
        let meshes: Vec<_> = scene.items[1..].iter().map(|item| item.mesh).collect();
        assert_eq!(meshes, [MeshHandle(1), MeshHandle(2), MeshHandle(2)], "same way, same mesh");
    }

    #[test]
    fn invisible_objects_keep_their_place_and_handle() {
        let live = {
            let mut live = LiveArena::new();
            let mut hidden = object("raziel__player", [1, 2, 3]);
            hidden.visible = false;
            live.spawn(hidden);
            live
        };
        let mut assets = assets();
        let scene = assets.build(&live, CameraView::identity());

        assert_eq!(scene.items.len(), 2);
        assert!(!scene.items[1].visible);
        assert_eq!(scene.items[1].mesh, MeshHandle(1));
        assert_eq!(scene.visible_items().count(), 1);
    }

    #[test]
    fn an_unresolved_name_gets_a_stable_empty_handle() {
        let live = {
            let mut live = LiveArena::new();
            live.spawn(object("marker", [0, 0, 0]));
            live
        };
        let mut assets = SceneAssets::for_test(mesh(7), &[]);
        let scene = assets.build(&live, CameraView::identity());

        assert_eq!(scene.items.len(), 2);
        assert_eq!(scene.items[1].mesh, MeshHandle(1));
        assert!(scene.mesh(MeshHandle(1)).expect("handle exists").positions.is_empty());
    }

    fn scene_snapshot(scene: &RenderScene) -> (Vec<(u32, [i32; 3], bool)>, Vec<Vec<u16>>, Vec<Option<u16>>) {
        (
            scene
                .items
                .iter()
                .map(|item| (item.mesh.index(), item.world, item.visible))
                .collect(),
            scene
                .meshes
                .iter()
                .map(|mesh| mesh.material_indices.clone())
                .collect(),
            scene.material_pages.clone(),
        )
    }

    #[test]
    fn a_facing_without_a_resolved_model_falls_back_to_the_rest_mesh() {
        let live = arena();
        let player = live
            .iter()
            .find(|(_, object)| object.name == "raziel__player")
            .map(|(id, _)| id)
            .expect("the fixture places the player");
        let mut assets = assets();
        let rest = assets.build(&live, CameraView::identity());
        let faced = assets.build_with_facing(
            &live,
            CameraView::identity(),
            Some(PlayerFacing {
                player,
                yaw_binary: 1024.0,
                animation: None,
            }),
        );
        assert_eq!(
            faced, rest,
            "the test assets carry no model resolver, so the player keeps the rest mesh"
        );
    }

    #[test]
    fn an_actor_pose_without_a_resolved_model_keeps_the_rest_mesh() {
        let live = arena();
        let player = live
            .iter()
            .find(|(_, object)| object.name == "raziel__player")
            .map(|(id, _)| id)
            .expect("the fixture places the player");
        let mut assets = assets();
        let rest = assets.build(&live, CameraView::identity());
        let posed = assets.build_with_poses(
            &live,
            CameraView::identity(),
            &[ActorPose {
                actor: player,
                yaw_binary: 1024.0,
                animation: None,
                events: Vec::new(),
                position: None,
                rotation: None,
            }],
        );
        assert_eq!(posed, rest, "no resolver means the rest mesh");
    }

    #[test]
    fn a_pose_can_place_and_turn_an_object() {
        let mut live = arena();
        let (id, object) = live.iter().find(|(_, object)| object.name == "raziel__player").expect("the fixture places the player");
        let (place, turn) = ([7, 8, 9], [0x200, 0, 0x400]);
        assert_ne!((object.position, object.rotation), (place, turn));
        let pose = ActorPose { actor: id, yaw_binary: 0.0, animation: None, events: Vec::new(), position: Some(place), rotation: Some(turn) };
        let mut assets = assets();
        let posed = assets.build_with_poses(&live, CameraView::identity(), &[pose]);
        let object = live.get_mut(id).expect("live");
        (object.position, object.rotation) = (place, turn);
        assert_eq!(posed, assets.build(&live, CameraView::identity()), "as if it lay there");
    }

    #[test]
    fn the_same_live_state_builds_the_same_scene_twice() {
        let live = arena();
        let mut assets = assets();
        let first = assets.build(&live, CameraView::identity());
        let second = assets.build(&live, CameraView::identity());

        assert_eq!(first, second, "the whole scene must replay byte for byte");
        assert_eq!(scene_snapshot(&first), scene_snapshot(&second));
        assert_eq!(
            first.items.iter().map(|item| item.mesh).collect::<Vec<_>>(),
            second.items.iter().map(|item| item.mesh).collect::<Vec<_>>()
        );
    }
}
