//! The shadows that ships and aircraft cast on themselves, on each other and on
//! the sea. Each of the nearest ones has a map of its own: how far away from the
//! light it is, seen from there.

use glam::{Mat4, Vec3};

use crate::model::{Detail, Vertex};
use crate::scene::{Object, Scene};
use crate::shader::{self, Layouts, MOST_SHADOWS, Recipe, shader_source};
use crate::texture::Texture;

/// Objects that look smaller than this cast no shadow, as a share of the screen.
const SMALLEST: f32 = 0.012;

/// Part of the world that has a map: a center and a radius.
pub type Ball = (Vec3, f32);

pub struct Shadows {
    pipeline: wgpu::RenderPipeline,
    /// One slot for each map.
    buffer: wgpu::Buffer,
    balls: wgpu::BindGroup,
    stride: usize,
    /// For lighting.wgsl.
    pub maps: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    layers: Vec<wgpu::TextureView>,
}

impl Shadows {
    /// `size` is in pixels along each side. At 0 there are no shadows.
    pub fn new(device: &wgpu::Device, layouts: &Layouts, size: u32) -> Self {
        let pipeline = shader::pipeline(
            device,
            &Recipe {
                label: "ship shadows",
                source: shader_source!("ship_shadow.wgsl"),
                vertex: "vs_main",
                fragment: "",
                layouts: &[
                    Some(&layouts.frame),
                    Some(&layouts.object),
                    None,
                    Some(&layouts.object),
                ],
                buffers: &[Some(Vertex::layout())],
                target: None,
                cull: None, // thin plates have to cast shadows too
                depth: Some(wgpu::DepthStencilState {
                    format: Texture::DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 0,
                        slope_scale: 1.5,
                        clamp: 0.0,
                    },
                }),
            },
        );
        let slot = size_of::<[f32; 4]>();
        let alignment = device.limits().min_uniform_buffer_offset_alignment as usize;
        let stride = slot.next_multiple_of(alignment);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow maps"),
            size: (MOST_SHADOWS * stride) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let slots = wgpu::BufferBinding {
            buffer: &buffer,
            offset: 0,
            size: wgpu::BufferSize::new(slot as u64),
        };
        let balls = shader::bind_group(
            device,
            "shadow maps",
            &layouts.object,
            &[wgpu::BindingResource::Buffer(slots)],
        );
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ship shadow maps"),
            size: wgpu::Extent3d {
                width: size.max(1),
                height: size.max(1),
                depth_or_array_layers: MOST_SHADOWS as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Texture::DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let layers = (0..MOST_SHADOWS as u32).map(|layer| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            })
        });
        Self {
            pipeline,
            buffer,
            balls,
            stride,
            layers: layers.collect(),
            maps: texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("ship shadows"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                compare: Some(wgpu::CompareFunction::LessEqual),
                ..Default::default()
            }),
        }
    }

    /// Draw the maps for these places. `transforms` has the place of each object
    /// at the offset that the function gives for it.
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        frame: &wgpu::BindGroup,
        scene: &Scene,
        balls: &[Ball],
        (transforms, offset): (&wgpu::BindGroup, &dyn Fn(usize) -> wgpu::DynamicOffset),
    ) {
        let light = scene.environment.light().direction;
        for (index, ((center, radius), layer)) in balls.iter().zip(&self.layers).enumerate() {
            let at = (index * self.stride) as wgpu::BufferAddress;
            let slot = center.extend(*radius).to_array();
            queue.write_buffer(&self.buffer, at, bytemuck::bytes_of(&slot));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ship shadows"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: layer,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, frame, &[]);
            pass.set_bind_group(1, &self.balls, &[at as wgpu::DynamicOffset]);
            for (number, (_, object)) in scene.objects().enumerate() {
                let (place, size) = object.ball();
                // Whatever is within the beam of light that this map sees.
                let way = place - *center;
                let aside = way - light * way.dot(light);
                if aside.length() < radius + size && way.length() < radius * 6.0 {
                    pass.set_bind_group(3, transforms, &[offset(number)]);
                    object.model.draw_shape(&mut pass, Detail::Medium);
                }
            }
        }
    }
}

/// Which places get a map: around the objects that look largest, with nothing
/// inside of another one.
pub fn balls(scene: &Scene, view: &Mat4) -> Vec<Ball> {
    let camera = scene.camera.position;
    let mut seen: Vec<(f32, Ball)> = scene
        .objects()
        .filter_map(|(_, object): (_, &Object)| {
            let (center, radius) = object.ball();
            let size = radius / center.distance(camera).max(radius);
            // Shadows may be in view while what casts them is not, but only
            // close by.
            let clip = *view * center.extend(1.0);
            let is_ahead = clip.w > -radius * 3.0;
            (size > SMALLEST && is_ahead).then_some((size, (center, radius)))
        })
        .collect();
    seen.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut chosen: Vec<Ball> = Vec::new();
    for (_, (center, radius)) in seen {
        let is_inside = |ball: &Ball| ball.0.distance(center) + radius < ball.1 * 1.1;
        if chosen.len() < MOST_SHADOWS && !chosen.iter().any(is_inside) {
            chosen.push((center, radius));
        }
    }
    chosen
}
