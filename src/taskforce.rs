//! Preparing a battle: the player spends points on warships, the enemy can be
//! drawn at random, and reports tell the player something about it, but not
//! everything. All of this happens before the scene is built: the result is an
//! ordinary level.

use std::collections::BTreeMap;

use glam::Vec2;

use crate::combat::random::Random;
use crate::combat::scenario::{Intel, TaskForceDef};
use crate::data::{
    AirSupportDef, Catalog, GroupDef, GroupRole, HelicopterDef, Level, ShipClass, ShipPlacement,
    Side, limits,
};
use crate::navigation::Seabed;
use crate::orders::{Depth, RadarMode};

/// Metres between ships that were added to a group.
const SPACING: f32 = 750.0;
/// Metres by which a random enemy may start away from where it was placed.
const SHIFT: f32 = 8000.0;
/// Water that has to be left under the keel where ships are placed, and metres
/// around them in which it has to be that deep.
const UNDER_KEEL: f32 = 4.0;
const CLEARANCE: f32 = 200.0;
/// Enough for a large battle, and leaves room for the other side.
const MOST_ENEMIES: usize = 24;
/// Submarines that a random enemy has at most, unless the level has more, and
/// the points it needs for each. The rest has to do the work on the surface.
const MOST_SUBMARINES: usize = 2;
const SUBMARINE_SHARE: u32 = 35;
/// What the group of submarines is called that a side gets if the level has none.
const OWN_SUBMARINES: &str = "Submarines";
const ENEMY_SUBMARINES: &str = "Enemy submarines";

/// Points that a random enemy needs before it may get a patrol plane, and the
/// chance that it does.
const ENOUGH_FOR_PLANES: u32 = 30;
const PLANE_CHANCE: f32 = 0.35;

/// A warship that the player wants.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    /// Its id in the catalog.
    pub ship: String,
    pub loadout: Option<String>,
    pub helicopter: Option<HelicopterDef>,
}

/// What the player wants in each group, in the order of the level's groups.
pub type Picks = Vec<Vec<Pick>>;

/// What the player is told about the enemy.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub lines: Vec<String>,
    /// Where the enemy was seen.
    pub areas: Vec<Area>,
}

#[derive(Clone, Debug)]
pub struct Area {
    pub name: String,
    pub position: Vec2,
    pub radius: f32,
}

fn class_of(placement: &ShipPlacement, catalog: &Catalog) -> ShipClass {
    let ship = catalog.ships.get(&placement.ship);
    ship.map_or(ShipClass::Warship, |ship| ship.class)
}

fn is_combatant(placement: &ShipPlacement, catalog: &Catalog) -> bool {
    class_of(placement, catalog).is_combatant()
}

fn is_submarine(ship: &str, catalog: &Catalog) -> bool {
    let ship = catalog.ships.get(ship);
    ship.is_some_and(|ship| ship.class == ShipClass::Submarine)
}

/// The group that the submarines of a side belong to. They can't sail together
/// with others, because they are slow and silent, or not much use.
fn submarine_group(level: &Level, catalog: &Catalog, side: Side) -> Option<usize> {
    (0..level.groups.len()).find(|&index| {
        let group = &level.groups[index];
        let mut ships = level.ships.iter();
        let has_submarine = ships.any(|ship| {
            ship.group.as_ref() == Some(&group.name) && is_submarine(&ship.ship, catalog)
        });
        let name = match side {
            Side::Ally => OWN_SUBMARINES,
            _ => ENEMY_SUBMARINES,
        };
        group.side == side && (has_submarine || group.name == name)
    })
}

/// Is this where the submarines of its side go?
pub fn is_for_submarines(level: &Level, catalog: &Catalog, group: usize) -> bool {
    submarine_group(level, catalog, level.groups[group].side) == Some(group)
}

/// The level with a group for submarines on both sides, so that each of them
/// can have some. Empty groups don't matter in a battle.
pub fn with_submarine_groups(level: &Level, catalog: &Catalog) -> Level {
    let mut level = level.clone();
    for (side, name) in [
        (Side::Ally, OWN_SUBMARINES),
        (Side::Enemy, ENEMY_SUBMARINES),
    ] {
        let mut groups = level.groups.iter();
        let has_navy = groups.any(|g| g.side == side && g.role == GroupRole::Naval);
        let is_needed = has_navy && submarine_group(&level, catalog, side).is_none();
        let has_room = level.groups.len() < limits::GROUPS;
        let is_taken = level.groups.iter().any(|group| group.name == name);
        if is_needed && has_room && !is_taken {
            level.groups.push(GroupDef {
                name: name.into(),
                side,
                role: GroupRole::Naval,
                radar: RadarMode::Passive,
                depth: Depth::Deep,
                towing: false,
                automatic: false,
                speed: 12.0,
                orders: Vec::new(),
            });
        }
    }
    level
}

fn cost_of(ship: &str, catalog: &Catalog) -> u32 {
    catalog.ships.get(ship).map_or(0, |ship| ship.cost)
}

/// A ship together with its helicopter.
fn cost_with(ship: &str, helicopter: Option<&HelicopterDef>, catalog: &Catalog) -> u32 {
    let aircraft = helicopter.and_then(|h| catalog.aircraft.get(&h.aircraft));
    cost_of(ship, catalog) + aircraft.map_or(0, |aircraft| aircraft.cost)
}

/// The placements of a group's warships and submarines.
fn members<'a>(
    level: &'a Level,
    catalog: &'a Catalog,
    group: usize,
) -> impl Iterator<Item = &'a ShipPlacement> {
    let name = &level.groups[group].name;
    let ships = level.ships.iter();
    ships.filter(move |s| s.group.as_ref() == Some(name) && is_combatant(s, catalog))
}

/// The warships that the level was made with.
pub fn as_placed(level: &Level, catalog: &Catalog) -> Picks {
    (0..level.groups.len())
        .map(|group| {
            if level.groups[group].side != Side::Ally {
                return Vec::new();
            }
            members(level, catalog, group)
                .map(|ship| Pick {
                    ship: ship.ship.clone(),
                    loadout: ship.loadout.clone(),
                    helicopter: ship.helicopter.clone(),
                })
                .collect()
        })
        .collect()
}

pub fn cost(picks: &Picks, catalog: &Catalog) -> u32 {
    let ships = picks.iter().flatten();
    ships
        .map(|pick| cost_with(&pick.ship, pick.helicopter.as_ref(), catalog))
        .sum()
}

/// What all the flights of a plane cost.
pub fn support_cost(support: &AirSupportDef, catalog: &Catalog) -> u32 {
    let aircraft = catalog.aircraft.get(&support.aircraft);
    aircraft.map_or(0, |aircraft| aircraft.cost) * support.sorties
}

/// The planes that can be called from an airbase.
pub fn support_on_offer(catalog: &Catalog) -> impl Iterator<Item = &String> {
    let aircraft = catalog.aircraft.iter();
    aircraft.filter(|(_, a)| a.airbase).map(|(id, _)| id)
}

/// Compass direction of an airbase for a side: behind its ships, seen from the
/// others.
pub fn airbase_direction(level: &Level, side: Side) -> f32 {
    let middle = |side: Side| {
        let ships = (0..level.ships.len()).filter(|&ship| level.side_of(ship) == Some(side));
        let places: Vec<Vec2> = ships.map(|s| level.ships[s].position.into()).collect();
        places.iter().sum::<Vec2>() / places.len().max(1) as f32
    };
    let way = middle(side) - middle(side.other());
    way.x.atan2(-way.y).to_degrees().rem_euclid(360.0).round()
}

/// The planes that the enemy can call: as in the level, or drawn at random like
/// its ships. They count towards its points.
pub fn draw_support(
    level: &Level,
    catalog: &Catalog,
    rules: Option<&TaskForceDef>,
    seed: u32,
) -> Option<AirSupportDef> {
    let budget = rules.map_or(0, |rules| rules.enemy_points);
    if budget == 0 || !has_enemy_navy(level) {
        let mut placed = level.air_support.iter();
        return placed.find(|support| support.side == Side::Enemy).cloned();
    }
    let mut random = Random::new(seed ^ 0x0a18);
    let offer: Vec<_> = support_on_offer(catalog).collect();
    if budget < ENOUGH_FOR_PLANES || offer.is_empty() || !random.chance(PLANE_CHANCE) {
        return None;
    }
    Some(AirSupportDef {
        side: Side::Enemy,
        aircraft: offer[choose(&mut random, offer.len())].clone(),
        loadout: None,
        sorties: 1,
        from: airbase_direction(level, Side::Enemy),
    })
}

/// Points that the warships of a side in the level are worth, with its planes.
pub fn worth(level: &Level, catalog: &Catalog, side: Side) -> u32 {
    let planes = level.air_support.iter().filter(|s| s.side == side);
    let planes: u32 = planes.map(|s| support_cost(s, catalog)).sum();
    let ships: u32 = (0..level.ships.len())
        .filter(|&ship| level.side_of(ship) == Some(side))
        .filter(|&ship| is_combatant(&level.ships[ship], catalog))
        .map(|ship| &level.ships[ship])
        .map(|ship| cost_with(&ship.ship, ship.helicopter.as_ref(), catalog))
        .sum();
    ships + planes
}

/// Is this one of the fishing vessels, armed or not?
fn is_fishing(level: &Level, ship: &ShipPlacement) -> bool {
    let group = level.groups.iter();
    let group = group.filter(|group| ship.group.as_ref() == Some(&group.name));
    group.last().is_some_and(|g| g.role == GroupRole::Fishing)
}

/// Can the enemy get warships that weren't placed in the level?
pub fn has_enemy_navy(level: &Level) -> bool {
    let mut groups = level.groups.iter();
    groups.any(|group| group.side == Side::Enemy && group.role == GroupRole::Naval)
}

/// Decide anew which of the fishing vessels are raiders, so that nobody can
/// remember it from last time. Returns `None` if there are none.
pub fn disguise(level: &Level, seed: u32) -> Option<Level> {
    let boats: Vec<usize> = (0..level.ships.len())
        .filter(|&ship| is_fishing(level, &level.ships[ship]))
        .collect();
    if !boats.iter().any(|&b| level.side_of(b) == Some(Side::Enemy)) {
        return None;
    }
    let mut level = level.clone();
    let mut random = Random::new(seed ^ 0xb0a7);
    // Swap everything but whose side they are on.
    for last in (1..boats.len()).rev() {
        let (a, b) = (boats[last], boats[choose(&mut random, last + 1)]);
        let [one, other] = [a, b].map(|boat| level.ships[boat].clone());
        for (boat, new) in [(a, other), (b, one)] {
            level.ships[boat].ship = new.ship;
            level.ships[boat].position = new.position;
            level.ships[boat].heading = new.heading;
        }
    }
    Some(level)
}

/// The enemy's ships: as they were placed, or drawn at random.
pub fn draw_enemy(
    level: &Level,
    catalog: &Catalog,
    seabed: &Seabed,
    rules: Option<&TaskForceDef>,
    seed: u32,
) -> Vec<ShipPlacement> {
    let placed: Vec<ShipPlacement> = (0..level.ships.len())
        .filter(|&ship| level.side_of(ship) == Some(Side::Enemy))
        .map(|ship| level.ships[ship].clone())
        .collect();
    let budget = rules.map_or(0, |rules| rules.enemy_points);
    if budget == 0 || !has_enemy_navy(level) {
        return placed;
    }
    let support = draw_support(level, catalog, rules, seed);
    let budget = budget - support.map_or(0, |s| support_cost(&s, catalog)).min(budget);
    let mut random = Random::new(seed);

    // Everything moves together, so that escorts stay with their convoy.
    let shift = (0..40)
        .map(|_| Vec2::from_angle(random.range(0.0, 6.28)) * random.range(0.0, SHIFT))
        .find(|shift| {
            placed.iter().all(|ship| {
                let from = Vec2::from(ship.position);
                let draught = catalog.ships.get(&ship.ship).map_or(10.0, |s| s.draught);
                is_reachable(seabed, from, from + *shift, draught)
            })
        })
        .unwrap_or_default();
    let moved = |ship: &ShipPlacement| {
        let mut ship = ship.clone();
        ship.position = (Vec2::from(ship.position) + shift).round().to_array();
        ship
    };

    let groups: Vec<usize> = (0..level.groups.len())
        .filter(|&group| level.groups[group].side == Side::Enemy)
        .filter(|&group| level.groups[group].role == GroupRole::Naval)
        .collect();
    let slots = |group: usize| -> Vec<ShipPlacement> {
        let ships = members(level, catalog, group);
        ships.map(moved).collect()
    };
    // Warships go where there were warships, if there were any.
    let submarines = submarine_group(level, catalog, Side::Enemy);
    let most = ((budget / SUBMARINE_SHARE) as usize).clamp(1, MOST_SUBMARINES);
    let berths = submarines.map_or(0, |group| slots(group).len().max(most));
    let mut groups = groups;
    groups.retain(|&group| Some(group) != submarines);
    let mut manned: Vec<usize> = groups.clone();
    manned.retain(|&group| !slots(group).is_empty());
    let groups = if manned.is_empty() { groups } else { manned };

    let mut fleet: Vec<ShipPlacement> = placed
        .iter()
        .filter(|ship| !is_combatant(ship, catalog))
        .map(moved)
        .collect();
    let mut picks: BTreeMap<usize, Vec<Pick>> = BTreeMap::new();
    let mut left = budget;
    let mut number = 0;
    for _ in 0..MOST_ENEMIES {
        let below = submarines.and_then(|group| picks.get(&group));
        let below = below.map_or(0, Vec::len);
        let ships = catalog.ships.iter();
        let affordable: Vec<_> = ships
            .filter(|(_, ship)| ship.class.is_combatant() && ship.cost.max(1) <= left)
            // Somebody has to be on the surface first.
            .filter(|(_, ship)| ship.dive.is_none() || (below < berths && number > 0))
            .collect();
        if affordable.is_empty() || groups.is_empty() {
            break;
        }
        let (id, ship) = affordable[choose(&mut random, affordable.len())];
        left -= ship.cost.max(1);
        let loadout = choose(&mut random, ship.loadouts.len() + 1);
        let loadout = loadout.checked_sub(1);
        // One for every group first.
        let group = match submarines.filter(|_| ship.dive.is_some()) {
            Some(group) => group,
            None => {
                number += 1;
                match groups.get(number - 1) {
                    Some(group) => *group,
                    None => groups[choose(&mut random, groups.len())],
                }
            }
        };
        picks.entry(group).or_default().push(Pick {
            ship: id.clone(),
            loadout: loadout.map(|i| ship.loadouts[i].name.clone()),
            helicopter: None,
        });
    }
    // Helicopters for what is left.
    for pick in picks.values_mut().flatten() {
        let has_deck = catalog.ships[&pick.ship].flight_deck.is_some();
        let affordable: Vec<_> = catalog
            .aircraft
            .iter()
            .filter(|(_, aircraft)| has_deck && !aircraft.airbase && aircraft.cost <= left)
            .collect();
        if affordable.is_empty() {
            continue;
        }
        let (id, aircraft) = affordable[choose(&mut random, affordable.len())];
        left -= aircraft.cost;
        let loadout = choose(&mut random, aircraft.loadouts.len() + 1).checked_sub(1);
        pick.helicopter = Some(HelicopterDef {
            aircraft: id.clone(),
            loadout: loadout.map(|i| aircraft.loadouts[i].name.clone()),
        });
    }
    for (group, picks) in picks {
        let slots = slots(group);
        let name = &level.groups[group].name;
        station(&mut fleet, &picks, &slots, name, catalog, seabed);
    }
    fleet
}

/// The level to play: the picked ships instead of the allied warships that were
/// placed, against this enemy. `support` is for both sides.
pub fn deploy(
    level: &Level,
    catalog: &Catalog,
    seabed: &Seabed,
    picks: &Picks,
    enemy: &[ShipPlacement],
    support: &[AirSupportDef],
) -> Level {
    let mut ready = level.clone();
    let planes = support.iter().filter(|support| support.sorties > 0);
    ready.air_support = planes.cloned().collect();
    ready.ships = (0..level.ships.len())
        .filter(|&ship| level.side_of(ship) != Some(Side::Enemy))
        .filter(|&ship| {
            let is_warship = is_combatant(&level.ships[ship], catalog);
            level.side_of(ship).is_none() || !is_warship
        })
        .map(|ship| level.ships[ship].clone())
        .collect();
    for (group, picks) in picks.iter().enumerate().take(level.groups.len()) {
        if level.groups[group].side != Side::Ally {
            continue;
        }
        let slots: Vec<_> = members(level, catalog, group).cloned().collect();
        let name = &level.groups[group].name;
        station(&mut ready.ships, picks, &slots, name, catalog, seabed);
    }
    ready.ships.extend_from_slice(enemy);
    if let Some(battle) = &mut ready.battle {
        battle.taskforce = None; // it has been picked
    }
    ready
}

/// Put ships into a group: first where the level had some, then around those.
fn station(
    fleet: &mut Vec<ShipPlacement>,
    picks: &[Pick],
    slots: &[ShipPlacement],
    group: &str,
    catalog: &Catalog,
    seabed: &Seabed,
) {
    // Without a place of its own, a group starts with ships of the same group,
    // or else with any others of its side.
    let same = |ship: &&ShipPlacement| ship.group.as_deref() == Some(group);
    let anchor = slots.first().or(fleet.iter().find(same)).or(fleet.first());
    let (anchor, heading) = anchor.map_or((Vec2::ZERO, 0.0), |ship| {
        (Vec2::from(ship.position), ship.heading)
    });
    for (index, pick) in picks.iter().enumerate() {
        let (position, heading) = match slots.get(index) {
            Some(slot) => (slot.position, slot.heading),
            None => {
                let draught = catalog.ships.get(&pick.ship).map_or(10.0, |s| s.draught);
                // Places that belong to ships of this group that come later.
                let reserved = slots.iter().skip(index);
                let taken = fleet
                    .iter()
                    .chain(reserved)
                    .map(|ship| ship.position.into());
                let taken: Vec<Vec2> = taken.collect();
                let place = find_room(seabed, anchor, draught, &taken);
                (place.round().to_array(), heading)
            }
        };
        fleet.push(ShipPlacement {
            ship: pick.ship.clone(),
            position,
            heading,
            loadout: pick.loadout.clone(),
            helicopter: pick.helicopter.clone(),
            group: Some(group.into()),
        });
    }
}

fn find_room(seabed: &Seabed, anchor: Vec2, draught: f32, taken: &[Vec2]) -> Vec2 {
    let spots = (1..12).flat_map(|ring| {
        let count = ring * 6;
        (0..count).map(move |i| {
            let angle = i as f32 / count as f32 * std::f32::consts::TAU;
            anchor + Vec2::from_angle(angle) * ring as f32 * SPACING
        })
    });
    let mut spots = spots.filter(|spot| {
        taken
            .iter()
            .all(|other| other.distance(*spot) > SPACING * 0.8)
            && is_reachable(seabed, anchor, *spot, draught)
    });
    spots.next().unwrap_or(anchor)
}

/// Is it deep enough on the straight way there, and within the map?
fn is_reachable(seabed: &Seabed, from: Vec2, to: Vec2, draught: f32) -> bool {
    let deep = |at: Vec2| {
        let height = seabed.height(at);
        height.is_none_or(|height| height < -(draught + UNDER_KEEL))
    };
    let around = (0..8).map(|i| Vec2::from_angle(i as f32 * 0.785) * CLEARANCE);
    let steps = (from.distance(to) / 100.0).ceil().max(1.0) as usize;
    to.abs().max_element() < limits::POSITION - 1000.0
        && around.into_iter().all(|offset| deep(to + offset))
        && (1..=steps).all(|i| deep(from.lerp(to, i as f32 / steps as f32)))
}

fn choose(random: &mut Random, count: usize) -> usize {
    ((random.next() * count as f32) as usize).min(count.saturating_sub(1))
}

/// Tell the player about `enemy`, as well as `intel` allows.
pub fn report(
    level: &Level,
    catalog: &Catalog,
    enemy: &[ShipPlacement],
    intel: Intel,
    seed: u32,
) -> Report {
    let mut random = Random::new(seed ^ 0x5eed);
    let mut report = Report::default();
    // The truth can be anywhere in the range.
    let mut range = |count: u32| {
        let spread = (count / 3).max(1);
        let below = choose(&mut random, spread as usize * 2 + 1) as u32;
        let least = count.saturating_sub(below).max(1);
        (least, (least + spread * 2).max(count))
    };
    let (raiders, enemy): (Vec<_>, Vec<_>) = enemy.iter().partition(|ship| is_fishing(level, ship));
    let armed = match (raiders.len() as u32, intel) {
        (0, _) => None,
        (_, Intel::None) => Some("Some of the fishing vessels may be raiders".into()),
        (count, Intel::Exact) => Some(format!("{count} of the fishing vessels are raiders")),
        (count, _) => {
            let (least, most) = range(count);
            Some(format!(
                "{least} to {most} of the fishing vessels are raiders"
            ))
        }
    };
    if let Some(armed) = armed {
        report.lines.push(armed);
        let text = "They carry guns and light missiles, and try to capture cargo ships";
        report.lines.push(text.into());
        if enemy.is_empty() {
            return report;
        }
    }
    if intel == Intel::None || enemy.is_empty() {
        let text = "We know nothing about the enemy's strength or position.";
        report.lines.push(text.into());
        return report;
    }
    let middle = |ships: &[&ShipPlacement]| -> Vec2 {
        let sum: Vec2 = ships.iter().map(|ship| Vec2::from(ship.position)).sum();
        sum / ships.len().max(1) as f32
    };
    let all: Vec<&ShipPlacement> = enemy;
    let area = |name: &str, ships: &[&ShipPlacement], extra: f32, random: &mut Random| {
        let center = middle(ships);
        let reach = ships
            .iter()
            .map(|ship| center.distance(ship.position.into()))
            .fold(0.0, f32::max);
        // All of them are inside, but not in the middle.
        let off = Vec2::from_angle(random.range(0.0, 6.28)) * extra * random.range(0.3, 0.95);
        Area {
            name: name.into(),
            position: center + off,
            radius: reach + extra,
        }
    };
    match intel {
        Intel::None => {}
        Intel::Rough => {
            let warship = |ship: &&ShipPlacement| class_of(ship, catalog) == ShipClass::Warship;
            let count = all.iter().copied().filter(warship).count() as u32;
            let (least, most) = range(count);
            report.lines.push(format!("{least} to {most} warships"));
            let submarines = all
                .iter()
                .filter(|s| is_submarine(&s.ship, catalog))
                .count();
            if submarines > 0 {
                report.lines.push("There may be submarines".into());
            }
            if count + (submarines as u32) < all.len() as u32 {
                report.lines.push("They escort supply ships".into());
            }
            let own: Vec<&ShipPlacement> = (0..level.ships.len())
                .filter(|&ship| level.side_of(ship) == Some(Side::Ally))
                .map(|ship| &level.ships[ship])
                .collect();
            let way = middle(&all) - middle(&own);
            report
                .lines
                .push(format!("Probably somewhere to the {} of you", compass(way)));
        }
        Intel::Good => {
            report.lines.push(list(&all, catalog, false));
            report.areas.push(area("Enemy", &all, 9000.0, &mut random));
        }
        Intel::Exact => {
            let groups = level.groups.iter();
            let groups = groups.filter(|group| group.side == Side::Enemy);
            for (index, group) in groups.enumerate() {
                let ships = all.iter().copied();
                let ships: Vec<_> = ships
                    .filter(|ship| ship.group.as_ref() == Some(&group.name))
                    .collect();
                if ships.is_empty() {
                    continue;
                }
                let name = format!("Enemy group {}", index + 1);
                let text = format!("{name}: {}", list(&ships, catalog, true));
                report.lines.push(text);
                report.areas.push(area(&name, &ships, 3500.0, &mut random));
            }
        }
    }
    report
}

/// "3 × Arleigh Burke, 2 × Supply ship"
fn list(ships: &[&ShipPlacement], catalog: &Catalog, loadouts: bool) -> String {
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for ship in ships {
        let mut name = match catalog.ships.get(&ship.ship) {
            Some(known) => known.name.clone(),
            None => ship.ship.clone(),
        };
        if let Some(loadout) = ship.loadout.as_ref().filter(|_| loadouts) {
            name += &format!(" ({})", loadout.to_lowercase());
        }
        if ship.helicopter.is_some() && loadouts {
            name += " with helicopter";
        }
        *counts.entry(name).or_default() += 1;
    }
    let counts = counts
        .iter()
        .map(|(name, count)| format!("{count} × {name}"));
    counts.collect::<Vec<_>>().join(", ")
}

fn compass(way: Vec2) -> &'static str {
    const NAMES: [&str; 8] = [
        "north",
        "north-east",
        "east",
        "south-east",
        "south",
        "south-west",
        "west",
        "north-west",
    ];
    let heading = way.x.atan2(-way.y).to_degrees().rem_euclid(360.0);
    NAMES[(heading / 45.0).round() as usize % 8]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::level_path;

    fn fleet_action() -> (Level, Catalog) {
        let level = Level::load(&level_path("fleet_action")).unwrap();
        (level, Catalog::load().0)
    }

    fn count(ships: &[ShipPlacement], group: &str) -> usize {
        let ships = ships.iter();
        ships.filter(|s| s.group.as_deref() == Some(group)).count()
    }

    #[test]
    fn picked_ships_replace_the_placed_ones() {
        let (level, catalog) = fleet_action();
        let seabed = Seabed::default();
        let mut picks = as_placed(&level, &catalog);
        let planes = level.air_support.iter().find(|s| s.side == Side::Ally);
        let planes = planes.map_or(0, |support| support_cost(support, &catalog));
        let all = cost(&picks, &catalog) + planes;
        assert_eq!(all, worth(&level, &catalog, Side::Ally));
        // The first two groups are the player's.
        picks[0][0].loadout = Some("Strike".into());
        for _ in 0..7 {
            let pick = picks[0][1].clone();
            picks[0].push(pick);
        }
        picks[1].clear();
        let enemy = draw_enemy(&level, &catalog, &seabed, None, 1);
        let ready = deploy(&level, &catalog, &seabed, &picks, &enemy, &[]);
        ready.check_limits().unwrap();
        assert_eq!(count(&ready.ships, "Alpha"), 9);
        assert_eq!(count(&ready.ships, "Bravo"), 0);
        assert_eq!(
            count(&ready.ships, "Red one"),
            count(&level.ships, "Red one")
        );
        assert_eq!(ready.ships[0].loadout.as_deref(), Some("Strike"));
        assert_eq!(ready.ships[0].position, level.ships[0].position);
        for (i, a) in ready.ships.iter().enumerate() {
            for b in &ready.ships[i + 1..] {
                let apart = Vec2::from(a.position).distance(b.position.into());
                assert!(apart > 500.0, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn a_random_enemy_stays_within_its_points() {
        let (level, catalog) = fleet_action();
        let rules = TaskForceDef {
            points: 40,
            enemy_points: 65,
        };
        let draw = |seed| draw_enemy(&level, &catalog, &Seabed::default(), Some(&rules), seed);
        for seed in 1..20 {
            let enemy = draw(seed);
            let price: u32 = enemy.iter().map(|s| cost_of(&s.ship, &catalog)).sum();
            let planes = draw_support(&level, &catalog, Some(&rules), seed);
            let price = price + planes.map_or(0, |planes| support_cost(&planes, &catalog));
            assert!((56..=65).contains(&price), "{price}");
            assert!(count(&enemy, "Red one") > 0 && count(&enemy, "Red two") > 0);
            assert_eq!(count(&enemy, ENEMY_SUBMARINES), 0);
        }
        assert_eq!(draw(3), draw(3));
        assert_ne!(draw(3), draw(4));
    }

    #[test]
    fn some_random_enemies_have_a_submarine() {
        let (level, catalog) = fleet_action();
        let level = with_submarine_groups(&level, &catalog);
        level.check_limits().unwrap();
        let rules = TaskForceDef {
            points: 40,
            enemy_points: 65,
        };
        let below: Vec<usize> = (1..30)
            .map(|seed| draw_enemy(&level, &catalog, &Seabed::default(), Some(&rules), seed))
            .map(|enemy| {
                let below = enemy.iter().filter(|s| is_submarine(&s.ship, &catalog));
                assert_eq!(below.clone().count(), count(&enemy, ENEMY_SUBMARINES));
                below.count()
            })
            .collect();
        assert!(below.iter().all(|&count| count <= 1), "{below:?}");
        assert!(below.contains(&0) && below.contains(&1), "{below:?}");
    }

    #[test]
    fn nobody_can_know_which_boats_are_raiders() {
        let level = Level::load(&level_path("shipping_lane")).unwrap();
        let raiders = |level: &Level| -> Vec<[f32; 2]> {
            let ships = level.ships.iter();
            let armed = ships.filter(|ship| ship.loadout.as_deref() == Some("Raider"));
            armed.map(|ship| ship.position).collect()
        };
        let [first, second] = [1, 2].map(|seed| disguise(&level, seed).unwrap());
        assert_eq!(raiders(&first).len(), raiders(&level).len());
        assert_ne!(raiders(&first), raiders(&second));
        first.check_limits().unwrap();
        // Every place is still taken by one ship.
        let places = |level: &Level| {
            let places = level.ships.iter().map(|s| s.position.map(|p| p as i32));
            let mut places: Vec<_> = places.collect();
            places.sort();
            places
        };
        assert_eq!(places(&first), places(&level));
        for ship in &first.ships {
            let is_armed = ship.loadout.as_deref() == Some("Raider");
            assert_eq!(is_armed, ship.group.as_deref() == Some("Raiders"));
        }
        assert_eq!(disguise(&fleet_action().0, 1), None);
    }

    #[test]
    fn reports_are_true_but_not_complete() {
        let (level, catalog) = fleet_action();
        let enemy = draw_enemy(&level, &catalog, &Seabed::default(), None, 1);
        for seed in 1..60 {
            let tell = |intel| report(&level, &catalog, &enemy, intel, seed);
            assert!(tell(Intel::None).areas.is_empty());
            let rough = tell(Intel::Rough);
            assert!(rough.areas.is_empty());
            let words: Vec<&str> = rough.lines[0].split(' ').collect();
            let (least, most): (u32, u32) = (words[0].parse().unwrap(), words[2].parse().unwrap());
            assert!(
                least <= 6 && most >= 6 && least < most,
                "{}",
                rough.lines[0]
            );
            assert!(rough.lines[1].contains("north-east"), "{}", rough.lines[1]);
            let good = tell(Intel::Good);
            let ships = good.lines[0].split(", ");
            let counts = ships.map(|kind| kind.split(' ').next().unwrap().parse::<u32>().unwrap());
            let total: u32 = counts.sum();
            assert_eq!(total, 6, "{:?}", good.lines);
            let exact = tell(Intel::Exact);
            assert_eq!(exact.areas.len(), 2);
            for ship in &enemy {
                let inside = |area: &Area| {
                    let place = Vec2::from(ship.position);
                    area.position.distance(place) <= area.radius
                };
                assert!(good.areas.iter().all(inside));
                assert!(exact.areas.iter().any(inside));
            }
        }
    }
}
