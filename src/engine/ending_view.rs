//! Draws the ending with the original's pictures and serif letters
//! (`docs/notes/ending.md`).

use egui::{Color32, Rect, Shape, pos2};

use crate::engine::backend_wgpu::WgpuBackend;
use crate::engine::cutscene;
use crate::engine::ending::Ending;
use crate::engine::subtitles::Layer;
use crate::engine::title_view::{MIDDLE, Place, TitleView};

const HEADING: Color32 = Color32::from_rgb(0xD0, 0xE0, 0x20);

impl TitleView {
    pub fn show_ending<'a>(&'a mut self, backend: &WgpuBackend, ending: &Ending, size: [u32; 2]) -> Layer<'a> {
        self.lay(backend, size, |view, painter, _| {
            let place = Place::of(size.map(|side| side as f32));
            let mut shapes = Vec::new();
            if let Some((name, light)) = ending.picture(cutscene::language())
                && light > 0.0
                && let Some(texture) = view.picture(&name)
            {
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                shapes.push(Shape::image(texture.id(), place.area, whole, Color32::from_gray((light * 255.0) as u8)));
            }
            for line in ending.credits().into_iter().filter(|line| !line.text.is_empty()) {
                let colour = if line.heading { HEADING } else { Color32::WHITE };
                view.serif(&mut shapes, painter, place, line.text, [MIDDLE, line.y], line.size, colour, false);
            }
            shapes
        })
    }
}
