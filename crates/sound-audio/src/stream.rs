//! Capture and render streams. Each runs on a thread of its own, woken by the device.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use sound_dsp::SAMPLE_RATE;
use sound_dsp::drift::{DriftResampler, FrameSource};
use wasapi::{
    AudioClient, AudioClientProperties, Device, DeviceEnumerator, Handle, StreamMode, StreamOption,
    TimingMode, WasapiError, WaveFormat, calculate_period_100ns,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
};
use windows::core::w;

use crate::devices::{AudioError, ComGuard, Direction, OpenMode, SHARED_PERIOD_LIMIT_MS};
use crate::format::{StreamFormat, decode_to_f32, encode_from_f32, exclusive_candidates};

/// The most frames a `RenderSource` is asked for at once, so it can size its buffers up front.
/// A longer device period is filled with several calls.
pub const MAX_FILL_FRAMES: usize = 1024;

/// How much is made at a time for devices that do not run at 48 kHz.
const RESAMPLE_BLOCK: usize = 64;
/// What the resampler sees as waiting. Its source makes frames on demand, so the level never
/// moves and the resampler never corrects for drift.
const ON_DEMAND_FILL: usize = 4;

/// A device that has sent no event for this long is treated as gone.
const DEVICE_TIMEOUT_MS: u32 = 1000;
/// How often a waiting thread looks whether it should stop.
const WAIT_SLICE_MS: u32 = 100;

/// How a stream was really opened, which can differ from what was asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opened {
    pub mode: OpenMode,
    pub format: StreamFormat,
    pub period_frames: u32,
    /// An estimate from the buffer sizes. The hardware adds a little that Windows does not tell.
    pub latency_ms: f32,
}

/// Gets what a microphone or cable recorded.
pub trait CaptureSink: Send {
    /// Called on the capture thread, in the device's own rate and channels. Must not block.
    fn on_frames(&mut self, interleaved: &[f32], fmt: &StreamFormat);
}

/// Makes what a device plays.
pub trait RenderSource: Send {
    /// Called on the render thread, always for 48 kHz stereo and at most `MAX_FILL_FRAMES`
    /// frames, whatever the device uses. Must not block.
    fn fill(&mut self, stereo: &mut [f32]);
}

/// Called once, from the stream's thread, when a running stream breaks. The device is already
/// released by then.
pub type ErrorCallback = Box<dyn Fn(AudioError) + Send + Sync>;

/// A running stream. Dropping it stops it as well.
pub struct StreamHandle {
    opened: Opened,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    /// Another stream that has to run as long as this one.
    _with: Option<Box<StreamHandle>>,
}

impl StreamHandle {
    pub fn opened(&self) -> &Opened {
        &self.opened
    }

    /// Stops the stream and waits until the device is released.
    pub fn stop(self) {}
}

impl Drop for StreamHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            let _ = worker.join();
        }
    }
}

/// Starts recording. An exclusive stream that cannot be had becomes a shared one.
pub fn open_capture(
    id: &str,
    prefer: OpenMode,
    sink: Box<dyn CaptureSink>,
    on_error: ErrorCallback,
) -> Result<StreamHandle, AudioError> {
    spawn(
        Direction::Capture,
        opener(id, Direction::Capture, prefer),
        on_error,
        move |stream, stop| record(stream, stop, sink),
    )
}

/// Starts recording what other programs play on the speaker `id`.
pub fn open_loopback(
    id: &str,
    sink: Box<dyn CaptureSink>,
    on_error: ErrorCallback,
) -> Result<StreamHandle, AudioError> {
    // Either stream can break, but only the first one is told.
    let told = Arc::new(AtomicBool::new(false));
    let on_error = Arc::new(on_error);
    let once = || -> ErrorCallback {
        let (told, on_error) = (Arc::clone(&told), Arc::clone(&on_error));
        Box::new(move |e| {
            if !told.swap(true, Ordering::Relaxed) {
                on_error(e);
            }
        })
    };
    // Windows records nothing while nobody plays, and that would look like a device that is gone.
    let silence = open_render(id, OpenMode::SharedLowLatency, Box::new(Silence), once())?;
    let speaker = id.to_owned();
    let mut stream = spawn(
        Direction::Capture,
        move || {
            let device = DeviceEnumerator::new()?.get_device(&speaker)?;
            // Recording from a speaker is what makes it a loopback. The interface for short
            // periods cannot do it.
            open_usual(&device, Direction::Capture)
        },
        once(),
        move |stream, stop| record(stream, stop, sink),
    )?;
    stream._with = Some(Box::new(silence));
    Ok(stream)
}

struct Silence;

impl RenderSource for Silence {
    fn fill(&mut self, stereo: &mut [f32]) {
        stereo.fill(0.0);
    }
}

fn record(
    mut stream: Running,
    stop: &AtomicBool,
    mut sink: Box<dyn CaptureSink>,
) -> Result<(), AudioError> {
    let format = stream.opened.format;
    let port = stream.client.get_audiocaptureclient()?;
    let shared = stream.opened.mode == OpenMode::SharedLowLatency;
    let Buffers {
        mut samples,
        mut bytes,
        ..
    } = std::mem::take(&mut stream.buffers);
    let event = &stream.event;
    pump(
        stop,
        |ms| event.wait_for_event(ms).is_ok(),
        || {
            loop {
                let (frames, _) = port.read_from_device(&mut bytes)?;
                if frames == 0 {
                    return Ok(());
                }
                let used = frames as usize * format.frame_bytes();
                let count = decode_to_f32(&format, &bytes[..used], &mut samples);
                sink.on_frames(&samples[..count], &format);
                // An exclusive device hands over exactly one buffer per event.
                if !shared {
                    return Ok(());
                }
            }
        },
    )
}

/// Starts playing. An exclusive stream that cannot be had becomes a shared one.
pub fn open_render(
    id: &str,
    prefer: OpenMode,
    source: Box<dyn RenderSource>,
    on_error: ErrorCallback,
) -> Result<StreamHandle, AudioError> {
    spawn(
        Direction::Render,
        opener(id, Direction::Render, prefer),
        on_error,
        move |mut stream, stop| {
            let port = stream.client.get_audiorenderclient()?;
            let buffers = std::mem::take(&mut stream.buffers);
            let mut adapter = RenderAdapter::new(source, stream.opened.format, buffers);
            let (client, event, queue) = (&stream.client, &stream.event, stream.queue_frames);
            let shared = stream.opened.mode == OpenMode::SharedLowLatency;
            pump(
                stop,
                |ms| event.wait_for_event(ms).is_ok(),
                || {
                    // An exclusive device swaps whole buffers. A shared one is only kept topped up:
                    // filling all of its buffer would add delay for nothing.
                    let frames = if shared {
                        queue.saturating_sub(client.get_current_padding()?)
                    } else {
                        queue
                    };
                    Ok(port.write_to_device(adapter.render(frames as usize), None)?)
                },
            )
        },
    )
}

/// Runs `work` on a new audio thread once the device is running there.
fn spawn(
    direction: Direction,
    open: impl FnOnce() -> Result<Running, AudioError> + Send + 'static,
    on_error: ErrorCallback,
    work: impl FnOnce(Running, &AtomicBool) -> Result<(), AudioError> + Send + 'static,
) -> Result<StreamHandle, AudioError> {
    let stop = Arc::new(AtomicBool::new(false));
    let should_stop = Arc::clone(&stop);
    let (report, reported) = mpsc::channel();
    let worker = thread::Builder::new()
        .name(format!("audio-{direction:?}"))
        .spawn(move || {
            let _com = ComGuard::new();
            let _priority = ProAudio::new();
            let result = match open() {
                Ok(stream) => {
                    let _ = report.send(Ok(stream.opened));
                    work(stream, &should_stop)
                }
                Err(e) => {
                    let _ = report.send(Err(e));
                    return;
                }
            };
            if let Err(e) = result {
                on_error(e);
            }
        })
        .map_err(|e| AudioError::Windows(e.to_string()))?;
    let opened = reported
        .recv()
        .unwrap_or_else(|_| Err(AudioError::Windows("the audio thread died".to_owned())))?;
    Ok(StreamHandle {
        opened,
        stop,
        worker: Some(worker),
        _with: None,
    })
}

/// Calls `step` after every successful `wait`, until told to stop or something fails.
/// `wait` gets a time limit in milliseconds and returns whether the device woke it.
fn pump(
    stop: &AtomicBool,
    mut wait: impl FnMut(u32) -> bool,
    mut step: impl FnMut() -> Result<(), AudioError>,
) -> Result<(), AudioError> {
    let mut idle_ms = 0;
    while !stop.load(Ordering::Relaxed) {
        if wait(WAIT_SLICE_MS) {
            idle_ms = 0;
            step()?;
        } else {
            idle_ms += WAIT_SLICE_MS;
            if idle_ms >= DEVICE_TIMEOUT_MS {
                return Err(AudioError::DeviceGone);
            }
        }
    }
    Ok(())
}

/// Asks Windows to run this thread ahead of ordinary work.
struct ProAudio(Option<HANDLE>);

impl ProAudio {
    fn new() -> Self {
        let mut task = 0;
        // SAFETY: the name is a constant string and `task` outlives the call. Without the
        // priority the stream still runs, only with less margin.
        Self(unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) }.ok())
    }
}

impl Drop for ProAudio {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            // SAFETY: the handle came from `new` on this same thread and is given back once.
            let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
        }
    }
}

/// An open device with everything allocated and the clock running.
struct Running {
    client: AudioClient,
    event: Handle,
    opened: Opened,
    /// Frames kept waiting in a render device.
    queue_frames: u32,
    buffers: Buffers,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.client.stop_stream();
    }
}

fn opener(
    id: &str,
    direction: Direction,
    prefer: OpenMode,
) -> impl FnOnce() -> Result<Running, AudioError> + Send + 'static {
    let id = id.to_owned();
    move || open(&id, direction, prefer)
}

fn open(id: &str, direction: Direction, prefer: OpenMode) -> Result<Running, AudioError> {
    let device = DeviceEnumerator::new()?.get_device(id)?;
    if prefer == OpenMode::Exclusive
        && let Ok(stream) = open_exclusive(&device, direction)
    {
        return Ok(stream);
    }
    open_shared(&device, direction)
}

fn open_exclusive(device: &Device, direction: Direction) -> Result<Running, AudioError> {
    let mut failure = AudioError::FormatUnsupported;
    let probe = device.get_iaudioclient()?;
    for format in exclusive_candidates() {
        let Ok(wave) = probe.is_supported_exclusive_with_quirks(&format.to_wave()) else {
            continue;
        };
        // Some drivers accept a format here and refuse it when it is used, so keep looking.
        match init_exclusive(device, direction, &wave).and_then(|client| {
            let period = client.get_buffer_size()?;
            start(client, direction, OpenMode::Exclusive, format, period)
        }) {
            Ok(stream) => return Ok(stream),
            Err(AudioError::FormatUnsupported) => {}
            Err(e) => {
                failure = e;
                break;
            }
        }
    }
    Err(failure)
}

/// Opens with the shortest period the device allows.
fn init_exclusive(
    device: &Device,
    direction: Direction,
    wave: &WaveFormat,
) -> Result<AudioClient, AudioError> {
    let mut client = device.get_iaudioclient()?;
    let period_hns = client.calculate_aligned_period_near(0, None, wave)?;
    let mode = StreamMode::EventsExclusive { period_hns };
    match client.initialize_client(wave, direction.into(), mode, None) {
        Err(WasapiError::Windows(e)) if e.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED => {
            // The refused client knows the nearest size that would work, and a new one has to
            // be made to use it.
            let frames = client.get_buffer_size()?;
            let period_hns =
                calculate_period_100ns(i64::from(frames), i64::from(wave.get_samplespersec()));
            client = device.get_iaudioclient()?;
            let mode = StreamMode::EventsExclusive { period_hns };
            client.initialize_client(wave, direction.into(), mode, None)?;
        }
        result => result?,
    }
    Ok(client)
}

fn open_shared(device: &Device, direction: Direction) -> Result<Running, AudioError> {
    let probe = device.get_iaudioclient()?;
    let wave = probe.get_mixformat()?;
    let format = StreamFormat::from_wave(&wave)?;
    let shortest = probe.get_shared_mode_engine_period(&wave).map(|p| p.min);
    // Another app can have fixed the period; then only that one is accepted.
    let current = probe
        .get_current_shared_mode_engine_period()
        .map(|(_, period)| period);
    for period in [shortest, current].into_iter().flatten() {
        let mut client = device.get_iaudioclient()?;
        // A long period goes with drivers whose own effects add even more delay. Not every
        // device can skip them, and then the usual stream has to do.
        if direction == Direction::Render
            && period as f32 * 1000.0 / format.rate as f32 > SHARED_PERIOD_LIMIT_MS
        {
            let raw = AudioClientProperties::new().set_option(StreamOption::Raw);
            let _ = client.set_properties(raw);
        }
        if client
            .initialize_shared_audio_stream(&wave, TimingMode::Events, period)
            .is_ok()
        {
            return start(
                client,
                direction,
                OpenMode::SharedLowLatency,
                format,
                period,
            );
        }
    }
    // Devices without the low-latency interface still open the old way.
    open_usual(device, direction)
}

/// Opens a shared stream with the period Windows uses by itself.
fn open_usual(device: &Device, direction: Direction) -> Result<Running, AudioError> {
    let mut client = device.get_iaudioclient()?;
    let wave = client.get_mixformat()?;
    let format = StreamFormat::from_wave(&wave)?;
    let (usual_hns, _) = client.get_device_period()?;
    let mode = StreamMode::EventsShared {
        autoconvert: false,
        buffer_duration_hns: 0,
    };
    client.initialize_client(&wave, direction.into(), mode, None)?;
    let period = (usual_hns as f64 * f64::from(format.rate) / 1e7).round() as u32;
    start(
        client,
        direction,
        OpenMode::SharedLowLatency,
        format,
        period,
    )
}

/// Allocates the buffers, queues silence in a render device and starts the clock.
fn start(
    client: AudioClient,
    direction: Direction,
    mode: OpenMode,
    format: StreamFormat,
    period_frames: u32,
) -> Result<Running, AudioError> {
    let buffer_frames = client.get_buffer_size()?;
    let queue_frames = match mode {
        OpenMode::Exclusive => buffer_frames,
        OpenMode::SharedLowLatency => shared_queue_frames(period_frames, buffer_frames),
    };
    let buffers = Buffers::new(&format, buffer_frames as usize);
    let event = client.set_get_eventhandle()?;
    if direction == Direction::Render {
        let silence = &buffers.bytes[..queue_frames as usize * format.frame_bytes()];
        client
            .get_audiorenderclient()?
            .write_to_device(silence, None)?;
    }
    client.start_stream()?;
    Ok(Running {
        client,
        event,
        opened: Opened {
            mode,
            format,
            period_frames,
            latency_ms: latency_ms(direction, mode, period_frames, queue_frames, format.rate),
        },
        queue_frames,
        buffers,
    })
}

/// How much to keep waiting in a shared render device. Windows takes one period at a time, and
/// a second one covers a thread that wakes late. With only one, every such moment is a period
/// of silence, heard as crackling.
fn shared_queue_frames(period: u32, buffer: u32) -> u32 {
    (period * 2).min(buffer)
}

/// Recording waits for one period to fill. Playing waits for the queue and then for the period
/// that is being played.
fn latency_ms(direction: Direction, mode: OpenMode, period: u32, queue: u32, rate: u32) -> f32 {
    let frames = match (direction, mode) {
        (Direction::Capture, _) => period,
        (Direction::Render, OpenMode::Exclusive) => period * 2,
        (Direction::Render, OpenMode::SharedLowLatency) => queue + period,
    };
    frames as f32 * 1000.0 / rate as f32
}

/// Memory a stream needs, allocated before the device starts.
#[derive(Default)]
struct Buffers {
    /// App side of a render stream: 48 kHz or resampled, always stereo.
    stereo: Vec<f32>,
    /// Device side, in the device's channels.
    samples: Vec<f32>,
    bytes: Vec<u8>,
}

impl Buffers {
    fn new(format: &StreamFormat, frames: usize) -> Self {
        Self {
            stereo: vec![0.0; frames * 2],
            samples: vec![0.0; frames * usize::from(format.channels)],
            bytes: vec![0; frames * format.frame_bytes()],
        }
    }
}

/// Turns the 48 kHz stereo of a `RenderSource` into what the device takes.
struct RenderAdapter {
    source: OnDemand,
    /// Only for devices that do not run at 48 kHz.
    resampler: Option<DriftResampler>,
    format: StreamFormat,
    buffers: Buffers,
}

impl RenderAdapter {
    fn new(source: Box<dyn RenderSource>, format: StreamFormat, buffers: Buffers) -> Self {
        let resampler = (format.rate != SAMPLE_RATE).then(|| {
            let ratio = f64::from(SAMPLE_RATE) / f64::from(format.rate);
            DriftResampler::new(2, ratio, ON_DEMAND_FILL)
        });
        Self {
            source: OnDemand::new(source),
            resampler,
            format,
            buffers,
        }
    }

    /// The next `frames` frames, ready for the device.
    fn render(&mut self, frames: usize) -> &[u8] {
        let channels = usize::from(self.format.channels);
        let stereo = &mut self.buffers.stereo[..frames * 2];
        let samples = &mut self.buffers.samples[..frames * channels];
        let bytes = &mut self.buffers.bytes[..frames * self.format.frame_bytes()];

        if let Some(resampler) = &mut self.resampler {
            resampler.pull(&mut self.source, stereo);
        } else {
            for part in stereo.chunks_mut(MAX_FILL_FRAMES * 2) {
                self.source.source.fill(part);
            }
        }
        for (to, from) in samples
            .chunks_exact_mut(channels)
            .zip(stereo.as_chunks::<2>().0)
        {
            if let [mono] = to {
                *mono = (from[0] + from[1]) * 0.5;
            } else {
                to[..2].copy_from_slice(from);
                to[2..].fill(0.0);
            }
        }
        encode_from_f32(&self.format, samples, bytes);
        bytes
    }
}

/// Feeds a resampler from a `RenderSource`, a small block at a time.
struct OnDemand {
    source: Box<dyn RenderSource>,
    block: [f32; RESAMPLE_BLOCK * 2],
    read: usize,
}

impl OnDemand {
    fn new(source: Box<dyn RenderSource>) -> Self {
        let block = [0.0; RESAMPLE_BLOCK * 2];
        Self {
            source,
            read: block.len(),
            block,
        }
    }
}

impl FrameSource for OnDemand {
    fn available(&self) -> usize {
        ON_DEMAND_FILL
    }

    fn pop(&mut self, frame: &mut [f32]) -> bool {
        if self.read == self.block.len() {
            self.source.fill(&mut self.block);
            self.read = 0;
        }
        frame.copy_from_slice(&self.block[self.read..self.read + 2]);
        self.read += 2;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{Direction, list_devices};
    use crate::format::{SampleKind, decode_to_f32};
    use std::f64::consts::TAU;
    use std::sync::Mutex;

    /// A sine on the left, the same at half the level on the right.
    struct Sine {
        frame: u64,
        longest: Arc<Mutex<usize>>,
    }

    impl RenderSource for Sine {
        fn fill(&mut self, stereo: &mut [f32]) {
            let mut longest = self.longest.lock().unwrap();
            *longest = longest.max(stereo.len() / 2);
            for frame in stereo.as_chunks_mut::<2>().0 {
                let x = (self.frame as f64 * 1000.0 / 48_000.0 * TAU).sin() as f32;
                frame.copy_from_slice(&[0.5 * x, 0.25 * x]);
                self.frame += 1;
            }
        }
    }

    /// Two seconds of `Sine` as a device with this format would get them, and the longest
    /// request the source saw.
    fn play(rate: u32, channels: u16, period: usize) -> (Vec<f32>, usize) {
        let format = StreamFormat {
            rate,
            channels,
            kind: SampleKind::F32,
        };
        let longest = Arc::default();
        let source = Sine {
            frame: 0,
            longest: Arc::clone(&longest),
        };
        let buffers = Buffers::new(&format, period);
        let mut adapter = RenderAdapter::new(Box::new(source), format, buffers);
        let mut heard = Vec::new();
        let mut block = vec![0.0; period * usize::from(channels)];
        for _ in 0..2 * rate as usize / period {
            assert_eq!(
                decode_to_f32(&format, adapter.render(period), &mut block),
                block.len()
            );
            heard.extend_from_slice(&block);
        }
        let longest = *longest.lock().unwrap();
        (heard, longest)
    }

    fn peak(samples: impl Iterator<Item = f32>) -> f32 {
        samples.fold(0.0, |a, x| a.max(x.abs()))
    }

    #[test]
    fn render_adapter_44100() {
        let (heard, _) = play(44_100, 1, 441);
        let crossings: Vec<usize> = (1..heard.len())
            .filter(|&i| heard[i - 1] < 0.0 && heard[i] >= 0.0)
            .collect();
        let span = (crossings[crossings.len() - 1] - crossings[0]) as f64 / 44_100.0;
        let freq = (crossings.len() - 1) as f64 / span;
        assert!((freq - 1000.0).abs() <= 1.0, "{freq} Hz");
        // Mono carries the average of both sides.
        assert!((peak(heard.into_iter()) - 0.375).abs() < 0.005);
    }

    #[test]
    fn render_adapter_leaves_48000_stereo_alone() {
        let (heard, _) = play(48_000, 2, 128);
        let mut expected = vec![0.0; heard.len()];
        Sine {
            frame: 0,
            longest: Arc::default(),
        }
        .fill(&mut expected);
        assert_eq!(heard, expected);
    }

    #[test]
    fn extra_channels_stay_silent() {
        let (heard, _) = play(48_000, 6, 480);
        let channel = |c: usize| peak(heard.iter().skip(c).step_by(6).copied());
        assert!((channel(0) - 0.5).abs() < 0.001);
        assert!((channel(1) - 0.25).abs() < 0.001);
        assert!((2..6).all(|c| channel(c) == 0.0));
    }

    #[test]
    fn source_is_never_asked_for_more_than_promised() {
        assert_eq!(play(48_000, 2, 4800).1, MAX_FILL_FRAMES);
        assert!(play(44_100, 2, 4800).1 <= MAX_FILL_FRAMES);
    }

    #[test]
    fn a_silent_device_counts_as_gone_after_a_second() {
        let mut waited = 0;
        let result = pump(
            &AtomicBool::new(false),
            |ms| {
                waited += ms;
                false
            },
            || panic!("no data arrived"),
        );
        assert_eq!(result, Err(AudioError::DeviceGone));
        assert_eq!(waited, 1000);
    }

    #[test]
    fn short_gaps_are_forgiven() {
        let (stop, mut waits, mut steps) = (AtomicBool::new(false), 0, 0);
        // Nine waits in vain, then data, over and over.
        let result = pump(
            &stop,
            |_| {
                waits += 1;
                waits % 10 == 0
            },
            || {
                steps += 1;
                stop.store(steps == 5, Ordering::Relaxed);
                Ok(())
            },
        );
        assert_eq!((result, steps), (Ok(()), 5));
    }

    #[test]
    fn a_failing_step_ends_the_stream() {
        let mut steps = 0;
        let result = pump(
            &AtomicBool::new(false),
            |_| true,
            || {
                steps += 1;
                Err(AudioError::DeviceGone)
            },
        );
        assert_eq!((result, steps), (Err(AudioError::DeviceGone), 1));
    }

    #[test]
    fn shared_queue_always_has_a_period_to_spare() {
        assert_eq!(shared_queue_frames(128, 1056), 256);
        assert_eq!(shared_queue_frames(480, 1056), 960);
        assert_eq!(shared_queue_frames(480, 300), 300);
    }

    #[test]
    fn latency_estimate() {
        let ms = |direction, mode| latency_ms(direction, mode, 480, 480, 48_000);
        assert_eq!(ms(Direction::Capture, OpenMode::Exclusive), 10.0);
        assert_eq!(ms(Direction::Capture, OpenMode::SharedLowLatency), 10.0);
        assert_eq!(ms(Direction::Render, OpenMode::Exclusive), 20.0);
        assert_eq!(ms(Direction::Render, OpenMode::SharedLowLatency), 20.0);
        let onboard = latency_ms(
            Direction::Render,
            OpenMode::SharedLowLatency,
            128,
            240,
            48_000,
        );
        assert!((onboard - 7.67).abs() < 0.01);
    }

    #[test]
    fn unknown_device_is_an_error_and_not_a_callback() {
        struct Nothing;
        impl RenderSource for Nothing {
            fn fill(&mut self, _: &mut [f32]) {}
        }
        let result = open_render(
            "no such device",
            OpenMode::SharedLowLatency,
            Box::new(Nothing),
            Box::new(|e| panic!("{e}")),
        );
        assert!(result.is_err());
    }

    struct Silence;
    impl RenderSource for Silence {
        fn fill(&mut self, stereo: &mut [f32]) {
            stereo.fill(0.0);
        }
    }
    impl CaptureSink for Silence {
        fn on_frames(&mut self, _: &[f32], _: &StreamFormat) {}
    }

    #[test]
    #[ignore = "needs audio hardware"]
    fn opens_every_device_for_a_second() {
        for device in list_devices().unwrap() {
            for prefer in [OpenMode::SharedLowLatency, OpenMode::Exclusive] {
                let on_error: ErrorCallback = Box::new(|e| panic!("{e}"));
                let stream = match device.direction {
                    Direction::Capture => {
                        open_capture(&device.id, prefer, Box::new(Silence), on_error)
                    }
                    Direction::Render => {
                        open_render(&device.id, prefer, Box::new(Silence), on_error)
                    }
                };
                match stream {
                    Ok(stream) => {
                        std::thread::sleep(std::time::Duration::from_secs(1));
                        println!("{} {prefer:?}: {:?}", device.name, stream.opened());
                        stream.stop();
                    }
                    Err(e) => println!("{} {prefer:?}: {e}", device.name),
                }
            }
        }
    }
}
