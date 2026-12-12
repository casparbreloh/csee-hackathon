pub mod support;

use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use carry_agent::{
    Applied, Decision, ExportError, Langfuse, Matcher, OfferExit, Outcome, PurchaseDesk, Request,
    Routine, Trace,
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
        "R1",
        "R2",
        "Orders",
        "Seat",
        "Lobby",
        "Lane",
        "Glass",
        "Review",
        "Grid",
        "Files",
        "Notes",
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

async fn exported(trace: &Trace) -> (Vec<Value>, Value) {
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
    let mut body = rx.try_recv().unwrap();
    let scores = rx.try_recv().unwrap_or(Value::Null);
    assert!(rx.try_recv().is_err());
    assert_redacted(&body);
    assert_redacted(&scores);
    let spans = body["resourceSpans"][0]["scopeSpans"][0]["spans"].take();
    (serde_json::from_value(spans).unwrap(), scores)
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
    let reply = support::response(json!({"kind":"offer","source_id":"P-103"}));
    let http = RecordingHttpClient::new(reply.to_string());
    let client = OpenAIConfig::new("test").connect(http.clone());
    let (result, trace) = Trace::decide(&client, "test-model", &support::context()).await;
    let Ok(Decision::Offer(offer)) = result else {
        panic!("expected an offer");
    };
    if let [desk] = &mut desks[..] {
        let result = offer.accept(desk);
        assert_eq!(
            vec![result.map_or_else(Applied::Failed, Applied::Outcome)],
            expected
        );
    } else {
        let mut targets: Vec<_> = desks
            .iter_mut()
            .map(|d| d as &mut dyn PurchaseDesk<Error = _>)
            .collect();
        assert_eq!(offer.accept_each(&mut targets), expected);
    }

    assert_eq!(http.requests().len(), 1);
    assert_eq!(desks.map(|d| (d.moves, d.reads)), calls);
    let (spans, scores) = exported(&trace).await;
    let scores = scores.as_array().unwrap();
    assert_accepted(scores, outcome);
    assert_eq!(spans.len(), 3);
    let tool = &spans[2];
    assert_eq!(tool["name"], "move-and-verify");
    assert_eq!(tool["parentSpanId"], spans[0]["spanId"]);
    for span in [&spans[0], tool] {
        assert_eq!(attribute(span, "output").unwrap()["outcome"], outcome);
    }
    assert_timings(tool, &calls);
}

fn assert_timings(tool: &Value, expected: &[(usize, usize)]) {
    let effects = attribute(tool, "metadata.effects").expect("missing per-effect timings");
    let effects = effects.as_array().unwrap();
    assert_eq!(effects.len(), expected.len());
    let mut total_ms = 0.;
    for name in ["move_if_current", "read_request"] {
        let mut calls = 0;
        let mut elapsed = 0.;
        for (effect, &(moves, reads)) in effects.iter().zip(expected) {
            let count = if name == "move_if_current" {
                moves
            } else {
                reads
            };
            assert_eq!(effect[format!("{name}_calls")], count);
            let ms = effect
                .get(format!("{name}_ms"))
                .map(|v| v.as_f64().unwrap());
            assert_eq!(ms.is_some(), count > 0);
            assert!(ms.unwrap_or_default() >= count as f64);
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
async fn failed_moves_count_once_and_skipped_desks_have_no_timings() {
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

fn local_offer() -> (carry_agent::Offer, Trace) {
    let request = |id: &str, queue: &str| Request {
        id: id.into(),
        queue: queue.into(),
    };
    let (decision, trace) = Trace::route_exact(
        &request("P-104", "Intake"),
        "Private",
        &[("Private", request("P-103", "Vendor review"))],
        &["Other", "Vendor review"],
    );
    let Decision::Offer(offer) = decision else {
        panic!()
    };
    (offer, trace)
}

async fn local_exit(exit: OfferExit) -> (Value, Value) {
    let (offer, trace) = local_offer();
    offer.end(exit);
    let (spans, scores) = exported(&trace).await;
    assert_eq!(spans.len(), 1);
    let root = &spans[0];
    assert_eq!(root["traceId"], trace.id());
    assert_eq!(root["name"], "carry-route");
    for score in scores.as_array().into_iter().flatten() {
        assert_eq!(score["traceId"], trace.id());
    }
    assert_eq!(
        attribute(root, "input"),
        Some(json!({"demonstrations":1,"recent":1}))
    );
    (attribute(root, "output").unwrap(), scores)
}

#[tokio::test]
async fn explicit_dismissal_counts_as_a_declined_offer() {
    let (output, scores) = local_exit(OfferExit::Dismissed).await;
    assert_eq!(
        output,
        json!({"kind":"offer","destination_index":1,"dismissed":true})
    );
    assert_eq!(scores.as_array().unwrap().len(), 1);
    assert_eq!(scores[0]["name"], "accepted");
    assert_eq!(scores[0]["value"], 0.);
}

fn assert_accepted(scores: &[Value], outcome: &str) {
    for (name, value) in [
        ("accepted", true),
        ("verified_completion", outcome == "verified"),
        ("context_changed", outcome == "context_changed"),
    ] {
        let score = scores.iter().find(|s| s["name"] == name).unwrap();
        assert_eq!(score["value"], f64::from(value), "{name}");
    }
}

#[tokio::test]
async fn tab_recheck_distinguishes_changed_context_from_a_read_error_without_a_tool() {
    for (exit, outcome) in [
        (OfferExit::ContextChanged, "context_changed"),
        (OfferExit::RefreshError, "refresh_error"),
    ] {
        let (output, scores) = local_exit(exit).await;
        assert_eq!(
            output,
            json!({"kind":"offer","destination_index":1,"outcome":outcome})
        );
        let scores = scores.as_array().unwrap();
        assert_eq!(scores.len(), 3);
        assert_accepted(scores, outcome);
    }
}

#[tokio::test]
async fn timeout_is_visible_without_an_acceptance_score() {
    let (output, scores) = local_exit(OfferExit::TimedOut).await;
    assert_eq!(
        output,
        json!({"kind":"offer","destination_index":1,"timed_out":true})
    );
    assert!(scores.is_null());
}

fn routine(category: &str) -> Routine {
    let mut input: Value =
        serde_json::from_str(include_str!("fixtures/routine-preview.json")).unwrap();
    input["current"]["facts"]["Type"] = json!(category);
    serde_json::from_value(input).unwrap()
}

fn typed_offer() -> Value {
    json!({"kind":"offer","preview_kinds":["cells","text","file"],"preview_count":3})
}

#[tokio::test]
async fn local_preview_reports_only_kinds_without_a_generation() {
    let routine = routine("Glass");
    let (result, trace) = Trace::decide_routine(Matcher::Identity, &routine).await;
    assert!(result.unwrap().is_some());
    assert!(!trace.model_called());
    assert!(trace.latency_ms().is_none());
    assert!(trace.decision_ms() >= 0.);
    let (spans, scores) = exported(&trace).await;
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0]["name"], "carry-routine");
    assert_eq!(attribute(&spans[0], "output"), Some(typed_offer()));
    assert!(scores.is_null());
}

#[tokio::test]
async fn semantic_preview_records_one_generation_and_retains_usage_without_scoring_acceptance() {
    let routine = routine("Private purchase");
    let mut reply = support::completion(json!({"selection":1}));
    reply["usage"] = json!({"input_tokens":31,"output_tokens":4,"total_tokens":35});
    let http = RecordingHttpClient::new(reply.to_string());
    let client = OpenAIConfig::new("Private key").connect(http.clone());
    let (result, trace) = Trace::decide_routine(
        Matcher::Description {
            client: &client,
            model: "test-model",
            identity: &[],
        },
        &routine,
    )
    .await;
    assert_eq!(result.unwrap().unwrap().source_id(), "R1");
    assert!(trace.model_called());
    assert_eq!(http.requests().len(), 1);
    let (spans, scores) = exported(&trace).await;
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[1]["name"], "match-example");
    assert!(
        spans[1]["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["key"] == "langfuse.observation.model.name"
                && a["value"]["stringValue"] == "test-model")
    );
    assert_eq!(spans[1]["parentSpanId"], spans[0]["spanId"]);
    assert_eq!(
        attribute(&spans[1], "input"),
        Some(json!({"demonstrations":1}))
    );
    assert_eq!(
        attribute(&spans[1], "usage_details"),
        Some(json!({"input":31,"output":4}))
    );
    assert_eq!(attribute(&spans[1], "output"), Some(typed_offer()));
    assert_eq!(attribute(&spans[0], "output"), Some(typed_offer()));
    assert_eq!(scores.as_array().unwrap().len(), 1);
    assert!(
        scores
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "latency_ms")
    );
}

#[tokio::test]
async fn silence_and_errors_never_report_unoffered_targets() {
    let mut refusal = support::completion(Value::Null);
    refusal["output"][0]["content"] = json!([{"type":"refusal","refusal":r#"{"selection":1}"#}]);
    for (category, reply, expected, calls) in [
        ("", support::completion(json!({})), "wait", 0),
        (
            "Private purchase",
            support::completion(json!({"selection":0})),
            "wait",
            1,
        ),
        (
            "Private purchase",
            support::completion(json!({"Private error":1})),
            "error",
            1,
        ),
        ("Private purchase", refusal, "error", 1),
    ] {
        let routine = routine(category);
        let http = RecordingHttpClient::new(reply.to_string());
        let client = OpenAIConfig::new("Private key").connect(http.clone());
        let (result, trace) = Trace::decide_routine(
            Matcher::Description {
                client: &client,
                model: "test-model",
                identity: &[],
            },
            &routine,
        )
        .await;
        assert_eq!(result.is_err(), expected == "error");
        assert!(result.ok().flatten().is_none());
        assert_eq!(http.requests().len(), calls);
        assert_eq!(trace.model_called(), calls == 1);
        let (spans, scores) = exported(&trace).await;
        assert_eq!(spans.len(), 1 + calls);
        let timed = expected != "error" && calls == 1;
        assert_eq!(trace.latency_ms().is_some(), timed);
        assert_eq!(scores[0]["name"] == "latency_ms", timed);
        assert_eq!(scores.is_null(), !timed);
        for span in &spans {
            assert_eq!(
                span["attributes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|a| a["key"] == "langfuse.observation.level"
                        && a["value"]["stringValue"] == "ERROR"),
                expected == "error"
            );
            assert_eq!(
                attribute(span, "output"),
                Some(json!({"kind":expected,"preview_kinds":[],"preview_count":0}))
            );
        }
    }
}

#[tokio::test]
async fn additional_scores_cannot_override_trace_measurements() {
    let routine = routine("Clay");
    let (result, trace) = Trace::decide_routine(Matcher::Identity, &routine).await;
    assert!(result.unwrap().is_none());
    let (tx, rx) = mpsc::channel();
    let client =
        collector(Router::new().fallback(move || async move { tx.send(()).unwrap() })).await;
    for name in [
        "accepted",
        "verified_completion",
        "context_changed",
        "latency_ms",
    ] {
        let scores = [("decision_correct", 1.), (name, 1.)];
        assert!(
            matches!(
                client.export(&trace, None, &scores).await,
                Err(ExportError::ReservedScore)
            ),
            "{name}"
        );
        assert!(rx.try_recv().is_err());
    }
}

#[tokio::test]
async fn generation_counts_only_the_examples_in_the_request() {
    let mut input: Value =
        serde_json::from_str(include_str!("fixtures/routine-preview.json")).unwrap();
    input["current"]["facts"] = json!({"Type":"Verre", "Code":"x"});
    input["examples"][0]["facts"]["Code"] = json!("x");
    let mut other = input["examples"][0].clone();
    other["item"] = json!("R3");
    other["facts"]["Code"] = json!("X");
    other["changes"][0]["target"]["row"] = json!("R3");
    other["changes"][2]["target"]["name"] = json!("R3.pdf");
    input["examples"].as_array_mut().unwrap().push(other);
    let routine = serde_json::from_value(input).unwrap();
    for answer in [json!({"selection":1}), json!({})] {
        let http = RecordingHttpClient::new(support::completion(answer.clone()).to_string());
        let client = OpenAIConfig::new("test").connect(http.clone());
        let matcher = Matcher::Description {
            client: &client,
            model: "test-model",
            identity: &["Code"],
        };
        let (result, trace) = Trace::decide_routine(matcher, &routine).await;
        assert_eq!(result.is_err(), answer.get("selection").is_none());
        let requests = http.requests();
        assert_eq!(requests.len(), 1);
        let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
        let data: Value =
            serde_json::from_str(body["input"][0]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(data["examples"], json!([{"facts":{"Type":"Glass"}}]));
        let (spans, _) = exported(&trace).await;
        assert_eq!(
            attribute(&spans[0], "input"),
            Some(json!({"demonstrations":2}))
        );
        assert_eq!(
            attribute(&spans[1], "input"),
            Some(json!({"demonstrations":1}))
        );
    }
}

#[tokio::test]
async fn identical_routes_keep_separate_feedback_when_resolved_in_reverse() {
    let (first, declined) = local_offer();
    let (second, accepted) = local_offer();
    let mut desk = Desk {
        behaviour: Behaviour::Works,
        moves: 0,
        reads: 0,
    };
    assert_eq!(second.accept(&mut desk), Ok(Outcome::Verified));
    let (spans, scores) = exported(&declined).await;
    assert_eq!(spans.len(), 1);
    assert!(scores.is_null());
    first.end(OfferExit::Dismissed);
    let (spans, scores) = exported(&accepted).await;
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[1]["traceId"], accepted.id());
    assert_accepted(scores.as_array().unwrap(), "verified");
    let (spans, scores) = exported(&declined).await;
    assert_eq!(spans.len(), 1);
    assert_eq!(attribute(&spans[0], "output").unwrap()["dismissed"], true);
    assert_eq!(scores[0]["traceId"], declined.id());
    assert_eq!(scores[0]["value"], 0.);
    assert_eq!((desk.moves, desk.reads), (1, 1));
}

#[tokio::test]
async fn export_takes_one_snapshot_for_spans_and_scores() {
    let (offer, trace) = local_offer();
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(offer)));
    let (tx, rx) = mpsc::channel();
    let router = Router::new()
        .route(
            "/api/public/otel/v1/traces",
            post(move |Json(body): Json<Value>| async move {
                let root = &body["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
                assert!(
                    attribute(root, "output")
                        .unwrap()
                        .get("dismissed")
                        .is_none()
                );
                slot.lock()
                    .unwrap()
                    .take()
                    .unwrap()
                    .end(OfferExit::Dismissed);
                Json(json!({}))
            }),
        )
        .route(
            "/api/public/scores",
            post(move || async move { tx.send(()).unwrap() }),
        );
    collector(router)
        .await
        .export(&trace, None, &[])
        .await
        .unwrap();
    assert!(rx.try_recv().is_err());
    let (spans, scores) = exported(&trace).await;
    assert_eq!(attribute(&spans[0], "output").unwrap()["dismissed"], true);
    assert_eq!(scores[0]["value"], 0.);
}

#[tokio::test]
async fn provider_failure_keeps_the_status_and_discards_the_response() {
    let http = RecordingHttpClient::with_error(
        StatusCode::TOO_MANY_REQUESTS,
        json!({"error":{"message":"Private request detail"}}).to_string(),
    );
    let client = OpenAIConfig::new("test").connect(http.clone());
    let (result, trace) = Trace::decide(&client, "test-model", &support::context()).await;
    let error = result.unwrap_err();
    assert_eq!(http.requests().len(), 1);
    assert!(trace.model_called());
    assert_eq!(trace.latency_ms(), None);
    assert!(!format!("{error} {error:?}").contains("Private"));
    assert!(std::error::Error::source(&error).is_none());
    assert!(error.to_string().contains("429"));
    let (spans, scores) = exported(&trace).await;
    assert_eq!(spans.len(), 2);
    assert!(scores.is_null());
    for span in spans {
        assert_eq!(attribute(&span, "output").unwrap()["kind"], "error");
        assert!(!span.to_string().contains("Private"));
    }
}

struct Note(bool);

impl carry_agent::Adapter for Note {
    type Error = String;

    fn current(&mut self, _: &carry_agent::Change) -> Result<bool, String> {
        Ok(!self.0)
    }

    fn apply(&mut self, _: &carry_agent::Change) -> Result<bool, String> {
        self.0 = true;
        Ok(true)
    }

    fn holds(&mut self, _: &carry_agent::Change) -> Result<bool, String> {
        Ok(self.0)
    }
}

#[tokio::test]
async fn a_scenario_offer_records_its_accepted_changes_without_a_model() {
    let change = carry_agent::Change {
        app: "TextEdit".into(),
        summary: "Draft the INV-2041 reminder".into(),
        target: carry_agent::Target::Text {
            fields: vec![carry_agent::Field {
                label: "Body".into(),
                value: "Hi Dana".into(),
                before: Some(String::new()),
                guessed: false,
            }],
        },
    };
    let mut note = Note(false);
    let (trace, approval) = Trace::scenario(std::slice::from_ref(&change));
    let applied = approval.accept_changes(&mut [(
        &change,
        &mut note as &mut dyn carry_agent::Adapter<Error = _>,
    )]);

    assert_eq!(applied, [Applied::Outcome(Outcome::Verified)]);
    assert!(!trace.model_called());
    let (tx, rx) = mpsc::channel();
    let capture = post(move |Json(body): Json<Value>| async move { tx.send(body).unwrap() });
    let router = Router::new()
        .route("/api/public/otel/v1/traces", capture.clone())
        .route("/api/public/scores", capture);
    collector(router)
        .await
        .export(&trace, None, &[])
        .await
        .unwrap();
    let body = rx.try_recv().unwrap();
    let scores = rx.try_recv().unwrap();
    let root = &body["resourceSpans"][0]["scopeSpans"][0]["spans"][0];
    assert_eq!(attribute(root, "output").unwrap()["outcome"], "verified");
    let verified = scores
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "verified_completion")
        .unwrap();
    assert_eq!(verified["value"], 1.);
}
