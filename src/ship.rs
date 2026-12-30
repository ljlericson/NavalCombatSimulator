//! One ship under way: steering, engines, and how it rides the waves.

use std::f32::consts::TAU;

use glam::{Quat, Vec2, Vec3};

use crate::combat::damage::{Damage, Hit, SINKING_TIME};
use crate::combat::radar;
use crate::combat::weapons::Equipment;
use crate::data::{DiveDef, ShipClass, ShipDef};
use crate::navigation::{Chart, Seabed};
use crate::orders::Depth;
use crate::scene::Ray;
use crate::wake::{Pose, Wake};
use crate::waves::Sea;

pub const KNOT: f32 = 0.514_444;
/// Metres per second squared.
const ACCELERATION: f32 = 0.12;
/// Radians per second. Ships can always turn a little, by running one propeller
/// ahead and one astern.
const SLOWEST_TURN: f32 = 0.017;
/// Close enough to the destination.
const ARRIVED: f32 = 40.0;
/// Water kept under the keel.
pub const UNDER_KEEL: f32 = 2.0;
/// How far ahead to look for shallow water, in seconds at the current speed.
const LOOK_AHEAD: f32 = 25.0;

/// Metres per second at which submarines dive and rise.
const DIVE_SPEED: f32 = 1.5;
/// Height of the masts of a ship, as a share of its length.
pub const MASTS: f32 = 0.15;
/// Metres by which the hull has to be under water to be out of sight.
const HIDDEN: f32 = 3.0;
/// Metres in which waves lose most of their strength under water.
const WAVE_REACH: f32 = 8.0;
/// Seconds in which the noise of a launch dies away.
const UPROAR_TIME: f32 = 40.0;

/// What the transponders of cargo ships say.
const CARGO_NAMES: [&str; 16] = [
    "Aurora Bay",
    "Castor",
    "Eastern Promise",
    "Halden Star",
    "Iona Trader",
    "Kestrel",
    "Lady Maren",
    "Meridian",
    "Northwind",
    "Olympia Sun",
    "Pacific Heron",
    "Rosalind",
    "Santa Teresa",
    "Tasman Link",
    "Valparaiso",
    "Windermere",
];

/// What a ship can do. Taken from its file.
#[derive(Clone, Debug)]
pub struct Hull {
    /// What ships like this are called.
    pub model: String,
    pub length: f32,
    pub beam: f32,
    pub draught: f32,
    /// Metres per second.
    pub max_speed: f32,
    pub turning_radius: f32,
    /// Tonnes.
    pub displacement: f32,
    pub class: ShipClass,
    /// Compared to a warship.
    pub noise: f32,
    /// Radar cross section in square metres, on average from all sides.
    pub echo: f32,
    /// Only submarines have it.
    pub dive: Option<DiveDef>,
    /// Where a helicopter lands, as `ShipDef::flight_deck`.
    pub flight_deck: Option<Vec3>,
}

impl Hull {
    pub fn new(ship: &ShipDef) -> Self {
        Self {
            model: ship.name.clone(),
            length: ship.length.clamp(5.0, 600.0),
            beam: ship.beam.clamp(2.0, 120.0),
            draught: ship.draught.clamp(0.0, 40.0),
            max_speed: ship.max_speed.clamp(1.0, 80.0) * KNOT,
            turning_radius: ship.turning_radius.clamp(10.0, 3000.0),
            displacement: ship.displacement.clamp(50.0, 700_000.0),
            class: ship.class,
            noise: ship.noise.clamp(0.0, 10.0),
            echo: ship
                .radar_cross_section
                .unwrap_or_else(|| radar::plain_echo(ship.displacement))
                .clamp(1.0, 1e7),
            dive: ship.dive,
            flight_deck: ship.flight_deck.map(Vec3::from),
        }
    }
}

enum Helm {
    /// Slow down and stay there.
    Hold,
    /// Has a destination, but no route yet.
    Plan(Vec2),
    /// Points still to pass, ending with the destination.
    Follow(Vec<Vec2>),
}

pub struct Ship {
    pub hull: Hull,
    /// Index into the level's list of ships.
    pub placement: usize,
    pub position: Vec2,
    /// Radians. 0 is north, positive turns right.
    pub heading: f32,
    /// Metres per second.
    pub speed: f32,
    /// The most the ship is told to do, in metres per second.
    pub ordered_speed: f32,
    pub detour: Detour,
    /// Seconds since something started to hold the ship up.
    pub waited: f32,
    pub wake: Wake,
    pub damage: Damage,
    pub equipment: Equipment,
    /// Has it shown that it isn't the harmless fishing vessel it seemed to be?
    pub unmasked: bool,
    /// Metres below where it floats on the surface. 0 for all but submarines.
    pub depth: f32,
    /// How deep it should be.
    pub ordered_depth: Depth,
    /// Metres per second.
    dive_rate: f32,
    /// How far the towed sonar is out, 0 to 1.
    pub tow: f32,
    pub tow_ordered: bool,
    /// Extra noise after a launch, compared to a warship under way.
    pub uproar: f32,
    /// The heading on which it runs from a torpedo.
    evading: Option<f32>,
    helm: Helm,
    /// The last place that it was sent to. It may have ended up somewhere else,
    /// if that is on land.
    sent_to: Option<Vec2>,
    motion: Motion,
    /// Metres that the bow is deeper in the water than when it lies still.
    pub bow_depth: f32,
    /// How fast it goes in, in metres per second.
    pub bow_plunge: f32,
}

/// Where a ship is on the map and how it moves.
#[derive(Clone, Copy)]
pub struct Track {
    pub position: Vec2,
    pub heading: f32,
    pub speed: f32,
}

/// How a ship deviates from its route to let others pass.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Detour {
    /// Radians to the right of the route.
    pub turn: f32,
    pub pace: Pace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Pace {
    /// Slow down for sharp turns.
    #[default]
    Normal,
    /// Keep going during turns.
    Swift,
    Half,
    Stop,
}

impl Track {
    pub fn forward(&self) -> Vec2 {
        Vec2::new(self.heading.sin(), -self.heading.cos())
    }

    /// Turn and change speed as far as is possible in `dt` seconds. Returns how
    /// fast the ship turns.
    fn steer(&mut self, hull: &Hull, heading: f32, speed: f32, dt: f32) -> f32 {
        let change = ACCELERATION * dt;
        self.speed += (speed - self.speed).clamp(-change * 2.0, change);
        let fastest = (self.speed / hull.turning_radius).max(SLOWEST_TURN);
        let off_course = wrap_angle(heading - self.heading);
        // Ease out of the turn instead of overshooting.
        let ease = 0.4f32.min(1.0 / dt);
        let rate = (off_course * ease).clamp(-fastest, fastest);
        self.heading = wrap_angle(self.heading + rate * dt);
        rate
    }
}

impl Ship {
    pub fn new(hull: Hull, placement: usize, position: Vec2, heading: f32, sea: &Sea) -> Self {
        let motion = Motion::at_rest(&hull, position, heading, sea);
        Self {
            hull,
            placement,
            position,
            heading,
            speed: 0.0,
            ordered_speed: 0.0,
            detour: Detour::default(),
            waited: 0.0,
            wake: Wake::default(),
            damage: Damage::default(),
            equipment: Equipment::default(),
            unmasked: false,
            depth: 0.0,
            ordered_depth: Depth::Surface,
            dive_rate: 0.0,
            tow: 0.0,
            tow_ordered: false,
            uproar: 0.0,
            evading: None,
            helm: Helm::Hold,
            sent_to: None,
            motion,
            bow_depth: 0.0,
            bow_plunge: 0.0,
        }
    }

    pub fn forward(&self) -> Vec2 {
        Vec2::new(self.heading.sin(), -self.heading.cos())
    }

    /// How ships are called on the radio.
    pub fn name(&self) -> String {
        match self.hull.class {
            ShipClass::Cargo => {
                let name = CARGO_NAMES[self.placement % CARGO_NAMES.len()];
                format!("MV {name}")
            }
            _ => format!("Ship {}", self.placement + 1),
        }
    }

    /// Metres per second, in its present state.
    pub fn top_speed(&self) -> f32 {
        // Half the power still gives most of the speed.
        let speed = self.hull.max_speed
            * self.damage.propulsion.cbrt()
            * (1.0 - self.damage.flooding * 0.6);
        match &self.equipment.towed_sonar {
            Some(towed) if self.tow > 0.0 => speed.min(towed.max_speed * KNOT),
            _ => speed,
        }
    }

    /// Too deep for anybody to see more of it than its masts?
    pub fn is_submerged(&self) -> bool {
        self.depth > HIDDEN
    }

    /// Can missiles leave the ship, and its masts reach the air?
    pub fn is_near_surface(&self) -> bool {
        self.mast() > 0.5
    }

    /// Height above the sea of what stands out the most, for others to see.
    pub fn mast(&self) -> f32 {
        match self.hull.dive {
            // The ends of the masts stay above water at periscope depth.
            Some(dive) => dive.periscope + 1.5 - self.depth,
            None => self.hull.length * MASTS,
        }
    }

    /// Metres below the surface where it is on its own when it was told so.
    pub fn depth_of(&self, depth: Depth) -> f32 {
        let Some(dive) = self.hull.dive else {
            return 0.0;
        };
        match depth {
            // Water in the hull makes it too heavy to stay down safely.
            _ if self.damage.is_out_of_action() && !self.damage.is_lost() => 0.0,
            Depth::Surface => 0.0,
            Depth::Periscope => dive.periscope,
            Depth::Deep => dive.deep,
        }
    }

    /// Be where it was ordered to be right away.
    pub fn settle(&mut self, seabed: &Seabed) {
        self.depth = self.depth_of(self.ordered_depth).min(self.room(seabed));
        self.tow = f32::from(self.tow_ordered && self.equipment.towed_sonar.is_some());
    }

    /// How deep it can go without coming too close to the ground here or ahead.
    fn room(&self, seabed: &Seabed) -> f32 {
        if seabed.is_empty() {
            return f32::MAX;
        }
        let ahead = self.speed * LOOK_AHEAD * 2.0 + self.hull.length * 0.5;
        let ground = (0..=4)
            .map(|part| self.position + self.forward() * ahead * part as f32 / 4.0)
            .filter_map(|at| seabed.height(at))
            .fold(f32::MIN, f32::max);
        (-ground - self.hull.draught - UNDER_KEEL).max(0.0)
    }

    /// Run from something on this heading, or go on with what it was doing.
    pub fn evade(&mut self, heading: Option<f32>) {
        // It isn't where its route was planned from any more.
        if self.evading.is_some()
            && heading.is_none()
            && let Helm::Follow(route) = &self.helm
        {
            self.helm = Helm::Plan(route[route.len() - 1]);
        }
        self.evading = heading;
    }

    pub fn is_evading(&self) -> bool {
        self.evading.is_some()
    }

    /// Dive, rise, and let the towed sonar out or in.
    fn work_gear(&mut self, dt: f32, seabed: &Seabed) {
        self.uproar *= (-dt / UPROAR_TIME).exp();
        let time = self.equipment.towed_sonar.as_ref().map(|t| t.deploy_time);
        if let Some(time) = time {
            let step = dt / time.max(1.0);
            let step = if self.tow_ordered { step } else { -step };
            self.tow = (self.tow + step).clamp(0.0, 1.0);
        }
        if self.hull.dive.is_none() || self.damage.is_lost() {
            return;
        }
        let wanted = self.depth_of(self.ordered_depth).min(self.room(seabed));
        let rate = ((wanted - self.depth) * 0.1).clamp(-DIVE_SPEED, DIVE_SPEED);
        self.dive_rate += (rate - self.dive_rate) * (dt * 0.5).min(1.0);
        self.depth = (self.depth + self.dive_rate * dt).max(0.0);
    }

    /// Share of the movement of the waves that reaches down to it.
    fn swell(&self) -> f32 {
        (-self.depth / WAVE_REACH).exp()
    }

    /// Gone below the surface for good?
    pub fn is_gone(&self) -> bool {
        self.damage.sinking.is_some_and(|time| time > SINKING_TIME)
    }

    pub fn sail_to(&mut self, destination: Vec2) {
        self.helm = Helm::Plan(destination);
        self.sent_to = Some(destination);
    }

    pub fn stop(&mut self) {
        self.helm = Helm::Hold;
        self.sent_to = None;
    }

    /// Stay here, because it is as close as it gets to where it was sent.
    pub fn settle_for_this(&mut self) {
        self.helm = Helm::Hold;
    }

    pub fn sent_to(&self) -> Option<Vec2> {
        self.sent_to
    }

    pub fn is_idle(&self) -> bool {
        matches!(self.helm, Helm::Hold)
    }

    /// Where the ship still has to go, if it knows.
    pub fn route(&self) -> &[Vec2] {
        match &self.helm {
            Helm::Follow(route) => route,
            _ => &[],
        }
    }

    /// The destination, if a route still has to be found.
    pub fn wants_route(&self) -> Option<Vec2> {
        match self.helm {
            Helm::Plan(destination) => Some(destination),
            _ => None,
        }
    }

    pub fn set_route(&mut self, route: Vec<Vec2>) {
        self.helm = if route.is_empty() {
            Helm::Hold
        } else {
            Helm::Follow(route)
        };
    }

    pub fn pose(&self) -> Pose {
        Pose {
            position: self.position,
            forward: self.forward(),
            // Below the surface, nothing of it reaches the top.
            speed: self.speed * (1.0 - self.depth / 6.0).clamp(0.0, 1.0),
            length: self.hull.length,
            beam: self.hull.beam,
            draught: self.hull.draught,
            // It disappears together with the ship.
            afloat: (1.0 - (self.damage.sinking.unwrap_or(0.0) / SINKING_TIME * 2.0).min(1.0))
                * (1.0 - self.depth / 6.0).clamp(0.0, 1.0),
            bow_depth: self.bow_depth,
        }
    }

    pub fn track(&self) -> Track {
        Track {
            position: self.position,
            heading: self.heading,
            speed: self.speed,
        }
    }

    /// The heading and speed to steer for from `track`, with `route` to go.
    fn wanted(&self, track: &Track, route: &[Vec2], detour: Detour) -> (f32, f32) {
        let Some(next) = route.first() else {
            return (track.heading, 0.0);
        };
        let to_next = next - track.position;
        let heading = to_next.x.atan2(-to_next.y) + detour.turn;
        let rest: f32 = route.windows(2).map(|p| p[0].distance(p[1])).sum();
        let left = to_next.length() + rest;
        let speed = self
            .ordered_speed
            .min(self.top_speed())
            // Brake in time for the end of the route.
            .min((2.0 * ACCELERATION * 0.7 * left).sqrt().max(1.0));
        // Turn first when facing the wrong way.
        let careful = (heading - track.heading).cos().max(0.12);
        let share = match detour.pace {
            Pace::Normal => careful,
            Pace::Swift => 1.0,
            Pace::Half => careful * 0.5,
            Pace::Stop => 0.0,
        };
        (heading, speed * share)
    }

    /// Where the ship will be after each of `steps` steps of `dt` seconds.
    pub fn predict(&self, detour: Detour, steps: usize, dt: f32) -> Vec<Track> {
        let mut route = self.route();
        let mut track = self.track();
        (0..steps)
            .map(|_| {
                while let Some(next) = route.first() {
                    let reached = if route.len() > 1 { 150.0 } else { ARRIVED };
                    if track.position.distance(*next) > reached {
                        break;
                    }
                    route = &route[1..];
                }
                let (heading, speed) = self.wanted(&track, route, detour);
                track.steer(&self.hull, heading, speed, dt);
                track.position += track.forward() * track.speed * dt;
                track
            })
            .collect()
    }

    /// Move for `dt` seconds. `chart` is `None` where there is no land at all.
    pub fn update(&mut self, dt: f32, chart: Option<&Chart>, seabed: &Seabed, sea: &Sea) {
        let is_clear = |from: Vec2, to: Vec2| chart.is_none_or(|chart| chart.is_clear(from, to));

        // Skip ahead to the next point once the way there is free. Doing it no
        // earlier means corners are never cut across land.
        if let Helm::Follow(route) = &mut self.helm {
            while route.len() > 1 && is_clear(self.position, route[1]) {
                route.remove(0);
            }
            if route.len() == 1 && self.position.distance(route[0]) < ARRIVED {
                self.helm = Helm::Hold;
            }
        }

        let mut track = self.track();
        let (heading, mut speed) = match &self.helm {
            _ if self.evading.is_some() && !self.damage.is_lost() => {
                (self.evading.unwrap_or(track.heading), self.top_speed())
            }
            Helm::Follow(route) => self.wanted(&track, route, self.detour),
            _ => (track.heading, 0.0),
        };
        self.work_gear(dt, seabed);
        let look_ahead = self.speed * LOOK_AHEAD + self.hull.length * 0.5;
        if speed > 0.0
            && !is_clear(
                track.position,
                track.position + track.forward() * look_ahead,
            )
        {
            speed = speed.min(self.hull.max_speed * 0.15);
        }
        let rate = track.steer(&self.hull, heading, speed, dt);
        self.heading = track.heading;
        self.speed = track.speed;
        if self.is_idle() || self.speed > 3.0 {
            self.waited = 0.0;
        } else {
            self.waited += dt;
        }

        // Last resort: never run aground, but allow moving to deeper water.
        let next = self.position + self.forward() * self.speed * dt;
        let ground = |at: Vec2| seabed.height(at).unwrap_or(f32::MIN);
        let bow = |at: Vec2| ground(at + self.forward() * self.hull.length * 0.5);
        if bow(next) > -(self.hull.draught + self.depth) && bow(next) > bow(self.position) {
            self.speed = 0.0;
            // Something pushed the ship off its route.
            if let Helm::Follow(route) = &self.helm
                && !is_clear(self.position, route[0])
            {
                self.helm = Helm::Plan(route[route.len() - 1]);
            }
        } else {
            self.position = next;
        }

        self.wake.update(dt, &self.pose());
        self.motion.update(
            dt,
            &self.hull,
            self.position,
            self.heading,
            self.speed * rate,
            sea,
        );
        self.watch_bow(dt, sea);
    }

    /// Feel an explosion.
    pub fn shake(&mut self, hit: &Hit) {
        // Kilograms of explosive against tonnes of ship.
        let push = (hit.warhead * 2.5 / self.hull.displacement).min(0.5);
        let push = if hit.below_water { push * 3.0 } else { push };
        let along = (hit.along / (self.hull.length * 0.5)).clamp(-1.0, 1.0);
        self.motion.roll.velocity += push * hit.across.signum() * 0.8;
        self.motion.pitch.velocity += push * along * 0.15;
        if hit.below_water {
            self.motion.heave.velocity += push * 6.0; // lifted by the bubble
        }
    }

    /// Where the bow meets the water, and how fast the water rises there.
    fn watch_bow(&mut self, dt: f32, sea: &Sea) {
        let reach = self.hull.length * 0.47;
        let bow = self.position + self.forward() * reach;
        let height = self.motion.heave.value + self.motion.pitch.value.sin() * reach;
        let depth = sea.height(bow, self.hull.beam * 0.15) - height;
        if dt > 0.0 {
            self.bow_plunge = (depth - self.bow_depth) / dt;
        }
        self.bow_depth = depth;
    }

    /// Where the middle of the waterline is in the world.
    pub fn world_position(&self) -> Vec3 {
        let under = self.damage.sinking.unwrap_or(0.0) / SINKING_TIME;
        let sunk = self.hull.draught * self.damage.flooding * 0.35
            + self.hull.length * 0.3 * under * under;
        let height = self.motion.heave.value * self.swell() - sunk - self.depth;
        Vec3::new(self.position.x, height, self.position.y)
    }

    /// How far along a ray the ship is hit, if at all. Treats it as two boxes:
    /// the hull, and the taller superstructure in the middle.
    pub fn distance_along(&self, ray: &Ray) -> Option<f32> {
        let to_ship = self.world_rotation().inverse();
        let origin = to_ship * (ray.origin - self.world_position());
        let direction = to_ship * ray.direction;
        let length = self.hull.length;
        let hit = |height: f32, half_length: f32| {
            let half = Vec3::new(self.hull.beam * 0.5 + 1.0, 2.0, half_length);
            let (low, high) = (-half, half.with_y(height));
            // The parts of the ray between each pair of sides must overlap.
            let (a, b) = ((low - origin) / direction, (high - origin) / direction);
            let enter = a.min(b).max_element();
            let leave = a.max(b).min_element();
            (enter <= leave && leave > 0.0).then_some(enter.max(0.0))
        };
        let boxes = [
            hit(length * 0.07, length * 0.5),
            match self.hull.dive {
                Some(dive) => hit(dive.periscope, 25.0),
                None => hit(length * 0.2, length * 0.22),
            },
        ];
        boxes.into_iter().flatten().reduce(f32::min)
    }

    /// Turns a ship that points north and lies level into its current attitude.
    pub fn world_rotation(&self) -> Quat {
        let under = self.damage.sinking.unwrap_or(0.0) / SINKING_TIME;
        let swell = self.swell();
        // Submarines point where they go.
        let trim = (-self.dive_rate / self.speed.max(4.0)).clamp(-0.2, 0.2);
        let roll = self.motion.roll.value * swell - self.damage.list * (1.0 + under);
        Quat::from_rotation_y(-self.heading)
            * Quat::from_rotation_x(self.motion.pitch.value * swell + trim + under * 0.35)
            * Quat::from_rotation_z(roll)
    }
}

/// How the hull moves up and down and tilts. It behaves like a weight on
/// springs: the water under the hull sets where it wants to be, and its mass
/// makes it lag behind and swing past.
struct Motion {
    /// Metres.
    heave: Spring,
    /// Radians, positive with the bow up.
    pitch: Spring,
    /// Radians, positive with the starboard side up.
    roll: Spring,
}

#[derive(Clone, Copy)]
struct Spring {
    value: f32,
    velocity: f32,
}

/// The water surface under a hull, as a flat plane.
struct Surface {
    height: f32,
    /// Slopes towards the bow and towards starboard.
    forward: f32,
    starboard: f32,
}

const MAX_PITCH: f32 = 0.35;
const MAX_ROLL: f32 = 0.7;

impl Motion {
    fn at_rest(hull: &Hull, position: Vec2, heading: f32, sea: &Sea) -> Self {
        let surface = Surface::under(hull, position, heading, sea);
        let still = |value| Spring {
            value,
            velocity: 0.0,
        };
        Self {
            heave: still(surface.height),
            pitch: still(surface.forward.atan()),
            roll: still(surface.starboard.atan()),
        }
    }

    /// `sideways` is the acceleration from turning, positive to starboard.
    fn update(
        &mut self,
        dt: f32,
        hull: &Hull,
        position: Vec2,
        heading: f32,
        sideways: f32,
        sea: &Sea,
    ) {
        let surface = Surface::under(hull, position, heading, sea);
        // Typical natural periods in seconds: long ships pitch slowly, wide
        // ones roll slowly. Little stops a roll, but pitching pushes a lot of
        // water around.
        let pitch_period = 0.55 * hull.length.sqrt();
        let roll_period = 2.2 * hull.beam.sqrt();
        self.heave.follow(surface.height, pitch_period, 0.4, dt);
        self.pitch
            .follow(surface.forward.atan(), pitch_period, 0.35, dt);
        // Ships lean out of a turn.
        let lean = 1.5 * sideways / 9.81;
        self.roll
            .follow(surface.starboard.atan() + lean, roll_period, 0.12, dt);
        self.pitch.value = self.pitch.value.clamp(-MAX_PITCH, MAX_PITCH);
        self.roll.value = self.roll.value.clamp(-MAX_ROLL, MAX_ROLL);
    }
}

impl Spring {
    /// `damping` of 0 swings forever, 1 doesn't swing at all.
    fn follow(&mut self, target: f32, period: f32, damping: f32, dt: f32) {
        let stiffness = TAU / period;
        let acceleration = stiffness * stiffness * (target - self.value)
            - 2.0 * damping * stiffness * self.velocity;
        // Velocity first: the other way round gains energy and blows up.
        self.velocity += acceleration * dt;
        self.value += self.velocity * dt;
    }
}

impl Surface {
    /// Fit a plane to the sea at points spread over the hull. That averages out
    /// waves much shorter than the ship, as a real hull does.
    fn under(hull: &Hull, position: Vec2, heading: f32, sea: &Sea) -> Self {
        const ALONG: i32 = 6;
        const ACROSS: i32 = 1;
        let forward = Vec2::new(heading.sin(), -heading.cos());
        let starboard = Vec2::new(heading.cos(), heading.sin());
        // Not quite to the ends, where the hull is narrow and holds little up.
        let (reach, half_beam) = (hull.length * 0.45, hull.beam * 0.4);
        let detail = hull.beam * 0.15;

        let (mut height, mut along_sum, mut across_sum) = (0.0, 0.0, 0.0);
        let (mut along_square, mut across_square, mut count) = (0.0, 0.0, 0.0);
        for i in -ALONG..=ALONG {
            for j in -ACROSS..=ACROSS {
                let along = i as f32 / ALONG as f32 * reach;
                let across = j as f32 / ACROSS as f32 * half_beam;
                let h = sea.height(position + forward * along + starboard * across, detail);
                height += h;
                along_sum += h * along;
                across_sum += h * across;
                along_square += along * along;
                across_square += across * across;
                count += 1.0;
            }
        }
        Self {
            height: height / count,
            forward: along_sum / along_square,
            starboard: across_sum / across_square,
        }
    }
}

/// To between -180 and 180 degrees, in radians.
fn wrap_angle(angle: f32) -> f32 {
    (angle + TAU / 2.0).rem_euclid(TAU) - TAU / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hull(length: f32, beam: f32) -> Hull {
        Hull {
            model: String::new(),
            length,
            beam,
            draught: 5.0,
            max_speed: 15.0,
            turning_radius: 250.0,
            displacement: 8000.0,
            class: ShipClass::Warship,
            noise: 1.0,
            echo: 10_000.0,
            dive: None,
            flight_deck: None,
        }
    }

    /// The largest roll and pitch in degrees over five minutes.
    fn swing(hull: Hull, wave_height: f32, wave_length: f32) -> (f32, f32) {
        let mut sea = Sea {
            wave_length,
            wave_height,
            direction: 0.0,
            time: 0.0,
            ripples: &[],
        };
        let mut ship = Ship::new(hull, 0, Vec2::ZERO, 0.4, &sea);
        let (mut roll, mut pitch) = (0.0f32, 0.0f32);
        for _ in 0..300 * 30 {
            sea.time += 1.0 / 30.0;
            ship.update(1.0 / 30.0, None, &Seabed::default(), &sea);
            roll = roll.max(ship.motion.roll.value.abs());
            pitch = pitch.max(ship.motion.pitch.value.abs());
            assert!(ship.motion.heave.value.abs() < wave_height * 1.5 + 0.1);
        }
        (roll.to_degrees(), pitch.to_degrees())
    }

    #[test]
    fn rougher_seas_and_smaller_ships_move_more() {
        let calm = swing(hull(154.0, 20.0), 0.02, 4.0);
        let rough = swing(hull(154.0, 20.0), 5.0, 100.0);
        let small = swing(hull(30.0, 7.0), 5.0, 100.0);
        assert!(calm.0 < 0.1 && calm.1 < 0.1, "{calm:?}");
        assert!(rough.0 > 2.0 && rough.0 < 35.0, "{rough:?}");
        assert!(rough.1 > 0.5 && rough.1 < 10.0, "{rough:?}");
        assert!(small.1 > rough.1, "{small:?} {rough:?}");
    }

    #[test]
    fn a_raised_bow_points_up() {
        let sea = Sea {
            wave_length: 10.0,
            wave_height: 0.0,
            direction: 0.0,
            time: 0.0,
            ripples: &[],
        };
        let mut ship = Ship::new(hull(100.0, 15.0), 0, Vec2::ZERO, 1.0, &sea);
        ship.motion.pitch.value = 0.2;
        assert!((ship.world_rotation() * Vec3::NEG_Z).y > 0.1);
        ship.motion.pitch.value = 0.0;
        ship.motion.roll.value = 0.2;
        assert!((ship.world_rotation() * Vec3::X).y > 0.1);
    }
}
