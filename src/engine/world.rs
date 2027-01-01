//! World and level data, constructed once from a loaded unit.
//!
//! Construction reuses the existing level parser: [`level::resolve_unit_entry`]
//! finds the archive entry by the unit's self-declared name, then
//! [`level::read_entry_objects`] reads the object array. No parsing is
//! duplicated here. The placed database is built once; the tick loop (T4+)
//! queries it and never iterates it.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use crate::engine::collision::CollisionMesh;
use crate::engine::doorway::Doorway;
use crate::engine::placed::{PlacedDb, PlacedObject};
use crate::engine::planner::Ways;
use crate::level::{self, GroupWorldRoom, LevelError, RoomMorph, RoomTriangles, Who};
use crate::level_edit::{self, Experience, UnitSource};
use crate::object_path::ObjectPath;

/// The level header's flag of a unit in the sun.
const SUNNY: u32 = 2;

/// Loaded unit identity. `rooms` is 1 for a single unit and the number of
/// family members for a `--group` load.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LevelData {
    pub name: String,
    pub entry: usize,
    pub rooms: usize,
    /// The unit's own id; `None` for a `--group` world.
    pub unit_id: Option<i16>,
    /// Where the unit came from, with the changes it got.
    pub source: UnitSource,
    /// The experience being played; the next unit loads from it too.
    pub experience: Option<Arc<Experience>>,
    /// The height of the unit's water surface; `None` without water.
    pub water: Option<i32>,
    /// How far scripts have raised it.
    pub risen: i32,
    /// Its ground is in the sun, where no shade covers it.
    pub sunny: bool,
}

/// The authored world: level identity, the placed-object database and the
/// horizontal collision mesh built from the same loaded room triangles.
///
/// `room` keeps the authored (material) triangles and `morph` the unit's
/// spectral morph data, so the realm shift can rebuild `collision` from the
/// morphed positions. Both stay empty for a `--group` world, which does not
/// morph (see `docs/notes/realm-morph.md`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct World {
    pub level: LevelData,
    pub placed: PlacedDb,
    /// What stops Raziel.
    pub collision: CollisionMesh,
    /// What stops monsters and the camera, where it is not the same.
    pub monster_walls: Option<CollisionMesh>,
    pub camera_walls: Option<CollisionMesh>,
    /// The numbered places of the unit, for the monster of its fight.
    pub marks: Vec<([i32; 3], u16)>,
    /// What monsters know of it when they look for their way.
    pub ways: Arc<Ways>,
    /// The floors that hold monsters, for those of other units.
    pub floors: Arc<CollisionMesh>,
    /// In the lair of Melchiah: the bars he can pass, alone, and what stops
    /// monsters without them.
    pub bars: Option<[CollisionMesh; 2]>,
    /// The bars that stop Raziel, which he can learn to go through.
    pub gratings: Option<CollisionMesh>,
    /// The faces in the shade, alone.
    pub shades: Option<CollisionMesh>,
    /// The floors that tilt the camera.
    pub slopes: Option<CollisionMesh>,
    /// The faces that a monster can come out of, alone.
    pub soft: Option<CollisionMesh>,
    /// The faces Raziel can climb, alone (`docs/notes/wall-climbing.md`).
    pub climbable: CollisionMesh,
    pub room: RoomTriangles,
    pub morph: RoomMorph,
    /// The ways into the next units; none in a `--group` world.
    pub doorways: Vec<Doorway>,
    /// Every placed `campath` record, in placed order. The camera path flag
    /// selects one of them; the world never parses a spline by itself.
    pub campaths: Vec<level::CampathPlacement>,
    /// The paths of the placed objects that move, by their slot in `placed`.
    pub paths: BTreeMap<usize, Arc<ObjectPath>>,
}

/// Why a world could not be built.
#[derive(Debug)]
pub enum WorldError {
    UnitNotFound { name: String },
    EmptyReport,
    Level(LevelError),
}

impl From<LevelError> for WorldError {
    fn from(error: LevelError) -> Self {
        Self::Level(error)
    }
}

impl fmt::Display for WorldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnitNotFound { name } => {
                write!(f, "unit '{name}' was not found in the archive")
            }
            Self::EmptyReport => write!(f, "archive entry produced no object report"),
            Self::Level(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for WorldError {}

impl World {
    fn walls_of(&self, who: Who, vertices: &[[i32; 3]]) -> CollisionMesh {
        let (vertices, faces) = self.room.moved(vertices, self.room.faces_for(who).collect());
        CollisionMesh::of_room(&vertices, &faces, &self.room.flags_that_stop(who))
    }

    /// Build the walls of the room with its vertices there.
    pub fn raise_walls(&mut self, vertices: &[[i32; 3]]) {
        self.collision = self.walls_of(Who::Raziel, vertices);
        [self.monster_walls, self.camera_walls] =
            [Who::Monster, Who::Camera].map(|who| self.room.differs_for(who).then(|| self.walls_of(who, vertices)));
        if self.bars.is_some() {
            self.raise_bars(vertices);
        }
        self.gratings = self.room.bars.contains(&true).then(|| {
            let bars = |face: usize| self.room.bars.get(face).copied().unwrap_or(false);
            let faces = self.room.faces_for(Who::Raziel).zip(self.room.flags_that_stop(Who::Raziel)).filter(|((face, _), _)| bars(*face));
            let (faces, flags): (Vec<_>, Vec<_>) = faces.unzip();
            let (vertices, faces) = self.room.moved(vertices, faces);
            CollisionMesh::of_room(&vertices, &faces, &flags)
        });
        [self.shades, self.soft, self.slopes] = [&self.room.shaded, &self.room.stings, &self.room.slopes].map(|which| {
            which.contains(&true).then(|| {
                let faces = self.room.faces_for(Who::Raziel).filter(|(face, _)| which.get(*face).copied().unwrap_or(false));
                let (vertices, faces) = self.room.moved(vertices, faces.collect());
                CollisionMesh::from_room_triangles(&vertices, &faces)
            })
        });
        let faces: Vec<_> = self.room.faces_in_the_way().collect();
        // Only for Melchiah are bars no walls.
        let bars = |face: usize| self.bars.is_some() && self.room.bars.get(face).copied().unwrap_or(false);
        let bars: Vec<bool> = faces.iter().map(|&(face, _)| bars(face)).collect();
        let (vertices, faces) = self.room.moved(vertices, faces);
        let moved = self.room.groups.first().map_or([0; 3], |group| group.offset);
        let sphere = self.room.sphere.map(|(middle, far)| ([0, 1, 2].map(|axis| middle[axis] + moved[axis]), far));
        self.ways = Arc::new(Ways::barred(&vertices, &faces, &bars).within(sphere).with_marks_of(&self.ways));
        self.floors = Arc::new(self.monster_walls().only_floors());
    }

    fn raise_bars(&mut self, vertices: &[[i32; 3]]) {
        let room = &self.room;
        let faces: Vec<_> = room.faces_for(Who::Monster).zip(room.flags_that_stop(Who::Monster)).collect();
        self.bars = Some([true, false].map(|bars| {
            let part = faces.iter().filter(|((face, _), _)| room.bars.get(*face).copied().unwrap_or(false) == bars);
            let (faces, flags): (Vec<_>, Vec<_>) = part.copied().unzip();
            let (vertices, faces) = room.moved(vertices, faces);
            CollisionMesh::of_room(&vertices, &faces, &flags)
        }));
    }

    pub fn monster_walls(&self) -> &CollisionMesh {
        self.monster_walls.as_ref().unwrap_or(&self.collision)
    }

    pub fn camera_walls(&self) -> &CollisionMesh {
        self.camera_walls.as_ref().unwrap_or(&self.collision)
    }

    /// The walls while a block moves: a block's, or Raziel's by it.
    pub fn walls_by_a_block(&self, who: Who, vertices: &[[i32; 3]]) -> Cow<'_, CollisionMesh> {
        if self.room.differs_for(who) { Cow::Owned(self.walls_of(who, vertices)) } else { Cow::Borrowed(&self.collision) }
    }

    /// Resolve `name` in the archive, or among the loose levels beside it
    /// ([`level_edit::resolve`]), and build the world from that unit.
    pub fn load(dat: &Path, name: &str) -> Result<Self, WorldError> {
        Self::load_with(dat, name, None)
    }

    /// [`World::load`] inside an experience.
    ///
    /// The unit is read once: `unit_world` returns both the placed-object
    /// report and the integer room triangles, so the collision mesh is built
    /// from the same parse that feeds placement.
    pub fn load_with(dat: &Path, name: &str, experience: Option<Arc<Experience>>) -> Result<Self, WorldError> {
        let Some(source) = level_edit::resolve(dat, name, experience.as_deref()) else {
            return Err(WorldError::UnitNotFound { name: name.to_string() });
        };
        let bytes = source.bytes(dat)?;
        let (unit_name, report, triangles, morph, doorways) = level::unit_world(&bytes)?;
        let mut world = Self::from_report(unit_name, source.entry, &report);
        (world.level.source, world.level.experience) = (source, experience);
        world.climbable = CollisionMesh::from_room_triangles(&triangles.vertices, &triangles.climbable);
        world.room = triangles;
        world.bars = report.objects.iter().any(|object| object.name.trim_end_matches('_') == crate::engine::melchiah::NAME).then(Default::default);
        world.raise_walls(&world.room.vertices.clone());
        world.morph = morph;
        world.doorways = doorways;
        world.paths = level::object_paths(&bytes, &report);
        let data = level::parse_pcm_bytes(&bytes).ok().and_then(|unit| bytes.get(unit.structure.data_base..));
        world.marks = data.map(level::marks).unwrap_or_default();
        Arc::make_mut(&mut world.ways).set_marks(&world.marks);
        world.level.water = data.and_then(level::water_level);
        world.level.sunny = data.is_some_and(|data| crate::engine::score::level_flags(data) & SUNNY != 0);
        Ok(world)
    }

    /// Whether this is a stretch of a shaft: walls and ways out, and no floor.
    /// What falls here falls into the next unit.
    pub fn is_shaft(&self) -> bool {
        !self.doorways.is_empty() && !self.collision.is_empty() && !self.collision.has_ground()
    }

    /// Build the world from an already parsed object report.
    ///
    /// The collision mesh stays empty; callers that need geometry use
    /// [`World::load`] or assign [`World::collision`] explicitly.
    pub fn from_report(name: String, entry: usize, report: &level::ObjectReport) -> Self {
        let placed = PlacedDb::from_records(
            report.objects.iter().map(PlacedObject::from_record).collect(),
        );
        let campaths = level::campath_placements(&report.objects);
        Self {
            level: LevelData { name, entry, rooms: 1, unit_id: report.unit_id, ..LevelData::default() },
            placed,
            collision: CollisionMesh::default(),
            ways: Arc::default(),
            floors: Arc::default(),
            monster_walls: None,
            camera_walls: None,
            marks: Vec::new(),
            bars: None,
            gratings: None,
            shades: None,
            slopes: None,
            soft: None,
            climbable: CollisionMesh::default(),
            room: RoomTriangles::default(),
            morph: RoomMorph::default(),
            doorways: Vec::new(),
            campaths,
            paths: BTreeMap::new(),
        }
    }

    /// Load a whole archive level family: every unit named `prefix` + digits.
    ///
    /// The family selection and numeric-suffix order are [`level::read_group_world`]'s,
    /// the same discovery the `--level-* --group` modes use. Every room's placed
    /// records enter one [`PlacedDb`], and every room's triangles are merged into
    /// one collision mesh with face indices rebased by the running vertex base.
    /// `level.entry` is the first member's archive entry, the room that also
    /// binds the player (the first `raziel` placed record in family order).
    pub fn load_group(dat: &Path, prefix: &str) -> Result<Self, WorldError> {
        let rooms = level::read_group_world(dat, prefix)?;
        let first = rooms.first().map(|room| room.name.clone());
        let entry = first
            .and_then(|name| level::resolve_unit_entry(dat, &name))
            .unwrap_or(0);
        Ok(Self::from_group_reports(
            format!("group-{prefix}"),
            entry,
            rooms,
        ))
    }

    /// Merge already parsed family rooms into one world.
    fn from_group_reports(
        name: String,
        entry: usize,
        rooms: Vec<GroupWorldRoom>,
    ) -> Self {
        let room_count = rooms.len();
        let mut records = Vec::new();
        let mut campaths = Vec::new();
        let mut vertices: Vec<[i32; 3]> = Vec::new();
        let mut faces: Vec<[u32; 3]> = Vec::new();
        for room in rooms {
            campaths.extend(level::campath_placements(&room.objects.objects));
            records.extend(
                room.objects
                    .objects
                    .iter()
                    .map(PlacedObject::from_record),
            );
            let base = u32::try_from(vertices.len()).unwrap_or(u32::MAX);
            let solid = room.triangles.solid_faces();
            vertices.extend(room.triangles.vertices);
            faces.extend(solid.iter().map(|face| {
                [
                    face[0].saturating_add(base),
                    face[1].saturating_add(base),
                    face[2].saturating_add(base),
                ]
            }));
        }
        Self {
            level: LevelData {
                name,
                entry,
                rooms: room_count,
                // A group has no changes: its rooms come straight from the archive.
                source: UnitSource { entry, ..UnitSource::default() },
                ..LevelData::default()
            },
            placed: PlacedDb::from_records(records),
            collision: CollisionMesh::from_room_triangles(&vertices, &faces),
            ways: Arc::default(),
            floors: Arc::default(),
            monster_walls: None,
            camera_walls: None,
            marks: Vec::new(),
            bars: None,
            gratings: None,
            shades: None,
            slopes: None,
            soft: None,
            climbable: CollisionMesh::default(),
            room: RoomTriangles::default(),
            morph: RoomMorph::default(),
            doorways: Vec::new(),
            campaths,
            paths: BTreeMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LevelData, World};
    use crate::engine::frame::FrameState;
    use crate::level::{GroupWorldRoom, ObjectRecord, ObjectReport, RoomTriangles};

    fn record(
        name: &str,
        position: [i16; 3],
        object_type: u16,
        archetype: u16,
        instance_id: u16,
    ) -> ObjectRecord {
        ObjectRecord {
            name: name.to_string(),
            position,
            object_type,
            archetype,
            instance_id,
            flags: 0,
            rotation: [0; 3],
            spectral_offset: [0; 3],
            params: Vec::new(),
            spline_offset: 0,
            light_groups: [0; 2],
        }
    }

    #[test]
    fn world_builds_the_placed_db_and_keeps_duplicate_names() {
        let report = ObjectReport {
            room_offset: 16,
            count: 3,
            array_offset: 100,
            unit_id: None,
            objects: vec![
                record("marker", [0, 0, 0], 4, 7, 1),
                record("marker", [10, 0, 0], 4, 7, 2),
                record("raziel", [1, 2, 3], 4, 8, 3),
            ],
        };
        let world = World::from_report("under1".to_string(), 115, &report);
        assert_eq!(
            world.level,
            LevelData { name: "under1".to_string(), entry: 115, rooms: 1, ..LevelData::default() }
        );
        assert_eq!(world.placed.len(), 3);

        let markers = world.placed.by_name("marker");
        assert_eq!(markers.len(), 2);
        assert_ne!(markers[0], markers[1]);
        assert_eq!(
            world.placed.record(markers[1]).expect("second marker").position,
            [10, 0, 0]
        );
        assert_eq!(world.placed.by_id(2), &[1]);

        let raziel = world.placed.record(2).expect("raziel");
        assert_eq!((raziel.archetype, raziel.instance_id), (8, 3));
    }

    fn room(name: &str, objects: Vec<ObjectRecord>, triangles: RoomTriangles) -> GroupWorldRoom {
        GroupWorldRoom {
            name: name.to_string(),
            objects: ObjectReport {
                room_offset: 0,
                count: objects.len() as u32,
                array_offset: 0,
                unit_id: None,
                objects,
            },
            triangles,
        }
    }

    #[test]
    fn group_world_merges_rooms_rebases_faces_and_binds_the_first_player() {
        let first = room(
            "under1",
            vec![record("raziel", [1, 0, 0], 4, 7, 1)],
            RoomTriangles {
                vertices: vec![[0, 0, 0], [4, 0, 0], [0, 4, 0]],
                faces: vec![[0, 1, 2]],
                ..RoomTriangles::default()
            },
        );
        let second = room(
            "under2",
            vec![record("capsule0", [50, 0, 0], 4, 7, 2)],
            RoomTriangles {
                vertices: vec![[10, 0, 0], [14, 0, 0], [10, 4, 0]],
                faces: vec![[0, 1, 2]],
                ..RoomTriangles::default()
            },
        );

        let world = World::from_group_reports("group-under".to_string(), 0, vec![first, second]);
        assert_eq!(
            world.level,
            LevelData {
                name: "group-under".to_string(),
                entry: 0,
                rooms: 2,
                ..LevelData::default()
            }
        );
        assert_eq!(world.placed.len(), 2, "both rooms contribute records");
        assert_eq!(world.placed.by_name("capsule0").len(), 1);
        assert_eq!(
            world.collision.surface_count(),
            2,
            "both rooms contribute a floor"
        );
        assert_eq!(
            world.collision.ground_height(12, 1, 100),
            Some(0),
            "the second room's face indices must be rebased, or this point has no floor"
        );

        let frame = FrameState::new(world);
        assert_eq!(
            frame.player_position(),
            Some([1, 0, 0]),
            "the player binds the first raziel record in family order"
        );
    }
}
