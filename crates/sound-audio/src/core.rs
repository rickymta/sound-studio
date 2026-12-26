//! What runs on the output thread: pulls voice and music, mixes them, records and plays.
//! Knows no devices, so it can be tested without any.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use pitch_shift::PitchShifter;
use rtrb::{Consumer, Producer, RingBuffer};
use sound_dsp::SAMPLE_RATE;
use sound_dsp::ambient::{AMBIENT_SLOTS, AmbientMix};
use sound_dsp::drift::{DriftResampler, FrameSource, PullStatus};
use sound_dsp::limiter::{LOOKAHEAD, Limiter};
use sound_dsp::mixer::{MixBuses, MixFlags, Mixer};
use sound_dsp::params::{ParamId, ParamStore};

use crate::format::StreamFormat;
use crate::recorder::RecorderTap;
use crate::stream::{CaptureSink, MAX_FILL_FRAMES, RenderSource};

/// A number the audio threads and the rest of the app share without locks.
pub(crate) struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }

    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }

    /// The value, which then starts again from zero.
    fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Ordering::Relaxed))
    }

    /// Only ever called from one thread, so load and store may be separate.
    fn raise(&self, samples: &[f32]) {
        let peak = samples.iter().fold(self.get(), |p, x| p.max(x.abs()));
        self.set(peak);
    }
}

/// Peaks since they were last read, linear, 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Meters {
    /// Microphone before any processing.
    pub mic: f32,
    pub voice: f32,
    pub music: f32,
    pub master: f32,
    /// Music as it arrives, whatever the music volume in the app is.
    pub music_in: f32,
    /// What is heard of the room, before the volume.
    pub ambient: f32,
}

pub(crate) struct Shared {
    /// The output's own Windows volume where Windows itself does not apply it, else 1.
    pub output_volume: AtomicF32,
    /// 1 to play, 0 to fade out before the output closes.
    pub playing: AtomicF32,
    pub underruns: AtomicU64,
    /// Level of each microphone for the room, 0 to 100.
    pub ambient_levels: [AtomicF32; AMBIENT_SLOTS],
    /// Those are not worth telling: a phone comes and goes.
    ambient_underruns: AtomicU64,
    meters: [AtomicF32; 6],
}

impl Shared {
    pub fn new() -> Self {
        Self {
            output_volume: AtomicF32::new(1.0),
            playing: AtomicF32::new(0.0),
            underruns: AtomicU64::new(0),
            ambient_levels: std::array::from_fn(|_| AtomicF32::new(0.0)),
            ambient_underruns: AtomicU64::new(0),
            meters: std::array::from_fn(|_| AtomicF32::new(0.0)),
        }
    }

    pub fn meters(&self) -> Meters {
        let [mic, voice, music, master, music_in, ambient] = &self.meters;
        Meters {
            mic: mic.take().min(1.0),
            voice: voice.take().min(1.0),
            music: music.take().min(1.0),
            master: master.take().min(1.0),
            music_in: music_in.take().min(1.0),
            ambient: ambient.take().min(1.0),
        }
    }
}

struct Queue {
    consumer: Consumer<f32>,
    channels: usize,
}

impl FrameSource for Queue {
    fn available(&self) -> usize {
        self.consumer.slots() / self.channels
    }

    fn pop(&mut self, frame: &mut [f32]) -> bool {
        self.consumer.pop_entire_slice(frame).is_ok()
    }
}

/// The reading end of a recording device, with the difference in clock speed taken out.
pub(crate) struct Input {
    queue: Queue,
    /// The device's rate; known only once it is open.
    pub rate: u32,
    /// Frames to keep waiting. Depends on both devices, so zero (silence) until both are open.
    target: usize,
    resampler: Option<DriftResampler>,
    flowing: bool,
}

/// A queue with room for a second.
pub(crate) fn input(channels: usize) -> (Producer<f32>, Input) {
    let (producer, consumer) = RingBuffer::new(SAMPLE_RATE as usize * channels);
    let input = Input {
        queue: Queue { consumer, channels },
        rate: SAMPLE_RATE,
        target: 0,
        resampler: None,
        flowing: false,
    };
    (producer, input)
}

impl Input {
    pub fn set_target(&mut self, frames: usize) {
        self.target = frames;
        self.resampler = None;
        self.flowing = false;
    }

    fn pull(&mut self, out: &mut [f32], underruns: &AtomicU64) {
        let target = self.target;
        if target == 0 {
            out.fill(0.0);
            return;
        }
        let resampler = self.resampler.get_or_insert_with(|| {
            // Whatever piled up while the output was opening would stay as delay.
            let mut scrap = [0.0; 2];
            while self.queue.available() > target
                && self.queue.pop(&mut scrap[..self.queue.channels])
            {}
            let ratio = f64::from(self.rate) / f64::from(SAMPLE_RATE);
            DriftResampler::new(self.queue.channels, ratio, target)
        });
        let ok = resampler.pull(&mut self.queue, out) == PullStatus::Ok;
        // The first fill is no underrun, and a gap counts once however long it lasts.
        if self.flowing && !ok {
            underruns.fetch_add(1, Ordering::Relaxed);
        }
        self.flowing = ok;
    }
}

pub(crate) enum Command {
    Mic(Box<Input>),
    /// A microphone for the room, or none in this place any more.
    Ambient(usize, Option<Box<Input>>),
    /// Sent when a new output is open.
    Resume {
        mic_target: usize,
        music_target: usize,
        ambient_targets: [usize; AMBIENT_SLOTS],
        /// How long nothing was played, for the recording.
        gap_frames: usize,
        fade_in_frames: usize,
    },
    Record(Box<RecorderTap>),
    EndRecord,
}

/// Things whose memory must be freed on another thread.
pub(crate) enum Trash {
    Input(#[allow(dead_code)] Box<Input>),
    Tap(#[allow(dead_code)] Box<RecorderTap>),
}

/// Delays stereo sound by as much as the limiter does, to keep recorded tracks in step.
struct Delay {
    buffer: [f32; LOOKAHEAD * 2],
    at: usize,
}

impl Delay {
    fn new() -> Self {
        Self {
            buffer: [0.0; LOOKAHEAD * 2],
            at: 0,
        }
    }

    fn process(&mut self, samples: &mut [f32]) {
        for x in samples {
            std::mem::swap(x, &mut self.buffer[self.at]);
            self.at = (self.at + 1) % self.buffer.len();
        }
    }
}

struct Blocks {
    mic: [f32; MAX_FILL_FRAMES],
    music: [f32; MAX_FILL_FRAMES * 2],
    voice: [f32; MAX_FILL_FRAMES * 2],
    take: [f32; MAX_FILL_FRAMES * 2],
    room: [f32; MAX_FILL_FRAMES],
    ambient: [f32; MAX_FILL_FRAMES * 2],
}

pub(crate) struct Core {
    mic: Option<Box<Input>>,
    music: Box<Input>,
    ambient: [Option<Box<Input>>; AMBIENT_SLOTS],
    ambient_mix: AmbientMix,
    mixer: Mixer,
    shared: Arc<Shared>,
    commands: Consumer<Command>,
    trash: Producer<Trash>,
    tap: Option<Box<RecorderTap>>,
    /// The recorded mix does not depend on the speaker volume, so it has a limiter of its own.
    take_limiter: Limiter,
    delays: [Delay; 2],
    /// Set while an output opens and closes: nothing is played, recorded or taken in.
    held: bool,
    fade: f32,
    fade_in_step: f32,
    blocks: Box<Blocks>,
}

const FADE_OUT_STEP: f32 = 1.0 / (SAMPLE_RATE as f32 * 0.05);

impl Core {
    pub fn new(
        params: Arc<ParamStore>,
        shared: Arc<Shared>,
        mic: Input,
        music: Input,
    ) -> (Self, Producer<Command>, Consumer<Trash>) {
        let (command_in, commands) = RingBuffer::new(32);
        let (trash, trash_out) = RingBuffer::new(32);
        let core = Self {
            mic: Some(Box::new(mic)),
            music: Box::new(music),
            ambient: std::array::from_fn(|_| None),
            ambient_mix: AmbientMix::new(),
            mixer: Mixer::new(params),
            shared,
            commands,
            trash,
            tap: None,
            take_limiter: Limiter::new(),
            delays: [Delay::new(), Delay::new()],
            held: true,
            fade: 0.0,
            fade_in_step: 1.0,
            blocks: Box::new(Blocks {
                mic: [0.0; MAX_FILL_FRAMES],
                music: [0.0; MAX_FILL_FRAMES * 2],
                voice: [0.0; MAX_FILL_FRAMES * 2],
                take: [0.0; MAX_FILL_FRAMES * 2],
                room: [0.0; MAX_FILL_FRAMES],
                ambient: [0.0; MAX_FILL_FRAMES * 2],
            }),
        };
        (core, command_in, trash_out)
    }

    pub fn flags(&self) -> Arc<MixFlags> {
        self.mixer.flags()
    }

    /// Silence until the next `Command::Resume`. Call it while no output is open.
    pub fn hold(&mut self) {
        self.held = true;
    }

    fn obey(&mut self) {
        // Every command makes at most one piece of trash. Full means the app is slow to collect
        // it, and then commands wait.
        while self.trash.slots() > 0
            && let Ok(command) = self.commands.pop()
        {
            let old = match command {
                Command::Mic(input) => self.mic.replace(input).map(Trash::Input),
                Command::Ambient(slot, input) => {
                    self.ambient_mix.restart(slot);
                    std::mem::replace(&mut self.ambient[slot], input).map(Trash::Input)
                }
                Command::Record(tap) => self.tap.replace(tap).map(Trash::Tap),
                Command::EndRecord => self.tap.take().map(Trash::Tap),
                Command::Resume {
                    mic_target,
                    music_target,
                    ambient_targets,
                    gap_frames,
                    fade_in_frames,
                } => {
                    if let Some(mic) = &mut self.mic {
                        mic.set_target(mic_target);
                    }
                    self.music.set_target(music_target);
                    for (input, target) in self.ambient.iter_mut().zip(ambient_targets) {
                        if let Some(input) = input {
                            input.set_target(target);
                        }
                    }
                    if let Some(tap) = &mut self.tap {
                        tap.push_silence(gap_frames);
                    }
                    self.mixer.snap_volumes();
                    self.held = false;
                    self.fade = 0.0;
                    self.fade_in_step = 1.0 / fade_in_frames.max(1) as f32;
                    None
                }
            };
            if let Some(old) = old {
                let _ = self.trash.push(old);
            }
        }
    }

    pub fn fill(&mut self, stereo: &mut [f32]) {
        self.obey();
        if self.held {
            stereo.fill(0.0);
            return;
        }
        let frames = stereo.len() / 2;
        let Blocks {
            mic,
            music,
            voice,
            take,
            room,
            ambient,
        } = &mut *self.blocks;
        let mic = &mut mic[..frames];
        let music = &mut music[..frames * 2];
        let voice = &mut voice[..frames * 2];
        let take = &mut take[..frames * 2];
        let room = &mut room[..frames];
        let ambient = &mut ambient[..frames * 2];

        match &mut self.mic {
            Some(input) => input.pull(mic, &self.shared.underruns),
            None => mic.fill(0.0),
        }
        self.music.pull(music, &self.shared.underruns);
        ambient.fill(0.0);
        for (slot, input) in self.ambient.iter_mut().enumerate() {
            if let Some(input) = input {
                input.pull(room, &self.shared.ambient_underruns);
                let level = self.shared.ambient_levels[slot].get();
                self.ambient_mix.add(slot, room, level, ambient);
            }
        }
        self.ambient_mix.finish(ambient);
        let [
            mic_peak,
            voice_peak,
            music_peak,
            master_peak,
            music_in_peak,
            ambient_peak,
        ] = &self.shared.meters;
        ambient_peak.raise(ambient);
        mic_peak.raise(mic);
        music_in_peak.raise(music);

        let volume = self.shared.output_volume.get();
        let buses = MixBuses {
            mic,
            ambient,
            music,
            voice,
            mix: stereo,
        };
        self.mixer.process(buses, volume, volume);

        for ((sum, v), m) in take.iter_mut().zip(voice.iter()).zip(music.iter()) {
            *sum = v + m;
        }
        self.take_limiter.process(take);
        voice_peak.raise(voice);
        music_peak.raise(music);
        self.delays[0].process(voice);
        self.delays[1].process(music);
        if let Some(tap) = &mut self.tap {
            tap.push(voice, music, take);
        }

        let playing = self.shared.playing.get() > 0.5;
        for frame in stereo.as_chunks_mut::<2>().0 {
            self.fade = if playing {
                (self.fade + self.fade_in_step).min(1.0)
            } else {
                (self.fade - FADE_OUT_STEP).max(0.0)
            };
            frame[0] *= self.fade;
            frame[1] *= self.fade;
        }
        master_peak.raise(stereo);
    }
}

/// Lets one output after another play from the same core. The old output is always closed
/// before the next one opens, so the lock is never contended.
pub(crate) struct CoreSource(pub Arc<Mutex<Core>>);

impl RenderSource for CoreSource {
    fn fill(&mut self, stereo: &mut [f32]) {
        match self.0.try_lock() {
            Ok(mut core) => core.fill(stereo),
            Err(_) => stereo.fill(0.0),
        }
    }
}

const MAX_MIC_CHANNELS: usize = 8;
/// −30 dBFS: above the noise of an input with nothing plugged in.
const REAL_SOUND: f32 = 0.03;

/// Turns the microphone into one channel. Many interfaces put a single microphone on just one
/// side, so the louder side is found during the first second of real sound and then kept.
pub(crate) struct MicSink {
    producer: Producer<f32>,
    energy: [f64; MAX_MIC_CHANNELS],
    /// Frames of real sound so far.
    heard: usize,
    chosen: usize,
}

impl MicSink {
    pub fn new(producer: Producer<f32>) -> Self {
        Self {
            producer,
            energy: [0.0; MAX_MIC_CHANNELS],
            heard: 0,
            chosen: 0,
        }
    }
}

impl CaptureSink for MicSink {
    fn on_frames(&mut self, interleaved: &[f32], fmt: &StreamFormat) {
        let channels = usize::from(fmt.channels).max(1);
        if channels > 1 && self.heard < fmt.rate as usize {
            let loud = interleaved.iter().any(|x| x.abs() > REAL_SOUND);
            if loud {
                if self.heard == 0 {
                    // What came before was only the noise of the inputs.
                    self.energy = [0.0; MAX_MIC_CHANNELS];
                }
                self.heard += interleaved.len() / channels;
            }
            for frame in interleaved.chunks_exact(channels) {
                for (energy, x) in self.energy.iter_mut().zip(frame) {
                    *energy += f64::from(x * x);
                }
            }
            for c in 0..channels.min(MAX_MIC_CHANNELS) {
                // Clearly louder, so that equal sides do not make it jump back and forth.
                if self.energy[c] > self.energy[self.chosen] * 4.0 {
                    self.chosen = c;
                }
            }
        }
        for frame in interleaved.chunks_exact(channels) {
            // Full only while no output is open; what is lost then would be dropped anyway.
            let _ = self.producer.push(frame[self.chosen]);
        }
    }
}

const MUSIC_CHUNK: usize = 480;

/// Turns the music into stereo and changes its key, away from the output thread because the
/// key change takes longer than the rest.
pub(crate) struct MusicSink {
    producer: Producer<f32>,
    params: Arc<ParamStore>,
    shifter: PitchShifter,
    input: [f32; MUSIC_CHUNK * 2],
    output: [f32; MUSIC_CHUNK * 2],
}

impl MusicSink {
    pub fn new(producer: Producer<f32>, params: Arc<ParamStore>) -> Self {
        Self {
            producer,
            params,
            shifter: PitchShifter::new(),
            input: [0.0; MUSIC_CHUNK * 2],
            output: [0.0; MUSIC_CHUNK * 2],
        }
    }
}

impl CaptureSink for MusicSink {
    fn on_frames(&mut self, interleaved: &[f32], fmt: &StreamFormat) {
        let channels = usize::from(fmt.channels).max(1);
        self.shifter
            .set_semitones(self.params.get(ParamId::MusicPitch) as i32);
        for chunk in interleaved.chunks(MUSIC_CHUNK * channels) {
            let frames = chunk.len() / channels;
            for (to, from) in self
                .input
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(chunk.chunks(channels))
            {
                to[0] = from[0];
                to[1] = from.get(1).copied().unwrap_or(from[0]);
            }
            let output = &mut self.output[..frames * 2];
            self.shifter.process(&self.input[..frames * 2], output);
            let _ = self.producer.push_entire_slice(output);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::SampleKind;
    use crate::recorder::Recorder;

    const BLOCK: usize = 128;

    struct Rig {
        core: Core,
        mic: Producer<f32>,
        music: Producer<f32>,
        commands: Producer<Command>,
        trash: Consumer<Trash>,
        shared: Arc<Shared>,
        params: Arc<ParamStore>,
    }

    /// Every effect off, 0 dB everywhere.
    fn rig() -> Rig {
        let params = Arc::new(ParamStore::new());
        for id in [
            ParamId::GateOn,
            ParamId::CompOn,
            ParamId::EchoMix,
            ParamId::ReverbMix,
            ParamId::VoiceGain,
            ParamId::MusicGain,
            ParamId::MasterGain,
            ParamId::AntiHowlOn,
            ParamId::MusicFxOn,
            ParamId::AmbientDuckOn,
        ] {
            params.set(id, 0.0);
        }
        let shared = Arc::new(Shared::new());
        shared.playing.set(1.0);
        let (mic, mic_input) = input(1);
        let (music, music_input) = input(2);
        let (core, commands, trash) =
            Core::new(params.clone(), shared.clone(), mic_input, music_input);
        Rig {
            params,
            core,
            mic,
            music,
            commands,
            trash,
            shared,
        }
    }

    impl Rig {
        fn resume(&mut self, gap_frames: usize) {
            let command = Command::Resume {
                mic_target: 256,
                music_target: 960,
                ambient_targets: [960; AMBIENT_SLOTS],
                gap_frames,
                fade_in_frames: 480,
            };
            assert!(self.commands.push(command).is_ok());
        }

        /// Feeds steady levels and returns everything that was played.
        fn run(&mut self, blocks: usize, mic: f32, music: f32) -> Vec<f32> {
            let mut all = Vec::new();
            for _ in 0..blocks {
                for _ in 0..BLOCK {
                    let _ = self.mic.push(mic);
                    let _ = self.music.push_entire_slice(&[music, music]);
                }
                let mut out = [0.0; BLOCK * 2];
                self.core.fill(&mut out);
                all.extend_from_slice(&out);
            }
            all
        }
    }

    #[test]
    fn silent_until_both_devices_are_open() {
        let mut rig = rig();
        assert!(rig.run(20, 0.0, 0.5).iter().all(|&x| x == 0.0));
        rig.resume(0);
        let out = rig.run(60, 0.0, 0.5);
        assert!((out[out.len() - 1] - 0.5).abs() < 0.01);
    }

    #[test]
    fn output_volume_acts_on_everything_and_mute_is_silent() {
        let mut rig = rig();
        rig.resume(0);
        rig.run(60, 0.0, 0.5);
        rig.shared.output_volume.set(0.5);
        let out = rig.run(60, 0.0, 0.5);
        assert!((out[out.len() - 1] - 0.25).abs() < 0.01);
        rig.shared.output_volume.set(0.0);
        let out = rig.run(60, 0.3, 0.5);
        assert_eq!(out[out.len() - 1], 0.0);
    }

    /// Levels of the first real try: a voice of −20 dBFS and music that is nearly full scale.
    #[test]
    fn with_the_defaults_a_singer_is_heard_beside_the_music() {
        let loudness = |mic: f32, music: f32| {
            let mut rig = rig();
            for spec in sound_dsp::params::specs() {
                rig.params.set(spec.id, spec.default);
            }
            rig.resume(0);
            let mut sum = 0.0;
            for block in 0..600 {
                for i in 0..BLOCK {
                    let t = (block * BLOCK + i) as f32 / SAMPLE_RATE as f32;
                    // With vibrato: a note that never moves is taken for feedback.
                    let x = (t * 440.0 * std::f32::consts::TAU + 4.0 * (t * 34.0).sin()).sin();
                    let _ = rig.mic.push(x * mic);
                    let _ = rig.music.push_entire_slice(&[x * music, x * music]);
                }
                let mut out = [0.0; BLOCK * 2];
                rig.core.fill(&mut out);
                if block >= 400 {
                    sum += out.iter().map(|x| x * x).sum::<f32>();
                }
            }
            10.0 * (sum / (200 * BLOCK * 2) as f32).log10()
        };
        let (voice, music) = (loudness(0.1, 0.0), loudness(0.0, 0.8));
        assert!(voice > -30.0, "voice {voice} dB");
        assert!(
            (voice - music).abs() < 8.0,
            "voice {voice} dB, music {music} dB"
        );
    }

    #[test]
    fn the_room_is_played_but_not_recorded_and_can_come_and_go() {
        let dir = tempfile::tempdir().unwrap();
        let mut rig = rig();
        rig.resume(0);
        rig.run(60, 0.0, 0.0);
        let (recorder, tap) = Recorder::start(dir.path()).unwrap();
        assert!(rig.commands.push(Command::Record(Box::new(tap))).is_ok());
        let (mut room, mut fresh) = input(1);
        fresh.set_target(256);
        rig.shared.ambient_levels[2].set(40.0);
        let add = Command::Ambient(2, Some(Box::new(fresh)));
        assert!(rig.commands.push(add).is_ok());
        let mut loudest = 0.0_f32;
        for block in 0..200 {
            for i in 0..BLOCK {
                let t = (block * BLOCK + i) as f32 / SAMPLE_RATE as f32;
                let _ = room.push(0.1 * (t * 1000.0 * std::f32::consts::TAU).sin());
            }
            let out = rig.run(1, 0.0, 0.0);
            loudest = out.iter().fold(loudest, |p, x| p.max(x.abs()));
        }
        assert!((loudest - 0.1).abs() < 0.01, "{loudest}");
        assert!(rig.shared.meters().ambient > 0.09);
        // The microphone dies, and later it is taken out.
        assert!(
            rig.run(20, 0.0, 0.0)
                .iter()
                .skip(4000)
                .all(|&x| x.abs() < 1e-4)
        );
        assert!(rig.commands.push(Command::Ambient(2, None)).is_ok());
        rig.run(1, 0.0, 0.0);
        assert!(matches!(rig.trash.pop(), Ok(Trash::Input(_))));
        assert_eq!(rig.shared.underruns.load(Ordering::Relaxed), 0);

        assert!(rig.commands.push(Command::EndRecord).is_ok());
        rig.run(1, 0.0, 0.0);
        let folder = recorder.folder().to_owned();
        recorder.stop();
        for name in ["tron.wav", "giong.wav", "nhac.wav"] {
            let mut wav = hound::WavReader::open(folder.join(name)).unwrap();
            assert!(wav.samples::<i32>().all(|s| s.unwrap() == 0), "{name}");
        }
    }

    #[test]
    fn stopping_fades_out() {
        let mut rig = rig();
        rig.resume(0);
        rig.run(60, 0.0, 0.5);
        rig.shared.playing.set(0.0);
        let out = rig.run(40, 0.0, 0.5);
        assert_eq!(out[out.len() - 1], 0.0);
        for pair in out.as_chunks::<2>().0.windows(2) {
            assert!((pair[1][0] - pair[0][0]).abs() < 0.01, "a click");
        }
    }

    #[test]
    fn a_dead_microphone_leaves_the_music_alone() {
        let mut rig = rig();
        rig.resume(0);
        rig.run(60, 0.0, 0.5);
        for _ in 0..100 {
            for _ in 0..BLOCK {
                let _ = rig.music.push_entire_slice(&[0.5, 0.5]);
            }
            let mut out = [0.0; BLOCK * 2];
            rig.core.fill(&mut out);
            assert!((out[0] - 0.5).abs() < 0.01);
        }
        // A new one replaces it, and the old one is freed elsewhere.
        let (_, mut fresh) = input(1);
        fresh.set_target(256);
        assert!(rig.commands.push(Command::Mic(Box::new(fresh))).is_ok());
        rig.run(1, 0.0, 0.5);
        assert!(matches!(rig.trash.pop(), Ok(Trash::Input(_))));
    }

    #[test]
    fn recording_ignores_the_speaker_volume_and_keeps_gaps() {
        let dir = tempfile::tempdir().unwrap();
        let mut rig = rig();
        rig.shared.output_volume.set(0.1);
        rig.resume(0);
        rig.run(60, 0.0, 0.5);
        let (recorder, tap) = Recorder::start(dir.path()).unwrap();
        assert!(rig.commands.push(Command::Record(Box::new(tap))).is_ok());
        rig.run(50, 0.0, 0.5);
        rig.resume(4800);
        rig.run(50, 0.0, 0.5);
        assert!(rig.commands.push(Command::EndRecord).is_ok());
        rig.run(1, 0.0, 0.5);
        assert!(matches!(rig.trash.pop(), Ok(Trash::Tap(_))));

        let folder = recorder.folder().to_owned();
        let result = recorder.stop();
        assert_eq!(
            (result.seconds * 48_000.0).round() as usize,
            100 * BLOCK + 4800
        );
        let read = |name: &str| -> Vec<f32> {
            hound::WavReader::open(folder.join(name))
                .unwrap()
                .samples::<i32>()
                .step_by(2)
                .map(|s| s.unwrap() as f32 / 8_388_608.0)
                .collect()
        };
        let (mix, music) = (read("tron.wav"), read("nhac.wav"));
        assert_eq!(mix.len(), read("giong.wav").len());
        assert!((mix[3000] - 0.5).abs() < 0.01, "{}", mix[3000]);
        assert!((music[3000] - 0.5).abs() < 0.01);
        assert_eq!(mix[50 * BLOCK + 2000], 0.0);
    }

    #[test]
    fn recorded_tracks_line_up() {
        let dir = tempfile::tempdir().unwrap();
        let mut rig = rig();
        rig.resume(0);
        rig.run(60, 0.0, 0.0);
        let (recorder, tap) = Recorder::start(dir.path()).unwrap();
        assert!(rig.commands.push(Command::Record(Box::new(tap))).is_ok());
        rig.run(20, 0.0, 0.0);
        // One short burst of music, silence around it.
        for i in 0..BLOCK {
            let _ = rig.mic.push(0.0);
            let x = if i == 0 { 0.8 } else { 0.0 };
            let _ = rig.music.push_entire_slice(&[x, x]);
        }
        rig.core.fill(&mut [0.0; BLOCK * 2]);
        rig.run(40, 0.0, 0.0);
        let folder = recorder.folder().to_owned();
        recorder.stop();
        let loudest = |name: &str| {
            let (at, level) = hound::WavReader::open(folder.join(name))
                .unwrap()
                .samples::<i32>()
                .step_by(2)
                .map(|s| s.unwrap().abs())
                .enumerate()
                .max_by_key(|&(_, x)| x)
                .unwrap();
            assert!(level > 800_000, "{name} is silent");
            at
        };
        assert_eq!(loudest("tron.wav"), loudest("nhac.wav"));
    }

    #[test]
    fn a_new_output_never_plays_at_the_level_of_the_last() {
        let mut rig = rig();
        rig.resume(0);
        rig.run(60, 0.0, 0.5);
        // The old output died without a fade.
        rig.core.hold();
        assert!(rig.run(5, 0.0, 0.5).iter().all(|&x| x == 0.0));
        rig.params.set(ParamId::MasterGain, -40.0);
        rig.shared.output_volume.set(0.5);
        rig.resume(0);
        let out = rig.run(100, 0.0, 0.5);
        let peak = out.iter().fold(0.0_f32, |p, x| p.max(x.abs()));
        assert!((peak - 0.0025).abs() < 0.0002, "{peak}");
    }

    #[test]
    fn an_open_but_held_output_is_not_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let mut rig = rig();
        rig.resume(0);
        let (recorder, tap) = Recorder::start(dir.path()).unwrap();
        assert!(rig.commands.push(Command::Record(Box::new(tap))).is_ok());
        rig.run(10, 0.0, 0.5);
        rig.core.hold();
        rig.run(7, 0.0, 0.5);
        rig.resume(480);
        rig.run(10, 0.0, 0.5);
        assert!(rig.commands.push(Command::EndRecord).is_ok());
        rig.run(1, 0.0, 0.5);
        assert!(rig.trash.pop().is_ok());
        let seconds = recorder.stop().seconds;
        assert_eq!((seconds * 48_000.0).round() as usize, 20 * BLOCK + 480);
    }

    fn format(channels: u16) -> StreamFormat {
        StreamFormat {
            rate: 48_000,
            channels,
            kind: SampleKind::F32,
        }
    }

    #[test]
    fn microphone_on_the_right_side_only_is_found() {
        let (producer, mut heard) = RingBuffer::new(4800);
        let mut sink = MicSink::new(producer);
        sink.on_frames(&[0.0, 0.5].repeat(480), &format(2));
        sink.on_frames(&[0.0, 0.5].repeat(480), &format(2));
        assert_eq!(heard.pop_iter().last(), Some(0.5));
    }

    #[test]
    fn a_noisy_empty_input_does_not_win_over_a_later_singer() {
        let (producer, mut heard) = RingBuffer::new(480_000);
        let mut sink = MicSink::new(producer);
        for _ in 0..500 {
            sink.on_frames(&[0.01, 0.0].repeat(480), &format(2));
        }
        for _ in 0..3 {
            sink.on_frames(&[0.01, 0.4].repeat(480), &format(2));
        }
        assert_eq!(heard.pop_iter().last(), Some(0.4));
    }

    #[test]
    fn music_of_any_channel_count_becomes_stereo() {
        for (channels, frame) in [
            (1_u16, vec![0.3]),
            (2, vec![0.3, 0.3]),
            (6, vec![0.3, 0.3, 0.9, 0.9, 0.9, 0.9]),
        ] {
            let (producer, mut heard) = RingBuffer::new(4800);
            let mut sink = MusicSink::new(producer, Arc::new(ParamStore::new()));
            sink.on_frames(&frame.repeat(700), &format(channels));
            assert_eq!(heard.slots(), 1400);
            assert!(heard.pop_iter().all(|x| x == 0.3));
        }
    }

    trait PopIter {
        fn pop_iter(&mut self) -> impl Iterator<Item = f32>;
    }
    impl PopIter for Consumer<f32> {
        fn pop_iter(&mut self) -> impl Iterator<Item = f32> {
            std::iter::from_fn(|| self.pop().ok())
        }
    }
}
