//! Repeats of the voice that get quieter and darker.

use crate::flush;
use crate::smooth::Smoothed;
use std::f32::consts::TAU;

/// More than the longest echo time, and a power of two.
const LEN: usize = 65_536;
/// Repeats lose what is above this.
const DAMPING_HZ: f32 = 5000.0;
/// A new echo time fades in over 50 ms. Moving the read position instead would bend the pitch.
const FADE: usize = 2400;

pub struct Echo {
    buffer: Vec<f32>,
    pos: usize,
    delay: usize,
    next_delay: usize,
    wanted_delay: usize,
    /// Samples left of the change from `delay` to `next_delay`.
    fade: usize,
    mix: Smoothed,
    feedback: Smoothed,
    damped: f32,
    damping: f32,
}

impl Echo {
    pub fn new(mix: f32, time_ms: f32, feedback: f32) -> Self {
        let delay = samples(time_ms);
        Self {
            buffer: vec![0.0; LEN],
            pos: 0,
            delay,
            next_delay: delay,
            wanted_delay: delay,
            fade: 0,
            mix: Smoothed::new(mix, 20.0),
            feedback: Smoothed::new(feedback, 20.0),
            damped: 0.0,
            damping: 1.0 - (-TAU * DAMPING_HZ / crate::SAMPLE_RATE as f32).exp(),
        }
    }

    pub fn set(&mut self, mix: f32, time_ms: f32, feedback: f32) {
        self.mix.set(mix);
        self.wanted_delay = samples(time_ms);
        self.feedback.set(feedback);
    }

    /// Returns only the repeats, without `x` itself.
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        if self.fade == 0 && self.wanted_delay != self.delay {
            self.next_delay = self.wanted_delay;
            self.fade = FADE;
        }
        let read = |delay: usize| self.buffer[(self.pos + LEN - delay) % LEN];
        let mut repeat = read(self.delay);
        if self.fade > 0 {
            let old = self.fade as f32 / FADE as f32;
            repeat = repeat * old + read(self.next_delay) * (1.0 - old);
            self.fade -= 1;
            if self.fade == 0 {
                self.delay = self.next_delay;
            }
        }
        self.damped = flush(self.damped + (repeat - self.damped) * self.damping);
        self.buffer[self.pos] = x + self.damped * self.feedback.next();
        self.pos = (self.pos + 1) % LEN;
        repeat * self.mix.next()
    }
}

fn samples(ms: f32) -> usize {
    ((ms * crate::SAMPLE_RATE as f32 / 1000.0).round() as usize).clamp(1, LEN - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{Noise, peak, rms_db, sine, steepest};

    fn tallest(x: &[f32]) -> (usize, f32) {
        x.iter().enumerate().fold(
            (0, 0.0),
            |best, (i, v)| {
                if v.abs() > best.1 { (i, v.abs()) } else { best }
            },
        )
    }

    #[test]
    fn echo_timing() {
        let mut e = Echo::new(1.0, 300.0, 0.5);
        let out: Vec<f32> = (0..40_000)
            .map(|i| e.process(if i == 0 { 1.0 } else { 0.0 }))
            .collect();
        let (first, a) = tallest(&out[1000..20_000]);
        let (second, b) = tallest(&out[20_000..]);
        assert!((first + 1000).abs_diff(14_400) <= 2);
        assert!((second + 20_000).abs_diff(28_800) <= 2);
        assert!(b < a && b > 0.0);
    }

    #[test]
    fn echo_dies() {
        let mut e = Echo::new(1.0, 800.0, 0.85);
        for x in sine(300.0, 1.0, 96_000) {
            e.process(x);
        }
        let out: Vec<f32> = (0..61 * 48_000).map(|_| e.process(0.0)).collect();
        assert!(peak(&out[60 * 48_000..]) < 0.001);
        assert!(
            peak(&out[..48_000]) > 0.5,
            "there was no echo to begin with"
        );
    }

    #[test]
    fn repeats_get_darker() {
        // Seen in bright noise: the second repeat loses more than the feedback alone takes.
        let mut e = Echo::new(1.0, 500.0, 0.5);
        let noise = Noise::new(6).block(4800, -10.0);
        let out: Vec<f32> = (0..60_000)
            .map(|i| e.process(noise.get(i).copied().unwrap_or(0.0)))
            .collect();
        let drop = rms_db(&out[24_000..28_800]) - rms_db(&out[48_000..52_800]);
        assert!(drop > 8.0, "only {drop} dB");
    }

    #[test]
    fn changing_the_time_does_not_click() {
        let mut e = Echo::new(1.0, 250.0, 0.5);
        let out: Vec<f32> = sine(440.0, 0.1, 240_000)
            .into_iter()
            .enumerate()
            .map(|(i, x)| {
                if i > 96_000 && i % 480 == 0 {
                    // A slider being dragged about.
                    e.set(1.0, 50.0 + (i / 480 * 37 % 750) as f32, 0.5);
                }
                e.process(x)
            })
            .collect();
        // Loudest when every repeat lines up: 0.1 + 0.1 / (1 - 0.5).
        assert!(steepest(&out[96_000..]) <= 1.3 * steepest(&sine(440.0, 0.3, 4800)));
        assert!(peak(&out) <= 0.32);
    }

    #[test]
    fn the_last_time_asked_for_wins() {
        let mut e = Echo::new(1.0, 250.0, 0.0);
        for i in 0..20 {
            e.set(1.0, 100.0 + i as f32 * 10.0, 0.0);
            for _ in 0..10 {
                e.process(0.0);
            }
        }
        for _ in 0..9600 {
            e.process(0.0);
        }
        e.process(1.0);
        let out: Vec<f32> = (0..20_000).map(|_| e.process(0.0)).collect();
        assert!((tallest(&out).0 + 1).abs_diff(290 * 48) <= 2);
    }
}
