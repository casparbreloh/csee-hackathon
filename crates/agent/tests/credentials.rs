pub mod support;

use carry_agent::{decide, project_openai_config};
use rig_http::test_utils::RecordingHttpClient;
use serde_json::json;
use std::{fs, process::Command};

#[tokio::test]
async fn a_linked_checkout_uses_the_endpoint_key_and_model_from_the_same_file() {
    let checkout = LinkedCheckout::with_settings(
        "OPENAI_API_KEY='fixture-only'\nOPENAI_BASE_URL=https://example.invalid/v1\nCARRY_MODEL=fictional-model\n",
    );

    checkout
        .should_use(
            "https://example.invalid/v1/responses",
            Some("fictional-model"),
        )
        .await;
}

#[tokio::test]
async fn a_blank_endpoint_in_the_shared_file_uses_the_openai_default() {
    let checkout =
        LinkedCheckout::with_settings("OPENAI_API_KEY='fixture-only'\nOPENAI_BASE_URL=\n");

    checkout
        .should_use("https://api.openai.com/v1/responses", None)
        .await;
}

#[tokio::test]
async fn a_shell_endpoint_needs_its_own_key_but_can_use_the_project_model() {
    let checkout = LinkedCheckout::with_settings(
        "OPENAI_API_KEY=fixture-only\nOPENAI_BASE_URL=http://127.0.0.1:1/v1\nCARRY_MODEL=project\n",
    );
    let run = async |overrides: &[(&str, &str)]| {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_carry-evaluate"));
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("OPENAI_BASE_URL", "http://127.0.0.1:2/v1")
            .envs(overrides.iter().copied())
            .current_dir(&checkout.linked)
            .args(["--routine", "--live", "--identity", "Damage"])
            .arg(std::path::absolute("tests/fixtures/routines/cells-offer.json").unwrap())
            .kill_on_drop(true);
        tokio::time::timeout(std::time::Duration::from_secs(10), command.output())
            .await
            .unwrap()
            .unwrap()
    };
    let rejected = run(&[]).await;
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());

    let key = ("OPENAI_API_KEY", "shell-only");
    for (output, expected) in [
        (run(&[key]).await, "project"),
        (run(&[key, ("CARRY_MODEL", " shell ")]).await, "shell"),
    ] {
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        let summary: serde_json::Value =
            serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
        assert_eq!(summary["model"], expected);
        assert_eq!(summary["latency_samples"], 0);
    }
}

struct LinkedCheckout {
    _root: tempfile::TempDir,
    linked: std::path::PathBuf,
}

impl LinkedCheckout {
    fn with_settings(settings: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let main = root.path().join("main");
        let linked = root.path().join("linked");
        fs::create_dir(&linked).unwrap();
        assert!(
            Command::new("git")
                .args(["init", "--quiet"])
                .arg(&main)
                .status()
                .unwrap()
                .success()
        );
        fs::write(
            linked.join(".git"),
            format!("gitdir: {}\n", main.join(".git").display()),
        )
        .unwrap();
        fs::write(main.join(".env"), settings).unwrap();
        Self {
            _root: root,
            linked,
        }
    }

    async fn should_use(&self, expected_uri: &str, expected_model: Option<&str>) {
        let http = RecordingHttpClient::new(support::response(json!({"kind":"wait"})).to_string());
        let (config, model) = project_openai_config(&self.linked).unwrap();
        assert_eq!(model.as_deref(), expected_model);
        let client = config.connect(http.clone());
        decide(&client, "offline", &support::context())
            .await
            .unwrap();
        let request = &http.requests()[0];
        assert_eq!(request.uri, expected_uri);
        assert_eq!(request.headers["authorization"], "Bearer fixture-only");
        assert!(!self.linked.join(".env").exists());
    }
}
