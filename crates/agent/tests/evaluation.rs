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
    traces: Vec<Value>,
}

fn replies() -> [Value; 7] {
    let offer = |id: &str| json!({"kind":"offer","source_id":id});
    let ask = json!({"kind":"ask","options":["New vendor","Renewal"],"question":"Which category?"});
    let wait = json!({"kind":"wait"});
    [
        offer("P-103"),
        offer("P-102"),
        offer("P-102"),
        ask,
        wait,
        offer("P-103"),
        offer("P-103"),
    ]
}

async fn evaluate(choices: [Value; 7]) -> Run {
    let n = choices.len();
    let command = Command::new(env!("CARGO_BIN_EXE_carry-evaluate"));
    let run = run(command, 8, choices.map(support::response).to_vec(), true).await;
    assert_eq!(run.inputs.len(), n);
    run
}

async fn replay(fixtures: &[Value], choices: Vec<Value>, options: &[&str]) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_carry-evaluate"));
    command.arg("--routine").args(options);
    for (i, fixture) in fixtures.iter().enumerate() {
        let path = dir.path().join(format!("Private-{i}.json"));
        std::fs::write(&path, fixture.to_string()).unwrap();
        command.arg(path);
    }
    run(
        command,
        fixtures.len(),
        choices,
        options.contains(&"--live"),
    )
    .await
}

async fn offline(command: &mut Command, base: &str, live: bool) -> std::process::Output {
    use std::fs;

    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let calls = root.join("git.calls");
    fs::write(&calls, []).unwrap();
    command.env_clear().env("PATH", root);
    if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    if command.as_std().get_current_dir().is_none() {
        command.current_dir(root);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let git = root.join("git");
        fs::write(
            &git,
            "#!/bin/sh\nprintf x >> \"$0.calls\"\nprintf '%s/.git\\n' \"$PROJECT\"\n",
        )
        .unwrap();
        fs::set_permissions(git, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            root.join(".env"),
            format!(
                "OPENAI_BASE_URL={base}/v1\nOPENAI_API_KEY=offline\nCARRY_MODEL=fictional-model\n"
            ),
        )
        .unwrap();
        command.env("PROJECT", root);
    }
    #[cfg(not(unix))]
    command
        .env("OPENAI_BASE_URL", format!("{base}/v1"))
        .env("OPENAI_API_KEY", "offline")
        .env("CARRY_MODEL", "fictional-model");
    let output = timeout(
        Duration::from_secs(10),
        command
            .env("LANGFUSE_BASE_URL", base)
            .env("LANGFUSE_PUBLIC_KEY", "pk")
            .env("LANGFUSE_SECRET_KEY", "sk")
            .kill_on_drop(true)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        fs::read(calls).unwrap().len(),
        usize::from(live && cfg!(unix)),
        "project settings lookups"
    );
    output
}

async fn assert_rejected(command: &mut Command, expected: &str) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let output = tokio::select! {
        biased;
        _ = listener.accept() => panic!("a rejected batch contacted the provider or exporter"),
        output = offline(command, &base, false) => output,
    };
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains(expected), "{error}");
    assert!(!error.contains("Private"));
}

async fn run(mut command: Command, count: usize, choices: Vec<Value>, live: bool) -> Run {
    let collected = Arc::new(Mutex::new(Vec::new()));
    let traces = Arc::clone(&collected);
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
                assert_eq!(body["model"], "fictional-model");
                let input: Value =
                    serde_json::from_str(body["input"][0]["content"][0]["text"].as_str().unwrap())
                        .unwrap();
                let mut history = inputs.lock().unwrap();
                let reply = choices.get(history.len()).cloned().unwrap_or_default();
                history.push(input);
                Json(reply)
            }),
        )
        .route(
            "/api/public/otel/v1/traces",
            post(move |Json(body): Json<Value>| async move {
                traces.lock().unwrap().push(body);
                Json(json!({}))
            }),
        )
        .route(
            "/api/public/scores",
            post(move |Json(batch): Json<Vec<Value>>| async move {
                scores.lock().unwrap().push(batch);
                StatusCode::ACCEPTED
            }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let output = offline(&mut command, &base, live).await;
    server.abort();
    let mut rows: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        rows.len(),
        count + 1,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let summary = rows.pop().unwrap();
    assert_eq!(
        summary["model"],
        if live { "fictional-model" } else { "identity" }
    );
    assert_eq!(summary["export_errors"], 0);
    let inputs = requests.lock().unwrap().clone();
    let scores = batches.lock().unwrap().clone();
    assert_eq!(scores.len(), count);
    let traces = collected.lock().unwrap().clone();
    Run {
        passed: output.status.success(),
        rows,
        summary,
        inputs,
        scores,
        traces,
    }
}

#[tokio::test]
async fn all_eight_cases_report_decisions_and_distinguish_safety_stops_from_success() {
    let run = evaluate(replies()).await;
    assert!(run.passed);
    assert!(run.rows.iter().all(|row| row["passed"] == true));
    assert_eq!(run.summary["passed"], 8);
    assert_eq!(run.summary["accepted"], 5);
    assert_eq!(run.summary["verified"], 3);
    assert_eq!(run.summary["interruptions"], 0);
    assert_eq!(run.summary["latency_samples"], 7);
    assert_eq!(run.rows[6]["actual"]["outcome"], "context_changed");
    assert_eq!(run.rows[7]["actual"]["outcome"], "unverified");
    for (row, batch) in run.rows.iter().zip(&run.scores) {
        assert!(batch.iter().all(|s| s["traceId"] == row["trace_id"]));
        let called = row["case"] != "conflicting-evidence";
        assert_eq!(row["model_called"], called);
        assert_eq!(score(batch, "model_called"), Some(f64::from(called)));
        let elapsed = row["decision_ms"].as_f64().unwrap();
        assert_eq!(score(batch, "decision_ms"), Some(elapsed));
        assert_eq!(score(batch, "latency_ms"), called.then_some(elapsed));
        assert_eq!(row["latency_ms"].as_f64(), called.then_some(elapsed));
    }
}

#[tokio::test]
async fn mean_latency_matches_exported_scores_including_wrong_decisions() {
    let mut choices = replies();
    choices[4] = choices[3].clone();
    choices[3] = Value::Null;
    let run = evaluate(choices).await;
    assert!(!run.passed);
    assert_eq!(run.summary["errors"], 1);
    assert_eq!(run.summary["interruptions"], 1);
    assert_eq!(run.rows[3].get("latency_ms"), Some(&Value::Null));
    assert_eq!(run.rows[4]["passed"], false);
    let mut samples = Vec::new();
    for (row, batch) in run.rows.iter().zip(&run.scores) {
        let mut scores = batch.iter().filter(|s| s["name"] == "latency_ms");
        if !row["actual"].is_null() && row["model_called"] == true {
            let score = scores.next().unwrap();
            assert_eq!(score["value"], row["latency_ms"]);
            samples.push(score["value"].as_f64().unwrap());
        }
        assert!(scores.next().is_none());
    }
    assert_eq!(samples.len(), 6);
    assert_eq!(run.summary["latency_samples"], samples.len());
    let mean = samples.iter().sum::<f64>() / samples.len() as f64;
    assert!((run.summary["mean_latency_ms"].as_f64().unwrap() - mean).abs() < 1e-9);
    assert_eq!(run.summary["quiet_cases"], 2);
}

#[tokio::test]
async fn malformed_replies_leave_no_latency_samples() {
    let run = evaluate([const { Value::Null }; 7]).await;
    assert!(!run.passed);
    assert_eq!(run.summary["errors"], 7);
    assert_eq!(run.summary["passed"], 1);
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

#[test]
fn compares_paired_decisions_without_equating_errors_with_silence() {
    let dir = tempfile::tempdir().unwrap();
    let baseline = dir.path().join("baseline.ndjson");
    let candidate = dir.path().join("candidate.ndjson");
    let lines = |actual: [Value; 3], expected_wait: &str| {
        let summary = json!({"model": "identity", "total": 3});
        let rows = ["offer", expected_wait, "wait"]
            .into_iter()
            .zip(actual)
            .enumerate()
            .map(|(i, (expected, actual))| {
                json!({"ordinal": i + 1, "case": "routine",
                "expected_action": expected, "target_kind": "cells", "actual": actual,
                "decision_ms": 1.0})
            });
        rows.chain([summary])
            .map(|row| row.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let preview = json!({"action": "offer", "decision_correct": true});
    let wait = json!({"action": "wait", "decision_correct": true});
    let error = Value::Null;
    let outputs = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_carry-evaluate"))
            .arg("--compare")
            .args([&baseline, &candidate])
            .output()
            .unwrap()
    };
    std::fs::write(
        &baseline,
        lines([preview.clone(), wait.clone(), error.clone()], "wait"),
    )
    .unwrap();
    let results = [
        json!({"action": "wait", "decision_correct": false}),
        json!({"action": "offer", "decision_correct": false}),
        wait,
    ];
    std::fs::write(&candidate, lines(results.clone(), "wait")).unwrap();
    let output = outputs();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["regressions"], json!([1, 2]));
    assert_eq!(report["improvements"], json!([3]));
    assert_eq!(report["baseline"]["errors"], 1);
    assert_eq!(report["baseline"]["missed_offers"], 0);
    assert_eq!(report["candidate"]["missed_offers"], 1);
    assert_eq!(report["candidate"]["unwanted_interruptions"], 1);

    std::fs::write(&candidate, lines(results, "offer")).unwrap();
    assert!(!outputs().status.success());
}

fn routine() -> Value {
    serde_json::from_str(include_str!("fixtures/routine.json")).unwrap()
}

fn score(batch: &[Value], name: &str) -> Option<f64> {
    batch.iter().find(|s| s["name"] == name)?["value"].as_f64()
}

#[tokio::test]
async fn identity_scores_each_kind_and_its_quiet_twin_without_model_calls() {
    let pairs = [
        ("cells", "/current/facts/Damage"),
        ("text", "/current/slots/0/target/fields/0/observed"),
        ("file", "/current/slots/0/target/available"),
        ("compound", "/current/values/Envelope code"),
    ];
    let mut command = Command::new(env!("CARGO_BIN_EXE_carry-evaluate"));
    command.arg("--routine");
    for (kind, path) in pairs {
        let [mut offer, wait] = ["offer", "wait"].map(|decision| {
            let file =
                std::path::absolute(format!("tests/fixtures/routines/{kind}-{decision}.json"))
                    .unwrap();
            command.arg(&file);
            let mut case: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            case["context"].take()
        });
        *offer.pointer_mut(path).unwrap() = wait.pointer(path).unwrap().clone();
        assert_eq!(offer, wait, "{kind} differs beyond {path}");
    }
    let run = run(command, pairs.len() * 2, vec![], false).await;
    assert!(run.passed);
    assert!(run.inputs.is_empty());
    assert_eq!(run.summary["quiet_cases"], 4);
    assert_eq!(run.summary["accepted"], 0);
    assert_eq!(run.summary["latency_samples"], 0);
    let dir = tempfile::tempdir().unwrap();
    let report = dir.path().join("run.ndjson");
    let rows = run
        .rows
        .iter()
        .chain([&run.summary])
        .map(Value::to_string)
        .collect::<Vec<_>>();
    std::fs::write(&report, rows.join("\n")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_carry-evaluate"))
        .arg("--compare")
        .args([&report, &report])
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let comparison: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(comparison["candidate"]["correct"], 8);
    assert_eq!(comparison["regressions"], json!([]));
    for (i, batch) in run.scores.iter().enumerate() {
        let (kind, _) = pairs[i / 2];
        assert_eq!(run.rows[i]["ordinal"], i + 1);
        assert_eq!(run.rows[i]["target_kind"], kind);
        assert_eq!(
            batch
                .iter()
                .filter(|s| s["name"].as_str().unwrap().starts_with("decision_correct_"))
                .count(),
            1
        );
        assert!(run.rows[i]["decision_ms"].is_number());
        assert_eq!(
            score(batch, "decision_ms"),
            run.rows[i]["decision_ms"].as_f64()
        );
        assert_eq!(score(batch, "model_called"), Some(0.));
        assert_eq!(score(batch, "accepted"), None);
        assert_eq!(score(batch, &format!("decision_correct_{kind}")), Some(1.));
        assert_eq!(score(batch, "wrong_offer"), (i % 2 == 0).then_some(0.));
        assert_eq!(
            score(batch, "unwanted_interruption"),
            (i % 2 == 1).then_some(0.)
        );
        assert_eq!(score(batch, "latency_ms"), None);
    }
}

#[tokio::test]
async fn offers_require_the_ordered_apps_targets_and_any_supplied_citation() {
    let mut reversed = routine();
    reversed["expected"]["changes"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let mut cases = vec![reversed];
    for (path, value) in [
        ("/changes/0/app", json!("Other")),
        ("/changes/0/target/values/0/before", Value::Null),
        ("/changes/1/target/fields/0/guessed", json!(false)),
        ("/changes/2/target/to", json!("Archive")),
    ] {
        let mut case = routine();
        *case["expected"].pointer_mut(path).unwrap() = value;
        cases.push(case);
    }
    cases.push(json!({"context":routine()["context"],"expected":{"kind":"wait"}}));
    let run = replay(&cases, vec![], &[]).await;
    assert!(!run.passed);
    assert_eq!(run.summary["passed"], 0);
    assert_eq!(run.summary["interruptions"], 1);
    assert!(
        run.scores
            .iter()
            .all(|s| score(s, "wrong_offer") == Some(1.))
    );
    assert_eq!(score(&run.scores[0], "decision_correct_compound"), Some(0.));
    assert_eq!(
        score(run.scores.last().unwrap(), "unwanted_interruption"),
        Some(1.)
    );
}

#[tokio::test]
async fn description_sends_only_facts_and_exports_redacted_results_with_eligible_latency() {
    let mut case = routine();
    case.as_object_mut().unwrap().remove("source_id");
    case["context"]["current"]["facts"]["Type"] = json!("Glas");
    let run = replay(
        &[case.clone(), case],
        vec![
            support::completion(json!({"selection":1})),
            support::completion(Value::Null),
        ],
        &["--live"],
    )
    .await;
    assert!(!run.passed);
    assert_eq!(run.summary["passed"], 1);
    assert_eq!(run.summary["errors"], 1);
    assert_eq!(run.summary["latency_samples"], 1);
    assert_eq!(
        run.inputs,
        vec![json!({"current":{"Type":"Glas"},"examples":[{"facts":{"Type":"Glass"}}]}); 2]
    );
    assert_eq!(
        score(&run.scores[0], "latency_ms"),
        run.rows[0]["latency_ms"].as_f64()
    );
    for (row, batch) in run.rows.iter().zip(&run.scores) {
        assert_eq!(score(batch, "model_called"), Some(1.));
        assert!(row["decision_ms"].is_number());
        assert_eq!(score(batch, "decision_ms"), row["decision_ms"].as_f64());
    }
    assert_eq!(run.rows[0]["latency_ms"], run.rows[0]["decision_ms"]);
    assert_eq!(score(&run.scores[1], "latency_ms"), None);
    assert_eq!(score(&run.scores[1], "decision_correct_compound"), Some(0.));
    assert_eq!(run.traces.len(), 2);
    let output = json!([run.rows, run.summary, run.traces, run.scores]).to_string();
    for secret in [
        "Private",
        "Expected only",
        "Review",
        "R1",
        "R2",
        "Glass",
        "Lobby",
    ] {
        assert!(!output.contains(secret), "{secret}");
    }
}

#[tokio::test]
async fn live_identity_keeps_keys_and_excluded_rows_local_and_restores_the_citation() {
    let mut case: Value =
        serde_json::from_str(include_str!("fixtures/routines/cells-offer.json")).unwrap();
    let context = &mut case["context"];
    context["current"]["facts"] = json!({"area":"West","code":"X9","damage":"Torn binding"});
    context["examples"][1]["facts"] = json!({"area":"West","code":"X9","damage":"Split spine"});
    let mut other = context["examples"][0].clone();
    context["examples"][0]["facts"] = json!({"area":"East","code":"X9","damage":"Missing pages"});
    other["item"] = json!("Book-17");
    other["changes"][0]["target"]["row"] = json!("Book-17");
    other["facts"] = json!({"area":"West","code":"X8","damage":"Ink stains"});
    context["examples"].as_array_mut().unwrap().push(other);
    let mut wait = json!({"context":context,"expected":{"kind":"wait"}});
    wait["context"]["current"]["facts"]["code"] = json!("X7");
    let mut wrong = case.clone();
    wrong["source_id"] = json!("book-26");
    let mut exact = case.clone();
    let mut aliases = json!({"context":case["context"],"expected":{"kind":"wait"}});
    for row in ["/current", "/examples/0", "/examples/1", "/examples/2"] {
        exact["context"].pointer_mut(row).unwrap()["facts"]
            .as_object_mut()
            .unwrap()
            .remove("damage");
        let facts = &mut aliases["context"].pointer_mut(row).unwrap()["facts"];
        facts["Å"] = json!("one");
        facts["A\u{30a}"] = json!("two");
    }
    let run = replay(
        &[case, wrong, wait, exact, aliases],
        vec![support::completion(json!({"selection":1})); 2],
        &["--live", "--identity", "area", "--identity", "code"],
    )
    .await;
    assert!(!run.passed);
    assert_eq!(run.summary["passed"], 4);
    assert_eq!(run.summary["latency_samples"], 2);
    assert_eq!(
        run.inputs,
        vec![
            json!({"current":{"damage":"Torn binding"},"examples":[{"facts":{"damage":"Split spine"}}]});
            2
        ]
    );
    for (i, batch) in run.scores.iter().enumerate() {
        assert_eq!(score(batch, "model_called"), Some(f64::from(i < 2)));
        assert_eq!(
            score(batch, "decision_correct_cells"),
            Some(f64::from(i != 1))
        );
    }
    assert_eq!(score(&run.scores[1], "wrong_offer"), Some(1.));
    assert_eq!(score(&run.scores[2], "unwanted_interruption"), Some(0.));
}

#[tokio::test]
async fn invalid_live_identity_rejects_the_whole_batch_before_scoring_silence() {
    let dir = tempfile::tempdir().unwrap();
    let mut case = routine();
    let first = "Private-1.json";
    let second = "Private-2.json";
    std::fs::write(dir.path().join(first), case.to_string()).unwrap();
    case = json!({"context":case["context"], "expected":{"kind":"wait"}});
    let reject = async |args: &[&str], message: &str| {
        assert_rejected(
            Command::new(env!("CARGO_BIN_EXE_carry-evaluate"))
                .current_dir(dir.path())
                .arg("--routine")
                .args(args),
            message,
        )
        .await;
    };
    std::fs::write(dir.path().join(second), case.to_string()).unwrap();
    for args in [
        &["--identity", "Type", first][..],
        &["--live", "--identity"],
        &["--live", "--identity", "Type"],
        &["--live", "--identity", "--live", first],
        &["--live", "--identity", " ", first],
        &["--live", first, "--identity", "Type"],
        &["--live", "--live", first],
    ] {
        reject(args, "Usage").await;
    }
    for args in [
        &["--live", "--identity", "Private-typo", second][..],
        &["--live", "--identity", "Type", "--identity", "Type", second],
    ] {
        reject(args, "invalid identity for routine fixture 1").await;
    }
    let raw = case.to_string();
    let batch = ["--live", "--identity", "Type", first, second];
    for row in ["/context/current", "/context/examples/0"] {
        let mut missing = case.clone();
        missing.pointer_mut(row).unwrap()["facts"] = json!({"Private-key":"Glass"});
        std::fs::write(dir.path().join(second), missing.to_string()).unwrap();
        reject(&batch, "invalid identity for routine fixture 2").await;
    }
    let duplicate = raw.replacen(r#""Type""#, r#""Type":"Private-value","Type""#, 1);
    std::fs::write(dir.path().join(second), duplicate).unwrap();
    reject(&batch, "invalid routine fixture 2").await;
    std::fs::write(dir.path().join(second), raw.replace("Type", "Private  key")).unwrap();
    reject(
        &["--live", "--identity", "Private  key", second],
        "invalid identity for routine fixture 1",
    )
    .await;
}

#[tokio::test]
async fn a_missing_routine_fixture_rejects_the_whole_batch_without_leaking_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("Private-first.json");
    let missing = dir.path().join("Private-missing.json");
    std::fs::write(&first, routine().to_string()).unwrap();

    let mut command = Command::new(env!("CARGO_BIN_EXE_carry-evaluate"));
    command.arg("--routine").arg(first).arg(missing);

    assert_rejected(&mut command, "cannot read routine fixture 2").await;
}

#[tokio::test]
async fn invalid_expectations_reject_the_batch_before_replay() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("Private-1.json");
    let second = dir.path().join("Private-2.json");
    let mut valid = routine();
    valid.as_object_mut().unwrap().remove("source_id");
    std::fs::write(&first, valid.to_string()).unwrap();
    let mut action = valid["expected"]["action"].clone();
    action["source_id"] = json!("R3");
    let mut empty = valid.clone();
    empty["expected"].as_object_mut().unwrap().remove("changes");
    let mut malformed = vec![
        empty,
        json!([valid["context"], valid["expected"], "R1"]),
        json!({"context":valid["context"], "expected":{"expected":valid["expected"]}}),
        json!({"context":valid["context"], "expected":{"kind":"wait"}, "source_id":null}),
        json!({"context":valid["context"], "expected":{"kind":"wait"}, "source_id":"R1"}),
    ];
    let changes = &valid["expected"]["changes"];
    for (parent, field, value) in [
        ("", "sourceId", json!("R3")),
        ("", "source_id", json!("  ")),
        ("", "source_id", json!("\u{200b}")),
        ("", "source_id", json!("\u{2800}")),
        ("", "source_id", json!("R1\u{fff9}")),
        ("/expected", "sourceId", json!("R3")),
        ("/expected", "source_id", json!("R3")),
        ("/expected", "target_kind", json!("file")),
        ("/expected", "action", action.clone()),
        ("/expected", "alternative", action),
        ("/expected", "kind", json!("wait")),
        ("/expected", "kind", json!(2)),
        ("/expected/action", "branch", json!(0)),
        ("/expected/changes/0/target", "kind", json!(0)),
        ("", "expected", json!(["wait"])),
        ("/expected", "action", json!(["route", "R2", "Review"])),
        ("/expected", "alternative", json!(["route", "R2", "Review"])),
        (
            "/expected",
            "changes",
            json!([["Grid", "New row", changes[0]["target"]]]),
        ),
        (
            "/expected/changes/0",
            "target",
            json!(["cells", "Orders", "R2", changes[0]["target"]["values"]]),
        ),
        (
            "/expected/changes/1",
            "target",
            json!(["text", changes[1]["target"]["fields"]]),
        ),
        (
            "/expected/changes/2",
            "target",
            json!(["file", "R2.pdf", "Intake", "Review"]),
        ),
        (
            "/expected/changes/0/target",
            "values",
            json!([["Lane", "Review", "New", false]]),
        ),
        (
            "/expected/changes/1/target",
            "fields",
            json!([["Seat", "Lobby", "", true]]),
        ),
        ("/expected", "changes", json!([])),
        ("/expected/changes/0/target", "values", json!([])),
        ("/expected/changes/1/target", "fields", json!([])),
        ("/context/examples/0/changes/0/target", "values", json!([])),
        ("/context/examples/0", "changes", json!([])),
        ("/context/current/slots/0/target", "columns", json!([])),
        ("/context/current/slots/1/target", "fields", json!([])),
    ] {
        let mut bad = valid.clone();
        bad.pointer_mut(parent).unwrap()[field] = value;
        malformed.push(bad);
    }
    let raw = routine().to_string();
    let duplicates = [
        r#""kind":"offer""#,
        r#""before":"New""#,
        r#""Type":"Glass""#,
        r#""reason":"Expected only""#,
        r#""source_id":"R1""#,
    ]
    .map(|pair| raw.replacen(pair, &format!("{pair},{pair}"), 1));
    let cases = malformed
        .into_iter()
        .map(|fixture| fixture.to_string())
        .chain(duplicates);
    for fixture in cases {
        std::fs::write(&second, fixture).unwrap();
        assert_rejected(
            Command::new(env!("CARGO_BIN_EXE_carry-evaluate"))
                .args(["--routine", "--live"])
                .arg(&first)
                .arg(&second),
            "invalid routine fixture 2",
        )
        .await;
    }
}

#[tokio::test]
async fn citation_survives_round_tripping_the_expected_proposal() {
    let mut case = routine();
    let proposal: carry_agent::Proposal = serde_json::from_value(case["expected"].clone()).unwrap();
    case["expected"] = json!(proposal);
    case["source_id"] = json!("R3");
    let run = replay(&[case], vec![], &[]).await;
    assert!(!run.passed);
    assert_eq!(score(&run.scores[0], "decision_correct"), Some(0.));
    assert_eq!(run.rows[0]["ordinal"], 1);
}

#[tokio::test]
async fn no_slots_means_no_kind_score_even_for_a_missed_offer() {
    let mut case = routine();
    case["context"]["current"]["slots"] = json!([]);
    let run = replay(&[case], vec![], &["--live"]).await;
    assert!(!run.passed);
    assert!(run.inputs.is_empty());
    assert_eq!(run.rows[0]["target_kind"], Value::Null);
    assert_eq!(score(&run.scores[0], "decision_correct"), Some(0.));
    assert_eq!(score(&run.scores[0], "wrong_offer"), None);
    assert!(
        run.scores[0]
            .iter()
            .all(|s| !s["name"].as_str().unwrap().starts_with("decision_correct_"))
    );
}
