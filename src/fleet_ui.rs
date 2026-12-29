//! The list of the player's groups: what each of them is doing and how it is,
//! and the quickest way to give it orders.

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, FontId, Rect, ScrollArea, Sense, Ui, vec2};

use crate::combat::fire_control::Answer;
use crate::command::{Command, order_text};
use crate::data::Side;
use crate::orders::{Depth, SonarMode};
use crate::scene::Scene;
use crate::theme;
use crate::world_ui::{ENEMY_COLOR, SELECTED_COLOR};

const WIDTH: f32 = 236.0;
const HEIGHT: f32 = 50.0;
/// Points at the bottom that the map needs.
const MAP_ROOM: f32 = 420.0;

pub fn show(context: &egui::Context, scene: &mut Scene, command: &mut Command) {
    let groups: Vec<usize> = (0..scene.fleet.groups.len())
        .filter(|&group| scene.may_command(group) && scene.fleet.center(group).is_some())
        .collect();
    if groups.is_empty() {
        return;
    }
    let height = (context.content_rect().height() - MAP_ROOM).max(HEIGHT * 2.0);
    let panel = egui::Area::new(egui::Id::unique("fleet"))
        .fixed_pos([12.0, 12.0])
        .show(context, |ui| {
            theme::frame().show(ui, |ui| {
                ui.set_width(WIDTH);
                theme::make_room(ui, height);
                ui.label(theme::title("Your groups"));
                ScrollArea::vertical().max_height(height).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for group in groups {
                        let card = card(ui, group, scene, command);
                        if card.clicked() {
                            command.select_group(group);
                        }
                        if card.double_clicked() {
                            command.look_at(group, scene);
                        }
                    }
                });
            })
        });
    theme::brackets(context, &panel.response, theme::EDGE);
}

/// What needs the player's attention, and its colour.
fn news(index: usize, scene: &Scene) -> Option<(String, Color32)> {
    let fire = &scene.battle.fire;
    let mut alerts = fire.alerts.iter();
    let alert = alerts.find(|a| a.side == Side::Ally && a.group == index && !a.threats.is_empty());
    if let Some(alert) = alert {
        let what = match alert.answer {
            Answer::Undecided if !scene.fleet.groups[index].automatic => "Decide",
            _ => "Impact",
        };
        let text = format!("Missiles! {what} in {:.0} s", alert.time_left);
        return Some((text, ENEMY_COLOR));
    }
    let members = &scene.fleet.groups[index].members;
    if members.iter().any(|&s| scene.fleet.ships[s].is_evading()) {
        return Some(("Running from a torpedo".into(), ENEMY_COLOR));
    }
    let mut requests = fire.requests.iter();
    requests
        .any(|request| request.side == Side::Ally && request.group == index)
        .then(|| ("Asks for permission to fire".into(), SELECTED_COLOR))
}

fn card(ui: &mut Ui, index: usize, scene: &Scene, command: &Command) -> egui::Response {
    let group = &scene.fleet.groups[index];
    let ships = || group.members.iter().map(|&ship| &scene.fleet.ships[ship]);
    let is_selected = command.selected_group() == Some(index);
    let news = news(index, scene);

    let size = vec2(ui.available_width(), HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    let fill = match (is_selected, response.hovered()) {
        (true, _) => theme::CHOSEN.gamma_multiply(0.75).to_opaque(),
        (_, true) => theme::CARD_HOVERED,
        _ => theme::CARD,
    };
    painter.rect_filled(rect, 2.0, fill);
    let strip = match &news {
        Some((_, color)) => *color,
        None if is_selected => SELECTED_COLOR,
        None => theme::EDGE,
    };
    painter.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, HEIGHT)), 0.0, strip);

    // What it is up to, from right to left.
    let mut tags: Vec<(&str, Color32)> = Vec::new();
    if group.attack.is_some() {
        tags.push(("ATTACK", ENEMY_COLOR));
    }
    if group.automatic {
        tags.push(("AUTO", theme::GOOD));
    }
    if group.members.iter().any(|&ship| scene.fleet.radar_on(ship)) {
        tags.push(("RADAR", theme::ACCENT));
    }
    if group.sonar == SonarMode::Active {
        tags.push(("SONAR", theme::ACCENT));
    }
    if ships().any(|ship| ship.hull.dive.is_some()) {
        tags.push(match group.depth {
            Depth::Deep => ("DEEP", theme::DIM),
            Depth::Periscope => ("PERISCOPE", theme::DIM),
            Depth::Surface => ("SURFACE", theme::DIM),
        });
    }
    let mut right = rect.right() - 6.0;
    for (text, color) in tags {
        right = theme::tag(&painter, egui::pos2(right, rect.top() + 6.0), text, color) - 3.0;
    }

    let left = rect.left() + 11.0;
    let line = |text: String, font: FontId, color: Color32, y: f32, end: f32| {
        let mut job = LayoutJob::single_section(text, TextFormat::simple(font, color));
        job.wrap = TextWrapping::truncate_at_width((end - left).max(10.0));
        let galley = painter.layout_job(job);
        painter.galley(egui::pos2(left, rect.top() + y), galley, color);
    };
    let name = if is_selected {
        SELECTED_COLOR
    } else {
        Color32::WHITE
    };
    line(group.name.clone(), theme::display(14.0), name, 4.0, right);
    let (text, color) = news.unwrap_or_else(|| {
        let count = group.members.len();
        let what = if count == 1 { "ship" } else { "ships" };
        let doing = group.orders().next();
        let doing = doing.map_or("waiting for orders".into(), |order| {
            order_text(order, index, &scene.fleet)
        });
        let color = if is_selected { theme::TEXT } else { theme::DIM };
        (format!("{count} {what}, {doing}"), color)
    });
    let small = FontId::proportional(12.5);
    line(text, small, color, 24.0, rect.right() - 6.0);

    // One bar for each ship.
    let count = group.members.len() as f32;
    let width = (rect.width() - 17.0 - (count - 1.0) * 3.0) / count;
    for (i, ship) in ships().enumerate() {
        let at = egui::pos2(left + i as f32 * (width + 3.0), rect.bottom() - 7.0);
        let bar = Rect::from_min_size(at, vec2(width, 3.0));
        let hull = if ship.damage.is_out_of_action() {
            0.0
        } else {
            ship.damage.hull.clamp(0.0, 1.0)
        };
        painter.rect_filled(bar, 1.0, theme::DANGER);
        let left = Rect::from_min_size(at, vec2(width * hull, 3.0));
        let color = if hull > 0.6 {
            theme::GOOD
        } else {
            SELECTED_COLOR
        };
        painter.rect_filled(left, 1.0, color);
    }
    response.on_hover_text("Click to give orders, double click to look at it")
}
