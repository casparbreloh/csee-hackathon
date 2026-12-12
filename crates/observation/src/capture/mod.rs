mod app;
mod domain;
mod infra;

pub use app::{CaptureSession, MacosCapture};
pub use domain::{
    AppIdentity, Change, Context, FocusedElement, NativeEvent, Observation, Selection, Source,
};
pub use infra::CaptureOptions;
pub(crate) use infra::CaptureStop;
