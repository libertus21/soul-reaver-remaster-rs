//! The units around the player's, drawn through the doorways
//! (`docs/notes/unit-doorways.md`). Presentation only: nothing here simulates.

use std::collections::BTreeMap;
use std::path::Path;

use crate::engine::daytime::Daytime;
use crate::engine::actors::ActorAnimations;
use crate::engine::frame::FrameState;
use crate::engine::region::{Place, Region};
use crate::engine::lighting::Lights;
use crate::engine::live::LiveId;
use crate::engine::doorway::Doorway;
use crate::engine::scene::{Fog, MeshData, RoomShown, SceneAssets, SceneTransform, SourceMesh, load_lights, load_room, morph_room};
use crate::render::fit_bounds;

/// A part of the screen: left, top, right and bottom, `0..=65535` across it.
pub type ScreenPart = [u16; 4];
pub const WHOLE_SCREEN: ScreenPart = [0, 0, u16::MAX, u16::MAX];

/// Which doorways a camera can look through.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Sight {
    /// A view of the unit alone.
    #[default]
    Closed,
    /// A free camera: every doorway whose inner side it sees.
    Free,
    /// A camera that follows the player. It may have stayed behind a doorway the
    /// player came through; then it is in the next room and sees all of it.
    Follow { player: [i32; 3], eye: [i32; 3] },
    /// A scene's camera that stands behind the doorway with this number.
    Behind(i32),
}

/// What the window needs to draw one of those units.
#[derive(Debug)]
pub struct Look {
    pub mesh: SourceMesh,
    pub lights: Option<Lights>,
    pub(super) shown: RoomShown,
    /// How the scene fits its room and where Raziel begins in it, for when he goes there.
    pub(super) fit: SceneTransform,
    pub(super) spawn: Option<[f32; 3]>,
    pub actors: ActorAnimations,
}

#[derive(Debug, Default)]
pub struct NextRooms {
    looks: BTreeMap<String, Look>,
}

impl NextRooms {
    /// Prepare the nearest unit that cannot be drawn yet. `actors` loads its
    /// animations. Returns whether there was one.
    pub fn load_next(
        &mut self,
        path: &Path,
        region: &Region,
        actors: impl FnOnce(&FrameState) -> Result<ActorAnimations, String>,
    ) -> Result<bool, String> {
        let names: Vec<&str> = region.places().iter().map(|place| place.name.as_str()).collect();
        self.looks.retain(|name, _| names.contains(&name.as_str()));
        let next = names.into_iter().find(|name| !self.looks.contains_key(*name));
        let Some((name, unit)) = next.and_then(|name| Some((name, region.unit(name)?))) else {
            return Ok(false);
        };
        // A unit whose room cannot be drawn still shows its objects.
        let room = load_room(path, &unit.world().level).ok();
        let spawn = room.as_ref().and_then(|room| room.spawn);
        let mesh = room.map(SourceMesh::from_room).unwrap_or_default();
        let fit = fit_bounds(&mesh.positions).map_or_else(|_| SceneTransform::identity(), |(center, scale)| SceneTransform { center, scale });
        let lights = load_lights(path, &unit.world().level);
        self.looks.insert(name.to_string(), Look { mesh, lights, shown: RoomShown::default(), fit, spawn, actors: actors(unit)? });
        Ok(true)
    }

    pub fn get(&self, name: &str) -> Option<&Look> {
        self.looks.get(name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Look> {
        self.looks.get_mut(name)
    }

    /// The player goes into the unit `target`: what draws it goes to `assets`, and
    /// what draws the one he left stays here. False when `target` is not ready.
    pub fn enter(&mut self, assets: &mut SceneAssets, left: &str, target: &str) -> bool {
        let Some(mut look) = self.looks.remove(target).filter(|look| !look.mesh.indices.is_empty()) else { return false };
        assets.trade(&mut look, target);
        self.looks.insert(left.to_string(), look);
        true
    }

    #[cfg(test)]
    pub(super) fn put(&mut self, name: &str, look: Look) {
        self.looks.insert(name.to_string(), look);
    }

    /// Prepare it again.
    pub fn forget(&mut self, name: &str) {
        self.looks.remove(name);
    }

    pub fn clear(&mut self) {
        self.looks.clear();
    }

    /// The next rooms change realm together with the loaded one, and have its hour.
    pub fn apply_realm(&mut self, region: &Region, day: &Daytime) {
        for (name, look) in &mut self.looks {
            if let Some(unit) = region.unit(name) {
                morph_room(&mut look.mesh, &mut look.shown, unit.world(), unit.realm(), day);
            }
        }
    }
}

/// What a camera sees of the units around: the place and the part of the screen.
pub fn seen<'a>(
    places: &'a [Place],
    mvp: &[[f32; 4]; 4],
    transform: &SceneTransform,
    sight: Sight,
) -> Vec<(&'a Place, ScreenPart)> {
    let through = |place: &Place| {
        let mut part = WHOLE_SCREEN;
        for (index, door) in place.doors.iter().enumerate() {
            let next = match sight {
                Sight::Closed => None,
                Sight::Behind(number) if index == 0 && door.number == number => Some(WHOLE_SCREEN),
                Sight::Follow { player, eye } if index == 0 && door.crossed(player, eye) => Some(WHOLE_SCREEN),
                _ => opening(&door.faces, mvp, transform),
            }?;
            part = [part[0].max(next[0]), part[1].max(next[1]), part[2].min(next[2]), part[3].min(next[3])];
        }
        (part[0] < part[2] && part[1] < part[3]).then_some(part)
    };
    places.iter().filter_map(|place| Some((place, through(place)?))).collect()
}

/// The back colour of a unit and its fog, `[far, near]`.
pub type Air = ([u8; 3], [u16; 2]);

/// The air of a room seen through a doorway: all that shows in that part of the
/// screen is in it.
#[derive(Debug, Clone, PartialEq)]
pub struct RoomAir {
    pub part: ScreenPart,
    pub back: [u8; 3],
    pub fog: Option<Fog>,
    /// The opening, which has that colour where nothing of the room is.
    pub opening: Vec<[[i32; 3]; 3]>,
}

/// How far beyond an opening its colour is taken.
const BEYOND: f32 = 128.0;

/// The colour of the room behind an opening `far` away, whose own is `there`: that
/// of the room before it, the more the more its fog hides the opening.
fn mixed((back, [end, near]): Air, there: [u8; 3], far: f32) -> [u8; 3] {
    let far = (far + BEYOND).min(f32::from(end)) as i32 - i32::from(near);
    let range = i32::from(end) - i32::from(near);
    if far < 0 || range <= 0 {
        return there;
    }
    let part = ((far * 0x1_0000 / range) >> 4).clamp(0, 0x1000);
    [0, 1, 2].map(|c| (i32::from(there[c]) + (i32::from(back[c]) - i32::from(there[c])) * part / 0x1000) as u8)
}

/// The air of the rooms seen from one that has `here`. `own` has that of each unit.
/// Behind a warp gate all fades to black.
pub fn airs(
    seen: &[(&Place, ScreenPart)],
    here: Air,
    own: impl Fn(&str) -> Option<Air>,
    mvp: &[[f32; 4]; 4],
    transform: &SceneTransform,
) -> Vec<RoomAir> {
    let far = |door: &Doorway| {
        let corners = door.faces.iter().flat_map(|face| on_screen(face, mvp, transform));
        corners.map(|[.., depth]| depth / transform.scale).fold(0.0, f32::max)
    };
    let air = |(place, part): &(&Place, ScreenPart)| {
        let mut air = here;
        for door in &place.doors {
            let (back, fog) = own(&door.target.to_ascii_lowercase()).unwrap_or(air);
            air = (if door.warp { [0; 3] } else { mixed(air, back, far(door)) }, fog);
        }
        let (back, [end, near]) = air;
        let opening = place.doors.last().filter(|door| !door.warp && opening(&door.faces, mvp, transform).is_some());
        RoomAir { part: *part, back, fog: Fog::new(end, near), opening: opening.map(|door| door.faces.clone()).unwrap_or_default() }
    };
    seen.iter().map(air).collect()
}

/// A unit around, where it lies and the part of the screen it shows in. It has no
/// part when it is not seen.
pub type Around = (String, [i32; 3], Option<ScreenPart>);

/// Which objects of a unit show in another one, and in which part of the screen:
/// none for the player's unit, which has all of it.
pub type Visitors = BTreeMap<LiveId, Option<ScreenPart>>;

/// What scripts put in another unit is drawn with that one. Returns the units
/// seen, with those that are not but have something in one that is.
pub fn with_visitors(region: &Region, main: &FrameState, mut seen: Vec<Around>) -> (Vec<Around>, BTreeMap<String, Visitors>) {
    let number = |unit: &FrameState| unit.world().level.unit_id;
    let mut parts: BTreeMap<i16, Option<ScreenPart>> = seen.iter().filter_map(|(name, _, part)| Some((number(region.unit(name)?)?, *part))).collect();
    parts.extend(number(main).map(|main| (main, None)));
    let mut visitors = BTreeMap::new();
    for place in region.places() {
        let Some(unit) = region.unit(&place.name) else { continue };
        let there: Visitors = unit.cast().visitors().filter_map(|(id, unit)| Some((id, *parts.get(&unit)?))).collect();
        if there.is_empty() {
            continue;
        }
        if !seen.iter().any(|(name, ..)| *name == place.name) {
            seen.push((place.name.clone(), place.shift, None));
        }
        visitors.insert(place.name.clone(), there);
    }
    (seen, visitors)
}

/// Where a warp gate cuts the room it stands in and the one behind it, which
/// lie in the same place. Everything is over x, y and w of a point on the
/// screen: a plane through the camera is a line there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateCut {
    /// Which draws are of the room behind it.
    pub part: ScreenPart,
    /// The sides of both triangles of the opening, their inside positive.
    pub sides: [[f32; 3]; 6],
    /// Its plane; what lies beyond gives more than the last number.
    pub plane: [f32; 4],
}

/// The gate the camera looks through, among the places around.
pub fn gate_cut(places: &[Place], mvp: &[[f32; 4]; 4], transform: &SceneTransform) -> Option<GateCut> {
    places.iter().filter_map(|place| place.doors.first().filter(|door| door.warp && place.doors.len() == 1)).find_map(|door| {
        let part = opening(&door.faces, mvp, transform)?;
        let corners = |face: &[[i32; 3]; 3]| on_screen(face, mvp, transform);
        let [one, two] = [door.faces.first()?, door.faces.last()?].map(corners);
        let sides = |[a, b, c]: [[f32; 3]; 3]| {
            let sign = dot(cross(a, b), c).signum();
            [cross(a, b), cross(b, c), cross(c, a)].map(|side| side.map(|value| value * sign))
        };
        let [a, b, c] = one;
        let (to_b, to_c) = ([0, 1, 2].map(|axis| b[axis] - a[axis]), [0, 1, 2].map(|axis| c[axis] - a[axis]));
        let across = cross(to_b, to_c);
        let far = dot(across, a);
        let [x, y, w] = across.map(|value| value * far.signum());
        let ([s0, s1, s2], [s3, s4, s5]) = (sides(one), sides(two));
        Some(GateCut { part, sides: [s0, s1, s2, s3, s4, s5], plane: [x, y, w, far.abs()] })
    })
}

/// A sheet of one grey over the opening of the gate the camera looks through, a
/// little on its side.
pub fn gate_sheet(places: &[Place], mvp: &[[f32; 4]; 4], transform: &SceneTransform, grey: u8) -> Option<MeshData> {
    let door = places.iter().filter_map(|place| place.doors.first().filter(|door| door.warp && place.doors.len() == 1)).find(|door| opening(&door.faces, mvp, transform).is_some())?;
    let mut sheet = MeshData { plain_from: Some(0), both_sides: true, ..MeshData::default() };
    for face in &door.faces {
        let [a, b, c] = face.map(|corner| corner.map(|value| value as f32));
        let less = |to: [f32; 3]| [0, 1, 2].map(|axis| to[axis] - a[axis]);
        let across = cross(less(b), less(c));
        let long = dot(across, across).sqrt();
        if long == 0.0 {
            continue;
        }
        for corner in [a, b, c] {
            sheet.indices.push(sheet.positions.len() as u32);
            sheet.positions.push([0, 1, 2].map(|axis| corner[axis] + across[axis] / long));
            sheet.colors.push([grey; 3]);
            sheet.material_indices.push(1);
        }
    }
    Some(sheet)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Where a point is in the window, from -1 to 1 to the right and up. `None`
/// behind the camera.
pub fn in_window(point: [i32; 3], mvp: &[[f32; 4]; 4], transform: &SceneTransform) -> Option<[f32; 2]> {
    let [x, y, w] = on_screen(&[point; 3], mvp, transform)[0];
    (w > 0.0).then(|| [x / w, y / w])
}

/// x, y and w of each corner of a face on the screen.
fn on_screen(face: &[[i32; 3]; 3], mvp: &[[f32; 4]; 4], transform: &SceneTransform) -> [[f32; 3]; 3] {
    face.map(|point| {
        let point = transform.apply(point.map(|value| value as f32));
        [0, 1, 3].map(|row| mvp[0][row] * point[0] + mvp[1][row] * point[1] + mvp[2][row] * point[2] + mvp[3][row])
    })
}

/// The part of the screen an opening covers, from its inner side. `None` when
/// the camera sees it from behind or not at all.
fn opening(faces: &[[[i32; 3]; 3]], mvp: &[[f32; 4]; 4], transform: &SceneTransform) -> Option<ScreenPart> {
    let mut part: Option<[f32; 4]> = None;
    for face in faces {
        let corners = on_screen(face, mvp, transform);
        let [a, b, c] = corners;
        if dot(a, cross(b, c)) <= 0.0 {
            continue;
        }
        for [x, y, w] in in_front(corners) {
            let (x, y) = (0.5 + 0.5 * x / w, 0.5 - 0.5 * y / w);
            let part = part.get_or_insert([x, y, x, y]);
            *part = [part[0].min(x), part[1].min(y), part[2].max(x), part[3].max(y)];
        }
    }
    let part = part?.map(|side| side.clamp(0.0, 1.0));
    if part[0] >= part[2] || part[1] >= part[3] {
        return None;
    }
    let whole = f32::from(u16::MAX);
    Some([
        (part[0] * whole).floor() as u16,
        (part[1] * whole).floor() as u16,
        (part[2] * whole).ceil() as u16,
        (part[3] * whole).ceil() as u16,
    ])
}

/// The outline of a triangle without what lies behind the camera.
fn in_front(corners: [[f32; 3]; 3]) -> Vec<[f32; 3]> {
    const NEAR: f32 = 1e-4;
    let mut outline = Vec::new();
    for (index, from) in corners.iter().enumerate() {
        let to = corners[(index + 1) % 3];
        if from[2] >= NEAR {
            outline.push(*from);
        }
        if (from[2] >= NEAR) != (to[2] >= NEAR) {
            let part = (NEAR - from[2]) / (to[2] - from[2]);
            let mut point: [f32; 3] = std::array::from_fn(|axis| from[axis] + (to[axis] - from[axis]) * part);
            point[2] = NEAR;
            outline.push(point);
        }
    }
    outline
}

#[cfg(test)]
mod tests {
    use super::{Sight, opening, seen};
    use crate::engine::doorway::Doorway;
    use crate::engine::region::Place;
    use crate::engine::scene::SceneTransform;
    use crate::render::FlyCamera;

    /// A square opening at y = 10 whose inside is at lower y.
    const DOOR: [[[i32; 3]; 3]; 2] =
        [[[-2, 10, -2], [2, 10, -2], [2, 10, 2]], [[-2, 10, -2], [2, 10, 2], [-2, 10, 2]]];

    fn look(from: [f32; 3], to: [f32; 3]) -> Option<[u16; 4]> {
        let mvp = FlyCamera::looking_at_with_up(from, to, true).mvp(1.0);
        opening(&DOOR, &mvp, &SceneTransform::identity())
    }

    #[test]
    fn each_room_has_its_own_fog_and_the_colour_of_its_opening() {
        let transform = SceneTransform::identity();
        let mvp = FlyCamera::looking_at_with_up([0.0, 0.0, 0.0], [0.0, 10.0, 0.0], true).mvp(1.0);
        let place = |door| Place { name: "b".into(), shift: [0; 3], doors: vec![door] };
        let door = Doorway { target: "B".into(), faces: DOOR.to_vec(), ..Doorway::default() };
        let air = |door: Doorway, near: u16| {
            let place = place(door);
            super::airs(&[(&place, [0; 4])], ([200, 0, 100], [near + 100, near]), |name| (name == "b").then_some(([0, 100, 100], [900, 500])), &mvp, &transform).remove(0)
        };
        // The opening is 10 away and its colour is taken 128 beyond.
        let clear = air(door.clone(), 1000);
        assert_eq!((clear.back, clear.fog, clear.opening.len()), ([0, 100, 100], super::Fog::new(900, 500), 2));
        assert_eq!(air(door.clone(), 88).back, [100, 50, 100], "half in the fog of this room");
        assert_eq!(air(door.clone(), 20).back, [200, 0, 100], "beyond it");
        let gate = air(Doorway { warp: true, ..door }, 1000);
        assert_eq!((gate.back, gate.opening.len()), ([0; 3], 0), "black behind a gate");
    }

    #[test]
    fn a_gate_cuts_what_lies_beyond_its_opening() {
        let mvp = FlyCamera::looking_at_with_up([0.0, 0.0, 0.0], [0.0, 10.0, 0.0], true).mvp(1.0);
        let door = Doorway { faces: DOOR.to_vec(), warp: true, ..Doorway::default() };
        let place = |door| [Place { name: "b".into(), shift: [0; 3], doors: vec![door] }];
        let transform = SceneTransform::identity();
        let cut = super::gate_cut(&place(door.clone()), &mvp, &transform).expect("in view");
        let beyond = |point: [i32; 3]| {
            let [p, ..] = super::on_screen(&[point; 3], &mvp, &transform);
            let within = cut.sides.chunks(3).any(|sides| sides.iter().all(|side| super::dot(*side, p) >= 0.0));
            within && super::dot([cut.plane[0], cut.plane[1], cut.plane[2]], p) > cut.plane[3]
        };
        assert!(beyond([0, 11, 0]) && beyond([1, 20, -3]));
        assert!(!beyond([0, 9, 0]), "before it");
        assert!(!beyond([3, 11, 0]) && !beyond([0, 20, 5]), "beside it");
        let plain = Doorway { warp: false, ..door.clone() };
        assert!(super::gate_cut(&place(plain), &mvp, &transform).is_none());
        // The grey of a closed room lies before the opening, so nothing cuts it.
        let sheet = super::gate_sheet(&place(door), &mvp, &transform, 40).expect("in view");
        assert_eq!((sheet.positions.len(), sheet.colors[0]), (6, [40; 3]));
        for at in &sheet.positions {
            let at = transform.apply(*at);
            let on = [0, 1, 3].map(|row| (0..3).map(|axis| mvp[axis][row] * at[axis]).sum::<f32>() + mvp[3][row]);
            assert!(super::dot([cut.plane[0], cut.plane[1], cut.plane[2]], on) < cut.plane[3], "{at:?}");
        }
    }

    #[test]
    fn an_opening_covers_its_outline_from_inside_only() {
        let [left, top, right, bottom] = look([0.0, 0.0, 0.0], [0.0, 10.0, 0.0]).expect("in view");
        let middle = u16::MAX / 2;
        assert!(left > 0 && left < middle && right > middle && right < u16::MAX, "{left} {right}");
        assert!(top > 0 && top < middle && bottom > middle && bottom < u16::MAX, "{top} {bottom}");
        assert_eq!(look([0.0, 20.0, 0.0], [0.0, 10.0, 0.0]), None, "from outside");
        assert_eq!(look([0.0, 0.0, 0.0], [0.0, -10.0, 0.0]), None, "behind the camera");
        assert_eq!(look([0.0, 0.0, 0.0], [10.0, 1.0, 0.0]), None, "off the screen");
    }

    #[test]
    fn an_opening_beside_the_camera_covers_that_side() {
        let [left, top, right, bottom] = look([0.0, 9.9, 0.0], [10.0, 9.9, 0.0]).expect("in view");
        assert_eq!([left, top, bottom], [0, 0, u16::MAX]);
        assert!(right < u16::MAX / 2, "{right}");
    }

    #[test]
    fn a_unit_two_doorways_away_shows_only_where_both_open() {
        let mvp = FlyCamera::looking_at_with_up([0.0, 0.0, 0.0], [0.0, 10.0, 0.0], true).mvp(1.0);
        let door = |aside: i32, deep: i32| Doorway {
            faces: DOOR.iter().map(|face| face.map(|[x, y, z]| [x + aside, y + deep, z])).collect(),
            ..Doorway::default()
        };
        let part = |doors| {
            let place = [Place { name: "far".into(), shift: [0; 3], doors }];
            seen(&place, &mvp, &SceneTransform::identity(), Sight::Free).first().map(|(_, part)| *part)
        };
        let near = part(vec![door(0, 0)]).expect("seen");
        let far = part(vec![door(0, 0), door(0, 10)]).expect("seen through both");
        assert!(far[0] > near[0] && far[2] < near[2], "{far:?} inside {near:?}");
        assert_eq!(part(vec![door(0, 0), door(30, 10)]), None, "hidden by the first wall");

        let aside = [Place { name: "far".into(), shift: [0; 3], doors: vec![Doorway { number: 7, ..door(30, 0) }] }];
        let sees = |sight| seen(&aside, &mvp, &SceneTransform::identity(), sight).first().map(|(_, part)| *part);
        assert_eq!(sees(Sight::Behind(6)), None);
        assert_eq!(sees(Sight::Behind(7)), Some(super::WHOLE_SCREEN), "the camera is in there");
    }
}
