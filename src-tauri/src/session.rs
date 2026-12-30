//! What the app is doing: which devices, on or off, which warnings. Talks to sound and Windows
//! only through traits, so every order of events can be tested.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sound_audio::devices::{
    AudioError, DeviceInfo, DeviceKind, Direction, suggest_mic, suggest_output,
};
use sound_audio::engine::{
    AmbientWish, EngineConfig, EngineEvent, EngineStatus, Meters, MusicSource, PHONE_ID, check_mic,
    check_output, find_source,
};
use sound_audio::recorder::{RecordError, RecordResult};
use sound_dsp::ambient::AMBIENT_SLOTS;
use sound_dsp::params::{ParamId, ParamStore, by_key, specs};

use crate::store::{
    AmbientChoice, Level, Mode, MusicLoudness, OutputSettings, Preset, PresetKind, Settings, Store,
    Values, all_values, apply, builtin_presets, capture,
};

/// The error is a sentence for the user.
pub type Reply<T = ()> = Result<T, String>;

pub trait Audio: Send {
    fn devices(&self) -> Result<Vec<DeviceInfo>, AudioError>;
    fn start(
        &self,
        config: &EngineConfig,
        params: Arc<ParamStore>,
    ) -> Result<Box<dyn Sound>, AudioError>;
    fn rivals(&self) -> Rivals;
}

/// Opened sound, silent until `play`.
pub trait Sound: Send {
    fn play(&mut self);
    fn close_output(&mut self);
    fn open_output(&mut self, id: &str, always_shared: bool) -> Result<(), AudioError>;
    fn reopen_mic(&mut self, id: &str) -> Result<(), AudioError>;
    fn close_mic(&mut self);
    /// Hears the room through these and no others. What does not open is left out.
    fn set_ambient(&mut self, wanted: &[AmbientWish]);
    fn ambient_live(&self) -> Vec<String>;
    fn poll(&mut self) -> Vec<EngineEvent>;
    fn meters(&self) -> Meters;
    fn status(&self) -> EngineStatus;
    fn record_start(&mut self, dir: &Path) -> Result<PathBuf, RecordError>;
    fn record_stop(&mut self) -> Option<RecordResult>;
    fn stop(self: Box<Self>);
}

/// Other programs that get in the way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rivals {
    pub fxsound: bool,
    pub deckstudio_mic: bool,
}

#[derive(Debug)]
pub enum TakeError {
    /// Nothing would give the speaker back after a crash, so it must not be taken.
    NoGuard,
    /// Windows did not allow the change; the old speaker is still the default.
    Refused,
}

pub trait Routing: Send {
    /// Makes the cable the default speaker; `fallback` is for when the old one is gone later.
    fn take(&mut self, cable: &str, fallback: &str) -> Result<(), TakeError>;
    /// The volume Windows has for a device.
    fn level(&self, id: &str) -> Option<Level>;
    fn set_level(&mut self, id: &str, level: Level);
    /// Gives the default speaker back. Harmless when it was not taken.
    fn restore(&mut self) -> Result<(), String>;
    /// False when nobody would give the speaker back after a crash and that cannot be mended.
    fn is_guarded(&mut self) -> bool;
    fn is_ours(&self) -> bool;
    fn reclaim(&mut self) -> Result<(), String>;
    fn set_fallback(&mut self, id: &str);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Notice {
    CableMissing,
    /// Its setup runs, or waits for the user to allow it.
    CableInstalling,
    /// It was installed from here; VB-Audio asks for a restart.
    CableRestart,
    /// It is installed, but the user turned it off in Windows.
    CableOff,
    /// Two sources of music; the own speaker is used.
    CableUnneeded,
    DefaultTaken,
    FxsoundRunning,
    DeckstudioMic,
    NoMusic,
    Bluetooth,
    SharedFallback,
    MicLost,
    OutputLost,
    MusicLost,
    GuardLost,
    ListenFailed,
    TooQuiet,
    HowlDucked,
    PolicyFailed,
    DiskFull,
    RecordError,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Take {
    pub folder: String,
    pub seconds: f64,
    pub dropped: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub started_at: Option<u64>,
    pub last: Option<Take>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AmbientStatus {
    /// Not chosen, or the room is not to be heard now.
    Off,
    Live,
    /// The phone does not send anything yet.
    Waiting,
    Unplugged,
    /// It is there but does not open.
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AmbientSource {
    pub id: String,
    pub name: String,
    pub chosen: bool,
    pub level: f32,
    pub status: AmbientStatus,
}

/// Hearing the room while headphones are on.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ambient {
    pub on: bool,
    /// The user has said that they wear headphones.
    pub known: bool,
    /// False when another program has the keys.
    pub hotkey: bool,
    pub sources: Vec<AmbientSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    pub running: bool,
    pub mode: Mode,
    pub voice_on: bool,
    pub mic_id: Option<String>,
    pub output_id: Option<String>,
    /// What Windows has for the output, 0 to 1; 0 when it is mute.
    pub output_volume: Option<f32>,
    pub devices: Vec<DeviceInfo>,
    pub params: Values,
    pub presets: Vec<Preset>,
    pub preset_id: Option<String>,
    pub music_preset_id: Option<String>,
    pub always_shared: bool,
    pub ambient: Ambient,
    pub latency_ms: Option<f32>,
    /// There is something to take the music from: the own speaker or VB-CABLE.
    pub cable_installed: bool,
    pub notices: Vec<Notice>,
    pub recording: Recording,
}

/// Things that went wrong and stay on screen until something is done about them.
#[derive(Default)]
struct Trouble {
    default_taken: bool,
    no_music: bool,
    mic_lost: bool,
    output_lost: bool,
    music_lost: bool,
    guard_lost: bool,
    listen_failed: bool,
    policy_failed: bool,
    disk_full: bool,
    record_error: bool,
    howl_until: Option<Instant>,
    rivals: Rivals,
}

const SLOW_CHECK: Duration = Duration::from_secs(1);
const NO_MUSIC_AFTER: Duration = Duration::from_secs(10);
const HOWL_SHOWN: Duration = Duration::from_secs(6);
/// Devices can be slow to appear after sign-in and after sleep.
const DEVICES_APPEAR: Duration = Duration::from_secs(60);
const SAVE_DELAY: Duration = Duration::from_millis(500);
/// −60 dBFS; an idle cable gives exact silence.
const MUSIC_FLOOR: f32 = 0.001;
/// A voice disappears long before the music does.
const QUIET: f32 = 0.05;
const PHONE_NAME: &str = "Điện thoại (DeckStudio)";
/// 10 dB more than the microphone gives: someone who calls sits farther away than a singer.
const AMBIENT_LEVEL: f32 = 60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CableSetup {
    /// Not started, or it failed.
    #[default]
    Idle,
    Running,
    Done,
    /// There is nothing to install.
    TurnedOff,
}

pub struct Session {
    audio: Box<dyn Audio>,
    routing: Box<dyn Routing>,
    store: Store,
    params: Arc<ParamStore>,
    /// Set whenever a control moved.
    params_moved: Arc<AtomicBool>,
    settings: Settings,
    presets: Vec<Preset>,
    devices: Vec<DeviceInfo>,
    recordings_dir: PathBuf,
    sound: Option<Box<dyn Sound>>,
    /// Settled when sound is turned on. A better one that appears later has to wait.
    source: Option<MusicSource>,
    /// The volume of the output. While sound is on the cable has the same, because that is
    /// where the volume keys go.
    level: Option<Level>,
    /// Where the cable was last seen.
    keys: Option<Level>,
    voice_on: bool,
    ambient_on: bool,
    hotkey: bool,
    trouble: Trouble,
    cable_setup: CableSetup,
    recording: Recording,
    /// The speaker could not be given back; tried again until it works.
    restore_pending: bool,
    music_heard: Option<Instant>,
    slow_checked: Option<Instant>,
    save_at: Option<Instant>,
    /// Tries to turn listening on until then.
    listen_until: Option<Instant>,
    /// Listening was on when the computer went to sleep.
    listen_on_wake: bool,
}

impl Session {
    pub fn new(
        audio: Box<dyn Audio>,
        mut routing: Box<dyn Routing>,
        store: Store,
        recordings_dir: PathBuf,
    ) -> Self {
        // After a crash this may be the first chance to give the speaker back.
        let restore_pending = routing.restore().is_err();
        let settings = store.load_settings();
        let params = Arc::new(ParamStore::new());
        for (key, &value) in &settings.params {
            if let Some(id) = by_key(key) {
                params.set(id, value);
            }
        }
        let presets = store.load_presets();
        let mut session = Self {
            audio,
            routing,
            store,
            params,
            params_moved: Arc::default(),
            settings,
            presets,
            devices: Vec::new(),
            recordings_dir,
            sound: None,
            source: None,
            level: None,
            keys: None,
            voice_on: false,
            ambient_on: false,
            hotkey: false,
            trouble: Trouble::default(),
            cable_setup: CableSetup::Idle,
            recording: Recording::default(),
            restore_pending,
            music_heard: None,
            slow_checked: None,
            save_at: None,
            listen_until: None,
            listen_on_wake: false,
        };
        session.refresh_devices();
        session.load_output_settings();
        session
    }

    pub fn params(&self) -> Arc<ParamStore> {
        self.params.clone()
    }

    pub fn params_moved(&self) -> Arc<AtomicBool> {
        self.params_moved.clone()
    }

    pub fn refresh_devices(&mut self) {
        if let Ok(devices) = self.audio.devices() {
            self.devices = devices;
        }
        if self.settings.mic_id.is_none() {
            self.settings.mic_id = suggest_mic(&self.devices).map(|d| d.id.clone());
        }
        if self.settings.output_id.is_none() {
            self.settings.output_id = suggest_output(&self.devices).map(|d| d.id.clone());
            self.load_output_settings();
        }
        self.read_level();
    }

    fn device(&self, id: &str) -> Reply<&DeviceInfo> {
        self.devices
            .iter()
            .find(|d| d.id == id)
            .ok_or_else(|| "Thiết bị này không còn cắm vào máy.".to_owned())
    }

    pub fn state(&self) -> AppState {
        let status = self.sound.as_ref().map(|s| s.status());
        let live = self.ambient_live();
        AppState {
            running: self.sound.is_some(),
            mode: self.settings.mode,
            voice_on: self.voice_on,
            mic_id: self.settings.mic_id.clone(),
            output_id: self.settings.output_id.clone(),
            output_volume: self.level.map(Level::heard),
            devices: self.devices.clone(),
            params: all_values(&self.params),
            presets: builtin_presets()
                .into_iter()
                .chain(self.presets.iter().cloned())
                .collect(),
            preset_id: self.settings.preset_id.clone(),
            music_preset_id: self.settings.music_preset_id.clone(),
            always_shared: self.settings.always_shared,
            ambient: Ambient {
                on: self.ambient_on,
                known: self.settings.ambient_known,
                hotkey: self.hotkey,
                sources: self.ambient_sources(&live),
            },
            // Steps of a tenth, or it would count as a change all the time.
            latency_ms: status
                .and_then(|s| s.latency_ms)
                .map(|ms| (ms * 10.0).round() / 10.0),
            cable_installed: find_source(&self.devices).is_some(),
            notices: self.notices(status, &live),
            recording: self.recording.clone(),
        }
    }

    fn notices(&self, status: Option<EngineStatus>, live: &[String]) -> Vec<Notice> {
        let no_source = find_source(&self.devices).is_none() && !self.devices.is_empty();
        let running = self.sound.is_some();
        // Delay, a quiet voice and a computer without sound matter only to a singer.
        let singing = self.settings.mode == Mode::Sing;
        let t = &self.trouble;
        let has = |kind| self.devices.iter().any(|d| d.kind == kind);
        let bluetooth = [&self.settings.mic_id, &self.settings.output_id]
            .into_iter()
            .flatten()
            .any(|id| {
                self.device(id)
                    .is_ok_and(|d| d.kind == DeviceKind::Bluetooth)
            });
        [
            (Notice::OutputLost, t.output_lost),
            (Notice::MusicLost, t.music_lost),
            (Notice::GuardLost, t.guard_lost),
            (Notice::ListenFailed, t.listen_failed),
            (Notice::MicLost, t.mic_lost),
            (Notice::HowlDucked, running && t.howl_until.is_some()),
            (Notice::DefaultTaken, running && t.default_taken),
            (
                Notice::PolicyFailed,
                t.policy_failed || self.restore_pending,
            ),
            (
                Notice::CableMissing,
                no_source && self.cable_setup == CableSetup::Idle,
            ),
            (
                Notice::CableOff,
                no_source && self.cable_setup == CableSetup::TurnedOff,
            ),
            (
                Notice::CableInstalling,
                self.cable_setup == CableSetup::Running,
            ),
            (Notice::CableRestart, self.cable_setup == CableSetup::Done),
            (
                Notice::CableUnneeded,
                has(DeviceKind::OwnSpeaker) && has(DeviceKind::CableOutput),
            ),
            (Notice::DiskFull, t.disk_full),
            (Notice::RecordError, t.record_error),
            (Notice::NoMusic, running && singing && t.no_music),
            (
                Notice::DeckstudioMic,
                // Heard apart from the music, it is no trouble.
                running && t.rivals.deckstudio_mic && !live.iter().any(|id| id == PHONE_ID),
            ),
            (Notice::FxsoundRunning, running && t.rivals.fxsound),
            (
                Notice::TooQuiet,
                running && singing && self.level.is_some_and(|l| l.heard() < QUIET),
            ),
            (
                Notice::SharedFallback,
                singing && status.is_some_and(|s| s.slow),
            ),
            (Notice::Bluetooth, singing && bluetooth),
        ]
        .into_iter()
        .filter_map(|(notice, shown)| shown.then_some(notice))
        .collect()
    }

    // ---- On and off ----

    pub fn start(&mut self) -> Reply {
        self.listen_until = None;
        self.turn_on()
    }

    /// Chooses between listening and singing. While sound is on the music goes on, with a short
    /// gap where the output has to be opened in another way.
    pub fn set_mode(&mut self, mode: Mode) -> Reply {
        self.listen_until = None;
        if self.settings.mode == mode {
            return Ok(());
        }
        if mode == Mode::Sing && self.settings.mic_id.is_none() && self.sound.is_some() {
            return Err("Hãy chọn micro.".into());
        }
        // The singer needs the microphone alone, or the voice would be late.
        self.ambient_off();
        if let Some(sound) = &mut self.sound {
            match mode {
                Mode::Sing => {
                    let id = self.settings.mic_id.as_ref().ok_or("Hãy chọn micro.")?;
                    // On an error everything else stays as it is.
                    sound.reopen_mic(id).map_err(|e| describe(&e))?;
                }
                Mode::Listen => sound.close_mic(),
            }
            self.voice_on = mode == Mode::Sing;
            self.trouble.mic_lost = false;
            self.trouble.no_music = false;
            self.music_heard = None;
        }
        let was_shared = self.plays_shared();
        self.keep_loudness();
        self.settings.mode = mode;
        self.save_soon();
        if was_shared == self.plays_shared() {
            self.load_loudness();
            return Ok(());
        }
        if let Some(sound) = &mut self.sound {
            sound.close_output();
        }
        self.load_loudness();
        self.reopen_output()
    }

    /// Nobody waits for their own voice when only listening, so other apps may share the output.
    fn plays_shared(&self) -> bool {
        self.settings.always_shared || self.settings.mode == Mode::Listen
    }

    fn keep_loudness(&mut self) {
        let now = MusicLoudness {
            gain: self.params.get(ParamId::MusicGain),
            boost: self.params.get(ParamId::MusicBoost),
        };
        match self.settings.mode {
            Mode::Listen => self.settings.listening = now,
            Mode::Sing => self.settings.singing = now,
        }
    }

    fn load_loudness(&mut self) {
        let wanted = match self.settings.mode {
            Mode::Listen => self.settings.listening,
            Mode::Sing => self.settings.singing,
        };
        self.params.set(ParamId::MusicGain, wanted.gain);
        self.params.set(ParamId::MusicBoost, wanted.boost);
    }

    /// Turns listening on as soon as the devices are there.
    pub fn listen_when_ready(&mut self, now: Instant) {
        if self.sound.is_none() && self.set_mode(Mode::Listen).is_ok() {
            self.listen_until = Some(now + DEVICES_APPEAR);
        }
    }

    pub fn on_sleep(&mut self) {
        let listening = self.settings.mode == Mode::Listen && self.sound.is_some();
        let wanted = listening || self.listen_until.is_some();
        self.stop();
        self.listen_on_wake = wanted;
    }

    /// Only listening goes on by itself: a microphone that suddenly opens can howl.
    pub fn on_wake(&mut self, now: Instant) {
        if std::mem::take(&mut self.listen_on_wake) {
            self.listen_when_ready(now);
        }
    }

    pub fn set_output_volume(&mut self, volume: f32) -> Reply<f32> {
        let id = self.settings.output_id.clone().ok_or("Hãy chọn loa.")?;
        let volume = volume.clamp(0.0, 1.0);
        self.routing.set_level(
            &id,
            Level {
                volume,
                mute: false,
            },
        );
        self.read_level();
        Ok(self.level.map_or(volume, Level::heard))
    }

    /// Takes over what Windows has for the output, for the source of the music too while sound is on.
    fn read_level(&mut self) {
        let output = self.settings.output_id.as_ref();
        self.level = output.and_then(|id| self.routing.level(id));
        self.keys = None;
        if let Some(level) = self.level
            && let Some(source) = &self.source
        {
            self.routing.set_level(&source.speaker_id, level);
            self.keys = self.routing.level(&source.speaker_id);
        }
    }

    /// The volume keys move the source of the music, since it is the default speaker. What is heard is the
    /// output, so the two are kept the same and there is only one volume. Only a move away from
    /// what it was last seen at counts as a key: it may start at 100 %, and that must never
    /// reach the output.
    fn follow_keys(&mut self) {
        let (Some(output), Some(source)) = (&self.settings.output_id, &self.source) else {
            return;
        };
        let differ =
            |a: Option<Level>, b: Option<Level>| a.zip(b).is_some_and(|(a, b)| a.differs(b));
        let keys = self.routing.level(&source.speaker_id);
        if differ(self.keys, keys) {
            if let Some(level) = keys {
                self.routing.set_level(output, level);
            }
            self.keys = keys;
            self.level = self.routing.level(output);
        } else if self.keys.is_none() || differ(self.level, self.routing.level(output)) {
            self.read_level();
        }
    }

    /// To be called before the setup of VB-CABLE starts, so that it is not started twice.
    pub fn cable_setup_starts(&mut self) -> Reply {
        if self.cable_setup == CableSetup::Running {
            return Err("Đang cài VB-CABLE rồi. Hãy chọn Yes khi Windows hỏi quyền.".into());
        }
        self.cable_setup = CableSetup::Running;
        self.listen_until = None;
        Ok(())
    }

    pub fn cable_setup_ended(&mut self, result: CableSetup) {
        self.cable_setup = result;
        self.refresh_devices();
    }

    fn turn_on(&mut self) -> Reply {
        if self.sound.is_some() {
            return Ok(());
        }
        if self.cable_setup == CableSetup::Running {
            return Err("Đang cài VB-CABLE. Hãy đợi cài xong.".into());
        }
        self.refresh_devices();
        let Some(source) = find_source(&self.devices) else {
            return Err("Máy chưa có VB-CABLE. Hãy bấm Cài VB-CABLE rồi khởi động lại máy.".into());
        };
        let singing = self.settings.mode == Mode::Sing;
        let mic_id = self.settings.mic_id.clone().filter(|_| singing);
        if singing && mic_id.is_none() {
            return Err("Hãy chọn micro và loa.".into());
        }
        let Some(output_id) = self.settings.output_id.clone() else {
            return Err("Hãy chọn loa.".into());
        };
        let config = EngineConfig {
            mic_id,
            output_id: output_id.clone(),
            source: source.clone(),
            always_shared: self.plays_shared(),
        };
        let mut sound = self
            .audio
            .start(&config, self.params.clone())
            .map_err(|e| describe(&e))?;

        // Only now, so that a device that does not open leaves Windows as it was.
        self.trouble = Trouble::default();
        match self.routing.take(&source.speaker_id, &output_id) {
            Ok(()) => self.restore_pending = false,
            Err(TakeError::Refused) => self.trouble.policy_failed = true,
            Err(TakeError::NoGuard) => {
                sound.stop();
                self.give_back();
                return Err(
                    "Thiếu một phần của ứng dụng (sound-guard) nên không bật được. Hãy cài lại SoundStudio."
                        .into(),
                );
            }
        }
        sound.play();
        self.sound = Some(sound);
        self.source = Some(source);
        self.read_level();
        self.voice_on = singing;
        self.music_heard = None;
        self.slow_checked = None;
        Ok(())
    }

    pub fn stop(&mut self) {
        self.listen_until = None;
        self.listen_on_wake = false;
        self.halt();
    }

    /// Turns sound off, but not the wish to listen once the devices are there.
    fn halt(&mut self) {
        self.record_end();
        if let Some(sound) = self.sound.take() {
            sound.stop();
            self.give_back();
        }
        self.source = None;
        self.voice_on = false;
        self.ambient_on = false;
        self.trouble = Trouble {
            disk_full: self.trouble.disk_full,
            record_error: self.trouble.record_error,
            ..Trouble::default()
        };
        self.save_now();
    }

    fn give_back(&mut self) {
        self.restore_pending = self.routing.restore().is_err();
    }

    pub fn enable_voice(&mut self) -> Reply {
        let Some(sound) = &mut self.sound else {
            return Err("Hãy bật tiếng trước.".into());
        };
        if self.settings.mode == Mode::Listen {
            return Err("Hãy chuyển sang Hát trước.".into());
        }
        let Some(id) = &self.settings.mic_id else {
            return Err("Hãy chọn micro.".into());
        };
        sound.reopen_mic(id).map_err(|e| describe(&e))?;
        self.voice_on = true;
        self.trouble.mic_lost = false;
        Ok(())
    }

    // ---- Hearing the room ----

    pub fn set_hotkey(&mut self, works: bool) {
        self.hotkey = works;
    }

    fn ambient_live(&self) -> Vec<String> {
        let sound = self.sound.as_ref();
        sound.map(|s| s.ambient_live()).unwrap_or_default()
    }

    /// Every microphone that can be chosen, then those that are unplugged, then the phone.
    fn ambient_sources(&self, live: &[String]) -> Vec<AmbientSource> {
        let settings = &self.settings;
        let source = |id: &str, name: &str, there: bool| {
            let choice = settings.ambient.get(id);
            let chosen = choice.map_or(
                settings.ambient.is_empty() && settings.mic_id.as_deref() == Some(id),
                |c| c.chosen,
            );
            let status = if !there {
                AmbientStatus::Unplugged
            } else if !chosen || !self.ambient_on {
                AmbientStatus::Off
            } else if live.iter().any(|l| l == id) {
                AmbientStatus::Live
            } else if id == PHONE_ID {
                AmbientStatus::Waiting
            } else {
                AmbientStatus::Failed
            };
            AmbientSource {
                id: id.to_owned(),
                name: name.to_owned(),
                chosen,
                level: choice.map_or(AMBIENT_LEVEL, |c| c.level),
                status,
            }
        };
        // A Bluetooth headset whose microphone is open plays music as badly as a phone call.
        let usable =
            |d: &&DeviceInfo| d.direction == Direction::Capture && d.kind == DeviceKind::Normal;
        let there: Vec<_> = self.devices.iter().filter(usable).collect();
        let unplugged = settings.ambient.iter().filter(|(id, choice)| {
            choice.chosen && *id != PHONE_ID && there.iter().all(|d| d.id != **id)
        });
        there
            .iter()
            .map(|d| source(&d.id, &d.name, true))
            .chain(unplugged.map(|(id, choice)| source(id, &choice.name, false)))
            .chain([source(PHONE_ID, PHONE_NAME, true)])
            .collect()
    }

    /// A chosen phone is taken, silently, also while the room is not to be heard: otherwise
    /// DeckStudio plays it into the cable, and it would be heard with the music.
    fn ambient_wishes(&self) -> Vec<AmbientWish> {
        let on = self.ambient_on;
        self.ambient_sources(&[])
            .into_iter()
            .filter(|s| s.chosen && s.status != AmbientStatus::Unplugged)
            .filter(|s| on || s.id == PHONE_ID)
            .map(|s| AmbientWish {
                id: s.id,
                level: if on { s.level } else { 0.0 },
            })
            .collect()
    }

    fn update_ambient(&mut self) {
        let wishes = self.ambient_wishes();
        if let Some(sound) = &mut self.sound {
            sound.set_ambient(&wishes);
        }
    }

    fn ambient_off(&mut self) {
        if std::mem::take(&mut self.ambient_on) {
            self.update_ambient();
        }
    }

    /// From the window, where the user was told that this is only for headphones.
    pub fn set_ambient(&mut self, on: bool) -> Reply {
        if !on {
            self.ambient_off();
            return Ok(());
        }
        if self.settings.mode != Mode::Listen {
            return Err(
                "Hãy chuyển sang Nghe nhạc trước. Khi Hát, micro đã vào tai nghe rồi.".into(),
            );
        }
        if self.sound.is_none() {
            return Err("Hãy bật tiếng trước.".into());
        }
        if !self.ambient_sources(&[]).iter().any(|s| s.chosen) {
            return Err("Hãy chọn ít nhất một micro để nghe xung quanh.".into());
        }
        if !self.settings.ambient_known {
            self.settings.ambient_known = true;
            self.save_soon();
        }
        self.ambient_on = true;
        self.update_ambient();
        Ok(())
    }

    /// From the keyboard. True when the window has to come up, since the user must first be told
    /// what this does.
    pub fn toggle_ambient(&mut self) -> bool {
        if !self.settings.ambient_known {
            return self.settings.mode == Mode::Listen;
        }
        let _ = self.set_ambient(!self.ambient_on);
        false
    }

    /// Changes what is kept about one microphone.
    fn change_ambient(&mut self, id: &str, change: impl FnOnce(&mut AmbientChoice)) -> Reply {
        let sources = self.ambient_sources(&[]);
        if !sources.iter().any(|s| s.id == id) {
            return Err("Thiết bị này không còn cắm vào máy.".into());
        }
        // The first change also makes the suggestion a choice.
        for source in sources.into_iter().filter(|s| s.chosen || s.id == id) {
            let choice = AmbientChoice {
                chosen: source.chosen,
                level: source.level,
                name: source.name,
            };
            self.settings.ambient.insert(source.id, choice);
        }
        if let Some(choice) = self.settings.ambient.get_mut(id) {
            change(choice);
        }
        self.save_soon();
        Ok(())
    }

    pub fn choose_ambient(&mut self, id: &str, chosen: bool) -> Reply {
        let others = |s: &&AmbientSource| s.chosen && s.id != id;
        let others = self.ambient_sources(&[]).iter().filter(others).count();
        if chosen && others >= AMBIENT_SLOTS {
            return Err(format!("Chỉ nghe được {AMBIENT_SLOTS} micro một lúc."));
        }
        self.change_ambient(id, |c| c.chosen = chosen)?;
        if !chosen && others == 0 {
            self.ambient_off();
        }
        self.update_ambient();
        Ok(())
    }

    pub fn set_ambient_level(&mut self, id: &str, level: f32) -> Reply<f32> {
        if !level.is_finite() {
            return Err("Mức này không dùng được.".into());
        }
        let level = level.clamp(0.0, 100.0);
        self.change_ambient(id, |c| c.level = level)?;
        self.update_ambient();
        Ok(level)
    }

    pub fn reclaim_default(&mut self) -> Reply {
        if self.sound.is_none() {
            return Ok(());
        }
        self.routing.reclaim().map_err(|_| {
            "Windows không cho chuyển loa. Hãy tự chọn SoundStudio trong cài đặt âm thanh."
                .to_owned()
        })?;
        self.trouble.default_taken = false;
        Ok(())
    }

    // ---- Devices ----

    pub fn select_mic(&mut self, id: &str) -> Reply {
        check_mic(self.device(id)?).map_err(|e| describe(&e))?;
        self.settings.mic_id = Some(id.to_owned());
        self.save_soon();
        if self.sound.is_some()
            && self.settings.mode == Mode::Sing
            && let Err(e) = self.enable_voice()
        {
            self.voice_on = false;
            self.trouble.mic_lost = true;
            return Err(e);
        }
        Ok(())
    }

    pub fn select_output(&mut self, id: &str) -> Reply {
        check_output(self.device(id)?).map_err(|e| describe(&e))?;
        self.trouble.output_lost = false;
        if self.settings.output_id.as_deref() == Some(id) {
            return Ok(());
        }
        // The next one may be a loudspeaker, and that would howl.
        self.ambient_off();
        if let Some(sound) = &mut self.sound {
            sound.close_output();
        }
        self.keep_output_settings();
        self.settings.output_id = Some(id.to_owned());
        self.load_output_settings();
        self.read_level();
        self.save_soon();
        self.reopen_output()
    }

    pub fn set_always_shared(&mut self, on: bool) -> Reply {
        if self.settings.always_shared == on {
            return Ok(());
        }
        let was_shared = self.plays_shared();
        self.settings.always_shared = on;
        self.save_soon();
        if was_shared == self.plays_shared() {
            return Ok(());
        }
        self.reopen_output()
    }

    /// Opens the chosen output if sound is on. If that fails, sound goes off.
    fn reopen_output(&mut self) -> Reply {
        let shared = self.plays_shared();
        let (Some(sound), Some(id)) = (&mut self.sound, &self.settings.output_id) else {
            return Ok(());
        };
        if let Err(e) = sound.open_output(id, shared) {
            self.stop();
            self.trouble.output_lost = true;
            return Err(describe(&e));
        }
        self.routing.set_fallback(id);
        Ok(())
    }

    /// Whether a test sound may be played there now.
    pub fn may_test(&self, id: &str) -> Reply {
        if self.sound.is_some() {
            return Err("Hãy tắt tiếng trước khi thử loa.".into());
        }
        check_output(self.device(id)?).map_err(|e| describe(&e))
    }

    fn keep_output_settings(&mut self) {
        if let Some(id) = self.settings.output_id.clone() {
            let anti_howl = self.params.is_on(ParamId::AntiHowlOn);
            let of_device = OutputSettings { anti_howl };
            self.settings.outputs.insert(id, of_device);
        }
    }

    fn load_output_settings(&mut self) {
        // Older versions turned the sound down here, on top of the volume in Windows.
        let gain = specs()[ParamId::MasterGain as usize].default;
        self.params.set(ParamId::MasterGain, gain);
        let Some(id) = &self.settings.output_id else {
            return;
        };
        let of_device = self.settings.outputs.get(id).copied().unwrap_or_default();
        self.params.set(
            ParamId::AntiHowlOn,
            f32::from(u8::from(of_device.anti_howl)),
        );
    }

    // ---- Presets ----

    pub fn apply_preset(&mut self, id: &str) -> Reply {
        let preset = builtin_presets()
            .into_iter()
            .chain(self.presets.iter().cloned())
            .find(|p| p.id == id)
            .ok_or("Mẫu này không còn nữa.")?;
        apply(&self.params, &preset);
        *self.current_preset(preset.kind) = Some(preset.id);
        self.save_soon();
        Ok(())
    }

    fn current_preset(&mut self, kind: PresetKind) -> &mut Option<String> {
        match kind {
            PresetKind::Voice => &mut self.settings.preset_id,
            PresetKind::Music => &mut self.settings.music_preset_id,
        }
    }

    fn check_name(&self, name: &str, kind: PresetKind, own_id: Option<&str>) -> Reply<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Hãy đặt tên cho mẫu.".into());
        }
        if name.chars().count() > 40 {
            return Err("Tên mẫu dài quá, tối đa 40 ký tự.".into());
        }
        let taken = builtin_presets().iter().chain(&self.presets).any(|p| {
            p.kind == kind
                && Some(p.id.as_str()) != own_id
                && p.name.to_lowercase() == name.to_lowercase()
        });
        if taken {
            return Err("Đã có mẫu tên này. Hãy đặt tên khác.".into());
        }
        Ok(name.to_owned())
    }

    pub fn save_preset(&mut self, name: &str, kind: PresetKind) -> Reply<Preset> {
        let name = self.check_name(name, kind, None)?;
        let mut number = unix_ms();
        while self
            .presets
            .iter()
            .any(|p| p.id == format!("user-{number}"))
        {
            number += 1;
        }
        let preset = Preset {
            id: format!("user-{number}"),
            name,
            kind,
            builtin: false,
            params: capture(&self.params, kind),
        };
        self.change_presets(|presets| presets.push(preset.clone()))?;
        *self.current_preset(kind) = Some(preset.id.clone());
        self.save_soon();
        Ok(preset)
    }

    pub fn rename_preset(&mut self, id: &str, name: &str) -> Reply {
        let kind = self.own_preset(id)?;
        let name = self.check_name(name, kind, Some(id))?;
        self.change_presets(|presets| {
            for preset in presets.iter_mut().filter(|p| p.id == id) {
                preset.name.clone_from(&name);
            }
        })
    }

    pub fn delete_preset(&mut self, id: &str) -> Reply {
        let kind = self.own_preset(id)?;
        self.change_presets(|presets| presets.retain(|p| p.id != id))?;
        let current = self.current_preset(kind);
        if current.as_deref() == Some(id) {
            *current = None;
            self.save_soon();
        }
        Ok(())
    }

    fn own_preset(&self, id: &str) -> Reply<PresetKind> {
        if builtin_presets().iter().any(|p| p.id == id) {
            return Err("Không sửa hay xoá được mẫu có sẵn.".into());
        }
        self.presets
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.kind)
            .ok_or_else(|| "Mẫu này không còn nữa.".into())
    }

    /// Changes the presets only if the change also reached the disk.
    fn change_presets(&mut self, change: impl FnOnce(&mut Vec<Preset>)) -> Reply {
        let mut presets = self.presets.clone();
        change(&mut presets);
        self.store
            .save_presets(&presets)
            .map_err(|_| "Không ghi được mẫu xuống ổ đĩa.".to_owned())?;
        self.presets = presets;
        Ok(())
    }

    // ---- Recording ----

    pub fn record_start(&mut self) -> Reply {
        let Some(sound) = &mut self.sound else {
            return Err("Hãy bật tiếng trước khi thu.".into());
        };
        if self.recording.started_at.is_some() {
            return Ok(());
        }
        self.trouble.disk_full = false;
        self.trouble.record_error = false;
        sound.record_start(&self.recordings_dir).map_err(|e| {
            match e {
                RecordError::DiskFull => "Ổ đĩa đã đầy nên không thu được.",
                _ => "Không tạo được file thu âm trong thư mục Nhạc.",
            }
            .to_owned()
        })?;
        self.recording.started_at = Some(unix_ms());
        Ok(())
    }

    pub fn record_stop(&mut self) -> Reply<Take> {
        self.record_end()
            .ok_or_else(|| "Hiện không thu âm.".to_owned())
    }

    fn record_end(&mut self) -> Option<Take> {
        self.recording.started_at.take()?;
        let result = self.sound.as_mut()?.record_stop()?;
        match result.error {
            Some(RecordError::DiskFull) => self.trouble.disk_full = true,
            Some(_) => self.trouble.record_error = true,
            None => {}
        }
        let take = Take {
            folder: result.folder.to_string_lossy().into_owned(),
            seconds: result.seconds,
            dropped: result.dropped,
        };
        self.recording.last = Some(take.clone());
        Some(take)
    }

    /// The last take's folder, else the one all takes go to.
    pub fn recordings_folder(&self) -> PathBuf {
        self.recording
            .last
            .as_ref()
            .map(|t| PathBuf::from(&t.folder))
            .filter(|f| f.is_dir())
            .unwrap_or_else(|| self.recordings_dir.clone())
    }

    // ---- Time ----

    /// Called about 20 times a second. Returns the levels while sound is on.
    pub fn tick(&mut self, now: Instant) -> Option<Meters> {
        if self.params_moved.swap(false, Ordering::Relaxed) {
            self.save_soon_at(now);
        }
        if self.save_at.is_some_and(|at| now >= at) {
            self.save_now();
        }
        if self.trouble.howl_until.is_some_and(|until| now >= until) {
            self.trouble.howl_until = None;
        }
        let events = self.sound.as_mut().map(|s| s.poll()).unwrap_or_default();
        for event in events {
            self.on_event(event, now);
        }
        self.follow_keys();
        let meters = self.sound.as_ref().map(|s| s.meters());
        if let Some(m) = meters {
            let heard = *self.music_heard.get_or_insert(now);
            if m.music_in > MUSIC_FLOOR {
                self.music_heard = Some(now);
                self.trouble.no_music = false;
            } else if now.duration_since(heard) >= NO_MUSIC_AFTER {
                self.trouble.no_music = true;
            }
        }
        if self
            .slow_checked
            .is_none_or(|at| now.duration_since(at) >= SLOW_CHECK)
        {
            self.slow_checked = Some(now);
            if self.sound.is_none() {
                self.read_level();
            }
            if self.sound.is_some() {
                if !self.trouble.policy_failed && !self.routing.is_guarded() {
                    self.stop();
                    self.trouble.guard_lost = true;
                    return None;
                }
                self.trouble.rivals = self.audio.rivals();
                self.trouble.default_taken = !self.trouble.policy_failed && !self.routing.is_ours();
            } else if self.restore_pending {
                self.give_back();
            }
            // One that was plugged in again, or that another program has let go.
            let live = self.ambient_live();
            if self.ambient_wishes().iter().any(|w| !live.contains(&w.id)) {
                self.update_ambient();
            }
            if let Some(until) = self.listen_until {
                self.try_to_listen(now >= until);
            }
        }
        meters
    }

    /// Soon after sign-in a device may come and go, so one success is not yet the end.
    fn try_to_listen(&mut self, last_time: bool) {
        if self.trouble.policy_failed && !last_time {
            self.halt();
        }
        if self.sound.is_none() {
            let _ = self.turn_on();
        }
        if last_time {
            self.listen_until = None;
            self.trouble.listen_failed = self.sound.is_none();
        }
    }

    fn on_event(&mut self, event: EngineEvent, now: Instant) {
        match event {
            EngineEvent::MicLost => {
                self.voice_on = false;
                self.trouble.mic_lost = true;
                self.refresh_devices();
            }
            // No other output is chosen by itself: sudden sound from speakers can howl.
            EngineEvent::OutputLost => {
                self.halt();
                self.trouble.output_lost = true;
                self.refresh_devices();
            }
            EngineEvent::MusicLost => {
                self.halt();
                self.trouble.music_lost = true;
                self.refresh_devices();
            }
            EngineEvent::AmbientLost => self.refresh_devices(),
            EngineEvent::HowlDucked => self.trouble.howl_until = Some(now + HOWL_SHOWN),
            EngineEvent::RecordingFailed { .. } => {
                self.record_end();
            }
        }
    }

    // ---- Saving ----

    fn save_soon(&mut self) {
        self.save_soon_at(Instant::now());
    }

    fn save_soon_at(&mut self, now: Instant) {
        self.save_at.get_or_insert(now + SAVE_DELAY);
    }

    /// A failure is not reported: the app works on, and the next change tries again.
    pub fn save_now(&mut self) {
        self.save_at = None;
        self.keep_output_settings();
        self.keep_loudness();
        self.settings.params = all_values(&self.params);
        let _ = self.store.save_settings(&self.settings);
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub fn describe(error: &AudioError) -> String {
    match error {
        AudioError::DeviceGone => "Không tìm thấy micro, loa hoặc VB-CABLE. Hãy kiểm tra dây cắm.",
        AudioError::FormatUnsupported => "Thiết bị này không dùng được với ứng dụng.",
        AudioError::InUse => {
            "Một app khác đang giữ riêng thiết bị này. Hãy đóng app đó rồi thử lại."
        }
        AudioError::Forbidden(DeviceKind::FxSound) => {
            "Không phát qua FxSound được. Hãy chọn thẳng loa hoặc tai nghe."
        }
        AudioError::Forbidden(DeviceKind::OwnSpeaker) => {
            "Không chọn được loa SoundStudio, vì đó là đường nhạc đi vào ứng dụng."
        }
        AudioError::Forbidden(_) => {
            "Không chọn được VB-CABLE, vì đó là đường nhạc đi vào ứng dụng."
        }
        AudioError::Windows(detail) => return format!("Windows báo lỗi âm thanh: {detail}"),
    }
    .to_owned()
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
