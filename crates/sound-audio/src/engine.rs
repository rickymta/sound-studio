//! Opens the three devices, joins them to the mixer and lets the output change while singing.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer};
use sound_dsp::SAMPLE_RATE;
use sound_dsp::ambient::{AMBIENT_FADE_MS, AMBIENT_SLOTS};
use sound_dsp::mixer::MixFlags;
use sound_dsp::params::ParamStore;

pub use crate::core::Meters;
use crate::core::{Command, Core, CoreSource, Input, MicSink, MusicSink, Shared, Trash, input};
use crate::devices::{
    AudioError, DeviceInfo, DeviceKind, Direction, OpenMode, SHARED_PERIOD_LIMIT_MS,
    choose_output_mode, has_16_channels, list_devices,
};
use crate::phone::PhoneLink;
use crate::recorder::{RecordError, RecordResult, Recorder};
use crate::stream::{
    ErrorCallback, Opened, RenderSource, StreamHandle, open_capture, open_loopback, open_render,
};
use crate::volume::{VolumeFollow, follow_volume, missing_when_exclusive};

/// What waits on top of one period of each device. The clocks of two devices slide past each
/// other, so without it the buffer runs dry whenever both are about to deliver. Music can
/// afford more than the voice: nobody waits for it, and a picture 20 ms ahead goes unnoticed.
const MUSIC_SPARE_MS: u32 = 20;
/// Only for outputs with a long period, which are too slow for singing anyway. With short
/// periods the voice gets by without.
const VOICE_SPARE_MS: u32 = 5;
/// The phone plugin sends 10 ms at a time, from a thread that can wake late.
const PHONE_FILL: usize = SAMPLE_RATE as usize * 25 / 1000;
const START_FADE_FRAMES: usize = SAMPLE_RATE as usize / 2;
const SWITCH_FADE_FRAMES: usize = SAMPLE_RATE as usize / 10;
/// Slightly longer than the fade itself, plus what still waits in the device.
const FADE_OUT: Duration = Duration::from_millis(80);
const LIMITER_MS: f32 = 1.0;
/// What Windows' own mixing adds, as measured on the onboard speakers.
const SHARED_EXTRA_MS: f32 = 4.0;

/// Stands where the id of a microphone would, for the phone that DeckStudio sends.
pub const PHONE_ID: &str = "phone";

/// A microphone through which the room is to be heard.
#[derive(Clone, Debug, PartialEq)]
pub struct AmbientWish {
    pub id: String,
    /// 0 to 100.
    pub level: f32,
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    /// `None` for listening without singing.
    pub mic_id: Option<String>,
    pub output_id: String,
    pub source: MusicSource,
    pub always_shared: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineEvent {
    MicLost,
    OutputLost,
    MusicLost,
    /// One of the microphones for the room; the others go on.
    AmbientLost,
    HowlDucked,
    RecordingFailed {
        disk_full: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EngineStatus {
    /// Estimated way from microphone to speaker. `None` while either is missing.
    pub latency_ms: Option<f32>,
    /// A device is shared with other apps although it is too slow for singing that way.
    pub slow: bool,
    pub underruns: u64,
}

/// Where the sound of other programs comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MusicSource {
    /// What other programs play into, and so the default speaker while sound is on.
    pub speaker_id: String,
    pub capture: MusicCapture,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MusicCapture {
    /// The speaker itself is recorded.
    Loopback,
    /// The recording end of a cable.
    Device(String),
}

/// SoundStudio's own speaker, or else VB-CABLE's usual pair. Newer versions add a playback end with 16 channels, which is not it, and
/// other cables of its maker may be there for something else, such as the microphone of DeckStudio.
pub fn find_source(devices: &[DeviceInfo]) -> Option<MusicSource> {
    let find = |kind| {
        devices
            .iter()
            .filter(|d| d.kind == kind)
            .min_by_key(|d| {
                let usual = d.name.to_lowercase().contains("vb-audio virtual cable");
                (!usual, has_16_channels(&d.name))
            })
            .map(|d| d.id.clone())
    };
    if let Some(speaker_id) = find(DeviceKind::OwnSpeaker) {
        return Some(MusicSource {
            speaker_id,
            capture: MusicCapture::Loopback,
        });
    }
    Some(MusicSource {
        speaker_id: find(DeviceKind::CableInput)?,
        capture: MusicCapture::Device(find(DeviceKind::CableOutput)?),
    })
}

/// Playing into the cable or the own speaker would feed the app its own sound, and FxSound could do the same.
pub fn check_output(device: &DeviceInfo) -> Result<(), AudioError> {
    match (device.direction, device.kind) {
        (Direction::Render, DeviceKind::Normal | DeviceKind::Bluetooth) => Ok(()),
        (_, kind) => Err(AudioError::Forbidden(kind)),
    }
}

/// The recording end of the cable is where the music comes from, not a microphone.
pub fn check_mic(device: &DeviceInfo) -> Result<(), AudioError> {
    match (device.direction, device.kind) {
        (Direction::Capture, DeviceKind::Normal | DeviceKind::Bluetooth) => Ok(()),
        (_, kind) => Err(AudioError::Forbidden(kind)),
    }
}

fn device<'a>(devices: &'a [DeviceInfo], id: &str) -> Result<&'a DeviceInfo, AudioError> {
    devices
        .iter()
        .find(|d| d.id == id)
        .ok_or(AudioError::DeviceGone)
}

/// One period of the recording device and one of the output, in frames of the recording device.
fn target_fill(from: &Opened, to: &Opened) -> usize {
    let played = u64::from(to.period_frames) * u64::from(from.format.rate);
    from.period_frames as usize + played.div_ceil(u64::from(to.format.rate)) as usize
}

fn music_fill(from: &Opened, to: &Opened) -> usize {
    target_fill(from, to) + (from.format.rate * MUSIC_SPARE_MS / 1000) as usize
}

fn voice_fill(from: &Opened, to: &Opened) -> usize {
    let spare = if has_long_period(to) {
        from.format.rate * VOICE_SPARE_MS / 1000
    } else {
        0
    };
    target_fill(from, to) + spare as usize
}

fn has_long_period(opened: &Opened) -> bool {
    opened.period_frames as f32 * 1000.0 / opened.format.rate as f32 > SHARED_PERIOD_LIMIT_MS
}

fn is_slow(opened: &Opened) -> bool {
    opened.mode == OpenMode::SharedLowLatency && has_long_period(opened)
}

fn estimate_ms(mic: &Opened, output: &Opened) -> f32 {
    let queued = voice_fill(mic, output) as f32 * 1000.0 / mic.format.rate as f32;
    let shared = match output.mode {
        OpenMode::SharedLowLatency => SHARED_EXTRA_MS,
        OpenMode::Exclusive => 0.0,
    };
    mic.latency_ms + queued + output.latency_ms + shared + LIMITER_MS
}

/// Tells one opened stream from another, even on the same device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StreamId(u64);

struct Lost {
    stream: StreamId,
    event: EngineEvent,
}

/// Numbers the streams and passes on which of them failed.
struct Reports {
    sender: Sender<Lost>,
    next: u64,
}

impl Reports {
    fn stream(&mut self, event: EngineEvent) -> (StreamId, ErrorCallback) {
        let stream = StreamId(self.next);
        self.next += 1;
        let sender = self.sender.clone();
        let report: ErrorCallback = Box::new(move |_| {
            let _ = sender.send(Lost { stream, event });
        });
        (stream, report)
    }
}

/// The failures of streams still in use. One that was replaced meanwhile no longer matters.
fn in_use(lost: impl Iterator<Item = Lost>, streams: &[Option<StreamId>]) -> Vec<EngineEvent> {
    lost.filter(|l| streams.contains(&Some(l.stream)))
        .map(|l| l.event)
        .collect()
}

enum Room {
    Microphone(Mic),
    Phone(PhoneLink),
}

struct Ambient {
    id: String,
    from: Room,
}

impl Ambient {
    /// How much of it to keep waiting for this output.
    fn fill(&self, output: &Opened) -> usize {
        match &self.from {
            Room::Microphone(mic) => voice_fill(mic.stream.opened(), output),
            Room::Phone(_) => {
                let played = u64::from(output.period_frames) * u64::from(SAMPLE_RATE);
                PHONE_FILL + played.div_ceil(u64::from(output.format.rate)) as usize
            }
        }
    }
}

struct Output {
    stream: StreamHandle,
    id: StreamId,
    /// Only where Windows does not apply the device's volume.
    _volume: Option<VolumeFollow>,
}

struct Mic {
    stream: StreamHandle,
    id: StreamId,
}

/// Sound from microphone and cable to the output, until it is stopped or dropped.
pub struct Engine {
    core: Arc<Mutex<Core>>,
    shared: Arc<Shared>,
    flags: Arc<MixFlags>,
    commands: Producer<Command>,
    trash: Consumer<Trash>,
    reports: Reports,
    lost: Receiver<Lost>,
    mic: Option<Mic>,
    ambient: [Option<Ambient>; AMBIENT_SLOTS],
    output: Option<Output>,
    music: StreamHandle,
    music_id: StreamId,
    /// When the last output stopped playing, while there is none.
    silent_since: Instant,
    recorder: Option<Recorder>,
    recording_failed: bool,
}

impl Engine {
    /// Opens everything but stays silent until `play`.
    pub fn start(config: &EngineConfig, params: Arc<ParamStore>) -> Result<Self, AudioError> {
        let devices = list_devices()?;
        let mic = match &config.mic_id {
            Some(id) => Some(device(&devices, id)?),
            None => None,
        };
        let output = device(&devices, &config.output_id)?;
        mic.map_or(Ok(()), check_mic)?;
        check_output(output)?;

        let (sender, lost) = mpsc::channel();
        let mut reports = Reports { sender, next: 0 };
        let shared = Arc::new(Shared::new());

        let (mic_stream, mic_input) = match mic {
            Some(mic) => {
                let (stream, input) = open_mic(
                    &mic.id,
                    OpenMode::Exclusive,
                    EngineEvent::MicLost,
                    &mut reports,
                )?;
                (Some(stream), input)
            }
            // Never filled, so silent.
            None => (None, input(1).1),
        };
        let (producer, mut music_input) = input(2);
        let (music_id, music_lost) = reports.stream(EngineEvent::MusicLost);
        let sink = Box::new(MusicSink::new(producer, params.clone()));
        let music = match &config.source.capture {
            MusicCapture::Loopback => open_loopback(&config.source.speaker_id, sink, music_lost)?,
            MusicCapture::Device(id) => {
                open_capture(id, OpenMode::SharedLowLatency, sink, music_lost)?
            }
        };
        music_input.rate = music.opened().format.rate;

        let (core, commands, trash) = Core::new(params, shared.clone(), mic_input, music_input);
        let flags = core.flags();
        let mut engine = Self {
            core: Arc::new(Mutex::new(core)),
            shared,
            flags,
            commands,
            trash,
            reports,
            lost,
            mic: mic_stream,
            ambient: std::array::from_fn(|_| None),
            output: None,
            music,
            music_id,
            silent_since: Instant::now(),
            recorder: None,
            recording_failed: false,
        };
        engine.connect_output(&config.output_id, config.always_shared)?;
        Ok(engine)
    }

    /// Lets the sound in slowly. Call it once Windows plays into the cable, so that music
    /// which was already on does not start at full volume.
    pub fn play(&mut self) {
        self.resume(START_FADE_FRAMES);
    }

    /// Fades out and lets go of the output. Everything else keeps running.
    pub fn close_output(&mut self) {
        self.shared.playing.set(0.0);
        if let Some(output) = self.output.take() {
            thread::sleep(FADE_OUT);
            output.stream.stop();
            self.silent_since = Instant::now();
        }
    }

    pub fn open_output(&mut self, id: &str, always_shared: bool) -> Result<(), AudioError> {
        self.connect_output(id, always_shared)?;
        self.resume(SWITCH_FADE_FRAMES);
        Ok(())
    }

    /// Opens an output that stays silent until `resume`.
    fn connect_output(&mut self, id: &str, always_shared: bool) -> Result<(), AudioError> {
        self.close_output();
        // No output is open now, so this never waits for one, nor one for this.
        self.core
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hold();
        let devices = list_devices()?;
        let device = device(&devices, id)?;
        check_output(device)?;
        let mode = choose_output_mode(device.shared_min_ms, always_shared);
        let source: Box<dyn RenderSource> = Box::new(CoreSource(self.core.clone()));
        let (stream_id, lost) = self.reports.stream(EngineEvent::OutputLost);
        let stream = open_render(id, mode, source, lost)?;
        let missing = match stream.opened().mode {
            OpenMode::Exclusive => missing_when_exclusive(id)?,
            OpenMode::SharedLowLatency => None,
        };
        let volume = match missing {
            Some(missing) => Some(follow_volume(id, missing, self.shared.clone(), |s| {
                &s.output_volume
            })?),
            None => {
                self.shared.output_volume.set(1.0);
                None
            }
        };
        self.output = Some(Output {
            stream,
            id: stream_id,
            _volume: volume,
        });
        Ok(())
    }

    fn resume(&mut self, fade_in_frames: usize) {
        let Some(output) = &self.output else {
            return;
        };
        let opened = *output.stream.opened();
        let gap = self.silent_since.elapsed().as_secs_f64() * f64::from(SAMPLE_RATE);
        self.send(Command::Resume {
            // Without a microphone the number does not matter, only that it is not zero.
            mic_target: self
                .mic
                .as_ref()
                .map_or(1, |m| voice_fill(m.stream.opened(), &opened)),
            music_target: music_fill(self.music.opened(), &opened),
            ambient_targets: std::array::from_fn(|i| {
                self.ambient[i].as_ref().map_or(1, |a| a.fill(&opened))
            }),
            gap_frames: gap as usize,
            fade_in_frames,
        });
        self.shared.playing.set(1.0);
    }

    /// Opens the microphone again, or another one. On an error there is no voice.
    pub fn reopen_mic(&mut self, id: &str) -> Result<(), AudioError> {
        // An exclusive device must be let go before it can be opened again.
        self.mic = None;
        let devices = list_devices()?;
        check_mic(device(&devices, id)?)?;
        let (mic, mut input) = open_mic(
            id,
            OpenMode::Exclusive,
            EngineEvent::MicLost,
            &mut self.reports,
        )?;
        if let Some(output) = &self.output {
            input.set_target(voice_fill(mic.stream.opened(), output.stream.opened()));
        }
        self.mic = Some(mic);
        self.send(Command::Mic(Box::new(input)));
        Ok(())
    }

    /// Lets go of the microphone. The music goes on.
    pub fn close_mic(&mut self) {
        self.mic = None;
    }

    /// Hears the room through these microphones and no others. One that does not open is left
    /// out; call it again to try again.
    pub fn set_ambient(&mut self, wanted: &[AmbientWish]) {
        let mut leaves = false;
        for (slot, ambient) in self.ambient.iter().enumerate() {
            let Some(ambient) = ambient else { continue };
            let level = wanted.iter().find(|w| w.id == ambient.id).map(|w| w.level);
            leaves |= level.is_none();
            self.shared.ambient_levels[slot].set(level.unwrap_or(0.0));
        }
        if leaves {
            thread::sleep(Duration::from_millis(AMBIENT_FADE_MS));
            for slot in 0..AMBIENT_SLOTS {
                let gone = |a: &Ambient| wanted.iter().all(|w| w.id != a.id);
                if self.ambient[slot].as_ref().is_some_and(gone) {
                    self.ambient[slot] = None;
                    self.send(Command::Ambient(slot, None));
                }
            }
        }
        for wish in wanted {
            if self.ambient.iter().flatten().any(|a| a.id == wish.id) {
                continue;
            }
            let Some(slot) = self.ambient.iter().position(Option::is_none) else {
                return;
            };
            let Ok((ambient, mut input)) = self.open_ambient(&wish.id) else {
                continue;
            };
            if let Some(output) = &self.output {
                input.set_target(ambient.fill(output.stream.opened()));
            }
            self.shared.ambient_levels[slot].set(wish.level);
            self.ambient[slot] = Some(ambient);
            self.send(Command::Ambient(slot, Some(Box::new(input))));
        }
    }

    fn open_ambient(&mut self, id: &str) -> Result<(Ambient, Input), AudioError> {
        let (from, input) = if id == PHONE_ID {
            let (producer, input) = input(1);
            (Room::Phone(PhoneLink::open(producer)?), input)
        } else {
            check_mic(device(&list_devices()?, id)?)?;
            // Shared, so that calls can use the same microphone at the same time.
            let mode = OpenMode::SharedLowLatency;
            let lost = EngineEvent::AmbientLost;
            let (mic, input) = open_mic(id, mode, lost, &mut self.reports)?;
            (Room::Microphone(mic), input)
        };
        let id = id.to_owned();
        Ok((Ambient { id, from }, input))
    }

    /// The microphones through which the room is heard right now.
    pub fn ambient_live(&self) -> Vec<String> {
        self.ambient
            .iter()
            .flatten()
            .filter(|a| match &a.from {
                Room::Microphone(_) => true,
                Room::Phone(link) => link.connected(),
            })
            .map(|a| a.id.clone())
            .collect()
    }

    fn send(&mut self, command: Command) {
        while self.trash.pop().is_ok() {}
        // 32 commands without a single period played in between do not happen.
        let _ = self.commands.push(command);
    }

    /// What happened since the last call. Call it often; it also frees memory.
    pub fn poll(&mut self) -> Vec<EngineEvent> {
        while self.trash.pop().is_ok() {}
        let lost: Vec<_> = self.lost.try_iter().collect();
        let mut events = Vec::new();
        for slot in 0..AMBIENT_SLOTS {
            let broken = self.ambient[slot].as_ref().is_some_and(|a| match &a.from {
                Room::Microphone(mic) => lost.iter().any(|l| l.stream == mic.id),
                Room::Phone(_) => false,
            });
            if broken {
                self.ambient[slot] = None;
                self.send(Command::Ambient(slot, None));
                events.push(EngineEvent::AmbientLost);
            }
        }
        events.extend(in_use(
            lost.into_iter(),
            &[
                self.mic.as_ref().map(|m| m.id),
                self.output.as_ref().map(|o| o.id),
                Some(self.music_id),
            ],
        ));
        if events.contains(&EngineEvent::MicLost) {
            self.mic = None;
        }
        if self.flags.take_howl_ducked() {
            events.push(EngineEvent::HowlDucked);
        }
        if !self.recording_failed
            && let Some(error) = self.recorder.as_ref().and_then(Recorder::error)
        {
            self.recording_failed = true;
            events.push(EngineEvent::RecordingFailed {
                disk_full: error == RecordError::DiskFull,
            });
        }
        events
    }

    pub fn meters(&self) -> Meters {
        self.shared.meters()
    }

    pub fn status(&self) -> EngineStatus {
        let output = self.output.as_ref().map(|o| o.stream.opened());
        let mic = self.mic.as_ref().map(|m| m.stream.opened());
        EngineStatus {
            latency_ms: mic.zip(output).map(|(m, o)| estimate_ms(m, o)),
            slow: output.is_some_and(is_slow) || mic.is_some_and(is_slow),
            underruns: self.shared.underruns.load(Ordering::Relaxed),
        }
    }

    /// Records into a new folder inside `dir` and returns that folder.
    pub fn record_start(&mut self, dir: &Path) -> Result<PathBuf, RecordError> {
        let _ = self.record_stop();
        let (recorder, tap) = Recorder::start(dir)?;
        let folder = recorder.folder().to_owned();
        self.send(Command::Record(Box::new(tap)));
        self.recorder = Some(recorder);
        self.recording_failed = false;
        Ok(folder)
    }

    /// Ends the recording and waits for the disk. `None` when there was none.
    pub fn record_stop(&mut self) -> Option<RecordResult> {
        let recorder = self.recorder.take()?;
        self.send(Command::EndRecord);
        Some(recorder.stop())
    }

    /// Fades out and lets go of every device.
    pub fn stop(mut self) {
        self.close_output();
    }
}

fn open_mic(
    id: &str,
    mode: OpenMode,
    when_lost: EngineEvent,
    reports: &mut Reports,
) -> Result<(Mic, Input), AudioError> {
    let (producer, mut input) = input(1);
    let (stream_id, lost) = reports.stream(when_lost);
    let stream = open_capture(id, mode, Box::new(MicSink::new(producer)), lost)?;
    input.rate = stream.opened().format.rate;
    let mic = Mic {
        stream,
        id: stream_id,
    };
    Ok((mic, input))
}

/// Two soft notes, to find out whether a device is the wanted one.
struct Chime {
    frame: usize,
}

const CHIME_FRAMES: usize = SAMPLE_RATE as usize * 6 / 10;

impl RenderSource for Chime {
    fn fill(&mut self, stereo: &mut [f32]) {
        for out in stereo.as_chunks_mut::<2>().0 {
            let half = CHIME_FRAMES / 2;
            let x = if self.frame < CHIME_FRAMES {
                let t = (self.frame % half) as f32 / SAMPLE_RATE as f32;
                let hz = if self.frame < half { 660.0 } else { 880.0 };
                // Quick rise, slow fall.
                let shape = (t * 200.0).min(1.0) * (-t * 14.0).exp();
                (t * hz * std::f32::consts::TAU).sin() * shape * 0.1
            } else {
                0.0
            };
            *out = [x; 2];
            self.frame += 1;
        }
    }
}

/// Plays a short sound, always shared so that other apps are not interrupted.
pub fn play_test_sound(output_id: &str) -> Result<(), AudioError> {
    let devices = list_devices()?;
    check_output(device(&devices, output_id)?)?;
    let stream = open_render(
        output_id,
        OpenMode::SharedLowLatency,
        Box::new(Chime { frame: 0 }),
        Box::new(|_| {}),
    )?;
    thread::sleep(Duration::from_millis(750));
    stream.stop();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{SampleKind, StreamFormat};

    fn info(name: &str, direction: Direction, kind: DeviceKind) -> DeviceInfo {
        DeviceInfo {
            id: name.to_owned(),
            name: name.to_owned(),
            direction,
            kind,
            is_default: false,
            shared_min_ms: 10.0,
            exclusive_min_ms: 3.0,
        }
    }

    #[test]
    fn forbidden_devices() {
        use DeviceKind::*;
        let output = |kind| check_output(&info("x", Direction::Render, kind));
        assert_eq!(output(CableInput), Err(AudioError::Forbidden(CableInput)));
        assert_eq!(output(FxSound), Err(AudioError::Forbidden(FxSound)));
        assert_eq!(output(OwnSpeaker), Err(AudioError::Forbidden(OwnSpeaker)));
        assert_eq!(output(Normal), Ok(()));
        assert_eq!(output(Bluetooth), Ok(()));
        let mic = |kind| check_mic(&info("x", Direction::Capture, kind));
        assert_eq!(mic(CableOutput), Err(AudioError::Forbidden(CableOutput)));
        assert_eq!(mic(Normal), Ok(()));
        // The two lists must not be mixed up either.
        assert!(check_mic(&info("x", Direction::Render, Normal)).is_err());
        assert!(check_output(&info("x", Direction::Capture, Normal)).is_err());
    }

    #[test]
    fn the_usual_cable_wins_over_the_one_with_16_channels() {
        let devices = [
            info("CABLE In 16 Ch", Direction::Render, DeviceKind::CableInput),
            info("CABLE In 16ch", Direction::Render, DeviceKind::CableInput),
            info("CABLE Input", Direction::Render, DeviceKind::CableInput),
            info("CABLE Output", Direction::Capture, DeviceKind::CableOutput),
        ];
        assert_eq!(
            find_source(&devices),
            Some(MusicSource {
                speaker_id: "CABLE Input".to_owned(),
                capture: MusicCapture::Device("CABLE Output".to_owned()),
            })
        );
        assert_eq!(find_source(&devices[..3]), None);
    }

    #[test]
    fn the_own_speaker_wins_over_the_cable() {
        let devices = [
            info("CABLE Input", Direction::Render, DeviceKind::CableInput),
            info("CABLE Output", Direction::Capture, DeviceKind::CableOutput),
            info("Loa của tôi", Direction::Render, DeviceKind::OwnSpeaker),
        ];
        let own = Some(MusicSource {
            speaker_id: "Loa của tôi".to_owned(),
            capture: MusicCapture::Loopback,
        });
        assert_eq!(find_source(&devices), own);
        assert_eq!(find_source(&devices[2..]), own);
        assert_eq!(find_source(&[]), None);
    }

    #[test]
    fn a_second_cable_is_left_alone() {
        let devices = [
            info(
                "CABLE-A Input (VB-Audio Cable A)",
                Direction::Render,
                DeviceKind::CableInput,
            ),
            info(
                "DeckStudio Microphone (VB-Audio Cable A)",
                Direction::Capture,
                DeviceKind::CableOutput,
            ),
            info(
                "SoundStudio (VB-Audio Virtual Cable)",
                Direction::Render,
                DeviceKind::CableInput,
            ),
            info(
                "SoundStudio (không phải micro) (VB-Audio Virtual Cable)",
                Direction::Capture,
                DeviceKind::CableOutput,
            ),
        ];
        let usual = find_source(&devices).unwrap();
        assert_eq!(usual.speaker_id, "SoundStudio (VB-Audio Virtual Cable)");
        let end = "SoundStudio (không phải micro) (VB-Audio Virtual Cable)".to_owned();
        assert_eq!(usual.capture, MusicCapture::Device(end));
        // Better than none.
        assert!(find_source(&devices[..2]).is_some());
    }

    #[test]
    fn a_failure_of_a_replaced_stream_is_ignored() {
        let (sender, lost) = mpsc::channel();
        let mut reports = Reports { sender, next: 0 };
        let (_, old_lost) = reports.stream(EngineEvent::OutputLost);
        let (new, new_lost) = reports.stream(EngineEvent::OutputLost);
        old_lost(AudioError::DeviceGone);
        assert_eq!(in_use(lost.try_iter(), &[None, Some(new)]), []);
        new_lost(AudioError::DeviceGone);
        assert_eq!(
            in_use(lost.try_iter(), &[None, Some(new)]),
            [EngineEvent::OutputLost]
        );
    }

    fn opened(mode: OpenMode, period_frames: u32, latency_ms: f32) -> Opened {
        Opened {
            mode,
            format: StreamFormat {
                rate: 48_000,
                channels: 2,
                kind: SampleKind::F32,
            },
            period_frames,
            latency_ms,
        }
    }

    /// Against the figures in docs/latency.md, plus 1 ms for the limiter.
    #[test]
    fn estimate_is_close_to_what_was_measured() {
        let mic = opened(OpenMode::Exclusive, 144, 3.0);
        let onboard = opened(OpenMode::SharedLowLatency, 128, 7.7);
        let razer = opened(OpenMode::Exclusive, 144, 6.0);
        assert!((estimate_ms(&mic, &onboard) - 21.8).abs() < 1.0);
        assert!((estimate_ms(&mic, &razer) - 17.2).abs() < 1.5);
    }

    #[test]
    fn slow_only_when_shared_with_a_long_period() {
        assert!(is_slow(&opened(OpenMode::SharedLowLatency, 480, 20.0)));
        assert!(!is_slow(&opened(OpenMode::SharedLowLatency, 128, 7.7)));
        assert!(!is_slow(&opened(OpenMode::Exclusive, 480, 20.0)));
    }

    #[test]
    fn music_waits_no_longer_than_allowed() {
        let cable = opened(OpenMode::SharedLowLatency, 480, 10.0);
        let output = opened(OpenMode::SharedLowLatency, 480, 20.0);
        let queued = music_fill(&cable, &output) as f32 / 48.0;
        assert!(cable.latency_ms + queued + output.latency_ms <= 70.0);
    }

    /// How often a buffer of `target` frames runs dry in ten minutes, between a device that
    /// records and one that plays, whose clocks differ and whose threads wake up late at times.
    fn runs_dry(target: usize, from_period: u32, to_period: u32, late_ms: f64) -> usize {
        use sound_dsp::drift::{DriftResampler, FrameSource, PullStatus};
        struct Queue(usize);
        impl FrameSource for Queue {
            fn available(&self) -> usize {
                self.0
            }
            fn pop(&mut self, frame: &mut [f32]) -> bool {
                frame.fill(0.0);
                let any = self.0 > 0;
                self.0 = self.0.saturating_sub(1);
                any
            }
        }
        let mut seed = 1_u32;
        let mut late = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // Mostly on time, now and then very late.
            (f64::from(seed >> 8) / f64::from(1 << 24)).powi(8) * late_ms / 1000.0
        };
        let from_step = f64::from(from_period) / 48_000.0 * 1.0001;
        let to_step = f64::from(to_period) / 48_000.0;
        let (mut arrived, mut arrival) = (1_u32, from_step);
        let mut resampler = DriftResampler::new(2, 1.0, target);
        let mut queue = Queue(0);
        let mut out = vec![0.0; to_period as usize * 2];
        let mut dry = 0;
        for k in 1..(600.0 / to_step) as u32 {
            let now = f64::from(k) * to_step + late();
            while arrival <= now {
                queue.0 += from_period as usize;
                arrived += 1;
                arrival = f64::from(arrived) * from_step + late();
            }
            if resampler.pull(&mut queue, &mut out) == PullStatus::Underrun && k > 100 {
                dry += 1;
            }
        }
        dry
    }

    #[test]
    fn music_does_not_run_dry_between_two_slow_devices() {
        for to_period in [128, 144, 480] {
            let cable = opened(OpenMode::SharedLowLatency, 480, 10.0);
            let output = opened(OpenMode::SharedLowLatency, to_period, 20.0);
            let dry = runs_dry(music_fill(&cable, &output), 480, to_period, 8.0);
            assert_eq!(dry, 0, "with a period of {to_period} frames");
        }
    }

    #[test]
    fn voice_does_not_run_dry_on_a_slow_output() {
        let mic = opened(OpenMode::Exclusive, 144, 3.0);
        for to_period in [128, 144, 480] {
            let output = opened(OpenMode::SharedLowLatency, to_period, 20.0);
            let dry = runs_dry(voice_fill(&mic, &output), 144, to_period, 1.0);
            assert_eq!(dry, 0, "with a period of {to_period} frames");
        }
    }
}
