//! Walls, corridors and other parts of rooms: choosing them, copying them from
//! any level, putting them in this one, and opening gaps.

use std::collections::BTreeSet;

use egui::{Button, DragValue, RichText, ScrollArea, Ui};

use super::document::Document;
use super::panels::{ACCENT, WARM};
use super::view::View;
use super::{Editor, Held};
use crate::engine::scene::SourceMesh;
use crate::level;
use crate::level_edit::{Change, Faces, Placing};

const HOW: &str = "1. Abre el nivel que tiene la pared o el pasillo que quieres; vale cualquiera de la lista.
2. Haz clic en él y pulsa «Ampliar» o «Superficie» hasta tener todo el trozo.
3. Ctrl+C.
4. Vuelve a tu nivel. Si va a unirse a una pared, elígela y pulsa «Borrar» para abrir el hueco.
5. Ctrl+V y clic donde va. Encaja solo con la esquina más cercana.";

/// A part of a level, ready to be put in another.
pub struct Clip {
    unit: String,
    faces: Faces,
    facing: i16,
    /// Its corners as they are in that level, and how it looks.
    corners: Vec<[i16; 3]>,
    mesh: SourceMesh,
}

/// The change that put a piece here, and what that says.
pub(super) struct Piece {
    change: usize,
    unit: String,
    faces: Faces,
    position: [i16; 3],
    facing: i16,
}

impl Clip {
    fn new(level: &Document, unit: String, faces: Faces, facing: i16) -> Result<Self, String> {
        let bytes = level.shipped(&unit)?;
        let text = |error: level::LevelError| error.to_string();
        let numbers = level::drawn_faces(&bytes).map_err(text)?;
        let room = SourceMesh::from_room(level::unit_room_mesh(bytes).map_err(text)?);
        let chosen: BTreeSet<usize> = faces.iter().collect();
        let mut mesh = SourceMesh { pages: room.pages.clone(), room: true, ..SourceMesh::default() };
        for (face, _) in numbers.iter().enumerate().filter(|(_, (number, _))| chosen.contains(number)) {
            for &corner in &room.indices[face * 3..face * 3 + 3] {
                let corner = corner as usize;
                mesh.indices.push(mesh.positions.len() as u32);
                mesh.positions.push(room.positions[corner]);
                mesh.uvs.push(room.uvs[corner]);
                mesh.material_indices.push(room.material_indices[corner]);
            }
        }
        let corners = mesh.positions.iter().map(|corner| corner.map(|value| value as i16)).collect();
        Ok(Self { unit, faces, facing, corners, mesh })
    }

    /// Its corners when it stands at a place.
    fn placed(&self, place: [i16; 3]) -> Vec<[f32; 3]> {
        let placing = Placing::new(&self.corners, place, self.facing);
        self.corners.iter().filter_map(|&corner| placing.point(corner)).map(|corner| corner.map(f32::from)).collect()
    }

    /// The place next to `place` where it joins the room.
    pub fn snapped(&self, view: &View, place: [i16; 3]) -> [i16; 3] {
        moved(place, view.snap(&self.placed(place), &BTreeSet::new()))
    }

    /// Show it at a place before it is put there.
    pub fn show(&self, view: &mut View, place: Option<[i16; 3]>) {
        let name = format!("{} {} {}", self.unit, self.faces, self.facing);
        view.show_mesh(place.map(|place| (name.as_str(), place)), |_| {
            let placing = Placing::new(&self.corners, [0; 3], self.facing);
            let positions = self.corners.iter().map(|&corner| placing.point(corner).unwrap_or_default().map(f32::from)).collect();
            SourceMesh { positions, ..self.mesh.clone() }
        });
    }
}

fn moved(place: [i16; 3], step: [f32; 3]) -> [i16; 3] {
    std::array::from_fn(|axis| (f32::from(place[axis]) + step[axis]).round() as i16)
}

/// `lair1`, without the mark of its set.
fn plain(unit: &str) -> &str {
    unit.rsplit(':').next().unwrap_or(unit)
}

impl Editor {
    /// Choose the part of the room that was clicked on. A piece that was added
    /// is chosen whole.
    pub(super) fn choose(&mut self, faces: BTreeSet<usize>, more: bool) {
        let Some(open) = &self.open else { return };
        let piece = faces.first().and_then(|&face| open.level.piece_of(face));
        if more && self.piece.is_none() && piece.is_none() {
            if faces.is_subset(&self.faces) {
                self.faces.retain(|face| !faces.contains(face));
            } else {
                self.faces.extend(faces);
            }
            return;
        }
        match piece {
            Some(piece) => self.choose_piece(piece),
            None => (self.faces, self.piece) = (faces, None),
        }
    }

    fn choose_piece(&mut self, piece: usize) {
        if let Some(open) = &self.open {
            self.faces = open.level.added_faces(piece).collect();
            self.piece = Some(piece);
        }
    }

    fn chosen_piece(&self) -> Option<Piece> {
        let change = self.piece?;
        match self.open.as_ref()?.level.changes().get(change)? {
            Change::Piece { unit, faces, position, facing } => {
                Some(Piece { change, unit: unit.clone(), faces: faces.clone(), position: *position, facing: *facing })
            }
            _ => None,
        }
    }

    /// Undo, for one, can take away what was chosen.
    pub(super) fn check_chosen_faces(&mut self) {
        if let Some(piece) = self.chosen_piece() {
            return self.choose_piece(piece.change);
        }
        self.piece = None;
        if let Some(open) = &self.open {
            self.faces = open.view.drawn(&self.faces);
        }
    }

    /// Whether something was copied.
    pub(super) fn copy_faces(&mut self) -> bool {
        let Some(open) = &self.open else { return false };
        let source = match self.chosen_piece() {
            Some(piece) => Some((piece.unit, piece.faces, piece.facing)),
            None => open.level.copyable(&self.faces).map(|(unit, faces)| (unit, faces, 0)),
        };
        let Some((unit, faces, facing)) = source else {
            self.report(Err("Elige primero qué copiar: haz clic en una pared o en el suelo.".to_string()), "");
            return false;
        };
        let count = faces.iter().count();
        let clip = Clip::new(&open.level, unit, faces, facing);
        let done = clip.map(|clip| self.clip = Some(clip));
        let copied = done.is_ok();
        self.report(done, &format!("{count} caras copiadas. Ahora Ctrl+V, aquí o en otro nivel."));
        copied
    }

    pub(super) fn paste(&mut self) {
        if self.clip.is_none() {
            self.report(Err("No hay nada copiado.".to_string()), "");
        } else if self.open.is_some() {
            (self.pasting, self.adding) = (true, None);
            self.again = true;
        }
    }

    /// Put the copied part at a place and choose it.
    pub(super) fn put_piece(&mut self, place: [i16; 3]) {
        let (Some(open), Some(clip)) = (&mut self.open, &self.clip) else { return };
        let added = open.level.add_piece(&clip.unit, &clip.faces, place, clip.facing);
        if let Ok(piece) = added {
            self.choose_piece(piece);
        }
        self.report(added.map(drop), "Trozo añadido.");
    }

    /// Open a gap, or take away a piece that was added.
    pub(super) fn erase_faces(&mut self) {
        let faces = std::mem::take(&mut self.faces);
        match self.piece.take() {
            Some(piece) => self.change(|level| level.drop_change(piece)),
            None if faces.is_empty() => {}
            None => self.change(|level| level.erase(&faces)),
        }
    }

    /// Turn what is being put, or else the chosen piece.
    pub(super) fn turn_piece(&mut self, by: i16) {
        let turned = |facing: i16| (i32::from(facing) + i32::from(by)).rem_euclid(4096) as i16;
        if let (true, Some(clip)) = (self.pasting, &mut self.clip) {
            clip.facing = turned(clip.facing);
        } else if let Some(piece) = self.chosen_piece() {
            self.change(|level| level.place_piece(piece.change, piece.position, turned(piece.facing), false));
        }
    }

    /// Move the piece that the pointer holds to `target`, or from there to the
    /// nearest corner.
    pub(super) fn drag_piece(&mut self, piece: usize, target: [i16; 3], joined: bool) -> Result<(), String> {
        let Some(open) = &mut self.open else { return Ok(()) };
        let Some(&Change::Piece { position, facing, .. }) = open.level.changes().get(piece) else { return Ok(()) };
        let mut target = target;
        if self.snap {
            let own: BTreeSet<usize> = open.level.added_faces(piece).collect();
            let step: [f32; 3] = std::array::from_fn(|axis| f32::from(target[axis]) - f32::from(position[axis]));
            let corners = open.view.outline(&own).into_iter().flatten();
            let corners: Vec<[f32; 3]> = corners.map(|corner| std::array::from_fn(|axis| corner[axis] + step[axis])).collect();
            target = moved(target, open.view.snap(&corners, &own));
        }
        open.level.place_piece(piece, target, facing, joined)
    }

    /// What the pointer takes hold of on these faces: a piece that was added.
    pub(super) fn piece_under(&self, faces: &BTreeSet<usize>) -> Option<(Held, [i16; 3])> {
        let level = &self.open.as_ref()?.level;
        let piece = level.piece_of(*faces.first()?)?;
        match level.changes()[piece] {
            Change::Piece { position, .. } => Some((Held::Piece(piece), position)),
            _ => None,
        }
    }

    pub(super) fn look_at_faces(&mut self) {
        if let Some(open) = &mut self.open {
            open.view.look_at_faces(&self.faces);
        }
    }

    pub(super) fn geometry(&mut self, ui: &mut Ui) {
        if self.open.is_none() {
            ui.weak("Abre un nivel para ver sus paredes y pasillos.");
            return;
        }
        if let Some(piece) = self.chosen_piece() {
            self.piece_settings(ui, &piece);
        } else if self.faces.is_empty() {
            ui.weak("Haz clic en una pared, el suelo o el techo. Con Mayús eliges varios.");
        } else {
            self.part_settings(ui);
        }
        ui.separator();
        let copied = self.clip.as_ref().map(|clip| (plain(&clip.unit).to_string(), clip.faces.iter().count()));
        ui.horizontal(|ui| {
            let paste = ui.add_enabled(copied.is_some(), Button::new("Pegar").selected(self.pasting)).on_hover_text("Ctrl+V");
            if paste.clicked() {
                if self.pasting { self.pasting = false } else { self.paste() }
            }
            match &copied {
                Some((unit, count)) => ui.label(format!("{count} caras de {unit}")),
                None => ui.weak("Nada copiado"),
            };
        });
        ui.checkbox(&mut self.snap, "Encajar con las esquinas").on_hover_text("Une el trozo a la esquina más cercana de la sala");
        ui.separator();
        egui::CollapsingHeader::new("Cómo traer un pasillo").default_open(true).show(ui, |ui| {
            ui.label(HOW);
        });
        self.pieces(ui);
    }

    fn part_settings(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(format!("{} caras elegidas", self.faces.len())).color(ACCENT).size(16.0));
        let (mut spread, mut none) = (None, false);
        ui.horizontal_wrapped(|ui| {
            for (text, hint, steps, flat) in [
                ("Ampliar", "Añade lo que está al lado", 1, false),
                ("Superficie", "Toda la pared o todo el suelo", usize::MAX, true),
                ("Todo lo unido", "La sala o el pasillo entero", usize::MAX, false),
            ] {
                if ui.button(text).on_hover_text(hint).clicked() {
                    spread = Some((steps, flat));
                }
            }
            none = ui.button("Nada").on_hover_text("Esc").clicked();
        });
        let (mut copy, mut erase) = (false, false);
        ui.horizontal(|ui| {
            copy = ui.button("Copiar").on_hover_text("Ctrl+C").clicked();
            erase = ui.button("Borrar").on_hover_text("Supr: abre un hueco por el que se puede pasar").clicked();
        });
        if let (Some((steps, flat)), Some(open)) = (spread, &self.open) {
            self.faces = open.view.spread(&self.faces, steps, flat);
        }
        if none {
            self.faces.clear();
        }
        if copy {
            self.copy_faces();
        }
        if erase {
            self.erase_faces();
        }
    }

    fn piece_settings(&mut self, ui: &mut Ui, piece: &Piece) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Trozo de {}", plain(&piece.unit))).color(ACCENT).size(16.0));
            ui.weak(format!("{} caras", piece.faces.iter().count()));
        });
        let mut place = piece.position;
        let mut degrees = f32::from(piece.facing).rem_euclid(4096.0) * 360.0 / 4096.0;
        // Whether it changed, and if that goes on with the last step.
        let mut changed = None;
        let mut note = |response: egui::Response| {
            if response.changed() {
                changed = Some(response.dragged() && !response.drag_started());
            }
        };
        ui.horizontal(|ui| {
            for (axis, label) in ["x ", "y ", "z "].into_iter().enumerate() {
                note(ui.add(DragValue::new(&mut place[axis]).prefix(label).speed(8.0)));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Giro");
            note(ui.add(egui::Slider::new(&mut degrees, 0.0..=360.0).suffix("°").fixed_decimals(0)));
        });
        if let Some(joined) = changed {
            let facing = ((degrees * 4096.0 / 360.0).round() as i32).rem_euclid(4096) as i16;
            self.change(|level| level.place_piece(piece.change, place, facing, joined));
        }
        ui.horizontal(|ui| {
            if ui.button("Girar 90°").on_hover_text("R").clicked() {
                self.turn_piece(1024);
            }
            if ui.button("Duplicar").on_hover_text("Ctrl+D").clicked() && self.copy_faces() {
                self.paste();
            }
            if ui.button("Quitar").on_hover_text("Supr").clicked() {
                self.erase_faces();
            }
        });
    }

    /// The pieces that were added to this level.
    fn pieces(&mut self, ui: &mut Ui) {
        let Some(open) = &self.open else { return };
        let name = |(index, change): (usize, &Change)| match change {
            Change::Piece { unit, faces, .. } => Some((index, format!("{} · {} caras", plain(unit), faces.iter().count()))),
            _ => None,
        };
        let pieces: Vec<(usize, String)> = open.level.changes().iter().enumerate().filter_map(name).collect();
        if pieces.is_empty() {
            return;
        }
        ui.strong(format!("Trozos añadidos ({})", pieces.len()));
        let mut chosen = None;
        ScrollArea::vertical().id_salt("pieces").auto_shrink(false).show(ui, |ui| {
            for (index, text) in pieces {
                let response = ui.selectable_label(self.piece == Some(index), text).on_hover_text("Doble clic: ir hasta él");
                if response.clicked() {
                    chosen = Some((index, response.double_clicked()));
                }
            }
        });
        if let Some((piece, go)) = chosen {
            self.choose_piece(piece);
            if go {
                self.look_at_faces();
            }
        }
    }

    /// The bar says so when the level cannot be changed.
    pub(super) fn sample_note(&self, ui: &mut Ui) {
        if self.open.as_ref().is_some_and(|open| open.level.sample) {
            ui.label(RichText::new("Solo muestra").color(WARM)).on_hover_text("Es de la demo: puedes copiar de él, pero no cambiarlo");
        }
    }
}
