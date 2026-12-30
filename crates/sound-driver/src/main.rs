//! Installs and removes SoundStudio's own virtual speaker.
//!
//! `sound-driver --install` and `sound-driver --uninstall` end with 0, with 3010 when a restart
//! is needed to finish, or with an error code. The driver files and `sound-guard.exe` must be
//! beside the program.

mod setup;
mod win;

use setup::{RESTART, describe, exit_code, install, uninstall};
use win::{ADD, REMOVE, Windows};

fn main() {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let argument = match &arguments[..] {
        [argument] => argument.to_str(),
        _ => None,
    };
    let (result, failed) = match argument {
        Some("--install") => (install(&Windows), "Không cài được loa SoundStudio"),
        Some("--uninstall") => (uninstall(&Windows), "Không gỡ được loa SoundStudio"),
        // The administrator part has no window: only its exit code is seen.
        Some(ADD) => std::process::exit(exit_code(&win::add()) as i32),
        Some(REMOVE) => std::process::exit(exit_code(&win::remove()) as i32),
        _ => {
            eprintln!("Cách dùng: sound-driver --install | --uninstall");
            std::process::exit(2);
        }
    };
    let code = exit_code(&result);
    if let Err(e) = result {
        eprintln!("{failed}: {}", describe(&e));
    } else if code == RESTART {
        eprintln!("Hãy khởi động lại máy để hoàn tất.");
    }
    std::process::exit(code as i32);
}
