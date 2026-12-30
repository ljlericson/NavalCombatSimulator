//! Smoke, fire, spray and tracers: pictures that always face the camera, with a
//! little physics each. Only the rings on the water that explosions leave
//! behind matter to the ships.

use glam::{Vec2, Vec3};

use crate::combat::random::Random;
use crate::shader::{self, Layouts, shader_source};
use crate::ship::Ship;
use crate::sprites;
use crate::waves::{MOST_RIPPLES, Ripple};

/// More than this are never shown at once.
const MOST: usize = 24_000;
/// Carries smoke away. Metres per second.
const WIND: Vec3 = Vec3::new(3.0, 0.0, 1.0);
const GRAVITY: f32 = 9.81;

// Colours without light on them. Fire gets its colour from its heat.
const SMOKE: Vec3 = Vec3::new(0.86, 0.86, 0.87);
const DUST: Vec3 = Vec3::new(0.42, 0.40, 0.38);
const SOOT: Vec3 = Vec3::new(0.055, 0.052, 0.05);
const METAL: Vec3 = Vec3::new(0.35, 0.37, 0.39);
const CHAFF: Vec3 = Vec3::new(0.9, 0.92, 0.95);
const FOAM: Vec3 = Vec3::new(0.88, 0.93, 0.96);

/// Must match the constants in effects.wgsl.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// A billow with bumps that catch the light.
    Puff = 0,
    /// A soft spot or streak of light.
    Glow = 1,
    /// Something solid, longer than it is wide.
    Body = 2,
}

#[derive(Clone, Copy)]
struct Particle {
    shape: Shape,
    position: Vec3,
    velocity: Vec3,
    /// Metres across, and how many it gains each second at first.
    size: f32,
    growth: f32,
    /// Half of how much longer it is than wide, and in which direction.
    stretch: Vec3,
    color: Vec3,
    opacity: f32,
    /// 1 burns brightly, 0 is lit by the sun like everything else.
    heat: f32,
    /// Share of the heat that is lost each second.
    cooling: f32,
    /// How much the air slows it down, each second.
    drag: f32,
    /// Metres per second squared, downwards. Hot smoke rises.
    weight: f32,
    age: f32,
    life: f32,
    /// Appears slowly instead of at once.
    gradual: bool,
    /// Between 0 and 1. Picks the picture.
    seed: f32,
}

impl Default for Particle {
    fn default() -> Self {
        Self {
            shape: Shape::Puff,
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            size: 1.0,
            growth: 0.0,
            stretch: Vec3::ZERO,
            color: SMOKE,
            opacity: 1.0,
            heat: 0.0,
            cooling: 0.0,
            drag: 0.0,
            weight: 0.0,
            age: 0.0,
            life: 1.0,
            gradual: false,
            seed: 0.0,
        }
    }
}

/// What drives a missile at the moment.
#[derive(Clone, Copy, PartialEq)]
pub enum Engine {
    /// A rocket: a white flame and thick smoke.
    Booster,
    /// A small turbojet, which leaves almost nothing to see.
    Jet,
    /// Burnt out.
    None,
}

pub struct Effects {
    particles: Vec<Particle>,
    /// Rings on the water.
    pub ripples: Vec<Ripple>,
    random: Random,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            particles: Vec::new(),
            ripples: Vec::new(),
            random: Random::new(77),
        }
    }
}

impl Effects {
    pub fn update(&mut self, dt: f32) {
        for ripple in &mut self.ripples {
            ripple.age += dt;
        }
        self.ripples.retain(|ripple| !ripple.is_over());
        self.particles.retain_mut(|p| {
            p.age += dt;
            p.velocity.y -= p.weight * dt;
            if p.drag > 0.0 {
                let kept = (-p.drag * dt).exp();
                // The wind is stronger higher up, and never blows evenly.
                let higher = (0.5 + p.position.y * 0.012).clamp(0.4, 2.0);
                let wind = WIND * higher * (0.6 + 0.8 * p.seed);
                p.velocity = wind + (p.velocity - wind) * kept;
                // What is slowed down stops spreading too, but never entirely.
                p.growth *= 0.12 + 0.88 * kept.powf(0.4);
                p.growth = p.growth.max(p.size * 0.012);
            }
            p.heat *= (-p.cooling * dt).exp();
            p.position += p.velocity * dt;
            p.size += p.growth * dt;
            p.age < p.life && p.position.y > -3.0 - p.size
        });
    }

    fn add(&mut self, particle: Particle) {
        if self.particles.len() < MOST {
            let seed = self.random.next();
            self.particles.push(Particle { seed, ..particle });
        }
    }

    /// Mostly shorter than 1.
    fn scatter(&mut self) -> Vec3 {
        let random = &mut self.random;
        Vec3::new(random.spread(), random.spread(), random.spread())
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        self.random.range(low, high)
    }

    /// Throw the water aside.
    fn ring(&mut self, position: Vec3, size: f32) {
        if size < 2.0 {
            return;
        }
        if self.ripples.len() >= MOST_RIPPLES {
            self.ripples.remove(0); // the oldest
        }
        let place = Vec2::new(position.x, position.z);
        self.ripples.push(Ripple::new(place, size));
    }

    /// A small cloud of smoke.
    pub fn puff(&mut self, position: Vec3, strength: f32) {
        let velocity = self.scatter() * 1.5;
        self.add(Particle {
            position,
            velocity,
            size: 2.0 + 2.0 * strength,
            growth: 3.0 * strength,
            opacity: 0.3 + 0.4 * strength,
            drag: 0.8,
            life: 4.0 + 7.0 * strength,
            ..Default::default()
        });
    }

    /// The missile itself with the flame behind it. Lasts for one step.
    pub fn missile(&mut self, position: Vec3, velocity: Vec3, engine: Engine, dt: f32) {
        let forward = velocity.normalize_or_zero();
        let now = Particle {
            position,
            velocity,
            life: dt * 1.2,
            ..Default::default()
        };
        self.add(Particle {
            shape: Shape::Body,
            size: 0.55,
            stretch: forward * 2.4,
            color: METAL,
            ..now
        });
        match engine {
            Engine::Booster => {
                // It flickers, and shrinks to a point at the end.
                let length = self.range(4.0, 6.5);
                let tail = position - forward * (2.6 + length);
                self.add(Particle {
                    shape: Shape::Glow,
                    position: tail,
                    size: 2.2,
                    stretch: forward * length,
                    heat: 1.0,
                    ..now
                });
                self.add(Particle {
                    shape: Shape::Glow,
                    position: position - forward * 4.2,
                    size: 1.5,
                    stretch: forward * length * 0.35,
                    heat: 2.2,
                    ..now
                });
                self.add(Particle {
                    shape: Shape::Glow,
                    position: position - forward * 4.0,
                    size: 13.0,
                    opacity: 0.2,
                    heat: 1.0,
                    ..now
                });
            }
            Engine::Jet => self.add(Particle {
                shape: Shape::Glow,
                position: position - forward * 3.0,
                size: 0.6,
                stretch: forward * 0.5,
                heat: 0.55,
                opacity: 0.7,
                ..now
            }),
            Engine::None => {}
        }
    }

    /// The smoke of a booster between two places that a missile passed.
    pub fn trail(&mut self, from: Vec3, to: Vec3) {
        let way = to - from;
        let forward = way.normalize_or_zero();
        // The exhaust shoots out backwards, but the air soon stops it.
        let velocity = self.scatter() * 2.2 - forward * 9.0;
        let life = self.range(13.0, 22.0);
        let middle = self.range(0.35, 0.65);
        self.add(Particle {
            position: from + way * middle,
            velocity,
            size: 3.0,
            growth: 6.5,
            // Each one reaches well into its neighbours.
            stretch: way * 1.05,
            opacity: 0.6,
            heat: 1.0,
            cooling: 24.0,
            drag: 1.1,
            life,
            ..Default::default()
        });
    }

    pub fn shell(&mut self, position: Vec3, velocity: Vec3, dt: f32) {
        self.add(Particle {
            shape: Shape::Glow,
            position,
            size: 0.6,
            stretch: velocity * 0.012,
            heat: 0.8,
            life: dt * 1.2,
            ..Default::default()
        });
    }

    /// The blast of a rocket that leaves its launcher in this direction.
    pub fn launch(&mut self, position: Vec3, direction: Vec3) {
        let forward = direction.normalize_or(Vec3::Y);
        self.flash(position + forward * 3.0, 16.0, 0.5);
        // Upright launchers blow the exhaust out at the top, where it spreads
        // over the deck. Others blow it out at the back.
        let back = if forward.y > 0.8 {
            Vec3::ZERO
        } else {
            -forward * 16.0
        };
        for i in 0..34 {
            let fast = self.range(4.0, 17.0);
            let around = self.scatter() * Vec3::new(1.0, 0.25, 1.0);
            let velocity = around.normalize_or(Vec3::X) * fast + back + Vec3::Y * 2.0;
            let (size, life) = (self.range(2.5, 5.0), self.range(8.0, 17.0));
            self.add(Particle {
                position: position + around,
                velocity,
                size,
                growth: 6.0,
                opacity: 0.75,
                heat: if i % 3 == 0 { 1.0 } else { 0.3 },
                cooling: 4.0,
                drag: 1.3,
                weight: -0.35,
                life,
                ..Default::default()
            });
        }
        for _ in 0..5 {
            let up = self.range(6.0, 26.0);
            let velocity = forward * up + self.scatter() * 1.5;
            self.add(Particle {
                position,
                velocity,
                size: 3.0,
                growth: 5.0,
                heat: 1.3,
                cooling: 3.5,
                drag: 1.6,
                life: 7.0,
                opacity: 0.8,
                ..Default::default()
            });
        }
    }

    fn flash(&mut self, position: Vec3, size: f32, life: f32) {
        for (size, heat, opacity) in [(size, 1.0, 0.55), (size * 0.45, 2.5, 1.0)] {
            self.add(Particle {
                shape: Shape::Glow,
                position,
                size,
                growth: size * 0.8,
                heat,
                cooling: 1.5 / life,
                opacity,
                life,
                ..Default::default()
            });
        }
    }

    /// A bit of a chaff screen. Call it about once a second for each cloud.
    pub fn chaff(&mut self, position: Vec3, strength: f32) {
        let velocity = self.scatter() * 0.8 - Vec3::Y * 0.4;
        self.add(Particle {
            position,
            velocity,
            size: 190.0,
            growth: 3.0,
            color: CHAFF,
            opacity: 0.12 + 0.2 * strength,
            life: 26.0,
            gradual: true,
            ..Default::default()
        });
    }

    /// Decoys fired from a ship that open at `bloom`.
    pub fn decoys(&mut self, from: Vec3, bloom: Vec3, chaff: bool, flares: bool) {
        self.rocket(from, bloom, 1.5);
        if chaff {
            for _ in 0..12 {
                let velocity = self.scatter() * 16.0;
                self.add(Particle {
                    position: bloom,
                    velocity,
                    size: 9.0,
                    growth: 9.0,
                    color: CHAFF,
                    opacity: 0.6,
                    drag: 1.2,
                    weight: 0.4,
                    life: 14.0,
                    ..Default::default()
                });
            }
        }
        if flares {
            for _ in 0..8 {
                let velocity = self.scatter() * 14.0 + Vec3::Y * 10.0;
                self.add(Particle {
                    shape: Shape::Glow,
                    position: bloom,
                    velocity,
                    size: 3.0,
                    heat: 1.8,
                    weight: 3.5,
                    life: 7.0,
                    ..Default::default()
                });
            }
        }
    }

    /// Chaff and flares that a helicopter leaves behind.
    pub fn aircraft_decoys(&mut self, at: Vec3, velocity: Vec3, chaff: bool, flares: bool) {
        if chaff {
            for _ in 0..5 {
                let velocity = velocity * 0.15 + self.scatter() * 4.0;
                self.add(Particle {
                    position: at,
                    velocity,
                    size: 2.5,
                    growth: 2.5,
                    color: CHAFF,
                    opacity: 0.45,
                    drag: 1.2,
                    weight: 0.4,
                    life: 7.0,
                    ..Default::default()
                });
            }
        }
        if flares {
            // Thrown out to both sides.
            let aside = velocity.cross(Vec3::Y).normalize_or(Vec3::X);
            for side in [-1.0, -0.7, -0.4, 0.4, 0.7, 1.0] {
                let velocity = velocity * 0.5 + aside * side * 18.0 + self.scatter() * 3.0;
                self.add(Particle {
                    shape: Shape::Glow,
                    position: at,
                    velocity: velocity + Vec3::Y * 4.0,
                    size: 1.8,
                    heat: 1.2,
                    weight: 5.0,
                    life: 4.5,
                    ..Default::default()
                });
            }
        }
    }

    /// The trail of a small rocket that needs `time` seconds.
    pub fn rocket(&mut self, from: Vec3, to: Vec3, time: f32) {
        // Thrown up so that it is at the right height at the end.
        let time = time.max(0.5);
        let velocity = (to - from) / time + Vec3::Y * GRAVITY * time * 0.5;
        self.flash(from, 5.0, 0.25);
        self.puff(from, 0.5);
        self.add(Particle {
            shape: Shape::Glow,
            position: from,
            velocity,
            size: 1.6,
            heat: 1.0,
            weight: GRAVITY,
            life: time,
            ..Default::default()
        });
    }

    pub fn muzzle(&mut self, position: Vec3, direction: Vec3, warhead: f32) {
        let forward = direction.normalize_or(Vec3::X);
        let size = if warhead < 1.0 { 0.8 } else { 3.5 };
        self.add(Particle {
            shape: Shape::Glow,
            position: position + forward * size,
            size,
            stretch: forward * size,
            heat: 1.6,
            life: 0.09,
            ..Default::default()
        });
        if warhead < 1.0 {
            return;
        }
        for i in 0..5 {
            let velocity = forward * (8.0 + 7.0 * i as f32) + self.scatter() * 2.0;
            self.add(Particle {
                position: position + forward * 2.0,
                velocity,
                size: 1.6,
                growth: 5.0,
                color: DUST * 1.4,
                opacity: 0.45,
                heat: 0.9,
                cooling: 14.0,
                drag: 2.2,
                life: 3.5,
                ..Default::default()
            });
        }
    }

    /// `size` is roughly the radius of the fireball in metres.
    pub fn explosion(&mut self, position: Vec3, size: f32) {
        self.flash(position, size * 3.2, 0.28);
        // Everything flies off quickly, but the air stops it within a second.
        // The burning gas rolls upwards while it cools down to black smoke.
        let billows = (size * 2.0) as usize;
        for i in 0..billows.clamp(4, 44) {
            let out = self.scatter().normalize_or(Vec3::Y) * self.random.next().sqrt();
            let hot = i % 5 != 4;
            let (heat, cooling) = if hot {
                (self.range(1.2, 2.4), self.range(1.3, 2.6))
            } else {
                (0.25, 3.0)
            };
            let life = self.range(5.0, 13.0) + size * 0.45;
            let shade = self.range(0.7, 2.6);
            let fast = self.range(1.8, 3.0);
            let lift = self.range(1.0, 9.0);
            self.add(Particle {
                position: position + out * size * 0.25,
                velocity: out * size * fast + Vec3::Y * size * 0.45,
                size: size * 0.6,
                growth: size * 1.5,
                color: SOOT * shade,
                opacity: 0.85,
                heat,
                cooling,
                drag: 3.2,
                weight: -lift, // hot gas rises
                life,
                ..Default::default()
            });
        }
        // Splinters: some glow, all of them fall.
        for i in 0..(size * 1.6) as usize {
            let out = self.scatter() + Vec3::Y * 0.7;
            let velocity = out * (22.0 + size * 1.6);
            let glows = i % 3 != 0;
            let (piece, life) = (self.range(0.15, 0.5), self.range(1.2, 3.6));
            self.add(Particle {
                shape: if glows { Shape::Glow } else { Shape::Body },
                position,
                velocity,
                size: piece,
                stretch: velocity * if glows { 0.018 } else { 0.004 },
                color: SOOT,
                heat: if glows { 1.6 } else { 0.0 },
                cooling: 0.8,
                weight: GRAVITY,
                life,
                ..Default::default()
            });
        }
        // Close to the water, the blast blows spray off it.
        let above = position.y;
        if above < size {
            let surface = position.with_y(0.0);
            self.ring(surface, size * 0.7);
            self.surge(surface, size * 0.8);
        }
    }

    /// A ring of spray that runs outwards over the water.
    fn surge(&mut self, position: Vec3, size: f32) {
        let count = (size * 1.5) as usize;
        for i in 0..count.min(40) {
            let angle = i as f32 / count as f32 * std::f32::consts::TAU;
            let out = Vec3::new(angle.cos(), 0.0, angle.sin());
            let fast = self.range(1.6, 3.0) * size;
            let life = self.range(2.5, 5.0);
            self.add(Particle {
                position: position + out * size * 0.3 + Vec3::Y,
                velocity: out * fast + Vec3::Y * size * 0.25,
                size: size * 0.25,
                growth: size * 0.6,
                color: FOAM,
                opacity: 0.6,
                drag: 2.4,
                weight: 1.5,
                life,
                ..Default::default()
            });
        }
    }

    /// Something falls into the water, or explodes below it. `size` is the
    /// radius of what it throws up, in metres.
    pub fn splash(&mut self, position: Vec3, size: f32) {
        self.ring(position, size);
        // The column: thin jets that reach high, among wider ones that don't.
        let count = (size * 4.0) as usize;
        for i in 0..count.clamp(3, 80) {
            let share = i as f32 / count.max(1) as f32;
            let up = (2.0 * GRAVITY * size * 2.4 * (0.25 + share)).sqrt();
            let aside = self.scatter() * size * 0.42 * (1.3 - share);
            let wide = self.range(0.16, 0.3) * (1.4 - share);
            let velocity = Vec3::new(aside.x, up, aside.z);
            self.add(Particle {
                position: position + Vec3::new(aside.x, 0.0, aside.z) * 0.3,
                velocity,
                size: size * wide,
                growth: size * 0.22,
                stretch: Vec3::Y * size * 0.22,
                color: FOAM,
                opacity: 0.85,
                weight: GRAVITY,
                life: up / GRAVITY * 2.0,
                ..Default::default()
            });
        }
        if size < 3.0 {
            return;
        }
        // Mist that hangs in the air after the water has fallen back.
        for _ in 0..(size * 0.7) as usize {
            let velocity = self.scatter() * size * 0.5 + Vec3::Y * size * 0.6;
            self.add(Particle {
                position: position + Vec3::Y * size * 0.4,
                velocity,
                size: size * 0.5,
                growth: size * 0.35,
                color: FOAM,
                opacity: 0.32,
                drag: 1.3,
                weight: 0.8,
                life: 6.0,
                gradual: true,
                ..Default::default()
            });
        }
        self.surge(position, size * 0.6);
    }

    /// Water that the bow throws aside: a little all the time, and sheets of it
    /// when the ship digs into a wave.
    pub fn bow_spray(&mut self, ship: &Ship, dt: f32) {
        let speed = (ship.speed / 15.0).clamp(0.0, 1.3);
        let slam = (ship.bow_plunge / 2.5).clamp(0.0, 1.0);
        let strength = speed * (0.12 + 0.88 * slam);
        // Small boats throw up less, but it is just as many drops for them.
        let size = (ship.hull.length * 0.012).clamp(0.25, 2.2);
        let mut left = dt * 800.0 * strength * speed;
        let rotation = ship.world_rotation();
        while left > 0.0 && speed > 0.1 {
            if !self.random.chance(left) {
                break;
            }
            left -= 1.0;
            let side = if self.random.chance(0.5) { 1.0 } else { -1.0 };
            let back = self.range(0.36, 0.48);
            // The hull widens behind the stem.
            let half = ship.hull.beam * (0.5 - back) * 2.6 + size * 0.6;
            let local = Vec3::new(side * half, 0.0, -back * ship.hull.length);
            let mut position = ship.world_position() + rotation * local;
            position.y += ship.bow_depth.max(-1.0) * 0.8;
            let aside = rotation * Vec3::X * side;
            let fast = (1.5 + 8.0 * strength) * size.sqrt();
            let up = self.range(0.5, 1.3) * fast;
            let out = self.range(0.5, 1.2) * fast;
            let along = rotation * Vec3::NEG_Z * ship.speed * 0.45;
            let scatter = self.scatter() * fast * 0.2;
            let life = self.range(0.7, 1.7);
            self.add(Particle {
                position,
                velocity: aside * out + along + Vec3::Y * up + scatter,
                size: size * 0.8,
                growth: size * 2.2,
                stretch: (aside * out + Vec3::Y * up) * 0.06,
                color: FOAM,
                opacity: 0.05 + 0.14 * strength.min(1.0),
                drag: 0.5,
                weight: GRAVITY * 0.8,
                life,
                ..Default::default()
            });
        }
    }

    /// Spray that the rotor of a low helicopter blows away in all directions.
    /// `strength` goes up to 1.
    pub fn downwash(&mut self, position: Vec3, strength: f32, dt: f32) {
        let mut left = dt * 260.0 * strength;
        while left > 0.0 && self.random.chance(left) {
            left -= 1.0;
            let angle = self.range(0.0, std::f32::consts::TAU);
            let out = Vec3::new(angle.cos(), 0.0, angle.sin());
            let start = self.range(4.0, 9.0);
            let speed = self.range(5.0, 11.0);
            let up = self.range(0.3, 1.6);
            let life = self.range(0.7, 1.5);
            self.add(Particle {
                position: position.with_y(0.3) + out * start,
                velocity: out * speed + Vec3::Y * up,
                size: 1.2,
                growth: 2.2,
                stretch: out * speed * 0.05,
                color: FOAM,
                opacity: 0.22 * strength,
                drag: 0.9,
                weight: GRAVITY * 0.1,
                life,
                ..Default::default()
            });
        }
    }

    /// The white water behind the masts of a submarine at periscope depth.
    pub fn masts(&mut self, ship: &Ship, dt: f32) {
        if ship.speed > 1.0 && self.range(0.0, 1.0) < dt * ship.speed * 0.5 {
            let at = ship.position + ship.forward() * ship.hull.length * 0.33;
            self.bubbles(Vec3::new(at.x, 0.3, at.y));
        }
    }

    /// Where a torpedo passes.
    pub fn bubbles(&mut self, position: Vec3) {
        self.add(Particle {
            position,
            size: 2.0,
            growth: 0.25,
            color: FOAM,
            opacity: 0.45,
            life: 14.0,
            ..Default::default()
        });
    }

    /// Fire and smoke on a burning ship. Call it several times a second.
    pub fn fire(&mut self, position: Vec3, strength: f32) {
        let place = position + self.scatter() * Vec3::new(1.5, 0.3, 1.5) * strength;
        let life = self.range(18.0, 34.0);
        let shade = self.range(0.8, 2.2);
        self.add(Particle {
            position: place + Vec3::Y * 3.0 * strength,
            velocity: Vec3::Y * 7.0,
            size: 4.0 * strength,
            growth: 4.5 * strength,
            color: SOOT * shade,
            opacity: 0.8,
            heat: 0.45,
            cooling: 1.6,
            drag: 0.35,
            weight: -0.9,
            life,
            ..Default::default()
        });
        for _ in 0..3 {
            let place = position + self.scatter() * Vec3::new(2.0, 0.4, 2.0) * strength;
            let (up, heat) = (self.range(3.0, 7.0), self.range(1.0, 1.9));
            self.add(Particle {
                position: place,
                velocity: Vec3::Y * up,
                size: 2.4 * strength,
                growth: 1.5 * strength,
                stretch: Vec3::Y * 0.8 * strength,
                color: SOOT,
                opacity: 0.85,
                heat,
                cooling: 1.7,
                drag: 0.4,
                weight: -2.0,
                life: 1.5,
                ..Default::default()
            });
        }
    }

    /// A burst of CIWS rounds.
    pub fn tracer(&mut self, from: Vec3, to: Vec3, random: &mut Random) {
        let way = to - from;
        let forward = way.normalize_or_zero();
        self.add(Particle {
            shape: Shape::Glow,
            position: from + way * random.next(),
            velocity: forward * 1100.0,
            size: 0.35,
            stretch: forward * 9.0,
            heat: 1.3,
            life: 0.1,
            ..Default::default()
        });
    }
}

/// Must match `Particle` in effects.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    position: [f32; 3],
    size: f32,
    color: [f32; 3],
    opacity: f32,
    stretch: [f32; 3],
    heat: f32,
    shape: f32,
    seed: f32,
    /// Share of its life that is over.
    age: f32,
}

pub struct EffectsRenderer {
    pipeline: wgpu::RenderPipeline,
    billows: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    count: u32,
}

impl EffectsRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
        layouts: &Layouts,
    ) -> Self {
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x3
        ];
        let pipeline = shader::overlay_pipeline(
            device,
            "effects",
            shader_source!("lighting.wgsl", "scene_depth.wgsl", "effects.wgsl"),
            &[
                Some(&layouts.frame),
                Some(&layouts.lighting),
                Some(&layouts.scene_depth),
                Some(&layouts.material),
            ],
            &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Instance>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attributes,
            })],
            shader::blended(target_format),
        );
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("effects"),
            size: (MOST * size_of::<Instance>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let texture = sprites::billows(device, queue);
        let billows = shader::bind_group(
            device,
            "billows",
            &layouts.material,
            &[
                wgpu::BindingResource::TextureView(&texture.view),
                wgpu::BindingResource::Sampler(&texture.sampler),
            ],
        );
        Self {
            pipeline,
            billows,
            buffer,
            count: 0,
        }
    }

    pub fn prepare(&mut self, queue: &wgpu::Queue, effects: &Effects, camera: Vec3) {
        // The furthest first, so that closer ones cover them.
        let mut visible: Vec<(f32, &Particle)> = effects
            .particles
            .iter()
            .map(|p| (p.position.distance_squared(camera), p))
            .collect();
        visible.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let instances: Vec<Instance> = visible
            .into_iter()
            .map(|(_, p)| {
                let age = p.age / p.life;
                let redrawn = p.life < 0.1; // in every step
                let shown = if p.gradual { (age * 5.0).min(1.0) } else { 1.0 };
                let left = match p.shape {
                    _ if redrawn => 1.0,
                    Shape::Body => 1.0,
                    // Billows also dissolve, see the shader.
                    Shape::Puff => (1.0 - age).sqrt(),
                    Shape::Glow => 1.0 - age,
                };
                Instance {
                    position: p.position.to_array(),
                    size: p.size,
                    color: p.color.to_array(),
                    opacity: p.opacity * shown * left,
                    stretch: p.stretch.to_array(),
                    heat: p.heat,
                    shape: p.shape as u32 as f32,
                    seed: p.seed,
                    age: if redrawn { 0.0 } else { age },
                }
            })
            .collect();
        self.count = instances.len() as u32;
        queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&instances));
    }

    /// Draw after the water, with the same bind groups.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(3, &self.billows, &[]);
            pass.set_vertex_buffer(0, self.buffer.slice(..));
            pass.draw(0..6, 0..self.count);
        }
    }
}
