//! Gives the speaker back at the next sign-in, after a power cut or a restart.

use std::path::Path;

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW,
};
use windows::core::HSTRING;

use crate::RouteError;

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
/// Windows ignores longer commands in this key.
const MAX_COMMAND: usize = 260;
const VALUE: &str = "KaraokeStudioRestore";

/// Asks Windows to run `guard --restore` once, when this user next signs in.
pub fn arm_runonce(guard: &Path) -> Result<(), RouteError> {
    write(KEY, VALUE, &command(guard)?)
}

pub fn disarm_runonce() -> Result<(), RouteError> {
    delete(KEY, VALUE)
}

fn command(guard: &Path) -> Result<String, RouteError> {
    let command = format!("\"{}\" --restore", guard.display());
    if command.encode_utf16().count() > MAX_COMMAND {
        return Err(RouteError::PathTooLong);
    }
    Ok(command)
}

fn write(key: &str, name: &str, text: &str) -> Result<(), RouteError> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the data pointer and byte length describe `wide`, which outlives the call.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(wide.as_ptr().cast()),
            size_of_val(wide.as_slice()) as u32,
        )
    }
    .ok()?;
    Ok(())
}

/// A value that is not there counts as deleted.
fn delete(key: &str, name: &str) -> Result<(), RouteError> {
    // SAFETY: both strings are NUL-terminated and outlive the call.
    let status =
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
    if status != ERROR_FILE_NOT_FOUND {
        status.ok()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Registry::{RRF_RT_REG_SZ, RegDeleteKeyW, RegGetValueW};

    use super::*;

    #[test]
    fn command_quotes_the_path() {
        let path = Path::new(r"C:\Program Files\Karaoke Studio\karaoke-guard.exe");
        assert_eq!(
            command(path).unwrap(),
            r#""C:\Program Files\Karaoke Studio\karaoke-guard.exe" --restore"#
        );
    }

    #[test]
    fn command_windows_would_not_run_is_an_error() {
        let path = Path::new(r"C:\").join("a".repeat(260));
        assert!(matches!(command(&path), Err(RouteError::PathTooLong)));
    }

    /// Uses a key of its own; the real RunOnce key is never touched by tests.
    #[test]
    fn value_is_written_and_deleted() {
        let key = format!(r"Software\KaraokeStudioTest-{}", std::process::id());
        let read = || {
            let mut buffer = [0_u16; 64];
            let mut bytes = size_of_val(&buffer) as u32;
            // SAFETY: the buffer and its byte length match and outlive the call.
            let status = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    &HSTRING::from(&key),
                    &HSTRING::from(VALUE),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buffer.as_mut_ptr().cast()),
                    Some(&mut bytes),
                )
            };
            status
                .is_ok()
                .then(|| String::from_utf16_lossy(&buffer[..bytes as usize / 2 - 1]))
        };
        write(&key, VALUE, "loa cũ").unwrap();
        let written = read();
        let deleted = delete(&key, VALUE);
        let after = read();
        let again = delete(&key, VALUE);
        // SAFETY: deletes only the key this test created.
        let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(&key)) };
        assert_eq!(written.as_deref(), Some("loa cũ"));
        deleted.unwrap();
        assert_eq!(after, None);
        again.expect("deleting a missing value is fine");
        delete(&key, VALUE).expect("a missing key is fine");
    }
}
