#[path = "support/command.rs"]
mod command;

use command::isolated_command;
use std::process::Command;

fn isolated_carry() -> Command {
    isolated_command(env!("CARGO_BIN_EXE_carry"))
}

#[test]
fn ambient_observation_requires_an_explicit_scope_and_rejects_replayed_keys() {
    for args in [
        vec![],
        vec!["--browser", "default"],
        vec!["--browser", "default", "--langfuse"],
        vec!["--browser", "work", "--app", "Studio"],
        vec!["--browser", "work", "--script", "tab"],
        vec!["--app", "Studio"],
        vec!["--match", "Kind"],
        vec!["--memory", "absent", "--forget", "--browser", "work"],
    ] {
        let temp = tempfile::tempdir().unwrap();
        let result = isolated_carry()
            .args(&args)
            .current_dir(temp.path())
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stderr.starts_with(b"carry --browser"));
        assert!(result.stdout.is_empty());
        let files = temp
            .path()
            .read_dir()
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(files.is_empty(), "{args:?} left files behind: {files:?}");
    }
}

#[test]
fn forget_erases_recognized_private_examples_under_new_rules_and_spares_unrelated_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = tempfile::NamedTempFile::new_in(&dir)
        .unwrap()
        .into_temp_path();
    let example = r#"[{"scope":"studio","item":"A","facts":{"kind":"cobalt"},"changes":[{"field":"PINCode","value":"fictional"}]}]"#;
    for (input, erase) in [
        ("unrelated", false),
        (r#"[{"other":true}]"#, false),
        (example, true),
    ] {
        std::fs::write(&path, input).unwrap();
        assert!(carry::memory::Memory::open(&path).is_err());
        let result = isolated_carry()
            .arg("--memory")
            .arg(&path)
            .arg("--forget")
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(if erase { 0 } else { 2 }));
        assert!(!String::from_utf8_lossy(&result.stderr).contains("fictional"));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            if erase { "[]" } else { input }
        );
    }
}

#[test]
fn inference_requires_named_evidence_and_an_explicit_loopback_model() {
    let result = isolated_carry()
        .args(["--browser", "work", "--item", "Ticket", "--infer", "Issue"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("CARRY_MODEL_URL"));
    assert!(result.stdout.is_empty());
}
