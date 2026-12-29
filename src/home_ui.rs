//! What surrounds the game: the home screen with its lists of levels, and the
//! menu that Esc brings up while playing.

use std::path::Path;
use std::time::Duration;

use egui::{Align, Align2, Color32, Layout, RichText, ScrollArea, Sense, TextureHandle, Ui, vec2};
use glam::{Vec2, Vec3};

use crate::data::{
    CameraStart, Catalog, GroupDef, GroupRole, Level, ShipClass, ShipPlacement, Side, level_names,
    level_path,
};
use crate::dev_menu::WARNING;
use crate::orders::RadarMode;
use crate::scene::Scene;
use crate::settings::Graphics;

/// Replace this file to give the game another logo.
const LOGO: &str = "assets/logo.png";
const MOST_LOGO_PIXELS: u32 = 4096;
const TITLE: &str = "Naval Combat Simulator";

const NARROW: f32 = 430.0;
const WIDE: f32 = 640.0;
const MARGIN: f32 = 28.0;
const PANEL: Color32 = Color32::from_rgba_premultiplied(5, 10, 16, 205);
const CARD: Color32 = Color32::from_rgba_premultiplied(22, 32, 44, 225);
const CARD_HOVERED: Color32 = Color32::from_rgba_premultiplied(32, 58, 86, 235);

/// The ships behind the home screen: metres from the first, starboard and astern.
const FORMATION: [[f32; 2]; 3] = [[0.0, 0.0], [-270.0, 380.0], [310.0, 520.0]];
/// The camera swings to and fro on the sunny side of them. Radians: the middle, how
/// far to each side, and how fast.
const SWING_MIDDLE: f32 = 0.7;
const SWING: f32 = 0.7;
const SWING_SPEED: f32 = 0.03;
const CAMERA_DISTANCE: f32 = 260.0;
const TEXT: Color32 = Color32::from_rgb(215, 224, 233);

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
    /// How far the camera is in its swing. Radians.
    swing: f32,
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
            swing: 0.0,
        }
    }

    /// Come back from a level.
    pub fn enter(&mut self) {
        self.open = true;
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
        let screen = context.content_rect();
        let width = match self.page {
            Page::Main | Page::Settings => NARROW,
            Page::Play | Page::Edit => WIDE,
        };
        let mut action = None;
        egui::Area::new(egui::Id::unique("home"))
            .fixed_pos(screen.min)
            .show(context, |ui| {
                ui.visuals_mut().override_text_color = Some(TEXT);
                let size = vec2(width.min(screen.width()), screen.height());
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(MARGIN)
                    .show(ui, |ui| {
                        ui.set_min_size(size - egui::Vec2::splat(MARGIN * 2.0));
                        ui.set_max_size(size - egui::Vec2::splat(MARGIN * 2.0));
                        action = self.page(ui, settings);
                    });
            });
        match action {
            Some(Action::Quit) => action,
            Some(action) => {
                self.chosen = Some((action, false));
                None
            }
            None => None,
        }
    }

    fn page(&mut self, ui: &mut Ui, settings: &mut Graphics) -> Option<Action> {
        if self.page == Page::Main {
            return self.main_page(ui);
        }
        let title = match self.page {
            Page::Play => "Play",
            Page::Edit => "Level editor",
            _ => "Settings",
        };
        ui.horizontal(|ui| {
            if ui.button(RichText::new("Back").size(16.0)).clicked() {
                self.back();
            }
            ui.label(RichText::new(title).size(26.0).strong());
        });
        ui.add_space(12.0);
        self.show_problem(ui);
        match self.page {
            Page::Play => self.level_list(ui, false),
            Page::Edit => {
                if big_button(ui, "New level").clicked() {
                    return Some(Action::Edit(None));
                }
                ui.add_space(12.0);
                self.level_list(ui, true)
            }
            _ => {
                let card = egui::Frame::new().fill(CARD).corner_radius(6);
                card.inner_margin(16).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 10.0;
                    ui.spacing_mut().slider_width = 170.0;
                    settings.show(ui);
                });
                None
            }
        }
    }

    fn show_problem(&self, ui: &mut Ui) {
        if let Some(problem) = &self.problem {
            ui.colored_label(WARNING, problem);
            ui.add_space(8.0);
        }
    }

    fn main_page(&mut self, ui: &mut Ui) -> Option<Action> {
        self.show_logo(ui);
        ui.add_space(36.0);
        self.show_problem(ui);
        for (text, page) in [
            ("Play", Page::Play),
            ("Level editor", Page::Edit),
            ("Settings", Page::Settings),
        ] {
            if big_button(ui, text).clicked() {
                self.turn_to(page);
            }
            ui.add_space(8.0);
        }
        let quit = big_button(ui, "Quit").clicked();
        quit.then_some(Action::Quit)
    }

    fn show_logo(&mut self, ui: &mut Ui) {
        if self.logo.is_none() {
            self.logo = load_logo(ui.ctx())
                .inspect_err(|e| eprintln!("warning: no logo: {e:#}"))
                .ok();
        }
        ui.add_space(20.0);
        if let Some(logo) = &self.logo {
            let size = logo.resolution_vec2();
            let width = ui.available_width();
            ui.image((logo.id(), vec2(width, width * size.y / size.x)));
        } else {
            ui.label(RichText::new(TITLE).size(34.0).strong());
        }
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
                ui.add_space(8.0);
            }
        });
        chosen.map(|file| match edit {
            true => Action::Edit(Some(file)),
            false => Action::Play(file),
        })
    }

    /// Look at the first ship from changing directions. It stays to the right of the menu.
    pub fn move_camera(&mut self, elapsed: Duration, scene: &mut Scene) {
        self.swing += elapsed.as_secs_f32().min(0.1) * SWING_SPEED;
        let ship = scene.fleet.ships.first();
        let center = ship.map_or(Vec2::ZERO, |ship| ship.position);
        let way = Vec2::from_angle(SWING_MIDDLE + self.swing.sin() * SWING);
        let from = Vec3::new(
            center.x + way.x * CAMERA_DISTANCE,
            34.0,
            center.y + way.y * CAMERA_DISTANCE,
        );
        // Looking past the ship on its left puts it on the right.
        let aim = center + way.perp() * CAMERA_DISTANCE * 0.26;
        let forward = (Vec3::new(aim.x, 26.0, aim.y) - from).normalize();
        scene.camera.place(&CameraStart {
            position: from.to_array(),
            heading: forward.x.atan2(-forward.z).to_degrees(),
            pitch: forward.y.asin().to_degrees(),
        });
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
        let fill = if is_hovered { CARD_HOVERED } else { CARD };
        let card = egui::Frame::new()
            .fill(fill)
            .corner_radius(6)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&self.name).size(18.0).strong())
                            .selectable(false),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&self.file).weak()).selectable(false),
                        );
                    });
                });
                let text = match &self.text {
                    Ok(text) => RichText::new(text),
                    Err(problem) => RichText::new(problem).color(WARNING),
                };
                ui.add(egui::Label::new(text).selectable(false).wrap());
            });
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
    egui::Area::new(egui::Id::unique("loading"))
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(context, |ui| {
            egui::Frame::new()
                .fill(PANEL)
                .corner_radius(8)
                .inner_margin(MARGIN)
                .show(ui, |ui| {
                    ui.label(RichText::new("Loading...").size(26.0).strong())
                });
        });
}

fn load_logo(context: &egui::Context) -> anyhow::Result<TextureHandle> {
    let (width, height) = image::image_dimensions(Path::new(LOGO))?;
    anyhow::ensure!(
        width.max(height) <= MOST_LOGO_PIXELS,
        "{LOGO} may have at most {MOST_LOGO_PIXELS} pixels along a side"
    );
    let picture = image::open(LOGO)?.into_rgba8();
    let size = [width as usize, height as usize];
    let picture = egui::ColorImage::from_rgba_unmultiplied(size, &picture);
    let options = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    Ok(context.load_texture("logo", picture, options))
}

/// The view behind the home screen: a few warships on their way north.
pub fn backdrop(catalog: &Catalog) -> Level {
    let warship = catalog
        .ships
        .iter()
        .find(|(_, ship)| ship.class == ShipClass::Warship);
    let ships = warship.map_or(Vec::new(), |(id, _)| {
        FORMATION
            .map(|position| ShipPlacement {
                ship: id.clone(),
                position,
                heading: 0.0,
                loadout: None,
                group: Some(TITLE.into()),
            })
            .into()
    });
    let mut level = Level {
        name: TITLE.into(),
        sea_state: 3.6,
        ships,
        ..Level::default()
    };
    level.weather.sun_elevation = 24.0;
    level.weather.sun_heading = 135.0;
    level.weather.cloud_coverage = 0.4;
    level.groups.push(GroupDef {
        depth: Default::default(),
        towing: false,
        automatic: false,
        name: TITLE.into(),
        side: Side::Ally,
        radar: RadarMode::Active,
        // These are under way from the start.
        role: GroupRole::Merchant,
        speed: 18.0,
        orders: vec!["move 45 km north".parse().expect("a valid order")],
    });
    level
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

    #[test]
    fn the_backdrop_is_a_valid_level_without_a_battle() {
        let (catalog, _) = Catalog::load();
        let level = backdrop(&catalog);
        level.check_limits().unwrap();
        assert_eq!(level.ships.len(), FORMATION.len());
        assert!(level.battle.is_none());
    }
}
