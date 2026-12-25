//! The only unsafe code of this crate: a safe owner for the object in `cpp/shim.cpp`.

use std::ffi::c_int;
use std::ptr::NonNull;

#[repr(C)]
struct PitchShim {
    _opaque: [u8; 0],
}

unsafe extern "C" {
    fn pitch_shim_new(block: c_int, interval: c_int) -> *mut PitchShim;
    fn pitch_shim_free(shim: *mut PitchShim);
    fn pitch_shim_latency(shim: *const PitchShim) -> c_int;
    fn pitch_shim_reset(shim: *mut PitchShim) -> bool;
    fn pitch_shim_set_semitones(shim: *mut PitchShim, semitones: f32) -> bool;
    fn pitch_shim_process(
        shim: *mut PitchShim,
        left_in: *const f32,
        right_in: *const f32,
        left_out: *mut f32,
        right_out: *mut f32,
        frames: c_int,
    ) -> bool;
}

/// The C++ side failed. It never lets an exception through.
#[derive(Debug)]
pub struct ShimError;

fn check(ok: bool) -> Result<(), ShimError> {
    if ok { Ok(()) } else { Err(ShimError) }
}

pub struct Shim(NonNull<PitchShim>);

// SAFETY: the object owns all its memory, uses no thread-local or global state, and is only
// reachable through this owner, so it may move to another thread.
unsafe impl Send for Shim {}

impl Shim {
    pub fn new(block: u16, interval: u16) -> Result<Self, ShimError> {
        // SAFETY: takes plain numbers; failure comes back as null, which is checked here.
        let raw = unsafe { pitch_shim_new(block.into(), interval.into()) };
        NonNull::new(raw).map(Self).ok_or(ShimError)
    }

    pub fn latency(&self) -> usize {
        // SAFETY: the pointer comes from `pitch_shim_new` and is freed only in `drop`.
        unsafe { pitch_shim_latency(self.0.as_ptr()) as usize }
    }

    pub fn reset(&mut self) -> Result<(), ShimError> {
        // SAFETY: valid pointer as in `latency`; `&mut self` makes the access exclusive.
        check(unsafe { pitch_shim_reset(self.0.as_ptr()) })
    }

    pub fn set_semitones(&mut self, semitones: f32) -> Result<(), ShimError> {
        // SAFETY: as in `reset`.
        check(unsafe { pitch_shim_set_semitones(self.0.as_ptr(), semitones) })
    }

    /// Left and right in, left and right out, all of the same length.
    pub fn process(
        &mut self,
        input: [&[f32]; 2],
        output: [&mut [f32]; 2],
    ) -> Result<(), ShimError> {
        let [left_in, right_in] = input;
        let [left_out, right_out] = output;
        let frames = left_in.len();
        assert!(right_in.len() == frames && left_out.len() == frames && right_out.len() == frames);
        let count = c_int::try_from(frames).map_err(|_| ShimError)?;
        // SAFETY: valid exclusive pointer as in `reset`. All four slices hold `frames` samples,
        // checked above, the output slices cannot overlap anything, and C++ keeps none of them.
        check(unsafe {
            pitch_shim_process(
                self.0.as_ptr(),
                left_in.as_ptr(),
                right_in.as_ptr(),
                left_out.as_mut_ptr(),
                right_out.as_mut_ptr(),
                count,
            )
        })
    }
}

impl Drop for Shim {
    fn drop(&mut self) {
        // SAFETY: the pointer comes from `pitch_shim_new` and this is the only place freeing it.
        unsafe { pitch_shim_free(self.0.as_ptr()) }
    }
}
