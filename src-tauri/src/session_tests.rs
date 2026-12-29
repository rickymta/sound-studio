use super::*;
use sound_audio::devices::Direction;
use std::sync::Mutex;
use tempfile::TempDir;

/// Everything the fakes were asked to do, in order.
#[derive(Default)]
struct World {
    log: Vec<String>,
    events: Vec<EngineEvent>,
    music_in: f32,
    fail_start: bool,
    fail_output: bool,
    fail_mic: bool,
    ambient: Vec<AmbientWish>,
    /// Microphones for the room that do not open, and a phone that does not send.
    ambient_dead: Vec<&'static str>,
    unplugged: Vec<&'static str>,
    refuse_take: bool,
    no_guard: bool,
    fail_restore: bool,
    guard_dead: bool,
    taken: bool,
    stolen: bool,
    levels: std::collections::BTreeMap<String, Level>,
    /// The volume of the cable cannot be set.
    cable_stuck: bool,
    rivals: Rivals,
    params: Option<Arc<ParamStore>>,
}

type Shared = Arc<Mutex<World>>;

fn say(world: &Shared, what: impl Into<String>) {
    world.lock().unwrap().log.push(what.into());
}

struct FakeAudio(Shared, Vec<DeviceInfo>);
struct FakeSound(Shared);
struct FakeRouting(Shared);

impl Audio for FakeAudio {
    fn devices(&self) -> Result<Vec<DeviceInfo>, AudioError> {
        let world = self.0.lock().unwrap();
        let there = |d: &&DeviceInfo| !world.unplugged.contains(&d.id.as_str());
        Ok(self.1.iter().filter(there).cloned().collect())
    }
    fn start(
        &self,
        config: &EngineConfig,
        params: Arc<ParamStore>,
    ) -> Result<Box<dyn Sound>, AudioError> {
        let mut world = self.0.lock().unwrap();
        if world.fail_start {
            return Err(AudioError::InUse);
        }
        let mic = if config.mic_id.is_some() {
            ""
        } else {
            " without mic"
        };
        let shared = if config.always_shared { " shared" } else { "" };
        world
            .log
            .push(format!("start {}{mic}{shared}", config.output_id));
        world.params = Some(params);
        world.ambient.clear();
        drop(world);
        Ok(Box::new(FakeSound(self.0.clone())))
    }
    fn rivals(&self) -> Rivals {
        self.0.lock().unwrap().rivals
    }
}

impl Sound for FakeSound {
    fn play(&mut self) {
        say(&self.0, "play");
    }
    fn close_output(&mut self) {
        say(&self.0, "close");
    }
    fn open_output(&mut self, id: &str, shared: bool) -> Result<(), AudioError> {
        let mut world = self.0.lock().unwrap();
        if world.fail_output {
            return Err(AudioError::DeviceGone);
        }
        let shared = if shared { " shared" } else { "" };
        world.log.push(format!("open {id}{shared}"));
        Ok(())
    }
    fn reopen_mic(&mut self, id: &str) -> Result<(), AudioError> {
        if self.0.lock().unwrap().fail_mic {
            return Err(AudioError::DeviceGone);
        }
        say(&self.0, format!("mic {id}"));
        Ok(())
    }
    fn close_mic(&mut self) {
        say(&self.0, "mic off");
    }
    fn set_ambient(&mut self, wanted: &[AmbientWish]) {
        let list: Vec<_> = wanted
            .iter()
            .map(|w| format!("{}={}", w.id, w.level))
            .collect();
        say(&self.0, format!("room [{}]", list.join(" ")));
        self.0.lock().unwrap().ambient = wanted.to_vec();
    }
    fn ambient_live(&self) -> Vec<String> {
        let world = self.0.lock().unwrap();
        let ids = world.ambient.iter().map(|w| w.id.clone());
        ids.filter(|id| !world.ambient_dead.contains(&id.as_str()))
            .collect()
    }
    fn poll(&mut self) -> Vec<EngineEvent> {
        std::mem::take(&mut self.0.lock().unwrap().events)
    }
    fn meters(&self) -> Meters {
        Meters {
            music_in: self.0.lock().unwrap().music_in,
            ..Meters::default()
        }
    }
    fn status(&self) -> EngineStatus {
        EngineStatus {
            latency_ms: Some(20.84),
            slow: false,
            underruns: 0,
        }
    }
    fn record_start(&mut self, dir: &Path) -> Result<PathBuf, RecordError> {
        say(&self.0, "record");
        Ok(dir.join("take"))
    }
    fn record_stop(&mut self) -> Option<RecordResult> {
        say(&self.0, "record stop");
        Some(RecordResult {
            folder: "take".into(),
            seconds: 2.0,
            dropped: 0,
            error: None,
        })
    }
    fn stop(self: Box<Self>) {
        say(&self.0, "stop");
    }
}

impl Routing for FakeRouting {
    fn level(&self, id: &str) -> Option<Level> {
        self.0.lock().unwrap().levels.get(id).copied()
    }
    fn set_level(&mut self, id: &str, level: Level) {
        let mut world = self.0.lock().unwrap();
        if id != "cable-in" || !world.cable_stuck {
            world.levels.insert(id.into(), level);
        }
    }
    fn take(&mut self, cable: &str, fallback: &str) -> Result<(), TakeError> {
        let mut world = self.0.lock().unwrap();
        if world.no_guard {
            return Err(TakeError::NoGuard);
        }
        if world.refuse_take {
            return Err(TakeError::Refused);
        }
        world.taken = true;
        let with = match cable {
            "cable-in" => String::new(),
            other => format!(" with {other}"),
        };
        world.log.push(format!("take {fallback}{with}"));
        Ok(())
    }
    fn restore(&mut self) -> Result<(), String> {
        let mut world = self.0.lock().unwrap();
        if world.fail_restore {
            return Err("no".into());
        }
        world.taken = false;
        world.log.push("restore".into());
        Ok(())
    }
    fn is_guarded(&mut self) -> bool {
        !self.0.lock().unwrap().guard_dead
    }
    fn is_ours(&self) -> bool {
        let world = self.0.lock().unwrap();
        world.taken && !world.stolen
    }
    fn reclaim(&mut self) -> Result<(), String> {
        self.0.lock().unwrap().stolen = false;
        Ok(())
    }
    fn set_fallback(&mut self, id: &str) {
        say(&self.0, format!("fallback {id}"));
    }
}

fn device(id: &str, direction: Direction, kind: DeviceKind) -> DeviceInfo {
    DeviceInfo {
        id: id.into(),
        name: id.into(),
        direction,
        kind,
        is_default: false,
        shared_min_ms: 10.0,
        exclusive_min_ms: 3.0,
    }
}

fn devices() -> Vec<DeviceInfo> {
    use DeviceKind::*;
    vec![
        device("mic", Direction::Capture, Normal),
        device("mic2", Direction::Capture, Normal),
        device("cable-out", Direction::Capture, CableOutput),
        device("speakers", Direction::Render, Normal),
        device("headset", Direction::Render, Normal),
        device("cable-in", Direction::Render, CableInput),
        device("fx", Direction::Render, FxSound),
        device("buds", Direction::Render, Bluetooth),
    ]
}

fn usable(device: &DeviceInfo) -> bool {
    match device.direction {
        Direction::Capture => check_mic(device).is_ok(),
        Direction::Render => check_output(device).is_ok(),
    }
}

struct Rig {
    session: Session,
    world: Shared,
    dir: TempDir,
}

fn rig_with(devices: Vec<DeviceInfo>, dir: TempDir) -> Rig {
    let world = Shared::default();
    for (id, volume) in [("speakers", 0.2), ("headset", 0.6), ("cable-in", 1.0)] {
        let level = Level {
            volume,
            mute: false,
        };
        world.lock().unwrap().levels.insert(id.into(), level);
    }
    let session = Session::new(
        Box::new(FakeAudio(world.clone(), devices)),
        Box::new(FakeRouting(world.clone())),
        Store::new(dir.path().join("settings")),
        dir.path().join("takes"),
    );
    world.lock().unwrap().log.clear();
    Rig {
        session,
        world,
        dir,
    }
}

fn rig() -> Rig {
    let mut rig = rig_with(devices(), tempfile::tempdir().unwrap());
    rig.session.select_output("speakers").unwrap();
    rig
}

impl Rig {
    fn log(&self) -> Vec<String> {
        std::mem::take(&mut self.world.lock().unwrap().log)
    }
    fn event(&mut self, event: EngineEvent) {
        self.world.lock().unwrap().events.push(event);
        self.session.tick(Instant::now());
    }
    fn has(&self, notice: Notice) -> bool {
        self.session.state().notices.contains(&notice)
    }
    fn reopen(mut self) -> Self {
        self.session.save_now();
        rig_with(devices(), self.dir)
    }
}

#[test]
fn starts_off() {
    let mut rig = rig();
    rig.session.start().unwrap();
    assert!(rig.session.state().running);
    let rig = rig.reopen();
    let state = rig.session.state();
    assert!(!state.running);
    assert_eq!(state.output_id.as_deref(), Some("speakers"));
}

#[test]
fn opening_the_app_gives_back_a_speaker_left_over_from_a_crash() {
    let world = Shared::default();
    world.lock().unwrap().fail_restore = true;
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(
        Box::new(FakeAudio(world.clone(), devices())),
        Box::new(FakeRouting(world.clone())),
        Store::new(dir.path().to_owned()),
        dir.path().to_owned(),
    );
    assert!(session.state().notices.contains(&Notice::PolicyFailed));
    world.lock().unwrap().fail_restore = false;
    session.tick(Instant::now());
    assert_eq!(world.lock().unwrap().log, ["restore"]);
    assert!(!session.state().notices.contains(&Notice::PolicyFailed));
}

#[test]
fn start_order() {
    let mut rig = rig();
    rig.session.start().unwrap();
    assert_eq!(rig.log(), ["start speakers", "take speakers", "play"]);
    rig.session.stop();
    assert_eq!(rig.log(), ["stop", "restore"]);
}

#[test]
fn a_device_that_does_not_open_leaves_windows_alone() {
    let mut rig = rig();
    rig.world.lock().unwrap().fail_start = true;
    assert!(rig.session.start().unwrap_err().contains("app khác"));
    assert!(rig.log().is_empty());
    assert!(!rig.session.state().running);
}

#[test]
fn without_a_guard_the_speaker_is_never_taken() {
    let mut rig = rig();
    rig.world.lock().unwrap().no_guard = true;
    assert!(rig.session.start().is_err());
    assert_eq!(rig.log(), ["start speakers", "stop", "restore"]);
    assert!(!rig.session.state().running);
    // Even when the speaker cannot be given back at once, that is not forgotten.
    rig.world.lock().unwrap().fail_restore = true;
    assert!(rig.session.start().is_err());
    assert!(rig.has(Notice::PolicyFailed));
}

#[test]
fn a_guard_that_cannot_be_kept_alive_ends_the_sound() {
    let mut rig = rig();
    rig.session.start().unwrap();
    rig.log();
    rig.world.lock().unwrap().guard_dead = true;
    rig.session.tick(Instant::now());
    assert!(!rig.session.state().running && rig.has(Notice::GuardLost));
    assert_eq!(rig.log(), ["stop", "restore"]);
}

#[test]
fn losing_the_cable_is_explained() {
    let mut rig = rig();
    rig.session.start().unwrap();
    rig.event(EngineEvent::MusicLost);
    assert!(!rig.session.state().running && rig.has(Notice::MusicLost));
    rig.session.start().unwrap();
    assert!(!rig.has(Notice::MusicLost));
}

#[test]
fn a_suggested_output_starts_with_the_howl_guard() {
    let list = Arc::new(Mutex::new(vec![device(
        "fx",
        Direction::Render,
        DeviceKind::FxSound,
    )]));
    struct Changing(Arc<Mutex<Vec<DeviceInfo>>>, FakeAudio);
    impl Audio for Changing {
        fn devices(&self) -> Result<Vec<DeviceInfo>, AudioError> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn start(
            &self,
            config: &EngineConfig,
            params: Arc<ParamStore>,
        ) -> Result<Box<dyn Sound>, AudioError> {
            self.1.start(config, params)
        }
        fn rivals(&self) -> Rivals {
            self.1.rivals()
        }
    }
    let world = Shared::default();
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::new(
        Box::new(Changing(list.clone(), FakeAudio(world.clone(), vec![]))),
        Box::new(FakeRouting(world)),
        Store::new(dir.path().to_owned()),
        dir.path().to_owned(),
    );
    assert_eq!(session.state().output_id, None);
    let params = session.params();
    params.set(ParamId::AntiHowlOn, 0.0);
    let mut speakers = device("speakers", Direction::Render, DeviceKind::Normal);
    speakers.is_default = true;
    list.lock().unwrap().push(speakers);
    session.refresh_devices();
    assert_eq!(session.state().output_id.as_deref(), Some("speakers"));
    assert!(params.is_on(ParamId::AntiHowlOn));
}

#[test]
fn when_windows_refuses_the_user_is_told_how_to_do_it() {
    let mut rig = rig();
    rig.world.lock().unwrap().refuse_take = true;
    rig.session.start().unwrap();
    rig.session.tick(Instant::now());
    assert!(rig.session.state().running);
    assert!(rig.has(Notice::PolicyFailed));
    assert!(!rig.has(Notice::DefaultTaken));
}

#[test]
fn rapid_toggle() {
    let Rig {
        session,
        world,
        dir: _dir,
    } = rig();
    let session = Arc::new(Mutex::new(session));
    std::thread::scope(|scope| {
        for i in 0..20 {
            let session = session.clone();
            scope.spawn(move || {
                let mut session = session.lock().unwrap();
                if i % 2 == 0 {
                    session.start().unwrap();
                } else {
                    session.stop();
                }
            });
        }
    });
    session.lock().unwrap().stop();
    let world = world.lock().unwrap();
    let count = |word: &str| world.log.iter().filter(|l| l.starts_with(word)).count();
    assert!(!world.taken);
    assert_eq!(count("take"), count("restore"));
    assert_eq!(count("start"), count("stop"));
}

#[test]
fn a_speaker_that_cannot_be_given_back_is_tried_again() {
    let mut rig = rig();
    rig.session.start().unwrap();
    rig.world.lock().unwrap().fail_restore = true;
    rig.session.stop();
    let now = Instant::now();
    rig.session.tick(now);
    assert!(rig.has(Notice::PolicyFailed));
    rig.world.lock().unwrap().fail_restore = false;
    rig.session.tick(now + Duration::from_secs(2));
    assert!(!rig.world.lock().unwrap().taken);
    assert!(!rig.has(Notice::PolicyFailed));
}

#[test]
fn mic_lost() {
    let mut rig = rig();
    rig.session.start().unwrap();
    rig.event(EngineEvent::MicLost);
    let state = rig.session.state();
    assert!(state.running && !state.voice_on);
    // Plugging it in again changes nothing by itself.
    rig.session.refresh_devices();
    rig.session.tick(Instant::now());
    assert!(!rig.session.state().voice_on && rig.has(Notice::MicLost));
    rig.world.lock().unwrap().fail_mic = true;
    assert!(rig.session.enable_voice().is_err());
    assert!(rig.has(Notice::MicLost));
    rig.world.lock().unwrap().fail_mic = false;
    rig.session.enable_voice().unwrap();
    assert!(rig.session.state().voice_on && !rig.has(Notice::MicLost));
}

#[test]
fn output_lost() {
    let mut rig = rig();
    rig.session.start().unwrap();
    rig.log();
    rig.event(EngineEvent::OutputLost);
    let state = rig.session.state();
    assert!(!state.running);
    assert_eq!(state.output_id.as_deref(), Some("speakers"));
    assert!(rig.has(Notice::OutputLost));
    assert_eq!(rig.log(), ["stop", "restore"]);
    rig.session.start().unwrap();
    assert!(!rig.has(Notice::OutputLost));
}

#[test]
fn each_output_has_its_own_howl_guard() {
    let mut rig = rig();
    let params = rig.session.params();
    params.set(ParamId::AntiHowlOn, 0.0);
    rig.session.start().unwrap();
    rig.log();
    rig.session.select_output("headset").unwrap();
    assert_eq!(rig.log(), ["close", "open headset", "fallback headset"]);
    assert!(params.is_on(ParamId::AntiHowlOn));
    rig.session.select_output("speakers").unwrap();
    assert!(!params.is_on(ParamId::AntiHowlOn));
    let mut rig = rig.reopen();
    assert!(!rig.session.params().is_on(ParamId::AntiHowlOn));
    rig.session.select_output("headset").unwrap();
    assert!(rig.session.params().is_on(ParamId::AntiHowlOn));
}

impl Rig {
    fn volume(&self, id: &str) -> f32 {
        self.world.lock().unwrap().levels[id].heard()
    }
    fn set_volume(&self, id: &str, volume: f32, mute: bool) {
        let level = Level { volume, mute };
        self.world.lock().unwrap().levels.insert(id.into(), level);
    }
}

/// The user had Windows at 20 % and expects the same loudness from the app at 20.
#[test]
fn there_is_only_one_volume() {
    let mut rig = rig();
    let now = Instant::now();
    rig.session.start().unwrap();
    // Turning on changes nothing about the output, and the keys start from the same number.
    rig.session.tick(now);
    assert_eq!((rig.volume("speakers"), rig.volume("cable-in")), (0.2, 0.2));
    assert_eq!(rig.session.state().output_volume, Some(0.2));
    assert_eq!(rig.session.params().get(ParamId::MasterGain), 4.5);
    // The fader.
    assert_eq!(rig.session.set_output_volume(0.5), Ok(0.5));
    assert_eq!((rig.volume("speakers"), rig.volume("cable-in")), (0.5, 0.5));
    // The keys, also mute.
    rig.set_volume("cable-in", 0.3, false);
    rig.session.tick(now);
    assert_eq!(rig.volume("speakers"), 0.3);
    rig.set_volume("cable-in", 0.3, true);
    rig.session.tick(now);
    assert_eq!(rig.volume("speakers"), 0.0);
    assert!(rig.has(Notice::TooQuiet));
    assert_eq!(rig.session.set_output_volume(0.4), Ok(0.4));
    // The mixer of Windows.
    rig.set_volume("speakers", 0.25, false);
    rig.session.tick(now);
    assert_eq!(rig.volume("cable-in"), 0.25);
    // Another output comes with its own volume.
    rig.session.select_output("headset").unwrap();
    rig.session.tick(now);
    assert_eq!((rig.volume("headset"), rig.volume("cable-in")), (0.6, 0.6));
    assert_eq!(rig.volume("speakers"), 0.25);
}

#[test]
fn installing_the_cable_is_shown_and_runs_once() {
    let without_cable: Vec<_> = devices()
        .into_iter()
        .filter(|d| !d.id.starts_with("cable"))
        .collect();
    let mut rig = rig_with(without_cable, tempfile::tempdir().unwrap());
    let shown = |rig: &Rig| {
        [
            Notice::CableMissing,
            Notice::CableInstalling,
            Notice::CableRestart,
            Notice::CableOff,
        ]
        .map(|n| rig.has(n))
    };
    assert_eq!(shown(&rig), [true, false, false, false]);
    rig.session.cable_setup_starts().unwrap();
    assert_eq!(shown(&rig), [false, true, false, false]);
    assert!(rig.session.cable_setup_starts().is_err());
    rig.session.cable_setup_ended(CableSetup::Idle);
    assert_eq!(shown(&rig), [true, false, false, false]);
    rig.session.cable_setup_starts().unwrap();
    rig.session.cable_setup_ended(CableSetup::TurnedOff);
    assert_eq!(shown(&rig), [false, false, false, true]);
    rig.session.cable_setup_starts().unwrap();
    rig.session.cable_setup_ended(CableSetup::Done);
    assert!(rig.has(Notice::CableRestart) && !rig.has(Notice::CableInstalling));
}

/// The setup gives the default speaker back at its end, so sound must not take it meanwhile.
#[test]
fn sound_stays_off_while_the_cable_is_installed() {
    let mut rig = rig();
    let now = Instant::now();
    rig.session.listen_when_ready(now);
    rig.session.cable_setup_starts().unwrap();
    rig.session.tick(now + Duration::from_secs(1));
    assert!(rig.session.start().is_err());
    assert!(!rig.session.state().running);
    rig.session.cable_setup_ended(CableSetup::Done);
    rig.session.tick(now + Duration::from_secs(3));
    assert!(!rig.session.state().running, "a restart comes first");
    rig.session.start().unwrap();
}

#[test]
fn a_cable_beside_the_own_speaker_is_not_needed() {
    let own = device("own", Direction::Render, DeviceKind::OwnSpeaker);
    let without_cable = devices()
        .into_iter()
        .filter(|d| !d.id.starts_with("cable"))
        .chain([own.clone()])
        .collect();
    let both = devices().into_iter().chain([own]).collect();
    for (devices, unneeded) in [(devices(), false), (without_cable, false), (both, true)] {
        let rig = rig_with(devices, tempfile::tempdir().unwrap());
        assert_eq!(rig.has(Notice::CableUnneeded), unneeded);
        assert!(!rig.has(Notice::CableMissing));
        assert!(rig.session.state().cable_installed);
    }
}

/// Installing the own speaker while sound is on must not send the keys to the wrong device.
#[test]
fn the_source_of_the_music_stays_while_sound_is_on() {
    let mut devices = devices();
    devices.push(device("own", Direction::Render, DeviceKind::OwnSpeaker));
    let mut rig = rig_with(devices, tempfile::tempdir().unwrap());
    rig.session.select_mic("mic").unwrap();
    rig.session.select_output("speakers").unwrap();
    rig.world.lock().unwrap().unplugged = vec!["own"];
    rig.set_volume("own", 1.0, false);
    rig.session.start().unwrap();

    rig.world.lock().unwrap().unplugged.clear();
    rig.session.refresh_devices();
    rig.set_volume("cable-in", 0.7, false);
    rig.session.tick(Instant::now());
    assert_eq!((rig.volume("speakers"), rig.volume("own")), (0.7, 1.0));

    rig.session.stop();
    rig.log();
    rig.session.start().unwrap();
    assert_eq!(
        rig.log(),
        ["start speakers", "take speakers with own", "play"]
    );
    rig.set_volume("own", 0.4, false);
    rig.session.tick(Instant::now());
    assert_eq!((rig.volume("speakers"), rig.volume("cable-in")), (0.4, 0.7));

    // Gone while sound is on: the keys do not move to the cable.
    rig.world.lock().unwrap().unplugged = vec!["own"];
    rig.world.lock().unwrap().levels.remove("own");
    rig.session.refresh_devices();
    rig.set_volume("cable-in", 0.9, false);
    rig.session.tick(Instant::now());
    assert_eq!(rig.volume("speakers"), 0.4);
}

/// The cable usually stands at 100 %; at that level a headset can hurt.
#[test]
fn the_level_of_the_cable_never_jumps_to_the_output() {
    let mut rig = rig();
    rig.world.lock().unwrap().cable_stuck = true;
    rig.session.start().unwrap();
    for s in 0..5 {
        rig.session.tick(Instant::now() + Duration::from_secs(s));
    }
    rig.session.set_output_volume(0.3).unwrap();
    rig.session.tick(Instant::now());
    assert_eq!((rig.volume("speakers"), rig.volume("cable-in")), (0.3, 1.0));
}

#[test]
fn with_sound_off_the_cable_is_left_alone() {
    let mut rig = rig();
    rig.session.set_output_volume(0.5).unwrap();
    rig.session.tick(Instant::now());
    assert_eq!((rig.volume("speakers"), rig.volume("cable-in")), (0.5, 1.0));
}

#[test]
fn an_output_that_does_not_open_turns_sound_off() {
    let mut rig = rig();
    rig.session.start().unwrap();
    rig.world.lock().unwrap().fail_output = true;
    assert!(rig.session.select_output("headset").is_err());
    assert!(!rig.session.state().running && rig.has(Notice::OutputLost));
    assert!(!rig.world.lock().unwrap().taken);
}

#[test]
fn forbidden_devices_are_refused() {
    let mut rig = rig();
    assert!(rig.session.select_output("cable-in").is_err());
    assert!(rig.session.select_output("fx").is_err());
    let own = describe(&AudioError::Forbidden(DeviceKind::OwnSpeaker));
    assert!(own.contains("loa SoundStudio"), "{own}");
    assert!(rig.session.select_output("mic").is_err());
    assert!(rig.session.select_mic("cable-out").is_err());
    assert!(rig.session.select_output("gone").is_err());
    let count = devices().iter().filter(|d| usable(d)).count();
    assert_eq!(count, 5);
    rig.session.select_output("buds").unwrap();
    assert!(rig.has(Notice::Bluetooth));
}

#[test]
fn needs_the_cable() {
    let without = devices()
        .into_iter()
        .filter(|d| !d.id.starts_with("cable"))
        .collect();
    let mut rig = rig_with(without, tempfile::tempdir().unwrap());
    rig.session.select_output("speakers").unwrap();
    assert!(!rig.session.state().cable_installed);
    assert!(rig.has(Notice::CableMissing));
    assert!(rig.session.start().unwrap_err().contains("VB-CABLE"));
}

#[test]
fn warnings_while_singing() {
    let mut rig = rig();
    rig.session.start().unwrap();
    let begin = Instant::now();
    rig.session.tick(begin);
    assert!(rig.session.state().notices.is_empty());

    rig.session.tick(begin + Duration::from_secs(11));
    assert!(rig.has(Notice::NoMusic));
    rig.world.lock().unwrap().music_in = 0.2;
    rig.session.tick(begin + Duration::from_secs(12));
    assert!(!rig.has(Notice::NoMusic));

    rig.world.lock().unwrap().stolen = true;
    rig.world.lock().unwrap().rivals.fxsound = true;
    rig.session.tick(begin + Duration::from_secs(14));
    assert!(rig.has(Notice::DefaultTaken) && rig.has(Notice::FxsoundRunning));
    rig.session.reclaim_default().unwrap();
    assert!(!rig.has(Notice::DefaultTaken));

    rig.event(EngineEvent::HowlDucked);
    assert!(rig.has(Notice::HowlDucked));
    rig.session.tick(Instant::now() + Duration::from_secs(7));
    assert!(!rig.has(Notice::HowlDucked));
}

#[test]
fn too_quiet_to_hear_is_said() {
    let mut rig = rig();
    rig.session.set_output_volume(0.02).unwrap();
    assert!(!rig.has(Notice::TooQuiet));
    rig.session.start().unwrap();
    assert!(rig.has(Notice::TooQuiet));
    rig.session.set_output_volume(0.2).unwrap();
    assert!(!rig.has(Notice::TooQuiet));
}

#[test]
fn recording_ends_with_the_sound() {
    let mut rig = rig();
    assert!(rig.session.record_start().is_err());
    rig.session.start().unwrap();
    rig.session.record_start().unwrap();
    assert!(rig.session.state().recording.started_at.is_some());
    rig.log();
    rig.session.stop();
    assert_eq!(rig.log(), ["record stop", "stop", "restore"]);
    let recording = rig.session.state().recording;
    assert_eq!(recording.started_at, None);
    assert_eq!(recording.last.unwrap().seconds, 2.0);
    assert!(rig.session.record_stop().is_err());
}

#[test]
fn presets() {
    let mut rig = rig();
    rig.session.apply_preset("karaoke").unwrap();
    let params = rig.session.params();
    assert_eq!(params.get(ParamId::EchoTimeMs), 320.0);
    params.set(ParamId::EchoMix, 0.6);

    assert_eq!(
        rig.session
            .save_preset("  ", PresetKind::Voice)
            .unwrap_err(),
        "Hãy đặt tên cho mẫu."
    );
    assert!(
        rig.session
            .save_preset("KARAOKE", PresetKind::Voice)
            .is_err()
    );
    let mine = rig
        .session
        .save_preset(" Của tôi ", PresetKind::Voice)
        .unwrap();
    assert_eq!(mine.name, "Của tôi");
    assert_eq!(rig.session.state().preset_id, Some(mine.id.clone()));
    let second = rig.session.save_preset("Khác", PresetKind::Voice).unwrap();
    assert_ne!(second.id, mine.id);
    assert!(rig.session.rename_preset(&second.id, "của TÔI").is_err());
    rig.session.rename_preset(&second.id, "khác").unwrap();

    for id in ["studio", "nope"] {
        assert!(rig.session.delete_preset(id).is_err());
        assert!(rig.session.rename_preset(id, "x").is_err());
    }

    let mut rig = rig.reopen();
    rig.session.apply_preset("studio").unwrap();
    rig.session.apply_preset(&mine.id).unwrap();
    assert_eq!(rig.session.params().get(ParamId::EchoMix), 0.6);
    rig.session.delete_preset(&mine.id).unwrap();
    assert_eq!(rig.session.state().preset_id, None);
    assert!(rig.session.apply_preset(&mine.id).is_err());
}

#[test]
fn moved_controls_are_saved_shortly_after() {
    let mut rig = rig();
    rig.session.save_now();
    let store = Store::new(rig.dir.path().join("settings"));
    let saved = || store.load_settings().params["echoMix"];
    rig.session.params().set(ParamId::EchoMix, 0.7);
    rig.session.params_moved().store(true, Ordering::Relaxed);
    let now = Instant::now();
    rig.session.tick(now);
    assert_ne!(saved(), 0.7);
    rig.session.tick(now + Duration::from_millis(600));
    assert_eq!(saved(), 0.7);
}

/// The names the interface expects, see src/lib/types.ts.
#[test]
fn json_matches_the_interface() {
    let mut rig = rig();
    rig.session.start().unwrap();
    let json = serde_json::to_value(rig.session.state()).unwrap();
    assert_eq!(json["voiceOn"], true);
    assert_eq!(json["mode"], "sing");
    assert_eq!(json["musicPresetId"], "natural");
    assert_eq!(json["presets"][4]["kind"], "music");
    assert_eq!(json["micId"], "mic");
    assert!((json["latencyMs"].as_f64().unwrap() - 20.8).abs() < 1e-3);
    assert_eq!(json["devices"][2]["kind"], "cableOutput");
    assert_eq!(json["devices"][2]["direction"], "capture");
    assert_eq!(json["devices"][2]["isDefault"], false);
    assert_eq!(json["recording"]["startedAt"], serde_json::Value::Null);
    assert_eq!(json["presets"][0]["builtin"], true);
    assert_eq!(json["params"]["gateOn"], 1.0);
    let names = [
        Notice::FxsoundRunning,
        Notice::DeckstudioMic,
        Notice::NoMusic,
    ];
    assert_eq!(
        serde_json::to_value(names).unwrap(),
        serde_json::json!(["fxsoundRunning", "deckstudioMic", "noMusic"])
    );
}

#[test]
fn listening_leaves_the_microphone_closed() {
    let mut rig = rig();
    rig.session.set_mode(Mode::Listen).unwrap();
    rig.session.start().unwrap();
    assert_eq!(
        rig.log(),
        ["start speakers without mic shared", "take speakers", "play"]
    );
    assert!(!rig.session.state().voice_on);
    // Another microphone is only remembered.
    rig.session.select_mic("mic2").unwrap();
    assert!(rig.session.enable_voice().is_err());
    rig.session.set_always_shared(true).unwrap();
    rig.session.set_always_shared(false).unwrap();
    assert!(rig.log().is_empty());
    // Silence is normal then, and so is a slow output.
    let now = Instant::now();
    rig.session.tick(now);
    rig.session.tick(now + Duration::from_secs(60));
    assert!(rig.session.state().notices.is_empty());
}

#[test]
fn listening_works_without_any_microphone() {
    let none = devices()
        .into_iter()
        .filter(|d| !d.id.starts_with("mic"))
        .collect();
    let mut rig = rig_with(none, tempfile::tempdir().unwrap());
    rig.session.select_output("speakers").unwrap();
    assert!(rig.session.start().is_err());
    rig.session.set_mode(Mode::Listen).unwrap();
    rig.session.start().unwrap();
    assert!(rig.session.set_mode(Mode::Sing).is_err());
    let state = rig.session.state();
    assert!(state.running && state.mode == Mode::Listen);
}

#[test]
fn the_mode_can_change_while_sound_is_on() {
    let mut rig = rig();
    rig.session.start().unwrap();
    rig.log();
    rig.session.set_mode(Mode::Listen).unwrap();
    assert_eq!(
        rig.log(),
        [
            "mic off",
            "close",
            "open speakers shared",
            "fallback speakers"
        ]
    );
    rig.world.lock().unwrap().fail_mic = true;
    assert!(rig.session.set_mode(Mode::Sing).is_err());
    let state = rig.session.state();
    assert!(state.running && state.mode == Mode::Listen && !state.voice_on);
    rig.world.lock().unwrap().fail_mic = false;
    rig.session.set_mode(Mode::Sing).unwrap();
    assert_eq!(
        rig.log(),
        ["mic mic", "close", "open speakers", "fallback speakers"]
    );
    assert!(rig.session.state().voice_on);
    // With a shared output anyway there is no gap.
    rig.session.set_always_shared(true).unwrap();
    rig.log();
    rig.session.set_mode(Mode::Listen).unwrap();
    assert_eq!(rig.log(), ["mic off"]);
}

#[test]
fn each_mode_remembers_how_loud_the_music_is() {
    let mut rig = rig();
    let loudness = |rig: &Rig| {
        let p = rig.session.params();
        [ParamId::MusicGain, ParamId::MusicBoost].map(|id| p.get(id))
    };
    rig.session.params().set(ParamId::MusicGain, -10.0);
    rig.session.set_mode(Mode::Listen).unwrap();
    assert_eq!(loudness(&rig), [0.0, 5.0]);
    rig.session.params().set(ParamId::MusicBoost, 6.0);
    let mut rig = rig.reopen();
    assert_eq!(rig.session.state().mode, Mode::Listen);
    assert_eq!(loudness(&rig), [0.0, 6.0]);
    rig.session.set_mode(Mode::Sing).unwrap();
    assert_eq!(loudness(&rig), [-10.0, 0.0]);
}

#[test]
fn listening_starts_by_itself_once_the_devices_are_there() {
    let mut rig = rig();
    rig.world.lock().unwrap().fail_start = true;
    let now = Instant::now();
    let at = |s| now + Duration::from_secs(s);
    rig.session.listen_when_ready(now);
    rig.session.tick(at(1));
    assert!(!rig.session.state().running && !rig.has(Notice::ListenFailed));
    rig.world.lock().unwrap().fail_start = false;
    rig.session.tick(at(3));
    let state = rig.session.state();
    assert!(state.running && state.mode == Mode::Listen);
    // Turned off by hand it stays off.
    rig.session.stop();
    rig.session.tick(at(5));
    assert!(!rig.session.state().running);
}

#[test]
fn giving_up_on_listening_is_said_and_can_be_cancelled() {
    let mut rig = rig();
    rig.world.lock().unwrap().fail_start = true;
    let now = Instant::now();
    rig.session.listen_when_ready(now);
    rig.session.stop();
    rig.session.tick(now + Duration::from_secs(61));
    assert!(!rig.has(Notice::ListenFailed));
    rig.session.listen_when_ready(now);
    rig.session.tick(now + Duration::from_secs(63));
    assert!(rig.has(Notice::ListenFailed));
    rig.world.lock().unwrap().fail_start = false;
    rig.session.tick(now + Duration::from_secs(65));
    assert!(!rig.session.state().running);
    rig.session.start().unwrap();
    assert!(!rig.has(Notice::ListenFailed));
}

#[test]
fn after_sleep_only_listening_goes_on() {
    let mut rig = rig();
    let now = Instant::now();
    let later = |s| now + Duration::from_secs(s);
    rig.session.start().unwrap();
    rig.session.on_sleep();
    rig.session.on_wake(now);
    rig.session.tick(later(2));
    assert!(!rig.session.state().running);

    rig.session.set_mode(Mode::Listen).unwrap();
    rig.session.start().unwrap();
    rig.session.on_sleep();
    assert!(!rig.session.state().running && !rig.world.lock().unwrap().taken);
    rig.session.on_wake(later(4));
    rig.session.tick(later(6));
    assert!(rig.session.state().running);
}

#[test]
fn music_presets_are_kept_apart_from_voice_presets() {
    let mut rig = rig();
    let params = rig.session.params();
    rig.session.apply_preset("karaoke").unwrap();
    rig.session.apply_preset("bass").unwrap();
    assert_eq!(params.get(ParamId::MusicBass), 7.0);
    assert_eq!(params.get(ParamId::EchoMix), 0.35);
    params.set(ParamId::MusicBass, 9.0);
    // The same name may be used once for each.
    let mine = rig.session.save_preset("Karaoke", PresetKind::Music);
    let mine = mine.unwrap();
    assert!(rig.session.save_preset("Pop", PresetKind::Music).is_err());
    let state = rig.session.state();
    assert_eq!(state.preset_id.as_deref(), Some("karaoke"));
    assert_eq!(state.music_preset_id, Some(mine.id.clone()));
    let mut rig = rig.reopen();
    rig.session.apply_preset("natural").unwrap();
    rig.session.apply_preset(&mine.id).unwrap();
    assert_eq!(rig.session.params().get(ParamId::MusicBass), 9.0);
    rig.session.delete_preset(&mine.id).unwrap();
    let state = rig.session.state();
    assert_eq!(state.music_preset_id, None);
    assert_eq!(state.preset_id.as_deref(), Some("karaoke"));
}

#[test]
fn listening_never_comes_back_louder_than_it_was() {
    let mut rig = rig();
    let now = Instant::now();
    rig.session.set_mode(Mode::Listen).unwrap();
    rig.session.start().unwrap();
    rig.set_volume("cable-in", 0.1, true);
    rig.session.tick(now);
    rig.session.on_sleep();
    // Giving the speaker back also gives the cable its old volume.
    rig.set_volume("cable-in", 1.0, false);
    rig.session.on_wake(now);
    rig.session.tick(now + Duration::from_secs(2));
    assert!(rig.session.state().running);
    assert_eq!((rig.volume("speakers"), rig.volume("cable-in")), (0.0, 0.0));
}

#[test]
fn a_device_that_comes_and_goes_after_sign_in_is_opened_again() {
    let mut rig = rig();
    let now = Instant::now();
    let at = |s| now + Duration::from_secs(s);
    rig.world.lock().unwrap().refuse_take = true;
    rig.session.listen_when_ready(now);
    rig.session.tick(at(0));
    assert!(rig.has(Notice::PolicyFailed));
    rig.world.lock().unwrap().refuse_take = false;
    rig.session.tick(at(2));
    assert!(rig.session.state().running && !rig.has(Notice::PolicyFailed));

    let lose = |rig: &mut Rig, s| {
        let mut world = rig.world.lock().unwrap();
        world.events.push(EngineEvent::OutputLost);
        drop(world);
        rig.session.tick(at(s));
        rig.session.tick(at(s + 2));
    };
    lose(&mut rig, 10);
    assert!(rig.session.state().running && !rig.has(Notice::OutputLost));
    // Later a lost output stays off, as always.
    rig.session.tick(at(61));
    lose(&mut rig, 70);
    assert!(!rig.session.state().running && rig.has(Notice::OutputLost));
}

// ---- Hearing the room ----

fn listening() -> Rig {
    let mut rig = rig();
    rig.session.set_mode(Mode::Listen).unwrap();
    rig.session.start().unwrap();
    rig.log();
    rig
}

impl Rig {
    fn room(&self, id: &str) -> AmbientSource {
        let sources = self.session.state().ambient.sources;
        sources.into_iter().find(|s| s.id == id).unwrap()
    }
    fn hears(&self) -> bool {
        self.session.state().ambient.on
    }
}

#[test]
fn the_room_is_heard_through_the_microphone_of_the_app_at_first() {
    let mut rig = listening();
    let ids: Vec<_> = rig.session.state().ambient.sources;
    let ids: Vec<_> = ids.iter().map(|s| (s.id.as_str(), s.chosen)).collect();
    assert_eq!(ids, [("mic", true), ("mic2", false), (PHONE_ID, false)]);
    rig.session.set_ambient(true).unwrap();
    assert_eq!(rig.log(), ["room [mic=60]"]);
    assert_eq!(rig.room("mic").status, AmbientStatus::Live);
    rig.session.set_ambient(false).unwrap();
    assert_eq!(rig.log(), ["room []"]);
    assert_eq!(rig.room("mic").status, AmbientStatus::Off);
}

#[test]
fn several_microphones_each_with_a_level() {
    let mut rig = listening();
    rig.session.set_ambient(true).unwrap();
    rig.log();
    rig.world.lock().unwrap().ambient_dead = vec![PHONE_ID];
    rig.session.choose_ambient(PHONE_ID, true).unwrap();
    assert_eq!(rig.session.set_ambient_level(PHONE_ID, 180.0), Ok(100.0));
    assert!(rig.session.set_ambient_level(PHONE_ID, f32::NAN).is_err());
    assert!(rig.session.set_ambient_level("cable-out", 10.0).is_err());
    assert_eq!(
        rig.log(),
        ["room [mic=60 phone=60]", "room [mic=60 phone=100]"]
    );
    assert_eq!(rig.room(PHONE_ID).status, AmbientStatus::Waiting);

    // Kept for the next time, but no microphone opens by itself.
    let mut rig = rig.reopen();
    assert!(!rig.hears());
    assert_eq!(rig.room(PHONE_ID).level, 100.0);
    rig.session.set_mode(Mode::Listen).unwrap();
    rig.session.start().unwrap();
    rig.log();
    rig.session.set_ambient(true).unwrap();
    assert_eq!(rig.log(), ["room [mic=60 phone=100]"]);
    // Else DeckStudio would play the phone into the cable, and into the music.
    rig.session.set_ambient(false).unwrap();
    assert_eq!(rig.log(), ["room [phone=0]"]);
    assert_eq!(rig.room(PHONE_ID).status, AmbientStatus::Off);
    rig.session.stop();
    rig.session.start().unwrap();
    rig.session.tick(Instant::now());
    assert_eq!(rig.log().last().unwrap(), "room [phone=0]");
    rig.session.set_ambient(true).unwrap();
    rig.session.choose_ambient("mic", false).unwrap();
    rig.session.choose_ambient(PHONE_ID, false).unwrap();
    assert!(!rig.hears());
    assert!(rig.session.set_ambient(true).unwrap_err().contains("chọn"));
}

#[test]
fn what_could_howl_or_surprise_turns_it_off() {
    let on = || {
        let mut rig = listening();
        rig.session.set_ambient(true).unwrap();
        rig.log();
        rig
    };
    let mut rig = on();
    rig.session.select_output("headset").unwrap();
    assert!(!rig.hears());
    assert_eq!(rig.log()[0], "room []");

    let mut rig = on();
    rig.session.set_mode(Mode::Sing).unwrap();
    assert!(!rig.hears());
    assert_eq!(rig.log()[..2], ["room []", "mic mic"]);
    assert!(rig.session.set_ambient(true).is_err());

    let mut rig = on();
    rig.session.on_sleep();
    rig.session.on_wake(Instant::now());
    rig.session.tick(Instant::now());
    assert!(rig.session.state().running && !rig.hears());

    let mut rig = on();
    rig.session.stop();
    assert!(!rig.hears());
    assert!(
        rig.session
            .set_ambient(true)
            .unwrap_err()
            .contains("bật tiếng")
    );
}

#[test]
fn an_unplugged_microphone_comes_back_by_itself() {
    let mut rig = listening();
    rig.session.choose_ambient("mic2", true).unwrap();
    rig.session.set_ambient(true).unwrap();
    rig.world.lock().unwrap().unplugged = vec!["mic2"];
    rig.world.lock().unwrap().ambient.pop();
    rig.event(EngineEvent::AmbientLost);
    assert!(rig.hears() && rig.session.state().running);
    assert_eq!(rig.room("mic2").status, AmbientStatus::Unplugged);
    assert_eq!(rig.room("mic").status, AmbientStatus::Live);

    rig.log();
    let later = Instant::now() + Duration::from_secs(5);
    rig.session.tick(later);
    assert!(rig.log().is_empty());
    rig.world.lock().unwrap().unplugged.clear();
    rig.session.refresh_devices();
    rig.session.tick(later + Duration::from_secs(2));
    assert_eq!(rig.log(), ["room [mic=60 mic2=60]"]);
    assert_eq!(rig.room("mic2").status, AmbientStatus::Live);
}

#[test]
fn the_keys_work_once_the_user_knows_what_they_do() {
    let mut rig = listening();
    assert!(rig.session.toggle_ambient());
    assert!(!rig.hears());
    rig.session.set_ambient(true).unwrap();
    assert!(!rig.session.toggle_ambient());
    assert!(!rig.hears());
    assert!(!rig.session.toggle_ambient());
    assert!(rig.hears());
    // While singing they do nothing at all.
    rig.session.set_mode(Mode::Sing).unwrap();
    assert!(!rig.session.toggle_ambient());
    assert!(!rig.hears());
}

#[test]
fn a_phone_that_is_heard_apart_from_the_music_is_no_trouble() {
    let mut rig = listening();
    rig.world.lock().unwrap().rivals.deckstudio_mic = true;
    rig.session.tick(Instant::now());
    assert!(rig.has(Notice::DeckstudioMic));
    rig.session.choose_ambient(PHONE_ID, true).unwrap();
    rig.session.set_ambient(true).unwrap();
    assert!(!rig.has(Notice::DeckstudioMic));
    rig.world.lock().unwrap().ambient_dead = vec![PHONE_ID];
    assert!(rig.has(Notice::DeckstudioMic));
}
