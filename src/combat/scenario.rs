//! The rules of a battle. A game mode is only a combination of goals, so new
//! ones need no code: see `Mode::battle` for the ones that come with the game.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::data::{Level, Side};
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
    /// group, only its ships count.
    Destroy {
        share: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    /// Be the only side in a zone for this long in total.
    Hold { zone: String, minutes: f32 },
    /// Bring this share of the ships into a zone.
    Reach {
        zone: String,
        share: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    /// Not have lost after this long.
    Survive { minutes: f32 },
}

/// The game modes to choose from in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    FleetAction,
    Assault,
    Defence,
    Breakout,
    Convoy,
    StraitControl,
}

impl Mode {
    pub const ALL: [Self; 6] = [
        Self::FleetAction,
        Self::Assault,
        Self::Defence,
        Self::Breakout,
        Self::Convoy,
        Self::StraitControl,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::FleetAction => "Fleet action",
            Self::Assault => "Assault",
            Self::Defence => "Defence",
            Self::Breakout => "Breakout",
            Self::Convoy => "Convoy",
            Self::StraitControl => "Strait control",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Self::FleetAction => "Find the enemy strike group and break it.",
            Self::Assault => "Secure the landing zone against its defenders.",
            Self::Defence => "Keep the enemy from securing the landing zone.",
            Self::Breakout => "Get your ships past the blockade to the exit.",
            Self::Convoy => "Bring the ships of the group 'Convoy' to the exit.",
            Self::StraitControl => "Hold the strait for longer than the enemy.",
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
        let destroy = |side, share| goal(side, Goal::Destroy { share, group: None });
        let hold = |side, zone: &str, minutes| {
            let zone = zone.into();
            goal(side, Goal::Hold { zone, minutes })
        };
        let reach = |share, group: Option<&str>| {
            let goal = Goal::Reach {
                zone: "Exit".into(),
                share,
                group: group.map(Into::into),
            };
            GoalDef { side: Ally, goal }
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
                let goals = vec![reach(0.5, None), destroy(Enemy, 0.6), survive(Enemy, 240.0)];
                (vec![zone("Exit", 3000.0)], goals)
            }
            Self::Convoy => {
                let goal = Goal::Destroy {
                    share: 0.5,
                    group: Some("Convoy".into()),
                };
                let goals = vec![
                    reach(0.5, Some("Convoy")),
                    GoalDef { side: Enemy, goal },
                    survive(Enemy, 240.0),
                ];
                (vec![zone("Exit", 3000.0)], goals)
            }
            Self::StraitControl => {
                let goals = vec![hold(Ally, "Strait", 45.0), hold(Enemy, "Strait", 45.0)];
                (vec![zone("Strait", 4000.0)], goals)
            }
        };
        BattleDef {
            briefing: self.describe().into(),
            zones,
            goals,
        }
    }
}

impl BattleDef {
    pub fn zone(&self, name: &str) -> Option<&Zone> {
        self.zones.iter().find(|zone| zone.name == name)
    }

    /// What is wrong with it, for the menu.
    pub fn problems(&self, level: &Level) -> Vec<String> {
        let mut problems = Vec::new();
        for goal in &self.goals {
            let (zone, group) = match &goal.goal {
                Goal::Destroy { group, .. } => (None, group.as_ref()),
                Goal::Hold { zone, .. } => (Some(zone), None),
                Goal::Reach { zone, group, .. } => (Some(zone), group.as_ref()),
                Goal::Survive { .. } => (None, None),
            };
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

impl Goal {
    pub fn describe(&self) -> String {
        match self {
            Goal::Destroy { share, group } => {
                let whom = group.as_deref().unwrap_or("the opponent");
                format!("Put {:.0}% of {whom} out of action", share * 100.0)
            }
            Goal::Hold { zone, minutes } => format!("Hold {zone} for {minutes:.0} minutes"),
            Goal::Reach { zone, share, group } => {
                let whom = group.as_deref().unwrap_or("the fleet");
                format!("Bring {:.0}% of {whom} to {zone}", share * 100.0)
            }
            Goal::Survive { minutes } => format!("Hold out for {minutes:.0} minutes"),
        }
    }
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
    /// Which ships belonged to a side and group at the start, and what they
    /// weigh. Lost ships leave their group, but still have to be counted.
    roster: Vec<Option<(Side, String, f32)>>,
}

impl Scenario {
    pub fn new(battle: BattleDef, fleet: &Fleet) -> Self {
        let roster = (0..fleet.ships.len()).map(|ship| {
            let group = &fleet.groups[fleet.group_of(ship)?];
            let weight = fleet.ships[ship].hull.displacement;
            Some((group.side, group.name.clone(), weight))
        });
        Self {
            progress: vec![0.0; battle.goals.len()],
            roster: roster.collect(),
            battle,
            time: 0.0,
            winner: None,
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
        applies: impl Fn(usize) -> bool,
    ) -> Option<f32> {
        let (mut total, mut part) = (0.0, 0.0);
        for (ship, entry) in self.roster.iter().enumerate() {
            let Some((of_side, of_group, weight)) = entry else {
                continue;
            };
            if *of_side == side && group.is_none_or(|group| group == of_group) {
                total += weight;
                part += if applies(ship) { *weight } else { 0.0 };
            }
        }
        (total > 0.0).then(|| part / total)
    }

    pub fn losses(&self, side: Side, fleet: &Fleet) -> f32 {
        let lost = |ship: usize| fleet.ships[ship].damage.is_out_of_action();
        self.share(side, None, lost).unwrap_or(0.0)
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
                Goal::Destroy { share, group } => {
                    let lost = |ship: usize| fleet.ships[ship].damage.is_out_of_action();
                    let lost = self.share(side.other(), group.as_deref(), lost);
                    lost.unwrap_or(0.0) / share.max(0.01)
                }
                Goal::Reach { zone, share, group } => {
                    let arrived = self.battle.zone(zone).and_then(|zone| {
                        self.share(*side, group.as_deref(), |ship| inside(zone, ship))
                    });
                    arrived.unwrap_or(0.0) / share.max(0.01)
                }
                Goal::Hold { zone, minutes } => {
                    let present = |side| {
                        self.battle.zone(zone).is_some_and(|zone| {
                            let in_zone = self.share(side, None, |ship| inside(zone, ship));
                            in_zone.is_some_and(|share| share > 0.0)
                        })
                    };
                    let held = present(*side) && !present(side.other());
                    let step = if held {
                        dt / (minutes * 60.0).max(1.0)
                    } else {
                        0.0
                    };
                    self.progress[index] + step
                }
                Goal::Survive { minutes } => self.time / (minutes * 60.0).max(1.0),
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
                assert!(!goal.goal.describe().is_empty());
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
