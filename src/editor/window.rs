//! The editor's window: events in, the level and the panels out.

use std::sync::Arc;
use std::time::Instant;

use egui::{Color32, ViewportId};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use super::panels::ACCENT;
use super::{Editor, Options};
use crate::engine::backend_wgpu::WgpuBackend;
use crate::engine::render_backend::RenderBackend;
use crate::engine::scene::{CameraView, RenderScene, SceneTransform};
use crate::engine::subtitles::Layer;
use crate::object_texture::PageBank;

struct Gpu {
    window: Arc<Window>,
    backend: WgpuBackend,
    input: egui_winit::State,
    painter: egui_wgpu::Renderer,
    /// The scene whose pages were looked at: a page that does not decode is
    /// drawn plain, so a bad one does not end the program.
    checked: Vec<Option<u16>>,
}

struct App {
    editor: Editor,
    ctx: egui::Context,
    bank: Option<PageBank>,
    gpu: Option<Gpu>,
    error: Option<String>,
}

/// Open the window and stay until it is closed.
pub fn run(options: Options) -> Result<(), String> {
    let bank = PageBank::open(&options.textures).map_err(|error| error.to_string())?;
    let editor = Editor::new(options)?;
    let ctx = egui::Context::default();
    style(&ctx);
    let mut app = App { editor, ctx, bank: Some(bank), gpu: None, error: None };
    let events = EventLoop::new().map_err(|error| error.to_string())?;
    events.run_app(&mut app).map_err(|error| error.to_string())?;
    app.error.map_or(Ok(()), Err)
}

fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 5.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        let visuals = &mut style.visuals;
        visuals.panel_fill = Color32::from_rgb(22, 27, 31);
        visuals.window_fill = Color32::from_rgb(28, 34, 39);
        visuals.extreme_bg_color = Color32::from_rgb(13, 16, 19);
        visuals.selection.bg_fill = Color32::from_rgb(24, 84, 80);
        visuals.selection.stroke.color = ACCENT;
    });
}

impl App {
    fn create(&mut self, events: &ActiveEventLoop) -> Result<Gpu, String> {
        let attributes = Window::default_attributes()
            .with_title("Soul Reaver - editor de niveles")
            .with_inner_size(LogicalSize::new(1280.0, 760.0));
        let window = Arc::new(events.create_window(attributes).map_err(|error| error.to_string())?);
        let bank = self.bank.take().ok_or("the window was already made")?;
        let backend = WgpuBackend::new(window.clone(), bank).map_err(|error| error.to_string())?;
        let scale = window.scale_factor() as f32;
        let input = egui_winit::State::new(self.ctx.clone(), ViewportId::ROOT, &window, Some(scale), None, None);
        let painter = egui_wgpu::Renderer::new(backend.device(), backend.format(), egui_wgpu::RendererOptions::default());
        Ok(Gpu { window, backend, input, painter, checked: Vec::new() })
    }

    fn draw(&mut self, events: &ActiveEventLoop) -> Result<(), String> {
        let Some(gpu) = &mut self.gpu else { return Ok(()) };
        let size = gpu.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        let mut area = egui::Rect::ZERO;
        let input = gpu.input.take_egui_input(&gpu.window);
        let output = self.ctx.run_ui(input, |ui| area = self.editor.ui(ui));
        gpu.input.handle_platform_output(&gpu.window, output.platform_output);
        // A change made in this frame is shown in this one.
        self.editor.refresh();

        let empty = RenderScene {
            camera: CameraView::identity(),
            transform: SceneTransform::identity(),
            items: Vec::new(),
            meshes: Vec::new(),
            material_pages: Vec::new(),
            background: [13, 16, 19],
            fog: None,
            sprites: Vec::new(),
            beams: Vec::new(),
            shadows: Vec::new(),
            flash: [0.0; 3],
            gate: None,
            airs: Vec::new(),
        };
        let scene = match &mut self.editor.open {
            None => &empty,
            Some(open) => {
                if gpu.checked != open.view.scene.material_pages {
                    for page in &mut open.view.scene.material_pages {
                        *page = page.filter(|&page| gpu.backend.has_page(page));
                    }
                    gpu.checked = open.view.scene.material_pages.clone();
                }
                open.view.scene.camera.mvp = open.view.mvp();
                &open.view.scene
            }
        };
        let scale = output.pixels_per_point;
        let (width, height) = (size.width as f32, size.height as f32);
        let (left, top) = ((area.min.x * scale).clamp(0.0, width - 1.0), (area.min.y * scale).clamp(0.0, height - 1.0));
        let inner = [left, top, (area.width() * scale).clamp(1.0, width - left), (area.height() * scale).clamp(1.0, height - top)];

        let (device, queue) = (gpu.backend.device(), gpu.backend.queue());
        for (id, images) in &output.textures_delta.set {
            for image in images {
                gpu.painter.update_texture(device, queue, *id, image);
            }
        }
        let jobs = self.ctx.tessellate(output.shapes, scale);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [size.width, size.height], pixels_per_point: scale };
        let mut panels = Layer { painter: &mut gpu.painter, jobs, screen };
        gpu.backend.draw_under(scene, inner, &mut panels).map_err(|error| error.to_string())?;
        for id in &output.textures_delta.free {
            gpu.painter.free_texture(id);
        }

        let wait = output.viewport_output.get(&ViewportId::ROOT).map(|output| output.repaint_delay);
        match wait {
            Some(wait) if wait.is_zero() => gpu.window.request_redraw(),
            Some(wait) => events.set_control_flow(Instant::now().checked_add(wait).map_or(ControlFlow::Wait, ControlFlow::WaitUntil)),
            None => {}
        }
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.gpu.is_none() {
            match self.create(events) {
                Ok(gpu) => self.gpu = Some(gpu),
                Err(error) => {
                    self.error = Some(error);
                    events.exit();
                }
            }
        }
    }

    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        if let (StartCause::ResumeTimeReached { .. }, Some(gpu)) = (cause, &self.gpu) {
            events.set_control_flow(ControlFlow::Wait);
            gpu.window.request_redraw();
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(gpu) = &mut self.gpu else { return };
        if gpu.input.on_window_event(&gpu.window, &event).repaint {
            gpu.window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => {
                self.editor.ask_to_close();
                gpu.window.request_redraw();
            }
            WindowEvent::Resized(size) => gpu.backend.resize(size.width, size.height),
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.draw(events) {
                    self.error = Some(error);
                    events.exit();
                }
            }
            _ => {}
        }
        if self.editor.closed {
            events.exit();
        }
    }
}
