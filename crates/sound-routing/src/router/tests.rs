use std::path::PathBuf;

use super::*;
use crate::RouteRole::{Console, Multimedia};
use crate::fake::{CABLE, CABLE_16, CABLE_A, Fake, OWN, OWN_REPLACED};
use crate::state::{Loaded, SavedRoute, load};

struct Rig {
    fake: Fake,
    router: Router<Fake>,
    file: PathBuf,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("SoundStudio").join("route.json");
    let fake = Fake::new();
    fake.require_state(file.clone());
    Rig {
        router: Router::new(fake.clone(), file.clone()),
        fake,
        file,
        _dir: dir,
    }
}

impl Rig {
    #[track_caller]
    fn assert_defaults(&self, console: &str, multimedia: &str) {
        assert_eq!(
            self.fake.defaults(),
            [Some(console.into()), Some(multimedia.into())]
        );
    }
    fn saved(&self) -> SavedRoute {
        match load(&self.file).unwrap() {
            Loaded::Valid(route) => route,
            other => panic!("{other:?}"),
        }
    }
    fn write_state(&self, bytes: &[u8]) {
        std::fs::create_dir_all(self.file.parent().unwrap()).unwrap();
        std::fs::write(&self.file, bytes).unwrap();
    }
}

#[test]
fn take_then_restore() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.assert_defaults(CABLE, CABLE);
    t.fake.set_volume(CABLE, 0.9, true).unwrap();

    assert_eq!(t.router.restore().unwrap(), Restored::Done);
    t.assert_defaults("desk", "headset");
    assert_eq!(t.fake.volume(CABLE), Some((0.4, false)));
    assert!(!t.file.exists());
}

#[test]
fn take_twice_keeps_original() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.fake.set_volume(CABLE, 0.9, true).unwrap();
    t.router.take(CABLE, "other").unwrap();
    assert_eq!(t.saved().fallback, "other");
    t.router.restore().unwrap();
    t.assert_defaults("desk", "headset");
    assert_eq!(t.fake.volume(CABLE), Some((0.4, false)));
}

#[test]
fn take_when_default_already_cable() {
    let t = rig();
    t.fake.choose_both(CABLE);
    t.router.take(CABLE, "picked").unwrap();
    assert_eq!(
        (t.saved().console, t.saved().multimedia),
        ("picked".into(), "picked".into())
    );
    t.router.restore().unwrap();
    t.assert_defaults("picked", "picked");
}

#[test]
fn take_when_only_one_role_is_already_cable() {
    let t = rig();
    t.fake.choose(CABLE, Console);
    t.router.take(CABLE, "picked").unwrap();
    t.router.restore().unwrap();
    t.assert_defaults("picked", "headset");
}

#[test]
fn another_silent_end_is_never_saved_as_the_old_speaker() {
    for silent in [CABLE_16, OWN] {
        let t = rig();
        t.fake.choose(silent, Console);
        t.router.take(CABLE, "picked").unwrap();
        assert_eq!(t.saved().console, "picked");
        t.router.restore().unwrap();
        t.assert_defaults("picked", "headset");
    }
}

#[test]
fn a_second_cable_can_be_the_old_speaker() {
    let t = rig();
    t.fake.choose_both(CABLE_A);
    t.router.take(CABLE, "picked").unwrap();
    assert!(t.router.is_ours());
    assert_eq!(t.router.restore().unwrap(), Restored::Done);
    t.assert_defaults(CABLE_A, CABLE_A);
}

#[test]
fn a_second_cable_is_a_choice_of_the_user() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.fake.choose_both(CABLE_A);
    assert!(!t.router.is_ours());
    assert_eq!(t.router.restore().unwrap(), Restored::UserChanged);
    t.assert_defaults(CABLE_A, CABLE_A);
}

#[test]
fn cable_is_never_saved_as_fallback() {
    let t = rig();
    t.fake.choose_both(CABLE);
    t.router.take(CABLE, CABLE).unwrap();
    t.router.set_fallback(CABLE);
    let saved = t.saved();
    assert_eq!(
        [saved.console, saved.multimedia, saved.fallback],
        ["first", "first", "first"]
    );
}

#[test]
fn take_after_crash() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    // The app died; a new one starts from the file alone.
    let next = Router::new(t.fake.clone(), t.file.clone());
    next.take(CABLE, "picked").unwrap();
    assert_eq!(
        (t.saved().console, t.saved().multimedia),
        ("desk".into(), "headset".into())
    );
}

#[test]
fn take_with_a_reinstalled_cable_keeps_original() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    // Same speakers, but Windows gave the cable a new id: "other" plays that part.
    t.fake.set_volume("other", 0.7, true).unwrap();
    t.router.take("other", "picked").unwrap();
    t.assert_defaults("other", "other");
    t.fake.set_volume("other", 0.1, false).unwrap();
    t.router.restore().unwrap();
    t.assert_defaults("desk", "headset");
    assert_eq!(t.fake.volume("other"), Some((0.7, true)));
}

#[test]
fn take_over_corrupt_state_starts_afresh() {
    let t = rig();
    t.write_state(b"{");
    t.router.take(CABLE, "picked").unwrap();
    assert_eq!(t.saved().console, "desk");
}

#[test]
fn take_without_the_cable_changes_nothing() {
    let t = rig();
    t.fake.unplug(CABLE);
    assert!(matches!(
        t.router.take(CABLE, "picked"),
        Err(RouteError::DeviceMissing(_))
    ));
    assert!(t.fake.switches().is_empty());
    assert!(!t.file.exists());
}

#[test]
fn take_that_cannot_save_changes_nothing() {
    let t = rig();
    // A directory in the file's place makes every write fail.
    std::fs::create_dir_all(&t.file).unwrap();
    assert!(t.router.take(CABLE, "picked").is_err());
    assert!(t.fake.switches().is_empty());
}

#[test]
fn crash_between_saving_and_switching() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.fake.choose("desk", Console);
    t.fake.choose("headset", Multimedia);
    assert_eq!(t.router.restore().unwrap(), Restored::Done);
    t.assert_defaults("desk", "headset");
    assert!(!t.file.exists());
}

#[test]
fn crash_between_the_two_switches() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.fake.choose("headset", Multimedia);
    assert_eq!(t.router.restore().unwrap(), Restored::Done);
    t.assert_defaults("desk", "headset");
}

#[test]
fn user_changed() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.fake.choose("other", Multimedia);
    t.fake.set_volume(CABLE, 0.9, true).unwrap();
    assert_eq!(t.router.restore().unwrap(), Restored::UserChanged);
    t.assert_defaults("desk", "other");
    assert_eq!(t.fake.volume(CABLE), Some((0.4, false)));
    assert!(!t.file.exists());
}

#[test]
fn old_device_gone() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.fake.unplug("desk");
    t.router.restore().unwrap();
    t.assert_defaults("picked", "headset");
}

#[test]
fn fallback_can_change_while_taken() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.router.set_fallback("other");
    t.fake.unplug("desk");
    t.router.restore().unwrap();
    t.assert_defaults("other", "headset");
}

#[test]
fn set_fallback_saves_nothing_when_not_taken() {
    let t = rig();
    t.router.set_fallback("other");
    assert!(!t.file.exists());
}

#[test]
fn old_device_and_fallback_gone() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.fake.unplug("desk");
    t.fake.unplug("picked");
    t.router.restore().unwrap();
    t.assert_defaults("first", "headset");
}

#[test]
fn old_device_refused_falls_through() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.fake.refuse("desk", Console);
    t.router.restore().unwrap();
    t.assert_defaults("picked", "headset");
}

#[test]
fn state_written_before_switch() {
    // `rig` makes the fake assert that the file exists at every switch to CABLE.
    let t = rig();
    t.fake.refuse(CABLE, Multimedia);
    assert!(t.router.take(CABLE, "picked").is_err());
    assert_eq!(t.fake.switches()[0], (CABLE.into(), Console));
    t.assert_defaults("desk", "headset");
    // Rolled back in full: a stale file would hide a speaker picked later.
    assert!(!t.file.exists());
}

#[test]
fn failed_rollback_keeps_state() {
    let t = rig();
    t.fake.refuse(CABLE, Multimedia);
    t.fake.refuse("desk", Console);
    assert!(t.router.take(CABLE, "picked").is_err());
    assert_eq!(t.saved().console, "desk");
    t.fake.allow_all();
    t.router.restore().unwrap();
    t.assert_defaults("desk", "headset");
}

#[test]
fn failed_second_take_keeps_state() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.fake.choose("other", Multimedia);
    t.fake.refuse(CABLE, Multimedia);
    assert!(t.router.take(CABLE, "picked").is_err());
    assert_eq!(
        (t.saved().console, t.saved().multimedia),
        ("desk".into(), "headset".into())
    );
}

#[test]
fn failed_restore_keeps_state_and_still_does_the_other_role() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    for id in ["desk", "picked", "first"] {
        t.fake.refuse(id, Console);
    }
    assert!(t.router.restore().is_err());
    t.assert_defaults(CABLE, "headset");
    t.fake.allow_all();
    assert_eq!(t.router.restore().unwrap(), Restored::Done);
    t.assert_defaults("desk", "headset");
}

#[test]
fn unknown_default_keeps_state() {
    // The Windows audio service is restarting: this is not the user's choice.
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.fake.clear_defaults();
    assert!(matches!(t.router.restore(), Err(RouteError::NoDefault)));
    assert_eq!(t.saved().console, "desk");
}

#[test]
fn restore_without_state() {
    let t = rig();
    t.fake.choose_both(CABLE);
    assert_eq!(t.router.restore().unwrap(), Restored::NothingSaved);
    t.assert_defaults(CABLE, CABLE);
    assert!(!t.file.parent().unwrap().exists());
}

#[test]
fn corrupt_state() {
    let t = rig();
    t.write_state(b"{\"console\":\"de");
    t.fake.choose(CABLE, Console);
    assert_eq!(t.router.restore().unwrap(), Restored::Done);
    t.assert_defaults("first", "headset");
    assert!(!t.file.exists());
}

#[test]
fn corrupt_state_with_no_role_on_cable() {
    let t = rig();
    t.write_state(b"");
    assert_eq!(t.router.restore().unwrap(), Restored::NothingSaved);
    t.assert_defaults("desk", "headset");
    assert!(!t.file.exists());
}

#[test]
fn corrupt_state_without_a_real_speaker_is_kept() {
    let t = rig();
    t.write_state(b"");
    t.fake.choose_both(CABLE);
    t.fake.no_real_speaker();
    assert!(matches!(t.router.restore(), Err(RouteError::NoSpeaker)));
    assert!(t.file.exists());
}

#[test]
fn app_and_guard_restore_together() {
    for _ in 0..50 {
        let t = rig();
        t.router.take(CABLE, "picked").unwrap();
        let guard = Router::new(t.fake.clone(), t.file.clone());
        let (a, b) = std::thread::scope(|s| {
            let a = s.spawn(|| t.router.restore().unwrap());
            let b = s.spawn(|| guard.restore().unwrap());
            (a.join().unwrap(), b.join().unwrap())
        });
        assert!(
            [
                (Restored::Done, Restored::NothingSaved),
                (Restored::NothingSaved, Restored::Done)
            ]
            .contains(&(a, b))
        );
        t.assert_defaults("desk", "headset");
        // Two to take, two to give back.
        assert_eq!(t.fake.switches().len(), 4);
    }
}

#[test]
fn is_ours_needs_both_roles() {
    let t = rig();
    t.fake.choose_both(CABLE);
    assert!(!t.router.is_ours());
    t.router.take(CABLE, "picked").unwrap();
    assert!(t.router.is_ours());
    t.fake.choose("other", Multimedia);
    assert!(!t.router.is_ours());
}

/// As if the app that took the speaker had died.
fn abandon(t: &Rig) {
    let route = SavedRoute {
        holder: None,
        ..t.saved()
    };
    crate::state::store(&t.file, &route).unwrap();
}

#[test]
fn leave_own_speaker_without_state() {
    let t = rig();
    t.fake.choose(OWN, Console);
    assert!(t.router.leave_own_speaker().unwrap());
    t.assert_defaults("first", "headset");
}

#[test]
fn leave_own_speaker_without_a_real_one_fails() {
    let t = rig();
    t.fake.choose_both(OWN);
    t.fake.no_real_speaker();
    assert!(matches!(
        t.router.leave_own_speaker(),
        Err(RouteError::NoSpeaker)
    ));
}

#[test]
fn leave_own_speaker_that_a_dead_app_took() {
    for id in [OWN, OWN_REPLACED] {
        let t = rig();
        t.router.take(OWN, "picked").unwrap();
        abandon(&t);
        t.fake.choose_both(id);
        assert!(t.router.leave_own_speaker().unwrap());
        t.assert_defaults("desk", "headset");
        assert!(!t.file.exists());
    }
}

#[test]
fn leave_own_speaker_that_was_saved_as_the_old_one() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    // As versions up to 0.0.3 did.
    let route = SavedRoute {
        console: OWN.into(),
        holder: None,
        ..t.saved()
    };
    crate::state::store(&t.file, &route).unwrap();
    t.fake.choose(OWN, Multimedia);
    assert!(t.router.leave_own_speaker().unwrap());
    t.assert_defaults("first", "headset");
}

#[test]
fn leave_own_speaker_with_corrupt_state() {
    let t = rig();
    t.write_state(b"{");
    t.fake.choose_both(OWN);
    assert!(t.router.leave_own_speaker().unwrap());
    t.assert_defaults("first", "first");
}

#[test]
fn leave_own_speaker_does_nothing_while_an_app_holds_it() {
    let t = rig();
    t.router.take(OWN, "picked").unwrap();
    assert!(!t.router.leave_own_speaker().unwrap());
    t.assert_defaults(OWN, OWN);
    // The app still plays through it, whatever other programs use.
    t.fake.choose_both("other");
    assert!(!t.router.leave_own_speaker().unwrap());
    // Its driver was replaced under the running app.
    t.fake.choose_both(OWN_REPLACED);
    assert!(!t.router.leave_own_speaker().unwrap());
    t.assert_defaults(OWN_REPLACED, OWN_REPLACED);
    assert!(t.file.exists());
}

#[test]
fn leave_own_speaker_does_not_concern_the_cable() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    assert!(t.router.leave_own_speaker().unwrap());
    abandon(&t);
    assert!(t.router.leave_own_speaker().unwrap());
    t.assert_defaults(CABLE, CABLE);
    assert!(t.file.exists());
}

#[test]
fn leave_own_speaker_cannot_tell_without_a_default() {
    let t = rig();
    t.fake.clear_defaults();
    assert!(matches!(
        t.router.leave_own_speaker(),
        Err(RouteError::NoDefault)
    ));
}

#[test]
fn reclaim_keeps_original() {
    let t = rig();
    t.router.take(CABLE, "picked").unwrap();
    t.fake.choose_both("other");
    t.router.reclaim().unwrap();
    assert!(t.router.is_ours());
    t.router.restore().unwrap();
    t.assert_defaults("desk", "headset");
}

#[test]
fn reclaim_needs_a_take() {
    let t = rig();
    assert!(matches!(t.router.reclaim(), Err(RouteError::NotTaken)));
    t.assert_defaults("desk", "headset");
}

/// Our speaker was taken, then its driver was replaced and Windows gave it a new id.
fn with_replaced_speaker() -> Rig {
    let t = rig();
    t.router.take(OWN, "picked").unwrap();
    t.fake.set_volume(OWN, 0.9, true).unwrap();
    t.fake.unplug(OWN);
    t.fake.choose_both(OWN_REPLACED);
    t
}

#[test]
fn restore_leaves_our_speaker_under_its_new_id() {
    let t = with_replaced_speaker();
    assert_eq!(t.router.restore().unwrap(), Restored::Done);
    t.assert_defaults("desk", "headset");
    assert!(!t.file.exists());
}

#[test]
fn saved_volume_is_not_put_on_a_device_that_is_gone() {
    let t = with_replaced_speaker();
    t.router.restore().unwrap();
    assert_eq!(t.fake.volume(OWN), Some((0.9, true)));
    assert_eq!(t.fake.volume(OWN_REPLACED), None);
}

#[test]
fn user_changed_after_our_speaker_got_a_new_id() {
    let t = with_replaced_speaker();
    t.fake.choose_both("other");
    assert_eq!(t.router.restore().unwrap(), Restored::UserChanged);
    t.assert_defaults("other", "other");
}

#[test]
fn restore_leaves_the_usual_cable_that_was_the_default_before() {
    let t = rig();
    t.fake.choose_both(CABLE);
    t.router.take(OWN, "picked").unwrap();
    // The switch was cut short before the second role.
    t.fake.choose(CABLE, Multimedia);
    assert_eq!(t.router.restore().unwrap(), Restored::Done);
    t.assert_defaults("picked", "picked");
}

#[test]
fn restore_leaves_a_cable_that_was_saved_as_the_old_speaker() {
    let t = rig();
    t.fake.choose_both(OWN);
    t.router.take(CABLE, "picked").unwrap();
    // The app died, and the next one switched to the other cable.
    t.router.take(OWN, "picked").unwrap();
    assert_eq!(t.router.restore().unwrap(), Restored::Done);
    t.assert_defaults("picked", "picked");
}

#[test]
fn our_speaker_is_still_ours_under_its_new_id() {
    let t = with_replaced_speaker();
    assert!(t.router.is_ours());
    t.fake.choose("other", Multimedia);
    assert!(!t.router.is_ours());
}
