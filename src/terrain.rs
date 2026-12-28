//! Terrain on the CPU side: reading a heightmap, working out what grows where,
//! and choosing how finely to draw each part of it.

use std::path::Path;

use anyhow::{Context, ensure};
use glam::{Mat4, Vec2, Vec3, Vec4};

use crate::data::{FoliageDef, TerrainDef, limits};

/// Squares along each side of a patch. Must match `PATCH_SIDE` in terrain.wgsl.
pub const PATCH_SIDE: u32 = 32;
/// A patch is used up to this many times its own width away. Lower than 3
/// would let patches meet that differ by more than one level, leaving gaps.
const PATCH_RANGE: f32 = 3.0;

/// Heights of a square piece of land. Row 0 is the northern edge.
pub struct Heightmap {
    pub heights: Vec<f32>,
    /// Points along each side, one more than there are cells.
    pub side: u32,
    /// Distance between points.
    pub cell: f32,
    pub min: f32,
    pub max: f32,
}

/// One instance of the grid drawn by terrain.wgsl. Lengths are in cells.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Patch {
    pub origin: [f32; 2],
    /// Cells covered by one square of the patch.
    pub step: f32,
    /// Distance in metres at which the patch has taken the shape of the next
    /// coarser level.
    pub range: f32,
}

impl Heightmap {
    pub fn load(path: &Path, terrain: &TerrainDef) -> anyhow::Result<Self> {
        let context = || format!("failed to load heightmap {}", path.display());
        // Look at the size before decoding, so a huge image never gets into memory.
        let (width, height) = image::image_dimensions(path).with_context(context)?;
        ensure!(
            width == height
                && width > PATCH_SIDE
                && width <= limits::HEIGHTMAP_SIDE
                && (width - 1).is_power_of_two(),
            "{}: must be square, with a side of 65, 129, 257, ... or at most {} pixels",
            path.display(),
            limits::HEIGHTMAP_SIDE
        );
        ensure!(
            terrain.size > 0.0 && terrain.size <= limits::TERRAIN_SIZE,
            "{}: size must be at most {} m",
            terrain.name,
            limits::TERRAIN_SIZE
        );
        let (min, max) = (terrain.min_height, terrain.max_height);
        ensure!(
            min < max && min >= -limits::TERRAIN_HEIGHT && max <= limits::TERRAIN_HEIGHT,
            "{}: heights must be within {} m",
            terrain.name,
            limits::TERRAIN_HEIGHT
        );

        let image = image::open(path).with_context(context)?.into_luma16();
        let scale = (max - min) / f32::from(u16::MAX);
        Ok(Self {
            heights: image.iter().map(|&v| min + f32::from(v) * scale).collect(),
            side: width,
            cell: terrain.size / (width - 1) as f32,
            min,
            max,
        })
    }

    pub fn cells(&self) -> u32 {
        self.side - 1
    }

    /// Metres along each side.
    pub fn size(&self) -> f32 {
        self.cells() as f32 * self.cell
    }

    /// Smoothly interpolated height, at metres from the north-west corner.
    pub fn height(&self, position: Vec2) -> Option<f32> {
        let p = position / self.cell;
        let cells = self.cells() as f32;
        if p.min_element() < 0.0 || p.max_element() > cells {
            return None;
        }
        let corner = p.floor().min(Vec2::splat(cells - 1.0));
        let f = p - corner;
        let at = |x: u32, y: u32| {
            self.point(
                (corner.x as u32 + x) as usize,
                (corner.y as u32 + y) as usize,
            )
        };
        let north = at(0, 0) * (1.0 - f.x) + at(1, 0) * f.x;
        let south = at(0, 1) * (1.0 - f.x) + at(1, 1) * f.x;
        Some(north * (1.0 - f.y) + south * f.y)
    }

    fn point(&self, column: usize, row: usize) -> f32 {
        self.heights[row * self.side as usize + column]
    }

    fn normal(&self, column: usize, row: usize) -> Vec3 {
        let last = self.cells() as usize;
        let (west, east) = (column.saturating_sub(1), (column + 1).min(last));
        let (north, south) = (row.saturating_sub(1), (row + 1).min(last));
        let dx = (self.point(east, row) - self.point(west, row)) / (east - west) as f32;
        let dz = (self.point(column, south) - self.point(column, north)) / (south - north) as f32;
        Vec3::new(-dx, self.cell, -dz).normalize()
    }

    /// Pixels for the surface texture, one per point: the normal's x and z in
    /// red and green, and how densely foliage grows in blue.
    pub fn surface(&self, foliage: &FoliageDef) -> Vec<[u8; 4]> {
        let side = self.side as usize;
        let mut pixels = vec![[0u8; 4]; side * side];
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let rows = side.div_ceil(threads);
        std::thread::scope(|scope| {
            for (block, pixels) in pixels.chunks_mut(rows * side).enumerate() {
                scope.spawn(move || {
                    for (i, pixel) in pixels.iter_mut().enumerate() {
                        let (column, row) = (i % side, block * rows + i / side);
                        let normal = self.normal(column, row);
                        let position = Vec2::new(column as f32, row as f32) * self.cell;
                        let height = self.point(column, row);
                        let density = foliage_density(foliage, position, height, normal);
                        let signed = |v: f32| ((v * 0.5 + 0.5) * 255.0).round() as u8;
                        *pixel = [
                            signed(normal.x),
                            signed(normal.z),
                            (density * 255.0).round() as u8,
                            255,
                        ];
                    }
                });
            }
        });
        pixels
    }

    /// Choose patches that together cover the visible land exactly once, small
    /// ones near the camera and large ones far away.
    ///
    /// `detail` of 1 is the coarsest that works; higher keeps fine patches
    /// further away.
    pub fn patches(&self, view: &View, detail: f32) -> Vec<Patch> {
        let mut patches = Vec::new();
        let range = PATCH_RANGE * detail.max(1.0);
        self.add_patches(view, range, [0, 0], self.cells(), &mut patches);
        patches
    }

    fn add_patches(
        &self,
        view: &View,
        range: f32,
        origin: [u32; 2],
        width: u32,
        out: &mut Vec<Patch>,
    ) {
        let start = view.corner + Vec2::new(origin[0] as f32, origin[1] as f32) * self.cell;
        let end = start + Vec2::splat(width as f32 * self.cell);
        let low = Vec3::new(start.x, self.min, start.y);
        let high = Vec3::new(end.x, self.max, end.y);
        if !view.can_see(low, high) {
            return;
        }

        // Must be the same distance that terrain.wgsl uses, or gaps appear.
        let nearest = Vec2::new(view.camera.x, view.camera.z).clamp(start, end);
        let distance = view.camera.distance(Vec3::new(nearest.x, 0.0, nearest.y));
        let child = width / 2;
        if width > PATCH_SIDE && distance < child as f32 * self.cell * range {
            for (x, y) in [(0, 0), (child, 0), (0, child), (child, child)] {
                self.add_patches(view, range, [origin[0] + x, origin[1] + y], child, out);
            }
            return;
        }
        out.push(Patch {
            origin: origin.map(|v| v as f32),
            step: (width / PATCH_SIDE) as f32,
            // The coarsest level has nothing to change into.
            range: if width == self.cells() {
                f32::MAX
            } else {
                width as f32 * self.cell * range
            },
        });
    }
}

/// What the camera sees of a piece of land.
pub struct View<'a> {
    /// Where the land's north-west corner lies in the world.
    pub corner: Vec2,
    pub camera: Vec3,
    pub view_proj: &'a Mat4,
}

impl View<'_> {
    /// False only if the whole box is off one side of the screen.
    pub fn can_see(&self, low: Vec3, high: Vec3) -> bool {
        let corners: [Vec4; 8] = std::array::from_fn(|i| {
            let pick = |bit: usize, a: f32, b: f32| if i & bit == 0 { a } else { b };
            let corner = Vec3::new(
                pick(1, low.x, high.x),
                pick(2, low.y, high.y),
                pick(4, low.z, high.z),
            );
            *self.view_proj * corner.extend(1.0)
        });
        let outside = |test: fn(&Vec4) -> bool| corners.iter().all(test);
        !(outside(|c| c.x < -c.w)
            || outside(|c| c.x > c.w)
            || outside(|c| c.y < -c.w)
            || outside(|c| c.y > c.w)
            || outside(|c| c.w <= 0.0))
    }
}

/// Share of the ground covered by plants, 0 to 1.
fn foliage_density(foliage: &FoliageDef, position: Vec2, height: f32, normal: Vec3) -> f32 {
    let slope = normal.y.clamp(-1.0, 1.0).acos().to_degrees();
    let fade = |value: f32, start: f32, end: f32| {
        let t = ((value - start) / (end - start)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let suitable = fade(height, foliage.min_altitude, foliage.min_altitude + 8.0)
        * (1.0 - fade(height, foliage.max_altitude * 0.85, foliage.max_altitude))
        * (1.0 - fade(slope, foliage.max_slope * 0.8, foliage.max_slope));
    if suitable <= 0.0 {
        return 0.0;
    }
    // Woods and clearings of different sizes.
    let noise = value_noise(position / 900.0) * 0.5
        + value_noise(position / 310.0 + 40.0) * 0.3
        + value_noise(position / 95.0 + 80.0) * 0.2;
    // The sum rarely leaves this range, so spread it over 0 to 1.
    let noise = ((noise - 0.2) / 0.6).clamp(0.0, 1.0);
    let edge = 1.0 - foliage.coverage.clamp(0.0, 1.0);
    suitable * fade(noise, edge - 0.08, edge + 0.08)
}

/// Smooth random values from 0 to 1, about one unit in size.
fn value_noise(p: Vec2) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let blend = f * f * (3.0 - 2.0 * f);
    let hash = |x: i32, y: i32| {
        let mut h = (x as u32).wrapping_mul(0x85eb_ca6b) ^ (y as u32).wrapping_mul(0xc2b2_ae35);
        h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
        (h ^ (h >> 15)) as f32 / u32::MAX as f32
    };
    let (x, y) = (cell.x as i32, cell.y as i32);
    let top = hash(x, y) * (1.0 - blend.x) + hash(x + 1, y) * blend.x;
    let bottom = hash(x, y + 1) * (1.0 - blend.x) + hash(x + 1, y + 1) * blend.x;
    top * (1.0 - blend.y) + bottom * blend.y
}

/// The distance from each cell of a grid to the nearest one that isn't `open`.
/// In cells, to within a few percent: sweep once in each direction.
pub fn distance_field(open: &[bool], columns: usize) -> Vec<f32> {
    const DIAGONAL: f32 = std::f32::consts::SQRT_2;
    let count = open.len();
    let far = (columns + count / columns) as f32;
    let mut distance: Vec<f32> = open.iter().map(|&o| if o { far } else { 0.0 }).collect();
    let mut relax = |i: usize, back: bool| {
        let step = |by: usize| if back { i + by } else { i - by };
        let (west, east) = (i % columns == 0, (i + 1) % columns == 0);
        // The edges in the direction the sweep came from and is going to.
        let (first, last) = if back { (east, west) } else { (west, east) };
        let has_row = if back {
            i + columns < count
        } else {
            i >= columns
        };
        let mut best = distance[i];
        if !first {
            best = best.min(distance[step(1)] + 1.0);
        }
        if has_row {
            best = best.min(distance[step(columns)] + 1.0);
            if !first {
                best = best.min(distance[step(columns + 1)] + DIAGONAL);
            }
            if !last {
                best = best.min(distance[step(columns - 1)] + DIAGONAL);
            }
        }
        distance[i] = best;
    };
    (0..count).for_each(|i| relax(i, false));
    (0..count).rev().for_each(|i| relax(i, true));
    distance
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(side: u32) -> Heightmap {
        Heightmap {
            heights: (0..side * side).map(|i| (i % side) as f32).collect(),
            side,
            cell: 10.0,
            min: 0.0,
            max: side as f32,
        }
    }

    #[test]
    fn heights_are_interpolated() {
        let map = ramp(65);
        assert_eq!(map.height(Vec2::new(25.0, 300.0)), Some(2.5));
        assert_eq!(map.height(Vec2::new(640.0, 640.0)), Some(64.0));
        assert_eq!(map.height(Vec2::new(-1.0, 0.0)), None);
        assert_eq!(map.height(Vec2::new(0.0, 641.0)), None);
    }

    /// Maps everything to the middle of the screen, so that nothing is hidden.
    const SEE_ALL: Mat4 = Mat4::from_cols(Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, Vec4::W);

    #[test]
    fn patches_cover_everything_once_and_fit_together() {
        let map = ramp(1025);
        for (camera, detail) in [
            (Vec3::new(5120.0, 50.0, 5120.0), 1.0),
            (Vec3::new(1234.0, 700.0, 9000.0), 1.7),
            (Vec3::new(-4000.0, 10.0, 2000.0), 3.0),
        ] {
            let view = View {
                corner: Vec2::ZERO,
                camera,
                view_proj: &SEE_ALL,
            };
            let patches = map.patches(&view, detail);
            // The step of the patch covering each smallest block.
            let blocks = (1024 / PATCH_SIDE) as usize;
            let mut covered = vec![0u32; blocks * blocks];
            for patch in &patches {
                let step = patch.step as usize;
                let [x, y] = patch.origin.map(|v| v as usize / PATCH_SIDE as usize);
                for row in y..y + step {
                    for column in x..x + step {
                        assert_eq!(covered[row * blocks + column], 0, "drawn twice");
                        covered[row * blocks + column] = step as u32;
                    }
                }
            }
            assert!(covered.iter().all(|&step| step > 0), "hole in the land");
            for row in 0..blocks {
                for column in 0..blocks - 1 {
                    let a = covered[row * blocks + column];
                    let b = covered[row * blocks + column + 1];
                    assert!(a.max(b) <= a.min(b) * 2, "levels differ too much");
                }
            }
        }
    }
}
