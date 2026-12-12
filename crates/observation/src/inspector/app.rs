use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::Router;
use tokio::{
    net::TcpListener,
    sync::{broadcast, watch},
};

use crate::{
    capture::{CaptureOptions, MacosCapture, Observation},
    event_workflow::{DecisionMode, SignalFrame, Workflow},
    purchase_trigger::ReplayContext,
};

use super::{
    purchase::{PurchaseDiagnostic, PurchaseDiagnostics},
    workflow::{Progress, WorkflowFeed},
};

#[derive(Clone)]
pub struct Inspector {
    events: broadcast::Sender<FeedEvent>,
    status: watch::Sender<CaptureStatus>,
    purchase: Option<Arc<Mutex<PurchaseDiagnostics>>>,
    pub(super) workflow: Arc<WorkflowFeed>,
    pub(super) signal_replay: bool,
}

#[derive(Clone, serde::Serialize)]
pub(super) struct FeedEvent {
    pub observation: Observation,
    pub diagnostic: Option<PurchaseDiagnostic>,
    pub replay_context: Option<ReplayContext>,
    pub workflow_progress: Option<Progress>,
}

#[derive(Clone, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum CaptureStatus {
    Running,
    Failed { reason: String },
}

impl Default for Inspector {
    fn default() -> Self {
        Self::new()
    }
}

impl Inspector {
    pub fn new() -> Self {
        Self {
            events: broadcast::channel(128).0,
            status: watch::channel(CaptureStatus::Running).0,
            purchase: None,
            workflow: Arc::default(),
            signal_replay: false,
        }
    }

    pub fn for_signal_replay() -> Self {
        Self {
            signal_replay: true,
            ..Self::new()
        }
    }

    pub fn for_capture(options: &CaptureOptions) -> Self {
        Self {
            purchase: options.purchase_selections.then(|| {
                Arc::new(Mutex::new(PurchaseDiagnostics::new(
                    options.request_profiles.clone(),
                )))
            }),
            ..Self::new()
        }
    }

    pub(super) fn purchase_mode(&self) -> bool {
        self.purchase.is_some()
    }

    pub async fn listen(port: u16) -> io::Result<TcpListener> {
        TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await
    }

    pub fn router(
        &self,
        address: SocketAddr,
        assets: PathBuf,
        capture: Option<CaptureOptions>,
    ) -> Router {
        super::infra::router(self.clone(), address, assets, capture)
    }

    pub fn publish_captured(&self, observation: &Observation) {
        if self.purchase_mode() || self.events.receiver_count() > 0 {
            self.publish(observation.clone());
        }
    }

    pub fn publish(&self, observation: Observation) {
        let mut purchase = self
            .purchase
            .as_ref()
            .map(|purchase| purchase.lock().expect("purchase diagnostics lock"));
        let diagnostic = purchase
            .as_mut()
            .and_then(|purchase| purchase.ingest(&observation));
        let _ = self.events.send(FeedEvent {
            observation,
            diagnostic,
            replay_context: purchase.as_ref().map(|purchase| purchase.replay_context()),
            workflow_progress: purchase.as_ref().map(|purchase| purchase.progress.clone()),
        });
    }

    pub async fn run_signals(
        &self,
        workflow: Workflow,
        decisions: DecisionMode,
        frames: impl IntoIterator<Item = SignalFrame>,
        interval: Duration,
    ) -> io::Result<()> {
        if !self.signal_replay {
            return Err(io::Error::other(
                "named-signal replay requires a replay Inspector",
            ));
        }
        self.workflow
            .run(workflow, decisions, frames, interval)
            .await
    }

    pub fn capture_failed(&self, reason: String) {
        self.status.send_replace(CaptureStatus::Failed { reason });
    }

    pub(super) fn subscribe(
        &self,
    ) -> (
        broadcast::Receiver<FeedEvent>,
        watch::Receiver<CaptureStatus>,
        Option<(ReplayContext, Progress)>,
    ) {
        let purchase = self
            .purchase
            .as_ref()
            .map(|purchase| purchase.lock().expect("purchase diagnostics lock"));
        let events = self.events.subscribe();
        let purchase_snapshot = purchase
            .as_ref()
            .map(|purchase| (purchase.replay_context(), purchase.progress.clone()));
        (events, self.status.subscribe(), purchase_snapshot)
    }

    pub(super) fn replay_profiles(&self) -> Option<serde_json::Value> {
        self.purchase.as_ref().map(|purchase| {
            purchase
                .lock()
                .expect("purchase diagnostics lock")
                .replay_profiles()
        })
    }

    pub(super) fn start_capture(&self, options: CaptureOptions) {
        let publisher = self.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("carry-inspector-capture".into())
            .spawn(move || {
                let result = (|| -> io::Result<()> {
                    for event in MacosCapture::start(options)? {
                        publisher.publish(event?);
                    }
                    Err(io::Error::other("Native capture ended"))
                })();
                if let Err(error) = result {
                    publisher.capture_failed(error.to_string());
                }
            })
        {
            self.capture_failed(error.to_string());
        }
    }
}
