use std::{collections::BTreeSet, future::Future, pin::Pin, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::time::{Instant, timeout_at};

mod openai;

pub use openai::OpenAiDecisionProvider;

const MAX_ITEMS: usize = 8;
const MAX_ID_BYTES: usize = 128;
const MAX_VALUE_BYTES: usize = 1024;
const MAX_RESPONSE_BYTES: usize = 4096;
const MAX_TIMEOUT_MS: u64 = 5000;

#[derive(Debug, Deserialize)]
#[serde(try_from = "StepConfig")]
pub struct DecisionStep {
    config: StepConfig,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StepConfig {
    branches: Vec<String>,
    required_signals: Vec<String>,
    timeout_ms: u64,
}

impl TryFrom<StepConfig> for DecisionStep {
    type Error = &'static str;

    fn try_from(config: StepConfig) -> Result<Self, Self::Error> {
        if !valid_id_list(&config.branches) {
            return Err("invalid decision branches");
        }
        if !valid_id_list(&config.required_signals) {
            return Err("invalid decision required_signals");
        }
        if !(1..=MAX_TIMEOUT_MS).contains(&config.timeout_ms) {
            return Err("invalid decision timeout_ms");
        }
        Ok(Self { config })
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub id: String,
    pub signal: String,
    pub value: Option<EvidenceValue>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum EvidenceValue {
    Text(String),
    Integer(i64),
    Boolean(bool),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionRequest {
    branches: Vec<String>,
    evidence: Vec<Evidence>,
}

impl DecisionRequest {
    pub fn branches(&self) -> &[String] {
        &self.branches
    }

    pub fn evidence(&self) -> &[Evidence] {
        &self.evidence
    }
}

#[derive(Debug)]
pub struct ProviderUnavailable;
pub type ProviderReply<'a> =
    Pin<Box<dyn Future<Output = Result<String, ProviderUnavailable>> + Send + 'a>>;

pub trait DecisionProvider: Send + Sync {
    fn decide<'a>(&'a self, request: &'a DecisionRequest) -> ProviderReply<'a>;
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionRecord {
    request: DecisionRequest,
    response: String,
}

impl DecisionRecord {
    pub fn new(request: DecisionRequest, response: String) -> Self {
        Self { request, response }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecisionOutcome {
    Selected {
        branch: String,
        evidence_ids: Vec<String>,
    },
    Hold(HoldReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldReason {
    Disabled,
    MissingEvidence,
    InvalidEvidence,
    Unavailable,
    Timeout,
    InvalidResponse,
    Abstained,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum ModelReply {
    Select {
        branch: String,
        evidence_ids: Vec<String>,
    },
    Abstain {
        evidence_ids: Vec<String>,
    },
}

impl DecisionStep {
    pub(crate) fn branches(&self) -> &[String] {
        &self.config.branches
    }

    pub(crate) fn requires(&self, signal: &str) -> bool {
        self.config
            .required_signals
            .iter()
            .any(|name| name == signal)
    }

    pub async fn evaluate(
        &self,
        evidence: &[Evidence],
        provider: Option<&dyn DecisionProvider>,
    ) -> DecisionOutcome {
        self.decide(evidence, provider)
            .await
            .unwrap_or_else(DecisionOutcome::Hold)
    }

    pub fn replay(&self, evidence: &[Evidence], record: &DecisionRecord) -> DecisionOutcome {
        self.request(evidence)
            .and_then(|request| {
                if request != record.request {
                    return Err(HoldReason::Unavailable);
                }
                validate_response(&request, &record.response)
            })
            .unwrap_or_else(DecisionOutcome::Hold)
    }

    async fn decide(
        &self,
        evidence: &[Evidence],
        provider: Option<&dyn DecisionProvider>,
    ) -> Result<DecisionOutcome, HoldReason> {
        let provider = provider.ok_or(HoldReason::Disabled)?;
        let request = self.request(evidence)?;
        let deadline = Instant::now() + Duration::from_millis(self.config.timeout_ms);
        let response = timeout_at(deadline, provider.decide(&request))
            .await
            .map_err(|_| HoldReason::Timeout)?;
        if Instant::now() >= deadline {
            return Err(HoldReason::Timeout);
        }
        validate_response(&request, &response.map_err(|_| HoldReason::Unavailable)?)
    }

    fn request(&self, evidence: &[Evidence]) -> Result<DecisionRequest, HoldReason> {
        if evidence.len() > MAX_ITEMS {
            return Err(HoldReason::InvalidEvidence);
        }
        let mut selected = Vec::new();
        for signal in &self.config.required_signals {
            let mut matching = evidence.iter().filter(|item| &item.signal == signal);
            let item = matching.next().ok_or(HoldReason::MissingEvidence)?;
            if matching.next().is_some() || !valid_id(&item.id) {
                return Err(HoldReason::InvalidEvidence);
            }
            match item.value.as_ref().ok_or(HoldReason::MissingEvidence)? {
                EvidenceValue::Text(text) if text.len() > MAX_VALUE_BYTES => {
                    return Err(HoldReason::InvalidEvidence);
                }
                EvidenceValue::Text(text) if text.trim().is_empty() => {
                    return Err(HoldReason::MissingEvidence);
                }
                _ => {}
            }
            selected.push(item.clone());
        }
        Ok(DecisionRequest {
            branches: self.config.branches.clone(),
            evidence: selected,
        })
    }
}

fn validate_response(
    request: &DecisionRequest,
    response: &str,
) -> Result<DecisionOutcome, HoldReason> {
    if response.len() > MAX_RESPONSE_BYTES {
        return Err(HoldReason::InvalidResponse);
    }
    let reply: ModelReply =
        serde_json::from_str(response).map_err(|_| HoldReason::InvalidResponse)?;
    let (branch, evidence_ids) = match reply {
        ModelReply::Select {
            branch,
            evidence_ids,
        } => (Some(branch), evidence_ids),
        ModelReply::Abstain { evidence_ids } => (None, evidence_ids),
    };
    if (!evidence_ids.is_empty() && !valid_id_list(&evidence_ids))
        || evidence_ids
            .iter()
            .any(|id| !request.evidence.iter().any(|item| &item.id == id))
    {
        return Err(HoldReason::InvalidResponse);
    }
    let branch = branch.ok_or(HoldReason::Abstained)?;
    if evidence_ids.is_empty() || !request.branches.contains(&branch) {
        return Err(HoldReason::InvalidResponse);
    }
    Ok(DecisionOutcome::Selected {
        branch,
        evidence_ids,
    })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn valid_id_list(ids: &[String]) -> bool {
    let mut unique = BTreeSet::new();
    !ids.is_empty()
        && ids.len() <= MAX_ITEMS
        && ids.iter().all(|id| valid_id(id) && unique.insert(id))
}
