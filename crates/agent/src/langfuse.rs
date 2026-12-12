use crate::{
    OfferExit, Outcome, Trace,
    execute::{Effect, Timing},
    trace::{Details, Feedback},
};
use reqwest::{Client, StatusCode, Url, redirect};
use serde_json::{Value, json};
use std::{
    env,
    time::{Duration, SystemTime},
};

pub struct Langfuse {
    client: Client,
    base: String,
    public: String,
    secret: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error(
        "set LANGFUSE_BASE_URL, LANGFUSE_PUBLIC_KEY and LANGFUSE_SECRET_KEY together, using HTTPS or loopback HTTP"
    )]
    Configuration,
    #[error("score name is reserved for trace measurements")]
    ReservedScore,
    #[error("Langfuse request failed")]
    Transport(#[from] reqwest::Error),
    #[error("Langfuse rejected {0} (HTTP {1})")]
    Rejected(&'static str, StatusCode),
}

impl Langfuse {
    pub fn from_env() -> Result<Option<Self>, ExportError> {
        let settings = [
            "LANGFUSE_BASE_URL",
            "LANGFUSE_PUBLIC_KEY",
            "LANGFUSE_SECRET_KEY",
        ]
        .map(env::var);
        if settings
            .iter()
            .all(|v| matches!(v, Err(env::VarError::NotPresent)))
        {
            return Ok(None);
        }
        let [Ok(base), Ok(public), Ok(secret)] = settings else {
            return Err(ExportError::Configuration);
        };
        Self::new(&base, public, secret).map(Some)
    }

    pub fn new(base: &str, public: String, secret: String) -> Result<Self, ExportError> {
        let url = Url::parse(base).map_err(|_| ExportError::Configuration)?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !(url.scheme() == "https" || (local && url.scheme() == "http"))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || public.trim().is_empty()
            || secret.trim().is_empty()
        {
            return Err(ExportError::Configuration);
        }
        let client = Client::builder()
            .redirect(redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()?;
        Ok(Self {
            client,
            base: url.as_str().trim_end_matches('/').to_owned(),
            public,
            secret,
        })
    }

    async fn post(&self, path: &'static str, body: &Value) -> Result<(), ExportError> {
        let request = self
            .client
            .post(format!("{}/api/public/{path}", self.base))
            .basic_auth(&self.public, Some(&self.secret))
            .json(body);
        let response = if path == "otel/v1/traces" {
            request.header("x-langfuse-ingestion-version", "4")
        } else {
            request
        }
        .send()
        .await?;
        let status = response.status();
        if !status.is_success() || status == StatusCode::MULTI_STATUS {
            return Err(ExportError::Rejected(path, status));
        }
        if path == "otel/v1/traces" {
            let bytes = response.bytes().await?;
            if !bytes.is_empty() {
                let reply: Value = serde_json::from_slice(&bytes)
                    .map_err(|_| ExportError::Rejected(path, status))?;
                if let Some(rejected) = reply.pointer("/partialSuccess/rejectedSpans")
                    && rejected != "0"
                    && rejected != 0
                {
                    return Err(ExportError::Rejected(path, status));
                }
            }
        }
        Ok(())
    }

    pub async fn export(
        &self,
        trace: &Trace,
        case: Option<&str>,
        scores: &[(&str, f64)],
    ) -> Result<(), ExportError> {
        if scores.iter().any(|(name, _)| {
            matches!(
                *name,
                "accepted" | "verified_completion" | "context_changed" | "latency_ms"
            )
        }) {
            return Err(ExportError::ReservedScore);
        }
        let environment = if case.is_some() {
            "evaluation"
        } else {
            "desktop"
        };
        let feedback = trace.feedback();
        self.post("otel/v1/traces", &spans(trace, feedback, case, environment))
            .await?;
        let batch = score_batch(trace, feedback, scores, environment);
        if !batch.is_empty() {
            self.post("scores", &Value::Array(batch)).await?;
        }
        Ok(())
    }
}

fn score_batch(
    trace: &Trace,
    feedback: &Feedback,
    additional: &[(&str, f64)],
    environment: &str,
) -> Vec<Value> {
    let mut scores = additional.to_vec();
    if let Some(latency_ms) = trace.latency_ms() {
        scores.push(("latency_ms", latency_ms));
    }
    let mut accepted = |outcome| {
        scores.push(("accepted", 1.));
        scores.push((
            "verified_completion",
            f64::from(outcome == Some(Outcome::Verified)),
        ));
        scores.push((
            "context_changed",
            f64::from(outcome == Some(Outcome::ContextChanged)),
        ));
    };
    match feedback {
        Feedback::None | Feedback::Closed(OfferExit::TimedOut | OfferExit::Superseded) => (),
        Feedback::Closed(OfferExit::Dismissed) => scores.push(("accepted", 0.)),
        Feedback::Closed(OfferExit::ContextChanged) => accepted(Some(Outcome::ContextChanged)),
        Feedback::Closed(OfferExit::RefreshError) => accepted(None),
        Feedback::Executed(execution) => accepted(execution.outcome),
    }
    scores
        .into_iter()
        .map(|(name, value)| {
            json!({
                "id": format!("{}-{name}", trace.id()), "traceId": trace.id(),
                "name": name, "value": value, "dataType": "NUMERIC", "environment": environment
            })
        })
        .collect()
}

fn attribute(key: &str, value: impl ToString) -> Value {
    json!({"key": format!("langfuse.observation.{key}"), "value": {"stringValue": value.to_string()}})
}

fn nanos(time: SystemTime) -> String {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .to_string()
}

fn add_timings(attrs: &mut Vec<Value>, effects: &[Effect]) {
    let mut rows = vec![json!({}); effects.len()];
    let mut record = |name: &str, select: fn(&Effect) -> &Timing| {
        let mut calls = 0;
        let mut elapsed = Duration::ZERO;
        for (row, timing) in rows.iter_mut().zip(effects.iter().map(select)) {
            row[format!("{name}_calls")] = json!(timing.calls);
            if timing.calls > 0 {
                row[format!("{name}_ms")] = json!(timing.elapsed.as_secs_f64() * 1000.);
                calls += timing.calls;
                elapsed += timing.elapsed;
            }
        }
        attrs.push(attribute(&format!("metadata.{name}_calls"), calls));
        if calls > 0 {
            attrs.push(attribute(
                &format!("metadata.{name}_ms"),
                elapsed.as_secs_f64() * 1000.,
            ));
        }
    };
    record("precheck", |effect| &effect.precheck);
    record("move_if_current", |effect| &effect.movement);
    record("read_request", |effect| &effect.readback);
    attrs.push(attribute("metadata.effects", Value::Array(rows)));
}

fn spans(trace: &Trace, feedback: &Feedback, case: Option<&str>, environment: &str) -> Value {
    let span_id = |index: u8| format!("{}{}", &trace.id()[..15], index);
    let span = |index, name: &str, start: SystemTime, end: SystemTime, mut attrs: Vec<Value>| {
        attrs.push(json!({"key":"langfuse.environment","value":{"stringValue":environment}}));
        let mut data = json!({
            "traceId": trace.id(), "spanId": span_id(index), "name": name, "kind": 1,
            "startTimeUnixNano": nanos(start), "endTimeUnixNano": nanos(end), "attributes": attrs
        });
        if index != 1 {
            data["parentSpanId"] = json!(span_id(1));
        }
        data
    };
    let (input, decision, agent, generation) = match &trace.details {
        Details::Route {
            recent,
            destination_index,
        } => (
            json!({"demonstrations": trace.demonstrations, "recent": recent}),
            json!({"kind": trace.decision, "destination_index": destination_index}),
            "carry-route",
            "predict-route",
        ),
        Details::Routine(kinds) => (
            json!({"demonstrations": trace.demonstrations}),
            json!({"kind": trace.decision, "preview_kinds": kinds, "preview_count": kinds.len()}),
            "carry-routine",
            "match-example",
        ),
        Details::Request(kinds) => (
            json!({"demonstrations": 0}),
            json!({"kind": trace.decision, "preview_kinds": kinds, "preview_count": kinds.len()}),
            "carry-request",
            "interpret-request",
        ),
        Details::Memory(kinds) => (
            json!({"rules": trace.demonstrations}),
            json!({"kind": trace.decision, "preview_kinds": kinds, "preview_count": kinds.len()}),
            "carry-memory",
            "recall-rule",
        ),
    };
    let mut output = decision.clone();
    let mut end = trace.start + trace.decision_time;
    let mut children = Vec::new();
    if let Some(usage) = &trace.usage {
        let mut generation_input = input.clone();
        generation_input["demonstrations"] = json!(usage.demonstrations);
        let mut attrs = vec![
            attribute("type", "generation"),
            attribute("model.name", &usage.model),
            attribute("input", generation_input),
            attribute("output", &decision),
        ];
        let mut tokens = json!({});
        if let Some(n) = usage.input {
            tokens["input"] = json!(n);
        }
        if let Some(n) = usage.output {
            tokens["output"] = json!(n);
        }
        if tokens != json!({}) {
            attrs.push(attribute("usage_details", tokens));
        }
        if trace.decision == "error" {
            attrs.push(attribute("level", "ERROR"));
        }
        children.push(span(2, generation, trace.start, end, attrs));
    }
    let mut error = trace.decision == "error";
    match feedback {
        Feedback::None => (),
        Feedback::Closed(OfferExit::Dismissed) => output["dismissed"] = json!(true),
        Feedback::Closed(OfferExit::TimedOut) => output["timed_out"] = json!(true),
        Feedback::Closed(OfferExit::Superseded) => output["outcome"] = json!("superseded"),
        Feedback::Closed(OfferExit::ContextChanged) => {
            output["outcome"] = json!(Outcome::ContextChanged)
        }
        Feedback::Closed(OfferExit::RefreshError) => {
            output["outcome"] = json!("refresh_error");
            error = true;
        }
        Feedback::Executed(execution) => {
            end = execution.start + execution.duration;
            output["outcome"] = match execution.outcome {
                Some(outcome) => json!(outcome),
                None if execution.effects.is_empty() => json!("no_effects"),
                None => json!("move_error"),
            };
            let mut attrs = vec![
                attribute("type", "tool"),
                attribute("input", decision),
                attribute("output", &output),
            ];
            add_timings(&mut attrs, &execution.effects);
            if execution.outcome.is_none() {
                attrs.push(attribute("level", "ERROR"));
                error = true;
            }
            children.push(span(3, "move-and-verify", execution.start, end, attrs));
        }
    }
    let mut attrs = vec![
        attribute("type", "agent"),
        attribute("input", input),
        attribute("output", output),
    ];
    if let Some(name) = case {
        attrs.push(attribute("metadata.case", name));
    }
    if error {
        attrs.push(attribute("level", "ERROR"));
    }
    let root = span(
        1,
        if case.is_some() { "carry-eval" } else { agent },
        trace.start,
        end,
        attrs,
    );
    children.insert(0, root);
    json!({"resourceSpans": [{"resource": {"attributes": [{"key":"service.name","value":{"stringValue":"carry-agent"}}]},
        "scopeSpans": [{"scope": {"name": "carry-agent"}, "spans": children}]}]})
}
