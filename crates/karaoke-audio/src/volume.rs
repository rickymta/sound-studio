//! Follows Windows volumes that would otherwise have no effect: that of CABLE Input, so the
//! volume and mute keys keep working while it is the default speaker, and that of an output the
//! app has to itself, where Windows leaves a volume without hardware support to the app.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use karaoke_dsp::params::db_to_gain;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::HSTRING;

use crate::core::{AtomicF32, Shared};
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

/// Which parts of a device's volume the app must apply itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Missing {
    level: bool,
    mute: bool,
}

/// Everything: VB-CABLE applies nothing, as measured.
pub(crate) const ALL: Missing = Missing {
    level: true,
    mute: true,
};

const HARDWARE_VOLUME: u32 = 1;
const HARDWARE_MUTE: u32 = 2;

impl Missing {
    fn from_hardware(support: u32) -> Option<Self> {
        let missing = Self {
            level: support & HARDWARE_VOLUME == 0,
            mute: support & HARDWARE_MUTE == 0,
        };
        (missing.level || missing.mute).then_some(missing)
    }
}

/// What an exclusive stream to this device goes without; `None` if its hardware does it all.
pub(crate) fn missing_when_exclusive(device_id: &str) -> Result<Option<Missing>, AudioError> {
    let _com = ComGuard::new();
    let endpoint = open(&HSTRING::from(device_id))?;
    // SAFETY: plain call on a live object.
    let support = unsafe { endpoint.QueryHardwareSupport() }?;
    Ok(Missing::from_hardware(support))
}

/// Keeps `level` at the device's volume. It is right already when this returns.
pub(crate) fn follow_volume(
    device_id: &str,
    missing: Missing,
    shared: Arc<Shared>,
    level: fn(&Shared) -> &AtomicF32,
) -> Result<VolumeFollow, AudioError> {
    let id = HSTRING::from(device_id);
    {
        let _com = ComGuard::new();
        level(&shared).set(read(&open(&id)?, missing)?);
    }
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
                match endpoint.as_ref().map(|e| read(e, missing)) {
                    Some(Ok(gain)) => level(&shared).set(gain),
                    // The device is gone or not back yet; keep the last level.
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

fn read(endpoint: &IAudioEndpointVolume, missing: Missing) -> windows::core::Result<f32> {
    // SAFETY: plain calls on a live object.
    let (muted, scalar, db) = unsafe {
        (
            endpoint.GetMute()?.as_bool(),
            endpoint.GetMasterVolumeLevelScalar()?,
            endpoint.GetMasterVolumeLevel()?,
        )
    };
    Ok(gain(missing, muted, scalar, db))
}

fn gain(missing: Missing, muted: bool, scalar: f32, db: f32) -> f32 {
    // At the very bottom Windows still reports a level that can be heard.
    if missing.mute && muted || missing.level && scalar <= 0.0 {
        0.0
    } else if missing.level {
        db_to_gain(db.min(0.0))
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mute_and_zero_are_silent() {
        assert_eq!(gain(ALL, true, 1.0, 0.0), 0.0);
        assert_eq!(gain(ALL, false, 0.0, -60.0), 0.0);
        assert_eq!(gain(ALL, false, 1.0, 0.0), 1.0);
        assert!((gain(ALL, false, 0.5, -10.5) - 0.2985).abs() < 1e-3);
        assert_eq!(gain(ALL, false, 1.0, 6.0), 1.0);
    }

    #[test]
    fn only_what_the_hardware_does_not_do_is_applied() {
        assert_eq!(
            Missing::from_hardware(HARDWARE_VOLUME | HARDWARE_MUTE),
            None
        );
        assert_eq!(Missing::from_hardware(0), Some(ALL));
        let mute_only = Missing::from_hardware(HARDWARE_VOLUME).unwrap();
        assert_eq!(gain(mute_only, false, 0.5, -10.5), 1.0);
        assert_eq!(gain(mute_only, true, 0.5, -10.5), 0.0);
        let level_only = Missing::from_hardware(HARDWARE_MUTE).unwrap();
        assert!(gain(level_only, true, 0.5, -10.5) < 0.3);
        assert!(gain(level_only, true, 0.5, -10.5) > 0.0);
    }

    #[test]
    #[ignore = "needs audio hardware"]
    fn prints_what_exclusive_streams_go_without() {
        for device in crate::devices::list_devices().unwrap() {
            if device.direction == crate::devices::Direction::Render {
                println!("{}: {:?}", device.name, missing_when_exclusive(&device.id));
            }
        }
    }
}
