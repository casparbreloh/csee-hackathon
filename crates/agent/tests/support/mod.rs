use carry_agent::{Context, Decision, decide};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};

pub fn context() -> Context {
    serde_json::from_str(include_str!("../fixtures/purchase.json")).unwrap()
}

pub fn response(choice: Value) -> Value {
    completion(json!({"decision":choice}))
}

pub fn completion(answer: Value) -> Value {
    json!({
        "id": "resp_test", "model": "gpt-5.2", "status": "completed",
        "output": [{"type":"message", "id":"msg_test", "role":"assistant", "status":"completed",
            "content":[{"type":"output_text","text":answer.to_string(),"annotations":[]}]}]
    })
}

pub async fn decision(context: &Context, choice: Value) -> Decision {
    let http = RecordingHttpClient::new(response(choice).to_string());
    let client = OpenAIConfig::new("test").connect(http);
    decide(&client, "gpt-5.2", context).await.unwrap()
}
