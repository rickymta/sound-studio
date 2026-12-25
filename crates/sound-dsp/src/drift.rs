//! Joins two devices that each keep their own time.
//!
//! The microphone, the virtual cable and the speaker never run at exactly the same speed, so a
//! plain queue between them slowly empties or fills. `DriftResampler` reads the queue a tiny
//! bit faster or slower to hold its fill level, which also keeps the delay constant.

use crate::SAMPLE_RATE;

/// Where the frames come from; in the app, the reading end of a ring buffer.
pub trait FrameSource {
    /// Whole frames ready to be read.
    fn available(&self) -> usize;
    /// Reads one frame (one sample per channel). Returns false when there is none.
    fn pop(&mut self, frame: &mut [f32]) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullStatus {
    Ok,
    /// Part or all of the output is silence, because the source ran dry or is still filling.
    Underrun,
}

const MAX_CHANNELS: usize = 2;
/// Largest speed correction: 0.5 %, far above real clock error and too small to hear.
const MAX_CORRECTION: f64 = 0.005;
const KP: f64 = 4e-6;
const KI_PER_SECOND: f64 = 1.6e-7;

pub struct DriftResampler {
    channels: usize,
    nominal_ratio: f64,
    target_fill: usize,
    /// The last four frames per channel, oldest first.
    history: [[f32; 4]; MAX_CHANNELS],
    phase: f64,
    fill: f64,
    integral: f64,
    primed: bool,
}

impl DriftResampler {
    /// `nominal_ratio` is source frames per output frame, e.g. 44100/48000.
    pub fn new(channels: usize, nominal_ratio: f64, target_fill: usize) -> Self {
        assert!((1..=MAX_CHANNELS).contains(&channels));
        Self {
            channels,
            nominal_ratio,
            target_fill: target_fill.max(4),
            history: [[0.0; 4]; MAX_CHANNELS],
            phase: 0.0,
            fill: 0.0,
            integral: 0.0,
            primed: false,
        }
    }

    /// Fills `out` (interleaved).
    pub fn pull(&mut self, src: &mut dyn FrameSource, out: &mut [f32]) -> PullStatus {
        let mut available = src.available();
        if !self.primed {
            if available < self.target_fill {
                out.fill(0.0);
                return PullStatus::Underrun;
            }
            self.primed = true;
            self.fill = self.target_fill as f64;
            self.phase = 0.0;
        }
        // After a stall the queue can hold a long backlog; drop it, or the delay would stay.
        if available > self.target_fill * 4 + 2048 {
            let mut scrap = [0.0; MAX_CHANNELS];
            while available > self.target_fill && src.pop(&mut scrap[..self.channels]) {
                available -= 1;
            }
            self.fill = self.target_fill as f64;
        }

        let frames = out.len() / self.channels;
        let seconds = frames as f64 / f64::from(SAMPLE_RATE);
        self.fill += (available as f64 - self.fill) * seconds.min(1.0);
        let error = self.fill - self.target_fill as f64;
        self.integral = (self.integral + error * KI_PER_SECOND * seconds)
            .clamp(-MAX_CORRECTION, MAX_CORRECTION);
        let correction = (error * KP + self.integral).clamp(-MAX_CORRECTION, MAX_CORRECTION);
        let step = self.nominal_ratio * (1.0 + correction);

        let mut frame = [0.0; MAX_CHANNELS];
        for i in 0..frames {
            self.phase += step;
            while self.phase >= 1.0 {
                if !src.pop(&mut frame[..self.channels]) {
                    out[i * self.channels..].fill(0.0);
                    self.primed = false;
                    self.history = [[0.0; 4]; MAX_CHANNELS];
                    return PullStatus::Underrun;
                }
                for (h, &x) in self.history.iter_mut().zip(&frame[..self.channels]) {
                    h.rotate_left(1);
                    h[3] = x;
                }
                self.phase -= 1.0;
            }
            for c in 0..self.channels {
                out[i * self.channels + c] = hermite(&self.history[c], self.phase as f32);
            }
        }
        PullStatus::Ok
    }
}

/// The curve between `h[1]` and `h[2]`, `t` from 0 to 1.
fn hermite(h: &[f32; 4], t: f32) -> f32 {
    let c1 = 0.5 * (h[2] - h[0]);
    let c2 = h[0] - 2.5 * h[1] + 2.0 * h[2] - 0.5 * h[3];
    let c3 = 0.5 * (h[3] - h[0]) + 1.5 * (h[1] - h[2]);
    ((c3 * t + c2) * t + c1) * t + h[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    /// A device that delivers a sine in blocks, at its own speed.
    struct Device {
        rate: f64,
        freq: f64,
        delivered: u64,
        read: u64,
    }

    impl Device {
        fn new(rate: f64, freq: f64) -> Self {
            Self {
                rate,
                freq,
                delivered: 0,
                read: 0,
            }
        }
        fn advance(&mut self, seconds: f64) {
            // The small term keeps rounding from holding a block back.
            self.delivered = ((seconds * self.rate / 144.0 + 1e-9) as u64) * 144;
        }
    }

    impl FrameSource for Device {
        fn available(&self) -> usize {
            self.delivered.saturating_sub(self.read) as usize
        }
        fn pop(&mut self, frame: &mut [f32]) -> bool {
            if self.available() == 0 {
                return false;
            }
            let turns = self.read as f64 * self.freq / self.rate;
            frame.fill((turns.fract() * TAU).sin() as f32);
            self.read += 1;
            true
        }
    }

    fn holds_fill(ppm: f64, seconds: f64) {
        const TARGET: usize = 400;
        let mut dev = Device::new(48_000.0 * (1.0 + ppm * 1e-6), 0.0);
        let mut r = DriftResampler::new(1, 1.0, TARGET);
        let mut out = [0.0; 128];
        for k in 0..(seconds * 48_000.0 / 128.0) as u64 {
            let t = k as f64 * 128.0 / 48_000.0;
            dev.advance(t);
            let fill = dev.available();
            let status = r.pull(&mut dev, &mut out);
            if t > 1.0 {
                assert_eq!(status, PullStatus::Ok, "underrun at {t} s with {ppm} ppm");
                assert!(
                    fill.abs_diff(TARGET) <= 288,
                    "fill {fill} at {t} s with {ppm} ppm"
                );
            }
        }
    }

    #[test]
    fn drift_holds_fill() {
        holds_fill(200.0, 600.0);
        holds_fill(-200.0, 600.0);
    }

    #[test]
    #[ignore = "simulates four hours"]
    fn drift_holds_fill_for_hours() {
        holds_fill(200.0, 7200.0);
        holds_fill(-200.0, 7200.0);
    }

    /// Twenty seconds of a 1 kHz tone from a device at `rate`; the last second is returned.
    fn tone(rate: f64, nominal: f64) -> Vec<f32> {
        let mut dev = Device::new(rate, 1000.0);
        let mut r = DriftResampler::new(1, nominal, 400);
        let mut all = Vec::new();
        let mut out = [0.0; 128];
        for k in 0..20 * 48_000 / 128 {
            dev.advance(k as f64 * 128.0 / 48_000.0);
            r.pull(&mut dev, &mut out);
            all.extend_from_slice(&out);
        }
        all.split_off(all.len() - 48_000)
    }

    fn assert_1khz(signal: &[f32]) {
        let rising = signal
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        assert!((999..=1001).contains(&rising), "{rising} Hz");
    }

    #[test]
    fn drift_keeps_pitch() {
        let signal = tone(48_000.0 * 1.0002, 1.0);
        assert_1khz(&signal);
        // Compare each 10 ms with the best-fitting pure tone.
        for block in signal.chunks_exact(480) {
            let (mut s, mut c, mut power) = (0.0, 0.0, 0.0);
            for (i, &x) in block.iter().enumerate() {
                let a = i as f64 / 48.0 * TAU;
                s += f64::from(x) * a.sin();
                c += f64::from(x) * a.cos();
                power += f64::from(x).powi(2);
            }
            let tone_power = (s * s + c * c) * 2.0 / 480.0;
            let snr = 10.0 * (tone_power / (power - tone_power).max(1e-12)).log10();
            assert!(snr >= 60.0, "only {snr} dB");
        }
    }

    #[test]
    fn ratio_44100() {
        assert_1khz(&tone(44_100.0, 44_100.0 / 48_000.0));
    }

    #[test]
    fn long_backlog_is_dropped() {
        let mut dev = Device::new(48_000.0, 1000.0);
        let mut r = DriftResampler::new(1, 1.0, 400);
        let mut out = [0.0; 128];
        dev.advance(1.0);
        r.pull(&mut dev, &mut out);
        assert!(dev.available() <= 400);
    }

    #[test]
    fn refills_after_running_dry() {
        let mut dev = Device::new(48_000.0, 1000.0);
        let mut r = DriftResampler::new(1, 1.0, 400);
        let mut out = [1.0; 128];
        dev.advance(0.01); // 432 frames
        assert_eq!(r.pull(&mut dev, &mut out), PullStatus::Ok);
        while r.pull(&mut dev, &mut out) == PullStatus::Ok {}
        assert_eq!(out[127], 0.0);
        dev.advance(0.02);
        dev.advance(0.03);
        assert_eq!(r.pull(&mut dev, &mut out), PullStatus::Ok);
    }
}
