//! The real sound and the real Windows behind the session's traits.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use sound_audio::devices::{AudioError, DeviceInfo, list_devices};
use sound_audio::engine::{AmbientWish, Engine, EngineConfig, EngineEvent, EngineStatus, Meters};
use sound_audio::recorder::{RecordError, RecordResult};
use sound_dsp::params::ParamStore;
use sound_routing::{Endpoints, Router, WindowsEndpoints, arm_runonce, disarm_runonce, state_file};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY, PowerRegisterSuspendResumeNotification,
    PowerUnregisterSuspendResumeNotification,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
};

use crate::session::{Audio, Rivals, Routing, Sound, TakeError};
use crate::store::Level;

pub struct RealAudio;

impl Audio for RealAudio {
    fn devices(&self) -> Result<Vec<DeviceInfo>, AudioError> {
        list_devices()
    }

    fn start(
        &self,
        config: &EngineConfig,
        params: Arc<ParamStore>,
    ) -> Result<Box<dyn Sound>, AudioError> {
        Ok(Box::new(RealSound(Engine::start(config, params)?)))
    }

    fn rivals(&self) -> Rivals {
        let mut rivals = Rivals::default();
        for name in running_programs() {
            match name.to_lowercase().as_str() {
                "fxsound.exe" => rivals.fxsound = true,
                "deckstudio-microphone.exe" => rivals.deckstudio_mic = true,
                _ => {}
            }
        }
        rivals
    }
}

struct RealSound(Engine);

impl Sound for RealSound {
    fn play(&mut self) {
        self.0.play();
    }
    fn close_output(&mut self) {
        self.0.close_output();
    }
    fn open_output(&mut self, id: &str, always_shared: bool) -> Result<(), AudioError> {
        self.0.open_output(id, always_shared)
    }
    fn reopen_mic(&mut self, id: &str) -> Result<(), AudioError> {
        self.0.reopen_mic(id)
    }
    fn close_mic(&mut self) {
        self.0.close_mic();
    }
    fn set_ambient(&mut self, wanted: &[AmbientWish]) {
        self.0.set_ambient(wanted);
    }
    fn ambient_live(&self) -> Vec<String> {
        self.0.ambient_live()
    }
    fn poll(&mut self) -> Vec<EngineEvent> {
        self.0.poll()
    }
    fn meters(&self) -> Meters {
        self.0.meters()
    }
    fn status(&self) -> EngineStatus {
        self.0.status()
    }
    fn record_start(&mut self, dir: &Path) -> Result<PathBuf, RecordError> {
        self.0.record_start(dir)
    }
    fn record_stop(&mut self) -> Option<RecordResult> {
        self.0.record_stop()
    }
    fn stop(self: Box<Self>) {
        self.0.stop();
    }
}

fn running_programs() -> Vec<String> {
    let mut names = Vec::new();
    // SAFETY: the entry has its size set as Windows requires, and the handle is closed once.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return names;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let name = &entry.szExeFile;
            let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            names.push(String::from_utf16_lossy(&name[..end]));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    names
}

const GUARD_SETTLES: Duration = Duration::from_millis(150);

/// The default speaker, with everything that gives it back should the app die.
pub struct RealRouting {
    router: Router<WindowsEndpoints>,
    guard_exe: PathBuf,
    guard: Option<Child>,
}

impl RealRouting {
    pub fn new() -> Self {
        let beside_app = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.join("sound-guard.exe")))
            .unwrap_or_default();
        Self {
            router: Router::new(WindowsEndpoints, state_file()),
            guard_exe: beside_app,
            guard: None,
        }
    }

    fn guard_runs(&mut self) -> bool {
        self.guard
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    /// Whether a guard is running, after starting one if there was none.
    fn keep_guard(&mut self) -> bool {
        if self.guard_runs() {
            return true;
        }
        self.guard = Command::new(&self.guard_exe)
            .args(["--pid", &std::process::id().to_string()])
            .spawn()
            .ok();
        // One that is blocked or lacks something it needs starts too, but ends at once.
        thread::sleep(GUARD_SETTLES);
        self.guard_runs()
    }

    /// Nothing is left to give back, so nobody has to watch.
    fn dismiss_guard(&mut self) {
        let _ = disarm_runonce();
        if let Some(mut guard) = self.guard.take() {
            let _ = guard.kill();
            let _ = guard.wait();
        }
    }
}

impl Routing for RealRouting {
    fn take(&mut self, cable: &str, fallback: &str) -> Result<(), TakeError> {
        if !self.guard_exe.is_file() || arm_runonce(&self.guard_exe).is_err() {
            return Err(TakeError::NoGuard);
        }
        if !self.keep_guard() {
            self.dismiss_guard();
            return Err(TakeError::NoGuard);
        }
        if self.router.take(cable, fallback).is_err() {
            let _ = self.restore();
            return Err(TakeError::Refused);
        }
        Ok(())
    }

    fn level(&self, id: &str) -> Option<Level> {
        let (volume, mute) = WindowsEndpoints.volume(id)?;
        Some(Level { volume, mute })
    }

    fn set_level(&mut self, id: &str, level: Level) {
        let _ = WindowsEndpoints.set_volume(id, level.volume, level.mute);
    }

    fn restore(&mut self) -> Result<(), String> {
        // On an error the guard and the entry at sign-in stay, as further chances.
        self.router.restore().map_err(|e| e.to_string())?;
        self.dismiss_guard();
        Ok(())
    }

    fn is_guarded(&mut self) -> bool {
        self.keep_guard()
    }

    fn is_ours(&self) -> bool {
        self.router.is_ours()
    }

    fn reclaim(&mut self) -> Result<(), String> {
        self.router.reclaim().map_err(|e| e.to_string())
    }

    fn set_fallback(&mut self, id: &str) {
        self.router.set_fallback(id);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    /// Just before the computer goes to sleep.
    Sleeps,
    /// Somebody is there; Windows also wakes up alone at night, which does not count.
    Woke,
}

type OnPower = Box<dyn Fn(Power) + Send + Sync>;

/// Calls a function when the computer goes to sleep and wakes up, until it is dropped.
pub struct SleepWatch {
    registration: HPOWERNOTIFY,
    callback: *mut OnPower,
}

// SAFETY: both fields are only touched again by the one drop, and the function is `Sync`.
unsafe impl Send for SleepWatch {}
// SAFETY: there are no methods that use a shared reference.
unsafe impl Sync for SleepWatch {}

unsafe extern "system" fn on_power(
    context: *const c_void,
    kind: u32,
    _setting: *const c_void,
) -> u32 {
    let power = match kind {
        PBT_APMSUSPEND => Some(Power::Sleeps),
        PBT_APMRESUMESUSPEND => Some(Power::Woke),
        _ => None,
    };
    if let Some(power) = power {
        // SAFETY: Windows passes back the pointer from `watch_sleep`, which lives until after
        // the registration has ended.
        let callback = unsafe { &*context.cast::<OnPower>() };
        callback(power);
    }
    0
}

pub fn watch_sleep(callback: OnPower) -> Option<SleepWatch> {
    let callback = Box::into_raw(Box::new(callback));
    let mut parameters = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(on_power),
        Context: callback.cast(),
    };
    let mut registration = std::ptr::null_mut();
    // SAFETY: Windows copies the parameters; the callback's memory outlives the registration.
    let result = unsafe {
        PowerRegisterSuspendResumeNotification(
            DEVICE_NOTIFY_CALLBACK,
            HANDLE((&raw mut parameters).cast()),
            &mut registration,
        )
    };
    if result.is_err() {
        // SAFETY: not registered, so nobody else has the pointer.
        drop(unsafe { Box::from_raw(callback) });
        return None;
    }
    Some(SleepWatch {
        registration: HPOWERNOTIFY(registration as isize),
        callback,
    })
}

impl Drop for SleepWatch {
    fn drop(&mut self) {
        // SAFETY: registered by `watch_sleep` and ended only here; this waits for a running
        // callback, so its memory can be freed afterwards.
        unsafe {
            let _ = PowerUnregisterSuspendResumeNotification(self.registration);
            drop(Box::from_raw(self.callback));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_running_programs() {
        let own = std::env::current_exe().unwrap();
        let own = own.file_name().unwrap().to_string_lossy().into_owned();
        assert!(running_programs().contains(&own));
    }

    /// Sound and the default speaker must agree on which speaker is the own one.
    #[test]
    fn there_is_one_mark_for_the_own_speaker() {
        let mark = sound_audio::devices::OWN_SPEAKER;
        assert_eq!(mark, sound_routing::OWN_SPEAKER);
        let inf = include_str!("../../drivers/speaker/soundstudio-speaker.inx");
        let written = format!("\"{{{:?}}},{}\"", mark.fmtid, mark.pid);
        assert!(inf.contains(&written), "{written}");
    }

    #[test]
    fn a_guard_that_ends_at_once_does_not_count() {
        let mut routing = RealRouting::new();
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        routing.guard_exe = system.join("whoami.exe");
        // A busy computer may need more than one look.
        assert!((0..20).any(|_| !routing.keep_guard()));
        routing.guard_exe = system.join("no-such-program.exe");
        assert!(!routing.keep_guard());
    }

    #[test]
    fn sleep_can_be_watched() {
        assert!(watch_sleep(Box::new(|_| {})).is_some());
    }
}
