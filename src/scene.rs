//! What is in the world and how it changes over time. Knows nothing about
//! windows or how things are drawn.

use std::{collections::BTreeMap, f32::consts::TAU, rc::Rc, time::Duration};

use glam::{Mat4, Quat, Vec2, Vec3};

use crate::camera::Camera;
use crate::combat::Battle;
use crate::combat::helicopters::Helicopter;
use crate::combat::planes::Plane;
use crate::combat::projectiles::Projectile;
use crate::combat::scenario::BattleDef;
use crate::combat::sensors::{self, Contact};
use crate::data::{CameraStart, Catalog, GroupRole, Level, Side};
use crate::environment::Environment;
use crate::events::{EventQueue, GameEvent};
use crate::fleet::Fleet;
use crate::lamps::Lamps;
use crate::land::Land;
use crate::model::Model;
use crate::navigation::Seabed;
use crate::ship::Ship;
use crate::waves::Sea;

/// Longest step in seconds that ships are moved by at once.
const LONGEST_STEP: f32 = 1.0 / 30.0;
/// After a stall the game continues where it was instead of catching up.
const LONGEST_FRAME: f32 = 0.2;
/// How far away places can be pointed at.
const FURTHEST: f32 = 60_000.0;
/// During a battle, the camera stays this close to the player's ships.
const TETHER: f32 = 1500.0;
const HIGHEST: f32 = 900.0;
/// Metres from the plane that the camera watches, and the least above the sea.
const WATCHING: f32 = 78.0;
const LOWEST_WATCH: f32 = 4.0;
/// Degrees to the side of its tail from which the camera looks at first, and how
/// far down.
const WATCH_SIDE: f32 = 38.0;
const WATCH_PITCH: f32 = -9.0;
/// How close to the camera spray is worth the trouble.
const SPRAY_RANGE: f32 = 2500.0;
/// Metres above the sea below which the rotor of a helicopter whips it up.
const DOWNWASH: f32 = 35.0;

/// Identifies an object for as long as the scene exists. Never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ObjectId(u64);

#[cfg(test)]
impl ObjectId {
    pub fn from_raw(id: u64) -> Self {
        Self(id)
    }
}

/// One thing in the world. Many objects can share a model.
pub struct Object {
    pub model: Rc<Model>,
    /// Where the model's own origin goes.
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: f32,
}

impl Object {
    /// Model space to world space.
    pub fn transform(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(Vec3::splat(self.scale), self.rotation, self.position)
    }

    /// A ball around all of it: center and radius.
    pub fn ball(&self) -> (Vec3, f32) {
        let center = self.rotation * (self.model.center * self.scale);
        (self.position + center, self.model.radius * self.scale)
    }
}

/// A line of sight.
pub struct Ray {
    pub origin: Vec3,
    /// Length 1.
    pub direction: Vec3,
}

/// Turn from looking north to a compass heading.
pub fn heading_rotation(degrees: f32) -> Quat {
    Quat::from_rotation_y(-degrees.to_radians())
}

/// What a level puts into the scene.
#[derive(Default)]
pub struct Contents {
    pub lands: Vec<Land>,
    /// Each ship with the object that shows it. The object's rotation is the one
    /// that makes the model point north, and its position is where the model's
    /// origin is on a ship that points north.
    pub ships: Vec<(Ship, Object)>,
    /// Their homes are indices into the ships.
    pub helicopters: Vec<(Helicopter, AircraftLook)>,
    pub planes: Vec<(Plane, AircraftLook)>,
    /// Any missile, as if it were one metre long and flew north.
    pub missile: Option<Object>,
}

/// What an aircraft is made of. The body is placed like the object of a ship.
pub struct AircraftLook {
    pub body: Object,
    pub rotors: Vec<RotorLook>,
}

/// A part that turns around an axis through `center`, in the space of the model.
pub struct RotorLook {
    pub model: Rc<Model>,
    pub center: Vec3,
    pub axis: Vec3,
    /// Per second, at full speed.
    pub turns: f32,
}

/// Connects a ship to the object that shows it.
struct Hull {
    object: ObjectId,
    model_rotation: Quat,
    model_position: Vec3,
    lamps: Lamps,
}

/// An aircraft, with the objects that show it: the body and then the rotors, but
/// only while the player can see them.
struct Craft {
    look: AircraftLook,
    objects: Vec<ObjectId>,
    lamps: Lamps,
}

impl Craft {
    fn new(look: AircraftLook) -> Self {
        Self {
            lamps: Lamps::of_aircraft(&look.body),
            objects: Vec::new(),
            look,
        }
    }
}

/// The sea is at height 0. One unit is one metre.
pub struct Scene {
    pub camera: Camera,
    pub environment: Environment,
    pub lands: Vec<Land>,
    pub fleet: Fleet,
    pub battle: Battle,
    /// For building levels: fly anywhere and see everything during a battle.
    pub reveal: bool,
    /// Stop the clock when missiles are coming in.
    pub pause_on_alert: bool,
    pub paused: bool,
    /// How much faster than real time everything happens.
    pub time_scale: f32,
    pub seabed: Seabed,
    /// In the same order as the fleet's ships.
    hulls: Vec<Hull>,
    /// In the same order as the fleet's.
    helicopters: Vec<Craft>,
    planes: Vec<Craft>,
    /// While the camera is locked onto the plane of the player's side: where it
    /// was before.
    watching: Option<CameraStart>,
    missile: Option<Object>,
    /// By the number of the missile.
    missiles: BTreeMap<u32, ObjectId>,
    objects: BTreeMap<ObjectId, Object>,
    next_id: u64,
    events: EventQueue,
}

impl Scene {
    pub fn new() -> Self {
        Self {
            camera: Camera::new(),
            environment: Environment::new(&Level::default(), 0.0),
            lands: Vec::new(),
            fleet: Fleet::default(),
            battle: Battle::default(),
            reveal: false,
            pause_on_alert: false,
            paused: false,
            time_scale: 1.0,
            seabed: Seabed::default(),
            hulls: Vec::new(),
            helicopters: Vec::new(),
            planes: Vec::new(),
            watching: None,
            missile: None,
            missiles: BTreeMap::new(),
            objects: BTreeMap::new(),
            next_id: 0,
            events: EventQueue::default(),
        }
    }

    /// Replace everything except the camera. The ships aren't in groups yet:
    /// see `Fleet::set_groups`. This raises one `SceneLoaded`
    /// instead of an event for each object.
    pub fn load(&mut self, environment: Environment, contents: Contents) {
        self.environment = environment;
        self.lands = contents.lands;
        self.seabed = Seabed::new(self.lands.iter().map(Land::ground).collect());
        self.objects.clear();
        self.hulls.clear();
        let mut ships = Vec::new();
        for (ship, object) in contents.ships {
            let (model_rotation, model_position) = (object.rotation, object.position);
            let lamps = Lamps::of_ship(&object, ship.hull.beam);
            let object = self.insert(object);
            self.hulls.push(Hull {
                object,
                model_rotation,
                model_position,
                lamps,
            });
            ships.push(ship);
        }
        self.fleet = Fleet::new(ships, Vec::new());
        self.missile = contents.missile;
        self.missiles.clear();
        self.helicopters.clear();
        for (helicopter, look) in contents.helicopters {
            self.fleet.helicopters.push(helicopter);
            self.helicopters.push(Craft::new(look));
        }
        self.planes.clear();
        self.watching = None;
        for (plane, look) in contents.planes {
            self.fleet.planes.push(plane);
            self.planes.push(Craft::new(look));
        }
        self.battle = Battle::default();
        self.place_ships();
        self.events.push(GameEvent::SceneLoaded);
    }

    /// Begin the battle, once the ships are in their groups.
    pub fn start_battle(&mut self, rules: Option<&BattleDef>) {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |time| time.subsec_nanos());
        self.battle = Battle::new(rules.cloned().unwrap_or_default(), &self.fleet, seed);
        self.place_aircraft(); // now it is known whose they are
    }

    /// Put the submarines where their orders say, before anybody sees them.
    pub fn settle(&mut self) {
        self.fleet.settle(&self.seabed);
        self.place_ships();
    }

    /// Take over groups and rules that were edited while the game goes on.
    /// Returns what is wrong with them.
    pub fn apply_groups(&mut self, level: &Level, catalog: &Catalog) -> Vec<String> {
        let state = |fleet: &Fleet| -> Vec<_> {
            let groups = fleet.groups.iter();
            groups.map(|g| (g.side, g.members.clone())).collect()
        };
        let before = state(&self.fleet);
        let mut problems = self.fleet.set_groups(level);
        let rules = level.battle.clone().unwrap_or_default();
        problems.extend(rules.problems(level, catalog));
        if state(&self.fleet) != before {
            self.battle.fire.reset();
        }
        self.battle.scenario.adopt(rules, &self.fleet);
        problems
    }

    /// Should the player only see what the allies can see?
    pub fn has_fog(&self) -> bool {
        self.fleet.has_enemies() && !self.reveal
    }

    /// Ships that the player may see and command.
    pub fn is_own(&self, ship: usize) -> bool {
        let group = self.fleet.group_of(ship);
        !self.has_fog() || group.is_none_or(|group| self.may_command(group))
    }

    /// A merchant ship that the player can always see, but not command.
    pub fn is_merchant(&self, ship: usize) -> bool {
        self.fleet.has_transponder(ship)
            && (!self.has_fog() || self.fleet.side_of(ship) == Some(Side::Ally))
    }

    /// Is this an enemy, as far as the player can know?
    pub fn is_enemy(&self, contact: &Contact) -> bool {
        sensors::is_hostile(contact, &self.fleet)
    }

    /// Can the player give orders to this group?
    pub fn may_command(&self, group: usize) -> bool {
        let group = self.fleet.groups.get(group);
        group.is_some_and(|group| {
            !self.has_fog() || (group.side == Side::Ally && group.role == GroupRole::Naval)
        })
    }

    /// The player's ship closest to the camera.
    pub fn anchor(&self) -> Option<usize> {
        let camera = Vec2::new(self.camera.position.x, self.camera.position.z);
        (0..self.fleet.ships.len())
            .filter(|&ship| self.fleet.side_of(ship) == Some(Side::Ally))
            .filter(|&ship| self.fleet.role_of(ship) == Some(GroupRole::Naval))
            .min_by(|&a, &b| {
                let distance = |i: usize| self.fleet.ships[i].position.distance_squared(camera);
                distance(a).total_cmp(&distance(b))
            })
    }

    /// Lock the camera onto the plane of the player's side. The player can look
    /// around, but not move. Ends when the plane is gone.
    pub fn watch_plane(&mut self) {
        let plane = self.fleet.plane_of(Side::Ally);
        let Some(plane) = plane.filter(|plane| plane.is_there() && self.watching.is_none()) else {
            return;
        };
        let way = plane.velocity;
        self.watching = Some(self.camera.placement());
        self.camera.place(&CameraStart {
            heading: way.x.atan2(-way.z).to_degrees() + WATCH_SIDE,
            pitch: WATCH_PITCH,
            ..self.camera.placement()
        });
        self.hold_camera();
    }

    pub fn is_watching(&self) -> bool {
        self.watching.is_some()
    }

    /// Let go of the plane, and put the camera back where it was. Returns false if
    /// it wasn't locked.
    pub fn stop_watching(&mut self) -> bool {
        let Some(before) = self.watching.take() else {
            return false;
        };
        self.camera.place(&before);
        true
    }

    /// Look at a place on the sea.
    pub fn visit(&mut self, place: Vec2, distance: f32) {
        self.watching = None;
        self.camera.visit(place, distance);
    }

    /// Keep the camera with the plane that it watches, or near the player's ships. It stays where it is until the
    /// closest one is too far away, and is then pulled along.
    fn hold_camera(&mut self) {
        if self.is_watching() {
            let plane = self.fleet.plane_of(Side::Ally);
            if let Some(plane) = plane.filter(|plane| plane.is_there()) {
                self.camera.orbit(plane.position, WATCHING);
                self.camera.position.y = self.camera.position.y.max(LOWEST_WATCH);
                return;
            }
            self.stop_watching();
        }
        if !self.has_fog() {
            return;
        }
        let Some(ship) = self.anchor() else {
            return;
        };
        let (place, depth) = {
            let ship = &self.fleet.ships[ship];
            (ship.position, ship.depth)
        };
        let camera = &mut self.camera.position;
        let at = Vec2::new(camera.x, camera.z);
        // Their helicopters have eyes too.
        let flying = self.fleet.helicopters.iter().enumerate();
        let flying = flying.filter(|(_, helicopter)| {
            helicopter.is_airborne() && self.fleet.side_of(helicopter.home) == Some(Side::Ally)
        });
        let (place, depth) = flying
            .map(|(_, helicopter)| (helicopter.flat(), 0.0))
            .chain([(place, depth)])
            .min_by(|a, b| at.distance(a.0).total_cmp(&at.distance(b.0)))
            .unwrap_or((place, depth));
        let at = place + (at - place).clamp_length_max(TETHER);
        *camera = Vec3::new(at.x, camera.y.clamp(-20.0 - depth * 1.3, HIGHEST), at.y);
    }

    fn insert(&mut self, object: Object) -> ObjectId {
        let id = ObjectId(self.next_id);
        self.next_id += 1;
        self.objects.insert(id, object);
        id
    }

    pub fn spawn(&mut self, object: Object) -> ObjectId {
        let id = self.insert(object);
        self.events.push(GameEvent::ObjectSpawned(id));
        id
    }

    /// Returns the removed object, or `None` if it was already gone.
    pub fn despawn(&mut self, id: ObjectId) -> Option<Object> {
        let object = self.objects.remove(&id)?;
        self.events.push(GameEvent::ObjectDespawned(id));
        Some(object)
    }

    #[allow(dead_code, reason = "for gameplay; levels are loaded as a whole")]
    pub fn object_mut(&mut self, id: ObjectId) -> Option<&mut Object> {
        self.objects.get_mut(&id)
    }

    pub fn objects(&self) -> impl ExactSizeIterator<Item = (ObjectId, &Object)> {
        self.objects.iter().map(|(id, object)| (*id, object))
    }

    /// Height of the ground or sea floor, or `None` over open sea.
    pub fn ground_height(&self, position: Vec2) -> Option<f32> {
        self.seabed.height(position)
    }

    /// The object that shows one of the fleet's ships.
    pub fn ship_object(&self, ship: usize) -> ObjectId {
        self.hulls[ship].object
    }

    pub fn ship_lamps(&self, ship: usize) -> &Lamps {
        &self.hulls[ship].lamps
    }

    /// The aircraft that the player can see: their lamps, where they are and
    /// whose they are.
    pub fn flying(&self) -> impl Iterator<Item = (&Lamps, (Vec3, Quat), Option<Side>)> {
        let helicopters = self.fleet.helicopters.iter().zip(&self.helicopters);
        let helicopters = helicopters
            .filter(|(helicopter, craft)| helicopter.is_airborne() && !craft.objects.is_empty())
            .map(|(helicopter, craft)| {
                let place = (helicopter.position, helicopter.rotation());
                (&craft.lamps, place, self.fleet.side_of(helicopter.home))
            });
        let planes = self.fleet.planes.iter().zip(&self.planes);
        let planes = planes
            .filter(|(_, craft)| !craft.objects.is_empty())
            .map(|(plane, craft)| {
                let place = (plane.position, plane.rotation());
                (&craft.lamps, place, Some(plane.side))
            });
        helicopters.chain(planes)
    }

    /// The aircraft that the player can see: a number for each, where they are, and
    /// whether they are planes instead of helicopters.
    pub fn aircraft_in_sight(&self) -> impl Iterator<Item = (usize, Vec3, bool)> {
        let helicopters = self.fleet.helicopters.iter().zip(&self.helicopters);
        let helicopters = helicopters
            .enumerate()
            .filter(|(_, (helicopter, craft))| {
                helicopter.is_airborne() && !craft.objects.is_empty()
            })
            .map(|(i, (helicopter, _))| (i, helicopter.position, false));
        let planes = self.fleet.planes.iter().zip(&self.planes);
        let planes = planes
            .enumerate()
            .filter(|(_, (_, craft))| !craft.objects.is_empty())
            .map(|(i, (plane, _))| (i, plane.position, true));
        helicopters.chain(planes)
    }

    /// The first ship that a ray hits, as an index into the fleet.
    pub fn ship_on(&self, ray: &Ray) -> Option<usize> {
        let ships = self.fleet.ships.iter().enumerate();
        let (ship, distance) = ships
            .filter(|(_, ship)| !ship.damage.is_lost())
            .filter_map(|(i, ship)| Some((i, ship.distance_along(ray)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        let hidden = self.ground_on(ray, distance).is_some();
        (!hidden).then_some(ship)
    }

    /// The place on the sea or land that a ray hits.
    pub fn surface_on(&self, ray: &Ray) -> Option<Vec2> {
        let to_sea = ray.origin.y / -ray.direction.y;
        let sea = (to_sea > 0.0).then_some(to_sea);
        let distance = self.ground_on(ray, sea.unwrap_or(FURTHEST)).or(sea)?;
        let place = ray.origin + ray.direction * distance.min(FURTHEST);
        Some(Vec2::new(place.x, place.z))
    }

    /// Is there no land between the camera and this place?
    pub fn can_see(&self, place: Vec3) -> bool {
        let way = place - self.camera.position;
        let ray = Ray {
            origin: self.camera.position,
            direction: way.normalize_or_zero(),
        };
        self.ground_on(&ray, way.length()).is_none()
    }

    /// Distance to the first land on a ray.
    pub fn ground_on(&self, ray: &Ray, furthest: f32) -> Option<f32> {
        let mut distance = 0.0;
        while distance < furthest.min(FURTHEST) {
            let at = ray.origin + ray.direction * distance;
            let ground = self.ground_height(Vec2::new(at.x, at.z));
            if ground.is_some_and(|height| height > 0.0 && height > at.y) {
                return Some(distance);
            }
            // Coarser further away, where it can't be seen as well.
            distance += 10.0 + distance * 0.005;
        }
        None
    }

    pub fn update(&mut self, elapsed: Duration) {
        if !self.is_watching() {
            self.camera.update(elapsed);
        }
        if !self.paused {
            self.advance(elapsed);
        }
        self.hold_camera();
    }

    fn advance(&mut self, elapsed: Duration) {
        let elapsed = elapsed.as_secs_f32().min(LONGEST_FRAME) * self.time_scale;
        // Equal steps that exactly fill the frame, so that ships never lag
        // behind the waves that are drawn.
        let steps = (elapsed / LONGEST_STEP).ceil();
        for _ in 0..steps as usize {
            let step = elapsed / steps;
            self.environment.update(step);
            self.battle.effects.wind = self.environment.wind_now;
            let sea = Sea::now(&self.environment, &self.battle.effects.ripples);
            for (group, order) in self.fleet.update(step, &mut self.seabed, &sea) {
                self.events.push(GameEvent::OrderFinished { group, order });
            }
            if self.time_scale <= 5.0 {
                let sea = Sea::now(&self.environment, &[]);
                let camera = self.camera.position;
                self.battle.effects.spindrift(camera, &sea, step);
                self.spray(step);
            }
            let sight = self.environment.sight();
            let events = self
                .battle
                .update(step, &mut self.fleet, &self.seabed, sight);
            let mut needs_player = false;
            for event in events {
                let is_urgent =
                    matches!(&event, GameEvent::MissileWarning(warning) if !warning.handled);
                needs_player |= is_urgent
                    || matches!(
                        event,
                        GameEvent::FireRequested { .. } | GameEvent::BattleOver { .. }
                    );
                self.paused |= is_urgent && self.pause_on_alert;
                self.events.push(event);
            }
            if needs_player {
                self.time_scale = 1.0;
                break;
            }
        }
        self.battle.effects.catch_up();
        self.place_ships();
    }

    /// What the bows of the ships near the camera throw up.
    fn spray(&mut self, dt: f32) {
        let camera = Vec2::new(self.camera.position.x, self.camera.position.z);
        for ship in &self.fleet.ships {
            if ship.damage.is_lost() || ship.position.distance(camera) > SPRAY_RANGE {
                continue;
            }
            if !ship.is_submerged() {
                self.battle.effects.bow_spray(ship, dt);
            } else if ship.is_near_surface() {
                self.battle.effects.masts(ship, dt);
            }
        }
        for helicopter in &self.fleet.helicopters {
            let height = helicopter.position.y;
            let is_low = helicopter.is_airborne() && height < DOWNWASH;
            let is_noticed =
                !self.has_fog() || self.fleet.side_of(helicopter.home) == Some(Side::Ally);
            let at = helicopter.flat();
            let is_water = self.seabed.height(at).is_none_or(|height| height < 0.0);
            if is_low && is_noticed && is_water && at.distance(camera) < SPRAY_RANGE {
                let strength = (1.0 - height / DOWNWASH) * 2.0;
                let effects = &mut self.battle.effects;
                effects.downwash(helicopter.position, strength.min(1.0), dt);
            }
        }
    }

    /// Show every ship where it is now.
    fn place_ships(&mut self) {
        for (ship, hull) in self.fleet.ships.iter().zip(&self.hulls) {
            if let Some(object) = self.objects.get_mut(&hull.object) {
                let rotation = ship.world_rotation();
                object.position = ship.world_position() + rotation * hull.model_position;
                object.rotation = rotation * hull.model_rotation;
            }
            if ship.is_gone() && self.objects.remove(&hull.object).is_some() {
                self.events.push(GameEvent::ObjectDespawned(hull.object));
            }
        }
        self.place_aircraft();
        self.place_missiles();
    }

    /// Can the player see something that flies? Only what somebody on their side
    /// sees, even if it is in front of the camera.
    fn is_noticed(&self, flying: Option<&Projectile>, side: Option<Side>) -> bool {
        !self.has_fog()
            || side == Some(Side::Ally)
            || flying.is_some_and(|flying| flying.is_noticed_by(Side::Ally))
    }

    /// Show the helicopters, on deck or in the air, and the planes.
    fn place_aircraft(&mut self) {
        let flying = |flight: Option<u32>| {
            let mut flying = self.battle.projectiles.flying.iter();
            flight.and_then(|flight| flying.find(|flying| flying.id == flight))
        };
        let helicopters = self.fleet.helicopters.iter().map(|helicopter| {
            let side = self.fleet.side_of(helicopter.home);
            // On deck it is as visible as its ship.
            let is_visible = !helicopter.is_lost()
                && (!helicopter.is_airborne()
                    || self.is_noticed(flying(helicopter.flight()), side));
            is_visible.then(|| (helicopter.position, helicopter.rotation(), helicopter.rotor))
        });
        let helicopters: Vec<_> = helicopters.collect();
        let planes = self.fleet.planes.iter().map(|plane| {
            // Whoever could hit it sees how it falls, and it is one of them.
            let is_visible = match plane.is_airborne() {
                true => self.is_noticed(flying(plane.flight()), Some(plane.side)),
                false => plane.is_there(),
            };
            is_visible.then(|| (plane.position, plane.rotation(), 0.0))
        });
        let planes: Vec<_> = planes.collect();

        let mut shown = std::mem::take(&mut self.helicopters);
        for (craft, place) in shown.iter_mut().zip(helicopters) {
            self.place_parts(craft, place);
        }
        self.helicopters = shown;
        let mut shown = std::mem::take(&mut self.planes);
        for (craft, place) in shown.iter_mut().zip(planes) {
            self.place_parts(craft, place);
        }
        self.planes = shown;
    }

    /// Show an aircraft at this position, with this rotation and turn of its
    /// rotors, or hide it.
    fn place_parts(&mut self, craft: &mut Craft, place: Option<(Vec3, Quat, f32)>) {
        let Craft { look, objects, .. } = craft;
        let Some((position, rotation, rotor)) = place else {
            for object in objects.drain(..) {
                self.despawn(object);
            }
            return;
        };
        let body = Object {
            model: look.body.model.clone(),
            position: position + rotation * look.body.position,
            rotation: rotation * look.body.rotation,
            scale: look.body.scale,
        };
        let rotors = look.rotors.iter().map(|part| {
            let turn = Quat::from_axis_angle(part.axis, (rotor * part.turns).fract() * TAU);
            // Everything turns around the center, which stays where it is.
            let shift = (part.center - turn * part.center) * body.scale;
            Object {
                model: part.model.clone(),
                position: body.position + body.rotation * shift,
                rotation: body.rotation * turn,
                scale: body.scale,
            }
        });
        let mut parts: Vec<Object> = rotors.collect();
        parts.insert(0, body);
        if objects.is_empty() {
            objects.extend(parts.into_iter().map(|part| self.spawn(part)));
            return;
        }
        for (object, part) in objects.iter().zip(parts) {
            self.objects.insert(*object, part);
        }
    }

    /// Show every missile that the player's side knows about.
    fn place_missiles(&mut self) {
        let Some(missile) = &self.missile else {
            return;
        };
        let mut gone = std::mem::take(&mut self.missiles);
        let mut wanted = Vec::new();
        for flying in &self.battle.projectiles.flying {
            let is_missile = !flying.is_torpedo() && !flying.is_aircraft();
            if is_missile && self.is_noticed(Some(flying), Some(flying.side)) {
                let way = flying.velocity.normalize_or(Vec3::Y);
                let heading = Quat::from_rotation_y(-way.x.atan2(-way.z));
                let climb = Quat::from_rotation_x(way.y.clamp(-1.0, 1.0).asin());
                let object = Object {
                    model: missile.model.clone(),
                    position: flying.position,
                    rotation: heading * climb * missile.rotation,
                    scale: missile.scale * flying.munition.length,
                };
                wanted.push((flying.id, object));
            }
        }
        for (id, object) in wanted {
            let known = gone.remove(&id);
            let object = match known {
                Some(known) => {
                    self.objects.insert(known, object);
                    known
                }
                None => self.spawn(object),
            };
            self.missiles.insert(id, object);
        }
        for object in gone.into_values() {
            self.despawn(object);
        }
    }

    pub fn take_events(&mut self) -> Vec<GameEvent> {
        self.events.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object() -> Object {
        Object {
            model: Rc::new(Model::empty()),
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: 1.0,
        }
    }

    fn ship(scene: &Scene) -> (Ship, Object) {
        let hull = crate::ship::Hull {
            model: String::new(),
            length: 100.0,
            beam: 15.0,
            draught: 5.0,
            max_speed: 15.0,
            turning_radius: 250.0,
            displacement: 8000.0,
            class: Default::default(),
            noise: 1.0,
            echo: 10_000.0,
            dive: None,
            flight_deck: None,
        };
        let sea = Sea::now(&scene.environment, &[]);
        (Ship::new(hull, 0, Vec2::ZERO, 0.0, &sea), object())
    }

    #[test]
    fn loading_replaces_everything_with_one_event() {
        let mut scene = Scene::new();
        scene.spawn(object());
        scene.take_events();
        let contents = Contents {
            ships: vec![ship(&scene), ship(&scene)],
            ..Contents::default()
        };
        scene.load(Environment::new(&Level::default(), 0.0), contents);
        assert_eq!(scene.objects().len(), 2);
        assert_eq!(scene.take_events(), [GameEvent::SceneLoaded]);
    }

    #[test]
    fn objects_follow_their_ships_and_orders_raise_events() {
        let mut scene = Scene::new();
        let contents = Contents {
            ships: vec![ship(&scene)],
            ..Contents::default()
        };
        scene.load(Environment::new(&Level::default(), 0.0), contents);
        scene.take_events();
        let group = crate::fleet::Group::new("Test".into(), 20.0, vec![0]);
        scene.fleet.groups.push(group);
        let order = "move 0.5 km north".parse().unwrap();
        scene.fleet.give(0, order, crate::fleet::When::Now);
        scene.paused = true;
        scene.update(Duration::from_millis(100));
        assert_eq!(scene.fleet.ships[0].position, Vec2::ZERO);
        scene.paused = false;
        scene.time_scale = 10.0;
        for _ in 0..200 {
            scene.update(Duration::from_millis(100));
        }
        let position = scene.objects().next().unwrap().1.position;
        assert!((position.z + 500.0).abs() < 60.0, "{position}");
        assert_eq!(
            scene.take_events(),
            [GameEvent::OrderFinished { group: 0, order }]
        );
    }

    #[test]
    fn the_camera_stays_put_until_the_ships_are_too_far_away() {
        let mut scene = Scene::new();
        let contents = Contents {
            ships: vec![ship(&scene), ship(&scene)],
            ..Contents::default()
        };
        scene.load(Environment::new(&Level::default(), 0.0), contents);
        for (index, side) in [Side::Ally, Side::Enemy].into_iter().enumerate() {
            let mut group = crate::fleet::Group::new(format!("{side:?}"), 20.0, vec![index]);
            group.side = side;
            scene.fleet.groups.push(group);
        }
        let start = Vec3::new(300.0, 50.0, 0.0);
        scene.camera.position = start;
        let mut sail_to = |x: f32| {
            scene.fleet.ships[0].position = Vec2::new(x, 0.0);
            scene.update(Duration::ZERO);
            scene.camera.position
        };
        assert_eq!(sail_to(-1000.0), start);
        let pulled = sail_to(-2000.0);
        assert!((pulled.x - (TETHER - 2000.0)).abs() < 1.0, "{pulled}");
        assert_eq!(sail_to(-1900.0), pulled);
    }

    #[test]
    fn the_camera_flies_with_the_plane_and_comes_back() {
        let catalog = Catalog::load().0;
        let airframe = catalog.arsenal.arm(&catalog.aircraft["p8_poseidon"], None);
        let plane = Plane::new(Rc::new(airframe.unwrap()), Side::Ally, 1, 270.0);
        let look = AircraftLook {
            body: object(),
            rotors: Vec::new(),
        };
        let mut scene = Scene::new();
        let contents = Contents {
            ships: vec![ship(&scene)],
            planes: vec![(plane, look)],
            ..Contents::default()
        };
        scene.load(Environment::new(&Level::default(), 0.0), contents);
        let before = scene.camera.placement();
        scene.watch_plane();
        assert!(!scene.is_watching(), "it is still at the airbase");

        scene.fleet.planes[0].call(Vec2::ZERO, false);
        let fly = |scene: &mut Scene, seconds: u32| {
            for _ in 0..seconds * 10 {
                scene.update(Duration::from_millis(100));
            }
        };
        fly(&mut scene, 100);
        scene.watch_plane();
        assert!(scene.is_watching());
        scene.camera.key(winit::keyboard::KeyCode::KeyW, true);
        for _ in 0..3 {
            scene.camera.look(200.0, 30.0);
            fly(&mut scene, 1);
            let distance = scene.camera.position - scene.fleet.planes[0].position;
            assert!((distance.length() - WATCHING).abs() < 1.0, "{distance}");
        }
        scene.camera.release_keys();
        assert!(scene.stop_watching() && !scene.stop_watching());
        assert_eq!(scene.camera.placement().position, before.position);
    }

    #[test]
    fn ships_can_be_pointed_at() {
        let mut scene = Scene::new();
        let contents = Contents {
            ships: vec![ship(&scene)],
            ..Contents::default()
        };
        scene.load(Environment::new(&Level::default(), 0.0), contents);
        let from = Vec3::new(300.0, 100.0, 0.0);
        let towards = |target: Vec3| Ray {
            origin: from,
            direction: (target - from).normalize(),
        };
        assert_eq!(scene.ship_on(&towards(Vec3::new(0.0, 3.0, 40.0))), Some(0));
        assert_eq!(scene.ship_on(&towards(Vec3::new(0.0, 3.0, 80.0))), None);
        assert_eq!(scene.ship_on(&towards(Vec3::new(600.0, 200.0, 0.0))), None);
        let place = scene.surface_on(&towards(Vec3::new(50.0, 0.0, 90.0)));
        assert!(place.unwrap().distance(Vec2::new(50.0, 90.0)) < 0.1);
    }

    #[test]
    fn spawning_and_despawning_raise_events() {
        let mut scene = Scene::new();
        let id = scene.spawn(object());
        assert_eq!(scene.take_events(), [GameEvent::ObjectSpawned(id)]);
        assert!(scene.object_mut(id).is_some());

        assert!(scene.despawn(id).is_some());
        assert!(scene.despawn(id).is_none());
        assert_eq!(scene.take_events(), [GameEvent::ObjectDespawned(id)]);
        assert!(scene.object_mut(id).is_none());
    }

    #[test]
    fn headings_turn_clockwise_from_north() {
        let east = heading_rotation(90.0) * Vec3::NEG_Z;
        assert!(east.distance(Vec3::X) < 1e-6);
    }
}
