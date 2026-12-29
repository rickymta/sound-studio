//! An in-memory set of speakers for tests.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::{Endpoints, RouteError, RouteRole};

pub const CABLE: &str = "cable";
/// The second playback end of the usual cable, and a cable that belongs to somebody else.
pub const CABLE_16: &str = "cable-16";
pub const CABLE_A: &str = "cable-a";
/// This app's own speaker, and the id it gets when its driver is replaced.
pub const OWN: &str = "own-1";
pub const OWN_REPLACED: &str = "own-2";

#[derive(Default)]
struct Inner {
    defaults: HashMap<RouteRole, String>,
    present: HashSet<String>,
    volumes: HashMap<String, (f32, bool)>,
    first_real: Option<String>,
    /// Switches that fail.
    refuse: HashSet<(String, RouteRole)>,
    /// Must exist whenever a role is switched to the cable.
    state_file: Option<PathBuf>,
    switches: Vec<(String, RouteRole)>,
}

#[derive(Clone)]
pub struct Fake(Arc<Mutex<Inner>>);

impl Fake {
    /// Console is on `desk`, multimedia on `headset`; `first` is the first real speaker.
    pub fn new() -> Self {
        let present = [
            "desk",
            "headset",
            "first",
            "picked",
            "other",
            CABLE,
            CABLE_16,
            CABLE_A,
            OWN,
            OWN_REPLACED,
        ];
        Self(Arc::new(Mutex::new(Inner {
            defaults: HashMap::from([
                (RouteRole::Console, "desk".into()),
                (RouteRole::Multimedia, "headset".into()),
            ]),
            present: present.map(String::from).into(),
            volumes: HashMap::from([(CABLE.into(), (0.4, false)), (OWN.into(), (0.4, false))]),
            first_real: Some("first".into()),
            ..Inner::default()
        })))
    }
    pub fn defaults(&self) -> [Option<String>; 2] {
        RouteRole::ALL.map(|r| self.default_render(r))
    }
    pub fn choose(&self, id: &str, r: RouteRole) {
        self.0.lock().unwrap().defaults.insert(r, id.into());
    }
    pub fn choose_both(&self, id: &str) {
        RouteRole::ALL.into_iter().for_each(|r| self.choose(id, r));
    }
    pub fn clear_defaults(&self) {
        self.0.lock().unwrap().defaults.clear();
    }
    pub fn unplug(&self, id: &str) {
        self.0.lock().unwrap().present.remove(id);
    }
    pub fn no_real_speaker(&self) {
        self.0.lock().unwrap().first_real = None;
    }
    pub fn refuse(&self, id: &str, r: RouteRole) {
        self.0.lock().unwrap().refuse.insert((id.into(), r));
    }
    pub fn allow_all(&self) {
        self.0.lock().unwrap().refuse.clear();
    }
    pub fn require_state(&self, file: PathBuf) {
        self.0.lock().unwrap().state_file = Some(file);
    }
    pub fn switches(&self) -> Vec<(String, RouteRole)> {
        self.0.lock().unwrap().switches.clone()
    }
}

impl Endpoints for Fake {
    fn default_render(&self, r: RouteRole) -> Option<String> {
        self.0.lock().unwrap().defaults.get(&r).cloned()
    }
    fn exists(&self, id: &str) -> bool {
        self.0.lock().unwrap().present.contains(id)
    }
    fn set_default(&self, id: &str, r: RouteRole) -> Result<(), RouteError> {
        let mut inner = self.0.lock().unwrap();
        if id == CABLE
            && let Some(file) = &inner.state_file
        {
            assert!(file.exists(), "switched before the old speaker was saved");
        }
        inner.switches.push((id.into(), r));
        if !inner.present.contains(id) || inner.refuse.contains(&(id.into(), r)) {
            return Err(RouteError::SwitchIgnored);
        }
        inner.defaults.insert(r, id.into());
        Ok(())
    }
    fn volume(&self, id: &str) -> Option<(f32, bool)> {
        self.0.lock().unwrap().volumes.get(id).copied()
    }
    fn set_volume(&self, id: &str, scalar: f32, mute: bool) -> Result<(), RouteError> {
        self.0
            .lock()
            .unwrap()
            .volumes
            .insert(id.into(), (scalar, mute));
        Ok(())
    }
    fn first_real_render(&self) -> Option<String> {
        self.0.lock().unwrap().first_real.clone()
    }
    fn is_cable(&self, id: &str) -> bool {
        id == CABLE_A || self.is_usual_cable(id)
    }
    fn is_usual_cable(&self, id: &str) -> bool {
        [CABLE, CABLE_16].contains(&id) || self.is_own_speaker(id)
    }
    fn is_own_speaker(&self, id: &str) -> bool {
        [OWN, OWN_REPLACED].contains(&id)
    }
}
