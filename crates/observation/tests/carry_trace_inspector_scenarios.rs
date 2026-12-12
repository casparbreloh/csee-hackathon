use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use carry_observation::{
    event_workflow::Workflow,
    inspector::{Inspector, TraceFeed},
    live_source::{LiveSource, SourceStatus, WatchConfig},
    request_profiles::RequestProfiles,
};
use carry_trace::{
    Collector,
    recording::{Recorder, Recording},
};
use http_body_util::BodyExt;
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Cursor, Read, Write},
    net::{SocketAddr, TcpStream},
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};
use tower::ServiceExt;

#[tokio::test]
async fn the_observation_inspector_announces_events_mode() {
    let assets = tempfile::tempdir().unwrap();
    let router = Inspector::new().router(address(), assets.path().into(), None);

    should_report_mode(router, serde_json::json!({"mode": "events"})).await;
}

#[tokio::test]
async fn the_desktop_trace_router_serves_the_frontend_in_live_mode() {
    let collector = Collector::new(4);
    let assets = tempfile::tempdir().unwrap();
    fs::write(assets.path().join("index.html"), "Carry Inspector fixture").unwrap();
    let router = TraceFeed::Live {
        trace: collector.subscribe(),
        inspector: Inspector::new(),
    }
    .router(address(), assets.path().into());

    should_report_mode(router.clone(), serde_json::json!({"mode": "live-trace"})).await;
    assert_eq!(
        get(router.clone(), "/api/events").await.status(),
        StatusCode::OK
    );
    let page = get(router, "/").await;
    assert_eq!(page.status(), StatusCode::OK);
    assert_eq!(
        page.into_body().collect().await.unwrap().to_bytes(),
        "Carry Inspector fixture"
    );
}

#[tokio::test]
async fn live_inspector_endpoints_reject_another_host_or_origin() {
    let collector = Collector::new(4);
    let assets = tempfile::tempdir().unwrap();
    let router = TraceFeed::Live {
        trace: collector.subscribe(),
        inspector: Inspector::new(),
    }
    .router(address(), assets.path().into());

    for path in ["/api/inspector-mode", "/api/events", "/api/carry-trace"] {
        for (host, origin) in [
            ("example.invalid:8787", "http://127.0.0.1:8787"),
            ("127.0.0.1:8787", "https://example.invalid"),
        ] {
            let response = router
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(path)
                        .header("host", host)
                        .header("origin", origin)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
        }
    }
}

#[test]
fn saved_trace_cli_serves_the_frontend_and_advertises_only_the_basename() {
    let cli = SavedInspector::start(true);

    cli.should_serve("/", "Carry Inspector fixture");
    cli.should_serve("/assets/fixture.js", "fixture script");
    cli.should_report_mode(serde_json::json!({
        "mode": "saved-trace",
        "filename": "interrupted.ndjson",
    }));
}

#[test]
fn saved_trace_cli_streams_without_built_assets() {
    let cli = SavedInspector::start(false);

    cli.should_return("/", "HTTP/1.1 404");
    cli.should_serve("/api/carry-trace", "event: end");
}

#[tokio::test]
async fn inspector_streams_one_capture_to_both_tabs_with_identical_evidence_ids() {
    let collector = Collector::new(32);
    let inspector = Inspector::new();
    let address = address();
    let assets = tempfile::tempdir().unwrap();
    let router = TraceFeed::Live {
        trace: collector.subscribe(),
        inspector: inspector.clone(),
    }
    .router(address, assets.path().into());
    let observations = get(router.clone(), "/api/events").await;
    assert_eq!(observations.status(), StatusCode::OK);

    let workflow = Workflow::from_json(include_str!("../workflows/numbers-finder.json")).unwrap();
    let publisher = inspector.clone();
    let config = WatchConfig::new(RequestProfiles::default())
        .with_workflow(workflow)
        .with_trace(collector.producer())
        .on_observation(move |event| publisher.publish_captured(event));
    let source = LiveSource::replay_observations(
        config,
        Cursor::new(include_bytes!("fixtures/purchase/live-loop-handoff.ndjson")),
        Duration::ZERO,
    );
    assert_eq!(source.wait(Duration::from_secs(2)), SourceStatus::Finished);
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/carry-trace")
                .header("host", address.to_string())
                .header("origin", "https://example.invalid")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/carry-trace")
                .header("host", address.to_string())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let trace = receive_until(response, "\"kind\":\"matched\"").await;
    let observations = receive_until(observations, "live-loop-handoff:6").await;
    assert!(trace.contains("event: header"));
    assert!(trace.contains("event: trace"));
    assert!(trace.contains("numbers-to-finder"));
    assert!(observations.contains("event: observation"));
    for id in ["live-loop-handoff:3", "live-loop-handoff:6"] {
        assert!(trace.contains(id) && observations.contains(id));
    }
}

async fn receive_until(response: axum::response::Response, marker: &str) -> String {
    let mut body = response.into_body();
    let mut received = String::new();
    tokio::time::timeout(Duration::from_secs(2), async {
        while !received.contains(marker) {
            let data = body.frame().await.unwrap().unwrap().into_data().unwrap();
            received.push_str(std::str::from_utf8(&data).unwrap());
        }
    })
    .await
    .unwrap();
    received
}

#[tokio::test]
async fn inspector_serves_a_saved_prefix_without_calling_it_complete() {
    let collector = Collector::new(4);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("interrupted.ndjson");
    Recorder::start(&path, collector.subscribe())
        .unwrap()
        .abort()
        .unwrap();
    let saved = Recording::read(BufReader::new(File::open(path).unwrap())).unwrap();
    let router = TraceFeed::Saved {
        recording: Arc::new(saved),
        filename: None,
    }
    .router(address(), dir.path().join("dist"));

    should_report_mode(router.clone(), serde_json::json!({"mode": "saved-trace"})).await;
    let response = get(router, "/api/carry-trace").await;
    let body = tokio::time::timeout(Duration::from_secs(2), response.into_body().collect())
        .await
        .unwrap()
        .unwrap()
        .to_bytes();

    let body = std::str::from_utf8(&body).unwrap();
    assert!(body.contains("event: header"));
    assert!(body.contains("event: end"));
    assert!(body.contains("\"complete\":false"));
    assert!(body.contains("\"lossless\":false"));
}

fn address() -> SocketAddr {
    "127.0.0.1:8787".parse().unwrap()
}

async fn should_report_mode(router: axum::Router, expected: serde_json::Value) {
    let response = get(router, "/api/inspector-mode").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        expected
    );
}

async fn get(router: axum::Router, uri: &str) -> axum::response::Response {
    router
        .oneshot(
            Request::builder()
                .uri(uri)
                .header("host", address().to_string())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

struct SavedInspector {
    _dir: tempfile::TempDir,
    child: Child,
    address: Option<SocketAddr>,
}

impl SavedInspector {
    fn start(with_assets: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("interrupted.ndjson");
        let assets = dir.path().join("dist");
        Recorder::start(&path, Collector::new(4).subscribe())
            .unwrap()
            .abort()
            .unwrap();
        if with_assets {
            fs::create_dir_all(assets.join("assets")).unwrap();
            fs::write(assets.join("index.html"), "Carry Inspector fixture").unwrap();
            fs::write(assets.join("assets/fixture.js"), "fixture script").unwrap();
        }
        let child = Command::new(env!("CARGO_BIN_EXE_observation-inspector"))
            .args(["--port", "0", "--assets"])
            .arg(assets)
            .arg("--carry-trace")
            .arg(path)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut inspector = Self {
            _dir: dir,
            child,
            address: None,
        };
        let stdout = inspector.child.stdout.take().unwrap();
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let mut reader = BufReader::new(stdout);
            let result = reader.read_line(&mut line).map(|_| line);
            let _ = send.send((result, reader.into_inner()));
        });
        let (line, stdout) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
        inspector.child.stdout = Some(stdout);
        let line = line.unwrap();
        let (_, url) = line.split_once("http://").expect("inspector startup URL");
        inspector.address = Some(url.split('/').next().unwrap().parse().unwrap());
        inspector
    }

    fn request(&self, path: &str) -> String {
        let address = self.address.unwrap();
        let timeout = Duration::from_secs(2);
        let mut stream = TcpStream::connect_timeout(&address, timeout).unwrap();
        stream.set_read_timeout(Some(timeout)).unwrap();
        stream.set_write_timeout(Some(timeout)).unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[track_caller]
    fn should_return(&self, path: &str, status: &str) {
        let response = self.request(path);
        assert!(response.starts_with(status), "{response}");
    }

    #[track_caller]
    fn should_serve(&self, path: &str, expected: &str) {
        let response = self.request(path);
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        assert!(response.contains(expected), "{response}");
    }

    #[track_caller]
    fn should_report_mode(&self, expected: serde_json::Value) {
        let response = self.request("/api/inspector-mode");
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        let (_, body) = response.split_once("\r\n\r\n").unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(body).unwrap(),
            expected
        );
    }
}

impl Drop for SavedInspector {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
