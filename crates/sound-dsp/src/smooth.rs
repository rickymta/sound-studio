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

/// Moves to its target in a straight line and arrives after a fixed time.
pub struct Ramp {
    current: f32,
    target: f32,
    step: f32,
    left: u32,
    samples: u32,
}

impl Ramp {
    pub fn new(v: f32, ms: f32) -> Self {
        Self {
            current: v,
            target: v,
            step: 0.0,
            left: 0,
            samples: ((ms * SAMPLE_RATE as f32 / 1000.0) as u32).max(1),
        }
    }

    pub fn set(&mut self, target: f32) {
        if target != self.target {
            self.target = target;
            self.left = self.samples;
            self.step = (target - self.current) / self.samples as f32;
        }
    }

    /// The value for the next sample.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.current = if self.left == 0 {
                self.target
            } else {
                self.current + self.step
            };
        }
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_arrives_on_time() {
        let mut r = Ramp::new(1.0, 10.0);
        r.set(0.0);
        for i in 1..480 {
            let v = r.next();
            assert!((v - (1.0 - i as f32 / 480.0)).abs() < 1e-3);
        }
        assert_eq!(r.next(), 0.0);
        assert_eq!(r.next(), 0.0);
    }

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
