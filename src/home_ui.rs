//! What surrounds the game: the home screen with its lists of levels, and the
//! menu that Esc brings up while playing.

use std::time::Duration;

use egui::{Align, Align2, Color32, Layout, RichText, ScrollArea, Sense, TextureHandle, Ui, vec2};
use image::RgbaImage;

use crate::data::{Catalog, Level, level_names, level_path};
use crate::dev_menu::WARNING;
use crate::montage::{self, Montage};
use crate::scene::Scene;
use crate::settings::Graphics;
use crate::theme;

/// Replace this file to give the game another logo.
const LOGO: &str = "assets/logos/naval_combat_simulator.png";
const MOST_LOGO_PIXELS: u32 = 4096;
const TITLE: &str = "Naval Combat Simulator";

/// Points between the edge of the window and what is on it.
const MARGIN: f32 = 36.0;
/// The panels with the lists of levels and with the settings.
const WIDE: f32 = 520.0;
const NARROW: f32 = 380.0;
/// The bar at the bottom: the logo on the left, and the buttons.
const LOGO_WIDTH: f32 = 300.0;
const BUTTON: egui::Vec2 = vec2(172.0, 50.0);
/// How high the dark reaches from the bottom of the window.
const SHADE: f32 = 260.0;
/// Seconds without any input until the bar gets out of the way, and that it needs
/// to vanish and to come back.
const PATIENCE: f64 = 7.0;
const VANISH: f32 = 1.2;
const RETURN: f32 = 0.2;

/// What the player wants to do next.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// The name of a level's file.
    Play(String),
    /// The same, or a new level.
    Edit(Option<String>),
    Home,
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Main,
    Play,
    Edit,
    Settings,
}

/// A level in the list.
struct Entry {
    file: String,
    name: String,
    /// The briefing, or why the level can't be used.
    text: Result<String, String>,
}

pub struct HomeUi {
    pub open: bool,
    page: Page,
    levels: Vec<Entry>,
    logo: Option<TextureHandle>,
    /// Chosen, but "Loading" has to be on the screen first.
    chosen: Option<(Action, bool)>,
    problem: Option<String>,
    montage: Montage,
    /// When the player did something last, by egui's clock.
    last_input: Option<f64>,
    /// How visible the bar is, from 0 to 1.
    bar: f32,
}

impl HomeUi {
    pub fn new(open: bool) -> Self {
        Self {
            open,
            page: Page::Main,
            levels: Vec::new(),
            logo: None,
            chosen: None,
            problem: None,
            montage: Montage::new(),
            last_input: None,
            bar: 1.0,
        }
    }

    /// Leave the game. The screen goes black and says "Loading", and then `show`
    /// returns `Action::Home`.
    pub fn come_back(&mut self) {
        self.enter();
        self.chosen = Some((Action::Home, false));
    }

    /// The level behind the home screen is about to be shown.
    pub fn enter(&mut self) {
        self.open = true;
        self.montage.restart();
        self.last_input = None;
        self.page = Page::Main;
        self.problem = None;
    }

    pub fn fail(&mut self, problem: String) {
        self.problem = Some(problem);
    }

    /// Back to the first page.
    pub fn back(&mut self) {
        self.page = Page::Main;
        self.problem = None;
    }

    fn turn_to(&mut self, page: Page) {
        self.page = page;
        self.problem = None;
        if matches!(page, Page::Play | Page::Edit) {
            // Levels may have been saved since.
            self.levels = level_names().into_iter().map(Entry::read).collect();
        }
    }

    pub fn show(&mut self, context: &egui::Context, settings: &mut Graphics) -> Option<Action> {
        // Between two shots the picture goes black, but the menu stays.
        let dark = Color32::from_black_alpha((self.montage.darkness() * 255.0) as u8);
        let behind = context.layer_painter(egui::LayerId::background());
        behind.rect_filled(context.content_rect(), 0.0, dark);
        if let Some((action, was_shown)) = &mut self.chosen {
            loading(context);
            if *was_shown {
                let action = action.clone();
                self.chosen = None;
                return Some(action);
            }
            *was_shown = true;
            return None;
        }
        self.watch_input(context);
        self.montage.make_room(self.page != Page::Main);
        let action = match self.page {
            Page::Main => self.bar(context),
            _ => self.panel(context, settings),
        };
        match action {
            Some(Action::Quit) => action,
            Some(action) => {
                self.chosen = Some((action, false));
                None
            }
            None => None,
        }
    }

    /// Nobody wants to look past a menu that they aren't using.
    fn watch_input(&mut self, context: &egui::Context) {
        let (now, dt, is_active) = context.input(|input| {
            let is_active = !input.events.is_empty() || input.pointer.any_down();
            (input.time, input.unstable_dt.min(0.1), is_active)
        });
        let last = self.last_input.get_or_insert(now);
        if is_active || self.page != Page::Main {
            *last = now;
        }
        let step = match now - *last > PATIENCE {
            true => -dt / VANISH,
            false => dt / RETURN,
        };
        self.bar = (self.bar + step).clamp(0.0, 1.0);
        if self.bar == 0.0 {
            context.set_cursor_icon(egui::CursorIcon::None);
        }
    }

    /// The first page: only a bar at the bottom, so that the show behind it can be
    /// seen. The logo stays when the rest vanishes.
    fn bar(&mut self, context: &egui::Context) -> Option<Action> {
        let screen = context.content_rect();
        shade(context, screen, 0.35 + 0.65 * self.bar);
        let logo = self.logo(context);
        let mut action = None;
        egui::Area::new(egui::Id::unique("home bar"))
            .anchor(Align2::LEFT_BOTTOM, vec2(MARGIN, -MARGIN))
            .show(context, |ui| {
                ui.set_width(screen.width() - MARGIN * 2.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let width = LOGO_WIDTH.min(screen.width() * 0.3);
                    match logo {
                        Some(logo) => {
                            let size = logo.resolution_vec2();
                            ui.image((logo.id(), vec2(width, width * size.y / size.x)));
                        }
                        None => {
                            ui.label(RichText::new(TITLE).font(theme::display(26.0)));
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Max), |ui| {
                        ui.multiply_opacity(self.bar);
                        if self.bar < 0.3 {
                            ui.disable(); // nobody clicks on what they can't see
                        }
                        let width = ((ui.available_width() - 30.0) / 4.0).min(BUTTON.x);
                        // From right to left.
                        if bar_button(ui, "Quit", width, false) {
                            action = Some(Action::Quit);
                        }
                        for (text, page) in [
                            ("Settings", Page::Settings),
                            ("Level editor", Page::Edit),
                            ("Play", Page::Play),
                        ] {
                            if bar_button(ui, text, width, page == Page::Play) {
                                self.turn_to(page);
                            }
                        }
                    });
                });
            });
        action
    }

    /// The other pages: a panel on the left, like those in the game.
    fn panel(&mut self, context: &egui::Context, settings: &mut Graphics) -> Option<Action> {
        let screen = context.content_rect();
        let (title, width) = match self.page {
            Page::Play => ("Play", WIDE),
            Page::Edit => ("Level editor", WIDE),
            _ => ("Settings", NARROW),
        };
        let mut action = None;
        let area = egui::Area::new(egui::Id::unique(("home panel", title)))
            .fixed_pos(screen.min + vec2(MARGIN, MARGIN))
            .show(context, |ui| {
                theme::frame().inner_margin(16).show(ui, |ui| {
                    let height = screen.height() - MARGIN * 2.0 - 32.0;
                    ui.set_width(width.min(screen.width() - MARGIN * 2.0 - 32.0));
                    ui.set_max_height(height);
                    ui.horizontal(|ui| {
                        ui.label(theme::title(title).font(theme::display(24.0)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let back = egui::Button::new("Back").min_size(vec2(76.0, 28.0));
                            if ui.add(back).clicked() {
                                self.back();
                            }
                        });
                    });
                    ui.add_space(8.0);
                    if let Some(problem) = &self.problem {
                        ui.colored_label(WARNING, problem);
                        ui.add_space(6.0);
                    }
                    action = match self.page {
                        Page::Play => self.level_list(ui, false),
                        Page::Edit => {
                            let width = ui.available_width();
                            if theme::main_button(ui, "New level", theme::CHOSEN, width).clicked() {
                                return action = Some(Action::Edit(None));
                            }
                            ui.add_space(4.0);
                            self.level_list(ui, true)
                        }
                        Page::Settings => {
                            ui.spacing_mut().item_spacing.y = 10.0;
                            ui.spacing_mut().slider_width = 170.0;
                            settings.show(ui);
                            None
                        }
                        Page::Main => None, // it has just been chosen
                    };
                });
            });
        theme::brackets(context, &area.response, theme::ACCENT);
        action
    }

    fn logo(&mut self, context: &egui::Context) -> Option<TextureHandle> {
        if self.logo.is_none() {
            self.logo = read_picture(LOGO)
                .inspect_err(|e| eprintln!("warning: no logo: {e:#}"))
                .ok()
                .map(|logo| show_picture(context, LOGO, &logo));
        }
        self.logo.clone()
    }

    fn level_list(&self, ui: &mut Ui, edit: bool) -> Option<Action> {
        let mut chosen = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if self.levels.is_empty() {
                ui.weak("There are no levels in the folder \"levels\".");
            }
            for level in &self.levels {
                if level.show(ui) {
                    chosen = Some(level.file.clone());
                }
                ui.add_space(2.0);
            }
        });
        chosen.map(|file| match edit {
            true => Action::Edit(Some(file)),
            false => Action::Play(file),
        })
    }

    /// Go on with the show in the background. Call it after the scene was
    /// updated by the same time.
    pub fn play_montage(&mut self, elapsed: Duration, scene: &mut Scene) {
        // Until everything is loaded, the scene is still the one of the game.
        if !matches!(self.chosen, Some((Action::Home, _))) {
            self.montage.update(elapsed, scene);
        }
    }
}

impl Entry {
    fn read(file: String) -> Self {
        match Level::load(&level_path(&file)) {
            Ok(level) => {
                let text = match level.battle {
                    None => "No battle, just sailing.".into(),
                    Some(battle) if battle.briefing.trim().is_empty() => "No briefing.".into(),
                    Some(battle) => battle.briefing,
                };
                Self {
                    file,
                    name: level.name,
                    text: Ok(text),
                }
            }
            Err(e) => Self {
                name: file.clone(),
                file,
                text: Err(format!("{e:#}")),
            },
        }
    }

    /// Returns true if it was clicked.
    fn show(&self, ui: &mut Ui) -> bool {
        let is_usable = self.text.is_ok();
        let id = ui.scope_id().with(&self.file);
        // Where it was in the last frame decides how it looks in this one.
        let is_hovered = is_usable
            && ui
                .ctx()
                .read_response(id)
                .is_some_and(|response| response.hovered());
        let (fill, edge) = match is_hovered {
            true => (theme::CARD_HOVERED, theme::ACCENT),
            false => (theme::CARD, theme::EDGE),
        };
        let card = egui::Frame::new()
            .fill(fill)
            .corner_radius(2)
            .inner_margin(egui::Margin::symmetric(14, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&self.name)
                                .font(theme::display(16.0))
                                .color(Color32::WHITE),
                        )
                        .selectable(false),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&self.file).small().weak())
                                .selectable(false),
                        );
                    });
                });
                let text = match &self.text {
                    Ok(text) => RichText::new(text),
                    Err(problem) => RichText::new(problem).color(WARNING),
                };
                ui.add(egui::Label::new(text).selectable(false).wrap());
            });
        let mut mark = card.response.rect;
        mark.set_width(3.0);
        ui.painter().rect_filled(mark, 0.0, edge);
        let sense = if is_usable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = ui.interact(card.response.rect, id, sense);
        if is_hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        response.clicked()
    }
}

/// The menu that Esc brings up during a game.
#[derive(Default)]
pub struct PauseMenu {
    pub open: bool,
    settings: bool,
    /// Did the clock stand still already?
    was_paused: bool,
}

impl PauseMenu {
    pub fn open(&mut self, scene: &mut Scene) {
        self.open = true;
        self.settings = false;
        self.was_paused = scene.paused;
        scene.paused = true;
    }

    /// One step back.
    pub fn back(&mut self, scene: &mut Scene) {
        if self.settings {
            self.settings = false;
        } else {
            self.open = false;
            scene.paused = self.was_paused;
        }
    }

    /// `is_unsaved` if leaving would lose changes to a level.
    pub fn show(
        &mut self,
        context: &egui::Context,
        settings: &mut Graphics,
        scene: &mut Scene,
        is_unsaved: bool,
    ) -> Option<Action> {
        if !self.open {
            return None;
        }
        let mut action = None;
        let modal = egui::Modal::new(egui::Id::unique("pause menu"));
        modal.show(context, |ui| {
            ui.set_width(300.0);
            if self.settings {
                ui.heading("Settings");
                ui.add_space(8.0);
                settings.show(ui);
                ui.add_space(8.0);
                if big_button(ui, "Back").clicked() {
                    self.back(scene);
                }
                return;
            }
            ui.vertical_centered(|ui| ui.heading("Paused"));
            ui.add_space(8.0);
            if big_button(ui, "Continue").clicked() {
                self.back(scene);
            }
            if big_button(ui, "Settings").clicked() {
                self.settings = true;
            }
            if is_unsaved {
                ui.colored_label(WARNING, "Changes to the level haven't been saved.");
            }
            if big_button(ui, "Home screen").clicked() {
                action = Some(Action::Home);
            }
            if big_button(ui, "Quit").clicked() {
                action = Some(Action::Quit);
            }
        });
        action
    }
}

fn big_button(ui: &mut Ui, text: &str) -> egui::Response {
    let button = egui::Button::new(RichText::new(text).size(20.0));
    ui.add_sized([ui.available_width(), 46.0], button)
}

fn loading(context: &egui::Context) {
    let area = egui::Area::new(egui::Id::unique("loading"))
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(context, |ui| {
            theme::frame().inner_margin(24).show(ui, |ui| {
                ui.label(theme::title("Loading...").font(theme::display(24.0)))
            });
        });
    theme::brackets(context, &area.response, theme::ACCENT);
}

/// A button of the bar. `is_main` is for the one that matters most.
fn bar_button(ui: &mut Ui, text: &str, width: f32, is_main: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(width, BUTTON.y), Sense::click());
    let is_hovered = response.hovered();
    let (fill, edge) = match (is_main, is_hovered) {
        (true, false) => (theme::CHOSEN, theme::ACCENT.gamma_multiply(0.6)),
        (true, true) => (theme::CHOSEN.gamma_multiply(1.5), theme::ACCENT),
        (false, true) => (theme::CARD_HOVERED, theme::ACCENT),
        (false, false) => (theme::BACK.gamma_multiply(0.7), theme::EDGE),
    };
    let edge = egui::Stroke::new(1.0, edge);
    let painter = ui.painter();
    painter.rect(rect, 2.0, fill, edge, egui::StrokeKind::Inside);
    let color = if is_main || is_hovered {
        Color32::WHITE
    } else {
        theme::TEXT
    };
    let size = (width / 10.0).clamp(11.0, 17.0);
    let (at, font) = (rect.center(), theme::display(size));
    painter.text(at, Align2::CENTER_CENTER, text.to_uppercase(), font, color);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// Makes the bottom of the picture darker, so that the bar can be read on it.
fn shade(context: &egui::Context, screen: egui::Rect, strength: f32) {
    let top = (screen.bottom() - SHADE).max(screen.top());
    let dark = Color32::from_black_alpha((strength * 215.0) as u8);
    let mut mesh = egui::Mesh::default();
    for (y, color) in [(top, Color32::TRANSPARENT), (screen.bottom(), dark)] {
        mesh.colored_vertex(egui::pos2(screen.left(), y), color);
        mesh.colored_vertex(egui::pos2(screen.right(), y), color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    let painter = context.layer_painter(egui::LayerId::background());
    painter.add(egui::Shape::mesh(mesh));
}

pub fn read_picture(path: &str) -> anyhow::Result<RgbaImage> {
    let (width, height) = image::image_dimensions(path)?;
    anyhow::ensure!(
        width.max(height) <= MOST_LOGO_PIXELS,
        "{path} may have at most {MOST_LOGO_PIXELS} pixels along a side"
    );
    Ok(image::open(path)?.into_rgba8())
}

pub fn show_picture(context: &egui::Context, name: &str, picture: &RgbaImage) -> TextureHandle {
    let size = [picture.width() as usize, picture.height() as usize];
    let picture = egui::ColorImage::from_rgba_unmultiplied(size, picture);
    let options = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    context.load_texture(name, picture, options)
}

/// The level behind the home screen.
pub fn backdrop(catalog: &Catalog) -> Level {
    montage::stage(catalog, TITLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_level_in_the_folder_is_listed() {
        let mut home = HomeUi::new(true);
        home.turn_to(Page::Play);
        assert_eq!(home.levels.len(), level_names().len());
        assert!(home.levels.iter().all(|level| level.text.is_ok()));
    }
}
