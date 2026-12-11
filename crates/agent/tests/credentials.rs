pub mod support;

use carry_agent::{decide, project_openai_config};
use rig_http::test_utils::RecordingHttpClient;
use serde_json::json;
use std::{fs, process::Command};

#[tokio::test]
async fn linked_checkout_uses_the_main_key_only_for_openai() {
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
    fs::write(
        main.join(".env"),
        "OPENAI_API_KEY='fixture-only'\nOPENAI_BASE_URL=https://example.invalid\n",
    )
    .unwrap();
    let http = RecordingHttpClient::new(support::response(json!({"kind":"wait"})).to_string());
    let client = project_openai_config(&linked)
        .unwrap()
        .connect(http.clone());
    decide(&client, "offline", &support::context())
        .await
        .unwrap();
    let request = &http.requests()[0];
    assert_eq!(request.uri, "https://api.openai.com/v1/responses");
    assert_eq!(request.headers["authorization"], "Bearer fixture-only");
    assert!(!linked.join(".env").exists());
}
