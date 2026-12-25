//! Volume and tone of the music. The key change happens before the music gets here.

use crate::biquad::ToneControl;
use crate::params::{ParamId, ParamStore, db_to_gain};
use crate::sanitize;
use crate::smooth::Smoothed;
use std::sync::Arc;

pub struct MusicChain {
    params: Arc<ParamStore>,
    tone: ToneControl<2>,
    gain: Smoothed,
}

impl MusicChain {
    pub fn new(params: Arc<ParamStore>) -> Self {
        Self {
            tone: ToneControl::new([120.0, 1000.0, 8000.0], 0.7, tone(&params)),
            gain: Smoothed::new(db_to_gain(params.get(ParamId::MusicGain)), 20.0),
            params,
        }
    }

    /// Works in place on interleaved stereo.
    pub fn process(&mut self, stereo: &mut [f32]) {
        self.tone.set(tone(&self.params));
        self.gain
            .set(db_to_gain(self.params.get(ParamId::MusicGain)));
        for frame in stereo.as_chunks_mut::<2>().0 {
            let gain = self.gain.next();
            *frame = self.tone.process(frame.map(sanitize)).map(|x| x * gain);
        }
    }
}

fn tone(p: &ParamStore) -> [f32; 3] {
    [ParamId::MusicLow, ParamId::MusicMid, ParamId::MusicHigh].map(|id| p.get(id))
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

    #[test]
    fn flat_settings_change_nothing() {
        let x = Noise::new(12).block(9600, -20.0);
        assert_eq!(
            run(
                &mut MusicChain::new(Arc::new(crate::test_util::unity())),
                &x
            ),
            x
        );
    }

    #[test]
    fn each_band_acts_where_it_should() {
        for (id, inside, outside) in [
            (ParamId::MusicLow, 40.0, 3000.0),
            (ParamId::MusicMid, 1000.0, 30.0),
            (ParamId::MusicHigh, 18_000.0, 500.0),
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
        p.set(ParamId::MusicLow, 6.0);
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
            ParamId::MusicLow,
            ParamId::MusicMid,
            ParamId::MusicHigh,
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
        p.set(ParamId::MusicLow, 6.0);
        let mut x = stereo(&sine(440.0, 0.1, 48_000));
        let expected = run(&mut MusicChain::new(p.clone()), &x);
        x[100] = f32::NAN;
        x[201] = f32::NEG_INFINITY;
        let out = run(&mut MusicChain::new(p), &x);
        assert!(out.iter().all(|v| v.is_finite()));
        assert!((rms_db(&out[48_000..]) - rms_db(&expected[48_000..])).abs() < 0.1);
    }
}
