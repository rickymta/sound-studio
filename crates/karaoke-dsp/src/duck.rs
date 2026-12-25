//! Turns the music down a little while somebody sings.
//!
//! The microphone also hears the music from the loudspeakers. How much of it arrives is learned
//! while nobody sings, and only sound well above that counts as a voice.

use crate::SAMPLE_RATE;
use crate::params::db_to_gain;
use crate::sanitize;
use crate::smooth::Smoothed;

const DEPTH_DB: f32 = -6.0;
const DOWN_MS: f32 = 50.0;
const UP_MS: f32 = 600.0;
/// Pauses between words do not count as silence.
const HOLD_MS: f32 = 200.0;
const LEVEL_MS: f32 = 30.0;
/// Quieter than this is never a voice.
const FAINTEST_VOICE_DB: f32 = -50.0;
/// Quieter music says nothing about how much of it leaks.
const FAINTEST_MUSIC_DB: f32 = -70.0;
/// The learned leak follows the lowest values quickly and rises slowly, slowest of all during
/// singing, in dB per second.
const LEARN_DOWN: f32 = 15.0;
const LEARN_UP: f32 = 0.5;
const LEARN_UP_SINGING: f32 = 0.1;
const LOWEST_LEAK_DB: f32 = -60.0;
const HIGHEST_LEAK_DB: f32 = 20.0;
/// Samples between two decisions.
const STEP: usize = 32;
const STEP_MS: f32 = STEP as f32 * 1000.0 / SAMPLE_RATE as f32;

pub struct Ducker {
    mic_power: f32,
    music_power: f32,
    smoothing: f32,
    /// Volume of the loudspeaker, squared.
    playback: f32,
    /// Level at the microphone less level at the loudspeaker, without a voice.
    leak_db: f32,
    hold_ms: f32,
    duck_db: f32,
    gain: Smoothed,
    counter: usize,
}

impl Ducker {
    pub fn new() -> Self {
        Self {
            mic_power: 0.0,
            music_power: 0.0,
            smoothing: 1.0 - (-1000.0 / (LEVEL_MS * SAMPLE_RATE as f32)).exp(),
            playback: 1.0,
            // Starts out expecting the worst, so that it does not duck before it has learned.
            leak_db: HIGHEST_LEAK_DB,
            hold_ms: 0.0,
            duck_db: 0.0,
            gain: Smoothed::new(1.0, 1.0),
            counter: 0,
        }
    }

    /// Tells how loud the music is played after this stage, as a linear gain. Without it, a
    /// volume turned up would look like a voice.
    pub fn set_playback_gain(&mut self, gain: f32) {
        self.playback = gain * gain;
    }

    /// `mic` is the raw microphone, `music` interleaved stereo of the same duration.
    /// `sensitivity` from 0 to 1. It keeps learning while switched off.
    pub fn process(&mut self, mic: &[f32], music: &mut [f32], on: bool, sensitivity: f32) {
        for (&mic, music) in mic.iter().zip(music.as_chunks_mut::<2>().0) {
            if self.counter == 0 {
                self.counter = STEP;
                self.decide(on, sensitivity);
            }
            self.counter -= 1;
            let gain = self.gain.next();
            let [l, r] = music.map(|x| sanitize(x) * gain);
            *music = [l, r];
            // The ducked music is what the loudspeaker plays, so that is what leaks.
            let played = 0.5 * (l * l + r * r) * self.playback;
            self.music_power += (played - self.music_power) * self.smoothing;
            self.mic_power += (sanitize(mic).powi(2) - self.mic_power) * self.smoothing;
        }
    }

    fn decide(&mut self, on: bool, sensitivity: f32) {
        let db = |power: f32| 10.0 * power.max(1e-10).log10();
        let mic = db(self.mic_power);
        let music = db(self.music_power);
        let margin = 18.0 - 12.0 * sensitivity;
        let singing = mic > (music + self.leak_db + margin).max(FAINTEST_VOICE_DB);

        if music > FAINTEST_MUSIC_DB {
            let up = if singing { LEARN_UP_SINGING } else { LEARN_UP };
            let seconds = STEP_MS / 1000.0;
            let change = (mic - music - self.leak_db).clamp(-LEARN_DOWN * seconds, up * seconds);
            self.leak_db = (self.leak_db + change).clamp(LOWEST_LEAK_DB, HIGHEST_LEAK_DB);
        }

        self.hold_ms = if singing {
            HOLD_MS
        } else {
            (self.hold_ms - STEP_MS).max(0.0)
        };
        self.duck_db = if on && self.hold_ms > 0.0 {
            (self.duck_db + DEPTH_DB * STEP_MS / DOWN_MS).max(DEPTH_DB)
        } else {
            (self.duck_db - DEPTH_DB * STEP_MS / UP_MS).min(0.0)
        };
        self.gain.set(db_to_gain(self.duck_db));
    }
}

impl Default for Ducker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::db_to_gain;
    use crate::test_util::{Noise, rms_db, sine, stereo};

    /// Music at -15 dBFS that reaches the microphone at `leak_db`, and a voice at -15 dBFS from
    /// second `sings.0` to `sings.1`. Returns the drop of the music in dB, one per 10 ms.
    fn drops(d: &mut Ducker, leak_db: f32, sings: (usize, usize), seconds: usize) -> Vec<f32> {
        let frames = seconds * 48_000;
        let music = Noise::new(10).block(frames, -15.0);
        let voice = sine(300.0, db_to_gain(-12.0), frames);
        let mut out = Vec::new();
        for start in (0..frames).step_by(480) {
            let mut bus = stereo(&music[start..start + 480]);
            let before = rms_db(&bus);
            let singing = (sings.0 * 48_000..sings.1 * 48_000).contains(&start);
            // The sound needs 20 ms to the microphone, and is softer there once ducked.
            let gain = db_to_gain(leak_db + 15.0 - out.iter().rev().nth(1).unwrap_or(&0.0));
            let mic: Vec<f32> = (start..start + 480)
                .map(|i| {
                    let leak = if i >= 960 { music[i - 960] * gain } else { 0.0 };
                    leak + if singing { voice[i] } else { 0.0 }
                })
                .collect();
            d.process(&mic, &mut bus, true, 0.5);
            out.push(before - rms_db(&bus));
        }
        out
    }

    #[test]
    fn duck() {
        let drop = drops(&mut Ducker::new(), -35.0, (5, 7), 10);
        assert!(
            drop[..500].iter().all(|d| d.abs() < 0.1),
            "ducked without voice"
        );
        assert!((drop[520] - 6.0).abs() <= 0.5, "{} dB", drop[520]);
        assert!(drop[520..700].iter().all(|d| (d - 6.0).abs() <= 0.5));
        assert!(drop[850..].iter().all(|d| d.abs() < 0.1), "stays down");
    }

    #[test]
    fn leak_alone_is_not_a_voice() {
        for leak in [-50.0, -35.0, -20.0] {
            let drop = drops(&mut Ducker::new(), leak, (0, 0), 15);
            assert!(drop[500..].iter().all(|d| d.abs() < 0.1), "leak {leak}");
        }
    }

    #[test]
    fn long_singing_keeps_the_music_down() {
        let drop = drops(&mut Ducker::new(), -35.0, (5, 35), 36);
        assert!(drop[520..3500].iter().all(|d| (d - 6.0).abs() <= 0.5));
    }

    #[test]
    fn switched_off_it_changes_nothing() {
        let music = Noise::new(11).block(9600, -15.0);
        let mut out = music.clone();
        Ducker::new().process(&sine(300.0, 0.5, 4800), &mut out, false, 1.0);
        assert_eq!(out, music);
    }

    #[test]
    fn a_bad_sample_does_not_stop_it() {
        let mut d = Ducker::new();
        d.process(&[f32::NAN, f32::INFINITY], &mut [0.1; 4], true, 0.5);
        let drop = drops(&mut d, -35.0, (5, 7), 8);
        assert!((drop[520] - 6.0).abs() <= 0.5);
    }
}
