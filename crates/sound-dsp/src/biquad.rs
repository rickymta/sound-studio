//! Second-order filters.
//!
//! These are state-variable filters (Simper's trapezoidal form) and not the usual direct form:
//! their memory holds real signal levels, so the gain can move while sound plays without a click.

use crate::smooth::Smoothed;
use crate::{SAMPLE_RATE, flush};
use std::f32::consts::PI;

#[derive(Clone, Copy)]
enum Shape {
    LowShelf,
    Peak,
    HighShelf,
    HighPass,
    Notch,
}

#[derive(Clone)]
pub struct Biquad {
    shape: Shape,
    /// Prewarped frequency, before the shift that shelves need.
    warped: f32,
    q: f32,
    a: [f32; 3],
    m: [f32; 3],
    state: [f32; 2],
}

impl Biquad {
    pub fn low_shelf(freq: f32, q: f32, gain_db: f32) -> Self {
        Self::new(Shape::LowShelf, freq, q, gain_db)
    }

    pub fn peak(freq: f32, q: f32, gain_db: f32) -> Self {
        Self::new(Shape::Peak, freq, q, gain_db)
    }

    pub fn high_shelf(freq: f32, q: f32, gain_db: f32) -> Self {
        Self::new(Shape::HighShelf, freq, q, gain_db)
    }

    pub fn high_pass(freq: f32, q: f32) -> Self {
        Self::new(Shape::HighPass, freq, q, 0.0)
    }

    /// A cut of `depth_db` (negative) that is `freq / q` wide whatever its depth.
    pub fn notch(freq: f32, q: f32, depth_db: f32) -> Self {
        Self::new(Shape::Notch, freq, q, depth_db)
    }

    fn new(shape: Shape, freq: f32, q: f32, gain_db: f32) -> Self {
        let mut f = Self {
            shape,
            warped: (PI * freq / SAMPLE_RATE as f32).tan(),
            q,
            a: [0.0; 3],
            m: [0.0; 3],
            state: [0.0; 2],
        };
        f.set_gain_db(gain_db);
        f
    }

    /// Changes the gain and keeps the sound running. No effect on a high-pass.
    pub fn set_gain_db(&mut self, gain_db: f32) {
        // Square root of the linear gain.
        let a = 10.0_f32.powf(gain_db / 40.0);
        let (mut g, mut k) = (self.warped, 1.0 / self.q);
        self.m = match self.shape {
            Shape::LowShelf => {
                g /= a.sqrt();
                [1.0, k * (a - 1.0), a * a - 1.0]
            }
            Shape::HighShelf => {
                g *= a.sqrt();
                [a * a, k * (1.0 - a) * a, 1.0 - a * a]
            }
            Shape::Peak => {
                k /= a;
                [1.0, k * (a * a - 1.0), 0.0]
            }
            Shape::Notch => [1.0, k * (a * a - 1.0), 0.0],
            Shape::HighPass => [1.0, -k, -1.0],
        };
        let a1 = 1.0 / (1.0 + g * (g + k));
        self.a = [a1, g * a1, g * g * a1];
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let [a1, a2, a3] = self.a;
        let [s1, s2] = self.state;
        let v3 = x - s2;
        let v1 = a1 * s1 + a2 * v3;
        let v2 = s2 + a2 * s1 + a3 * v3;
        self.state = [flush(2.0 * v1 - s1), flush(2.0 * v2 - s2)];
        self.m[0] * x + self.m[1] * v1 + self.m[2] * v2
    }
}

/// Samples between two steps of a moving tone control.
const STEP: usize = 16;

/// `N` filters in a row for `CH` channels. Changes glide over 20 ms.
pub struct ToneControl<const CH: usize, const N: usize = 3> {
    bands: [[Biquad; N]; CH],
    gain_db: [Smoothed; N],
    /// The gains the filters are set to now.
    applied: [f32; N],
    counter: usize,
}

impl<const CH: usize> ToneControl<CH> {
    /// Bass, middle and treble.
    pub fn new(freqs: [f32; 3], mid_q: f32, gain_db: [f32; 3]) -> Self {
        let bands = [
            Biquad::low_shelf(freqs[0], 0.707, gain_db[0]),
            Biquad::peak(freqs[1], mid_q, gain_db[1]),
            Biquad::high_shelf(freqs[2], 0.707, gain_db[2]),
        ];
        Self::with_bands(bands, gain_db)
    }
}

impl<const CH: usize, const N: usize> ToneControl<CH, N> {
    /// `gain_db` are the gains the filters already have.
    pub fn with_bands(bands: [Biquad; N], gain_db: [f32; N]) -> Self {
        Self {
            bands: std::array::from_fn(|_| bands.clone()),
            gain_db: gain_db.map(|db| Smoothed::new(db, 20.0 / STEP as f32)),
            applied: gain_db,
            counter: 0,
        }
    }

    pub fn set(&mut self, gain_db: [f32; N]) {
        for (s, db) in self.gain_db.iter_mut().zip(gain_db) {
            s.set(db);
        }
    }

    #[inline]
    pub fn process(&mut self, mut frame: [f32; CH]) -> [f32; CH] {
        if self.counter == 0 {
            self.counter = STEP;
            for b in 0..N {
                let db = self.gain_db[b].next();
                if db != self.applied[b] {
                    self.applied[b] = db;
                    for channel in &mut self.bands {
                        channel[b].set_gain_db(db);
                    }
                }
            }
        }
        self.counter -= 1;
        for (x, bands) in frame.iter_mut().zip(&mut self.bands) {
            for band in bands {
                *x = band.process(*x);
            }
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{rms_db, sine, steepest};

    /// Change in level of a tone, in dB, once the filter has settled.
    fn response(mut f: Biquad, hz: f64) -> f32 {
        let input = sine(hz, 0.1, 48_000);
        let out: Vec<f32> = input.iter().map(|&x| f.process(x)).collect();
        rms_db(&out[24_000..]) - rms_db(&input[24_000..])
    }

    #[test]
    fn biquad_gain() {
        let shelf = || Biquad::low_shelf(150.0, 0.707, 12.0);
        assert!((response(shelf(), 40.0) - 12.0).abs() <= 1.0);
        assert!(response(shelf(), 5000.0).abs() < 0.5);
    }

    #[test]
    fn other_shapes() {
        let high = || Biquad::high_shelf(6000.0, 0.707, -12.0);
        assert!((response(high(), 18_000.0) + 12.0).abs() <= 1.0);
        assert!(response(high(), 300.0).abs() < 0.5);
        let peak = || Biquad::peak(1500.0, 0.8, 9.0);
        assert!((response(peak(), 1500.0) - 9.0).abs() < 0.1);
        assert!(response(peak(), 30.0).abs() < 0.5);
        let hp = || Biquad::high_pass(80.0, 0.707);
        assert!(response(hp(), 20.0) < -20.0);
        assert!((response(hp(), 80.0) + 3.0).abs() < 0.2);
        assert!(response(hp(), 1000.0).abs() < 0.1);
    }

    #[test]
    fn notch_is_deep_and_narrow() {
        let notch = || Biquad::notch(1200.0, 30.0, -24.0);
        assert!((response(notch(), 1200.0) + 24.0).abs() < 0.5);
        // A semitone away the voice is untouched.
        assert!(response(notch(), 1271.0) > -1.0);
    }

    #[test]
    fn zero_gain_changes_nothing() {
        let mut t = ToneControl::<1>::new([150.0, 1500.0, 6000.0], 0.8, [0.0; 3]);
        for x in sine(440.0, 0.5, 1000) {
            assert_eq!(t.process([x]), [x]);
        }
    }

    #[test]
    fn tone_jump_does_not_click() {
        for band in 0..3 {
            let mut t = ToneControl::<1>::new([150.0, 1500.0, 6000.0], 0.8, [-12.0; 3]);
            let mut out = Vec::new();
            for (i, x) in sine(440.0, 0.1, 48_000).into_iter().enumerate() {
                if i == 20_000 {
                    let mut db = [-12.0; 3];
                    db[band] = 12.0;
                    t.set(db);
                }
                out.push(t.process([x])[0]);
            }
            let steady = steepest(&out[10_000..20_000]).max(steepest(&out[40_000..]));
            assert!(
                steepest(&out[20_000..40_000]) <= 1.3 * steady,
                "band {band}"
            );
        }
    }
}
