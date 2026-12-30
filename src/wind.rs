//! The wind. It never blows evenly: over minutes it turns and rises or falls,
//! and gusts come and go within seconds. It carries smoke and clouds, whips up
//! white caps, and decides which way the waves run. It follows from the time
//! alone, so the same moment always has the same wind.

use glam::Vec2;

use crate::ship::KNOT;

/// How long each kind of change takes in seconds, by how much it changes the
/// speed as a share of the usual one, and the direction in degrees.
const CHANGES: [[f32; 3]; 5] = [
    [1300.0, 0.20, 17.0],
    [260.0, 0.13, 8.0],
    [60.0, 0.13, 6.0],
    [17.0, 0.12, 4.0],
    [5.0, 0.06, 2.0],
];
/// The height in metres at which wind is measured, and how quickly it gets
/// stronger above that.
const MEASURED_AT: f32 = 10.0;
const SHEAR: f32 = 0.12;
/// Usual wind in metres per second for each step of the Douglas sea scale.
const FOR_SEA_STATE: [f32; 7] = [0.8, 2.5, 4.5, 7.0, 10.0, 13.5, 18.0];
/// Metres per second from which there are white caps.
const FIRST_CAPS: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    /// Where it usually blows to, in metres per second.
    pub mean: Vec2,
}

impl Wind {
    /// `from` is the compass direction that it comes from, in degrees.
    pub fn new(speed: f32, from: f32) -> Self {
        let from = from.to_radians();
        Self {
            mean: Vec2::new(-from.sin(), from.cos()) * speed.max(0.0),
        }
    }

    /// What it takes to raise a sea like this.
    pub fn speed_for(sea_state: f32) -> f32 {
        let last = FOR_SEA_STATE.len() - 1;
        let state = sea_state.clamp(0.0, last as f32);
        let lower = (state as usize).min(last - 1);
        let (a, b) = (FOR_SEA_STATE[lower], FOR_SEA_STATE[lower + 1]);
        a + (b - a) * (state - lower as f32)
    }

    /// The wind at this moment, ten metres above the sea.
    pub fn at(&self, time: f32) -> Vec2 {
        let (mut speed, mut turn) = (1.0, 0.0);
        for (index, [period, stronger, degrees]) in CHANGES.into_iter().enumerate() {
            let moment = time / period;
            speed += stronger * wander(moment, index as u32 * 2);
            turn += degrees * wander(moment * 0.83, index as u32 * 2 + 1);
        }
        Vec2::from_angle(turn.to_radians()).rotate(self.mean) * speed.max(0.1)
    }
}

/// How much stronger it is this many metres above the sea.
pub fn stronger_at(height: f32) -> f32 {
    (height.max(1.0) / MEASURED_AT).powf(SHEAR)
}

/// Share of the sea that is covered by white caps, from measurements on ships.
pub fn white_caps(speed: f32) -> f32 {
    if speed < FIRST_CAPS {
        return 0.0;
    }
    (3.84e-6 * speed.powf(3.41)).min(0.25)
}

/// "SW 14 knots"
pub fn describe(wind: Vec2) -> String {
    const NAMES: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let from = (-wind.x).atan2(wind.y).to_degrees().rem_euclid(360.0);
    let name = NAMES[((from / 45.0).round() as usize) % NAMES.len()];
    format!("{name} {:.0} knots", wind.length() / KNOT)
}

/// Changes smoothly between -1 and 1, differently for each channel. About one
/// change of direction for each step of `x`.
fn wander(x: f32, channel: u32) -> f32 {
    let step = x.floor();
    let t = x - step;
    let t = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let value = |step: f32| {
        let mut n =
            (step as i32 as u32).wrapping_mul(0x9e37_79b1) ^ channel.wrapping_mul(0x85eb_ca77);
        n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
        n = (n ^ (n >> 12)).wrapping_mul(0x297a_2d39);
        (n ^ (n >> 15)) as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    value(step) * (1.0 - t) + value(step + 1.0) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_changing_but_stays_around_the_forecast() {
        let wind = Wind::new(10.0, 270.0);
        assert!(
            wind.mean.x > 9.9 && wind.mean.y.abs() < 1e-3,
            "from the west"
        );
        let hours: Vec<Vec2> = (0..7200).map(|second| wind.at(second as f32)).collect();
        let average = hours.iter().sum::<Vec2>() / hours.len() as f32;
        assert!(average.distance(wind.mean) < 1.5, "{average}");
        let speeds = hours.iter().map(|wind| wind.length());
        let (low, high) = speeds.fold((f32::MAX, 0.0_f32), |(low, high), speed| {
            (low.min(speed), high.max(speed))
        });
        assert!(low < 8.0 && low > 3.0, "{low}");
        assert!(high > 11.5 && high < 17.0, "{high}");
        // Never suddenly.
        for pair in hours.windows(2) {
            assert!(pair[0].distance(pair[1]) < 1.5);
        }
        let turned = hours.iter().map(|w| w.angle_to(average).abs());
        assert!(turned.fold(0.0, f32::max) > 0.15);
    }

    #[test]
    fn white_caps_need_a_fresh_wind() {
        assert_eq!(white_caps(4.0), 0.0);
        assert!(white_caps(8.0) < 0.01);
        let gale = white_caps(18.0);
        assert!((0.05..0.12).contains(&gale), "{gale}");
    }

    #[test]
    fn it_is_named_after_where_it_comes_from() {
        assert_eq!(describe(Wind::new(14.0 * KNOT, 225.0).mean), "SW 14 knots");
        assert_eq!(describe(Wind::new(5.0 * KNOT, 0.0).mean), "N 5 knots");
    }
}
