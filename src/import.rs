//! Makes terrain from real places: `import-terrain <id> <latitude> <longitude> <km>`.
//! Downloads once and saves a heightmap, so the game itself never needs a
//! connection.
//!
//! Heights come from the free Terrain Tiles on AWS. They have no usable depths,
//! so the sea floor is made up: it slopes down from the coast.

use std::{fs, io::Read, path::Path, sync::Mutex, time::Duration};

use anyhow::{Context, ensure};
use image::{ImageBuffer, Luma};

use crate::data::{TERRAIN_DIR, TerrainDef, limits, slug};

const TILE_URL: &str = "https://s3.amazonaws.com/elevation-tiles-prod/terrarium";
const TILE_SIDE: usize = 256;
const MAX_ZOOM: u32 = 14;
const MAX_TILES: usize = 400;
const MAX_TILE_BYTES: u64 = 1024 * 1024;
const DOWNLOADS_AT_ONCE: usize = 8;

/// Finer than this adds file size, but the data has no more detail.
const MIN_CELL: f64 = 10.0;
/// Anything lower counts as water.
const SEA_THRESHOLD: f32 = 1.0;
/// Smaller patches of water are errors in the data, such as low-lying fields.
const MIN_WATER_AREA: f32 = 60_000.0;
/// Small patches of land that stay below this height are errors too: they show
/// up as sandbanks along the coast.
const MIN_ISLAND_HEIGHT: f32 = 4.0;
const MAX_FALSE_ISLAND_AREA: f32 = 500_000.0;
const SEA_FLOOR: f32 = -40.0;
const SEA_SLOPE: f32 = 0.035;
/// The outer part of the terrain sinks into the sea, so it doesn't end in a cliff.
const BORDER: f32 = 0.04;

const ATTRIBUTION: &str =
    "Terrain Tiles on AWS (Mapzen, Tilezen). See assets/terrain/ATTRIBUTION.md";

pub fn run(arguments: &[String]) -> anyhow::Result<()> {
    let usage = "usage: import-terrain <id> <latitude> <longitude> <size in km>";
    let [name, latitude, longitude, size_km] = arguments else {
        anyhow::bail!(usage);
    };
    let latitude: f64 = latitude.parse().context(usage)?;
    let longitude: f64 = longitude.parse().context(usage)?;
    let size = size_km.parse::<f64>().context(usage)? * 1000.0;
    ensure!(latitude.abs() <= 80.0, "latitude must be within 80 degrees");
    ensure!(
        longitude.abs() <= 180.0,
        "longitude must be within 180 degrees"
    );
    ensure!(
        (1000.0..=f64::from(limits::TERRAIN_SIZE)).contains(&size),
        "size must be from 1 to {} km",
        limits::TERRAIN_SIZE / 1000.0
    );

    let id = slug(name);
    let folder = Path::new(TERRAIN_DIR).join(&id);
    ensure!(!folder.exists(), "{} already exists", folder.display());

    let mut cells = limits::HEIGHTMAP_SIDE as usize - 1;
    while size / (cells as f64) < MIN_CELL {
        cells /= 2;
    }
    let cell = size / cells as f64;
    let tiles = Tiles::download(latitude, longitude, size, cell)?;

    let side = cells + 1;
    let mut heights = Vec::with_capacity(side * side);
    for row in 0..side {
        for column in 0..side {
            let east = column as f64 * cell - size * 0.5;
            let north = size * 0.5 - row as f64 * cell;
            let (lat, lon) = offset(latitude, longitude, east, north);
            heights.push(tiles.height(lat, lon));
        }
    }
    shape_sea(&mut heights, side, cell as f32);

    let min = heights.iter().copied().fold(f32::MAX, f32::min);
    let max = heights
        .iter()
        .copied()
        .fold(f32::MIN, f32::max)
        .max(min + 1.0);
    let pixels: Vec<u16> = heights
        .iter()
        .map(|h| ((h - min) / (max - min) * 65535.0).round() as u16)
        .collect();
    let image: ImageBuffer<Luma<u16>, _> =
        ImageBuffer::from_raw(side as u32, side as u32, pixels).context("wrong pixel count")?;
    let definition = TerrainDef {
        name: name.clone(),
        heightmap: "heightmap.png".into(),
        size: size as f32,
        min_height: min,
        max_height: max,
        latitude,
        longitude,
        attribution: ATTRIBUTION.into(),
    };

    fs::create_dir_all(&folder)?;
    image.save(folder.join("heightmap.png"))?;
    let json = serde_json::to_string_pretty(&definition)? + "\n";
    fs::write(folder.join("terrain.json"), json)?;
    println!(
        "saved {}: {side} x {side} points, {cell:.1} m apart, {min:.0} to {max:.0} m",
        folder.display()
    );
    Ok(())
}

/// Accurate to a fraction of a percent at the sizes allowed here.
fn offset(latitude: f64, longitude: f64, east: f64, north: f64) -> (f64, f64) {
    const METRES_PER_DEGREE: f64 = 111_320.0;
    let lat = latitude + north / METRES_PER_DEGREE;
    let lon = longitude + east / (METRES_PER_DEGREE * latitude.to_radians().cos());
    (lat, lon)
}

/// A block of downloaded map tiles joined into one image.
struct Tiles {
    zoom: u32,
    /// The top-left tile.
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    pixels: Vec<f32>,
}

impl Tiles {
    fn download(latitude: f64, longitude: f64, size: f64, cell: f64) -> anyhow::Result<Self> {
        let half = size * 0.5;
        let (north, west) = offset(latitude, longitude, -half, half);
        let (south, east) = offset(latitude, longitude, half, -half);
        ensure!(
            west > -180.0 && east < 180.0,
            "areas across the 180 degree line are not supported"
        );

        // The coarsest zoom that still has a pixel for every point.
        let metres_per_pixel = 156_543.0 * latitude.to_radians().cos();
        let mut zoom = ((metres_per_pixel / cell).log2().ceil().max(0.0) as u32).min(MAX_ZOOM);
        let (x, y, columns, rows) = loop {
            let (left, top) = mercator(north, west, zoom);
            let (right, bottom) = mercator(south, east, zoom);
            let tile = |pixel: f64| pixel as usize / TILE_SIDE;
            let (x, y) = (tile(left - 1.0), tile(top - 1.0));
            let columns = tile(right + 1.0) - x + 1;
            let rows = tile(bottom + 1.0) - y + 1;
            if columns * rows <= MAX_TILES {
                break (x, y, columns, rows);
            }
            zoom -= 1;
        };
        println!("downloading {} tiles at zoom {zoom}", columns * rows);

        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent("terrain-import")
            .build()
            .into();
        let tiles = 1usize << zoom;
        let queue: Mutex<Vec<(usize, usize)>> = Mutex::new(
            (0..rows)
                .flat_map(|row| (0..columns).map(move |column| (column, row)))
                .filter(|(column, row)| x + column < tiles && y + row < tiles)
                .collect(),
        );
        let (width, height) = (columns * TILE_SIDE, rows * TILE_SIDE);
        let pixels = Mutex::new(vec![0.0f32; width * height]);
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..DOWNLOADS_AT_ONCE)
                .map(|_| {
                    scope.spawn(|| -> anyhow::Result<()> {
                        loop {
                            let next = queue.lock().unwrap().pop();
                            let Some((column, row)) = next else {
                                return Ok(());
                            };
                            let url = format!("{TILE_URL}/{zoom}/{}/{}.png", x + column, y + row);
                            let tile = download_tile(&agent, &url)
                                .with_context(|| format!("failed to download {url}"))?;
                            let mut pixels = pixels.lock().unwrap();
                            for (i, line) in tile.chunks_exact(TILE_SIDE).enumerate() {
                                let start = (row * TILE_SIDE + i) * width + column * TILE_SIDE;
                                pixels[start..start + TILE_SIDE].copy_from_slice(line);
                            }
                        }
                    })
                })
                .collect();
            workers
                .into_iter()
                .try_for_each(|worker| worker.join().expect("download thread panicked"))
        })?;

        Ok(Self {
            zoom,
            x,
            y,
            width,
            height,
            pixels: pixels.into_inner().unwrap(),
        })
    }

    /// Smoothly interpolated between the four nearest pixels.
    fn height(&self, latitude: f64, longitude: f64) -> f32 {
        let (x, y) = mercator(latitude, longitude, self.zoom);
        let x = (x - (self.x * TILE_SIDE) as f64 - 0.5).max(0.0);
        let y = (y - (self.y * TILE_SIDE) as f64 - 0.5).max(0.0);
        let (column, row) = (x as usize, y as usize);
        let (fx, fy) = (x.fract() as f32, y.fract() as f32);
        let pixel = |c: usize, r: usize| {
            self.pixels[r.min(self.height - 1) * self.width + c.min(self.width - 1)]
        };
        let top = pixel(column, row) * (1.0 - fx) + pixel(column + 1, row) * fx;
        let bottom = pixel(column, row + 1) * (1.0 - fx) + pixel(column + 1, row + 1) * fx;
        top * (1.0 - fy) + bottom * fy
    }
}

/// Web Mercator: the pixel of a place in the map of the whole world.
fn mercator(latitude: f64, longitude: f64, zoom: u32) -> (f64, f64) {
    let world = (TILE_SIDE << zoom) as f64;
    let x = (longitude + 180.0) / 360.0;
    let y = (1.0 - latitude.to_radians().tan().asinh() / std::f64::consts::PI) * 0.5;
    (x * world, y * world)
}

fn download_tile(agent: &ureq::Agent, url: &str) -> anyhow::Result<Vec<f32>> {
    let mut bytes = Vec::new();
    agent
        .get(url)
        .call()?
        .into_body()
        .into_reader()
        .take(MAX_TILE_BYTES)
        .read_to_end(&mut bytes)?;
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)?.to_rgb8();
    ensure!(
        image.dimensions() == (TILE_SIDE as u32, TILE_SIDE as u32),
        "unexpected tile size"
    );
    // The "terrarium" encoding of heights as colours.
    Ok(image
        .pixels()
        .map(|p| f32::from(p[0]) * 256.0 + f32::from(p[1]) + f32::from(p[2]) / 256.0 - 32768.0)
        .collect())
}

/// Give the sea a floor and make the edges of the map sink into it.
fn shape_sea(heights: &mut [f32], side: usize, cell: f32) {
    let mut water: Vec<bool> = heights.iter().map(|&h| h <= SEA_THRESHOLD).collect();
    let cells = |area: f32| (area / (cell * cell)) as usize;
    for patch in patches(&water, side) {
        let is_error = if water[patch[0]] {
            patch.len() < cells(MIN_WATER_AREA)
        } else {
            patch.len() < cells(MAX_FALSE_ISLAND_AREA)
                && patch.iter().all(|&i| heights[i] < MIN_ISLAND_HEIGHT)
        };
        if is_error {
            for i in patch {
                water[i] = !water[i];
            }
        }
    }

    let distance = distance_to_land(&water, side);
    for (i, height) in heights.iter_mut().enumerate() {
        *height = if water[i] {
            (-1.0 - distance[i] * cell * SEA_SLOPE).max(SEA_FLOOR)
        } else {
            height.max(SEA_THRESHOLD)
        };
        let (column, row) = (i % side, i / side);
        let edge = column.min(row).min(side - 1 - column).min(side - 1 - row);
        let t = (edge as f32 / (side as f32 * BORDER)).min(1.0);
        let inland = t * t * (3.0 - 2.0 * t);
        *height = SEA_FLOOR + (*height - SEA_FLOOR) * inland;
    }
}

/// Groups of connected points that are all water or all land.
fn patches(water: &[bool], side: usize) -> Vec<Vec<usize>> {
    let mut seen = vec![false; water.len()];
    let mut patches = Vec::new();
    for start in 0..water.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        // Doubles as the queue: points after `next` still need a look around.
        let mut patch = vec![start];
        let mut next = 0;
        while let Some(&i) = patch.get(next) {
            next += 1;
            let (column, row) = (i % side, i / side);
            let neighbours = [
                (column > 0).then(|| i - 1),
                (column + 1 < side).then(|| i + 1),
                (row > 0).then(|| i - side),
                (row + 1 < side).then(|| i + side),
            ];
            for n in neighbours.into_iter().flatten() {
                if water[n] == water[start] && !seen[n] {
                    seen[n] = true;
                    patch.push(n);
                }
            }
        }
        patches.push(patch);
    }
    patches
}

/// In cells, to within a few percent: sweep once in each direction.
fn distance_to_land(water: &[bool], side: usize) -> Vec<f32> {
    const DIAGONAL: f32 = std::f32::consts::SQRT_2;
    let far = side as f32 * 2.0;
    let mut distance: Vec<f32> = water.iter().map(|&w| if w { far } else { 0.0 }).collect();
    let mut relax = |i: usize, column: usize, back: bool, has_row: bool| {
        let step = |i: usize, by: usize| if back { i + by } else { i - by };
        let first = if back {
            column + 1 == side
        } else {
            column == 0
        };
        let last = if back {
            column == 0
        } else {
            column + 1 == side
        };
        let mut best = distance[i];
        if !first {
            best = best.min(distance[step(i, 1)] + 1.0);
        }
        if has_row {
            best = best.min(distance[step(i, side)] + 1.0);
            if !first {
                best = best.min(distance[step(i, side + 1)] + DIAGONAL);
            }
            if !last {
                best = best.min(distance[step(i, side - 1)] + DIAGONAL);
            }
        }
        distance[i] = best;
    };
    for i in 0..side * side {
        relax(i, i % side, false, i >= side);
    }
    for i in (0..side * side).rev() {
        relax(i, i % side, true, i + side < side * side);
    }
    distance
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sea_slopes_away_from_the_coast() {
        // A 65 x 65 map: land in the middle, with one low spot inside.
        let side = 65;
        let mut heights = vec![0.0; side * side];
        for row in 28..37 {
            for column in 28..37 {
                heights[row * side + column] = 50.0;
            }
        }
        heights[32 * side + 32] = 0.0;
        heights[50 * side + 50] = 2.0;
        shape_sea(&mut heights, side, 100.0);
        let at = |column: usize, row: usize| heights[row * side + column];
        assert_eq!(at(30, 30), 50.0);
        assert!(at(32, 32) > 0.0, "a puddle must not become sea");
        assert!(at(50, 50) < 0.0, "a low speck must not become an island");
        assert!(at(38, 32) < 0.0 && at(41, 32) < at(38, 32));
        assert_eq!(at(26, 32), at(38, 32), "both sides must match");
        assert_eq!(at(0, 0), SEA_FLOOR);
    }

    #[test]
    fn places_land_on_the_right_pixel() {
        let (x, y) = mercator(0.0, 0.0, 0);
        assert!((x - 128.0).abs() < 1e-9 && (y - 128.0).abs() < 1e-9);
        // Wellington is south and east of the centre.
        let (x, y) = mercator(-41.29, 174.78, 1);
        assert!(x > 500.0 && y > 256.0);
    }
}
