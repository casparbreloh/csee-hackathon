use crate::{
    Context, Decision, DecisionError, ExportError, Langfuse, Matcher, OpenAI, Outcome, Preview,
    Request, Routine, decision, execute::Effect, matching,
};
use std::time::{Duration, Instant, SystemTime};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Usage {
    pub model: String,
    pub demonstrations: usize,
    pub input: Option<u64>,
    pub output: Option<u64>,
}

pub struct Trace {
    pub(crate) id: String,
    pub(crate) start: SystemTime,
    pub(crate) decision_time: Duration,
    pub(crate) usage: Option<Usage>,
    pub(crate) demonstrations: usize,
    pub(crate) decision: &'static str,
    pub(crate) details: Details,
    pub(crate) feedback: Feedback,
}

pub struct DecisionTrace(Trace);

impl From<Trace> for DecisionTrace {
    fn from(trace: Trace) -> Self {
        Self(trace)
    }
}

impl std::ops::Deref for DecisionTrace {
    type Target = Trace;

    fn deref(&self) -> &Trace {
        &self.0
    }
}

pub(crate) enum Details {
    Route {
        recent: usize,
        destination_index: Option<usize>,
    },
    Routine(Vec<&'static str>),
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

struct Measurement {
    start: SystemTime,
    timer: Instant,
    demonstrations: usize,
    usage: Option<Usage>,
}

impl Measurement {
    fn start(demonstrations: usize) -> Self {
        Self {
            start: SystemTime::now(),
            timer: Instant::now(),
            demonstrations,
            usage: None,
        }
    }

    fn finish(self, decision: &'static str, details: Details) -> Trace {
        Trace {
            decision_time: self.timer.elapsed(),
            id: Uuid::new_v4().simple().to_string(),
            start: self.start,
            usage: self.usage,
            demonstrations: self.demonstrations,
            decision,
            details,
            feedback: Feedback::None,
        }
    }

    fn route(self, result: Option<&Decision>, recent: usize, queues: &[impl AsRef<str>]) -> Trace {
        let (decision, destination_index) = match result {
            Some(Decision::Offer(offer)) => (
                "offer",
                queues
                    .iter()
                    .position(|d| d.as_ref() == offer.destination()),
            ),
            Some(Decision::Ask(_)) => ("ask", None),
            Some(Decision::Wait) => ("wait", None),
            None => ("error", None),
        };
        self.finish(
            decision,
            Details::Route {
                recent,
                destination_index,
            },
        )
    }
}

impl Trace {
    pub async fn decide_routine<'a>(
        matcher: Matcher<'_>,
        routine: &'a Routine,
    ) -> (Result<Option<Preview<'a>>, DecisionError>, DecisionTrace) {
        let mut measurement = Measurement::start(routine.example_count());
        let result = routine.decide(matcher, &mut measurement.usage).await;
        let (kind, kinds) = match &result {
            Ok(Some(preview)) => ("offer", preview.kinds()),
            Ok(None) => ("wait", Vec::new()),
            Err(_) => ("error", Vec::new()),
        };
        (
            result,
            DecisionTrace(measurement.finish(kind, Details::Routine(kinds))),
        )
    }

    pub async fn decide(
        client: &OpenAI,
        model: &str,
        context: &Context,
    ) -> (Result<Decision, DecisionError>, Self) {
        let mut measurement = Measurement::start(context.demonstrations.len());
        let result = decision::decide_inner(client, model, context, &mut measurement.usage).await;
        let trace = measurement.route(
            result.as_ref().ok(),
            context.recent.len(),
            &context.destinations,
        );
        (result, trace)
    }

    pub fn route_exact(
        request: &Request,
        value: &str,
        history: &[(&str, Request)],
        destinations: &[&str],
    ) -> (Decision, Self) {
        let measurement = Measurement::start(history.len());
        let decision = matching::route_exact(request, value, history, destinations)
            .map_or(Decision::Wait, Decision::Offer);
        let trace = measurement.route(Some(&decision), 1, destinations);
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

    pub fn decision_ms(&self) -> f64 {
        self.decision_time.as_secs_f64() * 1000.
    }

    pub fn latency_ms(&self) -> Option<f64> {
        (self.model_called() && self.decision != "error").then_some(self.decision_ms())
    }

    pub fn model_called(&self) -> bool {
        self.usage.is_some()
    }

    pub fn end_offer(&mut self, exit: OfferExit) {
        self.feedback = Feedback::Closed(exit);
    }
}
