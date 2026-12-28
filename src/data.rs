//! The JSON files that describe ships, terrain, biomes and levels, and the
//! limits that keep them from using too much memory.
//!
//! Units are metres and degrees. Headings are compass headings: 0 is north,
//! 90 is east. Positions on the map are `[east, south]`, which matches x and z
//! in the world. Files refer to each other by id: the name of a ship's or
//! terrain's folder, or a biome's key.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

const SHIPS_DIR: &str = "assets/ships";
pub const TERRAIN_DIR: &str = "assets/terrain";
const BIOMES_FILE: &str = "assets/biomes.json";
const LEVELS_DIR: &str = "levels";

/// Hard limits. Anything beyond them is refused, whatever a file asks for.
pub mod limits {
    pub const SHIPS: usize = 64;
    /// Each piece of land takes up to 60 MB: see `HEIGHTMAP_SIDE`.
    pub const LANDS: usize = 4;
    /// Points along a side of a heightmap. The largest takes 17 MB in main
    /// memory, and 39 MB on the graphics card.
    pub const HEIGHTMAP_SIDE: u32 = 2049;
    pub const TERRAIN_SIZE: f32 = 60_000.0;
    /// Highest and lowest a heightmap can reach.
    pub const TERRAIN_HEIGHT: f32 = 9_000.0;
    /// How far from the centre of the world anything can be placed.
    pub const POSITION: f32 = 50_000.0;
    pub const SEA_STATE: f32 = 6.0;
    /// Larger JSON files than this can't be right.
    pub const FILE_BYTES: u64 = 4 * 1024 * 1024;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShipDef {
    pub name: String,
    /// Relative to the ship's folder.
    pub model: PathBuf,
    /// The heading of the bow in the model file. 0 is -Z, 180 is +Z.
    #[serde(default)]
    pub model_heading: f32,
    /// Metres per unit in the model file.
    #[serde(default = "one")]
    pub scale: f32,
    /// How deep the ship reaches below the waterline.
    #[serde(default)]
    pub draught: f32,
    #[serde(default)]
    pub guns: Vec<GunDef>,
}

/// Not used by the game yet, apart from being listed in the developer menu.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GunDef {
    pub name: String,
    /// Metres `[starboard, up, forward]` from the middle of the waterline.
    pub position: [f32; 3],
    /// Resting direction. 0 is the bow, 90 is starboard.
    pub facing: f32,
    /// Total angle the gun can turn through, centred on `facing`.
    pub arc: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainDef {
    pub name: String,
    /// A square 16-bit greyscale image, north up. Relative to the terrain's folder.
    pub heightmap: PathBuf,
    /// Length of each side.
    pub size: f32,
    /// Heights of black and of white. The sea is at 0.
    pub min_height: f32,
    pub max_height: f32,
    /// Where on Earth the centre is.
    pub latitude: f64,
    pub longitude: f64,
    /// Credit that must be shown when this data is distributed.
    pub attribution: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiomeDef {
    pub name: String,
    pub beach: Band,
    pub lowland: Band,
    pub highland: Band,
    /// Above the highland. sRGB, 0 to 255, like all colours here.
    pub peak_color: [u8; 3],
    pub rock: Rock,
    pub foliage: FoliageDef,
}

/// The colour of the ground up to a certain altitude.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub color: [u8; 3],
    pub up_to: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rock {
    pub color: [u8; 3],
    /// Ground steeper than this is bare rock.
    pub min_slope: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoliageDef {
    pub color: [u8; 3],
    /// Share of suitable ground that is overgrown, 0 to 1.
    pub coverage: f32,
    /// Average distance between plants.
    pub spacing: f32,
    pub height: f32,
    /// 0 is a pointed conifer, 1 is a round crown.
    pub roundness: f32,
    pub min_altitude: f32,
    pub max_altitude: f32,
    pub max_slope: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub name: String,
    /// Douglas sea scale: 0 is a mirror, 3 is slight, 6 is very rough.
    pub sea_state: f32,
    #[serde(default)]
    pub weather: Weather,
    /// Where the player starts looking. Chosen automatically if absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraStart>,
    #[serde(default)]
    pub ships: Vec<ShipPlacement>,
    #[serde(default)]
    pub land: Vec<LandPlacement>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Weather {
    /// 0 is a clear sky, 1 is overcast.
    pub cloud_coverage: f32,
    pub cloud_base: f32,
    /// Distance at which things have mostly faded into the haze.
    pub visibility_km: f32,
    /// Compass direction of the sun.
    pub sun_heading: f32,
    /// Degrees above the horizon.
    pub sun_elevation: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraStart {
    /// `[east, up, south]`
    pub position: [f32; 3],
    pub heading: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShipPlacement {
    pub ship: String,
    pub position: [f32; 2],
    pub heading: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandPlacement {
    pub terrain: String,
    /// Where the centre of the terrain goes.
    pub position: [f32; 2],
    pub biome: String,
}

fn one() -> f32 {
    1.0
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            cloud_coverage: 0.5,
            cloud_base: 1000.0,
            visibility_km: 25.0,
            sun_heading: 145.0,
            sun_elevation: 48.0,
        }
    }
}

impl Default for Level {
    fn default() -> Self {
        Self {
            name: "New level".into(),
            sea_state: 3.0,
            weather: Weather::default(),
            camera: None,
            ships: Vec::new(),
            land: Vec::new(),
        }
    }
}

impl Level {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let level: Self = read_json(path)?;
        level
            .check_limits()
            .with_context(|| format!("{} is not allowed", path.display()))?;
        Ok(level)
    }

    /// Write to a temporary file first, so a crash can't leave half a level.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        self.check_limits()?;
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, serde_json::to_string_pretty(self)? + "\n")
            .with_context(|| format!("failed to write {}", temporary.display()))?;
        fs::rename(&temporary, path)?;
        Ok(())
    }

    pub fn check_limits(&self) -> anyhow::Result<()> {
        ensure!(
            self.ships.len() <= limits::SHIPS,
            "at most {} ships are allowed",
            limits::SHIPS
        );
        ensure!(
            self.land.len() <= limits::LANDS,
            "at most {} pieces of land are allowed",
            limits::LANDS
        );
        ensure!(
            (0.0..=limits::SEA_STATE).contains(&self.sea_state),
            "sea_state must be from 0 to {}",
            limits::SEA_STATE
        );
        let ships = self.ships.iter().map(|s| s.position);
        let land = self.land.iter().map(|l| l.position);
        for position in ships.chain(land) {
            ensure!(
                position.iter().all(|p| p.abs() <= limits::POSITION),
                "position {position:?} is more than {} m from the centre",
                limits::POSITION
            );
        }
        Ok(())
    }
}

/// Everything that levels can refer to.
pub struct Catalog {
    pub ships: BTreeMap<String, ShipDef>,
    pub terrains: BTreeMap<String, TerrainDef>,
    pub biomes: BTreeMap<String, BiomeDef>,
}

impl Catalog {
    /// One broken file shouldn't stop everything, so problems are returned
    /// separately and the affected entries are left out.
    pub fn load() -> (Self, Vec<String>) {
        let mut problems = Vec::new();
        let ships = read_folders(SHIPS_DIR, "ship.json", &mut problems);
        let terrains = read_folders(TERRAIN_DIR, "terrain.json", &mut problems);
        let biomes = read_json(Path::new(BIOMES_FILE)).unwrap_or_else(|e| {
            problems.push(format!("{e:#}"));
            BTreeMap::new()
        });
        let catalog = Self {
            ships,
            terrains,
            biomes,
        };
        (catalog, problems)
    }

    pub fn ship_model_path(&self, id: &str) -> Option<PathBuf> {
        let ship = self.ships.get(id)?;
        Some(Path::new(SHIPS_DIR).join(id).join(&ship.model))
    }

    pub fn heightmap_path(&self, id: &str) -> Option<PathBuf> {
        let terrain = self.terrains.get(id)?;
        Some(Path::new(TERRAIN_DIR).join(id).join(&terrain.heightmap))
    }
}

fn read_folders<T: DeserializeOwned>(
    root: &str,
    file: &str,
    problems: &mut Vec<String>,
) -> BTreeMap<String, T> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path().join(file);
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        if !path.is_file() {
            continue;
        }
        match read_json(&path) {
            Ok(value) => {
                found.insert(id, value);
            }
            Err(e) => problems.push(format!("{e:#}")),
        }
    }
    found
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> anyhow::Result<T> {
    let context = || format!("failed to read {}", path.display());
    let size = fs::metadata(path).with_context(context)?.len();
    if size > limits::FILE_BYTES {
        bail!("{} is too large", path.display());
    }
    serde_json::from_str(&fs::read_to_string(path).with_context(context)?).with_context(context)
}

/// Names of the saved levels, without folder and extension.
pub fn level_names() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(LEVELS_DIR)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()))
        .collect();
    names.sort();
    names
}

pub fn level_path(name: &str) -> PathBuf {
    Path::new(LEVELS_DIR).join(name).with_extension("json")
}

/// A safe file or folder name for any text: "Cook Strait!" becomes "cook_strait".
pub fn slug(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        "unnamed".into()
    } else {
        words.join("_")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_in_the_repository_loads() {
        let (catalog, problems) = Catalog::load();
        assert_eq!(problems, Vec::<String>::new());
        for id in catalog.ships.keys() {
            assert!(catalog.ship_model_path(id).unwrap().is_file(), "{id}");
        }
        for id in catalog.terrains.keys() {
            assert!(catalog.heightmap_path(id).unwrap().is_file(), "{id}");
        }
        for name in level_names() {
            let level = Level::load(&level_path(&name)).unwrap();
            assert!(
                level
                    .ships
                    .iter()
                    .all(|s| catalog.ships.contains_key(&s.ship))
            );
            for land in &level.land {
                assert!(catalog.terrains.contains_key(&land.terrain));
                assert!(catalog.biomes.contains_key(&land.biome));
            }
        }
    }

    #[test]
    fn a_saved_level_loads_unchanged() {
        let ship = ShipPlacement {
            ship: "a".into(),
            position: [1.5, -20.0],
            heading: 90.0,
        };
        let level = Level {
            ships: vec![ship],
            ..Level::default()
        };
        let path = std::env::temp_dir().join(format!("level-test-{}.json", std::process::id()));
        level.save(&path).unwrap();
        let loaded = Level::load(&path);
        fs::remove_file(&path).unwrap();
        assert_eq!(loaded.unwrap(), level);
    }

    #[test]
    fn excessive_levels_are_refused() {
        let land = LandPlacement {
            terrain: "a".into(),
            position: [0.0, 0.0],
            biome: "b".into(),
        };
        let mut level = Level {
            land: vec![land; limits::LANDS],
            ..Level::default()
        };
        assert!(level.check_limits().is_ok());
        level.land.push(level.land[0].clone());
        assert!(level.check_limits().is_err());
        level.land.clear();
        level.sea_state = 7.0;
        assert!(level.check_limits().is_err());
    }

    #[test]
    fn slugs_cannot_escape_the_folder() {
        assert_eq!(slug("Cook Strait!"), "cook_strait");
        assert_eq!(slug("../../etc/passwd"), "etc_passwd");
        assert_eq!(slug("..."), "unnamed");
    }
}
