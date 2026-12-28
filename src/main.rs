mod app;
mod assets;
mod camera;
mod clouds;
mod data;
mod dev_menu;
mod environment;
mod events;
mod gpu;
mod gui;
mod import;
mod land;
mod loaders;
mod model;
mod renderer;
mod scene;
mod settings;
mod shader;
mod sky;
mod terrain;
mod texture;
mod water;

use std::path::PathBuf;

use winit::event_loop::EventLoop;

const FIRST_LEVEL: &str = "levels/wellington.json";

/// Either play a level, or import terrain and quit.
fn main() -> anyhow::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some((command, rest)) = arguments.split_first()
        && command == "import-terrain"
    {
        return import::run(rest);
    }
    let level = arguments.first().map_or(FIRST_LEVEL, String::as_str);

    let event_loop = EventLoop::new()?;
    let mut app = app::App::new(PathBuf::from(level));
    event_loop.run_app(&mut app)?;
    app.result()
}
