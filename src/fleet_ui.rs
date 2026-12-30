//! The list of the player's groups, and of the plane that was called in: what
//! each of them is doing and how it is, and the quickest way to give it orders.

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, FontId, Rect, ScrollArea, Sense, Ui, vec2};

use crate::combat::fire_control::Answer;
use crate::combat::planes::{Activity, ITSELF};
use crate::command::{Command, order_text, plane_doing};
use crate::data::Side;
use crate::orders::{Depth, SonarMode};
use crate::scene::Scene;
use crate::theme;
use crate::world_ui::{ENEMY_COLOR, SELECTED_COLOR};

const WIDTH: f32 = 236.0;
const HEIGHT: f32 = 50.0;
/// Points at the bottom that the map needs.
const MAP_ROOM: f32 = 420.0;

/// The groups in the list, which the number keys select.
pub fn listed(scene: &Scene) -> Vec<usize> {
    (0..scene.fleet.groups.len())
        .filter(|&group| scene.may_command(group) && scene.fleet.center(group).is_some())
        .collect()
}

pub fn show(context: &egui::Context, scene: &mut Scene, command: &mut Command) {
    let groups = listed(scene);
    let count = groups.len();
    let plane = scene.fleet.plane_of(Side::Ally);
    let has_plane = plane.is_some_and(|plane| plane.is_called());
    if groups.is_empty() && !has_plane {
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
                    for (place, group) in groups.into_iter().enumerate() {
                        let card = card(ui, place, group, scene, command);
                        if card.clicked() {
                            command.select_group(group);
                        }
                        if card.double_clicked() {
                            command.look_at(group, scene);
                        }
                    }
                    if has_plane {
                        let card = plane_card(ui, count, scene, command);
                        if card.as_ref().is_some_and(|card| card.clicked()) {
                            command.select_plane();
                        }
                        if card.is_some_and(|card| card.double_clicked()) {
                            command.look_at_plane(scene);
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

/// What a card shows.
struct Card {
    /// In the list, for its key.
    place: usize,
    name: String,
    is_selected: bool,
    /// What it is doing.
    doing: String,
    /// Shown instead, if there are any.
    news: Option<(String, Color32)>,
    /// From right to left.
    tags: Vec<(&'static str, Color32)>,
    /// How full each of the bars is, its colour, and what is behind it.
    bars: Vec<(f32, Color32, Color32)>,
}

fn card(
    ui: &mut Ui,
    place: usize,
    index: usize,
    scene: &Scene,
    command: &Command,
) -> egui::Response {
    let group = &scene.fleet.groups[index];
    let ships = || group.members.iter().map(|&ship| &scene.fleet.ships[ship]);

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

    let count = group.members.len();
    let what = if count == 1 { "ship" } else { "ships" };
    let doing = group.orders().next();
    let doing = doing.map_or("waiting for orders".into(), |order| {
        order_text(order, index, &scene.fleet)
    });
    // One bar for each ship.
    let bars = ships().map(|ship| {
        let hull = if ship.damage.is_out_of_action() {
            0.0
        } else {
            ship.damage.hull.clamp(0.0, 1.0)
        };
        let color = if hull > 0.6 {
            theme::GOOD
        } else {
            SELECTED_COLOR
        };
        (hull, color, theme::DANGER)
    });
    let card = Card {
        place,
        name: group.name.clone(),
        is_selected: command.selected_group() == Some(index),
        doing: format!("{count} {what}, {doing}"),
        news: news(index, scene),
        tags,
        bars: bars.collect(),
    };
    draw(ui, &card)
}

/// The plane from the airbase, while it is one of the groups.
fn plane_card(
    ui: &mut Ui,
    place: usize,
    scene: &Scene,
    command: &Command,
) -> Option<egui::Response> {
    let plane = scene.fleet.plane_of(Side::Ally)?;
    let requests = &scene.battle.fire.requests;
    let asks = requests
        .iter()
        .any(|request| request.side == Side::Ally && request.group == ITSELF);
    let news = match plane.activity() {
        Activity::Evading | Activity::Lost => Some((plane_doing(plane), ENEMY_COLOR)),
        _ if asks => Some(("Asks for permission to fire".into(), SELECTED_COLOR)),
        _ => None,
    };
    let mut tags: Vec<(&str, Color32)> = Vec::new();
    if plane.attack.is_some() || plane.strike.is_some() {
        tags.push(("ATTACK", ENEMY_COLOR));
    }
    if plane.is_airborne() {
        tags.push(("RADAR", theme::ACCENT));
    }
    // How long it can stay.
    let fuel = (plane.fuel / plane.airframe.endurance).clamp(0.0, 1.0);
    let card = Card {
        place,
        name: plane.airframe.name.clone(),
        is_selected: command.is_plane_selected(),
        doing: plane_doing(plane),
        news,
        tags,
        bars: vec![(fuel, theme::ACCENT, theme::EDGE)],
    };
    Some(draw(ui, &card))
}

fn draw(ui: &mut Ui, card: &Card) -> egui::Response {
    let size = vec2(ui.available_width(), HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(rect);
    let fill = match (card.is_selected, response.hovered()) {
        (true, _) => theme::CHOSEN.gamma_multiply(0.75).to_opaque(),
        (_, true) => theme::CARD_HOVERED,
        _ => theme::CARD,
    };
    painter.rect_filled(rect, 2.0, fill);
    let strip = match &card.news {
        Some((_, color)) => *color,
        None if card.is_selected => SELECTED_COLOR,
        None => theme::EDGE,
    };
    painter.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, HEIGHT)), 0.0, strip);
    let mut right = rect.right() - 6.0;
    for (text, color) in &card.tags {
        right = theme::tag(&painter, egui::pos2(right, rect.top() + 6.0), text, *color) - 3.0;
    }

    // The key that selects it.
    let mut left = rect.left() + 11.0;
    if card.place < 9 {
        let number = (card.place + 1).to_string();
        let at = egui::pos2(left, rect.top() + 6.0);
        let font = theme::display(11.0);
        painter.text(at, egui::Align2::LEFT_TOP, number, font, theme::DIM);
        left += 15.0;
    }
    let line = |text: String, font: FontId, color: Color32, y: f32, end: f32| {
        let mut job = LayoutJob::single_section(text, TextFormat::simple(font, color));
        job.wrap = TextWrapping::truncate_at_width((end - left).max(10.0));
        let galley = painter.layout_job(job);
        painter.galley(egui::pos2(left, rect.top() + y), galley, color);
    };
    let (name, words) = match card.is_selected {
        true => (SELECTED_COLOR, theme::TEXT),
        false => (Color32::WHITE, theme::DIM),
    };
    line(card.name.clone(), theme::display(14.0), name, 4.0, right);
    let (text, color) = card.news.clone().unwrap_or((card.doing.clone(), words));
    let small = FontId::proportional(12.5);
    line(text, small, color, 24.0, rect.right() - 6.0);

    let count = card.bars.len() as f32;
    let width = (rect.right() - 6.0 - left - (count - 1.0) * 3.0) / count;
    for (i, (share, color, behind)) in card.bars.iter().enumerate() {
        let at = egui::pos2(left + i as f32 * (width + 3.0), rect.bottom() - 7.0);
        let bar = Rect::from_min_size(at, vec2(width, 3.0));
        painter.rect_filled(bar, 1.0, *behind);
        let full = Rect::from_min_size(at, vec2(width * share, 3.0));
        painter.rect_filled(full, 1.0, *color);
    }
    response.on_hover_text("Click or press its number to give orders. Twice to look at it.")
}
