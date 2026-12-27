//! The levels joined to the open one by doors, shown where they lie around it.
//!
//! They are as they were last saved and only to look at: a double click opens
//! one, and the camera stays where it is.

use std::collections::BTreeMap;
use std::rc::Rc;

use egui::{DragValue, RichText, Ui};

use super::panels::ACCENT;
use super::pick::Ray;
use super::view::{View, solid};
use super::{Editor, Leave};
use crate::engine::doorway::Doorway;
use crate::engine::region::{self, Known, Place};
use crate::engine::scene::SourceMesh;
use crate::level;
use crate::level_edit::{self, Experience};
use crate::loose::{DEMO_PREFIX, LOST_PREFIX};
use crate::object::ModelResolver;

/// How many doors away a level can be shown.
const FARTHEST: usize = 5;

/// A level around the open one.
struct Unit {
    doors: Vec<Doorway>,
    /// Its room and its objects in one mesh.
    mesh: Rc<SourceMesh>,
}

pub(super) struct Nearby {
    on: bool,
    /// How many doors away.
    depth: usize,
    /// Those read so far. One that cannot be read is `None`.
    units: BTreeMap<String, Option<Unit>>,
    pub(super) places: Vec<Place>,
    /// More are still to be read.
    pub(super) reading: bool,
    /// The one under the pointer.
    pub(super) hovered: Option<usize>,
    /// Where to look from and at once this level is open.
    stay: Option<(String, [[f32; 3]; 2])>,
}

impl Default for Nearby {
    fn default() -> Self {
        Self { on: true, depth: 2, units: BTreeMap::new(), places: Vec::new(), reading: false, hovered: None, stay: None }
    }
}

/// The set a name belongs to, and the name that doors use.
fn split(unit: &str) -> (&str, &str) {
    let set = [LOST_PREFIX, DEMO_PREFIX].into_iter().find(|prefix| unit.starts_with(prefix)).unwrap_or("");
    (set, &unit[set.len()..])
}

/// The sides of an opening, without those that two of its faces share.
pub(super) fn rim(faces: &[[[i32; 3]; 3]]) -> Vec<[[i32; 3]; 2]> {
    let sides = || faces.iter().flat_map(|[a, b, c]| [[*a, *b], [*b, *c], [*c, *a]]);
    sides().filter(|&[a, b]| sides().filter(|side| *side == [a, b] || *side == [b, a]).count() == 1).collect()
}

/// Put `part` at `place` in `whole`.
fn join(whole: &mut SourceMesh, part: &SourceMesh, place: [f32; 3]) {
    let (first, pages) = (whole.positions.len() as u32, whole.pages.len() as u16);
    whole.positions.extend(part.positions.iter().map(|point| -> [f32; 3] { std::array::from_fn(|axis| point[axis] + place[axis]) }));
    whole.uvs.extend(&part.uvs);
    whole.room = part.room;
    whole.indices.extend(part.indices.iter().map(|index| index + first));
    // 0 and 1 are no page.
    whole.material_indices.extend(part.material_indices.iter().map(|&material| if material > 1 { material + pages } else { material }));
    whole.pages.extend(&part.pages);
}

fn read(bytes: Vec<u8>, models: &mut ModelResolver) -> Option<Unit> {
    let (_, objects, _, _, doors) = level::unit_world(&bytes).ok()?;
    let mut mesh = level::unit_room_mesh(bytes).map(SourceMesh::from_room).ok()?;
    for object in &objects.objects {
        if let Some((model, place)) = solid(object, models) {
            join(&mut mesh, &model, place);
        }
    }
    Some(Unit { doors, mesh: Rc::new(mesh) })
}

impl Nearby {
    /// A box named `name`, 200 units to the east, behind one door.
    #[cfg(test)]
    pub(super) fn with_a_box(name: &str) -> (Self, Doorway) {
        let door = Doorway { target: name.into(), target_number: 1, number: 1, corner: [200, 0, 0], ..Doorway::default() };
        let back = Doorway { corner: [0; 3], ..door.clone() };
        let unit = Unit { doors: vec![back], mesh: Rc::new(super::view::marker()) };
        (Self { units: BTreeMap::from([(name.into(), Some(unit))]), ..Self::default() }, door)
    }

    /// The level was changed on disk.
    pub(super) fn forget(&mut self, unit: &str) {
        self.units.remove(&unit.to_ascii_lowercase());
    }

    /// The shape of every place and where it lies.
    fn shapes(&self) -> Vec<(Rc<SourceMesh>, [i32; 3])> {
        let shape = |place: &Place| Some((self.units.get(&place.name)?.as_ref()?.mesh.clone(), place.shift));
        self.places.iter().filter_map(shape).collect()
    }
}

impl Editor {
    /// Bring the levels around up to date. One is read at a time, the nearest
    /// first, so the window goes on.
    pub(super) fn look_around(&mut self) {
        let Some(open) = &mut self.open else { return };
        let (set, name) = split(&open.level.unit);
        let depth = if self.nearby.on { self.nearby.depth } else { 0 };
        let units = &self.nearby.units;
        let (mut places, missing) = region::around(name, &self.side.doors, depth, true, |target| {
            match units.get(&format!("{set}{target}")) {
                Some(Some(unit)) => Known::Loaded(&unit.doors),
                Some(None) => Known::Missing,
                None => Known::Unknown,
            }
        });
        places.iter_mut().for_each(|place| place.name.insert_str(0, set));
        if self.nearby.places != places || open.view.beside_count() != places.len() {
            self.nearby.places = places;
            self.nearby.hovered = None;
            open.view.set_beside(self.nearby.shapes());
            self.again = true;
        }
        self.nearby.reading = missing.is_some();
        if let Some((name, _)) = missing {
            let name = format!("{set}{name}");
            let experience = Experience::load(&self.options.folder).ok();
            let source = level_edit::resolve(&self.options.dat, &name, experience.as_ref());
            let bytes = source.and_then(|source| source.bytes(&self.options.dat).ok());
            let unit = bytes.and_then(|bytes| read(bytes, &mut self.models));
            self.nearby.units.insert(name, unit);
            self.again = true;
        }
    }

    /// Go to one of the levels around.
    pub(super) fn go_beside(&mut self, place: usize, keep_camera: bool) {
        let (Some(open), Some(place)) = (&self.open, self.nearby.places.get(place)) else { return };
        let there = |point: [f32; 3]| std::array::from_fn(|axis| point[axis] - place.shift[axis] as f32);
        let eye = open.view.eye();
        let ahead = open.view.ray([0.0; 2]).filter(|_| keep_camera).map(|ray| Ray { from: eye, ..ray }.at(1.0));
        self.nearby.stay = ahead.map(|ahead| (place.name.clone(), [there(eye), there(ahead)]));
        self.ask(Leave::Open(place.name.clone()));
    }

    /// A level was opened: the camera stays when it came from beside it.
    pub(super) fn stay(&mut self) {
        let Some(open) = &mut self.open else { return };
        if let Some((_, [eye, ahead])) = self.nearby.stay.take().filter(|(unit, _)| *unit == open.level.unit) {
            open.view.look_from(eye, ahead);
        }
    }

    /// The place under the pointer, unless the open level is in front of it.
    pub(super) fn beside(view: &View, ray: &Ray) -> Option<usize> {
        let (place, distance) = view.hit_beside(ray)?;
        view.hit(ray).is_none_or(|(_, own)| distance < own).then_some(place)
    }

    /// The switch in the bar.
    pub(super) fn nearby_switch(&mut self, ui: &mut Ui) {
        if self.nearby.on {
            ui.add(DragValue::new(&mut self.nearby.depth).range(1..=FARTHEST).speed(0.03).suffix(" puertas"))
                .on_hover_text("Hasta cuántas puertas de distancia");
        }
        ui.toggle_value(&mut self.nearby.on, "Conectados").on_hover_text("Muestra los niveles que se unen a este por sus puertas");
    }

    /// The names of the levels around, to open one.
    pub(super) fn nearby_list(&mut self, ui: &mut Ui) {
        if self.nearby.places.is_empty() && !self.nearby.reading {
            return;
        }
        let mut chosen = None;
        egui::CollapsingHeader::new(format!("Conectados ({})", self.nearby.places.len())).id_salt("nearby").default_open(true).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (index, place) in self.nearby.places.iter().enumerate() {
                    let name = RichText::new(split(&place.name).1);
                    let name = if self.nearby.hovered == Some(index) { name.color(ACCENT) } else { name };
                    let hint = match place.doors.len() {
                        1 => "Al otro lado de una puerta".to_string(),
                        doors => format!("A {doors} puertas"),
                    };
                    if ui.small_button(name).on_hover_text(hint).clicked() {
                        chosen = Some(index);
                    }
                }
                if self.nearby.reading {
                    ui.spinner();
                }
            });
        });
        ui.separator();
        if let Some(place) = chosen {
            self.go_beside(place, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SourceMesh, join, rim, split};

    #[test]
    fn a_level_becomes_one_mesh() {
        let part = |page: u16| SourceMesh {
            positions: vec![[1.0, 0.0, 0.0]; 3],
            uvs: vec![[0; 2]; 3],
            indices: vec![0, 1, 2],
            material_indices: vec![1, 2, 2],
            pages: vec![page],
            ..SourceMesh::default()
        };
        let mut whole = part(7);
        join(&mut whole, &part(9), [10.0, 0.0, 5.0]);
        assert_eq!((whole.positions[0], whole.positions[3]), ([1.0, 0.0, 0.0], [11.0, 0.0, 5.0]));
        assert_eq!(whole.indices, [0, 1, 2, 3, 4, 5]);
        assert_eq!((whole.material_indices, whole.pages), (vec![1, 2, 2, 1, 3, 3], vec![7, 9]));
    }

    #[test]
    fn the_rim_of_an_opening_has_no_diagonal() {
        let [a, b, c, d] = [[0, 0, 0], [9, 0, 0], [9, 0, 9], [0, 0, 9]];
        assert_eq!(rim(&[[a, b, c], [c, d, a]]), [[a, b], [b, c], [c, d], [d, a]]);
    }

    #[test]
    fn a_level_of_a_set_is_joined_to_its_own_set() {
        assert_eq!(split("e3:city1"), ("e3:", "city1"));
        assert_eq!(split("city1"), ("", "city1"));
    }
}
