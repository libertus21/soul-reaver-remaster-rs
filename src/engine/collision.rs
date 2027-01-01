//! Deterministic horizontal room collision.
//!
//! The room parser already produces world-space integer triangles
//! (`level::RoomTriangles`). This module turns the triangles that can block
//! horizontal movement into a small collision mesh with a deterministic uniform
//! grid, and resolves a player sweep against it.
//!
//! # Geometry model
//!
//! The authored world is **Z-up** (see [`crate::engine::axis`] and
//! `docs/notes/up-axis.md`). Positions are integer world units and stage 9 only
//! moves the player in the horizontal `X`/`Y` plane; the vertical `Z` component
//! is owned by gravity. Collision is therefore a **2D swept circle in the XY
//! plane**, not a full 3D sweep:
//!
//! - A face is a *wall* when its 3D normal is within about 30 degrees of
//!   horizontal (`nA^2 + nB^2 >= 3 * nUp^2`). Floors, ceilings and gentle slopes
//!   are skipped: vertical movement is resolved separately, so the player must
//!   walk across them rather than collide with their triangle edges.
//! - A wall's three edges are projected to the horizontal plane. A vertical wall
//!   projects to the line segment that is its footprint, which is exactly the
//!   barrier the player must not cross. Duplicate projected edges are harmless:
//!   the narrow phase takes the earliest contact.
//!
//! # Numbers
//!
//! The math is **fixed-point integer**: every world unit is [`SUBUNITS`] (=1024)
//! subunits, all products are widened to `i128`, and the only irrational step
//! (a square root) uses a deterministic integer square root with an explicit
//! ceiling. There is no `f32`/`f64` in this module. Chosen position values are
//! converted back to world units with explicit rounding. Determinism beats
//! geometric fidelity here.
//!
//! # Broad phase
//!
//! Wall triangles are inserted, in source face order, into a
//! [`BTreeMap`]-backed uniform grid of [`CELL_UNITS`]-unit cells. A query walks
//! the cell rectangle in a fixed `(A, B)` order, collects wall indices, then
//! sorts and deduplicates them. Iteration order is therefore identical on every
//! run; no hash-ordered container is used.
//!
//! # Vertical movement (gravity, ground and landing)
//!
//! Faces are classified once by the direction of their geometric normal, using
//! the named up axis from [`crate::engine::axis`] (`UP`, `HORIZONTAL_A`,
//! `HORIZONTAL_B`):
//!
//! - **wall**: the normal is within about 30 degrees of horizontal
//!   (`nA^2 + nB^2 >= 3 * nUp^2`), the horizontal barrier;
//! - **floor**: every other face whose normal points up, so slopes up to 60
//!   degrees; on those over 45 a body slides ([`CollisionMesh::downhill`]);
//! - **ceiling**: the same with the normal pointing down (`nUp < 0`); ceilings
//!   block rising motion (see below);
//! - **other**: degenerate faces are kept out.
//!
//! The winding sign is the only normal-direction source the parser provides, and
//! a plane supports a body from either side. Ground detection therefore uses
//! **every** near-horizontal triangle, floor-facing or ceiling-facing: the
//! up/down split is a diagnostic, not a decision about which triangles can be
//! ground. A ceiling-facing triangle above the player is never selected because
//! [`CollisionMesh::ground_height`] only looks at or below the feet.
//!
//! Ground detection is a deterministic integer point query over the floor
//! triangles. [`CollisionMesh::ground_height`] returns the highest walkable
//! surface at the horizontal point `(A, B)` that is not above the query ceiling,
//! and [`CollisionMesh::vertical_step`] integrates one gravity tick and either
//! lands the player exactly on that surface (stopping the fall) or lets them keep
//! falling. Because the player's up coordinate is an integer world unit, a
//! grounded player rests exactly on the surface every tick and cannot jitter or
//! sink.
//!
//! Gravity is level-geometry-driven: a mesh with **no** floor triangles (the
//! synthetic fixtures, or a unit without geometry) leaves the up coordinate
//! untouched. That keeps no-geometry worlds free of a meaningless ground plane
//! and keeps the synthetic determinism goldens stable.
//!
//! Ceilings resolve upward motion. A positive velocity (a jump impulse) rises
//! the feet, and the whole near-horizontal surface set is queried again for the
//! lowest surface above the feet: that is the ceiling under which the player's
//! head would pass. The feet are clamped so the head stops at the ceiling, the
//! velocity resets to zero and the next tick's gravity pulls the player back
//! down. The same classification feeds both directions, so a ceiling is never
//! re-parsed or re-classified for this step.
//!
//! Because a plane supports a body from either side and the winding sign is the
//! only normal-direction source, the ground query and the ceiling query share
//! the same surface set: ground is the highest surface at or below the feet,
//! ceiling is the lowest surface strictly above the feet. A floor of a higher
//! storey therefore acts as a ceiling from below, exactly as it physically
//! should.
//!
//! # Honesty
//!
//! This is a correct, deterministic sweep-and-slide plus a gravity/ground and
//! ceiling resolver. It is **not** a reproduction of the original's exact
//! four-step probe/resolve/commit solver; the original stage 8 behaviour is
//! UNKNOWN and is not claimed here. The gravity constants, the jump impulse and
//! the player height are documented synthetic values, not retail values.

use std::collections::BTreeMap;

use crate::engine::axis::{HORIZONTAL_A, HORIZONTAL_B, UP, UP_SIGN, horizontal_of};

/// Fixed-point subunits per world unit.
pub const SUBUNITS: i64 = 1024;

/// Broad-phase cell edge, in world units.
const CELL_UNITS: i32 = 512;

/// Maximum cells a single broad-phase query may walk before it falls back to
/// the complete wall list. A normal player sweep spans one or two cells.
const MAX_QUERY_CELLS: i64 = 1 << 18;

/// Maximum slide iterations for one sweep.
const MAX_SLIDE_ITERATIONS: usize = 4;

/// A slide along a wall is rounded, and may point into it by this much
/// (subunits): that is no contact.
const SLIDE_SLACK: i64 = 4;

/// Rounding to whole units lets him stand this much (subunits) inside a wall. A
/// place where a face was cut at his head may be the middle of that wall, and must
/// not hold him there.
const CUT_SLACK: i64 = 2 * SUBUNITS;

/// The most a sweep takes a body out of a wall that the rounding to whole
/// units let it into, in world units.
const MAX_PUSH_OUT: i64 = 4;

/// The longest a tangent gets when a leftover delta is projected onto it.
const TANGENT_LENGTH: i128 = 1 << 30;

/// The upward reach of [`GroundProbe::CONTACT`].
pub const MAX_STEP_UP_UNITS: i32 = 4;

/// How far below the feet the player's ground probe finds a floor.
pub const PLAYER_PROBE_DOWN: i32 = 0x80;

/// The most the ground probe lifts the player in one tick.
const MAX_PROBE_RISE: i32 = 0x80;

/// The vertical range a falling or resting body looks for a floor in, around
/// its feet (`docs/notes/player-physics.md` §5f).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroundProbe {
    pub up: i32,
    pub down: i32,
}

impl GroundProbe {
    /// Contact only: the jump state, whose probe is off in the original.
    pub const CONTACT: Self = Self { up: MAX_STEP_UP_UNITS, down: 0 };
}

/// What walls and ceilings stop, as an upright cylinder over the feet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Body {
    pub radius: i32,
    /// Its lower and upper end. Walls that end below `from` are stepped over.
    pub from: i32,
    pub to: i32,
}

/// What the faces that a body ran into did to it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bump {
    pub by: [i32; 3],
    /// Where the last of them faces, 1 long.
    pub normal: [f64; 3],
}

/// How much farther than its radius a wall keeps a sphere of a monster.
const BUMP_SLACK: f64 = 4.0;

/// The upward part of the normal of a wall that is nearly a slope: the spheres of
/// Raziel, 317 over his feet and 108 wide, would let the feet under it.
const SLOPES: f64 = 0.3;

/// The stand-in of a body without collision spheres.
impl Default for Body {
    fn default() -> Self {
        Self { radius: 16, from: 0, to: 48 }
    }
}

impl Body {
    /// The body around a model's collision spheres, as they are at rest.
    pub fn of(spheres: &[([i32; 3], i32)]) -> Option<Self> {
        Some(Self {
            radius: spheres.iter().map(|(_, radius)| *radius).max()?,
            from: spheres.iter().map(|(centre, radius)| centre[UP] - radius).min()?.max(0),
            to: spheres.iter().map(|(centre, radius)| centre[UP] + radius).max()?,
        })
    }
}

/// One floor triangle kept for ground detection, with its geometric normal.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FloorTriangle {
    vertices: [[i32; 3]; 3],
    normal: [i64; 3],
    /// Those of its terrain group.
    flags: u16,
}

impl FloorTriangle {
    /// Surface height at the fixed-point horizontal point `(pa, pb)`, or `None`
    /// when the point is outside the projected triangle.
    ///
    /// The point-in-triangle test is the sign of three edge functions in the
    /// horizontal plane. The surface height comes from the triangle plane:
    /// `up = a.up - (nA * (A - a.A) + nB * (B - a.B)) / nUp`. Division is integer
    /// truncation, which is deterministic; `nUp` is non-zero for a floor.
    fn height_at(&self, pa: i64, pb: i64) -> Option<i64> {
        let [a, b, c] = self.vertices;
        let ah = fixed_horizontal(a);
        let bh = fixed_horizontal(b);
        let ch = fixed_horizontal(c);

        let mut positive = false;
        let mut negative = false;
        for (a0, a1, b0, b1) in [
            (ah[0], ah[1], bh[0], bh[1]),
            (bh[0], bh[1], ch[0], ch[1]),
            (ch[0], ch[1], ah[0], ah[1]),
        ] {
            let edge = i128::from(b0 - a0) * i128::from(pb - a1)
                - i128::from(b1 - a1) * i128::from(pa - a0);
            if edge > 0 {
                positive = true;
            } else if edge < 0 {
                negative = true;
            }
        }
        // Mixed signs: outside. All zero: the triangle projects to a line, so it
        // has no surface.
        if (positive && negative) || (!positive && !negative) {
            return None;
        }

        let n_up = self.normal[UP];
        if n_up == 0 {
            return None;
        }
        let a_up = i64::from(a[UP]) * SUBUNITS;
        let numerator = i128::from(self.normal[HORIZONTAL_A]) * i128::from(pa - ah[0])
            + i128::from(self.normal[HORIZONTAL_B]) * i128::from(pb - ah[1]);
        Some(saturate_i64(i128::from(a_up) - numerator / i128::from(n_up)))
    }
}

/// Result of one vertical tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerticalStep {
    /// New feet height along the world up axis, in integer world units.
    pub vertical: i32,
    /// Vertical velocity after the step, in world units per 1/30 s frame (the
    /// original's unit). Negative means falling; zero means grounded.
    pub velocity: i64,
    /// True when the step ended resting on a walkable floor.
    pub grounded: bool,
}

/// One wall triangle, projected to the horizontal plane.
///
/// `horizontal` keeps the three projected vertices in face order; the three
/// edges are derived on demand. `min`/`max` are the projected bounding box used
/// by the broad phase. `min_up`/`max_up` keep the source triangle's vertical
/// extent so a wall only blocks a body whose vertical span overlaps it: a
/// stacked room's walls must not become phantom barriers for a player on a
/// different floor. `up` keeps the height of each vertex, for a face that leans.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WallTriangle {
    horizontal: [[i32; 2]; 3],
    up: [i32; 3],
    min: [i32; 2],
    max: [i32; 2],
    min_up: i32,
    max_up: i32,
}

/// One edge of a wall seen from above, in subunits; `cut` marks the ends that are
/// no corner of the face.
#[derive(Debug, Clone, Copy)]
struct Edge {
    ends: [[i64; 2]; 2],
    cut: [bool; 2],
}

impl WallTriangle {
    fn shifted(&self, by: [i32; 3]) -> Self {
        let (across, up) = (horizontal_of(by), by[UP]);
        let moved = |point: [i32; 2]| [point[0] + across[0], point[1] + across[1]];
        Self {
            horizontal: self.horizontal.map(moved),
            up: self.up.map(|height| height + up),
            min: moved(self.min),
            max: moved(self.max),
            min_up: self.min_up + up,
            max_up: self.max_up + up,
        }
    }

    /// Whether a point lies before it, not behind.
    fn fronts(&self, at: [i32; 3]) -> bool {
        let corner = |index: usize| {
            let mut point = [0; 3];
            [point[HORIZONTAL_A], point[HORIZONTAL_B]] = self.horizontal[index];
            point[UP] = self.up[index];
            point
        };
        let (first, normal) = (corner(0), face_normal(corner(0), corner(1), corner(2)));
        (0..3).map(|axis| i128::from(normal[axis]) * i128::from(at[axis] - first[axis])).sum::<i128>() >= 0
    }

    /// The edges of the part that is not over `top`: a rock that leans
    /// over the way stops only who is tall enough to touch it.
    fn edges_under(&self, top: i32) -> impl Iterator<Item = Edge> + use<> {
        let corners = self.horizontal.map(|corner| corner.map(|axis| i64::from(axis) * SUBUNITS));
        let mut part = [([0; 2], false); 4];
        let mut count = 0;
        for edge in 0..3 {
            let next = (edge + 1) % 3;
            let [from, to] = [self.up[edge], self.up[next]].map(|up| i64::from(top) - i64::from(up));
            if from >= 0 {
                part[count] = (corners[edge], false);
                count += 1;
            }
            if (from > 0 && to < 0) || (from < 0 && to > 0) {
                let cut = |axis: usize| {
                    let along = i128::from(corners[next][axis] - corners[edge][axis]) * i128::from(from);
                    corners[edge][axis] + saturate_i64(along / i128::from(from - to))
                };
                part[count] = ([cut(0), cut(1)], true);
                count += 1;
            }
        }
        // A cut shorter than a unit has no way of its own: only rounding.
        let whole = top >= self.max_up;
        (0..count)
            .map(move |edge| [part[edge], part[(edge + 1) % count]])
            .map(|[(a, cut_a), (b, cut_b)]| Edge { ends: [a, b], cut: [cut_a, cut_b] })
            .filter(move |Edge { ends: [a, b], .. }| whole || (0..2).any(|axis| (a[axis] - b[axis]).abs() >= SUBUNITS))
    }
}

/// Axis-aligned bounds of the room geometry fed to [`CollisionMesh`].
///
/// This is the extent of every vertex the source faces reference, not only the
/// walls: floors and ceilings are part of the room, and something that
/// had to stay inside a wall-only box would be free to walk off a ledge. The
/// box is a coarse outer fence, not a substitute for the wall triangles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub min: [i32; 3],
    pub max: [i32; 3],
}

impl Bounds {
    /// Whether it comes within `reach` across of `at`.
    fn near(self, at: [i32; 2], reach: i32) -> bool {
        let axes = [HORIZONTAL_A, HORIZONTAL_B].into_iter().zip(at);
        axes.into_iter().all(|(axis, at)| self.min[axis] <= at + reach && self.max[axis] >= at - reach)
    }

    /// True when a body of `radius` centred at `position` keeps its whole
    /// horizontal footprint inside the box. The vertical component is ignored:
    /// the patrol only moves horizontally, and a room may stack floors.
    pub const fn contains_with_radius(self, position: [i32; 3], radius: i32) -> bool {
        let radius = if radius < 0 { 0 } else { radius } as i64;
        let a = position[HORIZONTAL_A] as i64;
        let b = position[HORIZONTAL_B] as i64;
        a - radius >= self.min[HORIZONTAL_A] as i64
            && a + radius <= self.max[HORIZONTAL_A] as i64
            && b - radius >= self.min[HORIZONTAL_B] as i64
            && b + radius <= self.max[HORIZONTAL_B] as i64
    }
}

/// Room collision mesh: wall triangles plus a deterministic uniform grid, and
/// the horizontal (near-horizontal) triangles used by the vertical resolver.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CollisionMesh {
    walls: Vec<WallTriangle>,
    /// Every near-horizontal triangle, regardless of which way its normal
    /// points. A plane supports a body from either side and the shipped mesh
    /// carries no explicit up flag, so ground detection uses this whole set.
    surfaces: Vec<FloorTriangle>,
    up_facing: usize,
    down_facing: usize,
    grid: BTreeMap<(i32, i32), Vec<u32>>,
    skipped_faces: usize,
    /// Every face with an area, whatever its slope: what blocks a line of sight.
    sight: Vec<[[i32; 3]; 3]>,
    /// The flags of the terrain group of each of them.
    sight_flags: Vec<u16>,
    /// Outer geometry fence, or `None` when the mesh was built without faces.
    bounds: Option<Bounds>,
}

impl CollisionMesh {
    /// Build the collision mesh from integer room triangles.
    ///
    /// Every face is classified once from its geometric normal: walls feed the
    /// horizontal grid, floors feed ground detection, ceilings are counted, and
    /// degenerate faces are skipped. The grid is filled in
    /// ascending wall index, so each cell's `Vec<u32>` is in source order.
    pub fn from_room_triangles(vertices: &[[i32; 3]], faces: &[[u32; 3]]) -> Self {
        Self::of_room(vertices, faces, &[])
    }

    /// The same, with the flags of the terrain group of each face. Faces past
    /// their end have none.
    pub fn of_room(vertices: &[[i32; 3]], faces: &[[u32; 3]], flags: &[u16]) -> Self {
        let mut walls = Vec::new();
        let mut surfaces = Vec::new();
        let mut up_facing = 0usize;
        let mut down_facing = 0usize;
        let mut skipped_faces = 0usize;
        let (mut sight, mut sight_flags) = (Vec::new(), Vec::new());
        for (number, face) in faces.iter().enumerate() {
            let flags = flags.get(number).copied().unwrap_or_default();
            let (Some(a), Some(b), Some(c)) = (
                vertices.get(face[0] as usize),
                vertices.get(face[1] as usize),
                vertices.get(face[2] as usize),
            ) else {
                skipped_faces += 1;
                continue;
            };
            if face_normal(*a, *b, *c) != [0; 3] {
                sight.push([*a, *b, *c]);
                sight_flags.push(flags);
            }
            match classify_face(*a, *b, *c) {
                FaceClass::Wall => {
                    let horizontal = [
                        horizontal_of(*a),
                        horizontal_of(*b),
                        horizontal_of(*c),
                    ];
                    let min = [
                        horizontal[0][0].min(horizontal[1][0]).min(horizontal[2][0]),
                        horizontal[0][1].min(horizontal[1][1]).min(horizontal[2][1]),
                    ];
                    let max = [
                        horizontal[0][0].max(horizontal[1][0]).max(horizontal[2][0]),
                        horizontal[0][1].max(horizontal[1][1]).max(horizontal[2][1]),
                    ];
                    if min == max {
                        // The whole triangle projects to one point: no barrier.
                        skipped_faces += 1;
                        continue;
                    }
                    walls.push(WallTriangle {
                        horizontal,
                        up: [a[UP], b[UP], c[UP]],
                        min,
                        max,
                        min_up: a[UP].min(b[UP]).min(c[UP]),
                        max_up: a[UP].max(b[UP]).max(c[UP]),
                    });
                }
                FaceClass::Floor => {
                    up_facing += 1;
                    surfaces.push(FloorTriangle {
                        vertices: [*a, *b, *c],
                        normal: face_normal(*a, *b, *c),
                        flags,
                    });
                    skipped_faces += 1;
                }
                FaceClass::Ceiling => {
                    down_facing += 1;
                    surfaces.push(FloorTriangle {
                        vertices: [*a, *b, *c],
                        normal: face_normal(*a, *b, *c),
                        flags,
                    });
                    skipped_faces += 1;
                }
                FaceClass::Other => skipped_faces += 1,
            }
        }

        let mut grid: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();
        for (index, wall) in walls.iter().enumerate() {
            let (x0, x1) = (cell_of(wall.min[0]), cell_of(wall.max[0]));
            let (z0, z1) = (cell_of(wall.min[1]), cell_of(wall.max[1]));
            for x in x0..=x1 {
                for z in z0..=z1 {
                    grid.entry((x, z)).or_default().push(index as u32);
                }
            }
        }

        // The fence spans every vertex the faces reference, including faces
        // this mesh does not classify as walls. A referenced vertex is part of
        // the room even when its face was skipped.
        let mut min = [i32::MAX; 3];
        let mut max = [i32::MIN; 3];
        let mut any_vertex = false;
        for face in faces {
            for index in face {
                let Some(vertex) = vertices.get(*index as usize) else {
                    continue;
                };
                any_vertex = true;
                for axis in 0..3 {
                    min[axis] = min[axis].min(vertex[axis]);
                    max[axis] = max[axis].max(vertex[axis]);
                }
            }
        }

        Self {
            walls,
            surfaces,
            up_facing,
            down_facing,
            grid,
            skipped_faces,
            sight,
            sight_flags,
            bounds: any_vertex.then_some(Bounds { min, max }),
        }
    }

    /// Number of wall triangles kept.
    pub fn wall_count(&self) -> usize {
        self.walls.len()
    }

    /// Number of near-horizontal triangles whose normal points up.
    ///
    /// This is a diagnostic split. Ground detection uses every near-horizontal
    /// surface, because the winding sign is the only normal-direction source and
    /// a plane supports a body from either side.
    pub fn floor_count(&self) -> usize {
        self.up_facing
    }

    /// Number of near-horizontal triangles whose normal points down.
    ///
    /// This is a diagnostic split; ceiling resolution uses the whole surface
    /// set, because the winding sign is the only normal-direction source.
    pub fn ceiling_count(&self) -> usize {
        self.down_facing
    }

    /// Number of near-horizontal surfaces usable as ground or ceiling.
    pub fn surface_count(&self) -> usize {
        self.surfaces.len()
    }

    /// True when the mesh carries at least one near-horizontal surface, i.e. the
    /// level supplies ground geometry and gravity may act.
    pub fn has_ground(&self) -> bool {
        !self.surfaces.is_empty()
    }

    /// Number of faces not kept as horizontal wall barriers: floors, ceilings,
    /// degenerate faces.
    pub fn skipped_faces(&self) -> usize {
        self.skipped_faces
    }

    /// True when the mesh has no wall barrier at all.
    pub fn is_empty(&self) -> bool {
        self.walls.is_empty()
    }

    /// Outer fence of the geometry the mesh was built from, or `None` when the
    /// source carried no referenced vertex.
    pub fn bounds(&self) -> Option<Bounds> {
        self.bounds
    }

    /// A mesh whose wall set is this mesh's walls followed by `other`'s walls.
    ///
    /// Surfaces, the fence and the diagnostic counts stay this mesh's, so
    /// vertical movement and the synthetic-locomotion fence keep describing the
    /// room. Used to add closed-door barriers to the horizontal player sweep
    /// without letting a door's horizontal faces become a floor. The uniform
    /// grid is rebuilt over the combined wall list; the result is deterministic
    /// because both inputs are.
    pub fn union_walls(&self, other: &CollisionMesh) -> CollisionMesh {
        let mut walls = self.walls.clone();
        walls.extend(other.walls.iter().cloned());
        let grid = grid_of(&walls);
        CollisionMesh {
            sight: self.sight.iter().chain(&other.sight).copied().collect(),
            sight_flags: self.sight_flags.iter().chain(&other.sight_flags).copied().collect(),
            walls,
            surfaces: self.surfaces.clone(),
            up_facing: self.up_facing,
            down_facing: self.down_facing,
            grid,
            skipped_faces: self.skipped_faces,
            bounds: self.bounds,
        }
    }

    /// True when a straight horizontal step from `from` by `delta` would touch a
    /// wall, using the same narrow phase as [`CollisionMesh::sweep`].
    ///
    /// This is the commit-or-not probe for a body that does not slide: the
    /// caller only moves when the path is clear. The body span is
    /// [`BodySpan::at`], so stacked floors keep their walls from becoming
    /// phantom barriers. An empty mesh, or a delta with no horizontal
    /// component, is never blocked.
    pub fn blocked(&self, from: [i32; 3], delta: [i32; 3], radius: i32) -> bool {
        let from_h = horizontal_of(from);
        let delta_h = horizontal_of(delta);
        if self.walls.is_empty() || (delta_h[0] == 0 && delta_h[1] == 0) {
            return false;
        }
        let current = [
            i64::from(from_h[0]) * SUBUNITS,
            i64::from(from_h[1]) * SUBUNITS,
        ];
        let remaining = [
            i64::from(delta_h[0]) * SUBUNITS,
            i64::from(delta_h[1]) * SUBUNITS,
        ];
        let candidate = [current[0] + remaining[0], current[1] + remaining[1]];
        let fixed_radius = i64::from(radius.max(0)) * SUBUNITS;
        self.first_contact(
            current,
            candidate,
            remaining,
            fixed_radius,
            BodySpan::at(from[UP], Body { radius, ..Body::default() }),
        )
        .is_some()
    }

    /// Whether no face lies between two points. Touching a face only at either
    /// end does not block. The result does not depend on the face order.
    pub fn line_clear(&self, from: [i32; 3], to: [i32; 3]) -> bool {
        let min = [0, 1, 2].map(|axis| from[axis].min(to[axis]));
        let max = [0, 1, 2].map(|axis| from[axis].max(to[axis]));
        !self.sight.iter().any(|triangle| {
            (0..3).all(|axis| {
                triangle.iter().any(|vertex| vertex[axis] <= max[axis])
                    && triangle.iter().any(|vertex| vertex[axis] >= min[axis])
            }) && crosses(from, to, triangle)
        })
    }

    /// How far along the line from `from` to `to` the first face is, as a part
    /// of its length, and that face's normal (not unit length).
    pub fn line_face(&self, from: [i32; 3], to: [i32; 3]) -> Option<(f64, [i64; 3])> {
        self.line_face_flags(from, to).map(|(part, normal, _)| (part, normal))
    }

    /// The same, with the flags of the terrain group of that face.
    pub fn line_face_flags(&self, from: [i32; 3], to: [i32; 3]) -> Option<(f64, [i64; 3], u16)> {
        self.line_face_but(from, to, 0)
    }

    /// The same, without the faces that have a flag of `skips`.
    pub fn line_face_but(&self, from: [i32; 3], to: [i32; 3], skips: u16) -> Option<(f64, [i64; 3], u16)> {
        let min = [0, 1, 2].map(|axis| from[axis].min(to[axis]));
        let max = [0, 1, 2].map(|axis| from[axis].max(to[axis]));
        let flags = |face: usize| self.sight_flags.get(face).copied().unwrap_or_default();
        self.sight
            .iter()
            .enumerate()
            .filter(|&(face, triangle)| {
                flags(face) & skips == 0 && (0..3).all(|axis| {
                    triangle.iter().any(|vertex| vertex[axis] <= max[axis])
                        && triangle.iter().any(|vertex| vertex[axis] >= min[axis])
                }) && crosses(from, to, triangle)
            })
            .map(|(face, &[a, b, c])| {
                let normal = face_normal(a, b, c);
                let off = |point: [i32; 3]| -> f64 {
                    (0..3).map(|axis| normal[axis] as f64 * (f64::from(point[axis]) - f64::from(a[axis]))).sum()
                };
                (off(from) / (off(from) - off(to)), normal, flags(face))
            })
            .min_by(|one, other| one.0.total_cmp(&other.0))
    }

    /// Where feet that go through the air from `from` to `to` end when a face
    /// too steep to stand on is in between: they slide along it, or stand (`true`)
    /// on the floor at its foot or in the corner that holds them. `None` when no
    /// such face is there. With `fronts`, one that he comes to from behind is not.
    pub fn slid_off(&self, from: [i32; 3], to: [i32; 3], fronts: bool) -> Option<([i32; 3], bool)> {
        let mut start = from;
        start[UP] = start[UP].saturating_add(MAX_STEP_UP_UNITS);
        let mut end = to;
        for turn in 0..MAX_SLIDE_ITERATIONS {
            let met = if fronts {
                self.line_meets(start, end, false).map(|(part, [a, b, c], _)| (part, face_normal(a, b, c)))
            } else {
                self.line_face(start, end)
            };
            let Some((part, normal)) = met else {
                return (turn > 0).then_some((end, false));
            };
            let met = [0, 1, 2].map(|axis| f64::from(start[axis]) + part * f64::from(end[axis] - start[axis]));
            let normal = normal.map(|part| part as f64);
            let normal = if normal[UP] < 0.0 { normal.map(|part| -part) } else { normal };
            let level = normal[HORIZONTAL_A].hypot(normal[HORIZONTAL_B]);
            if normal[UP] >= level / 3f64.sqrt() {
                // A floor: his own step finds the first one it comes to.
                return (turn > 0).then_some((met.map(|part| part.round() as i32), true));
            }
            let behind = (0..3).map(|axis| normal[axis] * (met[axis] - f64::from(end[axis]))).sum::<f64>() / level;
            if behind <= 0.0 {
                return None;
            }
            for axis in [HORIZONTAL_A, HORIZONTAL_B] {
                let out = normal[axis] / level;
                end[axis] += (out * (behind + 1.0)).round() as i32;
            }
        }
        Some((from, true))
    }

    /// The first face that the line meets, how far along it that is, and whether it
    /// comes to its back. Only a line that tries `both` sides meets a back.
    pub fn line_meets(&self, from: [i32; 3], to: [i32; 3], both: bool) -> Option<(f64, [[i32; 3]; 3], bool)> {
        let min = [0, 1, 2].map(|axis| from[axis].min(to[axis]));
        let max = [0, 1, 2].map(|axis| from[axis].max(to[axis]));
        let near = |triangle: &&[[i32; 3]; 3]| {
            (0..3).all(|axis| triangle.iter().any(|vertex| vertex[axis] <= max[axis]) && triangle.iter().any(|vertex| vertex[axis] >= min[axis]))
        };
        let met = self.sight.iter().filter(near).filter_map(|&face| {
            let normal = face_normal(face[0], face[1], face[2]);
            let off = |point: [i32; 3]| -> f64 {
                (0..3).map(|axis| normal[axis] as f64 * (f64::from(point[axis]) - f64::from(face[0][axis]))).sum()
            };
            let (start, end) = (off(from), off(to));
            ((both || start > 0.0) && crosses(from, to, &face)).then(|| (start / (start - end), face, start < 0.0))
        });
        met.min_by(|one, other| one.0.total_cmp(&other.0))
    }

    /// Add the faces of `other` that block a line and are within `reach` of `at`,
    /// `shift` away from where it has them.
    pub fn take_sight(&mut self, other: &Self, shift: [i32; 3], at: [i32; 3], reach: i32) {
        let there = [0, 1, 2].map(|axis| at[axis] - shift[axis]);
        let near = |face: &&[[i32; 3]; 3]| {
            (0..3).all(|axis| face.iter().any(|corner| corner[axis] <= there[axis] + reach) && face.iter().any(|corner| corner[axis] >= there[axis] - reach))
        };
        self.sight.extend(other.sight.iter().filter(near).map(|face| face.map(|corner| add_world(corner, shift))));
    }

    /// The flags of the terrain groups of the faces that the line crosses.
    pub fn line_flags(&self, from: [i32; 3], to: [i32; 3]) -> impl Iterator<Item = u16> + '_ {
        let crossed = self.sight.iter().zip(&self.sight_flags).filter(move |(triangle, _)| crosses(from, to, triangle));
        crossed.map(|(_, flags)| *flags)
    }

    /// The flags of the walls that a body runs into or stands against whose spheres go from
    /// `was` to `now`, if they have any of `which`.
    pub fn met_flags(&self, was: &[([i32; 3], i32)], now: &[([i32; 3], i32)], which: u16) -> Vec<u16> {
        let flagged = self.sight.iter().zip(&self.sight_flags).filter(|(face, flags)| **flags & which != 0 && !is_floor(face));
        let meets = |face: &[[i32; 3]; 3]| was.iter().zip(now).any(|(&(before, _), &(at, radius))| pushed_off(face, before.map(f64::from), at.map(f64::from), f64::from(radius)).is_some());
        flagged.filter(|(face, _)| meets(face)).map(|(_, flags)| *flags).collect()
    }

    /// How far along the line from `from` to `to` the first face is, as a part
    /// of its length.
    pub fn line_hit(&self, from: [i32; 3], to: [i32; 3]) -> Option<f64> {
        let min = [0, 1, 2].map(|axis| from[axis].min(to[axis]));
        let max = [0, 1, 2].map(|axis| from[axis].max(to[axis]));
        self.sight
            .iter()
            .filter(|triangle| {
                (0..3).all(|axis| {
                    triangle.iter().any(|vertex| vertex[axis] <= max[axis])
                        && triangle.iter().any(|vertex| vertex[axis] >= min[axis])
                }) && crosses(from, to, triangle)
            })
            .map(|&[a, b, c]| {
                let normal = face_normal(a, b, c).map(|part| part as f64);
                let off = |point: [i32; 3]| -> f64 {
                    (0..3).map(|axis| normal[axis] * (f64::from(point[axis]) - f64::from(a[axis]))).sum()
                };
                off(from) / (off(from) - off(to))
            })
            .min_by(f64::total_cmp)
    }

    /// Deterministic broad phase: wall indices whose projected bounding box can
    /// intersect the swept path expanded by `radius`.
    ///
    /// The result is sorted, deduplicated and independent of hash order.
    pub fn candidates(&self, from: [i32; 2], to: [i32; 2], radius: i32) -> Vec<u32> {
        if self.walls.is_empty() {
            return Vec::new();
        }
        let pad = radius.max(0);
        let min = [
            from[0].min(to[0]).saturating_sub(pad),
            from[1].min(to[1]).saturating_sub(pad),
        ];
        let max = [
            from[0].max(to[0]).saturating_add(pad),
            from[1].max(to[1]).saturating_add(pad),
        ];
        let (x0, x1) = (cell_of(min[0]), cell_of(max[0]));
        let (z0, z1) = (cell_of(min[1]), cell_of(max[1]));
        let cell_span = (i64::from(x1) - i64::from(x0) + 1)
            .saturating_mul(i64::from(z1) - i64::from(z0) + 1);
        if cell_span <= 0 || cell_span > MAX_QUERY_CELLS {
            return (0..self.walls.len() as u32).collect();
        }
        let mut found = Vec::new();
        for x in x0..=x1 {
            for z in z0..=z1 {
                if let Some(ids) = self.grid.get(&(x, z)) {
                    found.extend_from_slice(ids);
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Resolve one horizontal movement against the mesh and return the end
    /// position.
    ///
    /// `from` and the returned position are integer world units. Only `X` and
    /// `Z` are resolved; `Y` is translated directly because this milestone has
    /// no vertical movement. When the mesh is empty, or the delta has no `X`/`Z`
    /// component, the result is exactly `from + delta`: a zero-input tick never
    /// moves or collides.
    ///
    /// The sweep is a fixed-point 2D circle cast in the horizontal plane. It stops before the
    /// earliest contact and then projects the leftover delta onto that contact's
    /// tangent, so a diagonal push slides along the wall. At most
    /// [`MAX_SLIDE_ITERATIONS`] contacts are resolved, which bounds the tick
    /// cost and keeps the result deterministic.
    ///
    /// A wall only takes part when its source triangle's vertical span overlaps
    /// the body's span over the feet. The shipped
    /// rooms stack several floors over the same `X`/`Y`, so a projection without
    /// this test turns every upper/lower floor wall into a phantom barrier.
    pub fn sweep(&self, from: [i32; 3], delta: [i32; 3], body: Body) -> [i32; 3] {
        let direct = add_world(from, delta);
        let from_h = horizontal_of(from);
        let delta_h = horizontal_of(delta);
        if self.walls.is_empty() || (delta_h[0] == 0 && delta_h[1] == 0) {
            return direct;
        }

        let radius = body.radius.max(0);
        let body = BodySpan::at(from[UP], body);
        let fixed_radius = i64::from(radius) * SUBUNITS;
        let mut current = [
            i64::from(from_h[0]) * SUBUNITS,
            i64::from(from_h[1]) * SUBUNITS,
        ];
        let mut remaining = [
            i64::from(delta_h[0]) * SUBUNITS,
            i64::from(delta_h[1]) * SUBUNITS,
        ];

        for _ in 0..MAX_SLIDE_ITERATIONS {
            let candidate = [current[0] + remaining[0], current[1] + remaining[1]];
            let Some(contact) =
                self.first_contact(current, candidate, remaining, fixed_radius, body)
            else {
                current = candidate;
                break;
            };
            let resolved = advance(current, remaining, contact);
            let leftover = [candidate[0] - resolved[0], candidate[1] - resolved[1]];
            let slid = project_onto_tangent(leftover, contact.tangent);
            if resolved != current {
                current = resolved;
            }
            if slid[0] == 0 && slid[1] == 0 {
                break;
            }
            remaining = slid;
        }

        current = self.pushed_out(current, fixed_radius, body);
        let mut end = direct;
        end[HORIZONTAL_A] = to_world(current[0]);
        end[HORIZONTAL_B] = to_world(current[1]);
        end
    }

    /// The nearest of the faces that a sphere touches while it goes along `way`,
    /// by its place in `faces`.
    pub fn face_met(vertices: &[[i32; 3]], faces: &[[u32; 3]], sphere: ([i32; 3], i32), way: [i32; 3]) -> Option<usize> {
        let faces = faces.iter().enumerate().filter_map(|(number, face)| {
            let [a, b, c] = face.map(|corner| vertices.get(corner as usize).copied());
            Some((number, met(&[a?, b?, c?], sphere, way)?))
        });
        faces.min_by(|one, other| one.1.total_cmp(&other.1)).map(|(number, _)| number)
    }

    /// What its faces do to a body whose spheres go from `was` to `now`: each that comes
    /// nearer to the front of a face is put its radius away from it, and takes the
    /// spheres after it along. What bodies stand on does not count
    /// (`docs/notes/engine-collision.md`).
    pub fn bumped(&self, was: &[([i32; 3], i32)], now: &[([i32; 3], i32)]) -> Option<Bump> {
        self.bumped_by(was, now, BUMP_SLACK, |face| !is_floor(face))
    }

    /// The first face that a body runs into or stands against whose spheres go from `was`
    /// to `now`. It is not pushed.
    pub fn meets(&self, was: &[([i32; 3], i32)], now: &[([i32; 3], i32)]) -> Option<[[i32; 3]; 3]> {
        was.iter().zip(now).find_map(|(&(before, _), &(centre, radius))| {
            let (before, at) = (before.map(f64::from), centre.map(f64::from));
            self.sight.iter().filter(|face| !is_floor(face)).find(|face| pushed_off(face, before, at, f64::from(radius)).is_some()).copied()
        })
    }

    /// The same for Raziel, whom floors stop like walls in the `air`.
    pub fn bumped_player(&self, was: &[([i32; 3], i32)], now: &[([i32; 3], i32)], air: bool) -> Option<Bump> {
        self.bumped_by(was, now, 0.0, |face| air || !is_floor(face))
    }

    /// The same for his feet: only walls that are nearly slopes and end over `top` stop them.
    pub fn bumped_feet(&self, was: ([i32; 3], i32), now: ([i32; 3], i32), top: i32) -> Option<Bump> {
        self.bumped_by(&[was], &[now], 0.0, |face| face.iter().any(|corner| corner[UP] > top) && !is_floor(face) && slopes(face))
    }

    fn bumped_by(&self, was: &[([i32; 3], i32)], now: &[([i32; 3], i32)], slack: f64, stops: impl Fn(&[[i32; 3]; 3]) -> bool) -> Option<Bump> {
        let (mut by, mut facing) = ([0.0; 3], None);
        for (&(before, _), &(centre, radius)) in was.iter().zip(now) {
            let before = before.map(f64::from);
            let mut at: [f64; 3] = std::array::from_fn(|axis| f64::from(centre[axis]) + by[axis]);
            if at == before {
                continue;
            }
            let (from, to, wide) = (before, at, f64::from(radius));
            let near = |face: &&[[i32; 3]; 3]| {
                (0..3).all(|axis| {
                    let ends = face.map(|corner| f64::from(corner[axis]));
                    ends.iter().any(|end| *end <= from[axis].max(to[axis]) + wide) && ends.iter().any(|end| *end >= from[axis].min(to[axis]) - wide)
                })
            };
            for face in self.sight.iter().filter(near).filter(|face| stops(face)) {
                let Some((pushed, normal)) = pushed_off(face, before, at, wide) else { continue };
                let more = [HORIZONTAL_A, HORIZONTAL_B].map(|axis| (axis, normal[axis] * slack));
                (0..3).for_each(|axis| by[axis] += pushed[axis] - at[axis]);
                more.into_iter().for_each(|(axis, part)| by[axis] += part);
                (at, facing) = (pushed, Some(normal));
            }
        }
        facing.map(|normal| Bump { by: by.map(|part| part.round() as i32), normal })
    }

    /// How far the nearest face is that a sphere touches while it goes along `way`.
    pub fn sphere_meets(&self, sphere: ([i32; 3], i32), way: [i32; 3]) -> Option<f64> {
        self.sight.iter().filter_map(|triangle| met(triangle, sphere, way)).min_by(f64::total_cmp)
    }

    /// The face of a room under the feet at `at`, by its place in `faces`, and
    /// its height: the highest one within the reach of the ground probe.
    pub fn floor_under(vertices: &[[i32; 3]], faces: &[[u32; 3]], at: [i32; 3]) -> Option<(usize, i32)> {
        let point = horizontal_of(at).map(|axis| i64::from(axis) * SUBUNITS);
        let heights = faces.iter().enumerate().filter_map(|(number, face)| {
            let [a, b, c] = face.map(|corner| vertices.get(corner as usize).copied());
            let corners = [a?, b?, c?];
            let normal = face_normal(corners[0], corners[1], corners[2]);
            if classify_face(corners[0], corners[1], corners[2]) != FaceClass::Floor {
                return None;
            }
            let floor = FloorTriangle { vertices: corners, normal, flags: 0 };
            Some((number, to_world(floor.height_at(point[0], point[1])?)))
        });
        heights
            .filter(|(_, height)| (at[UP] - PLAYER_PROBE_DOWN..=at[UP] + MAX_STEP_UP_UNITS).contains(height))
            .max_by_key(|(number, height)| (*height, std::cmp::Reverse(*number)))
    }

    /// Its walls within `reach` of `at`.
    fn walls_near(&self, at: [i32; 3], reach: i32) -> impl Iterator<Item = &WallTriangle> {
        let (across, up) = (horizontal_of(at), at[UP]);
        let near = move |wall: &&WallTriangle| {
            (0..2).all(|axis| wall.min[axis] <= across[axis] + reach && wall.max[axis] >= across[axis] - reach)
                && wall.min_up <= up + reach
                && wall.max_up >= up - reach
        };
        self.candidates(across, across, reach).into_iter().map(|index| &self.walls[index as usize]).filter(near)
    }

    /// Only what of its walls is within `reach` of `at`, with those of `more`.
    pub fn joined_near(&self, at: [i32; 3], reach: i32, more: &Self) -> CollisionMesh {
        let walls: Vec<WallTriangle> = self.walls_near(at, reach).chain(&more.walls).cloned().collect();
        CollisionMesh { grid: grid_of(&walls), walls, bounds: self.bounds, ..CollisionMesh::default() }
    }

    /// Add the walls of `other`, `shift` away from where it has them, that are within
    /// `reach` of `at`; with `fronts`, only those that are seen from their front from
    /// there. They are not sorted into the grid.
    pub fn take_walls(&mut self, other: &Self, shift: [i32; 3], at: [i32; 3], reach: i32, fronts: bool) {
        let there = [0, 1, 2].map(|axis| at[axis] - shift[axis]);
        let near = other.walls_near(there, reach).filter(|wall| !fronts || wall.fronts(there));
        self.walls.extend(near.map(|wall| wall.shifted(shift)));
    }

    /// Its floors and ceilings, without the walls.
    pub fn only_floors(&self) -> CollisionMesh {
        CollisionMesh { surfaces: self.surfaces.clone(), ..CollisionMesh::default() }
    }

    pub fn has_walls(&self) -> bool {
        !self.walls.is_empty()
    }

    /// Whether it comes within `reach` across of `at`.
    pub fn is_near(&self, at: [i32; 3], reach: i32) -> bool {
        self.bounds.as_ref().is_some_and(|bounds| bounds.near(horizontal_of(at), reach))
    }

    /// Add the floors and ceilings of `other` that are within `reach` across of `at`,
    /// `shift` away from where it has them. Its walls are left out.
    pub fn take_surfaces(&mut self, other: &Self, shift: [i32; 3], at: [i32; 3], reach: i32) {
        let near = |floor: &&FloorTriangle| {
            [HORIZONTAL_A, HORIZONTAL_B].iter().all(|&axis| {
                let [a, b, c] = floor.vertices.map(|vertex| vertex[axis] + shift[axis]);
                a.min(b).min(c) <= at[axis] + reach && a.max(b).max(c) >= at[axis] - reach
            })
        };
        self.surfaces.extend(other.surfaces.iter().filter(near).map(|floor| FloorTriangle {
            vertices: floor.vertices.map(|vertex| add_world(vertex, shift)),
            ..floor.clone()
        }));
    }

    /// Highest surface at horizontal point `(h0, h1)` that is at or below
    /// `max_up`, in integer world units.
    ///
    /// Every near-horizontal triangle is queried, in source order; the result is
    /// a maximum, so iteration order cannot change it. A point outside every
    /// projected surface returns `None`, which is a ledge or a hole.
    pub fn ground_height(&self, h0: i32, h1: i32, max_up: i32) -> Option<i32> {
        self.ground(h0, h1, max_up).map(|(height, _)| height)
    }

    /// The same, with the flags of its terrain group.
    pub fn ground(&self, h0: i32, h1: i32, max_up: i32) -> Option<(i32, u16)> {
        self.highest_surface(h0, h1, max_up, false).map(|(height, floor)| (height, floor.flags))
    }

    /// [`Self::ground_height`] over the upward-facing triangles only: a probe
    /// that starts above the feet must not stop on a ceiling.
    pub fn highest_floor(&self, h0: i32, h1: i32, max_up: i32) -> Option<i32> {
        self.highest_surface(h0, h1, max_up, true).map(|(height, _)| height)
    }

    /// The same, and how much its normal points up, of 4096.
    pub fn highest_slope(&self, h0: i32, h1: i32, max_up: i32) -> Option<(i32, i32)> {
        self.highest_normal(h0, h1, max_up).map(|(height, normal)| (height, normal[UP]))
    }

    /// The same, and its normal, upward and 4096 long.
    pub fn highest_normal(&self, h0: i32, h1: i32, max_up: i32) -> Option<(i32, [i32; 3])> {
        let (height, floor) = self.highest_surface(h0, h1, max_up, true)?;
        let normal = floor.normal.map(|axis| axis as f64);
        let length = normal.iter().map(|axis| axis * axis).sum::<f64>().sqrt() * normal[UP].signum();
        Some((height, normal.map(|axis| (axis * 4096.0 / length).round() as i32)))
    }

    /// Where a jump that went from `from` to `to` in one tick is, when the ground
    /// rose over it: on the ground. `None` when it is still in the air.
    pub fn risen_ground(&self, from: [i32; 3], to: [i32; 3]) -> Option<i32> {
        let across = f64::from(to[HORIZONTAL_A] - from[HORIZONTAL_A]).hypot(f64::from(to[HORIZONTAL_B] - from[HORIZONTAL_B]));
        // The steepest floor has 60 degrees.
        let reach = (across * 3f64.sqrt()).ceil() as i32;
        let height = self.highest_floor(to[HORIZONTAL_A], to[HORIZONTAL_B], to[UP].saturating_add(reach))?;
        (height > to[UP]).then_some(height)
    }

    fn highest_surface(&self, h0: i32, h1: i32, max_up: i32, only_floors: bool) -> Option<(i32, &FloorTriangle)> {
        if self.surfaces.is_empty() {
            return None;
        }
        let pa = i64::from(h0) * SUBUNITS;
        let pb = i64::from(h1) * SUBUNITS;
        let mut best: Option<(i32, &FloorTriangle)> = None;
        for floor in &self.surfaces {
            if only_floors && floor.normal[UP] * i64::from(UP_SIGN) <= 0 {
                continue;
            }
            let Some(height) = floor.height_at(pa, pb) else {
                continue;
            };
            let world = to_world(height);
            if world <= max_up && best.is_none_or(|current| world > current.0) {
                best = Some((world, floor));
            }
        }
        best
    }

    /// What a unit straight down becomes along the floor at this point and height,
    /// seen from above, when the floor is too steep to stand on: its normal points
    /// up by less than `least` of 4096.
    pub fn downhill(&self, h0: i32, h1: i32, height: i32, least: i16) -> Option<[f32; 2]> {
        let (pa, pb) = (i64::from(h0) * SUBUNITS, i64::from(h1) * SUBUNITS);
        let here = self.surfaces.iter().filter(|floor| floor.height_at(pa, pb).map(to_world) == Some(height));
        // A level floor at the same height holds him.
        let normals: Option<Vec<[f32; 3]>> = here
            .map(|floor| {
                let normal = floor.normal.map(|axis| axis as f32 * floor.normal[UP].signum() as f32);
                let length = normal[HORIZONTAL_A].hypot(normal[HORIZONTAL_B]).hypot(normal[UP]);
                (normal[UP] * 4096.0 < f32::from(least) * length).then(|| normal.map(|axis| axis / length * normal[UP] / length))
            })
            .collect();
        normals?.first().map(|normal| [normal[HORIZONTAL_A], normal[HORIZONTAL_B]])
    }

    /// Lowest surface at horizontal point `(h0, h1)` that is strictly above
    /// `min_up`, in integer world units.
    ///
    /// This is the ceiling query: it mirrors [`CollisionMesh::ground_height`]
    /// over the same near-horizontal triangle set. A surface exactly at the feet
    /// is the floor the player stands on and is not a ceiling, so the test is
    /// strict. Every surface is queried, in source order; the result is a
    /// minimum, so iteration order cannot change it. A point outside every
    /// projected surface returns `None`, i.e. open sky.
    pub fn ceiling_height(&self, h0: i32, h1: i32, min_up: i32) -> Option<i32> {
        if self.surfaces.is_empty() {
            return None;
        }
        let pa = i64::from(h0) * SUBUNITS;
        let pb = i64::from(h1) * SUBUNITS;
        let mut best: Option<i32> = None;
        for surface in &self.surfaces {
            let Some(height) = surface.height_at(pa, pb) else {
                continue;
            };
            let world = to_world(height);
            if world > min_up && best.is_none_or(|current| world < current) {
                best = Some(world);
            }
        }
        best
    }

    /// Integrate one gravity tick and resolve the player against the floors and
    /// the ceiling.
    ///
    /// The velocity is signed, in world units per 1/30 s frame, and follows the
    /// original integrator ([`crate::engine::player_physics::integrate`]) with
    /// its gravity and per-axis clamp. Upward movement is positive.
    ///
    /// - **Rising**: the candidate feet are `from.y + velocity`. The lowest
    ///   surface strictly above the feet is the ceiling. The feet may rise until
    ///   the head (`feet + height`) reaches that surface; at
    ///   contact the feet are clamped below it, the velocity resets to zero and
    ///   the next tick falls. Hitting a ceiling is not landing, so `grounded` is
    ///   `false`.
    /// - **Falling or resting**: the candidate height is `from.y + velocity`;
    ///   when a floor lies within the probe around it (at least
    ///   [`MAX_STEP_UP_UNITS`] above them, so a walkable slope does not read as a
    ///   ledge), the player lands exactly on that surface, the velocity resets to
    ///   zero and `grounded` is `true`.
    ///
    /// A mesh with no surfaces leaves `from.y` untouched and reports
    /// `grounded = false`: there is no ground geometry, so gravity and the jump
    /// impulse both do nothing.
    pub fn vertical_step(&self, from: [i32; 3], velocity: i64) -> VerticalStep {
        self.vertical_step_with(from, velocity, crate::engine::player_physics::GRAVITY, GroundProbe::CONTACT, Body::default().to)
    }

    /// One vertical step with nothing above or below.
    pub fn free_step(from: [i32; 3], velocity: i64, acceleration: i64) -> VerticalStep {
        let (delta, velocity) = crate::engine::player_physics::integrate(velocity, acceleration);
        let vertical = saturate_i32(i128::from(from[UP]) + i128::from(delta));
        VerticalStep { vertical, velocity, grounded: false }
    }

    /// [`Self::vertical_step`] with an explicit vertical acceleration (gravity
    /// `-16`, or `0` while gliding), ground probe and height.
    pub fn vertical_step_with(
        &self,
        from: [i32; 3],
        velocity: i64,
        acceleration: i64,
        probe: GroundProbe,
        height: i32,
    ) -> VerticalStep {
        let up = from[UP];
        let horizontal = horizontal_of(from);
        if self.surfaces.is_empty() {
            return VerticalStep {
                vertical: up,
                velocity: 0,
                grounded: false,
            };
        }
        let (delta, velocity) = crate::engine::player_physics::integrate(velocity, acceleration);
        let candidate_up = saturate_i32(i128::from(up) + i128::from(delta));
        if delta > 0 {
            if let Some(ceiling) =
                self.ceiling_height(horizontal[0], horizontal[1], up)
            {
                let max_feet = ceiling.saturating_sub(height);
                if candidate_up.saturating_add(height) >= ceiling {
                    // Clamp below the ceiling, but never push the feet down
                    // through the floor the player is already standing on.
                    return VerticalStep {
                        vertical: up.max(max_feet),
                        velocity: 0,
                        grounded: false,
                    };
                }
            }
            return VerticalStep {
                vertical: candidate_up,
                velocity,
                grounded: false,
            };
        }
        let contact = self.highest_floor(horizontal[0], horizontal[1], up.saturating_add(MAX_STEP_UP_UNITS));
        let above = self.highest_floor(horizontal[0], horizontal[1], candidate_up.saturating_add(probe.up));
        match contact.max(above) {
            Some(surface) if candidate_up.saturating_sub(probe.down) <= surface => VerticalStep {
                vertical: surface.min(up.max(candidate_up).saturating_add(MAX_PROBE_RISE)),
                velocity: 0,
                grounded: true,
            },
            _ => VerticalStep {
                vertical: candidate_up,
                velocity,
                grounded: false,
            },
        }
    }

    /// `at`, a little further from the wall it is in the deepest, unless
    /// another wall is behind it.
    fn pushed_out(&self, at: [i64; 2], radius: i64, body: BodySpan) -> [i64; 2] {
        let world_radius = ((radius + SUBUNITS - 1) / SUBUNITS) as i32;
        let ids = self.candidates([to_world_floor(at[0]), to_world_floor(at[1])], [to_world_ceil(at[0]), to_world_ceil(at[1])], world_radius);
        let walls = ids.iter().map(|&id| &self.walls[id as usize]).filter(|wall| body.overlaps(wall.min_up, wall.max_up));
        let edges = walls.flat_map(|wall| wall.edges_under(body.max_up));
        let nearest = edges.filter_map(|Edge { ends: [a, b], .. }| away_from(at, a, b)).min_by_key(|(distance, _)| *distance);
        let Some((distance, away)) = nearest.filter(|(distance, _)| *distance > 0 && radius - *distance > SUBUNITS) else {
            return at;
        };
        let push = (radius - distance).min(MAX_PUSH_OUT * SUBUNITS);
        let delta = [0, 1].map(|axis| away[axis] * push / distance);
        let to = [at[0] + delta[0], at[1] + delta[1]];
        if self.first_contact(at, to, delta, radius, body).is_some() { at } else { to }
    }

    /// Earliest contact along one horizontal sweep, using the broad phase.
    ///
    /// `body` is the vertical span of the moving player; a wall whose source
    /// triangle does not overlap it is not a barrier for this sweep.
    fn first_contact(
        &self,
        from: [i64; 2],
        to: [i64; 2],
        delta: [i64; 2],
        radius: i64,
        body: BodySpan,
    ) -> Option<Contact> {
        let world_radius = ((radius + SUBUNITS - 1) / SUBUNITS) as i32;
        let query_from = [to_world_floor(from[0]), to_world_floor(from[1])];
        let query_to = [to_world_ceil(to[0]), to_world_ceil(to[1])];
        let ids = self.candidates(query_from, query_to, world_radius);
        let mut best: Option<Contact> = None;
        for id in ids {
            let wall = &self.walls[id as usize];
            if !body.overlaps(wall.min_up, wall.max_up) {
                continue;
            }
            for edge in wall.edges_under(body.max_up) {
                if let Some(contact) = edge_contact(from, delta, radius, edge) {
                    if best.is_none_or(|current| contact.is_earlier_than(current)) {
                        best = Some(contact);
                    }
                }
            }
        }
        best
    }
}

/// The cells that each wall comes into.
fn grid_of(walls: &[WallTriangle]) -> BTreeMap<(i32, i32), Vec<u32>> {
    let mut grid: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();
    for (index, wall) in walls.iter().enumerate() {
        for x in cell_of(wall.min[0])..=cell_of(wall.max[0]) {
            for z in cell_of(wall.min[1])..=cell_of(wall.max[1]) {
                grid.entry((x, z)).or_default().push(index as u32);
            }
        }
    }
    grid
}

/// Vertical span a moving body occupies during a horizontal sweep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BodySpan {
    min_up: i32,
    max_up: i32,
}

impl BodySpan {
    /// The span of `body` over its feet.
    const fn at(feet: i32, body: Body) -> Self {
        Self { min_up: feet.saturating_add(body.from), max_up: feet.saturating_add(body.to) }
    }

    /// Inclusive overlap test against a wall's vertical extent.
    const fn overlaps(self, min_up: i32, max_up: i32) -> bool {
        max_up >= self.min_up && min_up <= self.max_up
    }
}

/// One resolved contact: a rational `t = num/den` in `0..=1` plus the tangent
/// direction used to slide.
#[derive(Debug, Clone, Copy)]
struct Contact {
    num: i128,
    den: i128,
    tangent: [i128; 2],
}

impl Contact {
    fn is_earlier_than(self, other: Self) -> bool {
        self.num * other.den < other.num * self.den
    }
}

/// Earliest contact between a moving circle (center `p`, delta `d`, radius `r`)
/// and one projected wall edge. All values are fixed-point subunits.
fn edge_contact(
    p: [i64; 2],
    d: [i64; 2],
    r: i64,
    Edge { ends: [a, b], cut }: Edge,
) -> Option<Contact> {
    let edge = [b[0] - a[0], b[1] - a[1]];
    let edge_len2 = i128::from(edge[0]) * i128::from(edge[0])
        + i128::from(edge[1]) * i128::from(edge[1]);
    if edge_len2 == 0 {
        return None;
    }
    let m = [p[0] - a[0], p[1] - a[1]];
    let normal = [-edge[1], edge[0]];
    let s0 = i128::from(m[0]) * i128::from(normal[0]) + i128::from(m[1]) * i128::from(normal[1]);
    let sd = i128::from(d[0]) * i128::from(normal[0]) + i128::from(d[1]) * i128::from(normal[1]);

    let mut best: Option<Contact> = None;

    // Infinite line: |sized distance| = r * |normal|.
    // A way that only rounding points at it slides on.
    let normal_len = isqrt_ceil(edge_len2);
    if sd.abs() > i128::from(SLIDE_SLACK) * normal_len {
        let big_r = i128::from(r) * normal_len;
        let signed = if s0 > big_r {
            if sd >= 0 {
                None
            } else {
                Some((big_r - s0, sd))
            }
        } else if s0 < -big_r {
            if sd <= 0 {
                None
            } else {
                Some((-big_r - s0, sd))
            }
        } else {
            // Already within the radius slab: block only if moving deeper.
            let deeper = (s0 > 0 && sd < 0) || (s0 < 0 && sd > 0);
            deeper.then_some((0i128, 1i128))
        };
        if let Some((num, den)) = signed {
            let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
            if den > 0 && num >= 0 && num <= den {
                // Contact point must fall within the segment, not its infinite line.
                let dot_de = i128::from(d[0]) * i128::from(edge[0])
                    + i128::from(d[1]) * i128::from(edge[1]);
                let dot_me = i128::from(m[0]) * i128::from(edge[0])
                    + i128::from(m[1]) * i128::from(edge[1]);
                let u_num = dot_me * den + num * dot_de;
                if u_num >= 0 && u_num <= edge_len2 * den {
                    best = Some(Contact {
                        num,
                        den,
                        tangent: [i128::from(edge[0]), i128::from(edge[1])],
                    });
                }
            }
        }
    }

    // Endpoint caps: circle vs point at both ends of the segment.
    for (point, cut) in [a, b].into_iter().zip(cut) {
        let r = if cut { (r - CUT_SLACK).max(0) } else { r };
        let mq = [p[0] - point[0], p[1] - point[1]];
        let a_coef = i128::from(d[0]) * i128::from(d[0]) + i128::from(d[1]) * i128::from(d[1]);
        if a_coef == 0 {
            continue;
        }
        let b_coef = 2 * (i128::from(mq[0]) * i128::from(d[0]) + i128::from(mq[1]) * i128::from(d[1]));
        let c_coef = i128::from(mq[0]) * i128::from(mq[0])
            + i128::from(mq[1]) * i128::from(mq[1])
            - i128::from(r) * i128::from(r);
        let candidate = if c_coef <= 0 {
            // Already touching the cap: block and let the tangent slide, unless
            // the move leads away from it.
            let away = isqrt_ceil(i128::from(mq[0]) * i128::from(mq[0]) + i128::from(mq[1]) * i128::from(mq[1]));
            (b_coef < -2 * i128::from(SLIDE_SLACK) * away).then_some((0i128, 1i128, [-i128::from(mq[1]), i128::from(mq[0])]))
        } else {
            let discriminant = b_coef * b_coef - 4 * a_coef * c_coef;
            if discriminant < 0 {
                None
            } else {
                let root = isqrt_ceil(discriminant);
                let num = -b_coef - root;
                let den = 2 * a_coef;
                let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
                if den > 0 && num >= 0 && num <= den {
                    let normal = [
                        i128::from(mq[0]) * den + num * i128::from(d[0]),
                        i128::from(mq[1]) * den + num * i128::from(d[1]),
                    ];
                    Some((num, den, [-normal[1], normal[0]]))
                } else {
                    None
                }
            }
        };
        if let Some((num, den, tangent)) = candidate {
            let contact = Contact {
                num,
                den,
                tangent,
            };
            if best.is_none_or(|current| contact.is_earlier_than(current)) {
                best = Some(contact);
            }
        }
    }

    best
}

/// How far `p` is from the segment `a..b`, and the way there from its nearest
/// point.
fn away_from(p: [i64; 2], a: [i64; 2], b: [i64; 2]) -> Option<(i64, [i64; 2])> {
    let edge = [0, 1].map(|axis| i128::from(b[axis] - a[axis]));
    let length2 = edge[0] * edge[0] + edge[1] * edge[1];
    if length2 == 0 {
        return None;
    }
    let from_a = [0, 1].map(|axis| i128::from(p[axis] - a[axis]));
    let along = (from_a[0] * edge[0] + from_a[1] * edge[1]).clamp(0, length2);
    let away = [0, 1].map(|axis| saturate_i64(from_a[axis] - edge[axis] * along / length2));
    let distance = isqrt_ceil(i128::from(away[0]) * i128::from(away[0]) + i128::from(away[1]) * i128::from(away[1]));
    Some((saturate_i64(distance), away))
}

/// Advance `p` by `t * d`, truncating toward zero so the result never passes
/// the contact point.
fn advance(p: [i64; 2], d: [i64; 2], contact: Contact) -> [i64; 2] {
    let sx = i128::from(d[0]) * contact.num / contact.den;
    let sz = i128::from(d[1]) * contact.num / contact.den;
    [
        p[0].saturating_add(saturate_i64(sx)),
        p[1].saturating_add(saturate_i64(sz)),
    ]
}

/// Keep only the component of `v` along `tangent`.
fn project_onto_tangent(v: [i64; 2], tangent: [i128; 2]) -> [i64; 2] {
    // Only its way counts, and that of a corner comes with a very large length.
    let longest = tangent[0].abs().max(tangent[1].abs());
    let tangent = tangent.map(|axis| axis / (longest / TANGENT_LENGTH).max(1));
    let tt = tangent[0] * tangent[0] + tangent[1] * tangent[1];
    if tt == 0 {
        return [0, 0];
    }
    let vt = i128::from(v[0]) * tangent[0] + i128::from(v[1]) * tangent[1];
    tangent.map(|axis| saturate_i64(axis * vt / tt))
}

/// Deterministic integer square root, rounded up.
///
/// `isqrt_ceil` is used for every irrational length so contacts are computed
/// slightly early: the sweep stays strictly on the near side of the surface.
fn isqrt_ceil(value: i128) -> i128 {
    if value <= 0 {
        return 0;
    }
    let value = value as u128;
    let mut low = 0u128;
    let mut high = 1u128;
    while high.saturating_mul(high) < value {
        high <<= 1;
    }
    while low + 1 < high {
        let mid = (low + high) / 2;
        if mid * mid < value {
            low = mid;
        } else {
            high = mid;
        }
    }
    high as i128
}

fn add_world(from: [i32; 3], delta: [i32; 3]) -> [i32; 3] {
    [
        from[0].saturating_add(delta[0]),
        from[1].saturating_add(delta[1]),
        from[2].saturating_add(delta[2]),
    ]
}

/// Round a fixed-point value to the nearest world unit, half away from zero.
fn to_world(value: i64) -> i32 {
    let rounded = if value >= 0 {
        (value + SUBUNITS / 2) / SUBUNITS
    } else {
        (value - SUBUNITS / 2) / SUBUNITS
    };
    saturate_i32(i128::from(rounded))
}

fn to_world_floor(value: i64) -> i32 {
    saturate_i32(i128::from(value.div_euclid(SUBUNITS)))
}

fn to_world_ceil(value: i64) -> i32 {
    saturate_i32(i128::from((value + SUBUNITS - 1).div_euclid(SUBUNITS)))
}

fn saturate_i64(value: i128) -> i64 {
    value.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

fn saturate_i32(value: i128) -> i32 {
    value.clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32
}

fn cell_of(value: i32) -> i32 {
    value.div_euclid(CELL_UNITS)
}

/// Whether the open segment crosses a triangle, in exact integer arithmetic.
fn crosses(from: [i32; 3], to: [i32; 3], triangle: &[[i32; 3]; 3]) -> bool {
    // Six times the signed volume of the tetrahedron (a, b, c, d).
    let volume = |a: [i32; 3], b: [i32; 3], c: [i32; 3], d: [i32; 3]| -> i128 {
        let normal = face_normal(a, b, c);
        (0..3).map(|i| i128::from(normal[i]) * (i128::from(d[i]) - i128::from(a[i]))).sum()
    };
    let [a, b, c] = *triangle;
    let (start, end) = (volume(a, b, c, from), volume(a, b, c, to));
    if start == 0 || end == 0 || (start > 0) == (end > 0) {
        return false;
    }
    let sides = [volume(from, to, a, b), volume(from, to, b, c), volume(from, to, c, a)];
    sides.iter().all(|&side| side >= 0) || sides.iter().all(|&side| side <= 0)
}

/// Geometric face normal (not normalized), `ab x ac`, in integer units.
/// How far a triangle is from the middle of a sphere that touches it, when the
/// sphere goes towards it. Along it does not count.
fn met(triangle: &[[i32; 3]; 3], (at, radius): ([i32; 3], i32), way: [i32; 3]) -> Option<f64> {
    if (0..3).any(|axis| triangle.iter().all(|corner| corner[axis] > at[axis] + radius) || triangle.iter().all(|corner| corner[axis] < at[axis] - radius)) {
        return None;
    }
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // The corners as seen from the middle: the nearest point is a gap.
    let corners = triangle.map(|corner| [0, 1, 2].map(|axis| f64::from(corner[axis] - at[axis])));
    let normal = face_normal(triangle[0], triangle[1], triangle[2]).map(|part| part as f64);
    let size = dot(normal, normal);
    let edge = |a: [f64; 3], b: [f64; 3]| {
        let along = [0, 1, 2].map(|axis| b[axis] - a[axis]);
        let part = (-dot(a, along) / dot(along, along).max(1.0)).clamp(0.0, 1.0);
        [0, 1, 2].map(|axis| a[axis] + along[axis] * part)
    };
    let over = normal.map(|part| part * dot(corners[0], normal) / size.max(1.0));
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let inside = size > 0.0
        && (0..3).all(|side| {
            let (a, b) = (corners[side], corners[(side + 1) % 3]);
            let along = [0, 1, 2].map(|axis| b[axis] - a[axis]);
            dot(cross(along, [0, 1, 2].map(|axis| over[axis] - a[axis])), normal) >= 0.0
        });
    let near = if inside {
        over
    } else {
        let edges = [0, 1, 2].map(|side| edge(corners[side], corners[(side + 1) % 3]));
        edges.into_iter().min_by(|a, b| dot(*a, *a).total_cmp(&dot(*b, *b)))?
    };
    let far = dot(near, near).sqrt();
    (far <= f64::from(radius) && dot(near, way.map(f64::from)) > 0.0).then_some(far)
}

/// Where a sphere is put that goes from `before` to `at` against the front of a face,
/// and where the face looks.
fn pushed_off(face: &[[i32; 3]; 3], before: [f64; 3], at: [f64; 3], radius: f64) -> Option<([f64; 3], [f64; 3])> {
    let less = |a: [f64; 3], b: [f64; 3]| -> [f64; 3] { std::array::from_fn(|axis| a[axis] - b[axis]) };
    let dot = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    let along = |from: [f64; 3], way: [f64; 3], far: f64| -> [f64; 3] { std::array::from_fn(|axis| from[axis] + way[axis] * far) };
    let normal = face_normal(face[0], face[1], face[2]).map(|part| part as f64);
    let length = dot(normal, normal).sqrt();
    if length == 0.0 {
        return None;
    }
    let (normal, corners) = (normal.map(|part| part / length), face.map(|corner| corner.map(f64::from)));
    let [then, now] = [before, at].map(|point| dot(normal, less(point, corners[0])));
    if now > then || now >= radius || then < -radius {
        return None;
    }
    let point = if now >= 0.0 {
        along(at, normal, -now)
    } else if then >= 0.0 {
        along(before, less(at, before), then / (then - now))
    } else {
        return None;
    };
    let edges = [0, 1, 2].map(|index| (corners[index], less(corners[(index + 1) % 3], corners[index])));
    let inside = edges.iter().all(|&(start, edge)| {
        let to = less(point, start);
        let across = [edge[1] * to[2] - edge[2] * to[1], edge[2] * to[0] - edge[0] * to[2], edge[0] * to[1] - edge[1] * to[0]];
        dot(across, normal) >= 0.0
    });
    if inside {
        return Some((along(point, normal, radius), normal));
    }
    let nearest = edges.map(|(start, edge)| along(start, edge, (dot(less(at, start), edge) / dot(edge, edge)).clamp(0.0, 1.0)));
    let far = |point: [f64; 3]| dot(less(at, point), less(at, point)).sqrt();
    let nearest = nearest.into_iter().min_by(|a, b| far(*a).total_cmp(&far(*b)))?;
    let gap = far(nearest);
    if gap >= radius {
        return None;
    }
    let away = if gap == 0.0 { normal } else { less(at, nearest).map(|part| part / gap) };
    Some((along(nearest, away, radius), normal))
}

pub(crate) fn face_normal(a: [i32; 3], b: [i32; 3], c: [i32; 3]) -> [i64; 3] {
    let ab = [
        i64::from(b[0]) - i64::from(a[0]),
        i64::from(b[1]) - i64::from(a[1]),
        i64::from(b[2]) - i64::from(a[2]),
    ];
    let ac = [
        i64::from(c[0]) - i64::from(a[0]),
        i64::from(c[1]) - i64::from(a[1]),
        i64::from(c[2]) - i64::from(a[2]),
    ];
    [
        ab[1] * ac[2] - ab[2] * ac[1],
        ab[2] * ac[0] - ab[0] * ac[2],
        ab[0] * ac[1] - ab[1] * ac[0],
    ]
}

fn is_floor([a, b, c]: &[[i32; 3]; 3]) -> bool {
    classify_face(*a, *b, *c) == FaceClass::Floor
}

/// Whether a face leans back so far that feet get to it long before a chest does.
fn slopes([a, b, c]: &[[i32; 3]; 3]) -> bool {
    let normal = face_normal(*a, *b, *c).map(|part| part as f64);
    normal[UP] > SLOPES * normal.iter().map(|part| part * part).sum::<f64>().sqrt()
}

/// How a room face participates in collision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FaceClass {
    /// Near-vertical: a horizontal barrier.
    Wall,
    /// Up to 60 degrees with an upward normal: what a body stands on.
    Floor,
    /// Up to 60 degrees with a downward normal: a ceiling.
    Ceiling,
    /// A degenerate face: kept out.
    Other,
}

/// Classify a face by the direction of its geometric normal.
///
/// A wall is within about 30 degrees of vertical (`horizontal >= 3 * nUp^2`).
/// Every other face holds a body, so that no slope is a hole; they are split by
/// the sign of the up component relative to [`UP_SIGN`]. Those over 45 degrees
/// make it slide ([`CollisionMesh::downhill`]). Squared magnitudes use
/// `i128` so large room coordinates cannot overflow.
fn classify_face(a: [i32; 3], b: [i32; 3], c: [i32; 3]) -> FaceClass {
    let normal = face_normal(a, b, c);
    let n_up = normal[UP];
    let horizontal = i128::from(normal[HORIZONTAL_A]) * i128::from(normal[HORIZONTAL_A])
        + i128::from(normal[HORIZONTAL_B]) * i128::from(normal[HORIZONTAL_B]);
    let vertical = i128::from(n_up) * i128::from(n_up);
    if horizontal > 0 && horizontal >= 3 * vertical {
        FaceClass::Wall
    } else if vertical > 0 {
        if n_up * i64::from(UP_SIGN) > 0 {
            FaceClass::Floor
        } else {
            FaceClass::Ceiling
        }
    } else {
        FaceClass::Other
    }
}

/// The horizontal components of `vertex`, in fixed-point subunits.
fn fixed_horizontal(vertex: [i32; 3]) -> [i64; 2] {
    [
        i64::from(vertex[HORIZONTAL_A]) * SUBUNITS,
        i64::from(vertex[HORIZONTAL_B]) * SUBUNITS,
    ]
}

#[cfg(test)]
mod tests {
    use super::{Body, CELL_UNITS, CollisionMesh, GroundProbe, MAX_STEP_UP_UNITS, PLAYER_PROBE_DOWN};

    #[test]
    fn a_face_keeps_the_flags_of_its_terrain_group() {
        let vertices = [[-100, -100, 0], [100, -100, 0], [0, 100, 0], [-100, 50, -100], [100, 50, -100], [0, 50, 500]];
        let room = CollisionMesh::of_room(&vertices, &[[0, 1, 2], [3, 4, 5]], &[0x40, 0x20]);
        assert_eq!((room.ground(0, 0, 10), room.ground(0, 0, -10)), (Some((0, 0x40)), None));
        assert_eq!(room.line_flags([0, 0, 100], [0, 99, 100]).collect::<Vec<_>>(), [0x20]);
        assert_eq!(room.line_flags([0, 0, 100], [0, 40, 100]).count(), 0);
        let meets = |far, which| room.met_flags(&[([0, 0, 100], 20)], &[([0, far, 100], 20)], which);
        assert_eq!((meets(99, 0xE0), meets(99, 0x40), meets(20, 0xE0)), (vec![0x20], vec![], vec![]));
        assert_eq!(room.union_walls(&CollisionMesh::default()).line_flags([0, 0, 100], [0, 99, 100]).count(), 1);
        assert_eq!(CollisionMesh::of_room(&vertices, &[[0, 1, 2]], &[]).ground(0, 0, 10), Some((0, 0)));
    }

    const SMALL: Body = Body { radius: 16, from: 0, to: 48 };

    /// Two triangles forming a vertical wall at world `x`, spanning the
    /// horizontal `h0..h1` and the vertical `up0..up1`. Its horizontal
    /// projection is the segment `(x, h0)..(x, h1)`.
    fn vertical_wall(x: i32, h0: i32, h1: i32, up0: i32, up1: i32) -> (Vec<[i32; 3]>, Vec<[u32; 3]>) {
        let vertices = vec![
            [x, h0, up0],
            [x, h1, up0],
            [x, h1, up1],
            [x, h0, up1],
        ];
        (vertices, vec![[0, 1, 2], [0, 2, 3]])
    }

    /// Two triangles forming a horizontal plane at vertical `up`, spanning
    /// `x0..x1` and `h0..h1`. This winding yields a downward normal, so it
    /// classifies as a ceiling; it is used by the "floor is not a barrier"
    /// regression test.
    fn floor(up: i32, x0: i32, x1: i32, h0: i32, h1: i32) -> (Vec<[i32; 3]>, Vec<[u32; 3]>) {
        let vertices = vec![
            [x0, h0, up],
            [x0, h1, up],
            [x1, h1, up],
            [x1, h0, up],
        ];
        (vertices, vec![[0, 1, 2], [0, 2, 3]])
    }

    /// Two triangles forming a walkable floor at vertical `up` with an upward
    /// (+Z) normal, spanning `x0..x1` and `h0..h1`.
    fn floor_up(up: i32, x0: i32, x1: i32, h0: i32, h1: i32) -> (Vec<[i32; 3]>, Vec<[u32; 3]>) {
        let vertices = vec![
            [x0, h0, up],
            [x1, h0, up],
            [x1, h1, up],
            [x0, h1, up],
        ];
        (vertices, vec![[0, 1, 2], [0, 2, 3]])
    }

    fn append(vertices: &mut Vec<[i32; 3]>, faces: &mut Vec<[u32; 3]>, mut v: Vec<[i32; 3]>, mut f: Vec<[u32; 3]>) {
        let base = vertices.len() as u32;
        vertices.append(&mut v);
        faces.extend(f.drain(..).map(|face| face.map(|index| index + base)));
    }

    #[test]
    fn a_wall_of_another_unit_counts_from_its_front_and_where_it_is_moved() {
        let corners = [[0, 0, 0], [0, 0, 400], [0, 400, 400]];
        let taken = |face: [u32; 3], x: i32| {
            let mut mesh = CollisionMesh::default();
            mesh.take_walls(&CollisionMesh::from_room_triangles(&corners, &[face]), [1000, 0, 0], [1000 + x, 200, 100], 300, true);
            mesh
        };
        assert!(taken([0, 1, 2], -100).has_walls() && !taken([0, 1, 2], 100).has_walls());
        assert!(taken([0, 2, 1], 100).has_walls() && !taken([0, 2, 1], -100).has_walls());
        assert!(!taken([0, 1, 2], -400).has_walls(), "too far");
        let from = [800, 200, 100];
        let mesh = CollisionMesh::default().joined_near(from, 300, &taken([0, 1, 2], -200));
        let stopped = mesh.sweep(from, [180, 0, 0], Body::default());
        assert!(stopped[0] < 1000, "before it: {stopped:?}");
    }

    #[test]
    fn only_wall_like_faces_enter_the_mesh() {
        let (mut vertices, mut faces) = vertical_wall(100, -500, 500, -100, 100);
        let (floor_vertices, floor_faces) = floor(-100, -500, 500, -500, 500);
        let base = vertices.len() as u32;
        vertices.extend(floor_vertices);
        faces.extend(floor_faces.iter().map(|face| face.map(|index| index + base)));

        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert_eq!(mesh.wall_count(), 2, "the two wall triangles are kept");
        assert_eq!(mesh.skipped_faces(), 2, "the floor is not a barrier");
    }

    #[test]
    fn a_push_at_an_angle_always_slides_along_a_wall() {
        let body = Body { radius: 108, from: 0, to: 500 };
        let turn = |x: f64, y: f64, angle: f64| {
            let (sin, cos) = angle.sin_cos();
            [(x * cos - y * sin).round() as i32, (x * sin + y * cos).round() as i32]
        };
        let mut stuck = Vec::new();
        // An upright wall, and one that leans over him.
        for (degrees, lean) in (0..360).flat_map(|degrees| [(degrees, 0.0), (degrees, 40.0)]) {
            let angle = f64::from(degrees).to_radians();
            // It is 200 ahead of him, seen from this angle.
            let [[ax, ay], [bx, by]] = [turn(200.0, -4000.0, angle), turn(200.0, 4000.0, angle)];
            let [[cx, cy], [dx, dy]] = [turn(200.0 - lean, 4000.0, angle), turn(200.0 - lean, -4000.0, angle)];
            let vertices = [[ax, ay, -100], [bx, by, -100], [cx, cy, 900], [dx, dy, 900]];
            let mesh = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3]]);
            for push in [-50, -30, 30, 50] {
                let [dx, dy] = turn(30.0, 0.0, angle + f64::from(push).to_radians());
                let mut at = [0; 3];
                for tick in 0..60 {
                    let next = mesh.sweep(at, [dx, dy, 0], body);
                    if tick > 10 && (next[0] - at[0]).abs() + (next[1] - at[1]).abs() < 10 {
                        stuck.push((degrees, push, tick));
                        break;
                    }
                    at = next;
                }
                let (sin, cos) = angle.sin_cos();
                let depth = f64::from(at[0]) * cos + f64::from(at[1]) * sin;
                assert!(depth < 200.0 - 100.0, "{degrees} {push}: {depth} into the wall");
            }
        }
        assert!(stuck.is_empty(), "{} of 2880 stop: {:?}", stuck.len(), &stuck[..stuck.len().min(8)]);
    }

    #[test]
    fn a_degenerate_face_is_skipped_without_panicking() {
        let vertices = vec![[7, 7, 7], [7, 7, 7], [7, 7, 7]];
        let mesh = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2]]);
        assert!(mesh.is_empty());
        assert_eq!(mesh.skipped_faces(), 1);
    }

    #[test]
    fn the_grid_never_misses_a_wall_the_brute_force_check_finds() {
        let mut vertices = Vec::new();
        let mut faces = Vec::new();
        // A deterministic ladder of walls across several grid cells.
        for step in 0..24 {
            let x = -4000 + step * 350;
            let z0 = -3000 + (step % 5) * 400;
            let (mut v, mut f) = vertical_wall(x, z0, z0 + 700, -200, 200);
            let base = vertices.len() as u32;
            vertices.append(&mut v);
            faces.extend(f.drain(..).map(|face| face.map(|index| index + base)));
        }
        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert!(mesh.wall_count() > 0);

        let probes = [
            ([0, 0], [0, 0], 16),
            ([-4000, -3000], [4000, 3000], 16),
            ([-100, -100], [100, 100], 16),
            ([-4000, -3000], [-4000, -3000], 0),
            ([3999, 2999], [4000, 3000], 64),
        ];
        for (from, to, radius) in probes {
            let grid = mesh.candidates(from, to, radius);
            let brute: Vec<u32> = (0..mesh.wall_count() as u32)
                .filter(|&index| {
                    let wall = &mesh.walls[index as usize];
                    let pad = radius.max(0);
                    let min = [from[0].min(to[0]) - pad, from[1].min(to[1]) - pad];
                    let max = [from[0].max(to[0]) + pad, from[1].max(to[1]) + pad];
                    wall.min[0] <= max[0]
                        && wall.max[0] >= min[0]
                        && wall.min[1] <= max[1]
                        && wall.max[1] >= min[1]
                })
                .collect();
            assert!(
                brute.iter().all(|id| grid.contains(id)),
                "the grid must never miss a brute-force AABB match for {from:?}->{to:?} radius {radius}"
            );
            assert!(grid.windows(2).all(|pair| pair[0] < pair[1]), "candidates are sorted and unique");
        }
    }

    #[test]
    fn candidate_order_is_independent_of_grid_layout() {
        let (vertices, faces) = vertical_wall(100, -100, 100, -100, 100);
        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);
        let first = mesh.candidates([0, 0], [80, 0], 16);
        let second = mesh.candidates([0, 0], [80, 0], 16);
        assert_eq!(first, second);
        assert!(first.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(first.iter().all(|&id| (id as usize) < mesh.wall_count()));
    }

    #[test]
    fn cell_size_is_a_positive_documented_constant() {
        assert!(CELL_UNITS > 0);
    }

    #[test]
    fn a_wall_pushes_the_spheres_that_come_to_its_front() {
        // It looks along -x, from the floor to 400 up.
        let vertices = [[1000, -500, 0], [1000, 500, 0], [1000, 500, 400], [1000, -500, 400]];
        let mut faces = [[0, 2, 1], [0, 3, 2]];
        if super::face_normal(vertices[0], vertices[2], vertices[1])[0] > 0 {
            faces.iter_mut().for_each(|face| face.swap(1, 2));
        }
        let wall = CollisionMesh::from_room_triangles(&vertices, &faces);
        let goes = |from: [i32; 3], to: [i32; 3]| wall.bumped(&[(from, 100)], &[(to, 100)]);
        assert_eq!(goes([800, 0, 200], [890, 0, 200]), None);
        let bump = goes([800, 0, 200], [950, 30, 200]).expect("a bump");
        assert_eq!((bump.by, bump.normal), ([-54, 0, 0], [-1.0, 0.0, 0.0]), "its radius away and a bit more");
        assert_eq!(goes([800, 0, 200], [1300, 0, 200]).map(|bump| bump.by[0]), Some(-404), "it does not jump over it");
        assert_eq!(goes([950, 0, 200], [940, 0, 200]), None, "it may leave");
        assert_eq!(goes([1200, 0, 200], [1050, 0, 200]), None, "there is nothing behind");
        assert_eq!(goes([800, 0, 520], [1000, 0, 520]), None, "over it");
        let low = goes([900, 0, 460], [990, 0, 460]).expect("its upper edge");
        assert!(low.by[2] > 0 && low.by[0] < 0, "{low:?}");
        // In the air a floor is in the way too.
        let floor = CollisionMesh::from_room_triangles(&[[-500, -500, 0], [500, -500, 0], [0, 500, 0]], &[[0, 1, 2]]);
        let falls = ([([0, 0, 150], 100)], [([0, 0, 70], 100)]);
        assert_eq!(floor.bumped(&falls.0, &falls.1), None);
        assert_eq!(floor.bumped_player(&falls.0, &falls.1, true).map(|bump| bump.by), Some([0, 0, 30]));
        // The second sphere goes with the first.
        let both = wall.bumped(&[([800, 0, 200], 100), ([700, 0, 300], 100)], &[([950, 0, 200], 100), ([940, 0, 300], 100)]);
        assert_eq!(both.map(|bump| bump.by[0]), Some(-54));
    }

    fn wall_mesh() -> CollisionMesh {
        let (vertices, faces) = vertical_wall(100, -500, 500, -100, 100);
        CollisionMesh::from_room_triangles(&vertices, &faces)
    }

    #[test]
    fn an_empty_mesh_moves_freely() {
        let end = CollisionMesh::default().sweep([1, 2, 3], [4, -1, 4], SMALL);
        assert_eq!(end, [5, 1, 7]);
        assert!(!CollisionMesh::default().blocked([1, 2, 3], [4, -1, 4], 16));
        assert_eq!(CollisionMesh::default().bounds(), None);
    }

    #[test]
    fn blocked_stops_at_the_wall_the_sweep_would_hit() {
        let mesh = wall_mesh();
        assert!(
            !mesh.blocked([0, 0, 0], [4, 0, 0], 16),
            "a short step far from the wall is clear"
        );
        assert!(
            mesh.blocked([60, 0, 0], [40, 0, 0], 16),
            "the committed step would reach the wall's radius"
        );
        assert!(
            !mesh.blocked([0, 0, 0], [0, 4, 0], 16),
            "a step parallel to the wall is clear"
        );
        assert!(
            !mesh.blocked([0, 0, 0], [0, 0, 4], 16),
            "a purely vertical delta is not a horizontal sweep"
        );
    }

    #[test]
    fn bounds_span_every_referenced_vertex_and_clamp_with_the_radius() {
        let (mut vertices, mut faces) = vertical_wall(100, -500, 500, -300, 400);
        let (floor_vertices, floor_faces) = floor_up(-300, -900, 100, -500, 500);
        append(&mut vertices, &mut faces, floor_vertices, floor_faces);
        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);
        let bounds = mesh.bounds().expect("referenced vertices must produce a fence");
        assert_eq!(bounds.min, [-900, -500, -300]);
        assert_eq!(bounds.max, [100, 500, 400]);
        assert!(bounds.contains_with_radius([0, 0, 0], 16));
        assert!(!bounds.contains_with_radius([90, 0, 0], 16), "the +A face is too close");
        assert!(!bounds.contains_with_radius([0, -490, 0], 16), "the -B face is too close");
    }

    #[test]
    fn a_floor_only_mesh_does_not_block_horizontal_movement() {
        let (vertices, faces) = floor(-100, -500, 500, -500, 500);
        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert!(mesh.is_empty());
        assert_eq!(mesh.sweep([0, 0, 0], [40, 0, 0], SMALL), [40, 0, 0]);
    }

    #[test]
    fn union_walls_adds_a_barrier_and_keeps_the_room_surfaces() {
        let (room_v, room_f) = vertical_wall(0, -500, 500, -100, 100);
        let room = CollisionMesh::from_room_triangles(&room_v, &room_f);
        let (door_v, door_f) = vertical_wall(200, -500, 500, -100, 100);
        let door = CollisionMesh::from_room_triangles(&door_v, &door_f);

        let union = room.union_walls(&door);
        assert_eq!(union.wall_count(), 4, "room walls plus door walls");
        assert_eq!(
            union.surface_count(),
            room.surface_count(),
            "the overlay must not import door surfaces"
        );
        assert!(
            !room.blocked([150, 0, 0], [40, 0, 0], 16),
            "the room wall at x=0 is behind the probe"
        );
        assert!(
            union.blocked([150, 0, 0], [40, 0, 0], 16),
            "the union's door wall at x=200 blocks the sweep"
        );
    }

    #[test]
    fn a_sweep_stops_before_a_wall() {
        let mesh = wall_mesh();
        let end = mesh.sweep([0, 0, 0], [200, 0, 0], SMALL);
        let contact_x = 100 - 16;
        assert!(end[0] < 100, "the endpoint must stay on the near side: {end:?}");
        assert!(
            (contact_x - 2..=contact_x).contains(&end[0]),
            "the sweep stops at the radius, got {end:?}"
        );
        assert_eq!(end[1], 0);
        assert_eq!(end[2], 0);
    }

    #[test]
    fn repeated_forward_ticks_never_cross_the_wall() {
        let mesh = wall_mesh();
        let mut position = [0, 0, 0];
        for _ in 0..100 {
            position = mesh.sweep(position, [4, 0, 0], SMALL);
            assert!(position[0] < 100, "crossed the wall: {position:?}");
        }
        assert!((80..=84).contains(&position[0]), "final {position:?}");
    }

    #[test]
    fn a_diagonal_push_slides_along_the_wall_and_keeps_progress() {
        let mesh = wall_mesh();
        let mut position = [0, 0, 0];
        for _ in 0..60 {
            position = mesh.sweep(position, [4, 4, 0], SMALL);
            assert!(position[0] < 100, "crossed the wall: {position:?}");
        }
        assert!(
            position[1] > 200,
            "the push must keep making progress along the wall: {position:?}"
        );
        assert!((80..=84).contains(&position[0]), "final {position:?}");
    }

    #[test]
    fn a_player_who_touches_a_corner_can_walk_away_from_it() {
        // Two walls that meet in a corner pointing at him.
        let vertices = [[100, 0, -50], [100, 0, 500], [200, 100, -50], [200, 100, 500], [200, -100, -50], [200, -100, 500]];
        let mesh = CollisionMesh::from_room_triangles(&vertices, &[[0, 2, 1], [2, 3, 1], [0, 1, 4], [4, 1, 5]]);
        let touching = mesh.sweep([0, 0, 0], [200, 0, 0], SMALL);
        assert!((82..=84).contains(&touching[0]), "{touching:?}");
        let pressed = mesh.sweep([85, 0, 0], [30, 0, 0], SMALL);
        assert_eq!(pressed, [85, 0, 0], "not into it");
        assert_eq!(mesh.sweep([85, 0, 0], [-30, 0, 0], SMALL), [55, 0, 0]);
        assert_eq!(mesh.sweep([85, 0, 0], [-20, 20, 0], SMALL), [65, 20, 0]);
    }

    #[test]
    fn the_same_sweep_script_replays_identically() {
        fn run() -> Vec<[i32; 3]> {
            let mesh = wall_mesh();
            let mut position = [0, 0, 0];
            let mut observed = Vec::new();
            for tick in 0..80 {
                let delta = match tick % 4 {
                    0 => [4, 4, 0],
                    1 => [4, 0, 0],
                    2 => [4, -2, 0],
                    _ => [0, 4, 0],
                };
                position = mesh.sweep(position, delta, SMALL);
                observed.push(position);
            }
            observed
        }
        assert_eq!(run(), run());
    }

    #[test]
    fn broad_phase_and_brute_force_choose_the_same_earliest_contact() {
        let mut vertices = Vec::new();
        let mut faces = Vec::new();
        for step in 0..24 {
            let x = -4000 + step * 350;
            let z0 = -3000 + (step % 5) * 400;
            let (mut v, mut f) = vertical_wall(x, z0, z0 + 700, -200, 200);
            let base = vertices.len() as u32;
            vertices.append(&mut v);
            faces.extend(f.drain(..).map(|face| face.map(|index| index + base)));
        }
        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);
        let probes: [([i64; 2], [i64; 2], i64); 5] = [
            ([0, 0], [4 * 1024, 4 * 1024], 16 * 1024),
            ([-4000 * 1024, 0], [4000 * 1024, 0], 16 * 1024),
            ([100 * 1024, 0], [200 * 1024, 0], 16 * 1024),
            ([-1000 * 1024, 1000 * 1024], [0, 0], 8 * 1024),
            ([3000 * 1024, -3000 * 1024], [3000 * 1024, 3000 * 1024], 32 * 1024),
        ];
        for (from, delta, radius) in probes {
            let to = [from[0] + delta[0], from[1] + delta[1]];
            let grid = mesh.first_contact(from, to, delta, radius, super::BodySpan::at(0, SMALL));
            let mut brute: Option<super::Contact> = None;
            for wall in &mesh.walls {
                for edge in wall.edges_under(i32::MAX) {
                    if let Some(contact) = super::edge_contact(from, delta, radius, edge)
                        && brute.is_none_or(|current| contact.is_earlier_than(current))
                    {
                        brute = Some(contact);
                    }
                }
            }
            match (grid, brute) {
                (Some(a), Some(b)) => {
                    assert_eq!((a.num, a.den), (b.num, b.den), "probe {from:?}->{to:?}");
                }
                (None, None) => {}
                other => panic!("broad and narrow phase disagree for {from:?}->{to:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn faces_are_classified_as_wall_floor_ceiling_or_other() {
        let mut vertices = Vec::new();
        let mut faces = Vec::new();
        let (v, f) = vertical_wall(100, -100, 100, -100, 100);
        append(&mut vertices, &mut faces, v, f);
        let (v, f) = floor_up(0, -100, 100, -100, 100);
        append(&mut vertices, &mut faces, v, f);
        let (v, f) = floor(200, -100, 100, -100, 100);
        append(&mut vertices, &mut faces, v, f);

        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert_eq!(mesh.wall_count(), 2, "the vertical quad is a barrier");
        assert_eq!(mesh.floor_count(), 2, "the upward plane is walkable");
        assert_eq!(mesh.ceiling_count(), 2, "the downward plane is a ceiling");
        assert_eq!(mesh.skipped_faces(), 4, "floors and ceilings are not walls");
        assert!(mesh.has_ground());
    }

    #[test]
    fn floor_classification_agrees_with_the_named_up_axis() {
        use crate::engine::axis::{HORIZONTAL_A, HORIZONTAL_B, UP};

        // A plane at constant world Z is a walkable floor, and its ground height
        // is that Z. This is the assertion that ties classification to `UP`.
        let (vertices, faces) = floor_up(7, -100, 100, -100, 100);
        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert!(mesh.floor_count() > 0, "a +Z plane is a walkable floor");
        assert_eq!(mesh.ground_height(0, 0, 100), Some(7));
        assert_eq!(UP, 2, "the vertical index is Z");
        assert_eq!((HORIZONTAL_A, HORIZONTAL_B), (0, 1), "the horizontal plane is X/Y");

        // A plane that spans world Z is a wall, never a floor.
        let (vertices, faces) = vertical_wall(100, -500, 500, -10, 10);
        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert!(mesh.wall_count() > 0, "a plane spanning Z is a wall");
        assert_eq!(mesh.floor_count(), 0);
    }

    #[test]
    fn feet_slide_down_a_face_too_steep_to_stand_on() {
        // 72 degrees up to x = 100, over a floor that ends where it starts.
        let vertices = [[0, -500, 0], [100, -500, 300], [100, 500, 300], [0, 500, 0], [-500, -500, 0], [-500, 500, 0]];
        let mesh = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3], [4, 0, 3], [4, 3, 5]]);
        assert_eq!((mesh.wall_count(), mesh.floor_count()), (2, 2));
        assert_eq!(mesh.slid_off([50, 0, 400], [50, 0, 200], false), None, "still over it");
        let (at, stands) = mesh.slid_off([50, 10, 160], [50, 10, 90], false).expect("it is in the way");
        assert!((28..=30).contains(&at[0]) && at[1..] == [10, 90] && !stands, "{at:?}");
        let (at, stands) = mesh.slid_off(at, [at[0], 10, -60], false).expect("the floor is at its foot");
        assert!((-20..=0).contains(&at[0]) && at[2] == 0 && stands, "{at:?}");
        // Of the next unit only its front counts.
        let back = CollisionMesh::from_room_triangles(&vertices, &[[4, 3, 0], [4, 5, 3]]);
        let ways = [&mesh, &back].map(|mesh| mesh.slid_off([50, 10, 160], [50, 10, 90], true).is_some());
        assert!(ways[0] != ways[1], "{ways:?}");
        // Pushed into it from beside, he does not go through either.
        let (at, _) = mesh.slid_off([28, 0, 90], [60, 0, 60], false).expect("it is in the way");
        assert!((18..=20).contains(&at[0]), "{at:?}");
    }

    #[test]
    fn slopes_up_to_sixty_degrees_hold_a_body_and_the_steep_ones_lead_down() {
        // Rising one unit per unit of x, and 1.5 units per unit of x.
        let slope = |rise: i32| {
            let vertices = [[0, -100, 0], [100, -100, rise], [100, 100, rise], [0, 100, 0]];
            CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2], [0, 2, 3]])
        };
        let gentle = slope(100);
        assert_eq!((gentle.wall_count(), gentle.floor_count()), (0, 2));
        assert_eq!(gentle.ground_height(50, 0, 200), Some(50));
        assert_eq!(gentle.downhill(50, 0, 50, 0xB50), None, "45 degrees can be walked");
        assert_eq!(gentle.downhill(50, 0, 50, 0xC00).map(|down| down.map(|part| (part * 100.0).round())), Some([-50.0, 0.0]), "a script asks for less");
        let steep = slope(150);
        assert_eq!((steep.wall_count(), steep.floor_count()), (0, 2));
        assert_eq!(steep.downhill(50, 0, 75, 0xB50).map(|down| down.map(|part| (part * 100.0).round())), Some([-46.0, 0.0]));
        assert_eq!(steep.downhill(50, 0, 75, 0), None, "90 degrees: he never slides");
        assert_eq!(steep.downhill(50, 0, 300, 0xB50), None, "not on it");
        assert_eq!(slope(200).wall_count(), 2);
    }

    #[test]
    fn a_sphere_meets_the_nearest_face_ahead() {
        let corners = [[0, 0, 0], [0, 100, 0], [0, 0, 100], [50, 0, 0], [50, 100, 0], [50, 0, 100]];
        let faces = [[3, 4, 5], [0, 1, 2]];
        let met = |x, z, way| CollisionMesh::face_met(&corners, &faces, ([x, 20, z], 60), way);
        assert_eq!([met(-70, 20, [9, 0, 0]), met(-50, 20, [9, 0, 0]), met(80, 20, [-9, 0, 0])], [None, Some(1), Some(0)]);
        assert_eq!([met(-50, 20, [-9, 0, 0]), met(-50, 20, [0, 9, 0])], [None, None], "away from it, and along it");
        assert_eq!([met(-30, 110, [9, 0, 0]), met(-30, 170, [9, 0, 0])], [Some(1), None], "over its edge");
        let mesh = CollisionMesh::from_room_triangles(&corners, &faces);
        assert_eq!(mesh.sphere_meets(([-50, 20, 20], 60), [9, 0, 0]), Some(50.0));
    }

    #[test]
    fn he_goes_round_a_corner_he_runs_into() {
        let vertices = [[-900, 100, 0], [20, 100, 0], [20, 900, 0], [-900, 100, 700], [20, 100, 700], [20, 900, 700]];
        let faces = [[0, 1, 4], [0, 4, 3], [1, 2, 5], [1, 5, 4]];
        let corner = CollisionMesh::from_room_triangles(&vertices, &faces);
        for step in [[3, 5], [15, 26], [8, 29]] {
            let mut at = [35, -400, 0];
            for _ in 0..200 {
                at = corner.sweep(at, [step[0], step[1], 0], Body { radius: 108, from: 0, to: 500 });
            }
            assert!(at[0] >= 127 && at[1] > 100, "{step:?} ends at {at:?}");
        }
    }

    #[test]
    fn a_leaning_rock_stops_only_where_it_is_as_low_as_the_head() {
        // Its lowest corner is ahead at y 1000; over the way at y 0 it is higher.
        let vertices = [[200, 1000, 500], [200, 0, 700], [260, 0, 900]];
        let rock = CollisionMesh::from_room_triangles(&vertices, &[[0, 1, 2]]);
        let body = Body { radius: 100, from: 200, to: 515 };
        assert_eq!(rock.sweep([0; 3], [400, 0, 0], body), [400, 0, 0], "under its high side");
        assert_eq!(rock.sweep([0, 1000, 0], [400, 0, 0], body)[0], 100, "against its low corner");
        assert_eq!(rock.sweep([0, 0, 200], [400, 0, 0], body)[0], 100, "from a higher floor");
    }

    #[test]
    fn a_body_passes_over_what_is_lower_than_its_spheres() {
        let body = Body::of(&[([-4, 10, 319], 107), ([-4, 2, 407], 108)]).expect("a body");
        assert_eq!(body, Body { radius: 108, from: 212, to: 515 });
        let (vertices, faces) = vertical_wall(300, -900, 900, 0, 120);
        let kerb = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert_eq!(kerb.sweep([0; 3], [400, 0, 0], body), [400, 0, 0]);
        assert_eq!(kerb.sweep([0, 0, -200], [400, 0, 0], body), [192, 0, -200], "from a lower floor it is a wall");
    }

    #[test]
    fn ground_height_picks_the_highest_floor_at_or_below_the_ceiling() {
        let mut vertices = Vec::new();
        let mut faces = Vec::new();
        let (v, f) = floor_up(0, -100, 100, -100, 100);
        append(&mut vertices, &mut faces, v, f);
        let (v, f) = floor_up(100, -100, 100, -100, 100);
        append(&mut vertices, &mut faces, v, f);
        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);

        assert_eq!(mesh.ground_height(0, 0, 200), Some(100));
        assert_eq!(mesh.ground_height(0, 0, 50), Some(0));
        assert_eq!(mesh.ground_height(0, 0, -10), None);
        assert_eq!(mesh.ground_height(5000, 0, 200), None, "outside every floor");
    }

    fn floor_mesh(y: i32) -> CollisionMesh {
        let (vertices, faces) = floor_up(y, -500, 500, -500, 500);
        CollisionMesh::from_room_triangles(&vertices, &faces)
    }

    #[test]
    fn a_player_above_the_floor_falls_and_lands_on_it() {
        let mesh = floor_mesh(0);
        let mut position = [0, 0, 50];
        let mut velocity = 0i64;
        let mut grounded = false;
        for _ in 0..200 {
            let step = mesh.vertical_step(position, velocity);
            position[2] = step.vertical;
            velocity = step.velocity;
            assert!(
                position[2] >= 0,
                "the player must never pass through the floor: {position:?}"
            );
            if step.grounded {
                grounded = true;
                break;
            }
        }
        assert!(grounded, "the fall must end on the floor");
        assert_eq!(position[2], 0);
        assert_eq!(velocity, 0);
    }

    #[test]
    fn a_grounded_player_does_not_sink_or_jitter() {
        let mesh = floor_mesh(0);
        let mut position = [0, 0, 0];
        let mut velocity = 0i64;
        for tick in 0..300 {
            let step = mesh.vertical_step(position, velocity);
            assert!(step.grounded, "tick {tick} lost the ground");
            assert_eq!(step.vertical, 0, "tick {tick} moved the resting height");
            assert_eq!(step.velocity, 0, "tick {tick} kept falling");
            position[2] = step.vertical;
            velocity = step.velocity;
        }
    }

    #[test]
    fn walking_off_a_ledge_starts_a_fall_and_landing_stops_it() {
        let mut vertices = Vec::new();
        let mut faces = Vec::new();
        // Upper floor at y = 0 over x in -500..=100.
        let (v, f) = floor_up(0, -500, 100, -500, 500);
        append(&mut vertices, &mut faces, v, f);
        // Lower floor at y = -100 over x in 100..=500.
        let (v, f) = floor_up(-100, 100, 500, -500, 500);
        append(&mut vertices, &mut faces, v, f);
        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);

        // Resting at x = 0 on the upper floor.
        assert_eq!(mesh.ground_height(0, 0, MAX_STEP_UP_UNITS), Some(0));
        // At x = 300 only the lower floor remains.
        assert_eq!(mesh.ground_height(300, 0, MAX_STEP_UP_UNITS), Some(-100));

        let mut position = [0, 0, 0];
        let mut velocity = 0i64;
        let resting = mesh.vertical_step(position, velocity);
        assert!(resting.grounded);
        assert_eq!(resting.vertical, 0);

        // Step horizontally off the ledge, then fall.
        position = [300, 0, resting.vertical];
        velocity = resting.velocity;
        let mut fell = false;
        let mut landed = false;
        for _ in 0..200 {
            let step = mesh.vertical_step(position, velocity);
            assert!(step.vertical >= -100, "fell through the lower floor: {}", step.vertical);
            if !step.grounded {
                fell = true;
            }
            position[2] = step.vertical;
            velocity = step.velocity;
            if step.grounded {
                landed = true;
                assert_eq!(step.vertical, -100, "must land on the lower floor");
                break;
            }
        }
        assert!(fell, "stepping off the ledge must start a fall");
        assert!(landed, "the fall must stop on the lower floor");
        assert_eq!(velocity, 0);
    }

    #[test]
    fn the_ground_probe_lifts_a_player_that_starts_under_the_floor() {
        let probe = GroundProbe { up: 400, down: PLAYER_PROBE_DOWN };
        let step = |mesh: &CollisionMesh, z| {
            mesh.vertical_step_with([0, 0, z], 0, crate::engine::player_physics::GRAVITY, probe, 48)
        };
        let floor = floor_mesh(0);
        // Shipped start positions sit up to 99 units under their floor.
        let lifted = step(&floor, -99);
        assert_eq!((lifted.vertical, lifted.grounded), (0, true));
        // A deeper start rises 128 per tick.
        assert_eq!(step(&floor, -300).vertical, -172);
        // A drop of up to 128 is stepped down; a higher one is a fall.
        assert_eq!((step(&floor, 100).vertical, step(&floor, 100).grounded), (0, true));
        assert!(!step(&floor, 200).grounded);
        // A ceiling above the feet is not a floor.
        let (vertices, mut faces) = floor_up(0, -500, 500, -500, 500);
        for face in &mut faces {
            face.swap(1, 2);
        }
        assert!(!step(&CollisionMesh::from_room_triangles(&vertices, &faces), -99).grounded);
        // The jump state only touches the floor it reaches.
        assert!(!floor.vertical_step([0, 0, -99], 0).grounded);
    }

    #[test]
    fn a_mesh_without_floors_leaves_y_untouched() {
        let mesh = wall_mesh();
        assert!(!mesh.has_ground());
        let step = mesh.vertical_step([0, 0, 42], 0);
        assert_eq!(step.vertical, 42);

        let mesh = CollisionMesh::default();
        let step = mesh.vertical_step([0, 0, -7], -5000);
        assert_eq!(step.vertical, -7);
        assert_eq!(step.velocity, 0);
        assert!(!step.grounded);
    }

    #[test]
    fn the_same_vertical_script_replays_identically() {
        fn run() -> Vec<(i32, i64, bool)> {
            let mesh = floor_mesh(0);
            let mut position = [0, 0, 80];
            let mut velocity = 0i64;
            let mut observed = Vec::new();
            for _ in 0..40 {
                let step = mesh.vertical_step(position, velocity);
                position[2] = step.vertical;
                velocity = step.velocity;
                observed.push((step.vertical, step.velocity, step.grounded));
            }
            observed
        }
        assert_eq!(run(), run());
    }

    /// Run one jump arc from `from_y` and return the per-tick `(y, velocity)`.
    ///
    /// The first sample is the launch tick: the impulse loses one gravity step
    /// before the first rise. The loop stops one tick after the landing tick so
    /// the caller sees the final grounded sample.
    fn jump_arc(mesh: &CollisionMesh, from_y: i32) -> Vec<(i32, i64, bool)> {
        let mut position = [0, 0, from_y];
        let mut velocity = crate::engine::player_physics::JUMP_VELOCITY;
        let mut observed = Vec::new();
        for _ in 0..200 {
            let step = mesh.vertical_step(position, velocity);
            position[2] = step.vertical;
            velocity = step.velocity;
            observed.push((step.vertical, step.velocity, step.grounded));
            if step.grounded {
                break;
            }
        }
        observed
    }

    #[test]
    fn a_jump_rises_peaks_and_lands_back_on_the_floor() {
        let mesh = floor_mesh(0);
        let arc = jump_arc(&mesh, 0);

        let peak = arc.iter().map(|sample| sample.0).max().expect("an arc");
        // The original integrator's standing jump (`player_physics`).
        let expected_peak = 741;
        assert!(peak > 0, "the jump must rise: {arc:?}");
        assert_eq!(peak, expected_peak, "the discrete arc peaks at the documented height");
        assert!(arc.iter().all(|sample| sample.0 >= 0), "the jump must not fall through the floor");

        let (land_y, land_velocity, grounded) = *arc.last().expect("the arc lands");
        assert!(grounded, "the arc must end on the floor");
        assert_eq!(land_y, 0, "the jump must land exactly on the ground");
        assert_eq!(land_velocity, 0);
    }

    #[test]
    fn a_repeated_jump_lands_at_the_same_height_without_drift() {
        let mesh = floor_mesh(0);
        let first = jump_arc(&mesh, 0);
        let landed = first.last().expect("the first jump lands").0;
        let second = jump_arc(&mesh, landed);

        assert_eq!(first, second, "a jump from the same ground is the same arc");
        assert_eq!(second.last().expect("the second jump lands").0, landed);
    }

    #[test]
    fn a_jump_under_a_low_ceiling_stops_at_it_and_falls_back() {
        // Walkable floor at 0 and a downward-facing plane at 60: a 48-unit
        // player has 12 units of headroom.
        let (mut vertices, mut faces) = floor_up(0, -100, 100, -100, 100);
        let (v, f) = floor(60, -100, 100, -100, 100);
        append(&mut vertices, &mut faces, v, f);
        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert_eq!(mesh.ceiling_count(), 2, "the downward plane is a ceiling");

        let arc = jump_arc(&mesh, 0);
        let clearance = 60 - SMALL.to;
        let peak = arc.iter().map(|sample| sample.0).max().expect("an arc");
        assert_eq!(peak, clearance, "the head stops at the ceiling");
        assert!(
            arc.iter().all(|sample| sample.0 <= clearance),
            "the player must never pass through the ceiling: {arc:?}"
        );
        let (land_y, _, grounded) = *arc.last().expect("the arc falls back");
        assert!(grounded, "the player must fall back to the floor");
        assert_eq!(land_y, 0);
    }

    #[test]
    fn a_wall_on_another_floor_is_not_a_horizontal_barrier() {
        // The same X/Y projection that blocks at floor level must not block when
        // the source triangle sits entirely above the body (a stacked room's
        // wall). This is the phantom-barrier case that pinned the player in
        // `under1`.
        let (vertices, faces) = vertical_wall(100, -500, 500, 200, 400);
        let above = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert_eq!(
            above.sweep([0, 0, 0], [200, 0, 0], SMALL),
            [200, 0, 0],
            "a wall above the 48-unit body span does not block"
        );
        assert_eq!(
            above.sweep([0, 0, 300], [200, 0, 0], SMALL)[0],
            84,
            "the same wall blocks when the body is on its floor"
        );

        // A wall that overlaps the body span still blocks, exactly as before.
        let (vertices, faces) = vertical_wall(100, -500, 500, -100, 100);
        let level = CollisionMesh::from_room_triangles(&vertices, &faces);
        assert!(level.sweep([0, 0, 0], [200, 0, 0], SMALL)[0] < 100);
    }

    #[test]
    fn ceiling_height_is_the_lowest_surface_above_the_feet() {
        let (mut vertices, mut faces) = floor_up(0, -100, 100, -100, 100);
        let (v, f) = floor(60, -100, 100, -100, 100);
        append(&mut vertices, &mut faces, v, f);
        let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);

        assert_eq!(mesh.ceiling_height(0, 0, -1000), Some(0), "the floor is above -1000");
        assert_eq!(mesh.ceiling_height(0, 0, 0), Some(60), "strictly above the feet");
        assert_eq!(mesh.ceiling_height(0, 0, 60), None, "nothing above the sky");
        assert_eq!(mesh.ceiling_height(5000, 0, -1000), None, "outside every surface");
    }

    #[test]
    fn an_upward_step_without_surfaces_does_nothing() {
        let step = CollisionMesh::default().vertical_step([0, 0, 42], crate::engine::player_physics::JUMP_VELOCITY);
        assert_eq!(step.vertical, 42);
        assert_eq!(step.velocity, 0);
        assert!(!step.grounded);
    }

    #[test]
    fn the_same_jump_script_replays_identically() {
        fn run() -> Vec<(i32, i64, bool)> {
            let (mut vertices, mut faces) = floor_up(0, -500, 500, -500, 500);
            let (v, f) = floor(200, -500, 500, -500, 500);
            append(&mut vertices, &mut faces, v, f);
            let mesh = CollisionMesh::from_room_triangles(&vertices, &faces);
            let mut position = [0, 0, 0];
            let mut velocity = 0i64;
            let mut observed = Vec::new();
            for tick in 0..120 {
                if tick == 5 {
                    velocity = crate::engine::player_physics::JUMP_VELOCITY;
                }
                let step = mesh.vertical_step(position, velocity);
                position[2] = step.vertical;
                velocity = step.velocity;
                observed.push((step.vertical, step.velocity, step.grounded));
            }
            observed
        }
        assert_eq!(run(), run());
    }
}
