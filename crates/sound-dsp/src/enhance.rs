//! Effects that make finished music sound clearer, wider and louder. Each of them, at zero,
//! returns exactly what it was given.

use crate::biquad::Biquad;
use crate::limiter::Limiter;
use crate::params::{db_to_gain, gain_to_db};
use crate::smooth::Smoothed;
use crate::{SAMPLE_RATE, flush};

type Frame = [f32; 2];

/// Adds detail at the top: quiet high tones are lifted most, loud ones hardly at all, and the
/// bending in between creates a few overtones.
pub struct Exciter {
    treble: [Biquad; 2],
    amount: Smoothed,
}

/// How early the lifted part bends.
const BEND: f32 = 8.0;

impl Exciter {
    /// `amount` from 0 to 1.
    pub fn new(amount: f32) -> Self {
        Self {
            treble: std::array::from_fn(|_| Biquad::high_pass(3000.0, 0.707)),
            amount: Smoothed::new(amount, 20.0),
        }
    }

    pub fn set(&mut self, amount: f32) {
        self.amount.set(amount);
    }

    #[inline]
    pub fn process(&mut self, frame: Frame) -> Frame {
        let amount = self.amount.next();
        std::array::from_fn(|side| {
            let treble = self.treble[side].process(frame[side]);
            frame[side] + amount * (treble * BEND).tanh() / BEND
        })
    }
}

/// Makes what differs between left and right louder than what both share.
pub struct Width {
    amount: Smoothed,
}

impl Width {
    /// `amount` from 0 to 1.
    pub fn new(amount: f32) -> Self {
        Self {
            amount: Smoothed::new(amount, 20.0),
        }
    }

    pub fn set(&mut self, amount: f32) {
        self.amount.set(amount);
    }

    #[inline]
    pub fn process(&mut self, [l, r]: Frame) -> Frame {
        let amount = self.amount.next();
        let more_side = (l - r) * 0.5 * amount * 1.2;
        let less_middle = (l + r) * 0.5 * amount * 0.15;
        [l + more_side - less_middle, r - more_side - less_middle]
    }
}

/// Samples between two looks at the level.
const STEP: usize = 16;
const STEPS_PER_SECOND: f32 = SAMPLE_RATE as f32 / STEP as f32;

/// The recent loudness of both sides together.
struct Loudness {
    power: f32,
    coeff: f32,
}

impl Loudness {
    fn new(ms: f32) -> Self {
        Self {
            power: 0.0,
            coeff: 1.0 - (-1000.0 / (ms * SAMPLE_RATE as f32)).exp(),
        }
    }

    #[inline]
    fn add(&mut self, [l, r]: Frame) {
        let now = (l * l + r * r) * 0.5;
        self.power = flush(self.power + (now - self.power) * self.coeff);
    }

    fn db(&self) -> f32 {
        gain_to_db(self.power.sqrt())
    }
}

/// Brings songs to about the same loudness, too slowly to be heard within a song.
pub struct Leveler {
    on: bool,
    low_cut: [Biquad; 2],
    loudness: Loudness,
    gain_db: f32,
    gain: f32,
    counter: usize,
}

const LEVEL_TARGET_DB: f32 = -16.0;
/// Anything quieter is a pause and says nothing about the song.
const PAUSE_DB: f32 = -50.0;
const LEVEL_RANGE_DB: (f32, f32) = (-12.0, 9.0);
const LEVEL_UP_DB_S: f32 = 1.0;
const LEVEL_DOWN_DB_S: f32 = 4.0;
/// Back to normal after it was turned off.
const LEVEL_OFF_DB_S: f32 = 30.0;

impl Leveler {
    pub fn new(on: bool) -> Self {
        Self {
            on,
            low_cut: std::array::from_fn(|_| Biquad::high_pass(60.0, 0.707)),
            loudness: Loudness::new(400.0),
            gain_db: 0.0,
            gain: 1.0,
            counter: 0,
        }
    }

    pub fn set(&mut self, on: bool) {
        self.on = on;
    }

    fn adjust(&mut self) {
        let level = self.loudness.db();
        let (wanted, up, down) = if !self.on {
            (0.0, LEVEL_OFF_DB_S, LEVEL_OFF_DB_S)
        } else if level < PAUSE_DB {
            return;
        } else {
            let (low, high) = LEVEL_RANGE_DB;
            let wanted = (LEVEL_TARGET_DB - level).clamp(low, high);
            (wanted, LEVEL_UP_DB_S, LEVEL_DOWN_DB_S)
        };
        if wanted != self.gain_db {
            let step = wanted - self.gain_db;
            self.gain_db += step.clamp(-down / STEPS_PER_SECOND, up / STEPS_PER_SECOND);
            self.gain = db_to_gain(self.gain_db);
        }
    }

    #[inline]
    pub fn process(&mut self, frame: Frame) -> Frame {
        self.loudness.add(std::array::from_fn(|side| {
            self.low_cut[side].process(frame[side])
        }));
        if self.counter == 0 {
            self.counter = STEP;
            self.adjust();
        }
        self.counter -= 1;
        frame.map(|x| x * self.gain)
    }
}

/// Louder without louder peaks. Always 1 ms late, so that turning it on makes no jump.
pub struct Booster {
    boost_db: f32,
    /// How much of the boost a loud song does not get.
    held_back_db: f32,
    loudness: Loudness,
    gain: Smoothed,
    counter: usize,
    limiter: Limiter,
}

/// From here on more boost brings less and less, so that loud songs are not crushed.
const BOOST_KNEE_DB: f32 = -12.0;
const BOOST_SLOPE: f32 = 0.6;
const HOLD_BACK_MS: f32 = 20.0;
/// Slow, so that a loud song after a short pause does not start too loud.
const LET_GO_MS: f32 = 3000.0;

impl Booster {
    pub fn new(boost_db: f32) -> Self {
        Self {
            boost_db,
            held_back_db: 0.0,
            loudness: Loudness::new(100.0),
            gain: Smoothed::new(db_to_gain(boost_db), 20.0),
            counter: 0,
            limiter: Limiter::with_ceiling(1.0),
        }
    }

    pub fn set(&mut self, boost_db: f32) {
        self.boost_db = boost_db;
    }

    fn adjust(&mut self) {
        let level = self.loudness.db();
        // A pause says nothing about the next song.
        if level >= PAUSE_DB {
            let over = (level + self.boost_db - BOOST_KNEE_DB).max(0.0);
            // Never quieter than what came in.
            let wanted = (over * BOOST_SLOPE).min(self.boost_db);
            let ms = if wanted > self.held_back_db {
                HOLD_BACK_MS
            } else {
                LET_GO_MS
            };
            let step = 1000.0 / (ms * STEPS_PER_SECOND);
            self.held_back_db += (wanted - self.held_back_db) * step;
        }
        let boost = (self.boost_db - self.held_back_db).max(0.0);
        self.gain.set(db_to_gain(boost));
    }

    /// Works in place on interleaved stereo.
    pub fn process(&mut self, stereo: &mut [f32]) {
        for frame in stereo.as_chunks_mut::<2>().0 {
            self.loudness.add(*frame);
            if self.counter == 0 {
                self.counter = STEP;
                self.adjust();
            }
            self.counter -= 1;
            let gain = self.gain.next();
            *frame = frame.map(|x| x * gain);
        }
        self.limiter.process(stereo);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{Noise, left, peak, rms_db, sine, stereo};

    fn each(x: &[f32], mut f: impl FnMut(Frame) -> Frame) -> Vec<f32> {
        x.as_chunks::<2>().0.iter().flat_map(|&v| f(v)).collect()
    }

    fn gain_at(hz: f64, amplitude: f32) -> f32 {
        let x = stereo(&sine(hz, amplitude, 24_000));
        let mut e = Exciter::new(1.0);
        rms_db(&each(&x, |f| e.process(f))[9600..]) - rms_db(&x[9600..])
    }

    #[test]
    fn exciter_lifts_quiet_treble_only() {
        assert!(gain_at(9000.0, 0.01) > 4.0);
        assert!(gain_at(9000.0, 0.8) < 2.0);
        assert!(gain_at(200.0, 0.1).abs() < 0.2);
    }

    #[test]
    fn width_leaves_the_middle_nearly_alone() {
        let both = stereo(&sine(500.0, 0.2, 4800));
        let apart: Vec<f32> = sine(500.0, 0.2, 4800)
            .iter()
            .flat_map(|&x| [x, -x])
            .collect();
        let change = |x: &[f32]| {
            let mut w = Width::new(1.0);
            rms_db(&each(x, |f| w.process(f))) - rms_db(x)
        };
        assert!((change(&both) + 1.4).abs() < 0.1);
        assert!((change(&apart) - 6.8).abs() < 0.1);
    }

    #[test]
    fn songs_end_up_equally_loud() {
        for db in [-24.0, -8.0] {
            let x = Noise::new(5).block(2 * 12 * 48_000, db);
            let mut l = Leveler::new(true);
            let out = each(&x, |f| l.process(f));
            assert!((rms_db(&out[2 * 11 * 48_000..]) + 16.0).abs() < 1.0, "{db}");
        }
    }

    #[test]
    fn a_pause_is_not_turned_up() {
        let mut l = Leveler::new(true);
        let hiss = Noise::new(6).block(2 * 5 * 48_000, -70.0);
        assert_eq!(each(&hiss, |f| l.process(f)), hiss);
    }

    #[test]
    fn boost_is_louder_but_never_over_full_scale() {
        let boosted = |db: f32| {
            let x = Noise::new(7).block(2 * 48_000, db);
            let mut out = x.clone();
            let mut b = Booster::new(12.0);
            for block in out.chunks_mut(256) {
                b.process(block);
            }
            assert!(peak(&out) <= 1.0);
            rms_db(&out[48_000..]) - rms_db(&x[48_000..])
        };
        // A quiet song gets all of it, a loud one a part.
        assert!((boosted(-30.0) - 12.0).abs() < 0.3);
        assert!((3.0..9.0).contains(&boosted(-14.0)));
    }

    #[test]
    fn a_loud_song_does_not_swell_up_after_a_pause() {
        let mut x = Noise::new(9).block(2 * 48_000, -14.0);
        x.extend([0.0; 2 * 96_000]);
        x.extend(Noise::new(9).block(2 * 48_000, -14.0));
        let mut b = Booster::new(6.0);
        b.process(&mut x);
        let start = 2 * (48_000 + 96_000);
        let begin = rms_db(&x[start..start + 9600]);
        let settled = rms_db(&x[start + 48_000..]);
        assert!((begin - settled).abs() < 1.0, "{begin} {settled}");
    }

    #[test]
    fn no_boost_is_only_a_delay() {
        let x = Noise::new(8).block(4800, -6.0);
        let mut out: Vec<f32> = x.iter().map(|v| v.clamp(-1.0, 1.0)).collect();
        let x = out.clone();
        Booster::new(0.0).process(&mut out);
        assert_eq!(left(&out)[48..], left(&x)[..2400 - 48]);
    }
}
