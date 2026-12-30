//! Everything in the air or water on its way to a target.

use std::rc::Rc;

use glam::{Quat, Vec2, Vec3};

use crate::combat::damage::Hit;
use crate::combat::decoys::Decoys;
use crate::combat::radar;
use crate::combat::random::Random;
use crate::combat::sensors;
use crate::combat::weapons::{MountKind, Munition, PLANE, Role, Seeker};
use crate::data::Side;
use crate::effects::{Effects, Engine};
use crate::fleet::Fleet;
use crate::navigation::Seabed;
use crate::noises::Kind;
use crate::ship::Ship;

/// Missiles climb out of their launcher for this long before they turn.
const BOOST: f32 = 1.2;
/// Seconds that a booster burns, bright and with a lot of smoke. After that,
/// anti-ship missiles fly on with a small jet engine, and interceptors coast.
const BOOSTER: f32 = 5.0;
const INTERCEPTOR_BOOSTER: f32 = 9.0;
const POINT_DEFENCE_BOOSTER: f32 = 3.0;
/// Metres that a missile keeps above land.
const TERRAIN_CLEARANCE: f32 = 40.0;
/// Metres that a missile flies on after it passed a decoy.
const BEYOND_DECOY: f32 = 1200.0;
/// Metres. Of ships that are about this close together, a radar seeker picks the
/// brightest one.
const CLOSE_TOGETHER: f32 = 800.0;
/// Least share of its range at which a seeker finds ships that hardly show on
/// radar, if it has an infrared eye too.
const WITH_AN_EYE: f32 = 0.7;
/// Share of its range at which a seeker with an infrared eye sees through chaff.
const THROUGH_CHAFF: f32 = 0.35;
/// Metres to search beyond the place where the target should have been.
const SEARCH: f32 = 9000.0;
/// Metres that a torpedo passes below the surface, or above the middle of a
/// submarine, and by how much it can change that in a second.
const TORPEDO_DEPTH: f32 = 6.0;
const TORPEDO_CLIMB: f32 = 6.0;
/// Where it runs while it looks for a submarine.
const SEARCH_DEPTH: f32 = 60.0;
/// Metres before the target at which a rocket drops its torpedo.
const DROP_DISTANCE: f32 = 600.0;
/// Explosions deeper than this only show as white water.
const MUFFLED: f32 = 25.0;
/// Seconds after which a missile that isn't seen any more is forgotten.
const FORGET: f32 = 8.0;
const GRAVITY: f32 = 9.81;

#[derive(Clone, Debug)]
pub enum Target {
    Ship {
        /// Where the ship should be by now, and how it moves.
        aim: Vec2,
        velocity: Vec2,
        /// The ship that the seeker has found, which may be another one.
        locked: Option<usize>,
    },
    /// The id of another projectile.
    Missile(u32),
    /// Chaff or a flare that it took for the helicopter it was chasing.
    Decoy(Vec3),
    /// None: this is a helicopter, which flies by itself.
    Nothing,
}

pub struct Projectile {
    pub id: u32,
    pub side: Side,
    /// The ship that launched it.
    pub by: usize,
    pub munition: Rc<Munition>,
    pub position: Vec3,
    pub velocity: Vec3,
    pub target: Target,
    /// The contact that whoever fired it still steers it towards, by its number.
    pub wire: Option<u32>,
    age: f32,
    flown: f32,
    /// Metres flown since passing the place to search.
    passed: Option<f32>,
    /// Decided at launch, so that nothing depends on the size of time steps.
    will_miss: bool,
    /// Fooled by a decoy: it flies past that and never looks for ships again.
    lured: bool,
    /// Seconds since each side noticed it.
    noticed: [f32; 2],
    next_puff: f32,
    /// Where the last piece of its smoke trail ended.
    trail: Vec3,
}

struct Shell {
    side: Side,
    munition: Rc<Munition>,
    from: Vec3,
    to: Vec2,
    age: f32,
    flight_time: f32,
}

#[derive(Default)]
pub struct Projectiles {
    pub flying: Vec<Projectile>,
    shells: Vec<Shell>,
    last_id: u32,
}

/// Something that happened to a projectile.
pub enum Impact {
    Ship {
        ship: usize,
        hit: Hit,
        munition: Rc<Munition>,
        by: Side,
    },
    /// A missile of this side was shot down.
    ShotDown { side: Side },
    /// The helicopter or plane with this id was hit.
    Aircraft { id: u32, side: Side },
}

impl Projectile {
    /// Has its own seeker been switched on?
    pub fn is_homing(&self) -> bool {
        matches!(
            self.target,
            Target::Ship {
                locked: Some(_),
                ..
            }
        )
    }

    /// The ship that it has locked on to, as an index into the fleet.
    pub fn prey(&self) -> Option<usize> {
        match self.target {
            Target::Ship { locked, .. } => locked,
            Target::Missile(_) | Target::Decoy(_) | Target::Nothing => None,
        }
    }

    /// "helicopter" or "patrol plane"
    pub fn aircraft_kind(&self) -> &'static str {
        match self.is_plane() {
            true => "patrol plane",
            false => "helicopter",
        }
    }

    /// Is it an aircraft that needs a runway?
    pub fn is_plane(&self) -> bool {
        self.is_aircraft() && self.munition.id == PLANE
    }

    /// Is it a helicopter or a plane that others can shoot at?
    pub fn is_aircraft(&self) -> bool {
        self.munition.role == Role::Aircraft
    }

    /// A helicopter that hangs still over the sea, with its sonar in the water.
    pub fn is_hovering(&self) -> bool {
        self.is_aircraft() && self.velocity.length() < 4.0 && self.position.y < 40.0
    }

    pub fn is_torpedo(&self) -> bool {
        self.munition.role == Role::Torpedo
    }

    /// Steer it to where its target is now thought to be.
    pub fn redirect(&mut self, place: Vec2, course: Vec2) {
        if let Target::Ship {
            aim,
            velocity,
            locked: None,
        } = &mut self.target
            && !self.lured
        {
            (*aim, *velocity) = (place, course);
            self.passed = None;
        }
    }

    /// Follow a decoy instead of the ship.
    pub fn lure(&mut self, decoy: Vec2) {
        self.lured = true;
        self.target = Target::Ship {
            aim: decoy,
            velocity: Vec2::ZERO,
            locked: None,
        };
    }

    /// Go after chaff or a flare instead of the helicopter.
    pub fn distract(&mut self, decoy: Vec3) {
        self.lured = true;
        self.target = Target::Decoy(decoy);
    }

    /// Whatever it was going to do, it won't hit.
    pub fn spoil(&mut self) {
        self.will_miss = true;
    }

    /// Can its seeker see a ship from here, as far as chaff is concerned?
    fn sees_through(&self, decoys: &Decoys, from: Vec2, to: Vec2) -> bool {
        match self.munition.seeker {
            Seeker::Sound => true,
            _ if self.is_torpedo() => true,
            Seeker::Infrared => true,
            Seeker::Both if from.distance(to) < self.munition.seeker_range * THROUGH_CHAFF => true,
            _ => !decoys.blocks(from, to),
        }
    }

    /// How well its seeker sees a ship from here, compared to a usual one.
    fn brightness(&self, ship: &Ship) -> f32 {
        let brightness = radar::brightness(ship, self.flat());
        match self.munition.seeker {
            _ if self.is_torpedo() => 1.0,
            Seeker::Sound | Seeker::Infrared => 1.0,
            Seeker::Radar => brightness,
            Seeker::Both => brightness.max(WITH_AN_EYE),
        }
    }

    pub fn is_noticed_by(&self, side: Side) -> bool {
        self.noticed[side as usize] < FORGET
    }

    /// Is its booster still burning?
    pub fn is_boosting(&self) -> bool {
        match self.munition.role {
            Role::Torpedo | Role::Aircraft => false,
            Role::Interceptor => self.age < INTERCEPTOR_BOOSTER,
            Role::PointDefence => self.age < POINT_DEFENCE_BOOSTER,
            _ => self.age < BOOSTER,
        }
    }

    /// Dangerous to ships?
    pub fn is_attack(&self) -> bool {
        matches!(self.munition.role, Role::AntiShip | Role::Torpedo)
    }

    /// Fly as fast and as low as long after the launch.
    pub fn skip_launch(&mut self) {
        self.age = BOOSTER.max(INTERCEPTOR_BOOSTER) + 1.0;
        self.velocity = self.velocity.normalize_or(Vec3::X) * self.munition.speed;
        self.position.y = self.munition.altitude;
    }

    pub fn flat(&self) -> Vec2 {
        Vec2::new(self.position.x, self.position.z)
    }
}

/// Instead of the index of a ship, for what a plane fired: see `Projectile::by`.
pub const NOBODY: usize = usize::MAX;

impl Projectiles {
    /// Launch from the ship `by`. `direction` is where the launcher points.
    /// Upright ones point up.
    #[allow(clippy::too_many_arguments, reason = "all of it is needed")]
    pub fn launch(
        &mut self,
        side: Side,
        by: usize,
        munition: Rc<Munition>,
        position: Vec3,
        direction: Vec3,
        target: Target,
        random: &mut Random,
    ) {
        self.last_id += 1;
        let will_miss = !random.chance(munition.hit_chance);
        let start = if munition.role == Role::Torpedo {
            munition.speed
        } else {
            35.0
        };
        self.flying.push(Projectile {
            id: self.last_id,
            side,
            by,
            munition,
            position,
            velocity: direction.normalize_or(Vec3::Y) * start,
            target,
            wire: None,
            age: 0.0,
            flown: 0.0,
            passed: None,
            will_miss,
            lured: false,
            noticed: [f32::MAX; 2],
            next_puff: 0.0,
            trail: position,
        });
    }

    /// Show others where a helicopter or plane is, so that they can notice it and shoot at
    /// it. `flight` is the number it had until now, and `place` where it is and
    /// how fast it moves, if it is in the air. Returns its number.
    pub fn follow(
        &mut self,
        flight: Option<u32>,
        place: Option<(Vec3, Vec3)>,
        side: Side,
        by: usize,
        munition: &Rc<Munition>,
    ) -> Option<u32> {
        let Some((position, velocity)) = place else {
            self.flying.retain(|p| Some(p.id) != flight);
            return None;
        };
        let known = self.flying.iter_mut().find(|p| Some(p.id) == flight);
        if let Some(projectile) = known {
            (projectile.position, projectile.velocity) = (position, velocity);
            projectile.by = by;
            return flight;
        }
        self.last_id += 1;
        self.flying.push(Projectile {
            id: self.last_id,
            side,
            by,
            munition: munition.clone(),
            position,
            velocity,
            target: Target::Nothing,
            wire: None,
            age: 0.0,
            flown: 0.0,
            passed: None,
            will_miss: false,
            lured: false,
            noticed: [f32::MAX; 2],
            next_puff: 0.0,
            trail: position,
        });
        Some(self.last_id)
    }

    pub fn fire_shell(
        &mut self,
        side: Side,
        munition: Rc<Munition>,
        from: Vec3,
        aim: Vec2,
        random: &mut Random,
    ) {
        let distance = Vec2::new(from.x, from.z).distance(aim);
        let stray = munition.spread * distance;
        let to = aim + Vec2::new(random.spread(), random.spread()) * stray;
        self.shells.push(Shell {
            side,
            flight_time: (distance / munition.speed).max(0.1),
            munition,
            from,
            to,
            age: 0.0,
        });
    }

    /// Interceptors that a ship is guiding right now.
    pub fn guided_by(&self, ship: usize) -> u32 {
        let guided = self.flying.iter();
        let guided = guided.filter(|p| {
            let is_guided = p.munition.role == Role::Interceptor;
            p.by == ship && is_guided && matches!(p.target, Target::Missile(_))
        });
        guided.count() as u32
    }

    pub fn get(&self, id: u32) -> Option<&Projectile> {
        self.flying.iter().find(|p| p.id == id)
    }

    /// Let both sides look for missiles. `dt` is the time since the last look.
    /// Returns the attacks that a side sees for the first time, by their ids.
    pub fn look(&mut self, dt: f32, fleet: &Fleet, seabed: &Seabed) -> Vec<(Side, u32)> {
        let mut warnings = Vec::new();
        for projectile in &mut self.flying {
            projectile.noticed[projectile.side as usize] = 0.0; // its own
            let other = projectile.side.other();
            let before = projectile.noticed[other as usize];
            projectile.noticed[other as usize] += dt;
            if sensors::notices(other, projectile, fleet, seabed) {
                projectile.noticed[other as usize] = 0.0;
                if before == f32::MAX && projectile.is_attack() {
                    warnings.push((other, projectile.id));
                }
            }
        }
        warnings
    }

    pub fn update(
        &mut self,
        dt: f32,
        fleet: &Fleet,
        seabed: &Seabed,
        decoys: &Decoys,
        effects: &mut Effects,
        random: &mut Random,
    ) -> Vec<Impact> {
        let mut impacts = Vec::new();
        let others: Vec<(u32, Vec3, Vec3)> = self
            .flying
            .iter()
            .map(|p| (p.id, p.position, p.velocity))
            .collect();
        // Interceptors need the radar of a ship that still sees the helicopter.
        let hidden = self.flying.iter();
        let hidden = hidden.filter(|p| p.is_aircraft() && !p.is_noticed_by(p.side.other()));
        let hidden: Vec<u32> = hidden.map(|p| p.id).collect();
        let mut shot_down = Vec::new();
        self.flying.retain_mut(|projectile| {
            projectile.age += dt;
            let keep = match projectile.target {
                Target::Missile(id) => {
                    let target = others.iter().find(|other| other.0 == id);
                    let target = target.filter(|_| !shot_down.contains(&id));
                    let is_guided = projectile.munition.role == Role::Interceptor;
                    let target = target.filter(|_| !(is_guided && hidden.contains(&id)));
                    match projectile.chase(dt, target, effects) {
                        Chase::Flying => true,
                        Chase::Reached => {
                            effects.explosion(projectile.position, 12.0);
                            if !projectile.will_miss {
                                shot_down.push(id);
                            }
                            false
                        }
                        Chase::Over => {
                            effects.explosion(projectile.position, 6.0);
                            false
                        }
                    }
                }
                Target::Decoy(place) => {
                    let decoy = (0, place, Vec3::ZERO);
                    let chase = projectile.chase(dt, Some(&decoy), effects);
                    let keep = matches!(chase, Chase::Flying);
                    if !keep {
                        effects.explosion(projectile.position, 6.0);
                    }
                    keep
                }
                Target::Nothing => true,
                Target::Ship { aim, .. } => {
                    if projectile.munition.role == Role::AntiSubmarine
                        && projectile.age > BOOST
                        && projectile.flat().distance(aim) < DROP_DISTANCE
                    {
                        projectile.drop_torpedo(effects, random);
                    }
                    projectile.seek(dt, fleet, seabed, decoys, effects, &mut impacts, random)
                }
            };
            keep && projectile.position.is_finite()
        });
        self.flying.retain(|projectile| {
            let hit = shot_down.contains(&projectile.id);
            if hit {
                impacts.push(projectile.stopped());
            }
            !hit
        });
        self.shells.retain_mut(|shell| {
            shell.age += dt;
            if shell.age < shell.flight_time {
                effects.shell(shell.position(), shell.velocity(), dt);
                return true;
            }
            shell.land(fleet, effects, &mut impacts);
            false
        });
        impacts
    }

    /// CIWS mounts fire by themselves at anything that gets too close.
    pub fn close_in_defence(
        &mut self,
        dt: f32,
        fleet: &mut Fleet,
        effects: &mut Effects,
        random: &mut Random,
    ) -> Vec<Impact> {
        let mut impacts = Vec::new();
        if self.flying.iter().all(|p| !p.is_target_for_ciws()) {
            return impacts;
        }
        for index in 0..fleet.ships.len() {
            let Some(side) = fleet.side_of(index) else {
                continue;
            };
            let ship = &mut fleet.ships[index];
            if ship.damage.is_lost() || ship.is_submerged() {
                continue;
            }
            let (place, rotation) = (ship.world_position(), ship.world_rotation());
            let heading = ship.heading;
            for mount in &mut ship.equipment.mounts {
                if mount.kind != MountKind::Ciws || !mount.working {
                    continue;
                }
                let from = place + rotation * on_ship(mount.position);
                let Some((munition, rounds)) = mount.load.first() else {
                    continue;
                };
                if *rounds == 0 {
                    continue;
                }
                let munition = munition.clone();
                let range = munition.range;
                let fires_missiles = munition.role == Role::PointDefence;
                if fires_missiles && mount.cooldown > 0.0 {
                    continue;
                }
                let target = self
                    .flying
                    .iter()
                    .filter(|p| p.side != side && p.is_target_for_ciws())
                    .filter(|p| p.position.distance(from) < range)
                    // Missiles are few, so one at a time has to do.
                    .filter(|p| {
                        let chased = |other: &Projectile| {
                            let by_us = other.by == index && other.munition.id == munition.id;
                            by_us && matches!(other.target, Target::Missile(id) if id == p.id)
                        };
                        let in_reach = p.position.distance(from) > munition.min_range;
                        !fires_missiles
                            || (in_reach
                                && p.is_noticed_by(side)
                                && !self.flying.iter().any(chased))
                    })
                    .min_by(|a, b| {
                        let distance = |p: &Projectile| p.position.distance_squared(from);
                        distance(a).total_cmp(&distance(b))
                    });
                let Some(target) = target else {
                    continue;
                };
                let way = target.position - from;
                let covered = mount.covers(way.x.atan2(-way.z) - heading);
                if !covered {
                    continue;
                }
                if fires_missiles {
                    if mount.fire(&munition.id) {
                        let target = Target::Missile(target.id);
                        let direction = way.normalize_or(Vec3::Y).with_y(0.35);
                        effects.launch(from, direction);
                        self.launch(side, index, munition, from, direction, target, random);
                    }
                    continue;
                }
                // The rate is far higher than the number of time steps.
                let used = (dt / mount.interval).round().max(1.0) as u32;
                mount.load[0].1 = mount.load[0].1.saturating_sub(used);
                effects.tracer(from, target.position, random);
                if random.chance(mount.stopping_power * dt) {
                    let id = target.id;
                    effects.explosion(target.position, 14.0);
                    impacts.push(target.stopped());
                    self.flying.retain(|p| p.id != id);
                }
            }
        }
        impacts
    }
}

enum Chase {
    Flying,
    Reached,
    Over,
}

impl Projectile {
    fn is_target_for_ciws(&self) -> bool {
        matches!(self.munition.role, Role::AntiShip | Role::Aircraft)
    }

    /// What it means that this was hit in the air.
    fn stopped(&self) -> Impact {
        let (id, side) = (self.id, self.side);
        match self.is_aircraft() {
            true => Impact::Aircraft { id, side },
            false => Impact::ShotDown { side },
        }
    }

    fn speed_now(&self) -> f32 {
        // Missiles need a few seconds to get going, small ones less.
        let time = match self.munition.role {
            Role::PointDefence => 1.5,
            _ => 4.0,
        };
        let acceleration = self.munition.speed / time;
        (35.0 + acceleration * self.age).min(self.munition.speed)
    }

    fn advance(&mut self, dt: f32, wanted: Vec3, turn: f32) {
        let speed = self.speed_now();
        let direction = turn_towards(self.velocity, wanted, turn * dt);
        self.velocity = direction * speed;
        self.position += self.velocity * dt;
        self.flown += speed * dt;
    }

    fn smoke(&mut self, dt: f32, effects: &mut Effects) {
        let engine = if self.is_boosting() {
            Engine::Booster
        } else if matches!(self.target, Target::Missile(_) | Target::Decoy(_)) {
            Engine::None
        } else {
            Engine::Jet
        };
        effects.missile(self.position, self.velocity, engine, dt);
        if engine != Engine::Booster {
            return;
        }
        let spacing = (self.velocity.length() * 0.04).max(5.0);
        if self.trail.distance(self.position) > spacing {
            effects.trail(self.trail, self.position);
            self.trail = self.position;
        }
    }

    /// An interceptor going after a missile.
    fn chase(
        &mut self,
        dt: f32,
        target: Option<&(u32, Vec3, Vec3)>,
        effects: &mut Effects,
    ) -> Chase {
        let Some((_, position, velocity)) = target else {
            return Chase::Over;
        };
        if self.flown > self.munition.range {
            return Chase::Over;
        }
        let way = *position - self.position;
        let closing = (*velocity - self.velocity).length();
        // Those of the last line of defence leave their launcher at an angle.
        let boost = match self.munition.role {
            Role::PointDefence => 0.2,
            _ => BOOST,
        };
        if self.age > boost && way.length() < (closing * dt * 1.5).max(20.0) {
            self.position = *position;
            return Chase::Reached;
        }
        let time = way.length() / closing.max(100.0);
        let wanted = if self.age < boost {
            self.velocity.with_y(self.velocity.y.max(20.0))
        } else {
            let lead = way + *velocity * time;
            // Don't fly into the sea on the way to a low target.
            let low = self.position.y < 30.0 && way.length() > 2000.0;
            if low {
                lead.with_y(lead.y.max(0.0))
            } else {
                lead
            }
        };
        self.advance(dt, wanted, 1.6);
        self.position.y = self.position.y.max(2.0);
        self.smoke(dt, effects);
        Chase::Flying
    }

    /// The rocket is there, and what it carried goes into the water.
    fn drop_torpedo(&mut self, effects: &mut Effects, random: &mut Random) {
        let Some(torpedo) = self.munition.torpedo.clone() else {
            return;
        };
        self.will_miss = !random.chance(torpedo.hit_chance);
        let heading = Vec3::new(self.velocity.x, 0.0, self.velocity.z).normalize_or(Vec3::X);
        self.velocity = heading * torpedo.speed;
        self.position.y = 0.0;
        effects.splash(self.position, 10.0);
        self.munition = torpedo;
        (self.age, self.flown, self.passed) = (0.0, 0.0, None);
        self.noticed = [f32::MAX; 2]; // nobody has heard it yet
    }

    /// A missile or torpedo looking for a ship. Returns false when it is gone.
    #[allow(clippy::too_many_arguments, reason = "all of it is needed")]
    fn seek(
        &mut self,
        dt: f32,
        fleet: &Fleet,
        seabed: &Seabed,
        decoys: &Decoys,
        effects: &mut Effects,
        impacts: &mut Vec<Impact>,
        random: &mut Random,
    ) -> bool {
        let is_torpedo = self.is_torpedo();
        let here = self.flat();
        let heading = Vec2::new(self.velocity.x, self.velocity.z).normalize_or_zero();
        let mut target = self.target.clone();
        let Target::Ship {
            aim,
            velocity,
            locked,
        } = &mut target
        else {
            return false;
        };
        *aim += *velocity * dt;
        if let Some(index) = *locked {
            let ship = &fleet.ships[index];
            if ship.damage.is_lost() {
                *locked = None;
            } else if !self.sees_through(decoys, here, ship.position) {
                // Flies on to where the ship should be.
                *aim = ship.position;
                *velocity = ship.forward() * ship.speed;
                *locked = None;
            }
        }
        let ready = !self.lured && self.is_attack() && (self.age > BOOST * 3.0 || is_torpedo);
        if locked.is_none()
            && ready
            && here.distance(*aim) < self.munition.seeker_range * radar::BRIGHTEST
        {
            let height = self.position.y.max(8.0);
            let found = fleet.ships.iter().enumerate().filter(|(index, ship)| {
                let way = ship.position - here;
                // It can't tell an enemy from somebody who happens to be there.
                fleet.side_of(*index).is_some_and(|side| side != self.side)
                    && !ship.damage.is_lost()
                    && (is_torpedo || !ship.is_submerged())
                    && way.length() < self.munition.seeker_range * self.brightness(ship)
                    && heading.dot(way.normalize_or_zero()) > 0.6
                    && self.sees_through(decoys, here, ship.position)
                    && (is_torpedo
                        || sensors::is_clear(
                            seabed,
                            here.extend(height),
                            ship.position.extend(15.0),
                        ))
            });
            *locked = found
                .min_by(|a, b| {
                    // Radars take the brighter of two that are about as close.
                    let distance = |ship: &Ship| {
                        let away = ship.position.distance(*aim) + CLOSE_TOGETHER;
                        away / self.brightness(ship)
                    };
                    distance(a.1).total_cmp(&distance(b.1))
                })
                .map(|(index, _)| index);
        }

        let mut to_target = f32::MAX;
        let goal = match *locked {
            Some(index) => {
                let ship = &fleet.ships[index];
                to_target = here.distance(ship.position);
                let time = to_target / self.munition.speed;
                Some(ship.position + ship.forward() * ship.speed * time.min(60.0))
            }
            None => (self.passed.is_none()).then_some(*aim),
        };
        if locked.is_some() {
            self.passed = None;
        } else if self.passed.is_none() && here.distance(*aim) < 400.0 {
            self.passed = Some(self.flown);
        }
        let locked = *locked;
        self.target = target;
        let search = if self.lured {
            BEYOND_DECOY
        } else {
            SEARCH.min(self.munition.range)
        };
        let spent = self
            .passed
            .is_some_and(|passed| self.flown - passed > search);
        if spent || self.flown > self.munition.range {
            effects.splash(self.position.with_y(0.0), 8.0);
            return false;
        }

        let towards = goal.map_or(heading, |goal| (goal - here).normalize_or(heading));
        if is_torpedo {
            self.advance(dt, Vec3::new(towards.x, 0.0, towards.y), 0.18);
            let wanted = match locked {
                Some(index) => fleet.ships[index].depth + TORPEDO_DEPTH,
                None if self.position.y < -MUFFLED => SEARCH_DEPTH,
                None => TORPEDO_DEPTH,
            };
            let climb = TORPEDO_CLIMB * dt;
            self.position.y += (-wanted - self.position.y).clamp(-climb, climb);
            self.next_puff -= dt;
            if self.next_puff <= 0.0 && self.position.y > -MUFFLED {
                self.next_puff = 0.5;
                effects.bubbles(self.position.with_y(0.3));
            }
        } else {
            let boosting = self.age < BOOST;
            let wanted = if boosting {
                self.velocity.with_y(self.velocity.y.max(20.0))
            } else {
                let ground = [0.0, 300.0, 700.0, 1200.0]
                    .iter()
                    .filter_map(|ahead| seabed.height(here + heading * *ahead))
                    .fold(f32::MIN, f32::max);
                let over_land = if ground > 0.0 {
                    ground + TERRAIN_CLEARANCE
                } else {
                    0.0
                };
                let altitude = self.munition.altitude.max(over_land);
                let slope = ((altitude - self.position.y) / 250.0).clamp(-0.4, 0.8);
                Vec3::new(towards.x, slope, towards.y)
            };
            // The booster can turn sharply; wings can't.
            let turn = if self.age < 5.0 { 1.2 } else { 0.35 };
            self.advance(dt, wanted, turn);
            let lowest = self.munition.altitude * 0.7;
            if self.age > BOOST {
                self.position.y = self.position.y.max(lowest);
            }
            self.smoke(dt, effects);
        }

        let ground = seabed.height(self.flat()).unwrap_or(f32::MIN);
        if ground > self.position.y {
            effects.explosion(self.position, 15.0);
            return false;
        }
        if self.will_miss && to_target < 120.0 {
            if is_torpedo && self.position.y < -MUFFLED {
                return false;
            }
            effects.splash(self.position.with_y(0.0), 14.0);
            return false;
        }
        if let Some(index) = locked {
            let ship = &fleet.ships[index];
            let step = self.velocity * dt;
            // Look at the middle of the step too, or fast missiles skip hulls.
            let touched = [0.5, 1.0].iter().find_map(|share| {
                let at = self.position - step * (1.0 - share);
                place_on_ship(ship, Vec2::new(at.x, at.z), 2.0)
            });
            if let Some((along, across)) = touched {
                let height = if is_torpedo { 0.5 } else { 5.0 };
                let at = Vec3::new(self.position.x, height, self.position.z);
                effects.noise(Kind::Hit, at, 1.0);
                if ship.depth < MUFFLED {
                    effects.explosion(at, 22.0);
                }
                if is_torpedo {
                    let size = 30.0 / (1.0 + ship.depth / 60.0);
                    effects.splash(at.with_y(0.5), size);
                }
                let across = if across == 0.0 {
                    random.spread()
                } else {
                    across
                };
                impacts.push(Impact::Ship {
                    ship: index,
                    hit: Hit {
                        warhead: self.munition.warhead,
                        below_water: is_torpedo,
                        along,
                        across,
                    },
                    munition: self.munition.clone(),
                    by: self.side,
                });
                return false;
            }
        }
        true
    }
}

impl Shell {
    fn position(&self) -> Vec3 {
        let share = self.age / self.flight_time;
        let to = Vec3::new(self.to.x, 0.0, self.to.y);
        // The height of a thrown object is a parabola.
        let rise = 0.5 * GRAVITY * self.age * (self.flight_time - self.age);
        self.from.lerp(to, share) + Vec3::Y * rise
    }

    fn velocity(&self) -> Vec3 {
        let to = Vec3::new(self.to.x, 0.0, self.to.y);
        let rise = GRAVITY * (self.flight_time * 0.5 - self.age);
        (to - self.from) / self.flight_time + Vec3::Y * rise
    }

    fn land(&self, fleet: &Fleet, effects: &mut Effects, impacts: &mut Vec<Impact>) {
        let small = self.munition.warhead < 1.0;
        let struck = fleet.ships.iter().enumerate().find_map(|(index, ship)| {
            let side = fleet.side_of(index);
            let is_safe = ship.damage.is_lost() || ship.is_submerged();
            if side.is_none_or(|side| side == self.side) || is_safe {
                return None;
            }
            // Shells come in at an angle, so they also hit what stands up.
            place_on_ship(ship, self.to, 6.0).map(|place| (index, place))
        });
        let at = Vec3::new(self.to.x, 0.0, self.to.y);
        let Some((ship, (along, across))) = struck else {
            effects.splash(at, if small { 1.0 } else { 6.0 });
            return;
        };
        effects.explosion(at.with_y(8.0), if small { 1.0 } else { 6.0 });
        impacts.push(Impact::Ship {
            ship,
            hit: Hit {
                warhead: self.munition.warhead,
                below_water: false,
                along,
                across,
            },
            munition: self.munition.clone(),
            by: self.side,
        });
    }
}

/// From `[starboard, up, forward]` to the axes of a ship that points north.
pub fn on_ship(position: Vec3) -> Vec3 {
    Vec3::new(position.x, position.y, -position.z)
}

/// Metres towards the bow and starboard from the middle of the ship, if the
/// place is within the hull.
fn place_on_ship(ship: &Ship, place: Vec2, margin: f32) -> Option<(f32, f32)> {
    let way = place - ship.position;
    let forward = ship.forward();
    let along = way.dot(forward);
    let across = forward.perp_dot(way);
    let inside = along.abs() < ship.hull.length * 0.5 + margin
        && across.abs() < ship.hull.beam * 0.5 + margin;
    inside.then_some((along, across))
}

/// A direction of length 1, turned by at most `angle` radians.
fn turn_towards(from: Vec3, to: Vec3, angle: f32) -> Vec3 {
    let from = from.normalize_or(Vec3::Y);
    let to = to.normalize_or(from);
    let between = from.angle_between(to);
    if between <= angle {
        return to;
    }
    // Opposite directions have no unique way around; any will do.
    let axis = from
        .cross(to)
        .try_normalize()
        .unwrap_or(from.any_orthonormal_vector());
    (Quat::from_axis_angle(axis, angle) * from).normalize()
}
