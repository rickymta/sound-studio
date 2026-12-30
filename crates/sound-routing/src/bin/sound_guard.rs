//! Gives the default speaker back when the app cannot.
//!
//! `sound-guard --pid <n>` waits for that process to end first;
//! `sound-guard --restore` acts at once. `sound-guard --unname-cable` is for the uninstaller:
//! the cable gets its original names back. `sound-guard --has-cable` is for the installer: it
//! ends with 0 when VB-CABLE is there, with 1 when nothing can take in the music, with 3 when
//! only this app's own speaker can, and with 2 when Windows does not say.
//! `sound-guard --install-cable` runs the setup of VB-CABLE that the installer brings, if it is the
//! original, and ends with 0 when the cable is there afterwards.
//! `sound-guard --leave-speaker` is for the setup of this
//! app's own speaker: it ends with 0 when that is not, or no longer, the default speaker, and
//! with 1 when SoundStudio is using it or the default cannot be changed. It shows no window.
#![windows_subsystem = "windows"]

use std::process::ExitCode;
use std::time::Duration;

use sound_routing::guard::{Command, run};
use sound_routing::{
    Router, WindowsEndpoints, arm_runonce, disarm_runonce, install_cable, state_file,
};

/// Together 30 s, enough for the audio service to start after sign-in.
const TRIES: u32 = 60;
const PAUSE: Duration = Duration::from_millis(500);

fn main() -> ExitCode {
    if std::env::args().skip(1).eq(["--unname-cable"]) {
        return match WindowsEndpoints.unname_cable() {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }
    if std::env::args().skip(1).eq(["--has-cable"]) {
        return match WindowsEndpoints.has_cable() {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) if WindowsEndpoints.has_own_speaker() => ExitCode::from(3),
            Ok(false) => ExitCode::FAILURE,
            Err(_) => ExitCode::from(2),
        };
    }
    if std::env::args().skip(1).eq(["--install-cable"]) {
        return match install_cable() {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }
    let Some(command) = Command::parse(std::env::args().skip(1)) else {
        return ExitCode::from(2);
    };
    let router = Router::new(WindowsEndpoints, state_file());
    if run(&command, &router, disarm_runonce, TRIES, PAUSE) {
        // Windows has just used up the entry, but the running app still needs it.
        if command == Command::Restore
            && router.is_held()
            && let Ok(own) = std::env::current_exe()
        {
            let _ = arm_runonce(&own);
        }
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
