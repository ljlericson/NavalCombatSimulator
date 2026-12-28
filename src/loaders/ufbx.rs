//! OBJ and FBX, both through the `ufbx` library.

use std::{collections::HashMap, path::Path};

use anyhow::{Context, anyhow};
use image::RgbaImage;

use super::{DEFAULT_MATERIAL, MaterialData, MeshData, ModelData, open_texture, srgb_to_linear};
use crate::model::Vertex;

pub fn load(path: &Path) -> anyhow::Result<ModelData> {
    let filename = path.to_str().context("model path is not valid UTF-8")?;
    let options = ufbx::LoadOpts {
        load_external_files: true, // .mtl files
        ignore_missing_external_files: true,
        generate_missing_normals: true,
        target_axes: ufbx::CoordinateAxes::right_handed_y_up(),
        ..Default::default()
    };
    let scene = ufbx::load_file(filename, options)
        .map_err(|e| anyhow!("failed to load {filename}: {}", &*e.description))?;

    let mut data = ModelData::default();
    // ufbx material id -> (our material index, untextured colour)
    let mut materials: HashMap<u32, (usize, [f32; 4])> = HashMap::new();

    for node in &scene.nodes {
        let Some(mesh) = &node.mesh else { continue };
        if !node.visible {
            continue;
        }

        let to_world = &node.geometry_to_world;
        let normal_matrix = ufbx::matrix_for_normals(to_world);
        let mirrored = ufbx::matrix_determinant(to_world) < 0.0;

        // One output mesh per material used by this node.
        let mut parts: HashMap<usize, MeshData> = HashMap::new();
        let mut triangles = vec![0u32; mesh.max_face_triangles * 3];

        for (face_index, &face) in mesh.faces.iter().enumerate() {
            if face.num_indices < 3 {
                continue; // points and lines
            }
            let slot = mesh
                .face_material
                .get(face_index)
                .map_or(0, |&s| s as usize);
            // Materials set on the node override the ones on the mesh.
            let material = if slot < node.materials.len() {
                Some(&node.materials[slot])
            } else if slot < mesh.materials.len() {
                Some(&mesh.materials[slot])
            } else {
                None
            };
            let (index, color) = match material {
                Some(m) => *materials.entry(m.element.element_id).or_insert_with(|| {
                    let (material, color) = convert_material(path, m);
                    data.materials.push(material);
                    (data.materials.len() - 1, color)
                }),
                None => (DEFAULT_MATERIAL, [1.0; 4]),
            };

            let part = parts.entry(index).or_insert_with(|| MeshData {
                vertices: Vec::new(),
                indices: Vec::new(),
                material: index,
            });

            // Unlike a simple fan, this handles concave polygons.
            let count = ufbx::triangulate_face(&mut triangles, mesh, face) as usize;
            for triangle in triangles[..count * 3].as_chunks::<3>().0 {
                let mut corners = *triangle;
                if mirrored {
                    corners.swap(1, 2);
                }
                for corner in corners.map(|c| c as usize) {
                    let position = ufbx::transform_position(to_world, mesh.vertex_position[corner]);
                    let normal = if mesh.vertex_normal.exists {
                        let n =
                            ufbx::transform_direction(&normal_matrix, mesh.vertex_normal[corner]);
                        glam::DVec3::new(n.x, n.y, n.z)
                            .normalize_or_zero()
                            .as_vec3()
                            .to_array()
                    } else {
                        [0.0, 1.0, 0.0]
                    };
                    // Both formats put V=0 at the bottom of the image.
                    let uv = if mesh.vertex_uv.exists {
                        let uv = mesh.vertex_uv[corner];
                        [uv.x as f32, 1.0 - uv.y as f32]
                    } else {
                        [0.0; 2]
                    };
                    let mut vertex_color = color;
                    if mesh.vertex_color.exists {
                        let c = mesh.vertex_color[corner];
                        let c = [c.x, c.y, c.z].map(|v| srgb_to_linear(v as f32));
                        for (out, c) in vertex_color.iter_mut().zip(c) {
                            *out *= c;
                        }
                    }
                    part.indices.push(part.vertices.len() as u32);
                    part.vertices.push(Vertex {
                        position: [position.x as f32, position.y as f32, position.z as f32],
                        normal,
                        uv,
                        color: vertex_color,
                    });
                }
            }
        }
        data.meshes.extend(parts.into_values());
    }

    Ok(data)
}

fn convert_material(path: &Path, material: &ufbx::Material) -> (MaterialData, [f32; 4]) {
    // Older materials fill `fbx.diffuse_color`, PBR ones `pbr.base_color`.
    let maps = [&material.pbr.base_color, &material.fbx.diffuse_color];
    let texture = maps.iter().find_map(|m| m.texture.as_ref());

    let mut data = MaterialData::default();
    let mut image = None;
    if let Some(texture) = texture {
        image = load_texture(path, texture);
        data.texture_failed = image.is_none();
        let wrap = |mode| match mode {
            ufbx::WrapMode::Clamp => wgpu::AddressMode::ClampToEdge,
            _ => wgpu::AddressMode::Repeat,
        };
        data.wrap = [wrap(texture.wrap_u), wrap(texture.wrap_v)];
    }

    // A texture replaces the flat colour; exporters often leave a grey value behind.
    let color = match maps.iter().find(|m| m.has_value) {
        Some(map) if texture.is_none() => {
            let c = map.value_vec4;
            let [r, g, b] = [c.x, c.y, c.z].map(|v| srgb_to_linear(v as f32));
            [r, g, b, 1.0]
        }
        _ => [1.0; 4],
    };
    data.image = image;
    (data, color)
}

fn load_texture(path: &Path, texture: &ufbx::Texture) -> Option<RgbaImage> {
    // FBX files can embed their textures.
    let content: &[u8] = &texture.content;
    if !content.is_empty() {
        let decoded = image::load_from_memory(content).or_else(|e| {
            // Some formats (TGA) can only be identified by the file name.
            let format = image::ImageFormat::from_path(&*texture.filename).map_err(|_| e)?;
            image::load_from_memory_with_format(content, format)
        });
        match decoded {
            Ok(image) => return Some(image.to_rgba8()),
            Err(e) => eprintln!("warning: embedded texture: {e}"),
        }
    }
    open_texture(
        path,
        &[
            &texture.relative_filename,
            &texture.filename,
            &texture.absolute_filename,
        ],
    )
}
