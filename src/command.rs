//! Commanding the fleet: selecting ships and groups in the world, and the panel
//! on the right to put ships into groups and give orders.
//!
//! Orders act on the running game, unless they are meant for the start of the
//! level. Groups are part of the level, but editing them doesn't restart it.
//! During a battle, only the player's own groups can be commanded.

use egui::{Align2, Color32, ComboBox, DragValue, RichText, Slider, Stroke, Ui};
use glam::Vec2;

use crate::combat::weapons::Role;
use crate::combat_ui::{describe_contact, draw_marks};
use crate::data::{Catalog, GroupRole, Level, Side, limits};
use crate::dev_menu::{Change, VISIT_DISTANCE, WARNING, rounded};
use crate::events::GameEvent;
use crate::fleet::{Group, When};
use crate::orders::{Depth, Order, RadarMode, SonarMode};
use crate::scene::{ObjectId, Scene};
use crate::ship::{KNOT, Ship};
use crate::world_ui::{
    ENEMY_COLOR, ROUTE_COLOR, SELECTED_COLOR, Viewport, draw_routes, group_labels,
};

const PANEL_WIDTH: f32 = 270.0;
/// Seconds for which a message stays on the screen.
const MESSAGE_TIME: f64 = 8.0;

pub struct Command {
    pub show_routes: bool,
    selected: Selected,
    /// The number of the enemy contact that the player is looking at.
    contact: Option<u32>,
    /// The next click on the map is a destination.
    choosing_place: bool,
    timing: Timing,
    kilometres: f32,
    knots: f32,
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
            selected: Selected::Nothing,
            contact: None,
            choosing_place: false,
            timing: Timing::Now,
            kilometres: 1.0,
            knots: 20.0,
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
        if self.selected_group().is_none() {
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
        self.choosing_place = false;
        self.timing = Timing::Now;
        self.error = None;
    }

    /// Undo one step. Returns false if there was nothing to undo.
    pub fn cancel(&mut self) -> bool {
        if self.choosing_place {
            self.choosing_place = false;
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
                self.tell(format!("{name}: done, {order}"));
            }
            GameEvent::Report { text } => self.tell(text.clone()),
            GameEvent::SceneLoaded => {
                self.contact = None;
                self.messages.clear();
            }
            _ => {}
        }
    }

    /// The objects to outline.
    pub fn outlined(&self, scene: &Scene) -> Vec<ObjectId> {
        let ships = &scene.fleet.ships;
        let chosen: Vec<usize> = match &self.selected {
            Selected::Nothing => Vec::new(),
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
            Selected::Group(group) if *group >= level.groups.len() => self.deselect(),
            _ => {}
        }
        let picture = scene.battle.picture(Side::Ally);
        self.contact = self.contact.filter(|id| picture.contact(*id).is_some());

        let view = Viewport::new(context.content_rect(), &scene.camera);
        let painter = context.layer_painter(egui::LayerId::background());
        if self.show_routes {
            draw_routes(&painter, &view, scene);
        }
        let from = self.selected_group().and_then(|g| scene.fleet.center(g));
        draw_marks(&painter, &view, scene, self.contact, from);
        let label = group_labels(context, &view, scene, self.selected_group());
        if let Some(group) = label {
            self.select_group(group);
        }
        let before = level.clone();
        self.show_messages(context);
        self.panel(context, level, catalog, scene);
        self.world_input(context, &painter, &view, level, scene, label.is_some());
        Change::between(&before, level)
    }

    /// Selecting ships and choosing destinations with the mouse.
    fn world_input(
        &mut self,
        context: &egui::Context,
        painter: &egui::Painter,
        view: &Viewport,
        level: &mut Level,
        scene: &mut Scene,
        label_clicked: bool,
    ) {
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

        if self.choosing_place {
            let Some(group) = self.selected_group() else {
                return;
            };
            self.cursor = egui::CursorIcon::Crosshair;
            context.set_cursor_icon(self.cursor);
            let Some(place) = scene.surface_on(&view.ray(pointer)) else {
                return; // the sky
            };
            let place = Vec2::from(rounded(place));
            preview_move(painter, view, scene, group, place, pointer);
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
        self.choosing_place
    }

    /// The destination has been clicked. With `more`, another one follows.
    pub fn choose_place(&mut self, place: Vec2, more: bool, level: &mut Level, scene: &mut Scene) {
        let Some(group) = self.selected_group() else {
            return;
        };
        let position = rounded(place);
        if more && self.timing == Timing::Now {
            // Several places in a row make a route.
            scene
                .fleet
                .give(group, Order::MoveTo { position }, When::Later);
        } else {
            self.give(group, Order::MoveTo { position }, level, scene);
        }
        self.choosing_place = more;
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
        };
        let mut open = true;
        let height = context.content_rect().height() - 90.0;
        egui::Window::new(title)
            .id(egui::Id::unique("command"))
            .anchor(Align2::RIGHT_TOP, [-12.0, 12.0])
            .default_width(PANEL_WIDTH)
            .auto_sized()
            .collapsible(false)
            .open(&mut open)
            .show(context, |ui| {
                ui.set_width(PANEL_WIDTH);
                // Only as tall as needed, but never taller than the window.
                let scroll = egui::ScrollArea::vertical().max_height(height.max(100.0));
                scroll.show(ui, |ui| match self.selected.clone() {
                    Selected::Nothing => {}
                    Selected::Ships(ships) => self.ship_panel(ui, &ships, level, catalog, scene),
                    Selected::Group(group) => self.group_panel(ui, group, level, catalog, scene),
                });
            });
        if !open {
            self.deselect();
        }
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

    fn group_panel(
        &mut self,
        ui: &mut Ui,
        index: usize,
        level: &mut Level,
        catalog: &Catalog,
        scene: &mut Scene,
    ) {
        let mut name = level.groups[index].name.clone();
        let field = egui::TextEdit::singleline(&mut name)
            .font(egui::TextStyle::Heading)
            .desired_width(f32::INFINITY);
        if ui.add(field).on_hover_text("Click to rename").changed() {
            level.rename_group(index, name);
        }
        // Missing for one frame after it was made.
        if index < scene.fleet.groups.len() {
            self.current_orders(ui, index, scene);
            ui.separator();
            if scene.fleet.has_enemies() {
                self.combat(ui, index, level, catalog, scene);
                ui.separator();
            }
            self.new_order(ui, index, level, scene);
        }
        ui.separator();
        self.group_settings(ui, index, level, catalog, scene);
    }

    fn current_orders(&mut self, ui: &mut Ui, index: usize, scene: &mut Scene) {
        let group = &scene.fleet.groups[index];
        let ships = group.members.len();
        ui.weak(format!(
            "{ships} {}, up to {} knots",
            if ships == 1 { "ship" } else { "ships" },
            group.knots
        ));
        let orders: Vec<_> = group
            .orders()
            .map(|order| match order {
                Order::Escort { group } => {
                    let other = scene.fleet.groups.get(*group);
                    format!("escort {}", other.map_or("nobody", |other| &other.name))
                }
                other => other.to_string(),
            })
            .collect();
        if orders.is_empty() {
            ui.label("Waiting for orders");
        }
        let mut cancel = None;
        for (i, order) in orders.iter().enumerate() {
            if removable(ui, &format!("{}. {order}", i + 1), "Cancel this order") {
                cancel = Some(i);
            }
        }
        if let Some(i) = cancel {
            scene.fleet.cancel(index, i);
        }
    }

    /// Radar, contacts, attacks and what is left to fire.
    fn combat(
        &mut self,
        ui: &mut Ui,
        index: usize,
        level: &Level,
        catalog: &Catalog,
        scene: &mut Scene,
    ) {
        let group = &scene.fleet.groups[index];
        let mut order = None;
        let mut on = group.automatic;
        let automatic = ui.checkbox(&mut on, "Automatic").on_hover_text(
            "The group shoots down missiles and runs from torpedoes without asking, and proposes \
             targets. It still asks for permission before it attacks anybody.",
        );
        if automatic.changed() {
            order = Some(Order::Automatic { on });
        }
        let has_radar = |ship: &usize| scene.fleet.ships[*ship].equipment.radar.is_some();
        if group.members.iter().any(has_radar) {
            ui.horizontal(|ui| {
                ui.strong("Radar");
                for (mode, name, hint) in [
                    (
                        RadarMode::Active,
                        "Active",
                        "Finds ships up to the horizon and guides interceptors, but the enemy \
                     hears it from far beyond the horizon",
                    ),
                    (
                        RadarMode::Passive,
                        "Passive",
                        "Only listens to the radars of others",
                    ),
                ] {
                    let chosen = ui.selectable_label(group.radar == mode, name);
                    if chosen.on_hover_text(hint).clicked() {
                        order = Some(Order::Radar { mode });
                    }
                }
            });
        }

        order = order.or(under_water(ui, group, &scene.fleet.ships));

        ui.strong("Contacts");
        let center = scene.fleet.center(index).unwrap_or_default();
        let picture = scene.battle.picture(group.side);
        let mut contacts: Vec<_> = picture.contacts.iter().collect();
        contacts.sort_by(|a, b| {
            let distance = |place: Vec2| place.distance(center);
            distance(a.position).total_cmp(&distance(b.position))
        });
        if contacts.is_empty() {
            ui.weak("Nothing found yet");
        }
        for contact in contacts {
            let chosen = self.contact == Some(contact.id);
            let row = ui.selectable_label(chosen, describe_contact(contact, center));
            let row = row.on_hover_ui(|ui| {
                ui.label(format!("Position known to within {:.0} m", contact.error));
                if contact.velocity != Vec2::ZERO {
                    let knots = contact.velocity.length() / KNOT;
                    ui.label(format!("Moving at {knots:.0} knots"));
                }
            });
            if row.clicked() {
                self.contact = Some(contact.id);
            }
        }
        if let Some(contact) = group.attack {
            ui.colored_label(WARNING, format!("Attacking contact {contact}"));
            if wide_button(ui, "Cease fire").clicked() {
                order = Some(Order::CeaseFire);
            }
        } else if let Some(contact) = self.contact {
            let text = RichText::new(format!("Attack contact {contact}")).color(SELECTED_COLOR);
            let hint = "The ships will suggest how, and wait for your approval";
            if wide_button(ui, text).on_hover_text(hint).clicked() {
                order = Some(Order::Attack { contact });
            }
        } else if !picture.contacts.is_empty() {
            ui.weak("Select one to attack it");
        }

        let has_rockets = |ship: &usize| {
            let mounts = &scene.fleet.ships[*ship].equipment.mounts;
            let mut loads = mounts.iter().flat_map(|mount| &mount.load);
            loads.any(|(munition, _)| munition.role == Role::Screen)
        };
        let has_rockets = group.members.iter().any(has_rockets);
        let rockets: u32 = group
            .members
            .iter()
            .map(|&ship| scene.fleet.ships[ship].equipment.count(Role::Screen))
            .sum();
        let screen = egui::Button::new(format!("Chaff screen ({rockets} rockets left)"))
            .min_size([ui.available_width(), 24.0].into());
        let hint = "Rockets hang a curtain of chaff between the group and the nearest enemy. No \
                    radar sees through it for ten minutes, not yours either. Go passive as \
                    well, or your radar can still be heard, and sail away behind it.";
        if has_rockets
            && ui
                .add_enabled(rockets > 0, screen)
                .on_hover_text(hint)
                .clicked()
        {
            order = Some(Order::ChaffScreen);
        }

        let members = group.members.clone();
        egui::CollapsingHeader::new("State and weapons")
            .default_open(true)
            .show(ui, |ui| {
                for &ship in &members {
                    let ship = &scene.fleet.ships[ship];
                    ui.label(ship_name(level, catalog, ship.placement));
                    ship_state(ui, ship);
                    if ship.is_evading() {
                        ui.colored_label(WARNING, "Running from a torpedo");
                    }
                }
                stores(ui, members.iter().map(|&ship| &scene.fleet.ships[ship]));
            });
        if let Some(order) = order {
            scene.fleet.give(index, order, When::Now);
        }
    }

    /// Ways to make an order. New kinds of orders get their controls here.
    fn new_order(&mut self, ui: &mut Ui, index: usize, level: &mut Level, scene: &mut Scene) {
        ui.strong("New order");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.timing, Timing::Now, "Now")
                .on_hover_text("Replaces the current orders");
            ui.selectable_value(&mut self.timing, Timing::Queue, "Afterwards")
                .on_hover_text("When the other orders are done");
            if !scene.has_fog() {
                ui.selectable_value(&mut self.timing, Timing::LevelStart, "At level start")
                    .on_hover_text("Saved with the level, and given whenever it starts");
            }
        });

        let mut order = None;
        if self.choosing_place {
            if wide_button(ui, "Click on the map... (Esc cancels)").clicked() {
                self.choosing_place = false;
            }
            ui.weak("Hold Shift to add several places in a row.");
        } else if wide_button(ui, "Move to a place on the map").clicked() {
            self.choosing_place = true;
        }

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label("Move");
                ui.add(
                    DragValue::new(&mut self.kilometres)
                        .range(0.1..=100.0)
                        .speed(0.05)
                        .suffix(" km"),
                );
            });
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
                            let button = egui::Button::new(label).min_size([38.0, 22.0].into());
                            if ui.add(button).clicked() {
                                let distance = (self.kilometres * 1000.0).round();
                                order = Some(Order::MoveBy { distance, heading });
                            }
                        }
                        ui.end_row();
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.add(Slider::new(&mut self.knots, 1.0..=40.0).fixed_decimals(0));
            if ui.button("Set speed").clicked() {
                let knots = self.knots.round();
                order = Some(Order::SetSpeed { knots });
            }
        });
        if wide_button(ui, "Stop").clicked() {
            order = Some(Order::Stop);
        }
        let others: Vec<usize> = (0..scene.fleet.groups.len())
            .filter(|&other| scene.fleet.can_escort(index, other))
            .collect();
        if !others.is_empty() {
            ui.menu_button("Escort a group...", |ui| {
                for other in others {
                    if ui.button(&scene.fleet.groups[other].name).clicked() {
                        order = Some(Order::Escort { group: other });
                    }
                }
            })
            .response
            .on_hover_text("Sail around it, and shoot down what is fired at it");
        }

        if let Some(order) = order {
            self.give(index, order, level, scene);
        }
        if let Some(error) = &self.error {
            ui.colored_label(WARNING, error);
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
        egui::CollapsingHeader::new(format!("Ships ({})", members.len()))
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

        ui.horizontal(|ui| {
            if ui.button("Look at").clicked()
                && index < scene.fleet.groups.len()
                && let Some(center) = scene.fleet.center(index)
            {
                let members = &scene.fleet.groups[index].members;
                let first = members.first().map(|&ship| &scene.fleet.ships[ship]);
                match first.filter(|ship| ship.is_submerged()) {
                    Some(ship) => scene.camera.dive_to(ship.position, ship.depth),
                    None => scene.camera.visit(center, VISIT_DISTANCE * 2.0),
                }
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
        });
    }

    fn show_messages(&mut self, context: &egui::Context) {
        let now = context.input(|i| i.time);
        self.messages
            .retain_mut(|message| *message.end.get_or_insert(now + MESSAGE_TIME) > now);
        if self.messages.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("messages"))
            .anchor(Align2::CENTER_BOTTOM, [0.0, -20.0])
            .interactable(false)
            .show(context, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    for message in self.messages.iter().rev().take(6).rev() {
                        ui.label(match message.count {
                            1 => message.text.clone(),
                            count => format!("{} (×{count})", message.text),
                        });
                    }
                });
            });
    }
}

/// A line from the group to the place under the cursor.
fn preview_move(
    painter: &egui::Painter,
    view: &Viewport,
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
    view.line(painter, center, place, Stroke::new(2.0, SELECTED_COLOR));
    let way = place - center;
    let heading = way.x.atan2(-way.y).to_degrees().rem_euclid(360.0);
    let mut text = format!("{:.1} km, {heading:.0}°", way.length() / 1000.0);
    let draught = fleet_group
        .members
        .iter()
        .map(|&i| scene.fleet.ships[i].hull.draught)
        .fold(0.0, f32::max);
    if scene.ground_height(place).is_some_and(|h| h > -draught) {
        text += "\nToo shallow: will stop at the nearest open water";
    }
    let at = pointer + egui::vec2(16.0, 12.0);
    let font = egui::FontId::proportional(14.0);
    let text = painter.layout_no_wrap(text, font, ROUTE_COLOR);
    let back = egui::Rect::from_min_size(at, text.size()).expand(4.0);
    painter.rect_filled(back, 3.0, Color32::from_black_alpha(170));
    painter.galley(at, text, ROUTE_COLOR);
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

/// How deep the group is and how it listens. Returns what was changed.
fn under_water(ui: &mut Ui, group: &Group, ships: &[Ship]) -> Option<Order> {
    let members = || group.members.iter().map(|&ship| &ships[ship]);
    let mut order = None;
    if members().any(|ship| ship.hull.dive.is_some()) {
        ui.horizontal(|ui| {
            ui.strong("Depth");
            for (depth, name, hint) in [
                (
                    Depth::Surface,
                    "Surface",
                    "In full view of radar and lookouts",
                ),
                (
                    Depth::Periscope,
                    "Periscope",
                    "Only the masts show, but radar can find them from up to 9 km. Missiles can \
                     be launched, and enemy radars are heard",
                ),
                (
                    Depth::Deep,
                    "Deep",
                    "Only sonar can find it, and ships on the surface hear half as far. Only \
                     torpedoes can be launched",
                ),
            ] {
                let chosen = ui.selectable_label(group.depth == depth, name);
                if chosen.on_hover_text(hint).clicked() {
                    order = Some(Order::Dive { depth });
                }
            }
        });
    }
    let mut sonars = members().filter_map(|ship| ship.equipment.sonar.as_ref());
    if sonars.any(|sonar| sonar.active_range > 0.0) {
        ui.horizontal(|ui| {
            ui.strong("Sonar");
            for (mode, name, hint) in [
                (
                    SonarMode::Active,
                    "Active",
                    "Finds submarines close by, however quiet they are, and tells exactly where \
                     they are. Everybody hears it from far away",
                ),
                (
                    SonarMode::Passive,
                    "Passive",
                    "Only listens. The slower the group is, the more it hears, and the longer it \
                     follows a contact, the better it knows where that is",
                ),
            ] {
                let chosen = ui.selectable_label(group.sonar == mode, name);
                if chosen.on_hover_text(hint).clicked() {
                    order = Some(Order::Sonar { mode });
                }
            }
        });
    }
    let towed = |ship: &&Ship| ship.equipment.towed_sonar.is_some();
    let limit = members()
        .filter_map(|ship| ship.equipment.towed_sonar.as_ref())
        .map(|sonar| sonar.max_speed)
        .reduce(f32::min);
    if let Some(limit) = limit {
        let count = members().filter(towed).count() as f32;
        let out = members().filter(towed).map(|ship| ship.tow).sum::<f32>() / count;
        let state = match out {
            0.0 => String::new(),
            1.0 => ", in use".into(),
            _ => format!(", {:.0}% out", out * 100.0),
        };
        let mut wanted = group.towing;
        let hint = format!(
            "A long cable full of microphones behind the ship. It hears submarines from much \
             further away, but the ship can't go faster than {limit:.0} knots while it is out. It \
             takes a few minutes to let it out or take it in."
        );
        let text = format!("Towed sonar{state}");
        let check = ui.checkbox(&mut wanted, text).on_hover_text(hint);
        if check.changed() {
            order = Some(Order::TowedSonar { out: wanted });
        }
    }
    order
}

/// Its damage, in a colour that says how bad it is.
fn ship_state(ui: &mut Ui, ship: &Ship) {
    let damage = &ship.damage;
    let color = if damage.is_out_of_action() {
        ENEMY_COLOR
    } else if damage.hull < 0.98 {
        WARNING
    } else {
        Color32::LIGHT_GREEN
    };
    ui.colored_label(color, damage.describe());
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

fn wide_button(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    let width = ui.available_width();
    ui.add(egui::Button::new(text).min_size([width, 24.0].into()))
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
