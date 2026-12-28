//! Smoke, fire, splashes and tracers: small round pictures that always face
//! the camera. They are only for looks.

use glam::Vec3;

use crate::combat::random::Random;
use crate::shader::{self, Layouts, shader_source};

/// More than this are never shown at once.
const MOST: usize = 12_000;

const SMOKE: Vec3 = Vec3::new(0.75, 0.76, 0.78);
const SOOT: Vec3 = Vec3::new(0.07, 0.07, 0.075);
const FLAME: Vec3 = Vec3::new(6.0, 2.6, 0.7);
const CHAFF: Vec3 = Vec3::new(0.9, 0.92, 0.95);
const FOAM: Vec3 = Vec3::new(0.85, 0.9, 0.93);

struct Particle {
    position: Vec3,
    velocity: Vec3,
    /// Metres across, and how many it gains each second.
    size: f32,
    growth: f32,
    color: Vec3,
    opacity: f32,
    /// 1 shines by itself, 0 is lit by the sun.
    glow: f32,
    age: f32,
    life: f32,
    /// Metres per second squared, downwards.
    weight: f32,
    /// Appears slowly instead of at once.
    gradual: bool,
}

pub struct Effects {
    particles: Vec<Particle>,
    random: Random,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            particles: Vec::new(),
            random: Random::new(77),
        }
    }
}

impl Effects {
    pub fn update(&mut self, dt: f32) {
        self.particles.retain_mut(|p| {
            p.age += dt;
            p.velocity.y -= p.weight * dt;
            p.position += p.velocity * dt;
            p.size += p.growth * dt;
            p.age < p.life && p.position.y > -3.0
        });
    }

    fn add(&mut self, particle: Particle) {
        if self.particles.len() < MOST {
            self.particles.push(particle);
        }
    }

    fn scatter(&mut self) -> Vec3 {
        let random = &mut self.random;
        Vec3::new(random.spread(), random.spread(), random.spread())
    }

    /// A piece of a missile's trail.
    pub fn puff(&mut self, position: Vec3, strength: f32) {
        let velocity = self.scatter() * 1.5;
        self.add(Particle {
            position,
            velocity,
            size: 5.0 + 4.0 * strength,
            growth: 2.5,
            color: SMOKE,
            opacity: 0.75 * strength,
            glow: 0.0,
            age: 0.0,
            life: 6.0 + 14.0 * strength,
            weight: 0.0,
            gradual: false,
        });
    }

    /// The missile itself, with its engine. Lasts for one step.
    pub fn flame(&mut self, position: Vec3, velocity: Vec3, dt: f32) {
        let back = velocity.normalize_or_zero();
        for (offset, size, color, glow) in [(3.0, 3.5, FLAME, 1.0), (0.0, 2.2, SOOT, 0.0)] {
            self.add(Particle {
                position: position - back * offset,
                velocity,
                size,
                growth: 0.0,
                color,
                opacity: 1.0,
                glow,
                age: 0.0,
                life: dt * 1.2,
                weight: 0.0,
                gradual: false,
            });
        }
    }

    pub fn shell(&mut self, position: Vec3, dt: f32) {
        self.add(Particle {
            position,
            velocity: Vec3::ZERO,
            size: 1.0,
            growth: 0.0,
            color: FLAME * 0.6,
            opacity: 1.0,
            glow: 1.0,
            age: 0.0,
            life: dt * 1.2,
            weight: 0.0,
            gradual: false,
        });
    }

    pub fn launch(&mut self, position: Vec3) {
        for _ in 0..14 {
            let velocity = self.scatter() * Vec3::new(7.0, 3.0, 7.0) + Vec3::Y * 3.0;
            self.add(Particle {
                position,
                velocity,
                size: 7.0,
                growth: 3.5,
                color: SMOKE,
                opacity: 0.8,
                glow: 0.0,
                age: 0.0,
                life: 9.0,
                weight: 0.0,
                gradual: false,
            });
        }
        self.flash(position, 12.0, 0.4);
    }

    fn flash(&mut self, position: Vec3, size: f32, life: f32) {
        self.add(Particle {
            position,
            velocity: Vec3::ZERO,
            size,
            growth: size,
            color: FLAME,
            opacity: 1.0,
            glow: 1.0,
            age: 0.0,
            life,
            weight: 0.0,
            gradual: false,
        });
    }

    /// A bit of a chaff screen. Call it about once a second for each cloud.
    pub fn chaff(&mut self, position: Vec3, strength: f32) {
        let velocity = self.scatter() * 0.8 - Vec3::Y * 0.4;
        self.add(Particle {
            position,
            velocity,
            size: 190.0,
            growth: 3.0,
            color: CHAFF,
            opacity: 0.12 + 0.2 * strength,
            glow: 0.0,
            age: 0.0,
            life: 26.0,
            weight: 0.0,
            gradual: true,
        });
    }

    /// Decoys fired from a ship that open at `bloom`.
    pub fn decoys(&mut self, from: Vec3, bloom: Vec3, chaff: bool, flares: bool) {
        self.rocket(from, bloom, 1.5);
        if chaff {
            for _ in 0..12 {
                let velocity = self.scatter() * 6.0;
                self.add(Particle {
                    position: bloom,
                    velocity,
                    size: 14.0,
                    growth: 3.0,
                    color: CHAFF,
                    opacity: 0.6,
                    glow: 0.0,
                    age: 0.0,
                    life: 14.0,
                    weight: 0.3,
                    gradual: false,
                });
            }
        }
        if flares {
            for _ in 0..8 {
                let velocity = self.scatter() * 14.0 + Vec3::Y * 10.0;
                self.add(Particle {
                    position: bloom,
                    velocity,
                    size: 3.0,
                    growth: 0.0,
                    color: FLAME * 1.5,
                    opacity: 1.0,
                    glow: 1.0,
                    age: 0.0,
                    life: 7.0,
                    weight: 3.5,
                    gradual: false,
                });
            }
        }
    }

    /// The trail of a small rocket that needs `time` seconds.
    pub fn rocket(&mut self, from: Vec3, to: Vec3, time: f32) {
        // Thrown up so that it is at the right height at the end.
        let weight = 9.81;
        let time = time.max(0.5);
        let velocity = (to - from) / time + Vec3::Y * weight * time * 0.5;
        self.flash(from, 5.0, 0.25);
        self.puff(from, 0.5);
        self.add(Particle {
            position: from,
            velocity,
            size: 1.6,
            growth: 0.0,
            color: FLAME,
            opacity: 1.0,
            glow: 1.0,
            age: 0.0,
            life: time,
            weight,
            gradual: false,
        });
    }

    pub fn muzzle(&mut self, position: Vec3, warhead: f32) {
        let size = if warhead < 1.0 { 1.0 } else { 5.0 };
        self.flash(position, size, 0.12);
        if warhead >= 1.0 {
            self.puff(position, 0.4);
        }
    }

    /// `size` is roughly the radius in metres.
    pub fn explosion(&mut self, position: Vec3, size: f32) {
        self.flash(position, size * 1.6, 0.5);
        for i in 0..(size as usize).clamp(3, 24) {
            let velocity = self.scatter() * size * 0.6 + Vec3::Y * size * 0.25;
            let hot = i % 3 == 0;
            self.add(Particle {
                position,
                velocity,
                size: size * 0.7,
                growth: size * 0.25,
                color: if hot { FLAME } else { SOOT * 2.0 },
                opacity: 0.9,
                glow: if hot { 1.0 } else { 0.0 },
                age: 0.0,
                life: if hot { 0.9 } else { 7.0 },
                weight: 0.0,
                gradual: false,
            });
        }
    }

    pub fn splash(&mut self, position: Vec3, size: f32) {
        for _ in 0..(size as usize).clamp(3, 16) {
            let up = self.random.range(0.6, 1.3) * (20.0 * size).sqrt();
            let velocity = self.scatter() * size * 0.25;
            self.add(Particle {
                position,
                velocity: velocity.with_y(up),
                size: size * 0.4,
                growth: size * 0.3,
                color: FOAM,
                opacity: 0.8,
                glow: 0.0,
                age: 0.0,
                life: 3.0,
                weight: 9.81,
                gradual: false,
            });
        }
    }

    /// Where a torpedo passes.
    pub fn bubbles(&mut self, position: Vec3) {
        self.add(Particle {
            position,
            velocity: Vec3::ZERO,
            size: 2.0,
            growth: 0.25,
            color: FOAM,
            opacity: 0.45,
            glow: 0.0,
            age: 0.0,
            life: 14.0,
            weight: 0.0,
            gradual: false,
        });
    }

    /// Smoke from a burning ship. Call it several times a second.
    pub fn fire(&mut self, position: Vec3, strength: f32) {
        let velocity = self.scatter() * 1.5 + Vec3::new(3.0, 5.0, 1.0);
        self.add(Particle {
            position,
            velocity,
            size: 6.0 * strength,
            growth: 1.8,
            color: SOOT,
            opacity: 0.7,
            glow: 0.0,
            age: 0.0,
            life: 25.0,
            weight: 0.0,
            gradual: false,
        });
        self.flash(position, 5.0 * strength, 0.25);
    }

    /// A burst of CIWS rounds.
    pub fn tracer(&mut self, from: Vec3, to: Vec3, random: &mut Random) {
        let way = to - from;
        self.add(Particle {
            position: from + way * random.next(),
            velocity: way.normalize_or_zero() * 1100.0,
            size: 0.8,
            growth: 0.0,
            color: FLAME,
            opacity: 1.0,
            glow: 1.0,
            age: 0.0,
            life: 0.1,
            weight: 0.0,
            gradual: false,
        });
    }
}

/// Must match `Particle` in effects.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    position: [f32; 3],
    size: f32,
    color: [f32; 3],
    opacity: f32,
    glow: f32,
}

pub struct EffectsRenderer {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    count: u32,
}

impl EffectsRenderer {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        layouts: &Layouts,
    ) -> Self {
        let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32];
        let pipeline = shader::overlay_pipeline(
            device,
            "effects",
            shader_source!("lighting.wgsl", "scene_depth.wgsl", "effects.wgsl"),
            &[
                Some(&layouts.frame),
                Some(&layouts.lighting),
                Some(&layouts.scene_depth),
            ],
            &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Instance>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attributes,
            })],
            shader::blended(target_format),
        );
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("effects"),
            size: (MOST * size_of::<Instance>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            buffer,
            count: 0,
        }
    }

    pub fn prepare(&mut self, queue: &wgpu::Queue, effects: &Effects, camera: Vec3) {
        // The furthest first, so that closer ones cover them.
        let mut visible: Vec<(f32, &Particle)> = effects
            .particles
            .iter()
            .map(|p| (p.position.distance_squared(camera), p))
            .collect();
        visible.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let instances: Vec<Instance> = visible
            .into_iter()
            .map(|(_, p)| {
                let left = 1.0 - p.age / p.life;
                let flicker = p.life < 0.1; // redrawn in every step
                let shown = if p.gradual {
                    (p.age / p.life * 5.0).min(1.0)
                } else {
                    1.0
                };
                Instance {
                    position: p.position.to_array(),
                    size: p.size,
                    color: p.color.to_array(),
                    opacity: p.opacity * shown * if flicker { 1.0 } else { left },
                    glow: p.glow,
                }
            })
            .collect();
        self.count = instances.len() as u32;
        queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&instances));
    }

    /// Draw after the water, with the same bind groups.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, self.buffer.slice(..));
            pass.draw(0..6, 0..self.count);
        }
    }
}
