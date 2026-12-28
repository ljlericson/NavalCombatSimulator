mod app;
mod assets;
mod camera;
mod clouds;
mod combat;
mod combat_ui;
mod command;
mod data;
mod dev_menu;
mod effects;
mod environment;
mod events;
mod fleet;
mod gpu;
mod gui;
mod import;
mod land;
mod loaders;
mod model;
mod navigation;
mod orders;
mod outline;
mod planning_ui;
mod radar_ui;
mod renderer;
mod scene;
mod sea_map;
mod settings;
mod shader;
mod ship;
mod sky;
mod sound;
mod sprites;
mod taskforce;
mod terrain;
mod texture;
mod wake;
mod water;
mod waves;
mod world_ui;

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
