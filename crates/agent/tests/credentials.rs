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
