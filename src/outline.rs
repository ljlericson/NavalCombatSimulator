//! Lines around selected objects. They are first drawn in white on an empty
//! picture; the edges of the white area are then laid over the screen.

use crate::model::Vertex;
use crate::shader::{self, Layouts, shader_source};

const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

pub struct Outline {
    mask_pipeline: wgpu::RenderPipeline,
    edge_pipeline: wgpu::RenderPipeline,
    mask: wgpu::TextureView,
    mask_binding: wgpu::BindGroup,
}

impl Outline {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        layouts: &Layouts,
        width: u32,
        height: u32,
    ) -> Self {
        let mask_pipeline = shader::overlay_pipeline(
            device,
            "outline mask",
            shader_source!("waves.wgsl", "outline_mask.wgsl"),
            &[Some(&layouts.frame), None, None, Some(&layouts.object)],
            &[Some(Vertex::layout())],
            MASK_FORMAT.into(),
        );
        let edge_pipeline = shader::overlay_pipeline(
            device,
            "outline",
            shader_source!("outline.wgsl"),
            &[Some(&layouts.frame), Some(&layouts.mask)],
            &[],
            shader::blended(target_format),
        );
        let (mask, mask_binding) = create_mask(device, layouts, width, height);
        Self {
            mask_pipeline,
            edge_pipeline,
            mask,
            mask_binding,
        }
    }

    pub fn resize(&mut self, device: &wgpu::Device, layouts: &Layouts, width: u32, height: u32) {
        (self.mask, self.mask_binding) = create_mask(device, layouts, width, height);
    }

    /// The pass in which to draw the selected models. Expects the frame (group
    /// 0) and, for each model, its transform (group 3) to be set.
    pub fn mask_pass(&self, encoder: &mut wgpu::CommandEncoder) -> wgpu::RenderPass<'static> {
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("outline mask"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.mask,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            })
            .forget_lifetime();
        pass.set_pipeline(&self.mask_pipeline);
        pass
    }

    /// Expects the frame (group 0) to be set.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.edge_pipeline);
        pass.set_bind_group(1, &self.mask_binding, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn create_mask(
    device: &wgpu::Device,
    layouts: &Layouts,
    width: u32,
    height: u32,
) -> (wgpu::TextureView, wgpu::BindGroup) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("outline mask"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: MASK_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let binding = shader::bind_group(
        device,
        "outline mask",
        &layouts.mask,
        &[wgpu::BindingResource::TextureView(&view)],
    );
    (view, binding)
}
