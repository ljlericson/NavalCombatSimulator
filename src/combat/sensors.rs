//! What each side knows about the other. Ships see over the horizon only as far
//! as the curve of the Earth and the land between them allow, and a radar that
//! is switched on gives its own ship away.

use glam::{Vec2, Vec3};

use crate::combat::decoys::Decoys;
use crate::combat::projectiles::Projectile;
use crate::combat::radar::{self, Weather};
use crate::combat::random::Random;
use crate::combat::sonar::{self, Heard};
use crate::combat::weapons::Role;
use crate::data::{GroupRole, ShipClass, Side};
use crate::fleet::Fleet;
use crate::navigation::Seabed;
use crate::ship::Ship;

/// Radius of the Earth for radio waves, which bend a little around it.
const EARTH: f32 = 8_500_000.0;
/// Metres at which lookouts and radars see a helicopter, and at which submarines
/// hear the sonar that hangs from one.
const AIRCRAFT_IN_SIGHT: f32 = 9000.0;
const AIRCRAFT_ON_RADAR: f32 = 60_000.0;
/// The same for planes, which are larger.
const PLANE_IN_SIGHT: f32 = 14_000.0;
const PLANE_ON_RADAR: f32 = 90_000.0;
const DIPPING_HEARD: f32 = 12_000.0;
/// Radio waves from a radar can be heard this much further than an echo can be
/// seen, because they only have to travel one way.
const LISTENING: f32 = 1.6;
/// A lone listener can only guess the distance: share of it that is unknown.
const GUESS: f32 = 0.3;
/// Error in the direction of what is heard, in radians.
const BEARING_ERROR: f32 = 0.02;
/// How far the lookouts can make out a ship, as a share of the visibility.
const LOOKOUT: f32 = 0.6;
/// Metres at which lookouts see a missile.
const MISSILE_IN_SIGHT: f32 = 7000.0;
/// The flame of a booster and its column of smoke can be seen from this far.
const LAUNCH_IN_SIGHT: f32 = 20_000.0;
/// Metres at which radar and lookouts can make out the masts of a submarine at
/// periscope depth.
const MASTS_ON_RADAR: f32 = 9000.0;
const MASTS_IN_SIGHT: f32 = 4000.0;
/// Share of the distance that is unknown at first when something is heard under
/// water, and after its course has been worked out from how the direction
/// changes. That gets better with a time constant of this many seconds.
const SOUND_GUESS: f32 = 0.3;
const SOUND_ERROR: f32 = 0.03;
const TRACKING_TIME: f32 = 200.0;
/// Shorter for buoys, which hear it from several sides.
const BUOY_TRACKING_TIME: f32 = 60.0;
/// Share of the distance that may be unknown to tell its speed as well.
const COURSE_KNOWN: f32 = 0.12;
/// Seconds of listening after which the crew knows what kind of ship it is.
const SOUND_KNOWN: f32 = 60.0;
/// Metres within which the echo shows what kind of ship it is.
const RECOGNISED: f32 = 20_000.0;
/// Metres from which a close look shows what is on the deck of a fishing vessel,
/// and seconds that it takes.
pub const INSPECTION_RANGE: f32 = 3000.0;
const INSPECTION_TIME: f32 = 10.0;
/// Metres per second by which a contact may have moved while unseen.
const DRIFT: f32 = 12.0;
/// Contacts with a larger error than this are given up. Has to be more than the
/// worst guess about a radar that was just heard.
const LOST: f32 = 20_000.0;

/// How a contact was found, from worst to best.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// Its radar was heard.
    Passive,
    /// Heard under water.
    Sonar,
    Visual,
    Radar,
    /// It tells everybody where it is.
    Transponder,
}

/// Whether a fishing vessel is what it seems to be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Standing {
    #[default]
    Unknown,
    /// Seen from close by, with nothing but nets on deck.
    Harmless,
    /// It carries weapons, or has used them.
    Hostile,
}

/// How much can be made out of a ship.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Detail {
    #[default]
    Nothing,
    /// What kind of ship it is.
    Class,
    /// The class that it belongs to by name.
    Type,
}

/// `recognised` if it is true.
fn class_if(recognised: bool) -> Detail {
    match recognised {
        true => Detail::Class,
        false => Detail::Nothing,
    }
}

/// What one side knows about a ship of the other.
#[derive(Clone, Debug)]
pub struct Contact {
    pub id: u32,
    /// Index into the fleet. Nothing about that ship may be shown or used that
    /// isn't in the contact.
    pub ship: usize,
    /// Where it probably is.
    pub position: Vec2,
    /// Zero while unknown.
    pub velocity: Vec2,
    /// The ship is within this many metres of `position`.
    pub error: f32,
    /// Seconds since it was last observed.
    pub age: f32,
    pub source: Source,
    /// What kind of ship it is, once that has been made out.
    pub class: Option<ShipClass>,
    /// "Type 054A frigate". Only for warships that somebody has seen, or a plane
    /// has made a radar picture of.
    pub model: Option<String>,
    /// How far ships of this type can shoot at aircraft, which every navy knows.
    /// `None` while the type is unknown.
    pub reach: Option<f32>,
    /// How large it was on radar the last time, in square metres.
    pub echo: Option<f32>,
    pub standing: Standing,
    /// Seconds that somebody has been looking at it from close by.
    inspected: f32,
    /// Seconds that it has been followed by sonar.
    tracked: f32,
    /// Which way the guess is wrong. Length up to 1.
    bias: Vec2,
}

/// Everything that a side knows.
#[derive(Default)]
pub struct Picture {
    pub contacts: Vec<Contact>,
    last_id: u32,
}

/// What a look around brought to light. The numbers are the ids of contacts.
#[derive(Default)]
pub struct News {
    pub found: Vec<u32>,
    pub identified: Vec<(u32, Standing)>,
}

struct Observation {
    source: Source,
    error: f32,
    /// From whoever sees it best.
    distance: f32,
    detail: Detail,
    /// From so close that weapons on deck can't be missed.
    close: bool,
    /// Sonar hears it, whatever else does.
    heard: bool,
    /// Cross section, if it is on radar.
    echo: Option<f32>,
}

impl Picture {
    pub fn contact(&self, id: u32) -> Option<&Contact> {
        self.contacts.iter().find(|contact| contact.id == id)
    }

    pub fn of_ship(&self, ship: usize) -> Option<&Contact> {
        self.contacts.iter().find(|contact| contact.ship == ship)
    }

    /// Look around. `dt` is the time since the last look.
    #[allow(clippy::too_many_arguments, reason = "all of it limits the view")]
    pub fn update(
        &mut self,
        side: Side,
        dt: f32,
        fleet: &Fleet,
        seabed: &Seabed,
        decoys: &Decoys,
        weather: Weather,
        random: &mut Random,
    ) -> News {
        let mut news = News::default();
        for contact in &mut self.contacts {
            contact.age += dt;
            contact.position += contact.velocity * dt;
            contact.error += DRIFT * dt;
            contact.tracked = (contact.tracked - dt * 0.5).max(0.0);
        }
        for (index, ship) in fleet.ships.iter().enumerate() {
            if !is_of_interest(side, index, fleet) || ship.damage.is_lost() {
                continue;
            }
            let known = self.contacts.iter().find(|c| c.ship == index);
            let tracked = known.map_or(0.0, |contact| contact.tracked);
            let seen = observe(side, index, fleet, seabed, decoys, weather, tracked);
            let Some(seen) = seen else {
                continue;
            };
            let known = self.contacts.iter_mut().find(|c| c.ship == index);
            let contact = match known {
                Some(contact) => contact,
                None => {
                    self.last_id += 1;
                    news.found.push(self.last_id);
                    self.contacts.push(Contact {
                        id: self.last_id,
                        ship: index,
                        position: ship.position,
                        velocity: Vec2::ZERO,
                        error: f32::MAX,
                        age: 0.0,
                        source: seen.source,
                        class: None,
                        model: None,
                        reach: None,
                        echo: None,
                        standing: Standing::Unknown,
                        inspected: 0.0,
                        tracked: 0.0,
                        bias: Vec2::from_angle(random.range(0.0, 6.28)) * random.range(0.3, 1.0),
                    });
                    self.contacts.last_mut().expect("just added")
                }
            };
            contact.echo = seen.echo.or(contact.echo);
            if seen.heard {
                contact.tracked += dt * 1.5;
            }
            if seen.detail >= Detail::Class || contact.tracked > SOUND_KNOWN {
                contact.class = Some(ship.hull.class);
            }
            // Nothing may be told about the type of a boat: it could be a raider.
            let is_navy = ship.hull.class.is_combatant();
            if seen.detail == Detail::Type && is_navy && contact.model.is_none() {
                contact.model = Some(ship.hull.model.clone());
                contact.reach = Some(ship.equipment.air_reach());
            }
            if contact.class == Some(ShipClass::Fishing) && contact.standing == Standing::Unknown {
                contact.inspected = if seen.close {
                    contact.inspected + dt
                } else {
                    0.0
                };
                let is_armed = fleet.side_of(index) == Some(side.other());
                contact.standing = if ship.unmasked && is_armed {
                    Standing::Hostile
                } else if contact.inspected < INSPECTION_TIME {
                    Standing::Unknown
                } else if is_armed {
                    Standing::Hostile
                } else {
                    Standing::Harmless
                };
                if contact.standing != Standing::Unknown {
                    news.identified.push((contact.id, contact.standing));
                }
            }
            if seen.error > contact.error {
                continue; // what is known already is better
            }
            contact.position = ship.position + contact.bias * seen.error;
            let distance_known = seen.error / seen.distance.max(1.0) < COURSE_KNOWN;
            contact.velocity = match seen.source {
                Source::Passive => Vec2::ZERO,
                Source::Sonar if !distance_known => Vec2::ZERO,
                _ => ship.forward() * ship.speed,
            };
            contact.error = seen.error;
            contact.age = 0.0;
            contact.source = seen.source;
        }
        self.contacts.retain(|contact| {
            let ship = &fleet.ships[contact.ship];
            let sunk_in_sight = ship.damage.is_lost() && contact.age < 60.0;
            contact.error < LOST && !sunk_in_sight
        });
        news
    }
}

/// Does `side` keep track of this ship? Its own don't need to be found, and the
/// enemy doesn't care about fishing vessels.
fn is_of_interest(side: Side, ship: usize, fleet: &Fleet) -> bool {
    match fleet.side_of(ship) {
        Some(Side::Neutral) => side == Side::Ally,
        other => other == Some(side.other()),
    }
}

/// Is this an enemy, as far as the player's side can know?
pub fn is_hostile(contact: &Contact, fleet: &Fleet) -> bool {
    match contact.standing {
        Standing::Hostile => true,
        Standing::Harmless => false,
        Standing::Unknown => {
            let is_naval = contact
                .class
                .is_some_and(|class| class.is_combatant() || class == ShipClass::Supply);
            is_naval || !fleet.has_bystanders()
        }
    }
}

/// Can the ship tell the commander of `side` what it sees? The crews of merchant
/// ships only call for help once they are attacked.
fn is_lookout(side: Side, ship: usize, fleet: &Fleet, unmasked: bool) -> bool {
    fleet.side_of(ship) == Some(side)
        && !fleet.ships[ship].damage.is_lost()
        && (unmasked || fleet.role_of(ship) != Some(GroupRole::Merchant))
}

/// The best that any ship of `side` can tell about another ship right now.
fn observe(
    side: Side,
    target: usize,
    fleet: &Fleet,
    seabed: &Seabed,
    decoys: &Decoys,
    weather: Weather,
    tracked: f32,
) -> Option<Observation> {
    let ship = &fleet.ships[target];
    let top = ship.position.extend(ship.mast());
    let is_visible = ship.is_near_surface();
    let (radar_limit, sight_limit) = match ship.is_submerged() {
        true => (MASTS_ON_RADAR, MASTS_IN_SIGHT),
        false => (f32::MAX, f32::MAX),
    };
    let emits = fleet.radar_on(target);
    if fleet.has_transponder(target) {
        return Some(Observation {
            source: Source::Transponder,
            distance: 0.0,
            heard: false,
            error: 10.0,
            detail: Detail::Class,
            close: false,
            echo: None,
        });
    }
    let mut close = false;
    let mut audible = false;
    let mut echo = None;
    let mut best: Option<Observation> = None;
    // Directions and distances from which its radar is heard.
    let mut heard: Vec<Vec2> = Vec::new();
    for (index, observer) in fleet.ships.iter().enumerate() {
        if !is_lookout(side, index, fleet, ship.unmasked) {
            continue;
        }
        let way = ship.position - observer.position;
        let distance = way.length();
        let mut offer = |source, error, detail| {
            improve(&mut best, source, error, distance, detail);
        };
        if let Some(sound) = sonar::listen(fleet, index, target)
            && is_clear(seabed, under(observer.position), under(ship.position))
        {
            let error = match sound {
                Heard::Echo => 40.0 + distance * 0.01,
                Heard::Noise => {
                    let guess = SOUND_GUESS * (-tracked / TRACKING_TIME).exp() + SOUND_ERROR;
                    100.0 + distance * guess
                }
            };
            audible = true;
            // Nothing else sounds like a submarine.
            offer(Source::Sonar, error, class_if(ship.hull.dive.is_some()));
        }
        let Some(height) = eye(observer).filter(|_| is_visible) else {
            continue;
        };
        let mast = observer.position.extend(height);
        let horizon = horizon(mast.z, top.z);
        if distance > horizon * LISTENING || !is_clear(seabed, mast, top) {
            continue;
        }
        let radar = observer.equipment.radar.as_ref();
        let range = radar.map_or(0.0, |radar| radar.surface_range);
        let range = radar::reach(range, ship, observer.position, weather);
        if fleet.radar_on(index)
            && distance < horizon.min(range).min(radar_limit)
            && !decoys.blocks(observer.position, ship.position)
        {
            offer(
                Source::Radar,
                25.0 + distance * 0.002,
                class_if(distance < RECOGNISED),
            );
            echo = Some(radar::echo(ship, observer.position));
        }
        if distance < horizon.min(weather.visibility * LOOKOUT).min(sight_limit) {
            offer(Source::Visual, 50.0 + distance * 0.015, Detail::Type);
            close |= distance < INSPECTION_RANGE;
        }
        if emits {
            heard.push(way);
        }
    }
    for buoy in fleet.buoys.iter().filter(|buoy| buoy.side == side) {
        let distance = buoy.position.distance(ship.position);
        if distance < sonar::buoy_range(fleet, target, buoy.kind.range)
            && is_clear(seabed, under(buoy.position), under(ship.position))
        {
            // It tells the direction. Several of them together tell the place.
            let guess = SOUND_GUESS * (-tracked / BUOY_TRACKING_TIME).exp() + SOUND_ERROR;
            let is_submarine = class_if(ship.hull.dive.is_some());
            let error = 100.0 + distance * guess;
            audible = true;
            improve(&mut best, Source::Sonar, error, distance, is_submarine);
        }
    }
    let helicopters = fleet.helicopters.iter();
    let helicopters = helicopters
        .filter(|h| h.is_airborne() && fleet.side_of(h.home) == Some(side))
        .map(|h| (h.position, &h.airframe, h.is_listening()));
    let planes = fleet.planes.iter();
    let planes = planes
        .filter(|plane| plane.is_airborne() && plane.side == side)
        .map(|plane| (plane.position, &plane.airframe, false));
    for (at, airframe, is_listening) in helicopters.chain(planes) {
        let flat = Vec2::new(at.x, at.z);
        let way = ship.position - flat;
        let distance = way.length();
        let sonar = airframe.sonar.as_ref().filter(|_| is_listening);
        if sonar.is_some_and(|sonar| distance < sonar.range)
            && is_clear(seabed, under(flat), under(ship.position))
        {
            // The sonar hangs as deep as it has to. An echo needs no guessing.
            audible = true;
            let error = 40.0 + distance * 0.01;
            let is_submarine = class_if(ship.hull.dive.is_some());
            improve(&mut best, Source::Sonar, error, distance, is_submarine);
        }
        let eye = flat.extend(at.y);
        let horizon = horizon(eye.z, top.z);
        if !is_visible || distance > horizon * LISTENING || !is_clear(seabed, eye, top) {
            continue;
        }
        let radar = airframe.radar.as_ref();
        let better = radar::reach(1.0, ship, flat, weather);
        let range = radar.map_or(0.0, |radar| radar.range) * better;
        if distance < horizon.min(range).min(radar_limit) && !decoys.blocks(flat, ship.position) {
            let error = 40.0 + distance * 0.003;
            let detail = match radar.is_some_and(|radar| distance < radar.pictures * better) {
                true => Detail::Type,
                false => class_if(distance < RECOGNISED),
            };
            improve(&mut best, Source::Radar, error, distance, detail);
            echo = Some(radar::echo(ship, flat));
        }
        if distance < horizon.min(weather.visibility * LOOKOUT).min(sight_limit) {
            let error = 50.0 + distance * 0.015;
            improve(&mut best, Source::Visual, error, distance, Detail::Type);
            close |= distance < INSPECTION_RANGE;
        }
        if emits {
            heard.push(way);
        }
    }
    // Listeners in different places can work out the distance from the angle
    // between the directions they hear it from.
    if best.is_none() && !heard.is_empty() {
        let nearest = heard
            .iter()
            .map(|way| way.length())
            .fold(f32::MAX, f32::min);
        let widest = heard
            .iter()
            .flat_map(|a| heard.iter().map(move |b| a.angle_to(*b).abs().sin()))
            .fold(0.0, f32::max);
        let crossing = nearest * BEARING_ERROR / widest.max(1e-4);
        best = Some(Observation {
            source: Source::Passive,
            // Each type of radar sounds different.
            detail: Detail::Class,
            error: crossing.clamp(nearest * BEARING_ERROR, nearest * GUESS),
            distance: nearest,
            heard: false,
            close: false,
            echo: None,
        });
    }
    let heard = audible;
    best.map(|best| Observation {
        close,
        heard,
        echo,
        ..best
    })
}

/// Keep the better of what is known already and a new observation.
fn improve(
    best: &mut Option<Observation>,
    source: Source,
    error: f32,
    distance: f32,
    detail: Detail,
) {
    let known = best.as_ref().map_or(Detail::Nothing, |best| best.detail);
    let detail = detail.max(known);
    if best.as_ref().is_none_or(|best| error < best.error) {
        *best = Some(Observation {
            source,
            error,
            distance,
            detail,
            close: false,
            heard: false,
            echo: None,
        });
    } else if let Some(best) = best {
        best.detail = detail;
    }
}

/// How high above the sea the radar and lookouts of a ship are. `None` if they
/// are below it.
fn eye(ship: &Ship) -> Option<f32> {
    let radar = ship.equipment.radar.as_ref();
    let height = radar.map_or(15.0, |radar| radar.height);
    match ship.hull.dive {
        Some(_) => ship.is_near_surface().then(|| height.min(ship.mast())),
        None => Some(height),
    }
}

/// For `is_clear`: only what rises out of the sea stops sound.
fn under(place: Vec2) -> Vec3 {
    place.extend(-5.0)
}

/// Does `side` notice this missile, torpedo or aircraft right now?
pub fn notices(side: Side, projectile: &Projectile, fleet: &Fleet, seabed: &Seabed) -> bool {
    let at = projectile.position;
    let flat = Vec2::new(at.x, at.z);
    let is_torpedo = projectile.munition.role == Role::Torpedo;
    // The crew of an aircraft is warned of missiles that come at it.
    let is_warned = fleet.helicopters.iter().any(|helicopter| {
        fleet.side_of(helicopter.home) == Some(side) && helicopter.is_chased_by(projectile)
    });
    let plane = fleet.plane_of(side);
    if is_warned || plane.is_some_and(|plane| plane.is_chased_by(projectile)) {
        return true;
    }
    fleet.ships.iter().enumerate().any(|(index, ship)| {
        if fleet.side_of(index) != Some(side) || ship.damage.is_lost() {
            return false;
        }
        let distance = ship.position.distance(flat);
        if is_torpedo {
            return distance < sonar::torpedo_range(ship);
        }
        if projectile.is_hovering() && ship.is_submerged() && distance < DIPPING_HEARD {
            return true;
        }
        let Some(height) = eye(ship) else {
            return false;
        };
        let range = ship.equipment.radar.as_ref().map_or(0.0, |r| r.range);
        let horizon = horizon(height, at.y.max(1.0));
        if projectile.is_aircraft() {
            let (in_sight, in_reach) = match projectile.is_plane() {
                true => (PLANE_IN_SIGHT, PLANE_ON_RADAR),
                false => (AIRCRAFT_IN_SIGHT, AIRCRAFT_ON_RADAR),
            };
            let on_radar = fleet.radar_on(index) && distance < range.min(in_reach);
            let seen = distance < in_sight || on_radar;
            let eye = ship.position.extend(height);
            return seen && distance < horizon && is_clear(seabed, eye, flat.extend(at.y));
        }
        let seen = distance < MISSILE_IN_SIGHT
            || (projectile.is_boosting() && distance < LAUNCH_IN_SIGHT)
            || (fleet.radar_on(index) && distance < range)
            // Its seeker is a small radar too.
            || projectile.is_homing();
        seen && distance < horizon
            && is_clear(
                seabed,
                ship.position.extend(height),
                flat.extend(at.y.max(1.0)),
            )
    })
}

/// Distance at which something can be seen over the curve of the Earth, from
/// the heights of both ends.
pub fn horizon(from: f32, to: f32) -> f32 {
    (2.0 * EARTH * from.max(0.0)).sqrt() + (2.0 * EARTH * to.max(0.0)).sqrt()
}

/// How far a ship's radar sees usual ships, and how far away they can hear it.
pub fn radar_reach(ship: &Ship, weather: Weather) -> (f32, f32) {
    let Some(radar) = &ship.equipment.radar else {
        return (0.0, 0.0);
    };
    // Against a ship of about its own size.
    let horizon = horizon(radar.height, 20.0);
    let range = radar.surface_range * weather.radar;
    (horizon.min(range), horizon * LISTENING)
}

/// Is there no land in between? The third number is the height.
pub fn is_clear(seabed: &Seabed, from: Vec3, to: Vec3) -> bool {
    if seabed.is_empty() {
        return true;
    }
    let distance = from.truncate().distance(to.truncate());
    let steps = (distance / 150.0).ceil().clamp(1.0, 400.0);
    (1..steps as usize).all(|i| {
        let at = from.lerp(to, i as f32 / steps);
        let ground = seabed.height(at.truncate()).unwrap_or(f32::MIN);
        let share = i as f32 / steps;
        let bulge = share * (1.0 - share) * distance * distance / (2.0 * EARTH);
        ground < 0.0 || ground + bulge < at.z
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::tests::{duel, order};

    fn look(side: Side, fleet: &Fleet, seabed: &Seabed) -> Picture {
        let mut picture = Picture::default();
        let decoys = Decoys::default();
        let mut random = Random::new(3);
        picture.update(
            side,
            1.0,
            fleet,
            seabed,
            &decoys,
            Weather::clear(),
            &mut random,
        );
        picture
    }

    #[test]
    fn radar_sees_to_the_horizon_and_gives_itself_away() {
        let open_sea = Seabed::default();
        let mut near = duel(30_000.0);
        order(&mut near, 0, "radar active");
        order(&mut near, 1, "radar passive");
        let found = look(Side::Ally, &near, &open_sea);
        assert_eq!(found.contacts[0].source, Source::Radar);
        assert!(found.contacts[0].error < 200.0);
        let heard = look(Side::Enemy, &near, &open_sea);
        assert_eq!(heard.contacts[0].source, Source::Passive);
        assert!(heard.contacts[0].error > 2000.0);

        let mut far = duel(45_000.0);
        order(&mut far, 0, "radar active");
        order(&mut far, 1, "radar passive");
        assert!(look(Side::Ally, &far, &open_sea).contacts.is_empty());
        assert!(!look(Side::Enemy, &far, &open_sea).contacts.is_empty());

        order(&mut near, 0, "radar passive");
        assert!(look(Side::Ally, &near, &open_sea).contacts.is_empty());
        assert!(look(Side::Enemy, &near, &open_sea).contacts.is_empty());
        let close = duel(8000.0);
        let seen = look(Side::Ally, &close, &open_sea);
        assert!(!seen.contacts.is_empty(), "lookouts need no radar");
    }

    #[test]
    fn a_distant_radar_stays_the_same_contact() {
        let fleet = duel(55_000.0); // almost too far to be heard
        let mut picture = Picture::default();
        let (seabed, mut random) = (Seabed::default(), Random::new(3));
        for _ in 0..20 {
            let clear = Decoys::default();
            picture.update(
                Side::Ally,
                1.0,
                &fleet,
                &seabed,
                &clear,
                Weather::clear(),
                &mut random,
            );
        }
        assert_eq!(picture.contacts.len(), 1);
        assert_eq!(picture.contacts[0].id, 1);
    }

    #[test]
    fn contacts_fade_when_no_longer_seen() {
        let mut fleet = duel(30_000.0);
        order(&mut fleet, 0, "radar active");
        let mut picture = look(Side::Ally, &fleet, &Seabed::default());
        order(&mut fleet, 0, "radar passive");
        order(&mut fleet, 1, "radar passive");
        let mut random = Random::new(1);
        let sea = Seabed::default();
        let mut later = |seconds: usize| {
            for _ in 0..seconds {
                let clear = Decoys::default();
                picture.update(
                    Side::Ally,
                    1.0,
                    &fleet,
                    &sea,
                    &clear,
                    Weather::clear(),
                    &mut random,
                );
            }
            picture.contacts.first().map(|contact| contact.error)
        };
        assert!(later(100).unwrap() > 1000.0);
        assert!(later(1800).is_none());
    }
}
