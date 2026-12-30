//! How aircraft save themselves from missiles: with chaff and flares, which need
//! no permission, and with a sharp turn at the last moment. How they fly
//! meanwhile is up to `helicopters.rs` and `planes.rs`.

use std::rc::Rc;

use glam::{Vec2, Vec3};

use crate::combat::projectiles::{Projectile, Projectiles, Target};
use crate::combat::random::Random;
use crate::combat::weapons::{Airframe, Munition, Seeker};
use crate::effects::Effects;

/// Metres at which a crew is warned of a missile that comes at it.
const MISSILE_WARNING: f32 = 12_000.0;
/// Seconds that it goes on dodging when no missile is left.
const CALM_DOWN: f32 = 3.0;
/// Seconds before a missile arrives at which the last turn has to come.
const LAST_TURN: f32 = 2.5;
/// Rounds of chaff and of flares that are released at once, and seconds until
/// the next.
const DECOYS: u32 = 2;
const NEXT_DECOYS: f32 = 3.0;
/// They are smaller than those of ships, so they work this much worse.
const DECOY_SIZE: f32 = 0.6;

/// Where an aircraft is, for those who shoot at it.
pub struct Prey {
    /// Its number among the projectiles.
    pub flight: Option<u32>,
    pub position: Vec3,
    pub velocity: Vec3,
    /// The chance that a missile can't follow its last turn.
    pub dodge: f32,
}

pub struct Evasion {
    /// Chaff and flares.
    pub decoys: Vec<(Rc<Munition>, u32)>,
    /// Seconds that it goes on dodging, and where the missile came from.
    left: f32,
    pub threat: Vec2,
    next_decoys: f32,
    /// The missiles that it has tried to outturn, by their ids.
    dodged: Vec<u32>,
}

impl Evasion {
    pub fn new(airframe: &Airframe) -> Self {
        Self {
            decoys: airframe.decoys.clone(),
            left: 0.0,
            threat: Vec2::ZERO,
            next_decoys: 0.0,
            dodged: Vec::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.left > 0.0
    }

    /// Look for missiles that come at it, and release decoys once they are close.
    /// Returns whether there are any.
    pub fn watch(
        &mut self,
        dt: f32,
        prey: &Prey,
        projectiles: &mut Projectiles,
        effects: &mut Effects,
        random: &mut Random,
    ) -> bool {
        self.left -= dt;
        self.next_decoys -= dt;
        let here = prey.position;
        let chasing = projectiles.flying.iter_mut();
        let mut chasing: Vec<_> = chasing
            .filter(|missile| is_chased(prey.flight, here, missile))
            .collect();
        let distance = |missile: &Projectile| missile.position.distance(here);
        chasing.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        let Some(nearest) = chasing.first() else {
            self.dodged.clear();
            return false;
        };
        self.threat = nearest.flat();
        self.left = CALM_DOWN;
        for missile in &mut chasing {
            let time = distance(missile) / missile.munition.speed;
            if time < LAST_TURN && !self.dodged.contains(&missile.id) {
                self.dodged.push(missile.id);
                if random.chance(prey.dodge) {
                    missile.spoil();
                }
            }
        }

        if self.next_decoys > 0.0 {
            return true;
        }
        // The range of the decoys says how close a missile has to be.
        let nearest = distance(chasing[0]);
        let mut range = 0.0_f32;
        let mut release = |seeker: Seeker| {
            let mut decoys = self.decoys.iter_mut();
            let found = decoys.find(|(decoy, count)| {
                decoy.seeker == seeker && *count > 0 && nearest < decoy.range
            });
            found.map_or(0.0, |(decoy, count)| {
                *count = count.saturating_sub(DECOYS);
                range = range.max(decoy.range);
                decoy.hit_chance * DECOY_SIZE
            })
        };
        let (chaff, flares) = (release(Seeker::Radar), release(Seeker::Infrared));
        if chaff == 0.0 && flares == 0.0 {
            return true;
        }
        self.next_decoys = NEXT_DECOYS;
        // They stay behind while the aircraft flies on.
        let bloom = here - prey.velocity * 0.4 + Vec3::Y * 2.0;
        effects.aircraft_decoys(bloom, prey.velocity, chaff > 0.0, flares > 0.0);
        for missile in chasing {
            let chance = match missile.munition.seeker {
                Seeker::Radar => chaff,
                Seeker::Infrared => flares,
                Seeker::Both => chaff * flares,
                Seeker::Sound => 0.0,
            };
            if distance(missile) < range && random.chance(chance) {
                missile.distract(bloom);
            }
        }
        true
    }
}

/// Is this a missile that comes at the aircraft with this number, and close
/// enough to be noticed?
pub fn is_chased(flight: Option<u32>, position: Vec3, missile: &Projectile) -> bool {
    flight.is_some()
        && matches!(missile.target, Target::Missile(id) if Some(id) == flight)
        && missile.position.distance(position) < MISSILE_WARNING
}
