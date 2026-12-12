use crate::{
    Change, Context, Decision, DecisionError, ExportError, Langfuse, Matcher, OpenAI, Outcome,
    Prepared, Preview, Request, Routine, RoutineOffer, decision, execute::Effect, matching,
};
use std::sync::{Arc, OnceLock, Weak};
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
    feedback: Option<Arc<OnceLock<Feedback>>>,
}

pub(crate) enum Details {
    Route {
        recent: usize,
        destination_index: Option<usize>,
    },
    Routine(Vec<&'static str>),
    Request(Vec<&'static str>),
    Memory(Vec<&'static str>),
}

#[derive(Debug, Default)]
pub(crate) struct Resolution(Weak<OnceLock<Feedback>>);

pub struct Approval<'a> {
    pub(crate) feedback: Resolution,
    pub(crate) changes: &'a [Change],
}

impl Resolution {
    pub(crate) fn record(self, feedback: Feedback) {
        if let Some(slot) = self.0.upgrade() {
            let _ = slot.set(feedback);
        }
    }
}

pub enum OfferExit {
    Dismissed,
    TimedOut,
    Superseded,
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

pub(crate) struct Measurement {
    start: SystemTime,
    timer: Instant,
    demonstrations: usize,
    pub(crate) usage: Option<Usage>,
}

impl Measurement {
    pub(crate) fn start(demonstrations: usize) -> Self {
        Self {
            start: SystemTime::now(),
            timer: Instant::now(),
            demonstrations,
            usage: None,
        }
    }

    pub(crate) fn finish(self, decision: &'static str, details: Details) -> Trace {
        Trace {
            decision_time: self.timer.elapsed(),
            id: Uuid::new_v4().simple().to_string(),
            start: self.start,
            usage: self.usage,
            demonstrations: self.demonstrations,
            decision,
            details,
            feedback: None,
        }
    }

    fn route(
        self,
        result: Option<&mut Decision>,
        recent: usize,
        queues: &[impl AsRef<str>],
    ) -> Trace {
        let (decision, destination_index) = match result.as_deref() {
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
        let mut trace = self.finish(
            decision,
            Details::Route {
                recent,
                destination_index,
            },
        );
        if let Some(Decision::Offer(offer)) = result {
            offer.feedback = trace.resolution();
        }
        trace
    }
}

impl Trace {
    pub(crate) fn resolution(&mut self) -> Resolution {
        Resolution(Arc::downgrade(self.feedback.get_or_insert_default()))
    }

    pub fn scenario(changes: &[Change]) -> (Self, Approval<'_>) {
        let kinds = changes.iter().map(|change| change.target.kind()).collect();
        let mut trace = Measurement::start(0).finish("offer", Details::Routine(kinds));
        let approval = Approval {
            feedback: trace.resolution(),
            changes,
        };
        (trace, approval)
    }

    pub(crate) fn feedback(&self) -> &Feedback {
        self.feedback
            .as_ref()
            .and_then(|slot| slot.get())
            .unwrap_or(&Feedback::None)
    }

    pub async fn decide_routine<'a>(
        matcher: Matcher<'_>,
        routine: &'a Routine,
    ) -> (Result<Option<Preview<'a>>, DecisionError>, Self) {
        Self::choose(matcher, None, routine).await
    }

    async fn choose<'a>(
        matcher: Matcher<'_>,
        fallback: Option<Matcher<'_>>,
        routine: &'a Routine,
    ) -> (Result<Option<Preview<'a>>, DecisionError>, Self) {
        let mut measurement = Measurement::start(routine.example_count());
        let mut result = routine.decide(matcher, &mut measurement.usage).await;
        if matches!(result, Ok(None))
            && let Some(other) = fallback
        {
            result = routine.decide(other, &mut measurement.usage).await;
        }
        let (kind, kinds) = match &result {
            Ok(Some(preview)) => ("offer", preview.kinds()),
            Ok(None) => ("wait", Vec::new()),
            Err(_) => ("error", Vec::new()),
        };
        (result, measurement.finish(kind, Details::Routine(kinds)))
    }

    pub async fn prepare_routine(
        matcher: Matcher<'_>,
        routine: Routine,
    ) -> (Result<Option<Prepared>, DecisionError>, Self) {
        Self::prepare_with_fallback(matcher, None, routine).await
    }

    pub(crate) async fn prepare_with_fallback(
        matcher: Matcher<'_>,
        fallback: Option<Matcher<'_>>,
        routine: Routine,
    ) -> (Result<Option<Prepared>, DecisionError>, Self) {
        let (result, trace) = Self::choose(matcher, fallback, &routine).await;
        let parts = match result {
            Ok(Some(preview)) => Some((
                preview.runs(),
                preview.source_id().to_owned(),
                preview.into_changes(),
            )),
            Ok(None) => None,
            Err(error) => return (Err(error), trace),
        };
        let prepared = parts.map(|(runs, source_id, changes)| Prepared {
            routine,
            changes,
            runs,
            source_id,
        });
        (Ok(prepared), trace)
    }

    pub fn confirm(
        &mut self,
        prepared: Prepared,
        current: impl Into<Option<Routine>>,
    ) -> Option<RoutineOffer> {
        let feedback = self.present(current.into().as_ref() == Some(&prepared.routine))?;
        Some(RoutineOffer {
            feedback,
            routine: prepared.routine,
            changes: prepared.changes,
            runs: prepared.runs,
            source_id: prepared.source_id,
        })
    }

    pub async fn offer_routine(
        matcher: Matcher<'_>,
        routine: Routine,
        fresh: impl FnOnce() -> Option<Routine>,
    ) -> (Result<Option<RoutineOffer>, DecisionError>, Self) {
        let (result, mut trace) = Self::prepare_routine(matcher, routine).await;
        let offer =
            result.map(|candidate| candidate.and_then(|prepared| trace.confirm(prepared, fresh())));
        (offer, trace)
    }

    fn present(&mut self, current: bool) -> Option<Resolution> {
        if current {
            Some(self.resolution())
        } else {
            self.decision = "superseded";
            None
        }
    }

    pub fn superseded(&self) -> bool {
        self.decision == "superseded"
            || matches!(self.feedback(), Feedback::Closed(OfferExit::Superseded))
    }

    pub async fn decide(
        client: &OpenAI,
        model: &str,
        context: &Context,
    ) -> (Result<Decision, DecisionError>, Self) {
        let mut measurement = Measurement::start(context.demonstrations.len());
        let mut result =
            decision::decide_inner(client, model, context, &mut measurement.usage).await;
        let trace = measurement.route(
            result.as_mut().ok(),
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
        let mut decision = matching::route_exact(request, value, history, destinations)
            .map_or(Decision::Wait, Decision::Offer);
        let trace = measurement.route(Some(&mut decision), 1, destinations);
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
}
