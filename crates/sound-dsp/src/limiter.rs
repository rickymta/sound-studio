//! The last stage before the speaker: nothing gets past the ceiling, so nothing distorts.

use crate::SAMPLE_RATE;

/// How far the limiter looks ahead, which is also its delay: 1 ms.
pub const LOOKAHEAD: usize = SAMPLE_RATE as usize / 1000;
/// -1 dBFS.
const CEILING: f32 = 0.891_25;
const RELEASE_MS: f32 = 100.0;

pub struct Limiter {
    ceiling: f32,
    delay: [[f32; 2]; LOOKAHEAD],
    /// The gain each recent sample needs; the lowest of them rules.
    needed: [f32; LOOKAHEAD + 1],
    /// Recent gains after release. Their mean reaches the needed gain exactly when the loud
    /// sample leaves the delay.
    recent: [f32; LOOKAHEAD],
    sum: f64,
    held: f32,
    release: f32,
    pos: usize,
    needed_pos: usize,
}

impl Limiter {
    pub fn new() -> Self {
        Self::with_ceiling(CEILING)
    }

    pub fn with_ceiling(ceiling: f32) -> Self {
        Self {
            ceiling,
            delay: [[0.0; 2]; LOOKAHEAD],
            needed: [1.0; LOOKAHEAD + 1],
            recent: [1.0; LOOKAHEAD],
            sum: LOOKAHEAD as f64,
            held: 1.0,
            release: 1.0 - (-1000.0 / (RELEASE_MS * SAMPLE_RATE as f32)).exp(),
            pos: 0,
            needed_pos: 0,
        }
    }

    /// Works in place on interleaved stereo; both sides get the same gain.
    pub fn process(&mut self, stereo: &mut [f32]) {
        for frame in stereo.as_chunks_mut::<2>().0 {
            let x = [frame[0], frame[1]].map(|v| if v.is_finite() { v } else { 0.0 });
            let peak = x[0].abs().max(x[1].abs());
            self.needed[self.needed_pos] = if peak > self.ceiling {
                self.ceiling / peak
            } else {
                1.0
            };
            self.needed_pos = (self.needed_pos + 1) % self.needed.len();
            let lowest = self.needed.iter().fold(1.0_f32, |m, &g| m.min(g));

            self.held += (1.0 - self.held) * self.release;
            // Rounding would keep it from ever quite arriving.
            if self.held > 0.999 {
                self.held = 1.0;
            }
            self.held = self.held.min(lowest);

            self.sum += f64::from(self.held) - f64::from(self.recent[self.pos]);
            self.recent[self.pos] = self.held;
            let gain = (self.sum / LOOKAHEAD as f64) as f32;

            let out = std::mem::replace(&mut self.delay[self.pos], x);
            self.pos = (self.pos + 1) % LOOKAHEAD;
            // The clamp only catches rounding.
            frame[0] = (out[0] * gain).clamp(-self.ceiling, self.ceiling);
            frame[1] = (out[1] * gain).clamp(-self.ceiling, self.ceiling);
        }
    }
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{Noise, peak, sine, stereo};

    #[test]
    fn limiter_never_exceeds() {
        let mut noise = Noise::new(1);
        let mut loud: Vec<f32> = (0..96_000).map(|_| noise.next() * 10.0).collect();
        // Quiet stretches with single spikes, on one side only.
        for (i, x) in loud[48_000..].iter_mut().enumerate() {
            *x = if i % 1777 == 0 { 10.0 } else { *x * 0.01 };
        }
        let mut lim = Limiter::new();
        for block in loud.chunks_mut(254) {
            lim.process(block);
        }
        assert!(peak(&loud) <= 0.8913);
        assert!(peak(&loud) > 0.8, "limited far more than needed");
    }

    #[test]
    fn quiet_signal_is_only_delayed() {
        let input = stereo(&sine(440.0, 0.5, 4800));
        let mut out = input.clone();
        Limiter::new().process(&mut out);
        assert_eq!(out[..96], [0.0; 96]);
        assert_eq!(out[96..], input[..input.len() - 96]);
    }

    #[test]
    fn full_level_returns_after_a_spike() {
        let mut x = stereo(&sine(440.0, 0.5, 96_000));
        let expected = x[2 * (90_000 - 48)..2 * (96_000 - 48)].to_vec();
        x[2000] = 10.0;
        Limiter::new().process(&mut x);
        assert_eq!(x[2 * 90_000..], expected[..]);
    }

    #[test]
    fn bad_samples_do_not_stick() {
        let mut x = stereo(&sine(440.0, 0.5, 96_000));
        x[100] = f32::NAN;
        x[201] = f32::INFINITY;
        Limiter::new().process(&mut x);
        assert!(x.iter().all(|v| v.is_finite()));
        assert!(peak(&x[96_000..]) > 0.49);
    }
}
