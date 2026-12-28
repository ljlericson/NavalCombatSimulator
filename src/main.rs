mod app;
mod camera;
mod clouds;
mod environment;
mod events;
mod gpu;
mod loaders;
mod model;
mod renderer;
mod scene;
mod shader;
mod sky;
mod texture;
mod water;

use std::path::PathBuf;

use winit::event_loop::EventLoop;

fn main() -> anyhow::Result<()> {
    // Every argument is a model to show.
    let mut paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if paths.is_empty() {
        paths.push("assets/AB_D/scene.gltf".into());
    }

    let event_loop = EventLoop::new()?;
    let mut app = app::App::new(paths);
    event_loop.run_app(&mut app)?;
    app.result()
}
