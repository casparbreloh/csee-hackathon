use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use carry_observation::inspector::TraceFeed;
use carry_trace::{
    Cause, Collector, Fact,
    recording::{Recorder, Recording},
};
use http_body_util::BodyExt;
use std::{fs::File, io::BufReader, net::SocketAddr, sync::Arc, time::Duration};
use tower::ServiceExt;

#[tokio::test]
async fn inspector_streams_the_hosts_match_without_starting_capture() {
    let collector = Collector::new(4);
    collector
        .producer()
        .attempt(Cause {
            session_id: "fictional".into(),
            cursor: 9,
            observation_id: "finder-match".into(),
            evidence_event_ids: ["numbers-selection".into(), "finder-match".into()],
        })
        .emit(
            carry_trace::Emitter::Observation,
            Fact::Matched {
                workflow: "numbers-to-finder".into(),
            },
            None,
        );

    let address: SocketAddr = "127.0.0.1:8787".parse().unwrap();
    let router = TraceFeed::Live(collector.subscribe()).router(address);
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
    let mut body = response.into_body();
    let mut received = String::new();
    tokio::time::timeout(Duration::from_secs(2), async {
        while !received.contains("finder-match") {
            let data = body.frame().await.unwrap().unwrap().into_data().unwrap();
            received.push_str(std::str::from_utf8(&data).unwrap());
        }
    })
    .await
    .unwrap();
    assert!(received.contains("event: header"));
    assert!(received.contains("event: trace"));
    assert!(received.contains("numbers-to-finder"));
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
    let address: SocketAddr = "127.0.0.1:8787".parse().unwrap();

    let response = TraceFeed::Saved(Arc::new(saved))
        .router(address)
        .oneshot(
            Request::builder()
                .uri("/api/carry-trace")
                .header("host", address.to_string())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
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
