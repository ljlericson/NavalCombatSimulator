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

use crate::combat::scenario::{BattleDef, Goal};
use crate::combat::weapons::{Arsenal, LoadoutDef, RadarDef, SonarDef, TowedSonarDef, WeaponDef};
use crate::orders::{Depth, Order, RadarMode};
use crate::ship::KNOT;
use crate::wind::Wind;
use anyhow::{Context, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

const SHIPS_DIR: &str = "assets/ships";
const AIRCRAFT_DIR: &str = "assets/aircraft";
pub const TERRAIN_DIR: &str = "assets/terrain";
const BIOMES_FILE: &str = "assets/biomes.json";
const LEVELS_DIR: &str = "levels";

/// Hard limits. Anything beyond them is refused, whatever a file asks for.
pub mod limits {
    pub const SHIPS: usize = 64;
    pub const GROUPS: usize = 16;
    /// Starting orders for each group.
    pub const ORDERS: usize = 32;
    /// Planes that can come for each side.
    pub const SORTIES: u32 = 6;
    /// Each piece of land takes up to 230 MB: see `HEIGHTMAP_SIDE`.
    pub const LANDS: usize = 4;
    /// Points along a side of a heightmap. The largest takes 67 MB in main
    /// memory, and 157 MB on the graphics card.
    pub const HEIGHTMAP_SIDE: u32 = 4097;
    /// The whole world, or a terrain would end in sight of ships.
    pub const TERRAIN_SIZE: f32 = 100_000.0;
    /// Highest and lowest a heightmap can reach.
    pub const TERRAIN_HEIGHT: f32 = 9_000.0;
    /// How far from the centre of the world anything can be placed.
    pub const POSITION: f32 = 50_000.0;
    pub const SEA_STATE: f32 = 6.0;
    /// Knots. More would be a hurricane, with other waves than these.
    pub const WIND: f32 = 55.0;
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
    /// Metres `[starboard, up, forward]` to move the model, so that the middle
    /// of its waterline ends up at the ship's position.
    #[serde(default)]
    pub model_offset: [f32; 3],
    /// Linear red, green and blue that darken the model's own colours, for models
    /// that were drawn much too bright.
    #[serde(default = "unpainted")]
    pub paint: [f32; 3],
    /// How deep the ship reaches below the waterline.
    #[serde(default)]
    pub draught: f32,
    /// At the waterline. Decides how the ship moves in waves.
    #[serde(default = "default_length")]
    pub length: f32,
    #[serde(default = "default_beam")]
    pub beam: f32,
    /// Knots.
    #[serde(default = "default_speed")]
    pub max_speed: f32,
    #[serde(default = "default_turning_radius")]
    pub turning_radius: f32,
    /// Tonnes. Heavy ships survive more.
    #[serde(default = "default_displacement")]
    pub displacement: f32,
    /// How loud it is compared to a warship.
    #[serde(default = "one")]
    pub noise: f32,
    /// Radar cross section in square metres, on average from all sides. Without it,
    /// it is that of an ordinary ship of this weight.
    #[serde(default)]
    pub radar_cross_section: Option<f32>,
    /// Where a helicopter lands, in metres `[starboard, up, forward]` from the
    /// middle of the waterline. Only ships that can carry one have it.
    #[serde(default)]
    pub flight_deck: Option<[f32; 3]>,
    /// Only for submarines, which all need it.
    #[serde(default)]
    pub dive: Option<DiveDef>,
    #[serde(default)]
    pub radar: Option<RadarDef>,
    /// Built into the hull.
    #[serde(default)]
    pub sonar: Option<SonarDef>,
    /// Let out on a long cable when it is needed.
    #[serde(default)]
    pub towed_sonar: Option<TowedSonarDef>,
    /// See `assets/weapons.json` for what can be mounted.
    #[serde(default)]
    pub weapons: Vec<WeaponDef>,
    /// Other ways to load the weapons, to choose from.
    #[serde(default)]
    pub loadouts: Vec<LoadoutDef>,
    #[serde(default)]
    pub class: ShipClass,
    /// Points it takes out of the budget for a task force.
    #[serde(default = "default_cost")]
    pub cost: u32,
}

/// A helicopter that ships with a flight deck can take along, or a plane that
/// comes from an airbase.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AircraftDef {
    pub name: String,
    /// For messages and labels.
    pub short_name: String,
    /// It is too large for ships: it is called from an airbase far away, see
    /// `AirSupportDef`.
    #[serde(default)]
    pub airbase: bool,
    /// Relative to the aircraft's folder. The next four are as in `ShipDef`; the
    /// wheels stand at height 0.
    pub model: PathBuf,
    #[serde(default)]
    pub model_heading: f32,
    #[serde(default = "one")]
    pub scale: f32,
    #[serde(default)]
    pub model_offset: [f32; 3],
    #[serde(default = "unpainted")]
    pub paint: [f32; 3],
    /// Parts of the model that aren't shown, such as the wheels of a plane that is
    /// only ever seen in the air: everything between each pair of corners, in
    /// units of the model file.
    #[serde(default)]
    pub hidden: Vec<[[f32; 3]; 2]>,
    /// Parts of the model that turn.
    #[serde(default)]
    pub rotors: Vec<RotorDef>,
    /// Knots.
    pub max_speed: f32,
    /// Minutes that it can stay in the air. For planes, without the way.
    pub endurance: f32,
    /// Minutes on deck until it is refuelled and armed again. For planes, until
    /// the airbase can send the next one.
    pub turnaround: f32,
    #[serde(default)]
    pub radar: Option<SensorDef>,
    /// Lowered into the water while it hovers. It sends out sound, so it finds
    /// submarines however quiet they are.
    #[serde(default)]
    pub sonar: Option<SensorDef>,
    /// Drops these into the water, where they listen for submarines.
    #[serde(default)]
    pub buoys: Option<BuoyDef>,
    /// Munition ids and how many of each.
    pub load: BTreeMap<String, u32>,
    /// What this way to arm it is called.
    pub load_name: String,
    #[serde(default)]
    pub loadouts: Vec<AircraftLoadDef>,
    /// Chaff and flares that it releases by itself when a missile comes at it.
    #[serde(default)]
    pub decoys: BTreeMap<String, u32>,
    /// How many times the ship can arm it again.
    #[serde(default)]
    pub reloads: u32,
    /// Points that it takes out of the budget for a task force. For planes, each
    /// time that one comes.
    pub cost: u32,
}

/// Sonar buoys. They can only listen, and sink after a while.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuoyDef {
    pub name: String,
    /// Metres at which one hears a warship at 15 knots.
    pub range: f32,
    pub count: u32,
    /// Minutes.
    pub life: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AircraftLoadDef {
    pub name: String,
    pub load: BTreeMap<String, u32>,
}

/// Everything in the model between two corners turns around an axis. All in
/// units of the model file.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RotorDef {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub center: [f32; 3],
    pub axis: [f32; 3],
    /// Turns per minute.
    pub rpm: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SensorDef {
    pub name: String,
    /// Metres.
    pub range: f32,
    /// Only for radars of aircraft: metres at which it makes pictures of ships that
    /// show which type they are.
    #[serde(default)]
    pub pictures: f32,
}

/// How a submarine dives. Metres below where it floats on the surface.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiveDef {
    /// Where only the ends of the masts still reach out of the water.
    pub periscope: f32,
    /// Where it hides.
    pub deep: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipClass {
    /// Can be picked for a task force, like submarines.
    #[default]
    Warship,
    Submarine,
    /// Carries what others need, and has to be protected.
    Supply,
    /// A civilian ship on its way from port to port.
    Cargo,
    /// Small and harmless, unless somebody hides weapons on it.
    Fishing,
}

impl ShipClass {
    pub const ALL: [Self; 5] = [
        Self::Warship,
        Self::Submarine,
        Self::Supply,
        Self::Cargo,
        Self::Fishing,
    ];

    /// Is it made for fighting?
    pub fn is_combatant(self) -> bool {
        matches!(self, Self::Warship | Self::Submarine)
    }

    pub fn name(self, count: usize) -> &'static str {
        match (self, count) {
            (Self::Warship, 1) => "warship",
            (Self::Warship, _) => "warships",
            (Self::Submarine, 1) => "submarine",
            (Self::Submarine, _) => "submarines",
            (Self::Supply, 1) => "supply ship",
            (Self::Supply, _) => "supply ships",
            (Self::Cargo, 1) => "cargo ship",
            (Self::Cargo, _) => "cargo ships",
            (Self::Fishing, 1) => "fishing vessel",
            (Self::Fishing, _) => "fishing vessels",
        }
    }
}

/// Who a naval group fights for. The player commands the allies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Ally,
    Enemy,
    /// Has nothing to do with the battle.
    Neutral,
}

impl Side {
    /// The two that fight each other. Only these know, order or fire anything,
    /// so they are the only ones to have a place in lists by side.
    pub const FIGHTING: [Self; 2] = [Self::Ally, Self::Enemy];

    /// Whom it fights.
    pub fn other(self) -> Self {
        match self {
            Self::Ally => Self::Enemy,
            Self::Enemy => Self::Ally,
            Self::Neutral => Self::Neutral,
        }
    }
}

/// What the ships of a group are there for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupRole {
    /// Takes orders from the commander of its side.
    #[default]
    Naval,
    /// Civilian ships that sail where their starting orders say. Everybody
    /// always sees them, because their transponders are on.
    Merchant,
    /// Fishing vessels that go about their business. On the enemy's side they
    /// only pretend to: they raid merchant ships.
    Fishing,
}

impl GroupRole {
    pub const ALL: [Self; 3] = [Self::Naval, Self::Merchant, Self::Fishing];

    pub fn is_naval(&self) -> bool {
        *self == Self::Naval
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Naval => "Naval",
            Self::Merchant => "Merchant",
            Self::Fishing => "Fishing",
        }
    }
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
    /// Where on Earth the centre is, if it is a real place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latitude: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub longitude: Option<f64>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupDef>,
    /// How the two sides can win.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battle: Option<BattleDef>,
    /// At most one for each side.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub air_support: Vec<AirSupportDef>,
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
    /// Degrees above the horizon. Below 0 it is night.
    pub sun_elevation: f32,
    /// If absent, as strong as it takes to raise a sea like this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wind_knots: Option<f32>,
    /// Compass direction that the wind comes from.
    pub wind_from: f32,
    /// 0 is dry, 1 is a downpour.
    pub rain: f32,
    /// How often lightning strikes, from 0 to 1.
    pub lightning: f32,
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
    /// One of the ship's loadouts. The standard one if absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loadout: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helicopter: Option<HelicopterDef>,
    /// Name of the naval group that the ship belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// The helicopter that a ship takes along, if it has a flight deck.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelicopterDef {
    /// The name of a folder in `assets/aircraft`.
    pub aircraft: String,
    /// One of the aircraft's loadouts. The standard one if absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loadout: Option<String>,
}

/// Planes from an airbase that a side can call during the battle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirSupportDef {
    pub side: Side,
    /// The name of a folder in `assets/aircraft`.
    pub aircraft: String,
    /// One of the aircraft's loadouts. The standard one if absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loadout: Option<String>,
    /// How many times one can come.
    pub sorties: u32,
    /// Compass direction in which the airbase is.
    #[serde(default)]
    pub from: f32,
}

/// A naval group: ships that get their orders together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupDef {
    pub name: String,
    #[serde(default)]
    pub side: Side,
    #[serde(default, skip_serializing_if = "GroupRole::is_naval")]
    pub role: GroupRole,
    /// Whether its radars are on when the level starts.
    #[serde(default)]
    pub radar: RadarMode,
    /// How deep its submarines are when the level starts.
    #[serde(default, skip_serializing_if = "Depth::is_default")]
    pub depth: Depth,
    /// Whether its towed sonars are out when the level starts.
    #[serde(default, skip_serializing_if = "is_false")]
    pub towing: bool,
    /// Whether it defends itself without asking, and looks for targets.
    #[serde(default, skip_serializing_if = "is_false")]
    pub automatic: bool,
    /// Knots.
    #[serde(default = "default_group_speed")]
    pub speed: f32,
    /// What the group does when the level starts, in this order.
    #[serde(default)]
    pub orders: Vec<Order>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandPlacement {
    pub terrain: String,
    /// Where the centre of the terrain goes.
    pub position: [f32; 2],
    pub biome: String,
}

fn is_false(value: &bool) -> bool {
    !value
}

fn one() -> f32 {
    1.0
}

fn unpainted() -> [f32; 3] {
    [1.0; 3]
}

fn default_length() -> f32 {
    150.0
}

fn default_beam() -> f32 {
    20.0
}

fn default_speed() -> f32 {
    30.0
}

fn default_cost() -> u32 {
    10
}

fn default_displacement() -> f32 {
    8000.0
}

fn default_turning_radius() -> f32 {
    250.0
}

fn default_group_speed() -> f32 {
    20.0
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            cloud_coverage: 0.5,
            cloud_base: 1000.0,
            visibility_km: 25.0,
            sun_heading: 145.0,
            sun_elevation: 48.0,
            wind_knots: None,
            wind_from: 235.0,
            rain: 0.0,
            lightning: 0.0,
        }
    }
}

impl Weather {
    /// The usual wind, over a sea like this.
    pub fn wind(&self, sea_state: f32) -> Wind {
        let speed = self.wind_knots.map(|knots| knots * KNOT);
        let speed = speed.unwrap_or_else(|| Wind::speed_for(sea_state));
        Wind::new(speed, self.wind_from)
    }
}

/// Ready-made times of day and weather, for the editor and to play any battle in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conditions {
    Sunrise,
    Day,
    Sunset,
    Night,
    Storm,
}

impl Conditions {
    pub const ALL: [Self; 5] = [
        Self::Sunrise,
        Self::Day,
        Self::Sunset,
        Self::Night,
        Self::Storm,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Sunrise => "Sunrise",
            Self::Day => "Day",
            Self::Sunset => "Sunset",
            Self::Night => "Night",
            Self::Storm => "Storm",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Self::Sunrise => "The sun is just up in the east",
            Self::Day => "Clear and bright: lookouts see far",
            Self::Sunset => "The sun is about to set in the west",
            Self::Night => "Moonlight: only sensors see far",
            Self::Storm => "Gale, rain and lightning: rough for small ships, and hard to see",
        }
    }

    /// The land, the ships and where the wind comes from stay as they are.
    pub fn apply(self, level: &mut Level) {
        // Sun: from where and how high. Then clouds and their height.
        let (heading, elevation, clouds, base) = match self {
            Self::Sunrise => (85.0, 4.0, 0.4, 1300.0),
            Self::Day => (40.0, 46.0, 0.35, 1400.0),
            Self::Sunset => (282.0, 3.5, 0.45, 1300.0),
            Self::Night => (190.0, -24.0, 0.35, 1400.0),
            Self::Storm => (60.0, 24.0, 0.92, 800.0),
        };
        let is_storm = self == Self::Storm;
        let weather = &mut level.weather;
        *weather = Weather {
            cloud_coverage: clouds,
            cloud_base: base,
            visibility_km: if is_storm {
                14.0
            } else {
                weather.visibility_km.max(24.0)
            },
            sun_heading: heading,
            sun_elevation: elevation,
            wind_knots: None,
            wind_from: weather.wind_from,
            rain: if is_storm { 0.75 } else { 0.0 },
            lightning: if is_storm { 0.6 } else { 0.0 },
        };
        level.sea_state = if is_storm {
            5.6
        } else {
            level.sea_state.min(4.0)
        };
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
            groups: Vec::new(),
            battle: None,
            air_support: Vec::new(),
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

    /// Returns the name of the new group, or `None` if there are too many.
    pub fn add_group(&mut self) -> Option<String> {
        if self.groups.len() >= limits::GROUPS {
            return None;
        }
        let name = (1..)
            .map(|i| format!("Group {i}"))
            .find(|name| self.groups.iter().all(|group| group.name != *name))?;
        self.groups.push(GroupDef {
            name: name.clone(),
            side: Side::Ally,
            role: GroupRole::Naval,
            radar: RadarMode::Active,
            depth: Depth::default(),
            towing: false,
            automatic: false,
            speed: default_group_speed(),
            orders: Vec::new(),
        });
        Some(name)
    }

    /// The ships of the group stay, without a group.
    pub fn remove_group(&mut self, index: usize) {
        let name = self.groups.remove(index).name;
        for ship in &mut self.ships {
            ship.group.take_if(|group| *group == name);
        }
        // Escort orders say which group they mean by its place in the list.
        for group in &mut self.groups {
            group.orders.retain_mut(|order| match order {
                Order::Escort { group } if *group == index => false,
                Order::Escort { group } => {
                    *group -= usize::from(*group > index);
                    true
                }
                _ => true,
            });
        }
    }

    /// Which side a ship starts on. `None` if it isn't in a group.
    pub fn side_of(&self, ship: usize) -> Option<Side> {
        let name = self.ships.get(ship)?.group.as_ref()?;
        let group = self.groups.iter().find(|group| group.name == *name)?;
        Some(group.side)
    }

    /// Does nothing if another group has that name, or it is empty.
    pub fn rename_group(&mut self, index: usize, name: String) {
        if name.is_empty() || self.groups.iter().any(|group| group.name == name) {
            return;
        }
        let old = std::mem::replace(&mut self.groups[index].name, name.clone());
        for ship in &mut self.ships {
            if ship.group.as_ref() == Some(&old) {
                ship.group = Some(name.clone());
            }
        }
        for goal in self.battle.iter_mut().flat_map(|battle| &mut battle.goals) {
            if let Goal::Destroy { group, .. } | Goal::Reach { group, .. } = &mut goal.goal
                && group.as_ref() == Some(&old)
            {
                *group = Some(name.clone());
            }
        }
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
        let wind = self.weather.wind_knots.unwrap_or(0.0);
        ensure!(
            (0.0..=limits::WIND).contains(&wind),
            "wind_knots must be from 0 to {}",
            limits::WIND
        );
        ensure!(
            self.groups.len() <= limits::GROUPS,
            "at most {} naval groups are allowed",
            limits::GROUPS
        );
        for (index, group) in self.groups.iter().enumerate() {
            ensure!(
                group.orders.len() <= limits::ORDERS,
                "{}: at most {} starting orders are allowed",
                group.name,
                limits::ORDERS
            );
            ensure!(
                self.groups[..index].iter().all(|g| g.name != group.name),
                "there are two naval groups called '{}'",
                group.name
            );
        }
        for (index, support) in self.air_support.iter().enumerate() {
            ensure!(
                support.sorties <= limits::SORTIES,
                "at most {} planes can come to help",
                limits::SORTIES
            );
            ensure!(
                self.air_support[..index]
                    .iter()
                    .all(|s| s.side != support.side),
                "there is more than one kind of air support for a side"
            );
        }
        let ships = self.ships.iter().map(|s| s.position);
        let land = self.land.iter().map(|l| l.position);
        let zones = self.battle.iter().flat_map(|battle| &battle.zones);
        for position in ships.chain(land).chain(zones.map(|zone| zone.position)) {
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
    pub aircraft: BTreeMap<String, AircraftDef>,
    pub terrains: BTreeMap<String, TerrainDef>,
    pub biomes: BTreeMap<String, BiomeDef>,
    pub arsenal: Arsenal,
}

impl Catalog {
    /// One broken file shouldn't stop everything, so problems are returned
    /// separately and the affected entries are left out.
    pub fn load() -> (Self, Vec<String>) {
        let mut problems = Vec::new();
        let ships: BTreeMap<String, ShipDef> = read_folders(SHIPS_DIR, "ship.json", &mut problems);
        let aircraft: BTreeMap<String, AircraftDef> =
            read_folders(AIRCRAFT_DIR, "aircraft.json", &mut problems);
        let terrains = read_folders(TERRAIN_DIR, "terrain.json", &mut problems);
        let biomes = read_json(Path::new(BIOMES_FILE)).unwrap_or_else(|e| {
            problems.push(format!("{e:#}"));
            BTreeMap::new()
        });
        let arsenal = Arsenal::load().unwrap_or_else(|e| {
            problems.push(format!("{e:#}"));
            Arsenal::default()
        });
        for ship in ships.values() {
            if (ship.class == ShipClass::Submarine) != ship.dive.is_some() {
                problems.push(format!("{}: only submarines need \"dive\"", ship.name));
            }
            let loadouts = ship.loadouts.iter().map(|l| Some(l.name.as_str()));
            for loadout in std::iter::once(None).chain(loadouts) {
                if let Err(e) = arsenal.equip(ship, loadout) {
                    problems.push(format!("{e:#}"));
                }
            }
        }
        for aircraft in aircraft.values() {
            let loadouts = aircraft.loadouts.iter().map(|l| Some(l.name.as_str()));
            for loadout in std::iter::once(None).chain(loadouts) {
                if let Err(e) = arsenal.arm(aircraft, loadout) {
                    problems.push(format!("{e:#}"));
                }
            }
        }
        let catalog = Self {
            ships,
            aircraft,
            terrains,
            biomes,
            arsenal,
        };
        (catalog, problems)
    }

    /// Look for terrain that was added since. Returns what is wrong with it.
    pub fn reload_terrains(&mut self) -> Vec<String> {
        let mut problems = Vec::new();
        self.terrains = read_folders(TERRAIN_DIR, "terrain.json", &mut problems);
        problems
    }

    pub fn ship_model_path(&self, id: &str) -> Option<PathBuf> {
        let ship = self.ships.get(id)?;
        Some(Path::new(SHIPS_DIR).join(id).join(&ship.model))
    }

    pub fn aircraft_model_path(&self, id: &str) -> Option<PathBuf> {
        let aircraft = self.aircraft.get(id)?;
        Some(Path::new(AIRCRAFT_DIR).join(id).join(&aircraft.model))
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
            let battle = level.battle.clone().unwrap_or_default();
            let problems = battle.problems(&level, &catalog);
            assert_eq!(problems, Vec::<String>::new(), "{name}");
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
            loadout: Some("Strike".into()),
            helicopter: Some(HelicopterDef {
                aircraft: "seahawk".into(),
                loadout: None,
            }),
            group: Some("Red".into()),
        };
        let group = GroupDef {
            name: "Red".into(),
            side: Side::Enemy,
            role: GroupRole::Fishing,
            radar: RadarMode::Passive,
            depth: Depth::Periscope,
            towing: true,
            automatic: true,
            speed: 15.0,
            orders: vec!["move 1 km west".parse().unwrap(), Order::Stop],
        };
        let level = Level {
            ships: vec![ship],
            groups: vec![group],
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
