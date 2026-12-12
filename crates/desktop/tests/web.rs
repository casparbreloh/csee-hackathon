use std::process::Command;

#[test]
fn activity_requires_one_explicit_non_default_browser_session() {
    for session in [
        "",
        "default",
        "-cdp",
        "host/name",
        "two words",
        &"a".repeat(65),
    ] {
        let response = Command::new(env!("CARGO_BIN_EXE_carry-desktop"))
            .args(["--activity", "--browser", session])
            .env_clear()
            .output()
            .unwrap();
        assert!(!response.status.success());
        assert!(String::from_utf8_lossy(&response.stderr).contains("named Agent Browser session"));
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn the_cli_requires_a_live_session_and_checks_the_transport_origin_before_inference() {
    use std::{fs, os::unix::fs::PermissionsExt};

    let tool = r#"#!/bin/sh
set -eu
[ -z "${OPENAI_API_KEY-}${OPENAI_BASE_URL-}${AGENT_BROWSER_CDP-}${AGENT_BROWSER_AUTO_CONNECT-}" ] || exit 1
case "$*" in
  "--json --session demo session list")
    echo list >> calls
    /bin/cat list
    ;;
  "--json --session demo eval --stdin")
    echo eval >> calls
    [ ! -e request ] || exit 1
    /bin/cat > request
    /bin/cat response
    ;;
  *) exit 1 ;;
esac
"#;
    let active = r#"{"success":true,"data":{"sessions":["demo"]}}"#;
    let missing = r#"{"success":true,"data":{"sessions":["other"]}}"#;
    for (sessions, reused, actual, claimed, calls) in [
        (
            missing,
            true,
            "https://demo.test/",
            "https://demo.test",
            "list\n",
        ),
        (
            active,
            false,
            "https://demo.test/",
            "https://demo.test",
            "list\neval\n",
        ),
        (
            active,
            true,
            "http://demo.test/",
            "http://demo.test",
            "list\neval\n",
        ),
        (
            active,
            true,
            "https://demo.test.invalid/",
            "https://demo.test",
            "list\neval\n",
        ),
    ] {
        let home = tempfile::tempdir().unwrap();
        let executable = home.path().join("agent-browser");
        fs::write(&executable, tool).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(home.path().join("list"), sessions).unwrap();
        let data = format!(
            r#"{{"success":true,"data":{{"lifecycle":{{"reused":{reused}}},"origin":"{actual}","result":{{"origin":"{claimed}"}}}}}}"#
        );
        fs::write(home.path().join("response"), data).unwrap();
        let response = Command::new(env!("CARGO_BIN_EXE_carry-desktop"))
            .args(["--activity", "--browser", "demo"])
            .current_dir(home.path())
            .env_clear()
            .env("PATH", home.path())
            .env("HOME", home.path())
            .env("OPENAI_API_KEY", "fictional")
            .env("OPENAI_BASE_URL", "http://127.0.0.1:9/v1")
            .env("CARRY_MODEL", "fictional")
            .env("AGENT_BROWSER_CDP", "fictional")
            .env("AGENT_BROWSER_AUTO_CONNECT", "1")
            .output()
            .unwrap();
        assert!(!response.status.success());
        assert_eq!(
            fs::read_to_string(home.path().join("calls")).unwrap(),
            calls
        );
        assert!(response.stdout.is_empty());
    }
}
