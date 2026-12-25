//! Stops the whistle that builds up when the microphone hears its own loudspeaker.
//!
//! A howl is one tone that stays in place, has no overtones and keeps growing. A sung note has
//! overtones, so it is left alone; in doubt nothing happens until the tone gets loud. Each howl
//! gets a narrow cut. If that does not help, the whole voice goes down for a moment.

use crate::biquad::Biquad;
use crate::params::db_to_gain;
use crate::smooth::Smoothed;
use crate::{SAMPLE_RATE, sanitize};
use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::f32::consts::TAU;
use std::sync::Arc;

const FFT: usize = 2048;
const HOP: usize = 512;
const HZ_PER_BIN: f32 = SAMPLE_RATE as f32 / FFT as f32;
const HOPS_PER_SECOND: f32 = SAMPLE_RATE as f32 / HOP as f32;
/// Howls are looked for from 117 Hz to 16 kHz.
const LOWEST_BIN: usize = 5;
const HIGHEST_BIN: usize = 682;
/// Below this level a tone is not worth acting on.
const FAINTEST_DB: f32 = -60.0;
/// How far a howl stands above the average of the spectrum, and above its own overtones.
const PROMINENCE_DB: f32 = 25.0;
/// A howl shows all its signs for this many steps (150 ms) ...
const LASTING: usize = 14;
/// ... in which it grows by this much, unless it is this loud already.
const GROWTH_DB: f32 = 3.0;
const LOUD_DB: f32 = -6.0;
/// A howl keeps its pitch better than this.
const STEADY_HZ: f32 = 12.0;

/// A howl that has reached its limit no longer grows, and once something clips it has overtones
/// too. What gives it away is that it stands perfectly still for 300 ms, as no singer can.
const STILL: usize = 28;
const STILL_PITCH: f32 = 0.001;
const STILL_LEVEL_DB: f32 = 1.0;
/// Quieter than this it may be a held note of the music.
const STILL_FAINTEST_DB: f32 = -20.0;

/// Several howls that clip together chase each other across the spectrum. But they are louder
/// than a full-scale sine (-3 dBFS on average) without a pause, and no singing is, so after
/// half a second of that the voice goes down.
const BLARING_POWER: f32 = 0.5;
const BLARING: usize = 47;

const NOTCHES: usize = 6;
const NOTCH_Q: f32 = 30.0;
const SHALLOW_DB: f32 = -12.0;
const DEEP_DB: f32 = -24.0;
/// Samples between two steps of a moving notch depth.
const STEP: usize = 16;
/// Steps until the spectrum no longer contains sound from before a new notch.
const BLIND: usize = FFT / HOP;
/// 300 ms after the first cut, the tone must have gone down.
const VERDICT: usize = 28;
/// Another howl between the verdict and this long (1 s) after the first cut means that there
/// are too many to cut one by one.
const TRIAL: usize = 94;
/// Notches go after this long without a howl.
const QUIET_HOPS: usize = (30.0 * HOPS_PER_SECOND) as usize;

const DUCK_DB: f32 = -20.0;
const DUCK_DOWN: f32 = -DUCK_DB / (0.020 * SAMPLE_RATE as f32);
const DUCK_HOLD: usize = 2 * SAMPLE_RATE as usize;
const DUCK_UP: f32 = -DUCK_DB / (2.0 * SAMPLE_RATE as f32);

/// The most drastic thing done in one call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HowlAction {
    None,
    Notched { hz: f32 },
    Ducked,
}

struct Notch {
    hz: f32,
    filter: Biquad,
    depth: Smoothed,
    target: f32,
    /// False once the depth is back to zero and the slot can be used again.
    active: bool,
}

/// The strongest tone in the spectrum.
#[derive(Clone, Copy)]
struct Tone {
    hz: f32,
    /// dBFS.
    level: f32,
    /// It has no overtones and is not one itself.
    alone: bool,
}

/// A tone that looks like a howl, followed from one step to the next.
#[derive(Clone, Copy)]
struct Suspect {
    first_hz: f32,
    hz: f32,
    steps: usize,
    /// The last levels, oldest first.
    levels: [f32; LASTING + 1],
}

pub struct HowlGuard {
    on: bool,
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    /// The last `FFT` samples after the notches, as a ring.
    recent: Vec<f32>,
    pos: usize,
    input: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    magnitude: Vec<f32>,
    suspect: Option<Suspect>,
    /// A tone that has not moved at all, and for how many steps.
    still: Option<(Tone, usize)>,
    /// Of the voice before the notches, since the last step.
    energy: f32,
    /// For how many steps the voice has been impossibly loud.
    blaring: usize,
    blind: usize,
    notches: [Notch; NOTCHES],
    /// Steps since the first cut against the present howl, and its level then.
    trial: Option<(usize, f32)>,
    quiet: usize,
    counter: usize,
    duck_db: f32,
    duck_hold: usize,
}

impl HowlGuard {
    pub fn new(on: bool) -> Self {
        let fft = RealFftPlanner::new().plan_fft_forward(FFT);
        Self {
            on,
            window: (0..FFT)
                .map(|i| 0.5 - 0.5 * (i as f32 / FFT as f32 * TAU).cos())
                .collect(),
            recent: vec![0.0; FFT],
            pos: 0,
            input: fft.make_input_vec(),
            spectrum: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            magnitude: vec![0.0; FFT / 2 + 1],
            fft,
            suspect: None,
            still: None,
            energy: 0.0,
            blaring: 0,
            blind: 0,
            notches: std::array::from_fn(|_| Notch {
                hz: 0.0,
                filter: Biquad::notch(1000.0, NOTCH_Q, 0.0),
                depth: Smoothed::new(0.0, 20.0 / STEP as f32),
                target: 0.0,
                active: false,
            }),
            trial: None,
            quiet: 0,
            counter: 0,
            duck_db: 0.0,
            duck_hold: 0,
        }
    }

    /// Switched off, it lets go of everything within a moment and then changes nothing.
    pub fn set_on(&mut self, on: bool) {
        if on && !self.on {
            self.energy = 0.0;
        }
        if self.on && !on {
            self.release_notches();
            self.duck_hold = 0;
            self.forget();
            self.trial = None;
        }
        self.on = on;
    }

    /// Works in place on the mono voice.
    pub fn process(&mut self, voice: &mut [f32]) -> HowlAction {
        let mut result = HowlAction::None;
        for x in voice {
            if self.counter == 0 {
                self.counter = STEP;
                self.move_notches();
            }
            self.counter -= 1;
            let mut y = sanitize(*x);
            self.energy += y * y;
            for n in self.notches.iter_mut().filter(|n| n.active) {
                y = n.filter.process(y);
            }
            self.recent[self.pos] = y;
            self.pos = (self.pos + 1) % FFT;
            *x = y * self.duck();
            if self.on && self.pos.is_multiple_of(HOP) {
                match (self.step(), result) {
                    (HowlAction::None, _) | (_, HowlAction::Ducked) => {}
                    (action, _) => result = action,
                }
            }
        }
        result
    }

    fn move_notches(&mut self) {
        for n in self.notches.iter_mut().filter(|n| n.active) {
            let depth = n.depth.next();
            n.filter.set_gain_db(depth);
            n.active = depth != 0.0 || n.target != 0.0;
        }
    }

    fn release_notches(&mut self) {
        for n in &mut self.notches {
            n.target = 0.0;
            n.depth.set(0.0);
        }
    }

    /// The gain for the next sample while the whole voice is held down.
    fn duck(&mut self) -> f32 {
        if self.duck_hold > 0 {
            self.duck_hold -= 1;
            self.duck_db = (self.duck_db - DUCK_DOWN).max(DUCK_DB);
        } else if self.duck_db < 0.0 {
            self.duck_db = (self.duck_db + DUCK_UP).min(0.0);
        } else {
            return 1.0;
        }
        db_to_gain(self.duck_db)
    }

    fn forget(&mut self) {
        self.blaring = 0;
        self.suspect = None;
        self.still = None;
    }

    fn start_duck(&mut self) -> HowlAction {
        self.duck_hold = DUCK_HOLD;
        self.quiet = 0;
        self.forget();
        self.trial = None;
        HowlAction::Ducked
    }

    /// Looks at the last 43 ms; runs every 11 ms.
    fn step(&mut self) -> HowlAction {
        self.quiet += 1;
        if self.quiet == QUIET_HOPS {
            self.release_notches();
        }
        let power = std::mem::take(&mut self.energy) / HOP as f32;
        if self.duck_hold > 0 {
            return HowlAction::None;
        }
        self.blaring = if power > BLARING_POWER {
            self.blaring + 1
        } else {
            // A cut may make a short dip, which is not the end of it.
            self.blaring.saturating_sub(1)
        };
        if self.blaring >= BLARING {
            return self.start_duck();
        }
        self.blind = self.blind.saturating_sub(1);
        let tone = if self.blind == 0 {
            self.strongest_tone()
        } else {
            None
        };
        let still = self.follow_still(tone);

        if let Some((age, level)) = self.trial {
            self.trial = Some((age + 1, level));
            if age + 1 >= TRIAL {
                self.trial = None;
            }
            if age + 1 == VERDICT {
                // Three dB of tolerance: a howl at full level cannot grow any more.
                if tone.is_some_and(|t| (t.alone || still > LASTING) && t.level > level - 3.0) {
                    return self.start_duck();
                }
            }
        }

        let growing = self.follow_growing(tone);
        match tone {
            Some(t) if growing || (still >= STILL && t.level > STILL_FAINTEST_DB) => {
                self.cut(t.hz, t.level)
            }
            _ => HowlAction::None,
        }
    }

    /// True when a lone tone has lasted and either grows or is loud already.
    fn follow_growing(&mut self, tone: Option<Tone>) -> bool {
        let Some(Tone { hz, level, .. }) = tone.filter(|t| t.alone) else {
            self.suspect = None;
            return false;
        };
        let mut s = match self.suspect {
            Some(s)
                if (s.hz - hz).abs() < STEADY_HZ && (s.first_hz - hz).abs() < 2.0 * STEADY_HZ =>
            {
                s
            }
            _ => Suspect {
                first_hz: hz,
                hz,
                steps: 0,
                levels: [level; LASTING + 1],
            },
        };
        s.hz = hz;
        s.steps += 1;
        s.levels.rotate_left(1);
        s.levels[LASTING] = level;
        self.suspect = Some(s);
        s.steps > LASTING && (level - s.levels[0] >= GROWTH_DB || level > LOUD_DB)
    }

    /// For how many steps the strongest tone has kept exactly the same pitch and level.
    fn follow_still(&mut self, tone: Option<Tone>) -> usize {
        self.still = tone.map(|t| match self.still {
            Some((first, steps))
                if (t.hz - first.hz).abs() < STILL_PITCH * first.hz
                    && (t.level - first.level).abs() < STILL_LEVEL_DB =>
            {
                (first, steps + 1)
            }
            _ => (t, 0),
        });
        self.still.map_or(0, |(_, steps)| steps)
    }

    fn cut(&mut self, hz: f32, level: f32) -> HowlAction {
        self.quiet = 0;
        let width = hz / NOTCH_Q;
        let known = self
            .notches
            .iter()
            .position(|n| n.active && (n.hz - hz).abs() < 0.5 * width);
        let slot = match known {
            Some(i) if self.notches[i].target == DEEP_DB => return self.start_duck(),
            Some(i) => i,
            None => match self.notches.iter().position(|n| !n.active) {
                Some(i) => i,
                None => return self.start_duck(),
            },
        };
        let n = &mut self.notches[slot];
        if n.active {
            n.target = if n.target == SHALLOW_DB {
                DEEP_DB
            } else {
                SHALLOW_DB
            };
        } else {
            n.active = true;
            n.hz = hz;
            n.target = SHALLOW_DB;
            n.filter = Biquad::notch(hz, NOTCH_Q, 0.0);
        }
        n.depth.set(n.target);
        self.suspect = None;
        self.still = None;
        self.blind = BLIND;
        let (age, _) = *self.trial.get_or_insert((0, level));
        if age > VERDICT {
            // The cut stays, so that less is left to howl when the voice comes back.
            self.start_duck()
        } else {
            HowlAction::Notched { hz }
        }
    }

    /// The strongest tone, if it stands out from the rest like a howl.
    fn strongest_tone(&mut self) -> Option<Tone> {
        let (new, old) = self.recent.split_at(self.pos);
        let samples = old.iter().chain(new);
        for ((x, s), w) in self.input.iter_mut().zip(samples).zip(&self.window) {
            *x = s * w;
        }
        self.fft
            .process_with_scratch(&mut self.input, &mut self.spectrum, &mut self.scratch)
            .ok()?;
        for (m, c) in self.magnitude.iter_mut().zip(&self.spectrum) {
            // A full-scale sine reads 1.
            *m = c.norm() * 4.0 / FFT as f32;
        }

        let bins = &self.magnitude;
        let (peak, height) = (LOWEST_BIN..=HIGHEST_BIN).fold((LOWEST_BIN, 0.0), |best, i| {
            if bins[i] > best.1 { (i, bins[i]) } else { best }
        });
        let limit = height * db_to_gain(-PROMINENCE_DB);
        let mean = bins.iter().sum::<f32>() / bins.len() as f32;
        if height < db_to_gain(FAINTEST_DB) || mean > limit {
            return None;
        }

        // The top of a parabola through the three highest bins, in dB.
        let db = |i: usize| 20.0 * bins[i].max(1e-9).log10();
        let (l, c, r) = (db(peak - 1), db(peak), db(peak + 1));
        let bend = l - 2.0 * c + r;
        let shift = if bend < 0.0 {
            (0.5 * (l - r) / bend).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let centre = peak as f32 + shift;

        // Overtones above mean a voice. So does a tone at a half or a third of the pitch: then
        // the peak is itself an overtone that the vowel happens to lift.
        let related = [2.0, 3.0, 0.5, 1.0 / 3.0].iter().any(|ratio| {
            let at = (centre * ratio).round() as usize;
            // Closer than this, the peak's own skirt would be mistaken for a tone.
            at.abs_diff(peak) >= 5
                && at >= 3
                && at + 2 < bins.len()
                && bins[at - 2..=at + 2].iter().any(|&m| m > limit)
        });
        Some(Tone {
            hz: centre * HZ_PER_BIN,
            level: c - 0.25 * (l - r) * shift,
            alone: !related,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biquad::Biquad;
    use crate::test_util::{Noise, rms_db, sine};
    use std::f64::consts::TAU;

    /// A microphone that hears the loudspeaker: 15 ms away, strongest at `hz`, and there
    /// `loop_db` louder with every round.
    struct Room {
        delay: Vec<f32>,
        pos: usize,
        resonance: Biquad,
        gain: f32,
        ceiling: f32,
        noise: Noise,
    }

    impl Room {
        fn new(hz: f32, q: f32, loop_db: f32, seed: u64) -> Self {
            Self {
                delay: vec![0.0; 720],
                pos: 0,
                // Twice the level at the centre; without the input itself that is a band-pass.
                resonance: Biquad::peak(hz, q, 6.0206),
                gain: crate::params::db_to_gain(loop_db),
                ceiling: 1.0,
                noise: Noise::new(seed),
            }
        }

        /// Returns what the microphone picks up and what the guard made of it.
        fn run(
            &mut self,
            guard: Option<&mut HowlGuard>,
            frames: usize,
        ) -> (Vec<f32>, Vec<f32>, bool) {
            let (mut mic, mut played, mut ducked) = (Vec::new(), Vec::new(), false);
            let mut guard = guard;
            while mic.len() < frames {
                let mut block = [0.0; 48];
                for (i, x) in block.iter_mut().enumerate() {
                    let heard = self.delay[self.pos + i];
                    let heard = (self.resonance.process(heard) - heard) * self.gain;
                    *x = (heard + self.noise.next() * 0.002).clamp(-self.ceiling, self.ceiling);
                }
                mic.extend_from_slice(&block);
                if let Some(g) = guard.as_deref_mut() {
                    ducked |= g.process(&mut block) == HowlAction::Ducked;
                }
                played.extend_from_slice(&block);
                self.delay[self.pos..self.pos + 48].copy_from_slice(&block);
                self.pos = (self.pos + 48) % 720;
            }
            (mic, played, ducked)
        }
    }

    /// Level of each 50 ms.
    fn levels(x: &[f32]) -> Vec<f32> {
        x.chunks(2400).map(rms_db).collect()
    }

    fn stops_howl(hz: f32, q: f32, loop_db: f32, seed: u64) {
        let name = format!("{hz} Hz, Q {q}, {loop_db} dB, seed {seed}");
        let (wild, ..) = Room::new(hz, q, loop_db, seed).run(None, 96_000);
        assert!(rms_db(&wild[72_000..]) > -10.0, "{name}: no howl to stop");
        let mut guard = HowlGuard::new(true);
        let (mic, ..) = Room::new(hz, q, loop_db, seed).run(Some(&mut guard), 10 * 48_000);
        let levels = levels(&mic);
        let onset = levels.iter().position(|&l| l > -30.0).unwrap_or(0);
        let later = levels[onset + 20..].iter().copied().fold(-99.0, f32::max);
        assert!(later < -20.0, "{name}: still {later} dBFS; {levels:.0?}");
    }

    #[test]
    fn closed_loop_howl() {
        for seed in 1..=5 {
            stops_howl(1200.0, 10.0, 3.0, seed);
        }
    }

    #[test]
    fn howl_at_other_pitches_and_rooms() {
        // Whole numbers of cycles in 15 ms, or the room would not howl there.
        for hz in [333.33, 733.33, 2533.33, 6000.0] {
            stops_howl(hz, 10.0, 3.0, 1);
        }
        // A broad resonance lets many tones howl, one after the other.
        stops_howl(1200.0, 2.0, 3.0, 1);
        stops_howl(1200.0, 10.0, 1.5, 1);
        stops_howl(1200.0, 10.0, 6.0, 1);
    }

    #[test]
    fn many_howls_at_once_do_not_last() {
        // Far too loud, and at many pitches: cutting them one by one would take seconds.
        for (hz, q, loop_db) in [(1600.0, 1.1, 8.0), (5133.33, 1.7, 8.9), (333.33, 2.9, 8.6)] {
            let mut guard = HowlGuard::new(true);
            let (mic, ..) = Room::new(hz, q, loop_db, 1).run(Some(&mut guard), 4 * 48_000);
            let levels = levels(&mic);
            let onset = levels.iter().position(|&l| l > -30.0).unwrap();
            let loud = levels[onset..].iter().filter(|&&l| l > -20.0).count();
            assert!(loud <= 20, "{hz} Hz: loud for {loud} x 50 ms; {levels:.0?}");
        }
    }

    #[test]
    fn howl_that_stops_growing_early() {
        // The limiter before the loudspeaker can hold a howl at a level that is not loud for
        // the microphone. It must still be caught.
        let mut room = Room::new(1200.0, 10.0, 6.0, 1);
        room.ceiling = 0.15;
        let (mic, ..) = room.run(Some(&mut HowlGuard::new(true)), 5 * 48_000);
        let levels = levels(&mic);
        let later = levels[30..].iter().copied().fold(-99.0, f32::max);
        assert!(later < -30.0, "{levels:.0?}");
    }

    /// Five seconds of a sung note, 6 dB louder at the end. `parts` are the levels of its
    /// harmonics.
    fn note(hz: f64, parts: &[f32]) -> Vec<f32> {
        let mut phase = 0.0;
        (0..5 * 48_000)
            .map(|i| {
                let t = i as f64 / 48_000.0;
                phase += hz * (1.0 + 0.02 * (t * 5.0 * TAU).sin()) / 48_000.0;
                let sum: f64 = parts
                    .iter()
                    .enumerate()
                    .map(|(k, a)| f64::from(*a) * ((k + 1) as f64 * phase * TAU).sin())
                    .sum();
                (sum * 0.15 * 2.0_f64.powf(t / 5.0)) as f32
            })
            .collect()
    }

    fn is_untouched(input: &[f32]) {
        let mut out = input.to_vec();
        let mut guard = HowlGuard::new(true);
        for block in out.chunks_mut(128) {
            assert_ne!(guard.process(block), HowlAction::Ducked);
        }
        for (a, b) in levels(input).iter().zip(levels(&out)) {
            assert!((a - b).abs() < 1.0, "{a} became {b}");
        }
    }

    #[test]
    fn held_note_untouched() {
        is_untouched(&note(220.0, &[1.0, 0.5, 0.33, 0.25, 0.2, 0.17, 0.14, 0.12]));
    }

    #[test]
    fn note_with_one_strong_overtone_untouched() {
        // The vowel lifts the third harmonic far above all others and the singer swells fast:
        // seen alone, that overtone looks just like feedback.
        let mut x = note(220.0, &[0.2, 0.1, 1.0, 0.04, 0.03, 0.01]);
        for (i, v) in x.iter_mut().enumerate() {
            *v *= crate::params::db_to_gain(-40.0 + (i as f32 / 1200.0).min(40.0));
        }
        is_untouched(&x);
    }

    #[test]
    fn straight_note_untouched() {
        // Without vibrato, only with the small unsteadiness that every voice has.
        let mut noise = Noise::new(9);
        let (mut phase, mut wander) = (0.0, 0.0);
        let x: Vec<f32> = (0..5 * 48_000)
            .map(|_| {
                // About 0.2 % of pitch, slower than 5 Hz.
                wander += (f64::from(noise.next()) * 0.2 - wander) / 1500.0;
                phase += 330.0 * (1.0 + wander) / 48_000.0;
                let part = |k: f64, a: f64| a * (k * phase * TAU).sin();
                (0.5 * (part(1.0, 1.0) + part(2.0, 0.3) + part(3.0, 0.2))) as f32
            })
            .collect();
        is_untouched(&x);
    }

    #[test]
    fn off_bypasses() {
        let (howl, ..) = Room::new(1200.0, 10.0, 3.0, 1).run(None, 96_000);
        let mut out = howl.clone();
        let mut guard = HowlGuard::new(false);
        for block in out.chunks_mut(128) {
            assert_eq!(guard.process(block), HowlAction::None);
        }
        assert_eq!(out, howl);
    }

    /// A pure tone that swells until the guard cuts it.
    fn provoke(guard: &mut HowlGuard, hz: f64) -> HowlAction {
        let mut seen = HowlAction::None;
        // It ends soon after the first cut, as a real howl would.
        let mut tone = sine(hz, 0.4, 14_000);
        for (i, x) in tone.iter_mut().enumerate() {
            *x *= crate::params::db_to_gain(-30.0 + i as f32 / 800.0);
        }
        for block in tone.chunks_mut(128) {
            let action = guard.process(block);
            if action != HowlAction::None {
                seen = action;
            }
        }
        // Long enough for the next one to be a new case.
        guard.process(&mut vec![0.0; 48_000]);
        seen
    }

    fn loss_at(guard: &mut HowlGuard, hz: f64) -> f32 {
        // Too short to be taken for a howl itself.
        let tone = sine(hz, 0.01, 4800);
        let mut out = tone.clone();
        guard.process(&mut out);
        rms_db(&tone[2400..]) - rms_db(&out[2400..])
    }

    #[test]
    fn notch_sits_on_the_tone_and_goes_after_30_s() {
        let mut guard = HowlGuard::new(true);
        let HowlAction::Notched { hz } = provoke(&mut guard, 1234.0) else {
            panic!("not caught");
        };
        assert!((hz - 1234.0).abs() < 5.0, "{hz}");
        assert!(loss_at(&mut guard, 1234.0) > 10.0);
        assert!(loss_at(&mut guard, 1100.0) < 1.0);
        guard.process(&mut vec![0.0; 25 * 48_000]);
        assert!(loss_at(&mut guard, 1234.0) > 10.0);
        guard.process(&mut vec![0.0; 6 * 48_000]);
        assert!(loss_at(&mut guard, 1234.0).abs() < 0.01);
    }

    #[test]
    fn ducks_when_out_of_notches_and_comes_back() {
        let mut guard = HowlGuard::new(true);
        for i in 0..6 {
            let action = provoke(&mut guard, 500.0 + 700.0 * f64::from(i));
            assert!(matches!(action, HowlAction::Notched { .. }), "{action:?}");
        }
        assert_eq!(provoke(&mut guard, 6000.0), HowlAction::Ducked);
        assert!((loss_at(&mut guard, 200.0) - 20.0).abs() < 0.5);
        guard.process(&mut vec![0.0; 5 * 48_000]);
        assert!(loss_at(&mut guard, 200.0).abs() < 0.5);
    }

    #[test]
    fn switching_off_lets_go() {
        let mut guard = HowlGuard::new(true);
        provoke(&mut guard, 1234.0);
        guard.set_on(false);
        guard.process(&mut vec![0.0; 24_000]);
        let tone = sine(1234.0, 0.5, 4800);
        let mut out = tone.clone();
        guard.process(&mut out);
        assert_eq!(out, tone);
    }
}
