//! What the player sees and decides during a battle: briefing, goals, requests
//! to fire, contacts in the world and the result.

use std::collections::HashMap;

use egui::{
    Align, Align2, Color32, ComboBox, DragValue, Id, LayerId, Layout, Order, Pos2, Rect, RichText,
    Stroke, Ui, pos2, vec2,
};
use glam::Vec2;

use crate::combat::fire_control::{Alert, Answer, Carrier, Plan, Purpose, Request};
use crate::combat::projectiles::Projectile;
use crate::combat::radar;
use crate::combat::scenario::{Goal, Scenario};
use crate::combat::sensors::{Contact, INSPECTION_RANGE, Source, Standing};
use crate::combat::weapons::Role;
use crate::command::{Command, PANEL_WIDTH};
use crate::data::{Catalog, Level, ShipClass, Side};
use crate::dev_menu::{Change, WARNING};
use crate::events::GameEvent;
use crate::planning_ui::{Planning, Start};
use crate::radar_ui::{self, RadarScope};
use crate::scene::Scene;
use crate::ship::Ship;
use crate::theme;
use crate::world_ui::{
    ENEMY_COLOR, HARMLESS_COLOR, MERCHANT_COLOR, OWN_COLOR, SELECTED_COLOR, UNKNOWN_COLOR, Viewport,
};

const REQUEST_WIDTH: f32 = 380.0;
/// With the frame around it. The time is just as wide.
const BLOCK: f32 = REQUEST_WIDTH + 20.0;
/// Between the panels and the edge of the window, and between two panels.
const MARGIN: f32 = 12.0;
const STATUS: &str = "battle status";
const GOALS: &str = "goals";
const REQUESTS: &str = "requests";
/// For the switch that stops the clock in an attack.
const AUTO_PAUSE: f32 = 100.0;
const SPEEDS: [f32; 4] = [1.0, 5.0, 10.0, 20.0];

pub struct BattleUi {
    radar: RadarScope,
    /// What the player wants instead of the recommendation: munition and count,
    /// by request.
    choices: HashMap<u32, Plan>,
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
    /// Leave the level.
    Home,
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

    /// Skip the briefing, because the level is being built. The clock stands still.
    pub fn edit(&mut self, scene: &mut Scene) {
        self.planning = None;
        scene.paused = true;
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

    /// Is the briefing still open?
    pub fn is_planning(&self) -> bool {
        self.planning.is_some()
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
            let places = Places::new(context.content_rect(), radar_ui::right(scene));
            status_bar(context, places.status, scene);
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
            let places = Places::new(context.content_rect(), radar_ui::right(scene));
            let status = status_bar(context, places.status, scene);
            show_goals(context, &scene.battle.scenario);
            let top = show_warning(context, MARGIN, scene);
            let corner = places
                .requests
                .unwrap_or(status.left_top() - vec2(0.0, 8.0));
            self.show_requests(context, corner, top, scene, command);
        }
        match self.show_result(context, scene) {
            Decision::None => Decision::Edited(Change::between(&before, level)),
            decision => decision,
        }
    }

    /// Everything that the ships want permission for. Grows up from its lower left
    /// corner, at most to the top.
    fn show_requests(
        &mut self,
        context: &egui::Context,
        corner: Pos2,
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
        // The title and the frame need some room too.
        let height = (corner.y - top - 72.0).max(150.0);
        let panel = egui::Area::new(Id::unique(REQUESTS))
            .fixed_pos(corner)
            .pivot(Align2::LEFT_BOTTOM)
            .show(context, |ui| {
                theme::frame().show(ui, |ui| {
                    ui.set_width(REQUEST_WIDTH);
                    theme::make_room(ui, height);
                    ui.label(theme::title("Permission to fire?").color(SELECTED_COLOR));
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
                })
            });
        theme::brackets(context, &panel.response, SELECTED_COLOR);
    }

    fn show_request(
        &mut self,
        ui: &mut Ui,
        request: &Request,
        scene: &mut Scene,
        command: &mut Command,
    ) {
        let group = scene.fleet.groups.get(request.group);
        let plane = scene.fleet.plane_of(Side::Ally);
        let (name, center) = match (group, plane) {
            (Some(group), _) => (&group.name, scene.fleet.center(request.group)),
            (None, Some(plane)) => (&plane.airframe.name, Some(plane.flat())),
            _ => return,
        };
        let center = center.unwrap_or_default();
        let threats = match &request.purpose {
            Purpose::Attack { contact } => {
                let picture = scene.battle.picture(Side::Ally);
                let place = picture
                    .contact(*contact)
                    .map(|contact| describe_way(contact.position - center));
                let place = place.unwrap_or_default();
                let text = format!("{name}: attack contact {contact}, {place}");
                ui.strong(text);
                if group.is_some_and(|group| group.automatic) {
                    ui.weak("Proposed by the group");
                }
                if let Some(doubt) = picture.contact(*contact).and_then(|c| doubt(c, scene)) {
                    ui.colored_label(WARNING, doubt);
                }
                None
            }
            Purpose::Defence { threats } => {
                let count = threats.len();
                let missiles = if count == 1 { "missile" } else { "missiles" };
                let text = format!("{name}: {count} {missiles} incoming!");
                ui.colored_label(WARNING, RichText::new(text).strong());
                let left = request.time_left.unwrap_or(0.0);
                ui.colored_label(WARNING, format!("{left:.0} seconds to impact"));
                Some(count as u32)
            }
            Purpose::Aircraft { id } => {
                let mut flying = scene.battle.projectiles.flying.iter();
                let target = flying.find(|flying| flying.id == *id).map(|flying| {
                    let place = describe_way(flying.flat() - center);
                    format!("{}, {place}", flying.aircraft_kind())
                });
                let target = target.unwrap_or_default();
                ui.strong(format!("{name}: shoot down {target}"));
                None
            }
        };

        let recommended = &request.options[0];
        let same = |a: &Plan, b: &Plan| a.munition.id == b.munition.id && a.by == b.by;
        let choice = self.choices.get(&request.id).cloned();
        let mut choice = choice.unwrap_or(recommended.clone());
        if !request.options.iter().any(|plan| same(plan, &choice)) {
            // Not possible any more, perhaps because the target came too close.
            choice = recommended.clone();
            self.choices.remove(&request.id);
        }
        let before = choice.clone();
        for (i, plan) in request.options.iter().enumerate() {
            let is_known = |known: &Plan| same(known, plan) && known.count == plan.count;
            if request.options[..i].iter().any(is_known) {
                continue; // it is what they recommend
            }
            let chosen = same(plan, &choice) && plan.count == choice.count;
            let mut option = egui::Button::selectable(chosen, describe_plan(plan, threats))
                .frame_when_inactive(true)
                .min_size(egui::vec2(ui.available_width(), 24.0));
            if i == 0 {
                let advice = RichText::new("recommended").small().color(theme::GOOD);
                option = option.right_text(advice);
            }
            if ui.add(option).clicked() {
                choice = plan.clone();
            }
        }

        let store = |plan: &Plan| -> u32 {
            let id = &plan.munition.id;
            if plan.by == Carrier::Helicopters {
                let helicopters = scene.fleet.helicopters_of(request.group);
                return helicopters.map(|helicopter| helicopter.rounds(id)).sum();
            }
            if plan.by == Carrier::Plane {
                let plane = scene.fleet.plane_of(Side::Ally);
                return plane.map_or(0, |plane| plane.rounds(id));
            }
            let members = group.into_iter().flat_map(|group| &group.members);
            members
                .map(|&ship| scene.fleet.ships[ship].equipment.rounds(id))
                .sum()
        };
        ui.horizontal(|ui| {
            ui.weak("Or exactly");
            let most = store(&choice).max(1);
            choice.count = choice.count.clamp(1, most);
            let count = DragValue::new(&mut choice.count).range(1..=most);
            ui.add(count.speed(0.1));
            ComboBox::from_id_salt("munition")
                .selected_text(name_of(&choice))
                .show_ui(ui, |ui| {
                    let mut listed: Vec<&Plan> = Vec::new();
                    for plan in &request.options {
                        if listed.iter().any(|known| same(known, plan)) {
                            continue;
                        }
                        listed.push(plan);
                        let text = format!("{} ({} left)", name_of(plan), store(plan));
                        if ui.selectable_label(same(plan, &choice), text).clicked() {
                            choice.munition = plan.munition.clone();
                            choice.by = plan.by;
                        }
                    }
                });
            if threats.is_some() {
                ui.label("at each missile");
            }
        });
        if !same(&choice, &before) || choice.count != before.count {
            self.choices.insert(request.id, choice.clone());
        }

        ui.horizontal(|ui| {
            let width = REQUEST_WIDTH * 0.5 - 3.0;
            if theme::main_button(ui, "Approve", theme::GO, width).clicked() {
                let scene = &mut *scene;
                let answer = scene.battle.approve(request.id, &choice, &mut scene.fleet);
                if let Some(answer) = answer {
                    command.tell(answer);
                }
            }
            let hint = match request.purpose {
                Purpose::Attack { .. } => "Call off the attack",
                Purpose::Defence { .. } => "Leave these missiles to CIWS",
                Purpose::Aircraft { .. } => "Let it fly",
            };
            let decline = ui.add_sized([width, 30.0], egui::Button::new("Decline"));
            if decline.on_hover_text(hint).clicked() {
                scene.battle.fire.refuse(request.id, &mut scene.fleet);
            }
        });
    }

    /// How the battle ended, and what the player wants to do next.
    fn show_result(&mut self, context: &egui::Context, scene: &Scene) -> Decision {
        let Some(winner) = self.result else {
            return Decision::None;
        };
        let mut decision = Decision::None;
        let title = match winner {
            Side::Ally => "Victory",
            Side::Enemy | Side::Neutral => "Defeat",
        };
        let color = match winner {
            Side::Ally => theme::GOOD,
            Side::Enemy | Side::Neutral => ENEMY_COLOR,
        };
        let panel = egui::Area::new(egui::Id::unique("result"))
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(context, |ui| {
                theme::frame().inner_margin(20).show(ui, |ui| {
                    ui.set_width(300.0);
                    let title = RichText::new(title.to_uppercase());
                    ui.label(title.font(theme::display(34.0)).color(color));
                    let scenario = &scene.battle.scenario;
                    let decisive = scenario.battle.goals.iter().zip(&scenario.progress);
                    let decisive = decisive
                        .filter(|(goal, progress)| goal.side == winner && **progress >= 0.999)
                        .map(|(goal, _)| goal.describe())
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
                        if ui.button("Play again").clicked() {
                            decision = Decision::Again;
                        }
                        if ui.button("Home screen").clicked() {
                            decision = Decision::Home;
                        }
                    });
                })
            });
        theme::brackets(context, &panel.response, color);
        decision
    }
}

/// The lower left corners of what is at the bottom, between the map and the
/// orders, so that the middle of the window stays free.
struct Places {
    /// The time.
    status: Pos2,
    /// Next to the map. Nothing if the window is too narrow for that: then they
    /// go on top of the time.
    requests: Option<Pos2>,
}

impl Places {
    /// `map_end` is the right edge of the map.
    fn new(screen: Rect, map_end: f32) -> Self {
        let bottom = screen.bottom() - MARGIN;
        let first = map_end + MARGIN;
        let last = screen.right() - MARGIN - (PANEL_WIDTH + 20.0) - MARGIN - BLOCK;
        let middle = screen.center().x - BLOCK * 0.5;
        // The time doesn't move when a request comes in.
        let second = first + BLOCK + MARGIN;
        if second <= last {
            Self {
                status: pos2(middle.clamp(second, last), bottom),
                requests: Some(pos2(first, bottom)),
            }
        } else {
            Self {
                status: pos2(middle.min(last).max(first), bottom),
                requests: None,
            }
        }
    }
}

/// Where the free space on the right begins, below the goals.
pub fn below_goals(context: &egui::Context) -> f32 {
    let id = Id::unique(GOALS);
    let goals = context.memory(|memory| {
        let layer = LayerId::new(Order::Middle, id);
        let is_visible = memory.areas().visible_last_frame(&layer);
        memory.area_rect(id).filter(|_| is_visible)
    });
    let top = context.content_rect().top() + MARGIN;
    goals.map_or(top, |goals| goals.bottom() + 8.0)
}

/// The clock at the bottom. Returns what it covers.
fn status_bar(context: &egui::Context, corner: Pos2, scene: &mut Scene) -> Rect {
    let area = egui::Area::new(Id::unique(STATUS))
        .fixed_pos(corner)
        .pivot(Align2::LEFT_BOTTOM)
        .show(context, |ui| {
            theme::frame().show(ui, |ui| {
                ui.set_width(REQUEST_WIDTH);
                ui.horizontal(|ui| {
                    let time = clock(scene.battle.scenario.time);
                    let time = RichText::new(time).font(theme::display(18.0));
                    ui.add_sized([74.0, 24.0], egui::Label::new(time.color(Color32::WHITE)));
                    // 0 stands still.
                    let speeds = [
                        (0.0, "II", "Pause (space bar)"),
                        (SPEEDS[0], "1×", "Real time"),
                        (SPEEDS[1], "5×", ""),
                        (SPEEDS[2], "10×", ""),
                        (SPEEDS[3], "20×", ""),
                    ];
                    let now = if scene.paused { 0.0 } else { scene.time_scale };
                    let room = if scene.fleet.has_enemies() {
                        AUTO_PAUSE
                    } else {
                        0.0
                    };
                    let size = vec2(ui.available_width() - room, 24.0);
                    let row = Layout::left_to_right(Align::Center);
                    let speed = ui.allocate_ui_with_layout(size, row, |ui| {
                        theme::choice(ui, "", Some(now), &speeds)
                    });
                    match speed.inner {
                        Some(0.0) => scene.paused = true,
                        Some(speed) => {
                            scene.time_scale = speed;
                            scene.paused = false;
                        }
                        None => {}
                    }
                    if room > 0.0 {
                        let hint = "Stops the clock when missiles come in. Otherwise it only \
                                    slows down to normal speed.";
                        ui.checkbox(&mut scene.pause_on_alert, "Auto-pause")
                            .on_hover_text(hint);
                    }
                });
            });
        });
    theme::brackets(context, &area.response, theme::EDGE);
    area.response.rect
}

/// What the battle is about, in the upper right corner.
fn show_goals(context: &egui::Context, scenario: &Scenario) {
    if scenario.battle.goals.is_empty() {
        return;
    }
    let area = egui::Area::new(Id::unique(GOALS))
        .anchor(Align2::RIGHT_TOP, [-MARGIN, MARGIN])
        .show(context, |ui| {
            theme::frame().show(ui, |ui| {
                ui.set_width(PANEL_WIDTH);
                ui.label(theme::title("Objectives"));
                list_goals(ui, scenario);
            });
        });
    theme::brackets(context, &area.response, theme::EDGE);
}

fn list_goals(ui: &mut Ui, scenario: &Scenario) {
    for (goal, progress) in scenario.battle.goals.iter().zip(&scenario.progress) {
        let (who, color) = match goal.side {
            Side::Ally => ("You", OWN_COLOR),
            Side::Enemy | Side::Neutral => ("Enemy", ENEMY_COLOR),
        };
        let (text, progress) = match goal.goal {
            Goal::Innocents { .. } if goal.side == Side::Enemy => {
                (format!("Defeat if: {}", goal.describe()), *progress)
            }
            // Anything else would tell how many of them are left.
            _ if scenario.is_secret(goal) => ("You: Put every raider out of action".into(), 0.0),
            _ => (format!("{who}: {}", goal.describe()), *progress),
        };
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let share = RichText::new(format!("{:.0}%", progress * 100.0));
                ui.label(share.font(theme::display(11.0)).color(color));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(text).size(13.0)).wrap());
                });
            });
        });
        theme::meter(ui, progress, color.gamma_multiply(0.85));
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
        let place = Vec2::from(zone.position).extend(0.0);
        if let Some(at) = view.to_screen(glam::Vec3::new(place.x, 60.0, place.y)) {
            view.text(painter, at, &zone.name, SELECTED_COLOR);
        }
    }

    let mut taken: Vec<egui::Rect> = Vec::new();
    // Stacks the names of ships that are close to each other.
    let mut name = |at: egui::Pos2, text: String, color: Color32| {
        let galley = painter.layout_no_wrap(text, egui::FontId::proportional(13.0), color);
        let corner = at + egui::vec2(-galley.size().x * 0.5, -12.0 - galley.size().y);
        let mut place = egui::Rect::from_min_size(corner, galley.size()).expand(2.0);
        while let Some(other) = taken.iter().find(|other| other.intersects(place)) {
            place = place.translate(egui::vec2(0.0, other.top() - place.bottom() - 1.0));
        }
        painter.rect_filled(place, 2.0, theme::BACK.gamma_multiply(0.75));
        painter.galley(place.min + egui::vec2(2.0, 2.0), galley, color);
        taken.push(place);
    };

    for (index, ship) in scene.fleet.ships.iter().enumerate() {
        if ship.damage.is_lost() || !scene.is_merchant(index) {
            continue;
        }
        if let Some(at) = view.mark(ship.position) {
            let color = merchant_color(ship);
            let mark = egui::Rect::from_center_size(at, egui::vec2(9.0, 9.0));
            let stroke = Stroke::new(1.5, color);
            painter.rect_stroke(mark, 0.0, stroke, egui::StrokeKind::Middle);
            name(at, ship.name(), color);
        }
    }

    // Nobody could find their own submarines otherwise.
    for (index, ship) in scene.fleet.ships.iter().enumerate() {
        if ship.damage.is_lost() || !ship.is_submerged() || !scene.is_own(index) {
            continue;
        }
        if let Some(at) = view.mark(ship.position) {
            let is_enemy = scene.fleet.side_of(index) == Some(Side::Enemy);
            let color = if is_enemy { ENEMY_COLOR } else { OWN_COLOR };
            painter.circle_stroke(at, 5.0, Stroke::new(1.5, color));
            // Below the mark, because the name of the group is above it.
            let text = format!("{}, {:.0} m deep", ship.name(), ship.depth);
            let galley = painter.layout_no_wrap(text, egui::FontId::proportional(13.0), color);
            let corner = at + egui::vec2(-galley.size().x * 0.5, 11.0);
            let place = egui::Rect::from_min_size(corner, galley.size()).expand(2.0);
            painter.rect_filled(place, 2.0, theme::BACK.gamma_multiply(0.75));
            painter.galley(corner, galley, color);
        }
    }

    for contact in &scene.battle.picture(Side::Ally).contacts {
        let is_selected = selected == Some(contact.id);
        let color = if is_selected {
            SELECTED_COLOR
        } else {
            contact_color(contact, scene)
        };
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
        name(at, text, color);
    }

    for (flying, text) in flying_aircraft(scene) {
        let color = if flying.side == Side::Ally {
            OWN_COLOR
        } else {
            ENEMY_COLOR
        };
        let Some(at) = view.to_screen(flying.position + glam::Vec3::Y * 6.0) else {
            continue;
        };
        let corners = [(0.0, 6.0), (6.0, -5.0), (-6.0, -5.0)];
        let corners = corners.map(|(x, y)| at + egui::vec2(x, y)).to_vec();
        painter.add(egui::Shape::closed_line(corners, Stroke::new(1.5, color)));
        name(at, text, color);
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

/// The aircraft in the air that the player may see, and what to write next to
/// them.
pub fn flying_aircraft(scene: &Scene) -> Vec<(&Projectile, String)> {
    let flying = scene.battle.projectiles.flying.iter();
    let flying = flying
        .filter(|flying| flying.is_aircraft())
        .filter(|flying| {
            flying.side == Side::Ally || !scene.has_fog() || flying.is_noticed_by(Side::Ally)
        });
    flying
        .map(|flying| {
            let text = match flying.side {
                Side::Ally => flying.munition.name.clone(),
                _ => format!("Enemy {}", flying.aircraft_kind()),
            };
            (flying, text)
        })
        .collect()
}

/// For lists: how far, which way and how well it is known.
pub fn describe_contact(contact: &Contact, from: Vec2) -> String {
    // Lists have no room for hull numbers, "USS Arleigh Burke (DDG-51)".
    let short = |model: &str| model.split(" (").next().unwrap_or_default().to_string();
    let way = describe_way(contact.position - from);
    let how = match contact.source {
        _ if contact.age > 30.0 => format!("{:.0} min ago", (contact.age / 60.0).ceil()),
        Source::Passive => "radar heard".into(),
        Source::Sonar => "on sonar".into(),
        Source::Visual => "in sight".into(),
        Source::Radar => "on radar".into(),
        Source::Transponder => "transponder".into(),
    };
    let kind = match (contact.class, contact.standing) {
        (Some(ShipClass::Fishing), Standing::Hostile) => "raider, ".into(),
        (Some(ShipClass::Fishing), Standing::Harmless) => "innocent, ".into(),
        (Some(class), _) => match &contact.model {
            Some(model) => format!("{}, ", short(model)),
            None => format!("{}, ", class.name(1)),
        },
        (None, _) => match contact.echo {
            Some(echo) => format!("{}, ", radar::describe(echo)),
            None => String::new(),
        },
    };
    format!("{}: {kind}{way}, {how}", contact.id)
}

/// What to call it in the world.
pub fn kind(contact: &Contact) -> &'static str {
    match contact.class {
        Some(ShipClass::Supply) => "Supply ship",
        Some(ShipClass::Warship) => "Warship",
        Some(ShipClass::Submarine) => "Submarine",
        Some(ShipClass::Cargo) => "Cargo ship",
        Some(ShipClass::Fishing) if contact.standing == Standing::Hostile => "Raider",
        Some(ShipClass::Fishing) => "Fishing vessel",
        None => "Contact",
    }
}

/// Red for enemies, green for those who have nothing to do with it.
pub fn contact_color(contact: &Contact, scene: &Scene) -> Color32 {
    match contact.standing {
        _ if scene.is_enemy(contact) => ENEMY_COLOR,
        Standing::Harmless => HARMLESS_COLOR,
        _ => UNKNOWN_COLOR,
    }
}

pub fn merchant_color(ship: &Ship) -> Color32 {
    if ship.damage.is_out_of_action() || ship.damage.hull < 0.98 {
        WARNING
    } else {
        MERCHANT_COLOR
    }
}

/// What the commander should think of before firing at this contact.
fn doubt(contact: &Contact, scene: &Scene) -> Option<String> {
    let color = contact_color(contact, scene);
    if color == HARMLESS_COLOR {
        Some("This is an innocent vessel! Sinking it ends the mission.".into())
    } else if color == UNKNOWN_COLOR {
        let range = INSPECTION_RANGE / 1000.0;
        Some(format!(
            "Not identified. It may be innocent: get within {range:.0} km to find out."
        ))
    } else {
        None
    }
}

/// The alarm: what is coming, from where, and whether to prepare an intercept.
/// Returns where the free space below it begins.
fn show_warning(context: &egui::Context, top: f32, scene: &mut Scene) -> f32 {
    let battle = &scene.battle;
    let (mut missiles, mut torpedoes) = (Vec::new(), Vec::new());
    for coming in &battle.projectiles.flying {
        if coming.side != Side::Ally && coming.is_attack() && coming.is_noticed_by(Side::Ally) {
            match coming.munition.role {
                Role::Torpedo => torpedoes.push(coming),
                Role::Shell => {}
                _ => missiles.push(coming),
            }
        }
    }
    if missiles.is_empty() && torpedoes.is_empty() {
        return top;
    }
    let own: Vec<(&str, Vec2)> = (scene.fleet.groups.iter())
        .filter(|group| group.side == Side::Ally)
        .flat_map(|group| group.members.iter().map(move |&ship| (group, ship)))
        .map(|(group, ship)| (group.name.as_str(), scene.fleet.ships[ship].position))
        .collect();
    // From the ship that is closest to it.
    let closest = |coming: &[&Projectile]| {
        let places = coming.iter().map(|c| c.flat());
        let ways =
            places.flat_map(|place| own.iter().map(move |(name, ship)| (name, place - *ship)));
        let way = ways.min_by(|(_, a), (_, b)| a.length().total_cmp(&b.length()));
        way.map_or(String::new(), |(name, way)| {
            format!("{} from {name}", describe_way(way))
        })
    };

    let mut lines = Vec::new();
    let is_covered = |id: u32| battle.fire.is_covered(id, &battle.projectiles);
    let open = missiles.iter().filter(|m| !is_covered(m.id));
    let open: Vec<u32> = open.map(|missile| missile.id).collect();
    if !missiles.is_empty() {
        let count = missiles.len();
        let what = if count == 1 { "missile" } else { "missiles" };
        lines.push(format!("{count} {what}, closest {}", closest(&missiles)));
    }
    if !torpedoes.is_empty() {
        let count = torpedoes.len();
        let what = if count == 1 { "torpedo" } else { "torpedoes" };
        lines.push(format!("{count} {what}, closest {}", closest(&torpedoes)));
    }
    let title = if open.is_empty() && torpedoes.is_empty() {
        "INTERCEPT UNDER WAY"
    } else if missiles.is_empty() {
        "TORPEDO WARNING"
    } else if missiles.iter().any(|missile| missile.is_boosting()) {
        "MISSILE LAUNCH"
    } else {
        "INCOMING MISSILES"
    };
    let alerts = battle.fire.alerts.iter();
    let alerts: Vec<Alert> = alerts
        .filter(|alert| alert.side == Side::Ally && !alert.threats.is_empty())
        .cloned()
        .collect();
    let unanswered = open
        .iter()
        .filter(|id| alerts.iter().all(|alert| !alert.threats.contains(id)))
        .count();

    // Blinks for as long as nobody has decided anything.
    let undecided = alerts.iter().any(|a| a.answer == Answer::Undecided);
    let bright = context.input(|i| i.time) % 0.8 < 0.45;
    let alarm = !open.is_empty() || !torpedoes.is_empty();
    let fill = match (alarm, undecided) {
        (true, true) if bright => Color32::from_rgb(190, 25, 20),
        (true, _) => Color32::from_rgb(110, 20, 18),
        (false, _) => Color32::from_rgb(25, 60, 85),
    };
    let mut answers = Vec::new();
    let area = egui::Area::new(egui::Id::unique("missile warning"))
        .anchor(Align2::CENTER_TOP, [0.0, top])
        .show(context, |ui| {
            let frame = theme::frame().fill(fill);
            frame.show(ui, |ui| {
                ui.set_width(REQUEST_WIDTH);
                ui.visuals_mut().override_text_color = Some(Color32::WHITE);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(title).font(theme::display(23.0)));
                    for line in lines {
                        ui.label(line);
                    }
                });
                for alert in &alerts {
                    ui.push_id(alert.group, |ui| {
                        ui.separator();
                        if let Some(answer) = show_alert(ui, alert, scene) {
                            answers.push((alert.group, answer));
                        }
                    });
                }
                if !torpedoes.is_empty() {
                    let mut places = torpedoes.iter().map(|torpedo| torpedo.flat());
                    let is_covered = |place: Vec2| scene.fleet.is_covered(Side::Ally, place, true);
                    ui.weak(match places.all(is_covered) {
                        true => "Ships run from them, and use noisemakers",
                        false => {
                            "Turn away and go as fast as you can. Groups on automatic do that \
                             by themselves."
                        }
                    });
                }
                if unanswered > 0 && title != "INTERCEPT UNDER WAY" {
                    ui.weak(format!(
                        "{unanswered} out of reach of our interceptors, or aimed at nobody"
                    ));
                }
            });
        });
    theme::brackets(context, &area.response, Color32::WHITE);
    for (group, answer) in answers {
        match answer {
            Answer::Wait => scene.battle.fire.wait(group),
            _ => scene.battle.fire.prepare(group),
        }
    }
    area.response.rect.bottom() + 8.0
}

/// What the player wants one group to do about the missiles, if it was decided
/// just now.
fn show_alert(ui: &mut Ui, alert: &Alert, scene: &Scene) -> Option<Answer> {
    let name = &scene.fleet.groups.get(alert.group)?.name;
    let count = alert.threats.len();
    let what = if count == 1 { "missile" } else { "missiles" };
    ui.strong(format!(
        "{name} can stop {count} {what}, {:.0} s to impact",
        alert.time_left
    ));
    if scene.fleet.groups[alert.group].automatic {
        ui.label("Defending itself");
        return None;
    }
    let mut answer = None;
    ui.horizontal(|ui| {
        let width = REQUEST_WIDTH * 0.5 - 3.0;
        match alert.answer {
            Answer::Prepare(left) if left > 0.0 => {
                ui.label("Working out an intercept...");
            }
            Answer::Prepare(_) => {
                ui.label("Ready, see below");
            }
            Answer::Undecided | Answer::Wait => {
                let prepare = theme::main_button(ui, "Prepare intercept", theme::GO, width);
                let hint = "The group works out how to shoot them down, and asks before it fires";
                if prepare.on_hover_text(hint).clicked() {
                    answer = Some(Answer::Prepare(0.0));
                }
                if alert.answer == Answer::Wait {
                    ui.label("Waiting. CIWS and decoys are ready.");
                } else {
                    let wait = ui.add_sized([width, 30.0], egui::Button::new("Wait"));
                    let hint = "Saves interceptors: they may miss, or be stopped by CIWS and \
                                decoys. You can still change your mind.";
                    if wait.on_hover_text(hint).clicked() {
                        answer = Some(Answer::Wait);
                    }
                }
            }
        }
    });
    answer
}

fn describe_way(way: Vec2) -> String {
    let heading = way.x.atan2(-way.y).to_degrees().rem_euclid(360.0);
    format!("{:.0} km at {heading:03.0}°", way.length() / 1000.0)
}

fn describe_plan(plan: &Plan, threats: Option<u32>) -> String {
    let (name, count) = (name_of(plan), plan.count);
    match threats {
        Some(threats) => format!(
            "{count} {name} at each missile, {} in total",
            count * threats
        ),
        None => format!("{count} {name}"),
    }
}

fn name_of(plan: &Plan) -> String {
    let name = &plan.munition.name;
    match plan.by {
        Carrier::Ships => name.clone(),
        Carrier::Helicopters => format!("{name} by helicopter"),
        Carrier::Plane => format!("{name} by patrol plane"),
    }
}

fn clock(seconds: f32) -> String {
    let seconds = seconds as u32;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    format!("{hours}:{minutes:02}:{:02}", seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panels_at_the_bottom_dont_cover_each_other() {
        let map_end = 332.0;
        for width in [1280.0, 1366.0, 1536.0, 1600.0, 1920.0, 2560.0] {
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 900.0));
            let places = Places::new(screen, map_end);
            let orders = width - MARGIN - PANEL_WIDTH - 20.0;
            assert!(places.status.x > map_end, "{width}");
            assert!(places.status.x + BLOCK < orders, "{width}");
            if let Some(requests) = places.requests {
                assert!(requests.x > map_end, "{width}");
                assert!(requests.x + BLOCK < places.status.x, "{width}");
            }
            assert_eq!(places.requests.is_some(), width >= 1536.0, "{width}");
        }
        // Wide windows have the time in the middle.
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0));
        let status = Places::new(screen, map_end).status;
        assert_eq!(status.x + BLOCK * 0.5, screen.center().x);
    }
}
