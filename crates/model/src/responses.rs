use crate::OpenAI;
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_core::Stream;
use rig_core::completion::{
    CompletionRequest, CompletionResponse,
    message::{
        DocumentSourceKind, Image, ImageDetail, ImageMediaType, Message, StopReason, UserContent,
    },
};
use rig_core::streaming::{CompletionStream, Item, StreamEvent};
use serde_json::json;
use std::{
    future::poll_fn,
    pin::Pin,
    time::{Duration, Instant},
};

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
    send(client, model, request).await
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Detail {
    Low,
    #[default]
    High,
    Hidden,
}

pub struct Screenshot<'a> {
    pub image: &'a [u8],
    pub effort: Option<&'a str>,
    pub examples: &'a [Vec<u8>],
    pub detail: Detail,
}

fn image(bytes: &[u8], detail: ImageDetail) -> UserContent {
    UserContent::Image(Image {
        data: DocumentSourceKind::Base64(STANDARD.encode(bytes)),
        media_type: Some(ImageMediaType::sniff(bytes).unwrap_or(ImageMediaType::PNG)),
        detail: Some(detail),
        native: None,
    })
}

fn seeing(
    instructions: &str,
    input: String,
    screenshot: &Screenshot<'_>,
    schema: schemars::Schema,
) -> CompletionRequest {
    let mut content = vec![UserContent::text(input)];
    for (index, example) in screenshot.examples.iter().enumerate() {
        content.push(UserContent::text(format!(
            "Demonstration keyframe {} of {}",
            index + 1,
            screenshot.examples.len()
        )));
        content.push(image(example, ImageDetail::Low));
    }
    let shown = match screenshot.detail {
        Detail::High => Some(ImageDetail::High),
        Detail::Low => Some(ImageDetail::Low),
        Detail::Hidden => None,
    };
    if let Some(detail) = shown {
        if !screenshot.examples.is_empty() {
            content.push(UserContent::text("Current front window"));
        }
        content.push(image(screenshot.image, detail));
    }
    let prompt = Message::from(content);
    let mut request = CompletionRequest::new(prompt)
        .preamble(instructions)
        .output_schema(schema);
    if let Some(effort) = screenshot.effort {
        request = request.additional_params(json!({"reasoning": {"effort": effort}}));
    }
    request
}

pub async fn respond_seeing(
    client: &OpenAI,
    model: &str,
    instructions: &str,
    input: String,
    screenshot: Screenshot<'_>,
    schema: schemars::Schema,
) -> Result<Response, Option<http::StatusCode>> {
    let request = seeing(instructions, input, &screenshot, schema);
    send(client, model, request).await
}

pub struct Streaming {
    reply: CompletionStream,
    started: Instant,
    first_event: Option<Duration>,
}

impl Streaming {
    pub fn started(&self) -> Instant {
        self.started
    }

    pub fn first_event(&self) -> Option<Duration> {
        self.first_event
    }

    pub async fn text(&mut self) -> Option<Result<String, Option<http::StatusCode>>> {
        loop {
            let item = poll_fn(|cx| Pin::new(&mut self.reply).poll_next(cx)).await?;
            self.first_event
                .get_or_insert_with(|| self.started.elapsed());
            match item {
                Ok(Item::Event(StreamEvent::Text { text, .. })) => return Some(Ok(text)),
                Ok(_) => {}
                Err(error) => return Some(Err(error.provider_response_status())),
            }
        }
    }

    pub async fn finish(self) -> Result<Response, Option<http::StatusCode>> {
        let reply = self
            .reply
            .finish()
            .await
            .map_err(|error| error.provider_response_status())?;
        Ok(answered(&reply))
    }
}

pub fn stream_seeing(
    client: &OpenAI,
    model: &str,
    instructions: &str,
    input: String,
    screenshot: Screenshot<'_>,
    schema: schemars::Schema,
) -> Result<Streaming, Option<http::StatusCode>> {
    let request = seeing(instructions, input, &screenshot, schema);
    let reply = client
        .completion(model)
        .stream(request)
        .map_err(|error| error.provider_response_status())?;
    Ok(Streaming {
        reply,
        started: Instant::now(),
        first_event: None,
    })
}

pub async fn warm(client: &OpenAI) -> bool {
    client.verify().await.is_ok()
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
    Ok(answered(&reply))
}

fn answered(reply: &CompletionResponse) -> Response {
    Response {
        text: completed_openai_text(reply),
        input_tokens: reply.usage.input_tokens,
        output_tokens: reply.usage.output_tokens,
    }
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
