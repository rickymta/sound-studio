//! The Windows calls: which speaker is the default, and changing it.

use std::time::{Duration, Instant};

use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_DeviceDesc, PKEY_Device_FriendlyName, PKEY_DeviceInterface_FriendlyName,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    DEVICE_STATE, DEVICE_STATE_ACTIVE, DEVICE_STATE_DISABLED, DEVICE_STATE_UNPLUGGED, EDataFlow,
    ERole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eCommunications, eConsole,
    eMultimedia, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVAR_CHANGE_FLAGS, PROPVARIANT, PropVariantChangeType,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ, STGM_READWRITE,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR};

use crate::RouteError;

/// The roles this app switches. Communications is left out on purpose: calls
/// must keep using the speaker the user picked for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RouteRole {
    Console,
    Multimedia,
}

impl RouteRole {
    pub const ALL: [Self; 2] = [Self::Console, Self::Multimedia];
}

pub trait Endpoints {
    fn default_render(&self, r: RouteRole) -> Option<String>;
    /// Whether the device is present and usable right now.
    fn exists(&self, id: &str) -> bool;
    fn set_default(&self, id: &str, r: RouteRole) -> Result<(), RouteError>;
    /// Level (0 to 1) and mute.
    fn volume(&self, id: &str) -> Option<(f32, bool)>;
    fn set_volume(&self, id: &str, scalar: f32, mute: bool) -> Result<(), RouteError>;
    /// The first usable speaker that is neither CABLE, nor FxSound, nor this app's own.
    fn first_real_render(&self) -> Option<String>;
    /// Whether the device belongs to VB-CABLE or is this app's own speaker. Needed when the
    /// cable's id is unknown: the state file is corrupt, or a new driver changed the id.
    fn is_cable(&self, id: &str) -> bool;
    /// Whether the device is an end of the usual VB-CABLE or this app's own speaker: what this app
    /// switches to by itself. Other cables of the same maker belong to somebody else.
    fn is_usual_cable(&self, id: &str) -> bool;
    /// Whether the device is this app's own speaker.
    fn is_own_speaker(&self, id: &str) -> bool;
}

pub struct WindowsEndpoints;

impl RouteRole {
    fn native(self) -> ERole {
        match self {
            Self::Console => eConsole,
            Self::Multimedia => eMultimedia,
        }
    }
}

/// Undocumented, but unchanged since Windows 7 and used by every tool that
/// switches speakers. Only the position of `SetDefaultEndpoint` matters; the ten
/// methods before it are placeholders and must never be called.
#[windows::core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn reserved1(&self) -> HRESULT;
    fn reserved2(&self) -> HRESULT;
    fn reserved3(&self) -> HRESULT;
    fn reserved4(&self) -> HRESULT;
    fn reserved5(&self) -> HRESULT;
    fn reserved6(&self) -> HRESULT;
    fn reserved7(&self) -> HRESULT;
    fn reserved8(&self) -> HRESULT;
    fn reserved9(&self) -> HRESULT;
    fn reserved10(&self) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// What VB-Audio calls each end of the cable, and what it is called while this app is installed.
/// Windows adds the driver's name in brackets, and that stays. DeckStudio tells its users to choose
/// the recording end by this name: it plays the phone into the cable while SoundStudio does not.
const CABLE_ENDS: [(EDataFlow, &str, &str); 2] = [
    (eRender, "CABLE Input", "SoundStudio"),
    (eCapture, "CABLE Output", "SoundStudio Output"),
];

/// The driver of this app's own speaker sets this property of the device to 1.
pub const OWN_SPEAKER: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x6e3c0b5a_9d47_4c1e_8f62_2a7b51d0c983),
    pid: 2,
};

/// How long Windows may take to report a new default speaker.
const SWITCH_TIMEOUT: Duration = Duration::from_millis(500);

/// COM on the current thread, for as long as this lives.
struct Com {
    entered: bool,
}

impl Com {
    fn enter() -> Self {
        // SAFETY: paired with the call in `drop` on the same thread, as `Com` never
        // leaves the function that made it. A thread already in the other mode
        // reports an error, needs no pairing, and works for these calls too.
        Self {
            entered: unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok(),
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.entered {
            // SAFETY: see `enter`.
            unsafe { CoUninitialize() };
        }
    }
}

/// Runs `f` with the device list; every COM object it makes is gone before COM is left.
fn with_devices<T>(
    f: impl FnOnce(&IMMDeviceEnumerator) -> windows::core::Result<T>,
) -> windows::core::Result<T> {
    let _com = Com::enter();
    // SAFETY: COM is initialised on this thread.
    let devices = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
    f(&devices)
}

fn device_id(device: &IMMDevice) -> windows::core::Result<String> {
    // SAFETY: Windows returns a NUL-terminated string that the caller frees.
    unsafe {
        let raw = device.GetId()?;
        let id = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(id?)
    }
}

/// The device's own name and that of the hardware or driver behind it.
fn names(device: &IMMDevice) -> windows::core::Result<[String; 2]> {
    // SAFETY: plain COM calls; the returned values free themselves.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        Ok([
            store.GetValue(&PKEY_Device_FriendlyName)?.to_string(),
            store
                .GetValue(&PKEY_DeviceInterface_FriendlyName)?
                .to_string(),
        ])
    }
}

/// The name of the hardware or driver behind a device.
fn driver_of(id: &str) -> windows::core::Result<String> {
    // SAFETY: plain COM call; the id outlives it.
    with_devices(|devices| names(&unsafe { devices.GetDevice(&HSTRING::from(id)) }?))
        .map(|[_, driver]| driver)
}

fn is_cable_name(names: &[String; 2]) -> bool {
    // The driver's name stays when the user renames the device.
    names
        .iter()
        .any(|n| n.contains("VB-Audio") && n.to_lowercase().contains("cable"))
}

/// The cable this app uses, given the name of its driver. Others of the same maker, such as Cable
/// A, may be there for something else.
fn is_usual_cable(driver: &str) -> bool {
    driver.to_lowercase().contains("vb-audio virtual cable")
}

/// What to call an end of a cable instead of `now`, or nothing if its name is to stay.
fn new_name(flow: EDataFlow, driver: &str, now: &str, for_app: bool) -> Option<&'static str> {
    if !is_usual_cable(driver) {
        return None;
    }
    CABLE_ENDS.iter().find_map(|&(end, original, ours)| {
        let (from, to) = if for_app {
            (original, ours)
        } else {
            (ours, original)
        };
        (end == flow && now == from).then_some(to)
    })
}

/// Newer versions add a second playback end, "CABLE In 16ch" or "CABLE In 16 Ch".
fn has_16_channels(name: &str) -> bool {
    name.to_lowercase().replace(' ', "").contains("16ch")
}

fn is_own_mark(value: &PROPVARIANT) -> bool {
    u32::try_from(value).is_ok_and(|mark| mark == 1)
}

/// Whether this is the app's own virtual speaker, whatever the user calls it.
fn is_own(device: &IMMDevice) -> windows::core::Result<bool> {
    // SAFETY: plain COM calls; the returned value frees itself.
    let mark = unsafe { device.OpenPropertyStore(STGM_READ)?.GetValue(&OWN_SPEAKER) }?;
    Ok(is_own_mark(&mark))
}

fn is_fxsound_name(names: &[String; 2]) -> bool {
    names.iter().any(|n| n.to_lowercase().contains("fxsound"))
}

fn is_real(names: &[String; 2], own: bool) -> bool {
    !own && !is_cable_name(names) && !is_fxsound_name(names)
}

/// The id of the default device of a role, if there is one.
fn default_device(flow: EDataFlow, role: ERole) -> Option<String> {
    // SAFETY: plain COM call on an object that is alive.
    with_devices(|devices| unsafe { device_id(&devices.GetDefaultAudioEndpoint(flow, role)?) }).ok()
}

/// Whether Windows did it only shows afterwards. The id settles whether it is about playing or
/// recording.
fn make_default(id: &str, role: ERole) -> windows::core::Result<()> {
    let _com = Com::enter();
    // SAFETY: COM is initialised, the interface is declared as Windows lays it out, and the id is
    // NUL-terminated and outlives the call.
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)?;
        let id = HSTRING::from(id);
        policy.set_default_endpoint(PCWSTR(id.as_ptr()), role).ok()
    }
}

/// The default devices of every role, for playing and for recording. Windows likes to make a new
/// device the default, and a cable is silent.
pub(crate) struct Defaults(Vec<(EDataFlow, ERole, String)>);

impl Defaults {
    pub(crate) fn now() -> Self {
        let mut found = Vec::new();
        for flow in [eRender, eCapture] {
            for role in [eConsole, eMultimedia, eCommunications] {
                found.extend(default_device(flow, role).map(|id| (flow, role, id)));
            }
        }
        Self(found)
    }

    /// Takes the usual cable out of every role it has got since. Anything else that is the default
    /// meanwhile was chosen by the user.
    pub(crate) fn put_back(&self) {
        for (flow, role, id) in &self.0 {
            let on_cable = default_device(*flow, *role)
                .is_some_and(|now| now != *id && WindowsEndpoints.is_usual_cable(&now));
            if on_cable {
                // The cable works all the same, and the user can choose another speaker.
                let _ = make_default(id, *role);
            }
        }
    }
}

fn endpoint_volume(
    devices: &IMMDeviceEnumerator,
    id: &str,
) -> windows::core::Result<IAudioEndpointVolume> {
    // SAFETY: COM is initialised by `with_devices`, and the id outlives the call.
    unsafe {
        devices
            .GetDevice(&HSTRING::from(id))?
            .Activate(CLSCTX_ALL, None)
    }
}

impl WindowsEndpoints {
    /// The first active speaker that satisfies `wanted`, given its names.
    fn find(wanted: impl Fn(&[String; 2], &IMMDevice) -> bool) -> Option<String> {
        with_devices(|devices| {
            // SAFETY: plain COM calls on objects that are alive.
            unsafe {
                let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
                for index in 0..list.GetCount()? {
                    // One unreadable device must not hide the others.
                    if let Ok(device) = list.Item(index)
                        && names(&device).is_ok_and(|n| wanted(&n, &device))
                    {
                        return device_id(&device).map(Some);
                    }
                }
                Ok(None)
            }
        })
        .ok()
        .flatten()
    }

    /// The speaker side of VB-CABLE, if it is installed and enabled.
    pub fn find_cable(&self) -> Option<String> {
        // Prefer the usual end to the one with 16 channels, whatever it is called.
        // Another cable of its maker may be there for something else: the engine skips it, too.
        Self::find(|n, _| is_usual_cable(&n[1]) && !has_16_channels(&n[0]))
            .or_else(|| Self::find(|n, _| is_cable_name(n) && !has_16_channels(&n[0])))
            .or_else(|| Self::find(|n, _| is_cable_name(n)))
    }

    /// Whether the usual VB-CABLE is installed, even if the user turned it off.
    pub fn has_cable(&self) -> Result<bool, RouteError> {
        let mut found = false;
        Self::each_cable_end(|_, _| {
            found = true;
            Ok(())
        })?;
        Ok(found)
    }

    /// Whether the user turned off an end of the usual cable that this app needs.
    pub fn is_cable_turned_off(&self) -> bool {
        let mut off = false;
        let read = Self::each_cable_end(|_, device| {
            // SAFETY: plain COM call on an object that is alive.
            let state = unsafe { device.GetState() }?;
            off |= state == DEVICE_STATE_DISABLED && !has_16_channels(&names(device)?[0]);
            Ok(())
        });
        read.is_ok() && off
    }

    pub fn has_own_speaker(&self) -> bool {
        Self::find(|_, device| is_own(device).unwrap_or(false)).is_some()
    }

    /// Shows this app's names in Windows' lists of devices. A name the user chose stays.
    pub fn name_cable(&self) -> Result<(), RouteError> {
        Self::rename_cable(true)
    }

    /// Undoes `name_cable`.
    pub fn unname_cable(&self) -> Result<(), RouteError> {
        Self::rename_cable(false)
    }

    /// Calls `f` with every end of the usual cable, also with one that is turned off.
    fn each_cable_end(
        mut f: impl FnMut(EDataFlow, &IMMDevice) -> windows::core::Result<()>,
    ) -> Result<(), RouteError> {
        let states = DEVICE_STATE(
            DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_DISABLED.0 | DEVICE_STATE_UNPLUGGED.0,
        );
        with_devices(|devices| {
            for flow in [eRender, eCapture] {
                // SAFETY: plain COM calls on objects that are alive.
                unsafe {
                    let list = devices.EnumAudioEndpoints(flow, states)?;
                    for index in 0..list.GetCount()? {
                        // One unreadable device must not hide the others.
                        if let Ok(device) = list.Item(index)
                            && names(&device).is_ok_and(|n| is_usual_cable(&n[1]))
                        {
                            f(flow, &device)?;
                        }
                    }
                }
            }
            Ok(())
        })?;
        Ok(())
    }

    fn rename_cable(for_app: bool) -> Result<(), RouteError> {
        Self::each_cable_end(|flow, device| {
            // SAFETY: plain COM calls on objects that are alive; the values free themselves.
            unsafe {
                let store = device.OpenPropertyStore(STGM_READ)?;
                let now = store.GetValue(&PKEY_Device_DeviceDesc)?.to_string();
                let driver = store
                    .GetValue(&PKEY_DeviceInterface_FriendlyName)?
                    .to_string();
                let Some(to) = new_name(flow, &driver, &now, for_app) else {
                    return Ok(());
                };
                let mut name = PROPVARIANT::default();
                PropVariantChangeType(
                    &mut name,
                    &PROPVARIANT::from(to),
                    PROPVAR_CHANGE_FLAGS(0),
                    VT_LPWSTR,
                )?;
                let store = device.OpenPropertyStore(STGM_READWRITE)?;
                store.SetValue(&PKEY_Device_DeviceDesc, &name)?;
                store.Commit()
            }
        })
    }
}

impl Endpoints for WindowsEndpoints {
    fn default_render(&self, r: RouteRole) -> Option<String> {
        default_device(eRender, r.native())
    }

    fn exists(&self, id: &str) -> bool {
        // SAFETY: plain COM calls; the id outlives them.
        with_devices(|devices| unsafe { devices.GetDevice(&HSTRING::from(id))?.GetState() })
            .is_ok_and(|state| state == DEVICE_STATE_ACTIVE)
    }

    fn set_default(&self, id: &str, r: RouteRole) -> Result<(), RouteError> {
        make_default(id, r.native())?;
        // The interface is undocumented: believe the result, not the return value.
        let deadline = Instant::now() + SWITCH_TIMEOUT;
        while self.default_render(r).as_deref() != Some(id) {
            if Instant::now() >= deadline {
                return Err(RouteError::SwitchIgnored);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    fn volume(&self, id: &str) -> Option<(f32, bool)> {
        with_devices(|devices| {
            let volume = endpoint_volume(devices, id)?;
            // SAFETY: plain COM calls on an object that is alive.
            unsafe {
                Ok((
                    volume.GetMasterVolumeLevelScalar()?,
                    volume.GetMute()?.as_bool(),
                ))
            }
        })
        .ok()
    }

    fn set_volume(&self, id: &str, scalar: f32, mute: bool) -> Result<(), RouteError> {
        with_devices(|devices| {
            let volume = endpoint_volume(devices, id)?;
            // SAFETY: plain COM calls; a null event context is allowed.
            unsafe {
                volume.SetMasterVolumeLevelScalar(scalar.clamp(0.0, 1.0), std::ptr::null())?;
                volume.SetMute(mute, std::ptr::null())
            }
        })?;
        Ok(())
    }

    fn first_real_render(&self) -> Option<String> {
        // A device that cannot be asked might be ours, so it does not count.
        Self::find(|n, device| is_own(device).is_ok_and(|own| is_real(n, own)))
    }

    fn is_cable(&self, id: &str) -> bool {
        // SAFETY: plain COM call; the id outlives it.
        with_devices(|devices| names(&unsafe { devices.GetDevice(&HSTRING::from(id)) }?))
            .is_ok_and(|n| is_cable_name(&n))
            || self.is_own_speaker(id)
    }

    fn is_usual_cable(&self, id: &str) -> bool {
        driver_of(id).is_ok_and(|driver| is_usual_cable(&driver)) || self.is_own_speaker(id)
    }

    fn is_own_speaker(&self, id: &str) -> bool {
        // SAFETY: plain COM call; the id outlives it.
        with_devices(|devices| is_own(&unsafe { devices.GetDevice(&HSTRING::from(id)) }?))
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(device: &str, driver: &str) -> [String; 2] {
        [device.into(), driver.into()]
    }

    #[test]
    fn cable_is_known_by_its_driver_even_when_renamed() {
        let driver = "VB-Audio Virtual Cable";
        assert!(is_cable_name(&pair(
            "CABLE Input (VB-Audio Virtual Cable)",
            driver
        )));
        assert!(is_cable_name(&pair("Karaoke", driver)));
        assert!(!is_cable_name(&pair(
            "Speakers (Cable Matters USB)",
            "Cable Matters USB"
        )));
        assert!(!is_cable_name(&pair(
            "Speakers",
            "High Definition Audio Device"
        )));
    }

    /// Only creates the object; changes nothing.
    #[test]
    #[ignore = "needs audio hardware"]
    fn windows_still_has_the_undocumented_interface() {
        let _com = Com::enter();
        // SAFETY: COM is initialised, and no method of the interface is called.
        let policy: windows::core::Result<IPolicyConfig> =
            unsafe { CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL) };
        policy.unwrap();
    }

    #[test]
    fn both_ends_of_the_usual_cable_take_a_name_and_give_it_back() {
        const DRIVER: &str = "VB-Audio Virtual Cable";
        for (flow, original, ours) in CABLE_ENDS {
            assert_eq!(new_name(flow, DRIVER, original, true), Some(ours));
            assert_eq!(new_name(flow, DRIVER, ours, false), Some(original));
            // Already done.
            assert_eq!(new_name(flow, DRIVER, ours, true), None);
            assert_eq!(new_name(flow, DRIVER, original, false), None);
            for for_app in [true, false] {
                // Chosen by the user, and an end that this app does not use.
                assert_eq!(new_name(flow, DRIVER, "Karaoke", for_app), None);
                assert_eq!(new_name(flow, DRIVER, "CABLE In 16ch", for_app), None);
                // The second cable belongs to DeckStudio.
                assert_eq!(new_name(flow, "VB-Audio Cable A", original, for_app), None);
                assert_eq!(new_name(flow, "VB-Audio Cable A", ours, for_app), None);
            }
        }
        assert_eq!(new_name(eCapture, DRIVER, "CABLE Input", true), None);
    }

    #[test]
    fn the_end_with_16_channels_is_known_in_both_spellings() {
        assert!(has_16_channels("CABLE In 16ch (VB-Audio Virtual Cable)"));
        assert!(has_16_channels("CABLE In 16 Ch (VB-Audio Virtual Cable)"));
        assert!(!has_16_channels("CABLE Input (VB-Audio Virtual Cable)"));
    }

    /// What `waveInGetDevCaps` has room for.
    #[test]
    fn older_programs_show_the_whole_name() {
        for (_, _, ours) in CABLE_ENDS {
            assert!(ours.chars().count() <= 31, "{ours}");
        }
    }

    /// Leaves the cable with its original names.
    #[test]
    #[ignore = "renames two devices for a moment"]
    fn the_cable_takes_the_names_of_the_app_and_gives_them_back() {
        let named = || {
            let mut found = Vec::new();
            WindowsEndpoints::each_cable_end(|flow, device| {
                found.push((flow, names(device)?[0].clone()));
                Ok(())
            })
            .unwrap();
            CABLE_ENDS.map(|(flow, original, ours)| {
                let has = |name: &str| {
                    let start = format!("{name} (VB-Audio");
                    found
                        .iter()
                        .any(|(f, n)| *f == flow && n.starts_with(&start))
                };
                (has(original), has(ours))
            })
        };
        let id = WindowsEndpoints.find_cable().unwrap();
        assert!(WindowsEndpoints.has_cable().unwrap());
        WindowsEndpoints.unname_cable().unwrap();
        assert_eq!(named(), [(true, false); 2]);
        WindowsEndpoints.name_cable().unwrap();
        assert_eq!(named(), [(false, true); 2]);
        assert_eq!(WindowsEndpoints.find_cable().unwrap(), id);
        assert!(WindowsEndpoints.is_cable(&id));
        WindowsEndpoints.unname_cable().unwrap();
        assert_eq!(named(), [(true, false); 2]);
    }

    #[test]
    fn own_speaker_is_known_by_its_mark_alone() {
        assert!(is_own_mark(&PROPVARIANT::from(1_u32)));
        assert!(!is_own_mark(&PROPVARIANT::from(0_u32)));
        // What Windows returns for a device without the property.
        assert!(!is_own_mark(&PROPVARIANT::default()));
    }

    #[test]
    fn a_real_speaker_is_neither_a_cable_nor_fxsound_nor_ours() {
        let desk = pair("Speakers", "High Definition Audio Device");
        assert!(is_real(&desk, false));
        assert!(!is_real(&desk, true), "renamed by the user, but still ours");
        assert!(!is_real(&pair("Karaoke", "VB-Audio Virtual Cable"), false));
        assert!(!is_real(&pair("FxSound", "FxSound Audio Enhancer"), false));
    }

    #[test]
    fn fxsound_is_known_by_either_name() {
        assert!(is_fxsound_name(&pair(
            "FxSound Speakers",
            "FxSound Audio Enhancer"
        )));
        assert!(!is_fxsound_name(&pair(
            "Speakers",
            "High Definition Audio Device"
        )));
    }
}
