//! Draws a `Scene` to the window.

use std::{path::Path, sync::Arc};

use glam::Mat4;
use winit::window::Window;

use crate::clouds::{Clouds, SHADOW_MAP_SIZE};
use crate::gpu::Gpu;
use crate::model::Model;
use crate::scene::Scene;
use crate::shader::{self, FrameUniform, Layouts, ObjectUniform};
use crate::sky::Sky;
use crate::texture::Texture;
use crate::water::Water;

pub struct Renderer {
    gpu: Gpu,
    layouts: Layouts,
    model_pipeline: wgpu::RenderPipeline,
    sky: Sky,
    water: Water,
    clouds: Clouds,
    frame: FrameBinding,
    /// The depth buffer, for shaders that read it.
    scene_depth: wgpu::BindGroup,
    objects: ObjectBinding,
}

impl Renderer {
    pub fn new(window: Arc<Window>) -> anyhow::Result<Self> {
        let gpu = pollster::block_on(Gpu::new(window))?;
        let format = gpu.config.format;
        let layouts = Layouts::new(&gpu.device);
        Ok(Self {
            model_pipeline: shader::model_pipeline(&gpu.device, &layouts, format),
            sky: Sky::new(&gpu.device, format, &layouts),
            water: Water::new(&gpu.device, format, &layouts),
            clouds: Clouds::new(&gpu.device, &gpu.queue, format, &layouts),
            frame: FrameBinding::new(&gpu.device, &layouts.frame),
            scene_depth: scene_depth_binding(&gpu.device, &layouts, &gpu.depth),
            objects: ObjectBinding::new(&gpu.device, &layouts.object, 16),
            layouts,
            gpu,
        })
    }

    pub fn load_model(&self, path: &Path) -> anyhow::Result<Model> {
        Model::load(
            &self.gpu.device,
            &self.gpu.queue,
            &self.layouts.material,
            path,
        )
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.gpu.resize(width, height);
        self.scene_depth = scene_depth_binding(&self.gpu.device, &self.layouts, &self.gpu.depth);
    }

    /// Returns false if the window is hidden, so there is no point in drawing
    /// again until it reappears.
    pub fn render(&mut self, scene: &Scene) -> bool {
        let frame = match self.gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.gpu
                    .surface
                    .configure(&self.gpu.device, &self.gpu.config);
                return true;
            }
            wgpu::CurrentSurfaceTexture::Occluded => return false,
            _ => return true, // skip this frame and try again
        };

        let view = frame.texture.create_view(&Default::default());
        self.draw(&view, scene);
        self.gpu.queue.present(frame);
        true
    }

    fn draw(&mut self, target: &wgpu::TextureView, scene: &Scene) {
        self.frame.write(&self.gpu.queue, scene, self.gpu.aspect());
        self.objects.write(
            &self.gpu.device,
            &self.gpu.queue,
            &self.layouts.object,
            scene.objects().map(|object| object.transform()),
        );

        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.clouds
            .shadow_pass(&mut encoder, &self.frame.bind_group);
        self.main_pass(&mut encoder, target, scene);
        self.overlay_pass(&mut encoder, target);
        self.gpu.queue.submit([encoder.finish()]);
    }

    /// Models and sky.
    fn main_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scene: &Scene,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.gpu.depth.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.model_pipeline);
        pass.set_bind_group(0, &self.frame.bind_group, &[]);
        pass.set_bind_group(1, &self.clouds.lighting, &[]);
        for (index, object) in scene.objects().enumerate() {
            pass.set_bind_group(3, &self.objects.bind_group, &[self.objects.offset(index)]);
            object.model.draw(&mut pass);
        }
        self.sky.draw(&mut pass);
    }

    /// Water and clouds, blended over the finished main pass.
    fn overlay_pass(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("overlay pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_bind_group(0, &self.frame.bind_group, &[]);
        pass.set_bind_group(1, &self.clouds.lighting, &[]);
        pass.set_bind_group(2, &self.scene_depth, &[]);
        self.water.draw(&mut pass);
        self.clouds.draw(&mut pass);
    }
}

fn scene_depth_binding(
    device: &wgpu::Device,
    layouts: &Layouts,
    depth: &Texture,
) -> wgpu::BindGroup {
    shader::bind_group(
        device,
        "scene depth",
        &layouts.scene_depth,
        &[wgpu::BindingResource::TextureView(&depth.view)],
    )
}

/// The uniform buffer with everything that is the same for a whole frame.
struct FrameBinding {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

impl FrameBinding {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame"),
            size: size_of::<FrameUniform>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = shader::bind_group(device, "frame", layout, &[buffer.as_entire_binding()]);
        Self { buffer, bind_group }
    }

    fn write(&self, queue: &wgpu::Queue, scene: &Scene, aspect: f32) {
        let environment = &scene.environment;
        let camera = scene.camera.position();
        let (shadow_center, shadow_size) = environment.shadow_area(camera, SHADOW_MAP_SIZE);
        let uniform = FrameUniform {
            view_proj: scene.camera.view_proj(aspect).to_cols_array_2d(),
            clip_to_offset: scene.camera.clip_to_offset(aspect).to_cols_array_2d(),
            camera_position: camera.to_array(),
            time: environment.time,
            sun_direction: environment.sun_direction.to_array(),
            cloud_coverage: environment.clouds.coverage,
            cloud_bottom: environment.clouds.bottom,
            cloud_top: environment.clouds.top,
            shadow_center: shadow_center.to_array(),
            shadow_size,
            water_level: environment.water.level,
            wave_length: environment.water.wave_length,
            wave_height: environment.water.wave_height,
            haze_distance: environment.haze_distance,
            padding: [0.0; 3],
        };
        queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&uniform));
    }
}

/// One uniform buffer holding every object's transform. Each draw picks its own
/// slot with a dynamic offset.
struct ObjectBinding {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// How many objects fit in the buffer.
    capacity: usize,
    /// Bytes from one slot to the next.
    stride: usize,
}

impl ObjectBinding {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, capacity: usize) -> Self {
        let slot = size_of::<ObjectUniform>();
        let alignment = device.limits().min_uniform_buffer_offset_alignment as usize;
        let stride = slot.next_multiple_of(alignment);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("objects"),
            size: (capacity * stride) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("objects"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(slot as u64),
                }),
            }],
        });
        Self {
            buffer,
            bind_group,
            capacity,
            stride,
        }
    }

    /// Fill the slots in order, growing the buffer first if they don't all fit.
    fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        transforms: impl ExactSizeIterator<Item = Mat4>,
    ) {
        let count = transforms.len();
        if count > self.capacity {
            *self = Self::new(device, layout, count.next_power_of_two());
        }
        let mut bytes = vec![0; count * self.stride];
        for (slot, transform) in bytes.chunks_exact_mut(self.stride).zip(transforms) {
            let uniform = ObjectUniform::new(transform);
            slot[..size_of::<ObjectUniform>()].copy_from_slice(bytemuck::bytes_of(&uniform));
        }
        queue.write_buffer(&self.buffer, 0, &bytes);
    }

    fn offset(&self, index: usize) -> wgpu::DynamicOffset {
        (index * self.stride) as wgpu::DynamicOffset
    }
}
