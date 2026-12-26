//! Signal processing for SoundStudio. Knows nothing about devices, so all of it can be tested
//! without any.

/// Everything inside the app runs at this rate.
pub const SAMPLE_RATE: u32 = 48_000;

/// Makes a sample from a driver safe to feed into filters: NaN and infinity become silence, and
/// absurd values are limited to +18 dBFS. Without this one bad sample would circulate in the
/// echo for ever.
pub(crate) fn sanitize(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(-8.0, 8.0)
    } else {
        0.0
    }
}

/// Rounds values too small to hear to zero; the processor is very slow with the tiniest ones.
pub(crate) fn flush(x: f32) -> f32 {
    if x.abs() < 1e-15 { 0.0 } else { x }
}

pub mod ambient;
pub mod biquad;
pub mod compressor;
// Its test uses a call that newer clippy versions object to.
#[cfg_attr(test, allow(clippy::chunks_exact_to_as_chunks))]
pub mod drift;
pub mod duck;
pub mod echo;
pub mod enhance;
pub mod gate;
pub mod howl;
pub mod limiter;
pub mod mixer;
pub mod music;
pub mod params;
pub mod reverb;
pub mod smooth;
pub mod voice;

#[cfg(test)]
mod test_util;
