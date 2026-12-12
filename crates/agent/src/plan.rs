use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "branch", rename_all = "snake_case", deny_unknown_fields)]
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

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    pub column: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub guessed: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub guessed: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Cells {
        table: String,
        row: String,
        values: Vec<Cell>,
    },
    Text {
        fields: Vec<Field>,
    },
    File {
        name: String,
        from: String,
        to: String,
    },
}

impl Target {
    pub fn in_place(&self) -> bool {
        matches!(self, Target::Cells { .. } | Target::Text { .. })
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub app: String,
    pub summary: String,
    pub target: Target,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
pub struct Question {
    pub question: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Proposal {
    Wait {},
    Ask(Question),
    Offer(Plan),
}

impl Plan {
    pub fn in_place(&self) -> Option<(&Change, Vec<&Change>)> {
        let ghost = self
            .changes
            .iter()
            .position(|change| change.target.in_place())?;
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
