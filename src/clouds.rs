//! Volumetric clouds and the shadows they cast. The noise they are made of is
//! generated on the GPU at startup; the rest happens in the cloud shaders.

use crate::shader::{self, Layouts, shader_source};

const SHAPE_SIZE: u32 = 128;
const DETAIL_SIZE: u32 = 32;
/// Must match `@workgroup_size` in noise.wgsl.
const WORKGROUP_SIZE: u32 = 4;
const NOISE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Pixels along each side of the shadow map.
pub const SHADOW_MAP_SIZE: u32 = 512;
const SHADOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

pub struct Clouds {
    pipeline: wgpu::RenderPipeline,
    noise: wgpu::BindGroup,
    shadow_pipeline: wgpu::RenderPipeline,
    shadow_map: wgpu::TextureView,
    /// Gives other shaders the shadow map, for use with lighting.wgsl.
    pub lighting: wgpu::BindGroup,
}

impl Clouds {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
        layouts: &Layouts,
    ) -> Self {
        let pipeline = shader::screen_pipeline(
            device,
            "clouds",
            shader_source!("cloud_density.wgsl", "scene_depth.wgsl", "clouds.wgsl"),
            &[
                Some(&layouts.frame),
                Some(&layouts.cloud_noise),
                Some(&layouts.scene_depth),
            ],
            shader::blended(target_format),
            None, // the depth buffer is read in the shader instead
        );
        let shadow_pipeline = shader::screen_pipeline(
            device,
            "cloud shadows",
            shader_source!("cloud_density.wgsl", "cloud_shadow.wgsl"),
            &[Some(&layouts.frame), Some(&layouts.cloud_noise)],
            SHADOW_FORMAT.into(),
            None,
        );

        let module = device.create_shader_module(wgpu::include_wgsl!("../shaders/noise.wgsl"));
        let shape = generate_noise(device, queue, &module, "shape", SHAPE_SIZE);
        let detail = generate_noise(device, queue, &module, "detail", DETAIL_SIZE);
        let sampler = |address_mode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("clouds"),
                address_mode_u: address_mode,
                address_mode_v: address_mode,
                address_mode_w: address_mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        };
        let noise = shader::bind_group(
            device,
            "cloud noise",
            &layouts.cloud_noise,
            &[
                wgpu::BindingResource::TextureView(&shape),
                wgpu::BindingResource::TextureView(&detail),
                wgpu::BindingResource::Sampler(&sampler(wgpu::AddressMode::Repeat)),
            ],
        );

        let shadow_map = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("cloud shadow map"),
                size: wgpu::Extent3d {
                    width: SHADOW_MAP_SIZE,
                    height: SHADOW_MAP_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SHADOW_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let lighting = shader::bind_group(
            device,
            "lighting",
            &layouts.lighting,
            &[
                wgpu::BindingResource::TextureView(&shadow_map),
                wgpu::BindingResource::Sampler(&sampler(wgpu::AddressMode::ClampToEdge)),
            ],
        );

        Self {
            pipeline,
            noise,
            shadow_pipeline,
            shadow_map,
            lighting,
        }
    }

    /// Redraw the shadow map. Must come before anything that uses `lighting`.
    pub fn shadow_pass(&self, encoder: &mut wgpu::CommandEncoder, frame: &wgpu::BindGroup) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cloud shadow pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.shadow_map,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.shadow_pipeline);
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(1, &self.noise, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Needs a pass without a depth attachment. Expects the frame (group 0) and
    /// scene depth (group 2) to be set already.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(1, &self.noise, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Fill a cube-shaped texture using one of the entry points in noise.wgsl.
fn generate_noise(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    module: &wgpu::ShaderModule,
    entry_point: &str,
    size: u32,
) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(entry_point),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: size,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: NOISE_FORMAT,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());

    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry_point),
        layout: None, // derived from the shader
        module,
        entry_point: Some(entry_point),
        compilation_options: Default::default(),
        cache: None,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(entry_point),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    });

    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        let groups = size.div_ceil(WORKGROUP_SIZE);
        pass.dispatch_workgroups(groups, groups, groups);
    }
    queue.submit([encoder.finish()]);
    view
}
