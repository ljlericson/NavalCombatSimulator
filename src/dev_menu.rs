//! The developer menu: edits a level and saves it. The level is the only thing
//! it changes; the app then rebuilds the scene from it, exactly as it would
//! from a file. Orders and the ships of a group are in `command.rs`.

use std::collections::BTreeMap;

use egui::{Color32, ComboBox, DragValue, Slider, Ui};
use glam::Vec2;

use crate::combat::scenario::{BattleDef, Escort, Goal, GoalDef, Intel, Mode, TaskForceDef, Zone};
use crate::command::Command;
use crate::data::{
    self, AirSupportDef, Catalog, Conditions, GroupRole, HelicopterDef, LandPlacement, Level,
    ShipClass, ShipDef, ShipPlacement, Side, level_names, level_path, limits, slug,
};
use crate::import_ui::ImportUi;
use crate::orders::{Depth, RadarMode};
use crate::scene::Scene;
use crate::settings::Graphics;
use crate::ship::KNOT;
use crate::taskforce;
use crate::theme;

/// Distance from which "Go to" looks at a ship.
pub const VISIT_DISTANCE: f32 = 320.0;

pub struct DevMenu {
    pub visible: bool,
    /// Building a level, with everything in view, instead of playing it.
    pub editing: bool,
    pub level: Level,
    /// The level as it is in its file.
    saved: Level,
    /// The level that is being tried out has changes that aren't in its file.
    is_draft: bool,
    import: ImportUi,
    /// Terrain was added that the catalog doesn't know yet.
    has_new_terrain: bool,
    /// The level as it was made, while one with picked ships is being played.
    designed: Option<Level>,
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
/// Later ones include the earlier ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    #[default]
    None,
    /// Update the surroundings and naval groups, while ships carry on.
    Live,
    /// Rebuild the scene, but leave the camera alone.
    Edited,
    /// Rebuild the scene and go to its starting point.
    Opened,
}

impl Change {
    pub fn between(before: &Level, after: &Level) -> Self {
        let same_ships = before.ships.len() == after.ships.len()
            && before.ships.iter().zip(&after.ships).all(|(a, b)| {
                a.ship == b.ship
                    && a.position == b.position
                    && a.heading == b.heading
                    && a.loadout == b.loadout
                    && a.helicopter == b.helicopter
            });
        if !same_ships || before.land != after.land {
            Self::Edited
        } else if before != after {
            Self::Live
        } else {
            Self::None
        }
    }
}

impl DevMenu {
    pub fn new(level: Level, file: Option<String>, data_problems: Vec<String>) -> Self {
        Self {
            visible: true,
            editing: false,
            saved: level.clone(),
            is_draft: false,
            level,
            import: ImportUi::new(),
            has_new_terrain: false,
            designed: None,
            graphics: Graphics::load(),
            file,
            files: level_names(),
            status: None,
            confirm_replace: None,
            problems: Vec::new(),
            data_problems,
        }
    }

    /// Go on with another level.
    pub fn open_level(&mut self, level: Level, file: Option<String>, editing: bool) {
        self.saved = level.clone();
        self.is_draft = false;
        self.level = level;
        self.designed = None;
        self.file = file;
        self.files = level_names();
        self.status = None;
        self.confirm_replace = None;
        self.editing = editing;
        self.import.open = false;
    }

    /// Would leaving lose anything that was made in the editor?
    pub fn is_unsaved(&self) -> bool {
        if self.editing {
            self.level != self.saved
        } else {
            self.is_draft
        }
    }

    /// Does the catalog have to be brought up to date before the next rebuild?
    pub fn take_new_terrain(&mut self) -> bool {
        std::mem::take(&mut self.has_new_terrain)
    }

    /// Play a level that was made from the current one, which is kept.
    pub fn deploy(&mut self, level: Level) {
        let designed = std::mem::replace(&mut self.level, level);
        self.designed.get_or_insert(designed);
    }

    /// Go back to the level as it was made. Returns false if it still is.
    pub fn restore(&mut self) -> bool {
        let designed = self.designed.take();
        let was_replaced = designed.is_some();
        if let Some(designed) = designed {
            self.level = designed;
        }
        was_replaced
    }

    pub fn set_problems(&mut self, problems: Vec<String>) {
        self.problems = problems;
    }

    pub fn show(
        &mut self,
        context: &egui::Context,
        catalog: &Catalog,
        scene: &mut Scene,
        command: &mut Command,
        frame_seconds: f32,
    ) -> Change {
        command.is_editor_open = self.visible;
        if !self.visible {
            return Change::None;
        }
        let before = self.level.clone();
        let mut opened = false;
        let mut restart = false;
        egui::Window::new("Level editor")
            .default_pos([12.0, 12.0])
            .default_width(340.0)
            .default_height(760.0)
            .vscroll(true)
            .show(context, |ui| {
                opened = self.file_section(ui, scene);
                self.messages(ui);
                restart = time_controls(ui, scene);
                ui.separator();
                egui::CollapsingHeader::new("Sea and weather")
                    .default_open(true)
                    .show(ui, |ui| self.weather_section(ui));
                egui::CollapsingHeader::new(format!("Ships ({})", self.level.ships.len()))
                    .id_salt("ships")
                    .default_open(true)
                    .show(ui, |ui| self.ship_section(ui, catalog, scene, command));
                egui::CollapsingHeader::new(format!("Naval groups ({})", self.level.groups.len()))
                    .id_salt("groups")
                    .default_open(true)
                    .show(ui, |ui| self.group_section(ui, command, catalog));
                egui::CollapsingHeader::new("Battle")
                    .default_open(true)
                    .show(ui, |ui| self.battle_section(ui, scene, catalog));
                egui::CollapsingHeader::new(format!("Land ({})", self.level.land.len()))
                    .id_salt("land")
                    .default_open(true)
                    .show(ui, |ui| self.land_section(ui, catalog, scene));
                egui::CollapsingHeader::new("Camera")
                    .default_open(true)
                    .show(ui, |ui| self.camera_section(ui, scene));
                egui::CollapsingHeader::new("Graphics and sound")
                    .show(ui, |ui| self.graphics.show(ui));
                ui.separator();
                let rate = 1.0 / frame_seconds.max(0.0001);
                ui.weak(format!("{rate:.0} frames per second. F1 hides this menu."));
            });
        if let Some(terrain) = self.import.show(context) {
            self.add_land(terrain, catalog, scene);
        }
        if opened {
            Change::Opened
        } else if restart {
            Change::Edited
        } else {
            Change::between(&before, &self.level)
        }
    }

    /// Returns true if another level was opened.
    fn file_section(&mut self, ui: &mut Ui, scene: &mut Scene) -> bool {
        let mut opened = false;
        let (label, hint) = if self.editing {
            (
                "Play this level",
                "Try it as a player would, from the briefing on",
            )
        } else {
            ("Edit this level", "Stop the clock and show everything")
        };
        if ui.button(label).on_hover_text(hint).clicked() {
            self.is_draft = self.is_unsaved();
            self.editing = !self.editing;
            scene.reveal = self.editing;
            self.restore();
            opened = true;
        }
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut self.level.name);
        });
        ui.horizontal(|ui| {
            if ui.button("New").clicked() {
                self.open_level(Level::default(), None, true);
                scene.reveal = true;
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
            // The picked ships must not end up in the level's file.
            if self.designed.is_some() {
                let back = ui.button("Back to the original");
                let hint = "You are playing with a task force of your own. Go back to edit or save the level.";
                if back.on_hover_text(hint).clicked() {
                    opened = self.restore();
                }
                return;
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
                self.open_level(level, Some(name.to_string()), self.editing);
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
                self.saved = self.level.clone();
                self.is_draft = false;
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
        let choices = Conditions::ALL.map(|c| (c, c.name(), c.describe()));
        if let Some(chosen) = theme::choice(ui, "", None, &choices) {
            chosen.apply(&mut self.level);
        }
        let name = sea_name(self.level.sea_state);
        let sea = &mut self.level.sea_state;
        ui.add(Slider::new(sea, 0.0..=limits::SEA_STATE).text(format!("Sea: {name}")));
        let usual = self.level.weather.wind(*sea).mean.length() / KNOT;
        let weather = &mut self.level.weather;
        let mut fits = weather.wind_knots.is_none();
        let hint = "As strong as it takes to raise a sea like this";
        ui.checkbox(&mut fits, "Wind fits the sea")
            .on_hover_text(hint);
        match (fits, &mut weather.wind_knots) {
            (true, knots) => *knots = None,
            (false, None) => weather.wind_knots = Some(usual.round()),
            (false, Some(_)) => {}
        }
        if let Some(knots) = &mut weather.wind_knots {
            ui.add(
                Slider::new(knots, 0.0..=limits::WIND)
                    .fixed_decimals(0)
                    .suffix(" kn")
                    .text("Wind"),
            );
        }
        degrees(ui, &mut weather.wind_from, 0.0..=360.0, "Wind from");
        ui.add(Slider::new(&mut weather.cloud_coverage, 0.0..=1.0).text("Clouds"));
        ui.add(
            Slider::new(&mut weather.cloud_base, 300.0..=4000.0)
                .suffix(" m")
                .text("Cloud height"),
        );
        ui.add(Slider::new(&mut weather.rain, 0.0..=1.0).text("Rain"));
        ui.add(Slider::new(&mut weather.lightning, 0.0..=1.0).text("Lightning"));
        ui.add(
            Slider::new(&mut weather.visibility_km, 2.0..=80.0)
                .suffix(" km")
                .text("Visibility"),
        );
        degrees(ui, &mut weather.sun_heading, 0.0..=360.0, "Sun direction");
        degrees(ui, &mut weather.sun_elevation, -40.0..=90.0, "Sun height")
            .on_hover_text("Below 0 it is night");
    }

    fn ship_section(
        &mut self,
        ui: &mut Ui,
        catalog: &Catalog,
        scene: &mut Scene,
        command: &mut Command,
    ) {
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
                    if let Some(ship) = ship {
                        let names = ship.loadouts.iter().map(|l| &l.name);
                        choose_loadout(ui, &mut placement.loadout, names);
                    }
                    choose_helicopter(ui, &mut placement.helicopter, &placement.ship, catalog);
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
                        ui.weak(format!("Weapons: {}", ship.weapons.len()))
                            .on_hover_ui(|ui| {
                                for gun in &ship.weapons {
                                    let name = gun.name.as_ref().unwrap_or(&gun.mount);
                                    ui.label(format!("{name}: {}° arc", gun.arc));
                                }
                            });
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Go to").clicked() {
                            let ships = &scene.fleet.ships;
                            let sailing = ships.iter().find(|s| s.placement == index);
                            let now = sailing.map_or(at, |s| s.position);
                            scene.visit(now, VISIT_DISTANCE);
                            command.select_ship(index);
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
                loadout: None,
                helicopter: None,
                group: None,
            });
        }
    }

    fn group_section(&mut self, ui: &mut Ui, command: &mut Command, catalog: &Catalog) {
        for (index, group) in self.level.groups.iter_mut().enumerate() {
            let is_member = |ship: &&ShipPlacement| ship.group.as_ref() == Some(&group.name);
            let ships = self.level.ships.iter().filter(is_member).count();
            let selected = command.selected_group() == Some(index);
            let text = format!("{} ({ships})", group.name);
            ui.horizontal(|ui| {
                side(ui, ("side", index), &mut group.side);
                ComboBox::from_id_salt(("role", index))
                    .width(60.0)
                    .selected_text(group.role.name())
                    .show_ui(ui, |ui| {
                        for role in GroupRole::ALL {
                            ui.selectable_value(&mut group.role, role, role.name());
                        }
                    })
                    .response
                    .on_hover_text(
                        "Merchants and fishing vessels sail by themselves. Fishing vessels on \
                         the enemy's side are raiders in disguise.",
                    );
                let mut silent = group.radar == RadarMode::Passive;
                ui.checkbox(&mut silent, "Silent")
                    .on_hover_text("Starts with its radars switched off");
                group.radar = if silent {
                    RadarMode::Passive
                } else {
                    RadarMode::Active
                };
                if ui.selectable_label(selected, text).clicked() {
                    command.select_group(index);
                }
            });
            if !group.role.is_naval() {
                continue;
            }
            let ships = self.level.ships.iter().filter(is_member);
            let ships = ships.filter_map(|ship| catalog.ships.get(&ship.ship));
            let has_submarines = ships.clone().any(|ship| ship.dive.is_some());
            let has_towed = ships.clone().any(|ship| ship.towed_sonar.is_some());
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.checkbox(&mut group.automatic, "Automatic")
                    .on_hover_text(
                        "Defends itself without asking and proposes targets. The player can change \
                     that during the battle.",
                    );
                if has_towed {
                    ui.checkbox(&mut group.towing, "Towed sonar")
                        .on_hover_text("Is out when the battle starts");
                }
                if has_submarines {
                    ComboBox::from_id_salt(("depth", index))
                        .width(70.0)
                        .selected_text(format!("{:?}", group.depth))
                        .show_ui(ui, |ui| {
                            for depth in [Depth::Surface, Depth::Periscope, Depth::Deep] {
                                let name = format!("{depth:?}");
                                ui.selectable_value(&mut group.depth, depth, name);
                            }
                        })
                        .response
                        .on_hover_text("How deep its submarines start");
                }
            });
        }
        let room = self.level.groups.len() < limits::GROUPS;
        let add = ui
            .add_enabled(room, egui::Button::new("Add group"))
            .on_hover_text("Takes every ship that isn't in a group yet");
        if add.clicked()
            && let Some(name) = self.level.add_group()
        {
            for ship in &mut self.level.ships {
                ship.group.get_or_insert_with(|| name.clone());
            }
            command.select_group(self.level.groups.len() - 1);
        }
        ui.checkbox(&mut command.show_routes, "Show routes");
    }

    /// The rules: who has to do what, and where.
    fn battle_section(&mut self, ui: &mut Ui, scene: &mut Scene, catalog: &Catalog) {
        let here = scene.camera.sea_in_view();
        ui.checkbox(&mut scene.reveal, "Reveal everything")
            .on_hover_text("Command both sides, see everything and fly anywhere");
        ui.menu_button("Set up a game mode...", |ui| {
            let mut offer = |ui: &mut Ui, mode: Mode| {
                let button = ui.button(mode.name()).on_hover_text(mode.describe());
                if button.clicked() {
                    // How the forces are chosen doesn't depend on the goals.
                    let old = self.level.battle.take().unwrap_or_default();
                    self.level.battle = Some(BattleDef {
                        taskforce: old.taskforce,
                        intel: old.intel,
                        ..mode.battle(here)
                    });
                }
            };
            for mode in Mode::ALL {
                if !matches!(mode, Mode::Escort(_)) {
                    offer(ui, mode);
                }
            }
            ui.menu_button("Escort", |ui| {
                for kind in Escort::ALL {
                    offer(ui, Mode::Escort(kind));
                }
            })
            .response
            .on_hover_text("Supply ships and those who protect them");
            if ui.button("No goals").clicked() {
                self.level.battle = None;
            }
        })
        .response
        .on_hover_text("Its zone goes where you are looking");
        let groups: Vec<String> = self.level.groups.iter().map(|g| g.name.clone()).collect();
        let worth = |side| taskforce::worth(&self.level, catalog, side);
        let (own_worth, enemy_worth) = (worth(Side::Ally), worth(Side::Enemy));
        let airbases = Side::FIGHTING.map(|side| taskforce::airbase_direction(&self.level, side));
        let Some(battle) = &mut self.level.battle else {
            ui.weak("Needs groups on both sides");
            return;
        };
        ui.add(
            egui::TextEdit::multiline(&mut battle.briefing)
                .hint_text("Briefing")
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );

        forces(ui, battle, own_worth, enemy_worth);
        for (side, name) in [(Side::Ally, "Allied planes"), (Side::Enemy, "Enemy planes")] {
            ui.push_id(name, |ui| {
                ui.label(name);
                let planes = &mut self.level.air_support;
                let known = planes.iter().position(|support| support.side == side);
                let mut support = known.map(|index| planes.remove(index));
                choose_support(
                    ui,
                    &mut support,
                    side,
                    airbases[side as usize],
                    None,
                    catalog,
                );
                planes.extend(support);
                planes.sort_by_key(|support| support.side as u8);
            });
        }

        ui.strong("Zones");
        let mut remove = None;
        for (index, zone) in battle.zones.iter_mut().enumerate() {
            ui.push_id(("zone", index), |ui| {
                let old = zone.name.clone();
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut zone.name).desired_width(120.0));
                    let radius = DragValue::new(&mut zone.radius).range(100.0..=20_000.0);
                    ui.add(radius.speed(20.0).prefix("Radius ").suffix(" m"));
                    if ui.small_button("×").clicked() {
                        remove = Some(index);
                    }
                });
                position(ui, &mut zone.position, 20.0);
                if ui.button("Move to view").clicked() {
                    zone.position = rounded(here);
                }
                for goal in &mut battle.goals {
                    if let Goal::Hold { zone: name, .. } | Goal::Reach { zone: name, .. } =
                        &mut goal.goal
                        && *name == old
                    {
                        name.clone_from(&zone.name);
                    }
                }
            });
        }
        if let Some(index) = remove {
            battle.zones.remove(index);
        }
        if ui.button("Add zone in view").clicked() {
            let name = (1..)
                .map(|i| format!("Zone {i}"))
                .find(|name| battle.zones.iter().all(|zone| zone.name != *name));
            battle.zones.push(Zone {
                name: name.unwrap_or_default(),
                position: rounded(here),
                radius: 2500.0,
            });
        }

        ui.strong("Goals");
        let zones: Vec<String> = battle.zones.iter().map(|zone| zone.name.clone()).collect();
        let mut remove = None;
        for (index, goal) in battle.goals.iter_mut().enumerate() {
            ui.push_id(("goal", index), |ui| {
                ui.horizontal(|ui| {
                    side(ui, "side", &mut goal.side);
                    ui.add(egui::Label::new(goal.describe()).truncate());
                    if ui.small_button("×").clicked() {
                        remove = Some(index);
                    }
                });
                ui.horizontal_wrapped(|ui| edit_goal(ui, &mut goal.goal, &zones, &groups));
            });
        }
        if let Some(index) = remove {
            battle.goals.remove(index);
        }
        ui.menu_button("Add goal...", |ui| {
            let zone = zones.first().cloned().unwrap_or_default();
            let kinds = [
                (
                    "Put ships out of action",
                    Goal::Destroy {
                        share: 0.6,
                        group: None,
                        only: None,
                    },
                ),
                (
                    "Hold a zone",
                    Goal::Hold {
                        zone: zone.clone(),
                        minutes: 20.0,
                        only: None,
                    },
                ),
                (
                    "Reach a zone",
                    Goal::Reach {
                        zone,
                        share: 0.5,
                        group: None,
                        only: None,
                    },
                ),
                ("Hold out", Goal::Survive { minutes: 120.0 }),
                ("The opponent sinks innocents", Goal::Innocents { count: 1 }),
            ];
            for (name, goal) in kinds {
                if ui.button(name).clicked() {
                    let side = Side::Ally;
                    battle.goals.push(GoalDef { side, goal });
                }
            }
        });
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
            (catalog.terrains.keys().next(), self.usual_biome(catalog))
        {
            let add = ui.add_enabled(room, egui::Button::new("Add land in view"));
            if add.clicked() {
                self.level.land.push(LandPlacement {
                    terrain: terrain.clone(),
                    position: rounded(scene.camera.sea_in_view()),
                    biome,
                });
            }
        }
        if ui
            .button("Import a height map...")
            .on_hover_text("Makes land from a picture")
            .clicked()
        {
            self.import.open = true;
        }
    }

    /// For new land: like the land that is there already, or a mild climate.
    fn usual_biome(&self, catalog: &Catalog) -> Option<String> {
        let here = self.level.land.last().map(|land| &land.biome);
        let mild = catalog.biomes.keys().find(|id| *id == "temperate");
        here.or(mild).or(catalog.biomes.keys().next()).cloned()
    }

    /// Put terrain that was just imported where the camera is looking.
    fn add_land(&mut self, terrain: String, catalog: &Catalog, scene: &Scene) {
        self.has_new_terrain = true;
        let biome = self.usual_biome(catalog);
        let (true, Some(biome)) = (self.level.land.len() < limits::LANDS, biome) else {
            let text = format!("Imported {terrain}, but there is no room for more land here");
            self.status = Some((true, text));
            return;
        };
        self.status = Some((true, format!("Imported {terrain}. It is in view now.")));
        self.level.land.push(LandPlacement {
            terrain,
            position: rounded(scene.camera.sea_in_view()),
            biome,
        });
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

/// Returns true if the level should start again.
fn time_controls(ui: &mut Ui, scene: &mut Scene) -> bool {
    ui.horizontal(|ui| {
        let label = if scene.paused { "Continue" } else { "Pause" };
        if ui.button(label).clicked() {
            scene.paused = !scene.paused;
        }
        let restart = ui
            .button("Restart")
            .on_hover_text("Changing ships or land does this too");
        ui.add(Slider::new(&mut scene.time_scale, 1.0..=20.0).suffix("x"));
        restart.clicked()
    })
    .inner
}

pub fn sea_name(state: f32) -> &'static str {
    const NAMES: [&str; 7] = [
        "calm",
        "rippled",
        "smooth",
        "slight",
        "moderate",
        "rough",
        "very rough",
    ];
    NAMES[(state.round() as usize).min(NAMES.len() - 1)]
}

fn degrees(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    text: &str,
) -> egui::Response {
    ui.add(Slider::new(value, range).suffix("°").text(text))
}

pub const WARNING: Color32 = Color32::from_rgb(255, 170, 80);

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

/// Which helicopter a ship takes along, if it has room for one.
pub fn choose_helicopter(
    ui: &mut Ui,
    current: &mut Option<HelicopterDef>,
    ship: &str,
    catalog: &Catalog,
) {
    let has_deck = |ship: &ShipDef| ship.flight_deck.is_some();
    if !catalog.ships.get(ship).is_some_and(has_deck) || catalog.aircraft.is_empty() {
        *current = None; // another type of ship had it
        return;
    }
    let name = |choice: &HelicopterDef| match catalog.aircraft.get(&choice.aircraft) {
        Some(aircraft) => {
            let load = choice.loadout.as_ref().unwrap_or(&aircraft.load_name);
            format!("{}, {}", aircraft.short_name, load.to_lowercase())
        }
        None => choice.aircraft.clone(),
    };
    let none = "No helicopter";
    let text = current.as_ref().map_or(none.into(), name);
    let choices = ComboBox::from_id_salt("helicopter")
        .width(200.0)
        .selected_text(text)
        .show_ui(ui, |ui| {
            ui.selectable_value(current, None, none);
            for (id, aircraft) in catalog.aircraft.iter().filter(|(_, a)| !a.airbase) {
                let named = aircraft.loadouts.iter().map(|l| Some((&l.name, &l.load)));
                for loadout in std::iter::once(None).chain(named) {
                    let choice = HelicopterDef {
                        aircraft: id.clone(),
                        loadout: loadout.map(|(name, _)| name.clone()),
                    };
                    let load = loadout.map_or(&aircraft.load, |(_, load)| load);
                    let text = format!("{} (+{} points)", name(&choice), aircraft.cost);
                    ui.selectable_value(current, Some(choice), text)
                        .on_hover_text(describe_load(load, catalog));
                }
            }
        });
    choices.response.on_hover_text(
        "It takes off when you give its group a place to patrol, finds submarines with a sonar \
         that it lowers into the water, and can attack far away from the ship",
    );
}

/// Which planes a side can call from an airbase, and how often. `limit` is the
/// number of points that are left, if they count.
pub fn choose_support(
    ui: &mut Ui,
    current: &mut Option<AirSupportDef>,
    side: Side,
    from: f32,
    limit: Option<u32>,
    catalog: &Catalog,
) {
    let Some(first) = taskforce::support_on_offer(catalog).next() else {
        return;
    };
    let mut support = current.take().unwrap_or(AirSupportDef {
        side,
        aircraft: first.clone(),
        loadout: None,
        sorties: 0,
        from,
    });
    let Some(aircraft) = catalog.aircraft.get(&support.aircraft) else {
        return;
    };
    ui.horizontal(|ui| {
        let cost = aircraft.cost;
        ui.label(format!("{} ({cost} each)", aircraft.short_name))
            .on_hover_text(
                "Comes from an airbase outside the map when you call it, and stays for hours. Its \
                 radar sees almost every ship, its buoys find submarines, and it attacks once you \
                 approve. Another one is only of use after the first was shot down or sent home",
            );
        let most = limit.map_or(limits::SORTIES, |left| support.sorties + left / cost.max(1));
        let less = ui.add_enabled(support.sorties > 0, egui::Button::new("−").small());
        support.sorties -= u32::from(less.clicked());
        ui.label(support.sorties.to_string());
        let has_room = support.sorties < most.min(limits::SORTIES);
        let more = ui.add_enabled(has_room, egui::Button::new("+").small());
        support.sorties += u32::from(more.clicked());
        if support.sorties == 0 {
            return;
        }
        let name = support.loadout.as_ref().unwrap_or(&aircraft.load_name);
        ComboBox::from_id_salt("support")
            .selected_text(name)
            .show_ui(ui, |ui| {
                let named = aircraft.loadouts.iter().map(|l| Some((&l.name, &l.load)));
                for loadout in std::iter::once(None).chain(named) {
                    let text = loadout.map_or(&aircraft.load_name, |(name, _)| name);
                    let load = loadout.map_or(&aircraft.load, |(_, load)| load);
                    let choice = loadout.map(|(name, _)| name.clone());
                    ui.selectable_value(&mut support.loadout, choice, text)
                        .on_hover_text(describe_load(load, catalog));
                }
            });
    });
    *current = (support.sorties > 0).then_some(support);
}

fn describe_load(load: &BTreeMap<String, u32>, catalog: &Catalog) -> String {
    let load = load.iter().map(|(id, count)| {
        let munition = catalog.arsenal.known_munition(id);
        format!("{count} {}", munition.map_or(id, |munition| &munition.name))
    });
    load.collect::<Vec<_>>().join("\n")
}

fn choose_loadout<'a>(
    ui: &mut Ui,
    current: &mut Option<String>,
    names: impl ExactSizeIterator<Item = &'a String>,
) {
    if names.len() == 0 {
        *current = None; // another type of ship had it
        return;
    }
    ui.horizontal(|ui| {
        ui.label("Loadout");
        ComboBox::from_id_salt("loadout")
            .selected_text(current.as_deref().unwrap_or("Standard"))
            .show_ui(ui, |ui| {
                ui.selectable_value(current, None, "Standard");
                for name in names {
                    ui.selectable_value(current, Some(name.clone()), name);
                }
            });
    });
}

fn side(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, side: &mut Side) {
    let name = |side| match side {
        Side::Ally => "Ally",
        Side::Enemy => "Enemy",
        Side::Neutral => "Neutral",
    };
    ComboBox::from_id_salt(id)
        .width(60.0)
        .selected_text(name(*side))
        .show_ui(ui, |ui| {
            for option in [Side::Ally, Side::Enemy, Side::Neutral] {
                ui.selectable_value(side, option, name(option));
            }
        });
}

/// What the player may choose and know before the battle.
fn forces(ui: &mut Ui, battle: &mut BattleDef, own_worth: u32, enemy_worth: u32) {
    let mut picking = battle.taskforce.is_some();
    ui.checkbox(&mut picking, "Player picks the task force")
        .on_hover_text("Otherwise it is up to the player to ask for it");
    if picking != battle.taskforce.is_some() {
        battle.taskforce = picking.then_some(TaskForceDef {
            points: own_worth.max(10),
            enemy_points: 0,
        });
    }
    if let Some(rules) = &mut battle.taskforce {
        ui.horizontal(|ui| {
            ui.label("Points");
            ui.add(DragValue::new(&mut rules.points).range(5..=300));
            let mut random = rules.enemy_points > 0;
            ui.checkbox(&mut random, "Random enemy");
            match (random, rules.enemy_points) {
                (false, _) => rules.enemy_points = 0,
                (true, 0) => rules.enemy_points = enemy_worth.max(10),
                _ => {}
            }
            if random {
                ui.add(DragValue::new(&mut rules.enemy_points).range(10..=240));
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label("Intelligence");
        ComboBox::from_id_salt("intel")
            .selected_text(battle.intel.name())
            .show_ui(ui, |ui| {
                for intel in Intel::ALL {
                    ui.selectable_value(&mut battle.intel, intel, intel.name())
                        .on_hover_text(intel.describe());
                }
            });
    });
}

/// The numbers and names in a goal.
fn edit_goal(ui: &mut Ui, goal: &mut Goal, zones: &[String], groups: &[String]) {
    let percent = |ui: &mut Ui, share: &mut f32| {
        let mut value = *share * 100.0;
        let field = DragValue::new(&mut value).range(1.0..=100.0).suffix("%");
        if ui.add(field.fixed_decimals(0)).changed() {
            *share = value / 100.0;
        }
    };
    let time = |ui: &mut Ui, minutes: &mut f32| {
        ui.add(DragValue::new(minutes).range(1.0..=1440.0).suffix(" min"));
    };
    let pick_zone = |ui: &mut Ui, zone: &mut String| {
        ComboBox::from_id_salt("zone")
            .selected_text(zone.as_str())
            .show_ui(ui, |ui| {
                for name in zones {
                    ui.selectable_value(zone, name.clone(), name);
                }
            });
    };
    let pick_group = |ui: &mut Ui, group: &mut Option<String>| {
        ComboBox::from_id_salt("group")
            .selected_text(group.as_deref().unwrap_or("All ships"))
            .show_ui(ui, |ui| {
                ui.selectable_value(group, None, "All ships");
                for name in groups {
                    ui.selectable_value(group, Some(name.clone()), name);
                }
            });
    };
    let pick_class = |ui: &mut Ui, only: &mut Option<ShipClass>| {
        let name = |only: Option<ShipClass>| only.map_or("Any type", |class| class.name(2));
        ComboBox::from_id_salt("class")
            .selected_text(name(*only))
            .show_ui(ui, |ui| {
                for option in std::iter::once(None).chain(ShipClass::ALL.map(Some)) {
                    ui.selectable_value(only, option, name(option));
                }
            });
    };
    match goal {
        Goal::Destroy { share, group, only } => {
            percent(ui, share);
            pick_group(ui, group);
            pick_class(ui, only);
        }
        Goal::Hold {
            zone,
            minutes,
            only,
        } => {
            pick_zone(ui, zone);
            time(ui, minutes);
            pick_class(ui, only);
        }
        Goal::Reach {
            zone,
            share,
            group,
            only,
        } => {
            percent(ui, share);
            pick_group(ui, group);
            pick_class(ui, only);
            pick_zone(ui, zone);
        }
        Goal::Survive { minutes } => time(ui, minutes),
        Goal::Innocents { count } => {
            ui.add(DragValue::new(count).range(1..=20));
            ui.label("neutral vessels sunk by the other side");
        }
    }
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
pub fn rounded(position: Vec2) -> [f32; 2] {
    position
        .round()
        .clamp(
            Vec2::splat(-limits::POSITION),
            Vec2::splat(limits::POSITION),
        )
        .to_array()
}
