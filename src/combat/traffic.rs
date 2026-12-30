//! Fishing vessels, which nobody commands. Most of them just fish. Those on the
//! enemy's side behave the same way, until they go after a merchant ship.
//! Nothing here may give away to the player who is who.

use glam::{Vec2, Vec3};

use crate::combat::projectiles::{Projectiles, Target, on_ship};
use crate::combat::random::Random;
use crate::combat::weapons::{MountKind, Role};
use crate::data::{GroupRole, Side, limits};
use crate::effects::Effects;
use crate::fleet::Fleet;
use crate::ship::{KNOT, Ship};

/// Seconds between decisions.
const THINK: f32 = 2.0;
/// Metres around its fishing ground that a boat stays in.
const GROUND: f32 = 2500.0;
/// How far it moves on when nothing bites. Others going fast now and then makes
/// raiders harder to tell.
const MOVE_ON: f32 = 9000.0;
/// Seconds into the battle at which raiders begin to look for prey. The first
/// one doesn't wait as long.
const FIRST_STRIKE: (f32, f32) = (150.0, 480.0);
const LATER_STRIKES: (f32, f32) = (300.0, 2100.0);
/// Metres to a merchant ship that is worth the trip.
const PREY_RANGE: f32 = 16_000.0;
/// Raiders shoot at warships that are closer than this.
const WARSHIP_RANGE: f32 = 9000.0;
/// Seconds between missiles.
const MISSILE_INTERVAL: f32 = 20.0;
/// Metres between the hulls of a raider and its prey during the boarding, and
/// the most at which it works.
const ALONGSIDE: f32 = 70.0;
const BOARDING_RANGE: f32 = 150.0;
/// Seconds that it takes to capture a ship.
const BOARDING_TIME: f32 = 120.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Plan {
    /// Drift until this time.
    Rest(f32),
    /// Metres per second.
    Sail(Vec2, f32),
    /// The ship to capture.
    Raid(usize),
}

struct Boat {
    ship: usize,
    /// Where it usually fishes.
    ground: Vec2,
    origin: Vec2,
    plan: Plan,
    next: f32,
    /// When it starts to look for prey, if it is a raider.
    strike_at: f32,
    /// Seconds that the crew has spent on climbing aboard its prey.
    boarding: f32,
    next_missile: f32,
}

#[derive(Default)]
pub struct Traffic {
    boats: Vec<Boat>,
    time: f32,
}

impl Traffic {
    pub fn new(fleet: &Fleet, random: &mut Random) -> Self {
        let mut raiders = 0;
        let boats = (0..fleet.ships.len())
            .filter(|&ship| fleet.role_of(ship) == Some(GroupRole::Fishing))
            .map(|ship| {
                let is_raider = fleet.side_of(ship) == Some(Side::Enemy);
                raiders += usize::from(is_raider);
                let (from, to) = if is_raider && raiders == 1 {
                    FIRST_STRIKE
                } else {
                    LATER_STRIKES
                };
                let ground = fleet.ships[ship].position;
                Boat {
                    ship,
                    ground,
                    origin: ground,
                    plan: Plan::Rest(random.range(0.0, 60.0)),
                    next: random.range(0.0, THINK),
                    strike_at: random.range(from, to),
                    boarding: 0.0,
                    next_missile: 0.0,
                }
            });
        Self {
            boats: boats.collect(),
            time: 0.0,
        }
    }

    /// Returns what merchant ships call out on the radio.
    pub fn update(
        &mut self,
        dt: f32,
        fleet: &mut Fleet,
        projectiles: &mut Projectiles,
        effects: &mut Effects,
        random: &mut Random,
    ) -> Vec<String> {
        self.time += dt;
        let mut calls = Vec::new();
        for boat in &mut self.boats {
            let ship = &mut fleet.ships[boat.ship];
            if ship.damage.is_out_of_action() {
                ship.stop();
                continue;
            }
            boat.next -= dt;
            if boat.next <= 0.0 {
                boat.next += THINK.max(dt);
                boat.decide(self.time, fleet, random);
                boat.steer(fleet);
            }
            if let Plan::Raid(prey) = boat.plan {
                boat.raid(dt, prey, self.time, fleet, effects, random, &mut calls);
                boat.launch(self.time, fleet, projectiles, effects, random);
                boat.shoot(prey, fleet, projectiles, effects, random);
            }
        }
        calls
    }
}

fn is_prey(fleet: &Fleet, ship: usize) -> bool {
    fleet.has_transponder(ship)
        && fleet.side_of(ship) == Some(Side::Ally)
        && !fleet.ships[ship].damage.is_out_of_action()
}

fn nearest(
    fleet: &Fleet,
    from: Vec2,
    range: f32,
    fits: impl Fn(usize) -> bool,
) -> Option<(usize, f32)> {
    let ships = (0..fleet.ships.len()).filter(|&ship| fits(ship));
    ships
        .map(|ship| (ship, fleet.ships[ship].position.distance(from)))
        .filter(|(_, distance)| *distance < range)
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Metres from a place to the hull of a ship.
fn hull_distance(ship: &Ship, place: Vec2) -> f32 {
    let along = (place - ship.position).dot(ship.forward());
    let half = ship.hull.length * 0.5;
    let nearest = ship.position + ship.forward() * along.clamp(-half, half);
    place.distance(nearest) - ship.hull.beam * 0.5
}

impl Boat {
    fn decide(&mut self, time: f32, fleet: &Fleet, random: &mut Random) {
        let ship = &fleet.ships[self.ship];
        let is_raider = fleet.side_of(self.ship) == Some(Side::Enemy);
        if is_raider && (time > self.strike_at || ship.unmasked) {
            if let Plan::Raid(prey) = self.plan
                && is_prey(fleet, prey)
            {
                return;
            }
            // Once discovered, there is no point in being patient.
            let range = if ship.unmasked { f32::MAX } else { PREY_RANGE };
            let prey = nearest(fleet, ship.position, range, |ship| is_prey(fleet, ship));
            if let Some((prey, _)) = prey {
                self.plan = Plan::Raid(prey);
                self.boarding = 0.0;
                return;
            }
        }
        let is_done = match self.plan {
            Plan::Rest(until) => time > until,
            Plan::Sail(to, _) => ship.position.distance(to) < 150.0,
            Plan::Raid(_) => true,
        };
        if !is_done {
            return;
        }
        let mut stray = |reach: f32| Vec2::new(random.spread(), random.spread()) * reach * 0.6;
        let (near, far) = (stray(GROUND), stray(MOVE_ON));
        self.plan = match random.next() {
            0.0..0.35 => Plan::Rest(time + random.range(60.0, 240.0)),
            0.35..0.85 => Plan::Sail(self.ground + near, random.range(3.0, 6.0) * KNOT),
            _ => {
                let limit = Vec2::splat(limits::POSITION - 500.0);
                self.ground = (self.origin + far).clamp(-limit, limit);
                Plan::Sail(self.ground, random.range(9.0, 15.0) * KNOT)
            }
        };
    }

    fn steer(&self, fleet: &mut Fleet) {
        let place = fleet.ships[self.ship].position;
        let top = fleet.ships[self.ship].top_speed();
        let (to, speed) = match self.plan {
            Plan::Rest(_) => {
                fleet.ships[self.ship].stop();
                return;
            }
            Plan::Sail(to, speed) => (to, speed),
            Plan::Raid(prey) => {
                let prey = &fleet.ships[prey];
                let forward = prey.forward();
                let starboard = forward.perp();
                let side = (place - prey.position).dot(starboard).signum();
                let aside = starboard * side * (prey.hull.beam * 0.5 + ALONGSIDE);
                let station = prey.position + aside;
                let gap = station - place;
                if gap.length() > 700.0 {
                    let time = (gap.length() / top.max(1.0)).min(600.0);
                    (station + forward * prey.speed * time, top)
                } else {
                    // Come up beside it, then match its speed.
                    let speed = prey.speed + gap.dot(forward) / 15.0;
                    (station + forward * 400.0, speed.clamp(1.0, top))
                }
            }
        };
        let ship = &mut fleet.ships[self.ship];
        ship.ordered_speed = speed;
        let going_to = ship.route().last().copied().or(ship.wants_route());
        if going_to.is_none_or(|old| old.distance(to) > 60.0) {
            ship.sail_to(to);
        }
    }

    /// Try to get aboard.
    #[allow(clippy::too_many_arguments, reason = "all of it is needed")]
    fn raid(
        &mut self,
        dt: f32,
        prey: usize,
        time: f32,
        fleet: &mut Fleet,
        effects: &mut Effects,
        random: &mut Random,
        calls: &mut Vec<String>,
    ) {
        let place = fleet.ships[self.ship].position;
        let target = &mut fleet.ships[prey];
        if target.damage.is_out_of_action() || hull_distance(target, place) > BOARDING_RANGE {
            self.boarding = (self.boarding - dt).max(0.0);
            return;
        }
        let name = target.name();
        if self.boarding == 0.0 {
            calls.push(format!("MAYDAY from {name}: raiders alongside!"));
        }
        self.boarding += dt;
        if self.boarding > BOARDING_TIME {
            target.damage.captured = true;
            target.stop();
            calls.push(format!("{name} has been captured by raiders"));
            self.boarding = 0.0;
            self.strike_at = time;
        } else if random.chance(dt * 0.1) {
            // Whatever was on deck catches fire.
            effects.puff(target.world_position() + Vec3::Y * 15.0, 0.6);
        }
        fleet.ships[self.ship].unmasked = true;
    }

    /// Fire a missile at a warship that comes too close.
    fn launch(
        &mut self,
        time: f32,
        fleet: &mut Fleet,
        projectiles: &mut Projectiles,
        effects: &mut Effects,
        random: &mut Random,
    ) {
        if time < self.next_missile {
            return;
        }
        let place = fleet.ships[self.ship].position;
        let is_target = |ship: usize| {
            fleet.side_of(ship) == Some(Side::Ally)
                && fleet.role_of(ship) == Some(GroupRole::Naval)
                && !fleet.ships[ship].damage.is_lost()
        };
        let Some((target, distance)) = nearest(fleet, place, WARSHIP_RANGE, is_target) else {
            return;
        };
        let (aim, velocity) = {
            let target = &fleet.ships[target];
            (target.position, target.forward() * target.speed)
        };
        let ship = &mut fleet.ships[self.ship];
        let stores = ship.equipment.stores();
        let missile = stores.into_iter().find(|(munition, count)| {
            let fits = munition.role == Role::AntiShip && *count > 0;
            fits && distance > munition.min_range && distance < munition.range
        });
        let Some((missile, _)) = missile else {
            return;
        };
        let (origin, rotation) = (ship.world_position(), ship.world_rotation());
        let mounts = &mut ship.equipment.mounts;
        let Some(mount) = mounts
            .iter_mut()
            .find(|mount| mount.rounds(&missile.id) > 0)
        else {
            return;
        };
        if !mount.fire(&missile.id) {
            return;
        }
        let from = origin + rotation * on_ship(mount.position);
        let way = aim - place;
        let direction = Vec3::new(way.x, 0.0, way.y).normalize_or(Vec3::X) + Vec3::Y * 0.6;
        effects.launch(from, direction);
        let target = Target::Ship {
            aim,
            velocity,
            locked: None,
        };
        projectiles.launch(
            Side::Enemy,
            self.ship,
            missile,
            from,
            direction,
            target,
            random,
        );
        ship.unmasked = true;
        self.next_missile = time + MISSILE_INTERVAL;
    }

    /// Guns are for whoever they are trying to board.
    fn shoot(
        &self,
        prey: usize,
        fleet: &mut Fleet,
        projectiles: &mut Projectiles,
        effects: &mut Effects,
        random: &mut Random,
    ) {
        let (aim, velocity) = {
            let prey = &fleet.ships[prey];
            (prey.position, prey.forward() * prey.speed)
        };
        // It has to stop, not to sink with everything they are after.
        let is_softened = self.boarding > 0.0 || fleet.ships[prey].damage.hull < 0.8;
        let ship = &mut fleet.ships[self.ship];
        let distance = ship.position.distance(aim);
        let (origin, rotation) = (ship.world_position(), ship.world_rotation());
        for mount in &mut ship.equipment.mounts {
            let munition = match mount.load.first() {
                Some((munition, count)) if *count > 0 => munition.clone(),
                _ => continue,
            };
            let aim = aim + velocity * distance / munition.speed;
            let way = aim - ship.position;
            let fires = mount.kind == MountKind::Gun
                && !(is_softened && munition.warhead > 1.0)
                && distance < munition.range
                && mount.covers(way.x.atan2(-way.y) - ship.heading)
                && mount.fire(&munition.id);
            if fires {
                let from = origin + rotation * on_ship(mount.position);
                let forward = Vec3::new(way.x, 0.0, way.y).normalize_or_zero();
                effects.muzzle(from + forward, forward, munition.warhead);
                projectiles.fire_shell(Side::Enemy, munition, from, aim, random);
                ship.unmasked = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::Battle;
    use crate::combat::fire_control::Purpose;
    use crate::combat::scenario::Mode;
    use crate::combat::sensors::{Source, Standing};
    use crate::combat::tests::Game;
    use crate::data::Catalog;
    use crate::events::GameEvent;
    use crate::fleet::{Group, When};
    use crate::orders::Order;
    use crate::ship::Hull;
    use crate::waves::Sea;

    const CARGO: usize = 0;
    const RAIDER: usize = 1;
    const INNOCENT: usize = 2;
    const DESTROYER: usize = 3;

    /// One of each, with the destroyer at `distance` from the cargo ship.
    fn lane(distance: f32) -> Game {
        let catalog = Catalog::load().0;
        let sea = Sea {
            wave_length: 10.0,
            wave_height: 0.1,
            direction: 0.0,
            time: 0.0,
            ripples: &[],
        };
        let places = [
            ("container_ship", Vec2::ZERO, None),
            ("fishing_boat", Vec2::new(2000.0, 3000.0), Some("Raider")),
            ("fishing_boat_2", Vec2::new(-3000.0, 5000.0), None),
            ("arleigh_burke", Vec2::new(0.0, -distance), None),
        ];
        let ships = places.iter().enumerate().map(|(i, (id, place, loadout))| {
            let definition = &catalog.ships[*id];
            let mut ship = Ship::new(Hull::new(definition), i, *place, 1.57, &sea);
            ship.equipment = catalog.arsenal.equip(definition, *loadout).unwrap();
            ship
        });
        let roles = [
            ("Cargo", Side::Ally, GroupRole::Merchant),
            ("Raiders", Side::Enemy, GroupRole::Fishing),
            ("Fishing", Side::Neutral, GroupRole::Fishing),
            ("Navy", Side::Ally, GroupRole::Naval),
        ];
        let groups = roles.iter().enumerate().map(|(i, (name, side, role))| {
            let mut group = Group::new((*name).into(), 14.0, vec![i]);
            (group.side, group.role) = (*side, *role);
            group
        });
        let mut fleet = Fleet::new(ships.collect(), groups.collect());
        let order: Order = "move to 40000 0".parse().unwrap();
        fleet.give(CARGO, order, When::Now);
        let rules = Mode::ShippingLane.battle(Vec2::ZERO);
        let battle = Battle::new(rules, &fleet, 3);
        let mut game = Game::new(fleet, 3);
        game.battle = battle;
        game
    }

    /// Runs until somebody has won, and returns all reports as well.
    fn play(game: &mut Game, seconds: u32) -> (Option<Side>, Vec<String>) {
        let mut reports = Vec::new();
        for _ in 0..seconds * 30 {
            for event in game.step() {
                match event {
                    GameEvent::BattleOver { winner } => return (Some(winner), reports),
                    GameEvent::Report { text } => reports.push(text),
                    _ => {}
                }
            }
        }
        (None, reports)
    }

    #[test]
    fn raiders_capture_ships_that_nobody_protects() {
        let mut game = lane(40_000.0);
        let (winner, reports) = play(&mut game, 45 * 60);
        assert_eq!(winner, Some(Side::Enemy), "{reports:?}");
        assert!(
            game.fleet.ships[CARGO].damage.captured,
            "{reports:?} {}",
            game.battle.scenario.time
        );
        let said = |what: &str| reports.iter().any(|report| report.contains(what));
        assert!(said("MAYDAY") && said("captured by raiders"), "{reports:?}");
        // The victim told everybody who did it.
        let raider = game.battle.picture(Side::Ally).of_ship(RAIDER);
        assert_eq!(raider.unwrap().standing, Standing::Hostile);
    }

    #[test]
    fn a_close_look_tells_raiders_from_fishing_vessels() {
        let mut game = lane(8000.0);
        game.run(30.0);
        for boat in [RAIDER, INNOCENT] {
            let contact = game.battle.picture(Side::Ally).of_ship(boat).unwrap();
            assert_eq!(contact.standing, Standing::Unknown);
        }
        for (boat, expected) in [(RAIDER, Standing::Hostile), (INNOCENT, Standing::Harmless)] {
            game.fleet.ships[DESTROYER].position =
                game.fleet.ships[boat].position + Vec2::new(0.0, -2000.0);
            game.run(20.0);
            let contact = game.battle.picture(Side::Ally).of_ship(boat).unwrap();
            assert_eq!(contact.standing, expected);
        }
    }

    #[test]
    fn sinking_an_innocent_vessel_is_a_defeat() {
        let mut game = lane(3000.0);
        game.fleet.ships[DESTROYER].position =
            game.fleet.ships[INNOCENT].position + Vec2::new(0.0, -4000.0);
        game.run(3.0);
        let picture = game.battle.picture(Side::Ally);
        let contact = picture.of_ship(INNOCENT).unwrap().id;
        let mut winner = None;
        for _ in 0..12 {
            game.fleet.give(3, Order::Attack { contact }, When::Now);
            game.run(1.0);
            let requests = game.battle.fire.requests.iter();
            let mut attacks =
                requests.filter(|r| matches!(r.purpose, Purpose::Attack { .. }) && r.group == 3);
            if let Some(request) = attacks.next().cloned() {
                assert_eq!(request.options[0].munition.role, Role::Shell, "guns first");
                let plan = &request.options[0];
                game.battle.approve(request.id, plan, &mut game.fleet);
            }
            winner = winner.or(play(&mut game, 60).0);
            if winner.is_some() {
                break;
            }
        }
        assert!(game.fleet.ships[INNOCENT].damage.is_lost());
        assert_eq!(winner, Some(Side::Enemy));
    }

    #[test]
    fn merchants_are_always_known_and_do_what_they_were_told() {
        let mut game = lane(3000.0);
        game.run(20.0);
        assert!(game.fleet.has_transponder(CARGO));
        assert!(
            game.fleet.ships[CARGO].speed > 2.0,
            "{}",
            game.fleet.ships[CARGO].speed
        );
        // The enemy sees them as well, but only them.
        let known = &game.battle.picture(Side::Enemy).contacts;
        let cargo = known.iter().find(|contact| contact.ship == CARGO).unwrap();
        assert_eq!(cargo.source, Source::Transponder);
        assert!(known.iter().all(|contact| contact.ship != INNOCENT));
        // The own side has no contacts for its own ships.
        assert!(game.battle.picture(Side::Ally).of_ship(CARGO).is_none());
    }
}
