//! Draws the smoke, spray, fire and lights of `effects.rs`. Puffs are volumes:
//! the shader looks for light along a ray through each of them. Everything else
//! is a small picture that faces the camera.

use glam::Vec3;

use crate::effects::{Effects, MOST, Particle, Shape};
use crate::shader::{self, Layouts, Recipe, shader_source};

/// Must match `Puff` in smoke_shape.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Puff {
    position: [f32; 3],
    radius: f32,
    color: [f32; 3],
    thickness: f32,
    stretch: [f32; 3],
    heat: f32,
    seed: f32,
    /// Share of its life that is over, and seconds.
    over: f32,
    age: f32,
}

/// Must match `Sprite` in sprites.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Sprite {
    pub position: [f32; 3],
    pub size: f32,
    pub color: [f32; 3],
    pub opacity: f32,
    pub stretch: [f32; 3],
    pub heat: f32,
    pub shape: f32,
}

const PUFF_PARTS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
    0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x3
];
const SPRITE_PARTS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
    0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32
];

/// Pixels along each side of the map of the shadows that smoke casts, and metres
/// from its middle to its edge.
const SHADOW_SIZE: u32 = 1024;
pub const SHADOW_REACH: f32 = 900.0;
const START_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Further than any smoke.
const NO_SMOKE: f64 = 60_000.0;

pub struct EffectsRenderer {
    smoke: wgpu::RenderPipeline,
    sprites: wgpu::RenderPipeline,
    start_pipeline: wgpu::RenderPipeline,
    depth_pipeline: wgpu::RenderPipeline,
    /// For lighting.wgsl: where smoke begins, seen from the light, and how much
    /// there is behind that.
    pub start_map: wgpu::TextureView,
    pub depth_map: wgpu::TextureView,
    start_binding: wgpu::BindGroup,
    puff_buffer: wgpu::Buffer,
    puffs: u32,
    sprite_buffer: wgpu::Buffer,
    sprite_count: u32,
}

impl EffectsRenderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, layouts: &Layouts) -> Self {
        let puffs = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<Puff>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &PUFF_PARTS,
        })];
        let sprites = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<Sprite>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &SPRITE_PARTS,
        })];
        let in_scene = [
            Some(&layouts.frame),
            Some(&layouts.lighting),
            Some(&layouts.scene_depth),
            Some(&layouts.cloud_noise),
        ];
        let for_shadow = [Some(&layouts.frame), Some(&layouts.mask)];
        let nearest = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Min,
        };
        let shadow_source = shader_source!("smoke_shape.wgsl", "smoke_shadow.wgsl");
        let start_pipeline = shader::pipeline(
            device,
            &Recipe {
                fragment: "fs_start",
                ..Recipe::new(
                    "start of smoke",
                    shadow_source,
                    &for_shadow[..1],
                    &puffs,
                    wgpu::ColorTargetState {
                        format: START_FORMAT,
                        blend: Some(wgpu::BlendState {
                            color: nearest,
                            alpha: nearest,
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    },
                )
            },
        );
        let depth_pipeline = shader::overlay_pipeline(
            device,
            "smoke shadows",
            shadow_source,
            &for_shadow,
            &puffs,
            shader::added(DEPTH_FORMAT),
        );
        let map = |label, format| shader::picture(device, label, [SHADOW_SIZE; 2], format);
        let start_map = map("start of smoke", START_FORMAT);
        let start_binding = shader::bind_group(
            device,
            "start of smoke",
            &layouts.mask,
            &[wgpu::BindingResource::TextureView(&start_map)],
        );
        let buffer = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (MOST * size) as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            smoke: shader::overlay_pipeline(
                device,
                "smoke",
                shader_source!(
                    "lighting.wgsl",
                    "scene_depth.wgsl",
                    "smoke_shape.wgsl",
                    "smoke.wgsl"
                ),
                &in_scene,
                &puffs,
                shader::blended(format),
            ),
            sprites: shader::overlay_pipeline(
                device,
                "sprites",
                shader_source!("scene_depth.wgsl", "sprites.wgsl"),
                &in_scene[..3],
                &sprites,
                shader::blended(format),
            ),
            start_pipeline,
            depth_pipeline,
            depth_map: map("smoke shadows", DEPTH_FORMAT),
            start_map,
            start_binding,
            puff_buffer: buffer("puffs", size_of::<Puff>()),
            puffs: 0,
            sprite_buffer: buffer("sprites", size_of::<Sprite>()),
            sprite_count: 0,
        }
    }

    /// `lamps` are drawn together with the lights of the effects.
    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        effects: &Effects,
        lamps: &[Sprite],
        camera: Vec3,
    ) {
        // The furthest first, so that closer ones cover them.
        let mut visible: Vec<(f32, &Particle)> = effects
            .particles()
            .iter()
            .map(|p| (p.position.distance_squared(camera), p))
            .collect();
        visible.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let (mut puffs, mut sprites) = (Vec::new(), Vec::new());
        for (_, p) in visible {
            if p.shape == Shape::Puff {
                puffs.push(Puff {
                    position: p.position.to_array(),
                    radius: p.size * 0.5,
                    color: p.color.to_array(),
                    thickness: p.thickness(),
                    stretch: p.stretch.to_array(),
                    heat: p.heat,
                    seed: p.seed,
                    over: p.age / p.life,
                    age: p.age,
                });
                continue;
            }
            let redrawn = p.life < 0.1; // in every step
            let fades = p.shape == Shape::Glow && !redrawn;
            let left = if fades { 1.0 - p.age / p.life } else { 1.0 };
            sprites.push(Sprite {
                position: p.position.to_array(),
                size: p.size,
                color: p.color.to_array(),
                opacity: p.opacity * left,
                stretch: p.stretch.to_array(),
                heat: p.heat,
                shape: p.shape as u32 as f32,
            });
        }
        sprites.extend_from_slice(lamps);
        sprites.truncate(MOST);
        self.puffs = puffs.len() as u32;
        self.sprite_count = sprites.len() as u32;
        queue.write_buffer(&self.puff_buffer, 0, bytemuck::cast_slice(&puffs));
        queue.write_buffer(&self.sprite_buffer, 0, bytemuck::cast_slice(&sprites));
    }

    /// Must come before anything that uses lighting.wgsl.
    pub fn draw_shadows(&self, encoder: &mut wgpu::CommandEncoder, frame: &wgpu::BindGroup) {
        let nowhere = wgpu::Color {
            r: NO_SMOKE,
            ..wgpu::Color::BLACK
        };
        for (map, pipeline, clear) in [
            (&self.start_map, &self.start_pipeline, nowhere),
            (
                &self.depth_map,
                &self.depth_pipeline,
                wgpu::Color::TRANSPARENT,
            ),
        ] {
            let mut pass = shader::begin_pass(encoder, "smoke shadows", map, Some(clear));
            if self.puffs == 0 {
                continue;
            }
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, frame, &[]);
            if std::ptr::eq(pipeline, &self.depth_pipeline) {
                pass.set_bind_group(1, &self.start_binding, &[]);
            }
            pass.set_vertex_buffer(0, self.puff_buffer.slice(..));
            pass.draw(0..6, 0..self.puffs);
        }
    }

    /// Expects the frame (group 0), lighting (group 1) and scene depth (group 2)
    /// to be set. `noise` is that of the clouds.
    pub fn draw_smoke(&self, pass: &mut wgpu::RenderPass<'_>, noise: &wgpu::BindGroup) {
        if self.puffs > 0 {
            pass.set_pipeline(&self.smoke);
            pass.set_bind_group(3, noise, &[]);
            pass.set_vertex_buffer(0, self.puff_buffer.slice(..));
            pass.draw(0..6, 0..self.puffs);
        }
    }

    /// Draw after the smoke, with the same bind groups.
    pub fn draw_sprites(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.sprite_count > 0 {
            pass.set_pipeline(&self.sprites);
            pass.set_vertex_buffer(0, self.sprite_buffer.slice(..));
            pass.draw(0..6, 0..self.sprite_count);
        }
    }
}
