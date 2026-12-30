//! Rain around the camera, and lightning. The shader makes up where the drops
//! are, so there is nothing to keep track of.

use crate::environment::Environment;
use crate::settings::Graphics;
use crate::shader::{self, Layouts, Recipe, shader_source};

/// Drops in a downpour.
const DROPS: f32 = 26_000.0;
/// Pieces of a flash and its branches. Must match rain.wgsl.
const PIECES: u32 = 26 + 5 * 4;

pub struct Rain {
    drops: wgpu::RenderPipeline,
    bolt: wgpu::RenderPipeline,
}

impl Rain {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, layouts: &Layouts) -> Self {
        let layouts = [
            Some(&layouts.frame),
            Some(&layouts.lighting),
            Some(&layouts.scene_depth),
        ];
        let source = shader_source!("scene_depth.wgsl", "rain.wgsl");
        let pipeline = |vertex, fragment| {
            let recipe = Recipe {
                vertex,
                fragment,
                ..Recipe::new("rain", source, &layouts, &[], shader::blended(format))
            };
            shader::pipeline(device, &recipe)
        };
        Self {
            drops: pipeline("vs_rain", "fs_rain"),
            bolt: pipeline("vs_bolt", "fs_bolt"),
        }
    }

    /// Expects the frame (group 0) and scene depth (group 2) to be set.
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        environment: &Environment,
        graphics: &Graphics,
        is_under_water: bool,
    ) {
        if is_under_water {
            return;
        }
        if environment.bolt().is_some() {
            pass.set_pipeline(&self.bolt);
            pass.draw(0..6, 0..PIECES);
        }
        let drops = (DROPS * environment.rain * graphics.particles) as u32;
        if drops > 0 {
            pass.set_pipeline(&self.drops);
            pass.draw(0..6, 0..drops);
        }
    }
}
