//! Tauri shell: passes commands to the session and its state back to the interface.

mod background;
mod session;
mod store;
mod system;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use sound_audio::devices::{DeviceInfo, DeviceKind, DeviceWatch, list_devices, watch_devices};
use sound_audio::engine::{Meters, play_test_sound};
use sound_dsp::params::{ParamStore, by_key};
use sound_routing::{CableError, WindowsEndpoints};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use background::WindowShown;
use session::{AppState, CableSetup, Reply, Session, Take, describe};
use store::{Mode, Preset, PresetKind, Store};
use system::{Power, RealAudio, RealRouting, SleepWatch, watch_sleep};

const TICK: Duration = Duration::from_millis(50);
const CABLE_PAGE: &str = "https://vb-audio.com/Cable/";

struct Shared {
    session: Mutex<Session>,
    /// Beside the session, so that controls move even while a device is being opened.
    params: Arc<ParamStore>,
    params_moved: Arc<AtomicBool>,
    /// What the interface was told last.
    told: Mutex<Option<AppState>>,
}

type App = Arc<Shared>;

impl Shared {
    fn session(&self) -> MutexGuard<'_, Session> {
        // After a panic the session is still the only way to give the speaker back.
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends the state if it changed. A moved control alone does not count: the interface
    /// already knows, and an echo would fight with the finger on the fader.
    /// Takes over the session's lock and lets go of it only once its turn to tell is certain, or
    /// an older state could arrive after a newer one.
    fn tell(&self, handle: &AppHandle, session: MutexGuard<'_, Session>) {
        let state = session.state();
        let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        drop(session);
        let same = told.as_ref().is_some_and(|old| {
            let old = AppState {
                params: state.params.clone(),
                ..old.clone()
            };
            old == state
        });
        if !same {
            let _ = handle.emit("state", &state);
            *told = Some(state);
        }
    }
}

/// Runs `work` away from the interface's thread, since devices can take a second to open.
async fn with_session<T: Send + 'static>(
    app: State<'_, App>,
    handle: AppHandle,
    work: impl FnOnce(&mut Session) -> T + Send + 'static,
) -> Reply<T> {
    let app = app.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut session = app.session();
        let result = work(&mut session);
        app.tell(&handle, session);
        result
    })
    .await
    .map_err(|_| "Ứng dụng gặp lỗi. Hãy đóng rồi mở lại.".to_owned())
}

#[tauri::command]
async fn get_state(app: State<'_, App>, handle: AppHandle) -> Reply<AppState> {
    with_session(app, handle, |s| s.state()).await
}

#[tauri::command]
fn set_param(app: State<'_, App>, key: String, value: f32) -> Reply<f32> {
    let id = by_key(&key).ok_or("Không có mục chỉnh này.")?;
    let stored = app.params.set(id, value);
    app.params_moved.store(true, Ordering::Relaxed);
    Ok(stored)
}

#[tauri::command]
async fn set_output_volume(app: State<'_, App>, handle: AppHandle, value: f32) -> Reply<f32> {
    with_session(app, handle, move |s| s.set_output_volume(value)).await?
}

#[tauri::command]
async fn select_mic(app: State<'_, App>, handle: AppHandle, id: String) -> Reply {
    with_session(app, handle, move |s| s.select_mic(&id)).await?
}

#[tauri::command]
async fn select_output(app: State<'_, App>, handle: AppHandle, id: String) -> Reply {
    with_session(app, handle, move |s| s.select_output(&id)).await?
}

#[tauri::command]
async fn set_always_shared(app: State<'_, App>, handle: AppHandle, on: bool) -> Reply {
    with_session(app, handle, move |s| s.set_always_shared(on)).await?
}

#[tauri::command]
async fn set_mode(app: State<'_, App>, handle: AppHandle, mode: Mode) -> Reply {
    with_session(app, handle, move |s| s.set_mode(mode)).await?
}

#[tauri::command]
async fn start(app: State<'_, App>, handle: AppHandle) -> Reply {
    with_session(app, handle, Session::start).await?
}

#[tauri::command]
async fn stop(app: State<'_, App>, handle: AppHandle) -> Reply {
    with_session(app, handle, Session::stop).await
}

#[tauri::command]
async fn enable_voice(app: State<'_, App>, handle: AppHandle) -> Reply {
    with_session(app, handle, Session::enable_voice).await?
}

#[tauri::command]
async fn set_ambient(app: State<'_, App>, handle: AppHandle, on: bool) -> Reply {
    with_session(app, handle, move |s| s.set_ambient(on)).await?
}

#[tauri::command]
async fn choose_ambient(app: State<'_, App>, handle: AppHandle, id: String, on: bool) -> Reply {
    with_session(app, handle, move |s| s.choose_ambient(&id, on)).await?
}

#[tauri::command]
async fn set_ambient_level(
    app: State<'_, App>,
    handle: AppHandle,
    id: String,
    value: f32,
) -> Reply<f32> {
    with_session(app, handle, move |s| s.set_ambient_level(&id, value)).await?
}

/// Ctrl+Alt+X was pressed, in whatever program.
fn on_hotkey(handle: &AppHandle) {
    let handle = handle.clone();
    // A microphone can take a moment to open, and this is the thread of the window.
    thread::spawn(move || {
        let app = handle.state::<App>().inner().clone();
        let mut session = app.session();
        let ask = session.toggle_ambient();
        app.tell(&handle, session);
        if ask {
            background::show_window(&handle);
        }
    });
}

#[tauri::command]
async fn reclaim_default(app: State<'_, App>, handle: AppHandle) -> Reply {
    with_session(app, handle, Session::reclaim_default).await?
}

#[tauri::command]
async fn test_output(app: State<'_, App>, handle: AppHandle, id: String) -> Reply {
    with_session(app, handle, move |s| {
        s.may_test(&id)?;
        play_test_sound(&id).map_err(|e| describe(&e))
    })
    .await?
}

#[tauri::command]
async fn apply_preset(app: State<'_, App>, handle: AppHandle, id: String) -> Reply {
    with_session(app, handle, move |s| s.apply_preset(&id)).await?
}

#[tauri::command]
async fn save_preset(
    app: State<'_, App>,
    handle: AppHandle,
    name: String,
    kind: PresetKind,
) -> Reply<Preset> {
    with_session(app, handle, move |s| s.save_preset(&name, kind)).await?
}

#[tauri::command]
async fn rename_preset(app: State<'_, App>, handle: AppHandle, id: String, name: String) -> Reply {
    with_session(app, handle, move |s| s.rename_preset(&id, &name)).await?
}

#[tauri::command]
async fn delete_preset(app: State<'_, App>, handle: AppHandle, id: String) -> Reply {
    with_session(app, handle, move |s| s.delete_preset(&id)).await?
}

#[tauri::command]
async fn record_start(app: State<'_, App>, handle: AppHandle) -> Reply {
    with_session(app, handle, Session::record_start).await?
}

#[tauri::command]
async fn record_stop(app: State<'_, App>, handle: AppHandle) -> Reply<Take> {
    with_session(app, handle, Session::record_stop).await?
}

#[tauri::command]
async fn open_link(app: State<'_, App>, handle: AppHandle, target: String) -> Reply {
    let failed = |_| "Không mở được. Hãy thử lại.".to_owned();
    match target.as_str() {
        "sound-settings" => {
            tauri_plugin_opener::open_url("ms-settings:sound", None::<&str>).map_err(failed)
        }
        "recordings" => {
            let folder = with_session(app, handle, |s| s.recordings_folder()).await?;
            std::fs::create_dir_all(&folder)
                .map_err(|_| "Không mở được thư mục thu âm.".to_owned())?;
            tauri_plugin_opener::open_path(folder, None::<&str>).map_err(failed)
        }
        _ => Err("Không có liên kết này.".into()),
    }
}

/// Runs the setup of VB-CABLE that the installer brought. A development build has none, and opens
/// the page of VB-Audio instead.
#[tauri::command]
async fn install_cable(app: State<'_, App>, handle: AppHandle) -> Reply {
    if !sound_routing::is_cable_bundled() {
        return tauri_plugin_opener::open_url(CABLE_PAGE, None::<&str>)
            .map_err(|_| "Không mở được. Hãy thử lại.".to_owned());
    }
    with_session(app.clone(), handle.clone(), Session::cable_setup_starts).await??;
    // Without the session's lock: the user may take long to answer.
    let result = tauri::async_runtime::spawn_blocking(sound_routing::install_cable).await;
    let result = result.unwrap_or(Err(CableError::NotInstalled));
    let ended = match result {
        Ok(()) => CableSetup::Done,
        Err(CableError::TurnedOff) => CableSetup::TurnedOff,
        Err(_) => CableSetup::Idle,
    };
    with_session(app, handle, move |s| s.cable_setup_ended(ended)).await?;
    match result {
        // A notice tells what to do.
        Err(CableError::TurnedOff) => Ok(()),
        result => result.map_err(|e| describe_cable(&e)),
    }
}

fn describe_cable(error: &CableError) -> String {
    match error {
        CableError::Refused => {
            "Windows chưa được phép cài VB-CABLE. Hãy thử lại và chọn Yes khi Windows hỏi quyền."
        }
        CableError::NotOriginal(_) => {
            "Bộ cài VB-CABLE đi kèm đã bị thay đổi nên không được chạy. Hãy cài lại SoundStudio, hoặc tải ở www.vb-cable.com."
        }
        CableError::TurnedOff => "VB-CABLE đang bị tắt trong Windows.",
        CableError::NotBundled | CableError::NotStarted(_) | CableError::NotInstalled => {
            "Chưa cài được VB-CABLE. Hãy khởi động lại máy rồi thử lại, hoặc tải ở www.vb-cable.com."
        }
    }
    .to_owned()
}

#[tauri::command]
fn starts_with_windows(handle: AppHandle) -> bool {
    handle.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
fn set_starts_with_windows(handle: AppHandle, on: bool) -> Reply {
    let entry = handle.autolaunch();
    let done = if on { entry.enable() } else { entry.disable() };
    done.map_err(|_| "Windows không cho đổi mục này.".to_owned())
}

/// The levels the interface shows.
#[derive(Clone, Serialize)]
struct Levels {
    mic: f32,
    voice: f32,
    music: f32,
    master: f32,
    ambient: f32,
}

impl From<Meters> for Levels {
    fn from(m: Meters) -> Self {
        Self {
            mic: m.mic,
            voice: m.voice,
            music: m.music,
            master: m.master,
            ambient: m.ambient,
        }
    }
}

fn keep_ticking(app: App, handle: AppHandle) {
    thread::spawn(move || {
        loop {
            thread::sleep(TICK);
            let mut session = app.session();
            let meters = session.tick(Instant::now());
            if let Some(meters) = meters
                && handle.state::<WindowShown>().get()
            {
                let _ = handle.emit("meters", Levels::from(meters));
            }
            app.tell(&handle, session);
        }
    });
}

/// Only names: without them everything works the same. The own speaker already has its own.
fn name_devices() {
    let own = |d: &DeviceInfo| d.kind == DeviceKind::OwnSpeaker;
    let _ = if list_devices().is_ok_and(|devices| devices.iter().any(own)) {
        WindowsEndpoints.unname_cable()
    } else {
        WindowsEndpoints.name_cable()
    };
}

/// Kept for as long as the app runs.
struct Watches {
    _devices: Option<DeviceWatch>,
    _sleep: Option<SleepWatch>,
}

fn data_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("SoundStudio")
}

fn recordings_dir() -> PathBuf {
    dirs::audio_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("SoundStudio")
}

pub fn run() {
    // Two copies would fight over the default speaker. This must come first, so that a second
    // one ends before it touches anything.
    let builder =
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !background::asked_for(args.into_iter()) {
                background::show_window(app);
            }
        }));
    builder
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name("SoundStudio")
                .arg(background::FLAG)
                .build(),
        )
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _, event| {
                    if event.state() == ShortcutState::Pressed {
                        on_hotkey(app);
                    }
                })
                .build(),
        )
        .manage(WindowShown::default())
        .on_window_event(background::hide_on_close)
        .setup(|app| {
            let session = Session::new(
                Box::new(RealAudio),
                Box::new(RealRouting::new()),
                Store::new(data_dir()),
                recordings_dir(),
            );
            let shared: App = Arc::new(Shared {
                params: session.params(),
                params_moved: session.params_moved(),
                session: Mutex::new(session),
                told: Mutex::new(None),
            });
            app.manage(shared.clone());

            let for_devices = shared.clone();
            let devices = watch_devices(Box::new(move || {
                for_devices.session().refresh_devices();
                // VB-CABLE may just have been installed, and its setup writes the names last,
                // which Windows does not report.
                thread::spawn(|| {
                    for pause in [0, 5, 15] {
                        thread::sleep(Duration::from_secs(pause));
                        name_devices();
                    }
                });
            }));
            let for_sleep = shared.clone();
            let sleep = watch_sleep(Box::new(move |power| match power {
                Power::Sleeps => for_sleep.session().on_sleep(),
                Power::Woke => for_sleep.session().on_wake(Instant::now()),
            }));
            app.manage(Watches {
                _devices: devices.ok(),
                _sleep: sleep,
            });
            // Another program may have these keys already; the button still works then.
            let keys = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyX);
            let works = app.global_shortcut().register(keys).is_ok();
            shared.session().set_hotkey(works);
            background::add_tray_icon(app.handle())?;
            thread::spawn(name_devices);
            // The user wants music as soon as the app is open, whichever mode was used last.
            shared.session().listen_when_ready(Instant::now());
            if !background::asked_for(std::env::args()) {
                background::show_window(app.handle());
            }
            keep_ticking(shared, app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_param,
            set_output_volume,
            select_mic,
            select_output,
            set_always_shared,
            set_mode,
            starts_with_windows,
            set_starts_with_windows,
            start,
            stop,
            enable_voice,
            set_ambient,
            choose_ambient,
            set_ambient_level,
            reclaim_default,
            test_output,
            apply_preset,
            save_preset,
            rename_preset,
            delete_preset,
            record_start,
            record_stop,
            open_link,
            install_cable,
        ])
        .build(tauri::generate_context!())
        .expect("error while starting SoundStudio")
        .run(|handle, event| {
            if let RunEvent::Exit = event {
                let app = handle.state::<App>().inner().clone();
                app.session().stop();
            }
        });
}
