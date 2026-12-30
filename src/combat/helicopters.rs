//! Helicopters that warships take along. A group sends them out to patrol: they
//! see over the horizon with their radar, and lower a sonar into the water to
//! look for submarines. They can also carry out an attack that the commander
//! approved, far away from the ships. Without a flight deck to return to, they
//! are lost. When a missile comes at them, they dodge it and release chaff and
//! flares without asking, like ships do.
//!
//! They belong to a ship and get their orders through its group. Which weapons
//! they use is decided in `fire_control.rs`, like all shooting.

use std::f32::consts::TAU;
use std::rc::Rc;

use glam::{Quat, Vec2, Vec3};

use crate::combat::projectiles::{Projectile, Projectiles, Target, on_ship};
use crate::combat::random::Random;
use crate::combat::sensors::{self, Contact, Picture};
use crate::combat::weapons::{Airframe, Munition, Role, Seeker};
use crate::data::{ShipClass, Side, limits};
use crate::effects::Effects;
use crate::fleet::Fleet;
use crate::navigation::Seabed;
use crate::ship::Ship;

/// Metres above the sea: on patrol, on the way to an attack, while the sonar is
/// in the water, and on the way to the deck.
const PATROL_HEIGHT: f32 = 150.0;
const ATTACK_HEIGHT: f32 = 35.0;
const HOVER_HEIGHT: f32 = 18.0;
const APPROACH_HEIGHT: f32 = 30.0;
/// Metres that it keeps above land.
const CLEARANCE: f32 = 60.0;
/// Metres above land that it never goes below.
const LOWEST: f32 = 12.0;
/// Metres that it can climb in the time that it looks ahead.
const STEEP: f32 = 200.0;
/// Metres per second squared, and per second.
const ACCELERATION: f32 = 2.5;
const CLIMB: f32 = 8.0;
/// Radians per second.
const TURN: f32 = 0.6;
/// Seconds for the rotor to get up to speed.
const START_UP: f32 = 20.0;
/// Seconds that the sonar needs to get down, and how long it stays there.
const LOWERING: f32 = 12.0;
const DIP: f32 = 75.0;
/// Metres of water that it needs.
const DIP_DEPTH: f32 = 15.0;
/// Metres around the middle of its patrol in which it searches, and in how many
/// places.
pub const PATROL_RADIUS: f32 = 9000.0;
const PATROL_PLACES: u32 = 12;
/// Metres from the middle of its patrol from which it goes after a submarine
/// that somebody noticed. Not much further than it searches anyway, or it would
/// ignore where the commander sends it.
const INTEREST: f32 = 12_000.0;
/// Metres from its group from which it is sent after a submarine by itself.
const WORTH_A_TRIP: f32 = 37_000.0;
/// Metres that it keeps from a submarine that it follows, so that it circles
/// around it instead of dipping in the same place again and again.
const CIRCLE: f32 = 1500.0;
/// Seconds after which a submarine that somebody noticed is old news.
const STALE: f32 = 900.0;
/// Seconds of fuel that have to be left when it is back.
const RESERVE: f32 = 300.0;
/// Metres from a submarine at which it drops a torpedo. The position has to be
/// known to within the second number, or it uses its sonar first.
const DROP_DISTANCE: f32 = 250.0;
const DROP_ERROR: f32 = 800.0;
/// How many times it looks for its target before it gives up.
const TRIES: u32 = 5;
/// Metres from the place where its target should be in which it looks for it.
const SEARCH: f32 = 4000.0;
/// Share of the range of a missile at which it fires.
const FIRING_RANGE: f32 = 0.9;
/// Metres at which it dips from the place where it expects its target.
const IN_PLACE: f32 = 60.0;
/// Seconds between two shots.
const NEXT_SHOT: f32 = 3.0;
/// Metres from a known enemy ship that a group doesn't send its helicopters
/// into by itself.
const RESPECT: f32 = 45_000.0;
/// Metres from its group at which such a patrol is, and how far the group can
/// move on until it is told to come along.
const AHEAD: f32 = 12_000.0;
const LEFT_BEHIND: f32 = 26_000.0;

/// Metres at which its crew is warned of a missile that comes at it.
const MISSILE_WARNING: f32 = 12_000.0;
/// The same as above while it dodges one: metres above the sea and above land,
/// metres per second squared, metres per second, and radians per second.
const EVASIVE_HEIGHT: f32 = 12.0;
const EVASIVE_CLEARANCE: f32 = 30.0;
const EVASIVE_ACCELERATION: f32 = 7.0;
const EVASIVE_CLIMB: f32 = 15.0;
const EVASIVE_TURN: f32 = 1.2;
/// How quickly it swings from one side to the other, in radians per second.
/// Faster than this, it would only shake.
const WEAVE: f32 = 0.6;
/// Seconds that it goes on dodging when no missile is left.
const CALM_DOWN: f32 = 3.0;
/// The chance that a missile can't follow the last sharp turn, at full speed,
/// and seconds before it arrives at which the turn has to come.
const DODGE: f32 = 0.35;
const LAST_TURN: f32 = 2.5;
/// Rounds of chaff and of flares that it releases at once, and seconds until the
/// next.
const DECOYS: u32 = 2;
const NEXT_DECOYS: f32 = 3.0;
/// They are smaller than those of ships, so they work this much worse.
const DECOY_SIZE: f32 = 0.6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    /// On deck, and can take off.
    Ready,
    /// On deck for this many more seconds, to get fuel and weapons.
    Serviced(f32),
    /// The rotor is getting up to speed, for this many more seconds.
    Starting(f32),
    Airborne,
    Lost,
}

/// An attack that was approved.
#[derive(Clone, Debug)]
pub struct Strike {
    pub contact: u32,
    pub munition: Rc<Munition>,
    pub left: u32,
    /// How many times it looked for the target.
    tries: u32,
}

pub struct Helicopter {
    pub airframe: Rc<Airframe>,
    /// The ship that it lands on, as an index into the fleet.
    pub home: usize,
    pub state: State,
    /// Where the wheels are.
    pub position: Vec3,
    pub velocity: Vec3,
    /// Radians, as for ships.
    pub heading: f32,
    /// Nose up and right side down, in radians.
    tilt: Vec2,
    /// Turns of a rotor with one turn per second.
    pub rotor: f32,
    /// Seconds.
    pub fuel: f32,
    pub load: Vec<(Rc<Munition>, u32)>,
    /// Chaff and flares.
    pub decoys: Vec<(Rc<Munition>, u32)>,
    pub reloads: u32,
    pub strike: Option<Strike>,
    side: Side,
    /// Its number among the projectiles while it is in the air.
    flight: Option<u32>,
    is_returning: bool,
    /// Has it left the deck behind?
    is_clear: bool,
    /// Which place of its patrol it goes to.
    leg: u32,
    /// Seconds that it has been hovering with its sonar.
    dipping: f32,
    next_shot: f32,
    /// Seconds that it goes on dodging, and where the missile came from.
    evading: f32,
    threat: Vec2,
    next_decoys: f32,
    /// The missiles that it has tried to outturn, by their ids.
    dodged: Vec<u32>,
}

/// What it does at the moment, for the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    OnDeck,
    Serviced,
    Starting,
    OnTheWay,
    Listening,
    Attacking,
    /// On an attack, with its sonar in the water to find the target.
    Locating,
    /// Dodging a missile.
    Evading,
    Returning,
}

impl Helicopter {
    pub fn new(airframe: Rc<Airframe>, home: usize, ship: &Ship) -> Self {
        let mut helicopter = Self {
            home,
            state: State::Ready,
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            heading: ship.heading,
            tilt: Vec2::ZERO,
            rotor: 0.0,
            fuel: airframe.endurance,
            load: airframe.load.clone(),
            decoys: airframe.decoys.clone(),
            reloads: airframe.reloads,
            airframe,
            strike: None,
            side: Side::Neutral,
            flight: None,
            is_returning: false,
            is_clear: false,
            // Those of one group don't all go to the same place.
            leg: home as u32 * 5,
            dipping: 0.0,
            next_shot: 0.0,
            evading: 0.0,
            threat: Vec2::ZERO,
            next_decoys: 0.0,
            dodged: Vec::new(),
        };
        helicopter.stand_on(ship);
        helicopter
    }

    pub fn flat(&self) -> Vec2 {
        Vec2::new(self.position.x, self.position.z)
    }

    pub fn is_airborne(&self) -> bool {
        self.state == State::Airborne
    }

    /// In the air or about to be, and not on its way back.
    pub fn is_out(&self) -> bool {
        matches!(self.state, State::Starting(_) | State::Airborne) && !self.is_returning
    }

    /// Is this a missile that comes at it, and close enough to be noticed?
    pub fn is_chased_by(&self, missile: &Projectile) -> bool {
        self.is_airborne()
            && matches!(missile.target, Target::Missile(id) if Some(id) == self.flight)
            && missile.position.distance(self.position) < MISSILE_WARNING
    }

    pub fn is_lost(&self) -> bool {
        self.state == State::Lost
    }

    /// Its number among the projectiles while it is in the air.
    pub fn flight(&self) -> Option<u32> {
        self.flight
    }

    /// Is its sonar down and working?
    pub fn is_listening(&self) -> bool {
        self.is_airborne() && self.dipping > LOWERING
    }

    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_y(-self.heading)
            * Quat::from_rotation_x(self.tilt.x)
            * Quat::from_rotation_z(-self.tilt.y)
    }

    pub fn rounds(&self, munition: &str) -> u32 {
        let load = self.load.iter().filter(|(m, _)| m.id == munition);
        load.map(|(_, count)| count).sum()
    }

    pub fn activity(&self) -> Activity {
        match self.state {
            State::Ready | State::Lost => Activity::OnDeck,
            State::Serviced(_) => Activity::Serviced,
            State::Starting(_) => Activity::Starting,
            State::Airborne if self.evading > 0.0 => Activity::Evading,
            State::Airborne if self.is_returning => Activity::Returning,
            State::Airborne if self.strike.is_some() && self.dipping > 0.0 => Activity::Locating,
            State::Airborne if self.strike.is_some() => Activity::Attacking,
            State::Airborne if self.dipping > 0.0 => Activity::Listening,
            State::Airborne => Activity::OnTheWay,
        }
    }

    /// Could it fire this at a place and come back?
    pub fn can_attack(&self, munition: &Munition, place: Vec2, home: Vec2) -> bool {
        let is_free = self.strike.is_none() && !self.is_returning;
        let is_up = matches!(
            self.state,
            State::Ready | State::Starting(_) | State::Airborne
        );
        let way = self.flat().distance(place) + place.distance(home);
        is_free && is_up && self.rounds(&munition.id) > 0 && self.can_cover(way)
    }

    /// Could it patrol there for a while?
    pub fn can_reach(&self, place: Vec2) -> bool {
        self.can_cover(self.flat().distance(place) * 2.0)
    }

    /// Is there fuel for this many metres, some searching, and the reserve?
    fn can_cover(&self, way: f32) -> bool {
        way / (self.airframe.speed * 0.8) + RESERVE + 2.0 * DIP < self.fuel
    }

    pub fn attack(&mut self, contact: u32, munition: Rc<Munition>, count: u32) {
        self.strike = Some(Strike {
            contact,
            munition,
            left: count,
            tries: 0,
        });
        self.dipping = 0.0;
    }

    fn stand_on(&mut self, ship: &Ship) {
        self.position = deck_of(ship);
        self.heading = ship.heading;
        self.velocity = Vec3::ZERO;
        self.tilt = Vec2::ZERO;
    }

    /// Fly towards a place that moves, at this height.
    fn fly(&mut self, dt: f32, goal: Vec2, drift: Vec2, height: f32, heading: Option<f32>) {
        let (acceleration, most_climb, most_turn) = match self.evading > 0.0 {
            true => (EVASIVE_ACCELERATION, EVASIVE_CLIMB, EVASIVE_TURN),
            false => (ACCELERATION, CLIMB, TURN),
        };
        let way = goal - self.flat();
        let distance = way.length();
        let speed = (2.0 * ACCELERATION * 0.7 * distance).sqrt();
        // Smooth over the last metres.
        let speed = speed.min(self.airframe.speed).min(distance * 0.5);
        // Slower towards a mountain that it can't climb over in time.
        let speed = speed * (STEEP / (height - self.position.y).max(STEEP));
        let wanted = drift + way.normalize_or_zero() * speed;
        let velocity = Vec2::new(self.velocity.x, self.velocity.z);
        let change = (wanted - velocity).clamp_length_max(acceleration * dt);
        let velocity = velocity + change;
        let climb_change = most_climb * 0.5 * dt;
        let climb = ((height - self.position.y) * 0.5).clamp(-most_climb, most_climb);
        let climb = self.velocity.y + (climb - self.velocity.y).clamp(-climb_change, climb_change);
        self.velocity = Vec3::new(velocity.x, climb, velocity.y);
        self.position += self.velocity * dt;

        let ahead = (velocity.length() > 6.0).then(|| velocity.x.atan2(-velocity.y));
        let turn = heading.or(ahead).unwrap_or(self.heading) - self.heading;
        let turn = (turn + TAU * 0.5).rem_euclid(TAU) - TAU * 0.5;
        self.heading += (turn * 0.8).clamp(-most_turn, most_turn) * dt;

        // It leans into the direction in which it accelerates.
        let forward = Vec2::new(self.heading.sin(), -self.heading.cos());
        let push = change / dt.max(1e-4);
        let nose = -push.dot(forward) * 0.06 - velocity.dot(forward) / self.airframe.speed * 0.07;
        let lean = push.dot(forward.perp()) * 0.08;
        let ease = (dt * 1.5).min(1.0);
        self.tilt += (Vec2::new(nose, lean) - self.tilt) * ease;
    }
}

/// Where the wheels of a helicopter stand on this ship.
fn deck_of(ship: &Ship) -> Vec3 {
    let deck = ship.hull.flight_deck.unwrap_or_default();
    ship.world_position() + ship.world_rotation() * on_ship(deck)
}

/// The highest ground on the next part of the way.
fn ground_ahead(helicopter: &Helicopter, seabed: &Seabed) -> f32 {
    let velocity = Vec2::new(helicopter.velocity.x, helicopter.velocity.z);
    [0.0, 5.0, 10.0, 20.0, 30.0]
        .iter()
        .filter_map(|time| seabed.height(helicopter.flat() + velocity * *time))
        .fold(0.0, f32::max)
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
    // They need to look at the fleet while they change.
    let mut helicopters = std::mem::take(&mut fleet.helicopters);
    for helicopter in &mut helicopters {
        if helicopter.is_lost() {
            continue;
        }
        let text = step(
            helicopter,
            dt,
            fleet,
            pictures,
            seabed,
            projectiles,
            effects,
            random,
        );
        if let Some(text) = text {
            let name = name(helicopter, fleet);
            reports.push((helicopter.side, format!("{name} {text}")));
        }
        let place = (helicopter.position, helicopter.velocity);
        helicopter.flight = projectiles.follow(
            helicopter.flight,
            helicopter.is_airborne().then_some(place),
            helicopter.side,
            helicopter.home,
            &helicopter.airframe.target,
        );
    }
    fleet.helicopters = helicopters;
    reports
}

/// "Seahawk of Ship 3"
pub fn name(helicopter: &Helicopter, fleet: &Fleet) -> String {
    let ship = fleet.ships[helicopter.home].name();
    format!("{} of {ship}", helicopter.airframe.name)
}

/// The helicopter with this number among the projectiles was hit. Returns what
/// to tell its side.
pub fn shot_down(flight: u32, fleet: &mut Fleet, effects: &mut Effects) -> Option<String> {
    let mut helicopters = fleet.helicopters.iter_mut();
    let helicopter = helicopters.find(|helicopter| helicopter.flight == Some(flight))?;
    helicopter.crash(effects);
    let helicopter = fleet
        .helicopters
        .iter()
        .find(|h| h.flight == Some(flight))?;
    Some(format!("{} was shot down", name(helicopter, fleet)))
}

impl Helicopter {
    fn crash(&mut self, effects: &mut Effects) {
        effects.explosion(self.position + Vec3::Y * 2.0, 14.0);
        effects.splash(self.position.with_y(0.0), 12.0);
        self.state = State::Lost;
        self.strike = None;
    }
}

/// Returns news for its side.
#[allow(clippy::too_many_arguments, reason = "all of it is needed")]
fn step(
    helicopter: &mut Helicopter,
    dt: f32,
    fleet: &Fleet,
    pictures: &[Picture; 2],
    seabed: &Seabed,
    projectiles: &mut Projectiles,
    effects: &mut Effects,
    random: &mut Random,
) -> Option<String> {
    if let Some(side) = fleet.side_of(helicopter.home) {
        helicopter.side = side;
    }
    if fleet.ships[helicopter.home].damage.is_lost() {
        if !helicopter.is_airborne() {
            helicopter.state = State::Lost; // it goes down with the ship
            return None;
        }
        // Any other deck will do.
        let decks = (0..fleet.ships.len()).filter(|&ship| {
            let state = &fleet.ships[ship];
            state.hull.flight_deck.is_some()
                && !state.damage.is_lost()
                && fleet.side_of(ship) == Some(helicopter.side)
        });
        let distance = |ship: usize| {
            let place = fleet.ships[ship].position;
            place.distance_squared(helicopter.flat())
        };
        if let Some(deck) = decks.min_by(|&a, &b| distance(a).total_cmp(&distance(b))) {
            helicopter.home = deck;
        }
    }
    let ship = &fleet.ships[helicopter.home];
    let group = fleet.group_of(helicopter.home);
    let group = group.map(|group| &fleet.groups[group]);
    let picture = pictures.get(helicopter.side as usize);

    // Attacks end when they are called off.
    let is_wanted = |strike: &mut Strike| {
        let attack = group.and_then(|group| group.attack);
        attack == Some(strike.contact)
    };
    if !helicopter.strike.as_mut().is_some_and(is_wanted) {
        helicopter.strike = None;
    }
    let patrol = group.and_then(|group| group.patrol);
    let has_task = patrol.is_some() || helicopter.strike.is_some();

    match &mut helicopter.state {
        State::Lost => return None,
        State::Ready if has_task => {
            helicopter.state = State::Starting(START_UP);
            helicopter.is_returning = false;
            helicopter.is_clear = false;
            helicopter.dipping = 0.0;
        }
        State::Ready => {}
        State::Serviced(left) => {
            *left -= dt;
            if *left <= 0.0 {
                helicopter.state = State::Ready;
                helicopter.fuel = helicopter.airframe.endurance;
                helicopter.decoys = helicopter.airframe.decoys.clone();
                let full = helicopter.airframe.load.iter();
                let mut pairs = full.zip(&helicopter.load);
                let is_full = pairs.all(|((_, full), (_, left))| full == left);
                if !is_full && helicopter.reloads > 0 {
                    helicopter.reloads -= 1;
                    helicopter.load = helicopter.airframe.load.clone();
                }
            }
        }
        State::Starting(left) => {
            *left -= dt;
            helicopter.rotor += dt * (1.0 - *left / START_UP).clamp(0.0, 1.0);
            if *left <= 0.0 {
                helicopter.state = State::Airborne;
            }
        }
        State::Airborne => {}
    }
    if !helicopter.is_airborne() {
        helicopter.stand_on(ship);
        return None;
    }

    helicopter.rotor += dt;
    helicopter.fuel -= dt;
    helicopter.next_shot -= dt;
    helicopter.next_decoys -= dt;
    if helicopter.fuel <= 0.0 {
        helicopter.crash(effects);
        return Some("ran out of fuel".into());
    }
    let deck = deck_of(ship);
    let drift = ship.forward() * ship.speed;
    if !helicopter.is_clear {
        // Straight up first, with the ship.
        let place = Vec2::new(deck.x, deck.z) + drift * 0.5;
        helicopter.fly(dt, place, drift, deck.y + 20.0, Some(ship.heading));
        helicopter.is_clear = helicopter.position.y > deck.y + 12.0;
        return None;
    }
    let was_evading = helicopter.evading > 0.0;
    helicopter.evading -= dt;
    let is_chased = helicopter.watch_missiles(projectiles, effects, random);
    if helicopter.evading > 0.0 {
        helicopter.evade(dt, seabed);
        helicopter.keep_above_ground(seabed);
        return (is_chased && !was_evading).then(|| "has a missile coming at it, evading".into());
    }
    if was_evading {
        return Some("got away from the missile".into());
    }

    let way_home = helicopter.flat().distance(ship.position);
    // Once it has turned back it stays on its way, and doesn't change its mind
    // because the ship is a little closer.
    let reserve = if helicopter.is_returning {
        RESERVE * 3.0
    } else {
        RESERVE
    };
    let is_short = way_home / (helicopter.airframe.speed * 0.8) + reserve > helicopter.fuel;
    let is_empty = helicopter.load.iter().all(|(_, count)| *count == 0);
    let should_rearm = is_empty && helicopter.reloads > 0 && !helicopter.load.is_empty();
    if is_short || should_rearm || !has_task {
        helicopter.is_returning = true;
        helicopter.strike = None;
    } else if has_task && helicopter.is_returning && !is_empty {
        helicopter.is_returning = false; // called back while there was fuel left
    }

    if helicopter.is_returning {
        helicopter.dipping = 0.0;
        land(helicopter, dt, ship, seabed);
        if way_home > 800.0 {
            helicopter.keep_above_ground(seabed);
        }
        return None;
    }
    if helicopter.strike.is_some() {
        let contacts = picture.map_or(&[][..], |picture| &picture.contacts);
        let news = strike(
            helicopter,
            dt,
            contacts,
            seabed,
            projectiles,
            effects,
            random,
        );
        helicopter.keep_above_ground(seabed);
        return news;
    }
    let patrol = patrol?;
    let submarine = picture.and_then(|picture| {
        let contacts = picture.contacts.iter();
        contacts
            .filter(|c| c.class == Some(ShipClass::Submarine) && c.age < STALE)
            .filter(|c| c.position.distance(patrol) < INTEREST)
            .min_by(|a, b| {
                let distance = |c: &Contact| c.position.distance_squared(helicopter.flat());
                distance(a).total_cmp(&distance(b))
            })
    });
    search(helicopter, dt, patrol, submarine, seabed);
    helicopter.keep_above_ground(seabed);
    None
}

/// Is there enough water for the sonar?
fn is_deep(seabed: &Seabed, at: Vec2) -> bool {
    seabed.height(at).is_none_or(|height| height < -DIP_DEPTH)
}

/// Go from place to place, and listen at each of them.
fn search(
    helicopter: &mut Helicopter,
    dt: f32,
    patrol: Vec2,
    submarine: Option<&Contact>,
    seabed: &Seabed,
) {
    let place = |leg: u32| {
        // A spiral that covers the area evenly, and doesn't repeat itself.
        let turn = leg as f32 * 2.4;
        let share = ((leg % PATROL_PLACES) as f32 + 0.5) / PATROL_PLACES as f32;
        match submarine {
            Some(contact) => {
                let around = (contact.error.min(3000.0) * share).max(CIRCLE);
                contact.position + Vec2::from_angle(turn) * around
            }
            None => patrol + Vec2::from_angle(turn) * PATROL_RADIUS * share.sqrt(),
        }
    };
    if helicopter.dipping <= 0.0 {
        for _ in 0..PATROL_PLACES {
            if is_deep(seabed, place(helicopter.leg)) {
                break;
            }
            helicopter.leg += 1;
        }
    }
    let ground = ground_ahead(helicopter, seabed);
    let height = if ground > 0.0 {
        ground + CLEARANCE
    } else {
        0.0
    };
    if helicopter.dipping > 0.0 {
        helicopter.hover(dt);
        if helicopter.dipping > DIP {
            helicopter.dipping = 0.0;
            helicopter.leg += 1;
        }
        return;
    }
    let goal = place(helicopter.leg);
    let distance = helicopter.flat().distance(goal);
    let can_dip = helicopter.airframe.sonar.is_some() && is_deep(seabed, goal);
    let height = match can_dip && distance < 600.0 {
        true => HOVER_HEIGHT.max(height),
        false => PATROL_HEIGHT.max(height),
    };
    helicopter.fly(dt, goal, Vec2::ZERO, height, None);
    if distance < IN_PLACE {
        if can_dip {
            helicopter.dipping = dt;
        } else {
            helicopter.leg += 1;
        }
    }
}

impl Helicopter {
    /// Look for missiles that come at it, and release decoys once they are close.
    /// Returns whether there are any.
    fn watch_missiles(
        &mut self,
        projectiles: &mut Projectiles,
        effects: &mut Effects,
        random: &mut Random,
    ) -> bool {
        let here = self.position;
        let chasing = projectiles.flying.iter_mut();
        let mut chasing: Vec<_> = chasing.filter(|p| self.is_chased_by(p)).collect();
        let distance = |missile: &Projectile| missile.position.distance(here);
        chasing.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        let Some(nearest) = chasing.first() else {
            self.dodged.clear();
            return false;
        };
        self.threat = nearest.flat();
        self.evading = CALM_DOWN;
        if self.dipping > 0.0 {
            // It drops its sonar, and looks again later.
            self.dipping = 0.0;
            if let Some(strike) = &mut self.strike {
                strike.tries = strike.tries.saturating_sub(1);
            }
        }

        // It is hard to dodge something from a standstill.
        let speed = Vec2::new(self.velocity.x, self.velocity.z).length();
        let share = (speed / self.airframe.speed).min(1.0);
        for missile in &mut chasing {
            let time = distance(missile) / missile.munition.speed;
            if time < LAST_TURN && !self.dodged.contains(&missile.id) {
                self.dodged.push(missile.id);
                if random.chance(DODGE * share) {
                    missile.spoil();
                }
            }
        }

        if self.next_decoys > 0.0 {
            return true;
        }
        // The range of the decoys says how close a missile has to be.
        let nearest = distance(chasing[0]);
        let mut range = 0.0_f32;
        let mut release = |seeker: Seeker| {
            let mut decoys = self.decoys.iter_mut();
            let found = decoys.find(|(decoy, count)| {
                decoy.seeker == seeker && *count > 0 && nearest < decoy.range
            });
            found.map_or(0.0, |(decoy, count)| {
                *count = count.saturating_sub(DECOYS);
                range = range.max(decoy.range);
                decoy.hit_chance * DECOY_SIZE
            })
        };
        let (chaff, flares) = (release(Seeker::Radar), release(Seeker::Infrared));
        if chaff == 0.0 && flares == 0.0 {
            return true;
        }
        self.next_decoys = NEXT_DECOYS;
        // They stay behind while the helicopter flies on.
        let bloom = here - self.velocity * 0.4 + Vec3::Y * 2.0;
        effects.aircraft_decoys(bloom, self.velocity, chaff > 0.0, flares > 0.0);
        for missile in chasing {
            let chance = match missile.munition.seeker {
                Seeker::Radar => chaff,
                Seeker::Infrared => flares,
                Seeker::Both => chaff * flares,
                Seeker::Sound => 0.0,
            };
            if distance(missile) < range && random.chance(chance) {
                missile.distract(bloom);
            }
        }
        true
    }

    /// Low and fast, across the way of the missile, and never straight on.
    fn evade(&mut self, dt: f32, seabed: &Seabed) {
        let away = (self.flat() - self.threat).normalize_or(Vec2::X);
        let course = Vec2::new(self.velocity.x, self.velocity.z);
        let across = match away.perp().dot(course) < 0.0 {
            true => -away.perp(),
            false => away.perp(),
        };
        let weave = (self.rotor * WEAVE).sin() * 0.7;
        let goal = self.flat() + (across + away * (0.3 + weave)) * 3000.0;
        let ground = ground_ahead(self, seabed);
        let height = match ground > 0.0 {
            true => ground + EVASIVE_CLEARANCE,
            false => EVASIVE_HEIGHT,
        };
        self.fly(dt, goal, Vec2::ZERO, height, None);
    }

    /// For slopes that are steeper than it can climb.
    fn keep_above_ground(&mut self, seabed: &Seabed) {
        let ground = seabed.height(self.flat()).filter(|height| *height > 0.0);
        if let Some(ground) = ground {
            self.position.y = self.position.y.max(ground + LOWEST);
        }
    }

    /// Stay here with the sonar in the water.
    fn hover(&mut self, dt: f32) {
        let here = self.flat() + Vec2::new(self.velocity.x, self.velocity.z);
        self.fly(dt, here, Vec2::ZERO, HOVER_HEIGHT, Some(self.heading));
        // The cable only goes down once it is low and still.
        if self.position.y < HOVER_HEIGHT + 6.0 {
            self.dipping += dt;
        }
    }
}

/// Get close enough to the target, make sure where it is, and fire.
fn strike(
    helicopter: &mut Helicopter,
    dt: f32,
    contacts: &[Contact],
    seabed: &Seabed,
    projectiles: &mut Projectiles,
    effects: &mut Effects,
    random: &mut Random,
) -> Option<String> {
    let mut order = helicopter.strike.take()?;
    let contact = contacts.iter().find(|contact| contact.id == order.contact);
    let Some(contact) = contact else {
        return Some(format!("lost contact {}", order.contact));
    };
    let is_torpedo = order.munition.role == Role::Torpedo;
    let has_sonar = helicopter.airframe.sonar.is_some();
    let distance = helicopter.flat().distance(contact.position);
    let ground = ground_ahead(helicopter, seabed);
    let height = match ground > 0.0 {
        true => ground + CLEARANCE,
        false => ATTACK_HEIGHT,
    };
    if helicopter.dipping > 0.0 {
        helicopter.hover(dt);
        let is_found = contact.error < DROP_ERROR && contact.age < 5.0;
        if helicopter.dipping > DIP || (is_found && helicopter.is_listening()) {
            helicopter.dipping = 0.0;
        }
        helicopter.strike = Some(order);
        return None;
    }
    let enough = match is_torpedo {
        true => DROP_ERROR,
        false => order.munition.seeker_range,
    };
    // Look somewhere else each time, all around the place where it should be.
    if is_torpedo && has_sonar && contact.error > enough {
        let place = |step: u32| {
            let share = step as f32 / TRIES as f32;
            let around = contact.error.min(SEARCH) * share.min(1.0);
            contact.position + Vec2::from_angle(step as f32 * 2.4) * around
        };
        let steps = order.tries..order.tries + PATROL_PLACES;
        let goal = steps.map(place).find(|place| is_deep(seabed, *place));
        let Some(goal) = goal.filter(|_| order.tries < TRIES) else {
            return Some(format!("can't find contact {}", order.contact));
        };
        let left = helicopter.flat().distance(goal);
        let height = if left < 600.0 && ground <= 0.0 {
            HOVER_HEIGHT
        } else {
            height
        };
        helicopter.fly(dt, goal, Vec2::ZERO, height, None);
        if left < IN_PLACE {
            order.tries += 1;
            helicopter.dipping = dt;
        }
        helicopter.strike = Some(order);
        return None;
    }
    let is_close = match is_torpedo {
        true => distance < DROP_DISTANCE,
        false => distance < order.munition.range * FIRING_RANGE,
    };
    if !is_close || helicopter.next_shot > 0.0 {
        // Where it will be when the helicopter gets there.
        let time = distance / helicopter.airframe.speed;
        let ahead = contact.velocity * time;
        let goal = contact.position + if is_torpedo { ahead } else { Vec2::ZERO };
        helicopter.fly(dt, goal, contact.velocity, height, None);
        helicopter.strike = Some(order);
        return None;
    }
    if contact.error > enough {
        order.tries += 1;
        if order.tries > TRIES {
            return Some(format!("can't find contact {}", order.contact));
        }
        helicopter.next_shot = 20.0; // look from closer by
        helicopter.strike = Some(order);
        return None;
    }

    let load = helicopter.load.iter_mut();
    let round = load
        .filter(|(munition, count)| munition.id == order.munition.id && *count > 0)
        .map(|(_, count)| count)
        .next()?;
    *round -= 1;
    order.left = order.left.saturating_sub(1);
    helicopter.next_shot = NEXT_SHOT;
    let way = (contact.position - helicopter.flat()).normalize_or(Vec2::X);
    let direction = Vec3::new(way.x, 0.0, way.y);
    let mut from = helicopter.position - Vec3::Y;
    if is_torpedo {
        from.y = 0.0;
        effects.splash(from, 9.0);
    } else {
        effects.launch(from, direction);
    }
    projectiles.launch(
        helicopter.side,
        helicopter.home,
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
    if order.left > 0 && helicopter.rounds(&order.munition.id) > 0 {
        helicopter.strike = Some(order);
    }
    Some(text)
}

fn land(helicopter: &mut Helicopter, dt: f32, ship: &Ship, seabed: &Seabed) {
    let deck = deck_of(ship);
    let place = Vec2::new(deck.x, deck.z);
    let distance = helicopter.flat().distance(place);
    let ground = ground_ahead(helicopter, seabed);
    let height = if ground > 0.0 && distance > 800.0 {
        ground + CLEARANCE
    } else if distance > 400.0 {
        deck.y + APPROACH_HEIGHT
    } else if distance > 2.5 {
        deck.y + 6.0 + distance * 0.06
    } else {
        deck.y - 1.0
    };
    let heading = (distance < 80.0).then_some(ship.heading);
    let drift = ship.forward() * ship.speed;
    helicopter.fly(dt, place, drift, height, heading);
    helicopter.position.y = helicopter.position.y.max(deck.y);
    if distance < 3.0 && helicopter.position.y < deck.y + 0.3 {
        helicopter.state = State::Serviced(helicopter.airframe.turnaround);
        helicopter.is_returning = false;
        helicopter.stand_on(ship);
    }
}

/// Where a group should send its helicopters if nobody else decides. `None` if
/// they are fine where they are. Used by the enemy and by groups on automatic.
pub fn suggest_patrol(fleet: &Fleet, group: usize, picture: &Picture) -> Option<Vec2> {
    if !fleet.has_helicopter(group) {
        return None;
    }
    // It finishes what it was told to attack first.
    if fleet.helicopters_of(group).any(|h| h.strike.is_some()) {
        return None;
    }
    let center = fleet.center(group)?;
    let known = picture.contacts.iter();
    let is_submarine = |c: &&Contact| c.class == Some(ShipClass::Submarine);
    let submarine = known
        .clone()
        .filter(is_submarine)
        .filter(|c| c.age < STALE && c.position.distance(center) < WORTH_A_TRIP)
        .map(|c| c.position)
        .min_by(|a, b| a.distance(center).total_cmp(&b.distance(center)));
    let patrol = fleet.groups[group].patrol;
    if let Some(place) = submarine {
        return patrol
            .is_none_or(|patrol| patrol.distance(place) > INTEREST * 0.7)
            .then_some(place);
    }
    // Ships shoot at it, so it stays out of their reach.
    let danger = known
        .filter(|c| !is_submarine(c) && sensors::is_hostile(c, fleet))
        .map(|c| c.position)
        .min_by(|a, b| a.distance(center).total_cmp(&b.distance(center)));
    let is_risky = |place: Vec2| danger.is_some_and(|danger| danger.distance(place) < RESPECT);
    let is_fine =
        patrol.is_some_and(|patrol| patrol.distance(center) < LEFT_BEHIND && !is_risky(patrol));
    if is_fine {
        return None;
    }
    let ship = &fleet.ships[*fleet.groups[group].members.first()?];
    let ahead = center + ship.forward() * AHEAD;
    let place = match danger {
        Some(danger) if is_risky(ahead) => {
            center + (center - danger).normalize_or(ship.forward()) * AHEAD * 0.5
        }
        _ => ahead,
    };
    let limit = Vec2::splat(limits::POSITION);
    let place = place.clamp(-limit, limit).round();
    // No use in saying the same again.
    let is_new = patrol.is_none_or(|patrol| patrol.distance(place) > AHEAD * 0.3);
    is_new.then_some(place)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::commander::Commander;
    use crate::combat::fire_control::Purpose;
    use crate::combat::tests::{Game, board, duel, hunt_from_the_air, order};

    /// Run until something is true. Returns the minutes that it took.
    fn wait(game: &mut Game, minutes: f32, mut is_done: impl FnMut(&Game) -> bool) -> Option<f32> {
        (0..(minutes * 60.0) as u32).find_map(|second| {
            game.run(1.0);
            is_done(game).then_some(second as f32 / 60.0)
        })
    }

    fn known_submarine(game: &Game) -> Option<&Contact> {
        let contacts = &game.battle.pictures[0].contacts;
        contacts
            .iter()
            .find(|c| c.class == Some(ShipClass::Submarine) && c.error < 500.0)
    }

    #[test]
    fn a_patrol_finds_a_submarine_and_asks_before_it_attacks() {
        let mut sunk = 0;
        for seed in 1..=4 {
            let mut game = Game::new(hunt_from_the_air(24_000.0, None), seed);
            game.fleet.ships[1].equipment.mounts.clear(); // it can only hide
            order(&mut game.fleet, 0, "patrol 20000 3000");
            let found = wait(&mut game, 60.0, |game| known_submarine(game).is_some());
            assert!(found.is_some_and(|minutes| minutes > 3.0), "{found:?}");
            let contact = known_submarine(&game).unwrap().id;

            order(&mut game.fleet, 0, &format!("attack contact {contact}"));
            game.run(20.0);
            let request = game.ask().expect("asks for permission");
            let plan = request.options.iter().find(|plan| plan.by_air);
            let mut plan = plan.expect("the helicopter can do it").clone();
            assert_eq!(game.fleet.helicopters[0].rounds("mk46"), 3);
            plan.count = 3;
            game.battle.approve(request.id, &plan, &mut game.fleet);
            wait(&mut game, 25.0, |game| {
                game.fleet.helicopters[0].rounds("mk46") == 0
            });
            let helicopter = &game.fleet.helicopters[0];
            assert_eq!(helicopter.rounds("mk46"), 0, "{:?}", helicopter.state);
            game.run(240.0);
            sunk += u32::from(game.fleet.ships[1].damage.is_out_of_action());
        }
        assert!(sunk >= 2, "{sunk} of 4");
    }

    #[test]
    fn it_lands_to_get_fuel_and_weapons_and_takes_off_again() {
        let mut game = Game::new(hunt_from_the_air(60_000.0, None), 1);
        order(&mut game.fleet, 0, "speed 15 knots");
        order(&mut game.fleet, 0, "patrol 8000 0");
        game.run(300.0);
        assert!(game.fleet.helicopters[0].is_airborne());
        // As if all torpedoes had been dropped.
        for (_, count) in &mut game.fleet.helicopters[0].load {
            *count = 0;
        }
        let state = |game: &Game| game.fleet.helicopters[0].state;
        let landed = wait(&mut game, 15.0, |g| matches!(state(g), State::Serviced(_)));
        assert!(landed.is_some(), "{:?}", state(&game));
        let started = wait(&mut game, 15.0, |g| state(g) == State::Airborne);
        assert!(started.is_some(), "{:?}", state(&game));
        let helicopter = &game.fleet.helicopters[0];
        assert_eq!((helicopter.rounds("mk46"), helicopter.reloads), (3, 1));

        order(&mut game.fleet, 0, "recall helicopters");
        let landed = wait(&mut game, 15.0, |g| !g.fleet.helicopters[0].is_airborne());
        assert!(landed.is_some());
        game.run(900.0);
        assert_eq!(state(&game), State::Ready, "it stays on deck");
        assert!(game.battle.projectiles.flying.is_empty());
    }

    #[test]
    fn missiles_from_the_air_reach_further_than_the_ship_sees() {
        let mut fleet = duel(60_000.0);
        board(&mut fleet, 0, Some("Strike"));
        fleet.ships[1].equipment.mounts.clear();
        let mut game = Game::new(fleet, 1);
        order(&mut game.fleet, 0, "patrol 25000 0");
        let found = wait(&mut game, 20.0, |game| {
            !game.battle.pictures[0].contacts.is_empty()
        });
        assert!(found.is_some(), "its radar looks over the horizon");
        let contact = game.battle.pictures[0].contacts[0].id;
        order(&mut game.fleet, 0, &format!("attack contact {contact}"));
        game.run(2.0);
        let request = game.ask().expect("asks for permission");
        let plan = request.options.iter().find(|plan| plan.by_air).cloned();
        let plan = plan.expect("the helicopter can do it");
        assert_eq!((plan.munition.id.as_str(), plan.count), ("penguin", 2));
        game.battle.approve(request.id, &plan, &mut game.fleet);
        wait(&mut game, 20.0, |game| {
            game.fleet.ships[1].damage.hull < 1.0
        });
        assert!(game.fleet.ships[1].damage.hull < 1.0);
    }

    #[test]
    fn nobody_shoots_at_a_helicopter_without_approval() {
        let mut fleet = duel(30_000.0);
        board(&mut fleet, 1, None);
        fleet.groups[1].patrol = Some(Vec2::new(12_000.0, 0.0));
        let mut game = Game::new(fleet, 1);
        order(&mut game.fleet, 0, "radar active");
        game.fleet.ships[1].equipment.mounts.clear();
        // Its own commander is careful, and would call it back.
        game.battle.commander = Commander::new(Side::Neutral);
        let is_asked = |game: &Game| {
            let request = game.ask();
            request.is_some_and(|r| matches!(r.purpose, Purpose::Aircraft { .. }))
        };
        assert!(wait(&mut game, 15.0, is_asked).is_some());
        let interceptors = ["essm", "sm2"].map(|id| game.rounds(0, id));
        game.run(20.0);
        assert_eq!(interceptors, ["essm", "sm2"].map(|id| game.rounds(0, id)));
        assert!(game.fleet.helicopters[0].is_airborne());

        // Approved, and again if they missed.
        let is_lost = wait(&mut game, 20.0, |game| game.fleet.helicopters[0].is_lost());
        assert!(is_lost.is_none(), "still nobody shot at it");
        for _ in 0..10 {
            if let Some(request) = game.ask() {
                let plan = request.options[0].clone();
                game.battle.approve(request.id, &plan, &mut game.fleet);
            }
            game.run(60.0);
        }
        assert!(game.fleet.helicopters[0].is_lost());
        assert!(!game.fleet.has_helicopter(1));
    }

    /// A Seahawk over a submarine that doesn't shoot, which is known well.
    fn over_a_submarine() -> Game {
        let mut game = Game::new(hunt_from_the_air(20_000.0, None), 3);
        game.fleet.ships[1].equipment.mounts.clear();
        order(&mut game.fleet, 0, "patrol 18000 1000");
        assert!(wait(&mut game, 30.0, |game| known_submarine(game).is_some()).is_some());
        game
    }

    /// Order an attack, and let the helicopter do it.
    fn attack_from_the_air(game: &mut Game) {
        let contact = game.battle.pictures[0].contacts[0].id;
        order(&mut game.fleet, 0, &format!("attack contact {contact}"));
        game.run(2.0);
        let request = game.ask().expect("asks for permission");
        let plan = request.options.iter().find(|plan| plan.by_air);
        let plan = plan.expect("the helicopter can do it").clone();
        game.battle.approve(request.id, &plan, &mut game.fleet);
        assert!(game.fleet.helicopters[0].strike.is_some());
    }

    #[test]
    fn it_comes_back_from_an_attack_when_it_is_recalled() {
        for has_patrol in [true, false] {
            let mut game = over_a_submarine();
            attack_from_the_air(&mut game);
            if !has_patrol {
                game.fleet.groups[0].patrol = None;
            }
            game.run(5.0);
            assert!(game.fleet.helicopters[0].is_out());
            order(&mut game.fleet, 0, "recall helicopters");
            game.run(2.0);
            let helicopter = &game.fleet.helicopters[0];
            assert_eq!(helicopter.activity(), Activity::Returning);
            assert_eq!(game.fleet.groups[0].attack, None);
            let landed = wait(&mut game, 15.0, |g| !g.fleet.helicopters[0].is_airborne());
            assert!(landed.is_some());
        }
    }

    #[test]
    fn it_goes_where_it_is_sent_even_if_it_has_found_a_submarine() {
        let is_there = |game: &Game| {
            let place = Vec2::new(2000.0, 14_000.0);
            game.fleet.helicopters[0].flat().distance(place) < PATROL_RADIUS
        };
        // Also in the middle of an attack.
        for attacks in [false, true] {
            let mut game = over_a_submarine();
            if attacks {
                attack_from_the_air(&mut game);
            }
            assert!(!is_there(&game));
            order(&mut game.fleet, 0, "patrol 2000 14000");
            assert!(wait(&mut game, 8.0, is_there).is_some(), "{attacks}");
        }
    }

    #[test]
    fn it_doesnt_hang_over_a_submarine_that_it_follows() {
        let mut game = over_a_submarine();
        game.run(180.0);
        let mut places = Vec::new();
        for _ in 0..8 {
            places.push(game.fleet.helicopters[0].flat());
            game.run(150.0);
        }
        let moved = places.windows(2).map(|p| p[0].distance(p[1]));
        assert!(moved.fold(f32::MAX, f32::min) > 300.0, "{places:?}");
        assert!(
            known_submarine(&game).is_some(),
            "it doesn't lose it either"
        );
    }

    #[test]
    fn it_doesnt_turn_around_again_when_it_is_short_of_fuel() {
        let mut game = Game::new(hunt_from_the_air(60_000.0, None), 1);
        order(&mut game.fleet, 0, "patrol 30000 0");
        wait(&mut game, 20.0, |g| {
            g.fleet.helicopters[0].flat().x > 25_000.0
        });
        game.fleet.helicopters[0].fuel = 760.0;
        let mut farthest = 0.0_f32;
        let landed = wait(&mut game, 12.0, |game| {
            let helicopter = &game.fleet.helicopters[0];
            if helicopter.activity() == Activity::Returning {
                farthest = helicopter.position.x;
            } else {
                assert!(farthest == 0.0 || !helicopter.is_airborne());
            }
            !helicopter.is_airborne()
        });
        assert!(landed.is_some());
        assert!(!game.fleet.helicopters[0].is_lost());
    }

    /// Fire this at a helicopter on patrol, two at a time. Returns how many of
    /// them it survived, and what it has left.
    fn survivors(munition: &str, has_decoys: bool) -> (u32, u32) {
        let catalog = crate::data::Catalog::load().0;
        let missile = catalog.arsenal.known_munition(munition).unwrap();
        let (mut alive, mut left) = (0, 0);
        for seed in 1..=60 {
            let mut fleet = duel(60_000.0);
            board(&mut fleet, 0, None);
            let mut game = Game::new(fleet, seed);
            game.battle.commander = Commander::new(Side::Neutral);
            order(&mut game.fleet, 0, "patrol 12000 0");
            game.run(100.0 + seed as f32);
            // Close enough to be seen by the ship that fires.
            game.fleet.ships[1].position = Vec2::new(18_000.0, 0.0);
            game.fleet.groups[1].radar = crate::orders::RadarMode::Active;
            game.fleet.ships[1].equipment.mounts.clear();
            game.run(2.0);
            if !has_decoys {
                game.fleet.helicopters[0].decoys.clear();
            }
            let target = Target::Missile(game.fleet.helicopters[0].flight().unwrap());
            let near = game.fleet.helicopters[0].position.with_y(20.0);
            for side in [-10.0, 10.0] {
                let from = near + Vec3::new(7000.0, 0.0, side);
                let battle = &mut game.battle;
                let missiles = &mut battle.projectiles;
                let missile = missile.clone();
                let random = &mut battle.random;
                missiles.launch(
                    Side::Enemy,
                    1,
                    missile,
                    from,
                    Vec3::Y,
                    target.clone(),
                    random,
                );
            }
            game.run(45.0);
            let helicopter = &game.fleet.helicopters[0];
            alive += u32::from(!helicopter.is_lost());
            left += helicopter
                .decoys
                .iter()
                .map(|(_, count)| count)
                .sum::<u32>();
        }
        (alive, left)
    }

    #[test]
    fn it_dodges_missiles_and_releases_decoys() {
        let full = 60 * 48;
        for munition in ["essm", "hq10"] {
            let (with, left) = survivors(munition, true);
            let (without, none) = survivors(munition, false);
            println!("{munition}: {with} of 60 survive, {without} without decoys, {left} left");
            assert_eq!(none, 0);
            assert!(left < full);
            assert!(with > without, "{with} and {without}");
            assert!((20..58).contains(&with), "neither helpless nor invincible");
        }
    }

    #[test]
    fn it_goes_on_with_its_patrol_after_it_has_dodged() {
        let mut fleet = duel(60_000.0);
        board(&mut fleet, 0, None);
        let mut game = Game::new(fleet, 1);
        order(&mut game.fleet, 0, "patrol 12000 0");
        let dips = |game: &Game| game.fleet.helicopters[0].is_listening();
        assert!(wait(&mut game, 15.0, dips).is_some());
        let catalog = crate::data::Catalog::load().0;
        let missile = catalog.arsenal.known_munition("hq10").unwrap().clone();
        let helicopter = &game.fleet.helicopters[0];
        let target = Target::Missile(helicopter.flight().unwrap());
        let start = helicopter.position;
        let from = start + Vec3::new(7000.0, 0.0, 0.0);
        let battle = &mut game.battle;
        let random = &mut battle.random;
        let missiles = &mut battle.projectiles;
        missiles.launch(Side::Enemy, 1, missile, from, Vec3::Y, target, random);
        missiles.flying.last_mut().unwrap().spoil();
        game.run(6.0);
        let helicopter = &game.fleet.helicopters[0];
        assert_eq!(helicopter.activity(), Activity::Evading);
        assert!(helicopter.velocity.length() > 20.0);
        assert!(!helicopter.is_listening());
        let missile = game.battle.projectiles.flying.last().unwrap();
        assert!(missile.is_noticed_by(Side::Ally), "the crew is warned");
        assert!(wait(&mut game, 6.0, dips).is_some());
        assert!(game.fleet.helicopters[0].position.y < 30.0);
    }

    #[test]
    fn it_goes_down_with_its_ship_or_finds_another_deck() {
        let mut fleet = crate::combat::tests::fleets(2, 60_000.0);
        board(&mut fleet, 0, None);
        board(&mut fleet, 1, None);
        let mut game = Game::new(fleet, 1);
        game.run(1.0);
        game.fleet.ships[0].damage.sinking = Some(1.0);
        game.run(1.0);
        assert!(game.fleet.helicopters[0].is_lost());
        assert!(!game.fleet.helicopters[1].is_lost());

        order(&mut game.fleet, 0, "patrol 5000 0");
        game.run(120.0);
        assert!(game.fleet.helicopters[1].is_airborne());
        game.fleet.ships[1].damage.sinking = Some(1.0);
        // The third ship is an enemy, so there is nowhere to go.
        game.run(5.0);
        assert_eq!(game.fleet.helicopters[1].home, 1);
        assert!(
            game.fleet.helicopters[1].is_airborne(),
            "until the fuel ends"
        );
    }
}
