pub mod support;

use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use carry_agent::{Decision, ExportError, Langfuse, Trace};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};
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
                    let text = body.to_string();
                    for private in [
                        "Private question",
                        "P-104",
                        "Mail",
                        "Vendor review",
                        "Intake",
                    ] {
                        assert!(!text.contains(private));
                    }
                    let attributes = spans[1]["attributes"].as_array().unwrap();
                    let usage = attributes
                        .iter()
                        .find(|a| a["key"] == "langfuse.observation.usage_details")
                        .unwrap();
                    assert_eq!(
                        serde_json::from_str::<Value>(
                            usage["value"]["stringValue"].as_str().unwrap()
                        )
                        .unwrap(),
                        json!({"input":42,"output":5})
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
