//! Checks on the real computer. All are ignored: run them by name, and warn the
//! user first about those that change the default speaker.
//!
//! None of them sets the RunOnce value; the guard deletes it if there is one. They use the app's real state file, so
//! that `karaoke-guard --restore` repairs the speaker if a test is cut short.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use karaoke_routing::{Endpoints, Restored, RouteRole, Router, WindowsEndpoints, state_file};
use windows::Win32::Media::Audio::{
    EDataFlow, ERole, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eCommunications, eConsole,
    eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};

/// Set only in the process that plays the part of the app.
const SAMPLE_APP: &str = "KARAOKE_ROUTING_SAMPLE_APP";

/// The tests share one default speaker, so they take turns.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn router() -> Router<WindowsEndpoints> {
    Router::new(WindowsEndpoints, state_file())
}

fn defaults() -> [Option<String>; 2] {
    RouteRole::ALL.map(|r| WindowsEndpoints.default_render(r))
}

/// The defaults this app must never change: calls, and every microphone.
fn untouchable() -> Vec<String> {
    let id = |flow: EDataFlow, role: ERole| {
        // SAFETY: plain COM calls; the thread keeps COM until it ends.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            match devices.GetDefaultAudioEndpoint(flow, role) {
                Ok(device) => device.GetId().unwrap().to_string().unwrap(),
                Err(_) => "none".into(),
            }
        }
    };
    vec![
        id(eRender, eCommunications),
        id(eCapture, eConsole),
        id(eCapture, eMultimedia),
        id(eCapture, eCommunications),
    ]
}

/// Checks that a test may start, and gives the speaker back however it ends.
struct Safety {
    before: [Option<String>; 2],
    untouchable: Vec<String>,
    cable: String,
    volume: Option<(f32, bool)>,
}

impl Safety {
    fn new() -> Self {
        assert!(
            !state_file().exists(),
            "KaraokeStudio is on, or needs `karaoke-guard --restore`"
        );
        let cable = WindowsEndpoints
            .find_cable()
            .expect("VB-CABLE is not installed");
        let before = defaults();
        assert!(
            before.iter().flatten().all(|id| *id != cable) && before.iter().all(Option::is_some),
            "pick a real default speaker first"
        );
        let volume = WindowsEndpoints.volume(&cable);
        Self {
            before,
            untouchable: untouchable(),
            cable,
            volume,
        }
    }

    fn fallback(&self) -> String {
        WindowsEndpoints
            .first_real_render()
            .expect("no real speaker")
    }

    fn assert_as_before(&self) {
        assert_eq!(defaults(), self.before);
        assert_eq!(untouchable(), self.untouchable);
        assert_eq!(WindowsEndpoints.volume(&self.cable), self.volume);
        assert!(!state_file().exists());
    }
}

impl Drop for Safety {
    fn drop(&mut self) {
        let _ = router().restore();
    }
}

struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_until(limit: Duration, done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Changes nothing.
#[test]
#[ignore = "needs audio hardware"]
fn reads_the_speakers() {
    let cable = WindowsEndpoints
        .find_cable()
        .expect("VB-CABLE is not installed");
    assert!(WindowsEndpoints.is_cable(&cable));
    assert!(WindowsEndpoints.exists(&cable));
    let (scalar, _) = WindowsEndpoints.volume(&cable).unwrap();
    assert!((0.0..=1.0).contains(&scalar));

    let real = WindowsEndpoints
        .first_real_render()
        .expect("no real speaker");
    assert!(WindowsEndpoints.exists(&real));
    assert!(!WindowsEndpoints.is_cable(&real));

    for id in defaults() {
        assert!(WindowsEndpoints.exists(&id.expect("no default speaker")));
    }
    assert!(!WindowsEndpoints.exists("{0.0.0.00000000}.{00000000-0000-0000-0000-000000000000}"));
    assert!(!WindowsEndpoints.exists("not an id"));
}

#[test]
#[ignore = "changes the default speaker"]
fn take_and_restore() {
    let _turn = turn();
    let safety = Safety::new();
    let router = router();
    router.take(&safety.cable, &safety.fallback()).unwrap();
    assert!(router.is_ours());
    assert_eq!(
        defaults(),
        [Some(safety.cable.clone()), Some(safety.cable.clone())]
    );
    assert_eq!(untouchable(), safety.untouchable);
    assert_eq!(router.restore().unwrap(), Restored::Done);
    safety.assert_as_before();
}

#[test]
#[ignore = "changes the default speaker"]
fn guard_restores_after_the_app_is_killed() {
    let _turn = turn();
    let safety = Safety::new();
    let mut app = KillOnDrop(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "sample_app", "--ignored"])
            .env(SAMPLE_APP, "1")
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let guard = Path::new(env!("CARGO_BIN_EXE_karaoke-guard"));
    let mut guard = KillOnDrop(
        Command::new(guard)
            .args(["--pid", &app.0.id().to_string()])
            .spawn()
            .unwrap(),
    );
    assert!(
        wait_until(Duration::from_secs(10), || router().is_ours()),
        "never taken"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        router().is_ours(),
        "given back while the app was still running"
    );
    assert!(
        guard.0.try_wait().unwrap().is_none(),
        "the guard left early"
    );

    app.0.kill().unwrap();
    assert!(
        wait_until(Duration::from_secs(2), || defaults() == safety.before),
        "the speaker is not back after 2 s"
    );
    assert!(guard.0.wait().unwrap().success());
    safety.assert_as_before();
}

/// Not a test: `guard_restores_after_the_app_is_killed` starts this as the app
/// that gets killed. On its own it does nothing.
#[test]
#[ignore = "changes the default speaker"]
fn sample_app() {
    if std::env::var_os(SAMPLE_APP).is_none() {
        return;
    }
    let cable = WindowsEndpoints.find_cable().unwrap();
    let fallback = WindowsEndpoints.first_real_render().unwrap();
    router().take(&cable, &fallback).unwrap();
    std::thread::sleep(Duration::from_secs(20));
    // Only reached if nobody killed this process.
    let _ = router().restore();
}
