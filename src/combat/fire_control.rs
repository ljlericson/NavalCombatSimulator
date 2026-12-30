//! Who fires what, and when. Ships never launch by themselves: they work out
//! what could be done and ask. Whoever commands the side approves one of the
//! options, changes it, or refuses. Only CIWS acts alone, see `projectiles.rs`.

use std::rc::Rc;

use glam::{Vec2, Vec3};

use crate::combat::planes::{ITSELF, Plane};
use crate::combat::projectiles::{Projectiles, Target, on_ship};
use crate::combat::random::Random;
use crate::combat::sensors::{self, Contact, Picture, Source};
use crate::combat::weapons::{MountKind, Munition, Role};
use crate::data::{ShipClass, Side};
use crate::effects::Effects;
use crate::fleet::Fleet;
use crate::noises::Kind;
use crate::orders::RadarMode;
use crate::ship::Ship;

/// Missiles that will pass further away than this are not a threat.
const MISS_DISTANCE: f32 = 8000.0;
/// Seconds without a shot after which guns give up on a target.
const GUNS_WAIT: f32 = 90.0;
/// Guns need to know where the target is to within this many metres.
const GUN_ERROR: f32 = 250.0;

/// How much further off than its own seeker reaches a target may be for a
/// torpedo on a wire, because it can still be steered.
const WIRE_HELP: f32 = 2.0;
/// Extra noise that a launch makes under water, compared to a warship under way.
const LAUNCH_NOISE: f32 = 0.6;
/// Share of the range within which a torpedo is likely to arrive. Beyond that,
/// the target can outrun it.
const TORPEDO_REACH: f32 = 0.5;
/// Metres within which torpedoes from the ship itself do as well as rockets.
const ROCKETS_WASTED: f32 = 5000.0;
/// Seconds that a group needs to work out how to shoot missiles down.
const PREPARATION: f32 = 3.0;
/// Seconds without missiles after which an attack is over.
const ALL_CLEAR: f32 = 15.0;
/// Metres from which helicopters and planes are worth an interceptor.
const AIRCRAFT_REACH: f32 = 40_000.0;
pub const PLANE_REACH: f32 = 70_000.0;
/// How well the position of a submarine has to be known for an aircraft, which
/// can look for it itself.
const AIR_SEARCH: f32 = 5000.0;

/// Who fires.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Carrier {
    #[default]
    Ships,
    /// Those of the group.
    Helicopters,
    /// The one from the airbase, which can help all groups.
    Plane,
}

/// Fire this many of these. For defence the number is per incoming missile.
#[derive(Clone, Debug)]
pub struct Plan {
    pub munition: Rc<Munition>,
    pub count: u32,
    pub by: Carrier,
}

impl Plan {
    fn new(munition: &Rc<Munition>, count: u32) -> Self {
        Self {
            munition: munition.clone(),
            count,
            by: Carrier::Ships,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Purpose {
    /// The id of a contact.
    Attack { contact: u32 },
    /// The ids of incoming missiles that nothing has been fired at.
    Defence { threats: Vec<u32> },
    /// Shoot down an enemy aircraft, by its id among the projectiles.
    Aircraft { id: u32 },
}

/// A group asks for permission to fire.
#[derive(Clone, Debug)]
pub struct Request {
    pub id: u32,
    pub side: Side,
    /// `ITSELF` if the plane from the airbase asks.
    pub group: usize,
    pub purpose: Purpose,
    /// The first one is what the ships recommend. Never empty.
    pub options: Vec<Plan>,
    /// Seconds since it was made.
    pub age: f32,
    /// Seconds until the first missile arrives.
    pub time_left: Option<f32>,
}

/// Missiles are coming, and the commander has to say what to do about them.
/// Ships only work out how to shoot them down once they are told to prepare.
#[derive(Clone, Debug)]
pub struct Alert {
    pub side: Side,
    /// The group that is in the best place to stop them.
    pub group: usize,
    /// The missiles that nothing is on its way to. Can be empty for a while,
    /// until it is clear whether they were hit.
    pub threats: Vec<u32>,
    /// Seconds until the first of them arrives.
    pub time_left: f32,
    pub answer: Answer,
    /// Missiles that the commander decided to wait for.
    seen: Vec<u32>,
    /// Seconds since the last threat.
    quiet: f32,
}

impl Alert {
    pub fn prepare(&mut self) {
        if !matches!(self.answer, Answer::Prepare(_)) {
            self.answer = Answer::Prepare(PREPARATION);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Undecided,
    /// Watch them for now. More missiles raise the question again.
    Wait,
    /// Work out an intercept and ask to fire it. Seconds that it still takes.
    Prepare(f32),
}

struct Launch {
    ship: usize,
    munition: Rc<Munition>,
    target: LaunchTarget,
}

#[derive(Clone, Copy, PartialEq)]
enum LaunchTarget {
    Contact(u32),
    Missile(u32),
}

struct GunOrder {
    group: usize,
    contact: u32,
    munition: Rc<Munition>,
    rounds: u32,
    waited: f32,
}

#[derive(Default)]
pub struct FireControl {
    pub requests: Vec<Request>,
    /// At most one for each group.
    pub alerts: Vec<Alert>,
    launches: Vec<Launch>,
    guns: Vec<GunOrder>,
    /// Groups that are carrying out an approved attack on a contact.
    engaged: Vec<(usize, u32)>,
    /// Missiles that the commander chose not to fire at.
    refused: Vec<u32>,
    last_id: u32,
}

impl FireControl {
    /// Forget everything that refers to groups, because they changed.
    pub fn reset(&mut self) {
        self.requests.clear();
        self.alerts.clear();
        self.guns.clear();
        self.engaged.clear();
    }

    pub fn request(&self, id: u32) -> Option<&Request> {
        self.requests.iter().find(|request| request.id == id)
    }

    /// Tell a group to get ready to shoot down what is coming at it.
    pub fn prepare(&mut self, group: usize) {
        for alert in self.alerts.iter_mut().filter(|a| a.group == group) {
            alert.prepare();
        }
    }

    /// Save the interceptors for now.
    pub fn wait(&mut self, group: usize) {
        for alert in self.alerts.iter_mut().filter(|a| a.group == group) {
            alert.answer = Answer::Wait;
            alert.seen.clone_from(&alert.threats);
        }
    }

    /// Fire as planned. Returns what the ships answer.
    pub fn approve(
        &mut self,
        id: u32,
        plan: &Plan,
        fleet: &mut Fleet,
        projectiles: &Projectiles,
        picture: &Picture,
    ) -> Option<String> {
        let index = self.requests.iter().position(|r| r.id == id)?;
        let request = self.requests.remove(index);
        let is_plane = request.group == ITSELF;
        let name = match is_plane {
            true => fleet.plane_of(request.side)?.airframe.name.clone(),
            false => fleet.groups.get(request.group)?.name.clone(),
        };
        let mut fired = 0;
        match request.purpose {
            Purpose::Attack { contact } => {
                let target = picture.contact(contact)?;
                if !is_plane {
                    self.engaged.push((request.group, contact));
                }
                if plan.by != Carrier::Ships {
                    let place = target.position;
                    let (who, count) = match plan.by {
                        Carrier::Plane => {
                            let count = send_plane(&request, plan, contact, fleet);
                            ("patrol plane", count)
                        }
                        _ => {
                            let group = request.group;
                            let count = send_helicopters(group, plan, contact, place, fleet);
                            ("helicopter", count)
                        }
                    };
                    return Some(match count {
                        _ if is_plane && count > 0 => {
                            format!("{name}: attacking with {count} {}", plan.munition.name)
                        }
                        0 => format!("{name}: no {who} can do that any more"),
                        _ => format!(
                            "{name}: {who} on its way with {count} {}",
                            plan.munition.name
                        ),
                    });
                }
                if plan.munition.role == Role::Shell {
                    self.guns.push(GunOrder {
                        group: request.group,
                        contact,
                        munition: plan.munition.clone(),
                        rounds: plan.count,
                        waited: 0.0,
                    });
                    return Some(format!("{name}: guns engaging contact {contact}"));
                }
                let target = (target.position, LaunchTarget::Contact(contact));
                for _ in 0..plan.count {
                    fired += u32::from(self.assign(request.group, plan, target, fleet));
                }
            }
            Purpose::Defence { .. } | Purpose::Aircraft { .. } => {
                let threats = match request.purpose {
                    Purpose::Defence { threats } => threats,
                    Purpose::Aircraft { id } => vec![id],
                    Purpose::Attack { .. } => Vec::new(),
                };
                // Interceptors are guided by the ship's own radar.
                fleet.groups[request.group].radar = RadarMode::Active;
                for threat in threats {
                    let Some(missile) = projectiles.get(threat) else {
                        continue;
                    };
                    let target = (missile.flat(), LaunchTarget::Missile(threat));
                    for _ in 0..plan.count {
                        fired += u32::from(self.assign(request.group, plan, target, fleet));
                    }
                }
            }
        }
        Some(format!("{name}: launching {fired} {}", plan.munition.name))
    }

    pub fn refuse(&mut self, id: u32, fleet: &mut Fleet) {
        let Some(index) = self.requests.iter().position(|r| r.id == id) else {
            return;
        };
        let request = self.requests.remove(index);
        match request.purpose {
            Purpose::Attack { .. } => {
                if let Some(group) = fleet.groups.get_mut(request.group) {
                    group.attack = None;
                } else if let Some(plane) = fleet.plane_of_mut(request.side) {
                    plane.cease_fire();
                }
            }
            Purpose::Defence { threats } => self.refused.extend(threats),
            Purpose::Aircraft { id } => self.refused.push(id),
        }
    }

    /// Give one round to the ship that can best spare it.
    fn assign(
        &mut self,
        group: usize,
        plan: &Plan,
        (place, target): (Vec2, LaunchTarget),
        fleet: &Fleet,
    ) -> bool {
        let id = &plan.munition.id;
        let left = |ship: usize| {
            let promised = self.launches.iter();
            let promised = promised.filter(|l| l.ship == ship && l.munition.id == *id);
            let rounds = fleet.ships[ship].equipment.rounds(id);
            rounds.saturating_sub(promised.count() as u32)
        };
        let ship = fleet.groups[group]
            .members
            .iter()
            .copied()
            .filter(|&ship| can_fire(fleet, ship, &plan.munition, place))
            .max_by_key(|&ship| left(ship))
            .filter(|&ship| left(ship) > 0);
        let Some(ship) = ship else {
            return false;
        };
        self.launches.push(Launch {
            ship,
            munition: plan.munition.clone(),
            target,
        });
        true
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
        for ship in &mut fleet.ships {
            for mount in &mut ship.equipment.mounts {
                mount.cooldown = (mount.cooldown - dt).max(0.0);
            }
        }
        for request in &mut self.requests {
            request.age += dt;
        }
        let mut reports = Vec::new();
        self.refused.retain(|id| projectiles.get(*id).is_some());
        self.plan_attacks(fleet, pictures, &mut reports);
        self.plan_air_attacks(fleet, pictures, &mut reports);
        self.plan_defence(dt, fleet, projectiles);
        self.plan_air_defence(fleet, projectiles);
        steer_torpedoes(fleet, pictures, projectiles);
        self.fire_missiles(fleet, pictures, projectiles, effects, random);
        self.fire_guns(dt, fleet, pictures, projectiles, effects, random);
        reports
    }

    fn plan_attacks(
        &mut self,
        fleet: &mut Fleet,
        pictures: &[Picture; 2],
        reports: &mut Vec<(Side, String)>,
    ) {
        // Drop what belongs to an attack that was called off or replaced.
        let wanted = |group: usize, contact: u32| {
            let group = fleet.groups.get(group);
            group.is_some_and(|group| group.attack == Some(contact))
        };
        self.requests.retain(|request| match request.purpose {
            Purpose::Attack { contact } if request.group == ITSELF => {
                let plane = fleet.plane_of(request.side);
                plane.is_some_and(|plane| plane.attack == Some(contact))
            }
            Purpose::Attack { contact } => wanted(request.group, contact),
            Purpose::Defence { .. } | Purpose::Aircraft { .. } => true,
        });
        self.engaged
            .retain(|(group, contact)| wanted(*group, *contact));
        self.guns.retain(|order| wanted(order.group, order.contact));

        for index in 0..fleet.groups.len() {
            let Some(id) = fleet.groups[index].attack else {
                continue;
            };
            let side = fleet.groups[index].side;
            let name = &fleet.groups[index].name;
            let members = &fleet.groups[index].members;
            let Some(contact) = pictures[side as usize].contact(id) else {
                reports.push((side, format!("{name}: contact {id} is lost")));
                self.launches.retain(|launch| {
                    launch.target != LaunchTarget::Contact(id) || !members.contains(&launch.ship)
                });
                fleet.groups[index].attack = None;
                continue;
            };
            if self.engaged.contains(&(index, id)) {
                let mut helicopters = fleet.helicopters_of(index);
                let plane = fleet.plane_of(side).and_then(|plane| plane.strike.as_ref());
                let plane_is_busy = plane.is_some_and(|s| s.group == index && s.contact == id);
                let busy = self.guns.iter().any(|order| order.group == index)
                    || plane_is_busy
                    || helicopters.any(|h| h.strike.as_ref().is_some_and(|s| s.contact == id))
                    || self.launches.iter().any(|launch| {
                        launch.target == LaunchTarget::Contact(id) && members.contains(&launch.ship)
                    });
                drop(helicopters);
                if !busy {
                    fleet.groups[index].attack = None; // everything is on its way
                }
                continue;
            }
            let asked = self.requests.iter().any(
                |r| matches!(r.purpose, Purpose::Attack { contact } if contact == id && r.group == index),
            );
            if asked {
                continue;
            }
            let near = pictures[side as usize].contacts.iter();
            let near = near.filter(|c| c.position.distance(contact.position) < 6000.0);
            let options = attack_options(fleet, index, contact, near.count() as u32);
            if options.is_empty() {
                let is_submarine = contact.class == Some(ShipClass::Submarine);
                let roles = match is_submarine {
                    true => [Role::Torpedo, Role::AntiSubmarine].as_slice(),
                    false => &[Role::AntiShip, Role::Shell, Role::Torpedo],
                };
                let mut in_range = roles
                    .iter()
                    .flat_map(|role| available(fleet, index, *role, contact.position));
                let too_deep = members.iter().any(|&ship| {
                    let ship = &fleet.ships[ship];
                    !ship.is_near_surface() && ship.equipment.count(Role::AntiShip) > 0
                });
                let text = if in_range.next().is_some() {
                    format!("{name}: we don't know well enough where contact {id} is")
                } else if too_deep && !is_submarine {
                    format!(
                        "{name}: contact {id} is out of torpedo range, and we are too deep for \
                         missiles"
                    )
                } else {
                    format!("{name}: no weapon can reach contact {id}")
                };
                reports.push((side, text));
                fleet.groups[index].attack = None;
                continue;
            }
            self.last_id += 1;
            self.requests.push(Request {
                id: self.last_id,
                side,
                group: index,
                purpose: Purpose::Attack { contact: id },
                options,
                age: 0.0,
                time_left: None,
            });
        }
    }

    /// The same for planes that were ordered to attack.
    fn plan_air_attacks(
        &mut self,
        fleet: &mut Fleet,
        pictures: &[Picture; 2],
        reports: &mut Vec<(Side, String)>,
    ) {
        for plane in &mut fleet.planes {
            let Some(id) = plane.attack.filter(|_| plane.strike.is_none()) else {
                continue;
            };
            let side = plane.side;
            let asked = self.requests.iter().position(|r| {
                let is_attack = matches!(r.purpose, Purpose::Attack { contact } if contact == id);
                is_attack && r.group == ITSELF && r.side == side
            });
            let contact = pictures[side as usize].contact(id);
            let options = contact.map_or(Vec::new(), |contact| plane_options(plane, contact));
            if options.is_empty() {
                let name = &plane.airframe.name;
                let text = match contact {
                    None => format!("{name}: contact {id} is lost"),
                    Some(_) if plane.load.iter().all(|(_, count)| *count == 0) => {
                        format!("{name} has no weapons left")
                    }
                    Some(contact) if contact.class == Some(ShipClass::Submarine) => {
                        format!("{name} can't drop torpedoes on contact {id} yet")
                    }
                    Some(_) => format!("{name} has nothing to attack contact {id} with"),
                };
                reports.push((side, text));
                plane.cease_fire();
                if let Some(asked) = asked {
                    self.requests.remove(asked);
                }
                continue;
            }
            if let Some(asked) = asked {
                self.requests[asked].options = options;
                continue;
            }
            self.last_id += 1;
            self.requests.push(Request {
                id: self.last_id,
                side,
                group: ITSELF,
                purpose: Purpose::Attack { contact: id },
                options,
                age: 0.0,
                time_left: None,
            });
        }
    }

    /// Raise the alarm about incoming missiles. Groups that were told to prepare
    /// ask to shoot at them, and bring earlier questions up to date.
    fn plan_defence(&mut self, dt: f32, fleet: &Fleet, projectiles: &Projectiles) {
        // The threats that each group should deal with, with seconds to impact.
        let mut threats: Vec<Vec<(u32, f32)>> = vec![Vec::new(); fleet.groups.len()];
        // The range of each ship's interceptors, and the height of its radar.
        let reach: Vec<Option<(f32, f32)>> = if projectiles.flying.is_empty() {
            Vec::new()
        } else {
            fleet.ships.iter().map(interceptor_reach).collect()
        };
        for missile in &projectiles.flying {
            let side = missile.side.other();
            if missile.munition.role != Role::AntiShip
                || !missile.is_noticed_by(side)
                || self.refused.contains(&missile.id)
                || self.is_covered(missile.id, projectiles)
            {
                continue;
            }
            let from = missile.flat();
            let course = Vec2::new(missile.velocity.x, missile.velocity.z);
            let ships = fleet
                .groups
                .iter()
                .enumerate()
                .filter(|(_, group)| group.side == side)
                .flat_map(|(index, group)| group.members.iter().map(move |ship| (index, *ship)))
                .map(|(group, ship)| {
                    // How close will it come if it flies on like this?
                    let way = fleet.ships[ship].position - from;
                    let ahead = way.dot(course) / course.length_squared().max(1.0);
                    let miss = (way - course * ahead).length();
                    let in_danger = ahead > 0.0 && miss < MISS_DISTANCE;
                    (group, ship, way.length(), in_danger)
                });
            let closest = ships
                .clone()
                .filter(|(.., in_danger)| *in_danger)
                .map(|(_, _, distance, _)| distance)
                .reduce(f32::min);
            let Some(closest) = closest else {
                continue; // it will hit nobody
            };
            // The closest group that can do something about it. Groups that
            // aren't in danger themselves help if they see the missile.
            let height = missile.position.y;
            let defender = ships
                .filter(|(_, ship, distance, in_danger)| {
                    let reach = reach[*ship];
                    reach.is_some_and(|(range, antenna)| {
                        let sight = sensors::horizon(antenna, height.max(1.0));
                        *distance < range && (*in_danger || *distance < sight)
                    })
                })
                .min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some((group, ..)) = defender {
                threats[group].push((missile.id, closest / missile.munition.speed));
            }
        }
        for (group, threats) in threats.into_iter().enumerate() {
            let open = self
                .requests
                .iter()
                .position(|r| r.group == group && matches!(r.purpose, Purpose::Defence { .. }));
            let options = defence_options(fleet, group, &threats, projectiles);
            let can_act = !options.is_empty();
            let is_ready = self.sound_alarm(dt, fleet, group, &threats, can_act);
            if !is_ready || threats.is_empty() || options.is_empty() {
                if let Some(open) = open {
                    self.requests.remove(open);
                }
                continue;
            }
            let time_left = threats.iter().map(|t| t.1).fold(f32::MAX, f32::min);
            let purpose = Purpose::Defence {
                threats: threats.iter().map(|t| t.0).collect(),
            };
            match open {
                Some(open) => {
                    let request = &mut self.requests[open];
                    request.purpose = purpose;
                    request.options = options;
                    request.time_left = Some(time_left);
                }
                None => {
                    self.last_id += 1;
                    self.requests.push(Request {
                        id: self.last_id,
                        side: fleet.groups[group].side,
                        group,
                        purpose,
                        options,
                        age: 0.0,
                        time_left: Some(time_left),
                    });
                }
            }
        }
    }

    /// Groups ask before they shoot at an aircraft of the other side.
    fn plan_air_defence(&mut self, fleet: &Fleet, projectiles: &Projectiles) {
        let mut wanted: Vec<(usize, u32, Vec<Plan>)> = Vec::new();
        for target in projectiles.flying.iter().filter(|p| p.is_aircraft()) {
            let side = target.side.other();
            if !target.is_noticed_by(side)
                || self.refused.contains(&target.id)
                || self.is_covered(target.id, projectiles)
            {
                continue;
            }
            let place = target.flat();
            let worth_it = match target.is_plane() {
                true => PLANE_REACH,
                false => AIRCRAFT_REACH,
            };
            let reach = |ship: usize| {
                let ship = &fleet.ships[ship];
                let (range, antenna) = interceptor_reach(ship)?;
                let sight = sensors::horizon(antenna, target.position.y.max(1.0));
                let distance = ship.position.distance(place);
                (distance < range.min(sight).min(worth_it)).then_some(distance)
            };
            let groups = fleet.groups.iter().enumerate();
            let nearest = groups
                .filter(|(_, group)| group.side == side && group.role.is_naval())
                .filter_map(|(index, group)| {
                    let ships = group.members.iter().filter_map(|&ship| reach(ship));
                    Some((index, ships.reduce(f32::min)?))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((group, _)) = nearest else {
                continue;
            };
            let mut interceptors = available(fleet, group, Role::Interceptor, place);
            interceptors.sort_by(|a, b| a.0.range.total_cmp(&b.0.range));
            let options: Vec<Plan> = [2, 1]
                .iter()
                .flat_map(|count| interceptors.iter().map(move |(m, left)| (m, *left, *count)))
                .filter(|(_, left, count)| left >= count)
                .map(|(munition, _, count)| Plan::new(munition, count))
                .collect();
            if !options.is_empty() {
                wanted.push((group, target.id, options));
            }
        }
        self.requests.retain(|request| match request.purpose {
            Purpose::Aircraft { id } => wanted.iter().any(|(_, target, _)| *target == id),
            _ => true,
        });
        for (group, id, options) in wanted {
            let mut requests = self.requests.iter_mut();
            let open = requests
                .find(|r| matches!(r.purpose, Purpose::Aircraft { id: target } if target == id));
            if let Some(open) = open {
                (open.group, open.options) = (group, options);
                continue;
            }
            self.last_id += 1;
            self.requests.push(Request {
                id: self.last_id,
                side: fleet.groups[group].side,
                group,
                purpose: Purpose::Aircraft { id },
                options,
                age: 0.0,
                time_left: None,
            });
        }
    }

    /// Keep the alert of a group up to date. Returns true if the group should
    /// ask to fire at the threats.
    fn sound_alarm(
        &mut self,
        dt: f32,
        fleet: &Fleet,
        group: usize,
        threats: &[(u32, f32)],
        can_act: bool,
    ) -> bool {
        let known = self.alerts.iter().position(|alert| alert.group == group);
        let ids: Vec<u32> = threats.iter().map(|threat| threat.0).collect();
        let is_quiet = ids.is_empty() || !can_act;
        let alert = match known {
            Some(known) if is_quiet && self.alerts[known].quiet + dt > ALL_CLEAR => {
                self.alerts.remove(known);
                return false;
            }
            Some(known) => &mut self.alerts[known],
            None if is_quiet => return false,
            None => {
                self.alerts.push(Alert {
                    side: fleet.groups[group].side,
                    group,
                    threats: Vec::new(),
                    time_left: 0.0,
                    answer: Answer::Undecided,
                    seen: Vec::new(),
                    quiet: 0.0,
                });
                self.alerts.last_mut().expect("just added")
            }
        };
        if is_quiet {
            alert.quiet += dt;
            alert.threats.clear();
            return false;
        }
        alert.quiet = 0.0;
        alert.time_left = threats.iter().map(|t| t.1).fold(f32::MAX, f32::min);
        if alert.answer == Answer::Wait && ids.iter().any(|id| !alert.seen.contains(id)) {
            alert.answer = Answer::Undecided;
        }
        alert.threats = ids;
        if let Answer::Prepare(left) = &mut alert.answer {
            *left = (*left - dt).max(0.0);
        }
        alert.answer == Answer::Prepare(0.0)
    }

    /// Is something already on its way to this missile?
    pub fn is_covered(&self, missile: u32, projectiles: &Projectiles) -> bool {
        let planned = LaunchTarget::Missile(missile);
        self.launches.iter().any(|launch| launch.target == planned)
            || projectiles
                .flying
                .iter()
                // CIWS is the last resort, not something to rely on.
                .filter(|p| p.munition.role != Role::PointDefence)
                .any(|p| matches!(p.target, Target::Missile(id) if id == missile))
    }

    fn fire_missiles(
        &mut self,
        fleet: &mut Fleet,
        pictures: &[Picture; 2],
        projectiles: &mut Projectiles,
        effects: &mut Effects,
        random: &mut Random,
    ) {
        self.launches.retain(|launch| {
            let side = fleet.side_of(launch.ship);
            let ship = &mut fleet.ships[launch.ship];
            let (Some(side), false) = (side, ship.damage.is_lost()) else {
                return false;
            };
            let id = &launch.munition.id;
            if ship.equipment.rounds(id) == 0 {
                return false;
            }
            let (target, place) = match launch.target {
                LaunchTarget::Contact(id) => {
                    let Some(contact) = pictures[side as usize].contact(id) else {
                        return false;
                    };
                    let target = Target::Ship {
                        aim: contact.position,
                        velocity: contact.velocity,
                        locked: None,
                    };
                    (target, contact.position)
                }
                LaunchTarget::Missile(id) => {
                    let Some(missile) = projectiles.get(id) else {
                        return false;
                    };
                    let radar = ship.equipment.radar.as_ref();
                    let channels = radar.map_or(0, |radar| radar.channels);
                    if !ship.damage.radar_works || channels == 0 {
                        return false;
                    }
                    if projectiles.guided_by(launch.ship) >= channels {
                        return true; // wait for one of them to arrive
                    }
                    (Target::Missile(id), missile.flat())
                }
            };
            let (origin, rotation) = (ship.world_position(), ship.world_rotation());
            let Some(mount) = ship.equipment.mounts.iter_mut().find_map(|mount| {
                let ready = mount.fire(id);
                ready.then_some(&*mount)
            }) else {
                return true; // still busy with the one before
            };
            let is_tube = mount.kind == MountKind::TorpedoTubes;
            let (is_submerged, mount_kind) = (ship.hull.dive.is_some(), mount.kind);
            let mut position = origin + rotation * on_ship(mount.position);
            let is_torpedo = launch.munition.role == Role::Torpedo;
            if !is_torpedo {
                position.y = position.y.max(1.0); // where it breaks the surface
            }
            if is_submerged {
                ship.uproar += LAUNCH_NOISE;
            }
            let way = place - ship.position;
            let level = Vec3::new(way.x, 0.0, way.y).normalize_or(Vec3::X);
            let direction = match mount_kind {
                MountKind::Vls => Vec3::Y,
                _ if is_torpedo => level,
                MountKind::TorpedoTubes => Vec3::Y,
                _ => level + Vec3::Y * 0.8,
            };
            if !is_torpedo {
                effects.launch(position, direction);
                if is_tube {
                    effects.splash(position.with_y(0.0), 10.0);
                }
            } else if side == Side::Ally {
                // Only the crew hears it: it must not warn anybody.
                effects.noise(Kind::TorpedoLaunch, position, 1.0);
            }
            projectiles.launch(
                side,
                launch.ship,
                launch.munition.clone(),
                position,
                direction,
                target,
                random,
            );
            if let LaunchTarget::Contact(contact) = launch.target
                && launch.munition.wire
                && let Some(torpedo) = projectiles.flying.last_mut()
            {
                torpedo.wire = Some(contact);
            }
            false
        });
    }

    fn fire_guns(
        &mut self,
        dt: f32,
        fleet: &mut Fleet,
        pictures: &[Picture; 2],
        projectiles: &mut Projectiles,
        effects: &mut Effects,
        random: &mut Random,
    ) {
        for order in &mut self.guns {
            order.waited += dt;
            let Some(group) = fleet.groups.get(order.group) else {
                continue;
            };
            let side = group.side;
            let Some(contact) = pictures[side as usize].contact(order.contact) else {
                continue;
            };
            if contact.error > GUN_ERROR {
                continue;
            }
            // While the target is in sight, the crew corrects its aim by the
            // splashes. After that it relies on the last known course.
            let watched = contact.age < 2.0 && contact.source != Source::Passive;
            let place = if watched {
                fleet.ships[contact.ship].position
            } else {
                contact.position
            };
            let munition = &order.munition;
            for &index in &group.members {
                let ship = &mut fleet.ships[index];
                let distance = ship.position.distance(place);
                if ship.damage.is_lost() || distance > munition.range {
                    continue;
                }
                let aim = place + contact.velocity * distance / munition.speed;
                let way = aim - ship.position;
                let direction = way.x.atan2(-way.y) - ship.heading;
                let (origin, rotation) = (ship.world_position(), ship.world_rotation());
                for mount in &mut ship.equipment.mounts {
                    let ready = order.rounds > 0
                        && mount.kind == MountKind::Gun
                        && mount.covers(direction)
                        && mount.fire(&munition.id);
                    if ready {
                        order.rounds -= 1;
                        order.waited = 0.0;
                        let from = origin + rotation * on_ship(mount.position);
                        let forward = Vec3::new(way.x, 0.0, way.y).normalize_or_zero();
                        effects.muzzle(from + forward * 5.0, forward, munition.warhead);
                        projectiles.fire_shell(side, munition.clone(), from, aim, random);
                    }
                }
            }
        }
        self.guns
            .retain(|order| order.rounds > 0 && order.waited < GUNS_WAIT);
    }
}

/// Hand an attack to helicopters of the group. Returns the number of rounds that
/// they take along.
fn send_helicopters(
    group: usize,
    plan: &Plan,
    contact: u32,
    place: Vec2,
    fleet: &mut Fleet,
) -> u32 {
    let mut left = plan.count;
    let members = &fleet.groups[group].members;
    for helicopter in &mut fleet.helicopters {
        let home = fleet.ships[helicopter.home].position;
        if !members.contains(&helicopter.home)
            || !helicopter.can_attack(&plan.munition, place, home)
        {
            continue;
        }
        let count = helicopter.rounds(&plan.munition.id).min(left);
        if count > 0 {
            helicopter.attack(contact, plan.munition.clone(), count);
            left -= count;
        }
    }
    plan.count - left
}

/// The same for the plane of their side.
fn send_plane(request: &Request, plan: &Plan, contact: u32, fleet: &mut Fleet) -> u32 {
    let plane = fleet.plane_of_mut(request.side);
    let Some(plane) = plane.filter(|plane| plane.can_attack(&plan.munition)) else {
        return 0;
    };
    let count = plane.rounds(&plan.munition.id).min(plan.count);
    plane.attack(request.group, contact, plan.munition.clone(), count);
    count
}

/// Whoever fired a torpedo tells it where the target is now.
fn steer_torpedoes(fleet: &Fleet, pictures: &[Picture; 2], projectiles: &mut Projectiles) {
    for torpedo in &mut projectiles.flying {
        let Some(wire) = torpedo.wire else {
            continue;
        };
        if fleet.ships[torpedo.by].damage.is_lost() {
            torpedo.wire = None;
            continue;
        }
        let contact = pictures[torpedo.side as usize].contact(wire);
        if let Some(contact) = contact.filter(|contact| contact.age < 5.0) {
            torpedo.redirect(contact.position, contact.velocity);
        }
    }
}

/// How far a ship can fire interceptors, and the height of the radar that
/// guides them. `None` if it can't.
fn interceptor_reach(ship: &Ship) -> Option<(f32, f32)> {
    let radar = ship.equipment.radar.as_ref()?;
    if !ship.damage.radar_works || ship.damage.is_lost() {
        return None;
    }
    let mounts = ship.equipment.mounts.iter().filter(|mount| mount.working);
    let range = mounts
        .flat_map(|mount| &mount.load)
        .filter(|(munition, count)| munition.role == Role::Interceptor && *count > 0)
        .map(|(munition, _)| munition.range)
        .reduce(f32::max)?;
    Some((range, radar.height))
}

/// Is this ship able to use the munition against something at this place?
fn can_fire(fleet: &Fleet, ship: usize, munition: &Munition, place: Vec2) -> bool {
    let ship = &fleet.ships[ship];
    let distance = ship.position.distance(place);
    let guided = munition.role != Role::Interceptor
        || (ship.damage.radar_works && ship.equipment.radar.is_some());
    let can_launch = munition.role == Role::Torpedo || ship.is_near_surface();
    !ship.damage.is_lost()
        && can_launch
        && guided
        && distance < munition.range
        && distance > munition.min_range
        && ship.equipment.rounds(&munition.id) > 0
}

/// Everything in the group that could be used at a place, with the number of
/// rounds.
pub fn available(fleet: &Fleet, group: usize, role: Role, place: Vec2) -> Vec<(Rc<Munition>, u32)> {
    let mut found: Vec<(Rc<Munition>, u32)> = Vec::new();
    for &ship in &fleet.groups[group].members {
        for (munition, count) in fleet.ships[ship].equipment.stores() {
            if munition.role != role || !can_fire(fleet, ship, &munition, place) {
                continue;
            }
            match found.iter_mut().find(|(m, _)| m.id == munition.id) {
                Some((_, total)) => *total += count,
                None => found.push((munition, count)),
            }
        }
    }
    found
}

/// Can an aircraft use this against a contact that is known this well?
fn suits(munition: &Munition, contact: &Contact) -> bool {
    let is_submarine = contact.class == Some(ShipClass::Submarine);
    match munition.role {
        Role::Torpedo => is_submarine && contact.error < AIR_SEARCH,
        _ => !is_submarine && contact.error < munition.seeker_range,
    }
}

/// What the plane of a side could do about a contact.
fn plane_options(plane: &Plane, contact: &Contact) -> Vec<Plan> {
    let load = plane.load.iter();
    load.filter(|(munition, _)| suits(munition, contact) && plane.can_attack(munition))
        .map(|(munition, count)| {
            let most = match munition.role {
                Role::AntiShip => 4,
                _ => 2,
            };
            Plan {
                by: Carrier::Plane,
                ..Plan::new(munition, (*count).min(most))
            }
        })
        .collect()
}

/// What helicopters of the group and the plane of its side could do about a
/// contact.
fn air_options(fleet: &Fleet, group: usize, contact: &Contact) -> Vec<Plan> {
    let mut found: Vec<Plan> = Vec::new();
    for helicopter in fleet.helicopters_of(group) {
        let home = fleet.ships[helicopter.home].position;
        for (munition, count) in &helicopter.load {
            let can_do =
                suits(munition, contact) && helicopter.can_attack(munition, contact.position, home);
            if !can_do {
                continue;
            }
            match found.iter_mut().find(|p| p.munition.id == munition.id) {
                Some(plan) => plan.count = (plan.count + count).min(2),
                None => found.push(Plan {
                    by: Carrier::Helicopters,
                    ..Plan::new(munition, (*count).min(2))
                }),
            }
        }
    }
    let plane = fleet.plane_of(fleet.groups[group].side);
    found.extend(plane.map_or(Vec::new(), |plane| plane_options(plane, contact)));
    found
}

/// `near` is how many enemy ships could defend each other.
pub fn attack_options(fleet: &Fleet, group: usize, contact: &Contact, near: u32) -> Vec<Plan> {
    let mut options = Vec::new();
    let place = contact.position;
    let torpedoes = torpedo_options(fleet, group, contact);
    if contact.class == Some(ShipClass::Submarine) {
        for (rocket, count) in available(fleet, group, Role::AntiSubmarine, place) {
            let reach = rocket.torpedo.as_ref().map_or(0.0, |t| t.seeker_range);
            if contact.error < reach * 1.5 {
                for wanted in [2, 4] {
                    options.push(Plan::new(&rocket, count.min(wanted)));
                }
            }
        }
        // Rockets are much faster, but only reach the place where it was.
        let close = fleet.groups[group].members.iter().any(|&ship| {
            let distance = fleet.ships[ship].position.distance(place);
            distance < ROCKETS_WASTED
        });
        let at = if close { 0 } else { options.len() };
        options.splice(at..at, torpedoes);
        options.extend(air_options(fleet, group, contact));
        return options;
    }
    // Large missiles are wasted on small boats, and may find somebody else.
    let is_boat = contact.class == Some(ShipClass::Fishing);
    // A few missiles would be shot down one by one, so more ships need more.
    let salvo = if is_boat {
        1
    } else {
        4 + near.saturating_sub(1) * 2
    };
    let mut missiles = available(fleet, group, Role::AntiShip, place);
    // The seeker has to come close enough to find the ship.
    missiles.retain(|(missile, _)| contact.error < missile.seeker_range);
    missiles.sort_by(|a, b| a.0.range.total_cmp(&b.0.range)); // keep long ranges for later
    for (munition, count) in &missiles {
        options.push(Plan::new(munition, salvo.min(*count)));
    }
    let precise = contact.error < GUN_ERROR;
    if precise {
        for (munition, count) in available(fleet, group, Role::Shell, place) {
            let burst = match munition.warhead < 1.0 {
                true => 200,
                false if is_boat => 20,
                false => 60,
            };
            options.push(Plan::new(&munition, burst.min(count)));
        }
    }
    let likely = torpedoes.first().is_some_and(|plan| {
        let mut members = fleet.groups[group].members.iter();
        members.any(|&ship| {
            let distance = fleet.ships[ship].position.distance(place);
            distance < plan.munition.range * TORPEDO_REACH
        })
    });
    // Submarines don't have to show themselves for that.
    let at = if likely && fleet.is_submarine_group(group) {
        0
    } else {
        options.len()
    };
    options.splice(at..at, torpedoes);
    if let Some((munition, count)) = missiles.first() {
        options.push(Plan::new(munition, (salvo * 2).min(*count)));
    }
    options.extend(air_options(fleet, group, contact));
    if is_boat {
        let rank = |plan: &Plan| match plan.munition.role {
            Role::Shell if plan.munition.warhead >= 1.0 => 0,
            Role::Shell => 1,
            _ => 2 + u8::from(plan.by != Carrier::Ships),
        };
        options.sort_by_key(rank);
    }
    options
}

fn torpedo_options(fleet: &Fleet, group: usize, contact: &Contact) -> Vec<Plan> {
    let mut options = Vec::new();
    for (munition, count) in available(fleet, group, Role::Torpedo, contact.position) {
        let help = if munition.wire { WIRE_HELP } else { 1.0 };
        if contact.error < munition.seeker_range * help {
            for wanted in [2, 4] {
                if wanted == 2 || count > 2 {
                    options.push(Plan::new(&munition, count.min(wanted)));
                }
            }
        }
    }
    options
}

fn defence_options(
    fleet: &Fleet,
    group: usize,
    threats: &[(u32, f32)],
    projectiles: &Projectiles,
) -> Vec<Plan> {
    let first = threats.iter().min_by(|a, b| a.1.total_cmp(&b.1));
    let Some(missile) = first.and_then(|(id, _)| projectiles.get(*id)) else {
        return Vec::new();
    };
    let place = missile.flat();
    let mut interceptors = available(fleet, group, Role::Interceptor, place);
    interceptors.retain(|(interceptor, _)| {
        // Both fly towards each other. They have to meet outside the minimum
        // range, and launching takes a moment.
        let members = fleet.groups[group].members.iter();
        let distance = members
            .map(|ship| fleet.ships[*ship].position.distance(place))
            .fold(f32::MAX, f32::min);
        let speed = interceptor.speed * 0.8;
        let meeting = distance * speed / (speed + missile.munition.speed);
        meeting > interceptor.min_range
    });
    // The short range ones are more numerous and more reliable.
    interceptors.sort_by(|a, b| a.0.range.total_cmp(&b.0.range));
    let mut options = Vec::new();
    for per_missile in [2, 1, 3] {
        for (munition, count) in &interceptors {
            if *count >= per_missile {
                options.push(Plan::new(munition, per_missile));
            }
        }
    }
    options
}
