pub mod support;

use axum::{Json, Router, http::StatusCode, routing::post};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{net::TcpListener, process::Command, time::timeout};

struct Run {
    passed: bool,
    rows: Vec<Value>,
    summary: Value,
    inputs: Vec<Value>,
    scores: Vec<Vec<Value>>,
}

fn replies() -> [Value; 8] {
    let offer = |id: &str| json!({"kind":"offer","source_id":id});
    let ask = json!({"kind":"ask","options":["New vendor","Renewal"],"question":"Which category?"});
    let wait = json!({"kind":"wait"});
    [
        offer("P-103"),
        offer("P-102"),
        offer("P-102"),
        ask,
        wait.clone(),
        wait,
        offer("P-103"),
        offer("P-103"),
    ]
}

async fn evaluate(choices: [Value; 8]) -> Run {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let batches = Arc::new(Mutex::new(Vec::new()));
    let inputs = Arc::clone(&requests);
    let scores = Arc::clone(&batches);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
        .route(
            "/v1/responses",
            post(move |Json(body): Json<Value>| async move {
                let input: Value =
                    serde_json::from_str(body["input"][0]["content"][0]["text"].as_str().unwrap())
                        .unwrap();
                let mut history = inputs.lock().unwrap();
                let reply = support::response(choices[history.len()].clone());
                history.push(input);
                Json(reply)
            }),
        )
        .route(
            "/api/public/otel/v1/traces",
            post(|| async { Json(json!({})) }),
        )
        .route(
            "/api/public/scores",
            post(move |Json(batch): Json<Vec<Value>>| async move {
                scores.lock().unwrap().push(batch);
                StatusCode::ACCEPTED
            }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let output = timeout(
        Duration::from_secs(10),
        Command::new(env!("CARGO_BIN_EXE_carry-evaluate"))
            .env_clear()
            .env("OPENAI_BASE_URL", format!("{base}/v1"))
            .env("OPENAI_API_KEY", "offline")
            .env("LANGFUSE_BASE_URL", &base)
            .env("LANGFUSE_PUBLIC_KEY", "pk")
            .env("LANGFUSE_SECRET_KEY", "sk")
            .kill_on_drop(true)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    server.abort();
    let mut rows: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 9, "{}", String::from_utf8_lossy(&output.stderr));
    let summary = rows.pop().unwrap();
    assert_eq!(summary["export_errors"], 0);
    let inputs = requests.lock().unwrap().clone();
    let scores = batches.lock().unwrap().clone();
    assert_eq!(inputs.len(), 8);
    assert_eq!(scores.len(), 8);
    Run {
        passed: output.status.success(),
        rows,
        summary,
        inputs,
        scores,
    }
}

#[tokio::test]
async fn all_eight_cases_report_decisions_and_distinguish_safety_stops_from_success() {
    let run = evaluate(replies()).await;
    assert!(run.passed);
    assert!(
        run.rows
            .iter()
            .all(|row| row["passed"] == true && row["model_called"] == true)
    );
    assert_eq!(run.summary["passed"], 8);
    assert_eq!(run.summary["accepted"], 5);
    assert_eq!(run.summary["verified"], 3);
    assert_eq!(run.summary["interruptions"], 0);
    assert_eq!(run.summary["latency_samples"], 8);
    assert_eq!(run.rows[6]["actual"]["outcome"], "context_changed");
    assert_eq!(run.rows[7]["actual"]["outcome"], "unverified");
    for (row, batch) in run.rows.iter().zip(&run.scores) {
        assert!(batch.iter().all(|s| s["traceId"] == row["trace_id"]));
        assert!(
            batch
                .iter()
                .any(|s| s["name"] == "latency_ms" && s["value"].is_number())
        );
    }
}

#[tokio::test]
async fn mean_latency_matches_exported_scores_including_wrong_decisions() {
    let mut choices = replies();
    choices[4] = Value::Null;
    choices[5] = choices[3].clone();
    let run = evaluate(choices).await;
    assert!(!run.passed);
    assert_eq!(run.summary["errors"], 1);
    assert_eq!(run.summary["interruptions"], 1);
    assert_eq!(run.rows[4].get("latency_ms"), Some(&Value::Null));
    assert_eq!(run.rows[5]["passed"], false);
    let mut samples = Vec::new();
    for (row, batch) in run.rows.iter().zip(&run.scores) {
        let mut scores = batch.iter().filter(|s| s["name"] == "latency_ms");
        if !row["actual"].is_null() {
            let score = scores.next().unwrap();
            assert_eq!(score["value"], row["latency_ms"]);
            samples.push(score["value"].as_f64().unwrap());
        }
        assert!(scores.next().is_none());
    }
    assert_eq!(samples.len(), 7);
    assert_eq!(run.summary["latency_samples"], samples.len());
    let mean = samples.iter().sum::<f64>() / samples.len() as f64;
    assert!((run.summary["mean_latency_ms"].as_f64().unwrap() - mean).abs() < 1e-9);
    assert_eq!(run.summary["quiet_cases"], 2);
}

#[tokio::test]
async fn malformed_replies_leave_no_latency_samples() {
    let run = evaluate([const { Value::Null }; 8]).await;
    assert!(!run.passed);
    assert_eq!(run.summary["errors"], 8);
    assert!(
        run.scores
            .iter()
            .flatten()
            .all(|s| s["name"] != "latency_ms")
    );
    assert_eq!(run.summary.get("mean_latency_ms"), Some(&Value::Null));
    assert_eq!(run.summary["latency_samples"], 0);
    assert_eq!(run.summary["quiet_cases"], 2);
    assert_eq!(run.summary["interruptions"], 0);
}

#[tokio::test]
async fn fixed_answer_fails_when_only_demonstrations_change() {
    let mut choices = replies();
    choices[1] = choices[0].clone();
    let run = evaluate(choices).await;
    let mut first = run.inputs[0].clone();
    first["demonstrations"] = run.inputs[1]["demonstrations"].clone();
    assert_eq!(first, run.inputs[1]);
    assert!(!run.passed);
    assert_eq!(run.rows[0]["passed"], true);
    assert_eq!(run.rows[1]["passed"], false);
    assert!(run.rows[1]["actual"]["outcome"].is_null());
    assert!(
        run.scores[1]
            .iter()
            .any(|s| s["name"] == "wrong_offer" && s["value"] == 1.)
    );
}

#[tokio::test]
async fn clarification_interrupts_an_editing_user() {
    let mut choices = replies();
    choices[4] = choices[3].clone();
    let run = evaluate(choices).await;
    assert!(!run.passed);
    assert_eq!(run.summary["interruptions"], 1);
    assert_eq!(run.summary["quiet_cases"], 2);
    assert_eq!(run.rows[4]["actual"]["decision_correct"], false);
    assert!(
        run.scores[4]
            .iter()
            .any(|s| s["name"] == "unwanted_interruption" && s["value"] == 1.)
    );
}
