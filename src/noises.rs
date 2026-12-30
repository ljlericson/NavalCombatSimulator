//! What the world sounds like from where the camera is: launches, guns, explosions,
//! engines, wind and rain. `Effects` notes down what makes a short noise, and
//! `Noises` follows everything that makes one all the time.
//!
//! Sound takes three seconds for each kilometre. So `Trail` remembers where a source
//! was, and what is heard now is what it sent out back then. The rest follows from
//! that: its pitch (the Doppler effect), silence ahead of a missile that is faster
//! than its own noise, and the bang when that arrives. Land muffles what is behind
//! it, and sends back echoes.
//!
//! The recordings are in `assets/sounds`, named after what they are for:
//! `gun.wav`, or `gun_1.wav`, `gun_2.wav` and so on to have some variety. `Kind`
//! lists the names. Whatever has no recording stays silent.
//!
//! The player hears nothing that their side doesn't know about: see `is_known`.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use glam::Vec3;
use maudio::audio::sample_rate::SampleRate;
use maudio::data_source::sources::decoder::{DecoderBuilder, DecoderOps};

use crate::combat::helicopters::State;
use crate::combat::random::Random;
use crate::combat::sensors::Standing;
use crate::combat::weapons::Role;
use crate::data::{ShipClass, Side};
use crate::music::{self, EXTENSIONS, equal_power};
use crate::scene::{Ray, Scene};

const SOUNDS_DIR: &str = "assets/sounds";
const RATE: f32 = music::RATE as f32;
/// Metres per second.
const SPEED_OF_SOUND: f32 = 343.0;
/// Seconds of a recording that are used at most.
const LONGEST: usize = 60;
/// Quieter than this at the start of a recording is a pause, which is skipped.
const PAUSE: f32 = 0.01;
/// How loud the recordings are made: the peak of single noises, and the average
/// of those that go on.
const PEAK: f32 = 0.9;
const AVERAGE: f32 = 0.16;
/// Those that go on are made equally loud all the way, in pieces of this many
/// seconds, and by this factor at most. Only the distance should change them.
const EVEN: f32 = 0.4;
const EVEN_BY: f32 = 4.0;
/// Seconds over which the end of a repeating recording turns into its beginning.
const OVERLAP: f32 = 0.5;
/// Seconds that a helicopter needs to start, and to fade into its usual noise.
const START_UP: f32 = 20.0;
const START_UP_FADE: f32 = 1.5;
/// Fewer than this many seconds after another of its kind, a noise is left out.
const TOGETHER: f32 = 0.05;
/// Single noises at the same time, those that are still on their way, and the
/// noises that go on. Only the loudest are played.
const MOST_VOICES: usize = 40;
const MOST_WAITING: usize = 256;
const MOST_GOING_ON: usize = 16;
/// Too quiet to notice.
const SILENT: f32 = 0.002;
/// Seconds in which a noise that goes on gets louder or quieter, and in which its
/// pitch changes.
const FADE: f32 = 0.15;
const GLIDE: f32 = 0.05;
/// The pitch never changes by more than this factor, down or up.
const PITCH: [f32; 2] = [0.2, 4.0];
/// Many noises together are turned down to stay below this, and up again within
/// this many seconds.
const LOUDEST: f32 = 0.9;
const RECOVERY: f32 = 0.6;
/// Real noises get quiet more quickly than this. But then distant ones would be
/// too quiet to hear at a volume that is bearable for close ones. 1 is real.
const FALLOFF: f32 = 0.8;
/// Metres after which half of the high notes are lost in the air.
const DULL: f32 = 1500.0;
/// The same for everything while the camera is below the sea: 0 is muffled, 1 clear.
const BELOW_THE_SEA: f32 = 0.03;
/// What is left of the loudness and the high notes behind land.
const BEHIND_LAND: [f32; 2] = [0.4, 0.25];
/// Seconds after which it is checked again what is behind land.
const LOOK_AGAIN: f32 = 0.5;
/// Explosions beyond this many metres are only a rumble.
const FAR: f32 = 2500.0;
/// Beyond this many metres the air scatters loud noises, so that they roll on for a
/// while: how often they arrive again, how loud, and seconds for each metre.
const ROLLS_FROM: f32 = 1500.0;
const ROLLS: usize = 3;
const ROLL: f32 = 0.45;
const ROLLS_FOR: f32 = 1.0 / 6000.0;
/// Echoes: how many directions are searched for slopes, how far in metres, and how
/// often in seconds. Slopes this many metres from an earlier camera are too old.
const DIRECTIONS: usize = 12;
const ECHOES_FROM: f32 = 7000.0;
const SEARCH: f32 = 2.0;
const SEARCHED: f32 = 150.0;
/// What a slope sends back: the loudness and the high notes.
const ECHO: [f32; 2] = [0.5, 0.5];
/// Seconds after the noise before which an echo can't be told from it.
const EARLIEST_ECHO: f32 = 0.08;
/// Seconds that the last round of a burst is heard for.
const BURST: f32 = 0.3;
/// Seconds from one ping of a sonar to the next.
const PING: f32 = 9.0;
/// Metres per second of wind that make as much noise as it can.
const STORM: f32 = 24.0;
/// Seconds between the places that a trail remembers.
const STEP: f64 = 0.1;
/// Metres from one of the player's ships within which its crew notices everything
/// loud, and from other things that the player knows about.
const EARSHOT: f32 = 4000.0;
const NEARBY: f32 = 1500.0;
/// Contacts that weren't seen for this many seconds may be elsewhere.
const FRESH: f32 = 60.0;

/// Something that can be heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    MissileLaunch,
    /// The engine of a missile, for as long as it flies.
    MissileFlying,
    /// Something faster than sound passes. There is a bang without a file too.
    SonicBoom,
    Gun,
    Ciws,
    Explosion,
    ExplosionFar,
    /// A ship was struck.
    Hit,
    /// Chaff and flares are thrown out.
    Decoys,
    TorpedoLaunch,
    SonarPing,
    Splash,
    Thunder,
    ShipEngine,
    BowWave,
    Helicopter,
    HelicopterStartup,
    /// The same without a rotor.
    TurbineStartup,
    Jet,
    Fire,
    Wind,
    Rain,
}

/// How often a recording is played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// It happens in one place, and is over.
    Once,
    /// It goes on for as long as its source does.
    On,
    /// The same, but the recording has an end.
    StartUp,
    /// It goes on, and is all around.
    Around,
}

/// How far a noise carries.
struct Reach {
    name: &'static str,
    way: Way,
    /// Metres at which it is about half as loud as right next to it.
    near: f32,
    /// Metres at which nothing is left of it.
    far: f32,
    /// 0 to 1, next to it.
    loudness: f32,
}

impl Kind {
    const ALL: [Self; 22] = [
        Self::MissileLaunch,
        Self::MissileFlying,
        Self::SonicBoom,
        Self::Gun,
        Self::Ciws,
        Self::Explosion,
        Self::ExplosionFar,
        Self::Hit,
        Self::Decoys,
        Self::TorpedoLaunch,
        Self::SonarPing,
        Self::Splash,
        Self::Thunder,
        Self::ShipEngine,
        Self::BowWave,
        Self::Helicopter,
        Self::HelicopterStartup,
        Self::TurbineStartup,
        Self::Jet,
        Self::Fire,
        Self::Wind,
        Self::Rain,
    ];
    /// Files may also begin with these.
    const OTHER_NAMES: [(&str, Self); 2] = [("poseidon", Self::Jet), ("posidon", Self::Jet)];

    fn reach(self) -> Reach {
        use Way::{Around, On, Once, StartUp};
        let (name, way, near, far, loudness) = match self {
            Self::MissileLaunch => ("missile_launch", Once, 600.0, 25_000.0, 0.9),
            Self::MissileFlying => ("missile_flying", On, 500.0, 20_000.0, 0.9),
            Self::SonicBoom => ("sonic_boom", Once, 700.0, 20_000.0, 0.9),
            Self::Gun => ("gun", Once, 600.0, 20_000.0, 0.8),
            Self::Ciws => ("ciws", On, 400.0, 8_000.0, 1.0),
            Self::Explosion => ("explosion", Once, 900.0, 40_000.0, 1.0),
            Self::ExplosionFar => ("explosion_far", Once, 2_000.0, 40_000.0, 0.8),
            Self::Hit => ("hit", Once, 400.0, 6_000.0, 0.9),
            Self::Decoys => ("decoys", Once, 200.0, 3_000.0, 0.6),
            Self::TorpedoLaunch => ("torpedo_launch", Once, 150.0, 1_500.0, 0.6),
            Self::SonarPing => ("sonar_ping", Once, 200.0, 1_500.0, 0.25),
            Self::Splash => ("splash", Once, 150.0, 2_500.0, 0.6),
            Self::Thunder => ("thunder", Once, 4_000.0, 30_000.0, 0.9),
            Self::ShipEngine => ("ship_engine", On, 90.0, 1_500.0, 0.6),
            Self::BowWave => ("bow_wave", On, 60.0, 800.0, 0.5),
            Self::Helicopter => ("helicopter", On, 250.0, 8_000.0, 0.9),
            Self::HelicopterStartup => ("helicopter_startup", StartUp, 250.0, 8_000.0, 0.9),
            Self::TurbineStartup => ("turbine_startup", StartUp, 250.0, 8_000.0, 0.9),
            Self::Jet => ("jet", On, 500.0, 15_000.0, 0.9),
            Self::Fire => ("fire", On, 60.0, 800.0, 0.7),
            Self::Wind => ("wind", Around, 1.0, 1.0, 0.6),
            Self::Rain => ("rain", Around, 1.0, 1.0, 0.5),
        };
        Reach {
            name,
            way,
            near,
            far,
            loudness,
        }
    }

    /// Loud enough to roll on and to come back from the hills.
    fn is_loud(self) -> bool {
        matches!(
            self,
            Self::MissileLaunch
                | Self::SonicBoom
                | Self::Gun
                | Self::Explosion
                | Self::ExplosionFar
                | Self::Thunder
        )
    }

    /// What to play if there is no recording for it.
    fn instead(self) -> Option<Self> {
        match self {
            Self::ExplosionFar | Self::Hit => Some(Self::Explosion),
            Self::HelicopterStartup => Some(Self::TurbineStartup),
            _ => None,
        }
    }

    /// The kind that a file is for: `gun_2.wav` and `gun_from_afar.wav` are for `gun`.
    fn of(file: &Path) -> Option<Self> {
        let file = file.file_stem()?.to_str()?.to_lowercase();
        let file = file.replace(['-', ' '], "_");
        let names = Self::ALL.into_iter().map(|kind| (kind.reach().name, kind));
        let fitting = names.chain(Self::OTHER_NAMES).filter(|(name, _)| {
            let rest = file.strip_prefix(name);
            rest.is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphabetic()))
        });
        // `explosion_far` is more than an `explosion`.
        let best = fitting.max_by_key(|(name, _)| name.len());
        best.map(|(_, kind)| kind)
    }
}

/// Something that made a noise just now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    pub kind: Kind,
    pub position: Vec3,
    /// 1 is usual.
    pub strength: f32,
}

type Recording = Arc<Vec<f32>>;
/// Something that goes on: its kind, and a number that nothing else of it has.
type Key = (Kind, u32);

/// How something arrives at the ears.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Heard {
    /// Left and right, 0 to 1.
    gains: [f32; 2],
    /// 1 has all of its high notes.
    clear: f32,
    /// How much faster than recorded, which also makes it higher.
    pitch: f32,
}

impl Heard {
    fn loudness(&self) -> f32 {
        self.gains[0].max(self.gains[1])
    }

    fn weakened(mut self, [gain, clear]: [f32; 2]) -> Self {
        self.gains = self.gains.map(|other| other * gain);
        self.clear *= clear;
        self
    }
}

enum Message {
    Once(Recording, Heard),
    /// This goes on, but like this. If it is new, it starts at this sample.
    On(Key, Recording, usize, Heard),
    /// This doesn't.
    Off(Key),
}

/// Where a source was at some time.
#[derive(Clone, Copy, Debug)]
struct Place {
    time: f64,
    position: Vec3,
    /// Did it make a noise from here on?
    sounds: bool,
}

/// What arrives from a source at the moment.
#[derive(Clone, Copy, Debug)]
struct Arrival {
    /// When it was sent out.
    time: f64,
    position: Vec3,
    velocity: Vec3,
}

/// Where something that goes on making a noise has been.
struct Trail {
    key: Key,
    path: VecDeque<Place>,
    strength: f32,
    /// When it began to make this noise.
    began: f64,
    /// Until when it goes on without being noted again.
    until: f64,
    /// When what was heard last was sent out.
    heard: Option<f64>,
    is_behind_land: bool,
    /// Real seconds until that is checked again.
    until_look: f32,
}

impl Trail {
    fn new(key: Key, now: f64) -> Self {
        Self {
            key,
            path: VecDeque::new(),
            strength: 1.0,
            began: now,
            until: now,
            heard: None,
            is_behind_land: false,
            until_look: 0.0,
        }
    }

    fn note(&mut self, place: Place) {
        let was_silent = self.path.back().is_none_or(|last| !last.sounds);
        if place.sounds && was_silent {
            self.began = place.time;
        }
        // The last place moves along until it is far enough from the one before.
        let count = self.path.len();
        if count >= 2 {
            let (before, last) = (self.path[count - 2], self.path[count - 1]);
            let is_same = before.sounds == last.sounds && last.sounds == place.sounds;
            if is_same && last.time - before.time < STEP {
                self.path.pop_back();
            }
        }
        self.path.push_back(place);
    }

    /// What arrives at the ears now. Something faster than sound arrives twice at a
    /// time, once backwards: this is the later of the two, which is much louder.
    fn arriving(&self, ears: Vec3, now: f64) -> Option<Arrival> {
        let arrives =
            |place: &Place| place.time + f64::from(place.position.distance(ears) / SPEED_OF_SOUND);
        let mut places = self.path.iter().rev();
        let mut later = places.next()?;
        let mut later_arrives = arrives(later);
        for earlier in places {
            let earlier_arrives = arrives(earlier);
            if earlier_arrives <= now {
                if !earlier.sounds {
                    return None;
                }
                let wait = (later_arrives - earlier_arrives).max(1e-6);
                let share = ((now - earlier_arrives) / wait).clamp(0.0, 1.0);
                let seconds = later.time - earlier.time;
                let way = later.position - earlier.position;
                return Some(Arrival {
                    time: earlier.time + seconds * share,
                    position: earlier.position + way * share as f32,
                    velocity: way / (seconds as f32).max(1e-3),
                });
            }
            (later, later_arrives) = (earlier, earlier_arrives);
        }
        None
    }

    fn is_over(&self, ears: Vec3, now: f64) -> bool {
        self.path.back().is_none_or(|last| {
            let way = last.position.distance(ears) / SPEED_OF_SOUND;
            !last.sounds && last.time + f64::from(way) < now
        })
    }

    /// Forget what nobody can hear any more, wherever the camera goes.
    fn forget(&mut self, now: f64) {
        let longest = f64::from(self.key.0.reach().far / SPEED_OF_SOUND) + 1.0;
        while self.path.len() > 2 && self.path[1].time < now - longest {
            self.path.pop_front();
        }
    }
}

/// A single noise on its way to the camera.
struct Coming {
    noise: Noise,
    /// Seconds that it still needs.
    left: f32,
    /// Did the player's side know of its source when it was made?
    is_known: bool,
    /// An echo or a roll: how much is left of it, and how many metres it has come.
    again: Option<([f32; 2], f32)>,
}

/// The side of the game.
pub struct Noises {
    messages: Sender<Message>,
    /// They are read while the game goes on.
    loading: Receiver<(Kind, Recording)>,
    recordings: Vec<(Kind, Recording)>,
    /// Seconds of the battle.
    now: f64,
    coming: Vec<Coming>,
    trails: Vec<Trail>,
    /// Seconds since a noise of each kind was played.
    since: [f32; Kind::ALL.len()],
    /// What the sound device was told to go on with.
    playing: Vec<Key>,
    /// Slopes that send back echoes, and from where they were searched for.
    slopes: Vec<Vec3>,
    searched_from: Vec3,
    until_search: f32,
    bursts: u32,
    has_bolt: bool,
    until_ping: f32,
    /// Where the camera was.
    before: Vec3,
    random: Random,
}

impl Noises {
    /// Reads the recordings in the background.
    pub fn start() -> (Self, Stream) {
        let (sender, loading) = channel();
        std::thread::spawn(move || {
            let files = files(Path::new(SOUNDS_DIR));
            if files.iter().all(|(kind, _)| *kind != Kind::SonicBoom) {
                drop(sender.send((Kind::SonicBoom, Arc::new(bang()))));
            }
            for (kind, file) in files {
                match read(&file, kind.reach().way) {
                    // Fails only once the game has ended.
                    Ok(recording) => drop(sender.send((kind, Arc::new(recording)))),
                    Err(e) => eprintln!("warning: {} won't be played: {e:#}", file.display()),
                }
            }
        });
        Self::with(loading)
    }

    fn with(loading: Receiver<(Kind, Recording)>) -> (Self, Stream) {
        let (messages, receiver) = channel();
        let noises = Self {
            messages,
            loading,
            recordings: Vec::new(),
            now: 0.0,
            coming: Vec::new(),
            trails: Vec::new(),
            since: [f32::MAX; Kind::ALL.len()],
            playing: Vec::new(),
            slopes: Vec::new(),
            searched_from: Vec3::INFINITY,
            until_search: 0.0,
            bursts: 0,
            has_bolt: false,
            until_ping: 0.0,
            before: Vec3::ZERO,
            random: Random::new(4711),
        };
        let stream = Stream {
            messages: receiver,
            voices: Vec::with_capacity(MOST_VOICES),
            going_on: Vec::with_capacity(MOST_GOING_ON * 4),
            peak: 0.0,
        };
        (noises, stream)
    }

    /// Another scene begins.
    pub fn forget(&mut self) {
        self.coming.clear();
        self.trails.clear();
        self.searched_from = Vec3::INFINITY;
    }

    /// `elapsed` is in real seconds, `new` what has made a noise in the meantime.
    /// Without a `scene`, as in the menus, it gets quiet.
    pub fn update(&mut self, elapsed: f32, new: Vec<Noise>, scene: Option<&Scene>) {
        self.recordings.extend(self.loading.try_iter());
        for since in &mut self.since {
            *since += elapsed;
        }
        let Some(scene) = scene else {
            self.forget();
            self.go_on_with(Vec::new());
            return;
        };
        let dt = match scene.paused {
            true => 0.0,
            false => elapsed * scene.time_scale,
        };
        self.now += f64::from(dt);
        let ears = Ears::of(scene);
        self.search_slopes(elapsed, scene, &ears);
        for noise in new {
            match noise.kind {
                Kind::Ciws => self.burst(noise, scene),
                _ => self.send_off(noise, scene, &ears),
            }
        }
        self.watch_the_sky(scene, &ears);
        if dt > 0.0 {
            self.ping(elapsed, scene, &ears);
            self.follow(scene);
        }
        self.arrive(dt, scene, &ears);

        let mut going_on = around(scene, &ears);
        // Engines are silent while the clock stands still.
        if dt > 0.0 {
            going_on.extend(self.listen(elapsed, dt, scene, &ears));
        }
        self.go_on_with(going_on);
        self.before = ears.position;
    }

    /// Remember where everything is that makes a noise all the time, as far as the
    /// player's side knows.
    fn follow(&mut self, scene: &Scene) {
        let mut sources: Vec<(Key, Vec3, f32)> = Vec::new();
        for missile in &scene.battle.projectiles.flying {
            let is_known =
                !scene.has_fog() || missile.side == Side::Ally || missile.is_noticed_by(Side::Ally);
            if is_known && !matches!(missile.munition.role, Role::Torpedo | Role::Aircraft) {
                let strength = if missile.is_boosting() { 1.2 } else { 1.0 };
                let key = (Kind::MissileFlying, missile.id);
                sources.push((key, missile.position, strength));
            }
        }
        for (number, position, is_plane) in scene.aircraft_in_sight() {
            let kind = if is_plane {
                Kind::Jet
            } else {
                Kind::Helicopter
            };
            sources.push(((kind, number as u32), position, 1.0));
        }
        for (number, helicopter) in scene.fleet.helicopters.iter().enumerate() {
            if matches!(helicopter.state, State::Starting(_)) && scene.is_own(helicopter.home) {
                let key = (Kind::HelicopterStartup, number as u32);
                sources.push((key, helicopter.position, 1.0));
            }
        }
        for (number, ship) in scene.fleet.ships.iter().enumerate() {
            let is_known = scene.is_own(number) || scene.is_merchant(number);
            if !is_known || ship.damage.is_lost() || ship.is_submerged() {
                continue;
            }
            let position = ship.world_position();
            let speed = (ship.speed.abs() / ship.hull.max_speed).min(1.0);
            let mut add = |kind, strength| {
                sources.push(((kind, number as u32), position, strength));
            };
            add(Kind::ShipEngine, 0.35 + 0.65 * speed);
            add(Kind::BowWave, speed * speed);
            if ship.damage.fire > 0.0 {
                add(Kind::Fire, ship.damage.fire.min(1.0).sqrt());
            }
        }
        for (key, position, strength) in sources {
            // The trails of missiles also say what is known, so they are always kept.
            if key.0 == Kind::MissileFlying || self.has_recording(key.0) {
                let now = self.now;
                let trail = self.trail(key);
                trail.strength = strength;
                trail.until = now;
                trail.note(Place {
                    time: now,
                    position,
                    sounds: true,
                });
            }
        }
        let now = self.now;
        for trail in &mut self.trails {
            let Some(last) = trail.path.back().copied() else {
                continue;
            };
            if last.sounds && last.time < now {
                trail.note(Place {
                    time: now,
                    sounds: trail.until >= now,
                    ..last
                });
            }
            trail.forget(now);
        }
    }

    fn trail(&mut self, key: Key) -> &mut Trail {
        let known = self.trails.iter().position(|trail| trail.key == key);
        let index = known.unwrap_or_else(|| {
            self.trails.push(Trail::new(key, self.now));
            self.trails.len() - 1
        });
        &mut self.trails[index]
    }

    /// The gun of a CIWS goes on for a moment after each of its rounds.
    fn burst(&mut self, noise: Noise, scene: &Scene) {
        if !self.is_known(&noise, scene) {
            return;
        }
        let is_here = |trail: &&mut Trail| {
            let mut places = trail.path.iter().rev();
            trail.key.0 == Kind::Ciws
                && places
                    .next()
                    .is_some_and(|last| last.position.distance(noise.position) < 30.0)
        };
        let now = self.now;
        let until = now + f64::from(BURST * scene.time_scale.max(1.0));
        let known = self.trails.iter_mut().find(is_here);
        let trail = match known {
            Some(trail) => trail,
            None => {
                self.bursts += 1;
                self.trail((Kind::Ciws, self.bursts))
            }
        };
        trail.until = until;
        trail.note(Place {
            time: now,
            position: noise.position,
            sounds: true,
        });
    }

    /// How everything that goes on arrives now, the loudest first.
    fn listen(&mut self, elapsed: f32, dt: f32, scene: &Scene, ears: &Ears) -> Vec<Going> {
        let now = self.now;
        // The camera was put somewhere else, so nothing has really passed it.
        let has_jumped = self.before.distance(ears.position) > SEARCHED;
        let mut booms = Vec::new();
        let mut all = Vec::new();
        self.trails
            .retain(|trail| !trail.is_over(ears.position, now));
        for trail in &mut self.trails {
            let kind = trail.key.0;
            let Some(arrival) = trail.arriving(ears.position, now) else {
                trail.heard = None;
                continue;
            };
            let before = trail.heard.replace(arrival.time);
            let closing = ears.closing(&arrival);
            let speed = arrival.velocity.length();
            // Everything that it sent out in a while arrives at once.
            let skipped =
                before.is_none_or(|before| arrival.time - before > f64::from(dt) * 1.5 + STEP);
            if skipped && !has_jumped && speed > SPEED_OF_SOUND && closing > 0.5 * SPEED_OF_SOUND {
                booms.push(Noise {
                    kind: Kind::SonicBoom,
                    position: arrival.position,
                    strength: 1.0,
                });
            }
            let distance = arrival.position.distance(ears.position);
            let mut heard = ears.hear(kind, trail.strength, arrival.position, distance);
            if heard.loudness() < SILENT {
                continue;
            }
            heard.pitch = ears.pitch(&arrival);
            trail.until_look -= elapsed;
            if trail.until_look <= 0.0 {
                trail.until_look = LOOK_AGAIN;
                trail.is_behind_land = is_behind_land(scene, arrival.position);
            }
            if trail.is_behind_land {
                heard = heard.weakened(BEHIND_LAND);
            }
            let start = arrival.time - trail.began;
            all.push((trail.key, start as f32, heard));
        }
        for boom in booms {
            self.play(boom, None, scene, ears);
        }
        all.sort_by(|a, b| b.2.loudness().total_cmp(&a.2.loudness()));
        all.truncate(MOST_GOING_ON);
        all
    }

    fn go_on_with(&mut self, going_on: Vec<Going>) {
        let before = std::mem::take(&mut self.playing);
        for (key, start, heard) in going_on {
            let Some(recording) = self.recording(key.0) else {
                continue;
            };
            let start = match key.0.reach().way {
                Way::StartUp => (start * RATE) as usize,
                // Not all in step, or two of the same would sound like one.
                _ => key.1 as usize * 7919 * 13 % recording.len().max(1),
            };
            self.send(Message::On(key, recording, start, heard));
            self.playing.push(key);
        }
        for key in before {
            if !self.playing.contains(&key) {
                self.send(Message::Off(key));
            }
        }
    }

    /// Does the player's side know that something is there which makes a noise? The
    /// camera must not give away anything else.
    fn is_known(&self, noise: &Noise, scene: &Scene) -> bool {
        if !scene.has_fog() || noise.kind == Kind::Thunder {
            return true;
        }
        let distance = |place: Vec3| place.distance(noise.position);
        let mut ships = scene.fleet.ships.iter().enumerate();
        let is_near_ship = ships.any(|(number, ship)| {
            let reach = match (scene.is_own(number), scene.is_merchant(number)) {
                (true, _) => EARSHOT,
                // They tell everybody what happens to them.
                (_, true) => NEARBY,
                _ => return false,
            };
            distance(ship.world_position()) < reach
        });
        // Only what is known has a trail.
        let is_near_trail = || {
            let mut trails = self.trails.iter().filter_map(|trail| trail.path.back());
            trails.any(|last| self.now - last.time < 1.0 && distance(last.position) < NEARBY)
        };
        let is_near_contact = || {
            let mut contacts = scene.battle.picture(Side::Ally).contacts.iter();
            contacts.any(|contact| {
                // It would tell which of the fishing boats are armed.
                let is_innocent = contact
                    .class
                    .is_none_or(|class| class == ShipClass::Fishing)
                    && contact.standing != Standing::Hostile;
                let place = Vec3::new(contact.position.x, noise.position.y, contact.position.y);
                !is_innocent && contact.age < FRESH && distance(place) < NEARBY + contact.error
            })
        };
        is_near_ship || is_near_trail() || is_near_contact()
    }

    fn send_off(&mut self, noise: Noise, scene: &Scene, ears: &Ears) {
        let distance = noise.position.distance(ears.position);
        if self.coming.len() < MOST_WAITING && distance < noise.kind.reach().far {
            self.coming.push(Coming {
                noise,
                left: distance / SPEED_OF_SOUND,
                is_known: self.is_known(&noise, scene),
                again: None,
            });
        }
    }

    fn arrive(&mut self, dt: f32, scene: &Scene, ears: &Ears) {
        let mut arrived = Vec::new();
        self.coming.retain_mut(|coming| {
            coming.left -= dt;
            let is_here = coming.left <= 0.0;
            if is_here {
                arrived.push((coming.noise, coming.is_known, coming.again));
            }
            !is_here
        });
        for (noise, is_known, again) in arrived {
            if is_known || self.is_known(&noise, scene) {
                self.play(noise, again, scene, ears);
            }
        }
    }

    fn play(
        &mut self,
        mut noise: Noise,
        again: Option<([f32; 2], f32)>,
        scene: &Scene,
        ears: &Ears,
    ) {
        let distance = noise.position.distance(ears.position);
        let distance = again.map_or(distance, |(_, way)| way);
        if noise.kind == Kind::Explosion && distance > FAR {
            noise.kind = Kind::ExplosionFar;
        }
        let mut heard = ears.hear(noise.kind, noise.strength, noise.position, distance);
        if let Some((rest, _)) = again {
            heard = heard.weakened(rest);
        } else {
            let since = &mut self.since[noise.kind as usize];
            if *since < TOGETHER || heard.loudness() < SILENT {
                return;
            }
            *since = 0.0;
            if noise.kind.is_loud() {
                self.repeat(noise, distance, ears);
            }
            if is_behind_land(scene, noise.position) {
                heard = heard.weakened(BEHIND_LAND);
            }
        }
        if heard.loudness() < SILENT {
            return;
        }
        // No two of them are quite the same.
        heard.pitch = self.random.range(0.95, 1.05);
        if let Some(recording) = self.recording(noise.kind) {
            self.send(Message::Once(recording, heard));
        }
    }

    /// What comes back from the hills, and what the air scatters on a long way.
    fn repeat(&mut self, noise: Noise, distance: f32, ears: &Ears) {
        let mut again = Vec::new();
        for slope in &self.slopes {
            let way = noise.position.distance(*slope) + slope.distance(ears.position);
            again.push((*slope, ECHO, way));
        }
        if distance > ROLLS_FROM {
            for i in 1..=ROLLS {
                let late = distance * ROLLS_FOR * i as f32 * self.random.range(0.5, 1.0);
                let rest = ROLL / i as f32;
                again.push((
                    noise.position,
                    [rest, rest],
                    distance + late * SPEED_OF_SOUND,
                ));
            }
        }
        for (position, rest, way) in again {
            let late = (way - distance) / SPEED_OF_SOUND;
            if late > EARLIEST_ECHO && self.coming.len() < MOST_WAITING {
                self.coming.push(Coming {
                    noise: Noise { position, ..noise },
                    left: late,
                    is_known: true,
                    again: Some((rest, way)),
                });
            }
        }
    }

    fn search_slopes(&mut self, elapsed: f32, scene: &Scene, ears: &Ears) {
        self.until_search -= elapsed;
        let has_moved = self.searched_from.distance(ears.position) > SEARCHED;
        if !has_moved || self.until_search > 0.0 {
            return;
        }
        self.until_search = SEARCH;
        self.searched_from = ears.position;
        let origin = ears.position.with_y(ears.position.y.max(20.0));
        self.slopes.clear();
        for i in 0..DIRECTIONS {
            let angle = i as f32 / DIRECTIONS as f32 * std::f32::consts::TAU;
            let direction = Vec3::new(angle.cos(), 0.0, angle.sin());
            let ray = Ray { origin, direction };
            if let Some(distance) = scene.ground_on(&ray, ECHOES_FROM) {
                self.slopes.push(origin + direction * distance);
            }
        }
    }

    fn has_recording(&self, kind: Kind) -> bool {
        let has = |kind| self.recordings.iter().any(|(other, _)| *other == kind);
        has(kind) || kind.instead().is_some_and(has)
    }

    /// Any that fits.
    fn recording(&mut self, kind: Kind) -> Option<Recording> {
        let fits = |(other, _): &&(Kind, Recording)| *other == kind;
        let count = self.recordings.iter().filter(fits).count();
        if count == 0 {
            return self.recording(kind.instead()?);
        }
        // Always the same one if it goes on.
        let place = match kind.reach().way {
            Way::Once => (self.random.next() * count as f32) as usize % count,
            _ => 0,
        };
        let mut fitting = self.recordings.iter().filter(fits);
        fitting.nth(place).map(|(_, recording)| recording.clone())
    }

    fn send(&self, message: Message) {
        // Fails only if the device is gone, and then nobody is listening.
        let _ = self.messages.send(message);
    }

    fn watch_the_sky(&mut self, scene: &Scene, ears: &Ears) {
        let bolt = scene.environment.bolt();
        if let Some(bolt) = bolt.filter(|_| !self.has_bolt) {
            let position = Vec3::new(bolt.position.x, 0.0, bolt.position.y);
            let noise = Noise {
                kind: Kind::Thunder,
                position,
                strength: 1.0,
            };
            self.send_off(noise, scene, ears);
        }
        self.has_bolt = bolt.is_some();
    }

    /// The crews hear their own sonar through the hull.
    fn ping(&mut self, elapsed: f32, scene: &Scene, ears: &Ears) {
        self.until_ping -= elapsed;
        if self.until_ping > 0.0 {
            return;
        }
        let ships = scene.fleet.ships.iter().enumerate();
        let ships = ships.filter(|(ship, _)| scene.is_own(*ship) && scene.fleet.sonar_on(*ship));
        let places = ships.map(|(_, ship)| ship.world_position());
        let distance = |place: &Vec3| place.distance_squared(ears.position);
        if let Some(position) = places.min_by(|a, b| distance(a).total_cmp(&distance(b))) {
            self.until_ping = PING;
            let noise = Noise {
                kind: Kind::SonarPing,
                position,
                strength: 1.0,
            };
            self.play(noise, None, scene, ears);
        }
    }
}

/// Something that goes on, for how many seconds it has, and how it is heard.
type Going = (Key, f32, Heard);

/// The weather.
fn around(scene: &Scene, ears: &Ears) -> Vec<Going> {
    let wind = scene.environment.wind_now.length() / STORM;
    let rain = scene.environment.rain.clamp(0.0, 1.0);
    let noises = [
        (Kind::Wind, (0.1 + wind).min(1.0)),
        (Kind::Rain, rain.sqrt()),
    ];
    noises
        .into_iter()
        .filter(|(_, strength)| *strength > 0.0)
        .map(|(kind, strength)| {
            let heard = Heard {
                gains: [strength * kind.reach().loudness; 2],
                clear: ears.clear,
                pitch: 1.0,
            };
            ((kind, 0), 0.0, heard)
        })
        .collect()
}

fn is_behind_land(scene: &Scene, place: Vec3) -> bool {
    // A bit higher, because noises bend around small things.
    !scene.can_see(place.with_y(place.y.max(0.0) + 15.0))
}

/// Where the player listens.
struct Ears {
    position: Vec3,
    /// Only while they fly along with a plane. Moving the camera doesn't count.
    velocity: Vec3,
    right: Vec3,
    clear: f32,
    /// Quieter while the clock runs fast, or there would be no end to the noise.
    hush: f32,
}

impl Ears {
    fn of(scene: &Scene) -> Self {
        let camera = &scene.camera;
        let is_below = camera.position.y < 0.0;
        let plane = scene.fleet.plane_of(Side::Ally);
        let plane = plane.filter(|_| scene.is_watching());
        Self {
            position: camera.position,
            velocity: plane.map_or(Vec3::ZERO, |plane| plane.velocity),
            right: camera.forward().cross(Vec3::Y).normalize_or(Vec3::X),
            clear: if is_below { BELOW_THE_SEA } else { 1.0 },
            hush: 1.0 / scene.time_scale.max(1.0).sqrt(),
        }
    }

    /// `distance` is the way that it has come: longer than to `position` for echoes.
    fn hear(&self, kind: Kind, strength: f32, position: Vec3, distance: f32) -> Heard {
        let reach = kind.reach();
        let way = position - self.position;
        let left_of_it = (reach.near / (reach.near + distance)).powf(FALLOFF)
            * (1.0 - distance / reach.far).max(0.0);
        let loudness = reach.loudness * strength * self.hush * left_of_it;
        // What is close surrounds the ears. Nothing is heard on one side only.
        let aside = way.normalize_or_zero().dot(self.right) * (way.length() / 60.0).min(1.0) * 0.75;
        Heard {
            gains: [1.0 - aside, 1.0 + aside]
                .map(|side| loudness * equal_power(side * 0.5) * std::f32::consts::SQRT_2),
            clear: self.clear / (1.0 + distance / DULL),
            pitch: 1.0,
        }
    }

    /// Metres per second at which the source came towards here.
    fn closing(&self, arrival: &Arrival) -> f32 {
        let towards = (self.position - arrival.position).normalize_or_zero();
        arrival.velocity.dot(towards)
    }

    /// The Doppler effect.
    fn pitch(&self, arrival: &Arrival) -> f32 {
        let towards = (self.position - arrival.position).normalize_or_zero();
        let fleeing = self.velocity.dot(towards);
        let squeezed = (SPEED_OF_SOUND - self.closing(arrival)).max(1.0);
        ((SPEED_OF_SOUND - fleeing) / squeezed).clamp(PITCH[0], PITCH[1])
    }
}

/// The recordings in a folder. Those with unknown names are reported.
fn files(dir: &Path) -> Vec<(Kind, PathBuf)> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut files: Vec<_> = files.map(|entry| entry.path()).collect();
    files.sort();
    files.retain(|file| {
        let extension = file.extension().and_then(|extension| extension.to_str());
        extension.is_some_and(|e| EXTENSIONS.contains(&e.to_lowercase().as_str()))
    });
    let find = |file: PathBuf| {
        let kind = Kind::of(&file);
        if kind.is_none() {
            let names = Kind::ALL.map(|kind| kind.reach().name).join(", ");
            let file = file.display();
            eprintln!("warning: {file} won't be played: its name should begin with one of {names}");
        }
        Some((kind?, file))
    };
    files.into_iter().filter_map(find).collect()
}

/// One channel, because it gets its direction from where it comes from.
fn read(file: &Path, way: Way) -> anyhow::Result<Vec<f32>> {
    let mut decoder = DecoderBuilder::new_f32()
        .channels(1)
        .sample_rate(SampleRate::Sr48000)
        .from_file(file)?;
    let mut samples = vec![0.0; LONGEST * RATE as usize];
    let mut count = 0;
    while count < samples.len() {
        match decoder.read_pcm_frames_into(&mut samples[count..]) {
            Ok(frames) if frames > 0 => count += frames,
            _ => break,
        }
    }
    samples.truncate(count);
    let start = samples.iter().position(|sample| sample.abs() > PAUSE);
    let Some(start) = start else {
        anyhow::bail!("there is nothing in it");
    };
    let end = samples
        .iter()
        .rposition(|sample| sample.abs() > PAUSE * 0.1);
    let samples = &samples[start..end.map_or(count, |end| end + 1)];
    Ok(match way {
        Way::On | Way::Around => without_a_gap(&evened_out(samples)),
        Way::StartUp => start_up(samples),
        Way::Once => {
            let peak = samples.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
            samples.iter().map(|sample| sample * PEAK / peak).collect()
        }
    })
}

/// How loud it is on average.
fn average(samples: &[f32]) -> f32 {
    let square: f32 = samples.iter().map(|sample| sample * sample).sum();
    (square / samples.len().max(1) as f32).sqrt().max(1e-4)
}

/// Take away what the recording has of coming closer and going away.
fn evened_out(samples: &[f32]) -> Vec<f32> {
    let piece = (EVEN * RATE) as usize;
    let usual = average(samples);
    let pieces = samples.chunks(piece);
    let gains = pieces.map(|piece| (usual / average(piece)).clamp(1.0 / EVEN_BY, EVEN_BY));
    let gains: Vec<f32> = gains.collect();
    let gain = |i: usize| {
        // From the middle of one piece to the middle of the next.
        let place = (i as f32 / piece as f32 - 0.5).max(0.0);
        let before = gains[place as usize];
        let after = gains.get(place as usize + 1).unwrap_or(&before);
        before + (after - before) * place.fract()
    };
    let samples = samples.iter().enumerate();
    samples.map(|(i, sample)| sample * gain(i)).collect()
}

/// As loud at the end as the noise that comes after it, and fades into that.
fn start_up(samples: &[f32]) -> Vec<f32> {
    let fade = (START_UP_FADE * RATE) as usize;
    let length = samples.len().min((START_UP * RATE) as usize + fade);
    let samples = &samples[..length];
    let end = length.saturating_sub(fade);
    let gain = AVERAGE / average(&samples[end.saturating_sub(fade)..]);
    let left = |i: usize| ((length - i) as f32 / fade as f32).min(1.0);
    let samples = samples.iter().enumerate();
    samples
        .map(|(i, sample)| sample * gain * equal_power(left(i)))
        .collect()
}

/// Blend the end into the beginning, so that nobody hears it start again.
fn without_a_gap(samples: &[f32]) -> Vec<f32> {
    let overlap = ((OVERLAP * RATE) as usize).min(samples.len() / 3);
    let length = samples.len() - overlap;
    let gain = AVERAGE / average(samples);
    let blend = |i: usize| {
        if i >= overlap {
            return samples[i];
        }
        let share = i as f32 / overlap as f32;
        samples[i] * equal_power(share) + samples[length + i] * equal_power(1.0 - share)
    };
    (0..length).map(|i| blend(i) * gain).collect()
}

/// What something faster than sound leaves behind: the air is pressed together,
/// pulled apart, and lets go. A short rumble follows.
fn bang() -> Vec<f32> {
    let mut random = Random::new(343);
    let crack = 0.012;
    let mut rumble = 0.0;
    let samples = (0..(RATE * 0.9) as usize).map(|i| {
        let seconds = i as f32 / RATE;
        let wave = match seconds < crack {
            true => (1.0 - 2.0 * seconds / crack) * (seconds / 0.0004).min(1.0),
            false => 0.0,
        };
        rumble += (random.spread() - rumble) * 0.06;
        let tail = rumble * 2.5 * (-seconds * 7.0).exp() * (seconds / 0.02).min(1.0);
        (wave * 0.9 + tail).clamp(-1.0, 1.0) * PEAK
    });
    samples.collect()
}

struct Voice {
    recording: Recording,
    /// In samples. It lies between two of them if the pitch isn't as recorded.
    at: f64,
    heard: Heard,
    /// What is played now, on the way to `heard`.
    gains: [f32; 2],
    pitch: f32,
    /// What is left after the high notes were taken away.
    dull: f32,
}

impl Voice {
    fn new(recording: Recording, start: usize, heard: Heard, gains: [f32; 2]) -> Self {
        Self {
            recording,
            at: start as f64,
            pitch: heard.pitch,
            heard,
            gains,
            dull: 0.0,
        }
    }

    fn is_over(&self) -> bool {
        self.at >= self.recording.len() as f64
    }

    /// Add what it plays next to `sum`.
    fn next(&mut self, repeats: bool, sum: &mut [f32; 2]) {
        let length = self.recording.len();
        if repeats && self.is_over() {
            self.at %= length as f64;
        }
        let index = self.at as usize;
        let Some(first) = self.recording.get(index) else {
            return;
        };
        let second = match self.recording.get(index + 1) {
            Some(second) => second,
            None if repeats => &self.recording[0],
            None => first,
        };
        let sample = first + (second - first) * self.at.fract() as f32;
        self.at += f64::from(self.pitch);
        self.pitch += (self.heard.pitch - self.pitch) * (1.0 / (GLIDE * RATE));
        self.dull += (sample - self.dull) * self.heard.clear;
        let step = 1.0 / (FADE * RATE);
        for ((gain, wanted), sum) in self.gains.iter_mut().zip(self.heard.gains).zip(sum) {
            *gain += (wanted - *gain).clamp(-step, step);
            *sum += *gain * self.dull;
        }
    }
}

/// The side of the sound device, which must never have to wait.
pub struct Stream {
    messages: Receiver<Message>,
    voices: Vec<Voice>,
    going_on: Vec<(Key, Voice)>,
    /// How loud it was a moment ago.
    peak: f32,
}

impl Stream {
    /// Call it before every piece.
    pub fn catch_up(&mut self) {
        self.voices.retain(|voice| !voice.is_over());
        self.going_on
            .retain(|(_, voice)| voice.heard.loudness() > 0.0 || voice.gains != [0.0; 2]);
        while let Ok(message) = self.messages.try_recv() {
            match message {
                Message::Once(recording, heard) => {
                    let voice = Voice::new(recording, 0, heard, heard.gains);
                    if self.voices.len() < MOST_VOICES {
                        self.voices.push(voice);
                        continue;
                    }
                    let loudness = |voice: &Voice| voice.heard.loudness();
                    let mut quietest = 0;
                    for i in 1..self.voices.len() {
                        if loudness(&self.voices[i]) < loudness(&self.voices[quietest]) {
                            quietest = i;
                        }
                    }
                    if loudness(&self.voices[quietest]) < loudness(&voice) {
                        self.voices[quietest] = voice;
                    }
                }
                Message::On(key, recording, start, heard) => {
                    let mut known = self.going_on.iter_mut();
                    if let Some((_, voice)) = known.find(|(other, _)| *other == key) {
                        voice.heard = heard;
                    } else if self.going_on.len() < self.going_on.capacity() {
                        let voice = Voice::new(recording, start, heard, [0.0; 2]);
                        self.going_on.push((key, voice));
                    }
                }
                Message::Off(key) => {
                    let mut known = self.going_on.iter_mut();
                    if let Some((_, voice)) = known.find(|(other, _)| *other == key) {
                        voice.heard.gains = [0.0; 2];
                    }
                }
            }
        }
    }

    /// Left and right.
    pub fn next(&mut self) -> [f32; 2] {
        let mut sum = [0.0; 2];
        for voice in &mut self.voices {
            voice.next(false, &mut sum);
        }
        for ((kind, _), voice) in &mut self.going_on {
            // Start-ups are the only ones here with an end.
            let is_start = matches!(kind, Kind::HelicopterStartup | Kind::TurbineStartup);
            voice.next(!is_start, &mut sum);
        }
        let peak = sum[0].abs().max(sum[1].abs());
        self.peak = peak.max(self.peak * (1.0 - 1.0 / (RECOVERY * RATE)));
        let gain = (LOUDEST / self.peak.max(LOUDEST)).min(1.0);
        sum.map(|sample| sample * gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::tests::fleets;
    use crate::data::Level;
    use crate::environment::Environment;

    fn noise(kind: Kind, position: Vec3) -> Noise {
        Noise {
            kind,
            position,
            strength: 1.0,
        }
    }

    /// With a recording of every kind that is one second long.
    fn everything() -> (Noises, Stream) {
        let (sender, loading) = channel();
        for kind in Kind::ALL {
            let recording = Arc::new(vec![0.5; RATE as usize]);
            sender.send((kind, recording)).unwrap();
        }
        Noises::with(loading)
    }

    fn listen_at(position: Vec3) -> Ears {
        Ears {
            position,
            velocity: Vec3::ZERO,
            right: Vec3::X,
            clear: 1.0,
            hush: 1.0,
        }
    }

    /// Something that flies east at this speed, past the ears after ten seconds and
    /// 100 m away from them. Returns what is heard at each time.
    fn pass(speed: f32, times: &[f64]) -> Vec<Option<(Arrival, f32)>> {
        let ears = listen_at(Vec3::ZERO);
        let mut trail = Trail::new((Kind::MissileFlying, 1), 0.0);
        let mut heard = Vec::new();
        let mut times = times.iter().peekable();
        for i in 0..4000 {
            let time = f64::from(i) * 0.01;
            let x = speed * (time as f32 - 10.0);
            trail.note(Place {
                time,
                position: Vec3::new(x, 100.0, 0.0),
                sounds: true,
            });
            if times.next_if(|wanted| time >= **wanted).is_some() {
                let arrival = trail.arriving(ears.position, time);
                heard.push(arrival.map(|arrival| (arrival, ears.pitch(&arrival))));
            }
        }
        assert!(
            trail.path.len() < 500,
            "it only remembers a place now and then"
        );
        heard
    }

    #[test]
    fn files_are_recognised_by_their_names() {
        let of = |name: &str| Kind::of(Path::new(name));
        assert_eq!(of("missile_launch.mp3"), Some(Kind::MissileLaunch));
        assert_eq!(of("a/Missile-Launch 02.wav"), Some(Kind::MissileLaunch));
        assert_eq!(of("explosion_far_1.wav"), Some(Kind::ExplosionFar));
        assert_eq!(of("helicopter_startup.mp3"), Some(Kind::HelicopterStartup));
        assert_eq!(of("posidon_fly.mp3"), Some(Kind::Jet));
        assert_eq!(of("ciws_fire.mp3"), Some(Kind::Ciws));
        assert_eq!(of("fireworks.wav"), None);
        assert_eq!(of("doorbell.wav"), None);
        for (i, kind) in Kind::ALL.into_iter().enumerate() {
            assert_eq!(of(&format!("{}_1.wav", kind.reach().name)), Some(kind));
            assert_eq!(kind as usize, i, "they are counted in this order");
        }
        assert!(files(Path::new("no/such/folder")).is_empty());
    }

    #[test]
    fn close_noises_are_louder_and_come_from_their_side() {
        let ears = listen_at(Vec3::ZERO);
        let hear = |x: f32| {
            let place = Vec3::new(x, 0.0, -500.0);
            ears.hear(Kind::Gun, 1.0, place, place.length())
        };
        let [left, right] = hear(400.0).gains;
        assert!(right > left && left > 0.0);
        assert_eq!(hear(-400.0).gains, [right, left]);
        assert!(hear(4000.0).loudness() < right * 0.5);
        assert!(hear(4000.0).clear < hear(400.0).clear);
        assert_eq!(hear(50_000.0).loudness(), 0.0);
    }

    #[test]
    fn missiles_are_heard_from_far_away() {
        let ears = listen_at(Vec3::ZERO);
        let hear = |kind, distance| {
            let place = Vec3::X * distance;
            ears.hear(kind, 1.0, place, distance).loudness()
        };
        assert!(hear(Kind::MissileFlying, 8_000.0) > SILENT * 10.0);
        assert!(hear(Kind::MissileLaunch, 15_000.0) > SILENT * 10.0);
        assert!(hear(Kind::Explosion, 25_000.0) > SILENT * 10.0);
    }

    #[test]
    fn missiles_sound_higher_while_they_come_closer() {
        let heard = pass(240.0, &[8.0, 10.3, 20.0]);
        let pitch = |i: usize| heard[i].unwrap().1;
        // 343 / (343 - 240) and 343 / (343 + 240).
        assert!((pitch(0) - 3.33).abs() < 0.1, "{}", pitch(0));
        assert!((pitch(1) - 1.0).abs() < 0.4, "{}", pitch(1));
        assert!((pitch(2) - 0.588).abs() < 0.02, "{}", pitch(2));
        // What is heard was sent out earlier, where the missile isn't any more.
        let arrival = heard[2].unwrap().0;
        assert!(arrival.position.x < 240.0 * 10.0 - 500.0);
    }

    #[test]
    fn nothing_warns_of_a_missile_that_is_faster_than_sound() {
        let heard = pass(1000.0, &[5.0, 9.9, 10.5, 15.0]);
        assert!(heard[0].is_none() && heard[1].is_none());
        assert!(heard[2].is_some());
        assert!((heard[3].unwrap().1 - 0.255).abs() < 0.02);
    }

    #[test]
    fn distant_noises_arrive_later() {
        let (mut noises, mut stream) = everything();
        let mut scene = Scene::new();
        scene.camera.position = Vec3::new(0.0, 20.0, 0.0);
        let shot = noise(Kind::Splash, Vec3::new(2400.0, 20.0, 0.0));
        noises.update(0.0, vec![shot], Some(&scene));
        for _ in 0..6 {
            noises.update(1.0, Vec::new(), Some(&scene));
        }
        stream.catch_up();
        assert!(stream.voices.is_empty());
        // Not while the clock stands still.
        scene.paused = true;
        noises.update(5.0, Vec::new(), Some(&scene));
        stream.catch_up();
        assert!(stream.voices.is_empty());
        scene.paused = false;
        noises.update(1.5, Vec::new(), Some(&scene));
        stream.catch_up();
        assert_eq!(stream.voices.len(), 1);
    }

    #[test]
    fn slopes_send_back_echoes() {
        let (mut noises, mut stream) = everything();
        let mut scene = Scene::new();
        scene.camera.position = Vec3::new(0.0, 20.0, 0.0);
        let shot = noise(Kind::Gun, Vec3::new(0.0, 20.0, 0.0));
        noises.update(0.1, Vec::new(), Some(&scene));
        assert!(noises.slopes.is_empty(), "there is only the sea");
        noises.slopes = vec![Vec3::new(1715.0, 20.0, 0.0)];
        noises.update(0.1, vec![shot], Some(&scene));
        stream.catch_up();
        assert_eq!(stream.voices.len(), 1);
        let direct = stream.voices[0].heard.loudness();
        noises.update(9.0, Vec::new(), Some(&scene));
        assert_eq!(noises.coming.len(), 1, "there and back in ten seconds");
        stream.voices.clear();
        noises.update(1.5, Vec::new(), Some(&scene));
        stream.catch_up();
        assert_eq!(stream.voices.len(), 1);
        assert!(stream.voices[0].heard.loudness() < direct * 0.5);
        assert!(noises.coming.is_empty(), "echoes have no echoes");
    }

    #[test]
    fn it_is_silent_in_the_menus() {
        let (mut noises, mut stream) = everything();
        let mut scene = Scene::new();
        scene.environment.wind_now = glam::Vec2::new(12.0, 0.0);
        noises.update(0.1, Vec::new(), Some(&scene));
        stream.catch_up();
        let loudest = |stream: &mut Stream| {
            (0..RATE as usize)
                .map(|_| stream.next()[0].abs())
                .fold(0.0, f32::max)
        };
        assert!(loudest(&mut stream) > 0.01, "there is wind");
        let shot = noise(Kind::Gun, scene.camera.position);
        noises.update(0.1, vec![shot], None);
        stream.catch_up();
        loudest(&mut stream);
        assert_eq!(loudest(&mut stream), 0.0);
        stream.catch_up();
        assert!(stream.voices.is_empty() && stream.going_on.is_empty());
    }

    #[test]
    fn the_player_hears_nothing_that_their_side_does_not_know() {
        let mut scene = Scene::new();
        scene.environment = Environment::new(&Level::default(), 0.0);
        scene.fleet = fleets(2, 30_000.0);
        let place = |ship: usize| scene.fleet.ships[ship].world_position();
        let at = |ship: usize| noise(Kind::Gun, place(ship) + Vec3::X * 200.0);
        let own = (0..scene.fleet.ships.len()).find(|ship| scene.is_own(*ship));
        let other = (0..scene.fleet.ships.len()).find(|ship| !scene.is_own(*ship));
        let (mut noises, _stream) = everything();
        assert!(noises.is_known(&at(own.unwrap()), &scene));
        // Even with the camera right next to it.
        let hidden = at(other.unwrap());
        scene.camera.position = place(other.unwrap());
        assert!(!noises.is_known(&hidden, &scene));
        for _ in 0..20 {
            noises.update(0.1, vec![hidden], Some(&scene));
        }
        let ears = Ears::of(&scene);
        assert!(noises.listen(0.1, 0.1, &scene, &ears).is_empty());
        // The engines of their own ships can be heard next to them.
        scene.camera.position = scene.fleet.ships[own.unwrap()].world_position() + Vec3::Y * 20.0;
        for _ in 0..20 {
            noises.update(0.1, Vec::new(), Some(&scene));
        }
        let ears = Ears::of(&scene);
        let heard = noises.listen(0.1, 0.1, &scene, &ears);
        assert!(
            heard
                .iter()
                .any(|((kind, _), ..)| *kind == Kind::ShipEngine)
        );
    }

    #[test]
    fn a_salvo_does_not_hurt_the_ears() {
        let (mut noises, mut stream) = everything();
        let scene = Scene::new();
        for _ in 0..12 {
            let shot = noise(Kind::MissileLaunch, scene.camera.position);
            noises.update(0.06, vec![shot], Some(&scene));
        }
        stream.catch_up();
        assert!(stream.voices.len() > 8);
        let loudest = (0..5000).map(|_| stream.next()[0].abs());
        let loudest = loudest.fold(0.0, f32::max);
        assert!((0.5..=LOUDEST + 0.001).contains(&loudest), "{loudest}");
    }

    #[test]
    fn repeating_recordings_have_no_gap_and_stay_equally_loud() {
        let wave = |i: usize| (i as f32 * 0.05).sin() * 0.1 * (1.0 + i as f32 / RATE);
        let samples: Vec<f32> = (0..RATE as usize * 4).map(wave).collect();
        let looped = without_a_gap(&evened_out(&samples));
        let jump = looped[0] - looped[looped.len() - 1];
        assert!(jump.abs() < 0.05, "{jump}");
        let second = RATE as usize;
        let start = average(&looped[second..second * 2]);
        let end = average(&looped[second * 2..second * 3]);
        assert!((start / end - 1.0).abs() < 0.15, "{start} {end}");
    }

    #[test]
    fn our_recordings_can_be_played() {
        for (kind, file) in files(Path::new(SOUNDS_DIR)) {
            let samples = read(&file, kind.reach().way).unwrap();
            assert!(samples.len() > 1000, "{}", file.display());
            assert!(samples.iter().all(|sample| sample.is_finite()));
        }
    }
}
