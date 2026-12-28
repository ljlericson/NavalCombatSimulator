//! Colour textures loaded from disk, plus the depth buffer.

use std::{borrow::Cow, path::Path};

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
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        Self::with_format(device, queue, pixels, width, height, wrap, format)
    }

    fn with_format(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pixels: &[u8],
        width: u32,
        height: u32,
        wrap: [wgpu::AddressMode; 2],
        format: wgpu::TextureFormat,
    ) -> Self {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let levels = width.max(height).ilog2() + 1;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("colour texture"),
            size,
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        // Smaller versions for when it is far away, or it would flicker.
        let (mut size, mut pixels) = (size, Cow::Borrowed(pixels));
        for level in 0..levels {
            if level > 0 {
                pixels = Cow::Owned(halved(&pixels, size.width, size.height));
                size.width = (size.width / 2).max(1);
                size.height = (size.height / 2).max(1);
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    mip_level: level,
                    ..texture.as_image_copy()
                },
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * size.width),
                    rows_per_image: Some(size.height),
                },
                size,
            );
        }

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wrap[0],
            address_mode_v: wrap[1],
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // Decks and hulls are mostly seen at an angle.
            anisotropy_clamp: 8,
            ..Default::default()
        });

        let view = texture.create_view(&Default::default());
        Self { view, sampler }
    }

    /// A square texture that holds numbers from 0 to 1 instead of colours.
    pub fn numbers(device: &wgpu::Device, queue: &wgpu::Queue, pixels: &[u8], side: u32) -> Self {
        let wrap = [wgpu::AddressMode::ClampToEdge; 2];
        let format = wgpu::TextureFormat::Rgba8Unorm;
        Self::with_format(device, queue, pixels, side, side, wrap, format)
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

/// The same picture with half as many pixels each way.
fn halved(pixels: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let (new_width, new_height) = ((width / 2).max(1), (height / 2).max(1));
    let mut smaller = Vec::with_capacity(new_width * new_height * 4);
    for y in 0..new_height {
        let rows = [y * 2, (y * 2 + 1).min(height - 1)].map(|y| y * width * 4);
        for x in 0..new_width {
            let columns = [x * 2, (x * 2 + 1).min(width - 1)].map(|x| x * 4);
            for channel in 0..4 {
                let at = |row: usize, column: usize| u32::from(pixels[row + column + channel]);
                let sum = at(rows[0], columns[0])
                    + at(rows[0], columns[1])
                    + at(rows[1], columns[0])
                    + at(rows[1], columns[1]);
                smaller.push(((sum + 2) / 4) as u8);
            }
        }
    }
    smaller
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smaller_pictures_are_averages() {
        let white = [255; 4];
        let black = [0, 0, 0, 255];
        let picture = [white, black, black, white, white, white].concat();
        assert_eq!(halved(&picture, 2, 3), [128, 128, 128, 255]);
        assert_eq!(halved(&white, 1, 1), white);
    }
}
