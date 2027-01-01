//! Draws the title, the menus and the pause with the original's pictures and letters
//! (`docs/notes/menus.md`). Nothing of them is kept here: they are read from
//! the game's folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{Color32, ColorImage, FontId, Mesh, Pos2, Rect, Shape, TextureHandle, TextureOptions, pos2, vec2};

use crate::dds::{self, LoadedTexture};
use crate::engine::backend_wgpu::WgpuBackend;
use crate::engine::cutscene;
use crate::engine::display;
use crate::engine::letters::{Cut, Letters};
use crate::engine::glyph_display::Counter;
use crate::engine::spiral::Spiral;
use crate::engine::subtitles::{Layer, fonts};
use crate::engine::title::{FACES, Look, Page, Title};

/// The pictures of the menus are this wide for each line.
const WIDE: f32 = 16.0 / 9.0;
/// The menus are laid out on 512 by 240 points. Theirs are narrower than high;
/// those of the faces and of the words with serifs are square.
pub(super) const LINES: f32 = 240.0;
pub(super) const MIDDLE: f32 = 256.0;
const NARROW: f32 = 292.0 / 512.0;
/// The letters' sheets are 256 units wide.
pub(super) const SHEET: f32 = 256.0;

/// The middle, the top and the width of the menus, in the frame of the picture
/// and over a game.
const MENU: [f32; 3] = [121.0, 30.0, 190.0];
const PAUSE: [f32; 3] = [MIDDLE, 60.0, 256.0];
/// The page of the keys: its top, the left of its names, the right of its keys,
/// their size, and their base line in a line of the menu.
const KEYS: [f32; 5] = [32.0, 56.0, 370.0, 0.6, 11.0];
/// The panel behind it, to each side of the middle.
const KEYS_PANEL: f32 = 220.0;
/// In Spanish the main menu begins this much higher.
const SPANISH: f32 = 2.0;
/// The height of a line, and what is between two items.
const LINE: f32 = 14.0;
const GAP: f32 = 2.0;

/// Where the title's words go: their middle and the two base lines.
const PRESS: [[f32; 2]; 2] = [[325.0, 153.0], [325.0, 165.0]];
/// The only line, with a pad.
const PRESS_PAD: [f32; 2] = [325.0, 158.0];
const PRESS_SIZE: f32 = 0.48;
/// In French.
const PRESS_SMALL: f32 = 0.35;
const PROMPT: [f32; 2] = [MIDDLE, 224.0];
const PROMPT_SIZE: f32 = 0.45;
/// The strip behind a line of serif letters: up from the base line, its height,
/// how far it fades out and how far its corners do.
const STRIP: [f32; 4] = [16.0, 20.0, 5.0, 3.53];

/// The height of the window's own letters, for size 1.
const OTHER: f32 = 18.0;
/// The panel behind a pause goes past its text by this much, across and up.
const PANEL: [f32; 2] = [12.0, 5.0];
/// How far down its edge begins, column by column from each side.
const ROUND: [f32; 16] = [40.0, 30.0, 20.0, 15.0, 10.0, 8.0, 6.0, 5.0, 4.0, 3.0, 2.0, 2.0, 1.0, 1.0, 1.0, 0.0];

/// Place and size on the screen, then the first picture and the size of all in
/// the sheet, which has 2048 units a side.
const FACE: [([f32; 4], [f32; 4]); FACES] = [
    ([243.3, 49.0, 30.0, 48.0], [0.0, 0.0, 143.0, 224.0]),
    ([263.3, 97.0, 30.0, 48.0], [1144.0, 0.0, 143.0, 224.0]),
    ([266.4, 156.0, 30.0, 48.0], [286.0, 224.0, 143.0, 224.0]),
    ([299.47, 49.0, 30.0, 48.0], [1430.0, 224.0, 143.0, 224.0]),
    ([309.4, 120.0, 30.0, 48.0], [572.0, 448.0, 143.0, 224.0]),
    ([351.3, 14.0, 40.0, 64.0], [0.0, 896.0, 188.0, 296.0]),
    ([335.2, 78.0, 30.0, 48.0], [1716.0, 448.0, 143.0, 224.0]),
    ([345.83, 150.0, 30.0, 48.0], [858.0, 672.0, 143.0, 224.0]),
];
const FACE_SHEET: f32 = 2048.0;
/// The pictures of a face have this much between them.
const FACE_EDGE: f32 = 4.0;

/// The part of the window with the picture, and its points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub(super) area: Rect,
    /// Pixels in a line of the screen.
    pub(super) line: f32,
}

impl Place {
    pub(super) fn of([width, height]: [f32; 2]) -> Self {
        let size = if width / height > WIDE { vec2(height * WIDE, height) } else { vec2(width, width / WIDE) };
        Self { area: Rect::from_center_size(pos2(width / 2.0, height / 2.0), size), line: size.y / LINES }
    }

    pub(super) fn square(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.area.center().x + (x - MIDDLE) * self.line, self.area.top() + y * self.line)
    }

    pub(super) fn narrow(&self, x: f32, y: f32) -> Pos2 {
        self.square(MIDDLE + (x - MIDDLE) * NARROW, y)
    }
}

/// The picture of a face in the sheet: after the last of a row comes the next.
fn face_picture(first: [f32; 4], frame: usize) -> Rect {
    let [x, y, width, height] = first;
    let row = (FACE_SHEET / width) as usize;
    let at = (x / width) as usize + frame + 1;
    let corner = pos2((at % row) as f32 * width, y + (at / row) as f32 * height);
    Rect::from_min_size(corner, vec2(width, height)).shrink(FACE_EDGE).scale_from_origin(1.0 / FACE_SHEET)
}

pub(super) trait FromOrigin {
    fn scale_from_origin(self, by: f32) -> Self;
}

impl FromOrigin for Rect {
    fn scale_from_origin(self, by: f32) -> Self {
        Rect::from_min_max((self.min.to_vec2() * by).to_pos2(), (self.max.to_vec2() * by).to_pos2())
    }
}

/// The words of `text` in lines no wider than `wide`.
pub(super) fn wrapped(text: &str, wide: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for part in text.split('\n') {
        let mut line = String::new();
        for word in part.split(' ') {
            let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if line.is_empty() || measure(&longer) <= wide {
                line = longer;
            } else {
                lines.push(std::mem::replace(&mut line, word.to_string()));
            }
        }
        lines.push(line);
    }
    lines
}

fn colour(look: Look) -> Color32 {
    let [r, g, b] = match look {
        Look::Heading => [88, 88, 104],
        Look::Chosen => [128, 128, 128],
        Look::Plain => [64, 64, 64],
        Look::Grey => [16, 16, 24],
    };
    Color32::from_rgb(2 * r - 1, 2 * g - 1, 2 * b - 1)
}

pub struct TitleView {
    ctx: egui::Context,
    painter: egui_wgpu::Renderer,
    letters: Letters,
    game: PathBuf,
    pictures: HashMap<String, Option<TextureHandle>>,
}

impl TitleView {
    pub fn new(backend: &WgpuBackend, bigfile: &Path) -> Self {
        let game = bigfile.parent().unwrap_or(Path::new(".")).to_path_buf();
        let ctx = egui::Context::default();
        if let Some(fonts) = fonts(cutscene::language()) {
            ctx.set_fonts(fonts);
        }
        Self {
            ctx,
            painter: egui_wgpu::Renderer::new(backend.device(), backend.format(), egui_wgpu::RendererOptions::default()),
            letters: std::fs::read(game.join("sr1.dll")).map(|module| Letters::of(&module)).unwrap_or_default(),
            game,
            pictures: HashMap::new(),
        }
    }

    /// A picture of the game, read once.
    pub(super) fn picture(&mut self, name: &str) -> Option<TextureHandle> {
        if !self.pictures.contains_key(name) {
            let image = dds::load_texture(self.game.join(name)).ok().map(|texture| match texture {
                LoadedTexture::Rgba8(image) => image,
                LoadedTexture::Bc7(blocks) => dds::decode_bc7_to_rgba8(&blocks),
            });
            let texture = image.map(|image| {
                let pixels = ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.rgba8);
                self.ctx.load_texture(name, pixels, TextureOptions::LINEAR)
            });
            self.pictures.insert(name.to_string(), texture);
        }
        self.pictures[name].clone()
    }

    fn image(&mut self, shapes: &mut Vec<Shape>, name: &str, to: Rect, from: Rect) {
        if let Some(texture) = self.picture(name) {
            shapes.push(Shape::image(texture.id(), to, from, Color32::WHITE));
        }
    }

    /// Cuts of the letter sheets with their pen at `at`.
    fn cuts(&mut self, shapes: &mut Vec<Shape>, first_sheet: usize, cuts: &[Cut], at: Pos2, unit: [f32; 2], colour: Color32) {
        for cut in cuts {
            let Some(texture) = self.picture(&format!("TEX/FONT{}.DDS", first_sheet + cut.sheet)) else { continue };
            let from = Rect::from_min_size(Pos2::from(cut.from), cut.part.into()).scale_from_origin(1.0 / SHEET);
            let mut picture = from;
            if cut.mirrored[0] {
                (picture.min.x, picture.max.x) = (from.max.x, from.min.x);
            }
            if cut.mirrored[1] {
                (picture.min.y, picture.max.y) = (from.max.y, from.min.y);
            }
            let to = at + vec2(cut.to[0] * unit[0], cut.to[1] * unit[1]);
            let to = Rect::from_min_size(to, vec2(cut.size[0] * unit[0], cut.size[1] * unit[1]));
            let mut mesh = Mesh::with_texture(texture.id());
            mesh.add_rect_with_uv(to, picture, colour);
            shapes.push(Shape::mesh(mesh));
        }
    }

    /// Letters that the game's sheets do not have.
    fn other(&self, shapes: &mut Vec<Shape>, painter: &egui::Painter, text: &str, middle: Pos2, high: f32, colour: Color32) {
        let lines = painter.layout_no_wrap(text.to_string(), FontId::proportional(high), colour);
        shapes.push(Shape::galley(middle - vec2(lines.size().x / 2.0, lines.size().y), lines, colour));
    }

    /// How wide `text` is in serif letters.
    pub(super) fn width(&self, text: &str, size: f32) -> f32 {
        let serif = &self.letters.serif;
        // Other letters are about as wide as high.
        if serif.writes(text) { serif.lay(text).1 * size } else { text.chars().count() as f32 * OTHER * size }
    }

    /// A line of serif letters around `middle`, on a dark strip or not.
    pub(super) fn serif(&mut self, shapes: &mut Vec<Shape>, painter: &egui::Painter, place: Place, text: &str, middle: [f32; 2], size: f32, colour: Color32, strip: bool) {
        if !self.letters.serif.writes(text) {
            let at = place.square(middle[0], middle[1]);
            // `<joy-a>` is `[joy-a]` there.
            let text = text.replace('<', "[").replace('>', "]");
            return self.other(shapes, painter, &text, at, OTHER * size * place.line, colour);
        }
        let (cuts, wide) = self.letters.serif.lay(text);
        let left = middle[0] - wide * size / 2.0;
        if strip {
            let top = middle[1] - STRIP[0] * size;
            shapes.push(dark_strip(place, [left, top, wide * size, STRIP[1] * size]));
        }
        self.cuts(shapes, 1, &cuts, place.square(left, middle[1]), [size * place.line; 2], colour);
    }

    /// Letters of the menus with their upper left corner at `at`.
    pub(super) fn gothic(&mut self, shapes: &mut Vec<Shape>, painter: &egui::Painter, text: &str, at: Pos2, place: Place, colour: Color32) {
        if self.letters.gothic.writes(text) {
            let (cuts, _) = self.letters.gothic.lay(text);
            self.cuts(shapes, 0, &cuts, at, [place.line * NARROW, place.line], colour);
        } else {
            let lines = painter.layout_no_wrap(text.to_string(), FontId::proportional(11.0 * place.line), colour);
            shapes.push(Shape::galley(at, lines, colour));
        }
    }

    /// The lines of a menu from its top down. Its left, top, right and bottom.
    fn menu(&mut self, shapes: &mut Vec<Shape>, painter: &egui::Painter, place: Place, lines: &[(String, Look)], [middle, top, width]: [f32; 3]) -> [f32; 4] {
        let mut y = top;
        let (mut half, mut bottom) = (0.0f32, top);
        for (text, look) in lines {
            let ours = self.letters.gothic.writes(&text.replace('\n', " "));
            let gothic = &self.letters.gothic;
            let parts = wrapped(text, width, |line| if ours { gothic.lay(line).1 } else { 0.0 });
            for part in parts {
                if ours {
                    let (cuts, wide) = self.letters.gothic.lay(&part);
                    half = half.max(wide / 2.0);
                    let at = place.narrow(middle - (wide / 2.0).floor(), y);
                    self.cuts(shapes, 0, &cuts, at, [place.line * NARROW, place.line], colour(*look));
                } else {
                    half = half.max(part.chars().count() as f32 * LINE / 2.0);
                    self.other(shapes, painter, &part, place.narrow(middle, y + LINE), 11.0 * place.line, colour(*look));
                }
                y += LINE;
            }
            bottom = y;
            y += GAP + if *look == Look::Heading { LINE / 2.0 } else { 0.0 };
        }
        [middle - half, top, middle + half, bottom]
    }

    /// The page of the keys: the names at the left and the keys at the right.
    fn keys(&mut self, title: &Title, painter: &egui::Painter, place: Place) -> Vec<Shape> {
        let [top, left, right, size, base] = KEYS;
        let mut lines = Vec::new();
        let mut y = top;
        for ((text, look), key) in title.shown().into_iter().zip(title.shown_keys()) {
            let wide = self.letters.gothic.lay(&text).1;
            let middle = if key.is_some() { left + (wide / 2.0).floor() } else { MIDDLE };
            let edges = self.menu(&mut lines, painter, place, &[(text, look)], [middle, y, 400.0]);
            if let Some(key) = key {
                let middle = [right - self.width(&key, size) / 2.0, y + base];
                let light = if look == Look::Chosen { 255 } else { 127 };
                self.serif(&mut lines, painter, place, &key, middle, size, Color32::from_gray(light), false);
            }
            y = edges[3] + GAP + if look == Look::Heading { LINE / 2.0 } else { 0.0 };
        }
        let mut shapes = vec![panel(place, [MIDDLE - KEYS_PANEL + PANEL[0], top, MIDDLE + KEYS_PANEL - PANEL[0], y - GAP])];
        shapes.append(&mut lines);
        shapes
    }

    fn shapes(&mut self, title: &Title, painter: &egui::Painter, place: Place) -> Vec<Shape> {
        let mut shapes = Vec::new();
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if title.page() == Page::Title {
            self.image(&mut shapes, "PIX/TITLE1_HD.DDS", place.area, whole);
            let [r, g, b] = title.pulse();
            let lines = title.press_line();
            let places = if lines.len() == 1 { [PRESS_PAD; 2] } else { PRESS };
            for (text, at) in lines.iter().zip(places) {
                let size = if cutscene::language() == "FR" { PRESS_SMALL } else { PRESS_SIZE };
                self.serif(&mut shapes, painter, place, text, at, size, Color32::from_rgb(r, g, b), false);
            }
            return shapes;
        }
        if matches!(title.page(), Page::Keys | Page::Pad) {
            if !title.over_game() {
                self.image(&mut shapes, "PIX/BIG_BKGDMENU_HD.DDS", place.area, whole);
            }
            shapes.extend(self.keys(title, painter, place));
            self.serif(&mut shapes, painter, place, &title.prompt(), PROMPT, PROMPT_SIZE, Color32::from_gray(255), true);
            return shapes;
        }
        if title.over_game() {
            let mut lines = Vec::new();
            let edges = self.menu(&mut lines, painter, place, &title.shown(), PAUSE);
            shapes.push(panel(place, edges));
            shapes.append(&mut lines);
            self.serif(&mut shapes, painter, place, &title.prompt(), PROMPT, PROMPT_SIZE, Color32::from_gray(255), true);
            return shapes;
        }
        self.image(&mut shapes, "PIX/BKGDMENU_HD.DDS", place.area, whole);
        for (([x, y, width, height], first), frame) in FACE.into_iter().zip(title.faces()) {
            if let Some(frame) = frame {
                let to = Rect::from_min_max(place.square(x, y), place.square(x + width, y + height));
                self.image(&mut shapes, "PIX/FACES_HD.DDS", to, face_picture(first, frame));
            }
        }
        let higher = if title.page() == Page::Main && cutscene::language() == "ES" { SPANISH } else { 0.0 };
        self.menu(&mut shapes, painter, place, &title.shown(), [MENU[0], MENU[1] - higher, MENU[2]]);
        self.serif(&mut shapes, painter, place, &title.prompt(), PROMPT, PROMPT_SIZE, Color32::from_gray(255), true);
        shapes
    }

    /// Lay the menu out for a window. Over a game, its health stays.
    pub fn show<'a>(&'a mut self, backend: &WgpuBackend, title: &Title, health: Option<&Spiral>, energy: Option<&Counter>, size: [u32; 2]) -> Layer<'a> {
        self.lay(backend, size, |view, painter, whole| {
            let mut shapes = health.map_or_else(Vec::new, |spiral| display::health(spiral, whole, 0.0));
            if let Some(energy) = energy {
                view.draw_energy(&mut shapes, painter, whole, energy, 0.0);
            }
            let place = Place::of(size.map(|side| side as f32));
            shapes.extend(view.shapes(title, painter, place));
            shapes
        })
    }

    /// What `draw` makes for a window of `size` pixels.
    pub(super) fn lay<'a>(&'a mut self, backend: &WgpuBackend, size: [u32; 2], draw: impl Fn(&mut Self, &egui::Painter, Place) -> Vec<Shape>) -> Layer<'a> {
        let sides = size.map(|side| side as f32);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, sides.into())), ..Default::default() };
        let ctx = self.ctx.clone();
        let output = ctx.run_ui(input, |ui| {
            let painter = ui.painter().with_clip_rect(Rect::EVERYTHING);
            let shapes = draw(self, &painter, display::whole(sides));
            painter.extend(shapes);
        });
        Layer::of(&mut self.painter, &self.ctx, backend, output, size)
    }
}

/// The dark panel with round corners behind a pause.
fn panel(place: Place, [left, top, right, bottom]: [f32; 4]) -> Shape {
    // The original darkens the picture by half, twice.
    let dark = Color32::from_black_alpha(192);
    let first = ROUND.iter().position(|down| 2.0 * down <= bottom - top).unwrap_or(ROUND.len() - 1);
    let (left, top, right, bottom) = (left - PANEL[0], top - PANEL[1], right + PANEL[0], bottom + PANEL[1]);
    let mut mesh = Mesh::default();
    let columns = (first..ROUND.len()).map(|at| (left + at as f32, ROUND[at]));
    let columns = columns.chain((first..ROUND.len()).rev().map(|at| (right - at as f32, ROUND[at])));
    for (x, down) in columns {
        let last = mesh.vertices.len() as u32;
        mesh.colored_vertex(place.narrow(x, top + down), dark);
        mesh.colored_vertex(place.narrow(x, bottom - down), dark);
        if last > 0 {
            mesh.add_triangle(last - 2, last - 1, last);
            mesh.add_triangle(last - 1, last, last + 1);
        }
    }
    Shape::mesh(mesh)
}

/// A dark strip that fades out on every side.
pub(super) fn dark_strip(place: Place, [x, y, width, height]: [f32; 4]) -> Shape {
    let [_, _, far, corner] = STRIP;
    let dark = Color32::from_black_alpha(128);
    let mut mesh = Mesh::default();
    let (right, foot) = (x + width, y + height);
    let edges = [(x, y), (right, y), (right, foot), (x, foot)];
    edges.iter().for_each(|&(x, y)| mesh.colored_vertex(place.square(x, y), dark));
    let round = [
        (x, y - far), (right, y - far), (right + corner, y - corner), (right + far, y), (right + far, foot), (right + corner, foot + corner),
        (right, foot + far), (x, foot + far), (x - corner, foot + corner), (x - far, foot), (x - far, y), (x - corner, y - corner),
    ];
    round.iter().for_each(|&(x, y)| mesh.colored_vertex(place.square(x, y), Color32::TRANSPARENT));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    // Each side has two points outside, each corner fans over three.
    for side in 0..4u32 {
        let (first, next) = (side, (side + 1) % 4);
        let out = |at: u32| 4 + (3 * side + at) % 12;
        mesh.add_triangle(first, out(0), out(1));
        mesh.add_triangle(first, out(1), next);
        mesh.add_triangle(next, out(1), out(2));
        mesh.add_triangle(next, out(2), out(3));
    }
    Shape::mesh(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_goes_where_the_frame_of_the_picture_is() {
        let place = Place::of([1920.0, 1080.0]);
        assert_eq!((place.area.width(), place.line), (1920.0, 4.5));
        let middle = place.narrow(MENU[0], 0.0).x / 1920.0;
        assert!((0.31..0.33).contains(&middle), "{middle}");
        let press = place.square(PRESS[0][0], 0.0).x / 1920.0;
        assert!((0.65..0.67).contains(&press), "{press}");
        let square = Place::of([800.0, 600.0]);
        assert_eq!((square.area.top(), square.area.height()), (75.0, 450.0), "a squarer window has bars");
    }

    #[test]
    fn the_pictures_of_a_face_follow_one_another_by_rows() {
        let corner = |face: usize, frame: usize| (face_picture(FACE[face].1, frame).min.to_vec2() * FACE_SHEET - vec2(4.0, 4.0)).round();
        assert_eq!(corner(0, 0), vec2(143.0, 0.0));
        assert_eq!(corner(1, 5), vec2(0.0, 224.0));
        assert_eq!(corner(5, 9), vec2(0.0, 1192.0));
    }

    #[test]
    fn words_go_to_the_next_line_when_they_do_not_fit() {
        let lines = wrapped("one two three\nfour", 7.0, |line| line.len() as f32);
        assert_eq!(lines, ["one two", "three", "four"]);
    }

    #[test]
    fn the_panel_is_round_and_a_low_one_less_so() {
        let place = Place::of([427.0, 240.0]);
        let columns = |bottom: f32| {
            let Shape::Mesh(mesh) = panel(place, [200.0, 60.0, 300.0, bottom]) else { panic!("a mesh") };
            mesh.vertices.len() / 2
        };
        assert_eq!((columns(160.0), columns(74.0)), (32, 20));
    }

    #[test]
    fn the_strip_is_whole() {
        let place = Place::of([512.0, 288.0]);
        let Shape::Mesh(mesh) = dark_strip(place, [0.0, 0.0, 10.0, 5.0]) else { panic!("a mesh") };
        assert_eq!((mesh.vertices.len(), mesh.indices.len()), (16, 3 * 18));
    }
}
