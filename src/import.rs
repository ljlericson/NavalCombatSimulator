//! Makes terrain, either from a picture or from a real place.
//!
//! The level editor imports pictures: see `ImageImport`. Real places are for the
//! command line: `import-terrain <id> <latitude> <longitude> <km>`. That
//! downloads once and saves a heightmap, so the game itself never needs a
//! connection.
//!
//! Heights of real places come from the free Terrain Tiles on AWS. They have no
//! usable depths, so the sea floor is made up: it slopes down from the coast.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use anyhow::{Context, ensure};
use image::{ImageBuffer, Luma, imageops};

use crate::data::{TERRAIN_DIR, TerrainDef, limits, slug};
use crate::terrain::{PATCH_SIDE, distance_field};

const TILE_URL: &str = "https://s3.amazonaws.com/elevation-tiles-prod/terrarium";
const TILE_SIDE: usize = 256;
const MAX_ZOOM: u32 = 14;
const MAX_TILES: usize = 400;
const MAX_TILE_BYTES: u64 = 1024 * 1024;
const DOWNLOADS_AT_ONCE: usize = 8;

/// Pixels along the longer side of a picture that is imported.
const MOST_PIXELS: u32 = 8193;
/// A picture with 256 shades makes steps, which are smoothed over this many pixels.
const SMOOTHING: f32 = 1.5;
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

const HEIGHTMAP: &str = "heightmap.png";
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

    let folder = new_folder(name)?;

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

    let definition = TerrainDef {
        name: name.clone(),
        heightmap: HEIGHTMAP.into(),
        size: size as f32,
        min_height: 0.0,
        max_height: 0.0,
        latitude: Some(latitude),
        longitude: Some(longitude),
        attribution: ATTRIBUTION.into(),
    };
    save(&folder, definition, &heights, side)?;
    println!(
        "saved {}: {side} x {side} points, {cell:.1} m apart",
        folder.display()
    );
    Ok(())
}

/// A picture that should become terrain: the brighter, the higher.
#[derive(Clone, Debug)]
pub struct ImageImport {
    pub name: String,
    pub file: PathBuf,
    /// Metres along each side.
    pub size: f32,
    /// Metres above the sea of black and of white.
    pub lowest: f32,
    pub highest: f32,
    /// Give the sea a floor, and let the edges sink into it.
    pub shape_sea: bool,
    /// Who made it, and what they allow.
    pub attribution: String,
}

impl ImageImport {
    /// Takes a moment. Returns the id of the new terrain.
    pub fn run(&self) -> anyhow::Result<String> {
        self.save_to(&new_folder(&self.name)?)?;
        Ok(slug(&self.name))
    }

    fn save_to(&self, folder: &Path) -> anyhow::Result<()> {
        let limit = limits::TERRAIN_HEIGHT;
        ensure!(self.lowest < self.highest, "white has to be above black");
        ensure!(
            self.lowest >= -limit && self.highest <= limit,
            "heights must be within {limit} m"
        );
        ensure!(
            (1000.0..=limits::TERRAIN_SIZE).contains(&self.size),
            "the size must be from 1 to {} km",
            limits::TERRAIN_SIZE / 1000.0
        );
        let (mut heights, side) = self.read()?;
        if self.shape_sea {
            shape_sea(&mut heights, side, self.size / (side - 1) as f32);
        }
        ensure!(
            heights.iter().any(|height| *height > 0.0),
            "all of it would be below the sea"
        );
        let definition = TerrainDef {
            name: self.name.trim().into(),
            heightmap: HEIGHTMAP.into(),
            size: self.size,
            min_height: 0.0,
            max_height: 0.0,
            latitude: None,
            longitude: None,
            attribution: self.attribution.trim().into(),
        };
        save(folder, definition, &heights, side)
    }

    /// The square in the middle of the picture, with as many points as terrain
    /// can have. Returns the heights and the number of points along a side.
    fn read(&self) -> anyhow::Result<(Vec<f32>, usize)> {
        let context = || format!("failed to read {}", self.file.display());
        // Look at the size first, so a huge picture never gets into memory.
        let (width, height) = image::image_dimensions(&self.file).with_context(context)?;
        ensure!(
            width.max(height) <= MOST_PIXELS,
            "the picture may have at most {MOST_PIXELS} pixels along a side"
        );
        let square = width.min(height);
        ensure!(
            square >= PATCH_SIDE,
            "the picture needs at least {PATCH_SIDE} pixels along each side"
        );
        let picture = image::open(&self.file).with_context(context)?;
        let has_few_shades = picture.color().bytes_per_pixel() == picture.color().channel_count();
        let mut picture = picture.into_luma16();
        let (left, top) = ((width - square) / 2, (height - square) / 2);
        if width != height {
            picture = imageops::crop_imm(&picture, left, top, square, square).to_image();
        }
        if has_few_shades {
            picture = imageops::blur(&picture, SMOOTHING);
        }
        let cells = (square - 1).next_power_of_two();
        let side = cells.clamp(PATCH_SIDE * 2, limits::HEIGHTMAP_SIDE - 1) + 1;
        if side != square {
            let filter = imageops::FilterType::Triangle;
            picture = imageops::resize(&picture, side, side, filter);
        }
        let scale = (self.highest - self.lowest) / f32::from(u16::MAX);
        let heights = picture.iter().map(|&v| self.lowest + f32::from(v) * scale);
        Ok((heights.collect(), side as usize))
    }
}

/// Where terrain with this name goes.
fn new_folder(name: &str) -> anyhow::Result<PathBuf> {
    ensure!(!name.trim().is_empty(), "it needs a name");
    let folder = Path::new(TERRAIN_DIR).join(slug(name));
    ensure!(
        !folder.exists(),
        "there already is terrain in {}",
        folder.display()
    );
    Ok(folder)
}

/// Write the files. Works out the lowest and highest point.
fn save(
    folder: &Path,
    mut definition: TerrainDef,
    heights: &[f32],
    side: usize,
) -> anyhow::Result<()> {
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
    definition.min_height = min;
    definition.max_height = max;

    fs::create_dir_all(folder)?;
    image.save(folder.join(HEIGHTMAP))?;
    let json = serde_json::to_string_pretty(&definition)? + "\n";
    fs::write(folder.join("terrain.json"), json)?;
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

    let distance = distance_field(&water, side);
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
    fn pictures_become_terrain() {
        let folder = std::env::temp_dir().join(format!("terrain-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        // Wider than high, with an island in the middle.
        let picture = image::GrayImage::from_fn(300, 200, |x, y| {
            let from_middle = (x as f32 - 150.0).hypot(y as f32 - 100.0);
            Luma([(255.0 - from_middle * 5.0).max(0.0) as u8])
        });
        let import = ImageImport {
            name: "Test island".into(),
            file: folder.join("picture.png"),
            size: 10_000.0,
            lowest: 0.0,
            highest: 510.0,
            shape_sea: true,
            attribution: String::new(),
        };
        picture.save(&import.file).unwrap();
        import.save_to(&folder).unwrap();
        let definition: TerrainDef = crate::data::read_json(&folder.join("terrain.json")).unwrap();
        let map = crate::terrain::Heightmap::load(&folder.join(HEIGHTMAP), &definition).unwrap();
        assert_eq!(map.side, 257);
        let height = |x, y| map.height(glam::Vec2::new(x, y)).unwrap();
        let peak = height(5000.0, 5000.0);
        assert!((470.0..=512.0).contains(&peak), "{peak}");
        assert!(height(500.0, 5000.0) < -10.0, "the sea has a floor");
        // 255 shades over 2.5 km, so there must be no steps of a whole shade.
        assert!((height(4000.0, 5000.0) - height(4020.0, 5000.0)).abs() < 8.0);

        let flooded = ImageImport {
            lowest: -600.0,
            highest: -10.0,
            ..import.clone()
        };
        assert!(flooded.save_to(&folder).is_err());
        let upside_down = ImageImport {
            highest: -1.0,
            ..import
        };
        assert!(upside_down.save_to(&folder).is_err());
        fs::remove_dir_all(folder).unwrap();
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
