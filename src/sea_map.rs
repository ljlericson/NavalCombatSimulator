//! What ships and explosions do to the water. Everything that raises it, keeps
//! it out or whips it into foam is drawn into height maps of the sea around the
//! camera, seen from above. The water is then drawn with those, see
//! sea_map.wgsl.

use glam::Vec2;

use crate::camera::Camera;
use crate::scene::Scene;
use crate::shader::{self, Layouts, shader_source};
use crate::wake::{Point, Pose};
use crate::waves::{MOST_RIPPLES, Ripple};

/// Metres from the middle to the edge of each map. The finest first. The number
/// of maps must match `LAYERS` in sea_map.wgsl.
const HALF_SIZES: [f32; 3] = [256.0, 1300.0, 7500.0];
/// Pixels along each side.
const PIXELS: u32 = 1024;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Vertices per segment of a wake. Must match `COLUMNS` in sea_wake.wgsl.
const WAKE_VERTICES: u32 = 12 * 6;

/// Must match `Layer` in sea_map_target.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Layer {
    center: [f32; 2],
    half_size: f32,
    texel: f32,
}

/// Must match `HullMark` in sea_hull.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct HullMark {
    position: [f32; 2],
    forward: [f32; 2],
    length: f32,
    half_beam: f32,
    speed: f32,
    draught: f32,
    afloat: f32,
    bow_depth: f32,
}

/// Must match `RippleMark` in sea_ripple.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct RippleMark {
    position: [f32; 2],
    radius: f32,
    depth: f32,
    age: f32,
    reach: f32,
}

impl From<Pose> for HullMark {
    fn from(ship: Pose) -> Self {
        Self {
            position: ship.position.to_array(),
            forward: ship.forward.to_array(),
            length: ship.length,
            half_beam: ship.beam * 0.5,
            speed: ship.speed,
            draught: ship.draught,
            afloat: ship.afloat,
            bow_depth: ship.bow_depth,
        }
    }
}

impl From<&Ripple> for RippleMark {
    fn from(ripple: &Ripple) -> Self {
        Self {
            position: ripple.position.to_array(),
            radius: ripple.radius,
            depth: ripple.depth,
            age: ripple.age,
            reach: ripple.reach(),
        }
    }
}

/// Things of one kind that are drawn into the maps, one instance each.
struct Marks {
    pipeline: wgpu::RenderPipeline,
    label: &'static str,
    vertices: u32,
    buffer: wgpu::Buffer,
    count: u32,
}

impl Marks {
    fn new<T>(
        device: &wgpu::Device,
        layouts: &Layouts,
        label: &'static str,
        source: &str,
        attributes: &[wgpu::VertexAttribute],
        vertices: u32,
    ) -> Self {
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let most = wgpu::BlendComponent {
            operation: wgpu::BlendOperation::Max,
            ..add
        };
        let target = wgpu::ColorTargetState {
            format: FORMAT,
            blend: Some(wgpu::BlendState {
                color: add,
                alpha: most,
            }),
            write_mask: wgpu::ColorWrites::ALL,
        };
        let pipeline = shader::overlay_pipeline(
            device,
            label,
            source,
            &[Some(&layouts.frame), Some(&layouts.uniform)],
            &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<T>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes,
            })],
            target,
        );
        Self {
            pipeline,
            label,
            vertices,
            buffer: instance_buffer(device, label, 4096),
            count: 0,
        }
    }

    fn set<T: bytemuck::Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, marks: &[T]) {
        self.count = marks.len() as u32;
        let bytes: &[u8] = bytemuck::cast_slice(marks);
        if bytes.len() as wgpu::BufferAddress > self.buffer.size() {
            self.buffer = instance_buffer(device, self.label, bytes.len().next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, bytes);
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, self.buffer.slice(..));
            pass.draw(0..self.vertices, 0..self.count);
        }
    }
}

fn instance_buffer(device: &wgpu::Device, label: &str, bytes: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

struct Map {
    view: wgpu::TextureView,
    buffer: wgpu::Buffer,
    layer: wgpu::BindGroup,
}

pub struct SeaMap {
    maps: [Map; HALF_SIZES.len()],
    wakes: Marks,
    hulls: Marks,
    ripples: Marks,
    /// Where all maps are, for the water.
    layers: wgpu::Buffer,
    /// Group 3 in sea_map.wgsl.
    pub bind_group: wgpu::BindGroup,
}

impl SeaMap {
    pub fn new(device: &wgpu::Device, layouts: &Layouts) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sea map"),
            size: wgpu::Extent3d {
                width: PIXELS,
                height: PIXELS,
                depth_or_array_layers: HALF_SIZES.len() as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let uniform = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let maps = std::array::from_fn(|i| {
            let buffer = uniform("sea map layer", size_of::<Layer>());
            let layer = [buffer.as_entire_binding()];
            Map {
                view: texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: i as u32,
                    array_layer_count: Some(1),
                    ..Default::default()
                }),
                layer: shader::bind_group(device, "sea map layer", &layouts.uniform, &layer),
                buffer,
            }
        });
        let layers = uniform("sea map layers", size_of::<[Layer; HALF_SIZES.len()]>());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let all = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let bind_group = shader::bind_group(
            device,
            "sea map",
            &layouts.sea_map,
            &[
                layers.as_entire_binding(),
                wgpu::BindingResource::TextureView(&all),
                wgpu::BindingResource::Sampler(&sampler),
            ],
        );
        Self {
            maps,
            wakes: Marks::new::<[Point; 2]>(
                device,
                layouts,
                "wakes",
                shader_source!("sea_map_target.wgsl", "sea_wake.wgsl"),
                &wgpu::vertex_attr_array![
                    0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4
                ],
                WAKE_VERTICES,
            ),
            hulls: Marks::new::<HullMark>(
                device,
                layouts,
                "hulls",
                shader_source!("sea_map_target.wgsl", "sea_hull.wgsl"),
                &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x2],
                6,
            ),
            ripples: Marks::new::<RippleMark>(
                device,
                layouts,
                "ripples",
                shader_source!("sea_map_target.wgsl", "sea_ripple.wgsl"),
                &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2],
                6,
            ),
            layers,
            bind_group,
        }
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &Scene) {
        let layers = HALF_SIZES.map(|half_size| layer(&scene.camera, half_size));
        for (map, layer) in self.maps.iter().zip(&layers) {
            queue.write_buffer(&map.buffer, 0, bytemuck::bytes_of(layer));
        }
        queue.write_buffer(&self.layers, 0, bytemuck::cast_slice(&layers));

        let afloat = || scene.fleet.ships.iter().filter(|ship| !ship.is_gone());
        let wakes: Vec<[Point; 2]> = afloat()
            .flat_map(|ship| ship.wake.segments(ship.pose()))
            .filter(|pair| pair.iter().any(|point| point.speed > 0.3))
            .collect();
        let hulls: Vec<HullMark> = afloat().map(|ship| ship.pose().into()).collect();
        let ripples = scene.battle.effects.ripples.iter();
        let ripples: Vec<RippleMark> = ripples.take(MOST_RIPPLES).map(Into::into).collect();
        self.wakes.set(device, queue, &wakes);
        self.hulls.set(device, queue, &hulls);
        self.ripples.set(device, queue, &ripples);
    }

    /// `frame` is the bind group with the `FrameUniform`.
    pub fn draw(&self, encoder: &mut wgpu::CommandEncoder, frame: &wgpu::BindGroup) {
        for map in &self.maps {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sea map"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &map.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_bind_group(0, frame, &[]);
            pass.set_bind_group(1, &map.layer, &[]);
            self.wakes.draw(&mut pass);
            self.hulls.draw(&mut pass);
            self.ripples.draw(&mut pass);
        }
    }
}

/// Mostly ahead of the camera. Moves in whole pixels, or everything on the map
/// would shimmer.
fn layer(camera: &Camera, half_size: f32) -> Layer {
    let texel = half_size * 2.0 / PIXELS as f32;
    let forward = camera.forward();
    let ahead = Vec2::new(forward.x, forward.z) * half_size * 0.6;
    let center = Vec2::new(camera.position.x, camera.position.z) + ahead;
    Layer {
        center: ((center / texel).round() * texel).to_array(),
        half_size,
        texel,
    }
}
