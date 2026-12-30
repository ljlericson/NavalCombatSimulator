//! Naval groups: which ships belong together, and carrying out their orders.
//! What an order can say is defined in `orders.rs`.

use std::{
    collections::{BTreeMap, VecDeque},
    f32::consts::TAU,
};

use glam::Vec2;

use crate::combat::helicopters::Helicopter;
use crate::combat::planes::{Buoy, Plane};
use crate::data::{GroupRole, Level, ShipClass, Side};
use crate::navigation::{Chart, Seabed};
use crate::orders::{Department, Depth, Order, RadarMode, SonarMode, direction};
use crate::ship::{Detour, KNOT, Pace, Ship, Track, UNDER_KEEL};
use crate::waves::Sea;

/// How often each ship looks out for others, in seconds.
const LOOKOUT_INTERVAL: f32 = 1.0;
/// Ships plan this many steps of this many seconds ahead.
const STEPS: usize = 30;
const STEP: f32 = 4.0;
/// Headings that are considered when avoiding others.
const HEADINGS: i32 = 16;
/// Seconds after which a ship rather goes a long way around than waits.
const PATIENCE: f32 = 40.0;
/// Room that ships like to keep between them, in ship lengths.
const ELBOW_ROOM: f32 = 0.5;
/// Metres per second below which a damaged ship is left behind.
const CRIPPLED: f32 = 2.0;
/// Metres from the middle of a convoy at which escorts sail.
const ESCORT_DISTANCE: f32 = 2200.0;
/// Escorts aim for where their station will be after this many seconds, so that
/// they never have to stop and wait.
const ESCORT_LEAD: f32 = 240.0;
/// Metres that a station may drift before escorts change their course.
const ESCORT_SLACK: f32 = 500.0;
/// Metres by which one ship has to be deeper than another to pass below it.
const SAFE_DEPTH: f32 = 40.0;
/// Seconds in which an escort tries to close a gap to its station.
const CATCH_UP: f32 = 90.0;

#[derive(Default)]
pub struct Fleet {
    pub ships: Vec<Ship>,
    pub groups: Vec<Group>,
    /// On the decks of the ships, or in the air.
    pub helicopters: Vec<Helicopter>,
    /// From airbases. At most one for each side.
    pub planes: Vec<Plane>,
    /// What the planes have dropped to listen for submarines.
    pub buoys: Vec<Buoy>,
    /// Seconds until each ship looks out for others again.
    lookout: Vec<f32>,
}

pub struct Group {
    pub name: String,
    /// Indices into `Fleet::ships`.
    pub members: Vec<usize>,
    /// How fast the group sails, if all of its ships can.
    pub knots: f32,
    pub side: Side,
    pub role: GroupRole,
    pub radar: RadarMode,
    pub sonar: SonarMode,
    /// Whether the towed sonars should be out.
    pub towing: bool,
    /// For the submarines among its ships.
    pub depth: Depth,
    /// Defends itself without asking, and proposes targets: see `watch.rs`.
    pub automatic: bool,
    /// The contact to attack. Fire control clears it when it is done.
    pub attack: Option<u32>,
    /// A chaff screen was ordered, but not fired yet.
    pub screen: bool,
    /// Where its helicopters should look around.
    pub patrol: Option<Vec2>,
    /// The commander wants the helicopters on deck, so they don't start on their
    /// own on automatic.
    pub grounded: bool,
    queues: BTreeMap<Department, Queue>,
}

#[derive(Default)]
struct Queue {
    current: Option<Order>,
    waiting: VecDeque<Order>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// Instead of what the department is doing.
    Now,
    /// After everything it already has to do.
    Later,
}

impl Group {
    pub fn new(name: String, knots: f32, members: Vec<usize>) -> Self {
        Self {
            name,
            members,
            knots,
            side: Side::Ally,
            role: GroupRole::Naval,
            radar: RadarMode::Active,
            sonar: SonarMode::Passive,
            towing: false,
            depth: Depth::Deep,
            automatic: false,
            attack: None,
            screen: false,
            patrol: None,
            grounded: false,
            queues: BTreeMap::new(),
        }
    }

    /// What the group is doing, followed by what it will do next.
    pub fn orders(&self) -> impl Iterator<Item = &Order> {
        self.queues
            .values()
            .flat_map(|queue| queue.current.iter().chain(&queue.waiting))
    }

    /// The group that this one is escorting right now.
    pub fn escorting(&self) -> Option<usize> {
        match self.queues.get(&Department::Helm)?.current {
            Some(Order::Escort { group }) => Some(group),
            _ => None,
        }
    }

    /// Follow the group that an escort order means to its new place in the
    /// list, or drop the order if that group is gone.
    fn renumber(&mut self, new_index: impl Fn(usize) -> Option<usize>) {
        let renumbered = |order: Order| match order {
            Order::Escort { group } => Some(Order::Escort {
                group: new_index(group)?,
            }),
            other => Some(other),
        };
        for queue in self.queues.values_mut() {
            queue.current = queue.current.and_then(renumbered);
            queue.waiting = queue.waiting.drain(..).filter_map(renumbered).collect();
        }
    }
}

impl Fleet {
    pub fn new(ships: Vec<Ship>, groups: Vec<Group>) -> Self {
        // Spread over time, so that they don't all look in the same frame.
        let count = ships.len() as f32;
        let lookout = (0..ships.len())
            .map(|i| i as f32 / count * LOOKOUT_INTERVAL)
            .collect();
        Self {
            ships,
            groups,
            helicopters: Vec::new(),
            planes: Vec::new(),
            buoys: Vec::new(),
            lookout,
        }
    }

    /// Take over the groups of a level. Groups that already exist keep their
    /// orders, also when renamed; ships that change group stop. Returns what is
    /// wrong with the level.
    pub fn set_groups(&mut self, level: &Level) -> Vec<String> {
        let mut problems = Vec::new();
        let old_groups: Vec<_> = (0..self.ships.len()).map(|i| self.group_of(i)).collect();
        let mut old: Vec<Option<Group>> = std::mem::take(&mut self.groups)
            .into_iter()
            .map(Some)
            .collect();
        // Where each new group comes from.
        let mut sources = Vec::new();
        for (index, group) in level.groups.iter().enumerate() {
            let named = |name: &str| {
                old.iter()
                    .position(|g| g.as_ref().is_some_and(|g| g.name == name))
            };
            let renamed = || {
                let old_name = &old.get(index)?.as_ref()?.name;
                let is_gone = level.groups.iter().all(|g| g.name != *old_name);
                is_gone.then_some(index)
            };
            let source = named(&group.name).or_else(renamed);
            let taken = source.and_then(|source| old[source].take());
            let mut taken =
                taken.unwrap_or_else(|| Group::new(String::new(), group.speed, Vec::new()));
            if source.is_none() {
                taken.radar = group.radar;
                taken.depth = group.depth;
                taken.towing = group.towing;
                taken.automatic = group.automatic;
            }
            taken.side = group.side;
            taken.role = group.role;
            taken.name = group.name.clone();
            taken.members.clear();
            self.groups.push(taken);
            sources.push(source);
        }
        for group in &mut self.groups {
            group.renumber(|old| sources.iter().position(|source| *source == Some(old)));
        }
        for (index, ship) in self.ships.iter_mut().enumerate() {
            if ship.damage.is_lost() {
                continue;
            }
            let placement = level.ships.get(ship.placement);
            let name = placement.and_then(|placement| placement.group.as_ref());
            let group = name.and_then(|name| level.groups.iter().position(|g| g.name == *name));
            if let (Some(name), None) = (name, group) {
                problems.push(format!("there is no naval group called '{name}'"));
            }
            if let Some(group) = group {
                self.groups[group].members.push(index);
            }
            if group.and_then(|group| sources[group]) != old_groups[index] {
                ship.stop();
            }
        }
        problems
    }

    /// The group that a ship belongs to.
    pub fn group_of(&self, ship: usize) -> Option<usize> {
        self.groups.iter().position(|g| g.members.contains(&ship))
    }

    /// Which side a ship is on. `None` if it isn't in a group.
    pub fn side_of(&self, ship: usize) -> Option<Side> {
        self.group_of(ship).map(|group| self.groups[group].side)
    }

    /// What a ship is there for. `None` if it isn't in a group.
    pub fn role_of(&self, ship: usize) -> Option<GroupRole> {
        self.group_of(ship).map(|group| self.groups[group].role)
    }

    /// Does the ship tell everybody where it is?
    pub fn has_transponder(&self, ship: usize) -> bool {
        self.role_of(ship) == Some(GroupRole::Merchant)
    }

    /// Are there ships of this kind in the group?
    pub fn has_class(&self, group: usize, class: ShipClass) -> bool {
        let members = self.groups.get(group).map(|group| &group.members);
        let mut members = members.into_iter().flatten();
        members.any(|&ship| self.ships[ship].hull.class == class)
    }

    /// The helicopters of a group's ships that are still there.
    pub fn helicopters_of(&self, group: usize) -> impl Iterator<Item = &Helicopter> {
        let members = self.groups.get(group).map(|group| &group.members);
        self.helicopters.iter().filter(move |helicopter| {
            let is_member = members.is_some_and(|members| members.contains(&helicopter.home));
            is_member && !helicopter.is_lost()
        })
    }

    /// The plane that a side can call, or has called.
    pub fn plane_of(&self, side: Side) -> Option<&Plane> {
        self.planes.iter().find(|plane| plane.side == side)
    }

    pub fn plane_of_mut(&mut self, side: Side) -> Option<&mut Plane> {
        self.planes.iter_mut().find(|plane| plane.side == side)
    }

    pub fn has_helicopter(&self, group: usize) -> bool {
        self.helicopters_of(group).next().is_some()
    }

    /// Is there nothing but submarines in the group?
    pub fn is_submarine_group(&self, group: usize) -> bool {
        let members = &self.groups[group].members;
        let is_submarine = |&ship: &usize| self.ships[ship].hull.dive.is_some();
        !members.is_empty() && members.iter().all(is_submarine)
    }

    /// Bring submarines and towed sonars to where they should be at the start.
    pub fn settle(&mut self, seabed: &Seabed) {
        self.pass_on_orders();
        for ship in &mut self.ships {
            ship.settle(seabed);
        }
    }

    /// Tell the ships what their groups were told about depth and towed sonar.
    fn pass_on_orders(&mut self) {
        for group in &self.groups {
            for &member in &group.members {
                let ship = &mut self.ships[member];
                ship.ordered_depth = group.depth;
                ship.tow_ordered = group.towing;
            }
        }
    }

    /// Does the group of a side that something came close to defend itself?
    /// Nothing but torpedoes can hurt submerged ships.
    pub fn is_covered(&self, side: Side, place: Vec2, is_torpedo: bool) -> bool {
        let groups = self.groups.iter().filter(|group| group.side == side);
        let ships = groups.flat_map(|group| group.members.iter().map(move |&ship| (group, ship)));
        let in_danger = ships.filter(|&(_, ship)| is_torpedo || !self.ships[ship].is_submerged());
        let distance = |ship: usize| self.ships[ship].position.distance_squared(place);
        in_danger
            .min_by(|(_, a), (_, b)| distance(*a).total_cmp(&distance(*b)))
            .is_none_or(|(group, _)| group.automatic)
    }

    /// Are there neutral vessels, so that not every contact is an enemy?
    pub fn has_bystanders(&self) -> bool {
        self.groups.iter().any(|group| group.side == Side::Neutral)
    }

    pub fn has_enemies(&self) -> bool {
        self.groups.iter().any(|group| group.side == Side::Enemy)
    }

    /// Is the ship sending out radar waves right now?
    pub fn radar_on(&self, ship: usize) -> bool {
        let state = &self.ships[ship];
        state.equipment.radar.is_some()
            && state.damage.radar_works
            && state.is_near_surface()
            && self
                .group_of(ship)
                .is_some_and(|group| self.groups[group].radar == RadarMode::Active)
    }

    /// Is the ship sending out sound to find others?
    pub fn sonar_on(&self, ship: usize) -> bool {
        let sonar = &self.ships[ship].equipment.sonar;
        sonar.as_ref().is_some_and(|sonar| sonar.active_range > 0.0)
            && self
                .group_of(ship)
                .is_some_and(|group| self.groups[group].sonar == SonarMode::Active)
    }

    /// Take a lost ship out of its group.
    pub fn dismiss(&mut self, ship: usize) {
        for group in &mut self.groups {
            group.members.retain(|member| *member != ship);
        }
    }

    /// Take back an order, counted as in `Group::orders`.
    pub fn cancel(&mut self, group: usize, mut index: usize) {
        let mut stopped = None;
        for queue in self.groups[group].queues.values_mut() {
            let active = usize::from(queue.current.is_some());
            if index < active {
                stopped = queue.current.take();
                break;
            }
            index -= active;
            if index < queue.waiting.len() {
                queue.waiting.remove(index);
                break;
            }
            index -= queue.waiting.len();
        }
        // Break off what the group was doing.
        match stopped {
            Some(Order::MoveBy { .. } | Order::MoveTo { .. } | Order::Escort { .. }) => {
                self.begin(group, &Order::Stop)
            }
            Some(Order::Attack { .. }) => self.begin(group, &Order::CeaseFire),
            Some(Order::Patrol { .. }) => self.begin(group, &Order::Recall),
            _ => {}
        }
    }

    /// The middle of a group, if it has any ships.
    pub fn center(&self, group: usize) -> Option<Vec2> {
        let members = &self.groups.get(group)?.members;
        let sum: Vec2 = members.iter().map(|&i| self.ships[i].position).sum();
        (!members.is_empty()).then(|| sum / members.len() as f32)
    }

    /// Does nothing if there is no such group.
    pub fn give(&mut self, group: usize, order: Order, when: When) {
        if group >= self.groups.len() {
            return;
        }
        if when == When::Now && order == Order::CeaseFire {
            self.groups[group].queues.remove(&Department::Weapons);
        }
        if when == When::Now && order == Order::Recall {
            self.groups[group].queues.remove(&Department::Air);
        }
        // Changing speed shouldn't end the move it is meant for.
        if when == When::Now && order.is_instant() {
            self.begin(group, &order);
            return;
        }
        let queues = &mut self.groups[group].queues;
        let queue = queues.entry(order.department()).or_default();
        if when == When::Now {
            queue.current = None;
            queue.waiting.clear();
        }
        queue.waiting.push_back(order);
    }

    /// Returns the orders that were finished, with the index of their group.
    pub fn update(&mut self, dt: f32, seabed: &mut Seabed, sea: &Sea) -> Vec<(usize, Order)> {
        let finished = self.work_through_orders();
        self.pass_on_orders();
        self.keep_stations();
        self.plan_one_route(seabed);
        self.move_ships(dt, seabed, sea);
        finished
    }

    fn work_through_orders(&mut self) -> Vec<(usize, Order)> {
        let mut finished = Vec::new();
        for group in 0..self.groups.len() {
            let departments: Vec<_> = self.groups[group].queues.keys().copied().collect();
            for department in departments {
                let queue = |fleet: &mut Self| {
                    let queues = &mut fleet.groups[group].queues;
                    std::mem::take(queues.get_mut(&department).expect("key was just listed"))
                };
                let mut work = queue(self);
                if let Some(order) = work.current
                    && self.is_finished(group, &order)
                {
                    work.current = None;
                    finished.push((group, order));
                }
                if work.current.is_none()
                    && let Some(order) = work.waiting.pop_front()
                {
                    self.begin(group, &order);
                    work.current = Some(order);
                }
                self.groups[group].queues.insert(department, work);
            }
        }
        finished
    }

    fn begin(&mut self, group: usize, order: &Order) {
        match *order {
            Order::MoveBy { distance, heading } => {
                self.move_group(group, direction(heading) * distance);
            }
            Order::MoveTo { position } => {
                if let Some(center) = self.center(group) {
                    self.move_group(group, Vec2::from(position) - center);
                }
            }
            Order::SetSpeed { knots } => self.groups[group].knots = knots,
            Order::Stop => {
                for &ship in &self.groups[group].members {
                    self.ships[ship].stop();
                }
            }
            Order::Attack { contact } => self.groups[group].attack = Some(contact),
            Order::CeaseFire => self.groups[group].attack = None,
            Order::Radar { mode } => self.groups[group].radar = mode,
            Order::Sonar { mode } => self.groups[group].sonar = mode,
            Order::TowedSonar { out } => self.groups[group].towing = out,
            Order::Dive { depth } => self.groups[group].depth = depth,
            Order::Automatic { on } => self.groups[group].automatic = on,
            Order::Escort { .. } => {} // see `keep_stations`
            Order::ChaffScreen => self.groups[group].screen = true,
            Order::Patrol { position } => {
                self.groups[group].patrol = Some(position.into());
                self.groups[group].grounded = false;
                self.break_off_strikes(group);
            }
            Order::Recall => {
                self.groups[group].patrol = None;
                self.groups[group].grounded = true;
                self.break_off_strikes(group);
            }
        }
    }

    /// The last order counts, also for helicopters that are on an attack.
    fn break_off_strikes(&mut self, group: usize) {
        let members = &self.groups[group].members;
        for helicopter in &mut self.helicopters {
            if members.contains(&helicopter.home) {
                helicopter.strike = None;
            }
        }
    }

    fn is_finished(&self, group: usize, order: &Order) -> bool {
        let mut ships = self.groups[group].members.iter().map(|&i| &self.ships[i]);
        match order {
            Order::MoveBy { .. } | Order::MoveTo { .. } => {
                ships.all(|ship| ship.is_idle() || ship.top_speed() < CRIPPLED)
            }
            Order::Attack { .. } => self.groups[group].attack.is_none(),
            Order::SetSpeed { .. }
            | Order::CeaseFire
            | Order::Radar { .. }
            | Order::Sonar { .. }
            | Order::TowedSonar { .. }
            | Order::Dive { .. }
            | Order::Automatic { .. }
            | Order::Recall
            | Order::ChaffScreen => order.is_instant(),
            // Until they are called back.
            Order::Patrol { .. } => !self.has_helicopter(group),
            Order::Escort { group: other } => !self.can_escort(group, *other),
            Order::Stop => ships.all(|ship| ship.speed < 0.1),
        }
    }

    pub fn can_escort(&self, group: usize, other: usize) -> bool {
        let side = |group: usize| self.groups.get(group).map(|group| group.side);
        let is_naval = self.groups.get(group).is_some_and(|g| g.role.is_naval());
        // Merchant ships are spread over the whole lane, with no middle to guard.
        let guarded = self.groups.get(other).is_some_and(|g| g.role.is_naval());
        is_naval
            && guarded
            && group != other
            && side(group) == side(other)
            && self.center(other).is_some()
    }

    /// How the ships of a group move on average: where to, and the direction.
    fn course(&self, group: usize) -> (Vec2, Vec2) {
        let ships = self.groups[group].members.iter().map(|&i| &self.ships[i]);
        let (mut velocity, mut forward) = (Vec2::ZERO, Vec2::ZERO);
        let count = self.groups[group].members.len().max(1) as f32;
        for ship in ships {
            velocity += ship.forward() * ship.speed / count;
            forward += ship.forward();
        }
        (velocity, forward.normalize_or(Vec2::NEG_Y))
    }

    /// Send escorts to their places around the group they protect: spread
    /// evenly, and more of them ahead than behind.
    fn keep_stations(&mut self) {
        for group in 0..self.groups.len() {
            let Some(other) = self.groups[group].escorting() else {
                continue;
            };
            let Some(center) = self.center(other).filter(|_| self.can_escort(group, other)) else {
                continue;
            };
            let (velocity, forward) = self.course(other);
            let members = self.groups[group].members.clone();
            // Several groups can escort the same one.
            let escorts: Vec<usize> = (0..self.groups.len())
                .filter(|&g| self.groups[g].escorting() == Some(other))
                .flat_map(|g| self.groups[g].members.iter().copied())
                .collect();
            for ship in members {
                let place = escorts.iter().position(|&e| e == ship).unwrap_or(0);
                let share = (place as f32 + 0.5) / escorts.len() as f32 - 0.5;
                let angle = share * TAU * 0.8;
                let station = center + Vec2::from_angle(angle).rotate(forward) * ESCORT_DISTANCE;
                let goal = station + velocity * ESCORT_LEAD;
                let state = &mut self.ships[ship];
                let gap = station - state.position;
                state.ordered_speed = if velocity.length() < 1.0 {
                    state.hull.max_speed
                } else {
                    let wanted = velocity.length() + gap.dot(forward) / CATCH_UP;
                    wanted.clamp(velocity.length() * 0.4, state.hull.max_speed)
                };
                // Not where its route ends: that is somewhere else if the station
                // is on land, and it would look for a new one all the time.
                let off = state.sent_to().unwrap_or(state.position).distance(goal);
                if off > ESCORT_SLACK {
                    state.sail_to(goal);
                }
            }
        }
    }

    /// Every ship moves by the same amount, which keeps the formation.
    fn move_group(&mut self, group: usize, by: Vec2) {
        for &index in &self.groups[group].members {
            let ship = &mut self.ships[index];
            ship.sail_to(ship.position + by);
        }
    }

    /// Finding a route can take several milliseconds, so a large fleet spreads
    /// that over many frames.
    fn plan_one_route(&mut self, seabed: &mut Seabed) {
        let waiting = |(i, ship): (usize, &Ship)| ship.wants_route().map(|to| (i, to));
        let Some((index, to)) = self.ships.iter().enumerate().find_map(waiting) else {
            return;
        };
        let chart = chart_for(&self.ships[index], seabed);
        let berth = self.find_berth(index, to, chart.as_deref());
        let ship = &mut self.ships[index];
        ship.set_route(match chart {
            Some(chart) => chart.route(ship.position, berth),
            None => vec![berth],
        });
    }

    /// The place closest to `to` where the ship can lie without being in the
    /// way of others. Without this, a formation sent to the coast would crowd
    /// into the same corner.
    fn find_berth(&self, index: usize, to: Vec2, chart: Option<&Chart>) -> Vec2 {
        let ship = &self.ships[index];
        let taken: Vec<Vec2> = self
            .ships
            .iter()
            .enumerate()
            .filter(|(i, other)| {
                *i != index && self.is_in_the_way(index, *i) && !other.damage.is_lost()
            })
            .filter_map(|(_, other)| match other.route().last() {
                Some(goal) => Some(*goal),
                None => other.is_idle().then_some(other.position),
            })
            .collect();
        let is_free = |at: Vec2, room: f32| taken.iter().all(|t| t.distance(at) > room);
        let length = ship.hull.length;
        let center = chart.map_or(to, |chart| chart.nearest_reachable(ship.position, to));
        // Exactly where it was told to go, a tight formation is intended.
        if center == to && is_free(to, length * 0.5) {
            return to;
        }
        (0..60)
            .flat_map(|ring| {
                let spots = (ring * 6).max(1);
                (0..spots).map(move |i| {
                    let angle = i as f32 / spots as f32 * TAU;
                    center + Vec2::from_angle(angle) * ring as f32 * length * 0.5
                })
            })
            .find(|&at| {
                let reachable = chart.is_none_or(|chart| chart.is_reachable(ship.position, at));
                reachable && is_free(at, length * 1.6)
            })
            .unwrap_or(center)
    }

    /// Merchant ships have been on their way since long before the battle.
    pub fn start_merchants(&mut self) {
        for group in &self.groups {
            if group.role != GroupRole::Merchant || group.orders().next().is_none() {
                continue;
            }
            for &ship in &group.members {
                let ship = &mut self.ships[ship];
                ship.speed = ship.top_speed().min(group.knots * KNOT);
            }
        }
    }

    fn move_ships(&mut self, dt: f32, seabed: &mut Seabed, sea: &Sea) {
        // Fishing vessels go at their own pace: see `traffic.rs`.
        let together =
            |group: &&Group| group.escorting().is_none() && group.role != GroupRole::Fishing;
        for group in self.groups.iter().filter(together) {
            if group.role == GroupRole::Merchant {
                for &member in &group.members {
                    let ship = &mut self.ships[member];
                    ship.ordered_speed = ship.top_speed().min(group.knots * KNOT);
                }
                continue;
            }
            let members = group.members.iter();
            let speed = members
                .map(|&i| self.ships[i].top_speed())
                .filter(|speed| *speed > CRIPPLED) // nobody waits for these
                .fold(group.knots * KNOT, f32::min);
            for &member in &group.members {
                self.ships[member].ordered_speed = speed;
            }
        }
        for index in 0..self.ships.len() {
            if self.is_place_taken(index) {
                self.ships[index].settle_for_this();
            }
            let ship = &self.ships[index];
            let chart = (!ship.is_idle()).then(|| chart_for(ship, seabed)).flatten();
            self.lookout[index] -= dt;
            if self.lookout[index] <= 0.0 {
                self.lookout[index] += LOOKOUT_INTERVAL.max(dt);
                self.ships[index].detour = self.find_detour(index, chart.as_deref());
            }
            self.ships[index].update(dt, chart.as_deref(), seabed, sea);
        }
    }

    /// Has the ship come close to its destination, only to find another one
    /// lying there? That happens where the coast leaves little room.
    fn is_place_taken(&self, index: usize) -> bool {
        let ship = &self.ships[index];
        let Some(goal) = ship.route().last().copied() else {
            return false;
        };
        ship.position.distance(goal) < ship.hull.length * 2.5
            && self.ships.iter().enumerate().any(|(i, other)| {
                let room = (ship.hull.length + other.hull.length) * 0.6;
                other.is_idle()
                    && !other.damage.is_lost()
                    && self.is_in_the_way(index, i)
                    && other.position.distance(goal) < room
            })
    }

    /// Could the first ship run into the other, as far as its crew can know?
    /// Submarines pass below ships, and only they have to look out if not.
    fn is_in_the_way(&self, ship: usize, other: usize) -> bool {
        let (a, b) = (&self.ships[ship], &self.ships[other]);
        let is_known =
            !b.is_submerged() || a.is_submerged() || self.side_of(ship) == self.side_of(other);
        (a.depth - b.depth).abs() < SAFE_DEPTH && is_known
    }

    /// The smallest deviation from the route that keeps clear of all other
    /// ships, given what those intend to do now.
    fn find_detour(&self, index: usize, chart: Option<&Chart>) -> Detour {
        let ship = &self.ships[index];
        if ship.route().is_empty() {
            return Detour::default();
        }
        let reach = |ship: &Ship| {
            ship.hull.length + ship.speed.max(ship.ordered_speed) * STEPS as f32 * STEP
        };
        let others: Vec<(&Ship, Vec<Track>)> = self
            .ships
            .iter()
            .enumerate()
            .filter(|(i, other)| {
                let distance = other.position.distance(ship.position);
                *i != index
                    && !other.damage.is_lost()
                    && distance < reach(ship) + reach(other)
                    && self.is_in_the_way(index, *i)
            })
            .map(|(_, other)| (other, other.predict(other.detour, STEPS, STEP)))
            .collect();

        let cost = |detour: Detour| {
            let mut cost = detour.turn.abs()
                + match detour.pace {
                    Pace::Normal => 0.0,
                    Pace::Swift => 0.1,
                    Pace::Half => 0.3,
                    // Waiting gets less attractive the longer it takes.
                    Pace::Stop => 0.5 + ship.waited / PATIENCE,
                };
            if detour != ship.detour {
                cost += 0.1; // don't keep changing course
            }
            let tracks = ship.predict(detour, STEPS, STEP);
            cost += danger(ship, &tracks, &others);
            if detour != Detour::default()
                && let Some(chart) = chart
                && !chart.is_clear(ship.position, tracks[STEPS / 2].position)
            {
                cost += 5.0;
            }
            cost
        };

        let mut best = Detour::default();
        let mut best_cost = cost(best);
        if best_cost <= 0.1 {
            return best; // nobody near
        }
        for i in 1 - HEADINGS / 2..=HEADINGS / 2 {
            for pace in [Pace::Normal, Pace::Swift, Pace::Half, Pace::Stop] {
                let turn = i as f32 * TAU / HEADINGS as f32;
                let detour = Detour { turn, pace };
                let cost = cost(detour);
                if cost < best_cost {
                    (best, best_cost) = (detour, cost);
                }
            }
        }
        best
    }
}

/// 0 if the ship keeps well clear of the others, very high if it hits one.
fn danger(ship: &Ship, tracks: &[Track], others: &[(&Ship, Vec<Track>)]) -> f32 {
    let mut danger = 0.0;
    for (other, other_tracks) in others {
        let room = (ship.hull.length + other.hull.length) * 0.5 * ELBOW_ROOM;
        let longest = (ship.hull.length + other.hull.length) * 0.5 + room;
        // Ships that already are too close must still be able to separate.
        let gap_now = gap(ship, &ship.track(), other, &other.track());
        let too_close = (room * 0.3).min(gap_now - 1.0);
        let (mut worst, mut sum): (f32, f32) = (0.0, 0.0);
        for (step, (a, b)) in tracks.iter().zip(other_tracks).enumerate() {
            if a.position.distance_squared(b.position) > longest * longest {
                continue;
            }
            let gap = gap(ship, a, other, b);
            let nearness = (1.0 - gap / room).max(0.0);
            sum += nearness;
            worst = worst.max(nearness);
            if gap < too_close {
                let soon = 1.0 - step as f32 / STEPS as f32;
                worst = worst.max(20.0 + 20.0 * soon);
            }
        }
        danger += worst + sum / STEPS as f32;
    }
    danger
}

/// Metres between the outlines of two ships, or less than 0 if they overlap.
fn gap(a: &Ship, a_track: &Track, b: &Ship, b_track: &Track) -> f32 {
    // An outline is everything within half the beam of a line along the ship.
    let half_line = |ship: &Ship, track: &Track| {
        track.forward() * (ship.hull.length - ship.hull.beam).max(0.0) * 0.5
    };
    let (a_half, b_half) = (half_line(a, a_track), half_line(b, b_track));
    let apart = b_track.position - a_track.position;
    let half_beams = (a.hull.beam + b.hull.beam) * 0.5;

    let cross = a_half.perp_dot(b_half);
    if cross != 0.0 {
        let along_a = apart.perp_dot(b_half) / cross;
        let along_b = apart.perp_dot(a_half) / cross;
        if along_a.abs() <= 1.0 && along_b.abs() <= 1.0 {
            return -half_beams; // the lines cross
        }
    }
    // Otherwise the shortest connection starts at one of the ends.
    let to_line = |point: Vec2, half: Vec2| {
        let along = point.dot(half) / half.length_squared().max(1e-6);
        point.distance(half * along.clamp(-1.0, 1.0))
    };
    let nearest = to_line(apart + b_half, a_half)
        .min(to_line(apart - b_half, a_half))
        .min(to_line(a_half - apart, b_half))
        .min(to_line(-a_half - apart, b_half));
    nearest - half_beams
}

fn chart_for(ship: &Ship, seabed: &mut Seabed) -> Option<std::rc::Rc<Chart>> {
    // Submarines stay where they can at least hide everything but their masts.
    let below = ship.hull.dive.map_or(0.0, |dive| dive.periscope);
    seabed.chart(ship.hull.draught + UNDER_KEEL + below)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Catalog;
    use crate::ship::Hull;
    use crate::terrain::Heightmap;
    use std::rc::Rc;

    const CALM: Sea = Sea {
        wave_length: 10.0,
        wave_height: 0.0,
        direction: 0.0,
        time: 0.0,
        ripples: &[],
    };

    fn fleet(positions: &[[f32; 2]]) -> Fleet {
        let hull = Hull {
            model: String::new(),
            length: 154.0,
            beam: 20.0,
            draught: 9.4,
            max_speed: 15.0,
            turning_radius: 250.0,
            displacement: 8000.0,
            class: ShipClass::Warship,
            noise: 1.0,
            echo: 10_000.0,
            dive: None,
            flight_deck: None,
        };
        let ships = positions
            .iter()
            .enumerate()
            .map(|(i, p)| Ship::new(hull.clone(), i, Vec2::from(*p), 0.0, &CALM))
            .collect();
        let members = (0..positions.len()).collect();
        Fleet::new(ships, vec![Group::new("Test".into(), 25.0, members)])
    }

    /// Returns the seconds until all orders are done. Fails if a ship runs
    /// aground or into another one.
    fn run(fleet: &mut Fleet, seabed: &mut Seabed, limit: f32) -> f32 {
        let dt = 0.1;
        let mut time = 0.0;
        while fleet.groups.iter().any(|g| g.orders().next().is_some()) {
            fleet.update(dt, seabed, &CALM);
            for (i, a) in fleet.ships.iter().enumerate() {
                let ground = seabed.height(a.position);
                assert!(ground.is_none_or(|h| h < -9.4), "aground after {time} s");
                for (j, b) in fleet.ships.iter().enumerate().skip(i + 1) {
                    assert!(
                        gap(a, &a.track(), b, &b.track()) > 0.0,
                        "{i} hit {j} after {time} s"
                    );
                }
            }
            time += dt;
            assert!(time < limit, "still going after {time} s");
        }
        time
    }

    #[test]
    fn a_group_moves_and_keeps_its_formation() {
        let start = [[0.0, 0.0], [300.0, 0.0], [0.0, 400.0]];
        let mut fleet = fleet(&start);
        fleet.give(0, "move 2 km west".parse().unwrap(), When::Now);
        run(&mut fleet, &mut Seabed::default(), 900.0);
        for (ship, start) in fleet.ships.iter().zip(start) {
            let goal = Vec2::from(start) - Vec2::new(2000.0, 0.0);
            assert!(ship.position.distance(goal) < 120.0, "{}", ship.position);
        }
    }

    #[test]
    fn orders_queue_up_or_replace_each_other() {
        let mut fleet = fleet(&[[0.0, 0.0]]);
        let mut seabed = Seabed::default();
        fleet.give(0, "move 9 km north".parse().unwrap(), When::Now);
        fleet.give(0, Order::SetSpeed { knots: 10.0 }, When::Later);
        fleet.update(0.1, &mut seabed, &CALM);
        assert_eq!(fleet.groups[0].orders().count(), 2);
        assert_eq!(fleet.groups[0].knots, 25.0, "must wait for the move");

        fleet.give(0, Order::SetSpeed { knots: 15.0 }, When::Now);
        assert_eq!(fleet.groups[0].knots, 15.0);
        assert_eq!(fleet.groups[0].orders().count(), 2, "must not end the move");

        fleet.give(0, Order::Stop, When::Now);
        assert_eq!(fleet.groups[0].orders().count(), 1);
        run(&mut fleet, &mut seabed, 200.0);
        assert!(fleet.ships[0].speed < 0.1);
    }

    #[test]
    fn orders_can_be_cancelled() {
        let mut fleet = fleet(&[[0.0, 0.0]]);
        let mut seabed = Seabed::default();
        for text in ["move 9 km north", "move 1 km east", "stop"] {
            fleet.give(0, text.parse().unwrap(), When::Later);
        }
        fleet.update(0.1, &mut seabed, &CALM);
        fleet.cancel(0, 1);
        let left: Vec<_> = fleet.groups[0].orders().map(Order::to_string).collect();
        assert_eq!(left, ["move 9 km north", "stop"]);
        fleet.cancel(0, 0);
        assert!(fleet.ships[0].is_idle());
        run(&mut fleet, &mut seabed, 60.0);
    }

    #[test]
    fn regrouping_keeps_orders_of_the_others() {
        let mut fleet = fleet(&[[0.0, 0.0], [500.0, 0.0]]);
        let placement = |group: &str| crate::data::ShipPlacement {
            ship: "a".into(),
            position: [0.0, 0.0],
            heading: 0.0,
            loadout: None,
            helicopter: None,
            group: Some(group.into()),
        };
        let mut level = Level::default();
        level.add_group();
        level.add_group();
        level.ships = vec![placement("Group 1"), placement("Group 1")];
        assert!(fleet.set_groups(&level).is_empty());
        fleet.give(0, "move 5 km north".parse().unwrap(), When::Now);
        fleet.update(0.1, &mut Seabed::default(), &CALM);

        level.rename_group(0, "Red".into());
        level.ships[1].group = Some("Group 2".into());
        assert!(fleet.set_groups(&level).is_empty());
        assert_eq!(fleet.groups[0].name, "Red");
        assert_eq!(fleet.groups[0].orders().count(), 1);
        assert!(!fleet.ships[0].is_idle() && fleet.ships[1].is_idle());

        level.remove_group(0);
        fleet.set_groups(&level);
        assert_eq!(fleet.groups[0].name, "Group 2");
        assert!(fleet.ships[0].is_idle() && fleet.group_of(1) == Some(0));
    }

    #[test]
    fn escorts_dont_look_for_a_way_onto_land_all_the_time() {
        // Next to the wall, so that some of the places around the convoy are in it.
        let mut fleet = fleet(&[[-600.0, 0.0], [-900.0, 1500.0], [-1500.0, 1500.0]]);
        fleet.groups = vec![
            Group::new("Convoy".into(), 14.0, vec![0]),
            Group::new("Escort".into(), 20.0, vec![1, 2]),
        ];
        let mut seabed = crate::navigation::tests::walled();
        fleet.give(1, "escort group 1".parse().unwrap(), When::Now);
        let mut searches = 0;
        for _ in 0..6000 {
            fleet.update(0.1, &mut seabed, &CALM);
            let waiting = fleet
                .ships
                .iter()
                .filter(|ship| ship.wants_route().is_some());
            searches += waiting.count();
        }
        assert!(searches < 20, "{searches}");
    }

    #[test]
    fn escorts_stay_with_their_convoy() {
        let mut fleet = fleet(&[
            [0.0, 0.0],
            [600.0, 0.0],
            [-5000.0, 3000.0],
            [-5000.0, 4000.0],
        ]);
        fleet.groups = vec![
            Group::new("Convoy".into(), 14.0, vec![0, 1]),
            Group::new("Escort".into(), 20.0, vec![2, 3]),
        ];
        let mut seabed = Seabed::default();
        fleet.give(0, "move 15 km east".parse().unwrap(), When::Now);
        fleet.give(1, "escort group 1".parse().unwrap(), When::Now);
        for step in 0..24_000 {
            fleet.update(0.1, &mut seabed, &CALM);
            for (i, a) in fleet.ships.iter().enumerate() {
                for b in &fleet.ships[i + 1..] {
                    assert!(gap(a, &a.track(), b, &b.track()) > 0.0);
                }
            }
            if step > 9000 {
                for escort in [2, 3] {
                    let center = fleet.center(0).unwrap();
                    let away = fleet.ships[escort].position.distance(center);
                    assert!((1200.0..3600.0).contains(&away), "{away} after {step}");
                }
            }
        }
        assert!(fleet.ships[0].is_idle());

        // The order follows its group when others are removed.
        fleet.groups[1].renumber(|old| (old == 0).then_some(4));
        assert_eq!(fleet.groups[1].escorting(), Some(4));
        fleet.groups[1].renumber(|_| None);
        assert_eq!(fleet.groups[1].escorting(), None);
    }

    #[test]
    fn crossing_groups_do_not_collide() {
        let mut fleet = fleet(&[[0.0, 0.0], [3000.0, 0.0]]);
        fleet.groups = vec![
            Group::new("A".into(), 20.0, vec![0]),
            Group::new("B".into(), 20.0, vec![1]),
        ];
        fleet.give(0, "move 3 km east".parse().unwrap(), When::Now);
        fleet.give(1, "move 3 km west".parse().unwrap(), When::Now);
        run(&mut fleet, &mut Seabed::default(), 1200.0);
    }

    #[test]
    fn ships_from_all_sides_can_cross() {
        let around: Vec<[f32; 2]> = (0..6)
            .map(|i| (direction(i as f32 * 60.0) * 2500.0).to_array())
            .collect();
        let mut fleet = fleet(&around);
        fleet.groups = (0..6)
            .map(|i| Group::new(format!("{i}"), 20.0, vec![i]))
            .collect();
        for (i, from) in around.iter().enumerate() {
            let position = from.map(|p| -p);
            fleet.give(i, Order::MoveTo { position }, When::Now);
        }
        run(&mut fleet, &mut Seabed::default(), 2000.0);
    }

    #[test]
    fn a_tight_formation_can_turn_around() {
        let mut fleet = fleet(&[[1112.0, 1416.0], [1045.0, 1355.0]]);
        fleet.give(0, "move 1 km south".parse().unwrap(), When::Now);
        fleet.give(0, "move 1 km west".parse().unwrap(), When::Later);
        run(&mut fleet, &mut Seabed::default(), 1500.0);
    }

    #[test]
    fn ships_sent_to_one_place_spread_out() {
        let start: Vec<_> = (0..6).map(|i| [i as f32 * 300.0, 0.0]).collect();
        let mut fleet = fleet(&start);
        fleet.groups = (0..6)
            .map(|i| Group::new(format!("{i}"), 20.0, vec![i]))
            .collect();
        for i in 0..6 {
            fleet.give(i, "move to 800 -4000".parse().unwrap(), When::Now);
        }
        run(&mut fleet, &mut Seabed::default(), 1500.0);
        for ship in &fleet.ships {
            assert!(ship.position.distance(Vec2::new(800.0, -4000.0)) < 700.0);
        }
    }

    /// From inside the harbour out to the open sea west of the city: the
    /// straight line crosses the whole city.
    #[test]
    fn a_group_finds_its_way_out_of_wellington_harbour() {
        let catalog = Catalog::load().0;
        let path = catalog.heightmap_path("wellington").unwrap();
        let map = Heightmap::load(&path, &catalog.terrains["wellington"]).unwrap();
        let corner = Vec2::splat(-map.size() * 0.5);
        let mut seabed = Seabed::new(vec![(Rc::new(map), corner)]);
        let mut fleet = fleet(&[[1500.0, -3500.0], [1900.0, -3500.0], [1700.0, -3100.0]]);
        let goal = Vec2::new(-12_000.0, 9000.0);
        let order = Order::MoveTo {
            position: goal.to_array(),
        };
        fleet.give(0, order, When::Now);
        run(&mut fleet, &mut seabed, 6000.0);
        let end = fleet.center(0).unwrap();
        assert!(end.distance(goal) < 300.0, "ended at {end}");
    }
}
