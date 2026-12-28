//! The height of the sea, for things that float on it. This must stay the same
//! as `waves` in waves.wgsl, or ships won't match the waves that are drawn.

use std::f32::consts::TAU;

use glam::Vec2;

use crate::environment::Environment;

const WAVE_COUNT: usize = 14;
/// Waves shorter than this many times the hull's detail size have no effect.
const SHORTEST: f32 = 1.0 / 0.35;
const FULL_EFFECT: f32 = 1.0 / 0.08;

/// The sea at one moment.
#[derive(Clone, Copy)]
pub struct Sea {
    pub wave_length: f32,
    pub wave_height: f32,
    pub time: f32,
}

impl Sea {
    pub fn now(environment: &Environment) -> Self {
        Self {
            wave_length: environment.water.wave_length,
            wave_height: environment.water.wave_height,
            time: environment.time,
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
        height
    }
}
