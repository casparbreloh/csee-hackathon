use std::{future::pending, time::Duration};

use axum::{Router, body::Body, http::Request};
use carry_observation::{
    decision_step::{DecisionProvider, DecisionRequest, ProviderReply},
    event_workflow::{DecisionMode, SignalFrame, Workflow},
    inspector::Inspector,
};
use http_body_util::BodyExt;
use serde_json::Value;
use tokio::{sync::oneshot, task::JoinHandle, time::timeout};
use tower::ServiceExt;

const CONFIG: &str = include_str!("../../workflows/ambiguous-archive.json");
const TRACE: &str = include_str!("../fixtures/workflows/ambiguous-archive.ndjson");
const RECORD: &str = include_str!("../fixtures/workflows/ambiguous-archive.record.json");
const DEADLINE: Duration = Duration::from_secs(3);

pub struct WorkflowInspector {
    service: Router,
    host: String,
    feed: Body,
    inspector: Inspector,
    run: Option<JoinHandle<std::io::Result<()>>>,
    provider_release: Option<oneshot::Sender<()>>,
    _assets: tempfile::TempDir,
}

impl WorkflowInspector {
    pub async fn connect() -> Self {
        let assets = tempfile::tempdir().unwrap();
        let inspector = Inspector::for_signal_replay();
        let address = "127.0.0.1:8787".parse().unwrap();
        let service = inspector.router(address, assets.path().into(), None);
        let host = address.to_string();
        let feed = Self::subscribe(&service, &host).await;
        Self {
            service,
            host,
            feed,
            inspector,
            run: None,
            provider_release: None,
            _assets: assets,
        }
    }

    async fn subscribe(service: &Router, host: &str) -> Body {
        let response = service
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/events")
                    .header("host", host)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        response.into_body()
    }

    pub async fn reconnect(&mut self) {
        self.feed = Self::subscribe(&self.service, &self.host).await;
    }

    pub fn replay_recorded(&mut self) {
        self.replay(CONFIG, frames(), recorded());
    }

    pub fn replay_with_branch_hold(&mut self) {
        let workflow = include_str!("../../workflows/staged-archive.json")
            .replace("\"equals\": true", "\"equals\": false");
        let frames = include_str!("../fixtures/workflows/staged-archive.ndjson")
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        self.replay(&workflow, frames, DecisionMode::Disabled);
    }

    pub fn replay_with_missing_evidence(&mut self) {
        let mut frames = frames();
        frames[1]
            .signals
            .retain(|signal| signal.name != "reminders.reply");
        self.replay(CONFIG, frames, recorded());
    }

    pub fn replay_with_abstention(&mut self) {
        let mut entry: Value = serde_json::from_str(RECORD).unwrap();
        entry["response"] = r#"{"kind":"abstain","evidence_ids":[]}"#.into();
        self.replay(
            CONFIG,
            frames(),
            DecisionMode::Recorded(serde_json::from_value(entry).unwrap()),
        );
    }

    pub fn replay_with_unanswered_provider(&mut self) {
        self.replay(
            &CONFIG.replace("5000", "30"),
            frames(),
            DecisionMode::Live(Box::new(Unanswered)),
        );
    }

    pub fn replay_with_paused_provider(&mut self) {
        let (sender, receiver) = oneshot::channel();
        self.provider_release = Some(sender);
        self.replay(
            CONFIG,
            frames(),
            DecisionMode::Live(Box::new(Paused(std::sync::Mutex::new(Some(receiver))))),
        );
    }

    pub fn release_provider(&mut self) {
        self.provider_release.take().unwrap().send(()).unwrap();
    }

    fn replay(&mut self, config: &str, frames: Vec<SignalFrame>, mode: DecisionMode) {
        let workflow = Workflow::from_json(config).unwrap();
        let inspector = self.inspector.clone();
        self.run = Some(tokio::spawn(async move {
            inspector
                .run_signals(workflow, mode, frames, Duration::ZERO)
                .await
        }));
    }

    pub async fn should_show(&mut self, label: &str) {
        self.wait_for_step(label).await;
    }

    pub async fn should_show_in_flight_decision(&mut self) {
        self.wait_for_step("Checking review evidence").await;
        assert!(!self.run.as_ref().unwrap().is_finished());
    }

    pub async fn should_show_candidate(&mut self) {
        let progress = self.wait_for_step("Candidate ready").await;
        assert_candidate(&progress);
    }

    pub async fn should_restore_candidate(&mut self) {
        let progress = timeout(DEADLINE, self.next_progress()).await.unwrap();
        assert_candidate(&progress);
    }

    pub async fn should_finish_held(&mut self, label: &str) {
        let progress = self.wait_for_step(label).await;
        assert_eq!(progress["state"], "held");
        timeout(DEADLINE, self.run.take().unwrap())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        self.reconnect().await;
        let restored = timeout(DEADLINE, self.next_progress()).await.unwrap();
        assert_eq!(restored, progress);
    }

    async fn wait_for_step(&mut self, label: &str) -> Value {
        timeout(DEADLINE, async {
            loop {
                let progress = self.next_progress().await;
                if latest(&progress).is_some_and(|step| step["label"] == label) {
                    return progress;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("expected workflow step: {label}"))
    }

    async fn next_progress(&mut self) -> Value {
        loop {
            let data = self
                .feed
                .frame()
                .await
                .unwrap()
                .unwrap()
                .into_data()
                .unwrap();
            let text = std::str::from_utf8(&data).unwrap();
            assert!(!text.contains("review is complete."));
            assert!(!text.contains("\"response\":"));
            assert!(!text.contains("\"value\":"));
            assert!(!text.contains("event: observation"));
            if text.lines().any(|line| line == "event: workflow_progress") {
                return serde_json::from_str(
                    text.lines()
                        .find_map(|line| line.strip_prefix("data: "))
                        .unwrap(),
                )
                .unwrap();
            }
        }
    }
}

impl Drop for WorkflowInspector {
    fn drop(&mut self) {
        if let Some(run) = &self.run {
            run.abort();
        }
    }
}

fn assert_candidate(progress: &Value) {
    assert_eq!(progress["title"], "Archive reviewed request");
    assert_eq!(progress["state"], "candidate");
    let candidate = latest(progress).unwrap();
    assert_eq!(
        candidate["evidence"],
        serde_json::json!(["archive-demo:1", "archive-demo:3"])
    );
    assert_eq!(candidate["note"], "Nothing was changed.");
    assert!(
        progress["steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|step| step["branch"] == "ready_for_archive")
    );
}

fn latest(progress: &Value) -> Option<&Value> {
    progress["steps"].as_array().unwrap().last()
}

fn frames() -> Vec<SignalFrame> {
    TRACE
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn recorded() -> DecisionMode {
    DecisionMode::Recorded(serde_json::from_str(RECORD).unwrap())
}

struct Unanswered;

impl DecisionProvider for Unanswered {
    fn decide<'a>(&'a self, _: &'a DecisionRequest) -> ProviderReply<'a> {
        Box::pin(pending())
    }
}

struct Paused(std::sync::Mutex<Option<oneshot::Receiver<()>>>);

impl DecisionProvider for Paused {
    fn decide<'a>(&'a self, _: &'a DecisionRequest) -> ProviderReply<'a> {
        let release = self.0.lock().unwrap().take().unwrap();
        Box::pin(async move {
            release.await.unwrap();
            Ok(r#"{"kind":"select","branch":"ready_for_archive","evidence_ids":["archive-demo:2"]}"#.into())
        })
    }
}
