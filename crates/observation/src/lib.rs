pub mod app_profiles;
pub mod capture;
pub mod changes;
pub mod decision_step;
pub mod demonstrations;
pub mod event_workflow;
pub mod inspector;
pub mod live_source;
pub mod mail_numbers;
pub mod purchase_trigger;
pub mod request_profiles;

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Activity {
    pub time_ms: u64,
    pub app: String,
    pub item: String,
    pub activity: String,
}
