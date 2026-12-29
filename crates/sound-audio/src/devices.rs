//! Lists the audio devices and holds the rules for which ones to use and how to open them.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use wasapi::{Device, DeviceEnumerator, DeviceEventCallbacks, WasapiError};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_EnumeratorName;
use windows::Win32::Foundation::{ERROR_NOT_FOUND, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_RESOURCES_INVALIDATED,
    AUDCLNT_E_UNSUPPORTED_FORMAT,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, STGM_READ,
};
use windows::core::GUID;

/// Period Windows uses when a device does not tell its own.
const USUAL_PERIOD_MS: f32 = 10.0;
/// Longest shared period that is still short enough to sing with.
pub(crate) const SHARED_PERIOD_LIMIT_MS: f32 = 5.0;
/// Plugging one device in makes Windows send many notifications; they are reported together.
const CHANGE_WINDOW: Duration = Duration::from_millis(200);

/// The own driver marks its speaker with this, set to 1. People can rename a device, but not this.
pub const OWN_SPEAKER: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x6e3c0b5a_9d47_4c1e_8f62_2a7b51d0c983),
    pid: 2,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceKind {
    Normal,
    /// The playback end of VB-CABLE: what other apps play into.
    CableInput,
    /// The recording end of VB-CABLE: where the music comes from.
    CableOutput,
    /// The speaker of SoundStudio's own driver: other apps play into it, and it is recorded.
    OwnSpeaker,
    FxSound,
    Bluetooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Capture,
    Render,
}

impl From<Direction> for wasapi::Direction {
    fn from(direction: Direction) -> Self {
        match direction {
            Direction::Capture => Self::Capture,
            Direction::Render => Self::Render,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub direction: Direction,
    pub kind: DeviceKind,
    pub is_default: bool,
    pub shared_min_ms: f32,
    pub exclusive_min_ms: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpenMode {
    SharedLowLatency,
    Exclusive,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AudioError {
    #[error("the device is no longer available")]
    DeviceGone,
    #[error("the device has no format this app can use")]
    FormatUnsupported,
    #[error("another app has taken the device for itself")]
    InUse,
    #[error("a {0:?} device cannot be used here")]
    Forbidden(DeviceKind),
    #[error("{0}")]
    Windows(String),
}

impl From<windows::core::Error> for AudioError {
    fn from(error: windows::core::Error) -> Self {
        match error.code() {
            AUDCLNT_E_DEVICE_INVALIDATED | AUDCLNT_E_RESOURCES_INVALIDATED => Self::DeviceGone,
            code if code == ERROR_NOT_FOUND.to_hresult() => Self::DeviceGone,
            AUDCLNT_E_DEVICE_IN_USE => Self::InUse,
            AUDCLNT_E_UNSUPPORTED_FORMAT => Self::FormatUnsupported,
            code => Self::Windows(format!("{} ({:#010x})", error.message(), code.0)),
        }
    }
}

impl From<WasapiError> for AudioError {
    fn from(error: WasapiError) -> Self {
        match error {
            WasapiError::Windows(e) | WasapiError::RegisterNotifications(e) => e.into(),
            WasapiError::UnsupportedFormat | WasapiError::UnsupportedSubformat(_) => {
                Self::FormatUnsupported
            }
            other => Self::Windows(other.to_string()),
        }
    }
}

/// Keeps COM running on this thread. Declare it before any COM object, so it is dropped last.
pub(crate) struct ComGuard {
    owned: bool,
}

impl ComGuard {
    pub(crate) fn new() -> Self {
        // SAFETY: always allowed; every success is balanced by the drop. The one expected failure
        // is a thread that already runs COM its own way, and then COM is usable as it is.
        let owned = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        Self { owned }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: balances the successful call in `new`, on the same thread because the guard
            // only ever lives in a local variable.
            unsafe { CoUninitialize() };
        }
    }
}

/// Every device that is plugged in and enabled.
pub fn list_devices() -> Result<Vec<DeviceInfo>, AudioError> {
    let _com = ComGuard::new();
    let enumerator = DeviceEnumerator::new()?;
    let mut devices = Vec::new();
    for direction in [Direction::Capture, Direction::Render] {
        // There is no default when there are no devices, which is not an error here.
        let default = enumerator
            .get_default_device(direction.into())
            .and_then(|d| d.get_id())
            .ok();
        let collection = enumerator.get_device_collection(direction.into())?;
        // A device can vanish while it is being read; that must not hide the others.
        devices.extend(
            collection
                .into_iter()
                .flatten()
                .filter_map(|d| describe(&d, direction, default.as_deref()).ok()),
        );
    }
    Ok(devices)
}

fn describe(
    device: &Device,
    direction: Direction,
    default: Option<&str>,
) -> Result<DeviceInfo, AudioError> {
    let id = device.get_id()?;
    let name = device.get_friendlyname()?;
    let kind = if is_own_speaker(device) {
        DeviceKind::OwnSpeaker
    } else {
        classify(&name, &enumerator_name(device).unwrap_or_default())
    };
    let (shared_min_ms, exclusive_min_ms) =
        shortest_periods(device).unwrap_or((USUAL_PERIOD_MS, USUAL_PERIOD_MS));
    Ok(DeviceInfo {
        is_default: default == Some(id.as_str()),
        id,
        name,
        direction,
        kind: kind_for(kind, direction),
        shared_min_ms,
        exclusive_min_ms,
    })
}

/// The bus the device hangs on, such as `USB`, `HDAUDIO` or `BTHENUM`.
fn enumerator_name(device: &Device) -> windows::core::Result<String> {
    Ok(property(device, &PKEY_Device_EnumeratorName)?.to_string())
}

fn is_own_speaker(device: &Device) -> bool {
    property(device, &OWN_SPEAKER).is_ok_and(|value| u32::try_from(&value) == Ok(1))
}

fn property(device: &Device, key: &PROPERTYKEY) -> windows::core::Result<PROPVARIANT> {
    // SAFETY: plain property reads on a live device; the returned value frees itself.
    unsafe {
        device
            .as_immdevice()
            .OpenPropertyStore(STGM_READ)?
            .GetValue(key)
    }
}

/// Shortest shared and exclusive periods, in milliseconds.
fn shortest_periods(device: &Device) -> Result<(f32, f32), AudioError> {
    let client = device.get_iaudioclient()?;
    let (usual, exclusive) = client.get_device_period()?;
    let shared = client.get_mixformat().and_then(|format| {
        let period = client.get_shared_mode_engine_period(&format)?;
        Ok(period.min as f32 * 1000.0 / format.get_samplespersec() as f32)
    });
    let ms = |hns: i64| hns as f32 / 10_000.0;
    Ok((shared.unwrap_or(ms(usual)), ms(exclusive)))
}

/// Recognises devices that need special treatment. `enumerator` is the bus they hang on.
pub fn classify(name: &str, enumerator: &str) -> DeviceKind {
    let lower = name.to_lowercase();
    if lower.contains("vb-audio") && lower.contains("cable") {
        // The part before the bracket names the end; the bracket names the driver.
        let end = lower.split('(').next().unwrap_or_default();
        if end.contains("output") {
            DeviceKind::CableOutput
        } else {
            DeviceKind::CableInput
        }
    } else if lower.contains("fxsound") {
        DeviceKind::FxSound
    } else if ["BTHENUM", "BTHHFENUM"]
        .iter()
        .any(|bus| enumerator.eq_ignore_ascii_case(bus))
    {
        DeviceKind::Bluetooth
    } else {
        DeviceKind::Normal
    }
}

/// VB-CABLE's second playback end, whose name differs between versions.
pub fn has_16_channels(name: &str) -> bool {
    name.to_lowercase().replace(' ', "").contains("16ch")
}

/// Which end of the cable a device is follows from its direction, even when it was renamed.
fn kind_for(kind: DeviceKind, direction: Direction) -> DeviceKind {
    match (kind, direction) {
        (DeviceKind::CableInput | DeviceKind::CableOutput, Direction::Capture) => {
            DeviceKind::CableOutput
        }
        (DeviceKind::CableInput | DeviceKind::CableOutput, Direction::Render) => {
            DeviceKind::CableInput
        }
        _ => kind,
    }
}

/// Shared leaves the device usable for other apps, so it wins whenever it is quick enough.
pub fn choose_output_mode(shared_min_ms: f32, always_shared: bool) -> OpenMode {
    if always_shared || shared_min_ms <= SHARED_PERIOD_LIMIT_MS {
        OpenMode::SharedLowLatency
    } else {
        OpenMode::Exclusive
    }
}

/// The default microphone if it is a real one, otherwise the first real one.
pub fn suggest_mic(d: &[DeviceInfo]) -> Option<&DeviceInfo> {
    let mut real = d
        .iter()
        .filter(|d| d.direction == Direction::Capture && d.kind == DeviceKind::Normal);
    real.clone().find(|d| d.is_default).or_else(|| real.next())
}

/// The default output, unless playing to it would loop the sound back into the app.
pub fn suggest_output(d: &[DeviceInfo]) -> Option<&DeviceInfo> {
    d.iter().find(|d| {
        d.direction == Direction::Render
            && d.is_default
            && matches!(d.kind, DeviceKind::Normal | DeviceKind::Bluetooth)
    })
}

/// Watches the device list until it is dropped.
pub struct DeviceWatch {
    signals: Sender<Signal>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for DeviceWatch {
    fn drop(&mut self) {
        let _ = self.signals.send(Signal::Stop);
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            let _ = worker.join();
        }
    }
}

enum Signal {
    Changed,
    Stop,
}

/// Calls `on_change` shortly after devices come, go, or become the default. The call comes from
/// a thread of its own, so it may take its time and may call `list_devices`.
pub fn watch_devices(on_change: Box<dyn Fn() + Send + Sync>) -> Result<DeviceWatch, AudioError> {
    let (signals, received) = mpsc::channel();
    let (ready, registered) = mpsc::channel();
    let from_windows = signals.clone();
    let worker = thread::Builder::new()
        .name("device-watch".to_owned())
        .spawn(move || {
            let _com = ComGuard::new();
            let registration = DeviceEnumerator::new()
                .and_then(|e| e.register_notification_callback(callbacks(&from_windows)));
            match registration {
                Ok(_registration) => {
                    let _ = ready.send(Ok(()));
                    report_changes(&received, CHANGE_WINDOW, &*on_change);
                }
                Err(e) => {
                    let _ = ready.send(Err(AudioError::from(e)));
                }
            }
        })
        .map_err(|e| AudioError::Windows(e.to_string()))?;
    let watch = DeviceWatch {
        signals,
        worker: Some(worker),
    };
    registered
        .recv()
        .unwrap_or_else(|_| Err(AudioError::Windows("the device watch stopped".to_owned())))?;
    Ok(watch)
}

fn callbacks(signals: &Sender<Signal>) -> DeviceEventCallbacks {
    let mut callbacks = DeviceEventCallbacks::new();
    let changed = |signals: &Sender<Signal>| {
        let signals = signals.clone();
        move || {
            let _ = signals.send(Signal::Changed);
        }
    };
    let (state, added) = (changed(signals), changed(signals));
    let (removed, default) = (changed(signals), changed(signals));
    callbacks.set_device_state_callback(move |_, _| state());
    callbacks.set_device_added_callback(move |_| added());
    callbacks.set_device_removed_callback(move |_| removed());
    callbacks.set_default_device_callback(move |_, _, _| default());
    callbacks
}

/// Calls `on_change` once per burst of changes, `window` after the burst began.
fn report_changes(signals: &Receiver<Signal>, window: Duration, on_change: &dyn Fn()) {
    while let Ok(Signal::Changed) = signals.recv() {
        let deadline = Instant::now() + window;
        loop {
            match signals.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Signal::Changed) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        on_change();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn device(name: &str, direction: Direction, kind: DeviceKind, is_default: bool) -> DeviceInfo {
        DeviceInfo {
            id: name.to_owned(),
            name: name.to_owned(),
            direction,
            kind,
            is_default,
            shared_min_ms: 10.0,
            exclusive_min_ms: 3.0,
        }
    }

    #[test]
    fn classifies_real_names() {
        for (name, enumerator, kind) in [
            (
                "CABLE Input (VB-Audio Virtual Cable)",
                "ROOT",
                DeviceKind::CableInput,
            ),
            (
                "SoundStudio (VB-Audio Virtual Cable)",
                "",
                DeviceKind::CableInput,
            ),
            (
                "CABLE In 16ch (VB-Audio Virtual Cable)",
                "ROOT",
                DeviceKind::CableInput,
            ),
            (
                "CABLE Output (VB-Audio Virtual Cable)",
                "ROOT",
                DeviceKind::CableOutput,
            ),
            (
                "FxSound Speakers (FxSound Audio Enhancer)",
                "ROOT",
                DeviceKind::FxSound,
            ),
            ("Headphones (WH-1000XM4)", "BTHENUM", DeviceKind::Bluetooth),
            ("Headset (WH-1000XM4)", "BTHHFENUM", DeviceKind::Bluetooth),
            ("Microphone (fifine Microphone)", "USB", DeviceKind::Normal),
            (
                "Speakers (High Definition Audio Device)",
                "HDAUDIO",
                DeviceKind::Normal,
            ),
        ] {
            assert_eq!(classify(name, enumerator), kind, "{name}");
        }
    }

    /// The user can rename an endpoint, so the name alone may hide which end of the cable it is.
    #[test]
    fn direction_settles_which_end_of_the_cable() {
        let kind = classify("Microphone (VB-Audio Virtual Cable)", "ROOT");
        assert_eq!(kind_for(kind, Direction::Capture), DeviceKind::CableOutput);
        assert_eq!(kind_for(kind, Direction::Render), DeviceKind::CableInput);
        // The name this app gives the recording end does not say "output".
        let kind = classify(
            "SoundStudio (không phải micro) (VB-Audio Virtual Cable)",
            "ROOT",
        );
        assert_eq!(kind_for(kind, Direction::Capture), DeviceKind::CableOutput);
        assert_eq!(
            kind_for(DeviceKind::Normal, Direction::Capture),
            DeviceKind::Normal
        );
    }

    #[test]
    fn short_shared_period_stays_shared() {
        assert_eq!(choose_output_mode(2.67, false), OpenMode::SharedLowLatency);
        assert_eq!(choose_output_mode(5.0, false), OpenMode::SharedLowLatency);
        assert_eq!(choose_output_mode(10.0, false), OpenMode::Exclusive);
        assert_eq!(choose_output_mode(10.0, true), OpenMode::SharedLowLatency);
    }

    #[test]
    fn suggests_default_mic_when_it_is_real() {
        let list = [
            device("speaker", Direction::Render, DeviceKind::Normal, false),
            device("first", Direction::Capture, DeviceKind::Normal, false),
            device("second", Direction::Capture, DeviceKind::Normal, true),
        ];
        assert_eq!(suggest_mic(&list).unwrap().name, "second");
    }

    #[test]
    fn suggests_first_real_mic_when_default_is_the_cable() {
        let list = [
            device("cable", Direction::Capture, DeviceKind::CableOutput, true),
            device("first", Direction::Capture, DeviceKind::Normal, false),
            device("second", Direction::Capture, DeviceKind::Normal, false),
        ];
        assert_eq!(suggest_mic(&list).unwrap().name, "first");
        assert!(suggest_mic(&list[..1]).is_none());
    }

    #[test]
    fn suggests_only_a_usable_default_output() {
        for (kind, usable) in [
            (DeviceKind::Normal, true),
            (DeviceKind::Bluetooth, true),
            (DeviceKind::FxSound, false),
            (DeviceKind::CableInput, false),
        ] {
            let list = [
                device("mic", Direction::Capture, DeviceKind::Normal, true),
                device("other", Direction::Render, DeviceKind::Normal, false),
                device("default", Direction::Render, kind, true),
            ];
            let name = suggest_output(&list).map(|d| d.name.as_str());
            assert_eq!(name, usable.then_some("default"), "{kind:?}");
        }
    }

    #[test]
    fn a_burst_of_changes_is_reported_once() {
        let (changes, from_windows) = mpsc::channel();
        let (reports, reported) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            report_changes(&from_windows, Duration::from_millis(100), &|| {
                reports.send(Instant::now()).unwrap();
            });
        });
        for _ in 0..5 {
            changes.send(Signal::Changed).unwrap();
        }
        reported.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(reported.recv_timeout(Duration::from_millis(300)).is_err());
        changes.send(Signal::Changed).unwrap();
        reported.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(changes);
        worker.join().unwrap();
    }

    #[test]
    fn windows_errors_get_a_meaning() {
        use windows::Win32::Foundation::{E_FAIL, ERROR_NOT_FOUND};
        use windows::Win32::Media::Audio::{
            AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_UNSUPPORTED_FORMAT,
        };
        let convert = |code| AudioError::from(windows::core::Error::from_hresult(code));
        assert_eq!(
            convert(AUDCLNT_E_DEVICE_INVALIDATED),
            AudioError::DeviceGone
        );
        assert_eq!(
            convert(ERROR_NOT_FOUND.to_hresult()),
            AudioError::DeviceGone
        );
        assert_eq!(convert(AUDCLNT_E_DEVICE_IN_USE), AudioError::InUse);
        assert_eq!(
            convert(AUDCLNT_E_UNSUPPORTED_FORMAT),
            AudioError::FormatUnsupported
        );
        assert!(matches!(convert(E_FAIL), AudioError::Windows(_)));
    }

    #[test]
    #[ignore = "needs audio hardware"]
    fn prints_devices() {
        let devices = list_devices().unwrap();
        assert!(!devices.is_empty());
        for d in devices {
            println!("{d:?}");
        }
    }

    #[test]
    #[ignore = "needs audio hardware"]
    fn reads_the_bus_of_every_device() {
        let _com = ComGuard::new();
        let enumerator = DeviceEnumerator::new().unwrap();
        for direction in [Direction::Capture, Direction::Render] {
            let devices = enumerator.get_device_collection(direction.into()).unwrap();
            for device in devices.into_iter().flatten() {
                let bus = enumerator_name(&device).unwrap();
                println!("{bus}: {}", device.get_friendlyname().unwrap());
                assert!(!bus.is_empty());
            }
        }
    }
}
