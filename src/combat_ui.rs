//! What the player sees and decides during a battle: briefing, goals, requests
//! to fire, contacts in the world and the result.

use std::collections::HashMap;

use egui::{Align2, Color32, ComboBox, DragValue, RichText, Stroke, Ui};
use glam::Vec2;

use crate::combat::fire_control::{Plan, Purpose, Request};
use crate::combat::scenario::Scenario;
use crate::combat::sensors::{Contact, Source};
use crate::command::Command;
use crate::data::{Catalog, Level, ShipClass, Side};
use crate::dev_menu::{Change, WARNING};
use crate::events::GameEvent;
use crate::planning_ui::{Planning, Start};
use crate::radar_ui::RadarScope;
use crate::scene::Scene;
use crate::world_ui::{ENEMY_COLOR, OWN_COLOR, SELECTED_COLOR, Viewport};

const REQUEST_WIDTH: f32 = 380.0;
const SPEEDS: [f32; 4] = [1.0, 5.0, 10.0, 20.0];

pub struct BattleUi {
    radar: RadarScope,
    /// What the player wants instead of the recommendation: munition and count,
    /// by request.
    choices: HashMap<u32, (String, u32)>,
    /// Open until the battle begins.
    planning: Option<Planning>,
    /// The choices of the battle that is going on, to offer them again.
    planned: Option<Planning>,
    result: Option<Side>,
}

/// What the app has to do after the player decided something.
#[derive(Default)]
pub enum Decision {
    #[default]
    None,
    Edited(Change),
    /// Play this level, made from the one that is open.
    Deploy(Box<Level>),
    /// Start from the beginning.
    Again,
}

impl BattleUi {
    pub fn new() -> Self {
        Self {
            radar: RadarScope::new(),
            choices: HashMap::new(),
            planning: None,
            planned: None,
            result: None,
        }
    }

    /// A level was opened. The battle waits until the briefing has been read.
    pub fn open(&mut self, level: &Level, catalog: &Catalog, scene: &mut Scene) {
        self.planning = None;
        if scene.fleet.has_enemies() {
            let last = self.planned.take();
            self.planning = Some(Planning::new(level, catalog, &scene.seabed, last));
        }
        scene.paused = self.planning.is_some();
        scene.time_scale = 1.0;
    }

    /// The picked ships are in place.
    pub fn begin(&mut self, planning: Option<Planning>, scene: &mut Scene) {
        self.planning = None;
        self.planned = planning;
        scene.paused = false;
    }

    pub fn take_planning(&mut self) -> Option<Planning> {
        self.planning.take()
    }

    /// Are the ships still being chosen? The ones in the scene don't count then.
    pub fn is_picking(&self) -> bool {
        self.planning.as_ref().is_some_and(Planning::is_picking)
    }

    pub fn on_event(&mut self, event: &GameEvent) {
        match event {
            GameEvent::SceneLoaded => {
                self.radar.reset();
                self.choices.clear();
                self.result = None;
            }
            GameEvent::BattleOver { winner } => self.result = Some(*winner),
            _ => {}
        }
    }

    pub fn show(
        &mut self,
        context: &egui::Context,
        level: &mut Level,
        catalog: &Catalog,
        scene: &mut Scene,
        command: &mut Command,
    ) -> Decision {
        if !scene.fleet.has_enemies() {
            return Decision::None;
        }
        // The level may have been edited behind the window.
        if self.planning.as_ref().is_some_and(|p| !p.is_for(level)) {
            self.planning = Some(Planning::new(level, catalog, &scene.seabed, None));
        }
        let before = level.clone();
        let planning = self.planning.as_ref().or(self.planned.as_ref());
        let areas = planning.map_or(&[][..], |planning| &planning.report.areas);
        if self.planning.is_some() {
            self.radar.cover(areas, scene, command);
        }
        self.radar.show(context, level, scene, command, areas);
        if let Some(planning) = &mut self.planning {
            let battle = &scene.battle.scenario.battle;
            match planning.show(context, battle, catalog, &scene.seabed) {
                Some(Start::With(level)) => return Decision::Deploy(level),
                Some(Start::AsPlaced) => {
                    let planning = self.planning.take();
                    self.begin(planning, scene);
                }
                None => {}
            }
        } else {
            let bottom = status_bar(context, scene);
            self.show_requests(context, bottom + 8.0, scene, command);
        }
        if self.show_result(context, scene) {
            return Decision::Again;
        }
        Decision::Edited(Change::between(&before, level))
    }

    /// Everything that the ships want permission for.
    fn show_requests(
        &mut self,
        context: &egui::Context,
        top: f32,
        scene: &mut Scene,
        command: &mut Command,
    ) {
        let requests = &scene.battle.fire.requests;
        self.choices
            .retain(|id, _| requests.iter().any(|request| request.id == *id));
        let mut own: Vec<Request> = requests
            .iter()
            .filter(|request| request.side == Side::Ally)
            .cloned()
            .collect();
        if own.is_empty() {
            return;
        }
        // Incoming missiles can't wait.
        own.sort_by(|a, b| {
            let urgency = |r: &Request| r.time_left.unwrap_or(f32::MAX);
            urgency(a).total_cmp(&urgency(b))
        });
        let height = context.content_rect().height() * 0.6;
        egui::Window::new("Permission to fire?")
            .anchor(Align2::CENTER_TOP, [0.0, top])
            .resizable(false)
            .collapsible(false)
            .auto_sized()
            .show(context, |ui| {
                ui.set_width(REQUEST_WIDTH);
                let scroll = egui::ScrollArea::vertical().max_height(height);
                scroll.show(ui, |ui| {
                    for (i, request) in own.iter().enumerate() {
                        if i > 0 {
                            ui.separator();
                        }
                        ui.push_id(request.id, |ui| {
                            self.show_request(ui, request, scene, command);
                        });
                    }
                });
            });
    }

    fn show_request(
        &mut self,
        ui: &mut Ui,
        request: &Request,
        scene: &mut Scene,
        command: &mut Command,
    ) {
        let Some(group) = scene.fleet.groups.get(request.group) else {
            return;
        };
        let threats = match &request.purpose {
            Purpose::Attack { contact } => {
                let picture = scene.battle.picture(Side::Ally);
                let place = picture.contact(*contact).map(|contact| {
                    let center = scene.fleet.center(request.group).unwrap_or_default();
                    describe_way(contact.position - center)
                });
                let place = place.unwrap_or_default();
                let text = format!("{}: attack contact {contact}, {place}", group.name);
                ui.strong(text);
                None
            }
            Purpose::Defence { threats } => {
                let count = threats.len();
                let missiles = if count == 1 { "missile" } else { "missiles" };
                let text = format!("{}: {count} {missiles} incoming!", group.name);
                ui.colored_label(WARNING, RichText::new(text).strong());
                let left = request.time_left.unwrap_or(0.0);
                ui.colored_label(WARNING, format!("{left:.0} seconds to impact"));
                Some(count as u32)
            }
        };

        let recommended = &request.options[0];
        let choice = self.choices.get(&request.id).cloned();
        let (mut id, mut count) =
            choice.unwrap_or((recommended.munition.id.clone(), recommended.count));
        let mut plans = request.options.iter();
        if plans.all(|plan| plan.munition.id != id) {
            // Not possible any more, perhaps because the target came too close.
            (id, count) = (recommended.munition.id.clone(), recommended.count);
            self.choices.remove(&request.id);
        }
        let before = (id.clone(), count);
        for (i, plan) in request.options.iter().enumerate() {
            let mut text = describe_plan(plan, threats);
            if i == 0 {
                text += "  (recommended)";
            }
            let chosen = plan.munition.id == id && plan.count == count;
            if ui.radio(chosen, text).clicked() {
                (id, count) = (plan.munition.id.clone(), plan.count);
            }
        }

        let store = |id: &str| -> u32 {
            let members = group.members.iter();
            members
                .map(|&ship| scene.fleet.ships[ship].equipment.rounds(id))
                .sum()
        };
        ui.horizontal(|ui| {
            ui.label("Fire");
            let most = store(&id).max(1);
            count = count.clamp(1, most);
            ui.add(DragValue::new(&mut count).range(1..=most).speed(0.1));
            let plan = request.options.iter().find(|plan| plan.munition.id == id);
            let name = plan.map_or("", |plan| &plan.munition.name);
            ComboBox::from_id_salt("munition")
                .selected_text(name)
                .show_ui(ui, |ui| {
                    let mut listed: Vec<&str> = Vec::new();
                    for plan in &request.options {
                        let munition = &plan.munition;
                        if listed.contains(&munition.id.as_str()) {
                            continue;
                        }
                        listed.push(&munition.id);
                        let text = format!("{} ({} left)", munition.name, store(&munition.id));
                        ui.selectable_value(&mut id, munition.id.clone(), text);
                    }
                });
            if threats.is_some() {
                ui.label("at each missile");
            }
        });
        if (&id, count) != (&before.0, before.1) {
            self.choices.insert(request.id, (id.clone(), count));
        }

        ui.horizontal(|ui| {
            let size = [REQUEST_WIDTH * 0.5 - 6.0, 28.0];
            let approve = egui::Button::new(RichText::new("Approve").strong())
                .fill(Color32::from_rgb(30, 90, 50));
            if ui.add_sized(size, approve).clicked()
                && let Some(plan) = request.options.iter().find(|p| p.munition.id == id)
            {
                let plan = Plan {
                    munition: plan.munition.clone(),
                    count,
                };
                let scene = &mut *scene;
                let answer = scene.battle.approve(request.id, &plan, &mut scene.fleet);
                if let Some(answer) = answer {
                    command.tell(answer);
                }
            }
            let hint = match request.purpose {
                Purpose::Attack { .. } => "Call off the attack",
                Purpose::Defence { .. } => "Leave these missiles to CIWS",
            };
            let decline = ui.add_sized(size, egui::Button::new("Decline"));
            if decline.on_hover_text(hint).clicked() {
                scene.battle.fire.refuse(request.id, &mut scene.fleet);
            }
        });
    }

    /// Returns true if the player wants to play again.
    fn show_result(&mut self, context: &egui::Context, scene: &Scene) -> bool {
        let Some(winner) = self.result else {
            return false;
        };
        let mut again = false;
        let title = match winner {
            Side::Ally => "Victory",
            Side::Enemy => "Defeat",
        };
        egui::Window::new(title)
            .id(egui::Id::unique("result"))
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .resizable(false)
            .collapsible(false)
            .show(context, |ui| {
                let scenario = &scene.battle.scenario;
                let decisive = scenario.battle.goals.iter().zip(&scenario.progress);
                let decisive = decisive
                    .filter(|(goal, progress)| goal.side == winner && **progress >= 0.999)
                    .map(|(goal, _)| goal.goal.describe())
                    .next();
                if let Some(goal) = decisive {
                    ui.strong(goal);
                }
                ui.label(format!("Decided after {}", clock(scenario.time)));
                for (side, name) in [(Side::Ally, "Your"), (Side::Enemy, "Enemy")] {
                    let losses = scenario.losses(side, &scene.fleet) * 100.0;
                    ui.label(format!("{name} losses: {losses:.0}%"));
                }
                ui.horizontal(|ui| {
                    if ui.button("Keep watching").clicked() {
                        self.result = None;
                    }
                    again = ui.button("Play again").clicked();
                });
            });
        again
    }
}

/// Time and goals at the top. Returns where it ends.
fn status_bar(context: &egui::Context, scene: &mut Scene) -> f32 {
    let area = egui::Area::new(egui::Id::unique("battle status"))
        .anchor(Align2::CENTER_TOP, [0.0, 8.0])
        .show(context, |ui| {
            egui::Frame::window(ui.style()).show(ui, |ui| {
                ui.set_width(REQUEST_WIDTH);
                ui.horizontal(|ui| {
                    ui.strong(clock(scene.battle.scenario.time));
                    ui.selectable_value(&mut scene.paused, true, "Pause");
                    for speed in SPEEDS {
                        let chosen = !scene.paused && scene.time_scale == speed;
                        if ui.selectable_label(chosen, format!("{speed}×")).clicked() {
                            scene.time_scale = speed;
                            scene.paused = false;
                        }
                    }
                    ui.checkbox(&mut scene.pause_on_alert, "Pause on attack")
                        .on_hover_text(
                            "Stops the clock when missiles come in. Otherwise it only \
                             slows down to normal speed.",
                        );
                });
                show_goals(ui, &scene.battle.scenario);
            });
        });
    area.response.rect.bottom()
}

fn show_goals(ui: &mut Ui, scenario: &Scenario) {
    for (goal, progress) in scenario.battle.goals.iter().zip(&scenario.progress) {
        let (who, color) = match goal.side {
            Side::Ally => ("You", OWN_COLOR),
            Side::Enemy => ("Enemy", ENEMY_COLOR),
        };
        let text = format!("{who}: {}", goal.goal.describe());
        let text = RichText::new(text).size(12.0).color(Color32::WHITE);
        let bar = egui::ProgressBar::new(*progress)
            .desired_height(16.0)
            .fill(color.gamma_multiply(0.45))
            .text(text);
        ui.add(bar);
    }
}

/// Marks in the world for contacts, zones and incoming missiles.
pub fn draw_marks(
    painter: &egui::Painter,
    view: &Viewport,
    scene: &Scene,
    selected: Option<u32>,
    from: Option<Vec2>,
) {
    for zone in &scene.battle.scenario.battle.zones {
        let stroke = Stroke::new(1.5, SELECTED_COLOR.gamma_multiply(0.8));
        view.circle(painter, zone.position.into(), zone.radius, stroke);
        let place = Vec2::from(zone.position).extend(0.0);
        if let Some(at) = view.to_screen(glam::Vec3::new(place.x, 60.0, place.y)) {
            view.text(painter, at, &zone.name, SELECTED_COLOR);
        }
    }

    let mut taken: Vec<egui::Rect> = Vec::new();
    for contact in &scene.battle.picture(Side::Ally).contacts {
        let is_selected = selected == Some(contact.id);
        let color = if is_selected {
            SELECTED_COLOR
        } else {
            ENEMY_COLOR
        };
        if contact.error > 300.0 && is_selected {
            let stroke = Stroke::new(1.0, color.gamma_multiply(0.7));
            view.circle(painter, contact.position, contact.error, stroke);
        }
        let Some(at) = view.mark(contact.position) else {
            continue;
        };
        let corners = [(0.0, -7.0), (7.0, 0.0), (0.0, 7.0), (-7.0, 0.0)];
        let corners = corners.map(|(x, y)| at + egui::vec2(x, y)).to_vec();
        painter.add(egui::Shape::closed_line(corners, Stroke::new(1.5, color)));
        let mut text = format!("{} {}", kind(contact), contact.id);
        if let Some(from) = from {
            text += &format!("  {:.0} km", contact.position.distance(from) / 1000.0);
        }
        // Stack the names of ships that are close to each other.
        let galley = painter.layout_no_wrap(text, egui::FontId::proportional(13.0), color);
        let corner = at + egui::vec2(-galley.size().x * 0.5, -12.0 - galley.size().y);
        let mut place = egui::Rect::from_min_size(corner, galley.size()).expand(2.0);
        while let Some(other) = taken.iter().find(|other| other.intersects(place)) {
            place = place.translate(egui::vec2(0.0, other.top() - place.bottom() - 1.0));
        }
        painter.rect_filled(place, 3.0, Color32::from_black_alpha(150));
        painter.galley(place.min + egui::vec2(2.0, 2.0), galley, color);
        taken.push(place);
    }

    for missile in &scene.battle.projectiles.flying {
        let coming = missile.side == Side::Enemy && missile.is_attack();
        if coming
            && missile.is_noticed_by(Side::Ally)
            && let Some(at) = view.to_screen(missile.position)
        {
            painter.circle_stroke(at, 8.0, Stroke::new(1.5, WARNING));
        }
    }
}

/// For lists: how far, which way and how well it is known.
pub fn describe_contact(contact: &Contact, from: Vec2) -> String {
    let way = describe_way(contact.position - from);
    let how = match contact.source {
        _ if contact.age > 30.0 => format!("{:.0} min ago", (contact.age / 60.0).ceil()),
        Source::Passive => "heard".into(),
        Source::Visual => "in sight".into(),
        Source::Radar => "on radar".into(),
    };
    let kind = match contact.class {
        Some(class) => format!("{}, ", class.name(1)),
        None => String::new(),
    };
    format!("{}: {kind}{way}, {how}", contact.id)
}

/// What to call it in the world.
fn kind(contact: &Contact) -> &'static str {
    match contact.class {
        Some(ShipClass::Supply) => "Supply ship",
        Some(ShipClass::Warship) => "Warship",
        None => "Contact",
    }
}

fn describe_way(way: Vec2) -> String {
    let heading = way.x.atan2(-way.y).to_degrees().rem_euclid(360.0);
    format!("{:.0} km at {heading:03.0}°", way.length() / 1000.0)
}

fn describe_plan(plan: &Plan, threats: Option<u32>) -> String {
    let Plan { munition, count } = plan;
    match threats {
        Some(threats) => format!(
            "{count} {} at each missile, {} in total",
            munition.name,
            count * threats
        ),
        None => format!("{count} {}", munition.name),
    }
}

fn clock(seconds: f32) -> String {
    let seconds = seconds as u32;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    format!("{hours}:{minutes:02}:{:02}", seconds % 60)
}
