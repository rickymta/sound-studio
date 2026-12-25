//! Records voice, music and mix to three WAV files that stay aligned to the sample.
//!
//! The output thread hands its sound to a [`RecorderTap`], which only copies it into a
//! preallocated ring. A thread of its own takes it from there to the disk. All three tracks share
//! one ring, so they cannot drift apart; frames that never reached the ring are passed on as a
//! count and written as silence.

use std::fs::{self, File};
use std::io::{self, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rtrb::chunks::ChunkError;
use rtrb::{Consumer, Producer, RingBuffer};

const RATE: u32 = 48_000;
const TRACKS: [&str; 3] = ["giong", "nhac", "tron"];
/// Three stereo tracks.
const RING_CHANNELS: usize = 6;
/// Stereo, 24-bit.
const FRAME_BYTES: usize = 6;
const HEADER_BYTES: usize = 44;
/// Gaps that can wait for the disk. When full, further gaps are merged into one.
const MAX_GAPS: usize = 1024;
/// How much is written to a file at once. On a full disk, no more than this is lost.
const WRITE_FRAMES: usize = 4096;
const POLL: Duration = Duration::from_millis(20);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RecordError {
    #[error("could not create the recording folder: {0}")]
    CreateFolder(String),
    #[error("the disk is full")]
    DiskFull,
    #[error("could not write the recording: {0}")]
    Write(String),
}

impl RecordError {
    fn from_write(error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::DiskFull,
            _ => Self::Write(error.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordResult {
    pub folder: PathBuf,
    /// Length of the files, all parts together.
    pub seconds: f64,
    /// Frames that were replaced with silence because the disk was too slow.
    pub dropped: u64,
    /// Why the recording ended early. What came before is in the files.
    pub error: Option<RecordError>,
}

/// A stretch of silence that takes no room in the ring.
struct Gap {
    /// Number of frames that went through the ring before it.
    after: u64,
    frames: u64,
}

/// What the tap and the other side both see.
#[derive(Default)]
struct Shared {
    /// Set when nobody takes the sound any more, after a stop or an error.
    closed: AtomicBool,
    /// Every frame the files should have by now, whether sound, silence or lost.
    total: AtomicU64,
    dropped: AtomicU64,
}

/// The end of the recorder that belongs to the output thread.
///
/// No method allocates, locks, logs or waits. Dropping it can free the ring, so do that on
/// another thread.
pub struct RecorderTap {
    audio: Producer<f32>,
    gaps: Producer<Gap>,
    shared: Arc<Shared>,
    /// Frames that went into the ring so far.
    sent: u64,
    /// Silence the writer has not been told about yet.
    pending: u64,
}

impl RecorderTap {
    /// Takes the same stretch of all three tracks, interleaved stereo at 48 kHz. Should the
    /// lengths differ, the shortest counts. Does nothing once the recording has ended.
    pub fn push(&mut self, voice: &[f32], music: &[f32], mix: &[f32]) {
        if self.shared.closed.load(Ordering::Relaxed) {
            return;
        }
        let frames = voice.len().min(music.len()).min(mix.len()) / 2;
        let room = (self.audio.slots() / RING_CHANNELS).min(frames);
        let sent = if room > 0 && self.announce_gap() {
            let tracks = voice
                .as_chunks::<2>()
                .0
                .iter()
                .zip(music.as_chunks::<2>().0)
                .zip(mix.as_chunks::<2>().0)
                .flat_map(|((v, m), x)| [v[0], v[1], m[0], m[1], x[0], x[1]]);
            match self.audio.write_chunk_uninit(room * RING_CHANNELS) {
                Ok(chunk) => chunk.fill_from_iter(tracks) / RING_CHANNELS,
                Err(ChunkError::TooFewSlots(_)) => 0,
            }
        } else {
            0
        };
        self.sent += sent as u64;
        let lost = (frames - sent) as u64;
        if lost > 0 {
            self.pending += lost;
            self.shared.dropped.fetch_add(lost, Ordering::Relaxed);
        }
        // After the ring, so that whoever sees this total also finds the sound.
        self.shared
            .total
            .fetch_add(frames as u64, Ordering::Release);
    }

    /// Stands in for sound that was never played, such as while the output is being switched.
    /// Any length is fine; it does not count as dropped.
    pub fn push_silence(&mut self, frames: usize) {
        if frames == 0 || self.shared.closed.load(Ordering::Relaxed) {
            return;
        }
        self.pending += frames as u64;
        self.announce_gap();
        self.shared
            .total
            .fetch_add(frames as u64, Ordering::Release);
    }

    /// Frames lost so far because the disk was too slow.
    pub fn dropped(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    /// Must succeed before any sound that follows the gap goes into the ring.
    fn announce_gap(&mut self) -> bool {
        if self.pending > 0 {
            let gap = Gap {
                after: self.sent,
                frames: self.pending,
            };
            if self.gaps.push(gap).is_err() {
                return false;
            }
            self.pending = 0;
        }
        true
    }

    #[cfg(test)]
    fn is_drained(&self) -> bool {
        self.audio.slots() == self.audio.buffer().capacity()
    }
}

/// A recording in progress. Dropping it ends the recording like `stop`.
pub struct Recorder {
    folder: PathBuf,
    shared: Arc<Shared>,
    stopping: Arc<AtomicBool>,
    error: Arc<Mutex<Option<RecordError>>>,
    /// Returns the number of frames in the files.
    writer: Option<JoinHandle<u64>>,
}

impl Recorder {
    /// Starts recording into a new folder inside `dir`, named after the current time.
    pub fn start(dir: &Path) -> Result<(Self, RecorderTap), RecordError> {
        Self::start_with(dir, Options::default(), Box::new(create_file))
    }

    fn start_with(
        dir: &Path,
        options: Options,
        create: Create,
    ) -> Result<(Self, RecorderTap), RecordError> {
        let folder = create_folder(dir, &folder_name())
            .map_err(|e| RecordError::CreateFolder(e.to_string()))?;
        let files = Files::create(&folder, &options, create).map_err(|e| {
            // Only succeeds while the folder is empty.
            let _ = fs::remove_dir(&folder);
            RecordError::from_write(&e)
        })?;

        let (audio_in, audio_out) = RingBuffer::new(options.ring_frames * RING_CHANNELS);
        let (gaps_in, gaps_out) = RingBuffer::new(MAX_GAPS);
        let shared = Arc::new(Shared::default());
        let stopping = Arc::new(AtomicBool::new(false));
        let error = Arc::new(Mutex::new(None));
        let writer = Writer {
            audio: audio_out,
            gaps: gaps_out,
            shared: shared.clone(),
            stopping: stopping.clone(),
            error: error.clone(),
            files,
            taken: 0,
            written: 0,
        };
        let handle = thread::Builder::new()
            .name("recorder".into())
            .spawn(move || writer.run())
            .map_err(|e| RecordError::from_write(&e))?;
        let recorder = Self {
            folder,
            shared: shared.clone(),
            stopping,
            error,
            writer: Some(handle),
        };
        let tap = RecorderTap {
            audio: audio_in,
            gaps: gaps_in,
            shared,
            sent: 0,
            pending: 0,
        };
        Ok((recorder, tap))
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Set once the recording has ended by itself. The files are already finished then.
    pub fn error(&self) -> Option<RecordError> {
        self.error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Waits until everything is on the disk, so do not call it from an audio thread.
    pub fn stop(mut self) -> RecordResult {
        let frames = self.finish();
        RecordResult {
            seconds: frames as f64 / f64::from(RATE),
            dropped: self.shared.dropped.load(Ordering::Relaxed),
            error: self.error(),
            folder: std::mem::take(&mut self.folder),
        }
    }

    fn finish(&mut self) -> u64 {
        let Some(writer) = self.writer.take() else {
            return 0;
        };
        self.shared.closed.store(true, Ordering::Relaxed);
        self.stopping.store(true, Ordering::Release);
        writer.thread().unpark();
        writer.join().unwrap_or_else(|_| {
            let mut error = self.error.lock().unwrap_or_else(PoisonError::into_inner);
            *error = Some(RecordError::Write("the recorder crashed".into()));
            0
        })
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.finish();
    }
}

struct Options {
    /// Longest time the disk may take before sound is lost.
    ring_frames: usize,
    /// Length at which the next part begins.
    file_frames: u64,
    /// How often the length in the file header is updated.
    refresh_frames: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ring_frames: 5 * RATE as usize,
            // 3.9 GB. The format ends at 4 GB. This is about 3 h 45 min.
            file_frames: 3_900_000_000 / FRAME_BYTES as u64,
            refresh_frames: 5 * u64::from(RATE),
        }
    }
}

/// The thread between the ring and the files.
struct Writer {
    audio: Consumer<f32>,
    gaps: Consumer<Gap>,
    shared: Arc<Shared>,
    stopping: Arc<AtomicBool>,
    error: Arc<Mutex<Option<RecordError>>>,
    files: Files,
    /// Frames taken from the ring.
    taken: u64,
    /// Frames written, with silence.
    written: u64,
}

impl Writer {
    fn run(mut self) -> u64 {
        if let Err(error) = self.record() {
            self.shared.closed.store(true, Ordering::Relaxed);
            self.files.rescue();
            let mut slot = self.error.lock().unwrap_or_else(PoisonError::into_inner);
            *slot = Some(RecordError::from_write(&error));
        }
        self.files.total_frames()
    }

    fn record(&mut self) -> io::Result<()> {
        loop {
            let stopping = self.stopping.load(Ordering::Acquire);
            let total = self.shared.total.load(Ordering::Acquire);
            self.drain()?;
            if stopping {
                // Frames lost at the very end were never announced as a gap.
                self.silence(total.saturating_sub(self.written))?;
                return self.files.refresh_header();
            }
            thread::park_timeout(POLL);
        }
    }

    /// Writes what is in the ring now, with the gaps in their places.
    fn drain(&mut self) -> io::Result<()> {
        // The tap announces a gap before sending the sound after it. So every gap that belongs
        // before these frames can be seen, as long as the frames are counted first.
        let mut ready = (self.audio.slots() / RING_CHANNELS) as u64;
        loop {
            let mut count = ready.min(WRITE_FRAMES as u64);
            if let Ok(gap) = self.gaps.peek() {
                if gap.after == self.taken {
                    let frames = gap.frames;
                    let _ = self.gaps.pop();
                    self.silence(frames)?;
                    continue;
                }
                count = count.min(gap.after - self.taken);
            }
            if count == 0 {
                return Ok(());
            }
            let Ok(chunk) = self.audio.read_chunk(count as usize * RING_CHANNELS) else {
                return Ok(());
            };
            let (first, second) = chunk.as_slices();
            // The ring holds whole frames, but its end need not fall between two of them.
            self.files.encode(first.iter().chain(second).copied());
            chunk.commit_all();
            ready -= count;
            self.taken += count;
            self.files.write_encoded()?;
            self.written += count;
        }
    }

    fn silence(&mut self, mut frames: u64) -> io::Result<()> {
        while frames > 0 {
            let count = frames.min(WRITE_FRAMES as u64);
            self.files
                .encode(std::iter::repeat_n(0.0, count as usize * RING_CHANNELS));
            self.files.write_encoded()?;
            self.written += count;
            frames -= count;
        }
        Ok(())
    }
}

/// Where a track goes. Behind a trait so that tests can have slow and full disks.
trait RecordFile: Write + Seek + Send {
    fn truncate(&mut self, bytes: u64) -> io::Result<()>;
}

impl RecordFile for File {
    fn truncate(&mut self, bytes: u64) -> io::Result<()> {
        self.set_len(bytes)
    }
}

type Create = Box<dyn Fn(&Path) -> io::Result<Box<dyn RecordFile>> + Send>;

fn create_file(path: &Path) -> io::Result<Box<dyn RecordFile>> {
    Ok(Box::new(File::create_new(path)?))
}

/// The current part of all three tracks. They always have the same length.
///
/// `hound` is not used for writing: after a failed write it no longer knows how much really is in
/// the file, and then writes a header that promises too much.
struct Files {
    folder: PathBuf,
    create: Create,
    file_frames: u64,
    refresh_frames: u64,
    /// Empty only if the next part could not be created.
    open: Vec<Box<dyn RecordFile>>,
    part: u32,
    /// Frames that are complete in all three files of this part.
    frames: u64,
    /// Frames the headers of this part speak of.
    in_header: u64,
    earlier_parts: u64,
    encoded: [Vec<u8>; 3],
}

impl Files {
    fn create(folder: &Path, options: &Options, create: Create) -> io::Result<Self> {
        let mut files = Self {
            folder: folder.to_owned(),
            create,
            file_frames: options.file_frames,
            refresh_frames: options.refresh_frames,
            open: Vec::new(),
            part: 1,
            frames: 0,
            in_header: 0,
            earlier_parts: 0,
            encoded: Default::default(),
        };
        files.open_part()?;
        Ok(files)
    }

    fn total_frames(&self) -> u64 {
        self.earlier_parts + self.frames
    }

    /// Creates all three files of the current part, or none.
    fn open_part(&mut self) -> io::Result<()> {
        let mut created = Vec::new();
        let result = TRACKS.iter().try_for_each(|track| {
            let name = match self.part {
                1 => format!("{track}.wav"),
                part => format!("{track}-{part}.wav"),
            };
            let path = self.folder.join(name);
            let mut file = (self.create)(&path)?;
            created.push(path);
            let written = file.write_all(&header(0));
            self.open.push(file);
            written
        });
        if result.is_err() {
            self.open.clear();
            for path in created {
                let _ = fs::remove_file(path);
            }
        }
        result
    }

    /// Turns frames of the ring into the bytes of the three files.
    fn encode(&mut self, samples: impl Iterator<Item = f32>) {
        self.encoded.iter_mut().for_each(Vec::clear);
        for (i, sample) in samples.enumerate() {
            // A NaN becomes 0.
            let value = (sample.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
            self.encoded[i % RING_CHANNELS / 2].extend_from_slice(&value.to_le_bytes()[..3]);
        }
    }

    fn write_encoded(&mut self) -> io::Result<()> {
        let count = self.encoded[0].len() / FRAME_BYTES;
        let mut done = 0;
        while done < count {
            if self.frames == self.file_frames {
                self.next_part()?;
            }
            let room = self.file_frames - self.frames;
            let now = room.min((count - done) as u64) as usize;
            let range = done * FRAME_BYTES..(done + now) * FRAME_BYTES;
            for (file, bytes) in self.open.iter_mut().zip(&self.encoded) {
                file.write_all(&bytes[range.clone()])?;
            }
            self.frames += now as u64;
            done += now;
            if self.frames - self.in_header >= self.refresh_frames {
                self.refresh_header()?;
            }
        }
        Ok(())
    }

    fn next_part(&mut self) -> io::Result<()> {
        self.refresh_header()?;
        self.open.clear();
        self.earlier_parts += self.frames;
        self.frames = 0;
        self.in_header = 0;
        self.part += 1;
        self.open_part()
    }

    /// Makes the files valid up to here, even if the app dies right after.
    fn refresh_header(&mut self) -> io::Result<()> {
        for file in &mut self.open {
            write_header(file.as_mut(), self.frames)?;
        }
        self.in_header = self.frames;
        Ok(())
    }

    /// After an error: cuts all three files back to what they have in common.
    fn rescue(&mut self) {
        for file in &mut self.open {
            // One bad file should not cost the others. Neither step needs more disk space.
            let _ = file.truncate(HEADER_BYTES as u64 + self.frames * FRAME_BYTES as u64);
            let _ = write_header(file.as_mut(), self.frames);
        }
    }
}

fn write_header(file: &mut dyn RecordFile, frames: u64) -> io::Result<()> {
    file.seek(io::SeekFrom::Start(0))?;
    file.write_all(&header(frames))?;
    file.seek(io::SeekFrom::End(0))?;
    Ok(())
}

/// The start of a WAV file with 48 kHz, 24-bit, stereo PCM.
fn header(frames: u64) -> [u8; HEADER_BYTES] {
    let data = (frames * FRAME_BYTES as u64) as u32;
    let mut header = [0; HEADER_BYTES];
    header[0..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&(data + HEADER_BYTES as u32 - 8).to_le_bytes());
    header[8..16].copy_from_slice(b"WAVEfmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes());
    header[20..22].copy_from_slice(&1u16.to_le_bytes());
    header[22..24].copy_from_slice(&2u16.to_le_bytes());
    header[24..28].copy_from_slice(&RATE.to_le_bytes());
    header[28..32].copy_from_slice(&(RATE * FRAME_BYTES as u32).to_le_bytes());
    header[32..34].copy_from_slice(&(FRAME_BYTES as u16).to_le_bytes());
    header[34..36].copy_from_slice(&24u16.to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&data.to_le_bytes());
    header
}

/// Creates `dir/name`, or `dir/name (2)` and so on if that exists.
fn create_folder(dir: &Path, name: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let mut folder = dir.join(name);
    let mut number = 1;
    while let Err(error) = fs::create_dir(&folder) {
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
        number += 1;
        folder = dir.join(format!("{name} ({number})"));
    }
    Ok(folder)
}

/// The local time as `yyyy-MM-dd HH-mm-ss`.
fn folder_name() -> String {
    /// Same layout as the Windows structure.
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut SystemTime);
    }

    let mut t = SystemTime::default();
    // SAFETY: the pointer is to a live, writable structure with the layout Windows expects, and
    // the call only fills it in.
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{:04}-{:02}-{:02} {:02}-{:02}-{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Instant;

    const BLOCK: usize = 480;

    /// Interleaved stereo where every frame has the same value.
    fn stereo(frames: usize, value: f32) -> Vec<f32> {
        vec![value; frames * 2]
    }

    fn push_value(tap: &mut RecorderTap, frames: usize, value: f32) {
        let mut left = frames;
        while left > 0 {
            let n = left.min(BLOCK);
            let block = stereo(n, value);
            tap.push(&block, &block, &block);
            left -= n;
        }
    }

    /// The left channel, after checking the format.
    fn read(path: &Path) -> Vec<i32> {
        let reader = hound::WavReader::open(path).unwrap();
        let spec = reader.spec();
        assert_eq!(
            (
                spec.channels,
                spec.sample_rate,
                spec.bits_per_sample,
                spec.sample_format
            ),
            (2, 48_000, 24, hound::SampleFormat::Int)
        );
        let frames = reader.duration() as usize;
        let samples: Vec<i32> = reader.into_samples().map(|s| s.unwrap()).collect();
        assert_eq!(samples.len(), frames * 2);
        samples.into_iter().step_by(2).collect()
    }

    fn read_all(folder: &Path, suffix: &str) -> [Vec<i32>; 3] {
        ["giong", "nhac", "tron"].map(|name| read(&folder.join(format!("{name}{suffix}.wav"))))
    }

    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "waited too long: {what}"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// Holds back every write of audio until opened.
    #[derive(Clone, Default)]
    struct Gate(Arc<(Mutex<bool>, Condvar)>);

    impl Gate {
        fn open(&self) {
            *self.0.0.lock().unwrap() = true;
            self.0.1.notify_all();
        }
        fn wait(&self) {
            let open = self.0.0.lock().unwrap();
            // Gives up in the end, so that a failing test does not hang.
            let limit = Duration::from_secs(5);
            drop(
                self.0
                    .1
                    .wait_timeout_while(open, limit, |open| !*open)
                    .unwrap(),
            );
        }
    }

    /// A real file with a disk that can be slow or run full.
    struct FakeFile {
        file: File,
        before_audio: Arc<dyn Fn() + Send + Sync>,
        /// Shared by all files of the disk; `None` never runs full.
        free_bytes: Option<Arc<Mutex<usize>>>,
    }

    impl Write for FakeFile {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            let end = self.file.metadata()?.len();
            let at = self.file.stream_position()?;
            if at >= HEADER_BYTES as u64 {
                (self.before_audio)();
            }
            let mut allowed = data.len();
            if let Some(free) = &self.free_bytes {
                // Overwriting costs nothing, growing does.
                let mut free = free.lock().unwrap();
                let inside = (end - at.min(end)) as usize;
                allowed = allowed.min(inside + *free);
                *free -= allowed.saturating_sub(inside);
                if allowed == 0 && !data.is_empty() {
                    return Err(io::ErrorKind::StorageFull.into());
                }
            }
            self.file.write(&data[..allowed])
        }
        fn flush(&mut self) -> io::Result<()> {
            self.file.flush()
        }
    }

    impl Seek for FakeFile {
        fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
            self.file.seek(to)
        }
    }

    impl RecordFile for FakeFile {
        fn truncate(&mut self, bytes: u64) -> io::Result<()> {
            self.file.set_len(bytes)
        }
    }

    fn fake_disk(before_audio: impl Fn() + Send + Sync + 'static, free: Option<usize>) -> Create {
        let before_audio: Arc<dyn Fn() + Send + Sync> = Arc::new(before_audio);
        let free_bytes = free.map(|n| Arc::new(Mutex::new(n)));
        Box::new(move |path| {
            Ok(Box::new(FakeFile {
                file: File::create_new(path)?,
                before_audio: before_audio.clone(),
                free_bytes: free_bytes.clone(),
            }))
        })
    }

    #[test]
    fn three_files_aligned() {
        let dir = tempfile::tempdir().unwrap();
        let (recorder, mut tap) = Recorder::start(dir.path()).unwrap();
        let silence = stereo(BLOCK, 0.0);
        for block in 0..100 {
            if block == 37 {
                let pulse = |level: f32| {
                    let mut x = silence.clone();
                    x[2 * 123] = level;
                    x
                };
                tap.push(&pulse(0.25), &pulse(-0.5), &pulse(1.0));
            } else {
                tap.push(&silence, &silence, &silence);
            }
        }
        let result = recorder.stop();
        assert_eq!(result.dropped, 0);
        assert_eq!(result.error, None);
        assert_eq!(result.seconds, 1.0);
        assert_eq!(result.folder.parent(), Some(dir.path()));

        let files = read_all(&result.folder, "");
        for (file, level) in files.iter().zip([2_097_152, -4_194_304, 8_388_607]) {
            assert_eq!(file.len(), 48_000);
            let pulses: Vec<_> = file.iter().enumerate().filter(|(_, s)| **s != 0).collect();
            assert_eq!(pulses.len(), 1);
            assert_eq!(pulses[0].0, 37 * BLOCK + 123);
            assert!(
                (pulses[0].1 - level).abs() <= 1,
                "{} for {level}",
                pulses[0].1
            );
        }
    }

    #[test]
    fn left_and_right_stay_apart_and_loud_samples_are_limited() {
        let dir = tempfile::tempdir().unwrap();
        let (recorder, mut tap) = Recorder::start(dir.path()).unwrap();
        let block = [2.0, -2.0, f32::NAN, 0.5];
        tap.push(&block, &block, &block);
        let result = recorder.stop();
        let samples: Vec<i32> = hound::WavReader::open(result.folder.join("tron.wav"))
            .unwrap()
            .into_samples()
            .map(|s| s.unwrap())
            .collect();
        assert_eq!(samples, [8_388_607, -8_388_607, 0, 4_194_304]);
    }

    /// The disk hangs for 2 s while 3 s of sound arrive.
    #[test]
    fn slow_disk() {
        let dir = tempfile::tempdir().unwrap();
        let slept = AtomicBool::new(false);
        let disk = fake_disk(
            move || {
                if !slept.swap(true, Ordering::Relaxed) {
                    thread::sleep(Duration::from_secs(2));
                }
            },
            None,
        );
        let (recorder, mut tap) =
            Recorder::start_with(dir.path(), Options::default(), disk).unwrap();
        let start = Instant::now();
        push_value(&mut tap, 3 * 48_000, 0.5);
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "push waited for the disk"
        );
        let result = recorder.stop();
        assert_eq!((result.dropped, result.seconds), (0, 3.0));
        for file in read_all(&result.folder, "") {
            assert_eq!(file.len(), 3 * 48_000);
            assert!(file.iter().all(|&s| s != 0));
        }
    }

    /// What does not fit is counted and becomes silence of the same length.
    #[test]
    fn overflow_keeps_position() {
        let dir = tempfile::tempdir().unwrap();
        let gate = Gate::default();
        let wait = gate.clone();
        let disk = fake_disk(move || wait.wait(), None);
        let options = Options {
            ring_frames: 1000,
            ..Options::default()
        };
        let (recorder, mut tap) = Recorder::start_with(dir.path(), options, disk).unwrap();

        push_value(&mut tap, 5000, 0.5);
        let dropped = tap.dropped();
        assert!((1..5000).contains(&dropped), "{dropped}");
        gate.open();
        wait_until("the ring to empty", || tap.is_drained());
        push_value(&mut tap, 100, 0.25);

        let result = recorder.stop();
        assert_eq!(result.dropped, dropped);
        for file in read_all(&result.folder, "") {
            assert_eq!(file.len(), 5100);
            let lost = file[..5000].iter().filter(|s| **s == 0).count();
            assert_eq!(lost as u64, dropped);
            assert!(file[5000..].iter().all(|&s| s > 1_000_000 && s < 3_000_000));
        }
    }

    /// Frames lost at the very end still count towards the length.
    #[test]
    fn overflow_at_the_end_keeps_length() {
        let dir = tempfile::tempdir().unwrap();
        let gate = Gate::default();
        let wait = gate.clone();
        let disk = fake_disk(move || wait.wait(), None);
        let options = Options {
            ring_frames: 1000,
            ..Options::default()
        };
        let (recorder, mut tap) = Recorder::start_with(dir.path(), options, disk).unwrap();
        push_value(&mut tap, 5000, 0.5);
        gate.open();
        let result = recorder.stop();
        assert!(result.dropped > 0);
        for file in read_all(&result.folder, "") {
            assert_eq!(file.len(), 5000);
        }
    }

    /// Switching the output leaves a gap, which may be longer than the ring.
    #[test]
    fn silence_for_output_switch() {
        let dir = tempfile::tempdir().unwrap();
        let options = Options {
            ring_frames: 1000,
            ..Options::default()
        };
        let (recorder, mut tap) =
            Recorder::start_with(dir.path(), options, Box::new(create_file)).unwrap();
        push_value(&mut tap, 300, 0.5);
        tap.push_silence(70_000);
        tap.push_silence(1);
        push_value(&mut tap, 200, 0.5);
        tap.push_silence(50);
        let result = recorder.stop();
        assert_eq!(result.dropped, 0, "wanted silence is not a loss");
        for file in read_all(&result.folder, "") {
            assert_eq!(file.len(), 300 + 70_001 + 200 + 50);
            assert!(file[..300].iter().all(|&s| s != 0));
            assert!(file[300..70_301].iter().all(|&s| s == 0));
            assert!(file[70_301..70_501].iter().all(|&s| s != 0));
            assert!(file[70_501..].iter().all(|&s| s == 0));
        }
    }

    #[test]
    fn disk_full() {
        let dir = tempfile::tempdir().unwrap();
        // Room for the headers and about 10 000 frames in each file, ending inside a frame.
        let free = 3 * HEADER_BYTES + 3 * 60_000 + 2;
        let disk = fake_disk(|| {}, Some(free));
        let (recorder, mut tap) =
            Recorder::start_with(dir.path(), Options::default(), disk).unwrap();
        assert_eq!(recorder.error(), None);
        for _ in 0..50 {
            push_value(&mut tap, BLOCK, 0.5);
            thread::sleep(Duration::from_millis(1));
        }
        wait_until("the error", || recorder.error().is_some());
        assert_eq!(recorder.error(), Some(RecordError::DiskFull));

        // The engine knows nothing of it and goes on calling.
        let start = Instant::now();
        push_value(&mut tap, 48_000 * 10, 0.5);
        tap.push_silence(48_000);
        assert!(start.elapsed() < Duration::from_secs(1));

        let result = recorder.stop();
        assert_eq!(result.error, Some(RecordError::DiskFull));
        let files = read_all(&result.folder, "");
        let frames = files[0].len();
        assert!((1..=10_100).contains(&frames), "{frames} frames kept");
        assert_eq!(result.seconds, frames as f64 / 48_000.0);
        for (file, name) in files.iter().zip(["giong", "nhac", "tron"]) {
            assert_eq!(file.len(), frames);
            assert!(file.iter().all(|&s| s != 0));
            let bytes = std::fs::metadata(result.folder.join(format!("{name}.wav")))
                .unwrap()
                .len();
            assert_eq!(bytes, (HEADER_BYTES + frames * 6) as u64);
        }
    }

    #[test]
    fn rollover() {
        let dir = tempfile::tempdir().unwrap();
        let options = Options {
            file_frames: 1000,
            ..Options::default()
        };
        let (recorder, mut tap) =
            Recorder::start_with(dir.path(), options, Box::new(create_file)).unwrap();
        let ramp: Vec<f32> = (0..2500)
            .flat_map(|i| [(i + 1) as f32 / 4096.0; 2])
            .collect();
        for block in ramp.chunks(BLOCK * 2) {
            tap.push(block, block, block);
        }
        // A gap that crosses into the fourth part and fills it exactly.
        tap.push_silence(1500);
        let result = recorder.stop();
        assert_eq!(result.error, None);
        assert_eq!(result.seconds, 4000.0 / 48_000.0);
        let parts = ["", "-2", "-3", "-4"].map(|suffix| read_all(&result.folder, suffix));
        for track in 0..3 {
            let whole: Vec<i32> = parts
                .iter()
                .flat_map(|p| p[track].iter().copied())
                .collect();
            assert!(parts.iter().all(|p| p[track].len() == 1000));
            assert!(
                whole[..2500].windows(2).all(|w| w[0] < w[1]),
                "a frame is lost or doubled"
            );
            assert!(whole[2500..].iter().all(|&s| s == 0));
        }
        assert!(!result.folder.join("giong-5.wav").exists(), "no empty part");
    }

    #[test]
    fn real_limit_fits_in_a_wav_file() {
        let bytes = Options::default().file_frames * 6;
        assert!((3_890_000_000..=3_900_000_000).contains(&bytes));
    }

    /// If the app dies, the files are good up to the last refresh.
    #[test]
    fn header_is_refreshed_while_recording() {
        let dir = tempfile::tempdir().unwrap();
        let options = Options {
            refresh_frames: 1000,
            ..Options::default()
        };
        let (recorder, mut tap) =
            Recorder::start_with(dir.path(), options, Box::new(create_file)).unwrap();
        push_value(&mut tap, 2400, 0.5);
        let path = recorder.folder().join("tron.wav");
        wait_until("a refreshed header", || {
            hound::WavReader::open(&path).is_ok_and(|r| r.duration() >= 1000)
        });
        drop(recorder);
        assert_eq!(
            read(&path).len(),
            2400,
            "dropping the recorder finishes the files"
        );
    }

    #[test]
    fn same_second_folder() {
        let dir = tempfile::tempdir().unwrap();
        let name = "2026-12-25 20-00-00";
        let folders = [0; 3].map(|_| create_folder(dir.path(), name).unwrap());
        assert_eq!(folders[0], dir.path().join(name));
        assert_eq!(folders[1], dir.path().join(format!("{name} (2)")));
        assert_eq!(folders[2], dir.path().join(format!("{name} (3)")));
        assert!(folders.iter().all(|f| f.is_dir()));

        let (first, _tap) = Recorder::start(dir.path()).unwrap();
        let (second, _tap) = Recorder::start(dir.path()).unwrap();
        assert_ne!(first.stop().folder, second.stop().folder);
    }

    #[test]
    fn folder_is_named_after_the_time() {
        let name = folder_name();
        let shape: String = name
            .chars()
            .map(|c| if c.is_ascii_digit() { '0' } else { c })
            .collect();
        assert_eq!(shape, "0000-00-00 00-00-00");
        assert!(name.as_str() > "2026-12");
    }

    #[test]
    fn missing_folder_is_created_and_a_bad_one_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (recorder, _tap) = Recorder::start(&dir.path().join("Music/KaraokeStudio")).unwrap();
        assert!(recorder.stop().folder.is_dir());

        let file = dir.path().join("file");
        std::fs::write(&file, "x").unwrap();
        assert!(matches!(
            Recorder::start(&file),
            Err(RecordError::CreateFolder(_))
        ));
    }

    /// The tap may outlive the recorder, as the engine lets go of it later.
    #[test]
    fn tap_after_stop_is_harmless() {
        let dir = tempfile::tempdir().unwrap();
        let (recorder, mut tap) = Recorder::start(dir.path()).unwrap();
        push_value(&mut tap, 100, 0.5);
        let result = recorder.stop();
        push_value(&mut tap, 48_000 * 6, 0.5);
        assert_eq!(read(&result.folder.join("tron.wav")).len(), 100);
    }
}
