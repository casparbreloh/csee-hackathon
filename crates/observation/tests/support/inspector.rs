use super::support::CaptureDriver;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use carry_observation::{
    capture::{CaptureOptions, CaptureSession, Change, NativeEvent, Observation, Selection},
    inspector::Inspector,
    purchase_trigger::replay,
    request_profiles::RequestProfiles,
};
use http_body_util::BodyExt;
use std::{net::SocketAddr, time::Duration};
use tempfile::TempDir;
use tokio::{net::TcpListener, runtime::Runtime};
use tower::ServiceExt;

const DEADLINE: Duration = Duration::from_secs(2);

pub struct InspectorDriver {
    service: Router,
    listener: TcpListener,
    stream: Option<Body>,
    runtime: Runtime,
    publisher: Inspector,
    cursor: usize,
    publication: Option<std::thread::JoinHandle<()>>,
    cross_origin_status: Option<StatusCode>,
    replay: Vec<Observation>,
    recording_context: Option<serde_json::Value>,
    purchase_mode: bool,
    _assets: TempDir,
}

impl InspectorDriver {
    pub fn start() -> Self {
        Self::with_publisher(Inspector::new())
    }

    pub fn start_purchase() -> Self {
        Self::start_purchase_with_profiles(RequestProfiles::default())
    }

    pub fn start_purchase_with_numbers_title(title: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles.json");
        let profiles = include_str!("../../profiles/purchase.v1.json")
            .replace("Carry Observation Requests", title);
        std::fs::write(&path, profiles).unwrap();
        let startup_profiles = RequestProfiles::load(&path).unwrap();
        drop(directory);
        Self::start_purchase_with_profiles(startup_profiles)
    }

    fn start_purchase_with_profiles(request_profiles: RequestProfiles) -> Self {
        Self::with_publisher(Inspector::for_capture(&CaptureOptions {
            purchase_selections: true,
            request_profiles,
            ..CaptureOptions::default()
        }))
    }

    fn with_publisher(publisher: Inspector) -> Self {
        let runtime = Runtime::new().unwrap();
        let assets = tempfile::tempdir().unwrap();
        std::fs::write(assets.path().join("index.html"), "<script type=\"module\" src=\"/assets/index-test.js\"></script><link rel=\"stylesheet\" href=\"/assets/index-test.css\">").unwrap();
        std::fs::create_dir(assets.path().join("assets")).unwrap();
        std::fs::write(assets.path().join("assets/index-test.js"), "export {};\n").unwrap();
        std::fs::write(assets.path().join("assets/index-test.css"), "body {}\n").unwrap();
        let listener = runtime.block_on(Inspector::listen(0)).unwrap();
        let service = publisher.router(
            listener.local_addr().unwrap(),
            assets.path().to_owned(),
            None,
        );
        Self {
            service,
            listener,
            stream: None,
            runtime,
            publisher,
            cursor: 0,
            publication: None,
            cross_origin_status: None,
            replay: Vec::new(),
            recording_context: None,
            purchase_mode: false,
            _assets: assets,
        }
    }

    fn address(&self) -> SocketAddr {
        self.listener.local_addr().unwrap()
    }

    #[track_caller]
    fn request(&self, path: &str, headers: &[(&str, &str)]) -> axum::response::Response {
        let mut request = Request::builder()
            .uri(path)
            .header("host", self.address().to_string());
        for &(name, value) in headers {
            request = request.header(name, value);
        }
        self.runtime
            .block_on(
                self.service
                    .clone()
                    .oneshot(request.body(Body::empty()).unwrap()),
            )
            .unwrap()
    }

    pub fn connect(&mut self) {
        let response = self.request("/api/events", &[("sec-fetch-site", "same-origin")]);
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["content-type"], "text/event-stream");
        self.stream = Some(response.into_body());
    }

    pub fn try_connect_from_another_origin(&mut self) {
        self.cross_origin_status = Some(
            self.request("/api/events", &[("origin", "https://other.example")])
                .status(),
        );
    }

    #[track_caller]
    pub fn should_reject_cross_origin_subscription(&self) {
        assert_eq!(self.cross_origin_status, Some(StatusCode::FORBIDDEN));
        let response = self.request(
            "/api/events",
            &[
                ("sec-fetch-site", "cross-site"),
                ("sec-fetch-dest", "iframe"),
            ],
        );
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[track_caller]
    pub fn should_allow_embedded_page(&self) {
        let response = self.request(
            "/",
            &[
                ("sec-fetch-site", "cross-site"),
                ("sec-fetch-dest", "iframe"),
            ],
        );
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers()["content-type"]
                .to_str()
                .unwrap()
                .starts_with("text/html")
        );
        assert!(!response.headers().contains_key("x-frame-options"));
        assert!(
            !response.headers()["content-security-policy"]
                .to_str()
                .unwrap()
                .contains("frame-ancestors")
        );
    }

    pub fn publish_observations_from(&mut self, capture: &CaptureDriver) {
        assert_eq!(self.cursor, 0);
        self.publish_new_observations_from(capture);
    }

    pub fn publish_new_observations_from(&mut self, capture: &CaptureDriver) {
        for event in &capture.observations()[self.cursor..] {
            self.publisher.publish(event.clone());
        }
        self.cursor = capture.observations().len();
    }

    #[track_caller]
    fn message(&mut self) -> (String, serde_json::Value) {
        let stream = self.stream.as_mut().expect("connected client");
        self.runtime.block_on(async {
            tokio::time::timeout(DEADLINE, async {
                loop {
                    let frame = stream.frame().await.expect("stream open").unwrap();
                    let data = frame.into_data().unwrap();
                    let text = std::str::from_utf8(&data).unwrap();
                    let kind = text.lines().find_map(|line| line.strip_prefix("event: "));
                    let payload = text.lines().find_map(|line| line.strip_prefix("data: "));
                    if let (Some(kind), Some(payload)) = (kind, payload) {
                        return (kind.into(), serde_json::from_str(payload).unwrap());
                    }
                }
            })
            .await
            .expect("SSE message deadline exceeded")
        })
    }

    #[track_caller]
    fn observation(&mut self) -> Observation {
        loop {
            let (kind, payload) = self.message();
            if kind == "capture_status" {
                continue;
            }
            assert_eq!(kind, "observation");
            return serde_json::from_value(payload).unwrap();
        }
    }

    #[track_caller]
    pub fn should_receive_exact_observations_from(&mut self, capture: &CaptureDriver) {
        for event in capture.observations() {
            assert_eq!(&self.observation(), event);
        }
    }

    #[track_caller]
    pub fn should_receive_only_latest_observation_from(&mut self, capture: &CaptureDriver) {
        assert_eq!(&self.observation(), capture.observations().last().unwrap());
    }

    #[track_caller]
    pub fn should_serve_frontend_and_assets(&self) {
        let page = self.request("/", &[]);
        assert_eq!(page.status(), StatusCode::OK);
        assert!(
            page.headers()["content-type"]
                .to_str()
                .unwrap()
                .starts_with("text/html")
        );
        let html = self
            .runtime
            .block_on(page.into_body().collect())
            .unwrap()
            .to_bytes();
        let html = std::str::from_utf8(&html).unwrap();
        for (path, mime) in [
            ("/assets/index-test.js", "javascript"),
            ("/assets/index-test.css", "text/css"),
        ] {
            assert!(html.contains(path));
            let asset = self.request(path, &[]);
            assert_eq!(asset.status(), StatusCode::OK);
            assert!(
                asset.headers()["content-type"]
                    .to_str()
                    .unwrap()
                    .contains(mime)
            );
        }
    }

    #[track_caller]
    pub fn should_listen_on_loopback_only(&self) {
        assert!(self.address().ip().is_loopback());
    }

    pub fn connect_without_reading(&mut self) {
        self.connect();
    }

    pub fn publish_beyond_stream_capacity(&mut self) {
        let publisher = self.publisher.clone();
        self.publication = Some(std::thread::spawn(move || {
            let mut session = CaptureSession::new("lag-fixture");
            for i in 1..=512 {
                let event = session
                    .ingest(
                        NativeEvent {
                            observed_at_ms: i,
                            change: Change::AccessibilityPermission { granted: true },
                        },
                        i,
                    )
                    .unwrap();
                publisher.publish(event);
            }
        }));
    }

    #[track_caller]
    pub fn should_complete_publishing_within_deadline(&mut self) {
        let publication = self.publication.take().unwrap();
        let start = std::time::Instant::now();
        while !publication.is_finished() {
            assert!(
                start.elapsed() < DEADLINE,
                "capture was blocked by the stalled subscriber"
            );
            std::thread::yield_now();
        }
        publication.join().unwrap();
    }

    #[track_caller]
    pub fn should_signal_a_gap_when_reading_resumes(&mut self) {
        let mut message = self.message();
        if message.0 == "capture_status" {
            message = self.message();
        }
        assert_eq!(message.0, "gap");
        assert!(message.1["missed"].as_u64().unwrap() > 0);
        assert_eq!(self.observation().session_id, "lag-fixture");
    }

    pub fn publish_matching_purchase(&mut self) {
        self.publish_replay(purchase_observations(include_str!(
            "../fixtures/purchase/match.ndjson"
        )));
    }

    #[track_caller]
    pub fn should_restore_purchase_step(&mut self, label: &str, evidence: &[&str]) {
        let (kind, status) = self.message();
        assert_eq!(kind, "capture_status");
        let step = status["workflow_progress"]["steps"]
            .as_array()
            .unwrap()
            .last()
            .unwrap();
        assert_eq!(step["label"], label);
        assert_eq!(step["evidence"], serde_json::json!(evidence));
    }

    pub fn publish_purchase_before_final_selection(&mut self) {
        self.replay = purchase_observations(include_str!("../fixtures/purchase/match.ndjson"));
        for event in &self.replay[..5] {
            self.publisher.publish(event.clone());
        }
    }

    pub fn prepare_renamed_purchase(&mut self, title: &str) {
        self.replay = purchase_observations(
            &include_str!("../fixtures/purchase/match.ndjson")
                .replace("Carry Observation Requests", title),
        );
    }

    #[track_caller]
    pub fn start_recording_at_subscription(&mut self, expected_sequence: u64) {
        let (kind, status) = self.message();
        assert_eq!(kind, "capture_status");
        let mut context = status["replay_context"].clone();
        assert_eq!(context["kind"], "purchase_replay_context");
        assert_eq!(context["sequence"], expected_sequence);
        assert_eq!(status["purchase_mode"], true);
        context["profiles"] = status["replay_profiles"].clone();
        self.recording_context = Some(context);
    }

    pub fn publish_remaining_purchase(&mut self) {
        for event in &self.replay[self.recording_context.as_ref().unwrap()["sequence"]
            .as_u64()
            .unwrap() as usize..]
        {
            self.publisher.publish(event.clone());
        }
    }

    #[track_caller]
    pub fn should_replay_recorded_selection_with_live_evidence(&mut self) {
        let context = self.recording_context.take().unwrap();
        let start = context["sequence"].as_u64().unwrap() as usize;
        let mut recording = format!("{context}\n");
        let mut payload = serde_json::Value::Null;
        for index in start..self.replay.len() {
            let (kind, next) = self.message();
            assert_eq!(kind, "purchase_observation");
            assert_eq!(
                next["observation"],
                serde_json::to_value(&self.replay[index]).unwrap()
            );
            recording.push_str(&format!("{}\n", next["observation"]));
            payload = next;
        }
        assert_eq!(payload["diagnostic"]["status"], "triggered");
        let mut decisions = Vec::new();
        replay::run([], recording.as_bytes(), &mut decisions).unwrap();
        let decision: serde_json::Value = serde_json::from_slice(&decisions).unwrap();
        assert_eq!(decision["request_id"], "P-104");
        assert_eq!(decision["filename"], "P-104.txt");
        assert_eq!(
            decision["evidence_event_ids"],
            payload["diagnostic"]["evidence_event_ids"]
        );
        assert_eq!(
            decision["evidence_event_ids"],
            serde_json::json!(["purchase-match:3", "purchase-match:6"])
        );
    }

    pub fn publish_purchase_with_numbers_title(&mut self, title: &str) {
        let events = include_str!("../fixtures/purchase/match.ndjson")
            .replace("Carry Observation Requests", title);
        self.publish_replay(purchase_observations(&events));
    }

    pub fn publish_mismatching_purchase_with_repeated_reason(&mut self) {
        let mut events =
            purchase_observations(include_str!("../fixtures/purchase/mismatch.ndjson"));
        let mut repeated = events.last().unwrap().clone();
        repeated.sequence += 1;
        repeated.event_id = format!("{}:{}", repeated.session_id, repeated.sequence);
        repeated.observed_at_ms += 100;
        repeated.captured_at_ms += 100;
        let Change::SelectionChanged { selection, .. } = &mut repeated.change else {
            panic!("expected the last fixture observation to select a Finder file");
        };
        *selection = Selection::Selected("P-106.txt".into());
        events.push(repeated);
        self.publish_replay(events);
    }

    fn publish_replay(&mut self, events: Vec<Observation>) {
        for event in &events {
            self.publisher.publish(event.clone());
        }
        self.replay = events;
    }

    #[track_caller]
    pub fn should_report_purchase_capture_running(&mut self) {
        let (kind, status) = self.message();
        assert_eq!(kind, "capture_status");
        assert_eq!(status["state"], "running");
        assert_eq!(status["purchase_mode"], true);
        self.purchase_mode = true;
    }

    #[track_caller]
    pub fn should_report_only_purchase_diagnostics(
        &mut self,
        annotated: &[(u64, &str, Option<&str>, &[&str])],
    ) {
        for event in self.replay.clone() {
            let (kind, payload) = self.message();
            if let Some((_, status, reason, evidence)) =
                annotated.iter().find(|row| row.0 == event.sequence)
            {
                let mut diagnostic =
                    serde_json::json!({"status": status, "evidence_event_ids": evidence});
                if let Some(reason) = reason {
                    diagnostic["reason"] = serde_json::json!(reason);
                }
                assert_eq!(kind, "purchase_observation");
                assert_eq!(
                    payload["observation"],
                    serde_json::to_value(&event).unwrap()
                );
                assert_eq!(payload["diagnostic"], diagnostic);
                assert_eq!(payload["replay_context"]["sequence"], event.sequence);
            } else if self.purchase_mode {
                assert_eq!(kind, "purchase_observation");
                assert_eq!(
                    payload["observation"],
                    serde_json::to_value(&event).unwrap()
                );
                assert_eq!(payload.get("diagnostic"), Some(&serde_json::Value::Null));
                assert_eq!(payload["replay_context"]["sequence"], event.sequence);
            } else {
                assert_eq!(kind, "observation");
                assert_eq!(payload, serde_json::to_value(event).unwrap());
            }
        }
    }

    pub fn disconnect(&mut self) {
        self.stream = None;
    }

    pub fn reconnect(&mut self) {
        self.disconnect();
        self.connect();
    }

    pub fn fail_capture(&mut self, reason: &str) {
        self.publisher.capture_failed(reason.into());
    }

    #[track_caller]
    pub fn should_report_capture_running(&mut self) {
        let (kind, payload) = self.message();
        assert_eq!(kind, "capture_status");
        assert_eq!(payload["state"], "running");
    }

    #[track_caller]
    pub fn should_report_capture_failure(&mut self, reason: &str) {
        let (kind, payload) = self.message();
        assert_eq!(kind, "capture_status");
        if payload["state"] == "running" {
            let (kind, payload) = self.message();
            assert_eq!(kind, "capture_status");
            assert_eq!(payload["state"], "failed");
            assert_eq!(payload["reason"], reason);
        } else {
            assert_eq!(payload["state"], "failed");
            assert_eq!(payload["reason"], reason);
        }
    }
}

fn purchase_observations(ndjson: &str) -> Vec<Observation> {
    ndjson
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
