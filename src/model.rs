//! GPU side of a model: buffers, material bind groups and drawing.
//! File parsing lives in `loaders/`.

use std::path::Path;

use anyhow::ensure;
use glam::Vec3;
use wgpu::util::DeviceExt;

use crate::loaders;
use crate::shader;
use crate::texture::Texture;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// (0, 0) is the top-left of the texture.
    pub uv: [f32; 2],
    /// Linear RGBA, multiplied with the texture. White if the file has no colour.
    pub color: [f32; 4],
}

impl Vertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4
    ];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

struct Mesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    material: usize,
}

pub struct Model {
    meshes: Vec<Mesh>,
    materials: Vec<wgpu::BindGroup>,
    /// Centre of the bounding box, used to frame the camera.
    pub center: Vec3,
    /// Radius of a sphere around `center` that contains every vertex.
    pub radius: f32,
}

impl Model {
    /// Load OBJ, FBX, glTF, GLB, STL or PLY, chosen by file extension.
    pub fn load(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        material_layout: &wgpu::BindGroupLayout,
        path: &Path,
    ) -> anyhow::Result<Self> {
        let data = loaders::load(path)?;

        let materials = data
            .materials
            .iter()
            .map(|material| {
                let texture = match &material.image {
                    Some(image) => Texture::from_image(device, queue, image, material.wrap),
                    None if material.texture_failed => Texture::default(device, queue),
                    None => Texture::solid(device, queue, [255; 4]),
                };
                shader::bind_group(
                    device,
                    "material",
                    material_layout,
                    &[
                        wgpu::BindingResource::TextureView(&texture.view),
                        wgpu::BindingResource::Sampler(&texture.sampler),
                    ],
                )
            })
            .collect();

        let mut meshes = Vec::new();
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);

        for mesh in data.meshes.iter().filter(|m| !m.indices.is_empty()) {
            for vertex in &mesh.vertices {
                min = min.min(Vec3::from(vertex.position));
                max = max.max(Vec3::from(vertex.position));
            }
            meshes.push(Mesh {
                vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("mesh vertices"),
                    contents: bytemuck::cast_slice(&mesh.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
                indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("mesh indices"),
                    contents: bytemuck::cast_slice(&mesh.indices),
                    usage: wgpu::BufferUsages::INDEX,
                }),
                index_count: mesh.indices.len() as u32,
                material: mesh.material,
            });
        }

        ensure!(
            !meshes.is_empty(),
            "{} contains no triangles",
            path.display()
        );

        Ok(Self {
            meshes,
            materials,
            center: (min + max) * 0.5,
            radius: ((max - min).length() * 0.5).max(0.001),
        })
    }

    /// A model with nothing to draw, for tests that have no GPU.
    #[cfg(test)]
    pub fn empty(radius: f32) -> Self {
        Self {
            meshes: Vec::new(),
            materials: Vec::new(),
            center: Vec3::ONE,
            radius,
        }
    }

    /// Expects the pipeline, frame (group 0), lighting (group 1)
    /// and object (group 3) to be set already.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        for mesh in &self.meshes {
            pass.set_bind_group(2, &self.materials[mesh.material], &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        }
    }
}
