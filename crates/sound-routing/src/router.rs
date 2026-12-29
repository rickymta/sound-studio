//! Taking the default speaker and giving it back.

use std::path::PathBuf;

use crate::guard;
use crate::state::{self, Loaded, SavedRoute};
use crate::{Endpoints, RouteError, RouteRole};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restored {
    Done,
    NothingSaved,
    /// At least one role was on a speaker the user picked meanwhile; it was kept.
    UserChanged,
    /// A running app holds the speakers.
    InUse,
}

pub struct Router<E: Endpoints> {
    endpoints: E,
    state_file: PathBuf,
}

impl<E: Endpoints> Router<E> {
    pub fn new(e: E, state_file: PathBuf) -> Self {
        Self {
            endpoints: e,
            state_file,
        }
    }

    #[cfg(test)]
    pub(crate) fn state_file(&self) -> &std::path::Path {
        &self.state_file
    }

    /// Saves the current speakers, then makes `cable` the default one.
    ///
    /// Speakers saved by an earlier take are kept: the current default may then be
    /// the cable itself. On an error the roles are back where they were, and the
    /// state file stays only if it is still needed.
    pub fn take(&self, cable: &str, fallback: &str) -> Result<(), RouteError> {
        if !self.endpoints.exists(cable) {
            return Err(RouteError::DeviceMissing(cable.into()));
        }
        let (cable_scalar, cable_mute) = self
            .endpoints
            .volume(cable)
            .ok_or_else(|| RouteError::DeviceMissing(cable.into()))?;
        if let Some(dir) = self.state_file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let _lock = state::lock(&self.state_file)?;

        let fallback = if fallback.is_empty() || fallback == cable {
            self.endpoints.first_real_render().unwrap_or_default()
        } else {
            fallback.to_owned()
        };
        let holder = guard::this_process();
        let (fresh, route) = match state::load(&self.state_file)? {
            Loaded::Valid(old) if old.cable == cable => (
                false,
                SavedRoute {
                    fallback,
                    holder,
                    ..old
                },
            ),
            // VB-CABLE was reinstalled, so the saved level belongs to a device that is gone.
            Loaded::Valid(old) => (
                false,
                SavedRoute {
                    cable: cable.into(),
                    cable_scalar,
                    cable_mute,
                    fallback,
                    holder,
                    ..old
                },
            ),
            Loaded::Missing | Loaded::Corrupt => {
                let original = |r| {
                    self.endpoints
                        .default_render(r)
                        // The end with 16 channels is as silent as the usual one.
                        .filter(|id| id != cable && !self.endpoints.is_usual_cable(id))
                        .unwrap_or_else(|| fallback.clone())
                };
                let route = SavedRoute {
                    console: original(RouteRole::Console),
                    multimedia: original(RouteRole::Multimedia),
                    cable: cable.into(),
                    cable_scalar,
                    cable_mute,
                    fallback: fallback.clone(),
                    holder,
                };
                (true, route)
            }
        };
        state::store(&self.state_file, &route)?;

        let result = self.switch_to(cable);
        if result.is_err() && fresh {
            let on_other = |r| {
                self.endpoints
                    .default_render(r)
                    .is_some_and(|id| id != cable)
            };
            if RouteRole::ALL.into_iter().all(on_other) {
                let _ = std::fs::remove_file(&self.state_file);
            }
        }
        result
    }

    /// Gives the speakers back. Safe to call at any time and from several processes.
    ///
    /// On an error the state file is kept, so calling again can still succeed.
    pub fn restore(&self) -> Result<Restored, RouteError> {
        self.restore_unless(|_| false)
    }

    /// Like `restore`, but leaves the speakers alone while the process that took them runs.
    pub fn restore_abandoned(&self) -> Result<Restored, RouteError> {
        self.restore_unless(|route| route.holder.is_some_and(guard::is_running))
    }

    fn restore_unless(&self, keep: impl Fn(&SavedRoute) -> bool) -> Result<Restored, RouteError> {
        if !self.state_file.try_exists().unwrap_or(true) {
            return Ok(Restored::NothingSaved);
        }
        // Without the lock the worst case is switching twice; not restoring is worse.
        let _lock = state::lock(&self.state_file).ok();
        self.restore_loaded(state::load(&self.state_file)?, keep)
    }

    fn restore_loaded(
        &self,
        saved: Loaded,
        keep: impl Fn(&SavedRoute) -> bool,
    ) -> Result<Restored, RouteError> {
        let restored = match saved {
            Loaded::Missing => return Ok(Restored::NothingSaved),
            // The file is there but unusable: only get off the cable.
            Loaded::Corrupt => self.leave_unsaved(|id| self.endpoints.is_cable(id))?,
            Loaded::Valid(route) if keep(&route) => return Ok(Restored::InUse),
            Loaded::Valid(route) => self.restore_saved(&route)?,
        };
        std::fs::remove_file(&self.state_file)?;
        Ok(restored)
    }

    /// Gets off this app's own speaker so that it can be removed, whatever put the default there.
    /// Returns `false`, and changes nothing, while a running app plays through it.
    pub fn leave_own_speaker(&self) -> Result<bool, RouteError> {
        // As in `restore_unless`, no lock is no reason to give up.
        let _lock = state::lock(&self.state_file).ok();
        let is_own = |id: &str| self.endpoints.is_own_speaker(id);
        let on_own = RouteRole::ALL
            .into_iter()
            .filter_map(|r| self.endpoints.default_render(r))
            .any(|id| is_own(&id));
        let saved = state::load(&self.state_file)?;
        if let Loaded::Valid(route) = &saved
            && (on_own || is_own(&route.cable))
            && route.holder.is_some_and(guard::is_running)
        {
            return Ok(false);
        }
        if on_own {
            self.restore_loaded(saved, |_| false)?;
        }
        // Nothing was saved, or our speaker itself was saved as the old one.
        self.leave_unsaved(is_own)?;
        Ok(true)
    }

    /// Whether the process that took the speaker is still running.
    pub fn is_held(&self) -> bool {
        matches!(
            state::load(&self.state_file),
            Ok(Loaded::Valid(SavedRoute { holder: Some(holder), .. })) if guard::is_running(holder)
        )
    }

    /// Whether both roles still play into the cable this app switched to, also under the new id
    /// that Windows gives it when its driver is replaced.
    pub fn is_ours(&self) -> bool {
        match state::load(&self.state_file) {
            Ok(Loaded::Valid(route)) => RouteRole::ALL.into_iter().all(|r| {
                self.endpoints
                    .default_render(r)
                    .is_some_and(|id| id == route.cable || self.endpoints.is_usual_cable(&id))
            }),
            _ => false,
        }
    }

    /// Switches to the cable again after another program took the default speaker.
    pub fn reclaim(&self) -> Result<(), RouteError> {
        if !self.state_file.try_exists()? {
            return Err(RouteError::NotTaken);
        }
        let _lock = state::lock(&self.state_file)?;
        match state::load(&self.state_file)? {
            Loaded::Valid(route) => self.switch_to(&route.cable),
            Loaded::Missing | Loaded::Corrupt => Err(RouteError::NotTaken),
        }
    }

    /// Changes which speaker is used if the old one is gone. Does nothing when the
    /// default speaker is not taken, or if `id` is the cable.
    pub fn set_fallback(&self, id: &str) {
        if !self.state_file.exists() {
            return;
        }
        let Ok(_lock) = state::lock(&self.state_file) else {
            return;
        };
        if let Ok(Loaded::Valid(route)) = state::load(&self.state_file)
            && !id.is_empty()
            && id != route.cable
        {
            // A failed write leaves the old file, whose fallback is still usable.
            let _ = state::store(
                &self.state_file,
                &SavedRoute {
                    fallback: id.into(),
                    ..route
                },
            );
        }
    }

    /// Moves both roles to `cable`, or puts back every role it tried to move.
    fn switch_to(&self, cable: &str) -> Result<(), RouteError> {
        let mut tried = Vec::new();
        for role in RouteRole::ALL {
            let before = self.endpoints.default_render(role);
            if before.as_deref() == Some(cable) {
                continue;
            }
            tried.push((role, before));
            if let Err(error) = self.endpoints.set_default(cable, role) {
                // The failed role as well: Windows may have changed it regardless.
                for (role, before) in tried {
                    if let Some(id) = before {
                        let _ = self.endpoints.set_default(&id, role);
                    }
                }
                return Err(error);
            }
        }
        Ok(())
    }

    fn restore_saved(&self, route: &SavedRoute) -> Result<Restored, RouteError> {
        let mut restored = Restored::Done;
        let mut failure = None;
        for role in RouteRole::ALL {
            let original = match role {
                RouteRole::Console => &route.console,
                RouteRole::Multimedia => &route.multimedia,
            };
            match self.endpoints.default_render(role) {
                // Already back: an earlier restore or take was cut short.
                Some(id) if id == *original && id != route.cable => {}
                // The cable has another id if its driver was replaced meanwhile.
                Some(id) if id == route.cable || self.endpoints.is_usual_cable(&id) => {
                    let candidates = [Some(original.clone()), Some(route.fallback.clone())];
                    if let Err(error) = self.leave_cable(&id, role, candidates) {
                        failure = Some(error);
                    }
                }
                Some(_) => restored = Restored::UserChanged,
                // Windows cannot tell right now; that is not a choice by the user.
                None => failure = Some(RouteError::NoDefault),
            }
        }
        if let Some(error) = failure {
            return Err(error);
        }
        // The speakers matter; a cable whose level cannot be set is no reason to fail.
        if self.endpoints.exists(&route.cable) {
            let _ = self
                .endpoints
                .set_volume(&route.cable, route.cable_scalar, route.cable_mute);
        }
        Ok(restored)
    }

    /// Moves every role that is on an `unwanted` speaker to a real one.
    fn leave_unsaved(&self, unwanted: impl Fn(&str) -> bool) -> Result<Restored, RouteError> {
        let mut restored = Restored::NothingSaved;
        let mut failure = None;
        for role in RouteRole::ALL {
            match self.endpoints.default_render(role) {
                Some(id) if unwanted(&id) => match self.leave_cable(&id, role, [None, None]) {
                    Ok(()) => restored = Restored::Done,
                    Err(error) => failure = Some(error),
                },
                Some(_) => {}
                None => failure = Some(RouteError::NoDefault),
            }
        }
        failure.map_or(Ok(restored), Err)
    }

    /// Switches `role` to the first of `candidates` that works, or else to any real speaker.
    fn leave_cable(
        &self,
        cable: &str,
        role: RouteRole,
        candidates: [Option<String>; 2],
    ) -> Result<(), RouteError> {
        let mut failure = RouteError::NoSpeaker;
        let last_resort = std::iter::once_with(|| self.endpoints.first_real_render());
        for id in candidates.into_iter().chain(last_resort).flatten() {
            if id == cable || !self.endpoints.exists(&id) {
                continue;
            }
            match self.endpoints.set_default(&id, role) {
                Ok(()) => return Ok(()),
                Err(error) => failure = error,
            }
            // Another program may have picked a speaker at the same moment.
            if self
                .endpoints
                .default_render(role)
                .is_some_and(|now| now != cable)
            {
                return Ok(());
            }
        }
        Err(failure)
    }
}

#[cfg(test)]
mod tests;
