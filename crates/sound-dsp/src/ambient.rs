//! Lets the listener hear the room through microphones while headphones are on.

use crate::biquad::Biquad;
use crate::gate::Gate;
use crate::limiter::Limiter;
use crate::params::db_to_gain;
use crate::smooth::Smoothed;
use crate::{SAMPLE_RATE, sanitize};

/// How many microphones can be heard at once.
pub const AMBIENT_SLOTS: usize = 4;
/// A slammed door next to the microphone must not hurt: −12 dBFS.
const CEILING: f32 = 0.251;
/// Quiet sounds stay audible, only softer, because they may be what one listens for.
const NOISE_FLOOR: f32 = 0.25;
/// Puts the gate's threshold at −60 dBFS.
const GATE_AMOUNT: f32 = 0.286;
/// Time constant of the level. After `AMBIENT_FADE_MS` nothing is left of a source set to 0.
const LEVEL_MS: f32 = 10.0;
pub const AMBIENT_FADE_MS: u64 = 80;

/// `level` from 0 to 100, in even steps of loudness. 40 leaves the microphone as it is.
fn level_gain(level: f32) -> f32 {
    // A level that is no number is silent, too.
    if level >= 0.5 {
        db_to_gain(level.min(100.0) * 0.5 - 20.0)
    } else {
        0.0
    }
}

struct Source {
    low_cut: Biquad,
    gate: Gate,
    gain: Smoothed,
}

impl Source {
    fn new() -> Self {
        Self {
            low_cut: Biquad::high_pass(100.0, 0.707),
            gate: Gate::new(true, GATE_AMOUNT),
            gain: Smoothed::new(0.0, LEVEL_MS),
        }
    }
}

/// Joins the microphones into one channel.
pub struct AmbientMix {
    sources: [Source; AMBIENT_SLOTS],
    limiter: Limiter,
}

impl AmbientMix {
    pub fn new() -> Self {
        Self {
            sources: std::array::from_fn(|_| Source::new()),
            limiter: Limiter::with_ceiling(CEILING),
        }
    }

    /// Another microphone comes to this place; it fades in.
    pub fn restart(&mut self, slot: usize) {
        self.sources[slot] = Source::new();
    }

    /// Adds one microphone to `bus`, which is interleaved stereo.
    pub fn add(&mut self, slot: usize, mic: &[f32], level: f32, bus: &mut [f32]) {
        let source = &mut self.sources[slot];
        source.gain.set(level_gain(level));
        for (&x, frame) in mic.iter().zip(bus.as_chunks_mut::<2>().0) {
            let x = source.low_cut.process(sanitize(x));
            let clean = x * NOISE_FLOOR + source.gate.process(x) * (1.0 - NOISE_FLOOR);
            let y = clean * source.gain.next();
            frame[0] += y;
            frame[1] += y;
        }
    }

    /// To be called once per block, after the last `add`.
    pub fn finish(&mut self, bus: &mut [f32]) {
        self.limiter.process(bus);
    }
}

impl Default for AmbientMix {
    fn default() -> Self {
        Self::new()
    }
}

const DEPTH_DB: f32 = -9.0;
const DOWN_MS: f32 = 60.0;
const UP_MS: f32 = 800.0;
/// Pauses between words, and between the rings of a bell.
const HOLD_MS: f32 = 1200.0;
const DETECTOR_MS: f32 = 15.0;
/// A click of the keyboard is shorter than this.
const LASTS_MS: f32 = 80.0;
/// So much louder than the usual noise of the room.
const MARGIN_DB: f32 = 10.0;
const FAINTEST_DB: f32 = -50.0;
/// Below this no microphone is on.
const NOTHING_DB: f32 = -95.0;
/// How the usual noise is learned, in dB per second.
const LEARN_DOWN: f32 = 20.0;
const LEARN_UP: f32 = 1.0;
const STEP: usize = 32;
const STEP_MS: f32 = STEP as f32 * 1000.0 / SAMPLE_RATE as f32;

/// Turns the music down while something is heard in the room.
pub struct AmbientDuck {
    power: f32,
    smoothing: f32,
    /// The usual noise. Starts high, so that nothing happens before it is known.
    noise_db: f32,
    lasted_ms: f32,
    hold_ms: f32,
    duck_db: f32,
    gain: Smoothed,
    counter: usize,
}

impl AmbientDuck {
    pub fn new() -> Self {
        Self {
            power: 0.0,
            smoothing: 1.0 - (-1000.0 / (DETECTOR_MS * SAMPLE_RATE as f32)).exp(),
            noise_db: 0.0,
            lasted_ms: 0.0,
            hold_ms: 0.0,
            duck_db: 0.0,
            gain: Smoothed::new(1.0, 1.0),
            counter: 0,
        }
    }

    /// Takes a sample of the room and returns the gain for the music.
    #[inline]
    pub fn next(&mut self, room: f32, on: bool) -> f32 {
        self.power += (room * room - self.power) * self.smoothing;
        if self.counter == 0 {
            self.counter = STEP;
            self.decide(on);
        }
        self.counter -= 1;
        self.gain.next()
    }

    fn decide(&mut self, on: bool) {
        let level = 10.0 * self.power.max(1e-12).log10();
        if level < NOTHING_DB {
            self.noise_db = 0.0;
            self.lasted_ms = 0.0;
        } else {
            let seconds = STEP_MS / 1000.0;
            self.noise_db +=
                (level - self.noise_db).clamp(-LEARN_DOWN * seconds, LEARN_UP * seconds);
            let loud = level > (self.noise_db + MARGIN_DB).max(FAINTEST_DB);
            self.lasted_ms = if loud { self.lasted_ms + STEP_MS } else { 0.0 };
        }
        self.hold_ms = if self.lasted_ms >= LASTS_MS {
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

impl Default for AmbientDuck {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{Noise, left, peak, rms_db, sine, steepest};

    fn hear(mix: &mut AmbientMix, mics: &[(&[f32], f32)]) -> Vec<f32> {
        let mut bus = vec![0.0; mics[0].0.len() * 2];
        for (slot, (mic, level)) in mics.iter().enumerate() {
            mix.add(slot, mic, *level, &mut bus);
        }
        mix.finish(&mut bus);
        left(&bus)
    }

    #[test]
    fn the_level_goes_in_even_steps_from_silence() {
        let tone = sine(1000.0, 0.01, 48_000);
        let loudness = |level| rms_db(&hear(&mut AmbientMix::new(), &[(&tone, level)])[24_000..]);
        let as_is = rms_db(&tone);
        assert!((loudness(40.0) - as_is).abs() < 0.3);
        assert!((loudness(60.0) - as_is - 10.0).abs() < 0.3);
        assert!(loudness(0.0) < -200.0);
        assert!(loudness(f32::NAN) < -200.0);
    }

    #[test]
    fn two_microphones_are_heard_together() {
        let (a, b) = (sine(500.0, 0.05, 24_000), sine(1500.0, 0.05, 24_000));
        let one = hear(&mut AmbientMix::new(), &[(&a, 40.0)]);
        let both = hear(&mut AmbientMix::new(), &[(&a, 40.0), (&b, 40.0)]);
        let more = rms_db(&both[12_000..]) - rms_db(&one[12_000..]);
        assert!((more - 3.0).abs() < 0.3, "{more}");
    }

    #[test]
    fn sudden_noise_is_held_back() {
        let mut bang = vec![0.0; 4800];
        bang.extend(Noise::new(3).block(4800, 0.0));
        let out = hear(&mut AmbientMix::new(), &[(&bang, 100.0)]);
        assert!(peak(&out) <= CEILING + 1e-6);
    }

    #[test]
    fn hiss_is_softer_but_never_gone() {
        let hiss = Noise::new(4).block(96_000, -70.0);
        let out = hear(&mut AmbientMix::new(), &[(&hiss, 40.0)]);
        let drop = rms_db(&hiss) - rms_db(&out[48_000..]);
        assert!((11.0..14.0).contains(&drop), "{drop}");
    }

    #[test]
    fn a_new_microphone_fades_in_and_out() {
        let mut mix = AmbientMix::new();
        let steady = sine(200.0, 0.1, 9600);
        let on = hear(&mut mix, &[(&steady, 40.0)]);
        assert!(steepest(&on) < 0.004, "{}", steepest(&on));
        let off = hear(&mut mix, &[(&steady, 0.0)]);
        assert!(steepest(&off) < 0.005, "{}", steepest(&off));
        let end = AMBIENT_FADE_MS as usize * 48;
        assert!(peak(&off[end..]) < 1e-4);
    }

    fn ducked(duck: &mut AmbientDuck, room: &[f32], on: bool) -> Vec<f32> {
        room.iter()
            .map(|&x| 20.0 * duck.next(x, on).log10())
            .collect()
    }

    #[test]
    fn a_voice_turns_the_music_down_and_a_fan_does_not() {
        let mut duck = AmbientDuck::new();
        let mut noise = Noise::new(9);
        let fan = noise.block(5 * 48_000, -45.0);
        assert!(ducked(&mut duck, &fan, true).iter().all(|d| *d > -0.01));

        let voice = sine(300.0, 0.1, 48_000);
        let down = ducked(&mut duck, &voice, true);
        assert!((down[48 * 250] + 9.0).abs() < 0.2, "{}", down[48 * 250]);
        let after = ducked(&mut duck, &noise.block(3 * 48_000, -45.0), true);
        assert!((after[48_000] + 9.0).abs() < 0.2, "came back in a pause");
        assert!(after[48 * 2900] > -0.01, "stays down");
    }

    #[test]
    fn a_click_or_a_switched_off_duck_changes_nothing() {
        let mut duck = AmbientDuck::new();
        ducked(&mut duck, &Noise::new(9).block(5 * 48_000, -55.0), true);
        let mut click = sine(2000.0, 0.05, 480);
        click.resize(24_000, 0.0001);
        assert!(ducked(&mut duck, &click, true).iter().all(|d| *d > -0.01));
        let voice = sine(300.0, 0.1, 48_000);
        assert!(ducked(&mut duck, &voice, false).iter().all(|d| *d > -0.01));
    }

    #[test]
    fn without_a_microphone_the_gain_is_exactly_one() {
        let mut duck = AmbientDuck::new();
        assert!((0..48_000).all(|_| duck.next(0.0, true) == 1.0));
    }

    #[test]
    fn the_noise_is_learned_again_after_a_break() {
        let mut duck = AmbientDuck::new();
        let mut noise = Noise::new(9);
        ducked(&mut duck, &noise.block(5 * 48_000, -45.0), true);
        ducked(&mut duck, &vec![0.0; 2 * 48_000], true);
        let again = ducked(&mut duck, &noise.block(5 * 48_000, -45.0), true);
        assert!(again.iter().all(|d| *d > -0.01));
    }
}
