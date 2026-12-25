//! Gives the default speaker back when the app cannot.
//!
//! `karaoke-guard --pid <n>` waits for that process to end first;
//! `karaoke-guard --restore` acts at once. It shows no window.
#![windows_subsystem = "windows"]

use std::process::ExitCode;
use std::time::Duration;

use karaoke_routing::guard::{Command, run};
use karaoke_routing::{Router, WindowsEndpoints, disarm_runonce, state_file};

/// Together 30 s, enough for the audio service to start after sign-in.
const TRIES: u32 = 60;
const PAUSE: Duration = Duration::from_millis(500);

fn main() -> ExitCode {
    let Some(command) = Command::parse(std::env::args().skip(1)) else {
        return ExitCode::from(2);
    };
    let router = Router::new(WindowsEndpoints, state_file());
    if run(&command, &router, disarm_runonce, TRIES, PAUSE) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
