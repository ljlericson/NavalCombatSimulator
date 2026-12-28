//! User interface that belongs to places in the world: finding what is under
//! the cursor, group names above the ships, and lines that show their routes.

use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke};
use glam::{Mat4, Vec2, Vec3, Vec4};

use crate::camera::Camera;
use crate::data::Side;
use crate::scene::{Ray, Scene};

pub const ROUTE_COLOR: Color32 = Color32::from_rgb(120, 220, 255);
pub const OWN_COLOR: Color32 = Color32::from_rgb(110, 190, 255);
pub const ENEMY_COLOR: Color32 = Color32::from_rgb(255, 95, 80);
/// A contact that could be anybody.
pub const UNKNOWN_COLOR: Color32 = Color32::from_rgb(240, 235, 130);
pub const HARMLESS_COLOR: Color32 = Color32::from_rgb(120, 220, 130);
pub const MERCHANT_COLOR: Color32 = Color32::from_rgb(200, 215, 235);
pub const SELECTED_COLOR: Color32 = Color32::from_rgb(255, 200, 90);
/// How close to a distant ship a click has to be, in points.
const CLICK_RADIUS: f32 = 14.0;
/// Metres above the sea.
const LABEL_HEIGHT: f32 = 75.0;
const MARK_HEIGHT: f32 = 50.0;

/// Converts between the world and the screen.
pub struct Viewport {
    rect: Rect,
    camera: Vec3,
    view_proj: Mat4,
    clip_to_offset: Mat4,
}

impl Viewport {
    pub fn new(rect: Rect, camera: &Camera) -> Self {
        let aspect = rect.width() / rect.height().max(1.0);
        Self {
            rect,
            camera: camera.position,
            view_proj: camera.view_proj(aspect),
            clip_to_offset: camera.clip_to_offset(aspect),
        }
    }

    /// `None` behind the camera. Can be outside the window.
    pub fn to_screen(&self, position: Vec3) -> Option<Pos2> {
        let clip = self.view_proj * position.extend(1.0);
        (clip.w > 1.0).then(|| self.clip_to_screen(clip))
    }

    fn clip_to_screen(&self, p: Vec4) -> Pos2 {
        let (x, y) = (p.x / p.w * 0.5 + 0.5, 0.5 - p.y / p.w * 0.5);
        self.rect.min + self.rect.size() * egui::vec2(x, y)
    }

    /// What lies under a point on the screen.
    pub fn ray(&self, at: Pos2) -> Ray {
        let at = (at - self.rect.min) / self.rect.size();
        let ndc = Vec4::new(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.5, 1.0);
        let offset = self.clip_to_offset * ndc;
        Ray {
            origin: self.camera,
            direction: (offset.truncate() / offset.w).normalize(),
        }
    }

    /// The ship at a point on the screen, as an index into the fleet. Ships too
    /// far away to hit exactly only need a click nearby.
    pub fn ship_at(&self, at: Pos2, scene: &Scene) -> Option<usize> {
        let hit = scene.ship_on(&self.ray(at));
        hit.or_else(|| {
            let distance = |ship: usize| {
                let position = scene.fleet.ships[ship].world_position();
                Some(self.to_screen(position)?.distance(at))
            };
            (0..scene.fleet.ships.len())
                .filter(|&ship| !scene.fleet.ships[ship].damage.is_lost())
                .filter_map(|ship| Some((ship, distance(ship)?)))
                .filter(|(ship, distance)| {
                    let position = scene.fleet.ships[*ship].world_position();
                    *distance < CLICK_RADIUS && scene.can_see(position)
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(ship, _)| ship)
        })
    }

    /// The contact whose mark is at a point on the screen, by its number.
    pub fn contact_at(&self, at: Pos2, scene: &Scene) -> Option<u32> {
        let contacts = scene.battle.picture(Side::Ally).contacts.iter();
        contacts
            .filter_map(|contact| Some((contact.id, self.mark(contact.position)?.distance(at))))
            .filter(|(_, distance)| *distance < CLICK_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    /// Where the mark of a ship goes, if it is in view.
    pub fn mark(&self, place: Vec2) -> Option<Pos2> {
        self.to_screen(Vec3::new(place.x, MARK_HEIGHT, place.y))
            .filter(|at| self.rect.contains(*at))
    }

    pub fn text(&self, painter: &egui::Painter, at: Pos2, text: &str, color: Color32) {
        let font = FontId::proportional(14.0);
        painter.text(at, Align2::CENTER_BOTTOM, text, font, color);
    }

    /// A circle on the sea.
    pub fn circle(&self, painter: &egui::Painter, center: Vec2, radius: f32, stroke: Stroke) {
        const PARTS: usize = 64;
        let point = |i: usize| {
            let angle = std::f32::consts::TAU * i as f32 / PARTS as f32;
            center + Vec2::from_angle(angle) * radius
        };
        for i in 0..PARTS {
            self.line(painter, point(i), point(i + 1), stroke);
        }
    }

    /// A line on the sea.
    pub fn line(&self, painter: &egui::Painter, from: Vec2, to: Vec2, stroke: Stroke) {
        // Cut off what is behind the camera; `w` is the distance ahead.
        const NEAR: f32 = 1.0;
        let clip = |p: Vec2| self.view_proj * Vec4::new(p.x, 0.0, p.y, 1.0);
        let (mut a, mut b) = (clip(from), clip(to));
        if a.w < NEAR && b.w < NEAR {
            return;
        }
        if a.w < NEAR {
            a = a.lerp(b, (NEAR - a.w) / (b.w - a.w));
        } else if b.w < NEAR {
            b = b.lerp(a, (NEAR - b.w) / (a.w - b.w));
        }
        painter.line_segment([self.clip_to_screen(a), self.clip_to_screen(b)], stroke);
    }
}

/// Where every ship is going, as far as the player may know.
pub fn draw_routes(painter: &egui::Painter, view: &Viewport, scene: &Scene) {
    let stroke = Stroke::new(1.5, ROUTE_COLOR);
    for (index, ship) in scene.fleet.ships.iter().enumerate() {
        if !scene.is_own(index) {
            continue;
        }
        let mut from = ship.position;
        for &to in ship.route() {
            view.line(painter, from, to, stroke);
            from = to;
        }
        if let Some(goal) = ship.route().last()
            && let Some(at) = view.to_screen(Vec3::new(goal.x, 0.0, goal.y))
        {
            painter.circle_stroke(at, 5.0, stroke);
        }
    }
}

/// The name of each group above its ships. Returns the one that was clicked.
pub fn group_labels(
    context: &egui::Context,
    view: &Viewport,
    scene: &Scene,
    selected: Option<usize>,
) -> Option<usize> {
    let mut clicked = None;
    for (index, group) in scene.fleet.groups.iter().enumerate() {
        if !scene.may_command(index) {
            continue;
        }
        let Some(center) = scene.fleet.center(index) else {
            continue; // no ships
        };
        let Some(at) = view.to_screen(Vec3::new(center.x, LABEL_HEIGHT, center.y)) else {
            continue;
        };
        if !view.rect.contains(at) {
            continue;
        }
        let color = if selected == Some(index) {
            SELECTED_COLOR
        } else if group.side == Side::Enemy {
            ENEMY_COLOR
        } else {
            Color32::WHITE
        };
        let area = egui::Area::new(egui::Id::unique(("group label", index)))
            .order(egui::Order::Background) // below every window
            .fixed_pos(at)
            .pivot(Align2::CENTER_BOTTOM)
            .constrain(false)
            .show(context, |ui| {
                let text = egui::RichText::new(&group.name)
                    .font(FontId::proportional(16.0))
                    .color(color);
                let button = egui::Button::new(text)
                    .fill(Color32::from_black_alpha(150))
                    .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
                    .wrap_mode(egui::TextWrapMode::Extend);
                ui.add(button).on_hover_text("Click to give orders")
            });
        if area.inner.clicked() {
            clicked = Some(index);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_and_the_world_agree() {
        let mut camera = Camera::new();
        camera.visit(Vec2::new(500.0, -800.0), 400.0);
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), egui::vec2(1200.0, 700.0));
        let view = Viewport::new(rect, &camera);
        let point = Vec3::new(560.0, 0.0, -820.0);
        let ray = view.ray(view.to_screen(point).unwrap());
        let on_sea = ray.origin + ray.direction * (ray.origin.y / -ray.direction.y);
        assert!(on_sea.distance(point) < 0.5, "{on_sea}");
        assert!(view.to_screen(camera.position + Vec3::Z * 900.0).is_none());
    }
}
