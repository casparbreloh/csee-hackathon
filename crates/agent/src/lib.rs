pub mod activity;
mod binding;
pub mod complete;
mod decision;
mod execute;
pub mod gate;
mod inventory;
mod langfuse;
pub mod learn;
pub mod live;
mod matching;
pub mod memory;
pub mod operator;
mod plan;
mod receipt;
pub mod request;
mod routine_case;
mod routine_offer;
pub mod table;
pub mod text;
mod trace;

pub use binding::{Preview, Routine, RoutineKind};
pub use carry_model::{OpenAI, forwarded, openai, project_openai_config};
pub use execute::{Adapter, Applied, Step, execute};
pub use langfuse::{ExportError, Langfuse};
pub use plan::{Action, Cell, Change, Field, Plan, Proposal, Question, Target};
pub use receipt::{Receipt, receipt};
pub use routine_case::RoutineCase;
pub use routine_offer::{Executed, Prepared, RoutineOffer};
use trace::Usage;
pub use trace::{Approval, OfferExit, Trace};

pub use decision::{Context, DecisionError, Demonstration};
pub use matching::{ExampleFacts, Facts, MatchContext, Matcher};
use serde::{Deserialize, Serialize};

pub async fn decide(
    client: &OpenAI,
    model: &str,
    context: &Context,
) -> Result<Decision, DecisionError> {
    decision::decide_inner(client, model, context, &mut None).await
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
    feedback: trace::Resolution,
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
