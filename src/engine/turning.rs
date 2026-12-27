//! The picture turns and burns out when Raziel dies (`docs/notes/player-health.md`
//! §3c). Each time the last picture is drawn as it is, and once more turned,
//! grown and faint on top of it. What comes out is the next one's last picture.

/// How much of the turned picture is added to each colour.
const ADDED: f64 = 16.0 / 255.0;

const SHADER: &str = "
@group(0) @binding(0) var last: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
struct Corner { @builtin(position) at: vec4<f32>, @location(0) uv: vec2<f32> }
// The instance is the time in ms: 4096 are half a turn, 8192 twice the size.
@vertex fn vs(@builtin(vertex_index) i: u32, @builtin(instance_index) time: u32) -> Corner {
    let x = f32(i & 1u) * 2.0 - 1.0;
    let y = f32(i >> 1u) * 2.0 - 1.0;
    let turn = -f32(time) / 4096.0 * 3.14159274;
    let grown = 1.0 + f32(time) / 8192.0;
    let s = sin(turn) * grown;
    let c = cos(turn) * grown;
    var corner: Corner;
    corner.at = vec4<f32>(x * c - y * s, x * s + y * c, 0.0, 1.0);
    corner.uv = vec2<f32>(x + 1.0, 1.0 - y) / 2.0;
    return corner;
}
@fragment fn fs(corner: Corner) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(last, smooth_sampler, corner.uv).rgb, 1.0);
}";

/// The time after so many ticks, in ms.
fn time(ticks: u32) -> u32 {
    ticks * 50 / 3
}

/// The two pictures that take turns, and how many ticks they have turned.
pub(crate) struct Turning {
    whole: wgpu::RenderPipeline,
    added: wgpu::RenderPipeline,
    pictures: [(wgpu::TextureView, [wgpu::BindGroup; 2]); 2],
    ticks: u32,
}

impl Turning {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat, [width, height]: [u32; 2]) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("engine turning"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = |blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("engine turning"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let whole = pipeline(None);
        let added = pipeline(Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Constant,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        }));
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("engine turning"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pictures = [&whole, &added].map(|_| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("engine turning"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let group = [&whole, &added].map(|pipeline| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("engine turning"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                    ],
                })
            });
            (view, group)
        });
        Self { whole, added, pictures, ticks: 0 }
    }

    /// Where the picture that is to turn is drawn.
    pub(crate) fn first(&self) -> &wgpu::TextureView {
        &self.pictures[0].0
    }

    /// Turn on until `ticks`, and show it on `shown`.
    pub(crate) fn draw(&mut self, encoder: &mut wgpu::CommandEncoder, shown: &wgpu::TextureView, ticks: u32) {
        while self.ticks < ticks {
            self.ticks += 1;
            self.pass(encoder, &self.pictures[1].0, Some(time(self.ticks)));
            self.pictures.swap(0, 1);
        }
        self.pass(encoder, shown, None);
    }

    /// Draw the last picture on `target`, and the turned one on it.
    fn pass(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, turned: Option<u32>) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("engine turning"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            multiview_mask: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        let [whole, added] = &self.pictures[0].1;
        pass.set_pipeline(&self.whole);
        pass.set_bind_group(0, whole, &[]);
        pass.draw(0..4, 0..1);
        if let Some(time) = turned {
            pass.set_pipeline(&self.added);
            pass.set_bind_group(0, added, &[]);
            pass.set_blend_constant(wgpu::Color { r: ADDED, g: ADDED, b: ADDED, a: 0.0 });
            pass.draw(0..4, time..time + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_time_is_that_of_the_ticks() {
        assert_eq!([0, 1, 60, 132].map(time), [0, 16, 1000, 2200]);
    }
}
