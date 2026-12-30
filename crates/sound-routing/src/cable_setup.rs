//! The original package of VB-CABLE, which the installer puts in the folder `vb-cable` next to the
//! app. That folder belongs to the user, so another program of the user could change it before its
//! setup gets administrator rights: the files are checked, and cannot change while the setup runs.
//! Taken from DeckStudio, which brings the same package.

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

use crate::WindowsEndpoints;
use crate::policy::Defaults;

/// Every file of the package, in the format of `sha256sum`. `scripts/bundle-cable.mjs` checks what
/// it unpacks against the same list.
const FILES: &str = include_str!("../vb-cable.sha256");
const FOLDER: &str = "vb-cable";
const SETUP: &str = "VBCABLE_Setup_x64.exe";
/// How long Windows may take to show the cable after its setup has ended.
const APPEARS: Duration = Duration::from_secs(10);
/// How long after that Windows may still make it the default device.
const SETTLES: Duration = Duration::from_secs(8);

#[derive(Debug, thiserror::Error)]
pub enum CableError {
    #[error("this copy of the app does not bring VB-CABLE")]
    NotBundled,
    #[error("the package of VB-CABLE is not the original: {0}")]
    NotOriginal(String),
    #[error("VB-CABLE is installed, but the user turned it off")]
    TurnedOff,
    #[error("the user did not let Windows run the setup")]
    Refused,
    #[error("the setup of VB-CABLE did not start: {0}")]
    NotStarted(windows::core::Error),
    #[error("the setup of VB-CABLE ended, but the cable is not there")]
    NotInstalled,
}

/// Whether the app brings the package.
pub fn is_cable_bundled() -> bool {
    folder().is_some()
}

/// Runs the setup of VB-Audio and waits for it; Windows asks the user first. Does nothing when the
/// cable is there. The default devices stay. The computer has to be restarted afterwards.
pub fn install_cable() -> Result<(), CableError> {
    let is_there = || WindowsEndpoints.has_cable().unwrap_or(false);
    if is_there() {
        return if WindowsEndpoints.is_cable_turned_off() {
            Err(CableError::TurnedOff)
        } else {
            Ok(())
        };
    }
    let package = Package::open(&folder().ok_or(CableError::NotBundled)?, FILES)?;
    let before = Defaults::now();
    run_as_administrator(&package.setup())?;
    drop(package);
    let until = Instant::now() + APPEARS;
    while !is_there() {
        if Instant::now() >= until {
            return Err(CableError::NotInstalled);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    // A change of the default can take some seconds to show while the sound service is busy.
    let until = Instant::now() + SETTLES;
    while Instant::now() < until {
        before.put_back();
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

/// Never from outside: next to this program.
fn folder() -> Option<PathBuf> {
    let folder = std::env::current_exe().ok()?.parent()?.join(FOLDER);
    folder.is_dir().then_some(folder)
}

/// The original package. Nobody can change its files, or move its folder, while this lives.
///
/// What remains: a program that already runs as this user could still put a new DLL beside the
/// setup after the check.
#[derive(Debug)]
struct Package {
    folder: PathBuf,
    _files: Vec<File>,
}

impl Package {
    /// `sums` lists every file that must be there, in the format of `sha256sum`.
    fn open(folder: &Path, sums: &str) -> Result<Self, CableError> {
        let changed = CableError::NotOriginal;
        // Without links, which could lead somewhere else after the check.
        let folder = folder.canonicalize().map_err(|e| changed(e.to_string()))?;
        let mut files = Vec::new();
        for line in sums.lines() {
            let (sum, name) = line
                .split_once("  ")
                .ok_or_else(|| changed(format!("bad line {line:?}")))?;
            let file = open_original(&folder.join(name), sum);
            files.push(file.map_err(|why| changed(format!("{name}: {why}")))?);
        }
        // A DLL that lies there would be loaded by the setup.
        let there = folder.read_dir().map_err(|e| changed(e.to_string()))?;
        if there.count() != files.len() {
            return Err(changed("there are other files, too".to_owned()));
        }
        Ok(Self {
            folder,
            _files: files,
        })
    }

    fn setup(&self) -> PathBuf {
        self.folder.join(SETUP)
    }
}

/// Others may read the file while it is open here, but not change, delete or rename it.
fn open_original(path: &Path, sum: &str) -> Result<File, String> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(path)
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let found: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if found == sum {
        Ok(file)
    } else {
        Err("another content".to_owned())
    }
}

fn run_as_administrator(setup: &Path) -> Result<(), CableError> {
    // The shell does not take the long form of a path that `canonicalize` gives.
    let setup = setup.to_string_lossy();
    let setup = HSTRING::from(setup.strip_prefix(r"\\?\").unwrap_or(&setup));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // Whoever called this tells the reason of a failure.
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(setup.as_ptr()),
        // Install without a window. VB-Audio does not document this: try it with every new version.
        lpParameters: w!("-i -h"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the strings live until the end, the process handle is closed once, and COM is left on
    // the thread that entered it.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let started = ShellExecuteExW(&mut info);
        if started.is_ok() {
            WaitForSingleObject(info.hProcess, INFINITE);
            let _ = CloseHandle(info.hProcess);
        }
        if com {
            CoUninitialize();
        }
        started.map_err(|e| {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                CableError::Refused
            } else {
                CableError::NotStarted(e)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    const SUMS: &str = "\
ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  VBCABLE_Setup_x64.exe
2c26b46b68ffc68ff99b453c1d30413413422d706483bfa0f98a5e886266e7ae  a.cat
";

    fn original() -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(FOLDER);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join(SETUP), "abc").unwrap();
        fs::write(folder.join("a.cat"), "foo").unwrap();
        (dir, folder)
    }

    #[test]
    fn the_original_cannot_be_swapped_while_it_is_used() {
        let (_dir, folder) = original();
        let package = Package::open(&folder, SUMS).unwrap();
        assert_eq!(fs::read(package.setup()).unwrap(), b"abc");
        for name in [SETUP, "a.cat"] {
            let file = folder.join(name);
            assert!(fs::write(&file, "evil").is_err());
            assert!(fs::remove_file(&file).is_err());
            assert!(fs::rename(&file, folder.join("b")).is_err());
        }
        assert!(fs::rename(&folder, folder.with_file_name("other")).is_err());
        drop(package);
        fs::write(folder.join(SETUP), "evil").unwrap();
    }

    #[test]
    fn anything_but_the_original_is_refused() {
        let refused =
            |folder: &Path| matches!(Package::open(folder, SUMS), Err(CableError::NotOriginal(_)));
        let (_dir, folder) = original();
        fs::write(folder.join(SETUP), "evil").unwrap();
        assert!(refused(&folder));

        let (_dir, folder) = original();
        fs::remove_file(folder.join("a.cat")).unwrap();
        assert!(refused(&folder));

        let (_dir, folder) = original();
        fs::write(folder.join("version.dll"), "evil").unwrap();
        assert!(refused(&folder));

        assert!(refused(&folder.join("gone")));
    }

    #[test]
    fn the_list_names_every_file_once() {
        let mut names = Vec::new();
        for line in FILES.lines() {
            let (sum, name) = line.split_once("  ").unwrap();
            assert!(sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(!name.contains(['/', '\\', ':']), "{name}");
            names.push(name);
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 31);
        assert!(names.contains(&SETUP));
    }
}
