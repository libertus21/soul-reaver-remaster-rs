//! What a running game writes and draws over its picture: Raziel's health, the
//! compass, the advice and what the voices say (`docs/notes/player-health.md`
//! §5c, `docs/notes/compass.md`, `docs/notes/advice.md`).

use egui::epaint::Mesh;
use egui::{Color32, Pos2, Rect, Shape, pos2, vec2};

use crate::engine::backend_wgpu::WgpuBackend;
use crate::engine::compass::Compass;
use crate::engine::glyph_display::{Counter, Icon};
use crate::engine::spiral::{self, Colour, Spiral};
use crate::engine::subtitles::Layer;
use crate::engine::title_view::{FromOrigin, LINES, MIDDLE, Place, SHEET, TitleView, dark_strip, wrapped};

/// The spiral's middle: this far from the right side and from the top.
const SPIRAL: [f32; 2] = [40.0, 200.0];
/// The light behind it, in its middle.
const GLOW: Colour = [0.0, 64.0 / 255.0, 0.0, 0.0];
const GLOW_SIDES: usize = 16;

/// The compass: from the left side and from the top, and its picture.
const COMPASS: [f32; 2] = [40.0, 40.0];
const COMPASS_PICTURE: &str = "TEX/34000.DDS";
const RING: f32 = 24.0;
const ARROW: f32 = 16.0;
const COMPASS_ALPHA: f32 = 252.0 / 255.0;
/// The eight points around its light.
const LIGHT: [[f32; 2]; 8] = [[19.2, 0.0], [14.4, 9.0], [0.0, 12.0], [-14.4, 9.0], [-19.2, 0.0], [-14.4, -9.0], [0.0, -12.0], [14.4, -9.0]];

/// A power of a glyph in its sheet.
const GLYPH_PICTURE: f32 = 128.0;
/// The energy for the glyphs: its picture, its top and its size; and where its
/// number goes from there and from the top.
const ENERGY_PICTURE: &str = "TEX/34001.DDS";
const ENERGY: [f32; 2] = [23.0, 32.0];
const ENERGY_TEXT: [f32; 2] = [38.0, 32.0];
/// The number when he has all that he can have.
const ENERGY_FULL: [u8; 3] = [63, 63, 95];

/// Raziel's sign over what he could use: its picture in the sheet of the
/// letters, from where it is taken and its size there, and its corner from the
/// middle of the thing.
const MARK_PICTURE: &str = "TEX/FONT3.DDS";
const MARK_FROM: [f32; 2] = [240.0, 240.0];
const MARK_SIZE: f32 = 16.0;
const MARK_TO: [f32; 2] = [-8.0, -18.0];

/// The letters of an advice and of the voices.
const SIZE: f32 = 0.5;
/// The base line of the last line that is spoken, and how wide the lines are.
const SPOKEN: f32 = 224.0;
const SPOKEN_WIDTH: f32 = 320.0;
/// From one line to the next, for letters of size 1.
const STEP: f32 = 20.0;
/// How far over its base line a strip begins.
const OVER: f32 = 16.0;

/// Where an advice waits under the picture, and how far up it goes.
const ADVICE: [f32; 2] = [252.0, 52.0];
/// Its base line under that.
const ADVICE_BASE: f32 = 9.0;

/// What is over a game now.
#[derive(Default)]
pub struct Shown<'a> {
    pub health: Option<&'a Spiral>,
    /// With how far its ring turns, and how much of it shows.
    pub compass: Option<(Compass, f32, f32)>,
    /// The ring of the glyphs, with its middle, and their energy.
    pub glyphs: Vec<Icon>,
    pub glyphs_at: [f32; 2],
    pub energy: Option<Counter>,
    /// How black the picture is, 0 to 1.
    pub black: f32,
    pub spoken: &'a str,
    /// An advice and how far in it is, 0 to 1.
    pub advice: Option<(String, f32)>,
    /// Where what he could use is in the window, from -1 to 1.
    pub mark: Option<[f32; 2]>,
}

impl Shown<'_> {
    pub fn is_empty(&self) -> bool {
        self.health.is_none() && self.compass.is_none() && self.spoken.is_empty() && self.advice.is_none() && self.mark.is_none() && self.glyphs.is_empty() && self.energy.is_none()
    }
}

/// A colour that is added to a part of the picture; its last number says how much
/// of the picture goes away.
fn light([r, g, b, hides]: Colour, black: f32) -> Color32 {
    let byte = |part: f32| (part * (1.0 - black) * 255.0).round() as u8;
    Color32::from_rgba_premultiplied(byte(r), byte(g), byte(b), byte(hides))
}

/// A light that goes out from its middle to the points around it.
fn shine(middle: Pos2, colour: Color32, around: impl Iterator<Item = Pos2>) -> Shape {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(middle, colour);
    around.for_each(|point| mesh.colored_vertex(point, Color32::TRANSPARENT));
    let last = mesh.vertices.len() as u32 - 1;
    (1..=last).for_each(|at| mesh.add_triangle(0, at, at % last + 1));
    Shape::mesh(mesh)
}

/// The spiral with the light behind it.
pub fn health(spiral: &Spiral, place: Place, black: f32) -> Vec<Shape> {
    let right = MIDDLE + place.area.width() / place.line / 2.0;
    let at = |[x, y]: [f32; 2]| place.square(right - SPIRAL[0] + x, SPIRAL[1] + y);
    let ribs = spiral.ribs();
    let mut shapes = Vec::new();
    if spiral.glows() {
        let ([x, y], radius) = spiral::glow(&ribs);
        let around = (0..GLOW_SIDES).map(|side| {
            let (sine, cosine) = (side as f32 * std::f32::consts::TAU / GLOW_SIDES as f32).sin_cos();
            at([x + radius * cosine, y + radius * sine])
        });
        shapes.push(shine(at([x, y]), light(GLOW, black), around));
    }
    let edge = light(spiral.edge(), black);
    let mut mesh = Mesh::default();
    for (piece, rib) in ribs.iter().enumerate() {
        mesh.colored_vertex(at(rib.inner), edge);
        mesh.colored_vertex(at(rib.middle), light(rib.colour, black));
        mesh.colored_vertex(at(rib.outer), edge);
        if piece > 0 {
            let new = 3 * piece as u32;
            for side in [new, new + 1] {
                mesh.add_triangle(side - 3, side - 2, side);
                mesh.add_triangle(side - 2, side, side + 1);
            }
        }
    }
    shapes.push(Shape::mesh(mesh));
    shapes
}

/// Where the sign goes for a thing at `at` in the window.
fn mark_place(place: Place, [x, y]: [f32; 2]) -> Rect {
    let half = place.area.size() / 2.0;
    let at = place.area.center() + vec2(x * half.x, -y * half.y);
    Rect::from_min_size(at + vec2(MARK_TO[0], MARK_TO[1]) * place.line, vec2(MARK_SIZE, MARK_SIZE) * place.line)
}

/// The strip with pointed ends behind an advice `wide` points wide.
fn pointed_strip(place: Place, top: f32, wide: f32) -> Shape {
    let half = (wide * 512.0 / SPOKEN_WIDTH + 32.0) / 2.0;
    // Half of the picture, twice.
    let dark = Color32::from_black_alpha(192);
    let mut mesh = Mesh::default();
    let (tip, side) = (half + 19.0, half + 5.0);
    let points = [(-tip, 6.0), (-side, -1.0), (side, -1.0), (tip, 6.0), (side, 13.0), (-side, 13.0)];
    points.iter().for_each(|&(x, y)| mesh.colored_vertex(place.narrow(MIDDLE + x, top + y), dark));
    (1..5).for_each(|at| mesh.add_triangle(0, at, at + 1));
    Shape::mesh(mesh)
}

impl TitleView {
    fn draw_compass(&mut self, shapes: &mut Vec<Shape>, place: Place, compass: Compass, turn: f32, black: f32) {
        let Some(picture) = self.picture(COMPASS_PICTURE) else { return };
        let left = MIDDLE - place.area.width() / place.line / 2.0;
        let at = |x: f32, y: f32| place.square(left + COMPASS[0] + x, COMPASS[1] + y);
        let shade = COMPASS_ALPHA * (1.0 - black);
        let colour = light([shade; 4], 0.0);
        let top = if compass.spectral() { 0.5 } else { 0.0 };
        let (sine, cosine) = turn.sin_cos();
        // The arrow is mirrored.
        for (half, [from, to], [sine, cosine]) in [(RING, [0.0, 0.5], [sine, cosine]), (ARROW, [1.0, 0.5], [0.0, 1.0])] {
            let mut mesh = Mesh::with_texture(picture.id());
            for (x, y, uv) in [(-half, -half, pos2(from, top)), (half, -half, pos2(to, top)), (-half, half, pos2(from, top + 0.5)), (half, half, pos2(to, top + 0.5))] {
                let pos = at(x * cosine - y * sine, x * sine + y * cosine);
                mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: colour });
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            shapes.push(Shape::mesh(mesh));
        }
        let [r, g, b] = compass.light().map(|part| part / 255.0);
        shapes.push(shine(at(0.0, 0.0), light([r, g, b, 0.0], black), LIGHT.iter().map(|&[x, y]| at(x, y))));
    }

    /// The powers of the glyphs, which only add their light.
    fn draw_glyphs(&mut self, shapes: &mut Vec<Shape>, place: Place, icons: &[Icon], middle: [f32; 2], black: f32) {
        for icon in icons.iter().filter(|icon| icon.half > 0.0) {
            let [x, y] = [middle[0] + icon.at[0], middle[1] + icon.at[1]];
            let at = |x: f32, y: f32| place.square(MIDDLE + x, y);
            let colours = icon.colours.map(|[r, g, b]| light([r, g, b, 0].map(|part| f32::from(part) / 255.0), black));
            let Some((name, from)) = icon.picture else {
                let around = (0..GLOW_SIDES).map(|side| {
                    let (sine, cosine) = (side as f32 * std::f32::consts::TAU / GLOW_SIDES as f32).sin_cos();
                    at(x + icon.half * cosine, y + icon.half * sine)
                });
                shapes.push(shine(at(x, y), colours[0], around));
                continue;
            };
            let Some(picture) = self.picture(name) else { continue };
            let mut mesh = Mesh::with_texture(picture.id());
            for (corner, color) in colours.into_iter().enumerate() {
                let [right, low] = [corner % 2, corner / 2].map(|side| side as f32);
                let far = 2.0 * icon.half + 1.0;
                let pos = at(x - icon.half + right * far, y - icon.half + low * far);
                let uv = pos2(from[0] + right * GLYPH_PICTURE, from[1] + low * GLYPH_PICTURE) / SHEET;
                mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            shapes.push(Shape::mesh(mesh));
        }
    }

    /// The energy at the left, with the cost of the chosen power before it.
    pub(super) fn draw_energy(&mut self, shapes: &mut Vec<Shape>, painter: &egui::Painter, place: Place, energy: &Counter, black: f32) {
        let left = MIDDLE - place.area.width() / place.line / 2.0 + energy.left as f32;
        if let Some(picture) = self.picture(ENERGY_PICTURE) {
            let to = Rect::from_min_size(place.square(left, ENERGY[0]), vec2(ENERGY[1], ENERGY[1]) * place.line);
            let from = Rect::from_min_size(Pos2::ZERO, vec2(0.5, 0.5));
            shapes.push(Shape::image(picture.id(), to, from, light([1.0 - black; 4], 0.0)));
        }
        let colour = if energy.full { ENERGY_FULL } else { [255; 3] };
        let [r, g, b] = colour.map(|part| (f32::from(part) * (1.0 - black)) as u8);
        self.gothic(shapes, painter, &energy.text, place.square(left + ENERGY_TEXT[0], ENERGY_TEXT[1]), place, Color32::from_rgb(r, g, b));
    }

    fn write_advice(&mut self, shapes: &mut Vec<Shape>, painter: &egui::Painter, place: Place, text: &str, risen: f32) {
        let top = ADVICE[0] - ADVICE[1] * risen;
        let wide = self.width(text, SIZE);
        shapes.push(pointed_strip(place, top, wide));
        self.serif(shapes, painter, place, text, [MIDDLE, top + ADVICE_BASE], SIZE, Color32::WHITE, false);
    }

    /// Lines at the foot of the picture, on one strip.
    fn write_spoken(&mut self, shapes: &mut Vec<Shape>, painter: &egui::Painter, place: Place, text: &str) {
        let lines = wrapped(text, SPOKEN_WIDTH, |line| self.width(line, SIZE));
        let wide = lines.iter().map(|line| self.width(line, SIZE)).fold(0.0, f32::max);
        let first = SPOKEN - (lines.len() - 1) as f32 * STEP * SIZE;
        let height = lines.len() as f32 * STEP * SIZE;
        shapes.push(dark_strip(place, [MIDDLE - wide / 2.0, first - OVER * SIZE, wide, height]));
        for (at, line) in lines.iter().enumerate() {
            let base = first + at as f32 * STEP * SIZE;
            self.serif(shapes, painter, place, line, [MIDDLE, base], SIZE, Color32::WHITE, false);
        }
    }

    /// Lay out what is over a game for a window.
    pub fn over_game<'a>(&'a mut self, backend: &WgpuBackend, shown: &Shown, size: [u32; 2]) -> Layer<'a> {
        self.lay(backend, size, |view, painter, place| {
            let mut shapes = Vec::new();
            if let (Some(at), Some(picture)) = (shown.mark, view.picture(MARK_PICTURE)) {
                let from = Rect::from_min_size(Pos2::from(MARK_FROM), vec2(MARK_SIZE, MARK_SIZE)).scale_from_origin(1.0 / SHEET);
                shapes.push(Shape::image(picture.id(), mark_place(place, at), from, Color32::from_gray(((1.0 - shown.black) * 255.0) as u8)));
            }
            shapes.extend(shown.health.into_iter().flat_map(|spiral| health(spiral, place, shown.black)));
            if let Some((compass, turn, much)) = shown.compass {
                view.draw_compass(&mut shapes, place, compass, turn, 1.0 - much * (1.0 - shown.black));
            }
            view.draw_glyphs(&mut shapes, place, &shown.glyphs, shown.glyphs_at, shown.black);
            if let Some(energy) = &shown.energy {
                view.draw_energy(&mut shapes, painter, place, energy, shown.black);
            }
            if let Some((text, risen)) = &shown.advice {
                view.write_advice(&mut shapes, painter, place, text, *risen);
            }
            if !shown.spoken.is_empty() {
                // The quotes of the files are kept escaped for the text output.
                view.write_spoken(&mut shapes, painter, place, &shown.spoken.replace("\\\"", "\""));
            }
            shapes
        })
    }
}

/// The part of a window that shows a game: all of it, with the lines of the
/// original from top to bottom.
pub fn whole(size: [f32; 2]) -> Place {
    Place { area: Rect::from_min_size(egui::Pos2::ZERO, size.into()), line: size[1] / LINES }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::spiral::Bar;

    #[test]
    fn the_sign_stands_over_the_thing() {
        let place = mark_place(whole([1280.0, 960.0]), [0.5, -0.5]);
        assert_eq!((place.center().x, place.bottom(), place.size()), (960.0, 712.0, vec2(64.0, 64.0)));
    }

    #[test]
    fn the_spiral_keeps_its_corner_in_any_window() {
        let mut spiral = Spiral::default();
        (0..9).for_each(|_| spiral.tick(Bar { bars: 1, value: 100_000, full: 100_000 }));
        for size in [[640.0, 480.0], [1920.0, 1080.0], [2560.0, 1080.0]] {
            let shapes = health(&spiral, whole(size), 0.0);
            assert_eq!(shapes.len(), 2);
            let middle = shapes[0].visual_bounding_rect().center();
            let line = size[1] / 240.0;
            assert!((size[0] - middle.x - 40.0 * line).abs() < 4.0 * line && (middle.y - 200.0 * line).abs() < 4.0 * line);
        }
        let weak = Spiral::default();
        assert_eq!(health(&weak, whole([640.0, 480.0]), 0.0).len(), 1, "no light behind it");
    }
}
