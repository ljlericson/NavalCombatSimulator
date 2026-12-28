//! The sea. The waves are in waves.wgsl, and what ships and explosions do to
//! them comes from `sea_map.rs`.

use crate::shader::{self, Layouts, shader_source};

pub struct Water {
    pipeline: wgpu::RenderPipeline,
}

impl Water {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        layouts: &Layouts,
    ) -> Self {
        let pipeline = shader::screen_pipeline(
            device,
            "water",
            shader_source!(
                "lighting.wgsl",
                "scene_depth.wgsl",
                "waves.wgsl",
                "sea_map.wgsl",
                "water.wgsl"
            ),
            &[
                Some(&layouts.frame),
                Some(&layouts.lighting),
                Some(&layouts.scene_depth),
                Some(&layouts.sea_map),
            ],
            shader::blended(target_format),
            None, // the depth buffer is read in the shader instead
        );
        Self { pipeline }
    }

    /// Needs a pass without a depth attachment. Expects the frame (group 0),
    /// lighting (group 1), scene depth (group 2) and sea map (group 3) to be set
    /// already.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.draw(0..3, 0..1);
    }
}
