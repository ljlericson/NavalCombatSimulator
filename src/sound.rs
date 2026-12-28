//! Alarms. They are made of plain tones that are worked out at the start, so
//! there are no sound files. Without a sound device the game stays silent.

use std::f32::consts::TAU;
use std::sync::mpsc::{Receiver, Sender, channel};

use maudio::MaResult;
use maudio::audio::sample_rate::SampleRate;
use maudio::device::Device;
use maudio::device::device_builder::{DeviceBuilder, DeviceBuilderOps};

use crate::combat::fire_control::Answer;
use crate::data::Side;
use crate::events::GameEvent;
use crate::scene::Scene;

/// Samples per second.
const RATE: f32 = 44_100.0;
/// Seconds between reminders that something has to be decided about missiles.
const REMINDER: f32 = 2.5;

/// Something to listen for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cue {
    /// Missiles were launched or are coming in.
    Missiles,
    Torpedoes,
    /// The commander still has to say what to do about them.
    Reminder,
    /// The ships want permission to fire.
    Request,
    /// The same, but it can't wait.
    UrgentRequest,
}

enum Message {
    Play(Cue),
    /// 0 to 1.
    Volume(f32),
}

pub struct Sound {
    /// Plays for as long as it exists.
    device: Option<(Device<f32>, Sender<Message>)>,
    volume: f32,
    /// Seconds until the next reminder.
    until_reminder: f32,
}

impl Sound {
    pub fn new() -> Self {
        let device = open_device()
            .inspect_err(|e| eprintln!("warning: there will be no sound: {e}"))
            .ok();
        Self {
            device,
            volume: 0.0,
            until_reminder: 0.0,
        }
    }

    pub fn on_event(&mut self, event: &GameEvent) {
        match event {
            GameEvent::MissileWarning(warning) => {
                self.play(match warning.missiles {
                    0 => Cue::Torpedoes,
                    _ => Cue::Missiles,
                });
                self.until_reminder = REMINDER;
            }
            GameEvent::FireRequested { urgent } => self.play(match urgent {
                true => Cue::UrgentRequest,
                false => Cue::Request,
            }),
            _ => {}
        }
    }

    /// `elapsed` is in real seconds. Keeps on beeping while the ships wait to be
    /// told what to do about incoming missiles.
    pub fn update(&mut self, elapsed: f32, volume: f32, scene: &Scene) {
        if volume != self.volume {
            self.volume = volume;
            self.send(Message::Volume(volume));
        }
        self.until_reminder -= elapsed;
        let mut alerts = scene.battle.fire.alerts.iter();
        let undecided = alerts.any(|alert| {
            alert.side == Side::Ally
                && alert.answer == Answer::Undecided
                && !alert.threats.is_empty()
        });
        if undecided && !scene.paused && self.until_reminder <= 0.0 {
            self.play(Cue::Reminder);
            self.until_reminder = REMINDER;
        }
    }

    fn play(&self, cue: Cue) {
        self.send(Message::Play(cue));
    }

    fn send(&self, message: Message) {
        if let Some((_, messages)) = &self.device {
            // Fails only if the device is gone, and then nobody is listening.
            let _ = messages.send(message);
        }
    }
}

fn open_device() -> MaResult<(Device<f32>, Sender<Message>)> {
    let (sender, messages) = channel();
    let mut mixer = Mixer::new(messages);
    let mut device = DeviceBuilder::playback()
        .f32()
        .playback_channels(1)
        .sample_rate(SampleRate::Sr44100)
        .with_callback(move |_, out| mixer.fill(out))?;
    device.device_start()?;
    Ok((device, sender))
}

/// Runs on the thread of the sound device, which must never have to wait.
struct Mixer {
    messages: Receiver<Message>,
    /// Every cue, ready to be played.
    cues: Vec<(Cue, Vec<f32>)>,
    /// What is playing: an index into `cues`, and how much of it is over.
    playing: Vec<(usize, usize)>,
    volume: f32,
}

impl Mixer {
    fn new(messages: Receiver<Message>) -> Self {
        let cues = [
            Cue::Missiles,
            Cue::Torpedoes,
            Cue::Reminder,
            Cue::Request,
            Cue::UrgentRequest,
        ];
        Self {
            messages,
            cues: cues.map(|cue| (cue, cue.samples())).into(),
            playing: Vec::with_capacity(8),
            volume: 0.0,
        }
    }

    fn fill(&mut self, out: &mut [f32]) {
        while let Ok(message) = self.messages.try_recv() {
            match message {
                Message::Volume(volume) => self.volume = volume,
                Message::Play(cue) => {
                    let index = self.cues.iter().position(|(other, _)| *other == cue);
                    let Some(index) = index else {
                        continue;
                    };
                    // Again from the start, instead of twice at the same time.
                    self.playing.retain(|(playing, _)| *playing != index);
                    self.playing.push((index, 0));
                }
            }
        }
        for sample in out {
            let mut sum = 0.0;
            for (cue, at) in &mut self.playing {
                sum += self.cues[*cue].1.get(*at).copied().unwrap_or(0.0);
                *at += 1;
            }
            // Bends loud peaks instead of cutting them off.
            *sample = (sum * self.volume).tanh();
        }
        let cues = &self.cues;
        self.playing.retain(|(cue, at)| *at < cues[*cue].1.len());
    }
}

/// One note.
struct Note {
    /// Hertz, at the start and at the end.
    pitch: [f32; 2],
    seconds: f32,
    loudness: f32,
    /// 0 for a pure tone, 1 for the rasp of a klaxon.
    rasp: f32,
}

impl Cue {
    fn samples(self) -> Vec<f32> {
        let note = |from: f32, to: f32, seconds: f32, loudness: f32, rasp: f32| Note {
            pitch: [from, to],
            seconds,
            loudness,
            rasp,
        };
        let silence = |seconds| note(100.0, 100.0, seconds, 0.0, 0.0);
        let notes = match self {
            Self::Missiles => {
                // A rising wail, three times.
                let wail = || note(520.0, 1040.0, 0.38, 0.6, 1.0);
                vec![wail(), silence(0.05), wail(), silence(0.05), wail()]
            }
            Self::Torpedoes => {
                let drop = || note(760.0, 380.0, 0.3, 0.6, 0.8);
                vec![drop(), silence(0.12), drop(), silence(0.12), drop()]
            }
            Self::Reminder => {
                let beep = || note(980.0, 980.0, 0.08, 0.4, 0.3);
                vec![beep(), silence(0.06), beep()]
            }
            Self::Request => vec![
                note(660.0, 660.0, 0.12, 0.3, 0.0),
                silence(0.03),
                note(880.0, 880.0, 0.2, 0.3, 0.0),
            ],
            Self::UrgentRequest => {
                let beep = || note(1240.0, 1240.0, 0.07, 0.45, 0.4);
                vec![beep(), silence(0.05), beep(), silence(0.05), beep()]
            }
        };
        let mut samples = Vec::new();
        for note in notes {
            note.append_to(&mut samples);
        }
        samples
    }
}

impl Note {
    fn append_to(&self, samples: &mut Vec<f32>) {
        let count = (self.seconds * RATE) as usize;
        let mut turns = 0.0;
        for i in 0..count {
            let share = i as f32 / count as f32;
            let [from, to] = self.pitch;
            turns += (from + (to - from) * share) / RATE;
            // The first few overtones make it sound like a horn.
            let mut wave = 0.0;
            for overtone in 1..=6 {
                let overtone = overtone as f32;
                let strength = if overtone > 1.0 { self.rasp } else { 1.0 };
                wave += (turns * TAU * overtone).sin() * strength / overtone;
            }
            // Without a soft start and end there would be a click.
            let seconds = i as f32 / RATE;
            let edge = (seconds / 0.008).min((self.seconds - seconds) / 0.02);
            samples.push(wave * 0.6 * self.loudness * edge.clamp(0.0, 1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_play_once_and_stay_within_bounds() {
        let (sender, messages) = channel();
        let mut mixer = Mixer::new(messages);
        let mut out = vec![1.0; 200_000];
        mixer.fill(&mut out);
        assert!(out.iter().all(|sample| *sample == 0.0), "silent at first");

        sender.send(Message::Volume(1.0)).unwrap();
        sender.send(Message::Play(Cue::Missiles)).unwrap();
        sender.send(Message::Play(Cue::Request)).unwrap();
        mixer.fill(&mut out);
        assert!(out.iter().any(|sample| sample.abs() > 0.2));
        assert!(out.iter().all(|sample| sample.abs() <= 1.0));
        // No clicks.
        let jump = out.windows(2).map(|s| (s[1] - s[0]).abs());
        assert!(jump.fold(0.0, f32::max) < 0.5);
        assert!(mixer.playing.is_empty());
        assert_eq!(*out.last().unwrap(), 0.0);
    }
}
