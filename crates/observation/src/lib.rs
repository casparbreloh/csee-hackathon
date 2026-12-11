pub mod capture;
pub mod inspector;
pub mod mail_numbers;
pub mod purchase_trigger;

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct Activity {
    pub time_ms: u64,
    pub app: String,
    pub item: String,
    pub activity: String,
}
