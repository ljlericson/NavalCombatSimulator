//! Terrain and foliage on the GPU side.

use std::rc::Rc;

use glam::{Mat4, Vec2, Vec3};

use crate::data::{BiomeDef, LandPlacement};
use crate::loaders::srgb_to_linear;
use crate::settings::Graphics;
use crate::shader::{self, Layouts, shader_source};
use crate::terrain::{Heightmap, PATCH_SIDE, Patch, View};

/// Plants are placed on a square grid around the camera, which is split into
/// blocks so that those out of view can be skipped. Both must match
/// foliage.wgsl. Further away, the ground is tinted instead.
const BLOCK_SIDE: u32 = 32;
const BLOCKS_PER_SIDE: u32 = 16;
/// Must match `PLANT_SIDES * PLANT_RINGS * 6` in foliage.wgsl.
const PLANT_VERTICES: u32 = 5 * 4 * 6;
/// Closer together than this costs a lot and can't be told apart.
const MIN_FOLIAGE_SPACING: f32 = 6.0;

/// A heightmap with a biome applied, ready to be placed in any number of spots.
pub struct Terrain {
    /// Shared with navigation.
    pub heightmap: Rc<Heightmap>,
    heights: wgpu::TextureView,
    surface: wgpu::TextureView,
    sampler: wgpu::Sampler,
    look: LandUniform,
}

/// Terrain at a position in the world.
pub struct Land {
    terrain: Rc<Terrain>,
    /// The north-west corner.
    corner: Vec2,
    bind_group: wgpu::BindGroup,
}

/// Must match `Land` in land.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LandUniform {
    corner: [f32; 2],
    cell: f32,
    cells: f32,
    /// Linear RGB, and the altitude up to which it applies.
    beach: [f32; 4],
    lowland: [f32; 4],
    highland: [f32; 4],
    peak: [f32; 4],
    /// Linear RGB, and the y of a normal at the steepest slope that isn't rock.
    rock: [f32; 4],
    foliage: [f32; 4],
    foliage_spacing: f32,
    foliage_height: f32,
    foliage_roundness: f32,
    padding: f32,
}

impl Terrain {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        heightmap: Heightmap,
        biome: &BiomeDef,
    ) -> Self {
        let side = heightmap.side;
        let heights = upload(
            device,
            queue,
            side,
            wgpu::TextureFormat::R32Float,
            &[bytemuck::cast_slice(&heightmap.heights)],
        );
        let levels = shrink(heightmap.surface(&biome.foliage), side);
        let levels: Vec<&[u8]> = levels.iter().map(|l| bytemuck::cast_slice(l)).collect();
        let surface = upload(
            device,
            queue,
            side,
            wgpu::TextureFormat::Rgba8Unorm,
            &levels,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("terrain"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });

        let color = |rgb: [u8; 3], extra: f32| {
            let [r, g, b] = rgb.map(|c| srgb_to_linear(f32::from(c) / 255.0));
            [r, g, b, extra]
        };
        let foliage = &biome.foliage;
        let look = LandUniform {
            corner: [0.0; 2], // set for each placement
            cell: heightmap.cell,
            cells: heightmap.cells() as f32,
            beach: color(biome.beach.color, biome.beach.up_to),
            lowland: color(biome.lowland.color, biome.lowland.up_to),
            highland: color(biome.highland.color, biome.highland.up_to),
            peak: color(biome.peak_color, 0.0),
            rock: color(biome.rock.color, biome.rock.min_slope.to_radians().cos()),
            foliage: color(foliage.color, 0.0),
            foliage_spacing: foliage.spacing.max(MIN_FOLIAGE_SPACING),
            foliage_height: foliage.height,
            foliage_roundness: foliage.roundness.clamp(0.0, 1.0),
            padding: 0.0,
        };
        Self {
            heightmap: Rc::new(heightmap),
            heights,
            surface,
            sampler,
            look,
        }
    }
}

impl Land {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        terrain: Rc<Terrain>,
        placement: &LandPlacement,
    ) -> Self {
        let corner = Vec2::from(placement.position) - terrain.heightmap.size() * 0.5;
        let uniform = LandUniform {
            corner: corner.to_array(),
            ..terrain.look
        };
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("land"),
            size: size_of::<LandUniform>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, bytemuck::bytes_of(&uniform));
        let bind_group = shader::bind_group(
            device,
            "land",
            layout,
            &[
                buffer.as_entire_binding(),
                wgpu::BindingResource::TextureView(&terrain.heights),
                wgpu::BindingResource::TextureView(&terrain.surface),
                wgpu::BindingResource::Sampler(&terrain.sampler),
            ],
        );
        Self {
            terrain,
            corner,
            bind_group,
        }
    }

    /// The shape of the ground, and the position of its north-west corner.
    pub fn ground(&self) -> (Rc<Heightmap>, Vec2) {
        (self.terrain.heightmap.clone(), self.corner)
    }

    /// The blocks of plants that are within `distance` and on the screen.
    fn plant_blocks(&self, view: &View, distance: f32) -> Vec<u32> {
        let map = &self.terrain.heightmap;
        let spacing = self.terrain.look.foliage_spacing;
        let camera = Vec2::new(view.camera.x, view.camera.z);
        // The same grid as in foliage.wgsl.
        let nearest = ((camera - self.corner) / spacing).floor();
        let first = nearest - (BLOCK_SIDE * BLOCKS_PER_SIDE / 2) as f32;
        let width = BLOCK_SIDE as f32 * spacing;
        // Plants reach a little beyond the square they belong to.
        let margin = Vec3::splat(self.terrain.look.foliage_height * 1.3);
        let land_end = self.corner + map.size();
        (0..BLOCKS_PER_SIDE * BLOCKS_PER_SIDE)
            .filter(|index| {
                let block = Vec2::new(
                    (index % BLOCKS_PER_SIDE) as f32,
                    (index / BLOCKS_PER_SIDE) as f32,
                );
                let start = self.corner + first * spacing + block * width;
                let end = start + width;
                let low = Vec3::new(start.x, map.min, start.y) - margin;
                let high = Vec3::new(end.x, map.max, end.y) + margin;
                camera.distance(camera.clamp(start, end)) < distance
                    && end.cmpgt(self.corner).all()
                    && start.cmplt(land_end).all()
                    && view.can_see(low, high)
            })
            .collect()
    }
}

pub struct LandRenderer {
    terrain: wgpu::RenderPipeline,
    foliage: wgpu::RenderPipeline,
    patches: wgpu::Buffer,
    /// How many patches of each land to draw this frame, in order.
    counts: Vec<u32>,
    /// Which blocks of plants to draw on each land.
    plant_blocks: Vec<Vec<u32>>,
}

impl LandRenderer {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        layouts: &Layouts,
    ) -> Self {
        let bind_group_layouts = [
            Some(&layouts.frame),
            Some(&layouts.lighting),
            Some(&layouts.land),
        ];
        let patch_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<Patch>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32, 2 => Float32],
        };
        let terrain = shader::solid_pipeline(
            device,
            "terrain",
            shader_source!("lighting.wgsl", "land.wgsl", "terrain.wgsl"),
            &bind_group_layouts,
            &[Some(patch_layout)],
            target_format,
            Some(wgpu::Face::Back),
        );
        let foliage = shader::solid_pipeline(
            device,
            "foliage",
            shader_source!("lighting.wgsl", "land.wgsl", "foliage.wgsl"),
            &bind_group_layouts,
            &[],
            target_format,
            Some(wgpu::Face::Back),
        );
        Self {
            terrain,
            foliage,
            patches: patch_buffer(device, 512),
            counts: Vec::new(),
            plant_blocks: Vec::new(),
        }
    }

    /// Choose what to draw this frame. Call before `draw`.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lands: &[Land],
        camera: Vec3,
        view_proj: &Mat4,
        graphics: &Graphics,
    ) {
        let mut all = Vec::new();
        self.counts.clear();
        self.plant_blocks.clear();
        for land in lands {
            let view = View {
                corner: land.corner,
                camera,
                view_proj,
            };
            self.plant_blocks
                .push(land.plant_blocks(&view, graphics.tree_distance));
            let patches = land
                .terrain
                .heightmap
                .patches(&view, graphics.terrain_detail);
            self.counts.push(patches.len() as u32);
            all.extend(patches);
        }
        let bytes: &[u8] = bytemuck::cast_slice(&all);
        if bytes.len() as u64 > self.patches.size() {
            self.patches = patch_buffer(device, all.len().next_power_of_two());
        }
        queue.write_buffer(&self.patches, 0, bytes);
    }

    /// Expects the frame (group 0) and lighting (group 1) to be set already.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, lands: &[Land]) {
        pass.set_pipeline(&self.terrain);
        pass.set_vertex_buffer(0, self.patches.slice(..));
        let mut first = 0;
        for (land, count) in lands.iter().zip(&self.counts) {
            pass.set_bind_group(2, &land.bind_group, &[]);
            pass.draw(0..PATCH_SIDE * PATCH_SIDE * 6, first..first + count);
            first += count;
        }
        pass.set_pipeline(&self.foliage);
        const PLANTS: u32 = BLOCK_SIDE * BLOCK_SIDE;
        for (land, blocks) in lands.iter().zip(&self.plant_blocks) {
            pass.set_bind_group(2, &land.bind_group, &[]);
            for block in blocks {
                pass.draw(0..PLANT_VERTICES, block * PLANTS..(block + 1) * PLANTS);
            }
        }
    }
}

fn patch_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("terrain patches"),
        size: (capacity * size_of::<Patch>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Half-size copies down to one pixel, so distant ground doesn't flicker.
fn shrink(pixels: Vec<[u8; 4]>, side: u32) -> Vec<Vec<[u8; 4]>> {
    let mut levels = vec![pixels];
    let mut side = side as usize;
    while side > 1 {
        let source = levels.last().expect("starts with one level");
        let half = side / 2;
        let smaller = (0..half * half)
            .map(|i| {
                let (x, y) = (i % half * 2, i / half * 2);
                let corners = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .map(|(dx, dy)| source[(y + dy) * side + x + dx]);
                std::array::from_fn(|c| {
                    (corners.iter().map(|p| u32::from(p[c])).sum::<u32>() / 4) as u8
                })
            })
            .collect();
        levels.push(smaller);
        side = half;
    }
    levels
}

/// A square texture from its mip levels, largest first. Pixels are 4 bytes.
fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    side: u32,
    format: wgpu::TextureFormat,
    levels: &[&[u8]],
) -> wgpu::TextureView {
    let size = |side: u32| wgpu::Extent3d {
        width: side,
        height: side,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("terrain"),
        size: size(side),
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, bytes) in (0..).zip(levels) {
        let side = (side >> level).max(1);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                mip_level: level,
                ..texture.as_image_copy()
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * side),
                rows_per_image: Some(side),
            },
            size(side),
        );
    }
    texture.create_view(&Default::default())
}
