//! Smoke, fire, spray and tracers: small clouds and lights with a little physics
//! each. The wind carries them off and tears them apart. How they are drawn is in
//! `effects_renderer.rs`. Only the rings on the water that explosions leave
//! behind matter to the ships.

use glam::{Vec2, Vec3};

use crate::combat::random::Random;
use crate::noises::{Kind, Noise};
use crate::ship::Ship;
use crate::waves::{MOST_RIPPLES, Ripple, Sea};
use crate::wind;

/// More than this are never shown at once.
pub const MOST: usize = 24_000;
/// Noises that nobody has listened to yet. In tests nobody ever does.
const MOST_NOISES: usize = 128;
/// Seconds of battle after which they are moved, if not sooner.
const LONGEST_STEP: f32 = 0.1;
/// How quickly smoke mixes with the air around it: metres per second that a puff
/// grows, without wind and for each metre per second of it.
const MIXING: f32 = 0.35;
const MIXING_IN_WIND: f32 = 0.055;
/// How much thinner a puff gets as it grows. 2 would keep all of the smoke, but
/// it also leaves through the sides.
const THINNING: f32 = 1.7;
/// Eddies: metres from one to the next, and how fast the air turns in them as a
/// share of the wind. Puffs close together are moved alike, so trails bend.
const EDDIES: [[f32; 2]; 3] = [[260.0, 0.16], [85.0, 0.13], [24.0, 0.09]];
/// Metres around the camera in which the wind tears spray off the waves, and
/// metres per second from which it does.
const SPINDRIFT: f32 = 190.0;
const SPINDRIFT_FROM: f32 = 11.0;
/// Puffs that each crest sheds at a time.
const SHEET: usize = 5;
const GRAVITY: f32 = 9.81;

// Colours without light on them. Fire gets its colour from its heat.
const SMOKE: Vec3 = Vec3::new(0.86, 0.86, 0.87);
const DUST: Vec3 = Vec3::new(0.42, 0.40, 0.38);
const SOOT: Vec3 = Vec3::new(0.055, 0.052, 0.05);
const METAL: Vec3 = Vec3::new(0.35, 0.37, 0.39);
const CHAFF: Vec3 = Vec3::new(0.9, 0.92, 0.95);
const FOAM: Vec3 = Vec3::new(0.88, 0.93, 0.96);

/// Must match the constants in sprites.wgsl.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// A small cloud.
    Puff = 0,
    /// A soft spot or streak of light.
    Glow = 1,
    /// Something solid, longer than it is wide.
    Body = 2,
    /// A lamp. It is never smaller than a pixel or two.
    Lamp = 3,
}

#[derive(Clone, Copy)]
pub struct Particle {
    pub shape: Shape,
    pub position: Vec3,
    pub velocity: Vec3,
    /// Metres across, and how many it gains each second at first.
    pub size: f32,
    /// Its size at the start. Filled in by `add`.
    pub first_size: f32,
    pub growth: f32,
    /// Half of how much longer it is than wide, and in which direction.
    pub stretch: Vec3,
    pub color: Vec3,
    pub opacity: f32,
    /// How much more smoke there is in it than it takes to look like that. It stays
    /// thick for longer while it spreads.
    pub dense: f32,
    /// How brightly it lights up what is around it, one metre away. This also
    /// depends on the heat.
    pub shine: f32,
    /// 1 burns brightly, 0 is lit by the sun like everything else.
    pub heat: f32,
    /// Share of the heat that is lost each second.
    pub cooling: f32,
    /// How much the air slows it down, each second.
    pub drag: f32,
    /// Metres per second squared, downwards. Hot smoke rises, until it has mixed
    /// with cold air.
    pub weight: f32,
    pub age: f32,
    pub life: f32,
    /// Appears slowly instead of at once.
    pub gradual: bool,
    /// Between 0 and 1. Makes it look different from others.
    pub seed: f32,
}

impl Default for Particle {
    fn default() -> Self {
        Self {
            shape: Shape::Puff,
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            size: 1.0,
            first_size: 1.0,
            growth: 0.0,
            stretch: Vec3::ZERO,
            color: SMOKE,
            opacity: 1.0,
            dense: 4.0,
            shine: 0.0,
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

impl Particle {
    /// How much light it blocks right through the middle: 1 leaves a third.
    pub fn thickness(&self) -> f32 {
        let all = -(1.0 - self.opacity.min(0.97)).ln() * self.dense;
        let age = self.age / self.life;
        let shown = if self.gradual {
            (age * 5.0).min(1.0)
        } else {
            1.0
        };
        let spread = (self.first_size / self.size).min(1.0).powf(THINNING);
        all * spread * shown * (1.0 - age * age)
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
    /// What has made a noise since somebody last listened.
    pub noises: Vec<Noise>,
    /// Ten metres above the sea, in metres per second.
    pub wind: Vec2,
    /// Share of the spray that the graphics settings allow.
    pub spray: f32,
    time: f32,
    /// Seconds that haven't been worked out yet.
    waiting: f32,
    random: Random,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            particles: Vec::new(),
            ripples: Vec::new(),
            noises: Vec::new(),
            wind: Vec2::ZERO,
            spray: 1.0,
            time: 0.0,
            waiting: 0.0,
            random: Random::new(77),
        }
    }
}

impl Effects {
    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }

    /// Something can be heard. A strength of 1 is usual.
    pub fn noise(&mut self, kind: Kind, position: Vec3, strength: f32) {
        if self.noises.len() < MOST_NOISES {
            self.noises.push(Noise {
                kind,
                position,
                strength,
            });
        }
    }

    /// Smoke doesn't need the short steps of the battle, and there is a lot of it.
    pub fn update(&mut self, dt: f32) {
        self.waiting += dt;
        if self.waiting > LONGEST_STEP {
            self.catch_up();
        }
    }

    /// Before it is drawn.
    pub fn catch_up(&mut self) {
        let dt = std::mem::take(&mut self.waiting);
        self.time += dt;
        for ripple in &mut self.ripples {
            ripple.age += dt;
        }
        self.ripples.retain(|ripple| !ripple.is_over());
        let (wind, time) = (self.wind, self.time);
        let mixing = MIXING + MIXING_IN_WIND * wind.length();
        self.particles.retain_mut(|p| {
            p.age += dt;
            let mixed = (p.first_size / p.size).min(1.0);
            let weight = if p.weight < 0.0 {
                p.weight * mixed.sqrt()
            } else {
                p.weight
            };
            p.velocity.y -= weight * dt;
            if p.drag > 0.0 {
                // Large clouds keep their speed for longer.
                let kept = (-p.drag * (0.3 + 0.7 * mixed) * dt).exp();
                let stronger = wind::stronger_at(p.position.y);
                let around = Vec3::new(wind.x, 0.0, wind.y) * stronger;
                p.velocity = around + (p.velocity - around) * kept;
                p.position += eddies(p.position, time, around.length()) * dt;
                // What is slowed down stops spreading too, until only the eddies
                // tear at it.
                p.growth *= 0.12 + 0.88 * kept.powf(0.4);
                p.growth = p.growth.max(mixing * (0.7 + 0.6 * p.seed));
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
            self.particles.push(Particle {
                seed,
                first_size: particle.size,
                ..particle
            });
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
            life: 10.0 + 16.0 * strength,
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
                    shine: 1500.0,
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
        self.noise(Kind::Ciws, from, 1.0);
        // The exhaust shoots out backwards, but the air soon stops it.
        let velocity = self.scatter() * 2.2 - forward * 9.0;
        let life = self.range(38.0, 65.0);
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
        self.noise(Kind::MissileLaunch, position, 1.0);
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
            let (size, life) = (self.range(2.5, 5.0), self.range(24.0, 42.0));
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
                life: 20.0,
                opacity: 0.8,
                ..Default::default()
            });
        }
    }

    fn flash(&mut self, position: Vec3, size: f32, life: f32) {
        let shine = 16.0 * size * size;
        for (size, heat, opacity, shine) in [(size, 1.0, 0.55, shine), (size * 0.45, 2.5, 1.0, 0.0)]
        {
            self.add(Particle {
                shape: Shape::Glow,
                position,
                size,
                growth: size * 0.8,
                heat,
                cooling: 1.5 / life,
                opacity,
                shine,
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
            dense: 1.0,
            opacity: 0.12 + 0.2 * strength,
            life: 26.0,
            gradual: true,
            ..Default::default()
        });
    }

    /// Decoys fired from a ship that open at `bloom`.
    pub fn decoys(&mut self, from: Vec3, bloom: Vec3, chaff: bool, flares: bool) {
        self.noise(Kind::Decoys, from, 1.0);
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
                    dense: 1.0,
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
                    shine: 60.0,
                    weight: 3.5,
                    life: 7.0,
                    ..Default::default()
                });
            }
        }
    }

    /// Chaff and flares that a helicopter leaves behind.
    pub fn aircraft_decoys(&mut self, at: Vec3, velocity: Vec3, chaff: bool, flares: bool) {
        self.noise(Kind::Decoys, at, 0.7);
        if chaff {
            for _ in 0..5 {
                let velocity = velocity * 0.15 + self.scatter() * 4.0;
                self.add(Particle {
                    position: at,
                    velocity,
                    size: 2.5,
                    growth: 2.5,
                    color: CHAFF,
                    dense: 1.0,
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
                    shine: 60.0,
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
        let is_small = warhead < 1.0;
        self.noise(Kind::Gun, position, if is_small { 0.3 } else { 1.0 });
        self.add(Particle {
            shape: Shape::Glow,
            position: position + forward * size,
            size,
            stretch: forward * size,
            heat: 1.6,
            shine: 25.0 * size * size,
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
        self.noise(Kind::Explosion, position, (size / 20.0).sqrt().min(1.4));
        self.flash(position, size * 3.2, 0.28);
        // Everything flies off quickly, but the air stops it within a second.
        // The burning gas rolls upwards while it cools down to black smoke.
        // Some of it shoots far up and leaves a column, the rest stays low.
        let billows = ((size * 2.2) as usize).clamp(5, 56);
        for i in 0..billows {
            let out = self.scatter().normalize_or(Vec3::Y) * self.random.next().sqrt();
            let rise = (i as f32 / billows as f32).powi(2);
            let hot = i % 5 != 4;
            let (heat, cooling) = if hot {
                (self.range(1.2, 2.4), self.range(1.3, 2.6))
            } else {
                (0.25, 3.0)
            };
            let life = self.range(16.0, 38.0) + size * 0.45;
            let shade = self.range(0.7, 1.6) + (1.0 - rise) * self.range(0.0, 1.8);
            let fast = self.range(1.6, 3.4) * (1.0 - rise * 0.6);
            let up = size * (0.3 + rise * self.range(2.6, 5.0));
            let lift = self.range(1.0, 2.0) + rise * size.sqrt() * self.range(1.2, 2.8);
            let wide = self.range(0.26, 0.6);
            self.add(Particle {
                position: position + out * size * 0.25,
                velocity: out * size * fast + Vec3::Y * up,
                size: size * wide,
                growth: size * wide * 1.9,
                color: SOOT * shade,
                opacity: 0.85,
                heat,
                cooling,
                shine: if i == 0 { 12.0 * size * size } else { 0.0 },
                drag: 3.2 - rise,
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
                dense: 1.4,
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
        self.noise(Kind::Splash, position, (size / 14.0).sqrt().min(1.4));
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
                dense: 1.4,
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
                dense: 1.4,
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
        let mut left = dt * 800.0 * strength * speed * self.spray;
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
                dense: 1.4,
                opacity: 0.07 + 0.25 * strength.min(1.0),
                drag: 0.5,
                weight: GRAVITY * 0.8,
                life,
                ..Default::default()
            });
        }
    }

    /// Spray that a strong wind tears off the crests around the camera, and drives
    /// along above the sea.
    pub fn spindrift(&mut self, camera: Vec3, sea: &Sea, dt: f32) {
        let speed = self.wind.length();
        let strength = ((speed - SPINDRIFT_FROM) / 12.0).clamp(0.0, 1.0);
        if strength <= 0.0 || camera.y > 200.0 || camera.y < 0.0 {
            return;
        }
        let along = self.wind / speed;
        let mut left = dt * 1500.0 * strength * self.spray;
        while left > 0.0 && self.random.chance(left) {
            left -= 1.0;
            let aside = Vec2::new(self.random.spread(), self.random.spread()) * SPINDRIFT;
            let place = Vec2::new(camera.x, camera.z) + aside - along * 30.0;
            let height = sea.height(place, 1.0);
            // Only where the water rises to a crest.
            if height < sea.wave_height * 0.22 {
                continue;
            }
            // A sheet of it, as wide as the crest.
            let ahead = along * speed * 0.75;
            let width = sea.wave_length * 0.05;
            for _ in 0..SHEET {
                let place = place + along.perp() * self.random.spread() * width;
                let (size, life) = (self.range(0.3, 0.8), self.range(0.9, 2.6));
                let lift = self.range(0.5, 2.6);
                let gust = self.range(0.7, 1.2);
                self.add(Particle {
                    position: Vec3::new(place.x, sea.height(place, 1.0) + 0.1, place.y),
                    velocity: Vec3::new(ahead.x * gust, lift, ahead.y * gust),
                    size,
                    growth: 2.4,
                    stretch: Vec3::new(along.x, 0.05, along.y) * size * 4.5,
                    color: FOAM,
                    dense: 1.8,
                    opacity: 0.2 + 0.25 * strength,
                    gradual: true,
                    drag: 1.4,
                    weight: 2.2,
                    life,
                    ..Default::default()
                });
            }
        }
    }

    /// Spray that the rotor of a low helicopter blows away in all directions.
    /// `strength` goes up to 1.
    pub fn downwash(&mut self, position: Vec3, strength: f32, dt: f32) {
        let mut left = dt * 260.0 * strength * self.spray;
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
                dense: 1.4,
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
            dense: 1.4,
            opacity: 0.45,
            life: 14.0,
            ..Default::default()
        });
    }

    /// Fire and smoke on a burning ship. Call it several times a second.
    pub fn fire(&mut self, position: Vec3, strength: f32) {
        let place = position + self.scatter() * Vec3::new(1.5, 0.3, 1.5) * strength;
        let life = self.range(50.0, 90.0);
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
        for i in 0..3 {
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
                shine: if i == 0 { 22.0 * strength } else { 0.0 },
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

/// How the air moves aside here, on top of the wind.
fn eddies(at: Vec3, time: f32, wind: f32) -> Vec3 {
    let mut total = Vec3::ZERO;
    for (i, [size, share]) in EDDIES.into_iter().enumerate() {
        let p = at * (std::f32::consts::TAU / size) + i as f32 * 2.4;
        let t = time * (1.2 + wind) * share * 6.0 / size;
        // Each part depends on the other two directions, so nothing piles up.
        total += Vec3::new(
            (p.z + t * 1.3).sin() + (p.y * 1.7 - t).cos(),
            0.7 * ((p.x - t).sin() + (p.z * 1.3 + t * 0.7).cos()),
            (p.x * 1.1 + t).cos() + (p.y * 1.9 + t * 1.1).sin(),
        ) * share;
    }
    total * (0.6 + wind * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_drifts_with_the_wind_and_thins_out() {
        let mut effects = Effects {
            wind: Vec2::new(8.0, 0.0),
            ..Default::default()
        };
        for i in 0..20 {
            let from = Vec3::new(0.0, 40.0, i as f32 * 10.0);
            effects.trail(from, from + Vec3::Z * 10.0);
        }
        let state = |effects: &Effects| {
            let puffs = effects.particles();
            let count = puffs.len() as f32;
            let place = puffs.iter().map(|p| p.position).sum::<Vec3>() / count;
            let thickness = puffs.iter().map(Particle::thickness).sum::<f32>() / count;
            (place, thickness)
        };
        for _ in 0..60 {
            effects.update(1.0 / 30.0);
        }
        let (early, thick) = state(&effects);
        assert!(thick > 0.25, "still dense: {thick}");
        for _ in 0..840 {
            effects.update(1.0 / 30.0);
        }
        let (late, thin) = state(&effects);
        let drift = (late.x - early.x) / 28.0;
        assert!((7.0..12.0).contains(&drift), "{drift}");
        assert!(thin < thick * 0.25, "{thin}");
        // Not all alike: the trail bends.
        let aside = effects.particles().iter().map(|p| p.position.x - late.x);
        assert!(aside.fold(0.0_f32, |most, x| most.max(x.abs())) > 5.0);
    }
}
