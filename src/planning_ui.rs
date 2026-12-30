//! The window before a battle: what it is about, what is known about the enemy,
//! and which ships the player takes along. The rules are in `taskforce.rs`.

use std::time::{SystemTime, UNIX_EPOCH};

use egui::{Align2, ComboBox, DragValue, RichText, Ui};

use crate::combat::radar::{self, Weather};
use crate::combat::scenario::{BattleDef, Goal, GoalDef, Intel, TaskForceDef};
use crate::command::square_metres;
use crate::data::{
    AirSupportDef, Catalog, Conditions, GroupRole, Level, ShipClass, ShipDef, ShipPlacement, Side,
    limits,
};
use crate::dev_menu::{WARNING, choose_helicopter, choose_support, sea_name};
use crate::navigation::Seabed;
use crate::ship::Hull;
use crate::taskforce::{self, Pick, Picks, Report};
use crate::theme;
use crate::wind;

const WIDTH: f32 = 460.0;
/// What the standard way to load a ship is called.
const STANDARD: &str = "Standard";

pub struct Planning {
    /// The level that this is for.
    designed: Level,
    /// The same, with groups for submarines.
    level: Level,
    /// `None` to play with the ships that were placed in the level.
    rules: Option<TaskForceDef>,
    intel: Intel,
    picks: Picks,
    /// The planes that the player can call.
    support: Option<AirSupportDef>,
    enemy: Vec<ShipPlacement>,
    enemy_support: Option<AirSupportDef>,
    pub report: Report,
    /// `None` for those that the level was made with.
    conditions: Option<Conditions>,
    seed: u32,
}

/// What the player decided.
pub enum Start {
    /// Play the level that is already there.
    AsPlaced,
    /// Play this one instead.
    With(Box<Level>),
}

impl Planning {
    /// With the choices from last time, if it was for the same level.
    pub fn new(level: &Level, catalog: &Catalog, seabed: &Seabed, last: Option<Self>) -> Self {
        let battle = level.battle.clone().unwrap_or_default();
        let last = last.filter(|last| last.designed == *level);
        let conditions = last.as_ref().and_then(|last| last.conditions);
        let designed = level.clone();
        let level = &taskforce::with_submarine_groups(level, catalog);
        let (rules, intel, picks, support) = match last {
            Some(last) => (last.rules, last.intel, last.picks, last.support),
            None => {
                let picks = taskforce::as_placed(level, catalog);
                let mut support = level.air_support.iter();
                let support = support.find(|s| s.side == Side::Ally).cloned();
                (battle.taskforce, battle.intel, picks, support)
            }
        };
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        let mut planning = Self {
            designed,
            level: level.clone(),
            rules,
            intel,
            picks,
            support,
            enemy: Vec::new(),
            enemy_support: None,
            report: Report::default(),
            conditions,
            seed: time.map_or(1, |time| time.subsec_nanos()),
        };
        planning.scout(catalog, seabed);
        planning
    }

    pub fn is_for(&self, level: &Level) -> bool {
        self.designed == *level
    }

    /// Is the player choosing ships, instead of playing with those that are
    /// there?
    pub fn is_picking(&self) -> bool {
        self.rules.is_some()
    }

    /// Decide what the enemy has, and what is known about it.
    fn scout(&mut self, catalog: &Catalog, seabed: &Seabed) {
        let rules = self.rules.as_ref();
        self.enemy = taskforce::draw_enemy(&self.level, catalog, seabed, rules, self.seed);
        self.enemy_support = taskforce::draw_support(&self.level, catalog, rules, self.seed);
        self.report = taskforce::report(&self.level, catalog, &self.enemy, self.intel, self.seed);
        let has_planes = self.enemy_support.is_some();
        let line = match self.intel {
            Intel::Good | Intel::Exact if has_planes => "They can call a patrol plane",
            Intel::Rough if has_planes => "There may be patrol planes",
            _ => return,
        };
        self.report.lines.push(line.into());
    }

    /// Returns what to play once the player is ready.
    pub fn show(
        &mut self,
        context: &egui::Context,
        battle: &BattleDef,
        catalog: &Catalog,
        seabed: &Seabed,
    ) -> Option<Start> {
        let mut start = None;
        let height = context.content_rect().height() - 120.0;
        egui::Window::new(&self.level.name)
            .id(egui::Id::unique("briefing"))
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .auto_sized()
            .collapsible(false)
            .show(context, |ui| {
                ui.set_width(WIDTH);
                let scroll = egui::ScrollArea::vertical().max_height(height.max(200.0));
                scroll.show(ui, |ui| {
                    goals(ui, battle, &self.level);
                    ui.separator();
                    self.show_conditions(ui);
                    ui.separator();
                    self.show_intel(ui, catalog, seabed);
                    ui.separator();
                    self.show_forces(ui, catalog, seabed);
                });
                ui.separator();
                let problem = self.problem(catalog);
                if let Some(problem) = &problem {
                    ui.colored_label(WARNING, problem);
                }
                ui.add_enabled_ui(problem.is_none(), |ui| {
                    let begin = RichText::new("Begin").heading().color(egui::Color32::WHITE);
                    let begin = egui::Button::new(begin).fill(theme::GO);
                    if ui.add_sized([ui.available_width(), 32.0], begin).clicked() {
                        start = Some(self.start(catalog, seabed));
                    }
                });
            });
        start
    }

    fn start(&self, catalog: &Catalog, seabed: &Seabed) -> Start {
        let level = &self.level;
        let picked = self.is_picking().then(|| {
            let support = self.support.iter().chain(&self.enemy_support);
            let support: Vec<_> = support.cloned().collect();
            taskforce::deploy(level, catalog, seabed, &self.picks, &self.enemy, &support)
        });
        let disguised = taskforce::disguise(picked.as_ref().unwrap_or(level), self.seed);
        let mut ready = disguised.or(picked);
        if let Some(conditions) = self.conditions {
            conditions.apply(ready.get_or_insert_with(|| self.designed.clone()));
        }
        match ready {
            Some(ready) => Start::With(Box::new(ready)),
            None => Start::AsPlaced,
        }
    }

    /// The time of day and the weather.
    fn show_conditions(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.strong("Conditions");
            ui.selectable_value(&mut self.conditions, None, "As planned")
                .on_hover_text("The weather that this battle was made with");
            for conditions in Conditions::ALL {
                ui.selectable_value(&mut self.conditions, Some(conditions), conditions.name())
                    .on_hover_text(conditions.describe());
            }
        });
        let mut level = Level {
            sea_state: self.level.sea_state,
            weather: self.level.weather.clone(),
            ..Level::default()
        };
        if let Some(conditions) = self.conditions {
            conditions.apply(&mut level);
        }
        ui.label(format!("   {}", forecast(&level)));
    }

    /// Of everything that the player takes along.
    fn cost(&self, catalog: &Catalog) -> u32 {
        let planes = self.support.iter();
        let planes = planes.map(|support| taskforce::support_cost(support, catalog));
        taskforce::cost(&self.picks, catalog) + planes.sum::<u32>()
    }

    /// Why the battle can't begin.
    fn problem(&self, catalog: &Catalog) -> Option<String> {
        let rules = self.rules.as_ref()?;
        let cost = self.cost(catalog);
        let count: usize = self.picks.iter().map(Vec::len).sum();
        if cost > rules.points {
            Some(format!("{} points too many", cost - rules.points))
        } else if count == 0 {
            Some("Take at least one ship".into())
        } else {
            None
        }
    }

    fn show_intel(&mut self, ui: &mut Ui, catalog: &Catalog, seabed: &Seabed) {
        let before = self.intel;
        ui.horizontal(|ui| {
            ui.strong("Intelligence");
            ComboBox::from_id_salt("intel")
                .selected_text(self.intel.name())
                .show_ui(ui, |ui| {
                    for intel in Intel::ALL {
                        ui.selectable_value(&mut self.intel, intel, intel.name())
                            .on_hover_text(intel.describe());
                    }
                });
        });
        if self.intel != before {
            self.scout(catalog, seabed);
        }
        for line in &self.report.lines {
            ui.label(format!("   {line}"));
        }
        if !self.report.areas.is_empty() {
            ui.weak("   Circles on the radar show where they were last seen");
        }
    }

    fn show_forces(&mut self, ui: &mut Ui, catalog: &Catalog, seabed: &Seabed) {
        let before = self.rules.clone();
        ui.horizontal(|ui| {
            ui.strong("Task force");
            let mut own = self.is_picking();
            ui.selectable_value(&mut own, false, "As planned")
                .on_hover_text("The ships that this battle was made with");
            ui.selectable_value(&mut own, true, "My own")
                .on_hover_text("Choose the warships yourself");
            if own != self.is_picking() {
                let designed = self.level.battle.as_ref();
                let designed = designed.and_then(|battle| battle.taskforce.clone());
                let usual = || TaskForceDef {
                    points: taskforce::worth(&self.level, catalog, Side::Ally),
                    enemy_points: 0,
                };
                self.rules = own.then(|| designed.unwrap_or_else(usual));
            }
        });
        if self.rules.is_some() {
            self.show_points(ui, catalog);
            ui.add_space(4.0);
            ui.strong("From the airbase");
            let from = taskforce::airbase_direction(&self.level, Side::Ally);
            let points = self.rules.as_ref().map_or(0, |rules| rules.points);
            let left = Some(points.saturating_sub(self.cost(catalog)));
            choose_support(ui, &mut self.support, Side::Ally, from, left, catalog);
            for group in 0..self.level.groups.len() {
                let known = &self.level.groups[group];
                if known.side == Side::Ally && known.role == GroupRole::Merchant {
                    ui.label(format!("   {}", self.describe_group(group, catalog)));
                } else if known.side == Side::Ally {
                    ui.push_id(group, |ui| self.show_group(ui, group, catalog));
                }
            }
        } else {
            for (index, group) in self.level.groups.iter().enumerate() {
                let is_empty = self
                    .level
                    .ships
                    .iter()
                    .all(|s| s.group.as_ref() != Some(&group.name));
                if group.side == Side::Ally && !is_empty {
                    ui.label(format!("   {}", self.describe_group(index, catalog)));
                }
            }
            let mut planes = self.level.air_support.iter();
            if let Some(support) = planes.find(|support| support.side == Side::Ally) {
                let name = catalog.aircraft.get(&support.aircraft);
                let name = name.map_or(&support.aircraft, |a| &a.short_name);
                let count = support.sorties;
                let load = support.loadout.as_ref();
                let load = load.map_or(String::new(), |load| format!(", {load}"));
                ui.label(format!("   From an airbase: {count} {name}{load}"));
            }
        }
        if self.rules != before {
            self.scout(catalog, seabed);
        }
    }

    /// "Alpha: 2 warships, 1 supply ship"
    fn describe_group(&self, group: usize, catalog: &Catalog) -> String {
        let ships = ShipClass::ALL.into_iter().filter_map(|class| {
            let count = self.level_ships(group, class, catalog);
            (count > 0).then(|| format!("{count} {}", class.name(count)))
        });
        let ships: Vec<String> = ships.collect();
        format!("{}: {}", self.level.groups[group].name, ships.join(", "))
    }

    fn level_ships(&self, group: usize, class: ShipClass, catalog: &Catalog) -> usize {
        let name = &self.level.groups[group].name;
        let ships = self.level.ships.iter();
        ships
            .filter(|ship| ship.group.as_ref() == Some(name))
            .filter_map(|ship| catalog.ships.get(&ship.ship))
            .filter(|ship| ship.class == class)
            .count()
    }

    /// How much both sides can spend.
    fn show_points(&mut self, ui: &mut Ui, catalog: &Catalog) {
        let cost = self.cost(catalog);
        let usual = taskforce::worth(&self.level, catalog, Side::Enemy);
        let Some(rules) = &mut self.rules else {
            return;
        };
        ui.horizontal(|ui| {
            ui.label("Your points");
            ui.add(DragValue::new(&mut rules.points).range(5..=300));
            if !taskforce::has_enemy_navy(&self.level) {
                return;
            }
            ui.separator();
            ui.label("Enemy");
            let mut random = rules.enemy_points > 0;
            let hint = "The enemy gets the ships that this battle was made with";
            ui.selectable_value(&mut random, false, "As planned")
                .on_hover_text(hint);
            let hint = "Its ships, weapons and starting place are drawn anew each time";
            ui.selectable_value(&mut random, true, "Random")
                .on_hover_text(hint);
            match (random, rules.enemy_points) {
                (false, _) => rules.enemy_points = 0,
                (true, 0) => rules.enemy_points = usual.max(10),
                _ => {}
            }
            if random {
                let points = DragValue::new(&mut rules.enemy_points).range(10..=240);
                ui.add(points.suffix(" points"));
            }
        });
        let share = cost as f32 / rules.points.max(1) as f32;
        let bar = egui::ProgressBar::new(share.min(1.0))
            .desired_height(16.0)
            .text(format!("{cost} of {} points used", rules.points));
        ui.add(bar);
    }

    fn show_group(&mut self, ui: &mut Ui, group: usize, catalog: &Catalog) {
        let supplies = self.level_ships(group, ShipClass::Supply, catalog);
        let total: usize = self.picks.iter().map(Vec::len).sum();
        let left = self.rules.as_ref().map_or(0, |rules| rules.points);
        let left = left.saturating_sub(self.cost(catalog));
        ui.add_space(4.0);
        ui.label(RichText::new(&self.level.groups[group].name).strong());
        if supplies > 0 {
            let class = ShipClass::Supply.name(supplies);
            ui.weak(format!("   {supplies} {class}, given by the mission"));
        }
        let picks = &mut self.picks[group];
        let mut remove = None;
        for (index, pick) in picks.iter_mut().enumerate() {
            let Some(ship) = catalog.ships.get(&pick.ship) else {
                continue;
            };
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    if ui.small_button("×").on_hover_text("Leave it").clicked() {
                        remove = Some(index);
                    }
                    ui.label(format!("{} ({} points)", ship.name, ship.cost));
                    choose_loadout(ui, pick, ship, catalog);
                });
                if ship.flight_deck.is_some() {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        choose_helicopter(ui, &mut pick.helicopter, &pick.ship, catalog);
                    });
                }
            });
        }
        if let Some(index) = remove {
            picks.remove(index);
        }
        let room = total + self.enemy.len() + 8 < limits::SHIPS;
        let below = taskforce::is_for_submarines(&self.level, catalog, group);
        ui.horizontal_wrapped(|ui| {
            for (id, ship) in &catalog.ships {
                if !ship.class.is_combatant() || ship.dive.is_some() != below {
                    continue;
                }
                let text = format!("+ {} ({})", ship.name, ship.cost);
                let affordable = room && ship.cost <= left;
                let add = ui.add_enabled(affordable, egui::Button::new(text));
                if add.on_hover_ui(|ui| describe_ship(ui, ship)).clicked() {
                    picks.push(Pick {
                        ship: id.clone(),
                        loadout: None,
                        helicopter: None,
                    });
                }
            }
        });
    }
}

/// "Night, wind SW 14 knots, slight sea, rain"
fn forecast(level: &Level) -> String {
    let weather = &level.weather;
    let time = match weather.sun_elevation {
        ..-6.0 => "Night",
        -6.0..0.0 => "Twilight",
        0.0..8.0 => "Low sun",
        _ => "Daylight",
    };
    let wind = wind::describe(weather.wind(level.sea_state).mean);
    let sea = sea_name(level.sea_state);
    let mut text = format!("{time}, wind {wind}, {sea} sea");
    if weather.rain > 0.0 {
        text += if weather.rain < 0.4 {
            ", light rain"
        } else {
            ", heavy rain"
        };
    }
    if weather.lightning > 0.0 {
        text += ", lightning";
    }
    text
}

fn goals(ui: &mut Ui, battle: &BattleDef, level: &Level) {
    let only_raiders = !taskforce::has_enemy_navy(level);
    ui.label(&battle.briefing);
    ui.add_space(6.0);
    for (side, title) in [
        (Side::Ally, "You win if you"),
        (Side::Enemy, "The enemy wins if it can"),
    ] {
        let is_about_innocents = |goal: &&GoalDef| matches!(goal.goal, Goal::Innocents { .. });
        let (innocents, goals): (Vec<_>, Vec<_>) = battle
            .goals
            .iter()
            .filter(|goal| goal.side == side)
            .partition(is_about_innocents);
        ui.strong(title);
        for goal in goals {
            let text = match goal.goal {
                Goal::Destroy { .. } if only_raiders && side == Side::Ally => {
                    "Put every raider out of action".into()
                }
                _ => goal.describe(),
            };
            ui.label(format!("   {text}"));
        }
        for goal in innocents {
            ui.strong("The battle also ends if");
            ui.label(format!("   {}", goal.describe()));
        }
    }
    egui::CollapsingHeader::new("How to fight").show(ui, |ui| {
        ui.weak(
            "Click a group to command it. An active radar finds ships up to the horizon, but \
             can be heard from much further away. When missiles come in, an alarm sounds and you \
             decide: prepare an intercept, or wait and save the interceptors. Your ships ask \
             before they fire missiles; only CIWS, chaff and flares are used without asking. A \
             chaff screen hides a group from radar for ten minutes, which is enough to break off.",
        );
        ui.add_space(4.0);
        ui.weak(
            "Submarines can't be seen while they are deep. Keep yours slow and quiet, follow a \
             contact by sonar until you know where it is, get within about 15 km and fire \
             torpedoes. To find those of the enemy, let your ships take out their towed sonars \
             and go slowly.",
        );
        ui.add_space(4.0);
        ui.weak(
            "Ships with a flight deck can take a helicopter along. Press Patrol and click the map: \
             it dips its sonar to find submarines and looks behind hills and the horizon. It can \
             drop torpedoes or fire missiles at ships, once you approve. It dodges missiles \
             and has some chaff and flares, but keep it away from warships.",
        );
        ui.add_space(4.0);
        ui.weak(
            "Buy a patrol plane, and call it in from the orders of any group. It arrives within \
             minutes, stays for about four hours, and is a group of its own: double click it to fly \
             along. Its radar sees almost every ship and tells which type it is, and its buoys \
             listen for submarines. It attacks once you approve. Everybody hears its radar, and \
             the missiles of warships reach it easily.",
        );
        ui.add_space(4.0);
        ui.weak(
            "Too much to do at once? Set a group to automatic: it defends itself without asking, \
             proposes targets, and still asks before it attacks.",
        );
    });
}

/// What helps to choose between ships.
fn describe_ship(ui: &mut Ui, ship: &ShipDef) {
    let hull = Hull::new(ship);
    let calm = Weather::new(0.0, 0.0, 0.0);
    let distance = radar::found_from(&hull, calm) / 1000.0;
    ui.label(format!(
        "{:.0} knots, {:.0} tonnes",
        ship.max_speed, ship.displacement
    ));
    if ship.dive.is_none() {
        ui.label(format!("Radar cross section {}", square_metres(hull.echo)));
        ui.label(format!("Other warships find it from {distance:.0} km"));
    }
}

/// Which weapons the ship takes, with what that means for its missiles.
fn choose_loadout(ui: &mut Ui, pick: &mut Pick, ship: &ShipDef, catalog: &Catalog) {
    if ship.loadouts.is_empty() {
        return;
    }
    let stores = |loadout: Option<&str>| {
        let equipment = catalog.arsenal.equip(ship, loadout).unwrap_or_default();
        let stores = equipment.stores().into_iter();
        let stores = stores.map(|(munition, count)| format!("{count} {}", munition.name));
        stores.collect::<Vec<_>>().join("\n")
    };
    ComboBox::from_id_salt("loadout")
        .selected_text(pick.loadout.as_deref().unwrap_or(STANDARD))
        .show_ui(ui, |ui| {
            let named = ship.loadouts.iter().map(|loadout| Some(&loadout.name));
            for loadout in std::iter::once(None).chain(named) {
                let name = loadout.map_or(STANDARD, |name| name);
                ui.selectable_value(&mut pick.loadout, loadout.cloned(), name)
                    .on_hover_ui(|ui| {
                        ui.label(stores(loadout.map(String::as_str)));
                    });
            }
        })
        .response
        .on_hover_ui(|ui| {
            ui.label(stores(pick.loadout.as_deref()));
        });
}
