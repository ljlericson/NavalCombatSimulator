//! How the enemy's submarines hunt. They stay deep and slow, come close enough
//! that their torpedoes can't be outrun, fire, and are somewhere else before
//! anybody can answer. Like the rest of the enemy, they only know what their
//! side has found, and only act through orders.

use glam::Vec2;

use crate::combat::commander::attraction;
use crate::combat::random::Random;
use crate::combat::sensors::Contact;
use crate::data::{ShipClass, limits};
use crate::fleet::{Fleet, When};
use crate::orders::{Depth, Order, RadarMode};

/// Metres at which it fires, and at which it doesn't go any closer.
const FIRING_RANGE: f32 = 11_000.0;
const TOO_CLOSE: f32 = 5000.0;
/// The position of the target has to be known to within this many metres.
const GOOD_ENOUGH: f32 = 3000.0;
/// Knots: on the way, close to the enemy, and while getting away.
const TRANSIT: f32 = 12.0;
const STALK: f32 = 7.0;
const SLIP_AWAY: f32 = 12.0;
/// Metres from the target within which it is quiet.
const CAREFUL: f32 = 30_000.0;
/// Seconds that it hides after an attack, and how many metres away.
const HIDE: f32 = 600.0;
const HIDE_DISTANCE: f32 = 9000.0;
/// It listens for radars for this many seconds in each period. That includes
/// the time to get up there.
const LISTEN_PERIOD: f32 = 1200.0;
const LISTEN: f32 = 240.0;
/// Contacts older than this aren't worth going after, in seconds.
const STALE: f32 = 900.0;
/// A new destination has to be this different from the last one.
const NEW_COURSE: f32 = 1500.0;
/// How far from the middle of the map, or from its objective, it searches.
const SEARCH_AREA: f32 = 20_000.0;

/// What one group of submarines is up to.
#[derive(Clone, Default)]
pub struct Hunt {
    course: Option<Vec2>,
    hide_until: f32,
    was_attacking: bool,
}

impl Hunt {
    #[allow(clippy::too_many_arguments, reason = "all of it decides the course")]
    pub fn command(
        &mut self,
        time: f32,
        group: usize,
        fleet: &mut Fleet,
        contacts: &[Contact],
        hunting: Option<ShipClass>,
        objective: Option<Vec2>,
        random: &mut Random,
    ) {
        let Some(center) = fleet.center(group) else {
            return;
        };
        if fleet.groups[group].radar != RadarMode::Passive {
            let mode = RadarMode::Passive;
            fleet.give(group, Order::Radar { mode }, When::Now);
        }
        // What it can already hit comes first: slipping past a warship to get at
        // the ships behind it rarely ends well.
        let is_in_reach = |contact: &Contact| {
            let is_known = contact.error < GOOD_ENOUGH && contact.age < 60.0;
            is_known && contact.position.distance(center) < FIRING_RANGE
        };
        let target = contacts
            .iter()
            .filter(|contact| contact.age < STALE)
            .min_by(|a, b| {
                let rank = |contact: &Contact| {
                    let distance = attraction(contact, center, hunting);
                    (!is_in_reach(contact), distance)
                };
                let (a, b) = (rank(a), rank(b));
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
            });

        // While it knows nothing, it comes up now and then to listen for radars.
        let turn = (time + group as f32 * 200.0) % LISTEN_PERIOD;
        let is_safe = target.is_none() && time > self.hide_until;
        let depth = match is_safe && turn > LISTEN_PERIOD - LISTEN {
            true => Depth::Periscope,
            false => Depth::Deep,
        };
        if fleet.groups[group].depth != depth {
            fleet.give(group, Order::Dive { depth }, When::Now);
        }
        // The towed sonar would hold it up when it has to run.
        let out = target.is_none_or(|target| target.position.distance(center) > FIRING_RANGE);
        let out = out && time > self.hide_until;
        if fleet.groups[group].towing != out {
            fleet.give(group, Order::TowedSonar { out }, When::Now);
        }

        let is_attacking = fleet.groups[group].attack.is_some();
        if self.was_attacking && !is_attacking {
            // Everybody heard that.
            self.hide_until = time + HIDE;
            let from = target.map_or(center + Vec2::Y, |target| target.position);
            let aside = (center - from).normalize_or(Vec2::Y);
            let turn = if random.chance(0.5) { 0.9 } else { -0.9 };
            let place = center + Vec2::from_angle(turn).rotate(aside) * HIDE_DISTANCE;
            self.go(place, SLIP_AWAY, group, fleet);
        }
        self.was_attacking = is_attacking;
        if is_attacking || time < self.hide_until {
            return;
        }

        let Some(target) = target else {
            let idle = fleet.groups[group].orders().next().is_none();
            let around = objective.unwrap_or_default();
            if idle
                || self
                    .course
                    .is_none_or(|course| course.distance(center) < 3000.0)
            {
                let stray = Vec2::new(random.range(-1.0, 1.0), random.range(-1.0, 1.0));
                let area = if objective.is_some() { 0.4 } else { 1.0 };
                let place = around + stray * SEARCH_AREA * area;
                self.go(place, TRANSIT, group, fleet);
            }
            return;
        };
        let distance = target.position.distance(center);
        if is_in_reach(target) {
            let contact = target.id;
            fleet.give(group, Order::Attack { contact }, When::Now);
            self.was_attacking = true;
            return;
        }
        // Where it will be when they meet, not where it is.
        let speed = if distance > CAREFUL { TRANSIT } else { STALK };
        let time_left = (distance / (speed * 0.5)).min(1800.0);
        let ahead = target.position + target.velocity * time_left * 0.5;
        let place = if distance < TOO_CLOSE {
            center + (center - target.position).normalize_or(Vec2::Y) * TOO_CLOSE
        } else {
            ahead
        };
        self.go(place, speed, group, fleet);
    }

    fn go(&mut self, place: Vec2, knots: f32, group: usize, fleet: &mut Fleet) {
        let limit = Vec2::splat(limits::POSITION);
        let place = place.clamp(-limit, limit).round();
        if fleet.groups[group].knots != knots {
            fleet.give(group, Order::SetSpeed { knots }, When::Now);
        }
        let is_new = self
            .course
            .is_none_or(|course| course.distance(place) > NEW_COURSE);
        if is_new || fleet.groups[group].orders().next().is_none() {
            self.course = Some(place);
            let position = place.to_array();
            fleet.give(group, Order::MoveTo { position }, When::Now);
        }
    }
}
