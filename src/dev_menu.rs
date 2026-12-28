//! The developer menu: edits a level and saves it. The level is the only thing
//! it changes; the app then rebuilds the scene from it, exactly as it would
//! from a file.

use egui::{Color32, ComboBox, DragValue, Slider, Ui};
use glam::Vec2;

use crate::data::{
    self, Catalog, LandPlacement, Level, ShipPlacement, level_names, level_path, limits, slug,
};
use crate::scene::Scene;
use crate::settings::Graphics;

/// Distance from which "Go to" looks at a ship.
const VISIT_DISTANCE: f32 = 320.0;

pub struct DevMenu {
    pub visible: bool,
    pub level: Level,
    pub graphics: Graphics,
    /// The file being edited, without folder and extension.
    file: Option<String>,
    files: Vec<String>,
    /// The result of the last action, and whether it was good.
    status: Option<(bool, String)>,
    /// Set after Save was refused because it would replace another level.
    confirm_replace: Option<String>,
    /// What went wrong while building the scene.
    problems: Vec<String>,
    /// Problems with the data files themselves. These stay.
    data_problems: Vec<String>,
}

/// What the app has to do after the menu was used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Change {
    #[default]
    None,
    /// Rebuild the scene, but leave the camera alone.
    Edited,
    /// Rebuild the scene and go to its starting point.
    Opened,
}

impl DevMenu {
    pub fn new(level: Level, file: Option<String>, data_problems: Vec<String>) -> Self {
        Self {
            visible: true,
            level,
            graphics: Graphics::load(),
            file,
            files: level_names(),
            status: None,
            confirm_replace: None,
            problems: Vec::new(),
            data_problems,
        }
    }

    pub fn set_problems(&mut self, problems: Vec<String>) {
        self.problems = problems;
    }

    pub fn show(
        &mut self,
        context: &egui::Context,
        catalog: &Catalog,
        scene: &mut Scene,
        frame_seconds: f32,
    ) -> Change {
        if !self.visible {
            return Change::None;
        }
        let before = self.level.clone();
        let mut opened = false;
        egui::Window::new("Level editor")
            .default_pos([12.0, 12.0])
            .default_width(340.0)
            .default_height(760.0)
            .vscroll(true)
            .show(context, |ui| {
                opened = self.file_section(ui);
                self.messages(ui);
                ui.separator();
                egui::CollapsingHeader::new("Sea and weather")
                    .default_open(true)
                    .show(ui, |ui| self.weather_section(ui));
                egui::CollapsingHeader::new(format!("Ships ({})", self.level.ships.len()))
                    .id_salt("ships")
                    .default_open(true)
                    .show(ui, |ui| self.ship_section(ui, catalog, scene));
                egui::CollapsingHeader::new(format!("Land ({})", self.level.land.len()))
                    .id_salt("land")
                    .default_open(true)
                    .show(ui, |ui| self.land_section(ui, catalog, scene));
                egui::CollapsingHeader::new("Camera")
                    .default_open(true)
                    .show(ui, |ui| self.camera_section(ui, scene));
                egui::CollapsingHeader::new("Graphics").show(ui, |ui| self.graphics_section(ui));
                ui.separator();
                let rate = 1.0 / frame_seconds.max(0.0001);
                ui.weak(format!("{rate:.0} frames per second. F1 hides this menu."));
            });
        if opened {
            Change::Opened
        } else if self.level != before {
            Change::Edited
        } else {
            Change::None
        }
    }

    /// Returns true if another level was opened.
    fn file_section(&mut self, ui: &mut Ui) -> bool {
        let mut opened = false;
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut self.level.name);
        });
        ui.horizontal(|ui| {
            if ui.button("New").clicked() {
                self.level = Level::default();
                self.file = None;
                self.status = None;
                opened = true;
            }
            let mut choice = None;
            ComboBox::from_id_salt("open")
                .selected_text("Open...")
                .show_ui(ui, |ui| {
                    for name in &self.files {
                        let current = self.file.as_ref() == Some(name);
                        if ui.selectable_label(current, name).clicked() {
                            choice = Some(name.clone());
                        }
                    }
                });
            if let Some(name) = choice {
                opened = self.open(&name);
            }
            let replacing = self.confirm_replace == Some(slug(&self.level.name));
            let label = if replacing { "Replace it" } else { "Save" };
            if ui.button(label).clicked() {
                self.save();
            }
        });
        opened
    }

    fn open(&mut self, name: &str) -> bool {
        match Level::load(&level_path(name)) {
            Ok(level) => {
                self.level = level;
                self.file = Some(name.to_string());
                self.status = None;
                true
            }
            Err(e) => {
                self.status = Some((false, format!("{e:#}")));
                false
            }
        }
    }

    /// The file is named after the level. Replacing a different level that
    /// happens to have the same name takes a second click.
    fn save(&mut self) {
        let name = slug(&self.level.name);
        let path = level_path(&name);
        let other_level = self.file.as_ref() != Some(&name) && path.exists();
        if other_level && self.confirm_replace.as_ref() != Some(&name) {
            self.status = Some((false, format!("{} already exists", path.display())));
            self.confirm_replace = Some(name);
            return;
        }
        self.confirm_replace = None;
        self.status = Some(match self.level.save(&path) {
            Ok(()) => {
                self.file = Some(name);
                self.files = level_names();
                (true, format!("Saved {}", path.display()))
            }
            Err(e) => (false, format!("{e:#}")),
        });
    }

    fn messages(&self, ui: &mut Ui) {
        if let Some((good, text)) = &self.status {
            let color = if *good { Color32::LIGHT_GREEN } else { WARNING };
            ui.colored_label(color, text);
        }
        for problem in self.problems.iter().chain(&self.data_problems) {
            ui.colored_label(WARNING, problem);
        }
    }

    fn weather_section(&mut self, ui: &mut Ui) {
        const SEA_NAMES: [&str; 7] = [
            "calm",
            "rippled",
            "smooth",
            "slight",
            "moderate",
            "rough",
            "very rough",
        ];
        let sea = &mut self.level.sea_state;
        let name = SEA_NAMES[(sea.round() as usize).min(SEA_NAMES.len() - 1)];
        ui.add(Slider::new(sea, 0.0..=limits::SEA_STATE).text(format!("Sea: {name}")));
        let weather = &mut self.level.weather;
        ui.add(Slider::new(&mut weather.cloud_coverage, 0.0..=1.0).text("Clouds"));
        ui.add(
            Slider::new(&mut weather.cloud_base, 300.0..=4000.0)
                .suffix(" m")
                .text("Cloud height"),
        );
        ui.add(
            Slider::new(&mut weather.visibility_km, 2.0..=80.0)
                .suffix(" km")
                .text("Visibility"),
        );
        ui.add(
            Slider::new(&mut weather.sun_heading, 0.0..=360.0)
                .suffix("°")
                .text("Sun direction"),
        );
        ui.add(
            Slider::new(&mut weather.sun_elevation, 5.0..=90.0)
                .suffix("°")
                .text("Sun height"),
        );
    }

    fn ship_section(&mut self, ui: &mut Ui, catalog: &Catalog, scene: &mut Scene) {
        let mut remove = None;
        for (index, placement) in self.level.ships.iter_mut().enumerate() {
            let ship = catalog.ships.get(&placement.ship);
            let name = ship.map_or(placement.ship.as_str(), |s| s.name.as_str());
            egui::CollapsingHeader::new(format!("{}. {name}", index + 1))
                .id_salt(("ship", index))
                .default_open(index == 0)
                .show(ui, |ui| {
                    choose(
                        ui,
                        "Type",
                        &mut placement.ship,
                        catalog.ships.iter().map(|(id, s)| (id, s.name.as_str())),
                    );
                    position(ui, &mut placement.position, 1.0);
                    ui.add(
                        Slider::new(&mut placement.heading, 0.0..=360.0)
                            .suffix("°")
                            .text("Heading"),
                    );
                    let at = Vec2::from(placement.position);
                    let draught = ship.map_or(0.0, |s| s.draught);
                    if scene.ground_height(at).is_some_and(|h| h > -draught) {
                        ui.colored_label(WARNING, "Aground: the water is too shallow here");
                    }
                    if let Some(ship) = ship {
                        ui.weak(format!("{} guns", ship.guns.len()))
                            .on_hover_ui(|ui| {
                                for gun in &ship.guns {
                                    ui.label(format!("{}: {}° arc", gun.name, gun.arc));
                                }
                            });
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Go to").clicked() {
                            scene.camera.visit(at, VISIT_DISTANCE);
                        }
                        if ui.button("Move to view").clicked() {
                            placement.position = rounded(scene.camera.sea_in_view());
                        }
                        if ui.button("Remove").clicked() {
                            remove = Some(index);
                        }
                    });
                });
        }
        if let Some(index) = remove {
            self.level.ships.remove(index);
        }
        let room = self.level.ships.len() < limits::SHIPS;
        if let Some(id) = catalog.ships.keys().next()
            && ui
                .add_enabled(room, egui::Button::new("Add ship in view"))
                .clicked()
        {
            self.level.ships.push(ShipPlacement {
                ship: id.clone(),
                position: rounded(scene.camera.sea_in_view()),
                heading: 0.0,
            });
        }
    }

    fn land_section(&mut self, ui: &mut Ui, catalog: &Catalog, scene: &Scene) {
        let mut remove = None;
        for (index, placement) in self.level.land.iter_mut().enumerate() {
            let terrain = catalog.terrains.get(&placement.terrain);
            ui.push_id(("land", index), |ui| {
                choose(
                    ui,
                    "Terrain",
                    &mut placement.terrain,
                    catalog.terrains.iter().map(|(id, t)| (id, t.name.as_str())),
                );
                choose(
                    ui,
                    "Biome",
                    &mut placement.biome,
                    catalog.biomes.iter().map(|(id, b)| (id, b.name.as_str())),
                );
                position(ui, &mut placement.position, 20.0);
                ui.horizontal(|ui| {
                    if ui.button("Remove").clicked() {
                        remove = Some(index);
                    }
                    if let Some(terrain) = terrain {
                        ui.weak(format!("{:.0} km wide", terrain.size / 1000.0))
                            .on_hover_text(&terrain.attribution);
                    }
                });
            });
            ui.separator();
        }
        if let Some(index) = remove {
            self.level.land.remove(index);
        }
        let room = self.level.land.len() < limits::LANDS;
        if let (Some(terrain), Some(biome)) =
            (catalog.terrains.keys().next(), catalog.biomes.keys().next())
        {
            let add = ui.add_enabled(room, egui::Button::new("Add land in view"));
            if add.clicked() {
                self.level.land.push(LandPlacement {
                    terrain: terrain.clone(),
                    position: rounded(scene.camera.sea_in_view()),
                    biome: biome.clone(),
                });
            }
        } else {
            ui.weak("Import some first: cargo run -- import-terrain");
        }
    }

    fn graphics_section(&mut self, ui: &mut Ui) {
        let graphics = &mut self.graphics;
        ui.add(
            Slider::new(&mut graphics.tree_distance, Graphics::TREE_DISTANCE)
                .suffix(" m")
                .fixed_decimals(0)
                .text("Tree distance"),
        );
        ui.add(
            Slider::new(&mut graphics.terrain_detail, Graphics::TERRAIN_DETAIL)
                .text("Terrain detail"),
        );
        ui.add(Slider::new(&mut graphics.cloud_steps, Graphics::CLOUD_STEPS).text("Cloud quality"));
        ui.checkbox(&mut graphics.vsync, "V-Sync");
        if ui.button("Reset graphics").clicked() {
            *graphics = Graphics::default();
        }
    }

    fn camera_section(&mut self, ui: &mut Ui, scene: &mut Scene) {
        ui.add(
            Slider::new(&mut scene.camera.speed, 5.0..=1000.0)
                .logarithmic(true)
                .suffix(" m/s")
                .text("Speed"),
        );
        let data::CameraStart {
            position: [east, up, south],
            heading,
            ..
        } = scene.camera.placement();
        ui.weak(format!(
            "East {east:.0}, south {south:.0}, height {up:.0} m, heading {heading:.0}°"
        ));
        if ui.button("Start the level here").clicked() {
            self.level.camera = Some(scene.camera.placement());
        }
    }
}

const WARNING: Color32 = Color32::from_rgb(255, 170, 80);

fn choose<'a>(
    ui: &mut Ui,
    label: &str,
    current: &mut String,
    options: impl Iterator<Item = (&'a String, &'a str)> + Clone,
) {
    let name = options
        .clone()
        .find(|(id, _)| *id == current)
        .map_or(current.as_str(), |(_, name)| name)
        .to_string();
    ui.horizontal(|ui| {
        ui.label(label);
        ComboBox::from_id_salt(label)
            .width(230.0)
            .truncate()
            .selected_text(name)
            .show_ui(ui, |ui| {
                for (id, name) in options {
                    ui.selectable_value(current, id.clone(), name);
                }
            });
    });
}

fn position(ui: &mut Ui, position: &mut [f32; 2], speed: f32) {
    ui.horizontal(|ui| {
        for (value, label) in position.iter_mut().zip(["East", "South"]) {
            ui.label(label);
            ui.add(
                DragValue::new(value)
                    .speed(speed)
                    .range(-limits::POSITION..=limits::POSITION)
                    .suffix(" m"),
            );
        }
    });
}

/// Whole metres, within the allowed area.
fn rounded(position: Vec2) -> [f32; 2] {
    position
        .round()
        .clamp(
            Vec2::splat(-limits::POSITION),
            Vec2::splat(limits::POSITION),
        )
        .to_array()
}
