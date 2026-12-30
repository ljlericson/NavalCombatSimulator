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
mod effects_renderer;
mod environment;
mod events;
mod finish;
mod fleet;
mod fleet_ui;
mod gpu;
mod gui;
mod home_ui;
mod import;
mod import_ui;
mod intro;
mod lamps;
mod land;
mod loaders;
mod model;
mod montage;
mod music;
mod navigation;
mod noises;
mod orders;
mod outline;
mod planning_ui;
mod radar_ui;
mod rain;
mod renderer;
mod scene;
mod sea_lines;
mod sea_map;
mod settings;
mod shader;
mod shadows;
mod ship;
mod sky;
mod sound;
mod taskforce;
mod terrain;
mod texture;
mod theme;
mod wake;
mod water;
mod waves;
mod wind;
mod world_ui;

use std::path::PathBuf;

use winit::event_loop::EventLoop;

/// Shows the home screen, or plays the level that was asked for. Can also import
/// terrain and quit.
fn main() -> anyhow::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some((command, rest)) = arguments.split_first()
        && command == "import-terrain"
    {
        return import::run(rest);
    }
    let level = arguments.first().map(PathBuf::from);

    let event_loop = EventLoop::new()?;
    let mut app = app::App::new(level);
    event_loop.run_app(&mut app)?;
    app.result()
}
