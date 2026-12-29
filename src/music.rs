//! Background music that follows the battle. A track is one long recording with
//! a calm, a tense and a hectic part. The file next to it says at which second
//! each of them starts:
//!
//! `{ "low": 0, "medium": 502, "high": 1046 }`
//!
//! Each part repeats for as long as it is needed. Jumping around in a recording
//! takes too long for the sound device to wait, so a thread stays a little ahead.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use anyhow::{Context, ensure};
use maudio::audio::sample_rate::SampleRate;
use maudio::data_source::sources::decoder::{Decoder, DecoderBuilder, DecoderOps, Fs};
use serde::Deserialize;

use crate::combat::weapons::Role;
use crate::data::{Side, read_json};
use crate::scene::Scene;

/// Samples per second, in each of two channels that take turns.
pub const RATE: u32 = 48_000;
const TRACK: &str = "assets/audio/background1";
/// Samples in one piece: 43 milliseconds.
const PIECE: usize = 4096;
/// Pieces that are worked out ahead. Has to last while a part starts again.
const AHEAD: usize = 20;
/// Seconds over which the end of a part turns into its beginning.
const OVERLAP: u64 = 4;
/// Seconds to go to a livelier part, and back to a calmer one.
const RISE: f32 = 2.5;
const FALL: f32 = 6.0;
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

/// Where each part of a track starts, in seconds.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Parts {
    low: f64,
    medium: f64,
    high: f64,
}

/// Plays until it is dropped.
pub struct Music {
    intensity: Arc<AtomicU8>,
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
    pub fn start() -> (Self, Stream) {
        let intensity = Arc::new(AtomicU8::new(Intensity::Low as u8));
        let (sender, pieces) = sync_channel(AHEAD);
        let (empty, returned) = sync_channel(AHEAD + 2);
        let wanted = intensity.clone();
        std::thread::spawn(move || {
            let mut player = match Player::open(Path::new(TRACK)) {
                Ok(player) => player,
                Err(e) => return eprintln!("warning: there will be no music: {e:#}"),
            };
            loop {
                let mut piece: Vec<f32> = returned.try_recv().unwrap_or_default();
                piece.resize(PIECE, 0.0);
                player.fill(&mut piece, wanted.load(Ordering::Relaxed) as usize);
                // Waits until there is room. Fails when the device is gone.
                if sender.send(piece).is_err() {
                    return;
                }
            }
        });
        let stream = Stream {
            pieces,
            empty,
            piece: Vec::new(),
            at: 0,
        };
        (Self { intensity }, stream)
    }

    pub fn follow(&self, intensity: Intensity) {
        self.intensity.store(intensity as u8, Ordering::Relaxed);
    }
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
    parts: [Part; 3],
    /// How far each part has been faded in, 0 to 1.
    levels: [f32; 3],
    scratch: Vec<f32>,
}

impl Player {
    /// `track` is the name without an extension.
    fn open(track: &Path) -> anyhow::Result<Self> {
        let Parts { low, medium, high } = read_json(&track.with_extension("json"))?;
        let file = track.with_extension("mp3");
        ensure!(
            0.0 <= low && low < medium && medium < high,
            "{}: low, medium and high have to follow each other",
            track.with_extension("json").display()
        );
        Self::with_parts(&file, [low, medium, high])
            .with_context(|| format!("failed to play {}", file.display()))
    }

    fn with_parts(file: &Path, starts: [f64; 3]) -> anyhow::Result<Self> {
        let [low, medium, high] = starts.map(|seconds| (seconds * f64::from(RATE)) as u64);
        Ok(Self {
            parts: [
                Part::open(file, low, Some(medium))?,
                Part::open(file, medium, Some(high))?,
                Part::open(file, high, None)?,
            ],
            levels: [0.0; 3],
            scratch: Vec::new(),
        })
    }

    /// Play the next piece, on the way to the part that is wanted.
    fn fill(&mut self, out: &mut [f32], wanted: usize) {
        out.fill(0.0);
        self.scratch.resize(out.len(), 0.0);
        let loudest = (0..3).rev().find(|&i| self.levels[i] > 0.0);
        let seconds = if loudest.is_some_and(|now| now > wanted) {
            FALL
        } else {
            RISE
        };
        let step = 1.0 / (seconds * RATE as f32);
        for (index, part) in self.parts.iter_mut().enumerate() {
            let level = &mut self.levels[index];
            if index != wanted && *level == 0.0 {
                continue; // goes on from here when it is needed again
            }
            part.read(&mut self.scratch);
            let step = if index == wanted { step } else { -step };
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
fn equal_power(share: f32) -> f32 {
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
    fn open(file: &Path, start: u64, end: Option<u64>) -> anyhow::Result<Self> {
        let mut decoder = DecoderBuilder::new_f32()
            .channels(2)
            .sample_rate(SampleRate::Sr48000)
            .from_file(file)?;
        let length = decoder.length_pcm()?;
        let end = end.unwrap_or(length).min(length);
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
        let mut player = Player::with_parts(&file, [0.0, 10.0, 20.0]).unwrap();
        let mut play = |seconds: usize, wanted: usize| {
            let mut out = vec![0.0; seconds * RATE as usize * 2];
            out.chunks_mut(PIECE).for_each(|p| player.fill(p, wanted));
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

        assert!(Player::with_parts(&file, [0.0, 3.0, 20.0]).is_err());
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

    #[test]
    fn the_track_can_be_played() {
        // It isn't part of the repository, so it may be missing.
        if !Path::new(TRACK).with_extension("mp3").exists() {
            return;
        }
        let mut player = Player::open(Path::new(TRACK)).unwrap();
        for part in 0..3 {
            let mut out = vec![0.0; RATE as usize * 6];
            player.fill(&mut out, part);
            assert!(out.iter().any(|s| s.abs() > 0.05), "part {part} is silent");
        }
    }
}
