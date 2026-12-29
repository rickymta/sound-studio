//! What `--install` and `--uninstall` do, apart from the Windows calls.

use std::io;

use windows::core::HRESULT;

/// The exit codes; anything else is an error.
pub const DONE: u32 = 0;
/// `ERROR_SUCCESS_REBOOT_REQUIRED`
pub const RESTART: u32 = 3010;

/// What the setup needs from the computer. The changes say whether they need a restart.
pub trait Computer {
    /// Whether the driver is beside the program.
    fn comes_with_driver(&self) -> bool;
    /// Whether the driver that is installed and works is the one beside the program.
    fn is_current(&self) -> io::Result<bool>;
    fn nothing_installed(&self) -> io::Result<bool>;
    /// Runs `sound-guard --leave-speaker` and returns its exit code, if it has one.
    fn leave_speaker(&self) -> io::Result<Option<i32>>;
    fn add(&self) -> io::Result<bool>;
    fn remove(&self) -> io::Result<bool>;
}

/// Says whether a restart is needed to finish.
pub fn install<C: Computer>(computer: &C) -> io::Result<bool> {
    if !computer.comes_with_driver() {
        return Err(io::Error::other(
            "Không có tệp driver bên cạnh chương trình này.",
        ));
    }
    // Windows gives the speaker a new id with every installation, and programs that had chosen it
    // would not find it again.
    if computer.is_current().unwrap_or(false) {
        return Ok(false);
    }
    leave_speaker(computer)?;
    computer.add()
}

/// Fails when the driver stays.
pub fn uninstall<C: Computer>(computer: &C) -> io::Result<bool> {
    if computer.nothing_installed()? {
        return Ok(false);
    }
    leave_speaker(computer)?;
    computer.remove()
}

/// Without a clear yes nothing may change: the computer could end up without sound.
fn leave_speaker(computer: &impl Computer) -> io::Result<()> {
    let reason = match computer.leave_speaker() {
        Ok(Some(0)) => return Ok(()),
        Ok(Some(1)) => "SoundStudio đang bật tiếng, hoặc loa mặc định chưa đổi về loa thật được. \
            Hãy tắt SoundStudio rồi thử lại."
            .to_owned(),
        Ok(Some(code)) => {
            format!("sound-guard.exe kết thúc với mã lạ {code}. Chưa có gì thay đổi.")
        }
        Ok(None) => "sound-guard.exe bị dừng giữa chừng. Chưa có gì thay đổi.".to_owned(),
        Err(e) => format!("Không chạy được sound-guard.exe: {e} Chưa có gì thay đổi."),
    };
    Err(io::Error::other(reason))
}

pub fn exit_code(result: &io::Result<bool>) -> u32 {
    match result {
        Ok(false) => DONE,
        Ok(true) => RESTART,
        Err(e) => match e.raw_os_error().map_or(1, |code| code as u32) {
            DONE | RESTART => 1,
            code => code,
        },
    }
}

/// The opposite of [`exit_code`], for what the administrator part ended with.
pub fn from_exit_code(code: u32) -> io::Result<bool> {
    match code {
        DONE => Ok(false),
        RESTART => Ok(true),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

pub fn describe(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(code) => format!("lỗi {code:#010X} {}", HRESULT(code).message()),
        None => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Remembers what was run, in order.
    struct Fake {
        driver: bool,
        current: Option<bool>,
        nothing: Option<bool>,
        guard: Option<Option<i32>>,
        /// The answer to a change: a restart, or an error code.
        change: Result<bool, i32>,
        ran: RefCell<Vec<&'static str>>,
    }

    impl Default for Fake {
        fn default() -> Self {
            Self {
                driver: true,
                current: Some(false),
                nothing: Some(false),
                guard: Some(Some(0)),
                change: Ok(false),
                ran: RefCell::default(),
            }
        }
    }

    impl Fake {
        fn changed(&self, what: &'static str) -> io::Result<bool> {
            self.ran.borrow_mut().push(what);
            self.change.map_err(io::Error::from_raw_os_error)
        }
    }

    fn known<T>(value: Option<T>) -> io::Result<T> {
        value.ok_or_else(|| io::Error::other("unknown"))
    }

    impl Computer for Fake {
        fn comes_with_driver(&self) -> bool {
            self.driver
        }
        fn is_current(&self) -> io::Result<bool> {
            known(self.current)
        }
        fn nothing_installed(&self) -> io::Result<bool> {
            known(self.nothing)
        }
        fn leave_speaker(&self) -> io::Result<Option<i32>> {
            self.ran.borrow_mut().push("guard");
            known(self.guard)
        }
        fn add(&self) -> io::Result<bool> {
            self.changed("add")
        }
        fn remove(&self) -> io::Result<bool> {
            self.changed("remove")
        }
    }

    #[test]
    fn leaves_the_speaker_before_any_change() {
        let fake = Fake::default();
        assert!(!install(&fake).unwrap());
        assert!(!uninstall(&fake).unwrap());
        assert_eq!(*fake.ran.borrow(), ["guard", "add", "guard", "remove"]);
    }

    #[test]
    fn a_refusing_guard_stops_everything() {
        let fake = Fake {
            guard: Some(Some(1)),
            ..Fake::default()
        };
        for result in [install(&fake), uninstall(&fake)] {
            assert!(result.unwrap_err().to_string().contains("tắt SoundStudio"));
        }
        assert_eq!(*fake.ran.borrow(), ["guard", "guard"]);
    }

    #[test]
    fn a_guard_that_does_not_answer_stops_everything() {
        // Missing, ended by force, or too old to know the argument.
        for guard in [None, Some(None), Some(Some(2))] {
            let fake = Fake {
                guard,
                ..Fake::default()
            };
            assert!(install(&fake).is_err());
            assert!(uninstall(&fake).is_err());
            assert_eq!(*fake.ran.borrow(), ["guard", "guard"]);
        }
    }

    #[test]
    fn the_same_driver_is_not_installed_again() {
        let fake = Fake {
            current: Some(true),
            ..Fake::default()
        };
        assert!(!install(&fake).unwrap());
        assert!(fake.ran.borrow().is_empty());
    }

    #[test]
    fn an_unknown_state_does_not_keep_from_installing() {
        let fake = Fake {
            current: None,
            ..Fake::default()
        };
        assert!(!install(&fake).unwrap());
        assert_eq!(*fake.ran.borrow(), ["guard", "add"]);
    }

    #[test]
    fn without_the_driver_files_installing_fails() {
        let fake = Fake {
            driver: false,
            ..Fake::default()
        };
        assert!(install(&fake).is_err());
        assert!(fake.ran.borrow().is_empty());
    }

    #[test]
    fn nothing_to_remove_is_fine_but_not_knowing_is_not() {
        let fake = |nothing| Fake {
            nothing,
            ..Fake::default()
        };
        let empty = fake(Some(true));
        assert!(!uninstall(&empty).unwrap());
        assert!(empty.ran.borrow().is_empty());
        assert!(uninstall(&fake(None)).is_err());
    }

    #[test]
    fn a_change_reports_failure_and_restart() {
        let fake = |change| Fake {
            change,
            ..Fake::default()
        };
        for run in [install::<Fake>, uninstall::<Fake>] {
            assert_eq!(exit_code(&run(&fake(Err(5)))), 5);
            assert_eq!(exit_code(&run(&fake(Ok(true)))), RESTART);
        }
    }

    #[test]
    fn the_exit_code_says_what_happened() {
        assert_eq!(exit_code(&Ok(false)), 0);
        assert_eq!(exit_code(&Ok(true)), 3010);
        assert_eq!(exit_code(&Err(io::Error::from_raw_os_error(5))), 5);
    }

    #[test]
    fn an_error_is_never_taken_for_success() {
        let raw = io::Error::from_raw_os_error;
        for error in [raw(0), raw(3010), io::Error::other("no code")] {
            assert_eq!(exit_code(&Err(error)), 1);
        }
    }

    #[test]
    fn the_code_of_the_administrator_part_survives() {
        for code in [0, 1, 5, 3010, 0xE000_020B, 0x8007_0005] {
            assert_eq!(exit_code(&from_exit_code(code)), code);
        }
    }

    #[test]
    fn an_error_is_described_with_its_code() {
        let error = io::Error::from_raw_os_error(0xE000_020B_u32 as i32);
        assert!(describe(&error).contains("0xE000020B"));
        assert_eq!(describe(&io::Error::other("Lý do.")), "Lý do.");
    }
}
