//! Evens out loud and quiet singing.

use crate::SAMPLE_RATE;
use crate::flush;
use crate::params::{db_to_gain, gain_to_db};
use crate::smooth::Smoothed;

const ATTACK_MS: f32 = 5.0;
const RELEASE_MS: f32 = 120.0;
/// The ratio sets in gradually over this range around the threshold.
const KNEE_DB: f32 = 6.0;

pub struct Compressor {
    /// 1 while switched on.
    engaged: Smoothed,
    amount: Smoothed,
    peak: f32,
    level: f32,
    attack: f32,
    release: f32,
}

impl Compressor {
    pub fn new(on: bool, amount: f32) -> Self {
        let decay = |ms: f32| (-1000.0 / (ms * SAMPLE_RATE as f32)).exp();
        Self {
            engaged: Smoothed::new(f32::from(on), 20.0),
            amount: Smoothed::new(amount, 20.0),
            peak: 0.0,
            level: 0.0,
            attack: 1.0 - decay(ATTACK_MS),
            release: decay(RELEASE_MS),
        }
    }

    /// `amount` from 0 to 1 sets ratio, threshold and make-up gain together.
    pub fn set(&mut self, on: bool, amount: f32) {
        self.engaged.set(f32::from(on));
        self.amount.set(amount);
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        self.peak = flush(x.abs().max(self.peak * self.release));
        self.level += (self.peak - self.level) * self.attack;
        let engaged = self.engaged.next();
        let a = self.amount.next();
        if engaged == 0.0 {
            return x;
        }
        let ratio = 1.0 + 5.0 * a;
        let threshold = -12.0 - 18.0 * a;
        let makeup = 6.0 * a;
        let over = gain_to_db(self.level) - threshold;
        let over = if over <= -KNEE_DB / 2.0 {
            0.0
        } else if over < KNEE_DB / 2.0 {
            (over + KNEE_DB / 2.0).powi(2) / (2.0 * KNEE_DB)
        } else {
            over
        };
        x * db_to_gain((makeup - over * (1.0 - 1.0 / ratio)) * engaged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::db_to_gain;
    use crate::test_util::{rms_db, sine};

    /// Output level of a tone with the given peak level, after settling.
    fn level(peak_db: f32, amount: f32) -> f32 {
        let mut c = Compressor::new(true, amount);
        let out: Vec<f32> = sine(440.0, db_to_gain(peak_db), 96_000)
            .iter()
            .map(|&x| c.process(x))
            .collect();
        rms_db(&out[48_000..]) + 3.01
    }

    #[test]
    fn compressor_levels() {
        assert!(level(-10.0, 1.0) - level(-30.0, 1.0) <= 10.0);
    }

    #[test]
    fn makeup_and_ratio_follow_the_amount() {
        // Far below the threshold only the makeup gain acts.
        assert!((level(-50.0, 1.0) + 44.0).abs() < 0.3);
        assert!((level(-50.0, 0.5) + 47.0).abs() < 0.3);
        // a = 0.5: threshold -21 dB, ratio 3.5, makeup 3 dB.
        let expected = -21.0 + 15.0 / 3.5 + 3.0;
        assert!((level(-6.0, 0.5) - expected).abs() < 1.0);
    }

    #[test]
    fn switched_off_it_changes_nothing() {
        let mut c = Compressor::new(false, 1.0);
        for x in sine(440.0, 0.9, 4800) {
            assert_eq!(c.process(x), x);
        }
    }
}
