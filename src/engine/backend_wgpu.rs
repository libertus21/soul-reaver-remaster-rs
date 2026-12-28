//! wgpu implementation of [`RenderBackend`].
//!
//! The backend merges the CPU scene into one vertex stream and one index
//! stream per frame, then draws it with the **existing** textured mesh shader
//! and pipeline builder from `src/render.rs`. The viewer path is untouched:
//! both callers now share [`render::build_textured_pipeline`], so there is one
//! pipeline definition, not two.
//!
//! The merge is deterministic: visible items are walked in scene order, each
//! item's vertices are transformed by the scene transform, and triangles are
//! grouped by material in ascending material order. No hash iteration and no
//! wall clock participate.

use std::collections::BTreeMap;
use std::sync::Arc;

use winit::window::Window;

use crate::engine::marks::Mark;
use crate::engine::next_rooms::{ScreenPart, WHOLE_SCREEN};
use crate::engine::render_backend::{RenderBackend, RenderError};
use crate::engine::scene::RenderScene;
use crate::engine::turning::Turning;
use crate::object::{HOLES, Paint, TEXTURE_PAGE_MASK};
use crate::object_texture::{self, PageBank};
use crate::render::{self, Faces};
use crate::textures_object::MaterialTextures;

/// Bytes of the shared textured uniform: `mvp` (64), then `fog_color` and
/// `fog_params` (16 each). Matches the `Uniforms` block in
/// `MESH_TEXTURED_SHADER_SRC`.
const UNIFORM_BYTES: u64 = render::TEXTURED_UNIFORM_BYTES;

/// One merged CPU mesh, ready for a single vertex/index upload.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct MergedMesh {
    pub(crate) vertices: Vec<render::TVertex>,
    pub(crate) indices: Vec<u32>,
    /// `(material, first_index, index_count)` in ascending material order, once
    /// for every part of the screen that items are limited to.
    pub(crate) ranges: Vec<(Option<ScreenPart>, u16, u32, u32)>,
    /// The same for the solid faces of transparent bodies.
    pub(crate) faint: Vec<(Option<ScreenPart>, u16, u32, u32)>,
    /// The same for the particles, by page.
    pub(crate) sprites: Vec<(Option<ScreenPart>, u16, u32, u32)>,
    /// Light without a texture: the part, the first index and how many.
    pub(crate) beams: Vec<(Option<ScreenPart>, u32, u32)>,
    /// The same for the shadows on the floor.
    pub(crate) shadows: Vec<(Option<ScreenPart>, u32, u32)>,
    /// The same for the openings to other rooms.
    pub(crate) openings: Vec<(Option<ScreenPart>, u32, u32)>,
    /// The marks on skins that the vertices name.
    pub(crate) marks: Vec<Mark>,
}

/// Merge every visible scene item into one CPU mesh.
///
/// Vertex order follows scene order; index order groups triangles by material
/// while preserving their relative order inside each material.
pub(crate) fn merge_scene(scene: &RenderScene) -> MergedMesh {
    let (mut vertices, mut marks) = (Vec::new(), Vec::new());
    let empty: Vec<Vec<u32>> = vec![Vec::new(); scene.material_count().max(1) + 1];
    let mut parts: Vec<(Option<ScreenPart>, Vec<Vec<u32>>)> = vec![(None, empty.clone())];
    let mut faint = parts.clone();

    for item in scene.visible_items() {
        let Some(mesh) = scene.mesh(item.mesh) else {
            continue;
        };
        if mesh.indices.is_empty() || mesh.positions.is_empty() || mesh.faint >= 0x1000 {
            continue;
        }
        let base = vertices.len() as u32;
        let part = parts.iter().position(|(part, _)| *part == item.part).unwrap_or_else(|| {
            parts.push((item.part, empty.clone()));
            faint.push((item.part, empty.clone()));
            parts.len() - 1
        });
        let world = [
            item.world[0] as f32,
            item.world[1] as f32,
            item.world[2] as f32,
        ];
        // The first of its marks and how many it has, if there is room for them.
        let marked = if mesh.marks.is_empty() || marks.len() + mesh.marks.len() > render::MARKS { 0 } else { (marks.len() << 8 | mesh.marks.len()) as u32 };
        let marked = marked | u32::from(mesh.faint) << 16;
        if marked & 0xFFFF != 0 {
            marks.extend(mesh.marks.iter().copied());
        }
        for (index, position) in mesh.positions.iter().enumerate() {
            let point = scene.transform.apply([
                position[0] + world[0],
                position[1] + world[1],
                position[2] + world[2],
            ]);
            let uv = if mesh.room { to_the_edge(&mesh.uvs, index) } else { mesh.uvs.get(index).copied().unwrap_or_default().map(f32::from) };
            let [r, g, b] = mesh.colors.get(index).copied().unwrap_or([255, 255, 255]);
            // An alpha of 0 marks an object that carries the level's light.
            // One of 128 marks a colour that is drawn as it is.
            let plain = mesh.plain_from.is_some_and(|first| index >= first);
            let alpha = if plain { 128 } else if mesh.lit { 0 } else { 255 };
            vertices.push(render::TVertex {
                pos: point,
                uv: uv.map(|side| side / 256.0),
                color: u32::from_le_bytes([r, g, b, alpha]),
                rest: mesh.rest.get(index).copied().unwrap_or_default(),
                marked,
            });
        }
        for triangle in mesh.indices.chunks_exact(3) {
            let material = mesh
                .material_indices
                .get(triangle[0] as usize)
                .copied()
                .unwrap_or(1);
            let clear = mesh.faint > 0 && painted(scene, material.max(1)).0 == Paint::Solid;
            let by_material = if clear { &mut faint[part].1 } else { &mut parts[part].1 };
            let slot = usize::from(material)
                .min(by_material.len() - 1)
                .max(1);
            // Only the front of a face is drawn.
            let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(|corner| base + corner);
            by_material[slot].extend([a, b, c]);
            if mesh.both_sides {
                by_material[slot].extend([a, c, b]);
            }
        }
    }

    let mut indices = Vec::new();
    let [ranges, faint] = [parts, faint].map(|parts| {
        let mut ranges = Vec::new();
        for (part, by_material) in &parts {
            for (material, bucket) in by_material.iter().enumerate().skip(1) {
                if bucket.is_empty() {
                    continue;
                }
                let start = indices.len() as u32;
                indices.extend_from_slice(bucket);
                ranges.push((*part, material as u16, start, bucket.len() as u32));
            }
        }
        ranges
    });

    let sprites = merge_sprites(scene, &mut vertices, &mut indices);
    let beams = merge_beams(scene, &mut vertices, &mut indices);
    let shadows = merge_shadows(scene, &mut vertices, &mut indices);
    let openings = merge_openings(scene, &mut vertices, &mut indices);
    MergedMesh {
        vertices,
        indices,
        ranges,
        faint,
        sprites,
        beams,
        shadows,
        openings,
        marks,
    }
}

/// The unit axes of the camera: right, up and ahead.
pub(crate) fn camera_axes(scene: &RenderScene) -> [[f32; 3]; 3] {
    // The rows of the matrix point right and up across the picture, and away.
    [0, 1, 3].map(|row| {
        let side = [0, 1, 2].map(|column: usize| scene.camera.mvp[column][row]);
        let length = side.iter().map(|way| way * way).sum::<f32>().sqrt().max(f32::EPSILON);
        side.map(|way| way / length)
    })
}

/// Add the light without a texture, a range for each part of the screen.
fn merge_beams(scene: &RenderScene, vertices: &mut Vec<render::TVertex>, indices: &mut Vec<u32>) -> Vec<(Option<ScreenPart>, u32, u32)> {
    let axes = camera_axes(scene);
    let mut order: Vec<_> = scene.beams.iter().collect();
    order.sort_by_key(|beam| beam.part);
    let mut ranges: Vec<(Option<ScreenPart>, u32, u32)> = Vec::new();
    for beam in order {
        let (base, start) = (vertices.len() as u32, indices.len() as u32);
        vertices.extend(beam.shape.corners(axes).into_iter().map(|corner| {
            let [r, g, b] = corner.colour;
            // The shader takes from the coordinates whether the fog counts and
            // whether there is twice the light.
            render::TVertex { pos: scene.transform.apply(corner.at), uv: [corner.fog, corner.twice].map(|yes| f32::from(u8::from(yes))), color: u32::from_le_bytes([r, g, b, 0]), ..render::TVertex::default() }
        }));
        let count = vertices.len() as u32 - base;
        indices.extend(base..base + count);
        match ranges.last_mut() {
            Some((part, _, all)) if *part == beam.part => *all += count,
            _ => ranges.push((beam.part, start, count)),
        }
    }
    ranges
}

/// Add the shadows: how dark a corner is goes where a colour has how solid it is.
fn merge_shadows(scene: &RenderScene, vertices: &mut Vec<render::TVertex>, indices: &mut Vec<u32>) -> Vec<(Option<ScreenPart>, u32, u32)> {
    let add = |shadow: &crate::engine::shadows::Shadow| {
        let (base, start) = (vertices.len() as u32, indices.len() as u32);
        vertices.extend(shadow.corners().into_iter().map(|(at, dark)| render::TVertex { pos: scene.transform.apply(at), color: u32::from_le_bytes([0, 0, 0, dark]), ..render::TVertex::default() }));
        indices.extend(base..vertices.len() as u32);
        (shadow.part, start, vertices.len() as u32 - base)
    };
    scene.shadows.iter().map(add).collect()
}

/// Add the openings to other rooms, the nearest first.
fn merge_openings(scene: &RenderScene, vertices: &mut Vec<render::TVertex>, indices: &mut Vec<u32>) -> Vec<(Option<ScreenPart>, u32, u32)> {
    let add = |air: &crate::engine::next_rooms::RoomAir| {
        let (base, start) = (vertices.len() as u32, indices.len() as u32);
        let corners = air.opening.iter().flatten();
        vertices.extend(corners.map(|at| render::TVertex { pos: scene.transform.apply(at.map(|side| side as f32)), ..render::TVertex::default() }));
        indices.extend(base..vertices.len() as u32);
        (Some(air.part), start, vertices.len() as u32 - base)
    };
    scene.airs.iter().filter(|air| !air.opening.is_empty()).map(add).collect()
}

/// Add the particles as squares that face the camera, or lie flat.
fn merge_sprites(
    scene: &RenderScene,
    vertices: &mut Vec<render::TVertex>,
    indices: &mut Vec<u32>,
) -> Vec<(Option<ScreenPart>, u16, u32, u32)> {
    let faces = camera_axes(scene).map(|axis| axis.map(|way| way * scene.transform.scale));
    let lies = [[scene.transform.scale, 0.0, 0.0], [0.0, scene.transform.scale, 0.0]];
    let mut order: Vec<_> = scene.sprites.iter().collect();
    order.sort_by_key(|sprite| (sprite.part, sprite.page));
    let mut ranges: Vec<(Option<ScreenPart>, u16, u32, u32)> = Vec::new();
    for sprite in order {
        let base = vertices.len() as u32;
        let [right, up] = if sprite.flat { lies } else { [faces[0], faces[1]] };
        let middle = scene.transform.apply(sprite.at);
        let [left, top, right_edge, bottom] = sprite.uv.map(|side| f32::from(side) / 256.0);
        let [r, g, b] = sprite.colour;
        for (x, y, uv) in [(-1.0, 1.0, [left, top]), (1.0, 1.0, [right_edge, top]), (-1.0, -1.0, [left, bottom]), (1.0, -1.0, [right_edge, bottom])] {
            vertices.push(render::TVertex {
                pos: [0, 1, 2].map(|axis| middle[axis] + (right[axis] * x + up[axis] * y) * sprite.half),
                uv,
                color: u32::from_le_bytes([r, g, b, 0]),
                ..render::TVertex::default()
            });
        }
        let start = indices.len() as u32;
        indices.extend([0, 1, 2, 2, 1, 3].map(|corner| base + corner));
        match ranges.last_mut() {
            Some((part, page, _, count)) if (*part, *page) == (sprite.part, sprite.page) => *count += 6,
            _ => ranges.push((sprite.part, sprite.page, start, 6)),
        }
    }
    ranges
}

/// What the shaders read of the picture and of one air.
fn uniform_group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> (wgpu::Buffer, wgpu::BindGroup) {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("engine mvp"),
        size: UNIFORM_BYTES,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("engine uniform"),
        layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
    });
    (buffer, group)
}

/// The particles: the texture times the colour, less in the fog, added to the
/// picture. They are hidden by what is nearer and hide nothing.
fn sprite_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    layouts: &[&wgpu::BindGroupLayout],
    paint: &str,
    behind: wgpu::BlendFactor,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("engine particles"),
        source: wgpu::ShaderSource::Wgsl(format!("{SPRITE_SHADER}{paint}").into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("engine particles"),
        bind_group_layouts: &layouts.iter().copied().map(Some).collect::<Vec<_>>(),
        immediate_size: 0,
    });
    let colour = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: behind,
        operation: wgpu::BlendOperation::Add,
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("engine particles"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<render::TVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Unorm8x4],
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24Plus,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState { color: colour, alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, ..colour } }),
                write_mask: wgpu::ColorWrites::COLOR,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

const SPRITE_SHADER: &str = r#"
struct Uniforms { mvp: mat4x4<f32>, fog_color: vec4<f32>, fog_params: vec4<f32> };
struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) depth: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@vertex
fn vs(@location(0) pos: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) color: vec4<f32>) -> Out {
    let clip = u.mvp * vec4<f32>(pos, 1.0);
    let wide = length(vec3<f32>(u.mvp[0].x, u.mvp[1].x, u.mvp[2].x));
    let high = length(vec3<f32>(u.mvp[0].y, u.mvp[1].y, u.mvp[2].y));
    return Out(clip, uv, color, length(vec3<f32>(clip.x / wide, clip.y / high, clip.w)));
}

fn clear_of_fog(depth: f32) -> f32 {
    var fog = 1.0;
    if (u.fog_params.z > 0.5 && u.fog_params.y > u.fog_params.x) {
        fog = clamp((u.fog_params.y - depth) / (u.fog_params.y - u.fog_params.x), 0.0, 1.0);
    }
    return fog;
}
"#;

/// What paints a particle, after [`SPRITE_SHADER`].
const SPRITE_PAINT: &str = r#"
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(3) var samp: sampler;

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(tex, samp, in.uv).rgb * in.color.rgb * (255.0 / 128.0) * clear_of_fog(in.depth), 0.0);
}
"#;

/// What paints light without a texture.
const BEAM_PAINT: &str = r#"
@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color.rgb * (1.0 + in.uv.y) * mix(1.0, clear_of_fog(in.depth), in.uv.x), 0.0);
}
"#;

/// What paints an opening: the colour behind the room that shows in it.
const FILL_PAINT: &str = r#"
@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(u.fog_color.rgb, 0.0);
}
"#;

/// What paints a shadow: it hides what is behind, and is itself lost in the fog.
const SHADOW_PAINT: &str = r#"
@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, in.color.a * clear_of_fog(in.depth));
}
"#;

/// How a material goes into the picture, and whether it has holes.
fn painted(scene: &RenderScene, material: u16) -> (Paint, bool) {
    let entry = scene.material_pages.get(usize::from(material) - 1).copied().flatten().unwrap_or(0);
    (Paint::of(entry), entry & HOLES != 0)
}

/// Where a corner of a room's face is on its page. The corners that are farthest
/// right and lowest are stored two texels before the edge of the picture.
fn to_the_edge(uvs: &[[u8; 2]], index: usize) -> [f32; 2] {
    let first = index - index % 3;
    let Some(face) = uvs.get(first..first + 3) else { return [0.0; 2] };
    [0, 1].map(|axis| {
        let (side, last) = (face[index - first][axis], face.iter().map(|corner| corner[axis]).max());
        f32::from(side) + if Some(side) == last { 2.0 } else { 0.0 }
    })
}

/// The faces that mix with what is behind them, in the order to draw them.
fn mixed_ranges<'a>(scene: &RenderScene, merged: &'a MergedMesh) -> Vec<(Paint, &'a (Option<ScreenPart>, u16, u32, u32))> {
    let mut mixed: Vec<_> = merged.ranges.iter().map(|range| (painted(scene, range.1).0, range)).filter(|(paint, _)| *paint != Paint::Solid).collect();
    mixed.sort_by_key(|(paint, _)| *paint);
    mixed
}

/// How much of it is drawn and how much it hides, for a [`Paint`] that mixes.
fn mixing(paint: Paint) -> (f64, f64) {
    match paint {
        Paint::Solid => (1.0, 1.0),
        Paint::Half => (0.5, 0.5),
        Paint::Added => (1.0, 0.0),
        Paint::HalfAdded => (0.5, 0.0),
    }
}

/// The pixels of a screen part: `x, y, width, height`, rounded outwards.
fn scissor(part: ScreenPart, width: u32, height: u32) -> [u32; 4] {
    let low = |side: u16, size: u32| u32::from(side) * size / u32::from(u16::MAX);
    let high = |side: u16, size: u32| (u32::from(side) * size).div_ceil(u32::from(u16::MAX));
    let (x, y) = (low(part[0], width), low(part[1], height));
    [x, y, high(part[2], width) - x, high(part[3], height) - y]
}

/// The level back colour as a clear value. Clear values are linear, so an
/// sRGB surface gets the byte colour decoded to keep the authored 8-bit value.
/// The window's colours as they are shown, when the surface allows that view.
fn shown_format(config: &wgpu::SurfaceConfiguration) -> wgpu::TextureFormat {
    config.view_formats.first().copied().unwrap_or(config.format)
}

/// A triangle over the whole picture whose blend constant is added to it or,
/// with a reverse subtraction, taken from it.
fn whole_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat, operation: wgpu::BlendOperation) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("engine fade"),
        source: wgpu::ShaderSource::Wgsl(
            "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
                return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
            }
            @fragment fn fs() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }"
                .into(),
        ),
    });
    let take = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Constant,
        dst_factor: wgpu::BlendFactor::One,
        operation,
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("engine fade"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState { color: take, alpha: wgpu::BlendComponent::OVER }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn clear_color(rgb: [u8; 3], format: wgpu::TextureFormat) -> wgpu::Color {
    let [r, g, b] = rgb.map(|byte| linear_channel(byte, format));
    wgpu::Color { r, g, b, a: 1.0 }
}

/// One authored byte as a linear channel, decoded when the surface is sRGB.
/// Shared by the clear value and the fog colour so both fade to the same tone.
fn linear_channel(byte: u8, format: wgpu::TextureFormat) -> f64 {
    let value = f64::from(byte) / 255.0;
    if !format.is_srgb() {
        value
    } else if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn material_bind_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    textures: &MaterialTextures,
    label: &str,
) -> wgpu::BindGroup {
    let diffuse = render::upload_rgba_texture(device, queue, &textures.diffuse, label);
    let normal = render::upload_rgba_texture(device, queue, &textures.normal, label);
    let specular = render::upload_rgba_texture(device, queue, &textures.specular, label);
    let diffuse = diffuse.create_view(&wgpu::TextureViewDescriptor::default());
    let normal = normal.create_view(&wgpu::TextureViewDescriptor::default());
    let specular = specular.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&diffuse),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&normal),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&specular),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn upload_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &mut wgpu::Buffer,
    capacity: &mut u64,
    bytes: &[u8],
    usage: wgpu::BufferUsages,
    label: &str,
) {
    let mut padded = bytes.to_vec();
    while padded.len() % 4 != 0 {
        padded.push(0);
    }
    let size = padded.len().max(4) as u64;
    if size > *capacity {
        *buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        *capacity = size;
    }
    if !padded.is_empty() {
        queue.write_buffer(buffer, 0, &padded);
    }
}

/// What a window draws over the scene, such as the editor's panels.
pub(crate) trait Overlay {
    fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView);
}

/// wgpu backend over one window.
pub struct WgpuBackend {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    /// The faces with holes.
    holes_pipeline: wgpu::RenderPipeline,
    faint_pipeline: wgpu::RenderPipeline,
    /// The faces that mix, by [`Paint`] after the solid one.
    mixed_pipelines: [wgpu::RenderPipeline; 3],
    /// Takes `black` from the whole picture, for fades.
    black_pipeline: wgpu::RenderPipeline,
    /// Adds light to it.
    flash_pipeline: wgpu::RenderPipeline,
    sprite_pipeline: wgpu::RenderPipeline,
    beam_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    black: f32,
    /// The fade takes what is written over the picture too.
    black_over: bool,
    /// For how many ticks the picture has turned, while it does.
    turned: Option<u32>,
    turning: Option<Turning>,
    /// For what no warp gate cuts, the room it stands in and the one behind.
    /// Three for each air: a room whole, and the two sides of a warp gate.
    uniforms: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    uniform_layout: wgpu::BindGroupLayout,
    fill_pipeline: wgpu::RenderPipeline,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    depth_view: wgpu::TextureView,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    vertex_capacity: u64,
    index_capacity: u64,
    flat: wgpu::BindGroup,
    textures: BTreeMap<u16, wgpu::BindGroup>,
    bank: PageBank,
}

impl WgpuBackend {
    /// Open the GPU for `window` and prepare the shared textured pipeline.
    pub fn new(window: Arc<Window>, bank: PageBank) -> Result<Self, RenderError> {
        let core = pollster::block_on(render::open_core(window, "engine play"))
            .map_err(RenderError::Surface)?;
        let render::GpuCore {
            surface,
            device,
            queue,
            mut config,
            unencoded,
        } = core;
        if let Some(format) = unencoded {
            config.format = format;
            surface.configure(&device, &config);
        }

        let uniform_layout =
            render::textured_uniform_layout(&device, "engine uniform layout");

        let texture_layout = render::textured_texture_layout(&device, "engine texture layout");
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("engine sampler"),
            // The original's classic look: each texel is a sharp square.
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        // All is drawn in the values that are shown, as the original does.
        let shown = shown_format(&config);
        let layouts = [&uniform_layout, &texture_layout];
        let faces = |faces, label| render::build_face_pipeline(&device, shown, layouts, faces, [!shown.is_srgb(), true], label);
        let pipeline = faces(Faces::Solid, "engine play");
        let holes_pipeline = faces(Faces::Holes, "engine holes");
        let faint_pipeline = faces(Faces::Faint, "engine transparent bodies");
        let black_pipeline = whole_pipeline(&device, shown, wgpu::BlendOperation::ReverseSubtract);
        let flash_pipeline = whole_pipeline(&device, shown, wgpu::BlendOperation::Add);
        let mixed_pipelines = [Paint::Half, Paint::Added, Paint::HalfAdded].map(|paint| {
            let (light, cover) = mixing(paint);
            faces(Faces::Mixed { light, cover }, "engine mixed faces")
        });
        let fill_pipeline = sprite_pipeline(&device, shown, &layouts[..1], FILL_PAINT, wgpu::BlendFactor::Zero);
        let shadow_pipeline = sprite_pipeline(&device, shown, &layouts[..1], SHADOW_PAINT, wgpu::BlendFactor::OneMinusSrcAlpha);
        let beam_pipeline = sprite_pipeline(&device, shown, &layouts[..1], BEAM_PAINT, wgpu::BlendFactor::One);
        let sprite_pipeline = sprite_pipeline(&device, shown, &layouts, SPRITE_PAINT, wgpu::BlendFactor::One);
        let depth_view =
            render::make_depth_view(&device, config.width, config.height, "engine depth");
        let flat = material_bind_group(
            &device,
            &queue,
            &texture_layout,
            &sampler,
            &object_texture::flat_textures(),
            "engine flat material",
        );
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("engine vertices"),
            size: 4,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("engine indices"),
            size: 4,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Self {
            surface,
            device,
            queue,
            config,
            pipeline,
            holes_pipeline,
            faint_pipeline,
            mixed_pipelines,
            black_pipeline,
            flash_pipeline,
            sprite_pipeline,
            beam_pipeline,
            shadow_pipeline,
            black: 0.0,
            black_over: false,
            turned: None,
            turning: None,
            uniforms: Vec::new(),
            uniform_layout,
            fill_pipeline,
            texture_layout,
            sampler,
            depth_view,
            vertex_buffer,
            index_buffer,
            vertex_capacity: 4,
            index_capacity: 4,
            flat,
            textures: BTreeMap::new(),
            bank,
        })
    }

    /// Current surface aspect ratio.
    pub(crate) fn aspect(&self) -> f32 {
        self.config.width.max(1) as f32 / self.config.height.max(1) as f32
    }

    pub(crate) fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub(crate) fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// The format an [`Overlay`] draws on: its colours mix as they are shown.
    pub(crate) fn format(&self) -> wgpu::TextureFormat {
        shown_format(&self.config)
    }

    /// Take this much, 0 to 1, from every colour of the next pictures.
    pub(crate) fn set_black(&mut self, black: f32) {
        self.black = black;
    }

    /// The picture that is drawn first with this turns from then on, instead of
    /// the scene.
    pub(crate) fn set_turned(&mut self, ticks: Option<u32>) {
        self.turned = ticks;
        if ticks.is_none() {
            self.turning = None;
        }
    }

    /// Whether `page` can be drawn. A scene that names another is refused.
    pub(crate) fn has_page(&mut self, page: u16) -> bool {
        self.ensure_texture(page).is_ok()
    }

    /// Draw `scene` inside `area` (`x, y, width, height` in pixels) and
    /// `overlay` over the whole window.
    pub(crate) fn draw_under(
        &mut self,
        scene: &RenderScene,
        area: [f32; 4],
        overlay: &mut dyn Overlay,
    ) -> Result<(), RenderError> {
        self.draw_scene(scene, Some((area, overlay)))
    }

    /// Draw `overlay` alone, with `black` taken from it too.
    pub(crate) fn draw_page(&mut self, overlay: &mut dyn Overlay, black: f32) -> Result<(), RenderError> {
        (self.black, self.black_over) = (black, true);
        let area = [0.0, 0.0, self.config.width as f32, self.config.height as f32];
        let drawn = self.draw_scene(&RenderScene::default(), Some((area, overlay)));
        self.black_over = false;
        drawn
    }

    /// Ready the page of an entry of the scene's list.
    fn ensure_texture(&mut self, entry: u16) -> Result<(), RenderError> {
        let page = entry & TEXTURE_PAGE_MASK;
        if self.textures.contains_key(&page) {
            return Ok(());
        }
        let image = self
            .bank
            .decode_page(page)
            .map_err(|error| RenderError::Texture(error.to_string()))?;
        let flat = object_texture::flat_textures();
        let material = MaterialTextures {
            diffuse: image,
            normal: flat.normal,
            specular: flat.specular,
        };
        let bind_group = material_bind_group(
            &self.device,
            &self.queue,
            &self.texture_layout,
            &self.sampler,
            &material,
            "engine page material",
        );
        self.textures.insert(page, bind_group);
        Ok(())
    }

    fn clear_frame(&mut self, scene: &RenderScene) -> Result<(), RenderError> {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => return Ok(()),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("engine clear"),
            });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("engine clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color(scene.background, self.config.format)),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                multiview_mask: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(frame);
        Ok(())
    }
}

impl RenderBackend for WgpuBackend {
    fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
            self.depth_view =
                render::make_depth_view(&self.device, width, height, "engine depth");
        }
    }

    fn draw(&mut self, scene: &RenderScene) -> Result<(), RenderError> {
        self.draw_scene(scene, None)
    }
}

impl WgpuBackend {
    /// The texture of a material, which was made ready before the pass.
    fn material(&self, scene: &RenderScene, material: u16) -> &wgpu::BindGroup {
        match scene.material_pages.get(usize::from(material) - 1).copied().flatten() {
            None => &self.flat,
            Some(entry) => &self.textures[&(entry & TEXTURE_PAGE_MASK)],
        }
    }

    fn draw_scene(
        &mut self,
        scene: &RenderScene,
        overlay: Option<([f32; 4], &mut dyn Overlay)>,
    ) -> Result<(), RenderError> {
        if self.turning.is_some() {
            return self.draw_turned();
        }
        let merged = merge_scene(scene);
        if overlay.is_none() && (merged.vertices.is_empty() || merged.indices.is_empty()) {
            return self.clear_frame(scene);
        }

        for page in scene.material_pages.iter().flatten() {
            self.ensure_texture(*page)?;
        }
        for (_, page, ..) in &merged.sprites {
            self.ensure_texture(*page)?;
        }

        let format = shown_format(&self.config);
        let mut uniform = [0u8; UNIFORM_BYTES as usize];
        uniform[..64].copy_from_slice(&render::mat_bytes(&scene.camera.mvp));
        for (slot, mark) in merged.marks.iter().enumerate() {
            let ([x, y, z], [r, g, b]) = (mark.at, mark.colour);
            for (part, value) in [x, y, z, mark.reach, r, g, b, mark.strength].iter().enumerate() {
                uniform[render::MARKS_AT + slot * 32 + part * 4..][..4].copy_from_slice(&value.to_le_bytes());
            }
        }
        let airs: Vec<_> = std::iter::once((scene.background, scene.fog)).chain(scene.airs.iter().map(|air| (air.back, air.fog))).collect();
        while self.uniforms.len() < 3 * airs.len() {
            self.uniforms.push(uniform_group(&self.device, &self.uniform_layout));
        }
        let all = airs.iter().flat_map(|air| [0.0f32, 1.0, -1.0].map(|side| (air, side)));
        for ((buffer, _), ((back, fog), side)) in self.uniforms.iter().zip(all) {
            let [r, g, b] = back.map(|byte| linear_channel(byte, format) as f32);
            for (slot, value) in [r, g, b, 1.0].into_iter().chain(scene.fog_params(*fog)).enumerate() {
                uniform[64 + slot * 4..][..4].copy_from_slice(&value.to_le_bytes());
            }
            if let Some(gate) = &scene.gate {
                let [x, y, z] = gate.sides[0];
                let rest = gate.sides[1..].iter().map(|side| [side[0], side[1], side[2], 0.0]);
                let rows = std::iter::once([x, y, z, side]).chain(rest).chain([gate.plane]);
                for (slot, value) in rows.flatten().enumerate() {
                    uniform[96 + slot * 4..][..4].copy_from_slice(&value.to_le_bytes());
                }
            }
            self.queue.write_buffer(buffer, 0, &uniform);
        }
        // The room a draw belongs to tells how the gate cuts it.
        let cut = |part: &Option<ScreenPart>| match (&scene.gate, part) {
            (Some(_), None) => 1,
            (Some(gate), Some(part)) if gate.part == *part => 2,
            _ => 0,
        };
        // What shows in a part of the screen is in the air of the room there.
        let air = |part: &Option<ScreenPart>| 3 * part.and_then(|part| scene.airs.iter().position(|air| air.part == part)).map_or(0, |air| air + 1);
        let vertex_bytes: &[u8] = bytemuck::cast_slice(&merged.vertices);
        upload_buffer(
            &self.device,
            &self.queue,
            &mut self.vertex_buffer,
            &mut self.vertex_capacity,
            vertex_bytes,
            wgpu::BufferUsages::VERTEX,
            "engine vertices",
        );
        let mut index_bytes = Vec::with_capacity(merged.indices.len() * 4);
        for index in &merged.indices {
            index_bytes.extend_from_slice(&index.to_le_bytes());
        }
        upload_buffer(
            &self.device,
            &self.queue,
            &mut self.index_buffer,
            &mut self.index_capacity,
            &index_bytes,
            wgpu::BufferUsages::INDEX,
            "engine indices",
        );

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => return Ok(()),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
        };
        let window = frame.texture.create_view(&wgpu::TextureViewDescriptor { format: Some(format), ..Default::default() });
        let mut turning = self.turned.map(|_| Turning::new(&self.device, format, [self.config.width, self.config.height]));
        let shown = turning.as_ref().map_or(&window, Turning::first).clone();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("engine play"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("engine play"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &shown,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color(scene.background, format)),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                multiview_mask: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if let Some(([x, y, width, height], _)) = &overlay {
                pass.set_viewport(*x, *y, *width, *height, 0.0, 1.0);
            }
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            for (part, start, count) in &merged.openings {
                pass.set_bind_group(0, &self.uniforms[air(part)].1, &[]);
                let [x, y, width, height] =
                    scissor(part.unwrap_or(WHOLE_SCREEN), self.config.width, self.config.height);
                pass.set_scissor_rect(x, y, width, height);
                pass.set_pipeline(&self.fill_pipeline);
                pass.draw_indexed(*start..*start + *count, 0, 0..1);
            }
            for (part, material, start, count) in &merged.ranges {
                pass.set_bind_group(0, &self.uniforms[air(part) + cut(part)].1, &[]);
                let (paint, holes) = painted(scene, *material);
                if paint != Paint::Solid {
                    continue;
                }
                pass.set_pipeline(if holes { &self.holes_pipeline } else { &self.pipeline });
                let [x, y, width, height] =
                    scissor(part.unwrap_or(WHOLE_SCREEN), self.config.width, self.config.height);
                pass.set_scissor_rect(x, y, width, height);
                pass.set_bind_group(1, self.material(scene, *material), &[]);
                pass.draw_indexed(*start..*start + *count, 0, 0..1);
            }
        }
        let mixed = mixed_ranges(scene, &merged);
        if !merged.faint.is_empty() || !mixed.is_empty() || !merged.sprites.is_empty() || !merged.beams.is_empty() || !merged.shadows.is_empty() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("engine mixed"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &shown,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                multiview_mask: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if let Some(([x, y, width, height], _)) = &overlay {
                pass.set_viewport(*x, *y, *width, *height, 0.0, 1.0);
            }
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            // They lie on the solid floor, under all that is seen through.
            for (part, start, count) in &merged.shadows {
                pass.set_bind_group(0, &self.uniforms[air(part)].1, &[]);
                let [x, y, width, height] =
                    scissor(part.unwrap_or(WHOLE_SCREEN), self.config.width, self.config.height);
                pass.set_scissor_rect(x, y, width, height);
                pass.set_pipeline(&self.shadow_pipeline);
                pass.draw_indexed(*start..*start + *count, 0, 0..1);
            }
            let faint = merged.faint.iter().map(|range| (&self.faint_pipeline, range));
            let mixed = mixed.into_iter().map(|(paint, range)| (&self.mixed_pipelines[paint as usize - 1], range));
            for (pipeline, (part, material, start, count)) in faint.chain(mixed) {
                pass.set_bind_group(0, &self.uniforms[air(part) + cut(part)].1, &[]);
                let [x, y, width, height] =
                    scissor(part.unwrap_or(WHOLE_SCREEN), self.config.width, self.config.height);
                pass.set_scissor_rect(x, y, width, height);
                pass.set_pipeline(pipeline);
                pass.set_bind_group(1, self.material(scene, *material), &[]);
                pass.draw_indexed(*start..*start + *count, 0, 0..1);
            }
            for (part, page, start, count) in &merged.sprites {
                pass.set_bind_group(0, &self.uniforms[air(part)].1, &[]);
                let [x, y, width, height] =
                    scissor(part.unwrap_or(WHOLE_SCREEN), self.config.width, self.config.height);
                pass.set_scissor_rect(x, y, width, height);
                pass.set_pipeline(&self.sprite_pipeline);
                pass.set_bind_group(1, &self.textures[page], &[]);
                pass.draw_indexed(*start..*start + *count, 0, 0..1);
            }
            for (part, start, count) in &merged.beams {
                pass.set_bind_group(0, &self.uniforms[air(part)].1, &[]);
                let [x, y, width, height] =
                    scissor(part.unwrap_or(WHOLE_SCREEN), self.config.width, self.config.height);
                pass.set_scissor_rect(x, y, width, height);
                pass.set_pipeline(&self.beam_pipeline);
                pass.draw_indexed(*start..*start + *count, 0, 0..1);
            }
        }
        let mut overlay = overlay.map(|(_, overlay)| overlay);
        if self.black_over
            && let Some(overlay) = overlay.take()
        {
            overlay.draw(&self.device, &self.queue, &mut encoder, &shown);
        }
        for (part, pipeline) in [(scene.flash, &self.flash_pipeline), ([self.black; 3], &self.black_pipeline)] {
            if part.iter().all(|part| *part <= 0.0) {
                continue;
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("engine fade"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &shown,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                multiview_mask: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            let [r, g, b] = part.map(|part| linear_channel((part * 255.0).round() as u8, format));
            pass.set_pipeline(pipeline);
            pass.set_blend_constant(wgpu::Color { r, g, b, a: 0.0 });
            pass.draw(0..3, 0..1);
        }
        if let Some(overlay) = overlay {
            overlay.draw(&self.device, &self.queue, &mut encoder, &shown);
        }
        if let (Some(turning), Some(ticks)) = (&mut turning, self.turned) {
            turning.draw(&mut encoder, &window, ticks);
        }
        self.turning = turning;
        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(frame);
        Ok(())
    }

    /// Draw the picture that turns, without a scene.
    fn draw_turned(&mut self) -> Result<(), RenderError> {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => return Ok(()),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
        };
        let format = Some(shown_format(&self.config));
        let window = frame.texture.create_view(&wgpu::TextureViewDescriptor { format, ..Default::default() });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("engine turning") });
        if let (Some(turning), Some(ticks)) = (&mut self.turning, self.turned) {
            turning.draw(&mut encoder, &window, ticks);
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(frame);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::merge_scene;
    use crate::engine::glows::{Beam, Shape};
    use crate::object::Paint;
    use crate::engine::scene::{
        CameraView, DrawItem, MeshData, MeshHandle, RenderScene, SceneTransform, Sprite,
    };

    fn mesh(material: u16) -> MeshData {
        MeshData {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
            uvs: vec![[0, 0], [255, 0], [0, 255]],
            indices: vec![0, 1, 2],
            material_indices: vec![material, material, material],
            colors: Vec::new(),
            lit: false,
            ..MeshData::default()
        }
    }

    #[test]
    fn the_picture_of_a_rooms_face_goes_to_its_edge() {
        let mut scene = scene();
        let uvs = vec![[192, 0], [254, 0], [254, 62]];
        for (room, last) in [(false, [254.0, 62.0]), (true, [256.0, 64.0])] {
            for mesh in &mut scene.meshes {
                (mesh.uvs, mesh.room) = (uvs.clone(), room);
            }
            let merged = merge_scene(&scene);
            assert_eq!(merged.vertices[0].uv, [192.0 / 256.0, 0.0]);
            assert_eq!(merged.vertices[1].uv, [last[0] / 256.0, 0.0]);
            assert_eq!(merged.vertices[2].uv, last.map(|side| side / 256.0));
        }
    }

    fn scene() -> RenderScene {
        RenderScene {
            camera: CameraView::identity(),
            transform: SceneTransform {
                center: [0.0, 0.0, 0.0],
                scale: 1.0,
            },
            items: vec![
                DrawItem {
                    mesh: MeshHandle(0),
                    world: [0, 0, 0],
                    visible: true,
                    class: 0xFF,
                    part: None,
                },
                DrawItem {
                    mesh: MeshHandle(1),
                    world: [10, 0, 0],
                    visible: true,
                    class: 4,
                    part: None,
                },
                DrawItem {
                    mesh: MeshHandle(1),
                    world: [20, 0, 0],
                    visible: false,
                    class: 4,
                    part: None,
                },
            ],
            meshes: vec![mesh(1), mesh(2)],
            material_pages: vec![None, Some(7)],
            background: [0; 3],
            fog: None,
            sprites: Vec::new(),
            beams: Vec::new(),
            shadows: Vec::new(),
            flash: [0.0; 3],
            gate: None,
            airs: Vec::new(),
        }
    }

    #[test]
    fn an_item_limited_to_a_part_of_the_screen_gets_its_own_ranges() {
        let mut scene = scene();
        let part = [0, 0, 32768, 65535];
        scene.items[2] = DrawItem { mesh: MeshHandle(0), world: [0; 3], visible: true, class: 0xFF, part: Some(part) };
        let merged = merge_scene(&scene);
        assert_eq!(merged.ranges, vec![(None, 1, 0, 3), (None, 2, 3, 3), (Some(part), 1, 6, 3)]);
        assert_eq!(super::scissor(part, 800, 600), [0, 0, 401, 600]);
        assert_eq!(super::scissor(super::WHOLE_SCREEN, 801, 599), [0, 0, 801, 599]);
    }

    #[test]
    fn the_solid_faces_of_a_transparent_body_are_drawn_apart() {
        let mut scene = scene();
        scene.material_pages = vec![None, Some(7 | 0xC000)];
        scene.meshes[0].faint = 0x800;
        (scene.meshes[1].faint, scene.items[2].visible) = (0x400, true);
        let merged = merge_scene(&scene);
        assert_eq!(merged.faint, [(None, 1, 6, 3)], "light goes on being added");
        assert_eq!(merged.ranges, [(None, 2, 0, 6)]);
        let marked: Vec<_> = merged.vertices.iter().map(|vertex| vertex.marked).step_by(3).collect();
        assert_eq!(marked, [0x800 << 16, 0x400 << 16, 0x400 << 16]);
        scene.meshes[0].faint = 0x1000;
        assert!(merge_scene(&scene).faint.is_empty(), "nothing is left of it");
    }

    #[test]
    fn faces_that_mix_come_after_the_solid_ones_and_light_comes_last() {
        let mut scene = scene();
        // Half light of page 7, light of page 8 with holes, and half of page 9.
        scene.material_pages = vec![None, Some(7 | 0xC000), Some(8 | 0x6000), Some(9 | 0x8000)];
        scene.meshes.extend([mesh(3), mesh(4)]);
        for at in [2, 3] {
            scene.items.push(DrawItem { mesh: MeshHandle(at), world: [0; 3], visible: true, class: 0xFF, part: None });
        }
        let merged = merge_scene(&scene);
        let order: Vec<_> = super::mixed_ranges(&scene, &merged).iter().map(|(paint, range)| (*paint, range.1)).collect();
        assert_eq!(order, [(Paint::Half, 4), (Paint::Added, 3), (Paint::HalfAdded, 2)]);
        assert_eq!((super::painted(&scene, 1), super::painted(&scene, 3)), ((Paint::Solid, false), (Paint::Added, true)));
    }

    #[test]
    fn particles_face_the_camera_after_the_meshes() {
        let mut scene = scene();
        let light = Sprite { at: [5.0, 0.0, 0.0], half: 2.0, page: 9, uv: [0, 0, 255, 51], colour: [240, 64, 0], part: None, flat: false };
        scene.sprites = vec![Sprite { page: 11, ..light }, light, light];
        let merged = merge_scene(&scene);
        assert_eq!(merged.sprites, vec![(None, 9, 6, 12), (None, 11, 18, 6)]);
        assert_eq!((merged.vertices[6].pos, merged.vertices[6].uv), ([3.0, 2.0, 0.0], [0.0; 2]), "top left");
        assert_eq!((merged.vertices[9].pos, merged.vertices[9].uv), ([7.0, -2.0, 0.0], [255.0 / 256.0, 51.0 / 256.0]), "bottom right");
    }

    #[test]
    fn light_without_a_texture_gets_a_range_for_each_part_of_the_screen() {
        let mut scene = scene();
        let line = Shape::Line { ends: [[0.0; 3], [10.0, 0.0, 0.0]], colours: [[1, 2, 3]; 2] };
        let oval = Shape::Oval { at: [5.0, 0.0, 0.0], half: [2.0; 2], turn: 0.0, colour: [9; 3] };
        let part = Some([0, 0, 32768, 65535]);
        scene.beams = vec![Beam { shape: oval, part }, Beam { shape: line, part: None }, Beam { shape: line, part: None }];
        let merged = merge_scene(&scene);
        assert_eq!(merged.beams, vec![(None, 6, 12), (part, 18, 48)]);
        assert_eq!((merged.vertices[6].pos, merged.vertices[6].uv, merged.vertices[6].color), ([0.0, -1.0, 0.0], [0.0; 2], 0x0003_0201));
        assert_eq!((merged.vertices[18].pos, merged.vertices[18].uv), ([5.0, 0.0, 0.0], [1.0, 0.0]), "it fades in the fog");
    }

    #[test]
    fn a_shadow_goes_in_with_how_dark_it_is() {
        let mut scene = scene();
        let part = Some([0, 0, 32768, 65535]);
        scene.shadows = vec![crate::engine::shadows::Shadow::new([[0; 3], [0, 100, 0]], 8, part)];
        let merged = merge_scene(&scene);
        assert_eq!(merged.shadows, vec![(part, 6, 48)]);
        assert_eq!([6, 7].map(|corner: usize| merged.vertices[corner].color), [0xC000_0000, 0], "black in the middle, nothing at the rim");
    }

    #[test]
    fn the_merge_skips_invisible_items_and_applies_the_world_offset() {
        let merged = merge_scene(&scene());
        assert_eq!(merged.vertices.len(), 6, "two visible triangles");
        assert_eq!(merged.vertices[0].pos, [0.0, 0.0, 0.0]);
        assert_eq!(
            merged.vertices[3].pos,
            [10.0, 0.0, 0.0],
            "the second item is translated by its integer world position"
        );
        assert_eq!(merged.indices, vec![0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn what_flies_apart_is_seen_from_behind_too() {
        let mut scene = scene();
        scene.meshes[1].both_sides = true;
        let merged = merge_scene(&scene);
        assert_eq!(merged.indices, [0, 1, 2, 3, 4, 5, 3, 5, 4]);
        assert_eq!(merged.ranges, [(None, 1, 0, 3), (None, 2, 3, 6)]);
    }

    #[test]
    fn the_merge_groups_indices_by_material_in_ascending_order() {
        let merged = merge_scene(&scene());
        assert_eq!(merged.ranges, vec![(None, 1, 0, 3), (None, 2, 3, 3)]);
    }

    #[test]
    fn a_packed_vertex_colour_round_trips_at_offset_twenty() {
        let mut scene = scene();
        scene.meshes[0].colors = vec![[0x12, 0x34, 0x56]; 3];
        let merged = merge_scene(&scene);
        let bytes = bytemuck::bytes_of(&merged.vertices[0]);
        assert_eq!(&bytes[20..24], &[0x12, 0x34, 0x56, 0xFF], "opaque little-endian rgb");
        let white = bytemuck::bytes_of(&merged.vertices[3]);
        assert_eq!(
            &white[20..24],
            &[0xFF, 0xFF, 0xFF, 0xFF],
            "a mesh without a colour list draws white"
        );
    }

    #[test]
    fn the_merge_is_deterministic() {
        let first = merge_scene(&scene());
        let second = merge_scene(&scene());
        assert_eq!(first, second);
    }
}
