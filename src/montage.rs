//! The show behind the home screen: action shots, one after another. They play
//! on one stage, so that nothing has to be loaded in between: a level with a
//! strike group, a convoy, a submarine and two ships that hide behind an island.
//! It has no enemies, so nobody fights or raises an alarm. All missiles follow
//! the script in `Shot::act`.

use std::f32::consts::TAU;
use std::rc::Rc;
use std::time::Duration;

use glam::{Quat, Vec2, Vec3};

use crate::combat::projectiles::{Projectile, Target, on_ship};
use crate::combat::random::Random;
use crate::combat::weapons::{MountKind, Munition};
use crate::data::{
    CameraStart, Catalog, GroupDef, GroupRole, LandPlacement, Level, ShipClass, ShipPlacement,
    Side, Weather,
};
use crate::environment::Environment;
use crate::orders::{Depth, RadarMode};
use crate::scene::Scene;
use crate::ship::Ship;

/// Seconds that the picture needs to go black at a cut, and to come back.
const CUT: f32 = 0.22;
/// Longest frame, as in `Scene`.
const LONGEST_FRAME: f32 = 0.2;
/// While a panel covers the left of the screen, the camera looks past what it
/// films by this many degrees. It takes about this many seconds to turn there.
const ASIDE: f32 = 11.0;
const TURN: f32 = 0.35;
/// Metres between the torpedo tubes and the place where a missile that was fired
/// from them comes out of the sea.
const AHEAD: f32 = 42.0;
/// More than a mount for close defence can fire during a shot.
const ROUNDS: u32 = 5000;
/// Metres that the camera keeps above the sea.
const LOWEST: f32 = 2.5;

/// Where the ships of the show start: the type, and `[east, south]` in metres.
/// The order matters, because the shots name them by their number.
struct Troupe {
    name: &'static str,
    ships: &'static [(&'static str, [f32; 2])],
    /// Knots. 0 to lie still.
    speed: f32,
}

const TROUPES: [Troupe; 4] = [
    Troupe {
        name: "Strike group",
        ships: &[
            ("arleigh_burke", [-38_000.0, 30_000.0]),
            ("type_26", [-38_430.0, 30_380.0]),
            ("type_054a", [-37_560.0, 30_560.0]),
        ],
        speed: 20.0,
    },
    Troupe {
        name: "Convoy",
        ships: &[
            ("supply", [37_860.0, 29_720.0]),
            ("container_ship", [38_170.0, 29_900.0]),
            ("container_ship", [37_860.0, 30_220.0]),
            ("supply", [38_170.0, 30_400.0]),
            ("arleigh_burke", [38_000.0, 29_300.0]),
            ("type_26", [37_500.0, 29_800.0]),
            ("type_054a", [38_520.0, 29_900.0]),
        ],
        speed: 15.0,
    },
    Troupe {
        name: "Ambush",
        // East of the island in the harbour of Wellington.
        ships: &[
            ("arleigh_burke", [3_600.0, -3_760.0]),
            ("type_26", [3_640.0, -3_330.0]),
        ],
        speed: 0.0,
    },
    Troupe {
        name: "Submarine",
        ships: &[("columbia", [-43_000.0, 20_000.0])],
        speed: 11.0,
    },
];
/// Numbers of ships in the list above.
const LEADER: usize = 0;
const WINGMAN: usize = 1;
const VICTIM: usize = 2;
const GUARDS: [usize; 3] = [7, 8, 9];
const HIDDEN: [usize; 2] = [10, 11];
const SUBMARINE: usize = 12;

/// The level that all of it happens in.
pub fn stage(catalog: &Catalog, name: &str) -> Level {
    let mut level = Level {
        name: name.into(),
        sea_state: 3.0,
        ..Level::default()
    };
    let mut warships = catalog.ships.iter();
    let warship = warships.find(|(_, ship)| ship.class == ShipClass::Warship);
    // Without any warship there is only the sea.
    let Some((stand_in, _)) = warship else {
        return level;
    };
    for troupe in &TROUPES {
        for &(ship, position) in troupe.ships {
            let ship = if catalog.ships.contains_key(ship) {
                ship
            } else {
                stand_in
            };
            level.ships.push(ShipPlacement {
                ship: ship.into(),
                position,
                heading: 0.0,
                loadout: None,
                helicopter: None,
                group: Some(troupe.name.into()),
            });
        }
        let orders = match troupe.speed {
            0.0 => Vec::new(),
            _ => vec!["move 45 km north".parse().expect("a valid order")],
        };
        level.groups.push(GroupDef {
            name: troupe.name.into(),
            side: Side::Ally,
            // These are under way from the start.
            role: GroupRole::Merchant,
            radar: RadarMode::Active,
            depth: Depth::Surface,
            towing: false,
            automatic: false,
            speed: troupe.speed.max(1.0),
            orders,
        });
    }
    let (terrain, biome) = ("wellington", "temperate");
    if catalog.terrains.contains_key(terrain) && catalog.biomes.contains_key(biome) {
        level.land.push(LandPlacement {
            terrain: terrain.into(),
            position: [0.0; 2],
            biome: biome.into(),
        });
    }
    level
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shot {
    /// Missiles leave a destroyer.
    Salvo,
    /// Next to a missile, low over the waves.
    Chase,
    /// The last line of defence shoots missiles down.
    CloseCall,
    /// Freighters, and the warships around them.
    Convoy,
    /// A destroyer in heavy seas.
    Storm,
    /// Two ships that wait behind an island.
    Ambush,
    /// A submarine comes up and fires.
    Surfacing,
    Guns,
    /// A missile gets through.
    Hit,
}

const SHOTS: [Shot; 9] = [
    Shot::Salvo,
    Shot::Chase,
    Shot::CloseCall,
    Shot::Convoy,
    Shot::Storm,
    Shot::Ambush,
    Shot::Guns,
    Shot::Surfacing,
    Shot::Hit,
];

/// Where the camera is and what it looks at.
struct View {
    from: Vec3,
    to: Vec3,
}

impl Shot {
    /// The ship that it is about, by its number.
    fn star(self) -> usize {
        match self {
            Self::Salvo | Self::Storm | Self::Guns => LEADER,
            Self::Chase | Self::CloseCall => WINGMAN,
            Self::Convoy => GUARDS[0],
            Self::Ambush => HIDDEN[0],
            Self::Surfacing => SUBMARINE,
            Self::Hit => VICTIM,
        }
    }

    /// Seconds that happen before the camera is switched on, and that it runs.
    fn times(self) -> (f32, f32) {
        match self {
            Self::Salvo => (2.0, 7.5),
            Self::Chase => (1.0, 5.6),
            Self::CloseCall => (2.0, 7.0),
            Self::Convoy => (3.0, 8.5),
            Self::Storm => (6.0, 6.0),
            Self::Ambush => (1.0, 9.0),
            Self::Surfacing => (1.0, 8.5),
            Self::Guns => (2.0, 5.5),
            Self::Hit => (2.0, 7.5),
        }
    }

    /// The weather, and the state of the sea.
    fn weather(self) -> (Weather, f32) {
        // Sun: from where and how high. Then clouds, visibility and sea.
        let (heading, elevation, clouds, visibility, sea) = match self {
            Self::Salvo => (70.0, 14.0, 0.42, 40.0, 3.0),
            Self::Chase => (285.0, 11.0, 0.35, 40.0, 3.2),
            Self::CloseCall => (250.0, 20.0, 0.5, 30.0, 3.4),
            Self::Convoy => (35.0, 28.0, 0.4, 45.0, 2.6),
            Self::Storm => (55.0, 26.0, 0.92, 13.0, 6.0),
            Self::Ambush => (285.0, -22.0, 0.3, 40.0, 1.6),
            Self::Surfacing => (300.0, 13.0, 0.45, 35.0, 2.4),
            Self::Guns => (70.0, 24.0, 0.45, 35.0, 3.6),
            Self::Hit => (235.0, 4.0, 0.5, 30.0, 3.0),
        };
        let is_storm = matches!(self, Self::Storm);
        let weather = Weather {
            rain: if is_storm { 0.7 } else { 0.0 },
            lightning: if is_storm { 1.0 } else { 0.0 },
            cloud_coverage: clouds,
            cloud_base: 1300.0,
            visibility_km: visibility,
            sun_heading: heading,
            sun_elevation: elevation,
            ..Weather::default()
        };
        (weather, sea)
    }

    /// What happens between these two moments of the shot.
    fn act(self, from: f32, to: f32, stage: &mut Stage) {
        let is_time = |moment: f32| from <= moment && moment < to;
        // How many times something that repeats has happened before.
        let turn = |first: f32, every: f32, count: usize| {
            (0..count).find(|&i| is_time(first + every * i as f32))
        };
        match self {
            Self::Salvo => {
                if let Some(i) = turn(2.7, 0.85, 7) {
                    stage.launch(LEADER, "tomahawk", i, -35.0);
                    stage.shake = 0.2;
                }
            }
            Self::Chase => {
                // They come from behind the ship and pass it.
                if is_time(0.0) {
                    for [right, behind] in [[-52.0, 0.0], [-65.0, -32.0], [-39.0, -66.0]] {
                        stage.skim(WINGMAN, [right, -1250.0 - behind]);
                    }
                }
            }
            Self::CloseCall => {
                if let Some(i) = turn(0.0, 1.35, 4) {
                    let side = [35.0, -60.0, 90.0, -10.0][i];
                    stage.incoming(WINGMAN, 1500.0, 62.0 + side * 0.25);
                }
                if is_time(3.4) || is_time(5.2) {
                    stage.decoys(WINGMAN);
                }
                let limit = [330.0, 240.0, 190.0, 130.0];
                stage.stop_missiles(WINGMAN, &limit);
            }
            Self::Convoy => {
                if let Some(i) = turn(4.6, 0.6, 9) {
                    let id = ["sm2", "camm", "hq16"][i % 3];
                    stage.launch(GUARDS[i % 3], id, i / 3, 55.0);
                }
            }
            Self::Storm => {}
            Self::Ambush => {
                if let Some(i) = turn(5.6, 0.75, 6) {
                    let id = ["harpoon", "tomahawk"][i % 2];
                    stage.launch(HIDDEN[i % 2], id, i, -100.0);
                }
            }
            Self::Surfacing => {
                if is_time(0.0) {
                    stage.submerge(SUBMARINE, 14.0);
                }
                if let Some(i) = turn(4.0, 1.5, 3) {
                    stage.launch(SUBMARINE, "sub_harpoon", i, -40.0);
                    stage.shake = 0.2;
                }
            }
            Self::Guns => {
                if turn(2.4, 0.95, 6).is_some() {
                    stage.fire_gun(LEADER, "5in", 3.0, 9000.0);
                    stage.shake = 0.4;
                }
            }
            Self::Hit => {
                if is_time(0.0) {
                    stage.incoming(VICTIM, 1050.0, 75.0);
                    stage.incoming(VICTIM, 1330.0, 82.0);
                }
                stage.burn(VICTIM);
            }
        }
    }

    /// `t` is the time since the camera was switched on, `share` goes from 0 to
    /// 1 until it is switched off.
    fn view(self, t: f32, share: f32, stage: &Stage) -> Option<View> {
        let mix = |a: [f32; 3], b: [f32; 3]| Vec3::from(a).lerp(Vec3::from(b), share);
        // From here on `[starboard, up, forward]` of the star, in metres.
        let (from, to) = match self {
            Self::Chase => {
                let missile = stage.lead()?;
                let forward = missile.velocity.normalize_or(Vec3::NEG_Z);
                let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
                let place = mix([-6.0, 3.4, -20.0], [-2.0, 2.2, -13.0]);
                let from = missile.position + right * place.x + Vec3::Y * place.y;
                return Some(View {
                    from: from + forward * place.z,
                    to: missile.position + forward * 60.0,
                });
            }
            Self::Salvo => (
                mix([66.0, 13.0, 118.0], [92.0, 7.0, 84.0]),
                mix([0.0, 20.0, 18.0], [0.0, 44.0, 14.0]),
            ),
            Self::CloseCall => (
                mix([-62.0, 24.0, -92.0], [-74.0, 17.0, -66.0]),
                mix([30.0, 17.0, 10.0], [36.0, 17.0, 8.0]),
            ),
            Self::Convoy => (
                mix([70.0, 20.0, 200.0], [44.0, 56.0, 125.0]),
                mix([0.0, 10.0, -200.0], [16.0, 14.0, -240.0]),
            ),
            Self::Storm => (
                mix([52.0, 8.0, 142.0], [46.0, 11.0, 122.0]),
                mix([0.0, 9.0, 30.0], [0.0, 10.0, 28.0]),
            ),
            Self::Ambush => {
                // Rises until it can see over the island.
                let up = share.powf(0.8);
                (
                    Vec3::new(-1150.0 + 270.0 * share, 9.0 + 165.0 * up, 60.0),
                    Vec3::new(40.0, 28.0 - 14.0 * up, 60.0 - 150.0 * share),
                )
            }
            Self::Surfacing => (
                mix([110.0, 5.0, 96.0], [128.0, 9.0, 60.0]),
                mix([0.0, 9.0, 50.0], [0.0, 20.0, 52.0]),
            ),
            Self::Guns => (
                mix([27.0, 11.0, 92.0], [36.0, 9.5, 86.0]),
                mix([0.0, 14.0, 44.0], [0.0, 15.0, 42.0]),
            ),
            Self::Hit => (
                mix([-128.0, 15.0, 74.0], [-156.0, 26.0, 30.0]),
                mix([0.0, 15.0, 0.0], [0.0, 24.0, -6.0]),
            ),
        };
        let ship = stage.ship(self.star())?;
        // Ships move with the waves, but whoever films them shouldn't.
        let rotation = Quat::from_rotation_y(-ship.heading);
        let origin = Vec3::new(ship.position.x, 0.0, ship.position.y);
        let sway = Vec3::new((t * 0.9).sin(), (t * 1.3).sin(), 0.0) * 0.25;
        Some(View {
            from: origin + rotation * on_ship(from) + sway,
            to: origin + rotation * on_ship(to),
        })
    }
}

/// The scene, and what the script can do in it.
struct Stage<'a> {
    scene: &'a mut Scene,
    random: &'a mut Random,
    /// Seconds that this step takes.
    dt: f32,
    /// How hard the camera trembles.
    shake: f32,
    /// The missile that the camera follows, by its id.
    lead: &'a mut Option<u32>,
}

impl Stage<'_> {
    /// By its number in the list. `None` if its model couldn't be loaded.
    fn index(&self, number: usize) -> Option<usize> {
        let mut ships = self.scene.fleet.ships.iter();
        ships.position(|ship| ship.placement == number)
    }

    fn ship(&self, number: usize) -> Option<&Ship> {
        self.index(number)
            .map(|index| &self.scene.fleet.ships[index])
    }

    fn lead(&self) -> Option<&Projectile> {
        self.lead
            .and_then(|id| self.scene.battle.projectiles.get(id))
    }

    /// Whatever any of the ships carries.
    fn munition(&self, id: &str) -> Option<Rc<Munition>> {
        let ships = self.scene.fleet.ships.iter();
        let mounts = ships.flat_map(|ship| &ship.equipment.mounts);
        let mut loads = mounts.flat_map(|mount| &mount.load);
        let (munition, _) = loads.find(|(munition, _)| munition.id == id)?;
        Some(munition.clone())
    }

    /// Where on a ship a weapon stands that is loaded with this, and how it
    /// points. `turn` counts through the weapons and their cells.
    fn weapon(&self, number: usize, id: &str, turn: usize) -> Option<(Vec3, MountKind)> {
        let ship = self.ship(number)?;
        let mounts = ship.equipment.mounts.iter();
        let mounts: Vec<_> = mounts
            .filter(|mount| mount.load.iter().any(|(munition, _)| munition.id == id))
            .collect();
        let mount = mounts.get(turn % mounts.len().max(1))?;
        let cell = match mount.kind {
            MountKind::Vls => {
                let (row, column) = ((turn / 2) % 3, (turn / 3) % 2);
                Vec3::new(column as f32 * 3.0 - 1.5, 0.0, row as f32 * 2.0 - 2.0)
            }
            _ => Vec3::ZERO,
        };
        let place = ship.world_rotation() * on_ship(mount.position + cell);
        Some((ship.world_position() + place, mount.kind))
    }

    /// Fire at something far away. `bearing` is in degrees from the bow.
    fn launch(&mut self, number: usize, id: &str, turn: usize, bearing: f32) {
        // Ships that were given other weapons do without.
        let weapon = self.weapon(number, id, turn);
        let Some(((mut position, kind), munition)) = weapon.zip(self.munition(id)) else {
            return;
        };
        let Some(ship) = self.ship(number) else {
            return;
        };
        let way = Vec2::from_angle(ship.heading + bearing.to_radians());
        let way = Vec2::new(way.y, -way.x);
        let aim = ship.position + way * 60_000.0;
        if kind == MountKind::TorpedoTubes {
            // It comes to the surface ahead of the submarine.
            let forward = ship.forward();
            position += Vec3::new(forward.x, 0.0, forward.y) * AHEAD;
        }
        let index = self.index(number).unwrap_or(0);
        position.y = position.y.max(1.0);
        let direction = match kind {
            MountKind::Launcher => Vec3::new(way.x, 0.8, way.y),
            _ => Vec3::Y,
        };
        let battle = &mut self.scene.battle;
        battle.effects.launch(position, direction);
        if kind == MountKind::TorpedoTubes {
            battle.effects.splash(position.with_y(0.0), 10.0);
        }
        let target = Target::Ship {
            aim,
            velocity: Vec2::ZERO,
            locked: None,
        };
        battle.projectiles.launch(
            Side::Ally,
            index,
            munition,
            position,
            direction,
            target,
            self.random,
        );
    }

    /// A missile that overtakes a ship, starting `[starboard, forward]` of it.
    fn skim(&mut self, number: usize, place: [f32; 2]) {
        let (Some(ship), Some(munition)) = (self.ship(number), self.munition("harpoon")) else {
            return;
        };
        let (forward, right) = (ship.forward(), ship.forward().perp());
        let from = ship.position + right * place[0] + forward * place[1];
        let aim = from + forward * 60_000.0;
        self.send(Side::Ally, munition, from, aim, Vec2::ZERO);
        let first = self.scene.battle.projectiles.flying.first();
        *self.lead = first.map(|missile| missile.id);
    }

    /// A missile on its way to a ship, from this far away.
    fn incoming(&mut self, number: usize, distance: f32, bearing: f32) {
        let (Some(ship), Some(munition)) = (self.ship(number), self.munition("harpoon")) else {
            return;
        };
        let way = Vec2::from_angle(bearing.to_radians()).rotate(ship.forward());
        let (aim, velocity) = (ship.position, ship.forward() * ship.speed);
        // None of them falls into the sea right in front of the target.
        let munition = Rc::new(Munition {
            hit_chance: 1.0,
            ..(*munition).clone()
        });
        self.send(Side::Enemy, munition, aim + way * distance, aim, velocity);
    }

    /// Put a missile into the air that was launched long ago.
    fn send(&mut self, side: Side, munition: Rc<Munition>, from: Vec2, aim: Vec2, velocity: Vec2) {
        let way = (aim - from).normalize_or(Vec2::X);
        let target = Target::Ship {
            aim,
            velocity,
            locked: None,
        };
        let projectiles = &mut self.scene.battle.projectiles;
        projectiles.launch(
            side,
            0,
            munition,
            Vec3::new(from.x, 9.0, from.y),
            Vec3::new(way.x, 0.0, way.y),
            target,
            self.random,
        );
        if let Some(missile) = projectiles.flying.last_mut() {
            missile.skip_launch();
        }
    }

    /// The first missile explodes this many metres from the ship, the second one
    /// at the next distance, and so on.
    fn stop_missiles(&mut self, number: usize, limits: &[f32]) {
        let Some(place) = self.ship(number).map(|ship| ship.position) else {
            return;
        };
        let battle = &mut self.scene.battle;
        let mut shake = 0.0f32;
        battle.projectiles.flying.retain(|missile| {
            let limit = limits.get(missile.id as usize % limits.len().max(1));
            let distance = missile.flat().distance(place);
            if missile.side == Side::Ally || limit.is_none_or(|limit| distance > *limit) {
                return true;
            }
            battle.effects.explosion(missile.position, 21.0);
            shake = shake.max(250.0 / distance);
            false
        });
        self.shake = self.shake.max(shake.min(0.9));
    }

    /// Chaff and flares on both sides.
    fn decoys(&mut self, number: usize) {
        let Some(ship) = self.ship(number) else {
            return;
        };
        let (place, rotation) = (ship.world_position(), ship.world_rotation());
        for side in [-1.0, 1.0] {
            let from = place + rotation * Vec3::new(side * 7.0, 13.0, -8.0);
            let bloom = place + rotation * Vec3::new(side * 90.0, 62.0, -40.0);
            self.scene.battle.effects.decoys(from, bloom, true, true);
        }
    }

    fn submerge(&mut self, number: usize, depth: f32) {
        if let Some(index) = self.index(number) {
            let ship = &mut self.scene.fleet.ships[index];
            ship.depth = if ship.hull.dive.is_some() { depth } else { 0.0 };
        }
    }

    fn fire_gun(&mut self, number: usize, id: &str, bearing: f32, distance: f32) {
        let weapon = self.weapon(number, id, 0);
        let Some(((position, _), munition)) = weapon.zip(self.munition(id)) else {
            return;
        };
        let Some(ship) = self.ship(number) else {
            return;
        };
        let way = Vec2::from_angle(bearing.to_radians()).rotate(ship.forward());
        let aim = ship.position + way * distance;
        let direction = Vec3::new(way.x, 0.16, way.y).normalize();
        let muzzle = position + direction * 7.0;
        let battle = &mut self.scene.battle;
        battle.effects.muzzle(muzzle, direction, munition.warhead);
        battle
            .projectiles
            .fire_shell(Side::Ally, munition, muzzle, aim, self.random);
    }

    /// Fire and more explosions, as soon as all missiles have arrived.
    fn burn(&mut self, number: usize) {
        let Some(ship) = self.ship(number) else {
            return;
        };
        if self.scene.battle.projectiles.flying.len() > 1 {
            return;
        }
        let (place, rotation) = (ship.world_position(), ship.world_rotation());
        for along in [9.0, -14.0] {
            if self.random.chance(self.dt * 10.0) {
                let deck = place + rotation * Vec3::new(0.0, 10.0, along);
                self.scene.battle.effects.fire(deck, 1.3);
            }
        }
        if self.random.chance(self.dt * 0.5) {
            let along = self.random.range(-35.0, 35.0);
            let deck = place + rotation * Vec3::new(0.0, 11.0, along);
            self.scene.battle.effects.explosion(deck, 9.0);
            self.shake = self.shake.max(0.5);
        }
    }
}

/// Shows one shot after another.
pub struct Montage {
    /// `None` until the first one has begun.
    shot: Option<usize>,
    /// Seconds since it began, before the camera was switched on.
    time: f32,
    random: Random,
    shake: f32,
    /// Follows `shake`, but swells up. It would look like a dropped frame if the
    /// camera moved all at once.
    tremble: f32,
    lead: Option<u32>,
    /// Is the left of the screen covered? And how far the camera has turned.
    has_panel: bool,
    aside: f32,
    /// How many of them were in the air after the last step.
    missiles: usize,
}

impl Montage {
    pub fn new() -> Self {
        Self {
            shot: None,
            time: 0.0,
            random: Random::new(5),
            shake: 0.0,
            tremble: 0.0,
            lead: None,
            has_panel: false,
            aside: 0.0,
            missiles: 0,
        }
    }

    /// Keep what is going on to the right of a panel, or in the middle.
    pub fn make_room(&mut self, has_panel: bool) {
        self.has_panel = has_panel;
    }

    /// Start with the first shot again. The stage has to be loaded.
    pub fn restart(&mut self) {
        self.shot = None;
    }

    /// How black the picture is, from 0 to 1.
    pub fn darkness(&self) -> f32 {
        let Some(shot) = self.shot else {
            return 1.0;
        };
        let (before, seconds) = SHOTS[shot].times();
        let t = self.time - before;
        let edge = t.min(seconds - t);
        1.0 - (edge / CUT).clamp(0.0, 1.0)
    }

    /// Call it after the scene was updated by the same time.
    pub fn update(&mut self, elapsed: Duration, scene: &mut Scene) {
        let elapsed = elapsed.as_secs_f32().min(LONGEST_FRAME);
        let is_over = self.shot.is_none_or(|shot| {
            let (before, seconds) = SHOTS[shot].times();
            self.time + elapsed >= before + seconds
        });
        let wanted = if self.has_panel { ASIDE } else { 0.0 };
        self.aside += (wanted - self.aside) * (1.0 - (-elapsed / TURN).exp());
        if is_over {
            self.cut(scene);
        } else {
            self.play(elapsed, scene);
        }
        self.film(scene);
    }

    /// Go on to the next shot that can be shown.
    fn cut(&mut self, scene: &mut Scene) {
        let next = self.shot.map_or(0, |shot| shot + 1);
        let shot = (next..next + SHOTS.len())
            .map(|shot| shot % SHOTS.len())
            .find(|&shot| {
                let star = SHOTS[shot].star();
                let mut ships = scene.fleet.ships.iter();
                ships.any(|ship| ship.placement == star)
            });
        let Some(shot) = shot else {
            return; // it stays black behind the menu
        };
        self.shot = Some(shot);
        self.time = 0.0;
        (self.shake, self.tremble) = (0.0, 0.0);
        self.lead = None;
        self.missiles = 0;
        scene.battle.projectiles = Default::default();
        scene.battle.effects = Default::default();
        let (weather, sea_state) = SHOTS[shot].weather();
        let level = Level {
            weather,
            sea_state,
            ..Level::default()
        };
        scene.environment = Environment::new(&level, scene.environment.time);
        // The last line of defence fires as long as it likes, but the script says
        // when a missile explodes. It is silent if one is meant to get through.
        let rounds = if SHOTS[shot] == Shot::Hit { 0 } else { ROUNDS };
        for ship in &mut scene.fleet.ships {
            let mounts = ship.equipment.mounts.iter_mut();
            for mount in mounts.filter(|mount| mount.kind == MountKind::Ciws) {
                mount.stopping_power = 0.0;
                mount.load.iter_mut().for_each(|load| load.1 = rounds);
            }
        }
        // Effects are only made near the camera.
        self.film(scene);
        const STEP: Duration = Duration::from_millis(33);
        let (before, _) = SHOTS[shot].times();
        while self.time < before {
            scene.update(STEP);
            self.play(STEP.as_secs_f32(), scene);
        }
    }

    fn play(&mut self, elapsed: f32, scene: &mut Scene) {
        let Some(shot) = self.shot else {
            return;
        };
        let mut shake = self.shake * (-elapsed * 2.6).exp();
        if SHOTS[shot] == Shot::Hit && scene.battle.projectiles.flying.len() < self.missiles {
            shake = 1.4;
        }
        let mut stage = Stage {
            scene,
            random: &mut self.random,
            dt: elapsed,
            shake,
            lead: &mut self.lead,
        };
        SHOTS[shot].act(self.time, self.time + elapsed, &mut stage);
        self.shake = stage.shake;
        self.tremble += (self.shake - self.tremble) * (1.0 - (-elapsed * 14.0).exp());
        self.missiles = scene.battle.projectiles.flying.len();
        self.time += elapsed;
    }

    /// Point the camera.
    fn film(&mut self, scene: &mut Scene) {
        let Some(shot) = self.shot else {
            return;
        };
        let (before, seconds) = SHOTS[shot].times();
        let t = (self.time - before).max(0.0);
        let stage = Stage {
            scene,
            random: &mut self.random,
            dt: 0.0,
            shake: self.shake,
            lead: &mut self.lead,
        };
        let Some(View { mut from, to }) = SHOTS[shot].view(t, t / seconds, &stage) else {
            return;
        };
        let ground = scene.ground_height(Vec2::new(from.x, from.z));
        from.y = from.y.max(LOWEST).max(ground.unwrap_or(0.0) + LOWEST);
        let tremble = |speed: f32| (self.time * speed * TAU).sin() * self.tremble * 0.35;
        let forward = (to - from).normalize_or(Vec3::NEG_Z);
        scene.camera.place(&CameraStart {
            position: from.to_array(),
            heading: forward.x.atan2(-forward.z).to_degrees() - self.aside + tremble(6.0),
            pitch: forward.y.asin().to_degrees() + tremble(7.7),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fleet::When;
    use crate::model::Model;
    use crate::navigation::Seabed;
    use crate::scene::{Contents, Object};
    use crate::ship::Hull;
    use crate::terrain::Heightmap;
    use crate::waves::Sea;

    /// The stage as `Assets::build` makes it, but without anything to draw.
    fn scene() -> Scene {
        let (catalog, _) = Catalog::load();
        let level = stage(&catalog, "Test");
        let mut scene = Scene::new();
        let environment = Environment::new(&level, 0.0);
        let sea = Sea::now(&environment, &[]);
        let ships = level.ships.iter().enumerate().map(|(index, placement)| {
            let definition = &catalog.ships[&placement.ship];
            let position = placement.position.into();
            let mut ship = Ship::new(Hull::new(definition), index, position, 0.0, &sea);
            ship.equipment = catalog.arsenal.equip(definition, None).unwrap();
            let object = Object {
                model: Rc::new(Model::empty()),
                position: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                scale: 1.0,
            };
            (ship, object)
        });
        let contents = Contents {
            ships: ships.collect(),
            ..Contents::default()
        };
        scene.load(environment, contents);
        let land = &level.land[0];
        let terrain = &catalog.terrains[&land.terrain];
        let path = catalog.heightmap_path(&land.terrain).unwrap();
        let ground = Rc::new(Heightmap::load(&path, terrain).unwrap());
        let corner = Vec2::from(land.position) - ground.size() * 0.5;
        scene.seabed = Seabed::new(vec![(ground, corner)]);
        assert!(scene.fleet.set_groups(&level).is_empty());
        for (index, group) in level.groups.iter().enumerate() {
            for order in &group.orders {
                scene.fleet.give(index, *order, When::Later);
            }
        }
        scene.fleet.start_merchants();
        scene.settle();
        scene.start_battle(None);
        scene.take_events();
        scene
    }

    #[test]
    fn the_stage_is_a_valid_level_without_a_battle() {
        let (catalog, _) = Catalog::load();
        let level = stage(&catalog, "Test");
        level.check_limits().unwrap();
        assert!(level.battle.is_none());
        let ids: Vec<_> = level.ships.iter().map(|ship| ship.ship.as_str()).collect();
        assert_eq!(ids[LEADER], "arleigh_burke");
        assert_eq!(ids[SUBMARINE], "columbia");
        assert_eq!(ids.len(), SUBMARINE + 1);
    }

    #[test]
    fn every_shot_shows_what_it_is_about() {
        let mut scene = scene();
        let mut montage = Montage::new();
        assert_eq!(montage.darkness(), 1.0);
        let frame = Duration::from_millis(33);
        // Twice, because ships move on and weapons are used up.
        for (round, shot) in SHOTS.iter().chain(&SHOTS).enumerate() {
            let has_panel = round >= SHOTS.len();
            montage.make_room(has_panel);
            let (before, seconds) = shot.times();
            let (mut most, mut hits, mut last) = (0, 0, 0);
            let mut bright = 0.0;
            loop {
                scene.update(frame);
                montage.update(frame, &mut scene);
                assert_eq!(SHOTS[montage.shot.unwrap()], *shot);

                let camera = scene.camera.placement();
                let from = Vec3::from(camera.position);
                let ground = scene.ground_height(Vec2::new(from.x, from.z));
                let lowest = ground.unwrap_or(0.0).max(0.0) + LOWEST;
                assert!(from.y >= lowest - 0.01, "{shot:?}: {from}");
                let star = shot.star();
                let mut ships = scene.fleet.ships.iter();
                let ship = ships.find(|ship| ship.placement == star).unwrap();
                let place = match shot {
                    Shot::Chase => {
                        let missile = montage.lead.and_then(|id| scene.battle.projectiles.get(id));
                        missile.expect("it flies on").position
                    }
                    _ => ship.world_position(),
                };
                let way = place - from;
                let aside = way.x.atan2(-way.z).to_degrees() - camera.heading;
                let aside = (aside + 540.0).rem_euclid(360.0) - 180.0;
                // A wide screen shows 36 degrees to each side, a panel covers some.
                let range = if has_panel { -16.0..38.0 } else { -28.0..28.0 };
                let has_turned = round % SHOTS.len() > 0;
                let is_seen = range.contains(&aside) || !has_turned;
                assert!(is_seen, "{shot:?}: {aside} degrees");

                let flying = scene.battle.projectiles.flying.len();
                most = most.max(flying);
                hits += usize::from(flying < last);
                last = flying;
                if montage.darkness() == 0.0 {
                    bright += frame.as_secs_f32();
                }
                if montage.time + frame.as_secs_f32() >= before + seconds {
                    break;
                }
            }
            assert!(bright > seconds - 1.0, "{shot:?}");
            match shot {
                Shot::Storm | Shot::Guns => assert_eq!(most, 0),
                _ => assert!(most >= 2, "{shot:?}: {most} missiles"),
            }
            if matches!(shot, Shot::Hit | Shot::CloseCall) {
                assert!(hits >= 2, "{shot:?}: {hits}");
            }
        }
        // It is only a show.
        let mut ships = scene.fleet.ships.iter();
        assert!(ships.all(|ship| !ship.damage.is_lost() && ship.damage.fire == 0.0));
        let events = scene.take_events();
        assert!(events.is_empty(), "{events:?}");
    }

    #[test]
    fn shots_without_their_ship_are_left_out() {
        let mut scene = scene();
        for ship in &mut scene.fleet.ships[LEADER + 1..] {
            ship.placement = usize::MAX;
        }
        let mut montage = Montage::new();
        for wanted in [Shot::Salvo, Shot::Storm, Shot::Guns, Shot::Salvo] {
            montage.cut(&mut scene);
            assert_eq!(SHOTS[montage.shot.unwrap()], wanted);
        }
        scene.fleet.ships[LEADER].placement = usize::MAX;
        let mut montage = Montage::new();
        montage.update(Duration::ZERO, &mut scene);
        assert!(montage.shot.is_none());
    }
}
