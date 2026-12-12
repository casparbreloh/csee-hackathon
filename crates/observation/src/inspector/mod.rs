mod app;
mod infra;
mod purchase;
mod trace;
mod workflow;

pub use app::Inspector;
pub use trace::TraceFeed;

pub fn default_assets() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("inspector/dist")
}
