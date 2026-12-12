mod app;
mod domain;
mod infra;

pub use app::{CaptureSession, MacosCapture};
pub use domain::{
    AppIdentity, CellRange, Change, Context, Field, FocusedElement, NativeEvent, Observation,
    SECURE_TEXT_FIELD, Selection, Source, TableSnapshot,
};
pub use infra::CaptureOptions;
pub(crate) use infra::CaptureStop;
