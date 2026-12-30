//! Background music. Every recording in `assets/audio` has a file of the same name
//! next to it that says what it is for, and the game picks any that fits:
//!
//! `{ "class": "battle", "low": 0, "medium": 502, "high": 1046 }`
//!
//! Music for battles follows them: it has a calm, a tense and a hectic part, which
//! start at these seconds. Without `medium` or `high` the calmer part goes on.
//!
//! Each part repeats for as long as it is needed. Jumping around in a recording
//! takes too long for the sound device to wait, so a thread stays a little ahead.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, ensure};
use maudio::audio::sample_rate::SampleRate;
use maudio::data_source::sources::decoder::{Decoder, DecoderBuilder, DecoderOps, Fs};
use serde::Deserialize;

use crate::combat::random::Random;
use crate::combat::weapons::Role;
use crate::data::{Side, read_json};
use crate::scene::Scene;

/// Samples per second, in each of two channels that take turns.
pub const RATE: u32 = 48_000;
const AUDIO_DIR: &str = "assets/audio";
pub const EXTENSIONS: [&str; 2] = ["mp3", "wav"];
/// Samples in one piece: 43 milliseconds.
const PIECE: usize = 4096;
/// Pieces that are worked out ahead. Has to last while a part starts again.
const AHEAD: usize = 20;
/// Seconds over which the end of a part turns into its beginning.
const OVERLAP: u64 = 4;
/// Seconds to go to a livelier part, and back to a calmer one.
const RISE: f32 = 2.5;
const FALL: f32 = 6.0;
/// Seconds until a track is silent before one of another class begins.
const LEAVE: f32 = 1.5;
/// Contacts that haven't been seen for this many seconds don't worry anybody.
const FRESH: f32 = 120.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Intensity {
    #[default]
    Low,
    /// Enemies were found.
    Medium,
    /// Missiles or torpedoes are on their way.
    High,
}

impl Intensity {
    /// Only depends on what the player knows. Otherwise the music would give
    /// away missiles that nobody has noticed yet.
    pub fn of(scene: &Scene) -> Self {
        let battle = &scene.battle;
        if battle.scenario.winner.is_some() {
            return Self::Low;
        }
        let mut flying = battle.projectiles.flying.iter();
        let missiles = flying.any(|missile| {
            matches!(
                missile.munition.role,
                Role::AntiShip | Role::Interceptor | Role::Torpedo
            ) && (missile.side == Side::Ally || missile.is_noticed_by(Side::Ally))
        });
        let mut contacts = battle.picture(Side::Ally).contacts.iter();
        if missiles {
            Self::High
        } else if contacts.any(|contact| contact.age < FRESH && scene.is_enemy(contact)) {
            Self::Medium
        } else {
            Self::Low
        }
    }
}

/// When a track may be played.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MusicType {
    /// On the home screen.
    Menu,
    /// In the game itself.
    Battle,
}

/// What the file next to a recording says about it.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    class: MusicType,
    /// Where each part starts, in seconds.
    #[serde(default)]
    low: f64,
    medium: Option<f64>,
    high: Option<f64>,
}

impl Track {
    fn load(file: &Path) -> anyhow::Result<Self> {
        let track: Self = read_json(file)?;
        let starts: Vec<f64> = track.starts().into_iter().flatten().collect();
        ensure!(
            starts[0] >= 0.0 && starts.windows(2).all(|pair| pair[0] < pair[1]),
            "{}: low, medium and high have to follow each other",
            file.display()
        );
        Ok(track)
    }

    fn starts(&self) -> [Option<f64>; 3] {
        [Some(self.low), self.medium, self.high]
    }
}

/// Plays until it is dropped.
pub struct Music {
    intensity: Arc<AtomicU8>,
    requests: Sender<MusicType>,
    playing: MusicType,
}

/// The end of the line that the sound device listens to.
pub struct Stream {
    pieces: Receiver<Vec<f32>>,
    /// Back to the thread, so that the device never has to free memory.
    empty: SyncSender<Vec<f32>>,
    piece: Vec<f32>,
    at: usize,
}

impl Music {
    pub fn start(mt: MusicType) -> (Self, Stream) {
        Self::start_from(PathBuf::from(AUDIO_DIR), mt)
    }

    fn start_from(dir: PathBuf, mt: MusicType) -> (Self, Stream) {
        let intensity = Arc::new(AtomicU8::new(Intensity::Low as u8));
        let (sender, pieces) = sync_channel(AHEAD);
        let (empty, returned) = sync_channel(AHEAD + 2);
        let (requests, requested) = channel();
        let worker = Worker {
            dir,
            requested,
            intensity: intensity.clone(),
            pieces: sender,
            returned,
        };
        std::thread::spawn(move || worker.run(mt));
        let stream = Stream {
            pieces,
            empty,
            piece: Vec::new(),
            at: 0,
        };
        let music = Self {
            intensity,
            requests,
            playing: mt,
        };
        (music, stream)
    }

    pub fn follow(&self, intensity: Intensity) {
        self.intensity.store(intensity as u8, Ordering::Relaxed);
    }

    /// Fade over to another class of music, if it isn't playing already.
    pub fn switch_to(&mut self, mt: MusicType) {
        if self.playing != mt {
            self.playing = mt;
            // Fails only if the thread is gone, and the music with it.
            let _ = self.requests.send(mt);
        }
    }
}

/// Works out the music on its own thread.
struct Worker {
    dir: PathBuf,
    requested: Receiver<MusicType>,
    intensity: Arc<AtomicU8>,
    pieces: SyncSender<Vec<f32>>,
    returned: Receiver<Vec<f32>>,
}

impl Worker {
    /// Until the device or the game is gone.
    fn run(self, mut class: MusicType) {
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        let mut random = Random::new(time.map_or(1, |time| time.subsec_nanos()));
        let mut last = None;
        loop {
            let Some((file, mut player)) = pick(&self.dir, class, last.as_deref(), &mut random)
            else {
                eprintln!(
                    "warning: there is no {class:?} music in {}",
                    self.dir.display()
                );
                // Silence, until something else is needed.
                let Ok(next) = self.requested.recv() else {
                    return;
                };
                class = next;
                continue;
            };
            last = Some(file);
            let mut next = None;
            while next.is_none() || !player.is_silent() {
                next = self.requested.try_iter().last().or(next);
                let part = self.intensity.load(Ordering::Relaxed) as usize;
                let mut piece = self.returned.try_recv().unwrap_or_default();
                piece.resize(PIECE, 0.0);
                player.fill(&mut piece, next.is_none().then_some(part));
                // Waits until there is room. Fails when the device is gone.
                if self.pieces.send(piece).is_err() {
                    return;
                }
            }
            class = next.unwrap_or(class);
        }
    }
}

/// Every recording in the folder that can be used, and what it is for. The
/// others are reported.
fn tracks(dir: &Path) -> Vec<(PathBuf, Track)> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut tracks = Vec::new();
    for file in files.map(|entry| entry.path()) {
        let extension = file.extension().and_then(|extension| extension.to_str());
        if !extension.is_some_and(|e| EXTENSIONS.contains(&e.to_lowercase().as_str())) {
            continue;
        }
        match Track::load(&file.with_extension("json")) {
            Ok(track) => tracks.push((file, track)),
            Err(e) => eprintln!("warning: {} won't be played: {e:#}", file.display()),
        }
    }
    tracks
}

/// Any track of this class, but not the `last` one again if there are others.
fn pick(
    dir: &Path,
    class: MusicType,
    last: Option<&Path>,
    random: &mut Random,
) -> Option<(PathBuf, Player)> {
    let mut tracks = tracks(dir);
    tracks.retain(|(_, track)| track.class == class);
    while !tracks.is_empty() {
        let is_new = |(file, _): &(PathBuf, Track)| Some(file.as_path()) != last;
        let new: Vec<usize> = (0..tracks.len()).filter(|&i| is_new(&tracks[i])).collect();
        let index = match new.len() {
            0 => 0,
            count => new[((random.next() * count as f32) as usize).min(count - 1)],
        };
        let (file, track) = tracks.swap_remove(index);
        match Player::open(&file, &track) {
            Ok(player) => return Some((file, player)),
            Err(e) => eprintln!("warning: {e:#}"),
        }
    }
    None
}

impl Stream {
    /// Left and right. Silence if there is nothing to play yet.
    pub fn next(&mut self) -> [f32; 2] {
        if self.at >= self.piece.len() {
            let Ok(piece) = self.pieces.try_recv() else {
                return [0.0; 2];
            };
            let _ = self
                .empty
                .try_send(std::mem::replace(&mut self.piece, piece));
            self.at = 0;
        }
        let frame = [self.piece[self.at], self.piece[self.at + 1]];
        self.at += 2;
        frame
    }
}

/// Mixes the parts, from calm to hectic.
struct Player {
    parts: Vec<Part>,
    /// The part for each intensity.
    part_for: [usize; 3],
    /// How far each part has been faded in, 0 to 1.
    levels: Vec<f32>,
    scratch: Vec<f32>,
}

impl Player {
    fn open(file: &Path, track: &Track) -> anyhow::Result<Self> {
        Self::with_parts(file, track.starts())
            .with_context(|| format!("failed to play {}", file.display()))
    }

    /// The first one has to be there. Others that aren't are left out.
    fn with_parts(file: &Path, starts: [Option<f64>; 3]) -> anyhow::Result<Self> {
        let mut frames: Vec<u64> = Vec::new();
        let part_for = starts.map(|start| {
            frames.extend(start.map(|seconds| (seconds * f64::from(RATE)) as u64));
            frames.len().saturating_sub(1)
        });
        let parts = (0..frames.len()).map(|i| Part::open(file, frames[i], frames.get(i + 1)));
        Ok(Self {
            parts: parts.collect::<anyhow::Result<_>>()?,
            part_for,
            levels: vec![0.0; frames.len()],
            scratch: Vec::new(),
        })
    }

    fn is_silent(&self) -> bool {
        self.levels.iter().all(|level| *level == 0.0)
    }

    /// Play the next piece, on the way to the part for this intensity, or to
    /// silence.
    fn fill(&mut self, out: &mut [f32], intensity: Option<usize>) {
        out.fill(0.0);
        self.scratch.resize(out.len(), 0.0);
        let wanted = intensity.map(|intensity| self.part_for[intensity]);
        let loudest = self.levels.iter().rposition(|level| *level > 0.0);
        let seconds = match wanted {
            None => LEAVE,
            Some(wanted) if loudest.is_some_and(|now| now > wanted) => FALL,
            Some(_) => RISE,
        };
        let step = 1.0 / (seconds * RATE as f32);
        for (index, part) in self.parts.iter_mut().enumerate() {
            let level = &mut self.levels[index];
            let is_wanted = wanted == Some(index);
            if !is_wanted && *level == 0.0 {
                continue; // goes on from here when it is needed again
            }
            part.read(&mut self.scratch);
            let step = if is_wanted { step } else { -step };
            for (out, sample) in out.chunks_exact_mut(2).zip(self.scratch.chunks_exact(2)) {
                *level = (*level + step).clamp(0.0, 1.0);
                let volume = equal_power(*level);
                out[0] += sample[0] * volume;
                out[1] += sample[1] * volume;
            }
        }
    }
}

/// Two recordings that are faded like this are together as loud as each alone.
pub fn equal_power(share: f32) -> f32 {
    (share * std::f32::consts::FRAC_PI_2).sin()
}

/// A stretch of the recording that repeats without a gap. Counts in frames: one
/// sample for each of the two channels.
struct Part {
    decoder: Decoder<f32, Fs>,
    start: u64,
    end: u64,
    at: u64,
    /// The beginning, to blend into the end.
    head: Vec<f32>,
}

impl Part {
    /// Up to `end`, or up to the end of the file.
    fn open(file: &Path, start: u64, end: Option<&u64>) -> anyhow::Result<Self> {
        let mut decoder = DecoderBuilder::new_f32()
            .channels(2)
            .sample_rate(SampleRate::Sr48000)
            .from_file(file)?;
        let length = decoder.length_pcm()?;
        let end = end.map_or(length, |end| length.min(*end));
        let overlap = OVERLAP * u64::from(RATE);
        ensure!(
            start + overlap * 2 <= end,
            "the part from {} s on has to last at least {} s",
            start / u64::from(RATE),
            OVERLAP * 2
        );
        decoder.seek_to_pcm_frame(start)?;
        let mut head = vec![0.0; overlap as usize * 2];
        read(&mut decoder, &mut head);
        decoder.seek_to_pcm_frame(start)?;
        Ok(Self {
            decoder,
            start,
            end,
            at: start,
            head,
        })
    }

    /// Fills all of `out`.
    fn read(&mut self, out: &mut [f32]) {
        let overlap = self.head.len() as u64 / 2;
        let mut rest = out;
        while !rest.is_empty() {
            if self.at >= self.end {
                // Its beginning was already heard, blended into the end.
                self.at = self.start + overlap;
                let _ = self.decoder.seek_to_pcm_frame(self.at);
            }
            let frames = (self.end - self.at).min(rest.len() as u64 / 2);
            let (now, later) = rest.split_at_mut(frames as usize * 2);
            read(&mut self.decoder, now);
            let blend = self.end - overlap;
            for (i, frame) in now.chunks_exact_mut(2).enumerate() {
                let Some(into) = (self.at + i as u64).checked_sub(blend) else {
                    continue;
                };
                let share = into as f32 / overlap as f32;
                let (old, new) = (equal_power(1.0 - share), equal_power(share));
                for (channel, sample) in frame.iter_mut().enumerate() {
                    *sample = *sample * old + self.head[into as usize * 2 + channel] * new;
                }
            }
            self.at += frames;
            rest = later;
        }
    }
}

/// Fills `out`, with silence if the recording is over or broken.
fn read(decoder: &mut Decoder<f32, Fs>, out: &mut [f32]) {
    let mut done = 0;
    while done < out.len() {
        match decoder.read_pcm_frames_into(&mut out[done..]) {
            Ok(frames) if frames > 0 => done += frames * 2,
            _ => break,
        }
    }
    out[done..].fill(0.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recording of `levels`, each held for ten seconds.
    fn recording(name: &str, levels: &[f32]) -> std::path::PathBuf {
        let samples: Vec<u8> = levels
            .iter()
            .flat_map(|level| vec![(level * 32767.0) as i16; RATE as usize * 10])
            .flat_map(i16::to_le_bytes)
            .collect();
        let size = samples.len() as u32;
        let mut file = Vec::new();
        file.extend(b"RIFF");
        file.extend((36 + size).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16u32.to_le_bytes());
        file.extend([1, 0, 1, 0]); // PCM, one channel
        file.extend(RATE.to_le_bytes());
        file.extend((RATE * 2).to_le_bytes());
        file.extend([2, 0, 16, 0]);
        file.extend(b"data");
        file.extend(size.to_le_bytes());
        file.extend(samples);
        let path = std::env::temp_dir().join(format!("{name}-{}.wav", std::process::id()));
        std::fs::write(&path, file).unwrap();
        path
    }

    #[test]
    fn parts_repeat_and_blend_into_each_other() {
        let file = recording("music", &[0.1, 0.2, 0.4]);
        let mut player = Player::with_parts(&file, [0.0, 10.0, 20.0].map(Some)).unwrap();
        let mut play = |seconds: usize, wanted: usize| {
            let mut out = vec![0.0; seconds * RATE as usize * 2];
            out.chunks_mut(PIECE)
                .for_each(|p| player.fill(p, Some(wanted)));
            out
        };
        let range = |out: &[f32]| {
            let low = out.iter().copied().fold(f32::MAX, f32::min);
            (low, out.iter().copied().fold(f32::MIN, f32::max))
        };
        let second = RATE as usize * 2;

        let calm = play(30, 0);
        assert!(calm[0] < 0.001, "starts softly");
        // Three times around. It never stops, and never leaves its part. Equal
        // sounds become up to 1.42 times as loud while they blend.
        let (low, high) = range(&calm[3 * second..]);
        assert!(low > 0.095 && high < 0.145, "{low} {high}");

        let hectic = play(5, 2);
        assert!((range(&hectic[4 * second..]).1 - 0.4).abs() < 0.01);
        let jump = hectic.windows(3).map(|s| (s[2] - s[0]).abs());
        assert!(jump.fold(0.0, f32::max) < 0.01, "no clicks");

        let calm = play(8, 0);
        assert!(calm[second] > 0.3, "calms down slowly");
        assert!(range(&calm[7 * second..]).1 < 0.145);

        assert!(Player::with_parts(&file, [0.0, 3.0, 20.0].map(Some)).is_err());

        // Without a hectic part, the tense one goes on.
        let mut player = Player::with_parts(&file, [Some(0.0), Some(10.0), None]).unwrap();
        let mut out = vec![0.0; 4 * second];
        player.fill(&mut out, Some(2));
        assert!((out[4 * second - 1] - 0.2).abs() < 0.01);
        player.fill(&mut out[..2 * second], None);
        assert!(player.is_silent() && out[2 * second - 1] == 0.0);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn it_follows_what_the_player_knows() {
        use crate::combat::Battle;
        use crate::combat::projectiles::Target;
        use crate::combat::random::Random;
        use crate::data::{Catalog, Level};
        use crate::fleet::Fleet;
        use crate::ship::{Hull, Ship};
        use crate::waves::Sea;
        use glam::{Vec2, Vec3};
        use std::time::Duration;

        let (catalog, _) = Catalog::load();
        let ships = serde_json::json!([
            { "ship": "arleigh_burke", "position": [0, 0], "heading": 0, "group": "A" },
            { "ship": "arleigh_burke", "position": [0, -45000], "heading": 0, "group": "B" }
        ]);
        let groups = serde_json::json!([
            { "name": "A", "side": "ally", "radar": "passive" },
            { "name": "B", "side": "enemy", "radar": "passive" }
        ]);
        let level = Level {
            ships: serde_json::from_value(ships).unwrap(),
            groups: serde_json::from_value(groups).unwrap(),
            ..Level::default()
        };
        let mut scene = Scene::new();
        let ships = {
            let sea = Sea::now(&scene.environment, &[]);
            let definition = &catalog.ships["arleigh_burke"];
            let place = |(i, z)| {
                let place = Vec2::new(0.0, z);
                let mut ship = Ship::new(Hull::new(definition), i, place, 0.0, &sea);
                ship.equipment = catalog.arsenal.equip(definition, None).unwrap();
                ship
            };
            [(0, 0.0), (1, -45_000.0)].map(place)
        };
        scene.fleet = Fleet::new(ships.into(), Vec::new());
        assert!(scene.fleet.set_groups(&level).is_empty());
        scene.battle = Battle::new(Default::default(), &scene.fleet, 1);
        let run = |scene: &mut Scene, seconds: u32| {
            for _ in 0..seconds * 10 {
                scene.update(Duration::from_millis(100));
            }
            Intensity::of(scene)
        };
        assert_eq!(run(&mut scene, 5), Intensity::Low);

        // Beyond the horizon, so nobody on our side can know about it.
        let harpoon = catalog.arsenal.munition("harpoon");
        let mut random = Random::new(1);
        let mut launch = |scene: &mut Scene, side: Side, from: Vec3, aim: Vec2| {
            let target = Target::Ship {
                aim,
                velocity: Vec2::ZERO,
                locked: None,
            };
            let missiles = &mut scene.battle.projectiles;
            missiles.launch(side, 0, harpoon.clone(), from, Vec3::Y, target, &mut random);
        };
        let far = Vec3::new(0.0, 10.0, -45_000.0);
        launch(&mut scene, Side::Enemy, far, Vec2::new(40_000.0, -45_000.0));
        assert_eq!(run(&mut scene, 3), Intensity::Low, "that gave it away");

        // Now our radar can see the ship.
        scene.battle.projectiles.flying.clear();
        scene.fleet.groups[0].radar = crate::orders::RadarMode::Active;
        scene.fleet.ships[1].position = Vec2::new(0.0, -20_000.0);
        assert_eq!(run(&mut scene, 5), Intensity::Medium);
        let here = Vec3::new(0.0, 10.0, 0.0);
        launch(&mut scene, Side::Ally, here, Vec2::new(40_000.0, 0.0));
        assert_eq!(run(&mut scene, 1), Intensity::High);
    }

    /// A folder with a recording for each loudness, and what is said about it.
    fn folder(name: &str, tracks: &[(&str, f32, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (track, level, about) in tracks {
            let file = recording(&format!("{name}-{track}"), &[*level]);
            std::fs::copy(&file, dir.join(format!("{track}.wav"))).unwrap();
            std::fs::remove_file(file).unwrap();
            if !about.is_empty() {
                std::fs::write(dir.join(format!("{track}.json")), about).unwrap();
            }
        }
        dir
    }

    #[test]
    fn tracks_are_picked_by_their_class() {
        let menu = r#"{ "class": "menu" }"#;
        let battle = r#"{ "class": "battle", "low": 1 }"#;
        let tracks = [
            ("menu1", 0.1, menu),
            ("menu2", 0.1, menu),
            ("menu3", 0.1, menu),
            ("battle1", 0.1, battle),
            ("too_short", 0.1, r#"{ "class": "battle", "low": 8 }"#),
            ("nonsense", 0.1, r#"{ "class": "lunch" }"#),
            ("no_class", 0.1, r#"{ "low": 0 }"#),
            ("nothing", 0.1, ""),
        ];
        let dir = folder("classes", &tracks);
        let mut random = Random::new(3);
        let mut last: Option<PathBuf> = None;
        let mut heard = std::collections::BTreeSet::new();
        for _ in 0..40 {
            let (file, _) = pick(&dir, MusicType::Menu, last.as_deref(), &mut random).unwrap();
            assert_ne!(Some(&file), last.as_ref(), "twice in a row");
            heard.insert(file.file_stem().unwrap().to_owned());
            last = Some(file);
        }
        assert!(heard.iter().eq(["menu1", "menu2", "menu3"]), "{heard:?}");
        // The only one that works, again and again.
        let only = dir.join("battle1.wav");
        for _ in 0..10 {
            let picked = pick(&dir, MusicType::Battle, Some(&only), &mut random);
            assert_eq!(picked.unwrap().0, only);
        }
        std::fs::remove_dir_all(dir).unwrap();
        let gone = Path::new("no/such/folder");
        assert!(pick(gone, MusicType::Menu, None, &mut random).is_none());
    }

    #[test]
    fn it_fades_from_the_menu_to_the_battle() {
        let battle = r#"{ "class": "battle" }"#;
        let dir = folder("switching", &[("fight", 0.4, battle)]);
        // There is nothing for the menu, which must not be the end of it.
        let (mut music, mut stream) = Music::start_from(dir.clone(), MusicType::Menu);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(stream.next(), [0.0; 2]);

        // Listens faster than a sound device would. The loudest of each moment.
        let mut listen = || {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let samples = (0..PIECE * 4).map(|_| stream.next()[0]);
            samples.fold(0.0, f32::max)
        };
        for _ in 0..2 {
            music.switch_to(MusicType::Battle);
            assert!(
                (0..1000).any(|_| listen() > 0.39),
                "no music for the battle"
            );
            music.switch_to(MusicType::Menu);
            let mut quiet = 0;
            let is_over = (0..1000).any(|_| {
                quiet = if listen() == 0.0 { quiet + 1 } else { 0 };
                quiet == 40
            });
            assert!(is_over, "the battle goes on in the menu");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn our_tracks_can_be_played() {
        // They aren't part of the repository, so there may be none.
        for (file, track) in tracks(Path::new(AUDIO_DIR)) {
            let mut player = Player::open(&file, &track).unwrap();
            for part in 0..3 {
                let mut out = vec![0.0; RATE as usize * 6];
                player.fill(&mut out, Some(part));
                let is_heard = out.iter().any(|s| s.abs() > 0.05);
                assert!(is_heard, "{}: part {part} is silent", file.display());
            }
        }
    }
}
