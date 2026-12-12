#![cfg(target_os = "macos")]

use carry_desktop::shell::launch::Launch;
use std::{fs, path::Path, process::Command};

fn with_invalid_inspector_port() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_carry-desktop"));
    command.env("CARRY_TRACE_INSPECTOR_PORT", "not-a-port");
    command
}

#[test]
fn help_prints_usage_without_starting_carry() {
    let help = with_invalid_inspector_port()
        .arg("--help")
        .output()
        .unwrap();

    assert!(help.status.success());
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.starts_with("Usage: carry-desktop"), "{help}");
    assert!(help.contains("Start all bundled workflows"), "{help}");
}

#[test]
fn no_arguments_start_validating_live_settings_instead_of_printing_help() {
    let start = with_invalid_inspector_port().output().unwrap();

    assert!(
        !start.status.success(),
        "bare launch did not validate the port"
    );
    assert!(start.stdout.is_empty());
    let error = String::from_utf8(start.stderr).unwrap();
    assert!(
        error.contains("CARRY_TRACE_INSPECTOR_PORT must be a port number"),
        "{error}"
    );
}

#[test]
fn live_accepts_a_workflow_config_without_a_shell_flag() {
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("live/inventory-recount.json");

    let start = with_invalid_inspector_port()
        .arg("--live")
        .arg(config)
        .output()
        .unwrap();

    assert!(!start.status.success());
    let error = String::from_utf8(start.stderr).unwrap();
    assert!(
        error.contains("CARRY_TRACE_INSPECTOR_PORT must be a port number"),
        "{error}"
    );
}

#[test]
fn the_default_manifest_enables_all_supported_workflows_and_learning() {
    let root = tempfile::tempdir().unwrap();

    let launch = Launch::load(None, Some(root.path()), None).unwrap();

    assert_eq!(
        launch.config.workflow_ids(),
        [
            "numbers-to-finder",
            "finder-to-numbers",
            "mail-to-numbers",
            "inventory-recount"
        ]
    );
    assert!(launch.config.learns());
    assert_eq!(launch.inspector_port, Some(8787));
}

#[test]
fn each_launch_without_a_root_gets_its_own_empty_directory() {
    let first = Launch::load(None, None, None).unwrap();
    let second = Launch::load(None, None, None).unwrap();
    let distinct = first.file_root != second.file_root;
    let empty = [&first.file_root, &second.file_root]
        .into_iter()
        .all(|root| fs::read_dir(root).unwrap().next().is_none());
    fs::remove_dir(first.file_root).unwrap();
    fs::remove_dir(second.file_root).unwrap();

    assert!(distinct && empty);
}

#[test]
fn custom_launch_uses_only_the_selected_workflows_and_honors_overrides() {
    let root = tempfile::tempdir().unwrap();
    let custom = Path::new(env!("CARGO_MANIFEST_DIR")).join("live/inventory-recount.json");

    let launch = Launch::load(Some(&custom), Some(root.path()), None).unwrap();
    let with_inspector = Launch::load(Some(&custom), Some(root.path()), Some(0)).unwrap();

    assert_eq!(launch.config.workflow_ids(), ["inventory-recount"]);
    assert!(!launch.config.learns());
    assert_eq!(launch.file_root, root.path().canonicalize().unwrap());
    assert_eq!(launch.inspector_port, None);
    assert_eq!(with_inspector.inspector_port, Some(0));
}
