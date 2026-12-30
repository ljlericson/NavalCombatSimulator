//! What can be heard under water. Loud ships are heard from far away, and
//! listening is hard for a ship that is loud itself. That is what makes
//! submarines dangerous: they are quiet as long as they are slow.

use crate::fleet::Fleet;
use crate::ship::{KNOT, Ship};

/// Metres per second at which a warship makes the usual noise.
const USUAL_SPEED: f32 = 15.0 * KNOT;
/// Share of the usual noise that a ship makes when it lies still.
const MACHINERY: f32 = 0.4;
/// The cold water below this depth bends sound away from what is above it.
const LAYER: f32 = 60.0;
/// Share of the range that is left through the layer.
const THROUGH_LAYER: f32 = 0.5;
/// Nothing is heard from further away than this, however loud it is.
const FURTHEST: f32 = 40_000.0;
/// The same for buoys, which are small.
const FURTHEST_BUOY: f32 = 14_000.0;
/// Extra noise of active sonar. It tells everybody where it comes from.
const PING: f32 = 4.0;
/// How much of the towed sonar has to be out before it is of any use.
const READY: f32 = 0.95;

/// What a ship hears of another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// Its engines, from this direction.
    Noise,
    /// The echo of active sonar, which tells the distance too.
    Echo,
}

/// How loud a ship is, compared to a warship at 15 knots.
pub fn noise(fleet: &Fleet, ship: usize) -> f32 {
    let ping = if fleet.sonar_on(ship) { PING } else { 0.0 };
    let ship = &fleet.ships[ship];
    let pace = ship.speed / USUAL_SPEED;
    ship.hull.noise * (MACHINERY + (1.0 - MACHINERY) * pace * pace) + ship.uproar + ping
}

/// Is the towed sonar out and working?
pub fn is_towing(ship: &Ship) -> bool {
    ship.equipment.towed_sonar.is_some() && ship.tow > READY
}

/// Share of its range that is left when the ship itself moves. The towed sonar
/// is far away from the noise of the engines.
fn attention(ship: &Ship, towed: bool) -> f32 {
    let knots = ship.speed / KNOT;
    let calm = if towed { 1.3 } else { 1.1 };
    (calm - knots / 25.0).clamp(0.1, 1.0)
}

/// Share of the range that is left between these two.
fn passage(from: &Ship, to: &Ship) -> f32 {
    let below = |ship: &Ship| ship.depth > LAYER;
    if below(from) == below(to) {
        1.0
    } else {
        THROUGH_LAYER
    }
}

/// How far away the listener can be to hear something as loud as this. `source`
/// says how deep it is.
pub fn hearing_range(listener: &Ship, source: &Ship, noise: f32) -> f32 {
    let hull = listener.equipment.sonar.as_ref();
    let hull = hull.map_or(0.0, |sonar| {
        sonar.range * attention(listener, false) * passage(listener, source)
    });
    // It hangs below the layer or above it, wherever it hears more.
    let towed = listener.equipment.towed_sonar.as_ref();
    let towed = towed.filter(|_| is_towing(listener));
    let towed = towed.map_or(0.0, |sonar| sonar.range * attention(listener, true));
    (hull.max(towed) * noise).min(FURTHEST)
}

/// From how far away a ship hears a warship at 15 knots that is no deeper than
/// itself. 0 if it can't hear any.
pub fn reach(ship: &Ship) -> f32 {
    hearing_range(ship, ship, 1.0)
}

/// How far away a buoy that hears usual noise from `range` hears a ship. It hangs
/// below the layer or above it, wherever it hears more.
pub fn buoy_range(fleet: &Fleet, target: usize, range: f32) -> f32 {
    (range * noise(fleet, target)).min(FURTHEST_BUOY)
}

/// What one ship hears of another right now, if anything.
pub fn listen(fleet: &Fleet, listener: usize, target: usize) -> Option<Heard> {
    let (from, to) = (&fleet.ships[listener], &fleet.ships[target]);
    let distance = from.position.distance(to.position);
    if distance > FURTHEST {
        return None;
    }
    if fleet.sonar_on(listener) {
        let sonar = from.equipment.sonar.as_ref()?;
        // The echo is heard by the towed sonar as well, which hangs deep enough.
        let passage = if is_towing(from) {
            1.0
        } else {
            passage(from, to)
        };
        if distance < sonar.active_range * attention(from, false) * passage {
            return Some(Heard::Echo);
        }
    }
    let range = hearing_range(from, to, noise(fleet, target));
    (distance < range).then_some(Heard::Noise)
}

/// Metres from which a crew notices a torpedo. They are loud.
pub fn torpedo_range(ship: &Ship) -> f32 {
    match &ship.equipment.sonar {
        _ if is_towing(ship) => 14_000.0,
        Some(_) => 8000.0,
        None => 5000.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::tests::hunt;

    /// The furthest that a destroyer hears a submarine from, in kilometres.
    fn reach(towed: bool, knots: f32) -> f32 {
        let mut fleet = hunt(1000.0);
        fleet.ships[0].tow = f32::from(towed);
        fleet.ships[0].speed = 10.0 * KNOT;
        fleet.ships[1].speed = knots * KNOT;
        hearing_range(&fleet.ships[0], &fleet.ships[1], noise(&fleet, 1)) / 1000.0
    }

    #[test]
    fn slow_submarines_are_hard_to_find_without_a_towed_sonar() {
        assert!(reach(false, 5.0) < 3.0, "{}", reach(false, 5.0));
        assert!(reach(true, 5.0) > 6.0, "{}", reach(true, 5.0));
        assert!(reach(true, 20.0) > reach(true, 5.0) * 2.0);
    }

    #[test]
    fn a_submarine_hears_the_destroyer_first() {
        let mut fleet = hunt(18_000.0);
        for ship in &mut fleet.ships {
            ship.speed = 10.0 * KNOT;
        }
        assert_eq!(listen(&fleet, 0, 1), None);
        fleet.ships[0].speed = 20.0 * KNOT;
        fleet.ships[1].speed = 5.0 * KNOT;
        assert_eq!(listen(&fleet, 1, 0), Some(Heard::Noise));
        // Launching something gives it away.
        fleet.ships[1].uproar = 4.0;
        fleet.ships[0].speed = 5.0 * KNOT;
        assert_eq!(listen(&fleet, 0, 1), Some(Heard::Noise));
    }
}
