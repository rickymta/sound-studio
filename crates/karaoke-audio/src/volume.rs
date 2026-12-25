//! Follows the Windows volume of CABLE Input, so the volume and mute keys keep working while it
//! is the default speaker.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use karaoke_dsp::params::db_to_gain;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::HSTRING;

use crate::core::Shared;
use crate::devices::{AudioError, ComGuard};

const EVERY: Duration = Duration::from_millis(20);

/// Follows the volume until it is dropped.
pub(crate) struct VolumeFollow {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for VolumeFollow {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(crate) fn follow_volume(
    device_id: &str,
    shared: Arc<Shared>,
) -> Result<VolumeFollow, AudioError> {
    let id = HSTRING::from(device_id);
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let worker = thread::Builder::new()
        .name("volume".to_owned())
        .spawn(move || {
            let _com = ComGuard::new();
            let mut endpoint = None;
            while !stopping.load(Ordering::Relaxed) {
                if endpoint.is_none() {
                    endpoint = open(&id).ok();
                }
                match endpoint.as_ref().map(read) {
                    Some(Ok(gain)) => shared.windows_volume.set(gain),
                    // The cable is gone or not back yet; keep the last level.
                    Some(Err(_)) => endpoint = None,
                    None => {}
                }
                thread::sleep(EVERY);
            }
        })
        .map_err(|e| AudioError::Windows(e.to_string()))?;
    Ok(VolumeFollow {
        stop,
        worker: Some(worker),
    })
}

fn open(id: &HSTRING) -> windows::core::Result<IAudioEndpointVolume> {
    // SAFETY: COM runs on this thread, and the id outlives the calls.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices.GetDevice(id)?.Activate(CLSCTX_ALL, None)
    }
}

fn read(endpoint: &IAudioEndpointVolume) -> windows::core::Result<f32> {
    // SAFETY: plain calls on a live object.
    let (muted, scalar, db) = unsafe {
        (
            endpoint.GetMute()?.as_bool(),
            endpoint.GetMasterVolumeLevelScalar()?,
            endpoint.GetMasterVolumeLevel()?,
        )
    };
    Ok(gain(muted, scalar, db))
}

fn gain(muted: bool, scalar: f32, db: f32) -> f32 {
    // At the very bottom Windows still reports a level that can be heard.
    if muted || scalar <= 0.0 {
        0.0
    } else {
        db_to_gain(db.min(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mute_and_zero_are_silent() {
        assert_eq!(gain(true, 1.0, 0.0), 0.0);
        assert_eq!(gain(false, 0.0, -60.0), 0.0);
        assert_eq!(gain(false, 1.0, 0.0), 1.0);
        assert!((gain(false, 0.5, -10.5) - 0.2985).abs() < 1e-3);
        assert_eq!(gain(false, 1.0, 6.0), 1.0);
    }
}
