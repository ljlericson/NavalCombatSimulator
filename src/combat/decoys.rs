//! Chaff, flares and noisemakers. Decoys are the last chance against a missile that got
//! through: like CIWS, ships fire them by themselves. Chaff screens are ordered,
//! and hang between the group and the enemy: no radar sees through one, from
//! either side, which gives a group the time to get away.

use std::f32::consts::PI;
use std::rc::Rc;

use glam::{Vec2, Vec3};

use crate::combat::projectiles::Projectiles;
use crate::combat::radar;
use crate::combat::random::Random;
use crate::combat::sensors::Picture;
use crate::combat::weapons::{Munition, Role, Seeker};
use crate::data::Side;
use crate::effects::Effects;
use crate::fleet::Fleet;

/// Seconds between salvos of decoys from one ship.
const SALVO_INTERVAL: f32 = 10.0;
/// The same for noisemakers against torpedoes, which take longer to work.
const NOISE_INTERVAL: f32 = 40.0;
/// Rounds of chaff and of flares in each salvo.
const SALVO: u32 = 2;
/// Metres from the ship at which decoys bloom.
const DECOY_DISTANCE: f32 = 220.0;

/// Seconds that a screen hangs in the air.
const SCREEN_LIFE: f32 = 600.0;
/// Metres that each cloud of a screen reaches from its middle when it has
/// spread, and how many seconds that takes.
const CLOUD_RADIUS: f32 = 330.0;
const SPREAD_TIME: f32 = 15.0;
/// Metres from one cloud to the next. They overlap, so that there are no gaps.
const CLOUD_SPACING: f32 = 450.0;
/// Metres by which a screen is wider than the group on each side.
const MARGIN: f32 = 900.0;
const MOST_CLOUDS: u32 = 14;
const CLOUD_HEIGHT: f32 = 90.0;
/// Metres at which radars and lookouts notice the clouds of the other side.
const CHAFF_ECHO: f32 = 45_000.0;
const CHAFF_IN_SIGHT: f32 = 12_000.0;

/// A piece of a screen.
pub struct Cloud {
    pub position: Vec2,
    pub side: Side,
    /// Seconds since it was fired, less than 0 while the rocket is under way.
    age: f32,
}

#[derive(Default)]
pub struct Decoys {
    pub clouds: Vec<Cloud>,
    /// Seconds until each ship can fire decoys again.
    reload: Vec<f32>,
    noise_reload: Vec<f32>,
}

impl Cloud {
    pub fn radius(&self) -> f32 {
        CLOUD_RADIUS * (self.age / SPREAD_TIME).clamp(0.0, 1.0)
    }

    /// Share of its life that is left.
    pub fn strength(&self) -> f32 {
        1.0 - self.age.max(0.0) / SCREEN_LIFE
    }
}

impl Decoys {
    /// Is there a screen between these places? Radar can't see through it.
    pub fn blocks(&self, from: Vec2, to: Vec2) -> bool {
        let way = to - from;
        self.clouds.iter().any(|cloud| {
            let along = (cloud.position - from).dot(way) / way.length_squared().max(1.0);
            let nearest = from + way * along.clamp(0.0, 1.0);
            nearest.distance(cloud.position) < cloud.radius()
        })
    }

    /// The clouds that a side knows about: its own, and those that one of its
    /// radars or lookouts can make out. Nothing echoes as well as chaff.
    pub fn known_to(&self, side: Side, fleet: &Fleet) -> impl Iterator<Item = &Cloud> {
        let observers: Vec<(Vec2, bool)> = (0..fleet.ships.len())
            .filter(|&ship| fleet.side_of(ship) == Some(side))
            .map(|ship| (fleet.ships[ship].position, fleet.radar_on(ship)))
            .collect();
        self.clouds.iter().filter(move |cloud| {
            let seen = |(from, radar): &(Vec2, bool)| {
                let range = if *radar { CHAFF_ECHO } else { CHAFF_IN_SIGHT };
                from.distance(cloud.position) < range
            };
            cloud.side == side || observers.iter().any(seen)
        })
    }

    /// Returns what to tell each side.
    pub fn update(
        &mut self,
        dt: f32,
        fleet: &mut Fleet,
        pictures: &[Picture; 2],
        projectiles: &mut Projectiles,
        effects: &mut Effects,
        random: &mut Random,
    ) -> Vec<(Side, String)> {
        let mut reports = Vec::new();
        self.clouds.retain_mut(|cloud| {
            cloud.age += dt;
            if cloud.age > 0.0 && random.chance(dt * 0.8) {
                let stray = Vec2::new(random.spread(), random.spread()) * cloud.radius() * 0.7;
                let at = cloud.position + stray;
                let height = CLOUD_HEIGHT * random.range(0.4, 1.4);
                effects.chaff(Vec3::new(at.x, height, at.y), cloud.strength());
            }
            cloud.age < SCREEN_LIFE
        });
        for group in 0..fleet.groups.len() {
            if std::mem::take(&mut fleet.groups[group].screen) {
                let side = fleet.groups[group].side;
                let picture = &pictures[side as usize];
                let text = self.lay_screen(fleet, group, picture, projectiles, effects);
                let name = &fleet.groups[group].name;
                reports.push((side, format!("{name}: {text}")));
            }
        }
        self.last_chance(dt, fleet, projectiles, effects, random, &mut reports);
        reports
    }

    /// Every ship that a missile has locked on to tries to lead it astray.
    fn last_chance(
        &mut self,
        dt: f32,
        fleet: &mut Fleet,
        projectiles: &mut Projectiles,
        effects: &mut Effects,
        random: &mut Random,
        reports: &mut Vec<(Side, String)>,
    ) {
        self.reload.resize(fleet.ships.len(), 0.0);
        self.noise_reload.resize(fleet.ships.len(), 0.0);
        for reload in self.reload.iter_mut().chain(&mut self.noise_reload) {
            *reload = (*reload - dt).max(0.0);
        }
        // Ships under attack, each of them once.
        let mut attacked: Vec<usize> = projectiles.flying.iter().filter_map(|p| p.prey()).collect();
        attacked.sort_unstable();
        attacked.dedup();
        for index in attacked {
            let Some(side) = fleet.side_of(index) else {
                continue;
            };
            self.mislead_torpedoes(index, side, fleet, projectiles, effects, random, reports);
            let ship = &mut fleet.ships[index];
            if self.reload[index] > 0.0 || ship.damage.is_lost() {
                continue;
            }
            let place = ship.position;
            // The range of the decoys says how close a missile has to be.
            let stores = ship.equipment.stores();
            let range = stores
                .iter()
                .filter(|(munition, _)| munition.role == Role::Decoy)
                .filter(|(munition, _)| munition.seeker != Seeker::Sound)
                .map(|(munition, _)| munition.range)
                .fold(0.0, f32::max);
            let mut incoming: Vec<_> = projectiles
                .flying
                .iter_mut()
                .filter(|p| !p.is_torpedo() && p.prey() == Some(index) && p.is_noticed_by(side))
                .filter(|p| p.flat().distance(place) < range)
                .collect();
            let Some(first) = incoming.first() else {
                continue;
            };
            let from = first.flat();

            let equipment = &mut ship.equipment;
            let mut fire = |seeker| {
                let fired = equipment.take(Role::Decoy, seeker, SALVO);
                fired.map_or(0.0, |(munition, _)| munition.hit_chance)
            };
            let (chaff, flares) = (fire(Seeker::Radar), fire(Seeker::Infrared));
            self.reload[index] = SALVO_INTERVAL;

            // Off to the side that is further from the line of attack.
            let way = (place - from).normalize_or(Vec2::X);
            let aside = way.perp();
            let aside = if aside.dot(ship.forward()) > 0.0 {
                -aside
            } else {
                aside
            };
            let decoy = place + (aside - way * 0.4).normalize_or(aside) * DECOY_DISTANCE;
            let deck = ship.world_position() + Vec3::Y * 12.0;
            let bloom = Vec3::new(decoy.x, 45.0, decoy.y);
            effects.decoys(deck, bloom, chaff > 0.0, flares > 0.0);

            let mut lured = 0;
            let ship = &fleet.ships[index];
            let chaff = radar::chaff(chaff, ship, from);
            for missile in &mut incoming {
                let chance = match missile.munition.seeker {
                    Seeker::Radar => chaff,
                    Seeker::Infrared => flares,
                    Seeker::Both => chaff * flares,
                    Seeker::Sound => 0.0,
                };
                if random.chance(chance) {
                    missile.lure(decoy);
                    lured += 1;
                }
            }
            if lured > 0 {
                let what = if lured == 1 { "a missile" } else { "missiles" };
                reports.push((side, format!("{}: decoys lured {what} away", ship.name())));
            }
        }
    }

    /// Put something into the water that sounds more like a ship than the ship.
    #[allow(clippy::too_many_arguments, reason = "all of it is needed")]
    fn mislead_torpedoes(
        &mut self,
        index: usize,
        side: Side,
        fleet: &mut Fleet,
        projectiles: &mut Projectiles,
        effects: &mut Effects,
        random: &mut Random,
        reports: &mut Vec<(Side, String)>,
    ) {
        let ship = &mut fleet.ships[index];
        if self.noise_reload[index] > 0.0 || ship.damage.is_lost() {
            return;
        }
        let stores = ship.equipment.stores();
        let noisemaker = stores
            .iter()
            .find(|(m, _)| m.role == Role::Decoy && m.seeker == Seeker::Sound);
        let Some((noisemaker, _)) = noisemaker else {
            return;
        };
        let place = ship.position;
        let mut incoming: Vec<_> = projectiles
            .flying
            .iter_mut()
            .filter(|p| p.is_torpedo() && p.prey() == Some(index) && p.is_noticed_by(side))
            .filter(|p| p.flat().distance(place) < noisemaker.range)
            .collect();
        if incoming.is_empty() || ship.equipment.take(Role::Decoy, Seeker::Sound, 1).is_none() {
            return;
        }
        self.noise_reload[index] = NOISE_INTERVAL;
        let decoy = place - ship.forward() * (ship.hull.length * 0.5 + DECOY_DISTANCE);
        if !ship.is_submerged() {
            effects.bubbles(Vec3::new(decoy.x, 0.3, decoy.y));
        }
        let mut lured = 0;
        for torpedo in &mut incoming {
            if random.chance(noisemaker.hit_chance) {
                torpedo.lure(decoy);
                lured += 1;
            }
        }
        if lured > 0 {
            let what = if lured == 1 { "a torpedo" } else { "torpedoes" };
            let text = format!("{}: noisemaker lured {what} away", ship.name());
            reports.push((side, text));
        }
    }

    /// Returns the answer of the group.
    fn lay_screen(
        &mut self,
        fleet: &mut Fleet,
        group: usize,
        picture: &Picture,
        projectiles: &Projectiles,
        effects: &mut Effects,
    ) -> String {
        let Some(center) = fleet.center(group) else {
            return "there is nobody left".into();
        };
        let side = fleet.groups[group].side;
        // Towards the closest enemy, or else where missiles come from.
        let nearest = |places: &mut dyn Iterator<Item = Vec2>| {
            places.min_by(|a, b| {
                let distance = |place: &Vec2| place.distance_squared(center);
                distance(a).total_cmp(&distance(b))
            })
        };
        let missiles = projectiles.flying.iter();
        let missiles = missiles.filter(|p| p.side != side && p.is_noticed_by(side));
        let threat = nearest(&mut picture.contacts.iter().map(|contact| contact.position))
            .or_else(|| nearest(&mut missiles.map(|p| p.flat())));
        let Some(threat) = threat else {
            return "no screen, we don't know where the enemy is".into();
        };
        let towards = (threat - center).normalize_or(Vec2::NEG_Y);
        let along = towards.perp();
        let members = fleet.groups[group].members.clone();
        let reach = |direction: Vec2| {
            let offsets = members.iter().map(|&ship| {
                let ship = &fleet.ships[ship];
                (ship.position - center).dot(direction) + ship.hull.length * 0.5
            });
            offsets.fold(0.0, f32::max)
        };
        let half = reach(along).max(reach(-along)) + MARGIN;
        let front = reach(towards);
        let wanted = ((half * 2.0 / CLOUD_SPACING).ceil() as u32).clamp(4, MOST_CLOUDS);

        // One rocket at a time from the ship that has the most.
        let mut rockets: Vec<(usize, Rc<Munition>)> = Vec::new();
        for _ in 0..wanted {
            let ship = members.iter().copied().max_by_key(|&ship| {
                let ship = &fleet.ships[ship];
                ship.equipment.count(Role::Screen)
            });
            let taken = ship.and_then(|ship| {
                let equipment = &mut fleet.ships[ship].equipment;
                let (munition, _) = equipment.take(Role::Screen, Seeker::Radar, 1)?;
                Some((ship, munition))
            });
            rockets.extend(taken);
        }
        let Some((_, munition)) = rockets.first() else {
            return "no chaff rockets left".into();
        };
        // Never fired beyond the enemy.
        let distance = (front + munition.range).min(center.distance(threat) * 0.5);
        let count = rockets.len() as f32;
        for (i, (ship, munition)) in rockets.iter().enumerate() {
            let offset = (i as f32 - (count - 1.0) * 0.5) * CLOUD_SPACING;
            // Bent around the group a little, so that it also covers the sides.
            let bend = (offset / half.max(1.0) * PI * 0.25).cos();
            let position = center + towards * distance * bend + along * offset;
            let from = fleet.ships[*ship].world_position() + Vec3::Y * 12.0;
            let time = fleet.ships[*ship].position.distance(position) / munition.speed;
            let to = Vec3::new(position.x, CLOUD_HEIGHT, position.y);
            effects.rocket(from, to, time);
            self.clouds.push(Cloud {
                position,
                side,
                age: -time,
            });
        }
        if rockets.len() < wanted as usize {
            "firing the last chaff rockets, the screen has gaps at the sides".into()
        } else {
            let heading = towards.x.atan2(-towards.y).to_degrees().rem_euclid(360.0);
            format!("chaff screen going up towards {heading:03.0}°")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::sensors::Source;
    use crate::combat::tests::{Game, duel, order};
    use crate::combat::weapons::MountKind;
    use crate::fleet::When;
    use crate::navigation::Seabed;
    use crate::orders::Order;

    #[test]
    fn a_screen_hides_both_sides_from_radar_but_not_for_ever() {
        let mut fleet = duel(30_000.0);
        let seabed = Seabed::default();
        let mut decoys = Decoys::default();
        let mut pictures = [Picture::default(), Picture::default()];
        let mut random = Random::new(8);
        let mut pass = |fleet: &mut Fleet, seconds: f32| {
            for _ in 0..seconds as usize {
                let (missiles, effects) = (&mut Projectiles::default(), &mut Effects::default());
                decoys.update(1.0, fleet, &pictures, missiles, effects, &mut random);
                for side in [Side::Ally, Side::Enemy] {
                    let picture = &mut pictures[side as usize];
                    picture.update(
                        side,
                        1.0,
                        fleet,
                        &seabed,
                        &decoys,
                        radar::Weather::clear(),
                        &mut random,
                    );
                }
            }
            [Side::Ally, Side::Enemy].map(|side| {
                let contact = pictures[side as usize].contacts.first();
                contact.is_some_and(|c| c.age < 2.0 && c.source == Source::Radar)
            })
        };
        assert_eq!(pass(&mut fleet, 5.0), [true, true]);
        fleet.give(0, Order::ChaffScreen, When::Now);
        assert_eq!(pass(&mut fleet, 45.0), [false, false]);
        assert_eq!(pass(&mut fleet, SCREEN_LIFE), [true, true]);
    }

    #[test]
    fn a_screen_needs_a_direction_and_rockets() {
        let mut game = Game::new(duel(90_000.0), 4);
        let before = game.fleet.ships[0].equipment.count(Role::Screen);
        order(&mut game.fleet, 0, "chaff screen");
        game.run(1.0);
        assert!(game.battle.decoys.clouds.is_empty());
        assert_eq!(game.fleet.ships[0].equipment.count(Role::Screen), before);
    }

    /// Hits by salvos of four on a ship that has nothing else to defend itself.
    fn hits(munition: &str, with_decoys: bool) -> u32 {
        let mut hits = 0;
        for seed in 1..=40 {
            let mut game = Game::new(duel(25_000.0), seed);
            let target = &mut game.fleet.ships[1];
            target.hull.displacement = 1e9; // can't be hurt
            let mounts = &mut target.equipment.mounts;
            mounts.retain(|mount| with_decoys && mount.kind == MountKind::Decoys);
            for mount in mounts {
                mount.load.retain(|(m, _)| m.role == Role::Decoy);
            }
            order(&mut game.fleet, 0, "radar active");
            game.run(2.0);
            order(&mut game.fleet, 0, "attack contact 1");
            game.run(1.0);
            let request = &game.battle.fire.requests[0];
            let mut options = request.options.iter();
            let plan = options.find(|p| p.munition.id == munition).unwrap();
            let (id, mut plan) = (request.id, plan.clone());
            plan.count = 4;
            game.battle.approve(id, &plan, &mut game.fleet);
            for _ in 0..150 * 30 {
                let events = game.step();
                let hit = events.iter().filter(|event| {
                    use crate::events::GameEvent::Report;
                    matches!(event, Report { text } if text.contains("hit contact"))
                });
                hits += hit.count() as u32;
            }
        }
        hits
    }

    #[test]
    fn decoys_lure_some_missiles_away() {
        let mut shares = Vec::new();
        for munition in ["harpoon", "tomahawk"] {
            let (without, with) = (hits(munition, false), hits(munition, true));
            shares.push(with as f32 / without as f32);
        }
        println!("share of hits that is left: {shares:?}");
        assert!((0.4..0.8).contains(&shares[0]), "{shares:?}");
        // It looks with two eyes, which are harder to fool.
        assert!(shares[1] > shares[0] && shares[1] < 0.95, "{shares:?}");
    }
}
