//! The enemy's commander. It knows only what its own sensors report, and acts
//! only through orders and fire requests, exactly like the player.
//!
//! Deciding and doing are separate: `choose_intent` picks what a group should
//! try, and `Commander::carry_out` works out the details. A language model can
//! later take the place of `choose_intent`: it would get the `Situation` as text
//! and answer with one of the `Intent`s.

use glam::Vec2;

use crate::combat::fire_control::{FireControl, Plan, Purpose, Request, available};
use crate::combat::projectiles::{Projectiles, Target};
use crate::combat::random::Random;
use crate::combat::scenario::{Goal, Scenario};
use crate::combat::sensors::{Contact, Picture};
use crate::combat::weapons::Role;
use crate::data::{Side, limits};
use crate::fleet::{Fleet, When};
use crate::orders::{Order, RadarMode};

/// Seconds between decisions, and until a request is answered.
const THINK: f32 = 3.0;
const REACTION: f32 = 5.0;
/// Seconds to wait for the result of an attack before the next one.
const PATIENCE: f32 = 420.0;
/// Seconds that the radar stays on after a missile warning.
const ALERT: f32 = 240.0;
/// While searching, the radar is on for a part of each period.
const SWEEP_PERIOD: f32 = 900.0;
const SWEEP: f32 = 120.0;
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
/// How far from the middle of the map to search.
const SEARCH_AREA: f32 = 25_000.0;

/// What a group is trying to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Look for the enemy, mostly in silence.
    Search,
    /// Go to the place that the battle is about, and stay there.
    Secure,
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
}

/// The rules for picking an intent.
pub fn choose_intent(situation: &Situation) -> Intent {
    if situation.losses > 0.5 && !situation.has_objective {
        Intent::Withdraw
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
        for group in 0..fleet.groups.len() {
            if fleet.groups[group].side != self.side || fleet.groups[group].members.is_empty() {
                continue;
            }
            let center = fleet.center(group).unwrap_or_default();
            let missiles = missiles_left(fleet, group);
            let situation = Situation {
                has_objective: self.objective(fleet, group, scenario).is_some(),
                contacts: picture.contacts.len(),
                losses: scenario.losses(self.side, fleet),
            };
            let intent = choose_intent(&situation);
            self.carry_out(
                intent, group, center, missiles, fleet, picture, scenario, random,
            );
            self.use_radar(group, fleet, picture, projectiles);
            if intent != Intent::Withdraw {
                self.attack(group, center, fleet, picture, projectiles);
            }
        }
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
        picture: &Picture,
        scenario: &Scenario,
        random: &mut Random,
    ) {
        let nearest = nearest_contact(picture, center);
        let idle = fleet.groups[group].orders().next().is_none();
        let destination = match intent {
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

    /// Radar finds the enemy, but also shows the enemy where to find us.
    fn use_radar(
        &mut self,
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
            distance < RADAR_REACH && contact.error > enough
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

    fn attack(
        &mut self,
        group: usize,
        center: Vec2,
        fleet: &mut Fleet,
        picture: &Picture,
        projectiles: &Projectiles,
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
                let distance = |c: &Contact| c.position.distance(center);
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
        let due: Vec<(u32, Plan)> = fire
            .requests
            .iter()
            .filter(|request| request.side == self.side)
            .filter(|request| match request.purpose {
                Purpose::Defence { .. } => request.age > REACTION,
                Purpose::Attack { .. } => request.age > REACTION * 2.0,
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
    let same = same.filter(|plan| plan.munition.id == best.munition.id);
    match request.purpose {
        Purpose::Attack { .. } => same.max_by_key(|plan| plan.count).unwrap_or(best).clone(),
        Purpose::Defence { .. } => best.clone(),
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

fn nearest_contact(picture: &Picture, from: Vec2) -> Option<&Contact> {
    picture.contacts.iter().min_by(|a, b| {
        let distance = |contact: &Contact| contact.position.distance(from);
        distance(a).total_cmp(&distance(b))
    })
}
