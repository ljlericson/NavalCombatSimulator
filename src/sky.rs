//! The background behind everything else: a gradient and the sun.

use crate::shader::{self, Layouts, shader_source};
use crate::texture::Texture;

pub struct Sky {
    pipeline: wgpu::RenderPipeline,
}

impl Sky {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        layouts: &Layouts,
    ) -> Self {
        let pipeline = shader::screen_pipeline(
            device,
            "sky",
            shader_source!("sky.wgsl"),
            &[Some(&layouts.frame)],
            target_format.into(),
            Some(wgpu::DepthStencilState {
                format: Texture::DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                // The sky sits exactly at infinity, which is what the depth was cleared to.
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
        );
        Self { pipeline }
    }

    /// Draw after the models, so covered pixels are skipped. Expects the frame
    /// bind group (group 0) to be set already.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.draw(0..3, 0..1);
    }
}
