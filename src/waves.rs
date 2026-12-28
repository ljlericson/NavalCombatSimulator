//! The height of the sea, for things that float on it. This must stay the same
//! as `waves` in waves.wgsl and `ripple` in sea_ripple.wgsl, or ships won't match
//! the waves that are drawn.

use std::f32::consts::{SQRT_2, TAU};

use glam::Vec2;

use crate::environment::Environment;

const WAVE_COUNT: usize = 14;
/// Waves shorter than this many times the hull's detail size have no effect.
const SHORTEST: f32 = 1.0 / 0.35;
const FULL_EFFECT: f32 = 1.0 / 0.08;

const GRAVITY: f32 = 9.81;
/// Seconds after which the rings around an explosion have died down.
const RIPPLE_LIFE: f32 = 45.0;
/// Rings from more explosions than this are not kept.
pub const MOST_RIPPLES: usize = 64;

/// The rings that spread from a place where something hit the water. It starts
/// as a crater that falls in on itself. Long waves travel faster than short
/// ones, so what was one splash becomes many rings.
#[derive(Clone, Copy, Debug)]
pub struct Ripple {
    pub position: Vec2,
    /// Metres across which the water was thrown aside, and how deep.
    pub radius: f32,
    pub depth: f32,
    /// Seconds.
    pub age: f32,
}

impl Ripple {
    /// `size` is how large the splash looks, in metres.
    pub fn new(position: Vec2, size: f32) -> Self {
        Self {
            position,
            radius: size * 0.7,
            depth: size * 0.28,
            age: 0.0,
        }
    }

    pub fn is_over(&self) -> bool {
        self.age > RIPPLE_LIFE
    }

    /// Metres from the middle within which there is anything to see.
    pub fn reach(&self) -> f32 {
        // Waves much longer than the crater carry next to nothing.
        const LONGEST: f32 = 0.35;
        self.radius * 3.0 + 0.5 * self.age * (GRAVITY * self.radius / LONGEST).sqrt()
    }

    /// The waves that a Gaussian crater leaves behind on deep water, far away
    /// from it (by the method of stationary phase), and the crater itself.
    fn height(&self, position: Vec2, detail: f32) -> f32 {
        let distance = position.distance(self.position);
        if distance > self.reach() {
            return 0.0;
        }
        let fade = (-self.age / (RIPPLE_LIFE * 0.4)).exp();
        let swing = self.age * (GRAVITY / self.radius).sqrt();
        let near = (distance / self.radius).powi(2);
        let crater = -self.depth * (-near - swing * 0.35).exp() * swing.cos();
        let r = distance.max(self.radius * 0.7);
        let k = GRAVITY * self.age * self.age / (4.0 * r * r);
        let spread = k * self.radius;
        let strength = self.depth * self.radius * self.radius / SQRT_2 * k / r;
        let ring = -strength
            * (-spread * spread * 0.25 - (k * detail).powi(2)).exp()
            * (GRAVITY * self.age * self.age / (4.0 * r)).cos();
        (crater + ring) * fade
    }
}

/// The sea at one moment.
#[derive(Clone, Copy)]
pub struct Sea<'a> {
    pub wave_length: f32,
    pub wave_height: f32,
    pub time: f32,
    pub ripples: &'a [Ripple],
}

impl<'a> Sea<'a> {
    pub fn now(environment: &Environment, ripples: &'a [Ripple]) -> Self {
        Self {
            wave_length: environment.water.wave_length,
            wave_height: environment.water.wave_height,
            time: environment.time,
            ripples,
        }
    }

    /// Waves much smaller than `detail` metres are left out: a long hull
    /// doesn't notice ripples.
    pub fn height(&self, position: Vec2, detail: f32) -> f32 {
        let mut p = position;
        let mut angle: f32 = 0.6;
        let mut frequency = TAU / self.wave_length;
        let mut amplitude = self.wave_height * 0.45;
        let mut height = 0.0;
        for i in 0..WAVE_COUNT {
            let length = TAU / frequency / detail;
            if length < SHORTEST {
                break; // the rest are smaller still
            }
            let direction = Vec2::from_angle(angle);
            let speed = (9.81 * frequency).sqrt();
            let phase = direction.dot(p) * frequency + self.time * speed + i as f32 * 1.7;
            let wave = (phase.sin() - 1.0).exp();
            // The same as `smoothstep(0.08, 0.35, detail / length)` in the shader.
            let hidden = if length >= FULL_EFFECT {
                0.0
            } else {
                let t = ((1.0 / length - 0.08) / (0.35 - 0.08)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            height += (wave - 0.466) * amplitude * (1.0 - hidden);

            p -= direction * (wave * phase.cos() * 0.25 / frequency);
            angle += 2.4;
            frequency *= 1.32;
            amplitude *= 0.76;
        }
        let rings = self.ripples.iter().map(|r| r.height(position, detail));
        height + rings.sum::<f32>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_spread_and_die_down() {
        let mut ripple = Ripple::new(Vec2::ZERO, 25.0);
        let highest = |ripple: &Ripple, from: f32, to: f32| {
            let places = (0..200).map(|i| from + (to - from) * i as f32 / 200.0);
            let heights = places.map(|x| ripple.height(Vec2::new(x, 0.0), 0.0).abs());
            heights.fold(0.0, f32::max)
        };
        assert!(ripple.height(Vec2::ZERO, 0.0) < -5.0, "a crater first");
        assert!(highest(&ripple, 80.0, 120.0) < 0.01, "nothing out here yet");
        ripple.age = 12.0;
        let near = highest(&ripple, 80.0, 120.0);
        assert!(near > 0.1 && near < 2.0, "{near}");
        ripple.age = 40.0;
        assert!(highest(&ripple, 0.0, 400.0) < near * 0.5);
        // A long hull doesn't notice short waves.
        ripple.age = 12.0;
        let at = Vec2::new(60.0, 0.0);
        assert!(ripple.height(at, 60.0).abs() < 0.02);
    }
}
