//! Settings for graphics and sound. These belong to the computer rather than to a level, so
//! they have their own file, which is not part of the repository.

use std::{fs, path::Path};

use serde::{Deserialize, Serialize};

use egui::{Slider, Ui};

use crate::data::read_json;

const FILE: &str = "settings.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Graphics {
    /// Metres. Doubling this means four times as many trees.
    pub tree_distance: f32,
    /// How far away fine terrain is used, relative to the least that works.
    pub terrain_detail: f32,
    /// Steps along each ray through the clouds.
    pub cloud_steps: u32,
    /// Wait for the screen. Turning it off shows how fast the game could run.
    pub vsync: bool,
    /// Of the alarms, 0 to 1.
    pub volume: f32,
    /// Of the music, 0 to 1.
    pub music: f32,
}

impl Default for Graphics {
    fn default() -> Self {
        Self {
            tree_distance: 900.0,
            terrain_detail: 1.0,
            cloud_steps: 64,
            vsync: true,
            volume: 0.5,
            music: 0.4,
        }
    }
}

impl Graphics {
    pub const TREE_DISTANCE: std::ops::RangeInclusive<f32> = 0.0..=2500.0;
    pub const TERRAIN_DETAIL: std::ops::RangeInclusive<f32> = 1.0..=3.0;
    pub const CLOUD_STEPS: std::ops::RangeInclusive<u32> = 16..=128;

    pub fn show(&mut self, ui: &mut Ui) {
        for (volume, name) in [
            (&mut self.music, "Music volume"),
            (&mut self.volume, "Alarm volume"),
        ] {
            let percent = |value: f64, _| format!("{:.0}%", value * 100.0);
            let read = |text: &str| Some(text.trim_end_matches('%').parse::<f64>().ok()? / 100.0);
            let slider = Slider::new(volume, 0.0..=1.0).text(name);
            ui.add(slider.custom_formatter(percent).custom_parser(read));
        }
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
        ui.checkbox(&mut self.vsync, "V-Sync");
        if ui.button("Reset these").clicked() {
            *self = Self::default();
        }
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
        self.tree_distance = limit(self.tree_distance, Self::TREE_DISTANCE);
        self.terrain_detail = limit(self.terrain_detail, Self::TERRAIN_DETAIL);
        self.volume = limit(self.volume, 0.0..=1.0);
        self.music = limit(self.music, 0.0..=1.0);
        self.cloud_steps = self
            .cloud_steps
            .clamp(*Self::CLOUD_STEPS.start(), *Self::CLOUD_STEPS.end());
        self
    }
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
}
