mod binding;
mod credentials;
mod decision;
mod execute;
mod langfuse;
mod matching;
mod plan;
mod routine_case;
mod trace;

pub use binding::{Preview, Routine, RoutineKind};
pub use credentials::{openai_client, project_openai_config};
pub use execute::Applied;
pub use langfuse::{ExportError, Langfuse};
pub use plan::{Action, Cell, Change, Field, Plan, Proposal, Question, Target};
pub use routine_case::RoutineCase;
use trace::Usage;
pub use trace::{OfferExit, Trace};

pub use decision::{Context, DecisionError, Demonstration};
pub use matching::{ExampleFacts, Facts, MatchContext, Matcher};
pub use rig_core::providers::openai::OpenAI;
use serde::{Deserialize, Serialize};

pub async fn decide(
    client: &OpenAI,
    model: &str,
    context: &Context,
) -> Result<Decision, DecisionError> {
    decision::decide_inner(client, model, context, &mut None).await
}

pub fn model_name() -> String {
    let configured = std::env::var("CARRY_MODEL").unwrap_or_default();
    match configured.trim() {
        "" => "gpt-6-luna".into(),
        name => name.into(),
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Request {
    pub id: String,
    pub queue: String,
}

impl Request {
    fn in_queue(&self, name: &str) -> bool {
        let nfd = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
        nfd.normalize(self.queue.trim())
            .eq_ignore_ascii_case(&nfd.normalize(name.trim()))
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Decision {
    Wait,
    Ask(Question),
    Offer(Offer),
}

impl Decision {
    pub fn proposal(&self) -> Proposal {
        match self {
            Decision::Wait => Proposal::Wait {},
            Decision::Ask(question) => Proposal::Ask(question.clone()),
            Decision::Offer(offer) => Proposal::Offer(offer.plan()),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Offer {
    #[serde(skip)]
    feedback: std::sync::Weak<std::sync::OnceLock<trace::Feedback>>,
    request: Request,
    destination: String,
    reason: String,
    runs: usize,
}

pub trait PurchaseDesk {
    type Error;
    fn move_if_current(
        &mut self,
        expected: &Request,
        destination: &str,
    ) -> Result<bool, Self::Error>;
    fn read_request(&mut self, id: &str) -> Result<Option<Request>, Self::Error>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    ContextChanged,
    Unverified,
    Verified,
}

impl Offer {
    pub fn request(&self) -> &Request {
        &self.request
    }

    pub fn destination(&self) -> &str {
        &self.destination
    }

    pub fn plan(&self) -> Plan {
        Plan {
            action: Action::Route {
                item: self.request.id.clone(),
                destination: self.destination.clone(),
            },
            reason: self.reason.clone(),
            runs: self.runs,
            alternative: None,
            changes: Vec::new(),
        }
    }
}
