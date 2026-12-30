//! Draws a `Scene` to the window.

use std::{path::Path, rc::Rc, sync::Arc};

use glam::{Mat4, Vec3};
use winit::window::Window;

use crate::clouds::{Clouds, SHADOW_MAP_SIZE};
use crate::data::{BiomeDef, LandPlacement};
use crate::effects::EffectsRenderer;
use crate::gpu::Gpu;
use crate::gui::GuiFrame;
use crate::land::{Land, LandRenderer, Terrain};
use crate::model::Model;
use crate::outline::Outline;
use crate::scene::{ObjectId, Scene};
use crate::sea_lines::{SeaLine, SeaLineRenderer};
use crate::sea_map::SeaMap;
use crate::settings::Graphics;
use crate::shader::{self, FrameUniform, Layouts, ObjectUniform};
use crate::sky::Sky;
use crate::terrain::Heightmap;
use crate::texture::Texture;
use crate::water::Water;

pub struct Renderer {
    gpu: Gpu,
    graphics: Graphics,
    layouts: Layouts,
    model_pipeline: wgpu::RenderPipeline,
    sky: Sky,
    water: Water,
    sea_map: SeaMap,
    sea_lines: SeaLineRenderer,
    effects: EffectsRenderer,
    outline: Outline,
    clouds: Clouds,
    land: LandRenderer,
    gui: egui_wgpu::Renderer,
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
            sea_map: SeaMap::new(&gpu.device, &layouts),
            sea_lines: SeaLineRenderer::new(&gpu.device, format, &layouts),
            effects: EffectsRenderer::new(&gpu.device, &gpu.queue, format, &layouts),
            outline: Outline::new(
                &gpu.device,
                format,
                &layouts,
                gpu.config.width,
                gpu.config.height,
            ),
            clouds: Clouds::new(&gpu.device, &gpu.queue, format, &layouts),
            land: LandRenderer::new(&gpu.device, format, &layouts),
            gui: egui_wgpu::Renderer::new(&gpu.device, format, Default::default()),
            frame: FrameBinding::new(&gpu.device, &layouts.frame),
            scene_depth: scene_depth_binding(&gpu.device, &layouts, &gpu.depth),
            objects: ObjectBinding::new(&gpu.device, &layouts.object, 16),
            graphics: Graphics::default(),
            layouts,
            gpu,
        })
    }

    /// See `Model::load`.
    pub fn load_model(
        &self,
        path: &Path,
        paint: [f32; 3],
        parts: &[[Vec3; 2]],
    ) -> anyhow::Result<Vec<Model>> {
        Model::load(
            &self.gpu.device,
            &self.gpu.queue,
            &self.layouts.material,
            path,
            paint,
            parts,
        )
    }

    pub fn create_terrain(&self, heightmap: Heightmap, biome: &BiomeDef) -> Terrain {
        Terrain::new(&self.gpu.device, &self.gpu.queue, heightmap, biome)
    }

    pub fn place_land(&self, terrain: Rc<Terrain>, placement: &LandPlacement) -> Land {
        Land::new(
            &self.gpu.device,
            &self.gpu.queue,
            &self.layouts.land,
            terrain,
            placement,
        )
    }

    /// Cheap to call every frame: does nothing unless something changed.
    pub fn set_graphics(&mut self, graphics: &Graphics) {
        if self.graphics == *graphics {
            return;
        }
        if self.graphics.vsync != graphics.vsync {
            self.gpu.set_vsync(graphics.vsync);
        }
        self.graphics = graphics.clone();
    }

    /// The most pixels along a side of a texture.
    pub fn largest_texture(&self) -> usize {
        self.gpu.device.limits().max_texture_dimension_2d as usize
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.gpu.resize(width, height);
        self.scene_depth = scene_depth_binding(&self.gpu.device, &self.layouts, &self.gpu.depth);
        let config = &self.gpu.config; // stays as it was while minimised
        self.outline
            .resize(&self.gpu.device, &self.layouts, config.width, config.height);
    }

    /// Objects in `selected` get an outline. Returns false if the window is
    /// hidden, so there is no point in drawing again until it reappears.
    pub fn render(
        &mut self,
        scene: &Scene,
        selected: &[ObjectId],
        lines: &[SeaLine],
        mut gui: GuiFrame,
    ) -> bool {
        // Even if this frame can't be drawn, egui won't send these again.
        for (id, deltas) in &gui.textures.set {
            for delta in deltas {
                self.gui
                    .update_texture(&self.gpu.device, &self.gpu.queue, *id, delta);
            }
        }
        let visible = self.render_frame(scene, selected, lines, &gui);
        for id in &gui.textures.free {
            self.gui.free_texture(id);
        }
        gui.textures.clear(); // egui insists on knowing they were handled
        visible
    }

    fn render_frame(
        &mut self,
        scene: &Scene,
        selected: &[ObjectId],
        lines: &[SeaLine],
        gui: &GuiFrame,
    ) -> bool {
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
        self.draw(&view, scene, selected, lines, gui);
        self.gpu.queue.present(frame);
        true
    }

    fn draw(
        &mut self,
        target: &wgpu::TextureView,
        scene: &Scene,
        selected: &[ObjectId],
        lines: &[SeaLine],
        gui: &GuiFrame,
    ) {
        self.frame
            .write(&self.gpu.queue, scene, &self.gpu.config, &self.graphics);
        self.sea_lines.prepare(
            &self.gpu.device,
            &self.gpu.queue,
            lines,
            scene.camera.position,
        );
        self.objects.write(
            &self.gpu.device,
            &self.gpu.queue,
            &self.layouts.object,
            scene.objects().map(|(_, object)| object.transform()),
        );

        self.land.prepare(
            &self.gpu.device,
            &self.gpu.queue,
            &scene.lands,
            scene.camera.position,
            &scene.camera.view_proj(self.gpu.aspect()),
            &self.graphics,
        );

        self.sea_map
            .prepare(&self.gpu.device, &self.gpu.queue, scene);
        let effects = &scene.battle.effects;
        self.effects
            .prepare(&self.gpu.queue, effects, scene.camera.position);

        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.clouds
            .shadow_pass(&mut encoder, &self.frame.bind_group);
        self.main_pass(&mut encoder, target, scene);
        self.sea_map.draw(&mut encoder, &self.frame.bind_group);
        self.overlay_pass(&mut encoder, target);
        if !selected.is_empty() {
            self.outline_passes(&mut encoder, target, scene, selected);
        }
        self.gui_pass(&mut encoder, target, gui);
        self.gpu.queue.submit([encoder.finish()]);
    }

    fn outline_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scene: &Scene,
        selected: &[ObjectId],
    ) {
        let view = scene.camera.view_proj(self.gpu.aspect());
        let height = self.gpu.config.height as f32;
        let mut pass = self.outline.mask_pass(encoder);
        pass.set_bind_group(0, &self.frame.bind_group, &[]);
        for (index, (id, object)) in scene.objects().enumerate() {
            if selected.contains(&id) {
                let detail = object.model.detail(&object.transform(), &view, height);
                pass.set_bind_group(3, &self.objects.bind_group, &[self.objects.offset(index)]);
                object.model.draw(&mut pass, detail);
            }
        }
        drop(pass);
        let targets = [overlay_target(target)];
        let mut pass = encoder.begin_render_pass(&overlay_descriptor("outline", &targets));
        pass.set_bind_group(0, &self.frame.bind_group, &[]);
        self.outline.draw(&mut pass);
    }

    fn gui_pass(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        gui: &GuiFrame,
    ) {
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.gpu.config.width, self.gpu.config.height],
            pixels_per_point: gui.pixels_per_point,
        };
        // Only paint callbacks return extra commands, and none are used here.
        self.gui.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            encoder,
            &gui.shapes,
            &screen,
        );
        let mut pass = encoder
            .begin_render_pass(&overlay_descriptor("gui pass", &[overlay_target(target)]))
            .forget_lifetime();
        self.gui.render(&mut pass, &gui.shapes, &screen);
    }

    /// Models, land and sky.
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
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.model_pipeline);
        pass.set_bind_group(0, &self.frame.bind_group, &[]);
        pass.set_bind_group(1, &self.clouds.lighting, &[]);
        let view = scene.camera.view_proj(self.gpu.aspect());
        let height = self.gpu.config.height as f32;
        for (index, (_, object)) in scene.objects().enumerate() {
            let detail = object.model.detail(&object.transform(), &view, height);
            pass.set_bind_group(3, &self.objects.bind_group, &[self.objects.offset(index)]);
            object.model.draw(&mut pass, detail);
        }
        self.land.draw(&mut pass, &scene.lands);
        self.sky.draw(&mut pass);
    }

    /// Water, the lines on it, clouds and effects, blended over the finished main pass.
    fn overlay_pass(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let targets = [overlay_target(target)];
        let mut pass = encoder.begin_render_pass(&overlay_descriptor("overlay pass", &targets));
        pass.set_bind_group(0, &self.frame.bind_group, &[]);
        pass.set_bind_group(1, &self.clouds.lighting, &[]);
        pass.set_bind_group(2, &self.scene_depth, &[]);
        pass.set_bind_group(3, &self.sea_map.bind_group, &[]);
        self.water.draw(&mut pass);
        self.sea_lines.draw(&mut pass);
        self.clouds.draw(&mut pass);
        // The clouds replaced some of the bind groups.
        pass.set_bind_group(1, &self.clouds.lighting, &[]);
        pass.set_bind_group(2, &self.scene_depth, &[]);
        self.effects.draw(&mut pass);
    }
}

/// For passes that draw on top of what is already there.
fn overlay_target(view: &wgpu::TextureView) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Load,
            store: wgpu::StoreOp::Store,
        },
    })
}

fn overlay_descriptor<'a>(
    label: &'a str,
    targets: &'a [Option<wgpu::RenderPassColorAttachment<'a>>],
) -> wgpu::RenderPassDescriptor<'a> {
    wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: targets,
        ..Default::default()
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

    fn write(
        &self,
        queue: &wgpu::Queue,
        scene: &Scene,
        config: &wgpu::SurfaceConfiguration,
        graphics: &Graphics,
    ) {
        let screen_size = [config.width as f32, config.height as f32];
        let aspect = screen_size[0] / screen_size[1];
        let environment = &scene.environment;
        let camera = scene.camera.position;
        let (shadow_center, shadow_size) = environment.shadow_area(camera, SHADOW_MAP_SIZE);
        let uniform = FrameUniform {
            offset_to_clip: scene.camera.offset_to_clip(aspect).to_cols_array_2d(),
            clip_to_offset: scene.camera.clip_to_offset(aspect).to_cols_array_2d(),
            camera_position: camera.to_array(),
            time: environment.time,
            sun_direction: environment.sun_direction.to_array(),
            cloud_coverage: environment.clouds.coverage,
            cloud_bottom: environment.clouds.bottom,
            cloud_top: environment.clouds.top,
            shadow_center: shadow_center.to_array(),
            shadow_size,
            wave_length: environment.water.wave_length,
            wave_height: environment.water.wave_height,
            haze_distance: environment.haze_distance,
            tree_distance: graphics.tree_distance,
            cloud_steps: graphics.cloud_steps as f32,
            screen_size,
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
