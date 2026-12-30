//! The background behind everything else, and the light that comes from it. The
//! colours of the whole sky are worked out on the graphics card for each frame,
//! into a small map that all other shaders read.

use crate::shader::{self, Layouts, shader_source};
use crate::texture::Texture;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const SKY_SIZE: [u32; 2] = [256, 128];
const LIGHT_SIZE: [u32; 2] = [32, 16];

pub struct Sky {
    pipeline: wgpu::RenderPipeline,
    colors: wgpu::RenderPipeline,
    light: wgpu::RenderPipeline,
    /// By direction: what the sky looks like there, and how much light falls on
    /// a surface that faces it.
    color_map: wgpu::TextureView,
    light_map: wgpu::TextureView,
    /// Stands in for a map while it is drawn.
    nothing: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

/// The bind groups with everything that is the same for a whole frame.
pub struct FrameGroups {
    pub all: wgpu::BindGroup,
    /// Without any of the maps, and without the light.
    first: wgpu::BindGroup,
    second: wgpu::BindGroup,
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
        let map = |label, source| {
            let layouts = [Some(&layouts.frame)];
            shader::screen_pipeline(device, label, source, &layouts, FORMAT.into(), None)
        };
        let edge = [wgpu::AddressMode::Repeat, wgpu::AddressMode::ClampToEdge];
        Self {
            pipeline,
            colors: map("sky colours", shader_source!("sky_map.wgsl")),
            light: map("sky light", shader_source!("sky_light.wgsl")),
            color_map: shader::picture(device, "sky colours", SKY_SIZE, FORMAT),
            light_map: shader::picture(device, "sky light", LIGHT_SIZE, FORMAT),
            nothing: shader::picture(device, "no sky", [1, 1], FORMAT),
            sampler: shader::smooth_sampler(device, edge),
        }
    }

    /// Group 0 for all shaders.
    pub fn frame_groups(
        &self,
        device: &wgpu::Device,
        layouts: &Layouts,
        frame: &wgpu::Buffer,
        nearby: &wgpu::Buffer,
    ) -> FrameGroups {
        let group = |colors, light| {
            shader::bind_group(
                device,
                "frame",
                &layouts.frame,
                &[
                    frame.as_entire_binding(),
                    nearby.as_entire_binding(),
                    wgpu::BindingResource::TextureView(colors),
                    wgpu::BindingResource::TextureView(light),
                    wgpu::BindingResource::Sampler(&self.sampler),
                ],
            )
        };
        FrameGroups {
            all: group(&self.color_map, &self.light_map),
            first: group(&self.nothing, &self.nothing),
            second: group(&self.color_map, &self.nothing),
        }
    }

    /// Must come before everything else, as all light depends on it.
    pub fn update(&self, encoder: &mut wgpu::CommandEncoder, frame: &FrameGroups) {
        for (label, map, pipeline, group) in [
            ("sky colours", &self.color_map, &self.colors, &frame.first),
            ("sky light", &self.light_map, &self.light, &frame.second),
        ] {
            let mut pass = shader::begin_pass(encoder, label, map, Some(wgpu::Color::BLACK));
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Draw after the models, so covered pixels are skipped. Expects the frame
    /// bind group (group 0) to be set already.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.draw(0..3, 0..1);
    }
}
