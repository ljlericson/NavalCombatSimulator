//! How well ships show up on radar. Every ship sends back an echo, as large as that
//! of a metal ball with a certain cross section in square metres. Sloped, smooth
//! sides send most of it somewhere else, which makes a modern frigate look like a
//! fishing boat while an old cruiser looks larger than a tanker.

use glam::Vec2;

use crate::combat::sensors::horizon;
use crate::ship::{Hull, MASTS, Ship};

/// Square metres of the ship that the reach of radars and seekers is given for:
/// about a destroyer that was built with some care.
const USUAL: f32 = 10_000.0;
/// Echo of a ship without any, by its weight: this many square metres for 1000
/// tonnes, and more by this power of the weight. Measured on real ships in the
/// 1970s (Skolnik, "An empirical formula for the radar cross section of ships").
const PER_KILOTON: f32 = 5000.0;
const BY_WEIGHT: f32 = 1.5;
/// Flat sides send back a lot more than the bow or the stern. Compared to the
/// echo of the ship on average.
const FROM_AHEAD: f32 = 0.35;
const FROM_ASIDE: f32 = 2.6;
/// Waves send echoes back as well, and small ships get lost between them. How much
/// of the reach that costs, by the square of the height of the waves in metres.
const CLUTTER: f32 = 0.04;
/// Share of the reach that the heaviest rain takes.
const RAIN: f32 = 0.3;
/// However large a ship is, a seeker only looks so far, and it finds even the
/// smallest from close by. Shares of its usual reach.
const SEEKER: [f32; 2] = [0.4, 1.4];
/// The radar of a typical warship: metres above the sea, and metres from which it
/// finds a usual ship.
const ANTENNA: f32 = 20.0;
const SURFACE_RADAR: f32 = 45_000.0;
/// Limits to how much a ship makes chaff better or worse.
const CHAFF: [f32; 2] = [0.65, 1.6];
/// Square metres between which echoes are neither small nor large.
const SMALL: f32 = 1500.0;
const LARGE: f32 = 40_000.0;

/// How far one can see.
#[derive(Clone, Copy, Debug)]
pub struct Weather {
    /// Metres from which people can make something out.
    pub visibility: f32,
    /// Share of the reach of radars against ships that waves and rain leave.
    pub radar: f32,
}

impl Weather {
    /// `waves` are metres high, and `rain` goes from 0 to 1.
    pub fn new(visibility: f32, waves: f32, rain: f32) -> Self {
        let clutter = 1.0 / (1.0 + CLUTTER * waves * waves);
        Self {
            visibility,
            radar: clutter * (1.0 - RAIN * rain),
        }
    }

    /// Calm and dry.
    #[cfg(test)]
    pub fn clear() -> Self {
        Self::new(20_000.0, 0.0, 0.0)
    }
}

/// Cross section of a ship that nobody has thought about, by its tonnes.
pub fn plain_echo(displacement: f32) -> f32 {
    PER_KILOTON * (displacement / 1000.0).powf(BY_WEIGHT)
}

/// Cross section of a ship in square metres, for a radar in that place.
pub fn echo(ship: &Ship, from: Vec2) -> f32 {
    let way = (from - ship.position).normalize_or(ship.forward());
    let along = way.dot(ship.forward());
    let aside = 1.0 - along * along;
    ship.hull.echo * FROM_AHEAD * (FROM_ASIDE / FROM_AHEAD).powf(aside)
}

/// How much further or less far than a usual ship one with this cross section can
/// be found. The signal gets weaker by the fourth power of the distance: there and
/// back. So it takes a sixteenth of the echo to halve the distance.
fn share(echo: f32) -> f32 {
    (echo / USUAL).max(0.0).powf(0.25)
}

/// Metres from which a radar that finds usual ships from `usual` metres finds
/// this one, if nothing is in the way.
pub fn reach(usual: f32, ship: &Ship, from: Vec2, weather: Weather) -> f32 {
    usual * share(echo(ship, from)) * weather.radar
}

/// The same from any side, on average.
pub fn usual_reach(usual: f32, hull: &Hull, weather: Weather) -> f32 {
    usual * share(hull.echo) * weather.radar
}

/// Metres from which the radar of a warship finds this one on average, no matter
/// whose side they are on.
pub fn found_from(hull: &Hull, weather: Weather) -> f32 {
    let horizon = horizon(ANTENNA, hull.length * MASTS);
    usual_reach(SURFACE_RADAR, hull, weather).min(horizon)
}

/// How far away the radar in the nose of a missile finds a ship, compared to what
/// is usual. It takes the brighter of two ships for the better target.
pub fn brightness(ship: &Ship, from: Vec2) -> f32 {
    share(echo(ship, from)).clamp(SEEKER[0], SEEKER[1])
}

/// The most that `brightness` can be.
pub const BRIGHTEST: f32 = SEEKER[1];

/// How likely chaff is to lead a missile astray, if it works this well for a usual
/// ship. It has to look better than the ship.
pub fn chaff(usual: f32, ship: &Ship, from: Vec2) -> f32 {
    usual.powf(share(echo(ship, from)).clamp(CHAFF[0], CHAFF[1]))
}

/// What the crew of a radar says about an echo.
pub fn describe(echo: f32) -> &'static str {
    match echo {
        _ if echo < SMALL => "small echo",
        _ if echo > LARGE => "large echo",
        _ => "medium echo",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::sensors::Source;
    use crate::combat::tests::{Game, duel, fleets, order};
    use crate::data::{Catalog, Side};

    fn hull(name: &str) -> Hull {
        Hull::new(&Catalog::load().0.ships[name])
    }

    #[test]
    fn a_stealthy_frigate_is_found_much_later_than_a_cruiser() {
        let reach = |name| usual_reach(45_000.0, &hull(name), Weather::clear());
        assert!(reach("type_26") < 30_000.0);
        assert!(reach("ticonderoga") > reach("type_26") * 2.5);
        for name in ["arleigh_burke", "hobart", "type_054a", "type_055"] {
            assert!(reach(name) > reach("type_26"), "{name}");
            assert!(reach(name) < reach("ticonderoga"), "{name}");
        }
        assert!(reach("fishing_boat") < reach("type_26"));
    }

    #[test]
    fn sixteen_times_the_echo_is_seen_from_twice_as_far() {
        assert!((share(USUAL) - 1.0).abs() < 1e-4);
        assert!((share(USUAL * 16.0) - 2.0).abs() < 1e-3);
    }

    #[test]
    fn waves_and_rain_hide_ships() {
        let radar = |waves, rain| Weather::new(20_000.0, waves, rain).radar;
        assert_eq!(radar(0.0, 0.0), 1.0);
        assert!(radar(1.0, 0.0) > 0.9);
        assert!(radar(5.0, 0.0) < 0.6);
        assert!(radar(5.0, 1.0) < radar(5.0, 0.0));
    }

    #[test]
    fn ships_without_a_number_get_one_by_their_weight() {
        assert!(plain_echo(60.0) < 100.0, "a fishing boat");
        assert!(plain_echo(9800.0) > 100_000.0, "a cruiser");
    }

    /// Does the radar of a destroyer find a ship with this echo and heading 30 km
    /// to the east of it?
    fn is_found(echo: f32, heading: f32) -> bool {
        let mut fleet = duel(30_000.0);
        fleet.ships[1].hull.echo = echo;
        fleet.ships[1].heading = heading.to_radians();
        order(&mut fleet, 0, "radar active");
        order(&mut fleet, 1, "radar passive");
        let mut game = Game::new(fleet, 1);
        game.step();
        let contacts = &game.battle.picture(Side::Ally).contacts;
        contacts.iter().any(|c| c.source == Source::Radar)
    }

    #[test]
    fn it_helps_to_point_the_bow_at_a_radar() {
        let frigate = hull("type_26").echo;
        assert!(is_found(frigate, 0.0), "from the side");
        assert!(!is_found(frigate, 90.0) && !is_found(frigate, 270.0));
        let cruiser = hull("ticonderoga").echo;
        assert!(is_found(cruiser, 0.0) && is_found(cruiser, 90.0));
    }

    /// Hits on each of two ships next to each other, if the missiles are fired at the
    /// first one.
    fn hits(first: &str, second: &str) -> [f32; 2] {
        let mut damage = [0.0; 2];
        for seed in 1..=4 {
            let mut fleet = fleets(2, 30_000.0);
            for (ship, name) in [(2, first), (3, second)] {
                fleet.ships[ship].hull.echo = hull(name).echo;
                fleet.ships[ship].hull.displacement = 60_000.0;
                fleet.ships[ship].equipment.mounts.clear();
            }
            fleet.ships[3].position = fleet.ships[2].position + Vec2::Y * 500.0;
            order(&mut fleet, 0, "radar active");
            let mut game = Game::new(fleet, seed);
            game.run(2.0);
            let picture = game.battle.picture(Side::Ally);
            let contact = picture.of_ship(2).expect("found").id;
            order(&mut game.fleet, 0, &format!("attack contact {contact}"));
            game.run(1.0);
            let request = game.ask().expect("asks");
            let mut plan = request.options[0].clone();
            plan.count = 8;
            game.battle.approve(request.id, &plan, &mut game.fleet);
            game.run(170.0);
            for (damage, ship) in damage.iter_mut().zip([2, 3]) {
                *damage += 1.0 - game.fleet.ships[ship].damage.hull;
            }
        }
        damage
    }

    #[test]
    fn missiles_go_for_the_brighter_ship() {
        let [frigate, cruiser] = hits("type_26", "ticonderoga");
        assert!(cruiser > frigate * 2.0, "{frigate} {cruiser}");
        let [aimed_at, other] = hits("arleigh_burke", "arleigh_burke");
        assert!(aimed_at > other, "{aimed_at} {other}");
    }

    #[test]
    fn chaff_works_better_for_small_echoes() {
        let mut fleet = duel(1000.0);
        let mut chance = |name| {
            fleet.ships[1].hull.echo = hull(name).echo;
            chaff(0.4, &fleet.ships[1], Vec2::ZERO)
        };
        assert!(chance("type_26") > chance("arleigh_burke"));
        assert!(chance("arleigh_burke") > chance("ticonderoga"));
    }
}
