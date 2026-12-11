mod credentials;
mod decision;
mod execute;
mod langfuse;
mod plan;
mod trace;

pub use credentials::{openai_client, project_openai_config};
pub use execute::Applied;
pub use langfuse::{ExportError, Langfuse};
pub use plan::{Action, Change, Plan, Proposal, Question};
pub use trace::Trace;
use trace::Usage;

pub use decision::{Context, DecisionError, Demonstration};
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
        self.queue.trim().eq_ignore_ascii_case(name)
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
            Decision::Wait => Proposal::Wait,
            Decision::Ask(question) => Proposal::Ask(question.clone()),
            Decision::Offer(offer) => Proposal::Offer(offer.plan()),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Offer {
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

    pub fn accept<D: PurchaseDesk>(self, desk: &mut D) -> Result<Outcome, D::Error> {
        if !desk.move_if_current(&self.request, &self.destination)? {
            return Ok(Outcome::ContextChanged);
        }
        let verified = matches!(desk.read_request(&self.request.id),
            Ok(Some(row)) if row.id == self.request.id && row.queue == self.destination);
        Ok(if verified {
            Outcome::Verified
        } else {
            Outcome::Unverified
        })
    }
}
