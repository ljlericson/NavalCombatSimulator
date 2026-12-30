//! Draws a `Scene` to the window.

use std::{path::Path, rc::Rc, sync::Arc};

use glam::{Mat4, Vec3};
use winit::window::Window;

use crate::clouds::{Clouds, SHADOW_MAP_SIZE};
use crate::data::{BiomeDef, LandPlacement};
use crate::effects_renderer::{EffectsRenderer, SHADOW_REACH};
use crate::finish::{self, Finish};
use crate::gpu::Gpu;
use crate::gui::GuiFrame;
use crate::lamps::{self, Lights};
use crate::land::{Land, LandRenderer, Terrain};
use crate::model::Model;
use crate::outline::Outline;
use crate::rain::Rain;
use crate::scene::{ObjectId, Scene};
use crate::sea_lines::{SeaLine, SeaLineRenderer};
use crate::sea_map::SeaMap;
use crate::settings::Graphics;
use crate::shader::{
    self, FrameUniform, LampUniform, Layouts, MOST_LAMPS, MOST_SHADOWS, NearbyUniform,
    ObjectUniform,
};
use crate::shadows::{self, Ball, Shadows};
use crate::sky::{FrameGroups, Sky};
use crate::terrain::Heightmap;
use crate::water::Water;
use crate::wind;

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
    rain: Rain,
    shadows: Shadows,
    land: LandRenderer,
    finish: Finish,
    gui: egui_wgpu::Renderer,
    frame: FrameBinding,
    /// Group 1 in lighting.wgsl: the shadows of clouds, ships and smoke.
    lighting: wgpu::BindGroup,
    objects: ObjectBinding,
}

impl Renderer {
    pub fn new(window: Arc<Window>) -> anyhow::Result<Self> {
        let gpu = pollster::block_on(Gpu::new(window))?;
        let window = gpu.config.format;
        let size = [gpu.config.width, gpu.config.height];
        let graphics = Graphics::default();
        let device = &gpu.device;
        let layouts = Layouts::new(device);
        // The scene is drawn as light, and the rest straight to the window.
        let light = finish::LIGHT;
        let sky = Sky::new(device, light, &layouts);
        let clouds = Clouds::new(device, &gpu.queue, light, &layouts);
        let effects = EffectsRenderer::new(device, light, &layouts);
        let shadows = Shadows::new(device, &layouts, graphics.shadows);
        Ok(Self {
            model_pipeline: shader::model_pipeline(device, &layouts, light),
            water: Water::new(device, light, &layouts),
            sea_map: SeaMap::new(device, &layouts),
            sea_lines: SeaLineRenderer::new(device, window, &layouts),
            outline: Outline::new(device, window, &layouts, size[0], size[1]),
            rain: Rain::new(device, light, &layouts),
            land: LandRenderer::new(device, light, &layouts),
            finish: Finish::new(device, window, &layouts, size, &graphics),
            gui: egui_wgpu::Renderer::new(device, window, Default::default()),
            frame: FrameBinding::new(device, &layouts, &sky),
            lighting: lighting_binding(device, &layouts, &clouds, &shadows, &effects),
            objects: ObjectBinding::new(device, &layouts.object, 16),
            sky,
            clouds,
            effects,
            shadows,
            graphics,
            layouts,
            gpu,
        })
    }

    /// Do the graphics share their memory with the processor?
    pub fn is_integrated(&self) -> bool {
        self.gpu.is_integrated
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
        let old = std::mem::replace(&mut self.graphics, graphics.clone());
        if old.shadows != graphics.shadows {
            self.shadows = Shadows::new(&self.gpu.device, &self.layouts, graphics.shadows);
            self.lighting = lighting_binding(
                &self.gpu.device,
                &self.layouts,
                &self.clouds,
                &self.shadows,
                &self.effects,
            );
        }
        if old.resolution != graphics.resolution || old.sharp_smoke != graphics.sharp_smoke {
            self.resize_pictures();
        }
    }

    /// The most pixels along a side of a texture.
    pub fn largest_texture(&self) -> usize {
        self.gpu.device.limits().max_texture_dimension_2d as usize
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.gpu.resize(width, height);
        self.resize_pictures();
        let config = &self.gpu.config; // stays as it was while minimised
        self.outline
            .resize(&self.gpu.device, &self.layouts, config.width, config.height);
    }

    fn resize_pictures(&mut self) {
        let size = [self.gpu.config.width, self.gpu.config.height];
        self.finish
            .resize(&self.gpu.device, &self.layouts, size, &self.graphics);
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
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        let camera = scene.camera.position;
        let view = scene.camera.view_proj(self.gpu.aspect());
        let balls = if self.graphics.shadows > 0 {
            shadows::balls(scene, &view)
        } else {
            Vec::new()
        };
        let mut lights = Lights::now(scene);
        self.frame.write(
            queue,
            scene,
            &self.gpu.config,
            &self.graphics,
            &mut lights,
            &balls,
        );
        self.sea_lines.prepare(device, queue, lines, camera);
        self.objects.write(
            device,
            queue,
            &self.layouts.object,
            scene.objects().map(|(_, object)| object.transform()),
        );
        self.land
            .prepare(device, queue, &scene.lands, camera, &view, &self.graphics);
        self.sea_map.prepare(device, queue, scene);
        let effects = &scene.battle.effects;
        self.effects
            .prepare(queue, effects, &lights.sprites, camera);

        let mut commands = device.create_command_encoder(&Default::default());
        let encoder = &mut commands;
        let frame = &self.frame.groups.all;
        self.sky.update(encoder, &self.frame.groups);
        self.clouds.shadow_pass(encoder, frame);
        self.effects.draw_shadows(encoder, frame);
        let offset = |index| self.objects.offset(index);
        let transforms: (_, &dyn Fn(usize) -> _) = (&self.objects.bind_group, &offset);
        self.shadows
            .draw(encoder, queue, frame, scene, &balls, transforms);
        self.main_pass(encoder, scene);
        if self.graphics.corners && camera.y > 0.0 {
            self.finish.darken_corners(encoder, frame);
        }
        self.sea_map.draw(encoder, frame);
        self.sea_pass(encoder);
        self.volume_passes(encoder, scene);
        if self.graphics.sun_rays {
            self.finish.sun_rays(encoder, frame, &self.lighting);
        }
        self.finish.draw(encoder, frame, target, &self.graphics);
        self.line_pass(encoder, target);
        if !selected.is_empty() {
            self.outline_passes(encoder, target, scene, selected);
        }
        self.gui_pass(&mut commands, target, gui);
        self.gpu.queue.submit([commands.finish()]);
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
        pass.set_bind_group(0, &self.frame.groups.all, &[]);
        for (index, (id, object)) in scene.objects().enumerate() {
            if selected.contains(&id) {
                let detail = object.model.detail(&object.transform(), &view, height);
                pass.set_bind_group(3, &self.objects.bind_group, &[self.objects.offset(index)]);
                object.model.draw(&mut pass, detail);
            }
        }
        drop(pass);
        let mut pass = shader::begin_pass(encoder, "outline", target, None);
        pass.set_bind_group(0, &self.frame.groups.all, &[]);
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
        let mut pass = shader::begin_pass(encoder, "gui pass", target, None).forget_lifetime();
        self.gui.render(&mut pass, &gui.shapes, &screen);
    }

    /// Models, land and sky.
    fn main_pass(&self, encoder: &mut wgpu::CommandEncoder, scene: &Scene) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: self.finish.light(),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: self.finish.depth(),
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.model_pipeline);
        pass.set_bind_group(0, &self.frame.groups.all, &[]);
        pass.set_bind_group(1, &self.lighting, &[]);
        let view = scene.camera.view_proj(self.gpu.aspect());
        let height = self.finish.height();
        for (index, (_, object)) in scene.objects().enumerate() {
            let detail = object.model.detail(&object.transform(), &view, height);
            pass.set_bind_group(3, &self.objects.bind_group, &[self.objects.offset(index)]);
            object.model.draw(&mut pass, detail);
        }
        self.land.draw(&mut pass, &scene.lands);
        self.sky.draw(&mut pass);
    }

    /// For everything that is laid over the finished main pass.
    fn begin_overlay<'a>(
        &self,
        encoder: &'a mut wgpu::CommandEncoder,
        label: &str,
        target: &wgpu::TextureView,
        clear: Option<wgpu::Color>,
    ) -> wgpu::RenderPass<'a> {
        let mut pass = shader::begin_pass(encoder, label, target, clear);
        pass.set_bind_group(0, &self.frame.groups.all, &[]);
        pass.set_bind_group(1, &self.lighting, &[]);
        pass.set_bind_group(2, self.finish.scene_depth(), &[]);
        pass
    }

    fn sea_pass(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = self.begin_overlay(encoder, "sea", self.finish.light(), None);
        pass.set_bind_group(3, &self.sea_map.bind_group, &[]);
        self.water.draw(&mut pass);
    }

    /// Clouds and smoke, then lights and rain in front of them.
    fn volume_passes(&self, encoder: &mut wgpu::CommandEncoder, scene: &Scene) {
        let target = self.finish.volumes();
        let clear = Some(wgpu::Color::TRANSPARENT);
        let mut pass = self.begin_overlay(encoder, "clouds and smoke", target, clear);
        self.clouds.draw(&mut pass);
        // The clouds replaced one of the bind groups.
        pass.set_bind_group(1, &self.lighting, &[]);
        self.effects.draw_smoke(&mut pass, &self.clouds.noise);
        drop(pass);
        self.finish.mix_in(encoder, &self.frame.groups.all);
        let mut pass = self.begin_overlay(encoder, "lights and rain", self.finish.light(), None);
        self.effects.draw_sprites(&mut pass);
        let is_under_water = scene.camera.position.y < 0.0;
        let environment = &scene.environment;
        self.rain
            .draw(&mut pass, environment, &self.graphics, is_under_water);
    }

    /// The lines on the sea keep their colours in any light.
    fn line_pass(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let mut pass = self.begin_overlay(encoder, "sea lines", target, None);
        self.sea_lines.draw(&mut pass);
    }
}

fn lighting_binding(
    device: &wgpu::Device,
    layouts: &Layouts,
    clouds: &Clouds,
    shadows: &Shadows,
    effects: &EffectsRenderer,
) -> wgpu::BindGroup {
    let sampler = shader::smooth_sampler(device, [wgpu::AddressMode::ClampToEdge; 2]);
    shader::bind_group(
        device,
        "lighting",
        &layouts.lighting,
        &[
            wgpu::BindingResource::TextureView(&clouds.shadow_map),
            wgpu::BindingResource::Sampler(&sampler),
            wgpu::BindingResource::TextureView(&shadows.maps),
            wgpu::BindingResource::Sampler(&shadows.sampler),
            wgpu::BindingResource::TextureView(&effects.start_map),
            wgpu::BindingResource::TextureView(&effects.depth_map),
        ],
    )
}

/// The uniform buffers with everything that is the same for a whole frame.
struct FrameBinding {
    frame: wgpu::Buffer,
    nearby: wgpu::Buffer,
    groups: FrameGroups,
}

impl FrameBinding {
    fn new(device: &wgpu::Device, layouts: &Layouts, sky: &Sky) -> Self {
        let buffer = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let frame = buffer("frame", size_of::<FrameUniform>());
        let nearby = buffer("nearby", size_of::<NearbyUniform>());
        Self {
            groups: sky.frame_groups(device, layouts, &frame, &nearby),
            frame,
            nearby,
        }
    }

    fn write(
        &self,
        queue: &wgpu::Queue,
        scene: &Scene,
        config: &wgpu::SurfaceConfiguration,
        graphics: &Graphics,
        lights: &mut Lights,
        balls: &[Ball],
    ) {
        let screen_size = [config.width as f32, config.height as f32];
        let aspect = screen_size[0] / screen_size[1];
        let environment = &scene.environment;
        let (clouds, water) = (&environment.clouds, &environment.water);
        let camera = scene.camera.position;
        let (shadow_center, shadow_size) = environment.shadow_area(camera, SHADOW_MAP_SIZE);
        let light = environment.light();
        let right = Vec3::Y.cross(light.direction);
        let right = right.try_normalize().unwrap_or(Vec3::X);
        let bolt = environment.bolt();
        // Above the clouds, the sky is always clear.
        let below = 1.0 - ((camera.y - clouds.bottom) / 500.0).clamp(0.0, 1.0);
        let closed = ((clouds.coverage - 0.55) / 0.4).clamp(0.0, 1.0);
        let uniform = FrameUniform {
            offset_to_clip: scene.camera.offset_to_clip(aspect).to_cols_array_2d(),
            clip_to_offset: scene.camera.clip_to_offset(aspect).to_cols_array_2d(),
            camera_position: camera.to_array(),
            time: environment.time,
            light_direction: light.direction.to_array(),
            cloud_coverage: clouds.coverage,
            light_color: light.color.to_array(),
            exposure: light.exposure,
            light_right: right.to_array(),
            night: light.night,
            sun_direction: environment.sun.to_array(),
            rain: environment.rain,
            moon_direction: environment.moon.to_array(),
            overcast: closed * below,
            cloud_light: light.on_clouds.to_array(),
            glow: lamps::glow(environment),
            bolt: bolt.map_or([0.0; 4], |bolt| {
                let place = bolt.position;
                [place.x, place.y, bolt.seed, bolt.brightness]
            }),
            cloud_bottom: clouds.bottom,
            cloud_top: clouds.top,
            shadow_center: shadow_center.to_array(),
            shadow_size,
            wave_length: water.wave_length,
            wave_height: water.wave_height,
            wave_direction: water.direction,
            wind: environment.wind_now.to_array(),
            surface_drift: environment.surface_drift.to_array(),
            cloud_drift: environment.cloud_drift.to_array(),
            white_caps: wind::white_caps(environment.wind_now.length()),
            haze_distance: environment.haze(),
            smoke_center: smoke_center(scene).to_array(),
            smoke_reach: SHADOW_REACH,
            screen_size,
            tree_distance: graphics.tree_distance,
            cloud_steps: graphics.cloud_steps as f32,
            smoke_steps: graphics.smoke_steps as f32,
            fine_waves: graphics.ripples as f32,
            shadow_samples: match graphics.shadows {
                0 => 0.0,
                1024 => 4.0,
                2048 => 8.0,
                _ => 12.0,
            },
            sun_rays: f32::from(graphics.sun_rays),
        };
        queue.write_buffer(&self.frame, 0, bytemuck::bytes_of(&uniform));

        let mut nearby = NearbyUniform {
            lamp_count: 0,
            shadow_count: balls.len().min(MOST_SHADOWS) as u32,
            unused: [0; 2],
            lamps: [LampUniform::default(); MOST_LAMPS],
            shadows: [[0.0; 4]; MOST_SHADOWS],
        };
        let most = if graphics.shadows == 0 {
            10
        } else {
            MOST_LAMPS
        };
        for (slot, (_, lamp)) in nearby.lamps.iter_mut().zip(lights.nearby(most)) {
            *slot = *lamp;
            nearby.lamp_count += 1;
        }
        for (slot, (center, radius)) in nearby.shadows.iter_mut().zip(balls) {
            *slot = center.extend(*radius).to_array();
        }
        queue.write_buffer(&self.nearby, 0, bytemuck::bytes_of(&nearby));
    }
}

/// The middle of the area in which smoke casts shadows: a little ahead of the
/// camera. Moves in steps, or the shadows would shimmer.
fn smoke_center(scene: &Scene) -> Vec3 {
    const STEP: f32 = 16.0;
    let camera = &scene.camera;
    let ahead = camera.position + camera.forward() * SHADOW_REACH * 0.55;
    (ahead / STEP).round() * STEP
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
