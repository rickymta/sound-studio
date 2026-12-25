//! The sound of a room: a feedback delay network with eight lines.

use crate::biquad::Biquad;
use crate::smooth::Smoothed;
use crate::{SAMPLE_RATE, flush};
use std::f32::consts::TAU;

const LINES: usize = 8;
/// Prime lengths, so that the lines never fall into step.
const LENGTHS: [usize; LINES] = [887, 1153, 1459, 1789, 2137, 2503, 2903, 3331];
/// Longer than the longest line, and a power of two.
const LEN: usize = 4096;
const PREDELAY: usize = SAMPLE_RATE as usize * 15 / 1000;
/// Lengths and gains of the all-passes that turn a click into a dense cloud.
const DIFFUSERS: [(usize, f32); 4] = [(229, 0.75), (173, 0.75), (613, 0.625), (449, 0.625)];
/// Line lengths sway by this many samples, which hides the ringing of single resonances.
const SWAY: f32 = 6.0;
const SWAY_HZ: f32 = 0.7;
/// The highest tones die this much faster than the low ones.
const TREBLE_DECAY: f32 = 0.35;
/// How each line reaches left and right: two unrelated patterns, for width.
const PAN: [[f32; LINES]; 2] = [
    [1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0],
    [1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0],
];
/// Makes up for what damping and filters take, so that a steady voice comes out as loud as it
/// went in.
const LEVEL: f32 = 1.13;
/// Samples between two steps of a moving room size.
const STEP: usize = 16;

pub struct Reverb {
    mix: Smoothed,
    size: Smoothed,
    applied_size: f32,
    counter: usize,
    low_cut: Biquad,
    predelay: Vec<f32>,
    predelay_pos: usize,
    diffusers: [AllPass; 4],
    lines: Vec<[f32; LINES]>,
    pos: usize,
    /// Per line: gain of one pass, coefficient and memory of its treble loss.
    gain: [f32; LINES],
    damping: [f32; LINES],
    damped: [f32; LINES],
    level: f32,
    /// Sine and cosine of the slow sway.
    sway: [f32; 2],
    sway_turn: [f32; 2],
}

impl Reverb {
    pub fn new(mix: f32, size: f32) -> Self {
        let turn = TAU * SWAY_HZ / SAMPLE_RATE as f32;
        let mut r = Self {
            mix: Smoothed::new(mix, 20.0),
            size: Smoothed::new(size, 20.0 / STEP as f32),
            applied_size: size,
            counter: 0,
            low_cut: Biquad::high_pass(120.0, 0.707),
            predelay: vec![0.0; PREDELAY],
            predelay_pos: 0,
            diffusers: DIFFUSERS.map(|(len, gain)| AllPass::new(len, gain)),
            lines: vec![[0.0; LINES]; LEN],
            pos: 0,
            gain: [0.0; LINES],
            damping: [0.0; LINES],
            damped: [0.0; LINES],
            level: 0.0,
            sway: [0.0, 1.0],
            sway_turn: [turn.sin(), turn.cos()],
        };
        r.apply_size(size);
        r
    }

    /// `size` from 0 to 1 makes the sound last from 0.4 to 3.5 s.
    pub fn set(&mut self, mix: f32, size: f32) {
        self.mix.set(mix);
        self.size.set(size);
    }

    fn apply_size(&mut self, size: f32) {
        self.applied_size = size;
        let rt60 = 0.4 * (3.5_f32 / 0.4).powf(size);
        let mut lost = 0.0;
        for (i, len) in LENGTHS.iter().enumerate() {
            let gain = 10.0_f32.powf(-3.0 * *len as f32 / (rt60 * SAMPLE_RATE as f32));
            // Extra loss per pass at the very top, turned into a one-pole low-pass.
            let top = gain.powf(1.0 / TREBLE_DECAY - 1.0);
            self.gain[i] = gain;
            self.damping[i] = 2.0 * top / (1.0 + top);
            lost += 1.0 - gain * gain;
        }
        // A longer decay piles up more sound; take that back out.
        self.level = LEVEL * (lost / LINES as f32).sqrt();
    }

    /// Returns only the room's answer, left and right, without `x` itself.
    #[inline]
    pub fn process(&mut self, x: f32) -> [f32; 2] {
        if self.counter == 0 {
            self.counter = STEP;
            let size = self.size.next();
            if size != self.applied_size {
                self.apply_size(size);
            }
            // Rounding would slowly change the size of the sway.
            let fix = 1.5 - 0.5 * (self.sway[0].powi(2) + self.sway[1].powi(2));
            self.sway = self.sway.map(|v| v * fix);
        }
        self.counter -= 1;

        let mut x = std::mem::replace(
            &mut self.predelay[self.predelay_pos],
            self.low_cut.process(x),
        );
        self.predelay_pos = (self.predelay_pos + 1) % PREDELAY;
        for d in &mut self.diffusers {
            x = d.process(x);
        }

        let [s, c] = self.sway;
        let [ts, tc] = self.sway_turn;
        self.sway = [s * tc + c * ts, c * tc - s * ts];
        let sway = [s, c, -s, -c];

        let mut out = [0.0; 2];
        let mut line = [0.0; LINES];
        for i in 0..LINES {
            let back = LENGTHS[i] as f32 + SWAY + SWAY * sway[i % 4];
            let whole = back as usize;
            let part = back - whole as f32;
            let a = self.lines[(self.pos + LEN - whole) % LEN][i];
            let b = self.lines[(self.pos + LEN - whole - 1) % LEN][i];
            let heard = a + (b - a) * part;
            out[0] += heard * PAN[0][i];
            out[1] += heard * PAN[1][i];
            self.damped[i] = flush(self.damped[i] + (heard - self.damped[i]) * self.damping[i]);
            line[i] = self.damped[i] * self.gain[i];
        }

        // Hadamard matrix: every line feeds every other one and no energy appears.
        for half in [4, 2, 1] {
            for i in (0..LINES).filter(|i| i & half == 0) {
                (line[i], line[i + half]) = (line[i] + line[i + half], line[i] - line[i + half]);
            }
        }
        let scale = 1.0 / (LINES as f32).sqrt();
        self.lines[self.pos] = line.map(|v| (v + x) * scale);
        self.pos = (self.pos + 1) % LEN;

        let level = self.level * self.mix.next();
        out.map(|v| v * level)
    }
}

struct AllPass {
    buffer: Vec<f32>,
    pos: usize,
    gain: f32,
}

impl AllPass {
    fn new(len: usize, gain: f32) -> Self {
        Self {
            buffer: vec![0.0; len],
            pos: 0,
            gain,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let old = self.buffer[self.pos];
        let y = old - x * self.gain;
        self.buffer[self.pos] = flush(x + y * self.gain);
        self.pos = (self.pos + 1) % self.buffer.len();
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{Noise, left, rms_db};

    fn impulse_response(size: f32, frames: usize) -> Vec<f32> {
        let mut r = Reverb::new(1.0, size);
        (0..frames)
            .flat_map(|i| r.process(if i == 0 { 1.0 } else { 0.0 }))
            .collect()
    }

    /// Remaining energy in dB from each sample on (Schroeder's backward integration).
    fn decay_curve(x: &[f32]) -> Vec<f32> {
        let mut sum = 0.0;
        let mut curve: Vec<f64> = x
            .iter()
            .rev()
            .map(|&v| {
                sum += f64::from(v).powi(2);
                sum
            })
            .collect();
        curve.reverse();
        curve
            .iter()
            .map(|e| (10.0 * (e / curve[0]).max(1e-30).log10()) as f32)
            .collect()
    }

    #[test]
    fn reverb_rt60() {
        for (size, expected) in [(0.0, 0.4), (1.0, 3.5)] {
            let ir = impulse_response(size, 6 * 48_000);
            let curve = decay_curve(&left(&ir));
            let at = |db: f32| curve.iter().position(|&e| e <= db).unwrap() as f32 / 48_000.0;
            let rt60 = 2.0 * (at(-35.0) - at(-5.0));
            assert!(
                (rt60 / expected - 1.0).abs() <= 0.25,
                "{rt60} s, not {expected}"
            );
            // Even decay: each tenth of the reverb time is quieter than the one before.
            let slice = (expected * 4800.0) as usize;
            let x = left(&ir);
            let levels: Vec<f32> = x[4800..].chunks(slice).take(9).map(rms_db).collect();
            assert!(levels.windows(2).all(|w| w[1] < w[0]), "{levels:?}");
        }
    }

    #[test]
    fn starts_after_the_predelay() {
        let x = impulse_response(0.5, 4800);
        assert!(x[..2 * 720].iter().all(|&v| v == 0.0));
        assert!(rms_db(&x[2 * 720..]) > -60.0);
    }

    #[test]
    fn as_loud_in_every_room() {
        // Noise with its energy where a voice has it.
        let mut dull = Biquad::high_shelf(2500.0, 0.707, -40.0);
        let mut noise = Noise::new(7).block(8 * 48_000, -20.0);
        for x in &mut noise {
            *x = dull.process(*x);
        }
        for size in [0.0, 0.5, 1.0] {
            let mut r = Reverb::new(1.0, size);
            let out: Vec<f32> = noise.iter().flat_map(|&x| r.process(x)).collect();
            let level = rms_db(&out[8 * 48_000..]);
            let change = level - rms_db(&noise);
            assert!(change.abs() <= 1.0, "{change} dB at size {size}");
        }
    }

    #[test]
    fn the_sides_differ() {
        let x = impulse_response(0.5, 48_000);
        let (mut both, mut l, mut r) = (0.0, 0.0, 0.0);
        for f in x.as_chunks::<2>().0 {
            both += f[0] * f[1];
            l += f[0] * f[0];
            r += f[1] * f[1];
        }
        assert!((both / (l * r).sqrt()).abs() < 0.3);
        assert!((10.0 * (l / r).log10()).abs() < 1.0);
    }
}
