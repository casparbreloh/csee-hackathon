use crate::{Plan, Proposal, Routine, decision::visible, plan::object};
use serde::Deserialize;

pub struct RoutineCase {
    pub context: Routine,
    pub expected: Option<Plan>,
    pub source_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    context: Routine,
    #[serde(deserialize_with = "object")]
    expected: Proposal,
    #[serde(default, deserialize_with = "citation")]
    source_id: Option<String>,
}

fn citation<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    let id = String::deserialize(input)?;
    if !visible(&id) {
        return Err(serde::de::Error::custom("invalid source ID"));
    }
    Ok(Some(id))
}

impl RoutineCase {
    pub fn from_json(bytes: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Named(#[serde(deserialize_with = "object")] Fixture);
        let Named(Fixture {
            context,
            expected,
            source_id,
        }) = serde_json::from_slice(bytes).ok()?;
        let expected = match expected {
            Proposal::Wait {} if source_id.is_none() => None,
            Proposal::Offer(plan) if !plan.changes.is_empty() => Some(plan),
            _ => return None,
        };
        Some(Self {
            context,
            expected,
            source_id,
        })
    }
}
