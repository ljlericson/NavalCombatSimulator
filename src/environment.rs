//! The surroundings of the scene: sun, clouds, sea and the passing of time.

use std::time::Duration;

use glam::{Vec2, Vec3};

pub struct Environment {
    /// Points towards the sun, length 1.
    pub sun_direction: Vec3,
    pub clouds: CloudLayer,
    pub water: Water,
    /// Distance at which the sea has mostly faded into the horizon.
    pub haze_distance: f32,
    /// Seconds since the scene started. Moves the clouds and waves.
    pub time: f32,
}

pub struct CloudLayer {
    /// World heights between which clouds can form.
    pub bottom: f32,
    pub top: f32,
    /// 0 is a clear sky, 1 is overcast.
    pub coverage: f32,
}

pub struct Water {
    /// World height of the calm surface.
    pub level: f32,
    /// Size of the largest waves. Smaller ones are added on top.
    pub wave_length: f32,
    pub wave_height: f32,
}

impl Environment {
    /// Model files don't agree on a unit, so size everything to suit the scene:
    /// the sky to all of it, and the waves to its largest model.
    pub fn new(scene_radius: f32, model_radius: f32, water_level: f32) -> Self {
        Self {
            sun_direction: Vec3::new(0.4, 0.8, 0.6).normalize(),
            clouds: CloudLayer {
                bottom: scene_radius * 5.0,
                top: scene_radius * 8.0,
                coverage: 0.5,
            },
            water: Water {
                level: water_level,
                wave_length: model_radius * 0.3,
                wave_height: model_radius * 0.012,
            },
            haze_distance: scene_radius * 40.0,
            time: 0.0,
        }
    }

    pub fn update(&mut self, elapsed: Duration) {
        self.time += elapsed.as_secs_f32();
    }

    /// Centre (x and z) and side length of the area the cloud shadow map should
    /// cover, for a map of `pixels` by `pixels`.
    pub fn shadow_area(&self, camera: Vec3, pixels: u32) -> (Vec2, f32) {
        let size = (self.clouds.top - self.clouds.bottom) * 24.0;
        // The map lies at the bottom of the clouds, so follow the sun up to there.
        let up = self.clouds.bottom - self.water.level;
        let sun = self.sun_direction / self.sun_direction.y.max(0.05) * up;
        let center = Vec2::new(camera.x + sun.x, camera.z + sun.z);
        // Move in whole pixels, or the shadow edges would shimmer.
        let pixel = size / pixels as f32;
        ((center / pixel).round() * pixel, size)
    }
}
