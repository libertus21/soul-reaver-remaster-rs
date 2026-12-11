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

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::Path;

use crate::engine::class::RenderClass;
use crate::engine::collision::CollisionMesh;
use crate::engine::interaction;
use crate::engine::live::{LiveArena, LiveId};
use crate::engine::realm::{self, Realm};
use crate::engine::world::World;
use crate::level::{self, LevelError};
use crate::object::{self, ModelResolver, ObjectError};
use crate::object_texture::{self, PageBank};
use crate::render;
use crate::textures::TexturesError;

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
    pub uvs: Vec<[u8; 2]>,
    pub indices: Vec<u32>,
    pub material_indices: Vec<u16>,
    pub pages: Vec<u16>,
}

impl SourceMesh {
    fn from_room(room: level::RoomMesh) -> Self {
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
            uvs,
            indices: room.indices,
            material_indices,
            pages: room.pages,
        }
    }

    fn from_textured(mesh: object::TexturedMesh) -> Self {
        Self {
            positions: mesh.positions,
            uvs: mesh.uvs,
            indices: mesh.indices,
            material_indices: mesh
                .material_indices
                .iter()
                .map(|&material| u16::from(material))
                .collect(),
            pages: mesh.pages,
        }
    }
}

/// One mesh after the scene-wide material remap. `material_indices` are
/// 1-based into [`RenderScene::material_pages`].
#[derive(Debug, Default, Clone, PartialEq)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[u8; 2]>,
    pub indices: Vec<u32>,
    pub material_indices: Vec<u16>,
}

/// One draw submission: a mesh plus its integer world translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawItem {
    pub mesh: MeshHandle,
    pub world: [i32; 3],
    pub visible: bool,
    pub class: u8,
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
/// decoded page from `TEXTURES.BIG`. Material index `m` (1-based) is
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
}

impl RenderScene {
    /// Number of materials, including the flat fallback.
    pub fn material_count(&self) -> usize {
        self.material_pages.len()
    }

    /// Visible draw items in scene order.
    pub fn visible_items(&self) -> impl Iterator<Item = &DrawItem> + '_ {
        self.items.iter().filter(|item| item.visible)
    }

    /// Resolve `handle` to its mesh.
    pub fn mesh(&self, handle: MeshHandle) -> Option<&MeshData> {
        self.meshes.get(handle.index() as usize)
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
    /// Animation events the actor's clip crossed this frame (sound cues and
    /// other keyed effects; nothing consumes them yet).
    pub events: Vec<crate::sra::AnimEvent>,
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
    /// Morph weight the room positions were last evaluated at (`None` = never).
    realm_weight: Option<i32>,
    background: [u8; 3],
}

impl SceneAssets {
    /// Load the room geometry and, when requested, validate its texture pages.
    ///
    /// Page validation happens here, before any window exists: a missing or
    /// out-of-range page is a [`SceneError::Textures`] (exit 2). The returned
    /// bank is moved to the wgpu backend once the window opens.
    pub fn load(
        path: &Path,
        entry: usize,
        textures: Option<&Path>,
    ) -> Result<(Self, Option<PageBank>), SceneError> {
        let room = load_room(path, entry)?;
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
        Ok((
            Self {
                level,
                transform: SceneTransform { center, scale },
                spawn,
                resolver: Some(resolver),
                cache: BTreeMap::new(),
                realm_weight: None,
                background: [0; 3],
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
    pub fn reload(&mut self, path: &Path, entry: usize) -> Result<(), SceneError> {
        let room = load_room(path, entry)?;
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
        self.realm_weight = None;
        if self.resolver.is_none() {
            self.resolver = Some(ModelResolver::load(path)?);
        }
        Ok(())
    }

    pub fn transform(&self) -> SceneTransform {
        self.transform
    }

    /// Move the room vertices to the realm's morph weight and take its back
    /// colour.
    ///
    /// `world` must be the unit this room was loaded from. A textured room mesh
    /// repeats each face's three vertices, so render vertex `k` is room vertex
    /// `faces[k / 3][k % 3]`; an untextured one is the room vertex list itself.
    /// Positions are only rewritten when the weight changes.
    pub fn apply_realm(&mut self, world: &World, realm: &Realm) {
        let morph = &world.morph;
        self.background = realm.back_color(morph.back_color, morph.spectral_back_color);
        let weight = realm.vertex_weight();
        if morph.vertices.is_empty() || self.realm_weight == Some(weight) {
            return;
        }
        self.realm_weight = Some(weight);
        let room = &world.room;
        let mut moved: Vec<Option<[i16; 3]>> = vec![None; room.vertices.len()];
        for record in &morph.vertices {
            if let Some(slot) = moved.get_mut(usize::from(record.vertex)) {
                *slot = Some(realm::morph_position(record, weight));
            }
        }
        let flat = self.level.positions.len() == room.vertices.len();
        if !flat && self.level.positions.len() != room.faces.len() * 3 {
            return;
        }
        for (index, position) in self.level.positions.iter_mut().enumerate() {
            let source = if flat { index } else { room.faces[index / 3][index % 3] as usize };
            if let Some(Some(point)) = moved.get(source) {
                *position = point.map(f32::from);
            }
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
    /// path the hierarchy viewer uses). Every other object keeps the authored
    /// rest mesh: the level's placed-object record carries **no rotation**
    /// field, so applying one would invent data the level does not hold.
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
        let mut material_pages: Vec<Option<u16>> = vec![None];
        let mut page_indices: BTreeMap<u16, u16> = BTreeMap::new();
        let mut meshes = vec![remap_mesh(
            &self.level,
            &mut material_pages,
            &mut page_indices,
        )];
        let mut items = vec![DrawItem {
            mesh: MeshHandle::LEVEL,
            world: [0, 0, 0],
            visible: true,
            class: RenderClass::Unclassified.code(),
        }];

        let posed_by_id: HashMap<LiveId, &ActorPose> =
            poses.iter().map(|pose| (pose.actor, pose)).collect();
        let mut handles: BTreeMap<String, MeshHandle> = BTreeMap::new();
        for (id, object) in live.iter() {
            let posed = posed_by_id.get(&id).and_then(|pose| {
                self.posed_mesh(
                    &object.name,
                    pose.yaw_binary,
                    pose.animation.as_deref(),
                )
            });
            if let Some(mesh) = posed {
                let handle = MeshHandle(meshes.len() as u32);
                meshes.push(remap_mesh(&mesh, &mut material_pages, &mut page_indices));
                items.push(DrawItem {
                    mesh: handle,
                    world: object.position,
                    visible: object.visible,
                    class: object.class.code(),
                });
                continue;
            }
            let handle = match handles.get(&object.name) {
                Some(handle) => *handle,
                None => {
                    let data = match self.object_mesh(&object.name) {
                        Some(mesh) => {
                            remap_mesh(&mesh, &mut material_pages, &mut page_indices)
                        }
                        None => MeshData::default(),
                    };
                    let handle = MeshHandle(meshes.len() as u32);
                    meshes.push(data);
                    handles.insert(object.name.clone(), handle);
                    handle
                }
            };
            items.push(DrawItem {
                mesh: handle,
                world: object.position,
                visible: object.visible,
                class: object.class.code(),
            });
        }

        RenderScene {
            camera,
            transform: self.transform,
            items,
            meshes,
            material_pages,
            background: self.background,
        }
    }

    fn posed_mesh(
        &mut self,
        name: &str,
        yaw_binary: f32,
        animation: Option<&[crate::pose::SlotPose]>,
    ) -> Option<SourceMesh> {
        let mesh = self.resolver.as_mut().and_then(|resolver| {
            resolver.posed_textured_with_poses(name, yaw_binary, animation)
        })?;
        Some(SourceMesh::from_textured(mesh))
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
            realm_weight: None,
            background: [0; 3],
        }
    }
}

/// Read one archive entry's room mesh, textured when its pages resolve and flat
/// geometry otherwise.
///
/// Shared by [`SceneAssets::load`] and [`SceneAssets::reload`] so the two cannot
/// pick different room meshes for the same entry.
fn load_room(path: &Path, entry: usize) -> Result<level::RoomMesh, SceneError> {
    match level::read_entry_room_mesh_textured(path, entry, false, None) {
        Ok((_, room)) => Ok(room),
        Err(LevelError::RoomTexturesMissing) => {
            let (_, room) = level::read_entry_room_mesh(path, entry, false, None)?;
            Ok(room)
        }
        Err(error) => Err(SceneError::Level(error)),
    }
}

/// Remap one source mesh's local material indices into the scene-wide table.
///
/// First use wins, so the flat fallback is always material 1 and pages follow
/// in mesh-order first-use order. `BTreeMap` lookup is fine; its iteration is
/// never used.
fn remap_mesh(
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
        uvs: source.uvs.clone(),
        indices: source.indices.clone(),
        material_indices,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ActorPose, CameraView, MeshHandle, PlayerFacing, RenderScene, SceneAssets, SourceMesh,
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
            uvs: vec![[0, 0], [255, 0], [0, 255], [255, 255]],
            indices: vec![0, 1, 2, 1, 2, 3],
            material_indices: vec![1, 1, 1, 2],
            pages: vec![page],
        }
    }

    fn object(name: &str, position: [i32; 3]) -> LiveObject {
        LiveObject {
            name: name.to_string(),
            class: classify(name),
            position,
            visible: true,
            slot: None,
            anim_index: 0,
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
        assets.apply_realm(&world, &realm);
        assert_eq!(assets.level.positions[2], [0.0, 10.0, 0.0], "material is the home position");
        realm.set_instant();
        realm.request_shift();
        realm.step(crate::engine::realm::TICK_TIME_MULT);
        assets.apply_realm(&world, &realm);
        assert_eq!(assets.level.positions[2], [0.0, 10.0, 7.0]);
        assert_eq!(assets.level.positions[4], [0.0, 10.0, 7.0], "face 1 corner 1 is vertex 2");
        assert_eq!(assets.level.positions[0], [0.0; 3], "unmorphed vertices are untouched");
        assert_eq!(assets.background, [4, 0x30, 0x50]);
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
            }],
        );
        assert_eq!(posed, rest, "no resolver means the rest mesh");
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
