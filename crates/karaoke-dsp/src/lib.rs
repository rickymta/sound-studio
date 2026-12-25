//! Signal processing for KaraokeStudio. Knows nothing about devices, so all of it can be tested
//! without any.

/// Everything inside the app runs at this rate.
pub const SAMPLE_RATE: u32 = 48_000;

pub mod biquad;
pub mod compressor;
pub mod drift;
pub mod duck;
pub mod echo;
pub mod gate;
pub mod howl;
pub mod limiter;
pub mod mixer;
pub mod music;
pub mod params;
pub mod reverb;
pub mod smooth;
pub mod voice;
