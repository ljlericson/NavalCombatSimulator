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

/// Must match `Frame` in common.wgsl, which says what everything is.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FrameUniform {
    pub offset_to_clip: [[f32; 4]; 4],
    pub clip_to_offset: [[f32; 4]; 4],
    pub camera_position: [f32; 3],
    pub time: f32,
    pub light_direction: [f32; 3],
    pub cloud_coverage: f32,
    pub light_color: [f32; 3],
    pub exposure: f32,
    pub light_right: [f32; 3],
    pub night: f32,
    pub sun_direction: [f32; 3],
    pub rain: f32,
    pub moon_direction: [f32; 3],
    pub overcast: f32,
    pub cloud_light: [f32; 3],
    pub glow: f32,
    pub bolt: [f32; 4],
    pub cloud_bottom: f32,
    pub cloud_top: f32,
    pub shadow_center: [f32; 2],
    pub shadow_size: f32,
    pub wave_length: f32,
    pub wave_height: f32,
    pub wave_direction: f32,
    pub wind: [f32; 2],
    pub surface_drift: [f32; 2],
    pub cloud_drift: [f32; 2],
    pub white_caps: f32,
    pub haze_distance: f32,
    pub smoke_center: [f32; 3],
    pub smoke_reach: f32,
    pub screen_size: [f32; 2],
    pub tree_distance: f32,
    pub cloud_steps: f32,
    pub smoke_steps: f32,
    pub fine_waves: f32,
    pub shadow_samples: f32,
    pub sun_rays: f32,
}

// WGSL rounds the size of `Frame` up to a multiple of 16.
const _: () = assert!(size_of::<FrameUniform>().is_multiple_of(16));

/// Must match the constants in common.wgsl.
pub const MOST_LAMPS: usize = 32;
pub const MOST_SHADOWS: usize = 8;

/// Must match `Lamp` in common.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LampUniform {
    pub position: [f32; 3],
    pub reach: f32,
    pub color: [f32; 3],
    pub unused: f32,
}

/// Must match `Nearby` in common.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct NearbyUniform {
    pub lamp_count: u32,
    pub shadow_count: u32,
    pub unused: [u32; 2],
    pub lamps: [LampUniform; MOST_LAMPS],
    /// Center and radius.
    pub shadows: [[f32; 4]; MOST_SHADOWS],
}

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
    /// `FrameUniform` and `NearbyUniform`, the sky and the light from it: the same
    /// for a whole frame.
    pub frame: wgpu::BindGroupLayout,
    /// A single uniform buffer.
    pub uniform: wgpu::BindGroupLayout,
    /// Group 1 in lighting.wgsl: the shadows of clouds, ships and smoke.
    pub lighting: wgpu::BindGroupLayout,
    /// Group 1 in cloud_density.wgsl: the 3D noise.
    pub cloud_noise: wgpu::BindGroupLayout,
    /// Group 2 in scene_depth.wgsl: the finished depth buffer.
    pub scene_depth: wgpu::BindGroupLayout,
    /// Group 3 in sea_map.wgsl: where the maps are, the maps and a sampler.
    pub sea_map: wgpu::BindGroupLayout,
    /// Group 1 in outline.wgsl: where the selected objects are. Also for other
    /// pictures that are read pixel by pixel.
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
        let depths = texture(
            wgpu::TextureSampleType::Depth,
            TextureViewDimension::D2Array,
        );
        let comparison = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison);
        let numbers = wgpu::TextureSampleType::Float { filterable: false };
        let heights = texture(numbers, TextureViewDimension::D2);
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);

        Self {
            frame: layout(
                "frame",
                ShaderStages::VERTEX_FRAGMENT,
                &[uniform(false), uniform(false), image, image, sampler],
            ),
            uniform: layout("uniform", ShaderStages::VERTEX_FRAGMENT, &[uniform(false)]),
            lighting: layout(
                "lighting",
                ShaderStages::FRAGMENT,
                &[image, sampler, depths, comparison, image, image],
            ),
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
        None, // nearly all models ask for both sides, and some have holes without
    )
}

/// A pipeline for opaque things made of triangles, sorted by the depth buffer.
/// Triangles that turn the side `cull` to the camera are left out.
pub fn solid_pipeline(
    device: &wgpu::Device,
    label: &str,
    source: &str,
    layouts: &[Option<&wgpu::BindGroupLayout>],
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    target_format: wgpu::TextureFormat,
    cull: Option<wgpu::Face>,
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
    let target = target_format.into();
    pipeline(
        device,
        &Recipe {
            cull,
            depth: Some(depth),
            ..Recipe::new(label, source, layouts, buffers, target)
        },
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
    pipeline(
        device,
        &Recipe::new(label, source, layouts, buffers, target),
    )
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

/// The same, but everything adds light to what is there.
pub fn added(format: wgpu::TextureFormat) -> wgpu::ColorTargetState {
    let add = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::ColorTargetState {
        format,
        blend: Some(wgpu::BlendState {
            color: add,
            alpha: add,
        }),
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
        &Recipe {
            depth: depth_stencil,
            ..Recipe::new(label, source, layouts, &[], target)
        },
    )
}

/// Everything that makes up a pipeline.
pub struct Recipe<'a> {
    pub label: &'a str,
    pub source: &'a str,
    pub vertex: &'a str,
    pub fragment: &'a str,
    pub layouts: &'a [Option<&'a wgpu::BindGroupLayout>],
    pub buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    /// `None` to draw nothing but depth.
    pub target: Option<wgpu::ColorTargetState>,
    pub cull: Option<wgpu::Face>,
    pub depth: Option<wgpu::DepthStencilState>,
}

impl<'a> Recipe<'a> {
    /// Shows both sides of triangles, in a pass without a depth buffer.
    pub fn new(
        label: &'a str,
        source: &'a str,
        layouts: &'a [Option<&'a wgpu::BindGroupLayout>],
        buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
        target: wgpu::ColorTargetState,
    ) -> Self {
        Self {
            label,
            source,
            vertex: "vs_main",
            fragment: "fs_main",
            layouts,
            buffers,
            target: Some(target),
            cull: None,
            depth: None,
        }
    }
}

pub fn pipeline(device: &wgpu::Device, recipe: &Recipe<'_>) -> wgpu::RenderPipeline {
    let label = recipe.label;
    let module = load_module(device, label, recipe.source);
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: recipe.layouts,
        immediate_size: 0,
    });
    let targets = [recipe.target.clone()];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some(recipe.vertex),
            compilation_options: Default::default(),
            buffers: recipe.buffers,
        },
        fragment: recipe.target.is_some().then(|| wgpu::FragmentState {
            module: &module,
            entry_point: Some(recipe.fragment),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: recipe.cull,
            ..Default::default()
        },
        depth_stencil: recipe.depth.clone(),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// The pass for one picture, which is empty at first or keeps what it has.
pub fn begin_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    clear: Option<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}

/// A picture that is drawn by one shader and read by others.
pub fn picture(
    device: &wgpu::Device,
    label: &str,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    texture.create_view(&Default::default())
}

/// Smooth between pixels, and `edge` beyond them.
pub fn smooth_sampler(device: &wgpu::Device, edge: [wgpu::AddressMode; 2]) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        address_mode_u: edge[0],
        address_mode_v: edge[1],
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use wgpu::naga;

    /// Every set of files that is made into one shader somewhere.
    const SHADERS: [&str; 24] = [
        shader_source!("sky_map.wgsl"),
        shader_source!("sky_light.wgsl"),
        shader_source!("sky.wgsl"),
        shader_source!("lighting.wgsl", "default.wgsl"),
        shader_source!("lighting.wgsl", "land.wgsl", "terrain.wgsl"),
        shader_source!("lighting.wgsl", "land.wgsl", "foliage.wgsl"),
        shader_source!("ship_shadow.wgsl"),
        shader_source!("smoke_shape.wgsl", "smoke_shadow.wgsl"),
        shader_source!("cloud_density.wgsl", "cloud_shadow.wgsl"),
        shader_source!("cloud_density.wgsl", "scene_depth.wgsl", "clouds.wgsl"),
        shader_source!(
            "lighting.wgsl",
            "scene_depth.wgsl",
            "smoke_shape.wgsl",
            "smoke.wgsl"
        ),
        shader_source!("scene_depth.wgsl", "sprites.wgsl"),
        shader_source!("scene_depth.wgsl", "rain.wgsl"),
        shader_source!("scene_depth.wgsl", "sea_lines.wgsl"),
        shader_source!(
            "lighting.wgsl",
            "scene_depth.wgsl",
            "waves.wgsl",
            "sea_map.wgsl",
            "water.wgsl"
        ),
        shader_source!("lighting.wgsl", "scene_depth.wgsl", "rays.wgsl"),
        shader_source!("spread_rays.wgsl"),
        shader_source!("scene_depth.wgsl", "corners.wgsl"),
        shader_source!("scene_depth.wgsl", "darken_corners.wgsl"),
        shader_source!("scene_depth.wgsl", "mix_in.wgsl"),
        shader_source!("bloom.wgsl"),
        shader_source!("finish.wgsl"),
        shader_source!("smooth_edges.wgsl"),
        shader_source!("waves.wgsl", "outline_mask.wgsl"),
    ];

    #[test]
    fn shaders_are_valid() {
        let mut problems = Vec::new();
        for source in SHADERS {
            let module = match naga::front::wgsl::parse_str(source) {
                Ok(module) => module,
                Err(e) => {
                    problems.push(e.emit_to_string(source));
                    continue;
                }
            };
            let flags = naga::valid::ValidationFlags::all();
            let all = naga::valid::Capabilities::all();
            if let Err(e) = naga::valid::Validator::new(flags, all).validate(&module) {
                problems.push(e.emit_to_string(source));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}
