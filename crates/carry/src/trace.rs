use reqwest::{Client, RequestBuilder, StatusCode, Url, redirect::Policy};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env,
    time::{Duration, SystemTime},
};
use uuid::Uuid;

type Result<T = ()> = std::result::Result<T, &'static str>;

macro_rules! label {
    ($name:ident: $($value:ident),+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($value),+ }
    };
}

label!(Source: Explicit, Focus, Workflow);
label!(Choice: Wait, Ask, Offer, Error);
label!(Phase: Preflight, Write, Verify);
label!(Outcome: Quiet, Shown, Dismissed, Expired, Superseded, Approved,
       ContextChanged, Failed, Verified);

#[derive(Debug)]
pub struct Trace {
    id: String,
    seed: u64,
    source: Source,
    decision: Choice,
    planned: usize,
    elapsed: Duration,
    end: Duration,
    outcome: Outcome,
    model: Option<(Duration, Value)>,
    steps: Vec<(Phase, Duration, Duration, bool)>,
    scores: BTreeMap<&'static str, Value>,
}

fn now() -> Duration {
    SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}

impl Trace {
    pub fn new(source: Source, decision: Choice, planned: usize, elapsed: Duration) -> Self {
        let uuid = Uuid::new_v4();
        let (decision, outcome) = match (decision, planned) {
            (Choice::Error, _) | (Choice::Offer, 0) => (Choice::Error, Outcome::Failed),
            _ => (decision, Outcome::Quiet),
        };
        Self {
            id: uuid.simple().to_string(),
            seed: uuid.as_u64_pair().1,
            source,
            decision,
            planned,
            elapsed,
            end: now(),
            outcome,
            model: None,
            steps: vec![],
            scores: BTreeMap::new(),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn model(&mut self, elapsed: Duration, input: Option<u64>, output: Option<u64>) {
        let mut usage = serde_json::Map::new();
        for (key, n) in [("input", input), ("output", output)] {
            if let Some(n) = n {
                usage.insert(key.into(), json!(n));
            }
        }
        self.model = Some((elapsed, Value::Object(usage)));
        if self.decision != Choice::Error {
            self.scores.insert("latency_ms", json!(ms(elapsed)));
        }
    }

    pub fn verified(&self) -> bool {
        self.outcome == Outcome::Verified
    }

    pub fn model_called(&self) -> bool {
        self.model.is_some()
    }

    pub fn latency_ms(&self) -> Option<f64> {
        self.scores.get("latency_ms")?.as_f64()
    }

    pub fn displayed(&mut self) {
        let visible = matches!(self.decision, Choice::Offer | Choice::Ask);
        if visible && self.outcome == Outcome::Quiet {
            self.outcome = Outcome::Shown;
        }
    }

    pub fn approved(&mut self) {
        let offer = self.decision == Choice::Offer;
        if offer && self.outcome == Outcome::Shown && self.steps.is_empty() {
            self.outcome = Outcome::Approved;
            self.score("accepted", true);
        }
    }

    pub fn record(&mut self, phase: Phase, elapsed: Duration, success: bool) {
        if self.outcome == Outcome::Verified {
            self.outcome = Outcome::Failed;
            self.score("verified_completion", false);
        }
        let last = self.steps.last().map_or(self.end, |(_, _, end, _)| *end);
        let start = now().saturating_sub(elapsed).max(last);
        self.steps
            .push((phase, start, start.saturating_add(elapsed), success));
    }

    fn complete(&self) -> bool {
        let planned = std::iter::once(Phase::Preflight)
            .chain(std::iter::repeat_n([Phase::Write, Phase::Verify], self.planned).flatten());
        self.steps.iter().filter(|s| s.3).count() == self.steps.len()
            && self.steps.iter().map(|s| s.0).eq(planned)
    }

    pub fn finish(&mut self, mut outcome: Outcome) {
        use Outcome::*;
        match (self.outcome, outcome) {
            (Quiet | Shown, Superseded | Failed) | (Shown, Expired) => {}
            (Shown, Dismissed) => {
                if self.decision == Choice::Offer {
                    self.score("accepted", false);
                }
            }
            (Approved, ContextChanged | Failed | Verified) => {
                if outcome == Verified && !self.complete() {
                    outcome = Failed;
                }
                self.score("verified_completion", outcome == Verified);
                self.score("context_changed", outcome == ContextChanged);
            }
            _ => return,
        }
        self.outcome = outcome;
    }

    fn score(&mut self, name: &'static str, value: bool) {
        self.scores.insert(name, json!(u8::from(value)));
    }

    pub fn evaluate(&mut self, correct: bool, interrupted: impl Into<Option<bool>>) {
        self.score("decision_correct", correct);
        self.scores.remove("unwanted_interruption");
        if let Some(value) = interrupted.into() {
            self.score("unwanted_interruption", value);
        }
    }

    fn timing(&self, phase: Phase) -> Value {
        let steps = self.steps.iter().filter(|(kind, ..)| *kind == phase);
        let elapsed = steps.clone().map(|(_, start, end, _)| *end - *start).sum();
        let succeeded = steps.clone().filter(|(_, _, _, ok)| *ok).count();
        json!({"calls":steps.count(),"succeeded":succeeded,"ms":ms(elapsed)})
    }

    pub fn json(&self) -> Value {
        json!({
            "source": self.source, "decision": self.decision, "planned": self.planned,
            "decision_ms": ms(self.elapsed), "outcome": self.outcome, "scores": self.scores,
            "preflight": self.timing(Phase::Preflight), "write": self.timing(Phase::Write),
            "verify": self.timing(Phase::Verify), "model": self.model.as_ref().map(|(_,usage)|usage)
        })
    }

    fn otlp(&self, env: &str) -> Value {
        let id = |i: usize| format!("{:016x}", self.seed ^ i as u64);
        let mut spans = Vec::new();
        let mut add = |name, kind, [start, end]: [Duration; 2], result, failed| {
            let mut attrs = vec![
                attr("environment", env),
                attr("trace.name", "carry-decision"),
                attr("observation.type", kind),
                attr("observation.input", json!({"source":self.source})),
                attr("observation.metadata.source", json!(self.source)),
                attr("observation.output", result),
            ];
            if kind == "generation"
                && let Some((_, tokens)) = &self.model
                && tokens != &json!({})
            {
                attrs.push(attr("observation.usage_details", tokens.clone()));
            }
            if failed {
                attrs.push(attr("observation.level", "ERROR"));
            }
            let mut span = json!({
                "name": name, "kind": 1, "traceId": self.id, "spanId": id(spans.len()),
                "startTimeUnixNano": start.as_nanos().to_string(),
                "endTimeUnixNano": end.as_nanos().to_string(), "attributes": attrs
            });
            if !spans.is_empty() {
                span["parentSpanId"] = json!(id(0));
            }
            spans.push(span);
        };
        let elapsed = self.model.as_ref().map_or(Duration::ZERO, |m| m.0);
        let start = self.end.saturating_sub(self.elapsed.max(elapsed));
        let end = self.steps.last().map_or(self.end, |(_, _, end, _)| *end);
        let failed = self.outcome == Outcome::Failed;
        let root = json!("carry-decision");
        add(root, "agent", [start, end], self.json(), failed);
        if self.model_called() {
            let times = [self.end.saturating_sub(elapsed), self.end];
            let answer = json!({"decision":self.decision});
            let error = self.decision == Choice::Error;
            add(json!("choose-action"), "generation", times, answer, error);
        }
        for &(phase, start, end, ok) in &self.steps {
            let result = json!({"success":ok});
            add(json!(phase), "tool", [start, end], result, !ok);
        }
        let service = json!({"key": "service.name", "value": {"stringValue": "carry"}});
        json!({"resourceSpans": [{
            "resource": {"attributes": [service]},
            "scopeSpans": [{"scope": {"name": "carry"}, "spans": spans}]
        }]})
    }
}

fn attr(key: &str, v: impl Into<Value>) -> Value {
    let text = match v.into() {
        Value::String(s) => s,
        v => v.to_string(),
    };
    json!({"key":format!("langfuse.{key}"),"value":{"stringValue":text}})
}

const CONFIG: &str = "Invalid Langfuse settings";
const TRANSPORT: &str = "Langfuse request failed";
const REJECTED: &str = "Langfuse rejected telemetry";

pub struct Langfuse {
    traces: RequestBuilder,
    scores: RequestBuilder,
}

impl Langfuse {
    pub fn live(self) -> Result<impl Fn(Trace) -> Result> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Cannot start Langfuse export")?;
        let (sender, queue) = std::sync::mpsc::sync_channel(32);
        std::thread::Builder::new()
            .name("langfuse".into())
            .spawn(move || {
                for trace in queue {
                    if let Err(error) = runtime.block_on(self.export(&trace)) {
                        eprintln!("{error}");
                    }
                }
            })
            .map_err(|_| "Cannot start Langfuse export")?;
        Ok(move |trace| {
            sender
                .try_send(trace)
                .map_err(|_| "Langfuse export unavailable, dropped one trace")
        })
    }

    pub fn from_env() -> Result<Self> {
        let settings = ["BASE_URL", "PUBLIC_KEY", "SECRET_KEY", "PROJECT_ID"].map(|key| {
            env::var_os(format!("LANGFUSE_{key}")).map(|v| v.into_string().unwrap_or_default())
        });
        match settings {
            [Some(base), Some(pk), Some(sk), None] => Self::new(&base, &pk, &sk),
            [Some(base), None, Some(sk), Some(id)] => Self::project(&base, &id, &sk),
            _ => Err(CONFIG),
        }
    }

    pub fn new(base: &str, public: &str, secret: &str) -> Result<Self> {
        Self::connect(base, public, secret, false)
    }

    pub fn project(base: &str, id: &str, secret: &str) -> Result<Self> {
        Self::connect(base, id, secret, true)
    }

    fn connect(base: &str, key: &str, secret: &str, bearer: bool) -> Result<Self> {
        let url = Url::parse(base).map_err(|_| CONFIG)?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        let secure = url.scheme() == "https" || url.scheme() == "http" && local;
        let clean = url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none();
        if !secure || !clean || key.trim().is_empty() || secret.trim().is_empty() {
            return Err(CONFIG);
        }
        let client = Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(if local { 3 } else { 35 }))
            .read_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(if local { 5 } else { 45 }))
            .redirect(Policy::none())
            .build()
            .map_err(|_| TRANSPORT)?;
        let base = url.as_str().trim_end_matches('/');
        let post = |path: &str| {
            let req = client.post(format!("{base}/api/public/{path}"));
            if bearer {
                req.bearer_auth(secret).header("langfuse-project-id", key)
            } else {
                req.basic_auth(key, Some(secret))
            }
        };
        Ok(Self {
            traces: post("otel/v1/traces").header("x-langfuse-ingestion-version", "4"),
            scores: post("scores"),
        })
    }

    async fn post(request: &RequestBuilder, data: &impl Serialize) -> Result<Vec<u8>> {
        let req = request.try_clone().ok_or(TRANSPORT)?;
        let mut res = req.json(data).send().await.map_err(|_| TRANSPORT)?;
        if !res.status().is_success() || res.status() == StatusCode::MULTI_STATUS {
            return Err(REJECTED);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|_| TRANSPORT)? {
            if bytes.len() + chunk.len() > 65_536 {
                return Err(REJECTED);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    pub async fn export(&self, trace: &Trace) -> Result {
        let eval = trace.scores.contains_key("decision_correct");
        let env = if eval { "evaluation" } else { "desktop" };
        let bytes = Self::post(&self.traces, &trace.otlp(env)).await?;
        if !bytes.is_empty() {
            let reply: Value = serde_json::from_slice(&bytes).map_err(|_| REJECTED)?;
            if !reply.is_object() || reply.get("partialSuccess").is_some_and(|p| !p.is_object()) {
                return Err(REJECTED);
            }
            if let Some(n) = reply.pointer("/partialSuccess/rejectedSpans")
                && n != "0"
                && n != 0
            {
                return Err(REJECTED);
            }
        }
        let mut batch = vec![];
        for (name, value) in &trace.scores {
            let id = format!("{}-{name}", trace.id);
            batch.push(json!({"id":id,"name":name,"value":value,
                "traceId":trace.id,"environment":env,"dataType":"NUMERIC"}));
        }
        if !batch.is_empty() {
            Self::post(&self.scores, &batch).await?;
        }
        Ok(())
    }
}
