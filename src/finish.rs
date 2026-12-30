//! Everything between the light that shaders work out and the picture in the
//! window: darker corners, layers of clouds and smoke, sun rays, glare, and the
//! step from light without an upper limit to colours that a screen can show.

use crate::settings::Graphics;
use crate::shader::{self, Layouts, Recipe, shader_source};
use crate::texture::Texture;

/// Light, before it is turned into colours.
pub const LIGHT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const COLORS: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const OPENNESS: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
/// How often the picture is halved for the glare.
const GLARE_LEVELS: i32 = 6;

/// A picture that shaders can read, pixel by pixel or smoothly.
struct Picture {
    view: wgpu::TextureView,
    exact: wgpu::BindGroup,
    smooth: wgpu::BindGroup,
}

/// Pictures that depend on the size of the window.
struct Pictures {
    size: [u32; 2],
    light: Picture,
    depth: Texture,
    scene_depth: wgpu::BindGroup,
    /// Clouds and smoke, unless they are drawn at full size.
    volumes: Picture,
    openness: Picture,
    rays: Picture,
    glare: Vec<Picture>,
    colors: Picture,
}

pub struct Finish {
    pictures: Pictures,
    sampler: wgpu::Sampler,
    mix_in: wgpu::RenderPipeline,
    corners: wgpu::RenderPipeline,
    darken: wgpu::RenderPipeline,
    rays: wgpu::RenderPipeline,
    spread_rays: wgpu::RenderPipeline,
    shrink: wgpu::RenderPipeline,
    grow: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    smooth: wgpu::RenderPipeline,
    copy: wgpu::RenderPipeline,
}

impl Finish {
    /// `format` is that of the window, and `size` its size.
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        layouts: &Layouts,
        size: [u32; 2],
        graphics: &Graphics,
    ) -> Self {
        let edge = [wgpu::AddressMode::ClampToEdge; 2];
        let sampler = shader::smooth_sampler(device, edge);
        let (frame, depth) = (Some(&layouts.frame), Some(&layouts.scene_depth));
        let (exact, smooth) = (Some(&layouts.mask), Some(&layouts.material));
        let screen = |label, source, layouts: &[_], target| {
            shader::screen_pipeline(device, label, source, layouts, target, None)
        };
        let part = |fragment, source, target| {
            let layouts = [frame, smooth];
            let recipe = Recipe {
                fragment,
                ..Recipe::new(fragment, source, &layouts, &[], target)
            };
            shader::pipeline(device, &recipe)
        };
        let multiplied = wgpu::ColorTargetState {
            format: LIGHT,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Dst,
                    dst_factor: wgpu::BlendFactor::Zero,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::OVER,
            }),
            write_mask: wgpu::ColorWrites::ALL,
        };
        let bloom = shader_source!("bloom.wgsl");
        let edges = shader_source!("smooth_edges.wgsl");
        Self {
            mix_in: screen(
                "mix in",
                shader_source!("scene_depth.wgsl", "mix_in.wgsl"),
                &[frame, exact, depth],
                shader::blended(LIGHT),
            ),
            corners: screen(
                "corners",
                shader_source!("scene_depth.wgsl", "corners.wgsl"),
                &[frame, exact, depth],
                OPENNESS.into(),
            ),
            darken: screen(
                "darken corners",
                shader_source!("scene_depth.wgsl", "darken_corners.wgsl"),
                &[frame, exact, depth],
                multiplied,
            ),
            rays: screen(
                "sun rays",
                shader_source!("lighting.wgsl", "scene_depth.wgsl", "rays.wgsl"),
                &[frame, Some(&layouts.lighting), depth],
                LIGHT.into(),
            ),
            spread_rays: screen(
                "spread sun rays",
                shader_source!("spread_rays.wgsl"),
                &[frame, smooth],
                shader::added(LIGHT),
            ),
            shrink: part("fs_shrink", bloom, LIGHT.into()),
            grow: part("fs_grow", bloom, shader::added(LIGHT)),
            finish: screen(
                "finish",
                shader_source!("finish.wgsl"),
                &[frame, smooth, smooth],
                COLORS.into(),
            ),
            smooth: part("fs_main", edges, format.into()),
            copy: part("fs_copy", edges, format.into()),
            pictures: Pictures::new(device, layouts, &sampler, size, graphics),
            sampler,
        }
    }

    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        layouts: &Layouts,
        size: [u32; 2],
        graphics: &Graphics,
    ) {
        self.pictures = Pictures::new(device, layouts, &self.sampler, size, graphics);
    }

    /// In pixels.
    pub fn height(&self) -> f32 {
        self.pictures.size[1] as f32
    }

    /// Where the scene is drawn.
    pub fn light(&self) -> &wgpu::TextureView {
        &self.pictures.light.view
    }

    pub fn depth(&self) -> &wgpu::TextureView {
        &self.pictures.depth.view
    }

    /// The depth buffer for shaders that read it.
    pub fn scene_depth(&self) -> &wgpu::BindGroup {
        &self.pictures.scene_depth
    }

    /// The layer for clouds and smoke. Lay it over the rest with `mix_in`.
    pub fn volumes(&self) -> &wgpu::TextureView {
        &self.pictures.volumes.view
    }

    pub fn mix_in(&self, encoder: &mut wgpu::CommandEncoder, frame: &wgpu::BindGroup) {
        let mut pass = shader::begin_pass(encoder, "mix in", self.light(), None);
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(1, &self.pictures.volumes.exact, &[]);
        pass.set_bind_group(2, self.scene_depth(), &[]);
        pass.set_pipeline(&self.mix_in);
        pass.draw(0..3, 0..1);
    }

    /// For models and land, before the sea is drawn.
    pub fn darken_corners(&self, encoder: &mut wgpu::CommandEncoder, frame: &wgpu::BindGroup) {
        let openness = &self.pictures.openness;
        let clear = Some(wgpu::Color::WHITE);
        for (target, clear, pipeline, picture) in [
            (
                &openness.view,
                clear,
                &self.corners,
                &self.pictures.volumes.exact,
            ),
            (self.light(), None, &self.darken, &openness.exact),
        ] {
            let mut pass = shader::begin_pass(encoder, "corners", target, clear);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, frame, &[]);
            pass.set_bind_group(1, picture, &[]);
            pass.set_bind_group(2, self.scene_depth(), &[]);
            pass.draw(0..3, 0..1);
        }
    }

    pub fn sun_rays(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &wgpu::BindGroup,
        lighting: &wgpu::BindGroup,
    ) {
        let rays = &self.pictures.rays;
        let clear = Some(wgpu::Color::BLACK);
        let mut pass = shader::begin_pass(encoder, "sun rays", &rays.view, clear);
        pass.set_pipeline(&self.rays);
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(1, lighting, &[]);
        pass.set_bind_group(2, self.scene_depth(), &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        let mut pass = shader::begin_pass(encoder, "spread sun rays", self.light(), None);
        pass.set_pipeline(&self.spread_rays);
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(1, &rays.smooth, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Turn the light into the picture in the window.
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &wgpu::BindGroup,
        target: &wgpu::TextureView,
        graphics: &Graphics,
    ) {
        let pictures = &self.pictures;
        if !graphics.glare {
            let black = Some(wgpu::Color::BLACK);
            shader::begin_pass(encoder, "no glare", &pictures.glare[0].view, black);
        }
        let mut step = |target, clear: bool, pipeline, groups: &[&wgpu::BindGroup]| {
            let clear = clear.then_some(wgpu::Color::BLACK);
            let mut pass = shader::begin_pass(encoder, "finish", target, clear);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, frame, &[]);
            for (number, group) in (1..).zip(groups) {
                pass.set_bind_group(number, *group, &[]);
            }
            pass.draw(0..3, 0..1);
        };
        if graphics.glare {
            let mut from = &pictures.light;
            for to in &pictures.glare {
                step(&to.view, true, &self.shrink, &[&from.smooth]);
                from = to;
            }
            for pair in pictures.glare.windows(2).rev() {
                step(&pair[0].view, false, &self.grow, &[&pair[1].smooth]);
            }
        }
        let (light, glare) = (&pictures.light.smooth, &pictures.glare[0].smooth);
        step(&pictures.colors.view, true, &self.finish, &[light, glare]);
        let last = if graphics.smooth_edges {
            &self.smooth
        } else {
            &self.copy
        };
        step(target, true, last, &[&pictures.colors.smooth]);
    }
}

impl Pictures {
    fn new(
        device: &wgpu::Device,
        layouts: &Layouts,
        sampler: &wgpu::Sampler,
        window: [u32; 2],
        graphics: &Graphics,
    ) -> Self {
        let most = device.limits().max_texture_dimension_2d as f32;
        let size = window.map(|side| (side as f32 * graphics.resolution).clamp(1.0, most) as u32);
        let picture = |label, divisor: f32, format| {
            let size = size.map(|side| (side as f32 / divisor).ceil() as u32);
            let view = shader::picture(device, label, size, format);
            let image = wgpu::BindingResource::TextureView(&view);
            let smooth = [image.clone(), wgpu::BindingResource::Sampler(sampler)];
            Picture {
                exact: shader::bind_group(device, label, &layouts.mask, &[image]),
                smooth: shader::bind_group(device, label, &layouts.material, &smooth),
                view,
            }
        };
        let volumes = if graphics.sharp_smoke { 1.4 } else { 2.0 };
        let depth = Texture::depth(device, size[0], size[1]);
        Self {
            light: picture("light", 1.0, LIGHT),
            scene_depth: shader::bind_group(
                device,
                "scene depth",
                &layouts.scene_depth,
                &[wgpu::BindingResource::TextureView(&depth.view)],
            ),
            depth,
            volumes: picture("clouds and smoke", volumes, LIGHT),
            openness: picture("corners", 2.0, OPENNESS),
            rays: picture("sun rays", 4.0, LIGHT),
            glare: (1..=GLARE_LEVELS)
                .map(|level| picture("glare", 2f32.powi(level), LIGHT))
                .collect(),
            colors: picture("colours", 1.0, COLORS),
            size,
        }
    }
}
