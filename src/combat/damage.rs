//! What hits do to a ship. There are no health points to grind down: water,
//! fire and broken equipment take a ship out of the fight, often long before it
//! sinks.

use crate::combat::random::Random;
use crate::combat::weapons::Mount;

/// The warhead and ship that all others are compared to: a Harpoon hitting a
/// destroyer.
const USUAL_WARHEAD: f32 = 221.0;
const USUAL_DISPLACEMENT: f32 = 9000.0;
/// Seconds the crew takes to close most of a leak.
const LEAK_TIME: f32 = 400.0;
/// Share of the ship pumped dry each second.
const PUMPS: f32 = 0.0002;
/// Metres around a hit within which equipment may break.
const BLAST: f32 = 25.0;
/// Seconds from giving up to disappearing.
pub const SINKING_TIME: f32 = 90.0;

#[derive(Clone, Copy, Debug)]
pub struct Damage {
    /// Strength of the structure, 1 to 0.
    pub hull: f32,
    /// Share of the ship that is under water. It sinks at 1.
    pub flooding: f32,
    /// Flooding per second.
    leak: f32,
    /// 0 to 1.
    pub fire: f32,
    /// Share of engine power that is left.
    pub propulsion: f32,
    pub radar_works: bool,
    /// Radians that the ship leans, because water collects on one side.
    pub list: f32,
    /// Seconds since the ship started to go down.
    pub sinking: Option<f32>,
    /// Boarded by raiders.
    pub captured: bool,
}

/// Something that struck a ship.
pub struct Hit {
    pub warhead: f32,
    pub below_water: bool,
    /// Metres from the middle, positive towards the bow and starboard.
    pub along: f32,
    pub across: f32,
}

impl Default for Damage {
    fn default() -> Self {
        Self {
            hull: 1.0,
            flooding: 0.0,
            leak: 0.0,
            fire: 0.0,
            propulsion: 1.0,
            radar_works: true,
            list: 0.0,
            sinking: None,
            captured: false,
        }
    }
}

impl Damage {
    pub fn hit(&mut self, hit: &Hit, displacement: f32, mounts: &mut [Mount], random: &mut Random) {
        // Twice the explosive does less than twice the damage.
        let severity = (hit.warhead / USUAL_WARHEAD).powf(0.6)
            * (USUAL_DISPLACEMENT / displacement.max(100.0)).powf(0.7);
        let severity = severity.min(3.0);
        self.hull -= severity * random.range(0.2, 0.36);
        if hit.below_water {
            self.flooding += severity * random.range(0.15, 0.4);
            self.leak += severity * random.range(0.002, 0.005);
            self.propulsion -= severity * random.range(0.0, 1.5);
        } else {
            self.leak += severity * random.range(0.0, 0.0009);
            self.fire += severity * random.range(0.15, 0.45);
            self.propulsion -= severity * random.range(-0.2, 0.5).max(0.0);
        }
        self.fire = self.fire.min(1.0);
        self.propulsion = self.propulsion.max(0.0);
        self.list += severity * hit.across.signum() * random.range(0.0, 0.07);
        self.list = self.list.clamp(-0.3, 0.3);
        if random.chance(severity * 0.3) {
            self.radar_works = false;
        }
        for mount in mounts {
            let near = (mount.position.z - hit.along).abs() < BLAST;
            if near && random.chance(severity * 0.6) {
                mount.working = false;
            }
        }
    }

    /// Returns true in the moment that the ship is lost.
    pub fn update(&mut self, dt: f32) -> bool {
        if let Some(time) = &mut self.sinking {
            *time += dt;
            return false;
        }
        self.flooding = (self.flooding + (self.leak - PUMPS) * dt).max(0.0);
        self.leak *= (-dt / LEAK_TIME).exp();
        // Large fires spread, small ones are put out.
        self.fire = (self.fire + (self.fire - 0.55) * 0.0012 * dt).clamp(0.0, 1.0);
        self.hull -= self.fire * 0.0004 * dt;
        if self.flooding >= 1.0 || self.hull <= 0.0 {
            self.sinking = Some(0.0);
            self.propulsion = 0.0;
            return true;
        }
        false
    }

    pub fn is_lost(&self) -> bool {
        self.sinking.is_some()
    }

    /// Still afloat, but no longer of any use in a fight.
    pub fn is_out_of_action(&self) -> bool {
        self.is_lost() || self.captured || self.hull < 0.35 || self.flooding > 0.7
    }

    /// For the crew's report.
    pub fn describe(&self) -> String {
        if self.is_lost() {
            return "Sinking".into();
        }
        let mut parts = Vec::new();
        if self.captured {
            parts.push("captured by raiders".to_string());
        } else if self.is_out_of_action() {
            parts.push("out of action".to_string());
        }
        if self.fire > 0.05 {
            parts.push("on fire".into());
        }
        if self.flooding > 0.05 {
            parts.push(format!("{:.0}% flooded", self.flooding * 100.0));
        }
        if self.propulsion < 0.95 {
            parts.push(format!("engines {:.0}%", self.propulsion * 100.0));
        }
        if !self.radar_works {
            parts.push("radar destroyed".into());
        }
        if parts.is_empty() {
            let light = self.hull < 0.98;
            return if light { "Light damage" } else { "No damage" }.into();
        }
        let text = parts.join(", ");
        text[..1].to_uppercase() + &text[1..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many hits it takes to sink a ship, on average.
    fn hits_to_sink(warhead: f32, below_water: bool, displacement: f32) -> f32 {
        let mut random = Random::new(7);
        let mut total = 0;
        for _ in 0..200 {
            let mut damage = Damage::default();
            while !damage.is_lost() {
                let hit = Hit {
                    warhead,
                    below_water,
                    along: 0.0,
                    across: 1.0,
                };
                damage.hit(&hit, displacement, &mut [], &mut random);
                (0..600).for_each(|_| _ = damage.update(1.0));
                total += 1;
            }
        }
        total as f32 / 200.0
    }

    #[test]
    fn hits_matter_as_much_as_they_should() {
        let harpoon = hits_to_sink(221.0, false, 9000.0);
        assert!((2.0..5.0).contains(&harpoon), "{harpoon}");
        assert!(hits_to_sink(3.4, false, 9000.0) > 15.0);
        assert!(hits_to_sink(221.0, false, 90_000.0) > harpoon * 2.0);
        assert!(hits_to_sink(44.0, true, 9000.0) < 4.0);
    }

    #[test]
    fn a_small_fire_goes_out() {
        let mut damage = Damage {
            fire: 0.3,
            ..Damage::default()
        };
        (0..1800).for_each(|_| _ = damage.update(1.0));
        assert_eq!(damage.fire, 0.0);
        assert!(!damage.is_out_of_action());
    }
}
