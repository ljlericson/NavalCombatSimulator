//! Colour textures loaded from disk, plus the depth buffer.

use std::path::Path;

use anyhow::Context;
use image::RgbaImage;

pub struct Texture {
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
}

impl Texture {
    pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

    pub fn load(device: &wgpu::Device, queue: &wgpu::Queue, path: &Path) -> anyhow::Result<Self> {
        let image = image::open(path)
            .with_context(|| format!("failed to open texture {}", path.display()))?
            .to_rgba8();
        let wrap = [wgpu::AddressMode::Repeat; 2];
        Ok(Self::from_image(device, queue, &image, wrap))
    }

    /// Solid purple, used in place of a texture that failed to load.
    pub fn default(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self::solid(device, queue, [160, 32, 240, 255])
    }

    /// A single-pixel texture of one sRGB colour.
    pub fn solid(device: &wgpu::Device, queue: &wgpu::Queue, color: [u8; 4]) -> Self {
        let wrap = [wgpu::AddressMode::Repeat; 2];
        Self::from_rgba(device, queue, &color, 1, 1, wrap)
    }

    pub fn from_image(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &RgbaImage,
        wrap: [wgpu::AddressMode; 2],
    ) -> Self {
        let (width, height) = image.dimensions();
        Self::from_rgba(device, queue, image, width, height, wrap)
    }

    /// Upload tightly packed RGBA8 pixels (sRGB encoded).
    /// `wrap` holds the address modes for U and V.
    pub fn from_rgba(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pixels: &[u8],
        width: u32,
        height: u32,
        wrap: [wgpu::AddressMode; 2],
    ) -> Self {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("colour texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        queue.write_texture(
            texture.as_image_copy(),
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            size,
        );

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wrap[0],
            address_mode_v: wrap[1],
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let view = texture.create_view(&Default::default());
        Self { view, sampler }
    }

    pub fn depth(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("depth texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let sampler = device.create_sampler(&Default::default());
        Self { view, sampler }
    }
}
