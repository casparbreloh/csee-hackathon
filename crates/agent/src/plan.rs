use crate::Context;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "branch", rename_all = "snake_case")]
pub enum Action {
    Route { item: String, destination: String },
    FollowUp { item: String, date: String },
    Remind { item: String, draft: String },
}

impl Action {
    pub fn item(&self) -> &str {
        match self {
            Action::Route { item, .. }
            | Action::FollowUp { item, .. }
            | Action::Remind { item, .. } => item,
        }
    }

    pub fn title(&self) -> String {
        match self {
            Action::Route { item, destination } => format!("Move {item} to {destination}"),
            Action::FollowUp { item, date } => format!("Schedule follow-up for {item} on {date}"),
            Action::Remind { item, .. } => format!("Draft a reminder for {item}"),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Change {
    pub app: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Plan {
    pub action: Action,
    pub reason: String,
    pub runs: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternative: Option<Action>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Question {
    pub question: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Proposal {
    Wait,
    Ask(Question),
    Offer(Plan),
}

impl Plan {
    pub fn in_place(&self) -> Option<(&Change, Vec<&Change>)> {
        let ghost = self
            .changes
            .iter()
            .position(|change| change.value.is_some())?;
        let also = self
            .changes
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != ghost)
            .map(|(_, change)| change)
            .collect();
        Some((&self.changes[ghost], also))
    }
}

impl Context {
    pub fn runs_to(&self, destination: &str) -> usize {
        let destination = destination.trim().to_lowercase();
        if destination.is_empty() {
            return 0;
        }
        self.demonstrations
            .iter()
            .filter(|example| example.result.queue.trim().to_lowercase() == destination)
            .map(|example| example.result.id.as_str())
            .collect::<HashSet<_>>()
            .len()
    }
}
