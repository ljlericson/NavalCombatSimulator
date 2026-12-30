//! The window: turns its events into calls on the scene, menu and renderer.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use glam::Vec2;
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, Window, WindowId},
};

use crate::assets::Assets;
use crate::combat_ui::{BattleUi, Decision};
use crate::command::Command;
use crate::data::{Catalog, Level, Side, level_path};
use crate::dev_menu::{Change, DevMenu, VISIT_DISTANCE};
use crate::environment::Environment;
use crate::events::GameEvent;
use crate::gui::{Gui, GuiFrame};
use crate::home_ui::{Action, HomeUi, PauseMenu, backdrop};
use crate::intro::Intro;
use crate::music::MusicType;
use crate::renderer::Renderer;
use crate::scene::Scene;
use crate::settings::Graphics;
use crate::sound::Sound;

/// Everything that exists only once the window is open.
struct State {
    window: Arc<Window>,
    renderer: Renderer,
    assets: Assets,
    scene: Scene,
    gui: Gui,
    menu: DevMenu,
    command: Command,
    battle: BattleUi,
    sound: Sound,
    home: HomeUi,
    /// While the game opens.
    intro: Option<Intro>,
    pause: PauseMenu,
    /// The window should close.
    quit: bool,
    /// True while the right mouse button is held.
    looking: bool,
    last_frame: Instant,
    /// Smoothed, for display.
    frame_seconds: f32,
}

impl State {
    /// Without a level it starts with the home screen.
    fn new(window: Window, level_path: Option<&Path>) -> anyhow::Result<Self> {
        let window = Arc::new(window);
        let (catalog, problems) = Catalog::load();
        let level = level_path.map_or_else(|| Ok(backdrop(&catalog)), Level::load)?;
        let file = level_path
            .and_then(Path::file_stem)
            .map(|name| name.to_string_lossy().into_owned());
        for problem in &problems {
            eprintln!("warning: {problem}");
        }
        let home = HomeUi::new(level_path.is_none());
        let renderer = Renderer::new(window.clone())?;
        let mut state = Self {
            assets: Assets::new(catalog),
            scene: Scene::new(),
            gui: Gui::new(&window, renderer.largest_texture()),
            renderer,
            menu: DevMenu::new(level, file, problems),
            command: Command::new(),
            battle: BattleUi::new(),
            sound: Sound::new(music_for(home.open)),
            intro: home.open.then(Intro::new),
            home,
            pause: PauseMenu::default(),
            quit: false,
            looking: false,
            last_frame: Instant::now(),
            frame_seconds: 0.0,
            window,
        };
        if !Graphics::is_saved() {
            state.menu.graphics = Graphics::for_hardware(state.renderer.is_integrated());
        }
        // Otherwise the intro has to be on the screen first.
        if state.intro.is_none() {
            state.rebuild_scene(Change::Opened);
        }
        Ok(state)
    }

    /// Leave the home screen, or go back to it.
    fn act(&mut self, action: Action) {
        let (file, editing) = match action {
            Action::Play(file) => (Some(file), false),
            Action::Edit(file) => (file, true),
            Action::Home => {
                self.pause = PauseMenu::default();
                self.home.enter();
                let level = backdrop(&self.assets.catalog);
                self.menu.open_level(level, None, false);
                self.rebuild_scene(Change::Opened);
                return;
            }
            Action::Quit => {
                self.quit = true;
                return;
            }
        };
        let level = match &file {
            Some(name) => Level::load(&level_path(name)),
            None => Ok(Level::default()),
        };
        match level {
            Ok(level) => {
                self.home.open = false;
                self.scene.reveal = editing;
                self.menu.open_level(level, file, editing);
                self.rebuild_scene(Change::Opened);
                // The editor is there if it was asked for, and F1 brings it up.
                self.menu.visible = editing;
            }
            Err(e) => self.home.fail(format!("{e:#}")),
        }
    }

    fn rebuild_scene(&mut self, change: Change) {
        if self.menu.take_new_terrain() {
            for problem in self.assets.catalog.reload_terrains() {
                eprintln!("warning: {problem}");
            }
        }
        let level = &self.menu.level;
        if change == Change::Live {
            self.scene.environment = Environment::new(level, self.scene.environment.time);
            let problems = self.scene.apply_groups(level, &self.assets.catalog);
            self.menu.set_problems(problems);
            self.window.set_title(&self.menu.level.name);
            return;
        }
        let problems = self.assets.build(&self.renderer, level, &mut self.scene);
        for problem in &problems {
            eprintln!("warning: {problem}");
        }
        if change == Change::Opened {
            self.command.deselect();
            self.battle
                .open(level, &self.assets.catalog, &mut self.scene);
            // Start a battle with a clear view; F1 brings the editor back.
            self.menu.visible = !self.scene.fleet.has_enemies();
            let editing = self.menu.editing;
            if editing {
                self.battle.edit(&mut self.scene);
                self.menu.visible = true;
            }
            let first = (0..level.groups.len()).find(|&group| {
                level.groups[group].side == Side::Ally && self.scene.fleet.center(group).is_some()
            });
            let first = first.filter(|_| self.scene.fleet.has_enemies());
            if let Some(group) = first.filter(|_| !editing) {
                self.command.select_group(group);
            }
            let center = first.and_then(|group| self.scene.fleet.center(group));
            if let Some(start) = &level.camera {
                self.scene.camera.place(start);
            } else if let Some(center) = center {
                self.scene.camera.visit(center, VISIT_DISTANCE * 4.0);
            } else if let Some(ship) = level.ships.first() {
                self.scene.camera.visit(ship.position.into(), 400.0);
            } else {
                self.scene.camera.visit(Vec2::ZERO, VISIT_DISTANCE * 4.0);
            }
        }
        self.menu.set_problems(problems);
    }

    /// Hide and hold the cursor while looking, so it can't leave the window.
    fn set_looking(&mut self, looking: bool) {
        if self.looking == looking {
            return;
        }
        self.looking = looking;
        let window = &self.window;
        window.set_cursor_visible(!looking);
        let grabbed = if looking {
            // Not every platform supports locking.
            window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
        } else {
            window.set_cursor_grab(CursorGrabMode::None)
        };
        if let Err(error) = grabbed {
            eprintln!("warning: could not change cursor grab: {error}");
        }
    }

    /// Tell every listener what happened. New listeners go here.
    fn dispatch_events(&mut self) {
        for event in self.scene.take_events() {
            if event == GameEvent::SceneLoaded {
                self.window.set_title(&self.menu.level.name);
            }
            self.command.on_event(&event, &self.scene);
            self.battle.on_event(&event);
            self.sound.on_event(&event);
        }
    }

    fn redraw(&mut self) {
        let now = Instant::now();
        let elapsed = now - self.last_frame;
        self.last_frame = now;
        self.frame_seconds += (elapsed.as_secs_f32() - self.frame_seconds) * 0.05;

        if let Some(intro) = &mut self.intro {
            intro.update(elapsed);
            if intro.hides_everything() {
                self.show_intro(elapsed);
                return;
            }
            if intro.is_over() {
                self.intro = None;
            }
        }
        self.update(elapsed);
        let gui = if self.home.open {
            self.show_home()
        } else {
            self.show_game()
        };
        self.renderer.set_graphics(&self.menu.graphics);

        // While hidden, wait for the Occluded(false) event instead.
        let selected = self.command.outlined(&self.scene);
        let lines = if self.home.open {
            Vec::new()
        } else {
            self.command.sea_lines(&self.scene)
        };
        if self.renderer.render(&self.scene, &selected, &lines, gui) {
            self.window.request_redraw(); // keep animating
        }
    }

    /// The music starts with the first black picture. Only then the level behind
    /// the home screen is loaded, which takes a moment.
    fn show_intro(&mut self, elapsed: Duration) {
        let Some(intro) = &mut self.intro else {
            return;
        };
        let gui = self.gui.run(&self.window, |context| intro.show(context));
        let settings = &self.menu.graphics;
        self.sound
            .update(elapsed.as_secs_f32(), settings, &self.scene);
        self.renderer.set_graphics(settings);
        if self.renderer.render(&self.scene, &[], &[], gui) {
            self.window.request_redraw();
        }
        if !intro.has_begun() {
            let start = Instant::now();
            self.rebuild_scene(Change::Opened);
            if let Some(intro) = &mut self.intro {
                intro.begin(start.elapsed());
            }
            self.dispatch_events();
            self.last_frame = Instant::now();
        }
    }

    /// Returns true if the event only cut the intro short.
    fn skip_intro(&mut self, event: &WindowEvent) -> bool {
        let is_press = match event {
            WindowEvent::KeyboardInput { event, .. } => event.state.is_pressed() && !event.repeat,
            WindowEvent::MouseInput { state, .. } => state.is_pressed(),
            _ => false,
        };
        let intro = self.intro.as_mut().filter(|intro| intro.hides_everything());
        intro.filter(|_| is_press).map(Intro::skip).is_some()
    }

    fn show_home(&mut self) -> GuiFrame {
        let mut action = None;
        let gui = self.gui.run(&self.window, |context| {
            let chosen = self.home.show(context, &mut self.menu.graphics);
            action = chosen.or(action.take());
            if let Some(intro) = &mut self.intro {
                intro.show(context);
            }
        });
        if let Some(action) = action {
            self.act(action);
        }
        gui
    }

    fn show_game(&mut self) -> GuiFrame {
        let mut action = None;
        let mut change = Change::None;
        let mut decision = Decision::None;
        let gui = self.gui.run(&self.window, |context| {
            let result = self.menu.show(
                context,
                &self.assets.catalog,
                &mut self.scene,
                &mut self.command,
                self.frame_seconds,
            );
            // Ships that are about to be replaced can't be commanded.
            let commanded = if self.battle.is_picking() {
                Change::None
            } else {
                self.command.show(
                    context,
                    &mut self.menu.level,
                    &self.assets.catalog,
                    &mut self.scene,
                )
            };
            let decided = self.battle.show(
                context,
                &mut self.menu.level,
                &self.assets.catalog,
                &mut self.scene,
                &mut self.command,
            );
            let is_unsaved = self.menu.is_unsaved();
            let settings = &mut self.menu.graphics;
            let chosen = self
                .pause
                .show(context, settings, &mut self.scene, is_unsaved);
            action = chosen.or(action.take());
            // egui may run this twice; don't lose what happened the first time.
            change = change.max(result).max(commanded);
            match decided {
                Decision::None => {}
                Decision::Edited(decided) => change = change.max(decided),
                other => decision = other,
            }
        });
        match decision {
            Decision::Deploy(level) => {
                let planning = self.battle.take_planning();
                self.menu.deploy(*level);
                self.rebuild_scene(Change::Opened);
                self.battle.begin(planning, &mut self.scene);
            }
            Decision::Again => {
                self.menu.restore();
                self.rebuild_scene(Change::Opened);
            }
            Decision::Home => action = Some(Action::Home),
            _ if change != Change::None => self.rebuild_scene(change),
            _ => {}
        }
        match action {
            Some(Action::Home) => self.home.come_back(),
            Some(action) => self.act(action),
            None => {}
        }
        gui
    }

    /// Esc goes one step back. The last one is the pause menu.
    fn go_back(&mut self) {
        if self.home.open {
            self.home.back();
        } else if self.pause.open {
            self.pause.back(&mut self.scene);
        } else if !self.command.cancel(&mut self.scene) {
            self.pause.open(&mut self.scene);
            self.scene.camera.release_keys();
            self.set_looking(false);
        }
    }

    /// Is there a world to move around in, with nothing in front of it?
    fn is_playing(&self) -> bool {
        !self.home.open && !self.pause.open
    }

    fn update(&mut self, elapsed: Duration) {
        self.scene.battle.effects.spray = self.menu.graphics.particles;
        self.scene.update(elapsed);
        if self.home.open {
            self.home.play_montage(elapsed, &mut self.scene);
        }
        self.dispatch_events();
        // The level editor is a menu too.
        let is_menu = self.home.open || self.menu.editing;
        self.sound.play_music(music_for(is_menu));
        let settings = &self.menu.graphics;
        let elapsed = elapsed.as_secs_f32();
        self.sound.update(elapsed, settings, &self.scene);
        let noises = std::mem::take(&mut self.scene.battle.effects.noises);
        self.sound.listen(elapsed, noises, &self.scene);
    }

    fn on_key(&mut self, code: KeyCode, pressed: bool, for_menu: bool) {
        // Releases always count, or a key could stay stuck.
        if pressed && (for_menu || !self.is_playing()) {
            return;
        }
        match code {
            KeyCode::F1 if pressed => self.menu.visible = !self.menu.visible,
            KeyCode::KeyM if pressed && self.scene.fleet.has_enemies() => {
                self.command.map.toggle();
                self.scene.camera.release_keys();
            }
            // The clock doesn't run before the briefing has been read.
            KeyCode::Space if pressed && !self.battle.is_planning() => {
                self.scene.paused = !self.scene.paused;
            }
            _ if pressed && !self.battle.is_planning() => {
                if let Some(place) = NUMBERS.iter().position(|&key| key == code) {
                    self.command.pick(place, &mut self.scene);
                }
            }
            _ => {}
        }
        if pressed && self.command.map.is_open {
            return; // the camera is out of sight
        }
        self.scene.camera.key(code, pressed);
    }
}

fn music_for(is_menu: bool) -> MusicType {
    if is_menu {
        MusicType::Menu
    } else {
        MusicType::Battle
    }
}

/// They select groups, in the order of the list.
const NUMBERS: [KeyCode; 9] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
];

pub struct App {
    level_path: Option<PathBuf>,
    state: Option<State>,
    error: Option<anyhow::Error>,
}

impl App {
    pub fn new(level_path: Option<PathBuf>) -> Self {
        Self {
            level_path,
            state: None,
            error: None,
        }
    }

    /// Surfaces any start-up error once the event loop has exited.
    pub fn result(self) -> anyhow::Result<()> {
        self.error.map_or(Ok(()), Err)
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        event_loop.set_control_flow(ControlFlow::Wait);
        let state = event_loop
            .create_window(Window::default_attributes().with_title("Loading..."))
            .map_err(anyhow::Error::from)
            .and_then(|window| State::new(window, self.level_path.as_deref()));
        match state {
            Ok(state) => {
                state.window.request_redraw();
                self.state = Some(state);
            }
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        if state.skip_intro(&event) {
            return;
        }
        let for_menu = state.gui.on_event(&state.window, &event);
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                if code == KeyCode::Escape && event.state.is_pressed() && !for_menu && !event.repeat
                {
                    state.go_back();
                }
                if !event.repeat {
                    state.on_key(code, event.state.is_pressed(), for_menu);
                }
            }
            WindowEvent::MouseInput {
                state: button_state,
                button: MouseButton::Right,
                ..
            } => {
                let wanted = button_state == ElementState::Pressed && !for_menu;
                let has_view = state.is_playing() && !state.command.map.is_open;
                state.set_looking(wanted && has_view);
            }
            WindowEvent::Focused(false) => {
                state.scene.camera.release_keys();
                state.set_looking(false);
            }
            WindowEvent::Resized(size) => {
                state.renderer.resize(size.width, size.height);
                state.window.request_redraw();
            }
            WindowEvent::Occluded(false) => state.window.request_redraw(),
            WindowEvent::RedrawRequested => {
                state.redraw();
                if state.quit {
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // The clipboard and the window need the connection to the desktop to clean up.
        // It is gone once the event loop has ended, so they have to go now.
        if let Some(state) = self.state.take()
            && let Err(error) = state.menu.graphics.save()
        {
            eprintln!("warning: could not save graphics settings: {error:#}");
        }
    }

    /// Raw mouse movement, which keeps arriving while the cursor is locked in place.
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let (Some(state), DeviceEvent::MouseMotion { delta: (dx, dy) }) =
            (self.state.as_mut(), event)
            && state.looking
        {
            state.scene.camera.look(dx as f32, dy as f32);
        }
    }
}
