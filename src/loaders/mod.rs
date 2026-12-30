//! Each loader turns one file format into the same CPU-side `ModelData`.

mod gltf;
mod ufbx;

use std::collections::{HashMap, HashSet};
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

    let data = match extension.as_str() {
        "obj" | "fbx" => ufbx::load(path),
        "gltf" | "glb" => gltf::load(path),
        _ => bail!("unsupported format '{extension}' (expected obj, fbx, gltf, glb, stl or ply)"),
    }?;
    let mut data = data.merged();
    for mesh in &mut data.meshes {
        mesh.turn_to_normals();
    }
    Ok(data)
}

impl ModelData {
    /// Join meshes with the same material: some models consist of hundreds of
    /// parts, and drawing each on its own is slow.
    fn merged(self) -> Self {
        let mut meshes: Vec<MeshData> = Vec::new();
        for mesh in self.meshes {
            let Some(same) = meshes.iter_mut().find(|m| m.material == mesh.material) else {
                meshes.push(mesh);
                continue;
            };
            let first = same.vertices.len() as u32;
            same.vertices.extend(mesh.vertices);
            same.indices.extend(mesh.indices.iter().map(|i| i + first));
        }
        Self { meshes, ..self }
    }
}

impl ModelData {
    /// Take out all triangles that lie completely between two corners.
    pub fn take(&mut self, from: Vec3, to: Vec3) -> Vec<MeshData> {
        let mut taken = Vec::new();
        for mesh in &mut self.meshes {
            let is_inside = |i: &u32| {
                let at = Vec3::from(mesh.vertices[*i as usize].position);
                at.cmpge(from).all() && at.cmple(to).all()
            };
            let triangles = mesh.indices.as_chunks::<3>().0.iter();
            let (inside, rest): (Vec<[u32; 3]>, Vec<[u32; 3]>) =
                triangles.partition(|triangle| triangle.iter().all(is_inside));
            if inside.is_empty() {
                continue;
            }
            // Only the corners that it needs.
            let mut places = HashMap::new();
            let mut vertices = Vec::new();
            let indices = inside.as_flattened().iter().map(|&i| {
                *places.entry(i).or_insert_with(|| {
                    vertices.push(mesh.vertices[i as usize]);
                    vertices.len() as u32 - 1
                })
            });
            let indices = indices.collect();
            taken.push(MeshData {
                vertices,
                indices,
                material: mesh.material,
            });
            mesh.indices = rest.into_flattened();
        }
        taken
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

impl MeshData {
    /// Make the front of every triangle the side that its normals point to. Programs
    /// disagree about which side that is once a part is mirrored, but the normals are
    /// right.
    fn turn_to_normals(&mut self) {
        for triangle in self.indices.as_chunks_mut::<3>().0 {
            let [a, b, c] = triangle.map(|i| &self.vertices[i as usize]);
            let [from, to, other] = [a, b, c].map(|v| Vec3::from(v.position));
            let front = (to - from).cross(other - from);
            let normal: Vec3 = [a, b, c].map(|v| Vec3::from(v.normal)).iter().sum();
            if front.dot(normal) < 0.0 {
                triangle.swap(1, 2);
            }
        }
    }

    /// A coarse version to look at from far away: all corners within a cell of
    /// this size become one, and triangles that get lost that way are dropped.
    /// Corners that face in different directions stay apart, or sharp edges
    /// would be lit as if they were round.
    pub fn simplified(&self, cell: f32) -> Self {
        let mut cells: HashMap<([i32; 3], [i8; 3]), u32> = HashMap::new();
        let mut vertices: Vec<Vertex> = Vec::new();
        let places: Vec<u32> = self
            .vertices
            .iter()
            .map(|vertex| {
                let place = vertex.position.map(|p| (p / cell).floor() as i32);
                let facing = vertex.normal.map(|n| n.round() as i8);
                *cells.entry((place, facing)).or_insert_with(|| {
                    vertices.push(*vertex);
                    vertices.len() as u32 - 1
                })
            })
            .collect();
        let mut seen = HashSet::new();
        let mut indices = Vec::new();
        for triangle in self.indices.as_chunks::<3>().0 {
            let triangle = triangle.map(|i| places[i as usize]);
            let [a, b, c] = triangle;
            // Corners in the same cell but with different normals count as one.
            let cell_of = |i: u32| {
                vertices[i as usize]
                    .position
                    .map(|p| (p / cell).floor() as i32)
            };
            let is_flat =
                cell_of(a) == cell_of(b) || cell_of(b) == cell_of(c) || cell_of(a) == cell_of(c);
            let mut sorted = triangle;
            sorted.sort_unstable();
            if !is_flat && seen.insert(sorted) {
                indices.extend(triangle);
            }
        }
        Self {
            vertices,
            indices,
            material: self.material,
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat square of `side` by `side` tiles, each a metre wide.
    fn tiles(side: u32) -> MeshData {
        let corner = |x: u32, z: u32| Vertex {
            position: [x as f32 + 0.5, 0.5, z as f32 + 0.5],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0; 2],
            color: [1.0; 4],
        };
        let row = side + 1;
        let corners = (0..row * row).map(|i| corner(i % row, i / row));
        let tiles = (0..side * side).flat_map(|i| {
            let a = i / side * row + i % side;
            [a, a + row, a + 1, a + 1, a + row, a + row + 1]
        });
        MeshData {
            vertices: corners.collect(),
            indices: tiles.collect(),
            material: 0,
        }
    }

    #[test]
    fn triangles_are_turned_to_where_their_normals_point() {
        let right = tiles(2);
        let mut mesh = tiles(2);
        for triangle in mesh.indices.as_chunks_mut::<3>().0.iter_mut().step_by(2) {
            triangle.swap(1, 2);
        }
        assert_ne!(mesh.indices, right.indices);
        mesh.turn_to_normals();
        assert_eq!(mesh.indices, right.indices);
    }

    #[test]
    fn simplified_meshes_keep_their_shape() {
        let mesh = tiles(40);
        let simple = mesh.simplified(4.0);
        assert!(simple.indices.len() * 10 < mesh.indices.len());
        let area = |mesh: &MeshData| -> f32 {
            let triangles = mesh.indices.as_chunks::<3>().0.iter();
            triangles
                .map(|triangle| {
                    let [a, b, c] =
                        triangle.map(|i| Vec3::from(mesh.vertices[i as usize].position));
                    let normal = (b - a).cross(c - a);
                    assert!(normal.y > 0.0, "still faces up");
                    normal.length() * 0.5
                })
                .sum()
        };
        assert!((area(&simple) / area(&mesh) - 1.0).abs() < 0.2);
    }

    #[test]
    fn meshes_with_the_same_material_are_joined() {
        let mut other = tiles(3);
        other.material = 1;
        let data = ModelData {
            meshes: vec![tiles(2), other, tiles(4)],
            ..ModelData::default()
        };
        let joined = data.merged().meshes;
        assert_eq!(joined.len(), 2);
        assert_eq!(joined[0].indices.len(), (4 + 16) * 6);
        let last = *joined[0].indices.iter().max().unwrap() as usize;
        assert_eq!(last, joined[0].vertices.len() - 1);
    }
}
