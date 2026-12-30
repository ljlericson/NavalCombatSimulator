//! Turns a level into a scene, loading the models and terrain it needs.

use std::{collections::HashMap, path::Path, rc::Rc};

use anyhow::{Context, bail, ensure};
use glam::{Vec2, Vec3};

use crate::combat::helicopters::Helicopter;
use crate::combat::planes::Plane;
use crate::combat::projectiles::on_ship;
use crate::combat::weapons::{Airframe, Equipment};
use crate::data::{AirSupportDef, Catalog, HelicopterDef, Level};
use crate::environment::Environment;
use crate::fleet::When;
use crate::land::Terrain;
use crate::model::Model;
use crate::renderer::Renderer;
use crate::scene::{AircraftLook, Contents, Object, RotorLook, Scene, heading_rotation};
use crate::ship::{Hull, Ship};
use crate::terrain::Heightmap;
use crate::waves::Sea;

/// What every missile looks like: which way it points in the file, and how long
/// it is there.
const MISSILE: &str = "assets/models/missile/scene.gltf";
const MISSILE_HEADING: f32 = 90.0;
const MISSILE_LENGTH: f32 = 4.18;

pub struct Assets {
    pub catalog: Catalog,
    /// By ship id. `None` if loading failed, so it isn't tried again every time.
    models: HashMap<String, Option<Rc<Model>>>,
    /// By aircraft id: the airframe, and then its rotors.
    aircraft: HashMap<String, Option<Rc<Vec<Rc<Model>>>>>,
    /// The outer one is `None` until it is needed.
    missile: Option<Option<Rc<Model>>>,
    /// By terrain and biome id.
    terrains: HashMap<(String, String), Option<Rc<Terrain>>>,
}

impl Assets {
    pub fn new(catalog: Catalog) -> Self {
        Self {
            catalog,
            models: HashMap::new(),
            aircraft: HashMap::new(),
            missile: None,
            terrains: HashMap::new(),
        }
    }

    /// Fill the scene from the level. Things that can't be loaded are left out
    /// and described in the result. Fast if everything was used last time.
    pub fn build(&mut self, renderer: &Renderer, level: &Level, scene: &mut Scene) -> Vec<String> {
        if let Err(e) = level.check_limits() {
            return vec![format!("{e:#}")];
        }
        // Free what the level no longer uses first, so that old and new assets
        // are never in memory together.
        let ships = &level.ships;
        self.models
            .retain(|id, _| ships.iter().any(|s| s.ship == *id));
        let helicopters = || ships.iter().filter_map(|ship| ship.helicopter.as_ref());
        let planes = &level.air_support;
        self.aircraft.retain(|id, _| {
            helicopters().any(|h| h.aircraft == *id) || planes.iter().any(|p| p.aircraft == *id)
        });
        self.terrains.retain(|(terrain, biome), _| {
            level
                .land
                .iter()
                .any(|l| l.terrain == *terrain && l.biome == *biome)
        });
        scene.lands.clear();

        let mut problems = Vec::new();
        let environment = Environment::new(level, scene.environment.time);
        let sea = Sea::now(&environment, &[]);
        let mut contents = Contents::default();
        for (index, placement) in ships.iter().enumerate() {
            let model = self
                .models
                .entry(placement.ship.clone())
                .or_insert_with_key(|id| {
                    keep_problem(load_ship(renderer, &self.catalog, id), &mut problems)
                });
            let model = model.clone();
            if let (Some(model), Some(ship)) = (model, self.catalog.ships.get(&placement.ship)) {
                let name = ship.name.clone();
                let position = Vec2::from(placement.position);
                let heading = placement.heading.to_radians();
                let mut ship_state = Ship::new(Hull::new(ship), index, position, heading, &sea);
                let loadout = placement.loadout.as_deref();
                let equipment = self.catalog.arsenal.equip(ship, loadout);
                ship_state.equipment = equipment.unwrap_or_else(|e| {
                    problems.push(format!("{e:#}"));
                    Equipment::default()
                });
                let object = Object {
                    model,
                    position: on_ship(ship.model_offset.into()),
                    rotation: heading_rotation(-ship.model_heading),
                    scale: ship.scale,
                };
                if let Some(wanted) = &placement.helicopter {
                    let home = contents.ships.len();
                    match self.helicopter(renderer, wanted, home, &ship_state) {
                        Ok(helicopter) => contents.helicopters.push(helicopter),
                        Err(e) => problems.push(format!("{name}: {e:#}")),
                    }
                }
                contents.ships.push((ship_state, object));
            }
        }

        for support in &level.air_support {
            match self.plane(renderer, support) {
                Ok(plane) => contents.planes.push(plane),
                Err(e) => problems.push(format!("{e:#}")),
            }
        }

        if level.battle.is_some() {
            let missile = self.missile.get_or_insert_with(|| {
                let missile = renderer.load_model(Path::new(MISSILE), [1.0; 3], &[]);
                keep_problem(missile.and_then(whole), &mut problems)
            });
            contents.missile = missile.clone().map(|model| Object {
                model,
                position: Vec3::ZERO,
                rotation: heading_rotation(-MISSILE_HEADING),
                scale: 1.0 / MISSILE_LENGTH,
            });
        }

        for placement in &level.land {
            let key = (placement.terrain.clone(), placement.biome.clone());
            let terrain = self.terrains.entry(key).or_insert_with_key(|(id, biome)| {
                keep_problem(
                    load_terrain(renderer, &self.catalog, id, biome),
                    &mut problems,
                )
            });
            if let Some(terrain) = terrain {
                contents
                    .lands
                    .push(renderer.place_land(terrain.clone(), placement));
            }
        }

        scene.load(environment, contents);
        problems.extend(scene.fleet.set_groups(level));
        if let Some(battle) = &level.battle {
            problems.extend(battle.problems(level, &self.catalog));
        }
        for (index, group) in level.groups.iter().enumerate() {
            for order in &group.orders {
                scene.fleet.give(index, *order, When::Later);
            }
        }
        scene.fleet.start_merchants();
        scene.settle();
        scene.start_battle(level.battle.as_ref());
        problems
    }

    /// The helicopter of a ship, with everything that shows it.
    fn helicopter(
        &mut self,
        renderer: &Renderer,
        wanted: &HelicopterDef,
        home: usize,
        ship: &Ship,
    ) -> anyhow::Result<(Helicopter, AircraftLook)> {
        ensure!(ship.hull.flight_deck.is_some(), "it has no flight deck");
        let loadout = wanted.loadout.as_deref();
        let (airframe, look) = self.aircraft(renderer, &wanted.aircraft, loadout, false)?;
        Ok((Helicopter::new(airframe, home, ship), look))
    }

    /// The plane that a side can call, with everything that shows it.
    fn plane(
        &mut self,
        renderer: &Renderer,
        wanted: &AirSupportDef,
    ) -> anyhow::Result<(Plane, AircraftLook)> {
        let loadout = wanted.loadout.as_deref();
        let (airframe, look) = self.aircraft(renderer, &wanted.aircraft, loadout, true)?;
        let plane = Plane::new(airframe, wanted.side, wanted.sorties, wanted.from);
        Ok((plane, look))
    }

    fn aircraft(
        &mut self,
        renderer: &Renderer,
        id: &str,
        loadout: Option<&str>,
        from_airbase: bool,
    ) -> anyhow::Result<(Rc<Airframe>, AircraftLook)> {
        let definition = self.catalog.aircraft.get(id);
        let definition = definition.with_context(|| format!("there is no aircraft '{id}'"))?;
        let arsenal = &self.catalog.arsenal;
        let airframe = arsenal.arm(definition, loadout)?;
        let kind = if from_airbase {
            "a plane"
        } else {
            "a helicopter"
        };
        ensure!(definition.airbase == from_airbase, "'{id}' isn't {kind}");
        if !self.aircraft.contains_key(id) {
            let path = self.catalog.aircraft_model_path(id).unwrap_or_default();
            let rotors = definition.rotors.iter();
            let rotors = rotors.map(|rotor| [rotor.from, rotor.to]);
            let cut = rotors.chain(definition.hidden.iter().copied());
            let cut: Vec<_> = cut.map(|corners| corners.map(Vec3::from)).collect();
            let mut parts = renderer.load_model(&path, definition.paint, &cut);
            if let Ok(parts) = &mut parts {
                parts.truncate(1 + definition.rotors.len());
            }
            // Only once, even if it doesn't work.
            let loaded = parts.map(|parts| Rc::new(parts.into_iter().map(Rc::new).collect()));
            self.aircraft
                .insert(id.to_string(), loaded.as_ref().ok().cloned());
            loaded?;
        }
        let parts = self.aircraft[id].as_ref();
        let parts = parts.with_context(|| format!("the model of '{id}' could not be loaded"))?;
        let [body, rotors @ ..] = parts.as_slice() else {
            bail!("the model of '{id}' is empty");
        };
        let look = AircraftLook {
            body: Object {
                model: body.clone(),
                position: on_ship(definition.model_offset.into()),
                rotation: heading_rotation(-definition.model_heading),
                scale: definition.scale,
            },
            rotors: rotors
                .iter()
                .zip(&definition.rotors)
                .map(|(model, rotor)| RotorLook {
                    model: model.clone(),
                    center: rotor.center.into(),
                    axis: Vec3::from(rotor.axis).normalize_or(Vec3::Y),
                    turns: rotor.rpm / 60.0,
                })
                .collect(),
        };
        Ok((Rc::new(airframe), look))
    }
}

/// A model that wasn't split into parts.
fn whole(parts: Vec<Model>) -> anyhow::Result<Model> {
    parts.into_iter().next().context("the model is empty")
}

fn keep_problem<T>(result: anyhow::Result<T>, problems: &mut Vec<String>) -> Option<Rc<T>> {
    result
        .map(Rc::new)
        .inspect_err(|e| problems.push(format!("{e:#}")))
        .ok()
}

fn load_ship(renderer: &Renderer, catalog: &Catalog, id: &str) -> anyhow::Result<Model> {
    let path = catalog
        .ship_model_path(id)
        .with_context(|| format!("there is no ship called '{id}'"))?;
    renderer
        .load_model(&path, catalog.ships[id].paint, &[])
        .and_then(whole)
}

fn load_terrain(
    renderer: &Renderer,
    catalog: &Catalog,
    id: &str,
    biome: &str,
) -> anyhow::Result<Terrain> {
    let unknown = || format!("there is no terrain called '{id}'");
    let definition = catalog.terrains.get(id).with_context(unknown)?;
    let path = catalog.heightmap_path(id).with_context(unknown)?;
    let biome = catalog
        .biomes
        .get(biome)
        .with_context(|| format!("there is no biome called '{biome}'"))?;
    Ok(renderer.create_terrain(Heightmap::load(&path, definition)?, biome))
}
