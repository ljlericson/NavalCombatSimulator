//! Lights at night: the lamps that ships and aircraft carry, as the rules of the
//! sea and the air demand them, and what fires, flares and explosions throw on
//! everything near them.
//!
//! Enemy warships sail without lights. Civilian ships all show the same ones, so
//! nothing gives away a raider.

use glam::{Quat, Vec3};

use crate::data::{GroupRole, Side};
use crate::effects::{Particle, Shape};
use crate::effects_renderer::Sprite;
use crate::environment::Environment;
use crate::scene::{Object, Scene};
use crate::shader::{LampUniform, MOST_LAMPS};

const WHITE: Vec3 = Vec3::new(1.0, 0.93, 0.80);
const RED: Vec3 = Vec3::new(1.0, 0.07, 0.04);
const GREEN: Vec3 = Vec3::new(0.05, 1.0, 0.32);
const WARM: Vec3 = Vec3::new(1.0, 0.74, 0.44);

/// Metres from the camera at which lamps are too faint to light up a deck.
const DECK_RANGE: f32 = 2200.0;
/// How far away lamps can be seen at all.
const LAMP_RANGE: f32 = 26_000.0;
/// Light at a distance of one metre from a lamp above a deck.
const DECK_LIGHT: f32 = 34.0;
/// Seconds between the flashes of an aircraft.
const FLASHES: f32 = 1.1;

/// When a lamp is on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Rhythm {
    Steady,
    /// A short flash now and then.
    Flash,
    /// On and off, like the red light on the back of an aircraft.
    Beacon,
}

/// One lamp, in the space of a ship or aircraft that points north.
#[derive(Clone, Copy, Debug)]
struct Lamp {
    place: Vec3,
    color: Vec3,
    /// The middle of the directions from which it can be seen, clockwise from
    /// ahead, and how far they reach to each side. In degrees.
    sector: Option<(f32, f32)>,
    rhythm: Rhythm,
    /// Lights up what is around it.
    deck: bool,
}

/// All lamps of a ship or aircraft.
#[derive(Clone, Debug, Default)]
pub struct Lamps(Vec<Lamp>);

const fn lamp(place: Vec3, color: Vec3, sector: Option<(f32, f32)>) -> Lamp {
    Lamp {
        place,
        color,
        sector,
        rhythm: Rhythm::Steady,
        deck: false,
    }
}

/// Where the surface of a model is, once it points north.
fn surface(object: &Object) -> Vec<Vec3> {
    let transform = object.transform();
    let outline = object.model.outline.iter();
    outline.map(|p| transform.transform_point3(*p)).collect()
}

fn highest<'a>(points: impl Iterator<Item = &'a Vec3>) -> Option<Vec3> {
    points.copied().max_by(|a, b| a.y.total_cmp(&b.y))
}

impl Lamps {
    /// Finds good places on the model of a ship: `object` as in `Contents::ships`.
    /// Some models have loose parts that float beside the ship, further out than
    /// its `beam` in metres.
    pub fn of_ship(object: &Object, beam: f32) -> Self {
        let points = surface(object).into_iter();
        let points: Vec<Vec3> = points
            .filter(|p| p.y > 0.5 && p.x.abs() < beam * 0.75)
            .collect();
        let Some(top) = highest(points.iter()) else {
            return Self::default();
        };
        let (bow, stern) = points.iter().fold((f32::MAX, f32::MIN), |(bow, stern), p| {
            (bow.min(p.z), stern.max(p.z))
        });
        let length = stern - bow;
        let mut lamps = vec![lamp(top + Vec3::Y * 0.4, WHITE, Some((0.0, 112.5)))];
        // The second mast of a long ship.
        let behind = points
            .iter()
            .filter(|p| p.z > top.z + length * 0.16 && p.z < stern - length * 0.08);
        if let Some(second) = highest(behind).filter(|_| length > 50.0) {
            lamps.push(lamp(second + Vec3::Y * 0.4, WHITE, Some((0.0, 112.5))));
        }
        // The bridge is where the superstructure is wide and high.
        let level = top.y * 0.42;
        let bridge = |side: f32| {
            let near = points.iter().filter(|p| {
                (p.y - level).abs() < top.y * 0.12 && (p.z - top.z).abs() < length * 0.2
            });
            near.copied()
                .max_by(|a, b| (a.x * side).total_cmp(&(b.x * side)))
        };
        for (side, color) in [(-1.0, RED), (1.0, GREEN)] {
            if let Some(wing) = bridge(side) {
                let place = wing + Vec3::new(side * 0.3, 0.3, 0.0);
                lamps.push(lamp(place, color, Some((side * 56.25, 56.25))));
            }
        }
        let last = points.iter().filter(|p| p.z > stern - length * 0.02);
        if let Some(last) = highest(last) {
            let place = Vec3::new(0.0, last.y + 0.5, last.z);
            lamps.push(lamp(place, WHITE, Some((180.0, 67.5))));
        }
        // Lamps on the superstructure shine down on the deck.
        for share in [0.24, 0.4, 0.58, 0.76] {
            let z = bow + length * share;
            let near = points.iter().filter(|p| {
                (p.z - z).abs() < length * 0.05 && p.y < top.y * 0.6 && p.x.abs() < length * 0.05
            });
            if let Some(near) = highest(near) {
                lamps.push(Lamp {
                    deck: true,
                    ..lamp(near.with_x(0.0) + Vec3::Y * 1.6, WARM, None)
                });
            }
        }
        Self(lamps)
    }

    /// The same for the body of an aircraft.
    pub fn of_aircraft(object: &Object) -> Self {
        let points = surface(object);
        let most = |way: Vec3| {
            let points = points.iter().copied();
            points.max_by(|a, b| a.dot(way).total_cmp(&b.dot(way)))
        };
        let ends = [Vec3::NEG_X, Vec3::X, Vec3::Z, Vec3::Y, Vec3::NEG_Y].map(most);
        let [
            Some(port),
            Some(starboard),
            Some(tail),
            Some(top),
            Some(belly),
        ] = ends
        else {
            return Self::default();
        };
        let flash = |place, color, rhythm| Lamp {
            rhythm,
            ..lamp(place, color, None)
        };
        Self(vec![
            lamp(port, RED, Some((-55.0, 55.0))),
            lamp(starboard, GREEN, Some((55.0, 55.0))),
            lamp(tail, WHITE, Some((180.0, 70.0))),
            flash(port, WHITE, Rhythm::Flash),
            flash(starboard, WHITE, Rhythm::Flash),
            flash(top + Vec3::Y * 0.1, RED, Rhythm::Beacon),
            flash(belly - Vec3::Y * 0.1, RED, Rhythm::Beacon),
        ])
    }

    /// Add the lamps of one that is here to what is drawn. `offset` keeps two of
    /// them from flashing together.
    fn show(
        &self,
        (position, rotation): (Vec3, Quat),
        scene: &Scene,
        strength: f32,
        offset: f32,
        out: &mut Lights,
    ) {
        let camera = scene.camera.position;
        let distance = position.distance(camera);
        if distance > LAMP_RANGE {
            return;
        }
        let time = scene.environment.time + offset;
        for lamp in &self.0 {
            let place = position + rotation * lamp.place;
            let view = rotation.inverse() * (camera - place);
            if let Some((middle, reach)) = lamp.sector {
                let from = view.x.atan2(-view.z).to_degrees();
                let off = (from - middle + 540.0).rem_euclid(360.0) - 180.0;
                if off.abs() > reach {
                    continue;
                }
            }
            let phase = (time / FLASHES).fract();
            let (on, size) = match lamp.rhythm {
                Rhythm::Steady => (1.0, 1.1),
                Rhythm::Flash if phase < 0.07 => (6.0, 2.2),
                Rhythm::Flash => continue,
                Rhythm::Beacon => ((phase * std::f32::consts::TAU).sin().max(0.0), 1.4),
            };
            // Lamps are far brighter than the paint around them.
            let bright = if lamp.deck { 5.0 } else { 9.0 };
            let faint = 1.0 / (1.0 + (distance / 9000.0).powi(2));
            out.sprites.push(Sprite {
                position: place.to_array(),
                size,
                color: (lamp.color * bright * on * out.glow * faint).to_array(),
                opacity: strength,
                stretch: [0.0; 3],
                heat: 0.0,
                shape: Shape::Lamp as u32 as f32,
            });
            if lamp.deck && distance < DECK_RANGE {
                out.shine(place, lamp.color * DECK_LIGHT * strength, 45.0, camera);
            }
        }
    }
}

/// Everything that shines at this moment.
pub struct Lights {
    pub sprites: Vec<Sprite>,
    /// By how much they matter to what the camera sees.
    lamps: Vec<(f32, LampUniform)>,
    /// How bright artificial light is, compared to a day.
    glow: f32,
}

impl Lights {
    /// What the player may see of it.
    pub fn now(scene: &Scene) -> Self {
        let environment = &scene.environment;
        let mut lights = Self {
            sprites: Vec::new(),
            lamps: Vec::new(),
            glow: glow(environment),
        };
        let camera = scene.camera.position;
        for particle in scene.battle.effects.particles() {
            if particle.shine > 0.0 && particle.heat > 0.05 {
                let place = particle.position.with_y(particle.position.y.max(1.0));
                let power = burning(particle);
                let reach = (power.max_element().sqrt() * 9.0).clamp(20.0, 2600.0);
                lights.shine(place, power, reach, camera);
            }
        }
        let strength = lamps_on(environment);
        let ships = if strength > 0.0 {
            scene.fleet.ships.len()
        } else {
            0
        };
        for index in 0..ships {
            let ship = &scene.fleet.ships[index];
            let is_dark = scene.has_fog()
                && scene.fleet.side_of(index) == Some(Side::Enemy)
                && scene.fleet.role_of(index) == Some(GroupRole::Naval);
            if is_dark || ship.is_submerged() || ship.damage.is_lost() {
                continue;
            }
            let place = (ship.world_position(), ship.world_rotation());
            let offset = index as f32 * 0.37;
            scene
                .ship_lamps(index)
                .show(place, scene, strength, offset, &mut lights);
        }
        for (number, (lamps, place, side)) in scene.flying().enumerate() {
            // The same as for ships.
            if scene.has_fog() && side == Some(Side::Enemy) {
                continue;
            }
            let strength = strength.max(0.12);
            lamps.show(place, scene, strength, number as f32 * 0.43, &mut lights);
        }
        lights
    }

    fn shine(&mut self, position: Vec3, power: Vec3, reach: f32, camera: Vec3) {
        let distance = (position.distance(camera) - reach).max(0.0);
        let matters = power.max_element() / (distance * distance + 400.0);
        self.lamps.push((
            matters,
            LampUniform {
                position: position.to_array(),
                reach,
                color: (power * self.glow).to_array(),
                unused: 0.0,
            },
        ));
    }

    /// The ones that matter most.
    pub fn nearby(&mut self, most: usize) -> &[(f32, LampUniform)] {
        self.lamps.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.lamps.truncate(most.min(MOST_LAMPS));
        &self.lamps
    }
}

/// How bright fire and lamps are compared to a day. Eyes that are used to the
/// dark see them better, but not as much as everything else.
pub fn glow(environment: &Environment) -> f32 {
    environment.light().exposure.powf(-0.62)
}

/// Lamps are switched on at dusk, and in bad weather. From 0 to 1.
fn lamps_on(environment: &Environment) -> f32 {
    let dusk = ((7.0 - environment.sun_elevation()) / 6.0).clamp(0.0, 1.0);
    let murky = ((12_000.0 - environment.haze()) / 7000.0).clamp(0.0, 0.8);
    dusk.max(murky)
}

/// The light of something hot, one metre away: the same colours as `fire_color`
/// in the shaders.
fn burning(particle: &Particle) -> Vec3 {
    let heat = particle.heat.min(1.6);
    let color = Vec3::new(1.0, 0.52 * heat.powf(0.4), 0.16 * heat * heat);
    let left = 1.0 - particle.age / particle.life;
    color * particle.shine * heat * heat * left.max(0.0)
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::model::Model;

    /// A box as a hull, a smaller one as superstructure, and a mast.
    fn vessel() -> Object {
        let mut outline = Vec::new();
        for step in 0..=60 {
            let z = -60.0 + step as f32 * 2.0;
            for x in [-8.0, 0.0, 8.0] {
                outline.push(Vec3::new(x, 6.0, z));
            }
            if z.abs() < 20.0 {
                outline.push(Vec3::new(-7.0, 13.0, z));
                outline.push(Vec3::new(7.0, 13.0, z));
            }
        }
        outline.push(Vec3::new(0.0, 32.0, -5.0));
        let mut model = Model::empty();
        model.outline = outline;
        Object {
            model: Rc::new(model),
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: 1.0,
        }
    }

    #[test]
    fn ships_carry_the_lamps_that_the_rules_demand() {
        let lamps = Lamps::of_ship(&vessel(), 20.0).0;
        let find = |color: Vec3| lamps.iter().filter(move |lamp| lamp.color == color);
        let red: Vec<_> = find(RED).collect();
        let green: Vec<_> = find(GREEN).collect();
        assert!(
            red.len() == 1 && red[0].place.x < -6.0,
            "red is on the left"
        );
        assert!(green.len() == 1 && green[0].place.x > 6.0);
        assert!(find(WHITE).any(|lamp| lamp.place.y > 32.0), "on the mast");
        assert!(find(WHITE).any(|lamp| lamp.place.z > 58.0), "at the stern");
        assert!(lamps.iter().any(|lamp| lamp.deck));
    }
}
