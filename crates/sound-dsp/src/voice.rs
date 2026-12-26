//! Everything that happens to the voice, from the microphone to the mix.

use crate::biquad::{Biquad, ToneControl};
use crate::compressor::Compressor;
use crate::echo::Echo;
use crate::gate::Gate;
use crate::howl::{HowlAction, HowlGuard};
use crate::params::{ParamId, ParamStore, db_to_gain};
use crate::reverb::Reverb;
use crate::sanitize;
use crate::smooth::Smoothed;
use std::sync::Arc;

/// Longer blocks are worked through in pieces.
const MAX_BLOCK: usize = 2048;

pub struct VoiceChain {
    params: Arc<ParamStore>,
    gate: Gate,
    low_cut: Biquad,
    tone: ToneControl<1>,
    compressor: Compressor,
    howl: HowlGuard,
    /// One block of mono voice.
    mono: Vec<f32>,
    echo: Echo,
    reverb: Reverb,
    gain: Smoothed,
}

impl VoiceChain {
    pub fn new(params: Arc<ParamStore>) -> Self {
        let p = |id| params.get(id);
        Self {
            gate: Gate::new(params.is_on(ParamId::GateOn), p(ParamId::GateAmount)),
            low_cut: Biquad::high_pass(80.0, 0.707),
            tone: ToneControl::new([150.0, 1500.0, 6000.0], 0.8, tone(&params)),
            compressor: Compressor::new(params.is_on(ParamId::CompOn), p(ParamId::CompAmount)),
            howl: HowlGuard::new(params.is_on(ParamId::AntiHowlOn)),
            mono: vec![0.0; MAX_BLOCK],
            echo: Echo::new(
                p(ParamId::EchoMix),
                p(ParamId::EchoTimeMs),
                p(ParamId::EchoFeedback),
            ),
            reverb: Reverb::new(p(ParamId::ReverbMix), p(ParamId::ReverbSize)),
            gain: Smoothed::new(db_to_gain(p(ParamId::VoiceGain)), 20.0),
            params,
        }
    }

    /// `stereo_out` is interleaved, twice as long as `mic`. Returns what the feedback guard did.
    pub fn process(&mut self, mic: &[f32], stereo_out: &mut [f32]) -> HowlAction {
        self.read_params();
        let mut result = HowlAction::None;
        for (mic, out) in mic
            .chunks(MAX_BLOCK)
            .zip(stereo_out.chunks_mut(2 * MAX_BLOCK))
        {
            let mono = &mut self.mono[..mic.len()];
            for (y, &x) in mono.iter_mut().zip(mic) {
                let x = self.gate.process(sanitize(x));
                let x = self.low_cut.process(x);
                let [x] = self.tone.process([x]);
                *y = self.compressor.process(x);
            }
            // After the compressor, which would otherwise make up for every cut.
            match self.howl.process(mono) {
                HowlAction::None => {}
                action if result != HowlAction::Ducked => result = action,
                _ => {}
            }
            for (&x, out) in mono.iter().zip(out.as_chunks_mut::<2>().0) {
                let x = x + self.echo.process(x);
                let room = self.reverb.process(x);
                let gain = self.gain.next();
                *out = room.map(|r| (x + r) * gain);
            }
        }
        result
    }

    fn read_params(&mut self) {
        let params = &self.params;
        let p = |id| params.get(id);
        self.gate
            .set(params.is_on(ParamId::GateOn), p(ParamId::GateAmount));
        self.tone.set(tone(params));
        self.compressor
            .set(params.is_on(ParamId::CompOn), p(ParamId::CompAmount));
        self.howl.set_on(params.is_on(ParamId::AntiHowlOn));
        self.echo.set(
            p(ParamId::EchoMix),
            p(ParamId::EchoTimeMs),
            p(ParamId::EchoFeedback),
        );
        self.reverb
            .set(p(ParamId::ReverbMix), p(ParamId::ReverbSize));
        self.gain.set(db_to_gain(p(ParamId::VoiceGain)));
    }
}

fn tone(p: &ParamStore) -> [f32; 3] {
    [ParamId::VoiceLow, ParamId::VoiceMid, ParamId::VoiceHigh].map(|id| p.get(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::specs;
    use crate::test_util::{Noise, left, peak, rms_db, sine, steepest};

    fn run(chain: &mut VoiceChain, mic: &[f32], block: usize) -> Vec<f32> {
        let mut out = vec![9.0; mic.len() * 2];
        for (mic, out) in mic.chunks(block).zip(out.chunks_mut(block * 2)) {
            chain.process(mic, out);
        }
        out
    }

    const PARAMS: [ParamId; 13] = [
        ParamId::VoiceGain,
        ParamId::GateOn,
        ParamId::GateAmount,
        ParamId::VoiceLow,
        ParamId::VoiceMid,
        ParamId::VoiceHigh,
        ParamId::CompOn,
        ParamId::CompAmount,
        ParamId::EchoMix,
        ParamId::EchoTimeMs,
        ParamId::EchoFeedback,
        ParamId::ReverbMix,
        ParamId::ReverbSize,
    ];

    #[test]
    fn nan_recovers() {
        let p = Arc::new(crate::test_util::unity());
        p.set(ParamId::EchoMix, 0.5);
        p.set(ParamId::EchoFeedback, 0.85);
        p.set(ParamId::ReverbMix, 1.0);
        let clean = sine(440.0, 0.1, 96_000);
        let mut dirty = clean.clone();
        dirty[4800] = f32::NAN;
        dirty[5000] = f32::INFINITY;
        dirty[5001] = f32::NEG_INFINITY;
        let expected = run(&mut VoiceChain::new(p.clone()), &clean, 128);
        let out = run(&mut VoiceChain::new(p), &dirty, 128);
        assert!(out.iter().all(|x| x.is_finite()));
        let from = 2 * (5000 + 48_000);
        assert!((rms_db(&out[from..]) - rms_db(&expected[from..])).abs() < 0.5);
    }

    #[test]
    fn huge_samples_do_not_linger() {
        let p = Arc::new(crate::test_util::unity());
        p.set(ParamId::ReverbMix, 1.0);
        let mut mic = vec![0.0; 6 * 48_000];
        mic[100] = f32::MAX;
        let out = run(&mut VoiceChain::new(p), &mic, 128);
        assert!(out.iter().all(|x| x.is_finite()));
        assert!(peak(&out[out.len() - 9600..]) < 1e-3);
    }

    #[test]
    fn param_sweep_no_click() {
        let mic = sine(440.0, 0.1, 96_000);
        for id in PARAMS {
            let spec = specs()[id as usize];
            let p = Arc::new(crate::test_util::unity());
            // To the feedback guard a lone sine is a howl.
            p.set(ParamId::AntiHowlOn, 0.0);
            // Audible effects, or their controls would have nothing to click with.
            p.set(ParamId::EchoMix, 0.5);
            p.set(ParamId::EchoFeedback, 0.5);
            p.set(ParamId::ReverbMix, 0.5);
            let steady = [spec.min, spec.max].map(|v| {
                p.set(id, v);
                steepest(&left(&run(&mut VoiceChain::new(p.clone()), &mic, 128))[48_000..])
            });
            let limit = 2.0 * steady[0].max(steady[1]);
            // Every piece of `mic` used below is a whole number of cycles.
            // Jumps from end to end five times a second, then a slow sweep.
            let mut chain = VoiceChain::new(p.clone());
            let mut out = run(&mut chain, &mic, 128);
            for i in 0..20 {
                p.set(id, if i % 2 == 0 { spec.min } else { spec.max });
                out.extend(run(&mut chain, &mic[..4800], 128));
            }
            for i in 0..=100 {
                p.set(id, spec.min + (spec.max - spec.min) * i as f32 / 100.0);
                out.extend(run(&mut chain, &mic[..1200], 128));
            }
            let found = steepest(&left(&out)[4800..]);
            assert!(found <= limit, "{}: {found} over {limit}", spec.key);
        }
    }

    #[test]
    fn plain_voice_only_loses_the_rumble() {
        let p = Arc::new(crate::test_util::unity());
        // To the feedback guard a lone sine is a howl, so it is off here.
        for id in [
            ParamId::CompOn,
            ParamId::EchoMix,
            ParamId::ReverbMix,
            ParamId::AntiHowlOn,
        ] {
            p.set(id, 0.0);
        }
        let mut chain = VoiceChain::new(p);
        let level = |chain: &mut VoiceChain, hz| {
            let mic = sine(hz, 0.1, 48_000);
            rms_db(&run(chain, &mic, 128)[48_000..]) - rms_db(&mic)
        };
        assert!(level(&mut chain, 1000.0).abs() < 0.1);
        assert!(level(&mut chain, 20.0) < -20.0);
    }

    #[test]
    #[ignore = "timing; run with --release -- --ignored --nocapture"]
    fn block_cost() {
        const BLOCKS: usize = 3000;
        // The same input again and again: the shortest time of each block is what the code
        // costs, without the moments when Windows ran something else.
        let mut cost = vec![f64::MAX; BLOCKS];
        for _ in 0..10 {
            let p = Arc::new(crate::test_util::unity());
            for s in specs() {
                p.set(s.id, s.max);
            }
            let mut mixer = crate::mixer::Mixer::new(p.clone());
            let mut noise = Noise::new(8);
            for (i, cost) in cost.iter_mut().enumerate() {
                // Keep every control moving, which costs the most.
                for s in specs().iter().filter(|s| s.max > 1.0) {
                    p.set(s.id, if i / 40 % 2 == 0 { s.min } else { s.max });
                }
                let mic = noise.block(128, -20.0);
                let mut music = noise.block(256, -20.0);
                let ambient = noise.block(256, -20.0);
                let (mut voice, mut mix) = ([0.0; 256], [0.0; 256]);
                let buses = crate::mixer::MixBuses {
                    mic: &mic,
                    ambient: &ambient,
                    music: &mut music,
                    voice: &mut voice,
                    mix: &mut mix,
                };
                let start = std::time::Instant::now();
                mixer.process(buses, 1.0, 1.0);
                *cost = cost.min(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
        cost.sort_by(f64::total_cmp);
        let (median, worst) = (cost[BLOCKS / 2], cost[BLOCKS - 1]);
        println!("128 frames: median {median:.4} ms, worst {worst:.4} ms");
        assert!(worst < 0.3);
    }
}
