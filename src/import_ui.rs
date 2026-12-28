//! The window in the level editor that turns a picture into terrain.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Color32, DragValue, Grid, Ui};

use crate::data::{limits, slug};
use crate::dev_menu::WARNING;
use crate::import::ImageImport;

pub struct ImportUi {
    pub open: bool,
    form: ImageImport,
    /// Pixels along both sides of the chosen picture, or why it can't be used.
    picture: Option<Result<[u32; 2], String>>,
    /// The person is picking a file in a window of the desktop.
    choosing: Option<Receiver<Option<PathBuf>>>,
    working: Option<Receiver<anyhow::Result<String>>>,
    problem: Option<String>,
}

impl ImportUi {
    pub fn new() -> Self {
        Self {
            open: false,
            form: ImageImport {
                name: String::new(),
                file: PathBuf::new(),
                size: 20_000.0,
                lowest: 0.0,
                highest: 500.0,
                shape_sea: true,
                attribution: String::new(),
            },
            picture: None,
            choosing: None,
            working: None,
            problem: None,
        }
    }

    /// Returns the id of terrain that is ready to be used.
    pub fn show(&mut self, context: &egui::Context) -> Option<String> {
        self.receive_file();
        let finished = self.receive_terrain();
        let mut open = self.open;
        egui::Window::new("Import a height map")
            .open(&mut open)
            .default_pos([380.0, 60.0])
            .resizable(false)
            .collapsible(false)
            .show(context, |ui| {
                ui.set_width(380.0);
                self.contents(ui);
            });
        self.open = open && finished.is_none();
        finished
    }

    fn receive_file(&mut self) {
        let Some(answer) = &self.choosing else {
            return;
        };
        match answer.try_recv() {
            Ok(Some(file)) => {
                self.form.file = file;
                self.choosing = None;
                self.look_at_file();
            }
            Ok(None) | Err(TryRecvError::Disconnected) => self.choosing = None,
            Err(TryRecvError::Empty) => {}
        }
    }

    fn receive_terrain(&mut self) -> Option<String> {
        let result = match self.working.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("the import broke off")),
        };
        self.working = None;
        match result {
            Ok(id) => {
                *self = Self::new();
                Some(id)
            }
            Err(e) => {
                self.problem = Some(format!("{e:#}"));
                None
            }
        }
    }

    fn look_at_file(&mut self) {
        self.problem = None;
        let file = &self.form.file;
        self.picture = Some(match image::image_dimensions(file) {
            Ok((width, height)) => Ok([width, height]),
            Err(e) => Err(format!("This isn't a picture that can be read: {e}")),
        });
        let has_name = !self.form.name.trim().is_empty();
        if let (false, Some(name)) = (has_name, file.file_stem()) {
            self.form.name = name.to_string_lossy().replace(['_', '-'], " ");
        }
    }

    fn contents(&mut self, ui: &mut Ui) {
        ui.label(
            "A greyscale picture, north up: the brighter, the higher. PNG with 16 bits is best.",
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let idle = self.choosing.is_none();
            if ui
                .add_enabled(idle, egui::Button::new("Choose a file..."))
                .clicked()
            {
                self.choose_file();
            }
            let mut path = self.form.file.to_string_lossy().into_owned();
            let field = egui::TextEdit::singleline(&mut path)
                .hint_text("or type where it is")
                .desired_width(f32::INFINITY);
            if ui.add(field).changed() {
                self.form.file = path.trim().into();
                self.look_at_file();
            }
        });
        match &self.picture {
            Some(Ok([width, height])) if width == height => {
                ui.weak(format!("{width} × {height} pixels"));
            }
            Some(Ok([width, height])) => {
                ui.weak(format!(
                    "{width} × {height} pixels. Terrain is square, so only the middle is used."
                ));
            }
            Some(Err(problem)) => {
                ui.colored_label(WARNING, problem);
            }
            None => {}
        }
        let form = &mut self.form;
        Grid::new("height map").num_columns(2).show(ui, |ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut form.name);
            ui.end_row();
            ui.label("Width");
            let mut kilometres = form.size / 1000.0;
            let field = DragValue::new(&mut kilometres)
                .range(1.0..=limits::TERRAIN_SIZE / 1000.0)
                .speed(0.1)
                .suffix(" km");
            if ui.add(field).changed() {
                form.size = kilometres * 1000.0;
            }
            ui.end_row();
            for (label, height) in [
                ("Black is at", &mut form.lowest),
                ("White is at", &mut form.highest),
            ] {
                ui.label(label);
                let limit = limits::TERRAIN_HEIGHT;
                ui.add(DragValue::new(height).range(-limit..=limit).suffix(" m"))
                    .on_hover_text("The sea is at 0");
                ui.end_row();
            }
            ui.label("Source");
            let source = egui::TextEdit::singleline(&mut form.attribution);
            ui.add(source.hint_text("who made it, optional"));
            ui.end_row();
        });
        ui.checkbox(&mut form.shape_sea, "Make a sea floor")
            .on_hover_text(
                "Deepens everything up to 1 m high and lets the edges sink into the sea. Turn \
                 this off if the picture has depths of its own.",
            );
        if let Some(problem) = &self.problem {
            ui.colored_label(WARNING, problem);
        }
        ui.horizontal(|ui| {
            if self.working.is_some() {
                ui.spinner();
                ui.label("Working on it...");
                return;
            }
            let ready = matches!(self.picture, Some(Ok(_))) && !self.form.name.trim().is_empty();
            let button = egui::Button::new("Import").fill(Color32::from_rgb(30, 90, 50));
            if ui.add_enabled(ready, button).clicked() {
                self.import();
            }
            if ready {
                ui.weak(format!("Goes to assets/terrain/{}", slug(&self.form.name)));
            }
        });
    }

    /// The desktop's own window. It has to be made here, but waiting for the
    /// answer would stop the game.
    fn choose_file(&mut self) {
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Choose a height map")
            .add_filter("Pictures", &["png", "jpg", "jpeg"])
            .pick_file();
        let (sender, answer) = channel();
        std::thread::spawn(move || {
            let file = pollster::block_on(dialog);
            let _ = sender.send(file.map(|file| file.path().to_path_buf()));
        });
        self.choosing = Some(answer);
    }

    fn import(&mut self) {
        self.problem = None;
        let form = self.form.clone();
        let (sender, answer) = channel();
        std::thread::spawn(move || {
            let _ = sender.send(form.run());
        });
        self.working = Some(answer);
    }
}
