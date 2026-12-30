//! The height of the sea, for things that float on it. This must stay the same
//! as `waves` in waves.wgsl and `ripple` in sea_ripple.wgsl, or ships won't match
//! the waves that are drawn.

use std::f32::consts::{SQRT_2, TAU};

use glam::{Vec2, Vec4};

use crate::environment::Environment;

const WAVE_COUNT: usize = 16;
const LARGE: usize = 5;
const SHORTER: f32 = 1.34;
const LOWER: f32 = 0.745;
const GROUP: f32 = 9.0;
const PATCH: f32 = 2.6;
/// Waves shorter than this many times the hull's detail size have no effect.
const SHORTEST: f32 = 1.0 / 0.35;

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
    pub direction: f32,
    pub time: f32,
    pub ripples: &'a [Ripple],
}

impl<'a> Sea<'a> {
    pub fn now(environment: &Environment, ripples: &'a [Ripple]) -> Self {
        Self {
            wave_length: environment.water.wave_length,
            wave_height: environment.water.wave_height,
            direction: environment.water.direction,
            time: environment.time,
            ripples,
        }
    }

    /// Waves much smaller than `detail` metres are left out: a long hull
    /// doesn't notice ripples.
    pub fn height(&self, position: Vec2, detail: f32) -> f32 {
        let rings = self.ripples.iter().map(|r| r.height(position, detail));
        let rings = rings.sum::<f32>();
        if self.wave_height == 0.0 {
            return rings;
        }
        let ahead = Vec2::from_angle(self.direction);
        let moved = position - ahead * self.time * 0.5 * (GRAVITY * self.wave_length / TAU).sqrt();
        let groups = wander(moved / (self.wave_length * GROUP));
        let patches = wander(moved / (self.wave_length * PATCH) + 40.5);

        let mut p = position;
        let mut frequency = TAU / self.wave_length;
        let mut amplitude = self.wave_height * 0.3;
        let mut height = 0.0;
        for i in 0..WAVE_COUNT {
            let n = i as f32;
            let uneven = 0.88 + 0.24 * (n * 0.754877 + 0.1).fract();
            let k = frequency * uneven * if i == 0 { 0.6 } else { 1.0 };
            let length = TAU / k / detail;
            if length < SHORTEST && i > LARGE {
                break; // the rest are smaller still
            }
            let direction = Vec2::from_angle(self.angle(n));
            let phase = direction.dot(p) * k - self.time * (GRAVITY * k).sqrt()
                + n * 1.7
                + groups[(i + 1) & 3] * 2.0
                + patches[i & 3] * 2.6;
            let wave = (phase.sin() - 1.0).exp();
            let size = amplitude * (1.0 + 0.55 * groups[i & 3] + 0.45 * patches[(i + 2) & 3]);
            // The same as `smoothstep(0.08, 0.35, finest)` in the shader.
            let finest = (1.0 / length).max(detail / self.wave_length * 1.4);
            let t = ((finest - 0.08) / (0.35 - 0.08)).clamp(0.0, 1.0);
            let hidden = t * t * (3.0 - 2.0 * t);
            height += (wave - 0.466) * size * (1.0 - hidden);

            p -= direction * (wave * phase.cos() * 0.25 / k);
            let is_large = i < LARGE;
            frequency *= if is_large { 1.13 } else { SHORTER };
            amplitude *= if is_large { 0.93 } else { LOWER };
        }
        height + rings
    }

    /// Where wave `n` runs to.
    fn angle(&self, n: f32) -> f32 {
        let odd = (n * 0.618034 + 0.35).fract() * 2.0 - 1.0;
        let aside = if n < 0.5 { 0.75 } else { 0.0 };
        self.direction + odd * (0.75 + 0.06 * n) + aside
    }
}

/// Four values from -1 to 1 for each place on a grid.
fn chance(cell: Vec2) -> Vec4 {
    let (x, y) = (cell.x as i32 as u32, cell.y as i32 as u32);
    let mut n = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
    n = (n ^ (n >> 12)).wrapping_mul(0x297a_2d39);
    n ^= n >> 15;
    Vec4::from_array(n.to_le_bytes().map(f32::from)) / 127.5 - 1.0
}

/// The same, changing smoothly from one place to the next.
fn wander(p: Vec2) -> Vec4 {
    let cell = p.floor();
    let f = p - cell;
    let t = f * f * (3.0 - 2.0 * f);
    let north = chance(cell).lerp(chance(cell + Vec2::X), t.x);
    let south = chance(cell + Vec2::Y).lerp(chance(cell + Vec2::ONE), t.x);
    north.lerp(south, t.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sea_never_repeats_and_keeps_its_height() {
        let sea = Sea {
            wave_length: 45.0,
            wave_height: 2.0,
            direction: 0.4,
            time: 5000.0,
            ripples: &[],
        };
        let along = |from: f32| -> Vec<f32> {
            let places = (0..400).map(|i| Vec2::new(from + i as f32 * 5.0, from * 0.3));
            places.map(|place| sea.height(place, 1.0)).collect()
        };
        let first = along(0.0);
        let power = |heights: &[f32]| heights.iter().map(|h| h * h).sum::<f32>();
        for shift in 1..40 {
            let other = along(shift as f32 * 977.0);
            let alike: f32 = first.iter().zip(&other).map(|(a, b)| a * b).sum();
            let alike = alike / (power(&first) * power(&other)).sqrt();
            assert!(alike < 0.5, "{alike}");
            let highest = other.iter().fold(0.0_f32, |high, h| high.max(h.abs()));
            assert!((0.7..2.6).contains(&highest), "{highest}");
        }
    }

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
