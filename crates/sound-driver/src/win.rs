//! The Windows calls: installing the driver, and keeping the default speaker.

use std::ffi::{OsString, c_void};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DICD_GENERATE_ID, DIF_REGISTERDEVICE, DIGCF_ALLCLASSES, DiUninstallDevice, GUID_DEVCLASS_MEDIA,
    HDEVINFO, INSTALLFLAG_FORCE, SP_DEVINFO_DATA, SPDRP_HARDWAREID, SUOI_FORCEDELETE,
    SetupDiCallClassInstaller, SetupDiCreateDeviceInfoList, SetupDiCreateDeviceInfoW,
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDevicePropertyW, SetupDiGetDeviceRegistryPropertyW,
    SetupDiSetDeviceRegistryPropertyW, SetupGetInfDriverStoreLocationW, SetupUninstallOEMInfW,
    UpdateDriverForPlugAndPlayDevicesW,
};
use windows::Win32::Devices::Properties::{DEVPKEY_Device_DriverInfPath, DEVPROPTYPE};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_NOT_FOUND, HANDLE, HWND, PROPERTYKEY, WAIT_OBJECT_0,
};
use windows::Win32::Media::Audio::{
    DEVICE_STATE, DEVICE_STATE_ACTIVE, DEVICE_STATE_DISABLED, ERole, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, eCommunications, eConsole, eMultimedia, eRender,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED,
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ,
};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, interface, w};

use crate::setup::{Computer, from_exit_code};

/// What the administrator part is started with.
pub const ADD: &str = "--add-driver";
pub const REMOVE: &str = "--remove-driver";

const INF: &str = "soundstudio-speaker.inf";
const SYS: &str = "soundstudio-speaker.sys";
/// Every version of our package names it, and no other package does.
const CATALOG: &str = "soundstudio-speaker.cat";
const HARDWARE: &str = r"ROOT\SoundStudioSpeaker";
/// The INF sets it to 1 on our speaker, which the user can rename.
const OWN_SPEAKER: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x6e3c0b5a_9d47_4c1e_8f62_2a7b51d0c983),
    pid: 2,
};
const GUARD: &str = "sound-guard.exe";
/// How long Windows gets to show the new speaker.
const APPEARS: Duration = Duration::from_secs(10);

pub struct Windows;

impl Computer for Windows {
    fn comes_with_driver(&self) -> bool {
        beside(INF).is_ok_and(|inf| inf.exists())
    }

    fn is_current(&self) -> io::Result<bool> {
        let used = used_packages()?;
        let ([package], true) = (&used[..], own_speaker(SHOWN)?.is_some()) else {
            return Ok(false);
        };
        let installed = store_folder(package)?;
        for file in [INF, SYS] {
            if std::fs::read(installed.join(file))? != std::fs::read(beside(file)?)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn nothing_installed(&self) -> io::Result<bool> {
        Ok(Devices::root()?.ours().is_empty() && packages()?.is_empty())
    }

    /// Not in the administrator part: what SoundStudio has saved belongs to this user.
    fn leave_speaker(&self) -> io::Result<Option<i32>> {
        let ended = Command::new(beside(GUARD)?)
            .arg("--leave-speaker")
            .status()?;
        Ok(ended.code())
    }

    fn add(&self) -> io::Result<bool> {
        // Windows likes to make a new speaker the default one. That one is silent.
        let before = Defaults::now()?;
        let result = change(ADD).and_then(|restart| {
            // Before the restart there may be nothing to see.
            if !restart {
                wait_for_speaker()?;
            }
            Ok(restart)
        });
        // The default changes a moment after the device is there.
        std::thread::sleep(Duration::from_secs(1));
        let kept = before.put_back().map_err(|e| {
            io::Error::other(format!(
                "Không trả lại được loa mặc định, hãy tự chọn loa trong Windows: {e}"
            ))
        });
        match (result, kept) {
            (Ok(false), kept) => kept.map(|()| false),
            // The failure matters more, and before a restart our own speaker may be missing.
            (result, kept) => {
                if let Err(e) = kept {
                    eprintln!("{e}");
                }
                result
            }
        }
    }

    fn remove(&self) -> io::Result<bool> {
        change(REMOVE)
    }
}

/// A file in the folder of this program.
fn beside(file: &str) -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(file))
}

/// Does the work here if this program may, or asks for permission.
fn change(argument: &str) -> io::Result<bool> {
    if elevated()? {
        if argument == ADD { add() } else { remove() }
    } else {
        from_exit_code(exit_code_as_administrator(argument)?)
    }
}

/// Whether this program has administrator rights.
fn elevated() -> io::Result<bool> {
    // SAFETY: the structure and its size belong together; the handle is closed once.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let mut elevation = TOKEN_ELEVATION::default();
        let mut len = 0;
        let read = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        let _ = CloseHandle(token);
        read?;
        Ok(elevation.TokenIsElevated != 0)
    }
}

/// Runs this program again with `argument` and waits; Windows asks the user first.
fn exit_code_as_administrator(argument: &str) -> io::Result<u32> {
    let program = HSTRING::from(std::env::current_exe()?.as_os_str());
    let argument = HSTRING::from(argument);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(argument.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the strings live until the end; the process handle is closed once.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        if let Err(e) = ShellExecuteExW(&mut info) {
            return Err(if e.code() == ERROR_CANCELLED.to_hresult() {
                io::Error::other(
                    "Windows chưa được phép thay đổi. Hãy chạy lại và chọn Có khi Windows hỏi.",
                )
            } else {
                e.into()
            });
        }
        let mut code = 0;
        let ended = WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0;
        let read = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        read?;
        if !ended {
            return Err(io::Error::last_os_error());
        }
        Ok(code)
    }
}

fn wait_for_speaker() -> io::Result<()> {
    let until = Instant::now() + APPEARS;
    while own_speaker(SHOWN)?.is_none() {
        if Instant::now() >= until {
            return Err(io::Error::other(
                "Driver đã cài nhưng Windows chưa hiện loa SoundStudio.",
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Where Windows keeps the files of a package.
fn store_folder(package: &str) -> io::Result<PathBuf> {
    let mut path = [0_u16; 1024];
    // SAFETY: plain call; Windows writes no more than fits.
    unsafe {
        SetupGetInfDriverStoreLocationW(&HSTRING::from(package), None, None, &mut path, None)
    }?;
    let len = path.iter().position(|c| *c == 0).unwrap_or(path.len());
    let mut folder = PathBuf::from(OsString::from_wide(&path[..len]));
    folder.pop();
    Ok(folder)
}

/// Installs the driver, or changes to this version of it, and says whether that needs a restart.
pub fn add() -> io::Result<bool> {
    let first = Devices::root()?.ours().is_empty();
    let mut restart = BOOL::default();
    let added = (|| {
        if first {
            create()?;
        }
        let inf = HSTRING::from(beside(INF)?.as_os_str());
        let hardware = HSTRING::from(HARDWARE);
        // SAFETY: plain call with valid arguments. Without a place for the answer Windows asks the
        // user about the restart itself, and waits.
        unsafe {
            let restart = Some(&raw mut restart);
            UpdateDriverForPlugAndPlayDevicesW(None, &hardware, &inf, INSTALLFLAG_FORCE, restart)
        }?;
        Ok(())
    })();
    if added.is_err() && first {
        // A device without a driver is of no use.
        let _ = remove();
        return added.map(|()| false);
    }
    // Also after a failed change: the old one is in use then. What stays does no harm, and the next
    // change or removal tries again.
    if let Err(e) = forget_unused() {
        eprintln!("An older version of the driver could not be removed: {e}");
    }
    added.map(|()| restart.as_bool())
}

fn forget_unused() -> io::Result<()> {
    let used = used_packages()?;
    if !used.is_empty() {
        for package in packages()?.iter().filter(|p| !used.contains(p)) {
            forget(package)?;
        }
    }
    Ok(())
}

/// Removes the device and every version of the driver, and says whether that needs a restart.
pub fn remove() -> io::Result<bool> {
    let mut needed = false;
    let devices = Devices::root()?;
    for device in devices.ours() {
        let mut restart = BOOL::default();
        // SAFETY: the device belongs to the list, which is alive.
        unsafe {
            let restart = Some(&raw mut restart);
            DiUninstallDevice(
                HWND::default(),
                devices.0,
                &device,
                Default::default(),
                restart,
            )
        }?;
        needed |= restart.as_bool();
    }
    for package in packages()? {
        forget(&package)?;
    }
    Ok(needed)
}

/// Takes a package, such as "oem12.inf", out of the driver store.
fn forget(package: &str) -> io::Result<()> {
    // SAFETY: plain call with valid arguments.
    unsafe { SetupUninstallOEMInfW(&HSTRING::from(package), SUOI_FORCEDELETE, None) }.ok()?;
    Ok(())
}

/// Our packages in the driver store, also those that no device uses.
fn packages() -> io::Result<Vec<String>> {
    let mut path = [0_u16; 260];
    // Not from the environment, which belongs to the user.
    // SAFETY: Windows writes no more than fits.
    let len = unsafe { GetSystemWindowsDirectoryW(Some(&mut path)) } as usize;
    let windows = path.get(..len).filter(|p| !p.is_empty());
    let windows = OsString::from_wide(windows.ok_or_else(io::Error::last_os_error)?);
    packages_in(&Path::new(&windows).join("INF"))
}

fn packages_in(folder: &Path) -> io::Result<Vec<String>> {
    let mut packages = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("oem")
            && name.ends_with(".inf")
            // One of somebody else that cannot be read must not keep the user from removing the speaker.
            && std::fs::read(entry.path()).is_ok_and(|inf| is_ours(&inf))
        {
            packages.push(name);
        }
    }
    Ok(packages)
}

/// Whether an INF, in UTF-16 or not, is for our device.
fn is_ours(inf: &[u8]) -> bool {
    let text: Vec<u8> = inf.iter().copied().filter(|b| *b != 0).collect();
    let text = String::from_utf8_lossy(&text).to_lowercase();
    text.contains(CATALOG) && text.contains(&HARDWARE.to_lowercase())
}

fn create() -> io::Result<()> {
    // SAFETY: the device belongs to the list, which lives until the end; the text ends with the
    // two zeros of a list.
    unsafe {
        let devices = Devices(SetupDiCreateDeviceInfoList(
            Some(&GUID_DEVCLASS_MEDIA),
            None,
        )?);
        let mut device = no_device();
        SetupDiCreateDeviceInfoW(
            devices.0,
            w!("SoundStudioSpeaker"),
            &GUID_DEVCLASS_MEDIA,
            None,
            None,
            DICD_GENERATE_ID,
            Some(&mut device),
        )?;
        let id: Vec<u8> = HARDWARE
            .encode_utf16()
            .chain([0, 0])
            .flat_map(u16::to_le_bytes)
            .collect();
        SetupDiSetDeviceRegistryPropertyW(devices.0, &mut device, SPDRP_HARDWAREID, Some(&id))?;
        SetupDiCallClassInstaller(DIF_REGISTERDEVICE, devices.0, Some(&device))?;
    }
    Ok(())
}

/// The packages that our devices use now.
fn used_packages() -> io::Result<Vec<String>> {
    let devices = Devices::root()?;
    let mut packages = Vec::new();
    for device in devices.ours() {
        let mut kind = DEVPROPTYPE::default();
        let mut name = [0_u8; 512];
        // SAFETY: the device belongs to the list, which is alive.
        let read = unsafe {
            SetupDiGetDevicePropertyW(
                devices.0,
                &device,
                &DEVPKEY_Device_DriverInfPath,
                &mut kind,
                Some(&mut name),
                None,
                0,
            )
        };
        let name = text(&name).to_lowercase();
        // One that is not installed has none.
        if read.is_ok() && name.starts_with("oem") && !packages.contains(&name) {
            packages.push(name);
        }
    }
    Ok(packages)
}

/// A list of devices.
struct Devices(HDEVINFO);

impl Drop for Devices {
    fn drop(&mut self) {
        // SAFETY: made by this module and closed once.
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

impl Devices {
    /// Those without hardware, also without a driver.
    fn root() -> io::Result<Self> {
        // SAFETY: plain call with valid arguments.
        let devices = unsafe { SetupDiGetClassDevsW(None, w!("ROOT"), None, DIGCF_ALLCLASSES) }?;
        Ok(Self(devices))
    }

    /// The devices of the list that are ours.
    fn ours(&self) -> Vec<SP_DEVINFO_DATA> {
        let mut found = Vec::new();
        for index in 0.. {
            let mut device = no_device();
            // SAFETY: the list is alive. It ends with an error.
            if unsafe { SetupDiEnumDeviceInfo(self.0, index, &mut device) }.is_err() {
                break;
            }
            let mut id = [0_u8; 512];
            // SAFETY: the device belongs to the list.
            let read = unsafe {
                SetupDiGetDeviceRegistryPropertyW(
                    self.0,
                    &device,
                    SPDRP_HARDWAREID,
                    None,
                    Some(&mut id),
                    None,
                )
            };
            if read.is_ok() && text(&id).eq_ignore_ascii_case(HARDWARE) {
                found.push(device);
            }
        }
        found
    }
}

fn no_device() -> SP_DEVINFO_DATA {
    SP_DEVINFO_DATA {
        cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    }
}

/// The first text in what Windows wrote.
fn text(bytes: &[u8]) -> String {
    let (chars, _) = bytes.as_chunks();
    let chars: Vec<u16> = chars.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let end = chars.iter().position(|c| *c == 0).unwrap_or(chars.len());
    String::from_utf16_lossy(&chars[..end])
}

/// Changes the default device. Windows has no documented way; its own settings use this.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self) -> HRESULT;
    fn get_device_format(&self) -> HRESULT;
    fn reset_device_format(&self) -> HRESULT;
    fn set_device_format(&self) -> HRESULT;
    fn get_processing_period(&self) -> HRESULT;
    fn set_processing_period(&self) -> HRESULT;
    fn get_share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn get_property_value(&self) -> HRESULT;
    fn set_property_value(&self) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Our speaker also counts when the user has turned it off: the driver works.
const SHOWN: DEVICE_STATE = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_DISABLED.0);

/// COM stays on until the program ends.
fn speakers() -> windows::core::Result<IMMDeviceEnumerator> {
    // SAFETY: plain COM calls.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }
}

fn id(device: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: the text is freed once.
    unsafe {
        let id = device.GetId()?;
        let text = id.to_string();
        CoTaskMemFree(Some(id.as_ptr().cast::<c_void>()));
        Ok(text?)
    }
}

fn is_own(device: &IMMDevice) -> bool {
    // SAFETY: plain COM calls; the value frees itself.
    let value = unsafe {
        device
            .OpenPropertyStore(STGM_READ)
            .and_then(|store| store.GetValue(&OWN_SPEAKER))
    };
    value.is_ok_and(|value| u32::try_from(&value) == Ok(1))
}

/// The id of our speaker, if it is in one of the states.
fn own_speaker(states: DEVICE_STATE) -> windows::core::Result<Option<String>> {
    // SAFETY: plain COM calls.
    unsafe {
        let list = speakers()?.EnumAudioEndpoints(eRender, states)?;
        for index in 0..list.GetCount()? {
            // One that has just gone must not hide the others.
            if let Ok(device) = list.Item(index)
                && is_own(&device)
            {
                return id(&device).map(Some);
            }
        }
    }
    Ok(None)
}

/// The default speakers by role.
struct Defaults(Vec<DefaultDevice>);

struct DefaultDevice {
    role: ERole,
    id: String,
    /// Our own one. Windows gives it another id with every installation.
    own: bool,
}

/// The default speaker of a role, if there is a speaker.
fn default_speaker(role: ERole) -> windows::core::Result<Option<IMMDevice>> {
    // SAFETY: plain COM call.
    match unsafe { speakers()?.GetDefaultAudioEndpoint(eRender, role) } {
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(None),
        device => device.map(Some),
    }
}

impl Defaults {
    fn now() -> windows::core::Result<Self> {
        let mut found = Vec::new();
        for role in [eConsole, eMultimedia, eCommunications] {
            if let Some(device) = default_speaker(role)? {
                found.push(DefaultDevice {
                    role,
                    id: id(&device)?,
                    own: is_own(&device),
                });
            }
        }
        Ok(Self(found))
    }

    /// Tries for a while: after a change of version our own speaker is gone for a moment.
    fn put_back(&self) -> windows::core::Result<()> {
        let until = Instant::now() + APPEARS;
        loop {
            let result = self.0.iter().try_for_each(DefaultDevice::put_back);
            if result.is_ok() || Instant::now() >= until {
                return result;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl DefaultDevice {
    /// Succeeds once Windows reports the speaker as the default: the call to change it is
    /// undocumented, so its own answer does not count.
    fn put_back(&self) -> windows::core::Result<()> {
        let wanted = if self.own {
            own_speaker(DEVICE_STATE_ACTIVE)?
        } else {
            Some(self.id.clone())
        };
        let Some(wanted) = wanted else {
            // Without our device there is nothing to put back; with it, Windows needs a moment.
            if Devices::root()?.ours().is_empty() {
                return Ok(());
            }
            return Err(ERROR_NOT_FOUND.to_hresult().into());
        };
        let is_default = || -> windows::core::Result<bool> {
            let now = default_speaker(self.role)?;
            Ok(now.map(|device| id(&device)).transpose()?.as_ref() == Some(&wanted))
        };
        if is_default()? {
            return Ok(());
        }
        // SAFETY: `speakers` has turned COM on; the text lives through the call.
        unsafe {
            let config: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
            let id = HSTRING::from(&wanted);
            config
                .set_default_endpoint(PCWSTR(id.as_ptr()), self.role)
                .ok()?;
        }
        if is_default()? {
            Ok(())
        } else {
            Err(ERROR_NOT_FOUND.to_hresult().into())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    const OURS: &str = "[Version]\r\nCatalogFile = SoundStudio-Speaker.cat\r\n\
        [Models]\r\n%Device% = Speaker, ROOT\\SoundStudioSpeaker\r\n";

    fn wide(text: &str) -> Vec<u8> {
        let units = std::iter::once(0xFEFF).chain(text.encode_utf16());
        units.flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn knows_our_inf_in_plain_text() {
        assert!(is_ours(OURS.as_bytes()));
    }

    #[test]
    fn knows_our_inf_in_utf_16() {
        assert!(is_ours(&wide(OURS)));
    }

    #[test]
    fn leaves_the_inf_of_somebody_else_alone() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, inf: &[u8]| std::fs::write(folder.path().join(name), inf).unwrap();
        file("OEM3.INF", &wide(OURS));
        // Each has only one of the two marks.
        file("oem4.inf", b"CatalogFile = soundstudio-speaker.cat");
        file("oem5.inf", br"%Device% = Speaker, ROOT\SoundStudioSpeaker");
        file(
            "oem6.inf",
            br"CatalogFile = deckstudio-microphone.cat ROOT\DeckStudioMicrophone",
        );
        // Not a package that somebody installed.
        file("speaker.inf", OURS.as_bytes());
        file("oem7.pnf", OURS.as_bytes());
        assert_eq!(packages_in(folder.path()).unwrap(), ["oem3.inf"]);
    }

    #[test]
    fn skips_an_inf_that_cannot_be_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name| folder.path().join(name);
        std::fs::write(path("oem1.inf"), OURS).unwrap();
        std::fs::write(path("oem2.inf"), OURS).unwrap();
        let mut alone = std::fs::OpenOptions::new();
        let _locked = alone
            .read(true)
            .share_mode(0)
            .open(path("oem1.inf"))
            .unwrap();
        assert!(std::fs::read(path("oem1.inf")).is_err());
        assert_eq!(packages_in(folder.path()).unwrap(), ["oem2.inf"]);
    }

    /// Only reads, so it is safe on any computer.
    #[test]
    fn asks_windows_what_is_installed() {
        let nothing = Windows.nothing_installed().unwrap();
        assert!(!nothing || !Windows.is_current().unwrap());
        Defaults::now().unwrap();
    }

    #[test]
    fn reads_the_first_text() {
        let bytes: Vec<u8> = "ab\0c\0\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(text(&bytes), "ab");
        assert_eq!(text(&[]), "");
    }
}
