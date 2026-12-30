//! GPU side of a model: buffers, material bind groups and drawing.
//! File parsing lives in `loaders/`.

use std::path::Path;

use anyhow::{Context, ensure};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use crate::loaders::{self, MeshData};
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

/// The coarse version of a model has this many cells along its longest side.
const COARSE_CELLS: f32 = 160.0;
/// The same for the one between that and all of it. Only models with more
/// triangles than this get one.
const MEDIUM_CELLS: f32 = 800.0;
const MEDIUM_TRIANGLES: usize = 150_000;
/// Pixels below which nobody sees whether a cell has any detail.
const CELL_PIXELS: f32 = 1.2;
/// Models smaller than this many pixels aren't drawn.
const SMALLEST: f32 = 0.7;

/// How much of a model is worth drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    Hidden,
    Coarse,
    Medium,
    Fine,
}

pub struct Model {
    meshes: Vec<Mesh>,
    coarse: Vec<Mesh>,
    /// Empty if all of it is cheap enough to draw.
    medium: Vec<Mesh>,
    /// A sphere around all of it.
    pub center: Vec3,
    pub radius: f32,
    /// Roughly where its surface is: the corners of the coarse version.
    pub outline: Vec<Vec3>,
    materials: Vec<wgpu::BindGroup>,
}

impl Model {
    /// Load OBJ, FBX, glTF, GLB, STL or PLY, chosen by file extension. `paint` is
    /// multiplied with the colours. Everything between one of the pairs of corners
    /// becomes a model of its own; the first model is what is left.
    pub fn load(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        material_layout: &wgpu::BindGroupLayout,
        path: &Path,
        paint: [f32; 3],
        parts: &[[Vec3; 2]],
    ) -> anyhow::Result<Vec<Self>> {
        let mut data = loaders::load(path)?;
        for vertex in data.meshes.iter_mut().flat_map(|mesh| &mut mesh.vertices) {
            for (color, paint) in vertex.color.iter_mut().zip(paint) {
                *color *= paint;
            }
        }
        let materials: Vec<wgpu::BindGroup> = data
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
        let parts: Vec<_> = parts
            .iter()
            .map(|[from, to]| data.take(*from, *to))
            .collect();
        std::iter::once(data.meshes)
            .chain(parts)
            .map(|meshes| {
                Self::upload(device, &meshes, materials.clone())
                    .with_context(|| path.display().to_string())
            })
            .collect()
    }

    fn upload(
        device: &wgpu::Device,
        data: &[MeshData],
        materials: Vec<wgpu::BindGroup>,
    ) -> anyhow::Result<Self> {
        let upload = |mesh: &MeshData| {
            (!mesh.indices.is_empty()).then(|| Mesh {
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
            })
        };
        let meshes: Vec<Mesh> = data.iter().filter_map(upload).collect();
        ensure!(!meshes.is_empty(), "there are no triangles");

        // What was cut off leaves unused vertices behind.
        let used = |mesh: &MeshData| -> Vec<Vec3> {
            let mut indices = mesh.indices.clone();
            indices.sort_unstable();
            indices.dedup();
            let vertices = indices.iter().map(|&i| &mesh.vertices[i as usize]);
            vertices.map(|v| Vec3::from(v.position)).collect()
        };
        let corners = data.iter().flat_map(used);
        let (low, high) = corners.fold((Vec3::MAX, Vec3::MIN), |(low, high), corner| {
            (low.min(corner), high.max(corner))
        });
        let longest = (high - low).max_element().max(1e-3);
        let simplified = |cells: f32| -> Vec<Mesh> {
            let meshes = data.iter().map(|mesh| mesh.simplified(longest / cells));
            meshes.filter_map(|mesh| upload(&mesh)).collect()
        };
        let rough = data
            .iter()
            .map(|mesh| mesh.simplified(longest / COARSE_CELLS));
        let outline = rough.flat_map(|mesh| used(&mesh));
        let triangles: usize = data.iter().map(|m| m.indices.len() / 3).sum();
        let is_heavy = triangles > MEDIUM_TRIANGLES;
        Ok(Self {
            coarse: simplified(COARSE_CELLS),
            medium: is_heavy
                .then(|| simplified(MEDIUM_CELLS))
                .unwrap_or_default(),
            meshes,
            center: (low + high) * 0.5,
            radius: (high - low).length() * 0.5,
            outline: outline.collect(),
            materials,
        })
    }

    /// A model with nothing to draw, for tests that have no GPU.
    #[cfg(test)]
    pub fn empty() -> Self {
        Self {
            meshes: Vec::new(),
            coarse: Vec::new(),
            medium: Vec::new(),
            center: Vec3::ZERO,
            radius: 1.0,
            outline: Vec::new(),
            materials: Vec::new(),
        }
    }

    /// How much to draw of an object with this model. `height` is that of the
    /// screen in pixels.
    pub fn detail(&self, transform: &Mat4, view_proj: &Mat4, height: f32) -> Detail {
        let scale = transform.x_axis.truncate().length();
        let radius = self.radius * scale;
        let clip = *view_proj * transform.transform_point3(self.center).extend(1.0);
        // The sides of the view, each as a plane through the camera.
        let rows = view_proj.transpose();
        let is_outside = [rows.x_axis, -rows.x_axis, rows.y_axis, -rows.y_axis]
            .into_iter()
            .zip([clip.x, -clip.x, clip.y, -clip.y])
            .any(|(row, at)| {
                let plane = row + rows.w_axis;
                at + clip.w < -radius * plane.truncate().length()
            });
        if is_outside || clip.w < -radius {
            return Detail::Hidden;
        }
        if clip.w < radius {
            return Detail::Fine; // the camera may be inside
        }
        let pixels = rows.y_axis.truncate().length() * height * 0.5 / clip.w;
        if radius * 2.0 * pixels < SMALLEST {
            Detail::Hidden
        } else if radius * 2.0 / COARSE_CELLS * pixels < CELL_PIXELS {
            Detail::Coarse
        } else if !self.medium.is_empty() && radius * 2.0 / MEDIUM_CELLS * pixels < CELL_PIXELS {
            Detail::Medium
        } else {
            Detail::Fine
        }
    }

    fn meshes(&self, detail: Detail) -> &[Mesh] {
        match detail {
            Detail::Hidden => &[],
            Detail::Coarse => &self.coarse,
            Detail::Medium if !self.medium.is_empty() => &self.medium,
            Detail::Medium | Detail::Fine => &self.meshes,
        }
    }

    /// Expects the pipeline, frame (group 0), lighting (group 1)
    /// and object (group 3) to be set already.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, detail: Detail) {
        for mesh in self.meshes(detail) {
            pass.set_bind_group(2, &self.materials[mesh.material], &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        }
    }

    /// The same without materials.
    pub fn draw_shape(&self, pass: &mut wgpu::RenderPass<'_>, detail: Detail) {
        for mesh in self.meshes(detail) {
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec2;

    use super::*;
    use crate::camera::Camera;

    #[test]
    fn only_what_can_be_seen_is_drawn_in_full() {
        let mut camera = Camera::new();
        camera.visit(Vec2::ZERO, 300.0);
        let view = camera.view_proj(1.5);
        let model = Model {
            radius: 100.0,
            ..Model::empty()
        };
        let detail = |place: Vec3| {
            let transform = Mat4::from_translation(place);
            model.detail(&transform, &view, 1000.0)
        };
        let ahead = camera.forward();
        let at = |distance: f32| camera.position + ahead * distance;
        assert_eq!(detail(at(0.0)), Detail::Fine);
        assert_eq!(detail(at(300.0)), Detail::Fine);
        assert_eq!(detail(at(5000.0)), Detail::Coarse);
        assert_eq!(detail(at(500_000.0)), Detail::Hidden);
        assert_eq!(detail(at(-300.0)), Detail::Hidden);
        let aside = ahead.cross(Vec3::Y) * 300.0;
        assert_eq!(detail(at(300.0) + aside * 3.0), Detail::Hidden);
        assert_ne!(detail(at(300.0) + aside * 0.8), Detail::Hidden, "partly");
    }
}
