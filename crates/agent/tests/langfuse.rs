pub mod support;

use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use carry_agent::{
    Adapter, Applied, Change, Decision, ExportError, Langfuse, Offer, Outcome, PurchaseDesk,
    Request, Trace,
};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};
use std::{sync::mpsc, time::Duration};
use tokio::net::TcpListener;

async fn collector(router: Router) -> Langfuse {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Langfuse::new(&url, "pk".into(), "sk".into()).unwrap()
}

async fn ask() -> Trace {
    let mut reply = support::response(
        json!({"kind":"ask","options":["New vendor","Renewal"],"question":"Private question?"}),
    );
    reply["usage"] = json!({"input_tokens":42,"output_tokens":5,"total_tokens":47});
    let client = OpenAIConfig::new("test").connect(RecordingHttpClient::new(reply.to_string()));
    let (result, trace) = Trace::decide(&client, "test-model", &support::context()).await;
    assert!(matches!(result, Ok(Decision::Ask(_))));
    trace
}

#[tokio::test]
async fn exports_redacted_nested_spans_and_linked_scores() {
    let trace = ask().await;
    let id = trace.id().to_owned();
    let trace_id = id.clone();
    let router = Router::new()
        .route(
            "/api/public/otel/v1/traces",
            post(
                move |headers: HeaderMap, Json(body): Json<Value>| async move {
                    assert_eq!(headers["authorization"], "Basic cGs6c2s=");
                    assert_eq!(headers["x-langfuse-ingestion-version"], "4");
                    let spans = &body["resourceSpans"][0]["scopeSpans"][0]["spans"];
                    assert_eq!(spans[0]["traceId"], trace_id);
                    assert!(
                        spans[0]["attributes"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|a| a["key"] == "langfuse.environment"
                                && a["value"]["stringValue"] == "evaluation")
                    );
                    assert_eq!(spans[1]["traceId"], trace_id);
                    assert_eq!(spans[1]["parentSpanId"], spans[0]["spanId"]);
                    assert_redacted(&body);
                    assert_eq!(
                        attribute(&spans[1], "usage_details"),
                        Some(json!({"input":42,"output":5}))
                    );
                    Json(json!({}))
                },
            ),
        )
        .route(
            "/api/public/scores",
            post(move |Json(scores): Json<Vec<Value>>| async move {
                assert_eq!(scores.len(), 2);
                assert!(
                    scores
                        .iter()
                        .all(|s| s["traceId"] == id && s["environment"] == "evaluation")
                );
                assert!(scores.iter().any(|s| s["name"] == "latency_ms"));
                assert!(
                    scores
                        .iter()
                        .any(|s| s["name"] == "decision_correct" && s["value"] == 1.)
                );
                StatusCode::ACCEPTED
            }),
        );
    collector(router)
        .await
        .export(
            &trace,
            Some("missing-category"),
            &[("decision_correct", 1.)],
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn partial_writes_fail_without_retry() {
    let trace = ask().await;
    let router = Router::new().route(
        "/api/public/otel/v1/traces",
        post(|| async { Json(json!({"partialSuccess":{"rejectedSpans":"1"}})) }),
    );
    assert!(matches!(
        collector(router).await.export(&trace, None, &[]).await,
        Err(ExportError::Rejected("otel/v1/traces", StatusCode::OK))
    ));
    let router = Router::new()
        .route(
            "/api/public/otel/v1/traces",
            post(|| async { StatusCode::OK }),
        )
        .route(
            "/api/public/scores",
            post(|| async { StatusCode::MULTI_STATUS }),
        );
    assert!(matches!(
        collector(router).await.export(&trace, None, &[]).await,
        Err(ExportError::Rejected("scores", StatusCode::MULTI_STATUS))
    ));
}

#[derive(Clone, Copy)]
enum Behaviour {
    Works,
    Reversed,
    ReadError,
    MoveError,
    Changed,
}

struct Desk {
    behaviour: Behaviour,
    moves: usize,
    reads: usize,
}

impl PurchaseDesk for Desk {
    type Error = &'static str;

    fn move_if_current(&mut self, _: &Request, _: &str) -> Result<bool, Self::Error> {
        self.moves += 1;
        std::thread::sleep(Duration::from_millis(1));
        match self.behaviour {
            Behaviour::MoveError => Err("Private move"),
            Behaviour::Changed => Ok(false),
            _ => Ok(true),
        }
    }

    fn read_request(&mut self, id: &str) -> Result<Option<Request>, Self::Error> {
        self.reads += 1;
        std::thread::sleep(Duration::from_millis(1));
        let queue = match self.behaviour {
            Behaviour::ReadError => return Err("Private read"),
            Behaviour::Reversed if self.reads == 2 => "Intake",
            _ => "Vendor review",
        };
        Ok(Some(Request {
            id: id.into(),
            queue: queue.into(),
        }))
    }
}

fn assert_redacted(body: &Value) {
    let text = body.to_string();
    for private in [
        "Private",
        "P-104",
        "P-103",
        "Mail",
        "Vendor review",
        "Intake",
    ] {
        assert!(!text.contains(private));
    }
}

fn attribute(span: &Value, key: &str) -> Option<Value> {
    let name = format!("langfuse.observation.{key}");
    let attr = span["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["key"] == name)?;
    Some(serde_json::from_str(attr["value"]["stringValue"].as_str().unwrap()).unwrap())
}

async fn offer_trace() -> (Offer, Trace, RecordingHttpClient) {
    let reply = support::response(json!({"kind":"offer","source_id":"P-103"}));
    let http = RecordingHttpClient::new(reply.to_string());
    let client = OpenAIConfig::new("test").connect(http.clone());
    let (result, trace) = Trace::decide(&client, "test-model", &support::context()).await;
    let Ok(Decision::Offer(offer)) = result else {
        panic!("expected an offer");
    };
    (offer, trace, http)
}

async fn check_execution<const N: usize>(
    behaviours: [Behaviour; N],
    expected: [Applied<&str>; N],
    calls: [(usize, usize); N],
    outcome: &str,
) {
    let mut desks = behaviours.map(|behaviour| Desk {
        behaviour,
        moves: 0,
        reads: 0,
    });
    let (offer, mut trace, http) = offer_trace().await;
    if let [desk] = &mut desks[..] {
        let result = trace.accept(offer, desk);
        assert_eq!(
            vec![result.map_or_else(Applied::Failed, Applied::Outcome)],
            expected
        );
    } else {
        let mut targets: Vec<_> = desks
            .iter_mut()
            .map(|d| d as &mut dyn PurchaseDesk<Error = _>)
            .collect();
        assert_eq!(trace.accept_each(offer, &mut targets), expected);
    }

    assert_eq!(http.requests().len(), 1);
    assert_eq!(desks.map(|d| (d.moves, d.reads)), calls);
    assert_export(
        &trace,
        outcome,
        &calls.map(|(moves, reads)| [1, moves, reads]),
    )
    .await;
}

async fn assert_export(trace: &Trace, outcome: &str, calls: &[[usize; 3]]) {
    let (tx, rx) = mpsc::channel();
    let capture = post(move |Json(body): Json<Value>| async move { tx.send(body).unwrap() });
    let router = Router::new()
        .route("/api/public/otel/v1/traces", capture.clone())
        .route("/api/public/scores", capture);
    collector(router)
        .await
        .export(trace, None, &[])
        .await
        .unwrap();
    let body = rx.try_recv().unwrap();
    let scores = rx.try_recv().unwrap();
    assert_redacted(&body);
    assert_redacted(&scores);
    let scores = scores.as_array().unwrap();
    for (name, value) in [
        ("accepted", true),
        ("verified_completion", outcome == "verified"),
        ("context_changed", outcome == "context_changed"),
    ] {
        let score = scores.iter().find(|s| s["name"] == name).unwrap();
        assert_eq!(score["value"], f64::from(value), "{name}");
    }
    let spans = body["resourceSpans"][0]["scopeSpans"][0]["spans"]
        .as_array()
        .unwrap();
    assert_eq!(spans.len(), 3);
    let tool = &spans[2];
    assert_eq!(tool["name"], "move-and-verify");
    assert_eq!(tool["parentSpanId"], spans[0]["spanId"]);
    for span in [&spans[0], tool] {
        assert_eq!(attribute(span, "output").unwrap()["outcome"], outcome);
    }
    assert_timings(tool, calls);
}

fn assert_timings(tool: &Value, expected: &[[usize; 3]]) {
    let effects = attribute(tool, "metadata.effects").expect("missing per-effect timings");
    let effects = effects.as_array().unwrap();
    assert_eq!(effects.len(), expected.len());
    let mut total_ms = 0.;
    for (index, name) in ["precheck", "move_if_current", "read_request"]
        .into_iter()
        .enumerate()
    {
        let mut calls = 0;
        let mut elapsed = 0.;
        for (effect, counts) in effects.iter().zip(expected) {
            let count = counts[index];
            assert_eq!(effect[format!("{name}_calls")], count, "{name}");
            let ms = effect
                .get(format!("{name}_ms"))
                .map(|v| v.as_f64().unwrap());
            assert_eq!(ms.is_some(), count > 0);
            let minimum = if name == "precheck" { 0. } else { count as f64 };
            assert!(ms.unwrap_or_default() >= minimum);
            calls += count;
            elapsed += ms.unwrap_or_default();
        }
        assert_eq!(
            attribute(tool, &format!("metadata.{name}_calls")),
            Some(json!(calls))
        );
        let total = attribute(tool, &format!("metadata.{name}_ms"));
        assert_eq!(total.is_some(), calls > 0);
        if let Some(total) = total {
            assert!((total.as_f64().unwrap() - elapsed).abs() < 1e-6);
        }
        total_ms += elapsed;
    }
    let nanos = |key: &str| tool[key].as_str().unwrap().parse::<u64>().unwrap();
    let duration = nanos("endTimeUnixNano") - nanos("startTimeUnixNano");
    assert!((total_ms * 1e6).round() <= duration as f64);
}

struct Precheck(Option<Result<bool, &'static str>>);

impl Adapter for Precheck {
    type Error = &'static str;

    fn current(&mut self, _: &Change) -> Result<bool, Self::Error> {
        self.0.take().expect("unexpected precheck")
    }

    fn apply(&mut self, _: &Change) -> Result<bool, Self::Error> {
        panic!("blocked changes must not be written")
    }

    fn holds(&mut self, _: &Change) -> Result<bool, Self::Error> {
        panic!("blocked changes must not be read back")
    }
}

async fn precheck(
    first: Result<bool, &'static str>,
    second: Option<Result<bool, &'static str>>,
) -> (Trace, Vec<Applied<&'static str>>) {
    let (_, mut trace, _) = offer_trace().await;
    let mut fixture: Value =
        serde_json::from_str(include_str!("fixtures/p104-two-changes.json")).unwrap();
    let [cells, file]: [Change; 2] =
        serde_json::from_value(fixture["expected"]["changes"].take()).unwrap();
    let applied = trace.accept_changes(&mut [
        (&cells, &mut Precheck(Some(first))),
        (&file, &mut Precheck(second)),
    ]);
    (trace, applied)
}

#[tokio::test]
async fn a_stale_later_precheck_reports_context_changed_despite_the_skipped_write() {
    let (trace, applied) = precheck(Ok(true), Some(Ok(false))).await;
    assert_eq!(
        applied,
        [Applied::Skipped, Applied::Outcome(Outcome::ContextChanged)]
    );
    assert_export(&trace, "context_changed", &[[1, 0, 0], [1, 0, 0]]).await;
}

#[tokio::test]
async fn a_failed_precheck_reports_an_error_and_leaves_later_checks_untimed() {
    let (trace, applied) = precheck(Err("Private error"), None).await;
    assert_eq!(
        applied,
        [Applied::Failed("Private error"), Applied::Skipped]
    );
    assert_export(&trace, "move_error", &[[1, 0, 0], [0, 0, 0]]).await;
}

#[tokio::test]
async fn no_effects_cannot_verify_completion() {
    check_execution([], [], [], "no_effects").await;
}

#[tokio::test]
async fn a_reversal_during_a_later_move_invalidates_joint_success() {
    check_execution(
        [Behaviour::Reversed, Behaviour::Works],
        [Outcome::Unverified, Outcome::Verified].map(Applied::Outcome),
        [(1, 2), (1, 1)],
        "unverified",
    )
    .await;
}

#[tokio::test]
async fn a_stopped_route_rechecks_earlier_desks_and_reports_why_it_stopped() {
    let failed = Applied::Failed("Private move");
    let changed = Applied::Outcome(Outcome::ContextChanged);
    let unverified = Applied::Outcome(Outcome::Unverified);
    for (stop, result, reads, outcome) in [
        (Behaviour::MoveError, failed, 0, "move_error"),
        (Behaviour::Changed, changed, 0, "context_changed"),
        (Behaviour::ReadError, unverified, 1, "unverified"),
    ] {
        check_execution(
            [Behaviour::Reversed, stop, Behaviour::Works],
            [
                Applied::Outcome(Outcome::Unverified),
                result,
                Applied::Skipped,
            ],
            [(1, 2), (1, reads), (0, 0)],
            outcome,
        )
        .await;
    }
}

#[tokio::test]
async fn one_tool_accounts_for_every_read_including_confirmations() {
    check_execution(
        [Behaviour::Works],
        [Applied::Outcome(Outcome::Verified)],
        [(1, 1)],
        "verified",
    )
    .await;
    check_execution(
        [Behaviour::Works; 3],
        [Outcome::Verified; 3].map(Applied::Outcome),
        [(1, 2), (1, 2), (1, 1)],
        "verified",
    )
    .await;
}

#[tokio::test]
async fn a_change_that_cannot_be_confirmed_fails_verification_for_the_whole_offer() {
    check_execution(
        [Behaviour::Works, Behaviour::ReadError],
        [Outcome::Verified, Outcome::Unverified].map(Applied::Outcome),
        [(1, 2), (1, 1)],
        "unverified",
    )
    .await;
}

#[tokio::test]
async fn failed_moves_count_once_and_skipped_desks_have_only_precheck_timings() {
    check_execution(
        [Behaviour::MoveError, Behaviour::Works],
        [Applied::Failed("Private move"), Applied::Skipped],
        [(1, 0), (0, 0)],
        "move_error",
    )
    .await;
    check_execution(
        [Behaviour::Changed],
        [Applied::Outcome(Outcome::ContextChanged)],
        [(1, 0)],
        "context_changed",
    )
    .await;
}

#[test]
fn rejects_insecure_or_ambiguous_endpoints() {
    for base in [
        "http://example.org",
        "https://user@example.org",
        "https://example.org/?token=test",
    ] {
        assert!(matches!(
            Langfuse::new(base, "pk".into(), "sk".into()),
            Err(ExportError::Configuration)
        ));
    }
}
