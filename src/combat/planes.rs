//! Planes that a side can call from an airbase far away. They are too large for
//! any ship, so they are a group of their own: they fly in from outside the map,
//! watch all ships far around with their radar, listen with buoys that they drop
//! into the water, and stay for hours. They can be ordered to attack, and other
//! groups can ask them to. That needs approval like all shooting: see
//! `fire_control.rs`.
//!
//! How many there are is limited: they are bought with the task force, or given
//! by the level.

use std::f32::consts::{PI, TAU};
use std::rc::Rc;

use glam::{Quat, Vec2, Vec3};

use crate::combat::evasion::{self, Evasion, Prey};
use crate::combat::fire_control::PLANE_REACH;
use crate::combat::projectiles::{NOBODY, Projectile, Projectiles, Target};
use crate::combat::random::Random;
use crate::combat::sensors::{Contact, Picture};
use crate::combat::weapons::{Airframe, Munition, Role};
use crate::data::{BuoyDef, ShipClass, Side, limits};
use crate::effects::Effects;
use crate::fleet::Fleet;
use crate::navigation::Seabed;

/// Seconds until one is in the air after it was called.
const SCRAMBLE: f32 = 90.0;
/// Metres from the middle of the map, in x or z, at which they come and go.
const EDGE: f32 = 62_000.0;
/// Metres above the sea: while it only watches, while searching, while dropping
/// something, and while dodging a missile.
const WATCH_HEIGHT: f32 = 3000.0;
const PATROL_HEIGHT: f32 = 600.0;
const DROP_HEIGHT: f32 = 110.0;
const EVASIVE_HEIGHT: f32 = 70.0;
/// Metres that it keeps above land, and never goes below.
const CLEARANCE: f32 = 300.0;
const LOWEST: f32 = 60.0;
/// Shares of its full speed: on the way, while searching, and in an attack.
const CRUISE: f32 = 0.9;
const SEARCH: f32 = 0.5;
const ATTACK: f32 = 0.42;
/// Metres from where it is needed from which it slows down.
const NEARLY_THERE: f32 = 16_000.0;
/// Metres per second squared, and per second.
const ACCELERATION: f32 = 3.0;
const CLIMB: f32 = 16.0;
const GRAVITY: f32 = 9.81;
/// Radians that it leans into a turn, and how fast it rolls.
const BANK: f32 = 0.55;
const EVASIVE_BANK: f32 = 1.05;
const ROLL: f32 = 0.35;
/// It can't turn towards something this many turning radii away or closer, so
/// it flies on first if it isn't in front of it, by this many radians.
const TOO_CLOSE: f32 = 2.4;
const AHEAD: f32 = 0.6;

/// Metres around the place it was sent to in which it searches first, and in how
/// many places it drops buoys there. After that it goes on further out, just as
/// densely, until it has been to all of its places.
pub const SEARCH_RADIUS: f32 = 15_000.0;
const PLACES: u32 = 16;
const ALL_PLACES: u32 = 128;
/// Metres from another buoy at which one more is of no use: in a search, and
/// around a submarine.
const SPACING: f32 = 3500.0;
const CLOSE_SPACING: f32 = 1300.0;
/// Metres around the place where a submarine should be in which it drops them.
const NEAREST_RING: f32 = 1600.0;
const FURTHEST_RING: f32 = 4500.0;
/// Metres from its area from which it goes after a submarine that was noticed,
/// and seconds after which that is old news.
const INTEREST: f32 = 45_000.0;
const STALE: f32 = 900.0;
/// Metres from the area of the enemy's plane at which a submarine is worth
/// sending it somewhere else.
const MOVE_ON: f32 = 14_000.0;
/// Metres of water that a buoy needs.
const BUOY_DEPTH: f32 = 20.0;
/// Metres at which it has reached a place.
const IN_PLACE: f32 = 500.0;
/// Metres from a submarine at which it drops a torpedo. The position has to be
/// known to within the second number.
const DROP_DISTANCE: f32 = 450.0;
const DROP_ERROR: f32 = 800.0;
/// Buoys that it drops to find its target, and seconds that it then listens.
const TRIES: u32 = 7;
const LISTEN: f32 = 150.0;
/// Share of the range of a missile at which it fires.
const FIRING_RANGE: f32 = 0.8;
/// Seconds between two shots.
const NEXT_SHOT: f32 = 3.0;
/// Seconds after which it thinks again about where to drop a buoy.
const DECIDE: f32 = 4.0;
/// The chance that a missile can't follow its last turn. It is a big target.
const DODGE: f32 = 0.2;
/// Metres that it keeps outside the reach of the missiles of enemy warships, unless
/// it is sent closer. Until it knows what type they are, it expects the worst.
const RESPECT: f32 = 14_000.0;
/// How far it looks for a safe place, towards its airbase, and in which steps.
const FURTHEST: f32 = 150_000.0;
const STEP: f32 = 4000.0;
/// Metres ahead of the fleet at which it searches if nothing is known.
const IN_FRONT: f32 = 22_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    /// At the airbase, waiting to be called.
    Ready,
    /// The airbase needs this many more seconds until it can send another.
    Serviced(f32),
    /// Called, and in the air in this many seconds.
    Starting(f32),
    Airborne,
    /// Hit, and on its way down.
    Falling,
}

/// Instead of the index of a group, for a plane that asks for itself.
pub const ITSELF: usize = usize::MAX;

/// An attack that was approved.
#[derive(Clone, Debug)]
pub struct Strike {
    /// The group that asked for it, or `ITSELF`.
    pub group: usize,
    pub contact: u32,
    munition: Rc<Munition>,
    left: u32,
    /// Buoys that it dropped to find the target, and how long it has listened.
    tries: u32,
    listened: f32,
}

/// What a side can call, and the plane that is there now.
pub struct Plane {
    pub airframe: Rc<Airframe>,
    pub side: Side,
    pub state: State,
    /// How many more times one can come.
    pub sorties: u32,
    pub position: Vec3,
    pub velocity: Vec3,
    /// Radians, as for ships.
    heading: f32,
    speed: f32,
    /// Nose up and right wing down, in radians.
    pitch: f32,
    bank: f32,
    /// Seconds that it can stay once it has arrived.
    pub fuel: f32,
    pub load: Vec<(Rc<Munition>, u32)>,
    pub buoys: u32,
    pub evasion: Evasion,
    pub strike: Option<Strike>,
    /// The contact that it was ordered to attack. It asks before it fires.
    pub attack: Option<u32>,
    /// The middle of where it searches.
    pub area: Option<Vec2>,
    /// It was sent there although warships can reach it there.
    is_bold: bool,
    /// Where it waits instead, because of warships.
    refuge: Option<Vec2>,
    is_leaving: bool,
    has_arrived: bool,
    /// Compass direction in which the airbase is, in radians.
    from: f32,
    /// Its number among the projectiles while it is in the air.
    flight: Option<u32>,
    /// Where it drops its next buoy. It thinks about that again after so many
    /// seconds.
    next_place: Option<Place>,
    decides_in: f32,
    /// The places of its search where it has been, one bit for each.
    searched: u128,
    /// How many buoys it has dropped around submarines.
    leg: u32,
    next_shot: f32,
}

/// Where a plane wants to drop a buoy.
#[derive(Clone, Copy, Debug)]
struct Place {
    at: Vec2,
    number: u32,
    /// Around a submarine, not in its area.
    is_hunt: bool,
}

/// Listens for submarines where it was dropped.
pub struct Buoy {
    pub side: Side,
    pub position: Vec2,
    pub kind: BuoyDef,
    /// Seconds until it sinks.
    left: f32,
}

/// What it does at the moment, for the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Ready,
    Serviced,
    Starting,
    OnTheWay,
    Searching,
    /// Enemy warships are too close to where it was sent.
    StandingOff,
    Attacking,
    /// Looks for the target of its attack.
    Locating,
    Evading,
    Leaving,
    Lost,
}

impl Plane {
    /// `from` is the compass direction of the airbase in degrees.
    pub fn new(airframe: Rc<Airframe>, side: Side, sorties: u32, from: f32) -> Self {
        let mut plane = Self {
            side,
            state: State::Ready,
            sorties,
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            heading: 0.0,
            speed: 0.0,
            pitch: 0.0,
            bank: 0.0,
            fuel: 0.0,
            load: Vec::new(),
            buoys: 0,
            evasion: Evasion::new(&airframe),
            strike: None,
            attack: None,
            area: None,
            is_bold: false,
            refuge: None,
            is_leaving: false,
            has_arrived: false,
            from: from.to_radians(),
            flight: None,
            next_place: None,
            decides_in: 0.0,
            searched: 0,
            leg: 0,
            next_shot: 0.0,
            airframe,
        };
        plane.make_ready();
        plane
    }

    /// Another one with everything on board.
    fn make_ready(&mut self) {
        self.state = State::Ready;
        self.fuel = self.airframe.endurance;
        self.load = self.airframe.load.clone();
        self.buoys = self.airframe.buoys.as_ref().map_or(0, |buoys| buoys.count);
        self.evasion = Evasion::new(&self.airframe);
        self.strike = None;
        self.attack = None;
        self.area = None;
        self.refuge = None;
        self.is_leaving = false;
        self.has_arrived = false;
        self.searched = 0;
        self.leg = 0;
        self.bank = 0.0;
        self.pitch = 0.0;
    }

    pub fn flat(&self) -> Vec2 {
        Vec2::new(self.position.x, self.position.z)
    }

    pub fn is_airborne(&self) -> bool {
        self.state == State::Airborne
    }

    /// Is it on its way or here? Then it is one of the groups of its side.
    pub fn is_called(&self) -> bool {
        self.is_there() || matches!(self.state, State::Starting(_))
    }

    /// Is there anything of it to see?
    pub fn is_there(&self) -> bool {
        matches!(self.state, State::Airborne | State::Falling)
    }

    /// Its number among the projectiles while it is in the air.
    pub fn flight(&self) -> Option<u32> {
        self.flight
    }

    pub fn is_chased_by(&self, missile: &Projectile) -> bool {
        self.is_airborne() && evasion::is_chased(self.flight, self.position, missile)
    }

    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_y(-self.heading)
            * Quat::from_rotation_x(self.pitch)
            * Quat::from_rotation_z(-self.bank)
    }

    pub fn rounds(&self, munition: &str) -> u32 {
        let load = self.load.iter().filter(|(m, _)| m.id == munition);
        load.map(|(_, count)| count).sum()
    }

    /// Can it be sent somewhere, from the airbase or from where it is now?
    pub fn can_be_called(&self) -> bool {
        match self.state {
            State::Ready => self.sorties > 0,
            State::Starting(_) => true,
            State::Airborne => !self.is_leaving,
            State::Serviced(_) | State::Falling => false,
        }
    }

    /// Can it still be sent home?
    pub fn can_be_released(&self) -> bool {
        self.is_airborne() && !self.is_leaving
    }

    /// Send it to search somewhere. `is_bold` if enemy missiles don't matter.
    pub fn call(&mut self, place: Vec2, is_bold: bool) {
        if !self.can_be_called() {
            return;
        }
        if self.state == State::Ready {
            self.sorties -= 1;
            self.state = State::Starting(SCRAMBLE);
        }
        self.area = Some(place);
        self.is_bold = is_bold;
        self.refuge = None;
        // The last order counts.
        self.cease_fire();
        self.searched = 0;
        self.decides_in = 0.0;
    }

    /// Ask for permission to attack a contact.
    pub fn order_attack(&mut self, contact: u32) {
        if self.can_be_released() {
            self.strike = None;
            self.attack = Some(contact);
        }
    }

    pub fn cease_fire(&mut self) {
        self.strike = None;
        self.attack = None;
    }

    pub fn release(&mut self) {
        if self.can_be_released() {
            self.is_leaving = true;
            self.cease_fire();
        }
    }

    /// Seconds until it could be at a place.
    pub fn time_to(&self, place: Vec2) -> f32 {
        let speed = self.airframe.speed * CRUISE;
        match self.state {
            State::Airborne => self.flat().distance(place) / speed,
            State::Starting(left) => left + self.entry(place).distance(place) / speed,
            _ => SCRAMBLE + self.entry(place).distance(place) / speed,
        }
    }

    pub fn activity(&self) -> Activity {
        match self.state {
            State::Ready => Activity::Ready,
            State::Serviced(_) => Activity::Serviced,
            State::Starting(_) => Activity::Starting,
            State::Falling => Activity::Lost,
            State::Airborne if self.evasion.is_active() => Activity::Evading,
            State::Airborne if self.is_leaving => Activity::Leaving,
            State::Airborne => match &self.strike {
                Some(strike) if strike.tries > 0 => Activity::Locating,
                Some(_) => Activity::Attacking,
                None if self.refuge.is_some() => Activity::StandingOff,
                None if self.has_arrived => Activity::Searching,
                None => Activity::OnTheWay,
            },
        }
    }

    pub fn can_attack(&self, munition: &Munition) -> bool {
        self.is_airborne()
            && !self.is_leaving
            && self.strike.is_none()
            && self.rounds(&munition.id) > 0
    }

    pub fn attack(&mut self, group: usize, contact: u32, munition: Rc<Munition>, count: u32) {
        self.strike = Some(Strike {
            group,
            contact,
            munition,
            left: count,
            tries: 0,
            listened: 0.0,
        });
    }

    /// Where it enters the map if it is needed at this place.
    fn entry(&self, place: Vec2) -> Vec2 {
        let way = Vec2::new(self.from.sin(), -self.from.cos());
        let to_edge = |place: f32, way: f32| match way.abs() < 1e-3 {
            true => f32::MAX,
            false => (EDGE * way.signum() - place) / way,
        };
        place + way * to_edge(place.x, way.x).min(to_edge(place.y, way.y))
    }

    fn come_in(&mut self) {
        let place = self.area.unwrap_or_default();
        let entry = self.entry(place);
        let way = place - entry;
        self.state = State::Airborne;
        self.position = Vec3::new(entry.x, WATCH_HEIGHT, entry.y);
        self.heading = way.x.atan2(-way.y);
        self.speed = self.airframe.speed * CRUISE;
        self.move_on(0.0);
    }

    fn move_on(&mut self, dt: f32) {
        let forward = Vec2::new(self.heading.sin(), -self.heading.cos()) * self.speed;
        (self.velocity.x, self.velocity.z) = (forward.x, forward.y);
        self.position += self.velocity * dt;
    }

    /// Fly towards a place. Planes can't stop or turn on the spot.
    fn fly(&mut self, dt: f32, goal: Vec2, speed: f32, height: f32) {
        let most_bank = match self.evasion.is_active() {
            true => EVASIVE_BANK,
            false => BANK,
        };
        let change = ACCELERATION * dt;
        self.speed += (speed - self.speed).clamp(-change, change);
        let way = goal - self.flat();
        let turn = way.x.atan2(-way.y) - self.heading;
        let mut turn = (turn + PI).rem_euclid(TAU) - PI;
        let radius = self.speed * self.speed / (GRAVITY * BANK.tan());
        if way.length() < radius * TOO_CLOSE && turn.abs() > AHEAD {
            turn = 0.0;
        }
        let bank = (turn * 1.6).clamp(-most_bank, most_bank);
        let roll = ROLL * dt * most_bank / BANK;
        self.bank += (bank - self.bank).clamp(-roll, roll);
        self.heading += GRAVITY * self.bank.tan() / self.speed.max(40.0) * dt;

        let climb = ((height - self.position.y) * 0.12).clamp(-CLIMB, CLIMB);
        let change = GRAVITY * 0.3 * dt;
        self.velocity.y += (climb - self.velocity.y).clamp(-change, change);
        self.move_on(dt);
        let pitch = (self.velocity.y / self.speed.max(40.0)).atan() + 0.035;
        self.pitch += (pitch - self.pitch) * (dt * 1.5).min(1.0);
    }

    /// This high above the sea, or higher above the land ahead.
    fn height(&self, wanted: f32, seabed: &Seabed) -> f32 {
        let velocity = Vec2::new(self.velocity.x, self.velocity.z);
        let ground = (0..10)
            .filter_map(|step| seabed.height(self.flat() + velocity * step as f32 * 9.0))
            .fold(0.0, f32::max);
        match ground > 0.0 {
            true => wanted.max(ground + CLEARANCE),
            false => wanted,
        }
    }

    /// Where a buoy would hear more than those that are there already.
    fn is_useful(&self, at: Vec2, spacing: f32, buoys: &[Buoy], seabed: &Seabed) -> bool {
        let is_deep = seabed.height(at).is_none_or(|ground| ground < -BUOY_DEPTH);
        let mut own = buoys.iter().filter(|buoy| buoy.side == self.side);
        is_deep && !own.any(|buoy| buoy.position.distance(at) < spacing)
    }

    /// The next buoy close to a submarine.
    fn place_around(&self, contact: &Contact, buoys: &[Buoy], seabed: &Seabed) -> Option<Place> {
        let numbers = self.leg..self.leg + PLACES;
        let mut places = numbers.map(|number| Place {
            at: contact.position + spiral(number).normalize() * ring(contact),
            number,
            is_hunt: true,
        });
        places.find(|place| self.is_useful(place.at, CLOSE_SPACING, buoys, seabed))
    }

    /// Does it dare to go there?
    fn is_allowed(&self, place: Vec2, area: Vec2, picture: &Picture) -> bool {
        let is_sent_there = self.is_bold && place.distance(area) < SEARCH_RADIUS;
        is_sent_there || !is_risky(place, picture)
    }

    /// The closest safe place in the direction of its airbase, if it can't go to its
    /// area.
    fn find_refuge(&self, area: Vec2, picture: &Picture) -> Option<Vec2> {
        if self.is_allowed(area, area, picture) {
            return None;
        }
        let way = Vec2::new(self.from.sin(), -self.from.cos());
        let steps = (1..=(FURTHEST / STEP) as u32).map(|step| area + way * step as f32 * STEP);
        let mut safe = steps.clone().filter(|place| !is_risky(*place, picture));
        safe.next().or(steps.last())
    }

    /// The submarine that it goes after by itself.
    fn quarry<'a>(&self, area: Vec2, picture: &'a Picture) -> Option<&'a Contact> {
        let contacts = picture.contacts.iter();
        contacts
            .filter(|c| c.class == Some(ShipClass::Submarine) && c.age < STALE)
            .filter(|c| c.position.distance(area) < INTEREST)
            .filter(|c| self.is_allowed(c.position, area, picture))
            .min_by(|a, b| a.error.total_cmp(&b.error))
    }

    /// The next buoy of its search.
    fn place_to_search(
        &self,
        area: Vec2,
        picture: &Picture,
        buoys: &[Buoy],
        seabed: &Seabed,
    ) -> Option<Place> {
        let is_good = |at: Vec2| {
            at.abs().max_element() < limits::POSITION
                && self.is_useful(at, SPACING, buoys, seabed)
                && self.is_allowed(at, area, picture)
        };
        let current = self.next_place.filter(|place| !place.is_hunt);
        if let Some(current) = current.filter(|place| is_good(place.at)) {
            return Some(current);
        }
        // The closest ones first, but also those close to the middle.
        let effort = |at: Vec2| at.distance(self.flat()) + at.distance(area);
        (0..ALL_PLACES)
            .filter(|number| self.searched & 1 << number == 0)
            .map(|number| (number, area + spiral(number) * SEARCH_RADIUS))
            .filter(|(_, at)| is_good(*at))
            .min_by(|a, b| effort(a.1).total_cmp(&effort(b.1)))
            .map(|(number, at)| Place {
                at,
                number,
                is_hunt: false,
            })
    }

    /// Returns the buoy if one could be dropped here.
    fn drop_buoy(&mut self, seabed: &Seabed, effects: &mut Effects) -> Option<Buoy> {
        let kind = self.airframe.buoys.clone()?;
        let at = self.flat();
        let is_deep = seabed.height(at).is_none_or(|ground| ground < -BUOY_DEPTH);
        if self.buoys == 0 || !is_deep {
            return None;
        }
        self.buoys -= 1;
        effects.splash(Vec3::new(at.x, 0.0, at.y), 3.0);
        Some(Buoy {
            side: self.side,
            position: at,
            left: kind.life * 60.0,
            kind,
        })
    }
}

/// Let all of them do what they were told. Returns what to tell each side.
pub fn update(
    dt: f32,
    fleet: &mut Fleet,
    pictures: &[Picture; 2],
    seabed: &Seabed,
    projectiles: &mut Projectiles,
    effects: &mut Effects,
    random: &mut Random,
) -> Vec<(Side, String)> {
    let mut reports = Vec::new();
    fleet.buoys.retain_mut(|buoy| {
        buoy.left -= dt;
        buoy.left > 0.0
    });
    for plane in &mut fleet.planes {
        // Attacks end when they are called off.
        let is_wanted = |strike: &Strike| {
            let group = fleet.groups.get(strike.group);
            let order = group.map_or(plane.attack, |group| group.attack);
            order == Some(strike.contact)
        };
        if !plane.strike.as_ref().is_some_and(is_wanted) {
            plane.strike = None;
        }
        let is_on_own_strike = |plane: &Plane| {
            let strike = plane.strike.as_ref();
            strike.is_some_and(|strike| strike.group == ITSELF)
        };
        let was_on_strike = is_on_own_strike(plane);
        let picture = &pictures[plane.side as usize % pictures.len()];
        let text = step(
            plane,
            dt,
            picture,
            &mut fleet.buoys,
            seabed,
            projectiles,
            effects,
            random,
        );
        if was_on_strike && !is_on_own_strike(plane) {
            plane.attack = None; // it is done
        }
        if let Some(text) = text {
            reports.push((plane.side, format!("{} {text}", plane.airframe.name)));
        }
        let place = (plane.position, plane.velocity);
        plane.flight = projectiles.follow(
            plane.flight,
            plane.is_airborne().then_some(place),
            plane.side,
            NOBODY,
            &plane.airframe.target,
        );
    }
    reports
}

/// The plane with this number among the projectiles was hit. Returns what to
/// tell its side.
pub fn shot_down(flight: u32, fleet: &mut Fleet, effects: &mut Effects) -> Option<String> {
    let mut planes = fleet.planes.iter_mut();
    let plane = planes.find(|plane| plane.flight == Some(flight))?;
    effects.explosion(plane.position, 18.0);
    plane.state = State::Falling;
    plane.cease_fire();
    Some(format!("{} was shot down", plane.airframe.name))
}

/// Returns news for its side.
#[allow(clippy::too_many_arguments, reason = "all of it is needed")]
fn step(
    plane: &mut Plane,
    dt: f32,
    picture: &Picture,
    buoys: &mut Vec<Buoy>,
    seabed: &Seabed,
    projectiles: &mut Projectiles,
    effects: &mut Effects,
    random: &mut Random,
) -> Option<String> {
    match &mut plane.state {
        State::Ready => return None,
        State::Serviced(left) => {
            *left -= dt;
            if *left <= 0.0 {
                plane.make_ready();
                let more = plane.sorties > 0;
                return more.then(|| "is ready at the airbase again".into());
            }
            return None;
        }
        State::Starting(left) => {
            *left -= dt;
            if *left <= 0.0 {
                plane.come_in();
            }
            return None;
        }
        State::Falling => {
            plane.velocity.y -= GRAVITY * 0.8 * dt;
            plane.bank += 0.7 * dt;
            plane.pitch = (plane.pitch - 0.25 * dt).max(-1.1);
            plane.move_on(dt);
            if random.chance(dt * 12.0) {
                effects.fire(plane.position, 1.0);
            }
            let ground = seabed.height(plane.flat()).unwrap_or(0.0).max(0.0);
            if plane.position.y < ground {
                let at = plane.position.with_y(ground);
                effects.explosion(at, 22.0);
                if ground <= 0.0 {
                    effects.splash(at, 30.0);
                }
                plane.state = State::Serviced(plane.airframe.turnaround);
            }
            return None;
        }
        State::Airborne => {}
    }

    plane.next_shot -= dt;
    let was_evading = plane.evasion.is_active();
    let prey = Prey {
        flight: plane.flight,
        position: plane.position,
        velocity: plane.velocity,
        dodge: DODGE,
    };
    let evasion = &mut plane.evasion;
    let is_chased = evasion.watch(dt, &prey, projectiles, effects, random);
    let news = if plane.evasion.is_active() {
        // Down to the sea and across the way of the missile.
        let away = (plane.flat() - plane.evasion.threat).normalize_or(Vec2::X);
        let course = Vec2::new(plane.velocity.x, plane.velocity.z);
        let across = away.perp() * away.perp().dot(course).signum();
        let goal = plane.flat() + (across + away * 0.6) * 20_000.0;
        let height = plane.height(EVASIVE_HEIGHT, seabed);
        plane.fly(dt, goal, plane.airframe.speed, height);
        (is_chased && !was_evading).then(|| "has a missile coming at it, evading".into())
    } else {
        act(
            plane,
            dt,
            picture,
            buoys,
            seabed,
            projectiles,
            effects,
            random,
        )
    };
    let ground = seabed.height(plane.flat()).filter(|ground| *ground > 0.0);
    if let Some(ground) = ground {
        plane.position.y = plane.position.y.max(ground + LOWEST);
    }
    news
}

/// What it does when nobody shoots at it.
#[allow(clippy::too_many_arguments, reason = "all of it is needed")]
fn act(
    plane: &mut Plane,
    dt: f32,
    picture: &Picture,
    buoys: &mut Vec<Buoy>,
    seabed: &Seabed,
    projectiles: &mut Projectiles,
    effects: &mut Effects,
    random: &mut Random,
) -> Option<String> {
    let full = plane.airframe.speed;
    let mut news = None;
    if plane.has_arrived {
        plane.fuel -= dt;
        if plane.fuel <= 0.0 && !plane.is_leaving {
            plane.release();
            news = Some("is low on fuel and flies home".into());
        }
    }
    if plane.is_leaving {
        let goal = plane.entry(plane.flat());
        let height = plane.height(WATCH_HEIGHT, seabed);
        plane.fly(dt, goal + (goal - plane.flat()), full * CRUISE, height);
        if plane.flat().abs().max_element() > EDGE {
            plane.state = State::Serviced(plane.airframe.turnaround);
        }
        return news;
    }
    if plane.strike.is_some() {
        return strike(
            plane,
            dt,
            &picture.contacts,
            buoys,
            seabed,
            projectiles,
            effects,
            random,
        );
    }
    let area = plane.area.unwrap_or_else(|| plane.flat());
    let is_at = |goal: Vec2| plane.flat().distance(goal) < SEARCH_RADIUS;
    let is_here = is_at(area) || plane.refuge.is_some_and(is_at);
    if !plane.has_arrived && is_here {
        plane.has_arrived = true;
        news = Some("has arrived".into());
    }
    let submarine = plane.quarry(area, picture);
    plane.decides_in -= dt;
    if plane.decides_in <= 0.0 {
        plane.decides_in = DECIDE;
        let was_safe = plane.refuge.is_none();
        plane.refuge = plane.find_refuge(area, picture);
        if was_safe && plane.refuge.is_some() {
            news = Some("keeps out of reach of enemy warships and watches them from there".into());
        }
        plane.next_place = match submarine {
            _ if plane.buoys == 0 => None,
            Some(contact) => plane.place_around(contact, buoys, seabed),
            None => plane.place_to_search(area, picture, buoys, seabed),
        };
    }
    let next = plane.next_place;
    let goal = match next {
        Some(next) => next.at,
        // All around with its radar.
        None => {
            let area = plane.refuge.unwrap_or(area);
            let middle = submarine.map_or(area, |contact| contact.position);
            let out = (plane.flat() - middle).normalize_or(Vec2::X);
            middle + Vec2::from_angle(0.6).rotate(out) * SEARCH_RADIUS * 0.5
        }
    };
    let speed = match plane.flat().distance(goal) > NEARLY_THERE {
        true => CRUISE,
        false => SEARCH,
    };
    let wanted = match next {
        Some(_) => PATROL_HEIGHT,
        None => WATCH_HEIGHT,
    };
    let height = plane.height(wanted, seabed);
    let is_near = plane.flat().distance(goal) < IN_PLACE;
    plane.fly(dt, goal, full * speed, height);
    if let Some(next) = next.filter(|_| is_near) {
        match next.is_hunt {
            true => plane.leg = next.number + 1,
            false => plane.searched |= 1 << next.number,
        }
        (plane.next_place, plane.decides_in) = (None, 0.0);
        buoys.extend(plane.drop_buoy(seabed, effects));
    }
    news
}

/// Places that are spread evenly around the middle. The first `PLACES` are within
/// a distance of 1.
fn spiral(place: u32) -> Vec2 {
    let distance = ((place as f32 + 0.5) / PLACES as f32).sqrt();
    Vec2::from_angle(place as f32 * 2.4) * distance
}

/// Would a plane there be in reach of the enemy warships that its side knows of?
pub fn is_risky(place: Vec2, picture: &Picture) -> bool {
    picture.contacts.iter().any(|contact| {
        let reach = contact.reach.unwrap_or(PLANE_REACH).min(PLANE_REACH);
        contact.class == Some(ShipClass::Warship)
            && reach > 0.0
            && contact.position.distance(place) < reach + RESPECT
    })
}

/// Metres around a submarine at which to drop buoys.
fn ring(contact: &Contact) -> f32 {
    (contact.error * 0.7).clamp(NEAREST_RING, FURTHEST_RING)
}

/// Make sure where the target is, get close enough, and fire.
#[allow(clippy::too_many_arguments, reason = "all of it is needed")]
fn strike(
    plane: &mut Plane,
    dt: f32,
    contacts: &[Contact],
    buoys: &mut Vec<Buoy>,
    seabed: &Seabed,
    projectiles: &mut Projectiles,
    effects: &mut Effects,
    random: &mut Random,
) -> Option<String> {
    let mut order = plane.strike.take()?;
    let contact = contacts.iter().find(|contact| contact.id == order.contact);
    let Some(contact) = contact else {
        return Some(format!("lost contact {}", order.contact));
    };
    let full = plane.airframe.speed;
    let is_torpedo = order.munition.role == Role::Torpedo;
    let distance = plane.flat().distance(contact.position);
    if is_torpedo && contact.error > DROP_ERROR {
        // All around the place where it should be.
        let turn = Vec2::from_angle(order.tries as f32 * 2.4);
        let is_waiting = order.tries >= TRIES || plane.buoys == 0;
        let goal = contact.position + turn * ring(contact);
        let speed = match distance > NEARLY_THERE {
            true => CRUISE,
            false => SEARCH,
        };
        let height = plane.height(DROP_HEIGHT * 2.0, seabed);
        plane.fly(dt, goal, full * speed, height);
        if is_waiting {
            order.listened += dt;
            if order.listened > LISTEN {
                return Some(format!("can't find contact {}", order.contact));
            }
        }
        if plane.flat().distance(goal) < IN_PLACE {
            order.tries += 1;
            if !is_waiting {
                buoys.extend(plane.drop_buoy(seabed, effects));
            }
        }
        plane.strike = Some(order);
        return None;
    }

    let (goal, is_close) = match is_torpedo {
        true => {
            let ahead = contact.velocity * (distance / full);
            (contact.position + ahead, distance < DROP_DISTANCE)
        }
        false => {
            let range = order.munition.range * FIRING_RANGE;
            let is_close = distance < range && distance > order.munition.min_range;
            (contact.position, is_close)
        }
    };
    let speed = match is_torpedo && distance < NEARLY_THERE {
        true => ATTACK,
        false => CRUISE,
    };
    let wanted = match is_torpedo && distance < NEARLY_THERE * 0.6 {
        true => DROP_HEIGHT,
        false => PATROL_HEIGHT,
    };
    let height = plane.height(wanted, seabed);
    plane.fly(dt, goal, full * speed, height);
    let is_low = !is_torpedo || plane.position.y < DROP_HEIGHT * 2.0;
    let is_known = is_torpedo || contact.error < order.munition.seeker_range;
    if !is_close || !is_low || !is_known || plane.next_shot > 0.0 {
        plane.strike = Some(order);
        return None;
    }

    let mut load = plane.load.iter_mut();
    let round = load.find(|(munition, count)| munition.id == order.munition.id && *count > 0);
    let (_, count) = round?;
    *count -= 1;
    order.left = order.left.saturating_sub(1);
    plane.next_shot = NEXT_SHOT;
    let mut from = plane.position - Vec3::Y * 3.0;
    let direction = plane.velocity.normalize_or(Vec3::X);
    if is_torpedo {
        from.y = 0.0;
        effects.splash(from, 9.0);
    } else {
        effects.launch(from, direction);
    }
    projectiles.launch(
        plane.side,
        NOBODY,
        order.munition.clone(),
        from,
        direction,
        Target::Ship {
            aim: contact.position,
            velocity: contact.velocity,
            locked: None,
        },
        random,
    );
    let verb = if is_torpedo { "dropped" } else { "fired" };
    let text = format!("{verb} a {}", order.munition.name);
    if order.left > 0 && plane.rounds(&order.munition.id) > 0 {
        plane.strike = Some(order);
    }
    Some(text)
}

/// Where a side should send its plane if nobody else decides. `None` if it is
/// fine where it is, or can't come. Used by the enemy's commander.
pub fn suggest_area(fleet: &Fleet, side: Side, picture: &Picture) -> Option<Vec2> {
    let plane = fleet.plane_of(side)?;
    if !plane.can_be_called() || plane.strike.is_some() {
        return None;
    }
    let ships = (0..fleet.ships.len())
        .filter(|&ship| fleet.side_of(ship) == Some(side) && !fleet.ships[ship].damage.is_lost());
    let ships: Vec<Vec2> = ships.map(|ship| fleet.ships[ship].position).collect();
    let center = ships.iter().sum::<Vec2>() / ships.len().max(1) as f32;
    let submarines = picture.contacts.iter();
    let submarine = submarines
        .filter(|c| c.class == Some(ShipClass::Submarine) && c.age < STALE)
        .filter(|c| !is_risky(c.position, picture))
        .min_by(|a, b| {
            let distance = |c: &Contact| c.position.distance_squared(center);
            distance(a).total_cmp(&distance(b))
        });
    let limit = Vec2::splat(limits::POSITION);
    if let Some(submarine) = submarine {
        let is_new = |area: Vec2| area.distance(submarine.position) > MOVE_ON;
        let place = submarine.position.round().clamp(-limit, limit);
        return plane.area.is_none_or(is_new).then_some(place);
    }
    // Towards the middle of the map, where the others will come from. It keeps away
    // from their warships by itself.
    let ahead = center + (-center).normalize_or(Vec2::Y) * IN_FRONT;
    let place = ahead.clamp(-limit, limit).round();
    plane.area.is_none().then_some(place)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::fire_control::{Carrier, Purpose};
    use crate::combat::tests::{Game, duel, hunt, order};
    use crate::data::Catalog;

    /// Give a side a plane from an airbase in the west.
    fn support(game: &mut Game, side: Side, sorties: u32, loadout: Option<&str>) {
        let catalog = Catalog::load().0;
        let definition = &catalog.aircraft["p8_poseidon"];
        let airframe = Rc::new(catalog.arsenal.arm(definition, loadout).unwrap());
        let plane = Plane::new(airframe, side, sorties, 270.0);
        game.fleet.planes.push(plane);
    }

    fn wait(game: &mut Game, minutes: f32, mut is_done: impl FnMut(&Game) -> bool) -> Option<f32> {
        (0..(minutes * 60.0) as u32).find_map(|second| {
            game.run(1.0);
            is_done(game).then_some(second as f32 / 60.0)
        })
    }

    #[test]
    fn it_comes_from_outside_the_map_and_leaves_again() {
        let mut game = Game::new(duel(90_000.0), 1);
        support(&mut game, Side::Ally, 1, None);
        let area = Vec2::new(-30_000.0, 0.0);
        game.fleet.planes[0].call(area, false);
        assert_eq!(game.fleet.planes[0].sorties, 0);
        let expected = game.fleet.planes[0].time_to(area) / 60.0;
        let arrived = wait(&mut game, 20.0, |game| {
            game.fleet.planes[0].activity() == Activity::Searching
        });
        let arrived = arrived.expect("it arrives");
        assert!((arrived - expected).abs() < 2.0, "{arrived} {expected}");

        // It searches there first, and never stops.
        for _ in 0..600 {
            game.run(1.0);
            let plane = &game.fleet.planes[0];
            assert!(plane.flat().distance(area) < SEARCH_RADIUS * 1.6);
            assert!(plane.velocity.length() > 70.0, "{}", plane.velocity);
        }
        assert!(!game.fleet.buoys.is_empty());
        game.fleet.planes[0].fuel = 5.0;
        let gone = wait(&mut game, 15.0, |game| !game.fleet.planes[0].is_there());
        assert!(gone.is_some());
        game.run(1200.0);
        assert_eq!(game.fleet.planes[0].state, State::Ready);
        assert!(
            !game.fleet.planes[0].can_be_called(),
            "that was the only one"
        );
        assert!(game.battle.projectiles.flying.is_empty());
    }

    #[test]
    fn its_buoys_find_a_submarine_and_it_asks_before_it_attacks() {
        let (mut found, mut hit) = (0, 0);
        for seed in 1..=4 {
            let mut game = Game::new(hunt(35_000.0), seed);
            game.fleet.ships[1].equipment.mounts.clear(); // it can only hide
            support(&mut game, Side::Ally, 1, None);
            game.fleet.planes[0].call(Vec2::new(33_000.0, 3000.0), false);
            let known = |game: &Game| {
                let mut contacts = game.battle.pictures[0].contacts.iter();
                let known =
                    contacts.find(|c| c.class == Some(ShipClass::Submarine) && c.error < 1500.0);
                known.map(|contact| contact.id)
            };
            if wait(&mut game, 45.0, |game| known(game).is_some()).is_none() {
                continue;
            }
            found += 1;
            let contact = known(&game).unwrap();
            order(&mut game.fleet, 0, &format!("attack contact {contact}"));
            game.run(60.0);
            assert_eq!(
                game.fleet.planes[0].rounds("mk54"),
                5,
                "not without approval"
            );
            let request = game.ask().expect("asks for permission");
            let mut options = request.options.iter();
            let plan = options.find(|plan| plan.by == Carrier::Plane);
            let plan = plan.expect("the plane can do it").clone();
            game.battle.approve(request.id, &plan, &mut game.fleet);
            wait(&mut game, 15.0, |game| {
                game.fleet.planes[0].rounds("mk54") == 3
            });
            game.run(300.0);
            hit += u32::from(game.fleet.ships[1].damage.hull < 1.0);
        }
        assert!(found >= 3, "found {found} of 4");
        assert!(hit >= 2, "hit {hit} of {found}");
    }

    #[test]
    fn it_finds_ships_far_away_and_fires_harpoons() {
        let mut fleet = duel(80_000.0);
        fleet.ships[1].equipment.mounts.clear();
        let mut game = Game::new(fleet, 2);
        support(&mut game, Side::Ally, 1, Some("Strike"));
        game.fleet.planes[0].call(Vec2::new(20_000.0, 0.0), false);
        let found = wait(&mut game, 20.0, |game| {
            let contacts = &game.battle.pictures[0].contacts;
            contacts
                .first()
                .is_some_and(|contact| contact.error < 1000.0)
        });
        assert!(found.is_some());
        let contact = game.battle.pictures[0].contacts[0].id;
        order(&mut game.fleet, 0, &format!("attack contact {contact}"));
        game.run(2.0);
        let request = game.ask().expect("asks for permission");
        let mut options = request.options.iter();
        let plan = options.find(|plan| plan.by == Carrier::Plane);
        let plan = plan.expect("the plane can do it").clone();
        assert_eq!((plan.munition.id.as_str(), plan.count), ("harpoon", 4));
        game.battle.approve(request.id, &plan, &mut game.fleet);
        wait(&mut game, 20.0, |game| {
            game.fleet.ships[1].damage.hull < 1.0
        });
        assert!(game.fleet.ships[1].damage.hull < 1.0);
    }

    #[test]
    fn it_tells_the_type_of_warships_from_across_the_map() {
        let mut game = Game::new(duel(90_000.0), 1);
        support(&mut game, Side::Ally, 1, None);
        game.fleet.planes[0].call(Vec2::new(-20_000.0, 0.0), false);
        let model = |game: &Game| {
            let contacts = &game.battle.pictures[0].contacts;
            contacts.first().and_then(|contact| contact.model.clone())
        };
        assert!(wait(&mut game, 8.0, |game| model(game).is_some()).is_some());
        let far = game.fleet.ships[1].position - game.fleet.planes[0].flat();
        assert!(far.length() > 60_000.0, "{far}");
        assert_eq!(model(&game), Some(game.fleet.ships[1].hull.model.clone()));
        assert!(game.battle.pictures[0].contacts[0].error < 1000.0);
    }

    #[test]
    fn it_can_be_ordered_to_attack_and_asks_for_itself() {
        let mut fleet = duel(80_000.0);
        fleet.ships[1].equipment.mounts.clear();
        let mut game = Game::new(fleet, 2);
        support(&mut game, Side::Ally, 1, Some("Strike"));
        game.fleet.planes[0].call(Vec2::new(-10_000.0, 0.0), false);
        let is_ready = |game: &Game| {
            let contacts = &game.battle.pictures[0].contacts;
            contacts.iter().any(|contact| contact.error < 1000.0)
        };
        assert!(wait(&mut game, 15.0, is_ready).is_some());
        let contact = game.battle.pictures[0].contacts[0].id;

        game.fleet.planes[0].order_attack(contact);
        game.run(1.0);
        let request = game.ask().expect("asks for permission");
        assert_eq!((request.group, request.options.len()), (ITSELF, 1));
        game.battle.fire.refuse(request.id, &mut game.fleet);
        game.run(1.0);
        assert!(game.ask().is_none() && game.fleet.planes[0].attack.is_none());

        game.fleet.planes[0].order_attack(contact);
        game.run(1.0);
        let request = game.ask().expect("asks again");
        let plan = request.options[0].clone();
        game.battle.approve(request.id, &plan, &mut game.fleet);
        let is_done = |game: &Game| game.fleet.planes[0].attack.is_none();
        assert!(wait(&mut game, 20.0, is_done).is_some());
        assert_eq!(game.fleet.planes[0].rounds("harpoon"), 0);
        assert!(game.ask().is_none(), "it doesn't ask twice");
        assert_eq!(game.fleet.groups[0].attack, None);
    }

    #[test]
    fn it_searches_further_out_but_not_close_to_warships() {
        let mut game = Game::new(duel(50_000.0), 1);
        support(&mut game, Side::Ally, 1, None);
        let plane = &mut game.fleet.planes[0];
        let area = Vec2::new(-20_000.0, 0.0);
        plane.call(area, false);
        let next = |plane: &Plane, picture: &Picture| {
            plane.place_to_search(area, picture, &[], &Seabed::default())
        };
        let picture = Picture::default();
        assert!(next(plane, &picture).unwrap().at.distance(area) < SEARCH_RADIUS);
        for place in 0..PLACES {
            plane.searched |= 1 << place;
        }
        assert!(next(plane, &picture).unwrap().at.distance(area) > SEARCH_RADIUS);
        // Once it knows of the destroyer in the east, it leaves some out.
        wait(&mut game, 10.0, |_| false);
        let plane = &mut game.fleet.planes[0];
        let picture = &game.battle.pictures[0];
        let enemy = picture.contacts[0].position;
        plane.next_place = None;
        let mut places = 0;
        while let Some(place) = next(plane, picture) {
            assert!(
                plane.is_allowed(place.at, area, picture),
                "{:?} {enemy}",
                place.at
            );
            plane.searched |= 1 << place.number;
            places += 1;
        }
        assert!(places > 10, "{places}");
        let mut all = (0..ALL_PLACES).map(|place| area + spiral(place) * SEARCH_RADIUS);
        assert!(all.any(|at| at.x < limits::POSITION && is_risky(at, picture)));
    }

    #[test]
    fn it_can_be_shot_down_but_only_with_approval() {
        let mut game = Game::new(duel(40_000.0), 3);
        order(&mut game.fleet, 0, "radar active");
        support(&mut game, Side::Enemy, 1, None);
        game.fleet.ships[1].equipment.mounts.clear();
        game.fleet.planes[0].call(Vec2::new(15_000.0, 0.0), true);
        let is_asked = |game: &Game| {
            let request = game.ask();
            request.is_some_and(|r| matches!(r.purpose, Purpose::Aircraft { .. }))
        };
        assert!(wait(&mut game, 20.0, is_asked).is_some());
        let rounds = game.rounds(0, "sm2") + game.rounds(0, "essm");
        game.run(20.0);
        assert_eq!(rounds, game.rounds(0, "sm2") + game.rounds(0, "essm"));
        for _ in 0..12 {
            if let Some(request) = game.ask() {
                let plan = request.options[0].clone();
                game.battle.approve(request.id, &plan, &mut game.fleet);
            }
            game.run(40.0);
        }
        assert!(!game.fleet.planes[0].is_airborne());
        game.run(120.0);
        assert!(!game.fleet.planes[0].is_there(), "it fell into the sea");
    }

    #[test]
    fn it_keeps_out_of_reach_of_warships_unless_it_is_sent_closer() {
        let mut game = Game::new(duel(60_000.0), 4);
        order(&mut game.fleet, 1, "radar active");
        support(&mut game, Side::Ally, 1, None);
        let area = Vec2::new(5000.0, 0.0);
        game.fleet.planes[0].call(area, false);
        let is_waiting = |game: &Game| {
            let plane = &game.fleet.planes[0];
            plane.activity() == Activity::StandingOff && plane.has_arrived
        };
        assert!(wait(&mut game, 10.0, is_waiting).is_some());
        for _ in 0..20 {
            game.run(60.0);
            let (plane, enemy) = (&game.fleet.planes[0], &game.fleet.ships[1]);
            let distance = plane.flat().distance(enemy.position);
            assert!(plane.is_airborne() && distance > PLANE_REACH, "{distance}");
            let contact = &game.battle.pictures[0].contacts[0];
            assert!(contact.age < 5.0, "it still sees the enemy");
        }
        game.fleet.planes[0].call(area, true);
        let is_close = |game: &Game| {
            let plane = &game.fleet.planes[0];
            !plane.is_airborne() || plane.flat().distance(area) < SEARCH_RADIUS
        };
        assert!(wait(&mut game, 15.0, is_close).is_some());
    }

    #[test]
    fn the_enemy_calls_its_plane_but_it_keeps_away_from_warships() {
        let mut game = Game::new(duel(90_000.0), 4);
        order(&mut game.fleet, 0, "radar active");
        support(&mut game, Side::Enemy, 1, None);
        // The airbase is behind the enemy.
        game.fleet.planes[0].from = 90_f32.to_radians();
        let called = wait(&mut game, 10.0, |game| game.fleet.planes[0].area.is_some());
        assert!(called.is_some());
        for _ in 0..40 {
            game.run(60.0);
            let plane = &game.fleet.planes[0];
            assert!(plane.state != State::Falling);
            assert!(!matches!(plane.state, State::Serviced(_)));
        }
        assert!(game.fleet.planes[0].is_airborne());
    }
}
