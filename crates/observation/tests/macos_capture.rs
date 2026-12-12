#![cfg(target_os = "macos")]

use std::{
    fs,
    process::{Command, Stdio},
};

use carry_observation::{
    capture::{CaptureSession, Change, NativeEvent},
    changes::{ChangeConfig, Changes, Edit},
};

#[test]
fn only_live_fields_supply_values_to_capture_and_learning() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.swift");
    let probe = dir.path().join("probe");
    fs::copy("src/capture/infra/macos.swift", &main).unwrap();
    let compiled = Command::new("xcrun")
        .arg("swiftc")
        .arg(main)
        .args(["tests/fixtures/capture/Workspace.swift", "-o"])
        .arg(&probe)
        .status()
        .unwrap();
    assert!(compiled.success());

    for changes in [true, false] {
        let mut command = Command::new(&probe);
        if changes {
            command.args([
                "--changes",
                r#"{"denied_bundle_ids":["org.example.denied"],"numbers_bundle_ids":["org.example.numbers"],"numbers_document_ids":false}"#,
            ]);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _keep_alive = child.stdin.take().unwrap();
        let output = child.wait_with_output().unwrap();
        let trace = String::from_utf8(output.stderr).unwrap();
        assert!(
            output.status.success() && trace.ends_with("done\n"),
            "{trace}"
        );

        let mut session = CaptureSession::new("probe");
        let mut learning = Changes::new(ChangeConfig::new().deny("org.example.denied"));
        let mut edits = Vec::new();
        let mut seen = Vec::new();
        for line in String::from_utf8(output.stdout).unwrap().lines() {
            let event: NativeEvent = serde_json::from_str(line).unwrap();
            let observation = session.ingest(event, 0).unwrap();
            for change in learning.observe(&observation) {
                let Edit::Field {
                    label,
                    before,
                    after,
                    ..
                } = change.change
                else {
                    panic!("unexpected change");
                };
                edits.push((label.unwrap(), before, after));
            }
            match observation.change {
                Change::ElementFocused {
                    element: Some(element),
                    ..
                } => {
                    assert!(!changes);
                    seen.extend(element.value);
                }
                Change::FieldLeft { value, .. } => assert_eq!(value, None),
                Change::FieldValue { value, .. } => {
                    assert!(changes);
                    seen.extend(value);
                }
                _ => {}
            }
        }
        if changes {
            assert_eq!(
                edits,
                [
                    ("Owner".into(), "".into(), "Morgan".into()),
                    ("Status".into(), "Open".into(), "Reviewed".into()),
                    ("Owner".into(), "".into(), "Casey".into()),
                ]
            );
            assert!(!trace.contains("app-2 AX") && !trace.contains("app-3 AX"));
        }
        assert_eq!(session.context().accessibility_granted, Some(false));
        if !changes {
            assert!(seen.iter().any(|value| value == "visible"));
        }
        assert!(
            !trace.contains("stale read") && !trace.contains("untrusted read"),
            "{trace}"
        );
        let first_cell = trace
            .split_once("focus Cell\n")
            .unwrap()
            .1
            .split_once("focus Editor\n")
            .unwrap()
            .0;
        assert_eq!(first_cell.matches("Cell AXRole").count(), 1);
        for value in ["Morgan", "Reviewed"] {
            assert_eq!(seen.iter().filter(|v| *v == value).count(), 1);
        }
        assert!(!seen.iter().any(|v| v == "hidden" || v == "wrong"));
        for (field, count) in [
            ("Owner", 6),
            ("Status", 2),
            ("Silent", 1),
            ("Reused", 1),
            ("Interrupted", 2),
            ("Draft", 3),
            ("Renamed", 2),
        ] {
            let read = format!("{field} AXValue");
            assert_eq!(
                trace.lines().filter(|line| *line == read).count(),
                count,
                "{trace}"
            );
        }
        for name in [
            "Cell",
            "Editor",
            "Password",
            "Secret",
            "Unknown",
            "Departing",
        ] {
            assert!(!trace.contains(&format!("subscribe {name}")), "{trace}");
            assert!(!trace.contains(&format!("{name} AXValue")), "{trace}");
        }
    }
}
