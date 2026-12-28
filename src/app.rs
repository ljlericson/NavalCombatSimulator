//! The window: turns its events into calls on the scene, menu and renderer.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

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
use crate::data::{Catalog, Level, Side};
use crate::dev_menu::{Change, DevMenu, VISIT_DISTANCE};
use crate::environment::Environment;
use crate::events::GameEvent;
use crate::gui::Gui;
use crate::renderer::Renderer;
use crate::scene::Scene;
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
    /// True while the right mouse button is held.
    looking: bool,
    last_frame: Instant,
    /// Smoothed, for display.
    frame_seconds: f32,
}

impl State {
    fn new(window: Window, level_path: &Path) -> anyhow::Result<Self> {
        let window = Arc::new(window);
        let level = Level::load(level_path)?;
        let file = level_path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned());
        let (catalog, problems) = Catalog::load();
        for problem in &problems {
            eprintln!("warning: {problem}");
        }
        let mut state = Self {
            renderer: Renderer::new(window.clone())?,
            assets: Assets::new(catalog),
            scene: Scene::new(),
            gui: Gui::new(&window),
            menu: DevMenu::new(level, file, problems),
            command: Command::new(),
            battle: BattleUi::new(),
            sound: Sound::new(),
            looking: false,
            last_frame: Instant::now(),
            frame_seconds: 0.0,
            window,
        };
        state.rebuild_scene(Change::Opened);
        Ok(state)
    }

    fn rebuild_scene(&mut self, change: Change) {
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
            let first = (0..level.groups.len()).find(|&group| {
                level.groups[group].side == Side::Ally && self.scene.fleet.center(group).is_some()
            });
            let first = first.filter(|_| self.scene.fleet.has_enemies());
            if let Some(group) = first {
                self.command.select_group(group);
            }
            let center = first.and_then(|group| self.scene.fleet.center(group));
            if let Some(start) = &level.camera {
                self.scene.camera.place(start);
            } else if let Some(center) = center {
                self.scene.camera.visit(center, VISIT_DISTANCE * 4.0);
            } else if let Some(ship) = level.ships.first() {
                self.scene.camera.visit(ship.position.into(), 400.0);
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

        self.update(elapsed);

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
            _ if change != Change::None => self.rebuild_scene(change),
            _ => {}
        }

        self.renderer.set_graphics(&self.menu.graphics);

        // While hidden, wait for the Occluded(false) event instead.
        let selected = self.command.outlined(&self.scene);
        if self.renderer.render(&self.scene, &selected, gui) {
            self.window.request_redraw(); // keep animating
        }
    }

    fn update(&mut self, elapsed: Duration) {
        self.scene.update(elapsed);
        self.dispatch_events();
        let volume = self.menu.graphics.volume;
        self.sound
            .update(elapsed.as_secs_f32(), volume, &self.scene);
    }

    fn on_key(&mut self, code: KeyCode, pressed: bool, for_menu: bool) {
        // Releases always count, or a key could stay stuck.
        if for_menu && pressed {
            return;
        }
        if code == KeyCode::F1 && pressed {
            self.menu.visible = !self.menu.visible;
        }
        self.scene.camera.key(code, pressed);
    }
}

pub struct App {
    level_path: PathBuf,
    state: Option<State>,
    error: Option<anyhow::Error>,
}

impl App {
    pub fn new(level_path: PathBuf) -> Self {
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
            .and_then(|window| State::new(window, &self.level_path));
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
        let for_menu = state.gui.on_event(&state.window, &event);
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                if code == KeyCode::Escape
                    && event.state.is_pressed()
                    && !for_menu
                    && !event.repeat
                    && !state.command.cancel()
                {
                    event_loop.exit();
                }
                if !event.repeat {
                    state.on_key(code, event.state.is_pressed(), for_menu);
                }
            }
            WindowEvent::MouseInput {
                state: button_state,
                button: MouseButton::Right,
                ..
            } => state.set_looking(button_state == ElementState::Pressed && !for_menu),
            WindowEvent::Focused(false) => {
                state.scene.camera.release_keys();
                state.set_looking(false);
            }
            WindowEvent::Resized(size) => {
                state.renderer.resize(size.width, size.height);
                state.window.request_redraw();
            }
            WindowEvent::Occluded(false) => state.window.request_redraw(),
            WindowEvent::RedrawRequested => state.redraw(),
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(state) = &self.state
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
