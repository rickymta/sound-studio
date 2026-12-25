//! Key change for the music, around the Signalsmith Stretch library.

mod ffi;

use ffi::{Shim, ShimError};

/// 80 ms at 48 kHz, which is also the latency.
const BLOCK: u16 = 3840;
/// 16 ms. The shifter plays pure tones slightly off, and more so with a longer interval: at 960
/// a 440 Hz tone at key −5 comes out 0.54 % sharp, at 768 0.43 %. Shorter than this, the notes of
/// a chord are told apart less well.
const INTERVAL: u16 = 768;
const FADE_FRAMES: usize = 2400;
/// Longer input is handled in pieces of this size, so the buffers never grow.
const CHUNK: usize = 480;
const MAX_KEY: i32 = 6;
/// Far above any real music; keeps squares of broken samples from overflowing.
const MAX_SAMPLE: f32 = 32.0;

/// Changes the key of 48 kHz stereo music without changing its speed.
///
/// `process` does not allocate or lock. At key 0 the music passes through untouched and at no
/// cost. Leaving key 0 takes `latency_frames` to fill the shifter, during which the music goes
/// on unchanged, and then a 50 ms crossfade; going back is the crossfade alone.
pub struct PitchShifter {
    shim: Shim,
    key: i32,
    /// Whether the shifter is taking in music. If not, its contents are stale.
    running: bool,
    /// Frames the shifter still needs before its output is complete.
    warm_up: usize,
    /// Position in the crossfade: 0 is the untouched music, `FADE_FRAMES` the shifted one.
    fade: usize,
    /// Set for good if the C++ side ever fails; the music then plays in its own key.
    broken: bool,
    input: [[f32; CHUNK]; 2],
    output: [[f32; CHUNK]; 2],
}

impl PitchShifter {
    /// # Panics
    /// If there is not enough memory.
    pub fn new() -> Self {
        Self {
            shim: Shim::new(BLOCK, INTERVAL).expect("not enough memory for key change"),
            key: 0,
            running: false,
            warm_up: 0,
            fade: 0,
            broken: false,
            input: [[0.0; CHUNK]; 2],
            output: [[0.0; CHUNK]; 2],
        }
    }

    /// Limited to −6…+6. Cheap when nothing changes, so it may be called for every block.
    pub fn set_semitones(&mut self, n: i32) {
        let key = n.clamp(-MAX_KEY, MAX_KEY);
        if key == self.key {
            return;
        }
        self.key = key;
        // On the way to 0 the old key stays, as it is still heard while fading out.
        if key != 0 {
            let result = self.shim.set_semitones(key as f32);
            self.note(result);
        }
    }

    /// Interleaved stereo; both slices must have the same length. Any output beyond the input
    /// is filled with silence.
    pub fn process(&mut self, stereo_in: &[f32], stereo_out: &mut [f32]) {
        debug_assert_eq!(stereo_in.len(), stereo_out.len());
        let len = stereo_in.len().min(stereo_out.len());
        let (stereo_out, rest) = stereo_out.split_at_mut(len);
        rest.fill(0.0);
        stereo_out.copy_from_slice(&stereo_in[..len]);
        for block in stereo_out.chunks_mut(CHUNK * 2) {
            self.process_block(block);
        }
    }

    /// How much later the music comes out: 0 at key 0, otherwise the same for every key.
    pub fn latency_frames(&self) -> usize {
        if self.key == 0 || self.broken {
            0
        } else {
            self.shim.latency()
        }
    }

    fn process_block(&mut self, block: &mut [f32]) {
        let shifted = self.key != 0;
        if self.broken || (!shifted && (self.fade == 0 || !self.running)) {
            self.running = false;
            self.fade = 0;
            return;
        }
        if !self.running {
            let result = self.shim.reset();
            self.note(result);
            self.running = true;
            self.warm_up = self.shim.latency();
        }

        let frames = block.len() / 2;
        let [in_left, in_right] = &mut self.input;
        for ((frame, left), right) in block
            .as_chunks::<2>()
            .0
            .iter()
            .zip(&mut *in_left)
            .zip(&mut *in_right)
        {
            *left = tame(frame[0]);
            *right = tame(frame[1]);
        }
        let [out_left, out_right] = &mut self.output;
        let result = self.shim.process(
            [&in_left[..frames], &in_right[..frames]],
            [&mut out_left[..frames], &mut out_right[..frames]],
        );
        if result.is_err() {
            self.note(result);
            return;
        }

        for ((frame, &left), &right) in block
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(&*out_left)
            .zip(&*out_right)
        {
            if self.warm_up > 0 {
                self.warm_up -= 1;
            } else if shifted {
                self.fade = (self.fade + 1).min(FADE_FRAMES);
            } else {
                self.fade = self.fade.saturating_sub(1);
            }
            // The two are unrelated in phase, but only a sum of 1 can never exceed the peaks.
            let x = self.fade as f32 / FADE_FRAMES as f32;
            let wet = x * x * (3.0 - 2.0 * x);
            if self.fade > 0 {
                frame[0] += (left - frame[0]) * wet;
                frame[1] += (right - frame[1]) * wet;
            }
        }
    }

    fn note(&mut self, result: Result<(), ShimError>) {
        self.broken |= result.is_err();
    }
}

impl Default for PitchShifter {
    fn default() -> Self {
        Self::new()
    }
}

/// Without this a single NaN would stay in the shifter's memory for good.
fn tame(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-MAX_SAMPLE, MAX_SAMPLE)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests;
