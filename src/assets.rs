//! Turns a level into a scene, loading the models and terrain it needs.

use std::{collections::HashMap, rc::Rc};

use anyhow::Context;
use glam::Vec2;

use crate::combat::projectiles::on_ship;
use crate::combat::weapons::Equipment;
use crate::data::{Catalog, Level};
use crate::environment::Environment;
use crate::fleet::When;
use crate::land::Terrain;
use crate::model::Model;
use crate::renderer::Renderer;
use crate::scene::{Contents, Object, Scene, heading_rotation};
use crate::ship::{Hull, Ship};
use crate::terrain::Heightmap;
use crate::waves::Sea;

pub struct Assets {
    pub catalog: Catalog,
    /// By ship id. `None` if loading failed, so it isn't tried again every time.
    models: HashMap<String, Option<Rc<Model>>>,
    /// By terrain and biome id.
    terrains: HashMap<(String, String), Option<Rc<Terrain>>>,
}

impl Assets {
    pub fn new(catalog: Catalog) -> Self {
        Self {
            catalog,
            models: HashMap::new(),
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
            if let (Some(model), Some(ship)) = (model, self.catalog.ships.get(&placement.ship)) {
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
                    model: model.clone(),
                    position: on_ship(ship.model_offset.into()),
                    rotation: heading_rotation(-ship.model_heading),
                    scale: ship.scale,
                };
                contents.ships.push((ship_state, object));
            }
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
    renderer.load_model(&path)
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
