//! The radar scope: a map with north at the top that shows only what the
//! player's side knows. Clicking a contact selects it, and destinations can be
//! chosen here too, because the camera can't leave the ships.

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2 as Size};
use glam::Vec2;

use crate::combat::sensors::{self, Contact, Source};
use crate::combat::sonar;
use crate::combat_ui::{contact_color, merchant_color};
use crate::command::Command;
use crate::data::{Level, Side};
use crate::navigation::Seabed;
use crate::scene::Scene;
use crate::ship::Ship;
use crate::taskforce::Area;
use crate::world_ui::{ENEMY_COLOR, HARMLESS_COLOR, OWN_COLOR, ROUTE_COLOR, SELECTED_COLOR};

/// Width and height on the screen, in points.
const SIZE: f32 = 300.0;
/// Metres from the middle to the edge.
const NEAREST: f32 = 2_000.0;
const FURTHEST: f32 = 100_000.0;
/// Pixels along each side of the map of the land.
const LAND_PIXELS: usize = 512;
/// The line ahead of a ship shows where it will be after this many seconds.
const LEADER: f32 = 180.0;
/// Seconds until reports from before the battle are worthless.
const INTEL_LIFE: f32 = 3600.0;
/// How far from a contact a click may be, in points.
const CLICK_RADIUS: f32 = 12.0;
/// Names of merchant ships are only shown when zoomed in this far, in metres.
const NAMES_RANGE: f32 = 30_000.0;

const BACKGROUND: Color32 = Color32::from_rgb(6, 18, 20);
const LINES: Color32 = Color32::from_rgb(38, 78, 74);
const INTEL_COLOR: Color32 = Color32::from_rgb(230, 150, 90);
const CHAFF_COLOR: Color32 = Color32::from_rgb(200, 215, 225);
const SONAR_COLOR: Color32 = Color32::from_rgb(90, 130, 230);
const WORDS: Color32 = Color32::from_rgb(110, 160, 150);

pub struct RadarScope {
    range: f32,
    /// A picture of the land and the area it covers.
    land: Option<(TextureHandle, Vec2, Vec2)>,
    land_is_current: bool,
}

/// Converts between the scope and the world.
#[derive(Clone, Copy)]
struct Map {
    rect: Rect,
    center: Vec2,
    /// Metres per point.
    scale: f32,
}

impl Map {
    fn to_screen(self, place: Vec2) -> Pos2 {
        let way = (place - self.center) / self.scale;
        self.rect.center() + Size::new(way.x, way.y)
    }

    fn to_world(self, at: Pos2) -> Vec2 {
        let way = at - self.rect.center();
        self.center + Vec2::new(way.x, way.y) * self.scale
    }
}

impl RadarScope {
    pub fn new() -> Self {
        Self {
            range: 50_000.0,
            land: None,
            land_is_current: false,
        }
    }

    /// The land may have changed.
    pub fn reset(&mut self) {
        self.land_is_current = false;
    }

    /// Zoom out until all of these areas are in view.
    pub fn cover(&mut self, areas: &[Area], scene: &Scene, command: &Command) {
        let middle = middle(scene, command);
        for area in areas {
            let edge = (area.position - middle).abs().max_element() + area.radius;
            self.range = self.range.max(edge * 1.2);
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
        let corner = context.content_rect().left_bottom();
        // Next to the level editor while a level is being built.
        let (id, left) = match scene.reveal {
            true => ("radar in editor", 384.0),
            false => ("radar", 12.0),
        };
        egui::Window::new("Radar")
            .id(egui::Id::unique(id))
            .default_pos(corner + Size::new(left, -12.0))
            .pivot(Align2::LEFT_BOTTOM)
            .resizable(false)
            .auto_sized()
            .show(context, |ui| {
                ui.horizontal(|ui| {
                    if ui.button(" − ").on_hover_text("See further").clicked() {
                        self.range *= 1.5;
                    }
                    if ui.button(" + ").on_hover_text("Look closer").clicked() {
                        self.range /= 1.5;
                    }
                    ui.label(format!("{:.0} km to the edge", self.range / 1000.0));
                });
                let (rect, response) =
                    ui.allocate_exact_size(Size::splat(SIZE), Sense::click_and_drag());
                if response.contains_pointer() {
                    let scroll = ui.input(|i| i.smooth_scroll_delta().y);
                    self.range *= (-scroll * 0.004).exp();
                }
                self.range = self.range.clamp(NEAREST, FURTHEST);
                let map = Map {
                    rect,
                    center: middle(scene, command),
                    scale: self.range * 2.0 / SIZE,
                };
                let painter = ui.painter_at(rect);
                self.paint(&painter, map, scene, command, intel);
                click(&response, map, level, scene, command);
                let hint = if command.is_choosing_place() {
                    "Click where the group should go"
                } else {
                    "Scroll to zoom, click a contact to select it"
                };
                ui.weak(hint);
            });
    }

    fn paint(
        &self,
        painter: &egui::Painter,
        map: Map,
        scene: &Scene,
        command: &Command,
        intel: &[Area],
    ) {
        painter.rect_filled(map.rect, 4.0, BACKGROUND);
        if let Some((texture, from, to)) = &self.land {
            let place = Rect::from_min_max(map.to_screen(*from), map.to_screen(*to));
            let all = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.image(texture.id(), place, all, Color32::WHITE);
        }
        rings(painter, map, self.range);

        for zone in &scene.battle.scenario.battle.zones {
            let at = map.to_screen(zone.position.into());
            let stroke = Stroke::new(1.5, SELECTED_COLOR);
            painter.circle_stroke(at, zone.radius / map.scale, stroke);
            label(painter, at, &zone.name, SELECTED_COLOR);
        }

        // Reports from before the battle fade as they get old.
        let age = scene.battle.scenario.time / INTEL_LIFE;
        for area in intel.iter().filter(|_| age < 1.0) {
            let at = map.to_screen(area.position);
            let color = INTEL_COLOR.gamma_multiply(1.0 - age * 0.8);
            let radius = area.radius / map.scale;
            painter.circle(
                at,
                radius,
                color.gamma_multiply(0.08),
                Stroke::new(1.0, color),
            );
            label(painter, at, &area.name, color);
        }
        for cloud in scene.battle.decoys.known_to(Side::Ally, &scene.fleet) {
            let at = map.to_screen(cloud.position);
            let radius = (cloud.radius() / map.scale).max(1.5);
            let color = CHAFF_COLOR.gamma_multiply(0.25 + 0.35 * cloud.strength());
            painter.circle_filled(at, radius, color);
        }

        // How far the selected group can see, and be heard.
        let group = command
            .selected_group()
            .and_then(|g| scene.fleet.groups.get(g));
        for &index in group.iter().flat_map(|group| &group.members) {
            let ship = &scene.fleet.ships[index];
            let reach = sonar::reach(ship);
            if scene.is_own(index) && reach > 0.0 {
                let stroke = Stroke::new(1.0, SONAR_COLOR.gamma_multiply(0.6));
                painter.circle_stroke(map.to_screen(ship.position), reach / map.scale, stroke);
            }
            if scene.is_own(index) && scene.fleet.radar_on(index) {
                let (seen, heard) = sensors::radar_reach(ship);
                let at = map.to_screen(ship.position);
                let stroke = |color: Color32| Stroke::new(1.0, color.gamma_multiply(0.5));
                painter.circle_stroke(at, seen / map.scale, stroke(OWN_COLOR));
                painter.circle_stroke(at, heard / map.scale, stroke(ENEMY_COLOR));
            }
        }

        for (index, ship) in scene.fleet.ships.iter().enumerate() {
            if ship.damage.is_lost() || !scene.is_own(index) {
                continue;
            }
            let side = scene.fleet.side_of(index);
            let color = match side {
                _ if scene.is_merchant(index) => continue,
                Some(Side::Enemy) => ENEMY_COLOR.gamma_multiply(0.6), // revealed
                Some(Side::Neutral) => HARMLESS_COLOR.gamma_multiply(0.6),
                _ if group.is_some_and(|g| g.members.contains(&index)) => SELECTED_COLOR,
                _ => OWN_COLOR,
            };
            let mut from = map.to_screen(ship.position);
            for place in ship.route() {
                let to = map.to_screen(*place);
                let stroke = Stroke::new(1.0, ROUTE_COLOR.gamma_multiply(0.5));
                painter.line_segment([from, to], stroke);
                from = to;
            }
            ship_mark(painter, map, ship, color);
        }

        // Merchant ships tell everybody who and where they are.
        for (index, ship) in scene.fleet.ships.iter().enumerate() {
            if ship.damage.is_lost() || !scene.is_merchant(index) {
                continue;
            }
            let color = merchant_color(ship);
            ship_mark(painter, map, ship, color.gamma_multiply(0.8));
            if self.range < NAMES_RANGE {
                label(painter, map.to_screen(ship.position), &ship.name(), color);
            }
        }

        // Ships close to each other share one label, or none could be read.
        let mut labels: Vec<(Pos2, String, Color32)> = Vec::new();
        for contact in &scene.battle.picture(Side::Ally).contacts {
            let selected = command.contact() == Some(contact.id);
            let color = if selected {
                SELECTED_COLOR
            } else {
                contact_color(contact, scene)
            };
            let at = contact_mark(painter, map, contact, color);
            match labels.iter_mut().find(|label| label.0.distance(at) < 12.0) {
                Some((_, text, shared)) => {
                    *text += &format!(" {}", contact.id);
                    // The most important one counts.
                    if [SELECTED_COLOR, ENEMY_COLOR].contains(&color) && *shared != SELECTED_COLOR {
                        *shared = color;
                    }
                }
                None => labels.push((at, contact.id.to_string(), color)),
            }
        }
        for (at, text, color) in labels {
            label(painter, at, &text, color);
        }
        for missile in &scene.battle.projectiles.flying {
            if !missile.is_noticed_by(Side::Ally) {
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
            painter.circle_filled(at, 1.8, color);
        }

        let camera = scene.camera.position;
        let at = map.to_screen(Vec2::new(camera.x, camera.z));
        let forward = scene.camera.forward();
        let forward = Size::new(forward.x, forward.z).normalized() * 16.0;
        for side in [-0.5, 0.5] {
            let edge = egui::emath::Rot2::from_angle(side) * forward;
            let stroke = Stroke::new(1.0, Color32::from_white_alpha(120));
            painter.line_segment([at, at + edge], stroke);
        }
    }
}

/// The scope follows the selected group, or else the ships near the camera.
fn middle(scene: &Scene, command: &Command) -> Vec2 {
    let selected = command.selected_group();
    let selected = selected.filter(|&group| scene.may_command(group));
    let near = || scene.anchor().and_then(|ship| scene.fleet.group_of(ship));
    selected
        .or_else(near)
        .and_then(|group| scene.fleet.center(group))
        .unwrap_or_default()
}

fn click(
    response: &egui::Response,
    map: Map,
    level: &mut Level,
    scene: &mut Scene,
    command: &mut Command,
) {
    let Some(at) = response.interact_pointer_pos() else {
        return;
    };
    if !response.clicked() {
        return;
    }
    if command.is_choosing_place() {
        let shift = response.ctx.input(|i| i.modifiers.shift);
        command.choose_place(map.to_world(at), shift, level, scene);
        return;
    }
    let contacts = scene.battle.picture(Side::Ally).contacts.iter();
    let nearest = contacts
        .map(|contact| (contact.id, map.to_screen(contact.position).distance(at)))
        .filter(|(_, distance)| *distance < CLICK_RADIUS)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((contact, _)) = nearest {
        command.select_contact(contact, scene);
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

fn rings(painter: &egui::Painter, map: Map, range: f32) {
    // Round numbers, two to five of them.
    let mut step = 10f32.powf((range / 2.0).log10().floor());
    if range / step > 10.0 {
        step *= 5.0;
    } else if range / step > 5.0 {
        step *= 2.0;
    }
    let center = map.rect.center();
    let stroke = Stroke::new(1.0, LINES);
    let mut distance = step;
    while distance < range * 1.42 {
        let radius = distance / map.scale;
        painter.circle_stroke(center, radius, stroke);
        painter.text(
            center + Size::new(0.0, -radius),
            Align2::CENTER_BOTTOM,
            format!("{:.0}", distance / 1000.0),
            FontId::proportional(10.0),
            WORDS,
        );
        distance += step;
    }
    let rect = map.rect;
    for (name, at, align) in [
        ("N", rect.center_top(), Align2::CENTER_TOP),
        ("E", rect.right_center(), Align2::RIGHT_CENTER),
        ("S", rect.center_bottom(), Align2::CENTER_BOTTOM),
        ("W", rect.left_center(), Align2::LEFT_CENTER),
    ] {
        painter.text(at, align, name, FontId::proportional(13.0), WORDS);
    }
}

fn label(painter: &egui::Painter, at: Pos2, text: &str, color: Color32) {
    let at = at + Size::new(7.0, -7.0);
    let font = FontId::proportional(11.0);
    painter.text(at, Align2::LEFT_BOTTOM, text, font, color);
}

fn leader(painter: &egui::Painter, map: Map, from: Vec2, velocity: Vec2, color: Color32) {
    let ends = [from, from + velocity * LEADER].map(|place| map.to_screen(place));
    painter.line_segment(ends, Stroke::new(1.0, color));
}

fn ship_mark(painter: &egui::Painter, map: Map, ship: &Ship, color: Color32) {
    let at = map.to_screen(ship.position);
    leader(
        painter,
        map,
        ship.position,
        ship.forward() * ship.speed,
        color,
    );
    let forward = ship.forward();
    let forward = Size::new(forward.x, forward.y);
    let side = forward.rot90();
    let corners = vec![
        at + forward * 6.0,
        at - forward * 4.0 + side * 3.5,
        at - forward * 4.0 - side * 3.5,
    ];
    painter.add(egui::Shape::convex_polygon(corners, color, Stroke::NONE));
}

fn contact_mark(painter: &egui::Painter, map: Map, contact: &Contact, color: Color32) -> Pos2 {
    let at = map.to_screen(contact.position);
    // Old news fades.
    let color = color.gamma_multiply((1.0 - contact.age / 900.0).clamp(0.45, 1.0));
    let error = contact.error / map.scale;
    if error > 6.0 {
        painter.circle_stroke(at, error, Stroke::new(1.0, color.gamma_multiply(0.5)));
    }
    leader(painter, map, contact.position, contact.velocity, color);
    let corners = [(0.0, -6.0), (6.0, 0.0), (0.0, 6.0), (-6.0, 0.0)];
    let corners: Vec<Pos2> = corners.map(|(x, y)| at + Size::new(x, y)).into();
    let is_rough = matches!(contact.source, Source::Passive | Source::Sonar);
    let certain = !is_rough && contact.age < 5.0;
    painter.add(if certain {
        egui::Shape::convex_polygon(corners, color, Stroke::NONE)
    } else {
        egui::Shape::closed_line(corners, Stroke::new(1.5, color))
    });
    at
}

fn draw_land(context: &egui::Context, seabed: &Seabed) -> Option<(TextureHandle, Vec2, Vec2)> {
    const LAND: Color32 = Color32::from_rgb(58, 72, 50);
    const HILLS: Color32 = Color32::from_rgb(84, 88, 66);
    const SHALLOWS: Color32 = Color32::from_rgb(14, 40, 44);
    let (from, to) = seabed.bounds()?;
    let step = (to - from) / LAND_PIXELS as f32;
    let mut pixels = Vec::with_capacity(LAND_PIXELS * LAND_PIXELS);
    for row in 0..LAND_PIXELS {
        for column in 0..LAND_PIXELS {
            let place = from + step * (Vec2::new(column as f32, row as f32) + 0.5);
            pixels.push(match seabed.height(place) {
                Some(height) if height > 200.0 => HILLS,
                Some(height) if height > 0.0 => LAND,
                Some(height) if height > -12.0 => SHALLOWS,
                _ => Color32::TRANSPARENT,
            });
        }
    }
    let image = egui::ColorImage::new([LAND_PIXELS; 2], pixels);
    let texture = context.load_texture("radar land", image, egui::TextureOptions::LINEAR);
    Some((texture, from, to))
}
