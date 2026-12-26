//! Windows audio devices, streams and the engine that ties them to the signal processing.

pub(crate) mod core;
pub mod devices;
pub mod engine;
pub mod format;
pub mod phone;
pub mod recorder;
pub mod stream;
pub mod volume;
