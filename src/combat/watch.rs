//! What ships do without being told. Groups that the player set to automatic
//! shoot down missiles without asking, run from torpedoes, and look for targets.
//! They still ask before they fire at anybody. The enemy's groups run from
//! torpedoes too; everything else is up to `commander.rs`.

use glam::Vec2;

use crate::combat::fire_control::{self, FireControl, Purpose};
use crate::combat::helicopters;
use crate::combat::projectiles::{Projectile, Projectiles, Target};
use crate::combat::sensors::{self, Contact, Picture};
use crate::combat::weapons::Role;
use crate::data::Side;
use crate::fleet::{Fleet, When};
use crate::orders::Order;

/// Metres at which ships run from a torpedo, and at which they feel safe again.
const RUN: f32 = 9000.0;
const SAFE: f32 = 11_000.0;
/// Seconds between looks for targets.
const LOOK: f32 = 4.0;
/// Seconds until the same contact is proposed again, whatever the answer was.
const PATIENCE: f32 = 420.0;
/// Contacts that weren't seen for this many seconds are no targets.
const FRESH: f32 = 30.0;
/// Share of the range of a torpedo within which it is worth proposing.
const TORPEDO_REACH: f32 = 0.45;

#[derive(Default)]
pub struct Watch {
    time: f32,
    next_look: f32,
    /// Contacts that were proposed to the player, and when.
    proposed: Vec<(Side, u32, f32)>,
    /// Where groups sent their helicopters by themselves.
    patrols: Vec<(usize, Vec2)>,
}

impl Watch {
    /// Returns what to tell each side.
    pub fn update(
        &mut self,
        dt: f32,
        fleet: &mut Fleet,
        pictures: &[Picture; 2],
        fire: &mut FireControl,
        projectiles: &Projectiles,
    ) -> Vec<(Side, String)> {
        self.time += dt;
        evade(fleet, projectiles);
        let mut reports = Vec::new();
        for alert in &mut fire.alerts {
            let group = fleet.groups.get(alert.group);
            if group.is_some_and(|group| group.automatic) {
                alert.prepare();
            }
        }
        let is_automatic = |group: usize| fleet.groups.get(group).is_some_and(|g| g.automatic);
        let ready: Vec<_> = fire
            .requests
            .iter()
            .filter(|request| matches!(request.purpose, Purpose::Defence { .. }))
            .filter(|request| is_automatic(request.group))
            .map(|request| (request.id, request.side, request.options[0].clone()))
            .collect();
        for (id, side, plan) in ready {
            let picture = &pictures[side as usize];
            let answer = fire.approve(id, &plan, fleet, projectiles, picture);
            reports.extend(answer.map(|answer| (side, answer)));
        }
        if self.time >= self.next_look {
            self.next_look = self.time + LOOK;
            for group in 0..fleet.groups.len() {
                let state = &fleet.groups[group];
                if !state.automatic || state.grounded {
                    continue;
                }
                // Where the commander sent them, they stay.
                let own = self.patrols.iter().find(|(known, _)| *known == group);
                if state.patrol.is_some() && state.patrol != own.map(|(_, place)| *place) {
                    continue;
                }
                let picture = &pictures[state.side as usize];
                if let Some(place) = helicopters::suggest_patrol(fleet, group, picture) {
                    let position = place.to_array();
                    self.patrols.retain(|(known, _)| *known != group);
                    self.patrols.push((group, place));
                    fleet.give(group, Order::Patrol { position }, When::Now);
                }
            }
            self.proposed.retain(|(.., at)| self.time - at < PATIENCE);
            for group in 0..fleet.groups.len() {
                self.propose_target(group, fleet, pictures, projectiles);
            }
        }
        reports
    }

    /// Prepare an attack on the closest enemy that the group can fire at. Fire
    /// control then asks the commander, as after any order to attack.
    fn propose_target(
        &mut self,
        index: usize,
        fleet: &mut Fleet,
        pictures: &[Picture; 2],
        projectiles: &Projectiles,
    ) {
        let group = &fleet.groups[index];
        if !group.automatic || group.attack.is_some() {
            return;
        }
        let side = group.side;
        let Some(center) = fleet.center(index) else {
            return;
        };
        let is_known = |contact: &Contact| {
            let mut proposed = self.proposed.iter();
            proposed.any(|(whose, id, _)| *whose == side && *id == contact.id)
        };
        let under_fire = |contact: &Contact| {
            projectiles.flying.iter().any(|p| {
                p.side == side
                    && matches!(p.target, Target::Ship { aim, .. }
                        if aim.distance(contact.position) < 3000.0)
            })
        };
        let taken = |contact: &Contact| {
            let mut groups = fleet.groups.iter();
            groups.any(|group| group.side == side && group.attack == Some(contact.id))
        };
        let contacts = pictures[side as usize].contacts.iter();
        let target = contacts
            .filter(|c| c.age < FRESH && sensors::is_hostile(c, fleet))
            .filter(|c| !is_known(c) && !taken(c) && !under_fire(c))
            .filter(|c| is_good_shot(fleet, index, c, center))
            .min_by(|a, b| {
                let distance = |c: &Contact| c.position.distance_squared(center);
                distance(a).total_cmp(&distance(b))
            });
        if let Some(target) = target {
            self.proposed.push((side, target.id, self.time));
            let contact = target.id;
            fleet.give(index, Order::Attack { contact }, When::Now);
        }
    }
}

/// Would the ships recommend to fire at it from here?
fn is_good_shot(fleet: &Fleet, group: usize, contact: &Contact, center: Vec2) -> bool {
    let distance = contact.position.distance(center);
    let options = fire_control::attack_options(fleet, group, contact, 1);
    options.iter().any(|plan| match plan.munition.role {
        Role::Torpedo => distance < plan.munition.range * TORPEDO_REACH,
        _ => true,
    })
}

/// Turn away from torpedoes and go as fast as possible. Some of them run out of
/// fuel before they arrive.
fn evade(fleet: &mut Fleet, projectiles: &Projectiles) {
    let is_running = fleet.ships.iter().any(|ship| ship.is_evading());
    let mut torpedoes = projectiles.flying.iter().filter(|p| p.is_torpedo());
    if !is_running && torpedoes.next().is_none() {
        return;
    }
    for index in 0..fleet.ships.len() {
        let group = fleet.group_of(index).map(|group| &fleet.groups[group]);
        let runs = group.filter(|g| g.role.is_naval() && (g.automatic || g.side == Side::Enemy));
        let side = runs.map(|group| group.side);
        let ship = &mut fleet.ships[index];
        let limit = if ship.is_evading() { SAFE } else { RUN };
        let threat = side.and_then(|side| {
            let coming = |p: &&Projectile| {
                let way = ship.position - p.flat();
                let course = Vec2::new(p.velocity.x, p.velocity.z);
                p.is_torpedo()
                    && p.side != side
                    && p.is_noticed_by(side)
                    && way.length() < limit
                    && course.normalize_or_zero().dot(way.normalize_or_zero()) > 0.5
            };
            let torpedoes = projectiles.flying.iter().filter(coming);
            torpedoes
                .map(|p| ship.position - p.flat())
                .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        });
        let heading = threat.map(|away| away.x.atan2(-away.y));
        if heading.is_some() || ship.is_evading() {
            ship.evade(heading);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::combat::tests::{Game, duel, hunt, order};
    use crate::data::Side;
    use crate::events::GameEvent;

    #[test]
    fn automatic_groups_defend_themselves_but_ask_before_they_attack() {
        let mut game = Game::new(duel(30_000.0), 2);
        order(&mut game.fleet, 0, "automatic on");
        order(&mut game.fleet, 0, "radar active");
        order(&mut game.fleet, 1, "radar active");
        let mut asked = 0;
        for _ in 0..240 * 30 {
            for event in game.step() {
                match event {
                    GameEvent::FireRequested { urgent } => {
                        assert!(!urgent, "defence isn't asked for");
                        asked += 1;
                    }
                    GameEvent::MissileWarning(warning) => assert!(warning.handled),
                    _ => {}
                }
            }
        }
        assert!(asked > 0, "proposes a target");
        let left = |ship: usize, munition: &str| game.fleet.ships[ship].equipment.rounds(munition);
        assert!(left(1, "harpoon") < 8, "the enemy attacked");
        assert!(left(0, "essm") + left(0, "sm2") < left(1, "essm") + left(1, "sm2"));
        assert_eq!(left(0, "harpoon"), 8, "nobody allowed an attack");
    }

    #[test]
    fn only_groups_that_need_the_player_ask_for_attention() {
        let mut fleet = hunt(9000.0);
        order(&mut fleet, 0, "automatic on");
        let [destroyer, submarine] = [0, 1].map(|ship| fleet.ships[ship].position);
        assert!(fleet.is_covered(Side::Ally, destroyer, true));
        // Missiles can't be meant for the submarine down there, torpedoes can.
        fleet.groups[1].side = Side::Ally;
        assert!(fleet.is_covered(Side::Ally, submarine, false));
        assert!(!fleet.is_covered(Side::Ally, submarine, true));
        assert!(fleet.is_covered(Side::Ally, destroyer, true));
    }

    #[test]
    fn a_refused_target_isnt_proposed_again_right_away() {
        let mut game = Game::new(duel(30_000.0), 1);
        game.fleet.ships[1].equipment.mounts.clear();
        order(&mut game.fleet, 0, "automatic on");
        order(&mut game.fleet, 0, "radar active");
        game.run(10.0);
        let request = game.battle.fire.requests[0].id;
        game.battle.fire.refuse(request, &mut game.fleet);
        game.run(60.0);
        assert!(game.battle.fire.requests.is_empty());
        assert_eq!(game.fleet.groups[0].attack, None);
    }

    #[test]
    fn ships_run_from_torpedoes_and_then_go_on() {
        let mut game = Game::new(hunt(9000.0), 1);
        // The submarine is the enemy's, and the destroyer looks after itself.
        order(&mut game.fleet, 0, "automatic on");
        order(&mut game.fleet, 0, "move 30 km east");
        order(&mut game.fleet, 1, "attack contact 1");
        let mut ran = false;
        for _ in 0..60 * 60 * 30 {
            game.step();
            ran |= game.fleet.ships[0].is_evading();
            if ran && !game.fleet.ships[0].is_evading() {
                break;
            }
        }
        assert!(ran);
        let ship = &game.fleet.ships[0];
        assert!(ship.damage.is_lost() || !ship.is_idle());
    }
}
