//! What ships fight with. `assets/weapons.json` describes the munitions and
//! mounts; each ship.json lists which mounts a ship has and what is in them.

use std::{collections::BTreeMap, path::Path, rc::Rc};

use anyhow::{Context, ensure};
use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::data::{AircraftDef, BuoyDef, SensorDef, ShipDef, read_json};
use crate::ship::KNOT;

const WEAPONS_FILE: &str = "assets/weapons.json";

/// What a munition is for. This decides how it moves and when it is offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// A missile that skims the sea and finds its target by itself.
    AntiShip,
    /// A missile that shoots down other missiles.
    Interceptor,
    /// Swims to a ship or submarine and finds it by its sound.
    Torpedo,
    /// A rocket that drops a torpedo close to a submarine.
    AntiSubmarine,
    Shell,
    /// Rounds for the automatic last line of defence.
    CloseIn,
    /// Small missiles for the same purpose. They find their target by themselves,
    /// so they need no radar to guide them.
    PointDefence,
    /// Chaff and flares, fired automatically to lead a missile astray.
    Decoy,
    /// Rockets that hang a curtain of chaff in the air, which radar can't see
    /// through.
    Screen,
    /// Not a munition at all, but a helicopter for others to shoot at: see
    /// `helicopters.rs`.
    #[serde(skip)]
    Aircraft,
}

/// How a missile finds its target, or what a decoy imitates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seeker {
    #[default]
    Radar,
    Infrared,
    /// Only fooled if chaff and flares both work.
    Both,
    /// Torpedoes listen for propellers.
    Sound,
}

/// One type of missile, torpedo or shell. Metres, seconds and kilograms.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Munition {
    /// Its key in the file.
    #[serde(skip)]
    pub id: String,
    pub name: String,
    pub role: Role,
    pub range: f32,
    #[serde(default)]
    pub min_range: f32,
    pub speed: f32,
    /// Height at which it flies to the target.
    #[serde(default)]
    pub altitude: f32,
    #[serde(default)]
    pub warhead: f32,
    /// Distance at which it can find a target by itself.
    #[serde(default)]
    pub seeker_range: f32,
    #[serde(default)]
    pub seeker: Seeker,
    /// Of those that arrive. For decoys, the chance that a salvo fools a missile.
    #[serde(default = "one")]
    pub hit_chance: f32,
    /// How many fit into one launch cell.
    #[serde(default = "one_round")]
    pub per_cell: u32,
    /// Id of what a rocket drops into the water at its target.
    #[serde(default)]
    pub payload: Option<String>,
    /// The same, once it has been looked up.
    #[serde(skip)]
    pub torpedo: Option<Rc<Munition>>,
    /// Follows the orders of whoever fired it until it has found something.
    #[serde(default)]
    pub wire: bool,
    /// Of missiles, in metres. Only for looks.
    #[serde(default = "usual_length")]
    pub length: f32,
    /// How far shells stray, as a share of the distance.
    #[serde(default)]
    pub spread: f32,
}

/// The id of what stands for a plane, see `Munition::aircraft`.
pub const PLANE: &str = "plane";

impl Munition {
    /// Those who shoot at an aircraft treat it like a missile.
    fn aircraft(name: &str, speed: f32, is_plane: bool) -> Self {
        Self {
            id: if is_plane {
                PLANE.into()
            } else {
                String::new()
            },
            name: name.into(),
            role: Role::Aircraft,
            range: f32::MAX,
            min_range: 0.0,
            speed,
            altitude: 0.0,
            warhead: 0.0,
            seeker_range: 0.0,
            seeker: Seeker::default(),
            hit_chance: 1.0,
            per_cell: 1,
            payload: None,
            torpedo: None,
            wire: false,
            length: usual_length(),
            spread: 0.0,
        }
    }
}

/// What a type of helicopter or plane can do, and what it takes along.
#[derive(Clone, Debug)]
pub struct Airframe {
    pub name: String,
    /// Metres per second.
    pub speed: f32,
    /// Seconds in the air, and on deck between two flights.
    pub endurance: f32,
    pub turnaround: f32,
    pub radar: Option<SensorDef>,
    pub sonar: Option<SensorDef>,
    pub buoys: Option<BuoyDef>,
    pub load: Vec<(Rc<Munition>, u32)>,
    pub decoys: Vec<(Rc<Munition>, u32)>,
    pub reloads: u32,
    /// What it is to those who shoot at it.
    pub target: Rc<Munition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MountKind {
    Gun,
    Ciws,
    Vls,
    Launcher,
    TorpedoTubes,
    Decoys,
}

/// A type of gun or launcher.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MountDef {
    pub name: String,
    pub kind: MountKind,
    /// Rounds per minute.
    pub rate: f32,
    /// Only for CIWS with guns: the chance to stop a missile in each second.
    #[serde(default)]
    pub stopping_power: f32,
    /// Ids of the munitions that fit.
    pub accepts: Vec<String>,
}

/// A mount on a ship, as written in ship.json.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeaponDef {
    pub mount: String,
    /// The name of the mount type if absent.
    #[serde(default)]
    pub name: Option<String>,
    /// Metres `[starboard, up, forward]` from the middle of the waterline.
    pub position: [f32; 3],
    /// Resting direction. 0 is the bow, 90 is starboard.
    #[serde(default)]
    pub facing: f32,
    /// Total angle it can turn through, centred on `facing`.
    #[serde(default = "all_round")]
    pub arc: f32,
    /// Cells, tubes or rounds.
    pub capacity: u32,
    /// Munition ids and how many of each.
    pub load: BTreeMap<String, u32>,
}

impl WeaponDef {
    /// What loadouts call it.
    pub fn name(&self) -> &str {
        self.name.as_ref().unwrap_or(&self.mount)
    }
}

/// Another way to fill a ship's mounts, as written in ship.json.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoadoutDef {
    pub name: String,
    /// What to put into which mount instead. The others stay as they are.
    pub load: BTreeMap<String, BTreeMap<String, u32>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RadarDef {
    pub name: String,
    /// Of the antenna above the sea. Decides how far away the horizon is.
    pub height: f32,
    /// How far away it follows aircraft and missiles.
    pub range: f32,
    /// How far away it tells a usual ship from the waves. See `radar.rs`: others are
    /// found from further away, or only when they are closer.
    #[serde(default = "default_surface_range")]
    pub surface_range: f32,
    /// Interceptors that it can guide at the same time. This is what makes
    /// large salvos hard to stop.
    #[serde(default = "default_channels")]
    pub channels: u32,
}

/// Sonar that is part of the hull. Ranges are for a warship at 15 knots; quieter
/// ones have to be closer. See `sonar.rs`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SonarDef {
    pub name: String,
    /// Metres from which it hears one.
    pub range: f32,
    /// Metres at which it finds anything by sending out sound. 0 if it can't.
    #[serde(default)]
    pub active_range: f32,
}

/// A long row of microphones that a ship pulls behind it. It hears much more
/// than the hull does, also below the layer that hides submarines, but the ship
/// has to go slowly.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TowedSonarDef {
    pub name: String,
    /// Metres, as for `SonarDef`.
    pub range: f32,
    /// Knots that the ship can go while it is out.
    pub max_speed: f32,
    /// Seconds to let it out, and to take it in again.
    #[serde(default = "default_deploy_time")]
    pub deploy_time: f32,
}

fn default_deploy_time() -> f32 {
    240.0
}

fn one() -> f32 {
    1.0
}

fn default_surface_range() -> f32 {
    40_000.0
}

fn default_channels() -> u32 {
    2
}

fn usual_length() -> f32 {
    4.5
}

fn one_round() -> u32 {
    1
}

fn all_round() -> f32 {
    360.0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WeaponsFile {
    munitions: BTreeMap<String, Munition>,
    mounts: BTreeMap<String, MountDef>,
}

/// Every type of weapon.
#[derive(Default)]
pub struct Arsenal {
    munitions: BTreeMap<String, Rc<Munition>>,
    mounts: BTreeMap<String, MountDef>,
}

/// A mount on a ship in the game.
#[derive(Clone, Debug)]
pub struct Mount {
    pub name: String,
    pub kind: MountKind,
    /// As in `WeaponDef`.
    pub position: Vec3,
    /// Radians.
    pub facing: f32,
    pub arc: f32,
    /// Seconds between rounds.
    pub interval: f32,
    pub stopping_power: f32,
    /// What is left.
    pub load: Vec<(Rc<Munition>, u32)>,
    /// Seconds until it can fire again.
    pub cooldown: f32,
    pub working: bool,
}

/// Everything on a ship that matters in a fight.
#[derive(Clone, Default)]
pub struct Equipment {
    pub mounts: Vec<Mount>,
    pub radar: Option<RadarDef>,
    pub sonar: Option<SonarDef>,
    pub towed_sonar: Option<TowedSonarDef>,
}

impl Arsenal {
    pub fn load() -> anyhow::Result<Self> {
        let file: WeaponsFile = read_json(Path::new(WEAPONS_FILE))?;
        for (id, mount) in &file.mounts {
            ensure!(mount.rate > 0.0, "{WEAPONS_FILE}: {id} needs a rate");
            for munition in &mount.accepts {
                let known = file.munitions.contains_key(munition);
                ensure!(known, "{WEAPONS_FILE}: {id} accepts unknown '{munition}'");
            }
        }
        for (id, munition) in &file.munitions {
            let valid = munition.speed > 0.0 && munition.range > 0.0 && munition.per_cell > 0;
            ensure!(valid, "{WEAPONS_FILE}: {id} needs speed, range, per_cell");
        }
        let (mut munitions, mut rockets) = (BTreeMap::new(), Vec::new());
        for (id, mut munition) in file.munitions {
            munition.id = id.clone();
            if munition.role == Role::AntiSubmarine {
                rockets.push(munition);
            } else {
                munitions.insert(id, Rc::new(munition));
            }
        }
        for mut rocket in rockets {
            let payload = rocket.payload.as_ref().and_then(|id| munitions.get(id));
            let torpedo = payload.filter(|payload| payload.role == Role::Torpedo);
            ensure!(
                torpedo.is_some(),
                "{WEAPONS_FILE}: {} needs a torpedo as its payload",
                rocket.id
            );
            rocket.torpedo = torpedo.cloned();
            munitions.insert(rocket.id.clone(), Rc::new(rocket));
        }
        Ok(Self {
            munitions,
            mounts: file.mounts,
        })
    }

    #[cfg(test)]
    pub fn munition(&self, id: &str) -> Rc<Munition> {
        self.munitions[id].clone()
    }

    /// Fails if the ship asks for something that doesn't exist or fit. Without
    /// a loadout, the mounts hold what is written with them.
    pub fn equip(&self, ship: &ShipDef, loadout: Option<&str>) -> anyhow::Result<Equipment> {
        let changes = match loadout {
            Some(name) => {
                let found = ship.loadouts.iter().find(|loadout| loadout.name == name);
                let found =
                    found.with_context(|| format!("{}: no loadout called '{name}'", ship.name))?;
                for mount in found.load.keys() {
                    let known = ship.weapons.iter().any(|weapon| weapon.name() == mount);
                    ensure!(known, "{}: {name}: there is no '{mount}'", ship.name);
                }
                Some(&found.load)
            }
            None => None,
        };
        let mounts = ship
            .weapons
            .iter()
            .map(|weapon| {
                let mut weapon = weapon.clone();
                if let Some(load) = changes.and_then(|changes| changes.get(weapon.name())) {
                    weapon.load.clone_from(load);
                }
                self.mount(&weapon)
                    .with_context(|| format!("{}: {}", ship.name, weapon.mount))
            })
            .collect::<anyhow::Result<_>>()?;
        Ok(Equipment {
            mounts,
            radar: ship.radar.clone(),
            sonar: ship.sonar.clone(),
            towed_sonar: ship.towed_sonar.clone(),
        })
    }

    pub fn known_munition(&self, id: &str) -> Option<&Rc<Munition>> {
        self.munitions.get(id)
    }

    /// A helicopter with its weapons. Fails like `equip`.
    pub fn arm(&self, aircraft: &AircraftDef, loadout: Option<&str>) -> anyhow::Result<Airframe> {
        let name = &aircraft.name;
        let load = match loadout {
            Some(wanted) => {
                let mut loadouts = aircraft.loadouts.iter();
                let found = loadouts.find(|loadout| loadout.name == wanted);
                &found
                    .with_context(|| format!("{name}: no loadout called '{wanted}'"))?
                    .load
            }
            None => &aircraft.load,
        };
        let load = load.iter().map(|(id, &count)| {
            let munition = self.munitions.get(id);
            let munition = munition.with_context(|| format!("{name}: unknown '{id}'"))?;
            ensure!(
                matches!(munition.role, Role::Torpedo | Role::AntiShip),
                "{name}: '{id}' can't be dropped or fired from the air"
            );
            Ok((munition.clone(), count))
        });
        let decoys = aircraft.decoys.iter().map(|(id, &count)| {
            let munition = self.munitions.get(id);
            let munition = munition.with_context(|| format!("{name}: unknown '{id}'"))?;
            ensure!(
                munition.role == Role::Decoy && munition.seeker != Seeker::Sound,
                "{name}: '{id}' doesn't fool missiles"
            );
            Ok((munition.clone(), count))
        });
        let speed = aircraft.max_speed.clamp(20.0, 600.0) * KNOT;
        Ok(Airframe {
            name: aircraft.short_name.clone(),
            speed,
            endurance: aircraft.endurance.clamp(5.0, 1000.0) * 60.0,
            turnaround: aircraft.turnaround.clamp(0.0, 1000.0) * 60.0,
            radar: aircraft.radar.clone(),
            sonar: aircraft.sonar.clone(),
            buoys: aircraft.buoys.clone(),
            load: load.collect::<anyhow::Result<_>>()?,
            decoys: decoys.collect::<anyhow::Result<_>>()?,
            reloads: aircraft.reloads,
            target: Rc::new(Munition::aircraft(
                &aircraft.short_name,
                speed,
                aircraft.airbase,
            )),
        })
    }

    fn mount(&self, weapon: &WeaponDef) -> anyhow::Result<Mount> {
        let definition = self
            .mounts
            .get(&weapon.mount)
            .context("there is no such mount in weapons.json")?;
        let mut load = Vec::new();
        let mut used = 0;
        for (id, &count) in &weapon.load {
            ensure!(definition.accepts.contains(id), "'{id}' doesn't fit");
            let munition = &self.munitions[id];
            used += count.div_ceil(munition.per_cell);
            load.push((munition.clone(), count));
        }
        ensure!(
            used <= weapon.capacity,
            "the load takes {used} of {} places",
            weapon.capacity
        );
        Ok(Mount {
            name: weapon.name.clone().unwrap_or(definition.name.clone()),
            kind: definition.kind,
            position: weapon.position.into(),
            facing: weapon.facing.to_radians(),
            arc: weapon.arc.to_radians(),
            interval: 60.0 / definition.rate,
            stopping_power: definition.stopping_power,
            load,
            cooldown: 0.0,
            working: true,
        })
    }
}

impl Mount {
    pub fn rounds(&self, munition: &str) -> u32 {
        let load = self.load.iter().filter(|(m, _)| m.id == munition);
        load.map(|(_, count)| count).sum()
    }

    /// Fire one round if possible.
    pub fn fire(&mut self, munition: &str) -> bool {
        if !self.working || self.cooldown > 0.0 {
            return false;
        }
        let entry = self.load.iter_mut().find(|(m, _)| m.id == munition);
        let Some((_, count)) = entry.filter(|(_, count)| *count > 0) else {
            return false;
        };
        *count -= 1;
        self.cooldown = self.interval;
        true
    }

    /// Can it turn to this direction, in radians from the bow?
    pub fn covers(&self, direction: f32) -> bool {
        use std::f32::consts::{PI, TAU};
        let off = (direction - self.facing + PI).rem_euclid(TAU) - PI;
        off.abs() <= self.arc * 0.5 + 0.001
    }
}

impl Equipment {
    /// Rounds that can still be fired.
    pub fn rounds(&self, munition: &str) -> u32 {
        let working = self.mounts.iter().filter(|mount| mount.working);
        working.map(|mount| mount.rounds(munition)).sum()
    }

    /// Rounds of everything with this role that can still be fired.
    pub fn count(&self, role: Role) -> u32 {
        let stores = self.stores().into_iter();
        let stores = stores.filter(|(munition, _)| munition.role == role);
        stores.map(|(_, count)| count).sum()
    }

    /// Use up rounds with this role that imitate or see like `seeker`.
    /// Returns as many as there were, up to `wanted`.
    pub fn take(&mut self, role: Role, seeker: Seeker, wanted: u32) -> Option<(Rc<Munition>, u32)> {
        let mut found = None;
        let mut left = wanted;
        for mount in self.mounts.iter_mut().filter(|mount| mount.working) {
            for (munition, count) in &mut mount.load {
                let used = left.min(*count);
                if munition.role == role && munition.seeker == seeker && used > 0 {
                    *count -= used;
                    left -= used;
                    found = Some(munition.clone());
                }
            }
        }
        found.map(|munition| (munition, wanted - left))
    }

    /// How far it could shoot at aircraft with everything on board, in metres.
    pub fn air_reach(&self) -> f32 {
        let load = self.mounts.iter().flat_map(|mount| &mount.load);
        load.filter(|(munition, _)| munition.role == Role::Interceptor)
            .map(|(munition, _)| munition.range)
            .fold(0.0, f32::max)
    }

    /// Everything that is still on board and can be fired.
    pub fn stores(&self) -> Vec<(Rc<Munition>, u32)> {
        let mut stores: Vec<(Rc<Munition>, u32)> = Vec::new();
        for mount in self.mounts.iter().filter(|mount| mount.working) {
            for (munition, count) in &mount.load {
                match stores.iter_mut().find(|(m, _)| m.id == munition.id) {
                    Some((_, total)) => *total += count,
                    None => stores.push((munition.clone(), *count)),
                }
            }
        }
        stores.retain(|(_, count)| *count > 0);
        stores
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounts_only_take_what_fits() {
        let arsenal = Arsenal::load().unwrap();
        let mut weapon = WeaponDef {
            mount: "mk41".into(),
            name: None,
            position: [0.0; 3],
            facing: 0.0,
            arc: 360.0,
            capacity: 4,
            load: BTreeMap::from([("essm".into(), 13), ("sm2".into(), 0)]),
        };
        // Thirteen take four cells, because four share one.
        assert!(arsenal.mount(&weapon).is_ok());
        weapon.load.insert("sm2".into(), 1);
        assert!(arsenal.mount(&weapon).is_err());
        weapon.load = BTreeMap::from([("harpoon".into(), 1)]);
        assert!(arsenal.mount(&weapon).is_err());
        weapon.mount = "slingshot".into();
        assert!(arsenal.mount(&weapon).is_err());
    }

    #[test]
    fn firing_uses_rounds_and_takes_time() {
        let arsenal = Arsenal::load().unwrap();
        let weapon = WeaponDef {
            mount: "mk141".into(),
            name: None,
            position: [0.0; 3],
            facing: 90.0,
            arc: 180.0,
            capacity: 8,
            load: BTreeMap::from([("harpoon".into(), 2)]),
        };
        let mut mount = arsenal.mount(&weapon).unwrap();
        assert!(mount.fire("harpoon"));
        assert!(!mount.fire("harpoon"));
        mount.cooldown = 0.0;
        assert!(mount.fire("harpoon"));
        mount.cooldown = 0.0;
        assert!(!mount.fire("harpoon"));
        assert!(mount.covers(0.1) && mount.covers(3.0) && !mount.covers(-0.1));
    }
}
