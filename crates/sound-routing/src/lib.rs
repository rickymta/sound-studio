//! Switches the default speaker to the virtual cable and always gives it back.

mod cable_setup;
#[cfg(test)]
mod fake;
pub mod guard;
pub mod policy;
pub mod router;
pub mod runonce;
pub mod state;

pub use cable_setup::{CableError, install_cable, is_cable_bundled};
pub use policy::{Endpoints, OWN_SPEAKER, RouteRole, WindowsEndpoints};
pub use router::{Restored, Router};
pub use runonce::{arm_runonce, disarm_runonce};
pub use state::{SavedRoute, state_file};

#[derive(Debug, thiserror::Error)]
pub enum RouteError {
    #[error("Windows refused the change: {0}")]
    Windows(#[from] windows::core::Error),
    #[error("cannot access the saved speaker: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot write the saved speaker: {0}")]
    Json(#[from] serde_json::Error),
    #[error("audio device is missing: {0}")]
    DeviceMissing(String),
    #[error("Windows reports no default speaker")]
    NoDefault,
    #[error("no speaker is left to switch back to")]
    NoSpeaker,
    #[error("Windows accepted the change but kept another default speaker")]
    SwitchIgnored,
    #[error("the default speaker has not been taken")]
    NotTaken,
    #[error("the guard's path is too long to run at sign-in")]
    PathTooLong,
}
