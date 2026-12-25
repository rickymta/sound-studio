//! Settings and presets on disk.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use karaoke_dsp::params::{ParamId, ParamStore, by_key, specs};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

const VERSION: u32 = 1;

pub type Values = BTreeMap<String, f32>;

/// What belongs to one output: loud enough for a headset can be far too loud for speakers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OutputSettings {
    pub master_gain: f32,
    pub anti_howl: bool,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            master_gain: specs()[ParamId::MasterGain as usize].default,
            anti_howl: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub version: u32,
    pub mic_id: Option<String>,
    pub output_id: Option<String>,
    pub always_shared: bool,
    pub preset_id: Option<String>,
    pub params: Values,
    /// By device id.
    pub outputs: BTreeMap<String, OutputSettings>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: VERSION,
            mic_id: None,
            output_id: None,
            always_shared: false,
            preset_id: None,
            params: Values::new(),
            outputs: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub builtin: bool,
    pub params: Values,
}

#[derive(Debug, Serialize, Deserialize)]
struct PresetFile {
    version: u32,
    presets: Vec<Preset>,
}

/// Everything a preset holds. The voice volume is left out: it depends on the singer's distance
/// to the microphone, not on the wanted sound.
pub const PRESET_PARAMS: [ParamId; 12] = [
    ParamId::GateOn,
    ParamId::GateAmount,
    ParamId::CompOn,
    ParamId::CompAmount,
    ParamId::VoiceLow,
    ParamId::VoiceMid,
    ParamId::VoiceHigh,
    ParamId::EchoMix,
    ParamId::EchoTimeMs,
    ParamId::EchoFeedback,
    ParamId::ReverbMix,
    ParamId::ReverbSize,
];

fn key(id: ParamId) -> String {
    specs()[id as usize].key.to_owned()
}

pub fn builtin_presets() -> Vec<Preset> {
    // In the order of `PRESET_PARAMS`.
    let preset = |id: &str, name: &str, values: [f32; 12]| Preset {
        id: id.to_owned(),
        name: name.to_owned(),
        builtin: true,
        params: PRESET_PARAMS.into_iter().map(key).zip(values).collect(),
    };
    vec![
        preset(
            "studio",
            "Phòng thu",
            [
                1.0, 0.3, 1.0, 0.4, 0.0, 1.0, 2.0, 0.05, 250.0, 0.2, 0.18, 0.3,
            ],
        ),
        preset(
            "karaoke",
            "Karaoke",
            [
                1.0, 0.3, 1.0, 0.5, 1.0, 1.0, 2.0, 0.35, 320.0, 0.45, 0.25, 0.45,
            ],
        ),
        preset(
            "ballad",
            "Ballad",
            [
                1.0, 0.25, 1.0, 0.4, 1.0, 0.0, 2.0, 0.15, 420.0, 0.3, 0.4, 0.75,
            ],
        ),
        preset(
            "stage",
            "Sân khấu",
            [
                1.0, 0.35, 1.0, 0.5, 0.0, 2.0, 3.0, 0.22, 380.0, 0.35, 0.38, 0.9,
            ],
        ),
    ]
}

/// The preset values as they are set now.
pub fn capture(params: &ParamStore) -> Values {
    PRESET_PARAMS
        .into_iter()
        .map(|id| (key(id), params.get(id)))
        .collect()
}

/// Sets those of `values` that belong to a preset; anything else in a damaged file is ignored.
pub fn apply(params: &ParamStore, values: &Values) {
    for (key, &value) in values {
        if let Some(id) = by_key(key)
            && PRESET_PARAMS.contains(&id)
        {
            params.set(id, value);
        }
    }
}

pub fn all_values(params: &ParamStore) -> Values {
    specs()
        .iter()
        .map(|s| (s.key.to_owned(), params.get(s.id)))
        .collect()
}

pub struct Store {
    dir: PathBuf,
    /// Files that are there but could not be read. They must not be written over.
    unread: Mutex<BTreeSet<PathBuf>>,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            unread: Mutex::default(),
        }
    }

    fn settings_path(&self) -> PathBuf {
        self.dir.join("settings.json")
    }

    fn presets_path(&self) -> PathBuf {
        self.dir.join("presets.json")
    }

    pub fn load_settings(&self) -> Settings {
        self.load(&self.settings_path(), |s: &Settings| s.version)
            .unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        self.save(&self.settings_path(), settings)
    }

    /// Only the user's own presets.
    pub fn load_presets(&self) -> Vec<Preset> {
        let file: Option<PresetFile> = self.load(&self.presets_path(), |f: &PresetFile| f.version);
        let mut presets = file.map(|f| f.presets).unwrap_or_default();
        for preset in &mut presets {
            preset.builtin = false;
        }
        presets
    }

    pub fn save_presets(&self, presets: &[Preset]) -> io::Result<()> {
        let file = PresetFile {
            version: VERSION,
            presets: presets.to_vec(),
        };
        self.save(&self.presets_path(), &file)
    }

    /// `None` when there is no usable file. One that is damaged, or written by a newer version,
    /// is kept beside the new one so that nothing the user made is lost.
    fn load<T: DeserializeOwned>(&self, path: &Path, version: impl Fn(&T) -> u32) -> Option<T> {
        let bytes = match read_patiently(path) {
            Ok(bytes) => bytes,
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    self.unread().insert(path.to_owned());
                }
                return None;
            }
        };
        match serde_json::from_slice::<T>(&bytes) {
            Ok(value) if version(&value) <= VERSION => Some(value),
            _ => {
                if set_aside(path).is_err() {
                    self.unread().insert(path.to_owned());
                }
                None
            }
        }
    }

    /// Writes beside the old file first, so a crash leaves either the old or the new one.
    fn save<T: Serialize>(&self, path: &Path, value: &T) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        if self.unread().contains(path) {
            set_aside(path)?;
            self.unread().remove(path);
        }
        let part = path.with_extension("json.part");
        let mut file = File::create(&part)?;
        file.write_all(&serde_json::to_vec_pretty(value)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(part, path)
    }

    fn unread(&self) -> std::sync::MutexGuard<'_, BTreeSet<PathBuf>> {
        self.unread.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn set_aside(path: &Path) -> io::Result<()> {
    fs::rename(path, path.with_extension("json.bad"))
}

/// A virus scanner or a backup may hold a file for a moment.
fn read_patiently(path: &Path) -> io::Result<Vec<u8>> {
    let mut tries = 0;
    loop {
        match fs::read(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound && tries < 5 => {
                tries += 1;
                thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("new"));
        assert_eq!(store.load_settings(), Settings::default());
        let mut settings = Settings {
            mic_id: Some("mic".into()),
            always_shared: true,
            ..Settings::default()
        };
        settings.params.insert("echoMix".into(), 0.4);
        store.save_settings(&settings).unwrap();
        assert_eq!(store.load_settings(), settings);
    }

    #[test]
    fn settings_corrupt() {
        for content in ["{\"version\":1,\"mic", "", "7", "{\"version\":2}"] {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::new(dir.path().to_owned());
            fs::write(dir.path().join("settings.json"), content).unwrap();
            assert_eq!(store.load_settings(), Settings::default(), "{content}");
            let kept = fs::read_to_string(dir.path().join("settings.json.bad")).unwrap();
            assert_eq!(kept, content);
            store.save_settings(&Settings::default()).unwrap();
        }
    }

    #[test]
    fn presets_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_owned());
        fs::write(dir.path().join("presets.json"), "oops").unwrap();
        assert!(store.load_presets().is_empty());
        assert!(dir.path().join("presets.json.bad").exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_is_never_written_over() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mine = builtin_presets();
        Store::new(dir.path().to_owned())
            .save_presets(&mine)
            .unwrap();
        let path = dir.path().join("presets.json");
        let held = File::options()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let store = Store::new(dir.path().to_owned());
        assert!(store.load_presets().is_empty());
        assert!(store.save_presets(&[]).is_err());
        drop(held);
        store.save_presets(&[]).unwrap();
        let kept = fs::read_to_string(dir.path().join("presets.json.bad")).unwrap();
        assert!(kept.contains("Phòng thu"));
    }

    #[test]
    fn builtin_presets_are_within_limits() {
        for preset in builtin_presets() {
            let params = ParamStore::new();
            apply(&params, &preset.params);
            assert_eq!(capture(&params), preset.params, "{}", preset.name);
        }
    }

    #[test]
    fn a_preset_cannot_change_the_volume() {
        let params = ParamStore::new();
        let values = Values::from([("masterGain".into(), 6.0), ("nonsense".into(), 1.0)]);
        apply(&params, &values);
        assert_eq!(params.get(ParamId::MasterGain), -20.0);
    }
}
