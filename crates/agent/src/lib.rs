mod decision;

pub use decision::{Context, DecisionError, decide};
pub use rig_core::providers::openai::OpenAI;
use serde::{Deserialize, Serialize};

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
    Ask { question: String },
    Offer(Offer),
}

#[derive(Debug, Serialize)]
pub struct Offer {
    request: Request,
    destination: &'static str,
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

#[derive(Debug, PartialEq, Serialize)]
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
        self.destination
    }

    pub fn accept<D: PurchaseDesk>(self, desk: &mut D) -> Result<Outcome, D::Error> {
        if !desk.move_if_current(&self.request, self.destination)? {
            return Ok(Outcome::ContextChanged);
        }
        let verified = matches!(desk.read_request(&self.request.id),
            Ok(Some(row)) if row.id == self.request.id && row.in_queue(self.destination));
        Ok(if verified {
            Outcome::Verified
        } else {
            Outcome::Unverified
        })
    }
}
