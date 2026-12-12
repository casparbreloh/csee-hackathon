use serde_json::{Value, json};
use std::process::Command;

fn render(events: Value) -> String {
    let dir = tempfile::tempdir().unwrap();
    let tree = dir.path().join("tree.json");
    let script = dir.path().join("script.json");
    std::fs::write(&script, events.to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_carry-desktop"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .args(["--companion", "--tree"])
        .arg(&tree)
        .arg("--script")
        .arg(script)
        .args(["--at", "0.5", "--settle"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let tree: Value = serde_json::from_slice(&std::fs::read(tree).unwrap()).unwrap();
    tree["accessibility"].to_string()
}

#[test]
fn the_companion_opens_without_a_model_or_desktop_session() {
    let tree = render(json!([]));
    assert!(tree.contains("Choose a window"));
    assert!(tree.contains("Carry"));
}

#[test]
fn only_an_explicit_unmodified_tab_accepts_a_preview() {
    let preview = json!({"t":0.04, "type":"tap","key":"example"});
    let first = render(json!([preview]));
    assert!(first.contains("print the first 20"));
    assert!(first.contains("Insert text"));
    assert!(!first.contains("Verified"));
    let accept = render(json!([preview, {"t":0.22,"type":"key","name":"Tab"}]));
    assert!(accept.contains("Verified in Practice"), "{accept}");
    assert!(!accept.contains("Insert text"));
    let navigate = render(json!([preview, {"t":0.22,"type":"key","name":"Tab","shift":true}]));
    assert!(navigate.contains("Insert text"));
    assert!(!navigate.contains("Verified"));
}

#[test]
fn escape_revokes_the_preview_even_if_tab_follows() {
    let tree = render(json!([
        {"t":0.04,"type":"tap","key":"example"},
        {"t":0.22,"type":"key","name":"Escape"},
        {"t":0.35,"type":"key","name":"Tab"}
    ]));
    assert!(tree.contains("Choose a window"));
    assert!(!tree.contains("Insert text"));
    assert!(!tree.contains("Verified"));
}
