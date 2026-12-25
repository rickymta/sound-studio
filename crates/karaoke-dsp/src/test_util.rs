//! Signals and measurements shared by the tests. Everything is repeatable.

use std::f64::consts::TAU;

/// White noise between -1 and 1 from a fixed seed.
pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u64 << 23) as f32) - 1.0
    }

    /// Noise with the given RMS level in dBFS.
    pub fn block(&mut self, frames: usize, rms_db: f32) -> Vec<f32> {
        let gain = crate::params::db_to_gain(rms_db) * 3.0_f32.sqrt();
        (0..frames).map(|_| self.next() * gain).collect()
    }
}

/// A sine with the given peak amplitude.
pub fn sine(hz: f64, amplitude: f32, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| (i as f64 * hz / 48_000.0 * TAU).sin() as f32 * amplitude)
        .collect()
}

pub fn stereo(mono: &[f32]) -> Vec<f32> {
    mono.iter().flat_map(|&x| [x, x]).collect()
}

pub fn left(stereo: &[f32]) -> Vec<f32> {
    stereo.iter().step_by(2).copied().collect()
}

pub fn rms_db(x: &[f32]) -> f32 {
    let power = x.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / x.len() as f64;
    (10.0 * power.max(1e-30).log10()) as f32
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

/// Largest difference between neighbouring samples.
pub fn steepest(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0, |m, w| m.max((w[1] - w[0]).abs()))
}

/// The usual settings, but with every volume at 0 dB and no effect on the music.
pub fn unity() -> crate::params::ParamStore {
    use crate::params::{ParamId, ParamStore};
    let params = ParamStore::new();
    for id in [
        ParamId::VoiceGain,
        ParamId::MusicGain,
        ParamId::MasterGain,
        ParamId::MusicClarity,
        ParamId::MusicWidth,
        ParamId::MusicBass,
    ] {
        params.set(id, 0.0);
    }
    params
}
