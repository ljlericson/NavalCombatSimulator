//! The surroundings of the scene: sun, clouds, sea and the passing of time.

use std::time::Duration;

use glam::{Vec2, Vec3};

use crate::data::Level;

pub struct Environment {
    /// Points towards the sun, length 1.
    pub sun_direction: Vec3,
    pub clouds: CloudLayer,
    pub water: Water,
    /// Distance at which things have mostly faded into the horizon.
    pub haze_distance: f32,
    /// Seconds since the game started. Moves the clouds and waves.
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
    /// Size of the largest waves. Smaller ones are added on top.
    pub wave_length: f32,
    pub wave_height: f32,
}

const CLOUD_THICKNESS: f32 = 800.0;
/// Height and length of the waves for each step of the Douglas sea scale.
const SEA_STATES: [[f32; 2]; 7] = [
    [0.02, 4.0],
    [0.1, 7.0],
    [0.4, 14.0],
    [1.0, 26.0],
    [2.0, 45.0],
    [3.3, 70.0],
    [5.0, 100.0],
];

impl Environment {
    /// `time` carries on from an earlier environment, so waves don't jump.
    pub fn new(level: &Level, time: f32) -> Self {
        let weather = &level.weather;
        // The lowest sun that shadows and lighting can deal with.
        let elevation = weather.sun_elevation.clamp(5.0, 90.0).to_radians();
        let heading = weather.sun_heading.to_radians();
        let bottom = weather.cloud_base.clamp(200.0, 10_000.0);
        Self {
            sun_direction: Vec3::new(
                heading.sin() * elevation.cos(),
                elevation.sin(),
                -heading.cos() * elevation.cos(),
            ),
            clouds: CloudLayer {
                bottom,
                top: bottom + CLOUD_THICKNESS,
                coverage: weather.cloud_coverage.clamp(0.0, 1.0),
            },
            water: Water::for_sea_state(level.sea_state),
            haze_distance: weather.visibility_km.clamp(1.0, 100.0) * 1000.0,
            time,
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
        let sun = self.sun_direction / self.sun_direction.y.max(0.05) * self.clouds.bottom;
        let center = Vec2::new(camera.x + sun.x, camera.z + sun.z);
        // Move in whole pixels, or the shadow edges would shimmer.
        let pixel = size / pixels as f32;
        ((center / pixel).round() * pixel, size)
    }
}

impl Water {
    fn for_sea_state(state: f32) -> Self {
        let state = state.clamp(0.0, (SEA_STATES.len() - 1) as f32);
        let lower = (state as usize).min(SEA_STATES.len() - 2);
        let t = state - lower as f32;
        let [wave_height, wave_length] = std::array::from_fn(|i| {
            SEA_STATES[lower][i] * (1.0 - t) + SEA_STATES[lower + 1][i] * t
        });
        Self {
            wave_length,
            wave_height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sea_states_blend_and_stay_in_range() {
        assert_eq!(Water::for_sea_state(3.0).wave_height, 1.0);
        assert_eq!(Water::for_sea_state(3.5).wave_height, 1.5);
        assert_eq!(Water::for_sea_state(6.0).wave_height, 5.0);
        assert_eq!(Water::for_sea_state(99.0).wave_height, 5.0);
    }

    #[test]
    fn the_sun_follows_the_compass() {
        let mut level = Level::default();
        level.weather.sun_heading = 90.0;
        level.weather.sun_elevation = 45.0;
        let sun = Environment::new(&level, 0.0).sun_direction;
        assert!(sun.x > 0.7 && sun.y > 0.7 && sun.z.abs() < 1e-6);
    }
}
