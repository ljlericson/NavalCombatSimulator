//! The rules of a battle. A game mode is only a combination of goals, so new
//! ones need no code: see `Mode::battle` for the ones that come with the game.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::data::{Catalog, Level, ShipClass, Side};
use crate::fleet::Fleet;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BattleDef {
    /// Shown to the player at the start.
    #[serde(default)]
    pub briefing: String,
    #[serde(default)]
    pub zones: Vec<Zone>,
    /// The side that first reaches one of its goals wins.
    pub goals: Vec<GoalDef>,
    /// Lets the player choose the warships before the battle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taskforce: Option<TaskForceDef>,
    /// What the player is told about the enemy before the battle.
    #[serde(default, skip_serializing_if = "Intel::is_none")]
    pub intel: Intel,
}

/// How large the forces are when the player chooses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskForceDef {
    /// For the player's warships. What each of them costs is in its file.
    pub points: u32,
    /// The enemy gets warships for this many. With 0, it has those that were
    /// placed in the level.
    #[serde(default)]
    pub enemy_points: u32,
}

/// How good the reports about the enemy are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Intel {
    #[default]
    None,
    /// About how many, and roughly from where.
    Rough,
    /// How many of which type, and the area they are in.
    Good,
    /// Each group, with the weapons it carries and a smaller area.
    Exact,
}

impl Intel {
    pub const ALL: [Self; 4] = [Self::None, Self::Rough, Self::Good, Self::Exact];

    pub fn is_none(&self) -> bool {
        *self == Self::None
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Rough => "Rough",
            Self::Good => "Good",
            Self::Exact => "Exact",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Self::None => "Nothing is known",
            Self::Rough => "About how many warships, and from which direction",
            Self::Good => "How many of each type, and the area they start in",
            Self::Exact => "Each group with its weapons, and where it starts",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    pub name: String,
    pub position: [f32; 2],
    pub radius: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalDef {
    pub side: Side,
    pub goal: Goal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Goal {
    /// Put this share of the opponent's ships out of action, by weight. With a
    /// group or kind of ship, only those count. The same goes for the others.
    Destroy {
        share: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<ShipClass>,
    },
    /// Be the only side in a zone for this long in total.
    Hold {
        zone: String,
        minutes: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<ShipClass>,
    },
    /// Bring this share of the ships into a zone.
    Reach {
        zone: String,
        share: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<ShipClass>,
    },
    /// Not have lost after this long.
    Survive { minutes: f32 },
    /// The opponent sinks this many vessels that have nothing to do with it.
    Innocents { count: u32 },
}

/// The game modes to choose from in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    FleetAction,
    Assault,
    Defence,
    Breakout,
    Escort(Escort),
    StraitControl,
    ShippingLane,
}

/// What supply ships have to do while others protect them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Escort {
    /// Get to the exit.
    Convoy,
    /// Stay in one place for a while, to supply those on land or at sea.
    Replenishment,
    /// As a convoy, but it is the enemy's.
    Raid,
}

impl Escort {
    pub const ALL: [Self; 3] = [Self::Convoy, Self::Replenishment, Self::Raid];
}

impl Mode {
    pub const ALL: [Self; 9] = [
        Self::FleetAction,
        Self::Assault,
        Self::Defence,
        Self::Breakout,
        Self::Escort(Escort::Convoy),
        Self::Escort(Escort::Replenishment),
        Self::Escort(Escort::Raid),
        Self::StraitControl,
        Self::ShippingLane,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::FleetAction => "Fleet action",
            Self::Assault => "Assault",
            Self::Defence => "Defence",
            Self::Breakout => "Breakout",
            Self::Escort(Escort::Convoy) => "Convoy",
            Self::Escort(Escort::Replenishment) => "Replenishment",
            Self::Escort(Escort::Raid) => "Convoy raid",
            Self::StraitControl => "Strait control",
            Self::ShippingLane => "Shipping lane",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Self::FleetAction => "Find the enemy strike group and break it.",
            Self::Assault => "Secure the landing zone against its defenders.",
            Self::Defence => "Keep the enemy from securing the landing zone.",
            Self::Breakout => "Get your ships past the blockade to the exit.",
            Self::Escort(Escort::Convoy) => "Bring your supply ships safely to the exit.",
            Self::Escort(Escort::Replenishment) => {
                "Protect your supply ships while they unload in the zone."
            }
            Self::Escort(Escort::Raid) => {
                "Get past the escorts and stop the enemy's supply ships from reaching the exit."
            }
            Self::StraitControl => "Hold the strait for longer than the enemy.",
            Self::ShippingLane => {
                "Protect the cargo ships in the lane. Some of the fishing vessels around it are \
                 raiders, but sinking an innocent one ends your mission."
            }
        }
    }

    /// The rules, with the zone at `place`.
    pub fn battle(self, place: Vec2) -> BattleDef {
        use Side::{Ally, Enemy};
        let zone = |name: &str, radius| Zone {
            name: name.into(),
            position: place.round().to_array(),
            radius,
        };
        let goal = |side, goal| GoalDef { side, goal };
        let destroy_only = |side, share, only| {
            let group = None;
            goal(side, Goal::Destroy { share, group, only })
        };
        let destroy = |side, share| destroy_only(side, share, None);
        let supply = Some(ShipClass::Supply);
        let hold_only = |side, zone: &str, minutes, only| {
            let zone = zone.into();
            goal(
                side,
                Goal::Hold {
                    zone,
                    minutes,
                    only,
                },
            )
        };
        let hold = |side, zone: &str, minutes| hold_only(side, zone, minutes, None);
        let reach = |side, share, only| {
            let (zone, group) = ("Exit".into(), None);
            goal(
                side,
                Goal::Reach {
                    zone,
                    share,
                    group,
                    only,
                },
            )
        };
        let survive = |side, minutes| goal(side, Goal::Survive { minutes });
        let (zones, goals) = match self {
            Self::FleetAction => (vec![], vec![destroy(Ally, 0.6), destroy(Enemy, 0.6)]),
            Self::Assault | Self::Defence => {
                let (attacker, defender) = if self == Self::Assault {
                    (Ally, Enemy)
                } else {
                    (Enemy, Ally)
                };
                let goals = vec![
                    hold(attacker, "Landing zone", 20.0),
                    destroy(defender, 0.6),
                    survive(defender, 180.0),
                ];
                (vec![zone("Landing zone", 2500.0)], goals)
            }
            Self::Breakout => {
                let goals = vec![
                    reach(Ally, 0.5, None),
                    destroy(Enemy, 0.6),
                    survive(Enemy, 240.0),
                ];
                (vec![zone("Exit", 3000.0)], goals)
            }
            Self::Escort(Escort::Convoy) => {
                let goals = vec![
                    reach(Ally, 0.5, supply),
                    destroy_only(Enemy, 0.6, supply),
                    survive(Enemy, 240.0),
                ];
                (vec![zone("Exit", 3000.0)], goals)
            }
            Self::Escort(Escort::Replenishment) => {
                let goals = vec![
                    hold_only(Ally, "Anchorage", 60.0, supply),
                    destroy_only(Enemy, 0.6, supply),
                    survive(Enemy, 240.0),
                ];
                (vec![zone("Anchorage", 3000.0)], goals)
            }
            Self::Escort(Escort::Raid) => {
                let goals = vec![
                    destroy_only(Ally, 0.6, supply),
                    reach(Enemy, 0.5, supply),
                    destroy(Enemy, 0.6),
                ];
                (vec![zone("Exit", 3000.0)], goals)
            }
            Self::StraitControl => {
                let goals = vec![hold(Ally, "Strait", 45.0), hold(Enemy, "Strait", 45.0)];
                (vec![zone("Strait", 4000.0)], goals)
            }
            Self::ShippingLane => {
                let goals = vec![
                    survive(Ally, 60.0),
                    destroy(Ally, 1.0),
                    destroy_only(Enemy, 0.25, Some(ShipClass::Cargo)),
                    goal(Enemy, Goal::Innocents { count: 1 }),
                ];
                (vec![], goals)
            }
        };
        BattleDef {
            briefing: self.describe().into(),
            zones,
            goals,
            ..BattleDef::default()
        }
    }
}

impl BattleDef {
    pub fn zone(&self, name: &str) -> Option<&Zone> {
        self.zones.iter().find(|zone| zone.name == name)
    }

    /// What is wrong with it, for the menu.
    pub fn problems(&self, level: &Level, catalog: &Catalog) -> Vec<String> {
        let mut problems = Vec::new();
        for goal in &self.goals {
            let (zone, group, only) = match &goal.goal {
                Goal::Destroy { group, only, .. } => (None, group.as_ref(), *only),
                Goal::Hold { zone, only, .. } => (Some(zone), None, *only),
                Goal::Reach {
                    zone, group, only, ..
                } => (Some(zone), group.as_ref(), *only),
                Goal::Survive { .. } | Goal::Innocents { .. } => (None, None, None),
            };
            let whose = match &goal.goal {
                Goal::Destroy { .. } => goal.side.other(),
                _ => goal.side,
            };
            let has = |class: ShipClass| {
                (0..level.ships.len()).any(|ship| {
                    let kind = catalog.ships.get(&level.ships[ship].ship);
                    level.side_of(ship) == Some(whose)
                        && kind.is_some_and(|kind| kind.class == class)
                })
            };
            if let Some(class) = only.filter(|class| !has(*class)) {
                let who = match whose {
                    Side::Ally => "allies",
                    Side::Enemy => "enemies",
                    Side::Neutral => "neutrals",
                };
                problems.push(format!("a goal needs {} for the {who}", class.name(2)));
            }
            if let Some(zone) = zone.filter(|zone| self.zone(zone).is_none()) {
                problems.push(format!("a goal needs a zone called '{zone}'"));
            }
            let missing = |name: &&String| level.groups.iter().all(|group| group.name != **name);
            if let Some(group) = group.filter(missing) {
                problems.push(format!("a goal needs a naval group called '{group}'"));
            }
        }
        problems
    }
}

impl GoalDef {
    /// In the words of the player, who commands the allies.
    pub fn describe(&self) -> String {
        match (&self.goal, self.side) {
            (Goal::Innocents { count: 1 }, Side::Enemy) => "You sink an innocent vessel".into(),
            (Goal::Innocents { count }, Side::Enemy) => {
                format!("You sink {count} innocent vessels")
            }
            _ => self.goal.describe(),
        }
    }
}

impl Goal {
    fn describe(&self) -> String {
        match self {
            Goal::Destroy { share, group, only } => {
                let whom = whom(group, *only, "the opponent");
                match share {
                    0.995.. => format!("Put all of {whom} out of action"),
                    _ => format!("Put {:.0}% of {whom} out of action", share * 100.0),
                }
            }
            Goal::Hold {
                zone,
                minutes,
                only: Some(class),
            } => format!("Keep {} in {zone} for {minutes:.0} minutes", class.name(2)),
            Goal::Hold { zone, minutes, .. } => format!("Hold {zone} for {minutes:.0} minutes"),
            Goal::Reach {
                zone,
                share,
                group,
                only,
            } => {
                let whom = whom(group, *only, "the fleet");
                format!("Bring {:.0}% of {whom} to {zone}", share * 100.0)
            }
            Goal::Survive { minutes } => format!("Hold out for {minutes:.0} minutes"),
            Goal::Innocents { count: 1 } => "The opponent sinks an innocent vessel".into(),
            Goal::Innocents { count } => format!("The opponent sinks {count} innocent vessels"),
        }
    }
}

/// Whose ships a goal is about.
fn whom(group: &Option<String>, only: Option<ShipClass>, all: &str) -> String {
    match (group, only) {
        (Some(group), Some(class)) => format!("the {} of {group}", class.name(2)),
        (Some(group), None) => group.clone(),
        (None, Some(class)) => format!("the {}", class.name(2)),
        (None, None) => all.into(),
    }
}

/// What the scenario remembers about each ship from the start. Lost ships leave
/// their group, but still have to be counted.
struct Entry {
    side: Side,
    group: String,
    class: ShipClass,
    weight: f32,
}

/// A battle under way.
#[derive(Default)]
pub struct Scenario {
    pub battle: BattleDef,
    /// How far each goal has come, 0 to 1.
    pub progress: Vec<f32>,
    /// Seconds.
    pub time: f32,
    pub winner: Option<Side>,
    /// Neutral ships that each side sank, by `Side as usize`.
    innocents: [u32; 2],
    roster: Vec<Option<Entry>>,
}

impl Scenario {
    pub fn new(battle: BattleDef, fleet: &Fleet) -> Self {
        let roster = (0..fleet.ships.len()).map(|ship| {
            let group = &fleet.groups[fleet.group_of(ship)?];
            let hull = &fleet.ships[ship].hull;
            Some(Entry {
                side: group.side,
                group: group.name.clone(),
                class: hull.class,
                weight: match hull.dive {
                    // Much heavier than its worth in a battle, because most of
                    // it is ballast and pressure hull.
                    Some(_) => hull.displacement * 0.4,
                    None => hull.displacement,
                },
            })
        });
        Self {
            progress: vec![0.0; battle.goals.len()],
            roster: roster.collect(),
            battle,
            time: 0.0,
            winner: None,
            innocents: [0; 2],
        }
    }

    /// Take over changes to the rules or groups while the battle goes on.
    pub fn adopt(&mut self, battle: BattleDef, fleet: &Fleet) {
        let now = Self::new(battle, fleet);
        // Lost ships have no group any more, but are not forgotten.
        for (known, now) in self.roster.iter_mut().zip(now.roster) {
            if now.is_some() {
                *known = now;
            }
        }
        if self.battle != now.battle {
            self.battle = now.battle;
            self.progress = now.progress;
            self.winner = None;
        }
    }

    /// Share of a side's ships that a condition applies to, by weight.
    fn share(
        &self,
        side: Side,
        group: Option<&str>,
        only: Option<ShipClass>,
        applies: impl Fn(usize) -> bool,
    ) -> Option<f32> {
        let (mut total, mut part) = (0.0, 0.0);
        for (ship, entry) in self.roster.iter().enumerate() {
            let Some(entry) = entry else {
                continue;
            };
            if entry.side == side
                && group.is_none_or(|group| group == entry.group)
                && only.is_none_or(|class| class == entry.class)
            {
                total += entry.weight;
                part += if applies(ship) { entry.weight } else { 0.0 };
            }
        }
        (total > 0.0).then(|| part / total)
    }

    /// A side has sunk a neutral ship.
    pub fn blame(&mut self, side: Side) {
        self.innocents[side as usize] += 1;
    }

    /// Would the progress of this goal tell the player how many raiders there
    /// are among the fishing vessels?
    pub fn is_secret(&self, goal: &GoalDef) -> bool {
        let is_raider =
            |entry: &Entry| entry.side == Side::Enemy && entry.class == ShipClass::Fishing;
        goal.side == Side::Ally
            && matches!(goal.goal, Goal::Destroy { .. })
            && self.roster.iter().flatten().any(is_raider)
    }

    pub fn losses(&self, side: Side, fleet: &Fleet) -> f32 {
        let lost = |ship: usize| fleet.ships[ship].damage.is_out_of_action();
        self.share(side, None, None, lost).unwrap_or(0.0)
    }

    /// Returns the winner in the moment of victory.
    pub fn update(&mut self, dt: f32, fleet: &Fleet) -> Option<Side> {
        if self.winner.is_some() {
            return None;
        }
        self.time += dt;
        let inside = |zone: &Zone, ship: usize| {
            let ship = &fleet.ships[ship];
            let distance = ship.position.distance(zone.position.into());
            distance < zone.radius && !ship.damage.is_out_of_action()
        };
        for index in 0..self.battle.goals.len() {
            let GoalDef { side, goal } = &self.battle.goals[index];
            let progress = match goal {
                Goal::Destroy { share, group, only } => {
                    let lost = |ship: usize| fleet.ships[ship].damage.is_out_of_action();
                    let lost = self.share(side.other(), group.as_deref(), *only, lost);
                    lost.unwrap_or(0.0) / share.max(0.01)
                }
                Goal::Reach {
                    zone,
                    share,
                    group,
                    only,
                } => {
                    let arrived = self.battle.zone(zone).and_then(|zone| {
                        self.share(*side, group.as_deref(), *only, |ship| inside(zone, ship))
                    });
                    arrived.unwrap_or(0.0) / share.max(0.01)
                }
                Goal::Hold {
                    zone,
                    minutes,
                    only,
                } => {
                    let present = |side, only| {
                        self.battle.zone(zone).is_some_and(|zone| {
                            let in_zone = self.share(side, None, only, |ship| inside(zone, ship));
                            in_zone.is_some_and(|share| share > 0.0)
                        })
                    };
                    let held = present(*side, *only) && !present(side.other(), None);
                    let step = if held {
                        dt / (minutes * 60.0).max(1.0)
                    } else {
                        0.0
                    };
                    self.progress[index] + step
                }
                Goal::Survive { minutes } => self.time / (minutes * 60.0).max(1.0),
                Goal::Innocents { count } => {
                    let sunk = self.innocents[side.other() as usize];
                    sunk as f32 / *count.max(&1) as f32
                }
            };
            self.progress[index] = progress.clamp(0.0, 1.0);
            // A hair less than 1, because the steps never add up exactly.
            if progress >= 0.9999 {
                self.winner = Some(*side);
                return self.winner;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::tests::duel;

    #[test]
    fn a_zone_only_counts_while_uncontested() {
        let mut fleet = duel(10_000.0);
        let place = fleet.ships[0].position;
        let mut scenario = Scenario::new(Mode::Assault.battle(place), &fleet);
        (0..600).for_each(|_| _ = scenario.update(1.0, &fleet));
        assert!((scenario.progress[0] - 0.5).abs() < 0.01);
        fleet.ships[1].position = place;
        (0..600).for_each(|_| _ = scenario.update(1.0, &fleet));
        assert!((scenario.progress[0] - 0.5).abs() < 0.01);
        assert_eq!(scenario.winner, None);
        fleet.ships[1].damage.hull = 0.1;
        let winner = (0..602).find_map(|_| scenario.update(1.0, &fleet));
        assert_eq!(winner, Some(Side::Ally));
    }

    #[test]
    fn every_mode_can_be_won_and_saved() {
        for mode in Mode::ALL {
            let battle = mode.battle(Vec2::ZERO);
            for goal in &battle.goals {
                assert!(!goal.describe().is_empty());
            }
            assert!(battle.goals.iter().any(|goal| goal.side == Side::Ally));
            assert!(battle.goals.iter().any(|goal| goal.side == Side::Enemy));
            let json = serde_json::to_string(&battle).unwrap();
            assert_eq!(serde_json::from_str::<BattleDef>(&json).unwrap(), battle);
        }
    }

    #[test]
    fn time_decides_for_the_defender() {
        let fleet = duel(40_000.0);
        let zone = Vec2::new(90_000.0, 0.0);
        let mut scenario = Scenario::new(Mode::Defence.battle(zone), &fleet);
        let winner = (0..180 * 60 + 2).find_map(|_| scenario.update(1.0, &fleet));
        assert_eq!(winner, Some(Side::Ally));
    }
}
