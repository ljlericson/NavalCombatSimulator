//! The surroundings of the scene: sun and moon, clouds, wind, rain, sea and the
//! passing of time.

use glam::{Quat, Vec2, Vec3};

use crate::combat::radar::Weather;
use crate::data::Level;
use crate::wind::{self, Wind};

pub struct Environment {
    /// Points towards the sun, length 1. Below the horizon at night.
    pub sun: Vec3,
    /// The same for the moon.
    pub moon: Vec3,
    pub clouds: CloudLayer,
    pub water: Water,
    pub wind: Wind,
    /// The wind right now, ten metres above the sea.
    pub wind_now: Vec2,
    /// 0 is dry, 1 is a downpour.
    pub rain: f32,
    /// How often lightning strikes, from 0 to 1.
    pub lightning: f32,
    /// Distance at which things have mostly faded into the horizon.
    pub haze_distance: f32,
    /// Seconds since the game started. Moves the clouds and waves.
    pub time: f32,
    /// Metres that the wind has carried things since then: at the surface, and
    /// at the height of the clouds.
    pub surface_drift: Vec2,
    pub cloud_drift: Vec2,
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
    /// Where they run to, as an angle from x to z. The sea needs hours to turn
    /// with the wind, so this stays as it is.
    pub direction: f32,
}

/// The light of the moment, for drawing.
#[derive(Clone, Copy, Debug)]
pub struct Light {
    /// Towards the sun or the moon, whichever gives more light.
    pub direction: Vec3,
    pub color: Vec3,
    /// The same up at the clouds, which the sun still reaches after it has set
    /// for everybody else.
    pub on_clouds: Vec3,
    /// How much brighter the picture has to be made to see something.
    pub exposure: f32,
    /// 0 during the day, 1 once it is as dark as it gets.
    pub night: f32,
}

/// A flash of lightning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bolt {
    /// On the sea.
    pub position: Vec2,
    /// Changes its shape.
    pub seed: f32,
    /// 0 to 1.
    pub brightness: f32,
    /// Seconds since it began.
    pub age: f32,
}

/// Metres. Rain falls from thicker clouds.
const CLOUD_THICKNESS: f32 = 800.0;
const RAIN_THICKNESS: f32 = 1500.0;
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
/// Clouds move with the wind high above.
const ALOFT: f32 = 1.35;
/// Share of the distance that can still be seen through the heaviest rain.
const THROUGH_RAIN: f32 = 0.3;
/// Degrees that the sun moves in an hour, and how far south everything happens:
/// degrees that the sky's axis stands above the southern horizon.
const SUN_SPEED: f32 = 15.0;
const LATITUDE: f32 = 41.0;
/// Share of the usual distance from which lookouts make out something at night,
/// with a bright moon.
const NIGHT_SIGHT: f32 = 0.35;

/// How much a clear sky weakens red, green and blue light from straight above.
const AIR: Vec3 = Vec3::new(0.135, 0.196, 0.345);
/// Degrees above the horizon at which moonlight takes over, and is at its best.
const MOONRISE: f32 = -3.0;
const FULL_MOON: f32 = -9.0;
/// To match the colours that everything is painted with.
const BRIGHTNESS: f32 = 2.3;
const MOONLIGHT: Vec3 = Vec3::new(0.026, 0.034, 0.050);

/// Seconds in which lightning may strike once, and how long it flickers.
const STRIKE_INTERVAL: f32 = 7.0;
const STRIKE: f32 = 0.55;
/// Metres from the middle of the map in which it strikes.
const STRIKE_AREA: f32 = 24_000.0;

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A direction from a compass heading and degrees above the horizon.
fn towards(heading: f32, elevation: f32) -> Vec3 {
    let (heading, elevation) = (heading.to_radians(), elevation.to_radians());
    Vec3::new(
        heading.sin() * elevation.cos(),
        elevation.sin(),
        -heading.cos() * elevation.cos(),
    )
}

impl Environment {
    /// `time` carries on from an earlier environment, so waves don't jump.
    pub fn new(level: &Level, time: f32) -> Self {
        let weather = &level.weather;
        let bottom = weather.cloud_base.clamp(200.0, 10_000.0);
        let rain = weather.rain.clamp(0.0, 1.0);
        let coverage = weather.cloud_coverage.clamp(0.0, 1.0);
        let wind = weather.wind(level.sea_state);
        let elevation = weather.sun_elevation.clamp(-90.0, 90.0);
        let mut environment = Self {
            sun: towards(weather.sun_heading, elevation),
            // High up on the other side.
            moon: towards(weather.sun_heading + 155.0, 38.0),
            clouds: CloudLayer {
                bottom,
                top: bottom + CLOUD_THICKNESS + RAIN_THICKNESS * rain,
                // It doesn't rain from a clear sky.
                coverage: coverage.max((rain * 1.6).min(0.95)),
            },
            water: Water {
                direction: wind.mean.to_angle(),
                ..Water::for_sea_state(level.sea_state)
            },
            wind,
            wind_now: wind.at(time),
            rain,
            lightning: weather.lightning.clamp(0.0, 1.0),
            haze_distance: weather.visibility_km.clamp(1.0, 100.0) * 1000.0,
            time,
            surface_drift: wind.mean * time,
            cloud_drift: wind.mean * time * ALOFT,
        };
        if wind.mean.length() < 0.1 {
            environment.water.direction = 0.6;
        }
        environment
    }

    pub fn update(&mut self, seconds: f32) {
        self.time += seconds;
        self.wind_now = self.wind.at(self.time);
        self.surface_drift += self.wind_now * seconds;
        self.cloud_drift += self.wind_now * ALOFT * wind::stronger_at(self.clouds.bottom) * seconds;
        // The sun goes up in the east, and through the north at noon.
        let axis = towards(180.0, LATITUDE);
        let turn = (SUN_SPEED * seconds / 3600.0).to_radians();
        self.sun = (Quat::from_axis_angle(axis, turn) * self.sun).normalize();
    }

    /// Degrees that the sun is above the horizon.
    pub fn sun_elevation(&self) -> f32 {
        self.sun.y.clamp(-1.0, 1.0).asin().to_degrees()
    }

    /// 0 in daylight, 1 in the middle of the night.
    pub fn darkness(&self) -> f32 {
        1.0 - smooth(FULL_MOON, 4.0, self.sun_elevation())
    }

    /// Metres from which people can make something out.
    pub fn visibility(&self) -> f32 {
        let dry = 1.0 - (1.0 - THROUGH_RAIN) * self.rain;
        self.haze_distance * dry * (1.0 - (1.0 - NIGHT_SIGHT) * self.darkness())
    }

    /// What the weather does to lookouts and radars.
    pub fn sight(&self) -> Weather {
        Weather::new(self.visibility(), self.water.wave_height, self.rain)
    }

    /// Metres at which things fade into the horizon when it rains or not.
    pub fn haze(&self) -> f32 {
        self.haze_distance * (1.0 - (1.0 - THROUGH_RAIN) * self.rain)
    }

    pub fn light(&self) -> Light {
        let elevation = self.sun_elevation();
        // The longer the way through the air, the redder what is left.
        let sine = self.sun.y.max(0.0);
        let sunlight = |elevation: f32| {
            let through = 1.0 / (sine + 0.15 * (elevation.max(0.0) + 3.885).powf(-1.253));
            (-AIR * through).exp() * smooth(-1.2, 0.8, elevation)
        };
        let sun = sunlight(elevation);
        let moon = MOONLIGHT * (1.0 - smooth(FULL_MOON, MOONRISE, elevation));
        let is_day = elevation > MOONRISE;
        let night = self.darkness();
        let dusk = 1.0 - smooth(2.0, 22.0, elevation);
        let gloom = self.rain * 0.35;
        Light {
            direction: if is_day {
                // Shadows can't deal with light from below.
                self.sun.with_y(self.sun.y.max(0.012)).normalize()
            } else {
                self.moon
            },
            color: if is_day { sun } else { moon } * BRIGHTNESS,
            on_clouds: if is_day {
                sunlight(elevation + 1.6)
            } else {
                moon
            } * BRIGHTNESS,
            exposure: (1.0 + dusk * 0.8 + gloom) * (1.0 + night * night * 4.0),
            night,
        }
    }

    /// The lightning at this moment, if any.
    pub fn bolt(&self) -> Option<Bolt> {
        if self.lightning <= 0.0 {
            return None;
        }
        let number = (self.time / STRIKE_INTERVAL).floor();
        let chance =
            |salt: f32| ((number * 12.9898 + salt * 78.233).sin() * 43_758.547).rem_euclid(1.0);
        if chance(1.0) > self.lightning {
            return None;
        }
        let start = chance(2.0) * (STRIKE_INTERVAL - STRIKE);
        let age = self.time - number * STRIKE_INTERVAL - start;
        if !(0.0..STRIKE).contains(&age) {
            return None;
        }
        let place = Vec2::from_angle(chance(3.0) * std::f32::consts::TAU);
        // It flickers a few times and fades.
        let flicker = 0.55 + 0.45 * (age * 55.0 + chance(5.0) * 9.0).sin();
        Some(Bolt {
            position: place * STRIKE_AREA * (0.25 + 0.75 * chance(4.0)),
            seed: chance(6.0),
            brightness: flicker * (1.0 - age / STRIKE),
            age,
        })
    }

    /// Centre (x and z) and side length of the area the cloud shadow map should
    /// cover, for a map of `pixels` by `pixels`.
    pub fn shadow_area(&self, camera: Vec3, pixels: u32) -> (Vec2, f32) {
        let size = CLOUD_THICKNESS * 24.0;
        let light = self.light().direction;
        // The map lies at the bottom of the clouds, so follow the sun up to there.
        let sun = light / light.y.max(0.05) * self.clouds.bottom;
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
            direction: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(heading: f32, elevation: f32) -> Environment {
        let mut level = Level::default();
        level.weather.sun_heading = heading;
        level.weather.sun_elevation = elevation;
        Environment::new(&level, 0.0)
    }

    #[test]
    fn sea_states_blend_and_stay_in_range() {
        assert_eq!(Water::for_sea_state(3.0).wave_height, 1.0);
        assert_eq!(Water::for_sea_state(3.5).wave_height, 1.5);
        assert_eq!(Water::for_sea_state(6.0).wave_height, 5.0);
        assert_eq!(Water::for_sea_state(99.0).wave_height, 5.0);
    }

    #[test]
    fn the_sun_follows_the_compass() {
        let sun = at(90.0, 45.0).sun;
        assert!(sun.x > 0.7 && sun.y > 0.7 && sun.z.abs() < 1e-6);
    }

    #[test]
    fn the_sun_rises_in_the_east_and_sets_in_the_west() {
        let mut morning = at(90.0, 3.0);
        morning.update(3600.0);
        assert!(morning.sun_elevation() > 10.0);
        let mut evening = at(270.0, 3.0);
        evening.update(3600.0);
        assert!(evening.sun_elevation() < -5.0);
        assert!(evening.sun.x < -0.8);
    }

    #[test]
    fn evening_light_is_red_and_the_night_has_a_moon() {
        let noon = at(0.0, 60.0).light();
        let evening = at(270.0, 3.0).light();
        let night = at(270.0, -30.0).light();
        assert!(noon.color.x / noon.color.z < 1.6);
        assert!(evening.color.x / evening.color.z > 4.0);
        assert!(noon.color.x > evening.color.x && evening.color.x > night.color.x);
        assert!(night.direction.y > 0.3 && night.color.z > night.color.x);
        assert!(night.exposure > evening.exposure && evening.exposure > noon.exposure);
        assert!(at(0.0, -30.0).visibility() < at(0.0, 60.0).visibility() * 0.4);
    }

    #[test]
    fn lightning_only_strikes_in_storms() {
        let mut sky = at(0.0, 20.0);
        sky.lightning = 0.0;
        let mut strikes = |lightning: f32| {
            sky.lightning = lightning;
            let moments = (0..6000).filter(|tenth| {
                sky.time = *tenth as f32 * 0.1;
                sky.bolt().is_some()
            });
            moments.count()
        };
        assert_eq!(strikes(0.0), 0);
        assert!(strikes(0.8) > strikes(0.2));
    }
}
