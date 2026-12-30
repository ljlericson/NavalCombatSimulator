//! The tactical map: everything that the player's side knows from radar, sonar,
//! lookouts and reports, with north at the top. It is a small scope in the
//! corner that opens to the whole screen. Orders can be given on it too, because
//! the camera can't leave the ships.

use egui::{
    Align, Align2, Color32, FontId, Layout, Mesh, Pos2, Rect, RichText, Sense, Shape, Stroke,
    StrokeKind, TextureHandle, Vec2 as Size,
};
use glam::Vec2;

use crate::combat::helicopters::PATROL_RADIUS;
use crate::combat::planes::SEARCH_RADIUS;
use crate::combat::sensors::{self, Contact, Source};
use crate::combat::sonar;
use crate::combat_ui::{contact_color, describe_contact, flying_aircraft, kind, merchant_color};
use crate::command::{Command, PANEL_WIDTH, bearing};
use crate::data::{Level, ShipClass, Side, limits};
use crate::navigation::Seabed;
use crate::scene::Scene;
use crate::ship::{KNOT, Ship};
use crate::taskforce::Area;
use crate::theme;
use crate::wind;
use crate::world_ui::{
    ENEMY_COLOR, HARMLESS_COLOR, OWN_COLOR, ROUTE_COLOR, SELECTED_COLOR, UNKNOWN_COLOR,
};

/// Width and height of the small one, in points.
const SIZE: f32 = 300.0;
/// The time and the goals cover this much of the bottom of the large map, in points.
const STATUS_ROOM: f32 = 80.0;
/// Metres from the middle to the edge.
const NEAREST: f32 = 1_500.0;
const FURTHEST: f32 = 120_000.0;
/// Pixels along each side of the picture of the land.
const LAND_PIXELS: usize = 1024;
/// The line ahead of a ship shows where it will be after this many seconds.
const LEADER: f32 = 180.0;
/// Seconds until reports from before the battle are worthless.
const INTEL_LIFE: f32 = 3600.0;
/// How far from a contact a click may be, in points.
const CLICK_RADIUS: f32 = 12.0;
/// Names are only shown when zoomed in this far, in metres.
const NAMES_RANGE: f32 = 40_000.0;
/// From this length in points on, ships have their real shape.
const TRUE_SIZE: f32 = 18.0;
/// Seconds for one turn of the radar, and from one ping to the next.
const SWEEP: f64 = 5.0;
const PING: f64 = 4.0;

const SEA: Color32 = Color32::from_rgb(5, 15, 21);
const GRID: Color32 = Color32::from_rgb(11, 29, 37);
const RINGS: Color32 = Color32::from_rgb(32, 68, 76);
const INTEL_COLOR: Color32 = Color32::from_rgb(230, 150, 90);
const CHAFF_COLOR: Color32 = Color32::from_rgb(200, 215, 225);
const SONAR_COLOR: Color32 = Color32::from_rgb(120, 130, 245);
const WORDS: Color32 = Color32::from_rgb(105, 155, 160);

/// Which part of the sea the map shows, and whether it fills the screen.
pub struct MapView {
    pub is_open: bool,
    /// Metres from the middle to the closest edge.
    range: f32,
    /// Where it was dragged to. Otherwise it follows the ships.
    center: Option<Vec2>,
}

impl MapView {
    pub fn new() -> Self {
        Self {
            is_open: false,
            range: 50_000.0,
            center: None,
        }
    }

    pub fn toggle(&mut self) {
        match self.is_open {
            true => self.close(),
            false => self.is_open = true,
        }
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.follow();
    }

    /// Go back to the ships.
    pub fn follow(&mut self) {
        self.center = None;
    }

    fn zoom(&mut self, factor: f32) {
        self.range = (self.range * factor).clamp(NEAREST, FURTHEST);
    }
}

/// What the player wants to see on the map.
struct Layers {
    radar: bool,
    sonar: bool,
    routes: bool,
    names: bool,
}

pub struct RadarScope {
    layers: Layers,
    /// A picture of the land and the area it covers.
    land: Option<(TextureHandle, Vec2, Vec2)>,
    land_is_current: bool,
}

/// Converts between the map and the world.
#[derive(Clone, Copy)]
struct Map {
    rect: Rect,
    /// What lies in the middle of the part that isn't covered.
    center: Vec2,
    middle: Pos2,
    /// Metres per point.
    scale: f32,
    /// The whole screen has room for more.
    is_large: bool,
}

impl Map {
    fn new(rect: Rect, view: &MapView, middle: Vec2) -> Self {
        let mut free = rect;
        if view.is_open {
            *free.bottom_mut() -= STATUS_ROOM.min(rect.height() * 0.3);
        }
        Self {
            rect,
            center: view.center.unwrap_or(middle),
            middle: free.center(),
            scale: view.range * 2.0 / free.width().min(free.height()).max(1.0),
            is_large: view.is_open,
        }
    }

    fn to_screen(self, place: Vec2) -> Pos2 {
        let way = (place - self.center) / self.scale;
        self.middle + Size::new(way.x, way.y)
    }

    fn to_world(self, at: Pos2) -> Vec2 {
        let way = at - self.middle;
        self.center + Vec2::new(way.x, way.y) * self.scale
    }
}

impl RadarScope {
    pub fn new() -> Self {
        Self {
            layers: Layers {
                radar: true,
                sonar: true,
                routes: true,
                names: true,
            },
            land: None,
            land_is_current: false,
        }
    }

    /// The land may have changed.
    pub fn reset(&mut self) {
        self.land_is_current = false;
    }

    /// Zoom out until all of these areas are in view.
    pub fn cover(&self, areas: &[Area], scene: &Scene, command: &mut Command) {
        let middle = middle(scene, command);
        for area in areas {
            let edge = (area.position - middle).abs().max_element() + area.radius;
            let range = command.map.range.max(edge * 1.2);
            command.map.range = range.min(FURTHEST);
        }
    }

    pub fn show(
        &mut self,
        context: &egui::Context,
        level: &mut Level,
        scene: &mut Scene,
        command: &mut Command,
        intel: &[Area],
    ) {
        if !self.land_is_current {
            self.land = draw_land(context, &scene.seabed);
            self.land_is_current = true;
        }
        if command.map.is_open {
            self.show_large(context, level, scene, command, intel);
        } else {
            self.show_small(context, level, scene, command, intel);
        }
    }

    fn show_small(
        &mut self,
        context: &egui::Context,
        level: &mut Level,
        scene: &mut Scene,
        command: &mut Command,
        intel: &[Area],
    ) {
        let corner = context.content_rect().left_bottom();
        let panel = egui::Area::new(egui::Id::unique("small map"))
            .fixed_pos(corner + Size::new(left(scene), -12.0))
            .pivot(Align2::LEFT_BOTTOM)
            .show(context, |ui| {
                theme::frame().show(ui, |ui| {
                    ui.set_width(SIZE);
                    ui.horizontal(|ui| {
                        ui.label(theme::title("Map"));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let hint = "Fill the screen with the map (M)";
                            if ui.button("Full screen").on_hover_text(hint).clicked() {
                                command.map.is_open = true;
                            }
                            zoom_buttons(ui, &mut command.map);
                        });
                    });
                    let size = Size::splat(SIZE);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                    self.map(ui, rect, &response, level, scene, command, intel);
                });
            });
        theme::brackets(context, &panel.response, theme::EDGE);
    }

    /// Behind all panels, in place of the world.
    fn show_large(
        &mut self,
        context: &egui::Context,
        level: &mut Level,
        scene: &mut Scene,
        command: &mut Command,
        intel: &[Area],
    ) {
        let screen = context.content_rect();
        egui::Area::new(egui::Id::unique("large map"))
            .order(egui::Order::Background)
            .fixed_pos(screen.min)
            .constrain(false)
            .movable(false)
            .show(context, |ui| {
                let size = screen.size();
                let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                self.map(ui, rect, &response, level, scene, command, intel);
            });

        let panel = egui::Area::new(egui::Id::unique("map tools"))
            .fixed_pos(screen.left_bottom() + Size::new(left(scene), -12.0))
            .pivot(Align2::LEFT_BOTTOM)
            .show(context, |ui| {
                theme::frame().show(ui, |ui| {
                    ui.set_width(236.0);
                    ui.horizontal(|ui| {
                        ui.label(theme::title("Map"));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let hint = "Back to the ships (M or Esc)";
                            if ui.button("Close").on_hover_text(hint).clicked() {
                                command.map.close();
                            }
                            zoom_buttons(ui, &mut command.map);
                        });
                    });
                    egui::Grid::new("layers").num_columns(2).show(ui, |ui| {
                        let layers = &mut self.layers;
                        ui.checkbox(&mut layers.radar, "Radar range")
                            .on_hover_text(
                                "Of the selected group: blue is how far it sees, red is how far \
                                 away it can be heard",
                            );
                        ui.checkbox(&mut layers.sonar, "Sonar range")
                            .on_hover_text("From how far away the selected group hears a warship");
                        ui.end_row();
                        ui.checkbox(&mut layers.routes, "Routes");
                        ui.checkbox(&mut layers.names, "Names");
                        ui.end_row();
                    });
                    legend(ui);
                    ui.weak("Drag to look around, scroll to zoom. Right click sends the selected group there.");
                });
            });
        theme::brackets(context, &panel.response, theme::ACCENT);
    }

    /// The map in either size, and what the mouse does on it.
    #[allow(clippy::too_many_arguments, reason = "all of it is shown or changed")]
    fn map(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        response: &egui::Response,
        level: &mut Level,
        scene: &mut Scene,
        command: &mut Command,
        intel: &[Area],
    ) {
        let follows = middle(scene, command);
        let map = Map::new(rect, &command.map, follows);
        let drag = response.drag_delta();
        let is_dragging = response.dragged_by(egui::PointerButton::Primary)
            || response.dragged_by(egui::PointerButton::Middle);
        if is_dragging && drag != Size::ZERO {
            let limit = Vec2::splat(limits::POSITION * 1.5);
            let center = map.center - Vec2::new(drag.x, drag.y) * map.scale;
            command.map.center = Some(center.clamp(-limit, limit));
        }
        if response.contains_pointer() {
            let scroll = ui.input(|i| i.smooth_scroll_delta().y);
            if scroll != 0.0 {
                let pointer = response.hover_pos().filter(|_| map.is_large);
                let under = pointer.map(|at| (at, map.to_world(at)));
                command.map.zoom((-scroll * 0.004).exp());
                // What is under the cursor stays there.
                if let Some((at, place)) = under {
                    let zoomed = Map::new(rect, &command.map, follows);
                    let center = zoomed.center + place - zoomed.to_world(at);
                    command.map.center = Some(center);
                }
            }
        }
        let map = Map::new(rect, &command.map, follows);
        let painter = ui.painter_at(rect);
        self.paint(&painter, map, scene, command, intel);
        self.pointer(&painter, response, map, level, scene, command);
    }

    fn paint(
        &self,
        painter: &egui::Painter,
        map: Map,
        scene: &Scene,
        command: &Command,
        intel: &[Area],
    ) {
        painter.rect_filled(map.rect, 0.0, SEA);
        if let Some((texture, from, to)) = &self.land {
            let place = Rect::from_min_max(map.to_screen(*from), map.to_screen(*to));
            let all = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.image(texture.id(), place, all, Color32::WHITE);
        }
        let origin = middle(scene, command);
        grid(painter, map, origin, command.map.range);

        for zone in &scene.battle.scenario.battle.zones {
            let at = map.to_screen(zone.position.into());
            let radius = zone.radius / map.scale;
            let fill = SELECTED_COLOR.gamma_multiply(0.07);
            painter.circle(at, radius, fill, Stroke::new(1.5, SELECTED_COLOR));
            let above = at - Size::new(0.0, radius + 3.0);
            let font = theme::display(12.0);
            painter.text(
                above,
                Align2::CENTER_BOTTOM,
                &zone.name,
                font,
                SELECTED_COLOR,
            );
        }

        // Reports from before the battle fade as they get old.
        let age = scene.battle.scenario.time / INTEL_LIFE;
        for area in intel.iter().filter(|_| age < 1.0) {
            let at = map.to_screen(area.position);
            let color = INTEL_COLOR.gamma_multiply(1.0 - age * 0.8);
            let radius = area.radius / map.scale;
            let fill = color.gamma_multiply(0.08);
            painter.circle(at, radius, fill, Stroke::new(1.0, color));
            label(painter, at, &area.name, color);
        }
        for cloud in scene.battle.decoys.known_to(Side::Ally, &scene.fleet) {
            let at = map.to_screen(cloud.position);
            let radius = (cloud.radius() / map.scale).max(1.5);
            let color = CHAFF_COLOR.gamma_multiply(0.25 + 0.35 * cloud.strength());
            painter.circle_filled(at, radius, color);
        }

        self.paint_ranges(painter, map, scene, command);
        self.paint_ships(painter, map, scene, command);
        self.paint_contacts(painter, map, scene, command);

        for missile in &scene.battle.projectiles.flying {
            if !missile.is_noticed_by(Side::Ally) || missile.is_aircraft() {
                continue;
            }
            let color = match missile.side {
                Side::Ally => OWN_COLOR,
                Side::Enemy | Side::Neutral => ENEMY_COLOR,
            };
            let at = map.to_screen(missile.flat());
            let velocity = Vec2::new(missile.velocity.x, missile.velocity.z);
            let tail = map.to_screen(missile.flat() - velocity * 8.0);
            painter.line_segment([tail, at], Stroke::new(1.0, color.gamma_multiply(0.6)));
            painter.circle_filled(at, if map.is_large { 2.6 } else { 1.8 }, color);
        }

        self.paint_aircraft(painter, map, scene, command);

        let camera = scene.camera.position;
        let at = map.to_screen(Vec2::new(camera.x, camera.z));
        let forward = scene.camera.forward();
        let forward = Size::new(forward.x, forward.z).normalized() * 16.0;
        for side in [-0.5, 0.5] {
            let edge = egui::emath::Rot2::from_angle(side) * forward;
            let stroke = Stroke::new(1.0, Color32::from_white_alpha(120));
            painter.line_segment([at, at + edge], stroke);
        }
        // On the whole screen, the orders cover the corner.
        let mut free = map.rect;
        if map.is_large {
            free.set_right(free.right() - PANEL_WIDTH - 40.0);
        }
        wind_mark(painter, free, scene.environment.wind_now);
        let frame = Stroke::new(1.0, theme::EDGE);
        painter.rect_stroke(map.rect, 0.0, frame, StrokeKind::Inside);
    }

    /// Those in the air, and where they were sent.
    fn paint_aircraft(&self, painter: &egui::Painter, map: Map, scene: &Scene, command: &Command) {
        let selected = command.selected_group();
        let group = selected.filter(|&group| scene.may_command(group));
        if let Some(group) = group
            && let Some(patrol) = scene.fleet.groups[group].patrol
            && scene.fleet.has_helicopter(group)
        {
            let color = SELECTED_COLOR.gamma_multiply(0.7);
            self.paint_area(painter, map, patrol, PATROL_RADIUS, "Patrol", color);
        }
        // The other side's plans and buoys are none of the player's business.
        let plane = scene.fleet.plane_of(Side::Ally);
        if let Some(area) = plane.and_then(|plane| plane.area) {
            let color = OWN_COLOR.gamma_multiply(0.6);
            self.paint_area(painter, map, area, SEARCH_RADIUS, "Patrol plane", color);
        }
        for buoy in scene.fleet.buoys.iter().filter(|b| b.side == Side::Ally) {
            let at = map.to_screen(buoy.position);
            let color = OWN_COLOR.gamma_multiply(0.7);
            painter.circle_stroke(at, 2.0, Stroke::new(1.0, color));
        }
        for (flying, text) in flying_aircraft(scene) {
            let is_own = flying.side == Side::Ally;
            let color = if is_own && flying.is_plane() && command.is_plane_selected() {
                SELECTED_COLOR
            } else if is_own {
                OWN_COLOR
            } else {
                ENEMY_COLOR
            };
            let at = map.to_screen(flying.flat());
            match flying.is_plane() {
                true => {
                    let velocity = Vec2::new(flying.velocity.x, flying.velocity.z);
                    plane_mark(painter, at, velocity, color);
                }
                false => helicopter_mark(painter, at, color),
            }
            if map.is_large && self.layers.names && command.map.range < NAMES_RANGE {
                label(painter, at, &text, color);
            }
        }
    }

    /// The circle that aircraft search.
    fn paint_area(
        &self,
        painter: &egui::Painter,
        map: Map,
        place: Vec2,
        radius: f32,
        name: &str,
        color: Color32,
    ) {
        let at = map.to_screen(place);
        let radius = radius / map.scale;
        painter.circle_stroke(at, radius, Stroke::new(1.0, color));
        if self.layers.names {
            let above = at - Size::new(0.0, radius + 2.0);
            let font = theme::display(11.0);
            painter.text(above, Align2::CENTER_BOTTOM, name, font, color);
        }
    }

    /// How far the selected group can see and hear, and be heard.
    fn paint_ranges(&self, painter: &egui::Painter, map: Map, scene: &Scene, command: &Command) {
        let group = command.selected_group();
        let Some(group) = group.and_then(|group| scene.fleet.groups.get(group)) else {
            return;
        };
        let time = painter.ctx().input(|i| i.time);
        let mut has_swept = false;
        for &index in &group.members {
            if !scene.is_own(index) {
                continue;
            }
            let ship = &scene.fleet.ships[index];
            let at = map.to_screen(ship.position);
            if self.layers.sonar {
                let reach = sonar::reach(ship) / map.scale;
                let stroke = Stroke::new(1.2, SONAR_COLOR.gamma_multiply(0.7));
                painter.circle_stroke(at, reach, stroke);
                let active = ship.equipment.sonar.as_ref();
                let active = active.filter(|_| scene.fleet.sonar_on(index));
                if let Some(sonar) = active {
                    // The ping spreads.
                    let share = (time / PING).fract() as f32;
                    let color = SONAR_COLOR.gamma_multiply(1.0 - share);
                    let radius = sonar.active_range / map.scale * share;
                    painter.circle_stroke(at, radius, Stroke::new(1.5, color));
                }
            }
            if self.layers.radar && scene.fleet.radar_on(index) {
                let (seen, heard) = sensors::radar_reach(ship, scene.environment.sight());
                let stroke = |color: Color32| Stroke::new(1.2, color.gamma_multiply(0.55));
                painter.circle_stroke(at, seen / map.scale, stroke(OWN_COLOR));
                painter.circle_stroke(at, heard / map.scale, stroke(ENEMY_COLOR));
                if !has_swept {
                    has_swept = true;
                    sweep(painter, at, seen / map.scale, (time / SWEEP).fract() as f32);
                }
            }
        }
    }

    fn paint_ships(&self, painter: &egui::Painter, map: Map, scene: &Scene, command: &Command) {
        let selected = command.selected_group();
        for (index, ship) in scene.fleet.ships.iter().enumerate() {
            if ship.damage.is_lost() || !scene.is_own(index) || scene.is_merchant(index) {
                continue;
            }
            let group = scene.fleet.group_of(index);
            let is_selected = group.is_some() && group == selected;
            let color = match scene.fleet.side_of(index) {
                Some(Side::Enemy) => ENEMY_COLOR.gamma_multiply(0.7), // revealed
                Some(Side::Neutral) => HARMLESS_COLOR.gamma_multiply(0.7),
                _ if is_selected => SELECTED_COLOR,
                _ => OWN_COLOR,
            };
            if self.layers.routes {
                let strength = if is_selected { 0.8 } else { 0.4 };
                let color = ROUTE_COLOR.gamma_multiply(strength);
                route(painter, map, ship, color);
            }
            ship_mark(painter, map, ship, color);
        }
        for index in 0..scene.fleet.groups.len() {
            let is_shown = map.is_large || selected == Some(index);
            if !self.layers.names || !is_shown || !scene.may_command(index) {
                continue;
            }
            if let Some(center) = scene.fleet.center(index) {
                let color = match scene.fleet.groups[index].side {
                    _ if selected == Some(index) => SELECTED_COLOR,
                    Side::Enemy => ENEMY_COLOR,
                    _ => OWN_COLOR,
                };
                let at = map.to_screen(center) + Size::new(0.0, 11.0);
                let name = &scene.fleet.groups[index].name;
                let font = theme::display(if map.is_large { 13.0 } else { 11.0 });
                painter.text(at, Align2::CENTER_TOP, name, font, color);
            }
        }

        // Merchant ships tell everybody who and where they are.
        for (index, ship) in scene.fleet.ships.iter().enumerate() {
            if ship.damage.is_lost() || !scene.is_merchant(index) {
                continue;
            }
            let color = merchant_color(ship);
            ship_mark(painter, map, ship, color.gamma_multiply(0.8));
            if self.layers.names && command.map.range < NAMES_RANGE {
                label(painter, map.to_screen(ship.position), &ship.name(), color);
            }
        }
    }

    fn paint_contacts(&self, painter: &egui::Painter, map: Map, scene: &Scene, command: &Command) {
        // Ships close to each other share one label, or none could be read.
        let mut labels: Vec<(Pos2, Vec<u32>, String, Color32)> = Vec::new();
        let is_wordy = map.is_large && self.layers.names && command.map.range < NAMES_RANGE;
        for contact in &scene.battle.picture(Side::Ally).contacts {
            let selected = command.contact() == Some(contact.id);
            let color = if selected {
                SELECTED_COLOR
            } else {
                contact_color(contact, scene)
            };
            let is_enemy = scene.is_enemy(contact);
            let at = contact_mark(painter, map, contact, color, is_enemy);
            if !map.is_large && !is_enemy && !selected {
                continue; // no room for the numbers of everybody
            }
            match labels.iter_mut().find(|label| label.0.distance(at) < 12.0) {
                Some((_, ids, _, shared)) => {
                    ids.push(contact.id);
                    // The most important one counts.
                    if [SELECTED_COLOR, ENEMY_COLOR].contains(&color) && *shared != SELECTED_COLOR {
                        *shared = color;
                    }
                }
                None if is_wordy => {
                    let mut text = format!("{} {}", kind(contact), contact.id);
                    if contact.velocity != Vec2::ZERO {
                        text += &format!(", {:.0} kn", contact.velocity.length() / KNOT);
                    }
                    labels.push((at, vec![contact.id], text, color));
                }
                None => labels.push((at, vec![contact.id], contact.id.to_string(), color)),
            }
        }
        for (at, ids, mut text, color) in labels {
            if ids.len() > 1 {
                let ids: Vec<String> = ids.iter().map(u32::to_string).collect();
                text = ids.join(if is_wordy { ", " } else { " " });
                if is_wordy {
                    text = format!("Contacts {text}");
                }
            }
            label(painter, at, &text, color);
        }
    }

    /// Clicks select, or choose where to go.
    fn pointer(
        &self,
        painter: &egui::Painter,
        response: &egui::Response,
        map: Map,
        level: &mut Level,
        scene: &mut Scene,
        command: &mut Command,
    ) {
        let shift = response.ctx.input(|i| i.modifiers.shift);
        let selected = command.selected_group();
        let can_send =
            command.is_plane_selected() || selected.is_some_and(|group| scene.may_command(group));
        let center = command.center(scene).filter(|_| can_send);
        if let Some(at) = response.hover_pos() {
            let place = map.to_world(at);
            if can_send && command.is_choosing_place() {
                if let Some(center) = center {
                    let stroke = Stroke::new(2.0, SELECTED_COLOR);
                    dashes(painter, map.to_screen(center), at, stroke);
                }
                command.describe_place(painter, scene, place, at);
                response.ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            } else if response.dragged() {
                response.ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if let Some(contact) = contact_at(map, at, scene) {
                let picture = scene.battle.picture(Side::Ally);
                if let Some(contact) = picture.contact(contact) {
                    let from = center.unwrap_or(map.center);
                    note(painter, at, &describe_contact(contact, from));
                }
                response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            } else if map.is_large
                && let Some(from) = center
            {
                let way = place - from;
                let text = format!("{:.1} km, {:03.0}°", way.length() / 1000.0, bearing(way));
                // Above the clock.
                let at = map.rect.center_bottom() - Size::new(0.0, STATUS_ROOM - 16.0);
                painter.text(at, Align2::CENTER_BOTTOM, text, theme::display(13.0), WORDS);
            }
        }

        let Some(at) = response.interact_pointer_pos() else {
            return;
        };
        if response.secondary_clicked() && can_send {
            command.send(map.to_world(at), shift, level, scene);
            return;
        }
        if !response.clicked() {
            return;
        }
        if command.is_choosing_place() {
            command.choose_place(map.to_world(at), shift, level, scene);
            return;
        }
        if let Some(contact) = contact_at(map, at, scene) {
            command.select_contact(contact, scene);
            return;
        }
        let plane = scene.fleet.plane_of(Side::Ally);
        let plane = plane.filter(|plane| plane.is_there());
        if plane.is_some_and(|plane| map.to_screen(plane.flat()).distance(at) < CLICK_RADIUS) {
            command.select_plane();
            return;
        }
        let groups = 0..scene.fleet.groups.len();
        let nearest = groups
            .filter(|&group| scene.may_command(group))
            .filter_map(|group| {
                let members = scene.fleet.groups[group].members.iter();
                let distance = members
                    .map(|&ship| map.to_screen(scene.fleet.ships[ship].position).distance(at))
                    .reduce(f32::min)?;
                Some((group, distance))
            })
            .filter(|(_, distance)| *distance < CLICK_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((group, _)) = nearest {
            command.select_group(group);
            return;
        }
        let ships = scene.fleet.ships.iter().enumerate();
        let nearest = ships
            .filter(|(index, ship)| scene.is_merchant(*index) && !ship.damage.is_lost())
            .map(|(_, ship)| (ship.placement, map.to_screen(ship.position).distance(at)))
            .filter(|(_, distance)| *distance < CLICK_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((ship, _)) = nearest {
            command.select_ship(ship);
        }
    }
}

fn zoom_buttons(ui: &mut egui::Ui, view: &mut MapView) {
    if ui.button(" + ").on_hover_text("Look closer").clicked() {
        view.zoom(1.0 / 1.5);
    }
    if ui.button(" − ").on_hover_text("See further").clicked() {
        view.zoom(1.5);
    }
    if view.center.is_some()
        && ui
            .button("Follow")
            .on_hover_text("Back to the selected group")
            .clicked()
    {
        view.follow();
    }
}

/// What the signs mean.
fn legend(ui: &mut egui::Ui) {
    type Sign = fn(&egui::Painter, Pos2);
    let signs: [(Sign, &str); 10] = [
        (
            |painter, at| own_sign(painter, at, OWN_COLOR, false),
            "Own ship",
        ),
        (
            |painter, at| own_sign(painter, at, OWN_COLOR, true),
            "Submarine",
        ),
        (
            |painter, at| diamond(painter, at, ENEMY_COLOR, true, false),
            "Enemy",
        ),
        (
            |painter, at| diamond(painter, at, ENEMY_COLOR, true, true),
            "Submarine",
        ),
        (
            |painter, at| square(painter, at, UNKNOWN_COLOR, true),
            "Unknown",
        ),
        (
            |painter, at| diamond(painter, at, ENEMY_COLOR, false, false),
            "Uncertain",
        ),
        (
            |painter, at| helicopter_mark(painter, at, OWN_COLOR),
            "Helicopter",
        ),
        (
            |painter, at| plane_mark(painter, at, Vec2::X, OWN_COLOR),
            "Patrol plane",
        ),
        (
            |painter, at| {
                painter.circle_stroke(at, 2.0, Stroke::new(1.0, OWN_COLOR));
            },
            "Sonar buoy",
        ),
        (
            |painter, at| {
                painter.circle_filled(at, 2.6, ENEMY_COLOR);
            },
            "Missile",
        ),
    ];
    egui::Grid::new("legend")
        .num_columns(4)
        .min_col_width(0.0)
        .spacing([10.0, 2.0])
        .show(ui, |ui| {
            for (i, (sign, name)) in signs.into_iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(Size::new(18.0, 18.0), Sense::hover());
                sign(ui.painter(), rect.center());
                ui.label(RichText::new(name).small());
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
}

/// Next to the level editor while a level is being built.
fn left(scene: &Scene) -> f32 {
    if scene.reveal { 384.0 } else { 12.0 }
}

/// Where the small map ends on the right, with its frame.
pub fn right(scene: &Scene) -> f32 {
    left(scene) + SIZE + 20.0
}

/// The map follows the selected group, or else the ships near the camera.
fn middle(scene: &Scene, command: &Command) -> Vec2 {
    let selected = command.selected_group();
    let selected = selected.filter(|&group| scene.may_command(group));
    let near = || scene.anchor().and_then(|ship| scene.fleet.group_of(ship));
    let group = selected
        .or_else(near)
        .and_then(|group| scene.fleet.center(group));
    let plane = command
        .center(scene)
        .filter(|_| command.is_plane_selected());
    plane.or(group).unwrap_or_default()
}

/// The number of the contact under the cursor.
fn contact_at(map: Map, at: Pos2, scene: &Scene) -> Option<u32> {
    let contacts = scene.battle.picture(Side::Ally).contacts.iter();
    contacts
        .map(|contact| (contact.id, map.to_screen(contact.position).distance(at)))
        .filter(|(_, distance)| *distance < CLICK_RADIUS)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// Squares that lie still on the sea, and rings around the group with the
/// distance from it.
fn grid(painter: &egui::Painter, map: Map, origin: Vec2, range: f32) {
    // Round numbers, two to five of them.
    let mut step = 10f32.powf((range / 2.0).log10().floor());
    if range / step > 10.0 {
        step *= 5.0;
    } else if range / step > 5.0 {
        step *= 2.0;
    }
    let (from, to) = (map.to_world(map.rect.min), map.to_world(map.rect.max));
    let stroke = Stroke::new(1.0, GRID);
    for i in (from.x / step).ceil() as i32..=(to.x / step).floor() as i32 {
        let x = map.to_screen(Vec2::new(i as f32 * step, 0.0)).x;
        painter.vline(x, map.rect.y_range(), stroke);
    }
    for i in (from.y / step).ceil() as i32..=(to.y / step).floor() as i32 {
        let y = map.to_screen(Vec2::new(0.0, i as f32 * step)).y;
        painter.hline(map.rect.x_range(), y, stroke);
    }

    let center = map.to_screen(origin);
    let size = if map.is_large { 11.0 } else { 9.5 };
    let count = (range / step).floor().max(1.0) as i32;
    for i in 1..=count {
        let radius = i as f32 * step / map.scale;
        painter.circle_stroke(center, radius, Stroke::new(1.0, RINGS));
        let kilometres = i as f32 * step / 1000.0;
        let text = if step < 1000.0 {
            format!("{kilometres:.1}")
        } else if i == count {
            format!("{kilometres:.0} km")
        } else {
            format!("{kilometres:.0}")
        };
        let at = center + Size::angled(-0.95) * radius;
        let font = FontId::proportional(size + 0.5);
        let galley = painter.layout_no_wrap(text, font, WORDS);
        let place = Rect::from_center_size(at, galley.size());
        painter.rect_filled(place.expand(1.0), 0.0, SEA);
        painter.galley(place.min, galley, WORDS);
    }
    // Directions around the outermost ring.
    let radius = count as f32 * step / map.scale;
    let every = if map.is_large { 10 } else { 30 };
    for degrees in (0..360).step_by(every) {
        let way = Size::angled((degrees as f32 - 90.0).to_radians());
        let is_main = degrees % 30 == 0;
        let length = if is_main { 7.0 } else { 4.0 };
        let ends = [center + way * radius, center + way * (radius - length)];
        painter.line_segment(ends, Stroke::new(1.0, RINGS));
        if !is_main || (!map.is_large && degrees % 90 != 0) {
            continue;
        }
        let name = match degrees {
            0 => "N".into(),
            90 => "E".into(),
            180 => "S".into(),
            270 => "W".into(),
            _ => format!("{degrees:03}"),
        };
        let at = center + way * (radius - 15.0);
        painter.text(at, Align2::CENTER_CENTER, name, theme::display(size), WORDS);
    }
}

/// An arrow in the corner that points where the wind blows, and its strength.
fn wind_mark(painter: &egui::Painter, area: Rect, wind: Vec2) {
    let text = format!("Wind {}", wind::describe(wind));
    let font = FontId::proportional(10.5);
    let galley = painter.layout_no_wrap(text, font, WORDS);
    let corner = area.right_top() + Size::new(-22.0 - galley.size().x, 5.0);
    let back = Rect::from_min_max(corner, Pos2::new(area.right(), corner.y + galley.size().y));
    painter.rect_filled(back.expand(3.0), 0.0, SEA);
    painter.galley(corner, galley, WORDS);
    if wind.length() > 0.5 {
        let way = Size::new(wind.x, wind.y).normalized();
        let tail = Pos2::new(area.right() - 11.0, back.center().y) - way * 6.0;
        painter.arrow(tail, way * 12.0, Stroke::new(1.2, WORDS));
    }
}

/// The beam of the radar, with the glow that it leaves behind.
fn sweep(painter: &egui::Painter, center: Pos2, radius: f32, turn: f32) {
    const PARTS: usize = 24;
    const WIDTH: f32 = 0.9;
    let start = turn * std::f32::consts::TAU;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, theme::ACCENT.gamma_multiply(0.05));
    for i in 0..=PARTS {
        let share = i as f32 / PARTS as f32;
        let at = center + Size::angled(start - share * WIDTH) * radius;
        let glow = 0.22 * (1.0 - share) * (1.0 - share);
        mesh.colored_vertex(at, theme::ACCENT.gamma_multiply(glow));
        if i > 0 {
            mesh.add_triangle(0, i as u32, i as u32 + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
    let stroke = Stroke::new(1.2, theme::ACCENT.gamma_multiply(0.5));
    painter.line_segment([center, center + Size::angled(start) * radius], stroke);
}

fn label(painter: &egui::Painter, at: Pos2, text: &str, color: Color32) {
    let at = at + Size::new(8.0, -6.0);
    let font = FontId::proportional(12.0);
    // Dark behind it, or it can't be read on land.
    let shade = Color32::from_black_alpha(170);
    let below = at + Size::splat(1.0);
    painter.text(below, Align2::LEFT_BOTTOM, text, font.clone(), shade);
    painter.text(at, Align2::LEFT_BOTTOM, text, font, color);
}

/// A few words next to the cursor.
fn note(painter: &egui::Painter, at: Pos2, text: &str) {
    let font = FontId::proportional(13.0);
    let galley = painter.layout_no_wrap(text.into(), font, theme::TEXT);
    let mut at = at + Size::new(14.0, 14.0);
    let edge = painter.clip_rect().right() - 6.0;
    at.x =
        at.x.min(edge - galley.size().x)
            .max(painter.clip_rect().left());
    let back = Rect::from_min_size(at, galley.size()).expand(4.0);
    painter.rect_filled(back, 2.0, theme::BACK);
    painter.galley(at, galley, theme::TEXT);
}

fn route(painter: &egui::Painter, map: Map, ship: &Ship, color: Color32) {
    let stroke = Stroke::new(if map.is_large { 2.0 } else { 1.2 }, color);
    let mut from = map.to_screen(ship.position);
    for place in ship.route() {
        let to = map.to_screen(*place);
        // Counted from the end, so that the dashes stay where they are.
        dashes(painter, to, from, stroke);
        from = to;
    }
    if !ship.route().is_empty() {
        painter.circle_stroke(from, 3.5, stroke);
    }
}

/// A dashed line, without the part that is outside the map.
fn dashes(painter: &egui::Painter, from: Pos2, to: Pos2, stroke: Stroke) {
    const DASH: f32 = 5.0;
    const GAP: f32 = 5.0;
    let way = to - from;
    let length = way.length();
    let area = painter.clip_rect().expand(DASH);
    let (mut start, mut end) = (0.0f32, 1.0f32);
    for (at, way, low, high) in [
        (from.x, way.x, area.left(), area.right()),
        (from.y, way.y, area.top(), area.bottom()),
    ] {
        if way.abs() < 1e-3 {
            if at < low || at > high {
                return;
            }
            continue;
        }
        let (a, b) = ((low - at) / way, (high - at) / way);
        start = start.max(a.min(b));
        end = end.min(a.max(b));
    }
    if start >= end || length < 1.0 {
        return;
    }
    // Begin with a whole dash.
    let start = (start * length / (DASH + GAP)).floor() * (DASH + GAP) / length;
    let ends = [from + way * start, from + way * end];
    painter.extend(Shape::dashed_line(&ends, stroke, DASH, GAP));
}

fn leader(painter: &egui::Painter, map: Map, from: Vec2, velocity: Vec2, color: Color32) {
    let ends = [from, from + velocity * LEADER].map(|place| map.to_screen(place));
    painter.line_segment(ends, Stroke::new(1.2, color));
}

/// Round for friends, as on real ones: closed on the surface, open below it.
fn own_sign(painter: &egui::Painter, at: Pos2, color: Color32, is_below: bool) {
    const RADIUS: f32 = 5.5;
    let stroke = Stroke::new(1.6, color);
    if is_below {
        let arc = (0..=12).map(|i| {
            let angle = std::f32::consts::PI * i as f32 / 12.0;
            at + Size::angled(angle) * RADIUS
        });
        painter.line(arc.collect(), stroke);
    } else {
        painter.circle(at, RADIUS, color.gamma_multiply(0.2), stroke);
    }
    painter.circle_filled(at, 1.5, color);
}

/// For enemies. Only the lower half for submarines.
fn diamond(painter: &egui::Painter, at: Pos2, color: Color32, is_certain: bool, is_below: bool) {
    let corner = |x: f32, y: f32| at + Size::new(x, y);
    let stroke = Stroke::new(1.6, color);
    let fill = if is_certain {
        color.gamma_multiply(0.45)
    } else {
        Color32::TRANSPARENT
    };
    if is_below {
        let corners = vec![corner(-6.5, 0.0), corner(0.0, 6.5), corner(6.5, 0.0)];
        painter.add(Shape::convex_polygon(corners.clone(), fill, Stroke::NONE));
        painter.line(corners, stroke);
        painter.circle_filled(at, 1.5, color);
    } else {
        let corners = vec![
            corner(0.0, -6.5),
            corner(6.5, 0.0),
            corner(0.0, 6.5),
            corner(-6.5, 0.0),
        ];
        painter.add(Shape::convex_polygon(corners, fill, stroke));
    }
}

/// For everybody else.
fn square(painter: &egui::Painter, at: Pos2, color: Color32, is_certain: bool) {
    let rect = Rect::from_center_size(at, Size::splat(9.5));
    let fill = color.gamma_multiply(if is_certain { 0.35 } else { 0.0 });
    painter.rect(rect, 0.0, fill, Stroke::new(1.6, color), StrokeKind::Middle);
}

/// Seen from above: a hull and four rotor blades.
fn helicopter_mark(painter: &egui::Painter, at: Pos2, color: Color32) {
    for blade in [Size::new(5.0, 5.0), Size::new(5.0, -5.0)] {
        painter.line_segment([at - blade, at + blade], Stroke::new(1.3, color));
    }
    painter.circle_filled(at, 2.4, color);
}

/// Seen from above: a hull, wings and a tail, pointing where it flies.
fn plane_mark(painter: &egui::Painter, at: Pos2, velocity: Vec2, color: Color32) {
    let way = velocity.normalize_or(-Vec2::Y);
    let forward = Size::new(way.x, way.y);
    let side = forward.rot90();
    let stroke = Stroke::new(1.6, color);
    painter.line_segment([at - forward * 6.0, at + forward * 7.0], stroke);
    for (along, back, half) in [(1.5, -3.0, 8.0), (-5.0, -7.0, 3.0)] {
        for half in [half, -half] {
            let tip = at + forward * back + side * half;
            painter.line_segment([at + forward * along, tip], stroke);
        }
    }
}

fn ship_mark(painter: &egui::Painter, map: Map, ship: &Ship, color: Color32) {
    let at = map.to_screen(ship.position);
    let forward = ship.forward();
    leader(painter, map, ship.position, forward * ship.speed, color);
    let length = ship.hull.length / map.scale;
    if length < TRUE_SIZE {
        own_sign(painter, at, color, ship.is_submerged());
        return;
    }
    let forward = Size::new(forward.x, forward.y) * length * 0.5;
    let side = forward.rot90().normalized() * ship.hull.beam / map.scale * 0.5;
    let corners = vec![
        at + forward,
        at + forward * 0.45 + side,
        at - forward + side * 0.8,
        at - forward - side * 0.8,
        at + forward * 0.45 - side,
    ];
    let fill = color.gamma_multiply(0.4);
    painter.add(Shape::convex_polygon(
        corners,
        fill,
        Stroke::new(1.5, color),
    ));
}

fn contact_mark(
    painter: &egui::Painter,
    map: Map,
    contact: &Contact,
    color: Color32,
    is_enemy: bool,
) -> Pos2 {
    let at = map.to_screen(contact.position);
    // Old news fades.
    let color = color.gamma_multiply((1.0 - contact.age / 900.0).clamp(0.45, 1.0));
    let error = contact.error / map.scale;
    if error > 6.0 {
        let fill = color.gamma_multiply(0.05);
        let stroke = Stroke::new(1.0, color.gamma_multiply(0.5));
        painter.circle(at, error, fill, stroke);
    }
    leader(painter, map, contact.position, contact.velocity, color);
    let is_rough = matches!(contact.source, Source::Passive | Source::Sonar);
    let is_certain = !is_rough && contact.age < 5.0;
    if is_enemy {
        let is_below = contact.class == Some(ShipClass::Submarine);
        diamond(painter, at, color, is_certain, is_below);
    } else {
        square(painter, at, color, is_certain);
    }
    at
}

/// A chart of the land: greener where it is low, with light from the
/// north-west, and paler water where it is shallow.
fn draw_land(context: &egui::Context, seabed: &Seabed) -> Option<(TextureHandle, Vec2, Vec2)> {
    let (from, to) = seabed.bounds()?;
    let step = (to - from) / LAND_PIXELS as f32;
    let place = |i: usize| Vec2::new((i % LAND_PIXELS) as f32, (i / LAND_PIXELS) as f32) + 0.5;
    let heights: Vec<Option<f32>> = (0..LAND_PIXELS * LAND_PIXELS)
        .map(|i| seabed.height(from + step * place(i)))
        .collect();
    let mix = |a: [f32; 3], b: [f32; 3], share: f32| {
        let share = share.clamp(0.0, 1.0);
        [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * share)
    };
    let color = |i: usize| {
        let Some(height) = heights[i] else {
            return Color32::TRANSPARENT;
        };
        if height <= 0.0 {
            let shallow = (1.0 + height / 40.0).clamp(0.0, 1.0);
            let [r, g, b] = mix([5.0, 15.0, 21.0], [18.0, 52.0, 62.0], shallow * shallow);
            return Color32::from_rgb(r as u8, g as u8, b as u8);
        }
        let color = mix([52.0, 70.0, 56.0], [112.0, 112.0, 92.0], height / 600.0);
        let north_west = i.checked_sub(LAND_PIXELS + 1);
        let other = north_west.and_then(|i| heights[i]).unwrap_or(height);
        let light = (1.0 + (height - other) / (step.x * 1.4) * 1.6).clamp(0.6, 1.4);
        let [r, g, b] = color.map(|c| (c * light).min(255.0) as u8);
        Color32::from_rgb(r, g, b)
    };
    let pixels = (0..heights.len()).map(color).collect();
    let image = egui::ColorImage::new([LAND_PIXELS; 2], pixels);
    let texture = context.load_texture("radar land", image, egui::TextureOptions::LINEAR);
    Some((texture, from, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_and_the_world_agree() {
        let rect = Rect::from_min_size(Pos2::ZERO, Size::new(1600.0, 900.0));
        let mut view = MapView::new();
        view.is_open = true;
        view.center = Some(Vec2::new(4000.0, -9000.0));
        let map = Map::new(rect, &view, Vec2::ZERO);
        let place = Vec2::new(12_345.0, -2_345.0);
        assert!(map.to_world(map.to_screen(place)).distance(place) < 1.0);
        // North is up, and the range fits between the edge and the goals.
        let north = map.to_screen(map.center - Vec2::Y * view.range);
        assert!((north.y - rect.top()).abs() < 0.1);
        let south = map.to_screen(map.center + Vec2::Y * view.range);
        assert!((south.y - (rect.bottom() - STATUS_ROOM)).abs() < 0.1);

        view.zoom(1e9);
        assert_eq!(view.range, FURTHEST);
        view.close();
        assert!(!view.is_open && view.center.is_none());
    }
}
