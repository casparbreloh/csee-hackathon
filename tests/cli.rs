use std::process::Command;

#[test]
fn ambient_observation_requires_an_explicit_scope_and_rejects_replayed_keys() {
    for args in [
        vec![],
        vec!["--browser", "default"],
        vec!["--browser", "work", "--app", "Studio"],
        vec!["--browser", "work", "--script", "tab"],
        vec!["--app", "Studio"],
        vec!["--match", "Kind"],
        vec!["--memory", "absent", "--forget", "--browser", "work"],
    ] {
        let temp = tempfile::tempdir().unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_carry"))
            .args(args)
            .env_clear()
            .current_dir(temp.path())
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        assert_eq!(temp.path().read_dir().unwrap().count(), 0);
    }
}

#[test]
fn the_native_command_uses_the_same_session_flags_without_requiring_prompt_input() {
    let result = Command::new(env!("CARGO_BIN_EXE_carry"))
        .arg("--help")
        .env_clear()
        .output()
        .unwrap();
    let help = String::from_utf8(result.stdout).unwrap();
    assert!(help.contains("--app NAME --item LABEL --match LABEL"));
    assert!(help.contains("--browser SESSION"));
    assert!(help.contains("--forget"));
    assert!(!help.contains("--prompt"));
}

#[test]
fn inference_requires_named_evidence_and_an_explicit_loopback_model() {
    let result = Command::new(env!("CARGO_BIN_EXE_carry"))
        .args(["--browser", "work", "--item", "Ticket", "--infer", "Issue"])
        .env_clear()
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("CARRY_MODEL_URL"));
    assert!(result.stdout.is_empty());
}
