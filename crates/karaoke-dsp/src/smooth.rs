//! Glides a value to its target so that moving a control never clicks.

use crate::SAMPLE_RATE;

pub struct Smoothed {
    current: f32,
    target: f32,
    coeff: f32,
}

impl Smoothed {
    /// `ms` is the time constant: about 63 % of the way after `ms`, 99 % after five times that.
    pub fn new(v: f32, ms: f32) -> Self {
        let samples = (ms * SAMPLE_RATE as f32 / 1000.0).max(1.0);
        Self {
            current: v,
            target: v,
            coeff: 1.0 - (-1.0 / samples).exp(),
        }
    }

    pub fn set(&mut self, target: f32) {
        self.target = target;
    }

    /// The value for the next sample.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        self.current += (self.target - self.current) * self.coeff;
        if (self.target - self.current).abs() < 1e-6 {
            self.current = self.target;
        }
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothed_has_no_jump() {
        let mut s = Smoothed::new(0.0, 20.0);
        s.set(1.0);
        let mut last = 0.0;
        for _ in 0..SAMPLE_RATE / 10 {
            let v = s.next();
            assert!((v - last).abs() <= 0.01);
            last = v;
        }
        assert!(last >= 0.99);
    }
}
