//! glTF 2.0: `.gltf` (with external or inline data) and binary `.glb`.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use anyhow::Context;
use glam::{Mat3, Mat4, Vec3};
use gltf::{image::Format, material::AlphaMode, mesh::Mode, texture::WrappingMode};
use image::RgbaImage;

use super::{DEFAULT_MATERIAL, MaterialData, MeshData, ModelData, generate_normals};
use crate::model::Vertex;

struct Importer {
    buffers: Vec<gltf::buffer::Data>,
    /// `None` where an image failed to load or isn't needed.
    images: Vec<Option<gltf::image::Data>>,
    /// glTF material index -> our material index
    materials: HashMap<usize, usize>,
    data: ModelData,
}

pub fn load(path: &Path) -> anyhow::Result<ModelData> {
    let context = || format!("failed to load {}", path.display());
    let gltf::Gltf { document, blob } = gltf::Gltf::open(path).with_context(context)?;
    let base = path.parent();
    let buffers = gltf::import_buffers(&document, base, blob).with_context(context)?;
    // `gltf::import` gives up on the whole model if one image is broken, so load them one by one.
    // Only colours are used; other maps would take a long time for nothing.
    let colors: HashSet<usize> = document
        .materials()
        .filter_map(|material| material.pbr_metallic_roughness().base_color_texture())
        .map(|info| info.texture().source().index())
        .collect();
    let images = document
        .images()
        .map(|image| {
            if !colors.contains(&image.index()) {
                return None;
            }
            gltf::image::Data::from_source(image.source(), base, &buffers)
                .inspect_err(|e| eprintln!("warning: glTF image {}: {e}", image.index()))
                .ok()
        })
        .collect();
    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next())
        .context("glTF file has no scene")?;

    let mut importer = Importer {
        buffers,
        images,
        materials: HashMap::new(),
        data: ModelData::default(),
    };
    for node in scene.nodes() {
        importer.visit(&node, Mat4::IDENTITY)?;
    }
    Ok(importer.data)
}

impl Importer {
    /// Walk the node tree, baking each node's transform into its vertices.
    fn visit(&mut self, node: &gltf::Node, parent: Mat4) -> anyhow::Result<()> {
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        if let Some(mesh) = node.mesh() {
            // The spec says to ignore the node transform for skinned meshes.
            let transform = if node.skin().is_some() {
                Mat4::IDENTITY
            } else {
                world
            };
            for primitive in mesh.primitives() {
                self.add_primitive(&primitive, transform)?;
            }
        }
        for child in node.children() {
            self.visit(&child, world)?;
        }
        Ok(())
    }

    fn add_primitive(&mut self, primitive: &gltf::Primitive, world: Mat4) -> anyhow::Result<()> {
        if !matches!(
            primitive.mode(),
            Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan
        ) {
            return Ok(()); // points and lines
        }

        let source = primitive.material();
        let pbr = source.pbr_metallic_roughness();
        let base_color = pbr.base_color_factor(); // already linear
        let material = self.material(&source);

        let reader = primitive.reader(|b| self.buffers.get(b.index()).map(|d| d.0.as_slice()));
        let positions: Vec<[f32; 3]> = reader
            .read_positions()
            .context("primitive has no positions")?
            .collect();
        let count = positions.len();

        let normals: Option<Vec<[f32; 3]>> = reader.read_normals().map(Iterator::collect);
        let uv_set = pbr.base_color_texture().map_or(0, |t| t.tex_coord());
        let uvs: Option<Vec<[f32; 2]>> = reader
            .read_tex_coords(uv_set)
            .map(|t| t.into_f32().collect());
        let colors: Option<Vec<[f32; 4]>> =
            reader.read_colors(0).map(|c| c.into_rgba_f32().collect());

        let normal_matrix = Mat3::from_mat4(world).inverse().transpose();
        let mut vertices: Vec<Vertex> = (0..count)
            .map(|i| {
                let vertex_color = colors.as_ref().map_or([1.0; 4], |c| c[i]);
                Vertex {
                    position: world.transform_point3(Vec3::from(positions[i])).to_array(),
                    normal: normals.as_ref().map_or([0.0; 3], |n| {
                        (normal_matrix * Vec3::from(n[i]))
                            .normalize_or_zero()
                            .to_array()
                    }),
                    // glTF already puts (0, 0) at the top-left.
                    uv: uvs.as_ref().map_or([0.0; 2], |t| t[i]),
                    color: [
                        base_color[0] * vertex_color[0],
                        base_color[1] * vertex_color[1],
                        base_color[2] * vertex_color[2],
                        1.0, // alpha is handled in the texture
                    ],
                }
            })
            .collect();

        let raw: Vec<u32> = match reader.read_indices() {
            Some(indices) => indices.into_u32().collect(),
            None => (0..count as u32).collect(),
        };
        let mut indices: Vec<u32> = match primitive.mode() {
            Mode::TriangleStrip => (0..raw.len().saturating_sub(2))
                // Every other triangle in a strip has its winding reversed.
                .flat_map(|i| [raw[i], raw[i + 1 + i % 2], raw[i + 2 - i % 2]])
                .collect(),
            Mode::TriangleFan => (1..raw.len().saturating_sub(1))
                .flat_map(|i| [raw[0], raw[i], raw[i + 1]])
                .collect(),
            _ => raw,
        };
        indices.truncate(indices.len() / 3 * 3);

        if normals.is_none() {
            if world.determinant() < 0.0 {
                for triangle in indices.as_chunks_mut::<3>().0 {
                    triangle.swap(1, 2);
                }
            }
            generate_normals(&mut vertices, &indices);
        }

        self.data.meshes.push(MeshData {
            vertices,
            indices,
            material,
        });
        Ok(())
    }

    fn material(&mut self, source: &gltf::Material) -> usize {
        let Some(id) = source.index() else {
            return DEFAULT_MATERIAL;
        };
        if let Some(&index) = self.materials.get(&id) {
            return index;
        }

        let pbr = source.pbr_metallic_roughness();
        let mut material = MaterialData::default();
        if let Some(info) = pbr.base_color_texture() {
            let texture = info.texture();
            let wrap = |mode| match mode {
                WrappingMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
                WrappingMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
                WrappingMode::Repeat => wgpu::AddressMode::Repeat,
            };
            let sampler = texture.sampler();
            material.wrap = [wrap(sampler.wrap_s()), wrap(sampler.wrap_t())];
            material.image = self
                .images
                .get(texture.source().index())
                .and_then(Option::as_ref)
                .and_then(to_rgba8);
            material.texture_failed = material.image.is_none();

            // The shader discards alpha below 0.5, so turn each mode into 0 or 255.
            let cutoff = match source.alpha_mode() {
                AlphaMode::Opaque => 0.0,
                AlphaMode::Mask => source.alpha_cutoff().unwrap_or(0.5),
                AlphaMode::Blend => 0.02, // no blending yet: draw glass as solid
            };
            let factor = pbr.base_color_factor()[3];
            for pixel in material.image.iter_mut().flat_map(|i| i.pixels_mut()) {
                let alpha = f32::from(pixel[3]) / 255.0 * factor;
                pixel[3] = if alpha >= cutoff { 255 } else { 0 };
            }
        }

        self.data.materials.push(material);
        let index = self.data.materials.len() - 1;
        self.materials.insert(id, index);
        index
    }
}

/// The importer keeps each image's original channel layout; we always want RGBA8.
fn to_rgba8(image: &gltf::image::Data) -> Option<RgbaImage> {
    let (channels, bytes) = match image.format {
        Format::R8 => (1, 1),
        Format::R8G8 => (2, 1),
        Format::R8G8B8 => (3, 1),
        Format::R8G8B8A8 => (4, 1),
        Format::R16 => (1, 2),
        Format::R16G16 => (2, 2),
        Format::R16G16B16 => (3, 2),
        Format::R16G16B16A16 => (4, 2),
        other => {
            eprintln!("warning: unsupported glTF image format {other:?}");
            return None;
        }
    };
    let pixels = image
        .pixels
        .chunks_exact(channels * bytes)
        .flat_map(|p| {
            // 16-bit values are little endian, so keep the second (high) byte.
            let c = |i: usize| p[i * bytes + bytes - 1];
            match channels {
                1 => [c(0), c(0), c(0), 255],
                2 => [c(0), c(0), c(0), c(1)],
                3 => [c(0), c(1), c(2), 255],
                _ => [c(0), c(1), c(2), c(3)],
            }
        })
        .collect();
    RgbaImage::from_raw(image.width, image.height, pixels)
}
