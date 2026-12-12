use crate::OpenAI;
use rig_core::completion::CompletionRequest;

pub enum Output {
    Structured(schemars::Schema),
    Text { max_tokens: u64 },
}

pub struct Response {
    pub text: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

pub async fn respond(
    client: &OpenAI,
    model: &str,
    instructions: &str,
    input: String,
    output: Output,
) -> Result<Response, Option<http::StatusCode>> {
    let request = CompletionRequest::new(input).preamble(instructions);
    let request = match output {
        Output::Structured(schema) => request.output_schema(schema),
        Output::Text { max_tokens } => request.max_tokens(max_tokens),
    };
    let reply = client
        .completion(model)
        .call(request)
        .await
        .map_err(|error| error.provider_response_status())?;
    Ok(Response {
        text: completed_openai_text(&reply),
        input_tokens: reply.usage.input_tokens,
        output_tokens: reply.usage.output_tokens,
    })
}

use rig_core::completion::{CompletionResponse, message::StopReason};

fn completed_openai_text(reply: &CompletionResponse) -> Option<String> {
    (reply.stop() == StopReason::Stop && completed_answer(&reply.raw)).then(|| reply.text())
}

fn completed_answer(raw: &serde_json::Value) -> bool {
    let Some((message, prior)) = raw["output"]
        .as_array()
        .and_then(|items| items.split_last())
    else {
        return false;
    };
    raw["status"] == "completed"
        && raw["error"].is_null()
        && raw["incomplete_details"].is_null()
        && prior.iter().all(|item| {
            item["type"] == "reasoning"
                && (item["status"].is_null() || item["status"] == "completed")
        })
        && message["type"] == "message"
        && message["role"] == "assistant"
        && message["status"] == "completed"
        && (message["phase"].is_null() || message["phase"] == "final_answer")
        && message["content"].as_array().is_some_and(|parts| {
            !parts.is_empty()
                && parts.iter().all(|part| {
                    part["type"] == "output_text"
                        && part["text"].is_string()
                        && part["refusal"].is_null()
                })
        })
}
