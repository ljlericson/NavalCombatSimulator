//! The foam that ships leave behind: where it is, and drawing it.

use std::collections::VecDeque;

use glam::Vec2;

use crate::fleet::Fleet;
use crate::shader::{self, Layouts, shader_source};

/// Seconds until the foam is gone. Must match `LIFE` in wake.wgsl.
const LIFE: f32 = 110.0;
/// Metres between the points that are remembered.
const SPACING: f32 = 14.0;
/// Metres per second at which a wake is as strong as it gets.
const FULL_SPEED: f32 = 15.0;
/// Vertices per segment. Must match `COLUMNS` in wake.wgsl.
const VERTICES: u32 = 12 * 6;

/// A place that the ship passed. Must match `Segment` in wake.wgsl, which has
/// two of these.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Point {
    position: [f32; 2],
    /// Length 1, to starboard.
    side: [f32; 2],
    /// Metres behind the bow, along the way the ship went.
    behind: f32,
    /// Seconds.
    age: f32,
    /// 0 to 1.
    strength: f32,
    half_beam: f32,
}

/// The trail of one ship.
#[derive(Default)]
pub struct Wake {
    /// Places where the stern was, oldest first. `behind` is not filled in.
    points: VecDeque<Point>,
}

/// Where a ship is now.
#[derive(Clone, Copy)]
pub struct Pose {
    pub position: Vec2,
    pub forward: Vec2,
    pub speed: f32,
    pub length: f32,
    pub beam: f32,
}

impl Pose {
    /// `along` is 1 at the bow and -1 at the stern.
    fn point(&self, along: f32) -> Point {
        let half = self.length * 0.47;
        Point {
            position: (self.position + self.forward * half * along).to_array(),
            side: [-self.forward.y, self.forward.x],
            behind: half * (1.0 - along),
            age: 0.0,
            strength: (self.speed / FULL_SPEED).clamp(0.0, 1.0),
            half_beam: self.beam * 0.5,
        }
    }
}

impl Wake {
    pub fn update(&mut self, dt: f32, ship: &Pose) {
        for point in &mut self.points {
            point.age += dt;
        }
        while self.points.front().is_some_and(|p| p.age > LIFE) {
            self.points.pop_front();
        }
        let stern = ship.point(-1.0);
        let moved = self
            .points
            .back()
            .is_none_or(|last| Vec2::from(last.position).distance(stern.position.into()) > SPACING);
        if moved && ship.speed > 0.3 {
            self.points.push_back(stern);
        }
    }

    /// Pairs of neighbouring points, from the bow to the end of the trail.
    fn segments(&self, ship: Pose) -> impl Iterator<Item = [Point; 2]> {
        // Along the hull, foam sticks to the ship instead of to its path.
        let hull = [1.0, 0.5, 0.0, -0.5, -1.0].map(|along| ship.point(along));
        let mut last: Option<Point> = None;
        hull.into_iter()
            .chain(self.points.iter().rev().copied())
            .enumerate()
            .filter_map(move |(i, mut point)| {
                if let Some(last) = last.filter(|_| i >= hull.len()) {
                    let step = Vec2::from(last.position).distance(point.position.into());
                    point.behind = last.behind + step;
                }
                last.replace(point).map(|last| [last, point])
            })
    }
}

pub struct WakeRenderer {
    pipeline: wgpu::RenderPipeline,
    segments: wgpu::Buffer,
    count: u32,
}

impl WakeRenderer {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        layouts: &Layouts,
    ) -> Self {
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4
        ];
        let pipeline = shader::overlay_pipeline(
            device,
            "wake",
            shader_source!(
                "lighting.wgsl",
                "scene_depth.wgsl",
                "waves.wgsl",
                "wake.wgsl"
            ),
            &[
                Some(&layouts.frame),
                Some(&layouts.lighting),
                Some(&layouts.scene_depth),
            ],
            &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<[Point; 2]>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attributes,
            })],
            shader::blended(target_format),
        );
        Self {
            pipeline,
            segments: segment_buffer(device, 1024),
            count: 0,
        }
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, fleet: &Fleet) {
        let segments: Vec<[Point; 2]> = fleet
            .ships
            .iter()
            .flat_map(|ship| ship.wake.segments(ship.pose()))
            .filter(|pair| pair.iter().any(|point| point.strength > 0.01))
            .collect();
        self.count = segments.len() as u32;
        let bytes: &[u8] = bytemuck::cast_slice(&segments);
        if bytes.len() as wgpu::BufferAddress > self.segments.size() {
            self.segments = segment_buffer(device, segments.len().next_power_of_two());
        }
        queue.write_buffer(&self.segments, 0, bytes);
    }

    /// Draw right after the water, with the same bind groups.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, self.segments.slice(..));
            pass.draw(0..VERTICES, 0..self.count);
        }
    }
}

fn segment_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("wake segments"),
        size: (count * size_of::<[Point; 2]>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wake_follows_the_ship_and_fades() {
        let mut wake = Wake::default();
        let mut pose = Pose {
            position: Vec2::ZERO,
            forward: Vec2::X,
            speed: 10.0,
            length: 100.0,
            beam: 15.0,
        };
        for _ in 0..3000 {
            pose.position += pose.forward * pose.speed * 0.1;
            wake.update(0.1, &pose);
        }
        let segments: Vec<_> = wake.segments(pose).collect();
        let last = segments.last().unwrap()[1];
        // Connected, and as long as the ship sails before the foam is gone.
        assert!(segments.windows(2).all(|pair| pair[0][1] == pair[1][0]));
        assert!((last.behind - 1200.0).abs() < 40.0, "{last:?}");
        assert!(segments.len() < 100);

        pose.speed = 0.0;
        (0..1200).for_each(|_| wake.update(0.1, &pose));
        assert!(wake.points.is_empty());
    }
}
