use crate::{
    Context, Decision, DecisionError, ExportError, Langfuse, OpenAI, Outcome, Request, decision,
    execute::Effect, matching,
};
use std::time::{Duration, Instant, SystemTime};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Usage {
    pub input: Option<u64>,
    pub output: Option<u64>,
}

pub struct Trace {
    pub(crate) id: String,
    pub(crate) start: SystemTime,
    pub(crate) decision_time: Duration,
    pub(crate) model: String,
    pub(crate) usage: Option<Usage>,
    pub(crate) demonstrations: usize,
    pub(crate) recent: usize,
    pub(crate) decision: &'static str,
    pub(crate) destination_index: Option<usize>,
    pub(crate) feedback: Feedback,
}

pub enum OfferExit {
    Dismissed,
    TimedOut,
    ContextChanged,
    RefreshError,
}

pub(crate) enum Feedback {
    None,
    Closed(OfferExit),
    Executed(Execution),
}

pub(crate) struct Execution {
    pub start: SystemTime,
    pub duration: Duration,
    pub outcome: Option<Outcome>,
    pub effects: Vec<Effect>,
}

impl Trace {
    fn start(demonstrations: usize, recent: usize) -> Self {
        Self {
            id: Uuid::new_v4().simple().to_string(),
            start: SystemTime::now(),
            decision_time: Duration::ZERO,
            model: String::new(),
            usage: None,
            demonstrations,
            recent,
            decision: "error",
            destination_index: None,
            feedback: Feedback::None,
        }
    }

    fn record(&mut self, timer: Instant, result: Option<&Decision>, queues: &[impl AsRef<str>]) {
        self.decision_time = timer.elapsed();
        self.decision = match result {
            Some(Decision::Offer(offer)) => {
                self.destination_index = queues
                    .iter()
                    .position(|d| d.as_ref() == offer.destination());
                "offer"
            }
            Some(Decision::Ask(_)) => "ask",
            Some(Decision::Wait) => "wait",
            None => "error",
        };
    }

    pub async fn decide(
        client: &OpenAI,
        model: &str,
        context: &Context,
    ) -> (Result<Decision, DecisionError>, Self) {
        let mut trace = Self::start(context.demonstrations.len(), context.recent.len());
        trace.model = model.to_owned();
        let timer = Instant::now();
        let result = decision::decide_inner(client, model, context, &mut trace.usage).await;
        trace.record(timer, result.as_ref().ok(), &context.destinations);
        (result, trace)
    }

    pub fn route_exact(
        request: &Request,
        value: &str,
        history: &[(&str, Request)],
        destinations: &[&str],
    ) -> (Decision, Self) {
        let mut trace = Self::start(history.len(), 1);
        let timer = Instant::now();
        let decision = matching::route_exact(request, value, history, destinations)
            .map_or(Decision::Wait, Decision::Offer);
        trace.record(timer, Some(&decision), destinations);
        (decision, trace)
    }

    pub async fn export_if_configured(&self) -> Result<(), ExportError> {
        if let Some(client) = Langfuse::from_env()? {
            client.export(self, None, &[]).await?;
        }
        Ok(())
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn latency_ms(&self) -> Option<f64> {
        (self.model_called() && self.decision != "error")
            .then_some(self.decision_time.as_secs_f64() * 1000.)
    }

    pub fn model_called(&self) -> bool {
        self.usage.is_some()
    }

    pub fn end_offer(&mut self, exit: OfferExit) {
        self.feedback = Feedback::Closed(exit);
    }
}
