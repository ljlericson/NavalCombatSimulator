//! A battle between two sides. `Battle::update` runs all of it: looking for
//! each other, fire control, missiles, damage and the rules for winning.

pub mod commander;
pub mod damage;
pub mod decoys;
pub mod evasion;
pub mod fire_control;
pub mod helicopters;
pub mod planes;
pub mod projectiles;
pub mod radar;
pub mod random;
pub mod scenario;
pub mod sensors;
pub mod sonar;
mod submarines;
pub mod traffic;
pub mod watch;
pub mod weapons;

use glam::Vec3;

use crate::combat::commander::Commander;
use crate::combat::damage::SINKING_TIME;
use crate::combat::decoys::Decoys;
use crate::combat::fire_control::{FireControl, Plan, Purpose};
use crate::combat::projectiles::{Impact, Projectiles};
use crate::combat::radar::Weather;
use crate::combat::random::Random;
use crate::combat::scenario::{BattleDef, Scenario};
use crate::combat::sensors::{Picture, Standing};
use crate::combat::traffic::Traffic;
use crate::combat::watch::Watch;
use crate::combat::weapons::Role;
use crate::data::Side;
use crate::effects::Effects;
use crate::events::{GameEvent, Warning};
use crate::fleet::Fleet;
use crate::navigation::Seabed;

/// Seconds between looks at the radar.
const LOOK: f32 = 1.0;

pub struct Battle {
    /// What each side knows, by `Side as usize`.
    pub pictures: [Picture; 2],
    pub fire: FireControl,
    pub projectiles: Projectiles,
    pub decoys: Decoys,
    pub effects: Effects,
    pub scenario: Scenario,
    commander: Commander,
    traffic: Traffic,
    watch: Watch,
    /// The side that hit each ship last, if any.
    culprits: Vec<Option<Side>>,
    random: Random,
    until_look: f32,
    /// The latest request that the player was told about.
    announced: u32,
}

impl Default for Battle {
    fn default() -> Self {
        Self::new(BattleDef::default(), &Fleet::default(), 1)
    }
}

impl Battle {
    pub fn new(rules: BattleDef, fleet: &Fleet, seed: u32) -> Self {
        let mut random = Random::new(seed);
        Self {
            traffic: Traffic::new(fleet, &mut random),
            culprits: vec![None; fleet.ships.len()],
            pictures: Default::default(),
            fire: FireControl::default(),
            projectiles: Projectiles::default(),
            decoys: Decoys::default(),
            effects: Effects::default(),
            scenario: Scenario::new(rules, fleet),
            commander: Commander::new(Side::Enemy),
            watch: Watch::default(),
            random,
            until_look: 0.0,
            announced: 0,
        }
    }

    pub fn picture(&self, side: Side) -> &Picture {
        &self.pictures[side as usize]
    }

    /// Fire as planned. Returns what the ships answer.
    pub fn approve(&mut self, request: u32, plan: &Plan, fleet: &mut Fleet) -> Option<String> {
        let side = self.fire.request(request)?.side;
        let picture = &self.pictures[side as usize];
        self.fire
            .approve(request, plan, fleet, &self.projectiles, picture)
    }

    /// Without enemies nothing is reported or damaged, but what is in the air
    /// flies on: the home screen shows missiles.
    fn rehearse(&mut self, dt: f32, fleet: &mut Fleet, seabed: &Seabed) {
        let (effects, random) = (&mut self.effects, &mut self.random);
        let projectiles = &mut self.projectiles;
        for ship in &mut fleet.ships {
            for mount in &mut ship.equipment.mounts {
                mount.cooldown = (mount.cooldown - dt).max(0.0);
            }
        }
        let pictures = &self.pictures;
        helicopters::update(dt, fleet, pictures, seabed, projectiles, effects, random);
        planes::update(dt, fleet, pictures, seabed, projectiles, effects, random);
        let impacts = projectiles.update(dt, fleet, seabed, &self.decoys, effects, random);
        projectiles.close_in_defence(dt, fleet, effects, random);
        for impact in impacts {
            if let Impact::Ship { ship, hit, .. } = impact {
                fleet.ships[ship].shake(&hit);
            }
        }
    }

    pub fn update(
        &mut self,
        dt: f32,
        fleet: &mut Fleet,
        seabed: &Seabed,
        weather: Weather,
    ) -> Vec<GameEvent> {
        self.effects.update(dt);
        let calls = self.traffic.update(
            dt,
            fleet,
            &mut self.projectiles,
            &mut self.effects,
            &mut self.random,
        );
        if !fleet.has_enemies() {
            self.rehearse(dt, fleet, seabed);
            return Vec::new();
        }
        let mut events = Vec::new();
        let mut report = |side: Side, text: String| {
            if side == Side::Ally {
                events.push(GameEvent::Report { text });
            }
        };

        for call in calls {
            report(Side::Ally, call);
        }

        let mut warnings = Vec::new();
        self.until_look -= dt;
        if self.until_look <= 0.0 {
            self.until_look += LOOK.max(dt);
            for side in Side::FIGHTING {
                let picture = &mut self.pictures[side as usize];
                let news = picture.update(
                    side,
                    LOOK,
                    fleet,
                    seabed,
                    &self.decoys,
                    weather,
                    &mut self.random,
                );
                for id in news.found {
                    report(side, format!("New contact: {id}"));
                }
                for (id, standing) in news.identified {
                    let armed = standing == Standing::Hostile;
                    if armed && let Some(contact) = picture.contact(id) {
                        fleet.ships[contact.ship].unmasked = true; // it noticed that too
                    }
                    let text = match armed {
                        true => format!("Contact {id} is armed. It is a raider!"),
                        false => format!("Contact {id} is a harmless fishing vessel"),
                    };
                    report(side, text);
                }
            }
            warnings = self.projectiles.look(LOOK, fleet, seabed);
        }

        let orders = self.fire.update(
            dt,
            fleet,
            &self.pictures,
            &mut self.projectiles,
            &mut self.effects,
            &mut self.random,
        );
        for (side, text) in orders {
            report(side, text);
        }
        let answers =
            self.watch
                .update(dt, fleet, &self.pictures, &mut self.fire, &self.projectiles);
        for (side, text) in answers {
            report(side, text);
        }
        self.commander.update(
            dt,
            fleet,
            &self.pictures[Side::Enemy as usize],
            &mut self.fire,
            &self.projectiles,
            &self.scenario,
            &mut self.random,
        );

        let answers = self.decoys.update(
            dt,
            fleet,
            &self.pictures,
            &mut self.projectiles,
            &mut self.effects,
            &mut self.random,
        );
        for (side, text) in answers {
            report(side, text);
        }

        let answers = helicopters::update(
            dt,
            fleet,
            &self.pictures,
            seabed,
            &mut self.projectiles,
            &mut self.effects,
            &mut self.random,
        );
        for (side, text) in answers {
            report(side, text);
        }
        let answers = planes::update(
            dt,
            fleet,
            &self.pictures,
            seabed,
            &mut self.projectiles,
            &mut self.effects,
            &mut self.random,
        );
        for (side, text) in answers {
            report(side, text);
        }

        let mut impacts = self.projectiles.update(
            dt,
            fleet,
            seabed,
            &self.decoys,
            &mut self.effects,
            &mut self.random,
        );
        impacts.extend(self.projectiles.close_in_defence(
            dt,
            fleet,
            &mut self.effects,
            &mut self.random,
        ));
        for impact in impacts {
            match impact {
                Impact::ShotDown { side } => {
                    report(side.other(), "Missile shot down".into());
                }
                Impact::Aircraft { id, side } => {
                    let effects = &mut self.effects;
                    let helicopter = helicopters::shot_down(id, fleet, effects);
                    let kind = match helicopter {
                        Some(_) => "helicopter",
                        None => "patrol plane",
                    };
                    report(side.other(), format!("Enemy {kind} shot down"));
                    let text = helicopter.or_else(|| planes::shot_down(id, fleet, effects));
                    if let Some(text) = text {
                        report(side, text);
                    }
                }
                Impact::Ship {
                    ship: index,
                    hit,
                    munition,
                    by,
                } => {
                    let victim = fleet.side_of(index);
                    self.culprits[index] = Some(by);
                    let ship = &mut fleet.ships[index];
                    ship.shake(&hit);
                    // The pressure does the rest to a submarine.
                    let pressure = if ship.is_submerged() { 0.25 } else { 1.0 };
                    let displacement = ship.hull.displacement * pressure;
                    let mounts = &mut ship.equipment.mounts;
                    ship.damage
                        .hit(&hit, displacement, mounts, &mut self.random);
                    if munition.role == Role::Shell && munition.warhead < 1.0 {
                        continue; // too many to report
                    }
                    let state = ship.damage.describe();
                    let name = ship.name();
                    let text = format!("{name} hit by {}. {state}", munition.name);
                    report(victim.unwrap_or(Side::Neutral), text);
                    if let Some(contact) = self.pictures[by as usize].of_ship(index)
                        && contact.age < 5.0
                    {
                        let text = format!("{} hit contact {}", munition.name, contact.id);
                        report(by, text);
                    }
                }
            }
        }

        for index in 0..fleet.ships.len() {
            let side = fleet.side_of(index);
            let ship = &mut fleet.ships[index];
            let burning = ship.damage.fire > 0.05 || ship.damage.is_lost();
            let under = ship
                .damage
                .sinking
                .is_some_and(|time| time > SINKING_TIME * 0.7);
            if burning && !under && !ship.is_submerged() && self.random.chance(dt * 10.0) {
                // It burns in two places, so that the smoke of each hangs together.
                let place = if self.random.chance(0.65) {
                    0.08
                } else {
                    -0.07
                };
                let along = place * ship.hull.length;
                let deck = ship.world_rotation() * Vec3::new(0.0, 10.0, along);
                let strength = 0.6 + ship.damage.fire;
                self.effects.fire(ship.world_position() + deck, strength);
            }
            if !ship.damage.update(dt) {
                continue;
            }
            // Lost just now.
            ship.stop();
            let name = ship.name();
            fleet.dismiss(index);
            if side == Some(Side::Ally) {
                report(Side::Ally, format!("{name} is sinking"));
            } else if side == Some(Side::Neutral)
                && let Some(culprit) = self.culprits[index]
            {
                self.scenario.blame(culprit);
                if culprit == Side::Ally {
                    report(
                        Side::Ally,
                        "We have sunk an innocent fishing vessel!".into(),
                    );
                }
            } else if let Some(contact) = self.pictures[0].of_ship(index)
                && contact.age < 60.0
            {
                report(Side::Ally, format!("Contact {} is sinking", contact.id));
            }
        }

        let ours = |(side, id): &(Side, u32)| {
            let missile = self.projectiles.get(*id);
            missile.filter(|_| *side == Side::Ally)
        };
        let seen: Vec<_> = warnings.iter().filter_map(ours).collect();
        if !seen.is_empty() {
            let torpedoes = seen.iter().filter(|p| p.munition.role == Role::Torpedo);
            let torpedoes = torpedoes.count() as u32;
            events.push(GameEvent::MissileWarning(Warning {
                missiles: seen.len() as u32 - torpedoes,
                torpedoes,
                handled: seen
                    .iter()
                    .all(|p| fleet.is_covered(Side::Ally, p.flat(), p.is_torpedo())),
                launch: seen.iter().any(|p| p.is_boosting()),
            }));
        }
        let asked = self.fire.requests.iter().filter(|r| r.side == Side::Ally);
        if let Some(request) = asked.max_by_key(|request| request.id)
            && request.id > self.announced
        {
            self.announced = request.id;
            let urgent = matches!(request.purpose, Purpose::Defence { .. });
            events.push(GameEvent::FireRequested { urgent });
        }
        if let Some(winner) = self.scenario.update(dt, fleet) {
            events.push(GameEvent::BattleOver { winner });
        }
        events
    }
}

#[cfg(test)]
pub mod tests {
    use glam::Vec2;

    use super::*;
    use crate::combat::fire_control::Answer;
    use crate::data::{Catalog, ShipClass};
    use crate::fleet::{Group, When};
    use crate::orders::Order;
    use crate::ship::{Hull, Ship};
    use crate::waves::Sea;

    const CALM: Sea = Sea {
        wave_length: 10.0,
        wave_height: 0.0,
        direction: 0.0,
        time: 0.0,
        ripples: &[],
    };

    /// `count` destroyers on each side, this many metres apart.
    pub fn fleets(count: usize, distance: f32) -> Fleet {
        let catalog = Catalog::load().0;
        let definition = &catalog.ships["arleigh_burke"];
        let mut ships = Vec::new();
        for (side, x) in [(0, 0.0), (1, distance)] {
            for i in 0..count {
                let place = Vec2::new(x, i as f32 * 900.0);
                let index = side * count + i;
                let mut ship = Ship::new(Hull::new(definition), index, place, 0.0, &CALM);
                ship.equipment = catalog.arsenal.equip(definition, None).unwrap();
                ships.push(ship);
            }
        }
        let mut groups = vec![
            Group::new("Blue".into(), 20.0, (0..count).collect()),
            Group::new("Red".into(), 20.0, (count..count * 2).collect()),
        ];
        groups[1].side = Side::Enemy;
        Fleet::new(ships, groups)
    }

    /// A destroyer against a submarine of the enemy, which is deep.
    pub fn hunt(distance: f32) -> Fleet {
        let mut fleet = duel(distance);
        let catalog = Catalog::load().0;
        let definition = &catalog.ships["columbia"];
        let place = Vec2::new(distance, 0.0);
        let mut submarine = Ship::new(Hull::new(definition), 1, place, 0.0, &CALM);
        submarine.equipment = catalog.arsenal.equip(definition, None).unwrap();
        fleet.ships[1] = submarine;
        fleet.settle(&Seabed::default());
        fleet
    }

    /// The same, but the destroyer can take a Seahawk along, armed like this.
    pub fn hunt_from_the_air(distance: f32, loadout: Option<&str>) -> Fleet {
        let mut fleet = hunt(distance);
        board(&mut fleet, 0, loadout);
        fleet
    }

    /// Turn a ship into a Hobart with a Seahawk.
    pub fn board(fleet: &mut Fleet, index: usize, loadout: Option<&str>) {
        let catalog = Catalog::load().0;
        let definition = &catalog.ships["hobart"];
        let place = fleet.ships[index].position;
        let mut ship = Ship::new(Hull::new(definition), index, place, 0.0, &CALM);
        ship.equipment = catalog.arsenal.equip(definition, None).unwrap();
        let airframe = catalog.arsenal.arm(&catalog.aircraft["seahawk"], loadout);
        let airframe = std::rc::Rc::new(airframe.unwrap());
        let helicopter = helicopters::Helicopter::new(airframe, index, &ship);
        fleet.helicopters.push(helicopter);
        fleet.ships[index] = ship;
    }

    /// One against one.
    pub fn duel(distance: f32) -> Fleet {
        fleets(1, distance)
    }

    pub fn order(fleet: &mut Fleet, group: usize, text: &str) {
        fleet.give(group, text.parse::<Order>().unwrap(), When::Now);
    }

    pub struct Game {
        pub battle: Battle,
        pub fleet: Fleet,
        pub seabed: Seabed,
    }

    impl Game {
        pub fn new(fleet: Fleet, seed: u32) -> Self {
            Self {
                battle: Battle::new(BattleDef::default(), &fleet, seed),
                fleet,
                seabed: Seabed::default(),
            }
        }

        pub fn step(&mut self) -> Vec<GameEvent> {
            let dt = 1.0 / 30.0;
            self.fleet.update(dt, &mut self.seabed, &CALM);
            self.battle
                .update(dt, &mut self.fleet, &self.seabed, Weather::clear())
        }

        pub fn run(&mut self, seconds: f32) {
            for _ in 0..(seconds * 30.0) as u32 {
                self.step();
            }
        }

        pub fn ask(&self) -> Option<fire_control::Request> {
            let mut requests = self.battle.fire.requests.iter();
            requests.find(|r| r.side == Side::Ally).cloned()
        }

        pub fn rounds(&self, ship: usize, munition: &str) -> u32 {
            self.fleet.ships[ship].equipment.rounds(munition)
        }
    }

    #[test]
    fn nothing_is_launched_without_approval() {
        let mut game = Game::new(duel(30_000.0), 1);
        // Leave the enemy without anything to shoot back with.
        game.fleet.ships[1].equipment.mounts.clear();
        order(&mut game.fleet, 0, "radar active");
        game.run(3.0);
        order(&mut game.fleet, 0, "attack contact 1");
        game.run(60.0);
        let request = game.ask().expect("asks for permission");
        assert_eq!(request.options[0].munition.id, "harpoon");
        assert_eq!(game.rounds(0, "harpoon"), 8);
        assert!(game.battle.projectiles.flying.is_empty());

        // The commander may choose something else.
        let mut plan = request.options[0].clone();
        plan.count = 7;
        game.battle.approve(request.id, &plan, &mut game.fleet);
        game.run(30.0);
        assert_eq!(game.rounds(0, "harpoon"), 1);
        assert_eq!(game.fleet.groups[0].attack, None, "all have been launched");
        game.run(150.0);
        assert!(game.fleet.ships[1].damage.is_out_of_action());
    }

    #[test]
    fn a_refused_attack_is_over() {
        let mut game = Game::new(duel(30_000.0), 1);
        order(&mut game.fleet, 0, "radar active");
        game.run(3.0);
        order(&mut game.fleet, 0, "attack contact 1");
        game.run(1.0);
        let id = game.ask().unwrap().id;
        game.battle.fire.refuse(id, &mut game.fleet);
        game.run(5.0);
        assert_eq!(game.fleet.groups[0].attack, None);
        assert_eq!(game.rounds(0, "harpoon"), 8);
    }

    /// Fire at the enemy and count its hits, with or without its defences.
    fn hits(defended: bool, salvo: u32) -> f32 {
        let mut total = 0.0;
        for seed in 1..=8 {
            let mut game = Game::new(duel(30_000.0), seed);
            order(&mut game.fleet, 0, "radar active");
            order(&mut game.fleet, 1, "radar active");
            if !defended {
                game.fleet.ships[1].equipment.mounts.clear();
            }
            game.fleet.ships[1].hull.displacement = 1e9; // can't be hurt
            game.run(3.0);
            order(&mut game.fleet, 0, "attack contact 1");
            game.run(1.0);
            let request = game.ask().unwrap();
            let mut plan = request.options[0].clone();
            plan.count = salvo;
            game.battle.approve(request.id, &plan, &mut game.fleet);
            for _ in 0..200 * 30 {
                for event in game.step() {
                    let hit = matches!(&event, GameEvent::Report { text } if text.contains("hit contact"));
                    total += f32::from(hit);
                }
            }
        }
        total / 8.0
    }

    #[test]
    fn defences_stop_most_of_a_small_salvo() {
        let undefended = hits(false, 4);
        let defended = hits(true, 4);
        assert!(undefended > 2.8, "{undefended}");
        assert!(defended < undefended * 0.4, "{defended}");
    }

    /// How many of 8 Harpoons get through to a Type 054A that has nothing but
    /// its launchers with so many rounds each against them, and how many rounds that takes.
    fn against_ciws(rounds: u32) -> (f32, f32) {
        let catalog = Catalog::load().0;
        let mut definition = catalog.ships["type_054a"].clone();
        definition
            .weapons
            .retain(|weapon| weapon.mount == "hq10_launcher");
        assert_eq!(definition.weapons.len(), 2);
        for weapon in &mut definition.weapons {
            weapon.load = [("hq10".to_string(), rounds)].into();
        }
        let (mut through, mut used) = (0, 0);
        for seed in 1..=12 {
            let mut fleet = duel(12_000.0);
            let place = fleet.ships[1].position;
            // Coming in from the side, from ahead, and in between.
            let heading = seed as f32 * 0.3;
            let mut ship = Ship::new(Hull::new(&definition), 1, place, heading, &CALM);
            ship.equipment = catalog.arsenal.equip(&definition, None).unwrap();
            ship.hull.displacement = 1e9; // can't be hurt
            fleet.ships[1] = ship;
            let mut game = Game::new(fleet, seed);
            order(&mut game.fleet, 0, "radar active");
            order(&mut game.fleet, 1, "radar active");
            for i in 0..8 {
                let target = projectiles::Target::Ship {
                    aim: place,
                    velocity: Vec2::ZERO,
                    locked: Some(1),
                };
                let from = Vec3::new(0.0, 15.0, i as f32 * 60.0);
                let missiles = &mut game.battle.projectiles;
                let harpoon = catalog.arsenal.munition("harpoon");
                let random = &mut Random::new(seed * 100 + i);
                missiles.launch(Side::Ally, 0, harpoon, from, Vec3::X, target, random);
            }
            for _ in 0..90 * 30 {
                for event in game.step() {
                    let hit = matches!(&event, GameEvent::Report { text } if text.contains("hit contact") || text.contains("was hit"));
                    through += u32::from(hit);
                }
            }
            used += rounds * 2 - game.rounds(1, "hq10");
        }
        (through as f32 / 12.0, used as f32 / 12.0)
    }

    #[test]
    fn missiles_of_the_last_line_of_defence_need_no_approval() {
        let (nothing, _) = against_ciws(0);
        let (through, used) = against_ciws(18);
        assert!(through < nothing * 0.75, "{through} of {nothing}");
        assert!((2.0..30.0).contains(&used), "{used}");
    }

    #[test]
    fn the_commander_decides_when_to_prepare_an_intercept() {
        let mut game = Game::new(duel(30_000.0), 2);
        order(&mut game.fleet, 0, "radar active");
        let alert = |game: &Game| {
            let mut alerts = game.battle.fire.alerts.iter();
            alerts.find(|alert| alert.side == Side::Ally).cloned()
        };
        let mut warned = false;
        for _ in 0..240 * 30 {
            for event in game.step() {
                if let GameEvent::MissileWarning(warning) = event {
                    assert!(warning.missiles > 0 && warning.torpedoes == 0);
                    warned = true;
                }
            }
            if warned && alert(&game).is_some() {
                break;
            }
        }
        assert!(warned, "the enemy hears our radar and attacks");
        game.run(5.0);
        assert_eq!(alert(&game).unwrap().answer, Answer::Undecided);
        assert!(game.ask().is_none(), "nobody asked for a plan");
        game.battle.fire.wait(0);
        game.run(1.0);
        assert!(game.ask().is_none());

        game.battle.fire.prepare(0);
        let mut urgent = false;
        for _ in 0..5 * 30 {
            urgent |= game
                .step()
                .contains(&GameEvent::FireRequested { urgent: true });
        }
        assert!(urgent);
        let request = game.ask().unwrap();
        assert!(request.time_left.unwrap() > 15.0);
        let before = game.rounds(0, "essm");
        let plan = request.options[0].clone();
        assert_eq!((plan.munition.id.as_str(), plan.count), ("essm", 2));
        game.battle.approve(request.id, &plan, &mut game.fleet);
        game.run(10.0);
        assert!(game.rounds(0, "essm") < before);
    }

    #[test]
    fn guns_and_torpedoes_sink_ships_at_close_range() {
        for (distance, weapon) in [(9000.0, "5in"), (4000.0, "mk46")] {
            let mut game = Game::new(duel(distance), 3);
            game.fleet.ships[1].equipment.mounts.clear();
            // Broadside on, so that a gun and a set of tubes bear.
            order(&mut game.fleet, 0, "radar active");
            game.run(2.0);
            for _ in 0..4 {
                order(&mut game.fleet, 0, "attack contact 1");
                game.run(1.0);
                let Some(request) = game.ask() else { break };
                let plan = request.options.iter().find(|p| p.munition.id == weapon);
                let mut plan = plan.expect("is offered").clone();
                plan.count = game.rounds(0, weapon).min(150);
                game.battle.approve(request.id, &plan, &mut game.fleet);
                game.run(700.0);
            }
            assert!(game.fleet.ships[1].damage.hull < 0.6, "{weapon}");
        }
    }

    /// Both sides are played by commanders, starting out of each other's sight.
    #[test]
    fn commanders_find_and_fight_each_other() {
        let mut fleet = fleets(3, 42_000.0);
        for ship in &mut fleet.ships {
            ship.position.x -= 21_000.0;
        }
        let rules = scenario::Mode::FleetAction.battle(Vec2::ZERO);
        let mut game = Game::new(fleet, 5);
        game.battle.scenario = Scenario::new(rules, &game.fleet);
        let mut other = Commander::new(Side::Ally);
        let mut winner = None;
        for step in 0..3 * 3600 * 30 {
            for event in game.step() {
                if let GameEvent::BattleOver { winner: side } = event {
                    winner = Some(side);
                }
            }
            let battle = &mut game.battle;
            other.update(
                1.0 / 30.0,
                &mut game.fleet,
                &battle.pictures[0],
                &mut battle.fire,
                &battle.projectiles,
                &battle.scenario,
                &mut battle.random,
            );
            if winner.is_some() {
                assert!(step > 30 * 60, "over too soon");
                break;
            }
        }
        let losses = [Side::Ally, Side::Enemy].map(|s| game.battle.scenario.losses(s, &game.fleet));
        assert!(winner.is_some(), "no decision, losses {losses:?}");
    }

    /// A convoy of one supply ship with an escort, and a destroyer of the other
    /// side. `owner` is the side of the convoy.
    fn convoy(owner: Side, distance: f32) -> Fleet {
        let catalog = Catalog::load().0;
        let places = [
            ("supply", Vec2::ZERO),
            ("arleigh_burke", Vec2::new(-3000.0, 1000.0)),
            ("arleigh_burke", Vec2::new(distance, 0.0)),
        ];
        let ships = places.iter().enumerate().map(|(index, (id, place))| {
            let definition = &catalog.ships[*id];
            let mut ship = Ship::new(Hull::new(definition), index, *place, 0.0, &CALM);
            ship.equipment = catalog.arsenal.equip(definition, None).unwrap();
            ship
        });
        let mut groups: Vec<Group> = ["Convoy", "Escort", "Raider"]
            .iter()
            .enumerate()
            .map(|(index, name)| Group::new((*name).into(), 15.0, vec![index]))
            .collect();
        groups[0].side = owner;
        groups[1].side = owner;
        groups[2].side = owner.other();
        Fleet::new(ships.collect(), groups)
    }

    #[test]
    fn escorts_are_asked_to_defend_supply_ships() {
        let mut game = Game::new(convoy(Side::Ally, 30_000.0), 2);
        game.fleet.groups[1].radar = crate::orders::RadarMode::Passive;
        let raider = &game.fleet.ships[2];
        let munition = Catalog::load().0.arsenal.munition("harpoon");
        let target = projectiles::Target::Ship {
            aim: Vec2::ZERO,
            velocity: Vec2::ZERO,
            locked: None,
        };
        let from = raider.world_position() + Vec3::Y * 10.0;
        let missiles = &mut game.battle.projectiles;
        let random = &mut Random::new(1);
        missiles.launch(Side::Enemy, 2, munition, from, Vec3::Y, target, random);
        for _ in 0..120 * 30 {
            game.step();
            game.battle.fire.prepare(1);
            if let Some(request) = game.ask() {
                assert!(matches!(request.purpose, Purpose::Defence { .. }));
                assert_eq!(request.group, 1, "the supply ship can't do anything");
                return;
            }
        }
        panic!("nobody asked");
    }

    #[test]
    fn the_enemy_escorts_its_own_convoy() {
        let mut game = Game::new(convoy(Side::Enemy, 90_000.0), 2);
        let exit = Vec2::new(0.0, 20_000.0);
        let mode = scenario::Mode::Escort(scenario::Escort::Raid);
        game.battle.scenario = Scenario::new(mode.battle(exit), &game.fleet);
        game.run(1200.0);
        assert_eq!(game.fleet.groups[1].escorting(), Some(0));
        let convoy = game.fleet.ships[0].position;
        assert!(convoy.y > 5000.0, "on its way to the exit: {convoy}");
        assert!(convoy.distance(game.fleet.ships[1].position) < 3500.0);
    }

    fn swap_sides(fleet: &mut Fleet) {
        fleet.groups[0].side = Side::Enemy;
        fleet.groups[1].side = Side::Ally;
    }

    #[test]
    fn deep_submarines_are_only_found_by_sonar() {
        let mut game = Game::new(hunt(6000.0), 1);
        order(&mut game.fleet, 0, "radar active");
        game.run(5.0);
        assert!(game.battle.picture(Side::Ally).contacts.is_empty());
        order(&mut game.fleet, 0, "sonar active");
        game.run(5.0);
        let contacts = &game.battle.picture(Side::Ally).contacts;
        assert_eq!(contacts[0].class, Some(ShipClass::Submarine));
        assert!(contacts[0].error < 200.0);
        // It heard that too.
        assert_eq!(game.battle.picture(Side::Enemy).contacts.len(), 1);
    }

    #[test]
    fn a_towed_sonar_takes_time_and_slows_the_ship_down() {
        let mut game = Game::new(hunt(7000.0), 1);
        let speed = game.fleet.ships[0].top_speed();
        game.run(100.0);
        assert!(game.battle.picture(Side::Ally).contacts.is_empty());
        order(&mut game.fleet, 0, "deploy towed sonar");
        game.run(250.0);
        assert!(game.fleet.ships[0].top_speed() < speed * 0.7);
        let first = game.battle.picture(Side::Ally).contacts[0].error;
        game.run(300.0);
        let later = game.battle.picture(Side::Ally).contacts[0].error;
        assert!(later < first * 0.6, "{first} {later}");
    }

    #[test]
    fn rockets_carry_torpedoes_to_a_submarine() {
        let mut sunk = 0;
        for seed in 1..=6 {
            let mut game = Game::new(hunt(6000.0), seed);
            game.fleet.ships[1].equipment.mounts.clear();
            order(&mut game.fleet, 0, "sonar active");
            game.run(5.0);
            order(&mut game.fleet, 0, "attack contact 1");
            game.run(1.0);
            let request = game.ask().expect("asks for permission");
            assert_eq!(request.options[0].munition.id, "asroc");
            let mut plan = request.options[0].clone();
            plan.count = 4;
            game.battle.approve(request.id, &plan, &mut game.fleet);
            game.run(400.0);
            sunk += u32::from(game.fleet.ships[1].damage.is_out_of_action());
        }
        assert!(sunk >= 3, "{sunk} of 6");
    }

    #[test]
    fn submarines_fire_torpedoes_when_deep_and_missiles_when_not() {
        let mut fleet = hunt(10_000.0);
        swap_sides(&mut fleet);
        fleet.ships[0].equipment.mounts.clear();
        let mut game = Game::new(fleet, 1);
        game.fleet.ships[0].speed = 8.0;
        order(&mut game.fleet, 0, "move 30 km north");
        game.run(400.0);
        order(&mut game.fleet, 1, "attack contact 1");
        game.run(1.0);
        let request = game.ask().expect("asks for permission");
        let has = |request: &fire_control::Request, munition: &str| {
            let mut options = request.options.iter();
            options.any(|plan| plan.munition.id == munition)
        };
        assert_eq!(request.options[0].munition.id, "mk48");
        assert!(!has(&request, "sub_harpoon"));
        game.battle.fire.refuse(request.id, &mut game.fleet);
        order(&mut game.fleet, 1, "periscope depth");
        game.run(200.0);
        order(&mut game.fleet, 1, "attack contact 1");
        game.run(1.0);
        let request = game.ask().expect("asks for permission");
        assert!(has(&request, "sub_harpoon"));
        let mut plan = request.options[0].clone();
        plan.count = 4;
        game.battle.approve(request.id, &plan, &mut game.fleet);
        game.run(1300.0);
        assert!(game.fleet.ships[0].damage.is_out_of_action());
    }

    #[test]
    fn enemy_submarines_come_closer_and_attack() {
        let mut attacked = 0;
        for seed in 1..=4 {
            let mut game = Game::new(hunt(35_000.0), seed);
            order(&mut game.fleet, 0, "radar active");
            order(&mut game.fleet, 0, "move 30 km 60");
            for _ in 0..2 * 3600 {
                game.run(1.0);
                if game.rounds(1, "mk48") < 24 {
                    attacked += 1;
                    break;
                }
            }
        }
        assert!(attacked >= 3, "{attacked} of 4");
    }
}
