//! The file that remembers the user's speakers while the app holds the default.

use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows::core::HSTRING;

use crate::RouteError;

/// The process that holds the speaker. The start time tells it from a later one with the same id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub pid: u32,
    pub started: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedRoute {
    pub console: String,
    pub multimedia: String,
    pub cable: String,
    pub cable_scalar: f32,
    pub cable_mute: bool,
    pub fallback: String,
    #[serde(default)]
    pub holder: Option<Holder>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Loaded {
    Missing,
    Corrupt,
    Valid(SavedRoute),
}

/// `%LOCALAPPDATA%\KaraokeStudio\route.json`
pub fn state_file() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
    base.join("KaraokeStudio").join("route.json")
}

/// An error means the file is there but cannot be read now, so trying again may help.
pub(crate) fn load(path: &Path) -> Result<Loaded, RouteError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Loaded::Missing),
        Err(e) => return Err(e.into()),
    };
    Ok(match serde_json::from_slice::<SavedRoute>(&bytes) {
        Ok(route) if !route.cable.is_empty() => Loaded::Valid(route),
        _ => Loaded::Corrupt,
    })
}

/// Returns once the file is on the disk itself, so that a power cut right after
/// the switch still finds it.
pub(crate) fn store(path: &Path, route: &SavedRoute) -> Result<(), RouteError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("tmp");
    let mut file = File::create(&temporary)?;
    file.write_all(&serde_json::to_vec_pretty(route)?)?;
    file.sync_all()?;
    drop(file);
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe {
        MoveFileExW(
            &HSTRING::from(temporary.as_path()),
            &HSTRING::from(path),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )?;
    }
    Ok(())
}

/// Held while the state or the default speaker changes, by the app and the guard
/// alike. Windows releases it when the holder dies.
pub(crate) fn lock(state_file: &Path) -> std::io::Result<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(state_file.with_extension("lock"))?;
    file.lock()?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route() -> SavedRoute {
        SavedRoute {
            console: "a".into(),
            multimedia: "b".into(),
            cable: "cable".into(),
            cable_scalar: 0.5,
            cable_mute: true,
            fallback: "f".into(),
            holder: None,
        }
    }

    #[test]
    fn store_replaces_the_old_file_and_leaves_no_temporary() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new folder").join("route.json");
        store(&file, &route()).unwrap();
        let newer = SavedRoute {
            console: "c".into(),
            ..route()
        };
        store(&file, &newer).unwrap();
        assert_eq!(load(&file).unwrap(), Loaded::Valid(newer));
        assert_eq!(
            std::fs::read_dir(file.parent().unwrap()).unwrap().count(),
            1
        );
    }

    #[test]
    fn missing_file_is_not_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            load(&dir.path().join("route.json")).unwrap(),
            Loaded::Missing
        );
    }

    #[test]
    fn unusable_contents_are_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("route.json");
        let no_cable = serde_json::to_vec(&SavedRoute {
            cable: String::new(),
            ..route()
        })
        .unwrap();
        // A power cut can leave a file of the right length full of zeros.
        for bytes in [
            &b""[..],
            &[0; 200],
            b"{\"console\":\"a\"",
            b"{}",
            b"\xff\xfe",
            &no_cable,
        ] {
            std::fs::write(&file, bytes).unwrap();
            assert_eq!(load(&file).unwrap(), Loaded::Corrupt, "{bytes:?}");
        }
    }

    #[test]
    fn fields_from_a_newer_version_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("route.json");
        let mut value = serde_json::to_value(route()).unwrap();
        value["later"] = 1.into();
        std::fs::write(&file, value.to_string()).unwrap();
        assert_eq!(load(&file).unwrap(), Loaded::Valid(route()));
    }

    #[test]
    fn state_file_is_in_local_app_data() {
        assert!(state_file().ends_with("KaraokeStudio/route.json"));
    }
}
