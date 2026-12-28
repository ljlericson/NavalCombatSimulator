//! Each loader turns one file format into the same CPU-side `ModelData`.

mod gltf;
mod ufbx;

use std::path::{Path, PathBuf};

use anyhow::bail;
use glam::Vec3;
use image::RgbaImage;

use crate::model::Vertex;

/// Index of the plain white material that every `ModelData` starts with.
pub const DEFAULT_MATERIAL: usize = 0;

pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub material: usize,
}

pub struct MaterialData {
    pub image: Option<RgbaImage>,
    /// The file references a texture, but it could not be loaded.
    pub texture_failed: bool,
    /// Address modes for U and V.
    pub wrap: [wgpu::AddressMode; 2],
}

impl Default for MaterialData {
    fn default() -> Self {
        Self {
            image: None,
            texture_failed: false,
            wrap: [wgpu::AddressMode::Repeat; 2],
        }
    }
}

pub struct ModelData {
    pub meshes: Vec<MeshData>,
    pub materials: Vec<MaterialData>,
}

impl Default for ModelData {
    fn default() -> Self {
        Self {
            meshes: Vec::new(),
            materials: vec![MaterialData::default()],
        }
    }
}

pub fn load(path: &Path) -> anyhow::Result<ModelData> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    match extension.as_str() {
        "obj" | "fbx" => ufbx::load(path),
        "gltf" | "glb" => gltf::load(path),
        _ => bail!("unsupported format '{extension}' (expected obj, fbx, gltf, glb, stl or ply)"),
    }
}

/// Find a texture referenced by a model file. Paths stored in models are often
/// absolute paths from the author's computer, so also try just the file name.
fn find_texture(model_path: &Path, references: &[&str]) -> Option<PathBuf> {
    let directory = model_path.parent().unwrap_or(Path::new("."));
    for reference in references.iter().filter(|r| !r.is_empty()) {
        let reference = PathBuf::from(reference.replace('\\', "/"));
        let mut candidates = vec![directory.join(&reference)];
        if let Some(name) = reference.file_name() {
            candidates.push(directory.join(name));
            candidates.push(directory.join("textures").join(name));
            candidates.push(directory.join("Textures").join(name));
        }
        if let Some(found) = candidates.into_iter().find(|c| c.is_file()) {
            return Some(found);
        }
    }
    None
}

/// A broken or missing texture is not fatal: warn and draw the default texture.
fn open_texture(model_path: &Path, references: &[&str]) -> Option<RgbaImage> {
    let Some(path) = find_texture(model_path, references) else {
        eprintln!("warning: texture not found: {references:?}");
        return None;
    };
    image::open(&path)
        .inspect_err(|e| eprintln!("warning: {}: {e}", path.display()))
        .ok()
        .map(|i| i.to_rgba8())
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Smooth normals, weighted by triangle area.
fn generate_normals(vertices: &mut [Vertex], indices: &[u32]) {
    for vertex in vertices.iter_mut() {
        vertex.normal = [0.0; 3];
    }
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| Vec3::from(vertices[i as usize].position));
        let face = (b - a).cross(c - a);
        for &i in triangle {
            let normal = &mut vertices[i as usize].normal;
            *normal = (Vec3::from(*normal) + face).to_array();
        }
    }
    for vertex in vertices {
        vertex.normal = Vec3::from(vertex.normal).normalize_or_zero().to_array();
    }
}
