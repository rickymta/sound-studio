//! Takes the sound of a phone from DeckStudio, which sends it here through a named pipe. That way
//! it stays apart from the music, which comes through the virtual cable.
//!
//! A sender opens the pipe, writes `HELLO`, then 16-bit samples: one channel, 48 kHz, 10 ms at a
//! time. The pipe exists only while the phone is wanted, so opening it is also the question
//! whether it is.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use rtrb::Producer;
use windows::Win32::Foundation::{
    ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, WAIT_EVENT, WAIT_OBJECT_0,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND, ReadFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects,
};
use windows::core::{Error, HRESULT, HSTRING, Result};

use crate::devices::AudioError;

pub const PHONE_PIPE: &str = r"\\.\pipe\SoundStudio-phone";
/// Names the format as well: another one gets another number.
pub const HELLO: [u8; 8] = *b"DSMIC1\0\0";

/// Turns what arrives, in pieces of any length, into samples.
#[derive(Default)]
struct Intake {
    greeted: usize,
    half: Option<u8>,
}

impl Intake {
    /// False when the sender does not speak this format.
    fn take(&mut self, mut bytes: &[u8], mut sample: impl FnMut(f32)) -> bool {
        while self.greeted < HELLO.len() {
            let Some((first, rest)) = bytes.split_first() else {
                return true;
            };
            if *first != HELLO[self.greeted] {
                return false;
            }
            self.greeted += 1;
            bytes = rest;
        }
        for &byte in bytes {
            match self.half.take() {
                None => self.half = Some(byte),
                Some(low) => sample(f32::from(i16::from_le_bytes([low, byte])) / 32_768.0),
            }
        }
        true
    }
}

fn event() -> Result<OwnedHandle> {
    // SAFETY: no pointers are passed, and the new handle gets exactly one owner.
    unsafe { CreateEventW(None, true, false, None).map(|h| OwnedHandle::from_raw_handle(h.0)) }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// The receiving end. Dropping it closes the pipe and waits until that is done.
pub struct PhoneLink {
    connected: Arc<AtomicBool>,
    stop: Arc<OwnedHandle>,
    worker: Option<JoinHandle<()>>,
}

impl PhoneLink {
    pub fn open(producer: Producer<f32>) -> std::result::Result<Self, AudioError> {
        Self::open_at(PHONE_PIPE, producer).map_err(|e| AudioError::Windows(e.to_string()))
    }

    fn open_at(name: &str, producer: Producer<f32>) -> Result<Self> {
        // SAFETY: the name outlives the call, and the handle is checked before it gets its owner.
        // Default security: only this user, and never another computer.
        let pipe = unsafe {
            let pipe = CreateNamedPipeW(
                &HSTRING::from(name),
                PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                19_200,
                0,
                None,
            );
            if pipe.is_invalid() {
                return Err(Error::from_thread());
            }
            OwnedHandle::from_raw_handle(pipe.0)
        };
        let stop = Arc::new(event()?);
        let ready = event()?;
        let connected = Arc::new(AtomicBool::new(false));
        let mut receiver = Receiver {
            pipe,
            ready,
            stop: stop.clone(),
            connected: connected.clone(),
            producer,
        };
        let worker = thread::Builder::new()
            .name("phone".to_owned())
            .spawn(move || {
                // Ends when told to stop, or when Windows takes the pipe away.
                while receiver.one_sender().is_some() {}
                receiver.connected.store(false, Ordering::Relaxed);
            })
            .map_err(|_| Error::from_thread())?;
        Ok(Self {
            connected,
            stop,
            worker: Some(worker),
        })
    }

    /// Whether a phone is sending.
    pub fn connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }
}

impl Drop for PhoneLink {
    fn drop(&mut self) {
        // SAFETY: the event is alive as long as `self.stop`.
        let _ = unsafe { SetEvent(raw(&self.stop)) };
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Receiver {
    pipe: OwnedHandle,
    ready: OwnedHandle,
    stop: Arc<OwnedHandle>,
    connected: Arc<AtomicBool>,
    producer: Producer<f32>,
}

/// How something that takes time ended.
enum End {
    Done(usize),
    Failed,
    Stopped,
}

impl Receiver {
    /// Serves one sender from its arrival until it leaves. `None` when this was the last.
    fn one_sender(&mut self) -> Option<()> {
        // SAFETY: `wait_for` returns only once Windows no longer uses `overlapped`.
        let arrived = self.wait_for(|pipe, overlapped| unsafe {
            match ConnectNamedPipe(pipe, Some(overlapped)) {
                // It was faster than this call. Windows sets no event then.
                Err(e) if e.code() == HRESULT::from_win32(ERROR_PIPE_CONNECTED.0) => {
                    SetEvent((*overlapped).hEvent)
                }
                result => result,
            }
        });
        if !matches!(arrived, End::Done(_)) {
            return None;
        }
        let mut intake = Intake::default();
        let mut bytes = [0; 1920];
        let end = loop {
            // SAFETY: `wait_for` returns only once Windows no longer uses either.
            let read = self.wait_for(|pipe, overlapped| unsafe {
                ReadFile(pipe, Some(&mut bytes), None, Some(overlapped))
            });
            let End::Done(count) = read else {
                break read;
            };
            // Full only while no output is open; what is lost then would be dropped anyway.
            let known = intake.take(&bytes[..count], |x| {
                let _ = self.producer.push(x);
            });
            if !known {
                break End::Failed;
            }
            let greeted = intake.greeted == HELLO.len();
            self.connected.store(greeted, Ordering::Relaxed);
        };
        self.connected.store(false, Ordering::Relaxed);
        // SAFETY: the pipe is open and nothing is waiting on it.
        let _ = unsafe { DisconnectNamedPipe(raw(&self.pipe)) };
        (!matches!(end, End::Stopped)).then_some(())
    }

    fn wait_for(&self, begin: impl FnOnce(HANDLE, *mut OVERLAPPED) -> Result<()>) -> End {
        let pipe = raw(&self.pipe);
        let mut overlapped = OVERLAPPED {
            hEvent: raw(&self.ready),
            ..Default::default()
        };
        // SAFETY: both events and the pipe are alive. `overlapped` stays in place, and every way
        // out after a start goes through `GetOverlappedResult`, which waits until Windows has
        // let go of it.
        unsafe {
            let _ = ResetEvent(raw(&self.ready));
            if let Err(e) = begin(pipe, &mut overlapped)
                && e.code() != HRESULT::from_win32(ERROR_IO_PENDING.0)
            {
                return End::Failed;
            }
            // `stop` first: with both set, it wins.
            let woken =
                WaitForMultipleObjects(&[raw(&self.stop), raw(&self.ready)], false, INFINITE);
            let done = woken == WAIT_EVENT(WAIT_OBJECT_0.0 + 1);
            if !done {
                let _ = CancelIoEx(pipe, Some(&overlapped));
            }
            let mut count = 0;
            let result = GetOverlappedResult(pipe, &overlapped, &mut count, true);
            match (done, result) {
                (false, _) => End::Stopped,
                (true, Ok(())) => End::Done(count as usize),
                (true, Err(_)) => End::Failed,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::{Consumer, RingBuffer};
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::time::{Duration, Instant};

    #[test]
    fn samples_come_whole_out_of_any_pieces() {
        let mut sent = HELLO.to_vec();
        for x in [0_i16, 16_384, -32_768] {
            sent.extend(x.to_le_bytes());
        }
        for size in 1..=sent.len() {
            let mut intake = Intake::default();
            let mut got = Vec::new();
            for piece in sent.chunks(size) {
                assert!(intake.take(piece, |x| got.push(x)));
            }
            assert_eq!(got, [0.0, 0.5, -1.0], "pieces of {size}");
        }
        assert!(!Intake::default().take(b"DSMIC2\0\0", |_| panic!("not a sample")));
    }

    fn link(name: &str) -> (String, PhoneLink, Consumer<f32>) {
        let name = format!(r"\\.\pipe\SoundStudio-test-{name}-{}", std::process::id());
        let (producer, consumer) = RingBuffer::new(48_000);
        let link = PhoneLink::open_at(&name, producer).unwrap();
        (name, link, consumer)
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(5), "never {what}");
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn sender(name: &str) -> File {
        let mut file = None;
        until("open", || {
            file = OpenOptions::new().write(true).open(name).ok();
            file.is_some()
        });
        file.unwrap()
    }

    #[test]
    fn one_phone_after_another() {
        let (name, link, mut heard) = link("again");
        assert!(!link.connected());
        for level in [0x2000_i16, 0x4000] {
            let mut phone = sender(&name);
            phone.write_all(&HELLO).unwrap();
            phone.write_all(&level.to_le_bytes().repeat(480)).unwrap();
            until("heard", || heard.slots() == 480);
            assert!(link.connected());
            while let Ok(x) = heard.pop() {
                assert_eq!(x, f32::from(level) / 32_768.0);
            }
            drop(phone);
            until("gone", || !link.connected());
        }
    }

    #[test]
    fn a_stranger_is_sent_away() {
        let (name, link, heard) = link("stranger");
        let mut stranger = sender(&name);
        stranger.write_all(&[7; 64]).unwrap();
        until("sent away", || stranger.write_all(&[7; 64]).is_err());
        assert!(!link.connected() && heard.slots() == 0);
        sender(&name).write_all(&HELLO).unwrap();
    }

    #[test]
    fn closing_never_hangs_and_takes_the_pipe_away() {
        let (name, waiting, _heard) = link("close");
        drop(waiting);
        assert!(File::open(&name).is_err());
        let (name, busy, _heard) = link("close-busy");
        let mut phone = sender(&name);
        phone.write_all(&HELLO).unwrap();
        until("connected", || busy.connected());
        drop(busy);
        assert!(phone.write_all(&[0; 960]).is_err());
    }
}
