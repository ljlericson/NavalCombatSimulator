//! Lines that lie on the sea, such as the routes of the ships. They are part of
//! the world instead of the user interface, so ships and land hide them.

use glam::{Vec2, Vec3, Vec4};

use crate::shader::{self, Layouts, shader_source};

/// Pieces of a line that passes the camera get longer by this much each time.
const GROWTH: f32 = 1.7;
const SHORTEST: f32 = 40.0;
/// Corners of a circle.
const CORNERS: usize = 72;

/// A line through these places.
pub struct SeaLine {
    pub points: Vec<Vec2>,
    /// Linear RGB and opacity.
    pub color: Vec4,
    pub dashed: bool,
}

impl SeaLine {
    pub fn circle(center: Vec2, radius: f32, color: Vec4, dashed: bool) -> Self {
        let corner = |i: usize| {
            let angle = std::f32::consts::TAU * i as f32 / CORNERS as f32;
            center + Vec2::from_angle(angle) * radius
        };
        Self {
            points: (0..=CORNERS).map(corner).collect(),
            color,
            dashed,
        }
    }
}

/// Must match `Piece` in sea_lines.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Piece {
    from: [f32; 2],
    to: [f32; 2],
    color: [f32; 4],
    left: [f32; 2],
    dashed: f32,
}

pub struct SeaLineRenderer {
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    /// How many pieces fit in the buffer.
    capacity: usize,
    count: u32,
}

impl SeaLineRenderer {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        layouts: &Layouts,
    ) -> Self {
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x2, 3 => Float32
        ];
        let pipeline = shader::overlay_pipeline(
            device,
            "sea lines",
            shader_source!("scene_depth.wgsl", "sea_lines.wgsl"),
            &[
                Some(&layouts.frame),
                Some(&layouts.lighting),
                Some(&layouts.scene_depth),
            ],
            &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Piece>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attributes,
            })],
            shader::blended(target_format),
        );
        let capacity = 1024;
        Self {
            pipeline,
            buffer: create_buffer(device, capacity),
            capacity,
            count: 0,
        }
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lines: &[SeaLine],
        camera: Vec3,
    ) {
        let camera = Vec2::new(camera.x, camera.z);
        let pieces: Vec<Piece> = lines.iter().flat_map(|line| cut(line, camera)).collect();
        if pieces.len() > self.capacity {
            self.capacity = pieces.len().next_power_of_two();
            self.buffer = create_buffer(device, self.capacity);
        }
        self.count = pieces.len() as u32;
        queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&pieces));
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

fn create_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("sea lines"),
        size: (capacity * size_of::<Piece>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Each piece has one width at both ends, so none may be long compared to how
/// far away it is.
fn cut(line: &SeaLine, camera: Vec2) -> Vec<Piece> {
    let mut left: f32 = line.points.windows(2).map(|p| p[0].distance(p[1])).sum();
    let mut pieces = Vec::new();
    for ends in line.points.windows(2) {
        let (from, to) = (ends[0], ends[1]);
        let length = from.distance(to);
        if length < 0.01 {
            continue;
        }
        for share in shares(from, to, camera).windows(2) {
            pieces.push(Piece {
                from: from.lerp(to, share[0]).to_array(),
                to: from.lerp(to, share[1]).to_array(),
                color: line.color.to_array(),
                left: [left - length * share[0], left - length * share[1]],
                dashed: f32::from(line.dashed),
            });
        }
        left -= length;
    }
    pieces
}

/// Where to cut between two places, from 0 to 1. Short pieces close to the
/// camera, and longer ones further away.
fn shares(from: Vec2, to: Vec2, camera: Vec2) -> Vec<f32> {
    let length = from.distance(to);
    let along = (to - from) / length;
    let nearest = (camera - from).dot(along).clamp(0.0, length);
    let first = ((from + along * nearest).distance(camera) * 0.7).max(SHORTEST);
    let mut cuts = vec![0.0, 1.0];
    let (mut step, mut way) = (first, 0.0);
    while way < length {
        for place in [nearest - way, nearest + way] {
            if place > 0.0 && place < length {
                cuts.push(place / length);
            }
        }
        way += step;
        step *= GROWTH;
    }
    cuts.sort_by(f32::total_cmp);
    cuts.dedup();
    cuts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_cut_without_gaps() {
        let line = SeaLine {
            points: vec![Vec2::ZERO, Vec2::new(40_000.0, 0.0), Vec2::new(4e4, 3e3)],
            color: Vec4::ONE,
            dashed: true,
        };
        let pieces = cut(&line, Vec2::new(9000.0, 120.0));
        assert!((8..60).contains(&pieces.len()), "{}", pieces.len());
        assert_eq!(pieces[0].left[0], 43_000.0);
        assert!(pieces.last().unwrap().left[1].abs() < 0.1);
        for pair in pieces.windows(2) {
            assert!((pair[0].left[1] - pair[1].left[0]).abs() < 0.1);
            assert!(Vec2::from(pair[0].to).distance(pair[1].from.into()) < 0.1);
        }
        // Next to the camera they are short.
        let length = |piece: &Piece| piece.left[0] - piece.left[1];
        let shortest = pieces.iter().map(length).fold(f32::MAX, f32::min);
        assert!(shortest < 100.0);
    }
}
