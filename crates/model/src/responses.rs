use crate::OpenAI;
use base64::{Engine, engine::general_purpose::STANDARD};
use rig_core::completion::{
    CompletionRequest, CompletionResponse,
    message::{
        DocumentSourceKind, Image, ImageDetail, ImageMediaType, Message, StopReason, UserContent,
    },
};
use serde_json::json;

pub enum Output {
    Structured(schemars::Schema),
    InlineChoice(schemars::Schema),
    InlineContext(schemars::Schema),
    InlinePhrase(schemars::Schema),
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
        Output::InlineChoice(schema) if model == "gpt-6-luna" => request
            .output_schema(schema)
            .additional_params(json!({"service_tier":"fast","reasoning":{"effort":"none"}})),
        Output::InlinePhrase(schema) if model == "gpt-6-luna" => request
            .output_schema(schema)
            .additional_params(json!({"service_tier":"fast","reasoning":{"effort":"low"}})),
        Output::InlineContext(schema) if model == "gpt-6-luna" => request
            .output_schema(schema)
            .additional_params(json!({"service_tier":"fast"})),
        Output::Structured(schema)
        | Output::InlineContext(schema)
        | Output::InlineChoice(schema)
        | Output::InlinePhrase(schema) => request.output_schema(schema),
        Output::Text { max_tokens } => request.max_tokens(max_tokens),
    };
    send(client, model, request).await
}

pub struct Screenshot<'a> {
    pub image: &'a [u8],
    pub effort: Option<&'a str>,
    pub examples: &'a [Vec<u8>],
}

fn image(bytes: &[u8], detail: ImageDetail) -> UserContent {
    UserContent::Image(Image {
        data: DocumentSourceKind::Base64(STANDARD.encode(bytes)),
        media_type: Some(ImageMediaType::sniff(bytes).unwrap_or(ImageMediaType::PNG)),
        detail: Some(detail),
        native: None,
    })
}

pub async fn respond_seeing(
    client: &OpenAI,
    model: &str,
    instructions: &str,
    input: String,
    screenshot: Screenshot<'_>,
    schema: schemars::Schema,
) -> Result<Response, Option<http::StatusCode>> {
    let mut content = vec![UserContent::text(input)];
    for (index, example) in screenshot.examples.iter().enumerate() {
        content.push(UserContent::text(format!(
            "Demonstration keyframe {} of {}",
            index + 1,
            screenshot.examples.len()
        )));
        content.push(image(example, ImageDetail::Low));
    }
    if !screenshot.examples.is_empty() {
        content.push(UserContent::text("Current front window"));
    }
    content.push(image(screenshot.image, ImageDetail::High));
    let prompt = Message::from(content);
    let mut request = CompletionRequest::new(prompt)
        .preamble(instructions)
        .output_schema(schema);
    if let Some(effort) = screenshot.effort {
        request = request.additional_params(json!({"reasoning": {"effort": effort}}));
    }
    send(client, model, request).await
}

async fn send(
    client: &OpenAI,
    model: &str,
    request: CompletionRequest,
) -> Result<Response, Option<http::StatusCode>> {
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
