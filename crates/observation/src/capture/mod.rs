mod app;
mod domain;
mod infra;

pub use app::{CaptureSession, MacosCapture};
pub use domain::{AppIdentity, Change, Context, FocusedElement, NativeEvent, Observation, Source};
pub use infra::CaptureOptions;
