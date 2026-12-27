//! The level in 3D: the camera, the scene to draw and what the pointer is on.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::document::Document;
use super::pick::{self, Ray};
use crate::engine::collision::CollisionMesh;
use crate::engine::scene::{CameraView, DrawItem, MeshData, MeshHandle, RenderScene, SceneTransform, SourceMesh, remap_mesh};
use crate::level::{self, FaceTexture, ObjectRecord, RoomTriangles, Tile};
use crate::object::ModelResolver;
use crate::pose;
use crate::render::{self, FlyCamera};

/// Half the side of the box that stands for an object without a model.
const MARKER: f32 = 80.0;
/// The floor of an object may be this much above it.
const STEP: i32 = 128;
/// Where the camera stops to look at a point: this far away, and above it.
const FOCUS: (f32, f32) = (1800.0, 900.0);
/// How fast the camera flies, in world units a second.
const SPEED: f32 = 3500.0;
/// Corners this near to each other are joined when a piece is placed.
const REACH: f32 = 250.0;
/// Two faces whose normals differ by less belong to one surface: 15 degrees.
const FLAT: f32 = 0.966;

/// One placed object as it is drawn.
struct Shown {
    mesh: SourceMesh,
    place: [f32; 3],
    low: [f32; 3],
    high: [f32; 3],
}

pub struct View {
    pub camera: FlyCamera,
    pub scene: RenderScene,
    /// Width over height of the part of the window the level is drawn in.
    pub aspect: f32,
    room: SourceMesh,
    /// What the room's faces showed when it was read, and their numbers in the
    /// file. They are in the order of the room's triangles.
    faces: Vec<(usize, Option<FaceTexture>)>,
    shape: RoomTriangles,
    floors: CollisionMesh,
    objects: Vec<Shown>,
    /// The levels around this one and where they lie.
    beside: Vec<(Rc<SourceMesh>, [i32; 3])>,
    models: BTreeMap<String, Option<SourceMesh>>,
    /// Where each texture page is in the scene's list.
    known: BTreeMap<u16, u16>,
    /// The model that is about to be placed.
    ghost: Option<String>,
    /// A point inside the room, where the player starts or over the floor.
    home: Option<[f32; 3]>,
}

/// What the pointer is on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    Object(usize),
    Room,
}

impl View {
    pub fn new(open: &Document, models: &mut ModelResolver) -> Result<Self, String> {
        let triangles = &open.facts.triangles;
        let room = room(open)?;
        let (center, scale) = render::fit_bounds(&room.positions)?;
        let transform = SceneTransform { center, scale };
        let mut view = Self {
            camera: FlyCamera::looking_at_with_up([-1.2, -1.2, 1.2], [0.0; 3], true),
            scene: RenderScene {
                camera: CameraView::identity(),
                transform,
                items: Vec::new(),
                meshes: Vec::new(),
                material_pages: Vec::new(),
                background: [18, 22, 26],
                fog: None,
                sprites: Vec::new(),
                beams: Vec::new(),
                shadows: Vec::new(),
                flash: [0.0; 3],
                gate: None,
                airs: Vec::new(),
            },
            aspect: 1.0,
            room,
            faces: faces(open)?,
            shape: triangles.clone(),
            floors: CollisionMesh::from_room_triangles(&triangles.vertices, &triangles.faces),
            objects: Vec::new(),
            beside: Vec::new(),
            models: BTreeMap::new(),
            known: BTreeMap::new(),
            ghost: None,
            home: None,
        };
        view.update(open, models)?;
        // Inside the room: where the player starts, or over its largest floor.
        let start = open.facts.objects.objects.iter().find(|object| object.name.eq_ignore_ascii_case("raziel"));
        let start = start.map(|start| start.position.map(f32::from)).or_else(|| {
            let floors = (0..view.faces.len()).map(|face| view.corners_of(face)).filter(|&face| pick::normal(face)[2] > FLAT);
            let [a, b, c] = floors.max_by(|a, b| pick::area(*a).total_cmp(&pick::area(*b)))?;
            Some(std::array::from_fn(|axis| (a[axis] + b[axis] + c[axis]) / 3.0))
        });
        if let Some([x, y, z]) = start {
            view.home = Some([x, y, z + 300.0]);
            view.look_from_near([x, y, z + 300.0]);
        }
        Ok(view)
    }

    /// The level over a wide floor at height 0, seen from the south.
    #[cfg(test)]
    pub fn over_a_floor(open: &Document, models: &mut ModelResolver) -> Self {
        let mut room = marker();
        room.positions.iter_mut().for_each(|[x, y, z]| (*x, *y, *z) = (*x * 100.0, *y * 100.0, z.min(0.0) * 10.0));
        let mut view = Self {
            camera: FlyCamera::looking_at_with_up([0.0, -2.0, 1.0], [0.0; 3], true),
            scene: RenderScene {
                camera: CameraView::identity(),
                transform: SceneTransform { center: [0.0; 3], scale: 0.001 },
                items: Vec::new(),
                meshes: Vec::new(),
                material_pages: Vec::new(),
                background: [0; 3],
                fog: None,
                sprites: Vec::new(),
                beams: Vec::new(),
                shadows: Vec::new(),
                flash: [0.0; 3],
                gate: None,
                airs: Vec::new(),
            },
            aspect: 1.0,
            room,
            faces: faces(open).expect("decodes"),
            shape: open.facts.triangles.clone(),
            floors: CollisionMesh::from_room_triangles(&[], &[]),
            objects: Vec::new(),
            beside: Vec::new(),
            models: BTreeMap::new(),
            known: BTreeMap::new(),
            ghost: None,
            home: None,
        };
        view.update(open, models).expect("the same room");
        view
    }

    /// Take over the document's present state. The camera stays.
    pub fn update(&mut self, open: &Document, models: &mut ModelResolver) -> Result<(), String> {
        let faces = faces(open)?;
        let triangles = &open.facts.triangles;
        if self.faces != faces || self.shape != *triangles {
            self.room = room(open)?;
            self.faces = faces;
        }
        if self.shape != *triangles {
            self.floors = CollisionMesh::from_room_triangles(&triangles.vertices, &triangles.faces);
            self.shape = triangles.clone();
        }
        self.objects = open.facts.objects.objects.iter().map(|object| shown(object, self.model(&object.name, models))).collect();
        self.compose();
        Ok(())
    }

    /// Put the room, the objects and the levels around into the scene.
    fn compose(&mut self) {
        let (mut pages, mut known) = (vec![None], BTreeMap::new());
        let mut meshes: Vec<MeshData> = vec![remap_mesh(&self.room, &mut pages, &mut known)];
        meshes.extend(self.objects.iter().map(|object| remap_mesh(&object.mesh, &mut pages, &mut known)));
        meshes.extend(self.beside.iter().map(|(mesh, _)| remap_mesh(mesh, &mut pages, &mut known)));
        let places = std::iter::once([0; 3])
            .chain(self.objects.iter().map(|object| object.place.map(|value| value as i32)))
            .chain(self.beside.iter().map(|(_, place)| *place));
        self.scene.items = (0..).zip(places).map(|(mesh, world)| {
            DrawItem { mesh: MeshHandle(mesh), world, visible: true, class: 0, part: None }
        }).collect();
        (self.scene.meshes, self.scene.material_pages) = (meshes, pages);
        (self.known, self.ghost) = (known, None);
    }

    /// Show these levels around this one.
    pub fn set_beside(&mut self, beside: Vec<(Rc<SourceMesh>, [i32; 3])>) {
        self.beside = beside;
        self.compose();
    }

    pub fn beside_count(&self) -> usize {
        self.beside.len()
    }

    /// The nearest of the levels around on the ray, and how far it is.
    pub fn hit_beside(&self, ray: &Ray) -> Option<(usize, f32)> {
        let hit = |(index, (mesh, place)): (usize, &(Rc<SourceMesh>, [i32; 3]))| {
            Some((index, ray.mesh(&mesh.positions, &mesh.indices, place.map(|value| value as f32))?.0))
        };
        self.beside.iter().enumerate().filter_map(hit).min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// The middle of a level around this one.
    pub fn middle_of(&self, beside: usize) -> Option<[f32; 3]> {
        let (mesh, place) = self.beside.get(beside)?;
        let count = mesh.positions.len().max(1) as f32;
        let sum = |axis: usize| mesh.positions.iter().map(|point| point[axis]).sum::<f32>();
        Some(std::array::from_fn(|axis| sum(axis) / count + place[axis] as f32))
    }

    /// Put the camera at a point, looking at another.
    pub fn look_from(&mut self, eye: [f32; 3], ahead: [f32; 3]) {
        let transform = &self.scene.transform;
        self.camera = FlyCamera::looking_at_with_up(transform.apply(eye), transform.apply(ahead), true);
    }

    fn model(&mut self, name: &str, models: &mut ModelResolver) -> Option<&SourceMesh> {
        if !self.models.contains_key(name) {
            let mesh = models.textured(name).filter(|mesh| !mesh.indices.is_empty()).map(SourceMesh::from_textured);
            self.models.insert(name.to_string(), mesh);
        }
        self.models.get(name).and_then(Option::as_ref)
    }

    /// Draw the model `name` at a point although it is not in the level, or
    /// stop doing so.
    pub fn show_ghost(&mut self, ghost: Option<(&str, [i16; 3])>, models: &mut ModelResolver) {
        let name = ghost.map_or("", |(name, _)| name);
        self.show_mesh(ghost, |view| shown(&ObjectRecord::default(), view.model(name, models)).mesh);
    }

    /// The same with any mesh. It is made when the name changes.
    pub fn show_mesh(&mut self, ghost: Option<(&str, [i16; 3])>, mesh: impl FnOnce(&mut Self) -> SourceMesh) {
        let own = self.objects.len() + self.beside.len() + 1;
        let name = ghost.map(|(name, _)| name.to_string());
        if self.ghost != name {
            self.scene.meshes.truncate(own);
            self.scene.items.truncate(own);
            if name.is_some() {
                let mesh = mesh(self);
                self.scene.meshes.push(remap_mesh(&mesh, &mut self.scene.material_pages, &mut self.known));
                self.scene.items.push(DrawItem { mesh: MeshHandle(own as u32), world: [0; 3], visible: true, class: 0, part: None });
            }
            self.ghost = name;
        }
        if let (Some(item), Some((_, place))) = (self.scene.items.get_mut(own), ghost) {
            item.world = place.map(i32::from);
        }
    }

    pub fn mvp(&self) -> [[f32; 4]; 4] {
        self.camera.mvp(self.aspect)
    }

    /// Where a point of the world is in the view, from -1 to 1 with y up, or
    /// nothing when it is behind the camera.
    pub fn project(&self, point: [f32; 3]) -> Option<[f32; 2]> {
        let mvp = self.mvp();
        let [x, y, z] = self.scene.transform.apply(point);
        let clip = |row: usize| mvp[0][row] * x + mvp[1][row] * y + mvp[2][row] * z + mvp[3][row];
        let depth = clip(3);
        (depth > 0.01).then(|| [clip(0) / depth, clip(1) / depth])
    }

    pub fn ray(&self, [x, y]: [f32; 2]) -> Option<Ray> {
        Ray::through(&self.mvp(), &self.scene.transform, x, y)
    }

    /// The nearest thing on the ray, and how far it is.
    pub fn hit(&self, ray: &Ray) -> Option<(Hit, f32)> {
        let room = self.hit_room(ray).map(|at| (Hit::Room, at));
        let objects = self.objects.iter().enumerate().filter_map(|(index, object)| {
            let mesh = &object.mesh;
            Some((Hit::Object(index), ray.mesh(&mesh.positions, &mesh.indices, object.place)?.0))
        });
        objects.chain(room).min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Where the ray meets the room itself.
    pub fn hit_room(&self, ray: &Ray) -> Option<f32> {
        Some(ray.mesh(&self.room.positions, &self.room.indices, [0.0; 3])?.0)
    }

    /// The part of the room that the ray meets: a triangle, or the two that make
    /// up its rectangle. They are numbered as in the file.
    pub fn part(&self, ray: &Ray) -> Option<BTreeSet<usize>> {
        let (_, hit) = ray.mesh(&self.room.positions, &self.room.indices, [0.0; 3])?;
        let (number, texture) = *self.faces.get(hit)?;
        let tile = |texture: Option<FaceTexture>| texture.map(|texture| texture.tile());
        // The other half shows the same texture across the longest side.
        let [a, b, c] = self.corners_of(hit);
        let length = |[from, to]: &[[f32; 3]; 2]| (0..3).map(|axis| (from[axis] - to[axis]).powi(2)).sum::<f32>();
        let long = [[a, b], [b, c], [c, a]].into_iter().max_by(|x, y| length(x).total_cmp(&length(y)))?;
        let other = (0..self.faces.len()).find(|&face| {
            face != hit
                && tile(self.faces[face].1) == tile(texture)
                && long.iter().all(|end| self.corners_of(face).contains(end))
        });
        Some(std::iter::once(number).chain(other.map(|face| self.faces[face].0)).collect())
    }

    /// These faces and those beside them, `steps` times over. `flat` goes on
    /// only where the surface does.
    pub fn spread(&self, from: &BTreeSet<usize>, steps: usize, flat: bool) -> BTreeSet<usize> {
        let sides = |face: usize| {
            let [a, b, c] = self.corners_of(face).map(|corner| corner.map(|value| value as i32));
            [[a, b], [b, c], [c, a]].map(|[a, b]| if a < b { [a, b] } else { [b, a] })
        };
        let mut beside: BTreeMap<[[i32; 3]; 2], Vec<usize>> = BTreeMap::new();
        for face in 0..self.faces.len() {
            for side in sides(face) {
                beside.entry(side).or_default().push(face);
            }
        }
        let mut found: BTreeSet<usize> = (0..self.faces.len()).filter(|&face| from.contains(&self.faces[face].0)).collect();
        let mut edge: Vec<usize> = found.iter().copied().collect();
        for _ in 0..steps {
            let mut next = Vec::new();
            for face in edge {
                let normal = pick::normal(self.corners_of(face));
                for &other in sides(face).iter().flat_map(|side| &beside[side]) {
                    let goes_on = || pick::dot(normal, pick::normal(self.corners_of(other))) > FLAT;
                    if (!flat || goes_on()) && found.insert(other) {
                        next.push(other);
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            edge = next;
        }
        found.into_iter().map(|face| self.faces[face].0).collect()
    }

    /// Only those of these faces that are drawn.
    pub fn drawn(&self, faces: &BTreeSet<usize>) -> BTreeSet<usize> {
        self.faces.iter().map(|face| face.0).filter(|face| faces.contains(face)).collect()
    }

    /// The step that joins the nearest of `corners` to a corner of the room,
    /// or none when nothing is near. `apart` are faces that do not count.
    pub fn snap(&self, corners: &[[f32; 3]], apart: &BTreeSet<usize>) -> [f32; 3] {
        let room = (0..self.faces.len()).filter(|&face| !apart.contains(&self.faces[face].0)).flat_map(|face| self.corners_of(face));
        let (mut best, mut step) = (REACH * REACH, [0.0; 3]);
        // Only those that can be near to any.
        let edge = |pick: fn(f32, f32) -> f32, from: f32| -> [f32; 3] {
            std::array::from_fn(|axis| corners.iter().map(|corner| corner[axis]).fold(from, pick))
        };
        let (low, high) = (edge(f32::min, f32::INFINITY), edge(f32::max, f32::NEG_INFINITY));
        let near = |point: &[f32; 3]| (0..3).all(|axis| point[axis] > low[axis] - REACH && point[axis] < high[axis] + REACH);
        for point in room.filter(near) {
            for corner in corners {
                let way: [f32; 3] = std::array::from_fn(|axis| point[axis] - corner[axis]);
                let length = pick::dot(way, way);
                if length < best {
                    (best, step) = (length, way);
                }
            }
        }
        step
    }

    /// What the face with this number in the file shows.
    pub fn texture_of(&self, number: usize) -> Option<Tile> {
        self.faces.iter().find(|face| face.0 == number)?.1.as_ref().map(FaceTexture::tile)
    }

    fn corners_of(&self, face: usize) -> [[f32; 3]; 3] {
        [0, 1, 2].map(|corner| self.room.positions[self.room.indices[face * 3 + corner] as usize])
    }

    /// The corners of the faces with these numbers in the file.
    pub fn outline(&self, numbers: &BTreeSet<usize>) -> Vec<[[f32; 3]; 3]> {
        let shown = self.faces.iter().enumerate().filter(|(_, (number, _))| numbers.contains(number));
        shown.map(|(face, _)| self.corners_of(face)).collect()
    }

    /// The highest floor under a point, looked for from a step above it.
    pub fn floor(&self, [x, y, z]: [i32; 3]) -> Option<i32> {
        self.floors.ground_height(x, y, z + STEP)
    }

    /// The corners of the box around an object: bit 0 of the number is the high
    /// side along x, bit 1 along y, bit 2 along z.
    pub fn corners(&self, object: usize) -> Option<[[f32; 3]; 8]> {
        let Shown { low, high, place, .. } = self.objects.get(object)?;
        Some(std::array::from_fn(|corner| {
            std::array::from_fn(|axis| place[axis] + if corner >> axis & 1 == 0 { low[axis] } else { high[axis] })
        }))
    }

    pub fn look_at(&mut self, object: usize) {
        if let Some(corners) = self.corners(object) {
            let middle = std::array::from_fn(|axis| (corners[0][axis] + corners[7][axis]) / 2.0);
            self.look_from_near(middle);
        }
    }

    pub fn look_at_faces(&mut self, faces: &BTreeSet<usize>) {
        self.look_at_corners(&self.outline(faces).into_iter().flatten().collect::<Vec<_>>());
    }

    /// Where the camera is, in the world.
    pub fn eye(&self) -> [f32; 3] {
        let SceneTransform { center, scale } = self.scene.transform;
        std::array::from_fn(|axis| self.camera.position()[axis] / scale + center[axis])
    }

    /// The way the camera looks over the ground, in 4096 units per turn.
    pub fn looking(&self) -> Option<i16> {
        let [x, y, _] = self.ray([0.0; 2])?.step;
        Some(((x.atan2(-y) * 4096.0 / std::f32::consts::TAU).round() as i32).rem_euclid(4096) as i16)
    }

    /// Look one way over the room, from as far back as its start leaves room
    /// for. `facing` is in 4096 units per turn.
    pub fn look_towards(&mut self, facing: i16) {
        let (sin, cos) = (f32::from(facing) * std::f32::consts::TAU / 4096.0).sin_cos();
        let back = Ray { from: self.home.unwrap_or_else(|| self.eye()), step: [-sin * FOCUS.0, cos * FOCUS.0, 0.0] };
        let place = back.at(self.clear(&back));
        let ahead = [place[0] + sin * FOCUS.0, place[1] - cos * FOCUS.0, place[2]];
        let transform = &self.scene.transform;
        self.camera = FlyCamera::looking_at_with_up(transform.apply(place), transform.apply(ahead), true);
    }

    /// How much of a step is free, to stay clear of the wall behind.
    fn clear(&self, ray: &Ray) -> f32 {
        let wall = ray.mesh(&self.room.positions, &self.room.indices, [0.0; 3]).map_or(f32::INFINITY, |(at, _)| at);
        (wall * 0.85).min(1.0)
    }

    pub fn look_at_corners(&mut self, corners: &[[f32; 3]]) {
        if !corners.is_empty() {
            let middle = std::array::from_fn(|axis| corners.iter().map(|corner| corner[axis]).sum::<f32>() / corners.len() as f32);
            self.look_from_near(middle);
        }
    }

    /// Look at a point from the side with the most room between the walls.
    fn look_from_near(&mut self, point: [f32; 3]) {
        let free = |side: usize| {
            let (sin, cos) = (side as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            let ray = Ray { from: point, step: [-sin * FOCUS.0, -cos * FOCUS.0, FOCUS.1] };
            (ray, self.clear(&ray))
        };
        let (ray, distance) = (1..8).map(free).fold(free(0), |best, next| if next.1 > best.1 { next } else { best });
        let transform = &self.scene.transform;
        self.camera = FlyCamera::looking_at_with_up(transform.apply(ray.at(distance)), transform.apply(point), true);
    }

    /// Fly for a time, as fast in a small level as in a big one.
    pub fn fly(&mut self, forward: f32, strafe: f32, rise: f32, seconds: f32, fast: bool) {
        let pace = SPEED * self.scene.transform.scale / render::FLY_SPEED;
        self.camera.fly(forward * pace, strafe * pace, rise * pace, seconds, fast);
    }
}

fn room(open: &Document) -> Result<SourceMesh, String> {
    level::unit_room_mesh(open.bytes.clone()).map(SourceMesh::from_room).map_err(|error| error.to_string())
}

fn faces(open: &Document) -> Result<Vec<(usize, Option<FaceTexture>)>, String> {
    level::drawn_faces(&open.bytes).map_err(|error| error.to_string())
}

/// The model of an object in its place, unless it has none.
pub(super) fn solid(object: &ObjectRecord, models: &mut ModelResolver) -> Option<(SourceMesh, [f32; 3])> {
    let model = models.textured(&object.name).filter(|mesh| !mesh.indices.is_empty()).map(SourceMesh::from_textured)?;
    let Shown { mesh, place, .. } = shown(object, Some(&model));
    Some((mesh, place))
}

/// The model turned as the record says, or a box.
fn shown(object: &ObjectRecord, model: Option<&SourceMesh>) -> Shown {
    let mut mesh = model.cloned().unwrap_or_else(marker);
    pose::turn_placed(mesh.positions.iter_mut(), object.rotation);
    let edge = |pick: fn(f32, f32) -> f32, from: f32| -> [f32; 3] {
        std::array::from_fn(|axis| mesh.positions.iter().map(|position| position[axis]).fold(from, pick))
    };
    let (low, high) = (edge(f32::min, f32::INFINITY), edge(f32::max, f32::NEG_INFINITY));
    Shown { mesh, place: object.position.map(f32::from), low, high }
}

pub(super) fn marker() -> SourceMesh {
    let positions: Vec<[f32; 3]> =
        (0..8).map(|corner| std::array::from_fn(|axis| if corner >> axis & 1 == 0 { -MARKER } else { MARKER })).collect();
    let quads = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
    let indices = quads.iter().flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d]).collect();
    SourceMesh { uvs: vec![[0; 2]; 8], material_indices: vec![1; 8], pages: Vec::new(), positions, indices, ..SourceMesh::default() }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{FaceTexture, View, marker, shown};
    use crate::editor::document::Document;
    use crate::editor::pick::Ray;
    use crate::level::ObjectRecord;
    use crate::level_edit::tests::unit;
    use crate::object::ModelResolver;

    #[test]
    fn an_object_is_drawn_turned_and_boxed() {
        let mut beam = marker();
        // A beam towards -y, where an unturned body looks.
        beam.positions.iter_mut().for_each(|point| point[1] = if point[1] < 0.0 { -900.0 } else { 0.0 });
        let record = ObjectRecord { position: [5, 6, 7], rotation: [0, 0, 1024], ..ObjectRecord::default() };
        let turned = shown(&record, Some(&beam));
        assert_eq!(turned.place, [5.0, 6.0, 7.0]);
        let facing = crate::engine::perception::turned([0, -1, 0], 1024);
        assert_eq!(facing, [4096, 0], "a quarter turn looks to +x");
        assert_eq!((turned.low[0].round(), turned.high[0].round()), (0.0, 900.0));
    }

    #[test]
    fn a_click_takes_both_halves_of_a_rectangle() {
        let folder = tempfile::tempdir().expect("tempdir");
        let dat = folder.path().join("BIGFILE.DAT");
        let entry = [1, 0, unit().len() as u32, 20].into_iter().flat_map(u32::to_le_bytes);
        std::fs::write(&dat, entry.chain(*b"IR35").chain(unit()).collect::<Vec<_>>()).expect("write");
        std::fs::write(folder.path().join("experience.txt"), "title Plus").expect("write");
        let open = Document::open(&dat, folder.path(), "lair35").expect("opens");
        let mut view = View::over_a_floor(&open, &mut ModelResolver::load(&dat).expect("loads"));
        // Two squares side by side, each cut along its diagonal.
        let square = |x: f32| [[x, 0.0, 0.0], [x + 64.0, 0.0, 0.0], [x + 64.0, 64.0, 0.0], [x, 0.0, 0.0], [x + 64.0, 64.0, 0.0], [x, 64.0, 0.0]];
        view.room.positions = [square(0.0), square(64.0)].concat();
        view.room.indices = (0..12).collect();
        let texture = Some(FaceTexture { page: 5, word: 5, uvs: [[0, 0], [62, 0], [62, 62]] });
        // A trigger face, number 2, is not drawn.
        view.faces = [0, 1, 3, 4].map(|number| (number, texture)).to_vec();
        let click = |view: &View, x: f32, y: f32| {
            view.part(&Ray { from: [x, y, 100.0], step: [0.0, 0.0, -1.0] }).map(Vec::from_iter)
        };
        let tile = || "5:0,0,62,62".to_string();
        assert_eq!(click(&view, 50.0, 10.0), Some(vec![0, 1]));
        assert_eq!(click(&view, 74.0, 50.0), Some(vec![3, 4]));
        assert_eq!(view.outline(&[4, 3].into()).len(), 2);
        assert_eq!((view.texture_of(3).map(|tile| tile.to_string()), view.texture_of(2)), (Some(tile()), None));
        view.faces[1].1 = Some(FaceTexture { page: 6, word: 6, uvs: [[0, 0], [62, 0], [62, 62]] });
        assert_eq!(click(&view, 50.0, 10.0), Some(vec![0]), "the other half shows something else");
        assert_eq!(view.spread(&[0].into(), 1, false), [0, 1, 4].into());
        assert_eq!(view.spread(&[0].into(), usize::MAX, true), [0, 1, 3, 4].into(), "the whole floor");
        for corner in [7, 8, 10] {
            view.room.positions[corner][2] = 64.0;
        }
        assert_eq!(view.spread(&[0].into(), usize::MAX, true), [0, 1].into(), "a part that rises is another surface");
        assert_eq!(view.snap(&[[130.0, 70.0, 5.0], [400.0, 0.0, 0.0]], &BTreeSet::new()), [-2.0, -6.0, 59.0]);
        assert_eq!(view.snap(&[[130.0, 70.0, 5.0]], &[0, 1, 3, 4].into()), [0.0; 3], "not to itself");
    }
}
