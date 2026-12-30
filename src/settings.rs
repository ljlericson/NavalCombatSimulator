//! Settings for graphics and sound. These belong to the computer rather than to a level, so
//! they have their own file, which is not part of the repository.

use std::{fs, path::Path};

use serde::{Deserialize, Serialize};

use egui::{Slider, Ui};

use crate::data::read_json;
use crate::theme;

const FILE: &str = "settings.json";

/// How good everything looks, against how fast it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// For graphics without memory of their own.
    Low,
    Medium,
    High,
    /// For the largest graphics cards.
    Ultra,
}

impl Preset {
    pub const ALL: [Self; 4] = [Self::Low, Self::Medium, Self::High, Self::Ultra];

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Ultra => "Ultra",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Low => "For laptops without a graphics card of their own",
            Self::Medium => "For older graphics cards",
            Self::High => "For most graphics cards",
            Self::Ultra => "For fast graphics cards with a lot of memory",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Graphics {
    /// Pixels that are drawn for each pixel of the window, along each side.
    pub resolution: f32,
    /// Metres. Doubling this means four times as many trees.
    pub tree_distance: f32,
    /// How far away fine terrain is used, relative to the least that works.
    pub terrain_detail: f32,
    /// Steps along each ray through the clouds.
    pub cloud_steps: u32,
    /// The most steps along each ray through a puff of smoke.
    pub smoke_steps: u32,
    /// Draw clouds and smoke with half of the pixels instead of a quarter of them.
    pub sharp_smoke: bool,
    /// Pixels along each side of the map with the shadow of a ship, or 0.
    pub shadows: u32,
    /// How many kinds of ripples there are between the waves.
    pub ripples: u32,
    /// Share of the drops of rain and of the spray that are drawn.
    pub particles: f32,
    /// Light that the air scatters between the shadows of clouds.
    pub sun_rays: bool,
    /// The glare around bright lights.
    pub glare: bool,
    /// Darker corners and creases.
    pub corners: bool,
    pub smooth_edges: bool,
    /// Wait for the screen. Turning it off shows how fast the game could run.
    pub vsync: bool,
    /// Of the alarms, 0 to 1.
    pub volume: f32,
    /// Of everything that can be heard in the world, 0 to 1.
    pub effects: f32,
    /// Of the music, 0 to 1.
    pub music: f32,
}

impl Default for Graphics {
    fn default() -> Self {
        Self {
            resolution: 1.0,
            tree_distance: 1200.0,
            terrain_detail: 1.5,
            cloud_steps: 64,
            smoke_steps: 12,
            sharp_smoke: false,
            shadows: 2048,
            ripples: 8,
            particles: 1.0,
            sun_rays: true,
            glare: true,
            corners: true,
            smooth_edges: true,
            vsync: true,
            volume: 0.5,
            effects: 0.7,
            music: 0.4,
        }
    }
}

impl Graphics {
    pub const RESOLUTION: std::ops::RangeInclusive<f32> = 0.5..=1.5;
    pub const TREE_DISTANCE: std::ops::RangeInclusive<f32> = 0.0..=2500.0;
    pub const TERRAIN_DETAIL: std::ops::RangeInclusive<f32> = 1.0..=3.0;
    pub const CLOUD_STEPS: std::ops::RangeInclusive<u32> = 16..=128;
    pub const SMOKE_STEPS: std::ops::RangeInclusive<u32> = 2..=28;
    pub const RIPPLES: std::ops::RangeInclusive<u32> = 0..=12;
    const SHADOWS: [(u32, &'static str); 4] =
        [(0, "Off"), (1024, "Low"), (2048, "High"), (3072, "Ultra")];

    /// The same volumes, with everything else as in the preset.
    pub fn with(&self, preset: Preset) -> Self {
        let same = Self {
            vsync: self.vsync,
            volume: self.volume,
            effects: self.effects,
            music: self.music,
            ..Self::default()
        };
        match preset {
            Preset::Low => Self {
                resolution: 0.75,
                tree_distance: 300.0,
                terrain_detail: 1.0,
                cloud_steps: 24,
                smoke_steps: 4,
                shadows: 0,
                ripples: 2,
                particles: 0.35,
                sun_rays: false,
                glare: false,
                corners: false,
                ..same
            },
            Preset::Medium => Self {
                tree_distance: 700.0,
                terrain_detail: 1.0,
                cloud_steps: 40,
                smoke_steps: 7,
                shadows: 1024,
                ripples: 5,
                particles: 0.7,
                corners: false,
                ..same
            },
            Preset::High => same,
            Preset::Ultra => Self {
                resolution: 1.25,
                tree_distance: 2200.0,
                terrain_detail: 2.5,
                cloud_steps: 100,
                smoke_steps: 16,
                sharp_smoke: true,
                shadows: 3072,
                ripples: 11,
                ..same
            },
        }
    }

    /// `None` if the player chose something else.
    pub fn preset(&self) -> Option<Preset> {
        let mut presets = Preset::ALL.into_iter();
        presets.find(|preset| self.with(*preset) == *self)
    }

    /// What to start with on a computer that never ran the game.
    pub fn for_hardware(is_integrated: bool) -> Self {
        let preset = if is_integrated {
            Preset::Low
        } else {
            Preset::High
        };
        Self::default().with(preset)
    }

    pub fn is_saved() -> bool {
        Path::new(FILE).exists()
    }

    pub fn show(&mut self, ui: &mut Ui) {
        for (volume, name) in [
            (&mut self.music, "Music volume"),
            (&mut self.effects, "Sound effects volume"),
            (&mut self.volume, "Alarm volume"),
        ] {
            ui.add(percent(volume, 0.0..=1.0).text(name));
        }
        ui.add_space(6.0);
        let chosen = self.preset();
        let presets = Preset::ALL.map(|preset| (preset, preset.name(), preset.hint()));
        if let Some(preset) = theme::choice(ui, "Graphics", chosen, &presets) {
            *self = self.with(preset);
        }
        egui::CollapsingHeader::new("Graphics details").show(ui, |ui| self.details(ui));
    }

    fn details(&mut self, ui: &mut Ui) {
        ui.add(percent(&mut self.resolution, Self::RESOLUTION).text("Resolution"));
        ui.add(
            Slider::new(&mut self.tree_distance, Self::TREE_DISTANCE)
                .suffix(" m")
                .fixed_decimals(0)
                .text("Tree distance"),
        );
        ui.add(
            Slider::new(&mut self.terrain_detail, Self::TERRAIN_DETAIL)
                .fixed_decimals(1)
                .text("Terrain detail"),
        );
        ui.add(Slider::new(&mut self.cloud_steps, Self::CLOUD_STEPS).text("Cloud quality"));
        ui.add(Slider::new(&mut self.smoke_steps, Self::SMOKE_STEPS).text("Smoke quality"));
        ui.add(Slider::new(&mut self.ripples, Self::RIPPLES).text("Water detail"));
        ui.add(percent(&mut self.particles, 0.0..=1.0).text("Rain and spray"));
        ui.horizontal_wrapped(|ui| {
            ui.label("Shadows");
            for (size, name) in Self::SHADOWS {
                ui.selectable_value(&mut self.shadows, size, name);
            }
        });
        ui.checkbox(&mut self.sharp_smoke, "Sharp clouds and smoke");
        ui.checkbox(&mut self.sun_rays, "Sun rays");
        ui.checkbox(&mut self.glare, "Glare");
        ui.checkbox(&mut self.corners, "Soft shadows in corners");
        ui.checkbox(&mut self.smooth_edges, "Smooth edges");
        ui.checkbox(&mut self.vsync, "V-Sync");
    }

    /// Falls back to the defaults if there is no usable file.
    pub fn load() -> Self {
        if !Path::new(FILE).exists() {
            return Self::default();
        }
        read_json::<Self>(Path::new(FILE))
            .inspect_err(|e| eprintln!("warning: using default graphics settings: {e:#}"))
            .unwrap_or_default()
            .limited()
    }

    pub fn save(&self) -> anyhow::Result<()> {
        fs::write(FILE, serde_json::to_string_pretty(self)? + "\n")?;
        Ok(())
    }

    /// The file can be edited by hand, so don't trust it.
    fn limited(mut self) -> Self {
        let limit = |value: f32, range: std::ops::RangeInclusive<f32>| {
            value.clamp(*range.start(), *range.end())
        };
        self.resolution = limit(self.resolution, Self::RESOLUTION);
        self.particles = limit(self.particles, 0.0..=1.0);
        self.tree_distance = limit(self.tree_distance, Self::TREE_DISTANCE);
        self.terrain_detail = limit(self.terrain_detail, Self::TERRAIN_DETAIL);
        self.volume = limit(self.volume, 0.0..=1.0);
        self.effects = limit(self.effects, 0.0..=1.0);
        self.music = limit(self.music, 0.0..=1.0);
        self.cloud_steps = self
            .cloud_steps
            .clamp(*Self::CLOUD_STEPS.start(), *Self::CLOUD_STEPS.end());
        self.smoke_steps = self
            .smoke_steps
            .clamp(*Self::SMOKE_STEPS.start(), *Self::SMOKE_STEPS.end());
        self.ripples = self.ripples.min(*Self::RIPPLES.end());
        let sizes = Self::SHADOWS.map(|(size, _)| size);
        if !sizes.contains(&self.shadows) {
            self.shadows = Self::default().shadows;
        }
        self
    }
}

fn percent(value: &mut f32, range: std::ops::RangeInclusive<f32>) -> Slider<'_> {
    let write = |value: f64, _| format!("{:.0}%", value * 100.0);
    let read = |text: &str| Some(text.trim_end_matches('%').parse::<f64>().ok()? / 100.0);
    Slider::new(value, range)
        .custom_formatter(write)
        .custom_parser(read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_limited_and_may_be_incomplete() {
        let settings: Graphics = serde_json::from_str(r#"{ "tree_distance": 1e9 }"#).unwrap();
        let settings = settings.limited();
        assert_eq!(settings.tree_distance, *Graphics::TREE_DISTANCE.end());
        assert!(settings.vsync);
    }

    #[test]
    fn presets_are_recognised_and_leave_the_sound_alone() {
        let mut settings = Graphics {
            music: 0.1,
            ..Graphics::default()
        };
        for preset in Preset::ALL {
            settings = settings.with(preset);
            assert_eq!(settings.preset(), Some(preset));
            assert_eq!(settings.clone().limited(), settings);
            assert_eq!(settings.music, 0.1);
        }
        settings.cloud_steps += 1;
        assert_eq!(settings.preset(), None);
    }
}
