//! User interface that belongs to places in the world: finding what is under
//! the cursor, and group names above the ships. Lines on the sea are drawn with the
//! world instead: see `sea_lines.rs`.

use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke};
use glam::{Mat4, Vec2, Vec3, Vec4};

use crate::camera::Camera;
use crate::command::Command;
use crate::data::Side;
use crate::scene::{Ray, Scene};
use crate::theme;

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
/// Metres above the plane.
const PLANE_LABEL_HEIGHT: f32 = 14.0;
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
}

/// Which label was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    None,
    Group(usize),
    Plane,
}

/// The name of each group above its ships, and of the plane from the airbase.
pub fn labels(context: &egui::Context, view: &Viewport, scene: &Scene, command: &Command) -> Label {
    let mut clicked = Label::None;
    let plane = scene.fleet.plane_of(Side::Ally);
    // Not in front of it while the camera is with it.
    let plane = plane.filter(|plane| plane.is_there() && !scene.is_watching());
    if let Some(plane) = plane {
        let place = plane.position + Vec3::Y * PLANE_LABEL_HEIGHT;
        let color = match command.is_plane_selected() {
            true => SELECTED_COLOR,
            false => Color32::WHITE,
        };
        if label(
            context,
            view,
            place,
            &plane.airframe.name,
            color,
            usize::MAX,
        ) {
            clicked = Label::Plane;
        }
    }
    for (index, group) in scene.fleet.groups.iter().enumerate() {
        if !scene.may_command(index) {
            continue;
        }
        let Some(center) = scene.fleet.center(index) else {
            continue; // no ships
        };
        let color = if command.selected_group() == Some(index) {
            SELECTED_COLOR
        } else if group.side == Side::Enemy {
            ENEMY_COLOR
        } else {
            Color32::WHITE
        };
        let place = Vec3::new(center.x, LABEL_HEIGHT, center.y);
        if label(context, view, place, &group.name, color, index) {
            clicked = Label::Group(index);
        }
    }
    clicked
}

/// Returns true if it was clicked.
fn label(
    context: &egui::Context,
    view: &Viewport,
    place: Vec3,
    name: &str,
    color: Color32,
    id: usize,
) -> bool {
    let at = view.to_screen(place);
    let Some(at) = at.filter(|at| view.rect.contains(*at)) else {
        return false;
    };
    let area = egui::Area::new(egui::Id::unique(("group label", id)))
        .order(egui::Order::Background) // below every window
        .fixed_pos(at)
        .pivot(Align2::CENTER_BOTTOM)
        .constrain(false)
        .show(context, |ui| {
            let text = egui::RichText::new(name)
                .font(theme::display(14.0))
                .color(color);
            let button = egui::Button::new(text)
                .fill(theme::BACK.gamma_multiply(0.75))
                .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
                .wrap_mode(egui::TextWrapMode::Extend);
            ui.add(button).on_hover_text("Click to give orders")
        });
    area.inner.clicked()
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
