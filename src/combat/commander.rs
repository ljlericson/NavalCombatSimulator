//! The enemy's commander. It knows only what its own sensors report, and acts
//! only through orders and fire requests, exactly like the player.
//!
//! Deciding and doing are separate: `choose_intent` picks what a group should
//! try, and `Commander::carry_out` works out the details. A language model can
//! later take the place of `choose_intent`: it would get the `Situation` as text
//! and answer with one of the `Intent`s.

use glam::Vec2;

use crate::combat::fire_control::{
    self, Answer, Carrier, FireControl, Plan, Purpose, Request, available,
};
use crate::combat::helicopters;
use crate::combat::planes;
use crate::combat::projectiles::{Projectiles, Target};
use crate::combat::random::Random;
use crate::combat::scenario::{Goal, Scenario};
use crate::combat::sensors::{Contact, Picture};
use crate::combat::submarines::Hunt;
use crate::combat::weapons::{MountKind, Role};
use crate::data::{ShipClass, Side, limits};
use crate::fleet::{Fleet, When};
use crate::orders::{Order, RadarMode, SonarMode};

/// Seconds between decisions, and until a request is answered.
const THINK: f32 = 3.0;
const REACTION: f32 = 5.0;
/// The same for defence, on top of the time that ships need to prepare it.
const QUICK_REACTION: f32 = 2.0;
/// Seconds to wait for the result of an attack before the next one.
const PATIENCE: f32 = 420.0;
/// Seconds from the start until it calls its patrol plane.
const SETTLING: f32 = 240.0;
/// Seconds that the radar stays on after a missile warning.
const ALERT: f32 = 240.0;
/// While searching, the radar is on for a part of each period.
const SWEEP_PERIOD: f32 = 900.0;
const SWEEP: f32 = 120.0;
/// Seconds from one chaff screen to the next.
const SCREEN_INTERVAL: f32 = 480.0;
/// How much closer supply ships seem to those who hunt them.
const APPETITE: f32 = 0.25;
/// Distance to keep from the enemy while there are missiles left.
const STAND_OFF: f32 = 28_000.0;
const GUN_FIGHT: f32 = 14_000.0;
/// Metres at which ships usually see each other by radar, and at which it makes
/// no sense to hide any more.
const RADAR_REACH: f32 = 38_000.0;
const CLOSE: f32 = 25_000.0;
/// Seconds between gun attacks.
const RELOAD: f32 = 90.0;
/// A new destination has to be this different from the last one.
const NEW_COURSE: f32 = 3000.0;
/// Seconds that active sonar and towed sonars stay in use after a submarine was
/// noticed.
const SUBMARINE_ALERT: f32 = 900.0;
/// How far from the middle of the map to search.
const SEARCH_AREA: f32 = 25_000.0;

/// What a group is trying to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Look for the enemy, mostly in silence.
    Search,
    /// Go to the place that the battle is about, and stay there.
    Secure,
    /// Stay with the supply ships of its own side.
    Guard,
    /// Close in and fire.
    Attack,
    /// Get away to save what is left.
    Withdraw,
}

/// Everything that matters for the choice.
#[derive(Clone, Copy, Debug)]
pub struct Situation {
    /// Is there a place to take or protect?
    pub has_objective: bool,
    pub contacts: usize,
    /// Share of the side's ships that are out of action.
    pub losses: f32,
    /// Does the group have weapons to attack with?
    pub armed: bool,
    /// Are there supply ships that this group should protect?
    pub has_charge: bool,
    /// Has it found the supply ships that it is supposed to sink?
    pub has_prey: bool,
}

/// The rules for picking an intent.
pub fn choose_intent(situation: &Situation) -> Intent {
    if !situation.armed && !situation.has_objective {
        Intent::Withdraw
    } else if situation.losses > 0.5 && !situation.has_objective && !situation.has_charge {
        Intent::Withdraw
    } else if situation.has_charge {
        Intent::Guard
    } else if situation.armed && situation.has_prey {
        Intent::Attack
    } else if situation.has_objective {
        Intent::Secure // still fires at whatever it finds on the way
    } else if situation.contacts > 0 {
        Intent::Attack
    } else {
        Intent::Search
    }
}

#[derive(Clone, Default)]
struct GroupState {
    course: Option<Vec2>,
    /// When each contact was last attacked.
    attacked: Vec<(u32, f32)>,
    alert_until: f32,
    /// When a chaff screen makes sense again.
    next_screen: f32,
    /// Until when it expects a submarine close by.
    hunted_until: f32,
    hunt: Hunt,
}

pub struct Commander {
    side: Side,
    time: f32,
    next: f32,
    groups: Vec<GroupState>,
}

impl Commander {
    pub fn new(side: Side) -> Self {
        Self {
            side,
            time: 0.0,
            next: 0.0,
            groups: Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments, reason = "it is in charge of everything")]
    pub fn update(
        &mut self,
        dt: f32,
        fleet: &mut Fleet,
        picture: &Picture,
        fire: &mut FireControl,
        projectiles: &Projectiles,
        scenario: &Scenario,
        random: &mut Random,
    ) {
        self.time += dt;
        if self.time < self.next {
            return;
        }
        self.next = self.time + THINK;
        self.groups
            .resize(fleet.groups.len(), GroupState::default());
        self.answer_requests(fleet, picture, fire, projectiles);
        if self.time > SETTLING
            && let Some(place) = planes::suggest_area(fleet, self.side, picture)
            && let Some(plane) = fleet.plane_of_mut(self.side)
        {
            plane.call(place, false);
        }
        for group in 0..fleet.groups.len() {
            let state = &fleet.groups[group];
            let obeys = state.side == self.side && state.role.is_naval();
            if !obeys || state.members.is_empty() {
                continue;
            }
            let center = fleet.center(group).unwrap_or_default();
            if fleet.is_submarine_group(group) {
                let hunting = self.prey(scenario);
                let objective = self.objective(fleet, group, scenario);
                let contacts = &picture.contacts;
                let hunt = &mut self.groups[group].hunt;
                hunt.command(
                    self.time, group, fleet, contacts, hunting, objective, random,
                );
                continue;
            }
            let missiles = missiles_left(fleet, group);
            let charge = self.charge(fleet, group, scenario);
            let hunting = self.prey(scenario);
            let is_prey = |c: &Contact| hunting.is_some() && c.class == hunting;
            let armed = is_armed(fleet, group);
            let situation = Situation {
                has_objective: self.objective(fleet, group, scenario).is_some(),
                contacts: picture.contacts.iter().filter(|c| !is_submarine(c)).count(),
                losses: scenario.losses(self.side, fleet),
                armed,
                has_charge: charge.is_some(),
                has_prey: picture.contacts.iter().any(is_prey),
            };
            let intent = choose_intent(&situation);
            let nearest = nearest_contact(picture, center, hunting);
            if let (Intent::Guard, Some(charge)) = (intent, charge) {
                self.groups[group].course = None;
                if fleet.groups[group].escorting() != Some(charge) {
                    fleet.give(group, Order::Escort { group: charge }, When::Now);
                }
            } else {
                self.carry_out(
                    intent, group, center, missiles, fleet, nearest, scenario, random,
                );
            }
            self.use_screen(intent, group, center, fleet, nearest, projectiles);
            self.use_radar(intent, group, fleet, picture, projectiles);
            self.use_sonar(group, center, fleet, picture, projectiles);
            if let Some(place) = helicopters::suggest_patrol(fleet, group, picture) {
                let position = place.to_array();
                fleet.give(group, Order::Patrol { position }, When::Now);
            }
            if intent != Intent::Withdraw && armed {
                self.attack(group, center, fleet, picture, projectiles, hunting);
            }
        }
    }

    /// The kind of defenceless ship that this side wins by sinking, if any.
    fn prey(&self, scenario: &Scenario) -> Option<ShipClass> {
        let goals = scenario.battle.goals.iter();
        goals
            .filter(|goal| goal.side == self.side)
            .find_map(|goal| match &goal.goal {
                Goal::Destroy { only, .. } => *only,
                _ => None,
            })
            .filter(|class| matches!(class, ShipClass::Supply | ShipClass::Cargo))
    }

    /// The group with supply ships that this group should stay with. Every
    /// second group of warships goes ahead to the objective instead.
    fn charge(&self, fleet: &Fleet, group: usize, scenario: &Scenario) -> Option<usize> {
        let matters = scenario.battle.goals.iter().any(|goal| {
            let only = match &goal.goal {
                Goal::Reach { only, .. } | Goal::Hold { only, .. } => *only,
                _ => None,
            };
            goal.side == self.side && only == Some(ShipClass::Supply)
        });
        if !matters || fleet.has_class(group, ShipClass::Supply) {
            return None;
        }
        let own =
            |g: usize| fleet.groups[g].side == self.side && !fleet.groups[g].members.is_empty();
        let warships = |g: &usize| {
            own(*g) && !fleet.is_submarine_group(*g) && !fleet.has_class(*g, ShipClass::Supply)
        };
        if (0..group).filter(warships).count() % 2 == 1 {
            return None;
        }
        (0..fleet.groups.len()).find(|&g| own(g) && fleet.has_class(g, ShipClass::Supply))
    }

    /// The place that this side has to reach, hold or keep the other out of.
    fn objective(&self, fleet: &Fleet, group: usize, scenario: &Scenario) -> Option<Vec2> {
        let battle = &scenario.battle;
        let zone = battle.goals.iter().find_map(|goal| match &goal.goal {
            Goal::Hold { zone, .. } => Some(zone),
            Goal::Reach {
                zone, group: who, ..
            } => {
                let name = &fleet.groups[group].name;
                let concerned = goal.side != self.side || who.as_ref().is_none_or(|w| w == name);
                concerned.then_some(zone)
            }
            _ => None,
        })?;
        Some(battle.zone(zone)?.position.into())
    }

    #[allow(clippy::too_many_arguments, reason = "all of it decides the course")]
    fn carry_out(
        &mut self,
        intent: Intent,
        group: usize,
        center: Vec2,
        missiles: u32,
        fleet: &mut Fleet,
        nearest: Option<&Contact>,
        scenario: &Scenario,
        random: &mut Random,
    ) {
        let idle = fleet.groups[group].orders().next().is_none();
        let destination = match intent {
            Intent::Guard => None,
            Intent::Secure => self.objective(fleet, group, scenario),
            Intent::Attack => nearest.map(|contact| {
                let keep = if missiles > 0 { STAND_OFF } else { GUN_FIGHT };
                let away = (center - contact.position).normalize_or(Vec2::Y);
                contact.position + away * keep.min(center.distance(contact.position))
            }),
            Intent::Withdraw => nearest.map(|contact| {
                let away = (center - contact.position).normalize_or(Vec2::Y);
                center + away * 20_000.0
            }),
            Intent::Search => idle.then(|| {
                let place = Vec2::new(random.range(-1.0, 1.0), random.range(-1.0, 1.0));
                place * SEARCH_AREA
            }),
        };
        let Some(destination) = destination else {
            return;
        };
        let limit = Vec2::splat(limits::POSITION);
        let destination = destination.clamp(-limit, limit).round();
        let state = &mut self.groups[group];
        let is_new = state
            .course
            .is_none_or(|course| course.distance(destination) > NEW_COURSE);
        if is_new {
            state.course = Some(destination);
            let position = destination.to_array();
            fleet.give(group, Order::MoveTo { position }, When::Now);
        }
    }

    /// Chaff hides a group that gets away, and one that can't defend itself.
    fn use_screen(
        &mut self,
        intent: Intent,
        group: usize,
        center: Vec2,
        fleet: &mut Fleet,
        nearest: Option<&Contact>,
        projectiles: &Projectiles,
    ) {
        if self.time < self.groups[group].next_screen {
            return;
        }
        let left = |role: Role| -> u32 {
            let members = fleet.groups[group].members.iter();
            members
                .map(|&ship| fleet.ships[ship].equipment.count(role))
                .sum()
        };
        let watched = nearest.is_some_and(|contact| {
            contact.age < 60.0 && contact.position.distance(center) < RADAR_REACH
        });
        let attacked = || {
            projectiles.flying.iter().any(|p| {
                p.side != self.side
                    && p.is_noticed_by(self.side)
                    && p.munition.role == Role::AntiShip
                    && p.flat().distance(center) < RADAR_REACH
            })
        };
        let wanted =
            (intent == Intent::Withdraw && watched) || (left(Role::Interceptor) == 0 && attacked());
        if wanted && left(Role::Screen) > 0 {
            self.groups[group].next_screen = self.time + SCREEN_INTERVAL;
            fleet.give(group, Order::ChaffScreen, When::Now);
        }
    }

    /// Radar finds the enemy, but also shows the enemy where to find us.
    fn use_radar(
        &mut self,
        intent: Intent,
        group: usize,
        fleet: &mut Fleet,
        picture: &Picture,
        projectiles: &Projectiles,
    ) {
        let state = &mut self.groups[group];
        let warned = projectiles
            .flying
            .iter()
            .any(|p| p.side != self.side && p.is_attack() && p.is_noticed_by(self.side));
        if warned {
            state.alert_until = self.time + ALERT;
        }
        // Close enough to be seen anyway, but not known well enough to fire.
        let center = fleet.center(group).unwrap_or_default();
        let needs_look = picture.contacts.iter().any(|contact| {
            let distance = contact.position.distance(center);
            let enough = if distance < CLOSE { 200.0 } else { 5000.0 };
            intent != Intent::Withdraw && distance < RADAR_REACH && contact.error > enough
        });
        // Groups take turns, so that somebody is looking more of the time.
        let turn = (self.time + group as f32 * SWEEP * 1.5) % SWEEP_PERIOD;
        let sweeping = turn > SWEEP_PERIOD - SWEEP && picture.contacts.is_empty();
        let on = self.time < state.alert_until || needs_look || sweeping;
        let mode = if on {
            RadarMode::Active
        } else {
            RadarMode::Passive
        };
        if fleet.groups[group].radar != mode {
            fleet.give(group, Order::Radar { mode }, When::Now);
        }
    }

    /// Towed sonars slow a group down, and active sonar gives it away. So they
    /// are only for when there is nothing else to fear, or a submarine.
    fn use_sonar(
        &mut self,
        group: usize,
        center: Vec2,
        fleet: &mut Fleet,
        picture: &Picture,
        projectiles: &Projectiles,
    ) {
        let torpedo = projectiles.flying.iter().any(|p| {
            p.side != self.side
                && p.is_torpedo()
                && p.is_noticed_by(self.side)
                && p.flat().distance(center) < CLOSE
        });
        let mut contacts = picture.contacts.iter();
        let submarine = contacts
            .any(|c| is_submarine(c) && c.age < 300.0 && c.position.distance(center) < CLOSE);
        let state = &mut self.groups[group];
        if torpedo || submarine {
            state.hunted_until = self.time + SUBMARINE_ALERT;
        }
        let is_hunted = self.time < state.hunted_until;
        let is_busy = self.time < state.alert_until
            || picture.contacts.iter().any(|c| {
                !is_submarine(c) && c.age < 300.0 && c.position.distance(center) < RADAR_REACH
            });
        let out = is_hunted || !is_busy;
        if fleet.groups[group].towing != out {
            fleet.give(group, Order::TowedSonar { out }, When::Now);
        }
        let mode = match is_hunted {
            true => SonarMode::Active,
            false => SonarMode::Passive,
        };
        if fleet.groups[group].sonar != mode {
            fleet.give(group, Order::Sonar { mode }, When::Now);
        }
    }

    fn attack(
        &mut self,
        group: usize,
        center: Vec2,
        fleet: &mut Fleet,
        picture: &Picture,
        projectiles: &Projectiles,
        hunting: Option<ShipClass>,
    ) {
        if fleet.groups[group].attack.is_some() {
            return;
        }
        let time = self.time;
        let side = self.side;
        let patience = if missiles_left(fleet, group) > 0 {
            PATIENCE
        } else {
            RELOAD
        };
        let recently = |contact: &Contact| {
            self.groups
                .iter()
                .flat_map(|state| &state.attacked)
                .any(|(id, at)| *id == contact.id && time - at < patience)
        };
        let under_fire = |contact: &Contact| {
            projectiles.flying.iter().any(|p| {
                let near = matches!(p.target, Target::Ship { aim, .. }
                    if aim.distance(contact.position) < 3000.0);
                p.side == side && near
            })
        };
        let place = |contact: &Contact| {
            if is_submarine(contact) {
                return !fire_control::attack_options(fleet, group, contact, 1).is_empty();
            }
            let options = fire_control::attack_options(fleet, group, contact, 1);
            if options
                .first()
                .is_some_and(|plan| plan.by != Carrier::Ships)
            {
                return true; // nobody else can reach it
            }
            let missiles = available(fleet, group, Role::AntiShip, contact.position);
            let in_reach = missiles
                .iter()
                .any(|(missile, _)| contact.error < missile.seeker_range * 0.7);
            let close = contact.error < 200.0 && center.distance(contact.position) < 20_000.0;
            in_reach || close
        };
        let target = picture
            .contacts
            .iter()
            .filter(|c| c.age < 90.0 && !recently(c) && !under_fire(c) && place(c))
            .min_by(|a, b| {
                let distance = |c: &Contact| attraction(c, center, hunting);
                distance(a).total_cmp(&distance(b))
            })
            .map(|contact| contact.id);
        if let Some(contact) = target {
            self.groups[group].attacked.push((contact, time));
            fleet.give(group, Order::Attack { contact }, When::Now);
        }
    }

    /// Does what the ships recommend, but attacks with as much as possible:
    /// a few missiles at a time would all be shot down.
    fn answer_requests(
        &mut self,
        fleet: &mut Fleet,
        picture: &Picture,
        fire: &mut FireControl,
        projectiles: &Projectiles,
    ) {
        let alarmed: Vec<usize> = fire
            .alerts
            .iter()
            .filter(|alert| alert.side == self.side && alert.answer == Answer::Undecided)
            .map(|alert| alert.group)
            .collect();
        for group in alarmed {
            fire.prepare(group);
        }
        let due: Vec<(u32, Plan)> = fire
            .requests
            .iter()
            .filter(|request| request.side == self.side)
            .filter(|request| match request.purpose {
                Purpose::Defence { .. } => request.age > QUICK_REACTION,
                Purpose::Attack { .. } => request.age > REACTION * 2.0,
                Purpose::Aircraft { .. } => request.age > REACTION,
            })
            .map(|request| (request.id, choose_plan(request)))
            .collect();
        for (id, plan) in due {
            fire.approve(id, &plan, fleet, projectiles, picture);
        }
    }
}

fn choose_plan(request: &Request) -> Plan {
    let best = &request.options[0];
    let same = request.options.iter();
    let same = same.filter(|plan| plan.munition.id == best.munition.id && plan.by == best.by);
    match request.purpose {
        Purpose::Attack { .. } => same.max_by_key(|plan| plan.count).unwrap_or(best).clone(),
        Purpose::Defence { .. } | Purpose::Aircraft { .. } => best.clone(),
    }
}

fn missiles_left(fleet: &Fleet, group: usize) -> u32 {
    let members = fleet.groups[group].members.iter();
    members
        .flat_map(|&ship| fleet.ships[ship].equipment.stores())
        .filter(|(munition, _)| munition.role == Role::AntiShip)
        .map(|(_, count)| count)
        .sum()
}

fn is_armed(fleet: &Fleet, group: usize) -> bool {
    let members = fleet.groups[group].members.iter();
    members
        .flat_map(|&ship| &fleet.ships[ship].equipment.mounts)
        .any(|mount| !matches!(mount.kind, MountKind::Decoys | MountKind::Ciws))
}

fn is_submarine(contact: &Contact) -> bool {
    contact.class == Some(ShipClass::Submarine)
}

/// How far away a contact is. Prey seems closer than it is.
pub fn attraction(contact: &Contact, from: Vec2, hunting: Option<ShipClass>) -> f32 {
    let prey = hunting.is_some() && contact.class == hunting;
    contact.position.distance(from) * if prey { APPETITE } else { 1.0 }
}

fn nearest_contact(picture: &Picture, from: Vec2, hunting: Option<ShipClass>) -> Option<&Contact> {
    // Nobody goes near a submarine who doesn't have to.
    let ships = picture.contacts.iter().filter(|c| !is_submarine(c));
    ships.min_by(|a, b| {
        let distance = |contact: &Contact| attraction(contact, from, hunting);
        distance(a).total_cmp(&distance(b))
    })
}
