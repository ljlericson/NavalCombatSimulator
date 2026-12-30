//! Commanding the fleet: selecting ships and groups in the world, and the panel
//! on the right to put ships into groups and give orders.
//!
//! Orders act on the running game, unless they are meant for the start of the
//! level. Groups are part of the level, but editing them doesn't restart it.
//! During a battle, only the player's own groups can be commanded.

use egui::{Align, Align2, Color32, ComboBox, DragValue, Layout, RichText, Slider, Ui};
use glam::{Vec2, Vec4};

use crate::combat::helicopters::{self, Activity, Helicopter, State};
use crate::combat::planes::{self, Plane};
use crate::combat::radar;
use crate::combat::weapons::Role;
use crate::combat_ui::{below_goals, contact_color, describe_contact, draw_marks};
use crate::data::{Catalog, GroupRole, Level, Side, limits};
use crate::dev_menu::{Change, VISIT_DISTANCE, WARNING, rounded};
use crate::events::GameEvent;
use crate::fleet::{Fleet, Group, When};
use crate::fleet_ui;
use crate::orders::{Depth, Order, RadarMode, SonarMode};
use crate::radar_ui::MapView;
use crate::scene::{ObjectId, Scene};
use crate::sea_lines::SeaLine;
use crate::ship::{KNOT, Ship};
use crate::theme::{self, wide_button};
use crate::world_ui::{ENEMY_COLOR, Label, ROUTE_COLOR, SELECTED_COLOR, Viewport, labels};

pub const PANEL_WIDTH: f32 = 292.0;
/// Seconds for which a message stays on the screen.
const MESSAGE_TIME: f64 = 8.0;
/// How tall the panel on the right is while it has tabs, so that they stay in place.
const PANEL_HEIGHT: f32 = 300.0;
/// Room for the news above that panel, and how many lines of it there can be.
const NEWS_HEIGHT: f32 = 130.0;
const NEWS: usize = 5;
/// More of them would push the rest of the panel out of sight.
const FEW_CONTACTS: usize = 5;

pub struct Command {
    pub show_routes: bool,
    /// The level editor takes the place of the list of groups.
    pub is_editor_open: bool,
    /// Which part of the sea the map shows.
    pub map: MapView,
    selected: Selected,
    /// The number of the enemy contact that the player is looking at.
    contact: Option<u32>,
    tab: Tab,
    /// List every contact, not only the first few.
    all_contacts: bool,
    /// The next click on the map is a destination.
    choosing: Option<Choosing>,
    timing: Timing,
    kilometres: f32,
    /// While the slider is being moved.
    knots: Option<f32>,
    /// From the group to the place under the cursor, while choosing one.
    preview: Option<[Vec2; 2]>,
    /// Why the last order wasn't accepted.
    error: Option<String>,
    messages: Vec<Message>,
    /// Kept while the camera turns, because changing it would show the cursor.
    cursor: egui::CursorIcon,
}

/// A line of news at the bottom of the screen.
struct Message {
    text: String,
    /// How many times it was said.
    count: u32,
    /// When it disappears.
    end: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Selected {
    #[default]
    Nothing,
    /// Indices into the level's ships.
    Ships(Vec<usize>),
    /// Index into the groups, which are the same in the level and the fleet.
    Group(usize),
    /// The one from the airbase, once it has been called.
    Plane,
}

/// What the place is for that the player is about to click.
#[derive(Clone, Copy, PartialEq)]
enum Choosing {
    Destination,
    Patrol,
    /// What the plane from the airbase should watch over.
    Plane,
}

/// The parts of the panel about a group.
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Orders,
    Contacts,
    Defence,
    Ships,
}

#[derive(Clone, Copy, PartialEq)]
enum Timing {
    Now,
    Queue,
    LevelStart,
}

impl Command {
    pub fn new() -> Self {
        Self {
            show_routes: true,
            is_editor_open: false,
            map: MapView::new(),
            selected: Selected::Nothing,
            contact: None,
            tab: Tab::Orders,
            all_contacts: false,
            choosing: None,
            timing: Timing::Now,
            kilometres: 1.0,
            knots: None,
            preview: None,
            error: None,
            messages: Vec::new(),
            cursor: egui::CursorIcon::Default,
        }
    }

    pub fn select_ship(&mut self, ship: usize) {
        self.select(Selected::Ships(vec![ship]));
    }

    pub fn select_group(&mut self, group: usize) {
        self.select(Selected::Group(group));
    }

    pub fn select_plane(&mut self) {
        self.select(Selected::Plane);
    }

    /// Select what is in this place in the list of groups. If it is selected already,
    /// look at it.
    pub fn pick(&mut self, place: usize, scene: &mut Scene) {
        let groups = fleet_ui::listed(scene);
        let plane = scene.fleet.plane_of(Side::Ally);
        let has_plane = plane.is_some_and(Plane::is_called);
        match groups.get(place) {
            Some(&group) if self.selected_group() == Some(group) => self.look_at(group, scene),
            Some(&group) => self.select_group(group),
            None if place > groups.len() || !has_plane => {}
            None if self.is_plane_selected() => self.look_at_plane(scene),
            None => self.select_plane(),
        }
    }

    pub fn is_plane_selected(&self) -> bool {
        self.selected == Selected::Plane
    }

    /// Where the selected group or plane is.
    pub fn center(&self, scene: &Scene) -> Option<Vec2> {
        match self.selected {
            Selected::Group(group) => scene.fleet.center(group),
            Selected::Plane => {
                let plane = scene.fleet.plane_of(Side::Ally);
                plane.filter(|plane| plane.is_there()).map(Plane::flat)
            }
            _ => None,
        }
    }

    pub fn selected_group(&self) -> Option<usize> {
        match self.selected {
            Selected::Group(group) => Some(group),
            _ => None,
        }
    }

    pub fn deselect(&mut self) {
        self.select(Selected::Nothing);
        self.contact = None;
    }

    pub fn contact(&self) -> Option<u32> {
        self.contact
    }

    /// Look at a contact, together with a group that could do something about it.
    pub fn select_contact(&mut self, contact: u32, scene: &Scene) {
        let picture = scene.battle.picture(Side::Ally);
        let Some(place) = picture.contact(contact).map(|contact| contact.position) else {
            return;
        };
        if self.selected_group().is_none() && !self.is_plane_selected() {
            let nearest = (0..scene.fleet.groups.len())
                .filter(|&group| scene.may_command(group))
                .filter(|&group| {
                    let group = &scene.fleet.groups[group];
                    group.side == Side::Ally && group.role == GroupRole::Naval
                })
                .filter_map(|group| Some((group, scene.fleet.center(group)?.distance(place))))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((group, _)) = nearest {
                self.select_group(group);
            }
        }
        self.contact = Some(contact);
        self.tab = Tab::Contacts;
    }

    pub fn tell(&mut self, text: String) {
        let known = self
            .messages
            .iter()
            .position(|message| message.text == text);
        let count = known.map_or(0, |known| self.messages.remove(known).count);
        self.messages.push(Message {
            text,
            count: count + 1,
            end: None,
        });
    }

    fn select(&mut self, selected: Selected) {
        self.selected = selected;
        self.choosing = None;
        self.timing = Timing::Now;
        self.knots = None;
        self.error = None;
    }

    /// Undo one step. Returns false if there was nothing to undo.
    pub fn cancel(&mut self, scene: &mut Scene) -> bool {
        if self.choosing.is_some() {
            self.choosing = None;
        } else if self.map.is_open {
            self.map.close();
        } else if scene.stop_watching() {
            // The camera is back with the ships.
        } else if self.selected != Selected::Nothing || self.contact.is_some() {
            self.deselect();
        } else {
            return false;
        }
        true
    }

    pub fn on_event(&mut self, event: &GameEvent, scene: &Scene) {
        match event {
            GameEvent::OrderFinished { group, order } if scene.may_command(*group) => {
                if let Order::Escort { .. } = order {
                    return; // whoever it protected is gone, which is no success
                }
                let name = &scene.fleet.groups[*group].name;
                self.tell(match order {
                    Order::MoveTo { .. } | Order::MoveBy { .. } => format!("{name} has arrived"),
                    _ => format!("{name}: done, {order}"),
                });
            }
            GameEvent::Report { text } => self.tell(text.clone()),
            GameEvent::SceneLoaded => {
                self.contact = None;
                self.map.close();
                self.messages.clear();
            }
            _ => {}
        }
    }

    /// The objects to outline.
    pub fn outlined(&self, scene: &Scene) -> Vec<ObjectId> {
        let ships = &scene.fleet.ships;
        let chosen: Vec<usize> = match &self.selected {
            Selected::Nothing | Selected::Plane => Vec::new(),
            Selected::Ships(chosen) => (0..ships.len())
                .filter(|&i| chosen.contains(&ships[i].placement))
                .collect(),
            Selected::Group(group) => scene
                .fleet
                .groups
                .get(*group)
                .map_or(Vec::new(), |group| group.members.clone()),
        };
        chosen.iter().map(|&i| scene.ship_object(i)).collect()
    }

    pub fn show(
        &mut self,
        context: &egui::Context,
        level: &mut Level,
        catalog: &Catalog,
        scene: &mut Scene,
    ) -> Change {
        // The level may have become smaller.
        match &mut self.selected {
            Selected::Ships(ships) => {
                ships.retain(|&ship| ship < level.ships.len());
                if ships.is_empty() {
                    self.deselect();
                }
            }
            // Nor may the player ever see the orders of the enemy.
            Selected::Group(group)
                if *group >= level.groups.len() || !scene.may_command(*group) =>
            {
                self.deselect();
            }
            Selected::Plane => {
                let plane = scene.fleet.plane_of(Side::Ally);
                if plane.is_none_or(|plane| !plane.is_called()) {
                    self.deselect(); // it has flown home
                }
            }
            _ => {}
        }
        let picture = scene.battle.picture(Side::Ally);
        self.contact = self.contact.filter(|id| picture.contact(*id).is_some());

        self.preview = None;
        let label = if self.map.is_open {
            Label::None // it covers the world
        } else {
            let view = Viewport::new(context.content_rect(), &scene.camera);
            let painter = context.layer_painter(egui::LayerId::background());
            let from = self.center(scene);
            draw_marks(&painter, &view, scene, self.contact, from);
            labels(context, &view, scene, self)
        };
        match label {
            Label::None => {}
            Label::Group(group) => self.select_group(group),
            Label::Plane => self.select_plane(),
        }
        let before = level.clone();
        self.show_messages(context);
        if !self.is_editor_open {
            fleet_ui::show(context, scene, self);
        }
        self.panel(context, level, catalog, scene);
        if !self.map.is_open {
            self.world_input(context, level, scene, label != Label::None);
        }
        Change::between(&before, level)
    }

    /// Selecting ships and choosing destinations with the mouse.
    fn world_input(
        &mut self,
        context: &egui::Context,
        level: &mut Level,
        scene: &mut Scene,
        label_clicked: bool,
    ) {
        let view = Viewport::new(context.content_rect(), &scene.camera);
        let (clicked, double, shift, turning) = context.input(|i| {
            let left = egui::PointerButton::Primary;
            (
                i.pointer.primary_clicked(),
                i.pointer.button_double_clicked(left),
                i.modifiers.shift,
                i.pointer.secondary_down(),
            )
        });
        if turning {
            context.set_cursor_icon(self.cursor);
            return;
        }
        self.cursor = egui::CursorIcon::Default;
        let Some(pointer) = context.pointer_latest_pos() else {
            return;
        };
        let on_window = context
            .layer_id_at(pointer)
            .is_some_and(|layer| layer.order != egui::Order::Background);
        if on_window || label_clicked {
            return;
        }

        if self.choosing.is_some() {
            self.cursor = egui::CursorIcon::Crosshair;
            context.set_cursor_icon(self.cursor);
            let Some(place) = scene.surface_on(&view.ray(pointer)) else {
                return; // the sky
            };
            let place = Vec2::from(rounded(place));
            let painter = context.layer_painter(egui::LayerId::background());
            self.preview = self.center(scene).map(|center| [center, place]);
            self.describe_place(&painter, scene, place, pointer);
            if clicked {
                self.choose_place(place, shift, level, scene);
            }
            return;
        }

        let contact = view.contact_at(pointer, scene).or_else(|| {
            let ship = view.ship_at(pointer, scene)?;
            let known = scene.battle.picture(Side::Ally).of_ship(ship)?;
            (!scene.is_own(ship)).then_some(known.id)
        });
        let ship = view.ship_at(pointer, scene);
        let ship = ship
            .filter(|&ship| (scene.is_own(ship) || scene.is_merchant(ship)) && contact.is_none());
        if ship.is_some() || contact.is_some() {
            self.cursor = egui::CursorIcon::PointingHand;
            context.set_cursor_icon(self.cursor);
        }
        if !clicked {
            return;
        }
        if let Some(contact) = contact {
            self.select_contact(contact, scene);
            return;
        }
        let Some(ship) = ship else {
            if !shift {
                self.deselect();
            }
            return;
        };
        let group = scene.fleet.group_of(ship);
        let group = group.filter(|&group| scene.may_command(group));
        let ship = scene.fleet.ships[ship].placement;
        match &mut self.selected {
            _ if double && group.is_some() => self.selected = Selected::Group(group.unwrap_or(0)),
            Selected::Ships(ships) if shift => {
                if let Some(i) = ships.iter().position(|&s| s == ship) {
                    ships.remove(i);
                } else {
                    ships.push(ship);
                }
            }
            _ => self.select_ship(ship),
        }
    }

    pub fn is_choosing_place(&self) -> bool {
        self.choosing.is_some()
    }

    /// Next to the cursor: what it means to click here.
    pub fn describe_place(
        &self,
        painter: &egui::Painter,
        scene: &Scene,
        place: Vec2,
        pointer: egui::Pos2,
    ) {
        if self.choosing == Some(Choosing::Plane) {
            describe_call(painter, scene, place, pointer);
        }
        match self.selected_group() {
            Some(group) if self.choosing == Some(Choosing::Patrol) => {
                describe_patrol(painter, scene, group, place, pointer);
            }
            Some(group) if self.choosing == Some(Choosing::Destination) => {
                describe_move(painter, scene, group, place, pointer);
            }
            _ => {}
        }
    }

    /// The place has been clicked. With `more`, another destination follows.
    pub fn choose_place(&mut self, place: Vec2, more: bool, level: &mut Level, scene: &mut Scene) {
        if self.choosing == Some(Choosing::Patrol) {
            self.choosing = None;
            if let Some(group) = self.selected_group() {
                let position = rounded(place);
                self.give(group, Order::Patrol { position }, level, scene);
            }
            return;
        }
        if self.choosing == Some(Choosing::Plane) {
            self.choosing = None;
            self.send_plane(place, scene);
            return;
        }
        self.send(place, more, level, scene);
        self.choosing = more.then_some(Choosing::Destination);
    }

    fn send_plane(&mut self, place: Vec2, scene: &mut Scene) {
        let is_risky = planes::is_risky(place, scene.battle.picture(Side::Ally));
        let plane = scene.fleet.plane_of_mut(Side::Ally);
        if let Some(plane) = plane.filter(|plane| plane.can_be_called()) {
            let time = duration(plane.time_to(place));
            plane.call(place, is_risky);
            let name = &plane.airframe.name;
            self.tell(format!("{name}: on the way, there in {time}"));
        }
    }

    /// Let the selected group go there, after its other orders if there are
    /// `more` places in a row.
    pub fn send(&mut self, place: Vec2, more: bool, level: &mut Level, scene: &mut Scene) {
        if self.is_plane_selected() {
            self.send_plane(place, scene);
            return;
        }
        let Some(group) = self.selected_group() else {
            return;
        };
        let position = rounded(place);
        let order = Order::MoveTo { position };
        if more && self.timing == Timing::Now {
            scene.fleet.give(group, order, When::Later);
        } else {
            self.give(group, order, level, scene);
        }
    }

    /// Turn the camera and the map to a group.
    pub fn look_at(&mut self, group: usize, scene: &mut Scene) {
        self.map.follow();
        let Some(center) = scene.fleet.center(group) else {
            return;
        };
        let members = &scene.fleet.groups[group].members;
        let first = members.first().map(|&ship| &scene.fleet.ships[ship]);
        match first.filter(|ship| ship.is_submerged()) {
            Some(ship) => {
                let (place, depth) = (ship.position, ship.depth);
                scene.stop_watching();
                scene.camera.dive_to(place, depth);
            }
            None => scene.visit(center, VISIT_DISTANCE * 2.0),
        }
    }

    /// The same for the plane. The camera stays with it, until the player lets go.
    pub fn look_at_plane(&mut self, scene: &mut Scene) {
        self.map.follow();
        scene.watch_plane();
    }

    /// What to draw on the sea: routes, the edges of zones, and how well the
    /// position of the chosen contact is known.
    pub fn sea_lines(&self, scene: &Scene) -> Vec<SeaLine> {
        let mut lines = Vec::new();
        for zone in &scene.battle.scenario.battle.zones {
            let color = linear(SELECTED_COLOR, 0.55);
            let center = zone.position.into();
            lines.push(SeaLine::circle(center, zone.radius, color, true));
        }
        let contact = self.contact;
        let contact = contact.and_then(|id| scene.battle.picture(Side::Ally).contact(id));
        if let Some(contact) = contact.filter(|contact| contact.error > 300.0) {
            let color = linear(SELECTED_COLOR, 0.5);
            let circle = SeaLine::circle(contact.position, contact.error, color, true);
            lines.push(circle);
        }
        if let Some(way) = self.preview {
            lines.push(SeaLine {
                points: way.to_vec(),
                color: linear(SELECTED_COLOR, 0.8),
                dashed: true,
            });
        }
        if !self.show_routes {
            return lines;
        }
        let camera = Vec2::new(scene.camera.position.x, scene.camera.position.z);
        for (index, ship) in scene.fleet.ships.iter().enumerate() {
            let Some(goal) = ship.route().last().filter(|_| scene.is_own(index)) else {
                continue;
            };
            let group = scene.fleet.group_of(index);
            let is_selected = group.is_some() && group == self.selected_group();
            let color = linear(ROUTE_COLOR, if is_selected { 0.65 } else { 0.35 });
            let radius = (goal.distance(camera) * 0.008).clamp(12.0, 400.0);
            lines.push(SeaLine::circle(*goal, radius, color, false));
            let points = std::iter::once(&ship.position).chain(ship.route());
            lines.push(SeaLine {
                points: points.copied().collect(),
                color,
                dashed: true,
            });
        }
        lines
    }

    fn give(&mut self, group: usize, order: Order, level: &mut Level, scene: &mut Scene) {
        self.error = None;
        match self.timing {
            Timing::Now => scene.fleet.give(group, order, When::Now),
            Timing::Queue => scene.fleet.give(group, order, When::Later),
            Timing::LevelStart => {
                let orders = &mut level.groups[group].orders;
                if orders.len() < limits::ORDERS {
                    orders.push(order);
                } else {
                    self.error = Some(format!("at most {} starting orders", limits::ORDERS));
                }
            }
        }
    }

    fn panel(
        &mut self,
        context: &egui::Context,
        level: &mut Level,
        catalog: &Catalog,
        scene: &mut Scene,
    ) {
        let title = match &self.selected {
            Selected::Nothing => return,
            Selected::Ships(ships) if ships.len() == 1 => "Ship",
            Selected::Ships(_) => "Ships",
            Selected::Group(_) => "Naval group",
            Selected::Plane => "Patrol plane",
        };
        let mut open = true;
        // The goals and the news are above it.
        let screen = context.content_rect();
        let top = below_goals(context) + NEWS_HEIGHT;
        let height = (screen.bottom() - 12.0 - top - 60.0).max(150.0);
        let has_tabs = matches!(self.selected, Selected::Group(_)) && scene.fleet.has_enemies();
        let panel = egui::Area::new(egui::Id::unique("command"))
            .anchor(Align2::RIGHT_BOTTOM, [-12.0, -12.0])
            .show(context, |ui| {
                theme::frame().show(ui, |ui| {
                    ui.set_width(PANEL_WIDTH);
                    theme::make_room(ui, height);
                    ui.horizontal(|ui| {
                        ui.label(theme::title(title));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let close = ui.button("×").on_hover_text("Close (Esc)");
                            open = !close.clicked();
                            if let Some(group) = self.selected_group() {
                                let hint = "Bring the camera and the map here";
                                if ui.button("Look at").on_hover_text(hint).clicked() {
                                    self.look_at(group, scene);
                                }
                            }
                            if self.is_plane_selected() {
                                self.watch_button(ui, scene);
                            }
                        });
                    });
                    if let Selected::Group(group) = self.selected {
                        self.group_title(ui, group, level, scene);
                    }
                    let mut scroll = egui::ScrollArea::vertical();
                    if has_tabs {
                        self.tabs(ui, scene);
                        // Otherwise the tabs would jump up and down.
                        let height = height.min(PANEL_HEIGHT);
                        scroll = scroll.max_height(height).min_scrolled_height(height);
                        scroll = scroll.auto_shrink([false, false]);
                    } else {
                        // Only as tall as needed.
                        scroll = scroll.max_height(height);
                    }
                    scroll.show(ui, |ui| match self.selected.clone() {
                        Selected::Nothing => {}
                        Selected::Ships(ships) => {
                            self.ship_panel(ui, &ships, level, catalog, scene)
                        }
                        Selected::Group(group) => {
                            self.group_panel(ui, group, level, catalog, scene)
                        }
                        Selected::Plane => self.plane_panel(ui, scene),
                    });
                })
            });
        theme::brackets(context, &panel.response, theme::ACCENT);
        if !open {
            self.deselect();
        }
    }

    fn watch_button(&mut self, ui: &mut Ui, scene: &mut Scene) {
        if scene.is_watching() {
            let hint = "Bring the camera back to where it was (Esc)";
            if ui.button("Leave").on_hover_text(hint).clicked() {
                scene.stop_watching();
            }
            return;
        }
        let plane = scene.fleet.plane_of(Side::Ally);
        let is_there = plane.is_some_and(|plane| plane.is_there());
        ui.add_enabled_ui(is_there, |ui| {
            let hint = "The camera flies with it. You can look around.";
            if ui.button("Look at").on_hover_text(hint).clicked() {
                self.look_at_plane(scene);
            }
        });
    }

    fn ship_panel(
        &mut self,
        ui: &mut Ui,
        ships: &[usize],
        level: &mut Level,
        catalog: &Catalog,
        scene: &mut Scene,
    ) {
        let battle = scene.fleet.has_enemies();
        let mut takes_orders = true;
        for &ship in ships {
            let mut sailing = scene.fleet.ships.iter().enumerate();
            let sailing = sailing.find(|(_, s)| s.placement == ship);
            if let Some((_, sailing)) = sailing.filter(|(index, _)| scene.is_merchant(*index)) {
                takes_orders &= !scene.has_fog();
                ui.strong(sailing.name());
                ui.weak("Civilian, transponder on");
            } else {
                ui.strong(ship_name(level, catalog, ship));
            }
            let sailing = sailing.map(|(_, ship)| ship);
            if let Some(ship) = sailing {
                let knots = ship.speed / KNOT;
                let heading = ship.heading.to_degrees().rem_euclid(360.0);
                let mut text = format!("{knots:.0} knots, heading {heading:.0}°");
                if ship.hull.dive.is_some() {
                    text += &format!(", {:.0} m deep", ship.depth);
                }
                ui.weak(text);
                if battle {
                    ship_state(ui, ship);
                }
                if ships.len() == 1 {
                    weapons(ui, ship);
                }
            }
        }
        if !takes_orders {
            ui.weak("Merchant ships don't take orders from you.");
            return;
        }
        ui.separator();

        let first = level.ships[ships[0]].group.clone();
        let same = ships.iter().all(|&s| level.ships[s].group == first);
        let current = match &first {
            _ if !same => "Several",
            Some(name) => name,
            None => "None",
        };
        let mut choice = None;
        ui.label("Assign to group");
        ComboBox::from_id_salt("assign")
            .width(PANEL_WIDTH - 8.0)
            .selected_text(current)
            .show_ui(ui, |ui| {
                for group in &level.groups {
                    let ours = group.side == Side::Ally && group.role == GroupRole::Naval;
                    if scene.has_fog() && !ours {
                        continue;
                    }
                    let is_current = same && first.as_ref() == Some(&group.name);
                    if ui.selectable_label(is_current, &group.name).clicked() {
                        choice = Some(Some(group.name.clone()));
                    }
                }
                // In a battle, ships without a group would belong to nobody.
                if !scene.has_fog()
                    && ui
                        .selectable_label(same && first.is_none(), "None")
                        .clicked()
                {
                    choice = Some(None);
                }
            });
        let room = level.groups.len() < limits::GROUPS;
        let new = ui.add_enabled(room, egui::Button::new("New group with this selection"));
        if new.clicked() {
            choice = level.add_group().map(Some);
        }
        if let Some(group) = choice {
            for &ship in ships {
                level.ships[ship].group = group.clone();
            }
        }

        let group = level.ships[ships[0]].group.as_ref();
        let group = group.and_then(|name| level.groups.iter().position(|g| g.name == *name));
        if let Some(group) = group.filter(|_| same || new.clicked()) {
            let text = format!("Give orders to {}", level.groups[group].name);
            let text = RichText::new(text).color(SELECTED_COLOR);
            if wide_button(ui, text).clicked() {
                self.select_group(group);
            }
        } else {
            ui.weak("Ships get their orders as a group.");
        }
        ui.weak("Shift-click selects more ships.");
    }

    /// The name of the group and how large it is, above its tabs.
    fn group_title(&mut self, ui: &mut Ui, index: usize, level: &mut Level, scene: &Scene) {
        let mut name = level.groups[index].name.clone();
        let field = egui::TextEdit::singleline(&mut name)
            .font(egui::TextStyle::Heading)
            .desired_width(f32::INFINITY);
        if ui.add(field).on_hover_text("Click to rename").changed() {
            level.rename_group(index, name);
        }
        // Missing for one frame after it was made.
        if let Some(group) = scene.fleet.groups.get(index) {
            let ships = group.members.len();
            let what = if ships == 1 { "ship" } else { "ships" };
            let knots = group.knots;
            ui.weak(format!("{ships} {what}, up to {knots:.0} knots"));
        }
    }

    fn tabs(&mut self, ui: &mut Ui, scene: &Scene) {
        let picture = scene.battle.picture(Side::Ally);
        let contacts = match picture.contacts.len() {
            0 => "Targets".into(),
            count => format!("Targets {count}"),
        };
        let tabs = [
            (Tab::Orders, "Orders", "Where to go, and what to send out"),
            (
                Tab::Contacts,
                contacts.as_str(),
                "What has been found, and whom to attack",
            ),
            (Tab::Defence, "Sensors", "Radar, sonar and defence"),
            (Tab::Ships, "Ships", "Damage and weapons"),
        ];
        if let Some(tab) = theme::choice(ui, "", Some(self.tab), &tabs) {
            self.tab = tab;
        }
    }

    fn group_panel(
        &mut self,
        ui: &mut Ui,
        index: usize,
        level: &mut Level,
        catalog: &Catalog,
        scene: &mut Scene,
    ) {
        // Without an enemy there is little to show, and everything fits.
        let is_battle = scene.fleet.has_enemies();
        let shown = |tab: Tab, open: Tab| !is_battle || tab == open;
        let open = self.tab;
        // Missing for one frame after it was made.
        if index < scene.fleet.groups.len() {
            if shown(Tab::Orders, open) {
                self.current_orders(ui, index, scene);
                self.new_order(ui, index, level, scene);
                if scene.fleet.has_helicopter(index) {
                    theme::section(ui, "Helicopters");
                    self.helicopters(ui, index, level, scene);
                }
                let plane = scene.fleet.plane_of(Side::Ally);
                let is_ours = level.groups[index].side == Side::Ally;
                if let Some(plane) = plane.filter(|plane| is_ours && !plane.is_called()) {
                    theme::section(ui, "Patrol plane");
                    self.reserve(ui, plane);
                }
            }
            let mut order = None;
            if is_battle && open == Tab::Contacts {
                let center = scene.fleet.center(index).unwrap_or_default();
                order = self.targets(ui, center, scene.fleet.groups[index].attack, scene);
            }
            if shown(Tab::Defence, open) {
                order = order.or(stance(ui, index, scene));
                signature(ui, index, scene);
            }
            if let Some(order) = order {
                scene.fleet.give(index, order, When::Now);
            }
            if is_battle && open == Tab::Ships {
                ships_and_weapons(ui, index, level, catalog, scene);
            }
        }
        if shown(Tab::Ships, open) {
            self.group_settings(ui, index, level, catalog, scene);
        }
    }

    fn current_orders(&mut self, ui: &mut Ui, index: usize, scene: &mut Scene) {
        let group = &scene.fleet.groups[index];
        let orders = group.orders();
        let orders: Vec<_> = orders
            .map(|order| order_text(order, index, &scene.fleet))
            .collect();
        if orders.is_empty() {
            ui.label("Waiting for orders");
        }
        let mut cancel = None;
        for (i, order) in orders.iter().enumerate() {
            if removable(ui, order, "Cancel this order") {
                cancel = Some(i);
            }
        }
        if let Some(i) = cancel {
            scene.fleet.cancel(index, i);
        }
    }

    /// What a group at `center` could attack, or is attacking.
    fn targets(
        &mut self,
        ui: &mut Ui,
        center: Vec2,
        attack: Option<u32>,
        scene: &Scene,
    ) -> Option<Order> {
        let mut order = None;
        let picture = scene.battle.picture(Side::Ally);
        let mut contacts: Vec<_> = picture.contacts.iter().collect();
        // Enemies first, then the closest.
        contacts.sort_by(|a, b| {
            let distance = |place: Vec2| place.distance(center);
            let closer = distance(a.position).total_cmp(&distance(b.position));
            scene.is_enemy(b).cmp(&scene.is_enemy(a)).then(closer)
        });
        let count = contacts.len();
        if count == 0 {
            ui.weak("Nothing found yet");
        }
        if !self.all_contacts && count > FEW_CONTACTS + 1 {
            let mut place = 0;
            contacts.retain(|contact| {
                place += 1;
                place <= FEW_CONTACTS || self.contact == Some(contact.id)
            });
        }
        let hidden = count - contacts.len();
        for contact in contacts {
            let chosen = self.contact == Some(contact.id);
            let text = describe_contact(contact, center);
            let text = RichText::new(text).color(if chosen {
                Color32::WHITE
            } else {
                contact_color(contact, scene)
            });
            let row = ui.add(egui::Button::selectable(chosen, text).truncate());
            let row = row.on_hover_ui(|ui| {
                ui.label(describe_contact(contact, center));
                ui.label(format!("Position known to within {:.0} m", contact.error));
                if let Some(echo) = contact.echo {
                    ui.label(format!("Radar cross section {}", square_metres(echo)));
                }
                if contact.velocity != Vec2::ZERO {
                    let knots = contact.velocity.length() / KNOT;
                    ui.label(format!("Moving at {knots:.0} knots"));
                }
            });
            if row.clicked() {
                self.contact = Some(contact.id);
            }
        }
        if hidden > 0 && ui.button(format!("Show {hidden} more")).clicked() {
            self.all_contacts = true;
        } else if self.all_contacts && count > FEW_CONTACTS + 1 && ui.button("Show fewer").clicked()
        {
            self.all_contacts = false;
        }
        let width = ui.available_width();
        if let Some(contact) = attack {
            ui.colored_label(WARNING, format!("Attacking contact {contact}"));
            if theme::main_button(ui, "Cease fire", theme::DANGER, width).clicked() {
                order = Some(Order::CeaseFire);
            }
        } else if let Some(contact) = self.contact {
            let text = format!("Attack contact {contact}");
            let hint = "They will suggest how, and wait for your approval";
            let attack = theme::main_button(ui, &text, theme::DANGER, width);
            if attack.on_hover_text(hint).clicked() {
                order = Some(Order::Attack { contact });
            }
        } else if !picture.contacts.is_empty() {
            ui.weak("Select one to attack it");
        }
        order
    }

    /// Ways to make an order. New kinds of orders get their controls here.
    fn new_order(&mut self, ui: &mut Ui, index: usize, level: &mut Level, scene: &mut Scene) {
        let mut timings = vec![
            (Timing::Now, "Now", "Replaces the current orders"),
            (
                Timing::Queue,
                "Afterwards",
                "When the other orders are done",
            ),
        ];
        if !scene.has_fog() {
            let hint = "Saved with the level, and given whenever it starts";
            timings.push((Timing::LevelStart, "At level start", hint));
        }
        if let Some(timing) = theme::choice(ui, "When", Some(self.timing), &timings) {
            self.timing = timing;
        }

        let mut order = None;
        let others: Vec<usize> = (0..scene.fleet.groups.len())
            .filter(|&other| scene.fleet.can_escort(index, other))
            .collect();
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 12.0) / 3.0;
            let size = egui::vec2(width, 34.0);
            let big = |text: &'static str| egui::Button::new(text).min_size(size);
            let hint = "Then click where to go, on the sea or on the map. Hold Shift for several \
                        places in a row.";
            let is_choosing = self.choosing == Some(Choosing::Destination);
            let sail = egui::Button::selectable(is_choosing, "Move to...")
                .frame_when_inactive(true)
                .min_size(size);
            if ui.add_sized(size, sail).on_hover_text(hint).clicked() {
                self.choosing = (!is_choosing).then_some(Choosing::Destination);
            }
            ui.add_enabled_ui(!others.is_empty(), |ui| {
                let menu = egui::containers::menu::MenuButton::from_button(big("Escort..."));
                let (escort, _) = menu.ui(ui, |ui| {
                    for &other in &others {
                        if ui.button(&scene.fleet.groups[other].name).clicked() {
                            order = Some(Order::Escort { group: other });
                        }
                    }
                });
                escort.on_hover_text("Sail around a group, and shoot down what is fired at it");
            });
            if ui.add_sized(size, big("Stop")).clicked() {
                order = Some(Order::Stop);
            }
        });
        if self.choosing == Some(Choosing::Destination) {
            ui.colored_label(SELECTED_COLOR, "Click where to go. Esc cancels.");
        }

        ui.horizontal(|ui| {
            let group = &scene.fleet.groups[index];
            let ships = group.members.iter().map(|&ship| &scene.fleet.ships[ship]);
            let speeds = ships.map(|ship| ship.hull.max_speed / KNOT);
            let fastest = speeds.reduce(f32::min).unwrap_or(40.0).round();
            let mut knots = self.knots.unwrap_or(group.knots).min(fastest);
            ui.label("Speed");
            ui.spacing_mut().slider_width = (ui.available_width() - 66.0).max(60.0);
            let slider = Slider::new(&mut knots, 1.0..=fastest).fixed_decimals(0);
            let slider = ui.add(slider.suffix(" kn"));
            if slider.changed() {
                self.knots = Some(knots);
            }
            // Only once it is let go, or it would give dozens of orders.
            if !slider.dragged()
                && let Some(knots) = self.knots.take()
            {
                let knots = knots.round();
                order = Some(Order::SetSpeed { knots });
            }
        });

        egui::CollapsingHeader::new("Move by distance").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    DragValue::new(&mut self.kilometres)
                        .range(0.1..=100.0)
                        .speed(0.05)
                        .suffix(" km"),
                );
                egui::Grid::new("compass")
                    .spacing([3.0, 3.0])
                    .show(ui, |ui| {
                        const COMPASS: [[Option<(&str, f32)>; 3]; 3] = [
                            [Some(("NW", 315.0)), Some(("N", 0.0)), Some(("NE", 45.0))],
                            [Some(("W", 270.0)), None, Some(("E", 90.0))],
                            [Some(("SW", 225.0)), Some(("S", 180.0)), Some(("SE", 135.0))],
                        ];
                        for row in COMPASS {
                            for direction in row {
                                let Some((label, heading)) = direction else {
                                    ui.label("");
                                    continue;
                                };
                                let button = egui::Button::new(label).min_size([40.0, 22.0].into());
                                if ui.add(button).clicked() {
                                    let distance = (self.kilometres * 1000.0).round();
                                    order = Some(Order::MoveBy { distance, heading });
                                }
                            }
                            ui.end_row();
                        }
                    });
            });
        });

        if let Some(order) = order {
            self.give(index, order, level, scene);
        }
        if let Some(error) = &self.error {
            ui.colored_label(WARNING, error);
        }
    }

    /// What the helicopters of the group do, and where they should patrol.
    fn helicopters(&mut self, ui: &mut Ui, index: usize, level: &mut Level, scene: &mut Scene) {
        let mut visit = None;
        for helicopter in scene.fleet.helicopters_of(index) {
            let name = helicopters::name(helicopter, &scene.fleet);
            ui.horizontal(|ui| {
                ui.label(name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let hint = "Bring the camera here";
                    if helicopter.is_airborne()
                        && ui.small_button("Look at").on_hover_text(hint).clicked()
                    {
                        visit = Some(helicopter.flat());
                    }
                });
            });
            let share = helicopter.fuel / helicopter.airframe.endurance;
            let color = if share > 0.25 { theme::GOOD } else { WARNING };
            theme::meter(ui, share, color);
            let load = helicopter.load.iter().filter(|(_, count)| *count > 0);
            let load = load.map(|(munition, count)| format!("{count} {}", munition.name));
            let load = load.collect::<Vec<_>>().join(", ");
            let load = if load.is_empty() { "no weapons" } else { &load };
            let decoys = helicopter
                .evasion
                .decoys
                .iter()
                .filter(|(_, count)| *count > 0);
            let decoys = decoys.map(|(decoy, count)| format!(", {count} {}", decoy.name));
            let load = format!("{load}{}", decoys.collect::<String>().to_lowercase());
            let fuel = helicopter.fuel / 60.0;
            let status = format!("{}, {load}, fuel for {fuel:.0} min", activity(helicopter));
            ui.add(egui::Label::new(RichText::new(status).small()).wrap());
        }
        if let Some(place) = visit {
            scene.visit(place, VISIT_DISTANCE * 0.5);
        }

        let is_choosing = self.choosing == Some(Choosing::Patrol);
        let has_patrol = scene.fleet.groups[index].patrol.is_some();
        let mut out = scene.fleet.helicopters_of(index);
        let can_recall = has_patrol || out.any(|helicopter| helicopter.is_out());
        drop(out);
        let mut recall = false;
        ui.horizontal(|ui| {
            let size = egui::vec2((ui.available_width() - 6.0) / 2.0, 30.0);
            let patrol = egui::Button::selectable(is_choosing, "Patrol...")
                .frame_when_inactive(true)
                .min_size(size);
            let hint = "Then click where. They look over the horizon with their radar, and search \
                        for submarines with a sonar that they lower into the water. Everybody \
                        with a receiver hears their radar.";
            if ui.add_sized(size, patrol).on_hover_text(hint).clicked() {
                self.choosing = (!is_choosing).then_some(Choosing::Patrol);
            }
            ui.add_enabled_ui(can_recall, |ui| {
                let back = ui.add_sized(size, egui::Button::new("Recall"));
                recall = back.on_hover_text("Back to their ships").clicked();
            });
        });
        if is_choosing {
            ui.colored_label(SELECTED_COLOR, "Click where to patrol. Esc cancels.");
        }
        if recall {
            self.give(index, Order::Recall, level, scene);
        }
    }

    /// Before the plane from the airbase is called. After that it is a group of
    /// its own.
    fn reserve(&mut self, ui: &mut Ui, plane: &Plane) {
        ui.horizontal(|ui| {
            ui.label(&plane.airframe.name);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak(match plane.sorties {
                    0 => "no more".into(),
                    count => format!("{count} left"),
                });
            });
        });
        let status = match plane.state {
            planes::State::Serviced(left) if plane.sorties > 0 => {
                format!("The next one can start in {}", duration(left))
            }
            _ if plane.sorties == 0 => "There are no more at the airbase".into(),
            _ => format!("Waiting at the airbase with {}", plane_load(plane)),
        };
        ui.add(egui::Label::new(RichText::new(status).small()).wrap());
        ui.add_enabled_ui(plane.can_be_called(), |ui| {
            let hint = "Then click what it should watch over. It comes from an airbase outside the \
                        map, stays for hours, sees ships almost everywhere with its radar, and \
                        drops buoys that listen for submarines. It attacks once you approve. It \
                        stays out of reach of enemy warships by itself.";
            self.sending(ui, "Call in...", hint, ui.available_width());
        });
    }

    /// The button to send the plane somewhere, and what to do next.
    fn sending(&mut self, ui: &mut Ui, text: &str, hint: &str, width: f32) {
        let is_choosing = self.choosing == Some(Choosing::Plane);
        let size = egui::vec2(width, 30.0);
        let button = egui::Button::selectable(is_choosing, text)
            .frame_when_inactive(true)
            .min_size(size);
        if ui.add_sized(size, button).on_hover_text(hint).clicked() {
            self.choosing = (!is_choosing).then_some(Choosing::Plane);
        }
    }

    /// The orders of the plane from the airbase, once it has been called.
    fn plane_panel(&mut self, ui: &mut Ui, scene: &mut Scene) {
        let Some(plane) = scene.fleet.plane_of(Side::Ally) else {
            return;
        };
        ui.heading(&plane.airframe.name);
        ui.weak(plane_doing(plane));
        if plane.is_there() {
            let share = plane.fuel / plane.airframe.endurance;
            let color = if share > 0.25 { theme::GOOD } else { WARNING };
            theme::meter(ui, share, color);
            ui.label(format!("Can stay for {}", duration(plane.fuel)));
        }
        let status = format!("Carries {}", plane_load(plane));
        ui.add(egui::Label::new(RichText::new(status).small()).wrap());
        if scene.is_watching() {
            ui.colored_label(
                SELECTED_COLOR,
                "Hold the right mouse button to look around.",
            );
        }

        theme::section(ui, "Orders");
        let can_release = plane.can_be_released();
        let mut release = false;
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 6.0) / 2.0;
            ui.add_enabled_ui(plane.can_be_called(), |ui| {
                let hint = "Then click where to look for submarines. It sees ships from far \
                            away, and stays out of reach of their missiles unless you send it \
                            closer.";
                self.sending(ui, "Search...", hint, width);
            });
            ui.add_enabled_ui(can_release, |ui| {
                let home = ui.add_sized([width, 30.0], egui::Button::new("Send home"));
                release = home.on_hover_text("It won't come back").clicked();
            });
        });
        if self.choosing == Some(Choosing::Plane) {
            ui.colored_label(SELECTED_COLOR, "Click where to search. Esc cancels.");
        }

        let (place, attack) = (plane.flat(), plane.attack);
        let mut order = None;
        if can_release {
            theme::section(ui, "Contacts");
            order = self.targets(ui, place, attack, scene);
        }
        let Some(plane) = scene.fleet.plane_of_mut(Side::Ally) else {
            return;
        };
        match order {
            Some(Order::Attack { contact }) => plane.order_attack(contact),
            Some(_) => plane.cease_fire(),
            None => {}
        }
        if release {
            plane.release();
        }
    }

    fn group_settings(
        &mut self,
        ui: &mut Ui,
        index: usize,
        level: &mut Level,
        catalog: &Catalog,
        scene: &mut Scene,
    ) {
        let name = level.groups[index].name.clone();
        let is_member = |ship: &Option<String>| ship.as_ref() == Some(&name);
        let members: Vec<usize> = (0..level.ships.len())
            .filter(|&i| is_member(&level.ships[i].group))
            .collect();
        egui::CollapsingHeader::new(format!("Reorganise ({})", members.len()))
            .id_salt("members")
            .default_open(!scene.has_fog())
            .show(ui, |ui| {
                for ship in members {
                    let text = ship_name(level, catalog, ship);
                    if scene.has_fog() {
                        ui.label(text);
                    } else if removable(ui, &text, "Take out of the group") {
                        level.ships[ship].group = None;
                    }
                }
                ui.menu_button("Add a ship", |ui| {
                    let mut others = 0;
                    for ship in 0..level.ships.len() {
                        let hidden = scene.has_fog() && !is_ours(level, ship);
                        if hidden || is_member(&level.ships[ship].group) {
                            continue;
                        }
                        others += 1;
                        let mut text = ship_name(level, catalog, ship);
                        if let Some(group) = &level.ships[ship].group {
                            text += &format!(" (from {group})");
                        }
                        if ui.button(text).clicked() {
                            level.ships[ship].group = Some(name.clone());
                        }
                    }
                    if others == 0 {
                        ui.weak("There are no others");
                    }
                });
            });

        let group = &mut level.groups[index];
        let editing = !scene.has_fog();
        let start = format!("At level start ({})", group.orders.len());
        if editing {
            egui::CollapsingHeader::new(start)
                .id_salt("start")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Speed");
                        ui.add(Slider::new(&mut group.speed, 1.0..=40.0).suffix(" kn"));
                    });
                    let mut remove = None;
                    for (i, order) in group.orders.iter().enumerate() {
                        if removable(ui, &format!("{}. {order}", i + 1), "Remove") {
                            remove = Some(i);
                        }
                    }
                    if let Some(i) = remove {
                        group.orders.remove(i);
                    }
                });
        }

        if editing
            && ui
                .button("Disband")
                .on_hover_text("Its ships stay, without a group")
                .clicked()
        {
            level.remove_group(index);
            self.deselect();
        }
    }

    fn show_messages(&mut self, context: &egui::Context) {
        let now = context.input(|i| i.time);
        self.messages
            .retain_mut(|message| *message.end.get_or_insert(now + MESSAGE_TIME) > now);
        if self.messages.is_empty() {
            return;
        }
        // Below the goals, and above the panel for orders.
        let top = below_goals(context);
        egui::Area::new(egui::Id::unique("messages"))
            .anchor(
                Align2::RIGHT_TOP,
                [-12.0, top - context.content_rect().top()],
            )
            .interactable(false)
            .show(context, |ui| {
                theme::frame().show(ui, |ui| {
                    ui.set_width(PANEL_WIDTH);
                    ui.spacing_mut().item_spacing.y = 3.0;
                    let mut room = NEWS_HEIGHT - 28.0;
                    let mut lines = Vec::new();
                    for message in self.messages.iter().rev().take(NEWS) {
                        let text = match message.count {
                            1 => message.text.clone(),
                            count => format!("{} (×{count})", message.text),
                        };
                        let font = egui::FontId::proportional(13.0);
                        let line = ui.painter().layout(text, font, theme::TEXT, PANEL_WIDTH);
                        room -= line.size().y + 3.0;
                        if room < 0.0 && !lines.is_empty() {
                            break;
                        }
                        lines.push(line);
                    }
                    for line in lines.into_iter().rev() {
                        ui.label(line);
                    }
                });
            });
    }
}

/// Next to the cursor: how far it is to the place under it.
fn describe_move(
    painter: &egui::Painter,
    scene: &Scene,
    group: usize,
    place: Vec2,
    pointer: egui::Pos2,
) {
    let Some(fleet_group) = scene.fleet.groups.get(group) else {
        return;
    };
    let Some(center) = scene.fleet.center(group) else {
        return;
    };
    let way = place - center;
    let mut text = format!("{:.1} km, {:03.0}°", way.length() / 1000.0, bearing(way));
    let minutes = way.length() / (fleet_group.knots.max(1.0) * KNOT) / 60.0;
    text += &format!("\nabout {minutes:.0} min at {:.0} knots", fleet_group.knots);
    let draught = fleet_group
        .members
        .iter()
        .map(|&i| scene.fleet.ships[i].hull.draught)
        .fold(0.0, f32::max);
    if scene.ground_height(place).is_some_and(|h| h > -draught) {
        text += "\nToo shallow: will stop at the nearest open water";
    }
    cursor_text(painter, pointer, text);
}

/// Next to the cursor: how long the helicopters of the group need to this place.
fn describe_patrol(
    painter: &egui::Painter,
    scene: &Scene,
    group: usize,
    place: Vec2,
    pointer: egui::Pos2,
) {
    let Some(helicopter) = scene.fleet.helicopters_of(group).next() else {
        return;
    };
    let way = place - helicopter.flat();
    let minutes = way.length() / helicopter.airframe.speed / 60.0;
    let kilometres = way.length() / 1000.0;
    let mut text = format!("Patrol {kilometres:.1} km away, {:03.0}°", bearing(way));
    text += &format!("\nabout {minutes:.0} min to get there");
    if !helicopter.can_reach(place) {
        text += "\nToo far: it could not come back";
    }
    cursor_text(painter, pointer, text);
}

/// Next to the cursor: how long the plane needs to this place.
fn describe_call(painter: &egui::Painter, scene: &Scene, place: Vec2, pointer: egui::Pos2) {
    let Some(plane) = scene.fleet.plane_of(Side::Ally) else {
        return;
    };
    let (way, stay) = (duration(plane.time_to(place)), duration(plane.fuel));
    let mut text = format!("Search here\nthere in {way}, can stay for {stay}");
    if planes::is_risky(place, scene.battle.picture(Side::Ally)) {
        text += "\nEnemy missiles can reach it here. It will go if you send it.";
    }
    cursor_text(painter, pointer, text);
}

/// "3 h 20 min"
fn duration(seconds: f32) -> String {
    let minutes = (seconds / 60.0).ceil() as u32;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// What a plane is up to, after it was called.
pub fn plane_doing(plane: &Plane) -> String {
    match plane.activity() {
        planes::Activity::Starting | planes::Activity::OnTheWay => {
            let left = plane.area.map_or(0.0, |area| plane.time_to(area));
            format!("On its way, there in {}", duration(left))
        }
        planes::Activity::Searching => "Searching".into(),
        planes::Activity::StandingOff => "Watching from a safe distance".into(),
        planes::Activity::Attacking => "Attacking".into(),
        planes::Activity::Locating => "Attacking, looks for the target with buoys".into(),
        planes::Activity::Evading => "Evading a missile".into(),
        planes::Activity::Leaving => "On its way home".into(),
        planes::Activity::Lost => "Shot down".into(),
        planes::Activity::Ready | planes::Activity::Serviced => "At the airbase".into(),
    }
}

/// "5 Mk 54 torpedo, 2 Harpoon, 118 buoys"
fn plane_load(plane: &Plane) -> String {
    let load = plane.load.iter().filter(|(_, count)| *count > 0);
    let load = load.map(|(munition, count)| format!("{count} {}, ", munition.name));
    let load: String = load.collect();
    format!("{load}{} buoys", plane.buoys)
}

fn cursor_text(painter: &egui::Painter, pointer: egui::Pos2, text: String) {
    let at = pointer + egui::vec2(16.0, 12.0);
    let font = egui::FontId::proportional(14.0);
    let text = painter.layout_no_wrap(text, font, SELECTED_COLOR);
    let back = egui::Rect::from_min_size(at, text.size()).expand(5.0);
    painter.rect_filled(back, 2.0, theme::BACK);
    painter.galley(at, text, SELECTED_COLOR);
}

fn activity(helicopter: &Helicopter) -> String {
    let minutes = |seconds: f32| (seconds / 60.0).ceil();
    match (helicopter.activity(), helicopter.state) {
        (Activity::Serviced, State::Serviced(left)) => {
            format!("Refuelling, {:.0} min", minutes(left))
        }
        (Activity::OnDeck | Activity::Serviced, _) => "On deck".into(),
        (Activity::Starting, _) => "Taking off".into(),
        (Activity::OnTheWay, _) => "On patrol".into(),
        (Activity::Listening, _) => "Sonar in the water".into(),
        (Activity::Attacking, _) => "Attacking".into(),
        (Activity::Locating, _) => "Attacking, looks for the target with its sonar".into(),
        (Activity::Evading, _) => "Evading a missile".into(),
        (Activity::Returning, _) => "On its way back".into(),
    }
}

/// Compass degrees.
pub fn bearing(way: Vec2) -> f32 {
    way.x.atan2(-way.y).to_degrees().rem_euclid(360.0)
}

/// An order as the player would say it, seen from the group that has it.
pub fn order_text(order: &Order, group: usize, fleet: &Fleet) -> String {
    match order {
        Order::MoveTo { position } => {
            let way = Vec2::from(*position) - fleet.center(group).unwrap_or_default();
            let kilometres = way.length() / 1000.0;
            format!("sail {kilometres:.0} km to {:03.0}°", bearing(way))
        }
        Order::Patrol { position } => {
            let way = Vec2::from(*position) - fleet.center(group).unwrap_or_default();
            let kilometres = way.length() / 1000.0;
            format!("patrol {kilometres:.0} km to {:03.0}°", bearing(way))
        }
        Order::Escort { group } => {
            let other = fleet.groups.get(*group);
            format!("escort {}", other.map_or("nobody", |other| &other.name))
        }
        other => other.to_string(),
    }
}

/// For lines on the sea.
fn linear(color: Color32, opacity: f32) -> Vec4 {
    let color = egui::Rgba::from(color);
    Vec4::new(color.r(), color.g(), color.b(), opacity)
}

/// Does this ship belong to the player's navy?
fn is_ours(level: &Level, ship: usize) -> bool {
    let group = level.ships[ship].group.as_ref();
    let group = level.groups.iter().find(|g| Some(&g.name) == group);
    group.is_some_and(|group| group.side == Side::Ally && group.role == GroupRole::Naval)
}

fn ship_name(level: &Level, catalog: &Catalog, index: usize) -> String {
    let id = &level.ships[index].ship;
    let name = catalog.ships.get(id).map_or(id, |ship| &ship.name);
    format!("{}. {name}", index + 1)
}

/// How the group defends itself, what it sends out and how deep it is. Returns
/// what was changed.
fn stance(ui: &mut Ui, index: usize, scene: &Scene) -> Option<Order> {
    let group = &scene.fleet.groups[index];
    let members = || group.members.iter().map(|&ship| &scene.fleet.ships[ship]);
    let has_enemies = scene.fleet.has_enemies();
    let has_radar = members().any(|ship| ship.equipment.radar.is_some());
    let mut order = None;
    if !has_enemies {
        theme::section(ui, "Sensors");
    }
    if has_enemies {
        let choices = [
            (
                false,
                "Ask me",
                "You decide about every intercept, and turn away from torpedoes yourself",
            ),
            (
                true,
                "Automatic",
                "The group shoots down missiles and runs from torpedoes without asking, and \
                 proposes targets. It still asks for permission before it attacks anybody.",
            ),
        ];
        let on = theme::choice(ui, "Defence", Some(group.automatic), &choices);
        order = on.map(|on| Order::Automatic { on });
    }
    if has_radar {
        let choices = [
            (
                RadarMode::Active,
                "Active",
                "Finds ships up to the horizon and guides interceptors, but the enemy hears it \
                 from far beyond the horizon",
            ),
            (
                RadarMode::Passive,
                "Silent",
                "Only listens to the radars of others",
            ),
        ];
        let mode = theme::choice(ui, "Radar", Some(group.radar), &choices);
        order = order.or(mode.map(|mode| Order::Radar { mode }));
    }
    order = order.or(under_water(ui, group, &scene.fleet.ships));
    if has_enemies {
        order = order.or(chaff(ui, group, &scene.fleet.ships));
    }
    order
}

/// How well the enemy can find the group with radar.
fn signature(ui: &mut Ui, index: usize, scene: &Scene) {
    let members = &scene.fleet.groups[index].members;
    let ships = members.iter().map(|&ship| &scene.fleet.ships[ship]);
    let hulls = ships.filter(|ship| !ship.is_submerged());
    let hulls = hulls.map(|ship| &ship.hull);
    let Some(hull) = hulls.max_by(|a, b| a.echo.total_cmp(&b.echo)) else {
        return;
    };
    theme::section(ui, "Seen by radar");
    let distance = radar::found_from(hull, scene.environment.sight()) / 1000.0;
    ui.label(format!("A warship finds you from {distance:.0} km"));
    let name = &hull.model;
    let echo = square_metres(hull.echo);
    ui.add(egui::Label::new(RichText::new(format!("{name}: {echo}")).weak()).wrap())
        .on_hover_text(
            "Radar cross section of the ship that shows up the most. Sloped sides make it small. \
             It is several times larger from the side than from ahead, so turn your bow towards \
             the enemy to stay hidden for longer. Rough seas and rain hide ships too.",
        );
}

/// "1,200 m²", with no more digits than anybody could know.
pub fn square_metres(area: f32) -> String {
    let step = 10.0_f32.powf(area.max(10.0).log10().floor() - 1.0);
    let digits = ((area / step).round() * step).round() as u32;
    match (digits / 1000, digits % 1000) {
        (0, rest) => format!("{rest} m²"),
        (thousands, rest) => format!("{thousands},{rest:03} m²"),
    }
}

/// How deep the group is and how it listens.
fn under_water(ui: &mut Ui, group: &Group, ships: &[Ship]) -> Option<Order> {
    let members = || group.members.iter().map(|&ship| &ships[ship]);
    let mut order = None;
    let mut sonars = members().filter_map(|ship| ship.equipment.sonar.as_ref());
    if sonars.any(|sonar| sonar.active_range > 0.0) {
        let choices = [
            (
                SonarMode::Active,
                "Active",
                "Finds submarines close by, however quiet they are, and tells exactly where \
                 they are. Everybody hears it from far away",
            ),
            (
                SonarMode::Passive,
                "Silent",
                "Only listens. The slower the group is, the more it hears, and the longer it \
                 follows a contact, the better it knows where that is",
            ),
        ];
        let mode = theme::choice(ui, "Sonar", Some(group.sonar), &choices);
        order = mode.map(|mode| Order::Sonar { mode });
    }
    let towed = |ship: &&Ship| ship.equipment.towed_sonar.is_some();
    let limit = members()
        .filter_map(|ship| ship.equipment.towed_sonar.as_ref())
        .map(|sonar| sonar.max_speed)
        .reduce(f32::min);
    if let Some(limit) = limit {
        let hint = format!(
            "A long cable full of microphones behind the ship. It hears submarines from much \
             further away, but the ship can't go faster than {limit:.0} knots while it is out. It \
             takes a few minutes to let it out or take it in."
        );
        let choices = [(true, "Out", hint.as_str()), (false, "In", hint.as_str())];
        let out = theme::choice(ui, "Towed", Some(group.towing), &choices);
        order = order.or(out.map(|out| Order::TowedSonar { out }));
        let count = members().filter(towed).count() as f32;
        let share = members().filter(towed).map(|ship| ship.tow).sum::<f32>() / count;
        if share > 0.0 && share < 1.0 {
            theme::meter(ui, share, theme::ACCENT);
        }
    }
    if members().any(|ship| ship.hull.dive.is_some()) {
        let choices = [
            (
                Depth::Surface,
                "Surface",
                "In full view of radar and lookouts",
            ),
            (
                Depth::Periscope,
                "Periscope",
                "Only the masts show, but radar can find them from up to 9 km. Missiles can be \
                 launched, and enemy radars are heard",
            ),
            (
                Depth::Deep,
                "Deep",
                "Only sonar can find it, and ships on the surface hear half as far. Only \
                 torpedoes can be launched",
            ),
        ];
        let depth = theme::choice(ui, "Depth", Some(group.depth), &choices);
        order = order.or(depth.map(|depth| Order::Dive { depth }));
    }
    order
}

/// The rockets that hide the group from radar.
fn chaff(ui: &mut Ui, group: &Group, ships: &[Ship]) -> Option<Order> {
    let members = || group.members.iter().map(|&ship| &ships[ship].equipment);
    let loads = members().flat_map(|equipment| &equipment.mounts);
    let mut loads = loads.flat_map(|mount| &mount.load);
    if !loads.any(|(munition, _)| munition.role == Role::Screen) {
        return None;
    }
    let rockets: u32 = members()
        .map(|equipment| equipment.count(Role::Screen))
        .sum();
    let hint = "Rockets hang a curtain of chaff between the group and the nearest enemy. No radar \
                sees through it for ten minutes, not yours either. Go silent as well, or your \
                radar can still be heard, and sail away behind it.";
    ui.add_enabled_ui(rockets > 0, |ui| {
        let text = format!("Fire chaff screen ({rockets} rockets left)");
        let screen = wide_button(ui, text).on_hover_text(hint);
        screen.clicked().then_some(Order::ChaffScreen)
    })
    .inner
}

fn ships_and_weapons(ui: &mut Ui, index: usize, level: &Level, catalog: &Catalog, scene: &Scene) {
    let members = &scene.fleet.groups[index].members;
    let ships = || members.iter().map(|&ship| &scene.fleet.ships[ship]);
    for ship in ships() {
        ui.label(ship_name(level, catalog, ship.placement));
        ship_state(ui, ship);
        if ship.is_evading() {
            ui.colored_label(WARNING, "Running from a torpedo");
        }
    }
    egui::CollapsingHeader::new("Weapons left").show(ui, |ui| stores(ui, ships()));
}

/// Its damage, in a colour that says how bad it is.
fn ship_state(ui: &mut Ui, ship: &Ship) {
    let damage = &ship.damage;
    let color = if damage.is_out_of_action() {
        ENEMY_COLOR
    } else if damage.hull < 0.98 {
        WARNING
    } else {
        theme::GOOD
    };
    theme::meter(ui, damage.hull, color);
    ui.label(RichText::new(damage.describe()).color(color).small());
}

/// Everything that these ships can still fire.
fn stores<'a>(ui: &mut Ui, ships: impl Iterator<Item = &'a Ship>) {
    let mut total: Vec<(String, u32)> = Vec::new();
    for (munition, count) in ships.flat_map(|ship| ship.equipment.stores()) {
        match total.iter_mut().find(|(name, _)| *name == munition.name) {
            Some((_, sum)) => *sum += count,
            None => total.push((munition.name.clone(), count)),
        }
    }
    egui::Grid::new("stores").num_columns(2).show(ui, |ui| {
        for (name, count) in total {
            ui.weak(name);
            ui.label(count.to_string());
            ui.end_row();
        }
    });
}

/// Each weapon of one ship.
fn weapons(ui: &mut Ui, ship: &Ship) {
    egui::CollapsingHeader::new("Weapons").show(ui, |ui| {
        for mount in &ship.equipment.mounts {
            if mount.working {
                ui.label(&mount.name);
            } else {
                ui.colored_label(WARNING, format!("{} (destroyed)", mount.name));
            }
            for (munition, count) in &mount.load {
                ui.weak(format!("   {count} {}", munition.name));
            }
        }
    });
}

/// A line of text with a cross. Returns true if that was clicked.
fn removable(ui: &mut Ui, text: &str, hint: &str) -> bool {
    ui.horizontal(|ui| {
        let remove = ui.small_button("×").on_hover_text(hint).clicked();
        ui.add(egui::Label::new(text).truncate());
        remove
    })
    .inner
}
