//! Silences the microphone while nobody sings.

use crate::biquad::Biquad;
use crate::params::db_to_gain;
use crate::{SAMPLE_RATE, flush};

const PER_MS: f32 = SAMPLE_RATE as f32 / 1000.0;
const DETECTOR_MS: f32 = 5.0;
const OPEN_MS: f32 = 2.0;
const HOLD_MS: f32 = 150.0;
const CLOSE_MS: f32 = 200.0;
/// It closes at a level this far below the one that opens it, so it does not flutter.
const HYSTERESIS_DB: f32 = 4.0;
/// Reached at the end of the closing time; from there on it is silent.
const CLOSED: f32 = 0.001;

pub struct Gate {
    on: bool,
    /// Rumble must not hold the gate open, so the detector does not hear it.
    detector_filter: Biquad,
    power: f32,
    detector: f32,
    open_above: f32,
    close_below: f32,
    hold: u32,
    gain: f32,
    closing: f32,
}

impl Gate {
    pub fn new(on: bool, amount: f32) -> Self {
        let mut g = Self {
            on,
            detector_filter: Biquad::high_pass(80.0, 0.707),
            power: 0.0,
            detector: 1.0 - (-1.0 / (DETECTOR_MS * PER_MS)).exp(),
            open_above: 0.0,
            close_below: 0.0,
            hold: 0,
            gain: if on { 0.0 } else { 1.0 },
            closing: CLOSED.powf(1.0 / (CLOSE_MS * PER_MS)),
        };
        g.set(on, amount);
        g
    }

    /// `amount` from 0 to 1 puts the threshold between -70 and -35 dBFS.
    pub fn set(&mut self, on: bool, amount: f32) {
        self.on = on;
        let threshold = -70.0 + 35.0 * amount;
        self.open_above = db_to_gain(threshold).powi(2);
        self.close_below = db_to_gain(threshold - HYSTERESIS_DB).powi(2);
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let heard = self.detector_filter.process(x);
        self.power = flush(self.power + (heard * heard - self.power) * self.detector);
        if self.power > self.open_above || (self.hold > 0 && self.power > self.close_below) {
            self.hold = (HOLD_MS * PER_MS) as u32;
        } else {
            self.hold = self.hold.saturating_sub(1);
        }
        if !self.on || self.hold > 0 {
            self.gain = (self.gain + 1.0 / (OPEN_MS * PER_MS)).min(1.0);
        } else {
            self.gain *= self.closing;
            if self.gain < CLOSED {
                self.gain = 0.0;
            }
        }
        x * self.gain
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{Noise, rms_db, sine};

    fn run(g: &mut Gate, input: &[f32], amount: f32) -> Vec<f32> {
        g.set(true, amount);
        input.iter().map(|&x| g.process(x)).collect()
    }

    #[test]
    fn gate() {
        let noise = Noise::new(5).block(96_000, -60.0);
        let out = run(&mut Gate::new(true, 0.5), &noise, 0.5);
        assert!(rms_db(&out[48_000..]) <= -90.0);

        let tone = sine(440.0, 0.1, 48_000);
        let out = run(&mut Gate::new(true, 0.5), &tone, 0.5);
        assert!((rms_db(&out[4800..]) - rms_db(&tone[4800..])).abs() <= 0.5);
    }

    #[test]
    fn opens_fast_and_closes_after_the_hold() {
        let mut g = Gate::new(true, 0.5);
        run(&mut g, &[0.0; 48_000], 0.5);
        // Fully open within 3 ms of the first sound.
        let tone = sine(440.0, 0.1, 9600);
        let out = run(&mut g, &tone, 0.5);
        assert_eq!(out[144..], tone[144..]);
        // A faint tail shows when it closes: still open after 140 ms, shut after 450 ms.
        let tail = sine(440.0, 0.0005, 48_000);
        let out = run(&mut g, &tail, 0.5);
        assert_eq!(out[6000..6700], tail[6000..6700]);
        assert!(rms_db(&out[21_600..]) < rms_db(&tail) - 50.0);
    }

    #[test]
    fn hum_does_not_hold_it_open() {
        // 25 Hz at -38 dBFS is 14 dB over the threshold, but the voice chain removes it anyway.
        let hum = sine(25.0, 0.0178, 96_000);
        let out = run(&mut Gate::new(true, 0.5), &hum, 0.5);
        assert!(rms_db(&out[48_000..]) < rms_db(&hum) - 30.0);
    }

    #[test]
    fn switched_off_it_passes_everything() {
        let mut g = Gate::new(false, 1.0);
        let noise = Noise::new(5).block(4800, -80.0);
        let out: Vec<f32> = noise.iter().map(|&x| g.process(x)).collect();
        assert_eq!(out, noise);
    }
}
