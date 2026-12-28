//! The window: turns its events into calls on the scene and renderer.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Instant,
};

use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, Window, WindowId},
};

use crate::model::Model;
use crate::renderer::Renderer;
use crate::scene::Scene;

/// Everything that exists only once the window is open.
struct State {
    window: Arc<Window>,
    renderer: Renderer,
    scene: Scene,
    /// True while the right mouse button is held.
    looking: bool,
    last_frame: Instant,
}

impl State {
    fn new(window: Window, model_paths: &[PathBuf]) -> anyhow::Result<Self> {
        let window = Arc::new(window);
        let renderer = Renderer::new(window.clone())?;
        let scene = Scene::from_models(load_models(&renderer, model_paths)?);
        Ok(Self {
            window,
            renderer,
            scene,
            looking: false,
            last_frame: Instant::now(),
        })
    }

    /// Hide and hold the cursor while looking, so it can't leave the window.
    fn set_looking(&mut self, looking: bool) {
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

    /// Tell every listener what happened. New listeners (sound, UI, ...) go here.
    fn dispatch_events(&mut self) {
        for event in self.scene.take_events() {
            self.scene.on_event(event);
        }
    }

    fn redraw(&mut self) {
        let now = Instant::now();
        self.scene.update(now - self.last_frame);
        self.last_frame = now;
        self.dispatch_events();

        // While hidden, wait for the Occluded(false) event instead.
        if self.renderer.render(&self.scene) {
            self.window.request_redraw(); // keep animating
        }
    }
}

/// A path that is listed more than once is only loaded once.
fn load_models(renderer: &Renderer, paths: &[PathBuf]) -> anyhow::Result<Vec<Rc<Model>>> {
    let mut loaded: HashMap<&Path, Rc<Model>> = HashMap::new();
    let mut models = Vec::new();
    for path in paths {
        let model = match loaded.get(path.as_path()) {
            Some(model) => model.clone(),
            None => Rc::new(renderer.load_model(path)?),
        };
        loaded.insert(path, model.clone());
        models.push(model);
    }
    Ok(models)
}

pub struct App {
    model_paths: Vec<PathBuf>,
    state: Option<State>,
    error: Option<anyhow::Error>,
}

impl App {
    pub fn new(model_paths: Vec<PathBuf>) -> Self {
        Self {
            model_paths,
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
            .create_window(Window::default_attributes().with_title("wgpu model viewer"))
            .map_err(anyhow::Error::from)
            .and_then(|window| State::new(window, &self.model_paths));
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
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. }
                if event.physical_key == PhysicalKey::Code(KeyCode::Escape) =>
            {
                event_loop.exit()
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    state.scene.camera.key(code, event.state.is_pressed());
                }
            }
            WindowEvent::MouseInput {
                state: button_state,
                button: MouseButton::Right,
                ..
            } => state.set_looking(button_state == ElementState::Pressed),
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
