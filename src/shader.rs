//! What the Rust and shader sides must agree on: uniforms, bind group layouts
//! and pipelines.

use glam::Mat4;

use crate::model::Vertex;
use crate::texture::Texture;

/// Joins common.wgsl and the given files from shaders/ into one source.
macro_rules! shader_source {
    ($($file:literal),+) => {
        concat!(
            include_str!("../shaders/common.wgsl"),
            $("\n", include_str!(concat!("../shaders/", $file))),+
        )
    };
}
pub(crate) use shader_source;

/// Must match `Frame` in common.wgsl, including the padding.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FrameUniform {
    pub view_proj: [[f32; 4]; 4],
    pub clip_to_offset: [[f32; 4]; 4],
    pub camera_position: [f32; 3],
    pub time: f32,
    pub sun_direction: [f32; 3],
    pub cloud_coverage: f32,
    pub cloud_bottom: f32,
    pub cloud_top: f32,
    pub shadow_center: [f32; 2],
    pub shadow_size: f32,
    pub wave_length: f32,
    pub wave_height: f32,
    pub haze_distance: f32,
    pub tree_distance: f32,
    pub cloud_steps: f32,
    pub padding: [f32; 2],
}

// WGSL rounds the size of `Frame` up to a multiple of 16.
const _: () = assert!(size_of::<FrameUniform>().is_multiple_of(16));

/// Must match `Object` in default.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ObjectUniform {
    pub transform: [[f32; 4]; 4],
}

impl ObjectUniform {
    pub fn new(transform: Mat4) -> Self {
        Self {
            transform: transform.to_cols_array_2d(),
        }
    }
}

/// The bind group layouts, ordered from what changes least to what changes most.
/// Every drawing shader has the frame in group 0; the rest depends on the shader.
pub struct Layouts {
    /// `FrameUniform`: the same for a whole frame.
    pub frame: wgpu::BindGroupLayout,
    /// Group 1 in lighting.wgsl: the cloud shadow map.
    pub lighting: wgpu::BindGroupLayout,
    /// Group 1 in cloud_density.wgsl: the 3D noise.
    pub cloud_noise: wgpu::BindGroupLayout,
    /// Group 2 in scene_depth.wgsl: the finished depth buffer.
    pub scene_depth: wgpu::BindGroupLayout,
    /// Group 3 in sea_map.wgsl: where the maps are, the maps and a sampler.
    pub sea_map: wgpu::BindGroupLayout,
    /// Group 1 in outline.wgsl: where the selected objects are.
    pub mask: wgpu::BindGroupLayout,
    /// Group 2 in land.wgsl: `LandUniform`, heights and surface.
    pub land: wgpu::BindGroupLayout,
    /// Group 2 in default.wgsl: the colour texture. Also for other pictures.
    pub material: wgpu::BindGroupLayout,
    /// Group 3 in default.wgsl: `ObjectUniform`, one slot per object in a shared buffer.
    pub object: wgpu::BindGroupLayout,
}

impl Layouts {
    pub fn new(device: &wgpu::Device) -> Self {
        use wgpu::{ShaderStages, TextureViewDimension};

        // Bindings are numbered in the order they are listed.
        let layout = |label, visibility, types: &[wgpu::BindingType]| {
            let entries: Vec<_> = (0..)
                .zip(types)
                .map(|(binding, &ty)| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility,
                    ty,
                    count: None,
                })
                .collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            })
        };
        let uniform = |has_dynamic_offset| wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset,
            min_binding_size: None,
        };
        let texture = |sample_type, view_dimension| wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        };
        let color = wgpu::TextureSampleType::Float { filterable: true };
        let image = texture(color, TextureViewDimension::D2);
        let maps = texture(color, TextureViewDimension::D2Array);
        let volume = texture(color, TextureViewDimension::D3);
        let depth = texture(wgpu::TextureSampleType::Depth, TextureViewDimension::D2);
        let numbers = wgpu::TextureSampleType::Float { filterable: false };
        let heights = texture(numbers, TextureViewDimension::D2);
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);

        Self {
            frame: layout("frame", ShaderStages::VERTEX_FRAGMENT, &[uniform(false)]),
            lighting: layout("lighting", ShaderStages::FRAGMENT, &[image, sampler]),
            cloud_noise: layout(
                "cloud noise",
                ShaderStages::FRAGMENT,
                &[volume, volume, sampler],
            ),
            scene_depth: layout("scene depth", ShaderStages::FRAGMENT, &[depth]),
            sea_map: layout(
                "sea map",
                ShaderStages::FRAGMENT,
                &[uniform(false), maps, sampler],
            ),
            mask: layout("mask", ShaderStages::FRAGMENT, &[image]),
            land: layout(
                "land",
                ShaderStages::VERTEX_FRAGMENT,
                &[uniform(false), heights, image, sampler],
            ),
            material: layout("material", ShaderStages::FRAGMENT, &[image, sampler]),
            object: layout("object", ShaderStages::VERTEX, &[uniform(true)]),
        }
    }
}

/// A bind group with its resources in the same order as in the layout.
pub fn bind_group(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    resources: &[wgpu::BindingResource<'_>],
) -> wgpu::BindGroup {
    let entries: Vec<_> = (0..)
        .zip(resources)
        .map(|(binding, resource)| wgpu::BindGroupEntry {
            binding,
            resource: resource.clone(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &entries,
    })
}

pub fn model_pipeline(
    device: &wgpu::Device,
    layouts: &Layouts,
    target_format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    solid_pipeline(
        device,
        "model",
        shader_source!("lighting.wgsl", "default.wgsl"),
        &[
            Some(&layouts.frame),
            Some(&layouts.lighting),
            Some(&layouts.material),
            Some(&layouts.object),
        ],
        &[Some(Vertex::layout())],
        target_format,
    )
}

/// A pipeline for opaque things made of triangles, sorted by the depth buffer.
pub fn solid_pipeline(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    layouts: &[Option<&wgpu::BindGroupLayout>],
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    target_format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let depth = wgpu::DepthStencilState {
        format: Texture::DEPTH_FORMAT,
        depth_write_enabled: Some(true),
        // Closer means a larger depth: see `Camera::projection`.
        depth_compare: Some(wgpu::CompareFunction::Greater),
        stencil: Default::default(),
        bias: Default::default(),
    };
    // Front faces are counter-clockwise, which is also wgpu's default.
    let cull = Some(wgpu::Face::Back);
    let target = target_format.into();
    pipeline(
        device,
        label,
        source,
        layouts,
        buffers,
        target,
        cull,
        Some(depth),
    )
}

/// A pipeline for triangles in a pass without a depth buffer. Both sides show.
pub fn overlay_pipeline(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    layouts: &[Option<&wgpu::BindGroupLayout>],
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    target: wgpu::ColorTargetState,
) -> wgpu::RenderPipeline {
    pipeline(device, label, source, layouts, buffers, target, None, None)
}

fn load_module(device: &wgpu::Device, label: &str, source: &str) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

/// For shaders that output premultiplied colour to lay over what is there.
pub fn blended(format: wgpu::TextureFormat) -> wgpu::ColorTargetState {
    wgpu::ColorTargetState {
        format,
        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        write_mask: wgpu::ColorWrites::ALL,
    }
}

/// A pipeline that runs a fragment shader over the whole screen. Draw it with
/// three vertices and no buffers.
pub fn screen_pipeline(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    layouts: &[Option<&wgpu::BindGroupLayout>],
    target: wgpu::ColorTargetState,
    depth_stencil: Option<wgpu::DepthStencilState>,
) -> wgpu::RenderPipeline {
    pipeline(
        device,
        label,
        source,
        layouts,
        &[],
        target,
        None,
        depth_stencil,
    )
}

#[allow(clippy::too_many_arguments, reason = "only for the functions above")]
fn pipeline(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    layouts: &[Option<&wgpu::BindGroupLayout>],
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    target: wgpu::ColorTargetState,
    cull_mode: Option<wgpu::Face>,
    depth_stencil: Option<wgpu::DepthStencilState>,
) -> wgpu::RenderPipeline {
    let module = load_module(device, label, source);
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: layouts,
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(target)],
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode,
            ..Default::default()
        },
        depth_stencil,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
