//! Connects egui to the window. What the menus contain is in `dev_menu.rs`.

use winit::{event::WindowEvent, window::Window};

use crate::theme;

pub struct Gui {
    context: egui::Context,
    input: egui_winit::State,
}

/// A finished user interface, ready to be drawn.
pub struct GuiFrame {
    pub shapes: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub pixels_per_point: f32,
}

impl Gui {
    /// `largest_texture` is the most pixels along a side.
    pub fn new(window: &Window, largest_texture: usize) -> Self {
        let context = egui::Context::default();
        theme::apply(&context);
        let input = egui_winit::State::new(
            context.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            Some(largest_texture),
        );
        Self { context, input }
    }

    /// Returns true if the event was meant for the user interface, so the game
    /// should ignore it.
    pub fn on_event(&mut self, window: &Window, event: &WindowEvent) -> bool {
        self.input.on_window_event(window, event).consumed
    }

    /// `contents` may run more than once per frame.
    pub fn run(&mut self, window: &Window, contents: impl FnMut(&egui::Context)) -> GuiFrame {
        let input = self.input.take_egui_input(window);
        let output = self.context.run_pass(input, contents);
        self.input
            .handle_platform_output(window, output.platform_output);
        GuiFrame {
            shapes: self
                .context
                .tessellate(output.shapes, output.pixels_per_point),
            textures: output.textures_delta,
            pixels_per_point: output.pixels_per_point,
        }
    }
}
