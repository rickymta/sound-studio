//! Measures the real delay from microphone to speaker, without the rest of the app.

use std::f32::consts::TAU;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rtrb::{Consumer, Producer, RingBuffer};
use sound_audio::devices::{
    AudioError, DeviceInfo, DeviceKind, Direction, OpenMode, choose_output_mode, has_16_channels,
    list_devices,
};
use sound_audio::format::StreamFormat;
use sound_audio::stream::{
    CaptureSink, ErrorCallback, MAX_FILL_FRAMES, Opened, RenderSource, StreamHandle, open_capture,
    open_loopback, open_render,
};
use sound_dsp::SAMPLE_RATE;
use sound_dsp::drift::{DriftResampler, FrameSource, PullStatus};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::System::Com::CLSCTX_ALL;

const USAGE: &str = "\
latency-probe list
latency-probe measure --mic <name> --out <name> [--shared]
latency-probe pass --mic <name> --out <name> [--shared] [--music] [--seconds <n>] [--gain <dB>]
latency-probe cable-volume
latency-probe loopback [--seconds <n>]

<name> is any part of a device's name, or its id from `list`.
measure       plays 20 clicks and finds them in the microphone; put it next to the speaker
pass          sends the microphone to the output, with --music also the sound from the cable
cable-volume  checks whether VB-CABLE applies the volume of CABLE Input to the sound
loopback      plays into the speaker of SoundStudio, or else into CABLE Input, and records it; for
              the cable CABLE Output is recorded beside it
--shared      never take the output for this program alone
--gain        level of the voice, -12 dB unless given; louder can make the speaker howl";

const CLICKS: usize = 20;
/// Time for the streams to settle before the first click.
const LEAD_IN: usize = 72_000;
/// Frames between clicks, and so the longest delay that can be found. Not a multiple of any
/// device period, so the clicks fall at different points of it.
const INTERVAL: usize = 24_007;
const CLICK_FRAMES: usize = 256;
const CLICK_LEVEL: f32 = 0.25;
const TONE_HZ: f32 = 1000.0;
const TONE_LEVEL: f32 = 0.1;
const MUSIC_BUFFER_MS: u32 = 20;

type Failure = Box<dyn std::error::Error>;

#[derive(Debug, PartialEq)]
enum Command {
    List,
    Measure(Route),
    Pass {
        route: Route,
        music: bool,
        seconds: Option<u64>,
        gain_db: f32,
    },
    CableVolume,
    Loopback {
        seconds: u64,
    },
}

#[derive(Debug, PartialEq)]
struct Route {
    mic: String,
    out: String,
    shared: bool,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let command = args.next().ok_or("no command given")?;
    let (mut mic, mut out, mut shared) = (None, None, false);
    let (mut music, mut seconds, mut gain_db) = (false, None, -12.0);
    let routed = matches!(command.as_str(), "measure" | "pass");
    let passing = command == "pass";
    let timed = passing || command == "loopback";
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or(format!("{flag} needs a value"));
        let not_a_number = |_| format!("{flag} needs a number");
        match flag.as_str() {
            "--mic" if routed => mic = Some(value()?),
            "--out" if routed => out = Some(value()?),
            "--shared" if routed => shared = true,
            "--music" if passing => music = true,
            "--seconds" if timed => {
                seconds = Some(value()?.parse().map_err(|_| not_a_number(()))?);
            }
            "--gain" if passing => gain_db = value()?.parse().map_err(|_| not_a_number(()))?,
            _ => return Err(format!("{flag} does not belong to {command}")),
        }
    }
    let route = || -> Result<Route, String> {
        Ok(Route {
            mic: mic.ok_or("--mic is missing")?,
            out: out.ok_or("--out is missing")?,
            shared,
        })
    };
    match command.as_str() {
        "list" => Ok(Command::List),
        "cable-volume" => Ok(Command::CableVolume),
        "loopback" => Ok(Command::Loopback {
            seconds: seconds.unwrap_or(30),
        }),
        "measure" => Ok(Command::Measure(route()?)),
        "pass" => Ok(Command::Pass {
            route: route()?,
            music,
            seconds,
            gain_db,
        }),
        _ => Err(format!("unknown command {command}")),
    }
}

/// The one device meant by `wanted`, refusing those that would loop the sound back.
fn select<'a>(
    devices: &'a [DeviceInfo],
    direction: Direction,
    wanted: &str,
) -> Result<&'a DeviceInfo, String> {
    let candidates = || devices.iter().filter(|d| d.direction == direction);
    let part = wanted.to_lowercase();
    let mut found: Vec<_> = candidates()
        .filter(|d| d.id == wanted || d.name == wanted)
        .collect();
    if found.is_empty() {
        found = candidates()
            .filter(|d| d.name.to_lowercase().contains(&part))
            .collect();
    }
    match found[..] {
        [] => Err(format!("no {direction:?} device matches {wanted:?}")),
        [device] if matches!(device.kind, DeviceKind::Normal | DeviceKind::Bluetooth) => Ok(device),
        [device] => Err(format!("{} cannot be used here", device.name)),
        _ => {
            let names: Vec<_> = found
                .iter()
                .map(|d| format!("  {}  {}", d.name, d.id))
                .collect();
            Err(format!(
                "{wanted:?} matches several devices:\n{}",
                names.join("\n")
            ))
        }
    }
}

/// Queues what a device records, as one or two channels.
struct QueueSink {
    producer: Producer<f32>,
    channels: usize,
}

impl CaptureSink for QueueSink {
    fn on_frames(&mut self, interleaved: &[f32], fmt: &StreamFormat) {
        for frame in interleaved.chunks_exact(usize::from(fmt.channels)) {
            let (left, right) = (frame[0], frame[frame.len().min(2) - 1]);
            // Only whole frames, or the channels would swap sides.
            if self.producer.slots() < self.channels {
                return;
            }
            if self.channels == 1 {
                let _ = self.producer.push((left + right) * 0.5);
            } else {
                let _ = self.producer.push(left);
                let _ = self.producer.push(right);
            }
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

#[derive(Default)]
struct Counters {
    /// Frames to keep waiting. Zero until both devices are open, because it depends on both.
    target: AtomicUsize,
    underruns: AtomicU64,
}

/// The render side of a recording device, with the difference in clock speed taken out.
struct Input {
    queue: Queue,
    rate: u32,
    resampler: Option<DriftResampler>,
    flowing: bool,
    counters: Arc<Counters>,
}

/// A queue with room for a second. The rate can be corrected once the device is open.
fn input(channels: usize, rate: u32) -> (Producer<f32>, Input, Arc<Counters>) {
    let (producer, consumer) = RingBuffer::new(SAMPLE_RATE as usize * channels);
    let counters = Arc::new(Counters::default());
    let input = Input {
        queue: Queue { consumer, channels },
        rate,
        resampler: None,
        flowing: false,
        counters: Arc::clone(&counters),
    };
    (producer, input, counters)
}

impl Input {
    fn pull(&mut self, out: &mut [f32]) {
        let target = self.counters.target.load(Ordering::Relaxed);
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
            self.counters.underruns.fetch_add(1, Ordering::Relaxed);
        }
        self.flowing = ok;
    }
}

/// A short rising chirp: easy to tell from noise, and with one sharp point in time.
fn click() -> [f32; CLICK_FRAMES] {
    let rate = SAMPLE_RATE as f32;
    std::array::from_fn(|i| {
        let (t, whole) = (i as f32 / rate, CLICK_FRAMES as f32 / rate);
        let turns = 1000.0 * t + (8000.0 - 1000.0) * t * t / (2.0 * whole);
        let window = 0.5 - 0.5 * (t / whole * TAU).cos();
        (turns * TAU).sin() * window
    })
}

/// Where `click` starts in `signal`, by how alike they are at every position.
fn find_offset(signal: &[f32], click: &[f32]) -> Option<usize> {
    let alike: Vec<f32> = signal
        .windows(click.len())
        .map(|part| {
            part.iter()
                .zip(click)
                .map(|(a, b)| a * b)
                .sum::<f32>()
                .abs()
        })
        .collect();
    let (at, &peak) = alike.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    let energy = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
    let perfect = (energy(&signal[at..at + click.len()]) * energy(click)).sqrt();
    let mut sorted = alike;
    let middle = sorted.len() / 2;
    let typical = *sorted.select_nth_unstable_by(middle, f32::total_cmp).1;
    // Noise alone peaks at about six times its typical value.
    (perfect > 0.0 && peak >= 0.25 * perfect && peak >= 8.0 * typical).then_some(at)
}

fn recording_frames(clicks: usize) -> usize {
    LEAD_IN + clicks * INTERVAL
}

/// Plays clicks and records the microphone on the same count of frames. A sample pulled at some
/// frame would leave through the speaker at that frame, so the distance from a click to its
/// return is the whole way from microphone to speaker, plus the air between them.
struct MeasureSource {
    mic: Input,
    recorder: Producer<f32>,
    click: [f32; CLICK_FRAMES],
    clicks: usize,
    frame: usize,
}

impl MeasureSource {
    fn new(mic: Input, recorder: Producer<f32>, clicks: usize) -> Self {
        Self {
            mic,
            recorder,
            click: click(),
            clicks,
            frame: 0,
        }
    }

    fn sample(&self) -> f32 {
        let Some(since) = self.frame.checked_sub(LEAD_IN) else {
            return 0.0;
        };
        if since / INTERVAL >= self.clicks {
            return 0.0;
        }
        self.click
            .get(since % INTERVAL)
            .map_or(0.0, |x| x * CLICK_LEVEL)
    }
}

impl RenderSource for MeasureSource {
    fn fill(&mut self, stereo: &mut [f32]) {
        let mut mono = [0.0; MAX_FILL_FRAMES];
        let (frames, _) = stereo.as_chunks_mut::<2>();
        let mono = &mut mono[..frames.len()];
        self.mic.pull(mono);
        for (frame, &heard) in frames.iter_mut().zip(mono.iter()) {
            // Full once everything needed is recorded.
            let _ = self.recorder.push(heard);
            *frame = [self.sample(); 2];
            self.frame += 1;
        }
    }
}

/// The delay of every click that was found, in frames.
fn delays(recording: &[f32], clicks: usize) -> Vec<usize> {
    let click = click();
    recording[LEAD_IN..]
        .as_chunks::<INTERVAL>()
        .0
        .iter()
        .take(clicks)
        .filter_map(|part| find_offset(part, &click))
        .collect()
}

/// Sends the microphone, and optionally the music, straight to the output.
struct PassSource {
    mic: Input,
    music: Option<Input>,
    gain: f32,
}

impl RenderSource for PassSource {
    fn fill(&mut self, stereo: &mut [f32]) {
        let mut mono = [0.0; MAX_FILL_FRAMES];
        let mono = &mut mono[..stereo.len() / 2];
        self.mic.pull(mono);
        match &mut self.music {
            Some(music) => music.pull(stereo),
            None => stereo.fill(0.0),
        }
        for (frame, &voice) in stereo.as_chunks_mut::<2>().0.iter_mut().zip(mono.iter()) {
            frame[0] += voice * self.gain;
            frame[1] += voice * self.gain;
        }
    }
}

struct ToneSource {
    phase: f32,
}

impl RenderSource for ToneSource {
    fn fill(&mut self, stereo: &mut [f32]) {
        for frame in stereo.as_chunks_mut::<2>().0 {
            *frame = [(self.phase * TAU).sin() * TONE_LEVEL; 2];
            self.phase = (self.phase + TONE_HZ / SAMPLE_RATE as f32).fract();
        }
    }
}

/// Everything waiting in a queue.
fn take(queue: &mut Consumer<f32>) -> Vec<f32> {
    let mut all = vec![0.0; queue.slots()];
    let _ = queue.pop_entire_slice(&mut all);
    all
}

/// Peak level of the test tone alone.
fn tone_level(signal: &[f32], rate: u32) -> f32 {
    let (mut s, mut c) = (0.0_f64, 0.0_f64);
    for (i, &x) in signal.iter().enumerate() {
        let turns = i as f64 * f64::from(TONE_HZ) / f64::from(rate);
        let (sin, cos) = (turns.fract() * std::f64::consts::TAU).sin_cos();
        s += f64::from(x) * sin;
        c += f64::from(x) * cos;
    }
    (s.hypot(c) * 2.0 / signal.len().max(1) as f64) as f32
}

/// Whether the tone got quieter by about as much as the volume went down (`change_db`).
/// `None` when the numbers allow no answer.
fn applies_volume(full: f32, half: f32, change_db: f32) -> Option<bool> {
    if full < TONE_LEVEL / 100.0 || change_db > -1.0 {
        return None;
    }
    let measured_db = 20.0 * (half.max(1e-6) / full).log10();
    Some(measured_db < change_db / 2.0)
}

fn reporter(errors: &Sender<String>, what: &'static str) -> ErrorCallback {
    let errors = errors.clone();
    Box::new(move |e: AudioError| {
        let _ = errors.send(format!("{what}: {e}"));
    })
}

fn describe(what: &str, device: &DeviceInfo, opened: &Opened) {
    println!(
        "{what}: {}\n  {:?}, {:?}, period {} frames, about {:.1} ms",
        device.name, opened.mode, opened.format, opened.period_frames, opened.latency_ms
    );
}

/// Opens a recording device into a queue.
fn open_input(
    device: &DeviceInfo,
    channels: usize,
    prefer: OpenMode,
    errors: &Sender<String>,
    what: &'static str,
) -> Result<(StreamHandle, Input, Arc<Counters>), AudioError> {
    let (producer, mut input, counters) = input(channels, SAMPLE_RATE);
    let sink = Box::new(QueueSink { producer, channels });
    let stream = open_capture(&device.id, prefer, sink, reporter(errors, what))?;
    describe(what, device, stream.opened());
    input.rate = stream.opened().format.rate;
    Ok((stream, input, counters))
}

/// One period of the recording device and one of the output, in frames of the recording device.
fn target_fill(from: &Opened, to: &Opened) -> usize {
    let played = u64::from(to.period_frames) * u64::from(from.format.rate);
    from.period_frames as usize + played.div_ceil(u64::from(to.format.rate)) as usize
}

fn output_mode(device: &DeviceInfo, shared: bool) -> OpenMode {
    choose_output_mode(device.shared_min_ms, shared)
}

fn list() -> Result<(), Failure> {
    println!(
        "{:<8} {:<12} {:>8} {:>9}  name",
        "", "kind", "shared", "exclusive"
    );
    for d in list_devices()? {
        println!(
            "{:<8} {:<12} {:>5.2} ms {:>6.2} ms  {}{}\n{:>42}{}",
            format!("{:?}", d.direction),
            format!("{:?}", d.kind),
            d.shared_min_ms,
            d.exclusive_min_ms,
            d.name,
            if d.is_default { "  [default]" } else { "" },
            "",
            d.id,
        );
    }
    Ok(())
}

fn measure(route: &Route) -> Result<(), Failure> {
    let devices = list_devices()?;
    let mic = select(&devices, Direction::Capture, &route.mic)?;
    let out = select(&devices, Direction::Render, &route.out)?;
    let (errors, failed) = mpsc::channel();

    let (mic_stream, input, counters) =
        open_input(mic, 1, OpenMode::Exclusive, &errors, "microphone")?;
    let (recorder, mut recording) = RingBuffer::new(recording_frames(CLICKS));
    let source = Box::new(MeasureSource::new(input, recorder, CLICKS));
    let mode = output_mode(out, route.shared);
    let out_stream = open_render(&out.id, mode, source, reporter(&errors, "output"))?;
    describe("output", out, out_stream.opened());
    let target = target_fill(mic_stream.opened(), out_stream.opened());
    counters.target.store(target, Ordering::Relaxed);

    let seconds = recording_frames(CLICKS) as f32 / SAMPLE_RATE as f32;
    println!("playing {CLICKS} clicks, {seconds:.0} s ...");
    let deadline = Instant::now() + Duration::from_secs_f32(seconds + 5.0);
    while recording.slots() < recording_frames(CLICKS) {
        if let Ok(error) = failed.recv_timeout(Duration::from_millis(100)) {
            return Err(error.into());
        }
        if Instant::now() > deadline {
            return Err("the output asks for less sound than it should".into());
        }
    }
    let (mic_opened, out_opened) = (*mic_stream.opened(), *out_stream.opened());
    out_stream.stop();
    mic_stream.stop();

    let mut found = delays(&take(&mut recording), CLICKS);
    found.sort_unstable();
    let underruns = counters.underruns.load(Ordering::Relaxed);
    println!(
        "clicks found: {} of {CLICKS}, underruns: {underruns}",
        found.len()
    );
    if found.len() < CLICKS / 2 {
        return Err("too few clicks were heard; move the microphone closer or turn up".into());
    }
    let ms = |frames: usize| frames as f32 * 1000.0 / SAMPLE_RATE as f32;
    let goal = match out_opened.mode {
        OpenMode::Exclusive => 25,
        OpenMode::SharedLowLatency if output_period_ms(&out_opened) <= 5.0 => 20,
        OpenMode::SharedLowLatency => 35,
    };
    println!(
        "delay: median {:.1} ms, shortest {:.1} ms, longest {:.1} ms (goal: under {goal} ms)",
        ms(found[found.len() / 2]),
        ms(found[0]),
        ms(found[found.len() - 1]),
    );
    let queued = target as f32 * 1000.0 / mic_opened.format.rate as f32;
    let estimate = mic_opened.latency_ms + queued + out_opened.latency_ms;
    println!("expected from buffer sizes: {estimate:.1} ms; each 34 cm of air adds 1 ms");
    Ok(())
}

fn output_period_ms(opened: &Opened) -> f32 {
    opened.period_frames as f32 * 1000.0 / opened.format.rate as f32
}

fn pass(route: &Route, music: bool, seconds: Option<u64>, gain_db: f32) -> Result<(), Failure> {
    let devices = list_devices()?;
    let mic = select(&devices, Direction::Capture, &route.mic)?;
    let out = select(&devices, Direction::Render, &route.out)?;
    let (errors, failed) = mpsc::channel();

    let (mic_stream, mic_input, mic_counters) =
        open_input(mic, 1, OpenMode::Exclusive, &errors, "microphone")?;
    let music = if music {
        let cable = find_cable(&devices, DeviceKind::CableOutput)?;
        let shared = OpenMode::SharedLowLatency;
        Some(open_input(cable, 2, shared, &errors, "music")?)
    } else {
        None
    };
    let (music_stream, music_input, music_counters) = match music {
        Some((stream, input, counters)) => (Some(stream), Some(input), Some(counters)),
        None => (None, None, None),
    };
    let source = Box::new(PassSource {
        mic: mic_input,
        music: music_input,
        gain: 10.0_f32.powf(gain_db / 20.0),
    });
    let mode = output_mode(out, route.shared);
    let out_stream = open_render(&out.id, mode, source, reporter(&errors, "output"))?;
    describe("output", out, out_stream.opened());
    let target = target_fill(mic_stream.opened(), out_stream.opened());
    mic_counters.target.store(target, Ordering::Relaxed);
    if let (Some(stream), Some(counters)) = (&music_stream, &music_counters) {
        let wide = (stream.opened().format.rate * MUSIC_BUFFER_MS / 1000) as usize;
        let target = target_fill(stream.opened(), out_stream.opened()).max(wide);
        counters.target.store(target, Ordering::Relaxed);
    }

    let report = || {
        let count = |c: &Counters| c.underruns.load(Ordering::Relaxed);
        println!(
            "underruns: microphone {}, music {}",
            count(&mic_counters),
            music_counters.as_deref().map_or(0, count)
        );
    };
    let limit = seconds.map(Duration::from_secs);
    if limit.is_none() {
        println!("running, press Enter to stop");
        let errors = errors.clone();
        std::thread::spawn(move || {
            let _ = std::io::stdin().read_line(&mut String::new());
            // An empty message means a wanted stop.
            let _ = errors.send(String::new());
        });
    }
    let result = run_until(limit, &failed, report);
    report();
    result
}

/// Waits for the time to pass, for Enter or for an error, with a report every ten seconds.
fn run_until(
    limit: Option<Duration>,
    failed: &Receiver<String>,
    report: impl Fn(),
) -> Result<(), Failure> {
    const EVERY: Duration = Duration::from_secs(10);
    let begin = Instant::now();
    loop {
        let left = limit.map_or(EVERY, |l| l.saturating_sub(begin.elapsed()));
        match failed.recv_timeout(left.min(EVERY)) {
            Ok(message) if message.is_empty() => return Ok(()),
            Ok(message) => return Err(message.into()),
            Err(RecvTimeoutError::Disconnected) => return Err("the streams ended".into()),
            Err(RecvTimeoutError::Timeout) if left <= EVERY && limit.is_some() => return Ok(()),
            Err(RecvTimeoutError::Timeout) => report(),
        }
    }
}

/// The plain cable. VB-CABLE has a second, 16-channel input that feeds the same output.
fn find_cable(devices: &[DeviceInfo], kind: DeviceKind) -> Result<&DeviceInfo, String> {
    let of_kind = || devices.iter().filter(|d| d.kind == kind);
    of_kind()
        .find(|d| !has_16_channels(&d.name))
        .or_else(|| of_kind().next())
        .ok_or_else(|| format!("no {kind:?} device; is VB-CABLE installed?"))
}

/// Puts the volume of a device back when dropped.
struct VolumeRestore {
    volume: IAudioEndpointVolume,
    level: f32,
    muted: bool,
}

impl VolumeRestore {
    fn new(id: &str) -> Result<Self, Failure> {
        let device = wasapi::DeviceEnumerator::new()?.get_device(id)?;
        // SAFETY: plain calls on live COM objects, on the thread that made them.
        unsafe {
            let volume: IAudioEndpointVolume = device.as_immdevice().Activate(CLSCTX_ALL, None)?;
            Ok(Self {
                level: volume.GetMasterVolumeLevelScalar()?,
                muted: volume.GetMute()?.as_bool(),
                volume,
            })
        }
    }

    /// Sets the volume, 0 to 1, and returns what that is in dB.
    fn set(&self, level: f32) -> windows::core::Result<f32> {
        // SAFETY: as in `new`; a null context means the change is not tagged.
        unsafe {
            self.volume.SetMute(false, std::ptr::null())?;
            self.volume
                .SetMasterVolumeLevelScalar(level, std::ptr::null())?;
            self.volume.GetMasterVolumeLevel()
        }
    }
}

impl VolumeRestore {
    fn mute(&self) -> windows::core::Result<()> {
        // SAFETY: as in `set`.
        unsafe { self.volume.SetMute(true, std::ptr::null()) }
    }
}

impl Drop for VolumeRestore {
    fn drop(&mut self) {
        // SAFETY: as in `set`.
        let result = unsafe {
            self.volume
                .SetMasterVolumeLevelScalar(self.level, std::ptr::null())
                .and(self.volume.SetMute(self.muted, std::ptr::null()))
        };
        if let Err(e) = result {
            eprintln!(
                "could not put the volume back to {:.0} %: {e}",
                self.level * 100.0
            );
        }
    }
}

fn cable_volume() -> Result<(), Failure> {
    // The volume control lives on this thread, so COM has to stay up until the process ends.
    wasapi::initialize_mta().ok()?;
    let devices = list_devices()?;
    let into = find_cable(&devices, DeviceKind::CableInput)?;
    let from = find_cable(&devices, DeviceKind::CableOutput)?;
    let (errors, failed) = mpsc::channel();
    let shared = OpenMode::SharedLowLatency;

    let (producer, mut heard) = RingBuffer::new(SAMPLE_RATE as usize * 4);
    let sink = Box::new(QueueSink {
        producer,
        channels: 1,
    });
    let capture = open_capture(&from.id, shared, sink, reporter(&errors, "CABLE Output"))?;
    describe("CABLE Output", from, capture.opened());
    let tone = Box::new(ToneSource { phase: 0.0 });
    let render = open_render(&into.id, shared, tone, reporter(&errors, "CABLE Input"))?;
    describe("CABLE Input", into, render.opened());

    let volume = VolumeRestore::new(&into.id)?;
    println!(
        "volume of CABLE Input was {:.0} %{}; it is put back at the end",
        volume.level * 100.0,
        if volume.muted { ", muted" } else { "" }
    );
    let rate = capture.opened().format.rate;
    let mut level_at = |level: f32| -> Result<(f32, f32), Failure> {
        let db = volume.set(level)?;
        std::thread::sleep(Duration::from_millis(500));
        take(&mut heard);
        std::thread::sleep(Duration::from_secs(1));
        if let Ok(error) = failed.try_recv() {
            return Err(error.into());
        }
        let tone = tone_level(&take(&mut heard), rate);
        println!(
            "at {:.0} % ({db:.1} dB) the tone arrives at {tone:.4}",
            level * 100.0
        );
        Ok((db, tone))
    };
    let (full_db, full) = level_at(1.0)?;
    let (half_db, half) = level_at(0.5)?;
    match applies_volume(full, half, half_db - full_db) {
        Some(answer) => println!("CABLE_APPLIES_VOLUME = {answer}"),
        None => return Err("no clear answer: the tone or the volume change is missing".into()),
    }
    Ok(())
}

/// What a device recorded, and when each piece of it arrived.
#[derive(Default)]
struct Heard {
    samples: Vec<f32>,
    /// Where a piece begins in `samples`.
    pieces: Vec<(usize, Instant)>,
}

impl Heard {
    fn add(&mut self, piece: impl Iterator<Item = f32>, at: Instant) {
        self.pieces.push((self.samples.len(), at));
        self.samples.extend(piece);
    }

    /// How long after `sent` the program had the beginning of the click.
    fn delay(&self, sent: Instant) -> Option<Duration> {
        let within = Duration::from_secs(1) * INTERVAL as u32 / SAMPLE_RATE;
        let first = self.pieces.partition_point(|(_, at)| *at < sent);
        let end = self.pieces.partition_point(|(_, at)| *at < sent + within);
        let from = self.pieces.get(first)?.0;
        let to = self.pieces.get(end).map_or(self.samples.len(), |p| p.0);
        let at = from + find_offset(&self.samples[from..to], &click())?;
        let piece = self.pieces.partition_point(|(begin, _)| *begin <= at) - 1;
        Some(self.pieces[piece].1 - sent)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct HeardSink(Arc<Mutex<Heard>>);

impl CaptureSink for HeardSink {
    fn on_frames(&mut self, interleaved: &[f32], fmt: &StreamFormat) {
        let now = Instant::now();
        let left = interleaved.iter().step_by(usize::from(fmt.channels));
        lock(&self.0).add(left.copied(), now);
    }
}

/// The tone, or clicks whose times it notes.
struct TestSource {
    tone: Arc<AtomicBool>,
    sent: Sender<Instant>,
    sine: ToneSource,
    click: [f32; CLICK_FRAMES],
    frame: usize,
}

impl RenderSource for TestSource {
    fn fill(&mut self, stereo: &mut [f32]) {
        if self.tone.load(Ordering::Relaxed) {
            return self.sine.fill(stereo);
        }
        let now = Instant::now();
        for frame in stereo.as_chunks_mut::<2>().0 {
            let at = self.frame % INTERVAL;
            if at == 0 {
                let _ = self.sent.send(now);
            }
            *frame = [self.click.get(at).map_or(0.0, |x| x * CLICK_LEVEL); 2];
            self.frame += 1;
        }
    }
}

/// Places where a recording of the test tone does not go on as a sine does.
fn breaks(signal: &[f32], rate: u32) -> usize {
    let next = 2.0 * (f64::from(TONE_HZ) * std::f64::consts::TAU / f64::from(rate)).cos();
    // One place disturbs several samples, and a gap has two ends.
    let apart = rate as usize / 50;
    let mut count = 0;
    let mut last = None;
    for (i, x) in signal.windows(3).enumerate() {
        let [a, b, c] = [x[0], x[1], x[2]].map(f64::from);
        if (c - (next * b - a)).abs() > f64::from(TONE_LEVEL) / 50.0 {
            if last.is_none_or(|l| i - l > apart) {
                count += 1;
            }
            last = Some(i);
        }
    }
    count
}

fn loopback(time: Duration) -> Result<(), Failure> {
    const SETTLE: Duration = Duration::from_millis(500);
    // The volume control lives on this thread, so COM has to stay up until the process ends.
    wasapi::initialize_mta().ok()?;
    let devices = list_devices()?;
    let own = devices.iter().find(|d| d.kind == DeviceKind::OwnSpeaker);
    let (into, from) = match own {
        Some(own) => (own, None),
        None => (
            find_cable(&devices, DeviceKind::CableInput)?,
            Some(find_cable(&devices, DeviceKind::CableOutput)?),
        ),
    };
    let (errors, failed) = mpsc::channel();
    let check = || failed.try_recv().map_or(Ok(()), |e| Err(Failure::from(e)));

    let heard: [Arc<Mutex<Heard>>; 2] = Default::default();
    let sink = |i: usize| Box::new(HeardSink(heard[i].clone()));
    let speaker = open_loopback(&into.id, sink(0), reporter(&errors, "loopback"))?;
    describe("loopback", into, speaker.opened());
    let shared = OpenMode::SharedLowLatency;
    let mut streams = vec![("loopback", speaker)];
    if let Some(from) = from {
        let cable = open_capture(&from.id, shared, sink(1), reporter(&errors, "CABLE Output"))?;
        describe("CABLE Output", from, cable.opened());
        streams.push(("CABLE Output", cable));
    }
    for (name, stream) in &streams {
        let rate = stream.opened().format.rate;
        if rate != SAMPLE_RATE {
            return Err(format!("{name} must run at {SAMPLE_RATE} Hz, not {rate}").into());
        }
    }
    let volume = VolumeRestore::new(&into.id)?;
    volume.set(1.0)?;

    let tone = Arc::new(AtomicBool::new(false));
    let play = || {
        let (sent, times) = mpsc::channel();
        let source = TestSource {
            tone: tone.clone(),
            sent,
            sine: ToneSource { phase: 0.0 },
            click: click(),
            frame: 0,
        };
        let report = reporter(&errors, "the player");
        open_render(&into.id, shared, Box::new(source), report).map(|stream| (stream, times))
    };
    let clear = || heard.iter().for_each(|h| *lock(h) = Heard::default());
    let names: Vec<_> = streams.iter().map(|(name, _)| *name).collect();

    let (player, times) = play()?;
    std::thread::sleep(Duration::from_millis(500) * (CLICKS as u32 + 2));
    check()?;
    let sent: Vec<Instant> = times.try_iter().skip(1).take(CLICKS).collect();
    for (name, heard) in names.iter().zip(&heard) {
        let heard = lock(heard);
        let mut delays: Vec<_> = sent.iter().filter_map(|s| heard.delay(*s)).collect();
        delays.sort_unstable();
        let ms = |d: Duration| d.as_secs_f32() * 1000.0;
        match (delays.first(), delays.last()) {
            (Some(first), Some(last)) => println!(
                "{name}: {} of {} clicks, delay: median {:.1} ms, shortest {:.1} ms, longest {:.1} ms",
                delays.len(),
                sent.len(),
                ms(delays[delays.len() / 2]),
                ms(*first),
                ms(*last),
            ),
            _ => println!("{name}: no click arrived"),
        }
    }

    tone.store(true, Ordering::Relaxed);
    std::thread::sleep(SETTLE);
    clear();
    std::thread::sleep(time);
    check()?;
    for (name, heard) in names.iter().zip(&heard) {
        let samples = &lock(heard).samples;
        println!(
            "{name}: {} breaks in {:.1} s of the tone, level {:.4}",
            breaks(samples, SAMPLE_RATE),
            samples.len() as f32 / SAMPLE_RATE as f32,
            tone_level(samples, SAMPLE_RATE),
        );
    }

    let levels = |what: &str| -> Result<(), Failure> {
        std::thread::sleep(SETTLE);
        clear();
        std::thread::sleep(Duration::from_secs(1));
        check()?;
        let each = names.iter().zip(&heard).map(|(name, heard)| {
            let level = tone_level(&lock(heard).samples, SAMPLE_RATE);
            format!("{name} {level:.4}")
        });
        println!("{what}: {}", each.collect::<Vec<_>>().join(", "));
        Ok(())
    };
    volume.set(0.5)?;
    levels("at 50 %")?;
    volume.set(1.0)?;
    volume.mute()?;
    levels("muted")?;
    volume.set(1.0)?;

    drop(player);
    std::thread::sleep(Duration::from_secs(3));
    check()?;
    let _player = play()?;
    levels("after 3 s in which nobody played")
}

fn main() -> ExitCode {
    let command = match parse(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(e) => {
            eprintln!("{e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let result = match &command {
        Command::List => list(),
        Command::Measure(route) => measure(route),
        Command::Pass {
            route,
            music,
            seconds,
            gain_db,
        } => pass(route, *music, *seconds, *gain_db),
        Command::CableVolume => cable_volume(),
        Command::Loopback { seconds } => loopback(Duration::from_secs(*seconds)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sound_audio::format::SampleKind;
    use std::collections::VecDeque;

    /// Repeatable noise, evenly spread between ±`level`.
    fn noise(level: f32, count: usize) -> Vec<f32> {
        let mut state = 0x2545_F491_u32;
        (0..count)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state as f32 / u32::MAX as f32 * 2.0 - 1.0) * level
            })
            .collect()
    }

    fn add(signal: &mut [f32], at: usize, what: &[f32], gain: f32) {
        for (x, y) in signal[at..].iter_mut().zip(what) {
            *x += y * gain;
        }
    }

    #[test]
    fn finds_click_offset() {
        let click = click();
        let mut signal = noise(0.01, 4000);
        assert_eq!(find_offset(&signal, &click), None);
        add(&mut signal, 700, &click, 0.5);
        let found = find_offset(&signal, &click).unwrap();
        assert!(found.abs_diff(700) <= 2, "{found}");
    }

    #[test]
    fn finds_a_faint_click_with_an_echo_and_flipped_sign() {
        let click = click();
        let mut signal = noise(0.01, INTERVAL);
        add(&mut signal, 900, &click, -0.15);
        add(&mut signal, 1100, &click, -0.07);
        let found = find_offset(&signal, &click).unwrap();
        assert!(found.abs_diff(900) <= 2, "{found}");
    }

    #[test]
    fn finds_nothing_in_silence_or_noise_alone() {
        assert_eq!(find_offset(&vec![0.0; INTERVAL], &click()), None);
        assert_eq!(find_offset(&noise(0.3, INTERVAL), &click()), None);
        assert_eq!(find_offset(&[0.0; 10], &click()), None);
    }

    /// Plays the clicks through a make-believe room that returns them `delay` frames later.
    #[test]
    fn measures_a_known_delay() {
        const PERIOD: usize = 128;
        const DELAY: usize = 700;
        let (mut mic, input, counters) = input(1, 48_000);
        counters.target.store(PERIOD * 2, Ordering::Relaxed);
        let clicks = 3;
        let (recorder, mut recording) = RingBuffer::new(recording_frames(clicks) + PERIOD);
        let mut source = MeasureSource::new(input, recorder, clicks);
        let mut air: VecDeque<f32> = vec![0.0; DELAY].into();
        let mut stereo = [0.0; PERIOD * 2];
        // Two periods wait in the queue, so the loop adds that much to the room.
        for _ in 0..2 {
            for _ in 0..PERIOD {
                mic.push(0.0).unwrap();
            }
        }
        while recording.slots() < recording_frames(clicks) {
            source.fill(&mut stereo);
            for frame in stereo.as_chunks::<2>().0 {
                air.push_back(frame[0]);
                mic.push(air.pop_front().unwrap()).unwrap();
            }
        }
        let delays = delays(&take(&mut recording), clicks);
        assert_eq!(delays.len(), clicks);
        for delay in delays {
            // The resampler holds back two frames.
            assert!(delay.abs_diff(DELAY + PERIOD * 2) <= 3, "{delay}");
        }
        assert_eq!(counters.underruns.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_gap_counts_as_one_underrun() {
        let (mut queue, mut input, counters) = input(1, 48_000);
        let mut out = [0.0; 128];
        // Nothing is wanted yet, then the first fill is still on its way.
        input.pull(&mut out);
        counters.target.store(256, Ordering::Relaxed);
        input.pull(&mut out);
        assert_eq!(counters.underruns.load(Ordering::Relaxed), 0);
        let mut deliver = || (0..256).for_each(|_| queue.push(0.5).unwrap());
        deliver();
        for _ in 0..6 {
            input.pull(&mut out);
        }
        assert_eq!(counters.underruns.load(Ordering::Relaxed), 1);
        deliver();
        input.pull(&mut out);
        assert!((out[127] - 0.5).abs() < 1e-3);
        assert_eq!(counters.underruns.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_backlog_from_before_the_start_is_dropped() {
        let (mut queue, mut input, counters) = input(1, 48_000);
        (0..2000).for_each(|_| queue.push(0.5).unwrap());
        counters.target.store(256, Ordering::Relaxed);
        input.pull(&mut [0.0; 128]);
        assert!(input.queue.available() <= 256);
    }

    #[test]
    fn sinks_convert_channels() {
        let sink = |channels, from: &[f32], from_channels| {
            let (producer, mut queue) = RingBuffer::new(16);
            let format = StreamFormat {
                rate: 48_000,
                channels: from_channels,
                kind: SampleKind::F32,
            };
            QueueSink { producer, channels }.on_frames(from, &format);
            take(&mut queue)
        };
        assert_eq!(sink(1, &[0.5, 0.25, -0.5, 0.0], 2), [0.375, -0.25]);
        assert_eq!(sink(1, &[0.5, 0.25], 1), [0.5, 0.25]);
        assert_eq!(sink(2, &[0.5, 0.25], 1), [0.5, 0.5, 0.25, 0.25]);
        assert_eq!(
            sink(2, &[0.1, 0.2, 9.0, 0.3, 0.4, 9.0], 3),
            [0.1, 0.2, 0.3, 0.4]
        );
    }

    fn device(id: &str, name: &str, direction: Direction, kind: DeviceKind) -> DeviceInfo {
        DeviceInfo {
            id: id.to_owned(),
            name: name.to_owned(),
            direction,
            kind,
            is_default: false,
            shared_min_ms: 10.0,
            exclusive_min_ms: 3.0,
        }
    }

    #[test]
    fn finds_devices_by_part_of_the_name() {
        let list = [
            device(
                "a",
                "Speakers (Realtek)",
                Direction::Render,
                DeviceKind::Normal,
            ),
            device(
                "b",
                "Speakers (Razer)",
                Direction::Render,
                DeviceKind::Normal,
            ),
            device(
                "c",
                "Microphone (Razer)",
                Direction::Capture,
                DeviceKind::Normal,
            ),
            device(
                "d",
                "CABLE Input (VB)",
                Direction::Render,
                DeviceKind::CableInput,
            ),
            device("e", "FxSound", Direction::Render, DeviceKind::FxSound),
            device(
                "f",
                "CABLE Output (VB)",
                Direction::Capture,
                DeviceKind::CableOutput,
            ),
        ];
        let find = |direction, wanted| select(&list, direction, wanted).map(|d| d.id.as_str());
        assert_eq!(find(Direction::Render, "razer"), Ok("b"));
        assert_eq!(find(Direction::Capture, "razer"), Ok("c"));
        assert_eq!(find(Direction::Render, "a"), Ok("a"));
        let several = find(Direction::Render, "speakers").unwrap_err();
        assert!(several.contains("Realtek") && several.contains("Razer"));
        assert!(find(Direction::Render, "nothing").is_err());
        assert!(find(Direction::Render, "cable").is_err());
        assert!(find(Direction::Render, "fxsound").is_err());
        assert!(find(Direction::Capture, "cable").is_err());
    }

    #[test]
    fn reads_the_command_line() {
        let read = |line: &str| parse(line.split_whitespace().map(str::to_owned));
        assert_eq!(read("list"), Ok(Command::List));
        assert_eq!(read("cable-volume"), Ok(Command::CableVolume));
        assert_eq!(read("loopback"), Ok(Command::Loopback { seconds: 30 }));
        assert_eq!(
            read("loopback --seconds 5"),
            Ok(Command::Loopback { seconds: 5 })
        );
        assert!(read("loopback --music").is_err());
        let route = |shared| Route {
            mic: "fifine".to_owned(),
            out: "razer".to_owned(),
            shared,
        };
        assert_eq!(
            read("measure --mic fifine --out razer --shared"),
            Ok(Command::Measure(route(true)))
        );
        assert_eq!(
            read("pass --out razer --mic fifine --music --seconds 600 --gain -6"),
            Ok(Command::Pass {
                route: route(false),
                music: true,
                seconds: Some(600),
                gain_db: -6.0,
            })
        );
        for wrong in [
            "",
            "sing",
            "measure --mic fifine",
            "list --loud",
            "pass --mic",
            "list --shared",
        ] {
            assert!(read(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn tone_level_ignores_other_sounds() {
        let mut signal = noise(0.05, 48_000);
        for (i, x) in signal.iter_mut().enumerate() {
            *x += 0.1 * (i as f32 * TONE_HZ / 48_000.0 * TAU).sin();
        }
        assert!((tone_level(&signal, 48_000) - 0.1).abs() < 0.002);
    }

    #[test]
    fn a_click_is_there_when_the_piece_with_its_beginning_arrives() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut signal = vec![0.0; 48_000];
        add(&mut signal, 1000, &click(), 0.25);
        let mut heard = Heard::default();
        // Pieces of 10 ms; sample 1000 is in the third.
        for (i, piece) in signal.chunks(480).enumerate() {
            heard.add(piece.iter().copied(), at(100 + 10 * i as u64));
        }
        assert_eq!(heard.delay(at(95)), Some(Duration::from_millis(25)));
        assert_eq!(heard.delay(at(400)), None);
    }

    #[test]
    fn counts_every_place_where_the_tone_breaks() {
        let tone = |from: usize, count: usize| {
            (from..from + count).map(|i| 0.1 * (i as f32 * TONE_HZ / 48_000.0 * TAU).sin())
        };
        let whole: Vec<f32> = tone(0, 48_000).collect();
        assert_eq!(breaks(&whole, 48_000), 0);
        // A lost piece, a repeated one and a hole.
        let lost: Vec<f32> = tone(0, 9_000).chain(tone(9_010, 9_000)).collect();
        assert_eq!(breaks(&lost, 48_000), 1);
        let again: Vec<f32> = tone(0, 9_000).chain(tone(8_990, 9_000)).collect();
        assert_eq!(breaks(&again, 48_000), 1);
        let mut hole = whole.clone();
        hole[20_000..20_480].fill(0.0);
        assert!(breaks(&hole, 48_000) >= 1);
    }

    #[test]
    fn decides_whether_the_cable_applies_its_volume() {
        assert_eq!(applies_volume(0.1, 0.03, -10.0), Some(true));
        assert_eq!(applies_volume(0.1, 0.1, -10.0), Some(false));
        // No tone came through, or the level never changed: nothing can be concluded.
        assert_eq!(applies_volume(0.0, 0.0, -10.0), None);
        assert_eq!(applies_volume(0.1, 0.1, 0.0), None);
    }
}
