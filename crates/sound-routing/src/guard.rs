//! What the guard program does; the program itself only calls [`run`].

use std::time::Duration;

use windows::Win32::Foundation::{FILETIME, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::core::Owned;

use crate::state::Holder;
use crate::{Endpoints, RouteError, Router};

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// Wait until this process ends, then give the speaker back.
    Watch(u32),
    /// Give the speaker back now.
    Restore,
    /// Get off this app's own speaker, before its driver is removed or replaced.
    LeaveSpeaker,
}

impl Command {
    /// `args` is without the program's own name.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Option<Self> {
        let args: Vec<String> = args.into_iter().collect();
        match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["--pid", pid] => pid.parse().ok().map(Self::Watch),
            ["--restore"] => Some(Self::Restore),
            ["--leave-speaker"] => Some(Self::LeaveSpeaker),
            _ => None,
        }
    }
}

/// Tries up to `tries` times, as the audio service may not be ready at sign-in.
/// Returns whether the speaker is back. `disarm` runs only then, and only for `Watch`, so
/// that after a failure the next sign-in tries again.
///
/// `Restore` leaves a speaker alone that a running app holds: an app that starts with Windows
/// may be faster than this program. `LeaveSpeaker` does so too, but then returns `false` at once.
pub fn run<E: Endpoints>(
    command: &Command,
    router: &Router<E>,
    disarm: impl Fn() -> Result<(), RouteError>,
    tries: u32,
    pause: Duration,
) -> bool {
    if let Command::Watch(pid) = command {
        wait_for_exit(*pid, own_start_time().unwrap_or(u64::MAX));
    }
    for attempt in 0..tries {
        if attempt > 0 {
            std::thread::sleep(pause);
        }
        let result = match command {
            Command::Watch(_) => router.restore().map(|_| true),
            Command::Restore => router.restore_abandoned().map(|_| true),
            Command::LeaveSpeaker => router.leave_own_speaker(),
        };
        if let Ok(done) = result {
            if matches!(command, Command::Watch(_)) {
                // A value left behind only makes the next sign-in find nothing to do.
                let _ = disarm();
            }
            return done;
        }
    }
    false
}

/// Returns when the process has ended, at once if it is already gone.
fn wait_for_exit(pid: u32, started_before: u64) {
    if let Some(process) = open_watched(pid, started_before) {
        // SAFETY: the handle is open and was opened with the right to wait.
        unsafe { WaitForSingleObject(*process, INFINITE) };
    }
}

/// Opens the process, unless it is gone. One that did not start before
/// `started_before` got the id after the watched process had ended.
///
/// The open handle also keeps Windows from giving the id to another process.
fn open_watched(pid: u32, started_before: u64) -> Option<Owned<HANDLE>> {
    // SAFETY: a plain call; the returned handle is owned here and closed on drop.
    let process = unsafe {
        let access = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        Owned::new(OpenProcess(access, false, pid).ok()?)
    };
    (start_time(*process)? <= started_before).then_some(process)
}

pub(crate) fn this_process() -> Option<Holder> {
    Some(Holder {
        pid: std::process::id(),
        started: own_start_time()?,
    })
}

pub(crate) fn is_running(holder: Holder) -> bool {
    open_watched(holder.pid, holder.started).is_some_and(|process| {
        // SAFETY: the handle is open and was opened with the right to wait.
        let ended = unsafe { WaitForSingleObject(*process, 0) } == WAIT_OBJECT_0;
        !ended && start_time(*process) == Some(holder.started)
    })
}

fn own_start_time() -> Option<u64> {
    // SAFETY: returns a constant that needs no closing.
    start_time(unsafe { GetCurrentProcess() })
}

/// In 100 ns steps, comparable between processes.
fn start_time(process: HANDLE) -> Option<u64> {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the handle is open and all four pointers are valid for writing.
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::process::{Child, Stdio};
    use std::time::Instant;

    use super::*;
    use crate::RouteRole::Console;
    use crate::fake::{CABLE, Fake, OWN};

    fn parse(args: &[&str]) -> Option<Command> {
        Command::parse(args.iter().map(|a| a.to_string()))
    }

    /// A process that lives for about 30 s and shows nothing.
    fn sleeper() -> Child {
        std::process::Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn arguments() {
        assert_eq!(parse(&["--pid", "42"]), Some(Command::Watch(42)));
        assert_eq!(parse(&["--restore"]), Some(Command::Restore));
        assert_eq!(parse(&["--leave-speaker"]), Some(Command::LeaveSpeaker));
        for bad in [
            &[][..],
            &["--pid"],
            &["--pid", "x"],
            &["--restore", "x"],
            &["--leave-speaker", "x"],
            &["--help"],
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn waits_until_the_process_ends() {
        let mut child = sleeper();
        let pid = child.id();
        let waiter = std::thread::spawn(move || wait_for_exit(pid, u64::MAX));
        std::thread::sleep(Duration::from_millis(300));
        let early = waiter.is_finished();
        child.kill().unwrap();
        let killed = Instant::now();
        waiter.join().unwrap();
        child.wait().unwrap();
        assert!(!early, "returned while the process was alive");
        assert!(killed.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn process_already_gone() {
        let mut child = sleeper();
        let pid = child.id();
        child.kill().unwrap();
        child.wait().unwrap();
        // While `child` is held the process object still exists; then it does not.
        wait_for_exit(pid, u64::MAX);
        drop(child);
        wait_for_exit(pid, u64::MAX);
    }

    #[test]
    fn reused_pid_is_not_waited_for() {
        // Started after this process, so it cannot be the app that started us.
        let mut child = sleeper();
        let own = own_start_time().unwrap();
        assert!(open_watched(child.id(), own).is_none());
        assert!(open_watched(child.id(), u64::MAX).is_some());
        assert!(open_watched(std::process::id(), own).is_some());
        child.kill().unwrap();
        child.wait().unwrap();
    }

    fn taken() -> (Fake, Router<Fake>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let router = Router::new(fake.clone(), dir.path().join("route.json"));
        router.take(CABLE, "picked").unwrap();
        (fake, router, dir)
    }

    #[test]
    fn watch_restores_then_disarms() {
        let (fake, router, _dir) = taken();
        let mut child = sleeper();
        child.kill().unwrap();
        child.wait().unwrap();
        let disarmed = Cell::new(false);
        let disarm = || {
            assert_eq!(fake.defaults()[0].as_deref(), Some("desk"));
            disarmed.set(true);
            Ok(())
        };
        assert!(run(
            &Command::Watch(child.id()),
            &router,
            disarm,
            1,
            Duration::ZERO
        ));
        assert!(disarmed.get());
    }

    #[test]
    fn restore_leaves_a_running_app_alone() {
        let (fake, router, _dir) = taken();
        let restore = || run(&Command::Restore, &router, || Ok(()), 1, Duration::ZERO);
        assert!(router.is_held() && restore());
        assert_eq!(fake.defaults(), [Some(CABLE.into()), Some(CABLE.into())]);
        // Same id, but another process.
        change_holder(&router, |h| h.started -= 1);
        assert!(!router.is_held() && restore());
        assert_eq!(fake.defaults()[0].as_deref(), Some("desk"));
    }

    #[test]
    fn leave_speaker_fails_at_once_while_an_app_holds_it() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let router = Router::new(fake.clone(), dir.path().join("route.json"));
        router.take(OWN, "picked").unwrap();
        let leave = || {
            let disarm = || panic!("the running app still needs the entry");
            // Trying again would wait for much longer than the test may take.
            run(&Command::LeaveSpeaker, &router, disarm, 2, Duration::MAX)
        };
        assert!(!leave());
        assert_eq!(fake.defaults(), [Some(OWN.into()), Some(OWN.into())]);
        change_holder(&router, |h| h.started -= 1);
        assert!(leave());
        assert_eq!(fake.defaults()[0].as_deref(), Some("desk"));
    }

    fn change_holder(router: &Router<Fake>, change: impl FnOnce(&mut Holder)) {
        let path = router.state_file();
        let Ok(crate::state::Loaded::Valid(mut route)) = crate::state::load(path) else {
            panic!("nothing taken");
        };
        change(route.holder.as_mut().unwrap());
        crate::state::store(path, &route).unwrap();
    }

    #[test]
    fn restore_retries_until_windows_is_ready() {
        let (fake, router, _dir) = taken();
        change_holder(&router, |h| h.started -= 1);
        fake.clear_defaults();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                fake.choose_both(CABLE);
            });
            let done = run(
                &Command::Restore,
                &router,
                || Ok(()),
                200,
                Duration::from_millis(20),
            );
            assert!(done);
        });
        assert_eq!(
            fake.defaults(),
            [Some("desk".into()), Some("headset".into())]
        );
    }

    #[test]
    fn failed_restore_stays_armed_for_the_next_sign_in() {
        let (fake, router, _dir) = taken();
        for id in ["desk", "picked", "first"] {
            fake.refuse(id, Console);
        }
        let mut child = sleeper();
        child.kill().unwrap();
        child.wait().unwrap();
        let disarm = || panic!("disarmed although the speaker is not back");
        assert!(!run(
            &Command::Watch(child.id()),
            &router,
            disarm,
            2,
            Duration::ZERO
        ));
    }
}
