#[path = "support/command.rs"]
mod command;

use command::isolated_command;
use serde_json::{Value, json};
use std::process::Output;

const CASES: &str = include_str!("../../../evals/focus.jsonl");

fn run(input: &str, args: &[&str]) -> Output {
    invoke(input, args, &[("LANGFUSE_BASE_URL", "private-setting")])
}

fn invoke(input: &str, args: &[&str], settings: &[(&str, &str)]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private.jsonl");
    std::fs::write(&path, input).unwrap();
    let result = isolated_command(env!("CARGO_BIN_EXE_eval"))
        .envs(settings.iter().copied())
        .current_dir(dir.path())
        .args(args)
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), input);
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    result
}

fn scores(input: &str) -> Value {
    let output = run(input, &[]);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let mut scores: Value = serde_json::from_slice(&output.stdout).unwrap();
    let values = scores.as_object_mut().unwrap();
    let mut ms = |key| values.remove(key).unwrap().as_f64().unwrap();
    let (p50, p95) = (ms("p50_ms"), ms("p95_ms"));
    assert!(0.0 <= p50 && p50 <= p95);
    scores
}

#[test]
fn the_public_pairs_run_locally_even_with_incomplete_langfuse_settings() {
    assert_eq!(
        scores(CASES),
        json!({
            "model_calls":0,"cases": 4, "correct": 4, "errors": 0, "interruptions": 0,
            "useful": {"hits": 2, "total": 2}, "quiet": {"hits": 2, "total": 2}
        })
    );
}

#[test]
fn only_the_ordered_answer_counts_and_labels_do_not_change_decisions() {
    let mut row: Value = serde_json::from_str(CASES.lines().next().unwrap()).unwrap();
    let mut changed = row.clone();
    changed["id"] = json!("private-value");
    changed["expected"][0]["value"] = json!("private-wash");
    row["expected"].as_array_mut().unwrap().reverse();
    let mut silent = row.clone();
    silent["id"] = json!("private-label");
    silent["expected"] = json!([]);
    let mut missed = row.clone();
    missed["id"] = json!("private-history");
    missed["examples"].as_array_mut().unwrap().truncate(1);
    assert_eq!(
        scores(&format!("{row}\n{silent}\n{missed}\n{changed}")),
        json!({
            "model_calls":0,"cases": 4, "correct": 0, "errors": 0, "interruptions": 1,
            "useful": {"hits": 0, "total": 3}, "quiet": {"hits": 0, "total": 1}
        })
    );
}

fn reject(input: &str) {
    let output = run(input, &["--langfuse"]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(output.stderr, b"Invalid evaluation data\n");
}

#[test]
fn invalid_batches_fail_before_output_or_settings_and_never_echo_content() {
    let first = CASES.lines().next().unwrap();
    let second: Value = serde_json::from_str(CASES.lines().nth(1).unwrap()).unwrap();
    reject("");
    reject(&format!("{first}\n{first}"));
    reject(&format!("{first}\n{{\"private\":"));
    for (field, value) in [
        ("future", json!("private")),
        (
            "examples",
            json!([{"item": "private", "facts": {}, "changes": []}]),
        ),
        ("expected", json!([{"field": "private", "value": ""}])),
    ] {
        let mut bad = second.clone();
        bad[field] = value;
        reject(&format!("{first}\n{bad}"));
    }
    let mut unknown = second;
    unknown["examples"][0]["future"] = json!("private");
    reject(&format!("{first}\n{unknown}"));
}

#[test]
fn ambiguous_evidence_and_positional_records_are_not_cases() {
    let first = CASES.lines().next().unwrap();
    let bad = first.replace(r#""Wash":"""#, r#""Wash":"private","Wash":"""#);
    reject(&bad);
    let mut row: Value = serde_json::from_str(first).unwrap();
    row["expected"][0] = json!(["Wash", "Indigo"]);
    reject(&row.to_string());
}

#[test]
fn an_explicit_export_without_settings_cannot_report_success() {
    let output = invoke(CASES, &["--langfuse"], &[]);
    assert!(!output.status.success());
    assert_eq!(output.stderr, b"Invalid Langfuse settings\n");
    assert!(output.stdout.is_empty());
}

#[test]
fn only_the_explicit_flag_enables_export() {
    let output = run(CASES, &["--langfuse"]);
    assert!(!output.status.success());
    assert_eq!(output.stderr, b"Invalid Langfuse settings\n");
    assert!(output.stdout.is_empty());
    for flags in [&["--live"][..], &["--langfuse", "--langfuse"]] {
        let output = run(CASES, flags);
        assert!(!output.status.success());
        assert_eq!(
            output.stderr,
            b"Usage: eval [--infer LABEL] [--trace] [--langfuse] FILE.jsonl\n"
        );
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn the_model_replay_accepts_only_named_context_shared_by_the_whole_batch() {
    let settings = [
        ("CARRY_MODEL_URL", "http://127.0.0.1:1/v1"),
        ("CARRY_MODEL", "demo"),
    ];
    let row = CASES.lines().next().unwrap();
    let result = invoke(row, &["--infer", "Scene"], &settings);
    assert!(result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["correct"], 1);
    assert_eq!(report["model_calls"], 0);
    for label in ["missing", "Stage"] {
        let error = invoke(CASES, &["--infer", label], &settings);
        assert_eq!(error.status.code(), Some(2));
        assert!(error.stdout.is_empty());
    }
}
