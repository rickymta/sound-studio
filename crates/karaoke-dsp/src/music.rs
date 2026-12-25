//! Volume, tone and effects of the music. The key change happens before the music gets here.

use crate::biquad::{Biquad, ToneControl};
use crate::enhance::{Booster, Exciter, Leveler, Width};
use crate::params::{ParamId, ParamStore, db_to_gain};
use crate::reverb::Reverb;
use crate::sanitize;
use crate::smooth::Smoothed;
use std::sync::Arc;

pub struct MusicChain {
    params: Arc<ParamStore>,
    leveler: Leveler,
    tone: ToneControl<2, BANDS>,
    exciter: Exciter,
    room: Reverb,
    width: Width,
    booster: Booster,
    gain: Smoothed,
}

/// Ten octaves and the bass control.
const BANDS: usize = 11;
const OCTAVES: [f32; 10] = [
    31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16_000.0,
];
const BASS_HZ: f32 = 80.0;
/// How loud the room and the boost are with the control at the end.
const ROOM_MIX: f32 = 0.35;
const BOOST_DB: f32 = 12.0;

/// The controls as the effects want them. With the effects switched off, all are zero.
struct Wanted {
    level: bool,
    tone_db: [f32; BANDS],
    clarity: f32,
    ambience: f32,
    width: f32,
    boost_db: f32,
}

impl Wanted {
    fn read(p: &ParamStore) -> Self {
        let on = p.is_on(ParamId::MusicFxOn);
        let get = |id| if on { p.get(id) } else { 0.0 };
        let tone_db = [
            ParamId::MusicEq1,
            ParamId::MusicEq2,
            ParamId::MusicEq3,
            ParamId::MusicEq4,
            ParamId::MusicEq5,
            ParamId::MusicEq6,
            ParamId::MusicEq7,
            ParamId::MusicEq8,
            ParamId::MusicEq9,
            ParamId::MusicEq10,
            ParamId::MusicBass,
        ];
        let mut tone_db = tone_db.map(get);
        tone_db[BANDS - 1] *= 1.2;
        Self {
            level: on && p.is_on(ParamId::MusicLevelOn),
            tone_db,
            clarity: get(ParamId::MusicClarity) / 10.0,
            ambience: get(ParamId::MusicAmbience) / 10.0,
            width: get(ParamId::MusicWidth) / 10.0,
            boost_db: get(ParamId::MusicBoost) / 10.0 * BOOST_DB,
        }
    }

    /// Mix and size of the room.
    fn room(&self) -> (f32, f32) {
        (self.ambience * ROOM_MIX, 0.25 + 0.35 * self.ambience)
    }
}

impl MusicChain {
    pub fn new(params: Arc<ParamStore>) -> Self {
        let now = Wanted::read(&params);
        let bands = std::array::from_fn(|b| match OCTAVES.get(b) {
            Some(&hz) => Biquad::peak(hz, 1.4, now.tone_db[b]),
            None => Biquad::peak(BASS_HZ, 0.9, now.tone_db[b]),
        });
        let (mix, size) = now.room();
        Self {
            leveler: Leveler::new(now.level),
            tone: ToneControl::with_bands(bands, now.tone_db),
            exciter: Exciter::new(now.clarity),
            room: Reverb::new(mix, size),
            width: Width::new(now.width),
            booster: Booster::new(now.boost_db),
            gain: Smoothed::new(db_to_gain(params.get(ParamId::MusicGain)), 20.0),
            params,
        }
    }

    /// Works in place on interleaved stereo. The music comes out 1 ms late.
    pub fn process(&mut self, stereo: &mut [f32]) {
        let now = Wanted::read(&self.params);
        let (mix, size) = now.room();
        self.leveler.set(now.level);
        self.tone.set(now.tone_db);
        self.exciter.set(now.clarity);
        self.room.set(mix, size);
        self.width.set(now.width);
        self.booster.set(now.boost_db);
        self.gain
            .set(db_to_gain(self.params.get(ParamId::MusicGain)));
        for frame in stereo.as_chunks_mut::<2>().0 {
            let x = self.leveler.process(frame.map(sanitize));
            let x = self.exciter.process(self.tone.process(x));
            let room = self.room.process((x[0] + x[1]) * 0.5);
            *frame = self.width.process([x[0] + room[0], x[1] + room[1]]);
        }
        self.booster.process(stereo);
        for frame in stereo.as_chunks_mut::<2>().0 {
            let gain = self.gain.next();
            *frame = frame.map(|x| x * gain);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::specs;
    use crate::test_util::{Noise, left, rms_db, sine, steepest, stereo};

    fn run(chain: &mut MusicChain, x: &[f32]) -> Vec<f32> {
        let mut out = x.to_vec();
        for block in out.chunks_mut(256) {
            chain.process(block);
        }
        out
    }

    /// The effects with everything at the end.
    const EFFECTS: [ParamId; 7] = [
        ParamId::MusicClarity,
        ParamId::MusicAmbience,
        ParamId::MusicWidth,
        ParamId::MusicBass,
        ParamId::MusicBoost,
        ParamId::MusicEq3,
        ParamId::MusicLevelOn,
    ];

    #[test]
    fn flat_settings_change_nothing() {
        let x = Noise::new(12).block(9600, -20.0);
        let p = Arc::new(crate::test_util::unity());
        let out = run(&mut MusicChain::new(p), &x);
        assert_eq!(out[96..], x[..9504]);
    }

    #[test]
    fn switched_off_the_effects_do_nothing() {
        let p = Arc::new(crate::test_util::unity());
        for id in EFFECTS {
            p.set(id, 12.0);
        }
        let x = Noise::new(12).block(2 * 96_000, -20.0);
        let mut chain = MusicChain::new(p.clone());
        let on = run(&mut chain, &x);
        assert!(rms_db(&on[96_000..]) > rms_db(&x) + 3.0);
        p.set(ParamId::MusicFxOn, 0.0);
        let off = run(&mut chain, &x);
        // The filters may still hold a trace of the time before.
        for (a, b) in off[96_096..].iter().zip(&x[96_000..]) {
            assert!((a - b).abs() < 1e-4);
        }
        let fresh = run(&mut MusicChain::new(p), &x);
        assert_eq!(fresh[96..], x[..x.len() - 96]);
    }

    #[test]
    fn everything_at_the_end_stays_below_full_scale() {
        let p = Arc::new(crate::test_util::unity());
        for id in EFFECTS {
            p.set(id, 12.0);
        }
        let out = run(&mut MusicChain::new(p), &Noise::new(3).block(96_000, -9.0));
        assert!(crate::test_util::peak(&out) <= 1.0);
    }

    #[test]
    fn ambience_rings_on() {
        let p = Arc::new(crate::test_util::unity());
        p.set(ParamId::MusicAmbience, 10.0);
        let mut x = Noise::new(4).block(48_000, -20.0);
        x.resize(96_000, 0.0);
        let out = run(&mut MusicChain::new(p), &x);
        assert!((-60.0..-30.0).contains(&rms_db(&out[60_000..70_000])));
    }

    #[test]
    fn each_band_acts_where_it_should() {
        for (id, inside, outside) in [
            (ParamId::MusicEq1, 31.25, 500.0),
            (ParamId::MusicEq6, 1000.0, 60.0),
            (ParamId::MusicEq10, 16_000.0, 1000.0),
            (ParamId::MusicBass, 80.0, 2000.0),
        ] {
            let p = Arc::new(crate::test_util::unity());
            p.set(id, 12.0);
            let change = |hz| {
                let x = stereo(&sine(hz, 0.05, 48_000));
                rms_db(&run(&mut MusicChain::new(p.clone()), &x)[48_000..]) - rms_db(&x)
            };
            assert!((change(inside) - 12.0).abs() < 1.0, "{id:?}");
            assert!(change(outside).abs() < 0.6, "{id:?}");
        }
    }

    #[test]
    fn sides_stay_apart() {
        let p = Arc::new(crate::test_util::unity());
        p.set(ParamId::MusicEq3, 6.0);
        p.set(ParamId::MusicBoost, 5.0);
        p.set(ParamId::MusicClarity, 5.0);
        p.set(ParamId::MusicGain, -6.0);
        let x: Vec<f32> = sine(100.0, 0.1, 4800)
            .iter()
            .flat_map(|&v| [v, 0.0])
            .collect();
        let out = run(&mut MusicChain::new(p), &x);
        assert!(out.iter().skip(1).step_by(2).all(|&v| v == 0.0));
        assert!(rms_db(&left(&out)) > -40.0);
    }

    #[test]
    fn sweeps_do_not_click() {
        let x = stereo(&sine(440.0, 0.1, 48_000));
        for id in [
            ParamId::MusicGain,
            ParamId::MusicClarity,
            ParamId::MusicAmbience,
            ParamId::MusicWidth,
            ParamId::MusicBass,
            ParamId::MusicBoost,
            ParamId::MusicEq1,
            ParamId::MusicEq5,
            ParamId::MusicEq10,
        ] {
            let spec = specs()[id as usize];
            let p = Arc::new(crate::test_util::unity());
            let steady = [spec.min, spec.max].map(|v| {
                p.set(id, v);
                steepest(&left(&run(&mut MusicChain::new(p.clone()), &x))[24_000..])
            });
            let mut chain = MusicChain::new(p.clone());
            let mut out = run(&mut chain, &x);
            for i in 0..20 {
                p.set(id, if i % 2 == 0 { spec.min } else { spec.max });
                out.extend(run(&mut chain, &x[..9600]));
            }
            assert!(steepest(&left(&out)[4800..]) <= 2.0 * steady[0].max(steady[1]));
        }
    }

    #[test]
    fn bad_samples_do_not_stick() {
        let p = Arc::new(crate::test_util::unity());
        for id in EFFECTS {
            p.set(id, 5.0);
        }
        let mut x = stereo(&sine(440.0, 0.1, 48_000));
        let expected = run(&mut MusicChain::new(p.clone()), &x);
        x[100] = f32::NAN;
        x[201] = f32::NEG_INFINITY;
        let out = run(&mut MusicChain::new(p), &x);
        assert!(out.iter().all(|v| v.is_finite()));
        assert!((rms_db(&out[48_000..]) - rms_db(&expected[48_000..])).abs() < 0.1);
    }

    #[test]
    #[ignore = "timing; run with --release -- --ignored --nocapture"]
    fn share_of_real_time() {
        let p = Arc::new(crate::test_util::unity());
        for id in EFFECTS {
            p.set(id, 5.0);
        }
        let x = Noise::new(1).block(2 * 10 * 48_000, -15.0);
        let start = std::time::Instant::now();
        run(&mut MusicChain::new(p), &x);
        let share = start.elapsed().as_secs_f64() / 10.0;
        println!("{:.2} % of one core", share * 100.0);
        assert!(share < 0.05);
    }
}
