//! Joins voice and music into what the speaker plays.

use crate::ambient::AmbientDuck;
use crate::duck::Ducker;
use crate::howl::HowlAction;
use crate::limiter::Limiter;
use crate::music::MusicChain;
use crate::params::{ParamId, ParamStore, db_to_gain};
use crate::sanitize;
use crate::smooth::{Ramp, Smoothed};
use crate::voice::VoiceChain;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The buffers of one block. All but `mic` are interleaved stereo, twice as long as `mic`.
pub struct MixBuses<'a> {
    /// The raw microphone, mono.
    pub mic: &'a [f32],
    /// What the listener hears of the room. It goes to the speaker only.
    pub ambient: &'a [f32],
    /// In: the music. Out: the music after its own controls.
    pub music: &'a mut [f32],
    /// Out: the voice after its effects.
    pub voice: &'a mut [f32],
    /// Out: what the speaker plays, after both volumes and the limiter, 1 ms later than
    /// `voice` and `music`.
    pub mix: &'a mut [f32],
}

/// News from the audio thread for whoever watches it.
#[derive(Default)]
pub struct MixFlags {
    howl_ducked: AtomicBool,
}

impl MixFlags {
    /// True once after each time the voice was turned down to stop feedback.
    pub fn take_howl_ducked(&self) -> bool {
        self.howl_ducked.swap(false, Ordering::Relaxed)
    }
}

pub struct Mixer {
    params: Arc<ParamStore>,
    flags: Arc<MixFlags>,
    voice: VoiceChain,
    music: MusicChain,
    ducker: Ducker,
    ambient_duck: AmbientDuck,
    master: Smoothed,
    /// Windows' volume for voice and music; `None` until the first block.
    external: Option<[Ramp; 2]>,
    limiter: Limiter,
}

/// Together with the limiter's delay this keeps a mute below 20 ms.
const EXTERNAL_RAMP_MS: f32 = 15.0;

fn master(params: &ParamStore) -> Smoothed {
    Smoothed::new(db_to_gain(params.get(ParamId::MasterGain)), 20.0)
}

impl Mixer {
    pub fn new(params: Arc<ParamStore>) -> Self {
        Self {
            voice: VoiceChain::new(params.clone()),
            music: MusicChain::new(params.clone()),
            ducker: Ducker::new(),
            ambient_duck: AmbientDuck::new(),
            master: master(&params),
            external: None,
            limiter: Limiter::new(),
            flags: Arc::default(),
            params,
        }
    }

    /// Takes both volumes as they are now, without gliding there. For another speaker, which
    /// must not play even a moment at the level meant for the last one.
    pub fn snap_volumes(&mut self) {
        self.master = master(&self.params);
        self.external = None;
        // It still holds a moment of sound at the old level.
        self.limiter = Limiter::new();
    }

    pub fn flags(&self) -> Arc<MixFlags> {
        self.flags.clone()
    }

    /// `voice_ext` and `music_ext` are linear gains from 0 to 1 for the Windows volume. They
    /// are separate because the virtual cable may already have applied it to the music.
    pub fn process(&mut self, b: MixBuses<'_>, voice_ext: f32, music_ext: f32) {
        let gain = |id| db_to_gain(self.params.get(id));
        self.master.set(gain(ParamId::MasterGain));
        let ext = [voice_ext, music_ext].map(|g| sanitize(g).clamp(0.0, 1.0));
        let ramps = self
            .external
            .get_or_insert_with(|| ext.map(|g| Ramp::new(g, EXTERNAL_RAMP_MS)));
        ramps[0].set(ext[0]);
        ramps[1].set(ext[1]);

        debug_assert!(
            [b.music.len(), b.voice.len(), b.mix.len(), b.ambient.len()] == [b.mic.len() * 2; 4]
        );
        let duck_on = self.params.is_on(ParamId::AmbientDuckOn);
        if self.voice.process(b.mic, b.voice) == HowlAction::Ducked {
            self.flags.howl_ducked.store(true, Ordering::Relaxed);
        }
        self.music.process(b.music);
        self.ducker
            .set_playback_gain(gain(ParamId::MasterGain) * ext[1]);
        self.ducker.process(
            b.mic,
            b.music,
            self.params.is_on(ParamId::DuckOn),
            self.params.get(ParamId::DuckSensitivity),
        );
        for (((voice, music), ambient), mix) in b
            .voice
            .as_chunks::<2>()
            .0
            .iter()
            .zip(b.music.as_chunks::<2>().0)
            .zip(b.ambient.as_chunks::<2>().0)
            .zip(b.mix.as_chunks_mut::<2>().0)
        {
            let master = self.master.next();
            let duck = self.ambient_duck.next(ambient[0], duck_on);
            let voice_ext = ramps[0].next() * master;
            let music_ext = ramps[1].next() * master * duck;
            for side in 0..2 {
                mix[side] = (voice[side] + ambient[side]) * voice_ext + music[side] * music_ext;
            }
        }
        self.limiter.process(b.mix);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{Noise, peak, rms_db, sine, stereo};

    fn plain() -> Arc<ParamStore> {
        let p = crate::test_util::unity();
        for id in [
            ParamId::GateOn,
            ParamId::CompOn,
            ParamId::EchoMix,
            ParamId::ReverbMix,
            ParamId::AntiHowlOn,
            ParamId::MasterGain,
        ] {
            p.set(id, 0.0);
        }
        Arc::new(p)
    }

    struct Out {
        voice: Vec<f32>,
        music: Vec<f32>,
        mix: Vec<f32>,
    }

    fn run(m: &mut Mixer, mic: &[f32], music: &[f32], block: usize, ext: (f32, f32)) -> Out {
        let room = vec![0.0; music.len()];
        run_in_room(m, mic, &room, music, block, ext)
    }

    fn run_in_room(
        m: &mut Mixer,
        mic: &[f32],
        room: &[f32],
        music: &[f32],
        block: usize,
        ext: (f32, f32),
    ) -> Out {
        let mut out = Out {
            voice: vec![9.0; music.len()],
            music: music.to_vec(),
            mix: vec![9.0; music.len()],
        };
        for (i, mic) in mic.chunks(block).enumerate() {
            let at = 2 * i * block..2 * (i * block + mic.len());
            let b = MixBuses {
                mic,
                ambient: &room[at.clone()],
                music: &mut out.music[at.clone()],
                voice: &mut out.voice[at.clone()],
                mix: &mut out.mix[at],
            };
            m.process(b, ext.0, ext.1);
        }
        out
    }

    #[test]
    fn mixer_sums() {
        // With every effect off the voice still loses its rumble; nothing else may change.
        let mut low_cut = crate::biquad::Biquad::high_pass(80.0, 0.707);
        let mic = sine(1000.0, 0.2, 9600);
        let music = Noise::new(2).block(19_200, -20.0);
        let expected_voice: Vec<f32> = mic.iter().map(|&x| low_cut.process(x)).collect();
        let out = run(&mut Mixer::new(plain()), &mic, &music, 128, (1.0, 1.0));
        // Music has a limiter of its own, so it is twice as late.
        for i in 96..9600 {
            for side in 0..2 {
                let expected = expected_voice[i - 48] + music[2 * (i - 96) + side];
                let got = out.mix[2 * i + side];
                assert!(
                    (got - expected).abs() <= 1e-4,
                    "{got} not {expected} at {i}"
                );
            }
        }
    }

    /// Drum hits over a softer bed, about as peaky as a loud pop song.
    #[test]
    fn the_make_up_gain_is_heard_and_not_only_limited() {
        let mut noise = Noise::new(5);
        let song: Vec<f32> = (0..4 * 48_000)
            .flat_map(|i| {
                let t = (i % 24_000) as f32 / 48_000.0;
                let hit = 0.75 * (-t * 25.0).exp() * (t * 440.0).sin();
                let x = hit + 0.2 * noise.next();
                [x, x]
            })
            .collect();
        let silence = vec![0.0; song.len() / 2];
        let loudness = |db: f32| {
            let p = plain();
            p.set(ParamId::MusicBoost, 5.0);
            p.set(ParamId::MasterGain, db);
            let out = run(&mut Mixer::new(p), &silence, &song, 128, (1.0, 1.0));
            assert!(peak(&out.mix) <= 0.9);
            rms_db(&out.mix[96_000..])
        };
        let gained = loudness(4.5) - loudness(0.0);
        println!("gained {gained:.2} dB");
        assert!((2.7..=3.5).contains(&gained), "{gained}");
    }

    #[test]
    fn external_gain_zero_is_silent() {
        let mic = sine(1000.0, 0.2, 9600);
        let music = stereo(&sine(300.0, 0.2, 9600));
        let mut m = Mixer::new(plain());
        run(&mut m, &mic, &music, 128, (1.0, 1.0));
        let out = run(&mut m, &mic, &music, 128, (0.0, 0.0));
        assert_eq!(peak(&out.mix[2 * 960..]), 0.0);
    }

    #[test]
    fn external_gains_are_separate() {
        let mic = sine(1000.0, 0.2, 9600);
        let music = stereo(&sine(300.0, 0.2, 9600));
        let silence = vec![0.0; 19_200];
        let mut m = Mixer::new(plain());
        run(&mut m, &mic, &music, 128, (0.0, 1.0));
        let out = run(&mut m, &mic, &silence, 128, (0.0, 1.0));
        assert_eq!(peak(&out.mix[2 * 960..]), 0.0);
        let out = run(&mut m, &mic, &music, 128, (0.0, 1.0));
        assert!((peak(&out.mix[2 * 960..]) - 0.2).abs() < 0.001);
        run(&mut m, &mic, &music, 128, (1.0, 0.0));
        let out = run(&mut m, &[0.0; 9600], &music, 128, (1.0, 0.0));
        assert!(peak(&out.mix[2 * 9000..]) < 1e-6);
    }

    #[test]
    fn buses_keep_their_level_when_the_volume_is_down() {
        let p = plain();
        p.set(ParamId::MasterGain, -40.0);
        let mic = sine(1000.0, 0.2, 9600);
        let music = stereo(&sine(300.0, 0.3, 9600));
        let out = run(&mut Mixer::new(p), &mic, &music, 128, (0.5, 0.5));
        assert!((peak(&out.voice[9600..]) - 0.2).abs() < 0.002);
        assert!((peak(&out.music[9600..]) - 0.3).abs() < 0.002);
        assert!((peak(&out.mix[9600..]) - 0.0025).abs() < 0.0002);
    }

    #[test]
    fn howl_is_reported_once() {
        let p = plain();
        p.set(ParamId::AntiHowlOn, 1.0);
        let mut m = Mixer::new(p.clone());
        let flags = m.flags();
        // Each of these pure swelling tones takes a notch, until none is left.
        for i in 0..7 {
            assert!(!flags.take_howl_ducked());
            let mut mic = sine(500.0 + 700.0 * f64::from(i), 0.4, 14_000);
            for (i, x) in mic.iter_mut().enumerate() {
                *x *= db_to_gain(-30.0 + i as f32 / 800.0);
            }
            mic.resize(62_000, 0.0);
            run(&mut m, &mic, &[0.0; 124_000], 128, (1.0, 1.0));
        }
        assert!(flags.take_howl_ducked());
        assert!(!flags.take_howl_ducked());
    }

    #[test]
    fn music_goes_down_while_singing() {
        let p = plain();
        p.set(ParamId::DuckOn, 1.0);
        p.set(ParamId::MusicEq6, 3.0);
        let mut m = Mixer::new(p);
        // It takes some seconds to learn how little of the music the microphone hears.
        let music = stereo(&sine(1000.0, 0.1, 4 * 48_000));
        let quiet = run(&mut m, &[0.0; 4 * 48_000], &music, 128, (1.0, 1.0));
        assert!((peak(&quiet.music[48_000..]) - 0.1413).abs() < 0.002);
        let sung = run(
            &mut m,
            &sine(300.0, 0.3, 4 * 48_000),
            &music,
            128,
            (1.0, 1.0),
        );
        assert!((peak(&sung.music[48_000..]) - 0.0708).abs() < 0.002);
    }

    #[test]
    fn louder_speakers_are_not_a_voice() {
        let p = plain();
        p.set(ParamId::DuckOn, 1.0);
        p.set(ParamId::MasterGain, -20.0);
        let mut m = Mixer::new(p.clone());
        let left = Noise::new(13).block(5 * 48_000, -20.0);
        let music = stereo(&left);
        let leak = |gain: f32| -> Vec<f32> { left.iter().map(|x| x * gain).collect() };
        run(&mut m, &leak(0.05), &music, 128, (1.0, 1.0));
        // The master goes up by 20 dB, and so does the music in the microphone.
        p.set(ParamId::MasterGain, 0.0);
        let out = run(&mut m, &leak(0.5), &music, 128, (1.0, 1.0));
        assert!((rms_db(&out.music) - rms_db(&music)).abs() < 0.1);
        // The same through the Windows volume.
        let out = run(&mut m, &leak(0.05), &music, 128, (0.1, 0.1));
        assert!((rms_db(&out.music) - rms_db(&music)).abs() < 0.1);
        let out = run(&mut m, &leak(0.5), &music, 128, (1.0, 1.0));
        assert!((rms_db(&out.music) - rms_db(&music)).abs() < 0.1);
    }

    #[test]
    fn the_room_is_heard_over_softer_music_but_only_in_the_mix() {
        let p = plain();
        p.set(ParamId::AmbientDuckOn, 1.0);
        let mut m = Mixer::new(p);
        let frames = 5 * 48_000;
        let music = stereo(&sine(1000.0, 0.2, frames));
        let hum = stereo(&Noise::new(8).block(frames, -60.0));
        let silence = vec![0.0; frames];
        run_in_room(&mut m, &silence, &hum, &music, 128, (1.0, 1.0));
        let voice = stereo(&sine(300.0, 0.1, frames));
        let out = run_in_room(&mut m, &silence, &voice, &music, 128, (1.0, 1.0));
        // The recording gets the voice and music tracks, which know nothing of the room.
        assert!((peak(&out.music[48_000..]) - 0.2).abs() < 0.002);
        assert_eq!(peak(&out.voice), 0.0);
        let expected = 0.1 + 0.2 * db_to_gain(-9.0);
        let got = peak(&out.mix[48_000..96_000]);
        assert!((got - expected).abs() < 0.005, "{got} not {expected}");
    }

    #[test]
    fn block_length_does_not_matter() {
        let mic = Noise::new(3).block(8192, -20.0);
        let music = Noise::new(4).block(16_384, -20.0);
        let go = |block| {
            let mut m = Mixer::new(Arc::new(ParamStore::new()));
            run(&mut m, &mic, &music, block, (1.0, 0.7))
        };
        let reference = go(128);
        for block in [1, 7, 441, 2048] {
            let out = go(block);
            assert_eq!(out.mix, reference.mix, "block of {block}");
            assert_eq!(out.voice, reference.voice, "block of {block}");
            assert_eq!(out.music, reference.music, "block of {block}");
        }
    }
}
