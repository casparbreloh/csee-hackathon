use crate::{
    Context, Decision, DecisionError, ExportError, Langfuse, Offer, OpenAI, Outcome, PurchaseDesk,
    decision,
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

pub(crate) enum Feedback {
    None,
    Dismissed,
    Accepted(Execution),
}

pub(crate) struct Execution {
    pub start: SystemTime,
    pub duration: Duration,
    pub outcome: Option<Outcome>,
}

impl Trace {
    pub async fn decide(
        client: &OpenAI,
        model: &str,
        context: &Context,
    ) -> (Result<Decision, DecisionError>, Self) {
        let start = SystemTime::now();
        let timer = Instant::now();
        let mut usage = None;
        let result = decision::decide_inner(client, model, context, &mut usage).await;
        let decision_time = timer.elapsed();
        let (decision, destination_index) = match &result {
            Ok(Decision::Offer(offer)) => (
                "offer",
                context
                    .destinations
                    .iter()
                    .position(|d| d == offer.destination()),
            ),
            Ok(Decision::Ask { .. }) => ("ask", None),
            Ok(Decision::Wait) => ("wait", None),
            Err(_) => ("error", None),
        };
        let trace = Self {
            id: Uuid::new_v4().simple().to_string(),
            start,
            decision_time,
            model: model.to_owned(),
            usage,
            demonstrations: context.demonstrations.len(),
            recent: context.recent.len(),
            decision,
            destination_index,
            feedback: Feedback::None,
        };
        (result, trace)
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

    pub fn latency_ms(&self) -> f64 {
        self.decision_time.as_secs_f64() * 1000.
    }

    pub fn model_called(&self) -> bool {
        self.usage.is_some()
    }

    pub fn dismiss(&mut self) {
        self.feedback = Feedback::Dismissed;
    }

    pub fn accept<D: PurchaseDesk>(
        &mut self,
        offer: Offer,
        desk: &mut D,
    ) -> Result<Outcome, D::Error> {
        let start = SystemTime::now();
        let timer = Instant::now();
        let result = offer.accept(desk);
        self.feedback = Feedback::Accepted(Execution {
            start,
            duration: timer.elapsed(),
            outcome: result.as_ref().ok().copied(),
        });
        result
    }
}
