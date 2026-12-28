//! Orders for naval groups. They are written as plain text, both in level files
//! and in the developer menu: "move 1 km west", "speed 20 knots", "stop".
//!
//! To add a kind of order, such as launching aircraft:
//! 1. add it to `Order`, and to `Display` and `FromStr` below;
//! 2. say who carries it out in `Order::department`;
//! 3. say what it does in `Fleet::begin`, and when it is finished in
//!    `Fleet::is_finished`.
//!
//! It can then be typed, queued and saved. For a button of its own, add that to
//! `Command::new_order`; `Fleet::cancel` breaks it off.

use std::{fmt, str::FromStr};

use anyhow::{Context, bail, ensure};
use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::data::limits;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Order {
    /// Metres in the direction of a compass heading, from where the group is.
    MoveBy {
        distance: f32,
        heading: f32,
    },
    /// Metres `[east, south]` on the map.
    MoveTo {
        position: [f32; 2],
    },
    /// Knots.
    SetSpeed {
        knots: f32,
    },
    Stop,
    /// Ask for permission to fire at a contact, by its number.
    Attack {
        contact: u32,
    },
    CeaseFire,
    Radar {
        mode: RadarMode,
    },
    /// Stay around another group, by its index.
    Escort {
        group: usize,
    },
    /// Hang chaff between the group and the enemy.
    ChaffScreen,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RadarMode {
    /// Sees the enemy, but can be heard from far away.
    #[default]
    Active,
    /// Only listens.
    Passive,
}

/// Who carries out an order. Each department works through its own orders, so a
/// group can do one thing while its ships are still on their way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Department {
    Helm,
    Weapons,
    Sensors,
}

pub const EXAMPLES: &str = "move 1 km west, move 500 m 045, move to 900 -1500, speed 20 knots, stop, attack contact 1, cease fire, radar passive, escort group 2, chaff screen";

const DIRECTIONS: [(&str, &str); 8] = [
    ("north", "n"),
    ("north-east", "ne"),
    ("east", "e"),
    ("south-east", "se"),
    ("south", "s"),
    ("south-west", "sw"),
    ("west", "w"),
    ("north-west", "nw"),
];

impl Order {
    pub fn department(&self) -> Department {
        match self {
            Order::MoveBy { .. }
            | Order::MoveTo { .. }
            | Order::SetSpeed { .. }
            | Order::Stop
            | Order::Escort { .. } => Department::Helm,
            Order::Attack { .. } | Order::CeaseFire | Order::ChaffScreen => Department::Weapons,
            Order::Radar { .. } => Department::Sensors,
        }
    }

    /// Done as soon as it is given.
    pub fn is_instant(&self) -> bool {
        matches!(
            self,
            Order::SetSpeed { .. } | Order::CeaseFire | Order::Radar { .. } | Order::ChaffScreen
        )
    }
}

/// The unit vector of a compass heading in degrees.
pub fn direction(heading: f32) -> Vec2 {
    let heading = heading.to_radians();
    Vec2::new(heading.sin(), -heading.cos())
}

impl fmt::Display for Order {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Order::MoveBy { distance, heading } => {
                let named = DIRECTIONS
                    .iter()
                    .enumerate()
                    .find(|(i, _)| *i as f32 * 45.0 == *heading);
                write!(f, "move {} km ", distance / 1000.0)?;
                match named {
                    Some((_, (name, _))) => write!(f, "{name}"),
                    None => write!(f, "{heading}"),
                }
            }
            Order::MoveTo {
                position: [east, south],
            } => write!(f, "move to {east} {south}"),
            Order::SetSpeed { knots } => write!(f, "speed {knots} knots"),
            Order::Stop => write!(f, "stop"),
            Order::Attack { contact } => write!(f, "attack contact {contact}"),
            Order::CeaseFire => write!(f, "cease fire"),
            Order::Radar { mode } => match mode {
                RadarMode::Active => write!(f, "radar active"),
                RadarMode::Passive => write!(f, "radar passive"),
            },
            Order::Escort { group } => write!(f, "escort group {}", group + 1),
            Order::ChaffScreen => write!(f, "chaff screen"),
        }
    }
}

impl FromStr for Order {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        let words = split_words(text);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["stop" | "halt" | "hold"] => Ok(Order::Stop),
            ["cease" | "hold", "fire"] => Ok(Order::CeaseFire),
            ["attack" | "engage", number] | ["attack" | "engage", "contact", number] => {
                let contact = number
                    .parse()
                    .ok()
                    .with_context(|| format!("'{number}' is not the number of a contact"))?;
                Ok(Order::Attack { contact })
            }
            ["radar", "active" | "on"] => Ok(Order::Radar {
                mode: RadarMode::Active,
            }),
            ["radar", "passive" | "off" | "silent"] | ["go", "silent"] => Ok(Order::Radar {
                mode: RadarMode::Passive,
            }),
            ["escort" | "protect", number] | ["escort" | "protect", "group", number] => {
                let number: usize = number.parse().unwrap_or(0);
                ensure!(
                    (1..=limits::GROUPS).contains(&number),
                    "say which group by its number: escort group 2"
                );
                Ok(Order::Escort { group: number - 1 })
            }
            ["chaff"] | ["chaff" | "lay" | "fire", "screen" | "rockets"] => Ok(Order::ChaffScreen),
            ["speed", knots] | ["speed", knots, "knots" | "knot" | "kn"] => {
                let knots = number(knots)?;
                ensure!(
                    (1.0..=100.0).contains(&knots),
                    "speed must be from 1 to 100 knots"
                );
                Ok(Order::SetSpeed { knots })
            }
            ["move" | "go" | "sail", "to", east, south] => {
                let position = [number(east)?, number(south)?];
                ensure!(
                    position.iter().all(|p| p.abs() <= limits::POSITION),
                    "that is more than {} km from the centre of the map",
                    limits::POSITION / 1000.0
                );
                Ok(Order::MoveTo { position })
            }
            ["move" | "go" | "sail", distance, unit, heading @ ..] if !heading.is_empty() => {
                let unit = match *unit {
                    "m" | "metre" | "metres" | "meter" | "meters" => 1.0,
                    "km" | "kilometre" | "kilometres" | "kilometer" | "kilometers" => 1000.0,
                    "nm" | "nmi" | "mile" | "miles" => 1852.0,
                    other => bail!("unknown unit '{other}': use m, km or nm"),
                };
                let distance = number(distance)? * unit;
                ensure!(
                    distance > 0.0 && distance <= limits::POSITION * 2.0,
                    "distance must be from 0 to {} km",
                    limits::POSITION * 2.0 / 1000.0
                );
                Ok(Order::MoveBy {
                    distance,
                    heading: parse_heading(heading)?,
                })
            }
            _ => bail!("I don't understand '{}'. Try: {EXAMPLES}", text.trim()),
        }
    }
}

impl TryFrom<String> for Order {
    type Error = anyhow::Error;

    fn try_from(text: String) -> anyhow::Result<Self> {
        text.parse()
    }
}

impl From<Order> for String {
    fn from(order: Order) -> Self {
        order.to_string()
    }
}

/// Lower case, with "1km" taken as "1 km".
fn split_words(text: &str) -> Vec<String> {
    let mut spaced = String::new();
    let mut after_digit = false;
    for c in text.to_lowercase().chars() {
        if after_digit && c.is_alphabetic() {
            spaced.push(' ');
        }
        after_digit = c.is_ascii_digit();
        spaced.push(if c == ',' { ' ' } else { c });
    }
    spaced.split_whitespace().map(str::to_string).collect()
}

fn number(word: &str) -> anyhow::Result<f32> {
    let value: f32 = word
        .parse()
        .ok()
        .with_context(|| format!("'{word}' is not a number"))?;
    ensure!(value.is_finite(), "'{word}' is not a usable number");
    Ok(value)
}

/// "west", "north east", "NE", "heading 270" or "270 degrees".
fn parse_heading(words: &[&str]) -> anyhow::Result<f32> {
    let words: Vec<&str> = words
        .iter()
        .copied()
        .filter(|w| !matches!(*w, "heading" | "bearing" | "degrees" | "deg" | "to" | "the"))
        .collect();
    let joined = words.concat().replace('-', "");
    let named = DIRECTIONS
        .iter()
        .position(|(name, short)| name.replace('-', "") == joined || *short == joined);
    if let Some(index) = named {
        return Ok(index as f32 * 45.0);
    }
    let [word] = words.as_slice() else {
        bail!("'{}' is not a direction", words.join(" "));
    };
    let degrees = number(word).with_context(|| format!("'{word}' is not a direction"))?;
    Ok(degrees.rem_euclid(360.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Order {
        text.parse().unwrap()
    }

    #[test]
    fn orders_can_be_phrased_in_different_ways() {
        let west = Order::MoveBy {
            distance: 1000.0,
            heading: 270.0,
        };
        for text in [
            "move 1km west",
            "Move 1 km W",
            "sail 1000 m heading 270",
            "go 1000m to the west",
        ] {
            assert_eq!(parse(text), west, "{text}");
        }
        assert_eq!(
            parse("move 2 km north east"),
            parse("move 2000 metres 45 degrees")
        );
        let position = [900.0, -1500.0];
        assert_eq!(parse("move to 900, -1500"), Order::MoveTo { position });
        assert_eq!(parse("speed 20kn"), Order::SetSpeed { knots: 20.0 });
    }

    #[test]
    fn orders_survive_being_saved() {
        for text in [
            "move 1.5 km south-west",
            "move 3 km 33",
            "move to -20 7000.5",
            "speed 12 knots",
            "stop",
            "attack contact 12",
            "cease fire",
            "radar active",
            "radar passive",
            "escort group 3",
            "chaff screen",
        ] {
            let json = serde_json::to_string(&parse(text)).unwrap();
            assert_eq!(json, format!("\"{text}\""));
            assert_eq!(serde_json::from_str::<Order>(&json).unwrap(), parse(text));
        }
    }

    #[test]
    fn nonsense_is_refused() {
        for text in [
            "",
            "move",
            "move west",
            "move 1 km",
            "move 1 parsec west",
            "move 1 km sideways",
            "move NaN km west",
            "move -1 km west",
            "move to 1e9 0",
            "speed inf",
            "launch missiles",
            "attack everyone",
            "escort group 0",
            "escort everyone",
        ] {
            assert!(text.parse::<Order>().is_err(), "{text}");
        }
    }
}
