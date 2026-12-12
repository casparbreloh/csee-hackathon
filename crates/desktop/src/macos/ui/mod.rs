mod draw;
mod ghost;
mod keys;
mod preview;
mod text;

pub(crate) use self::{
    draw::{linger, show},
    ghost::{Area, ghost, ghost_cells, note},
    keys::{accept, frontmost, hold, hold_keys},
    preview::preview,
    text::ghost_text,
};
use carry_agent::{Applied, Change, Plan, Question, Target, receipt};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Tone {
    Offer,
    Ask,
    Done,
    Problem,
}

pub(crate) struct Card {
    pub(crate) title: String,
    pub(crate) items: Vec<String>,
    pub(crate) lines: Vec<String>,
    pub(crate) badge: String,
    pub(crate) tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Pick {
    Primary,
    Alternative,
    All,
}

const WIDTH: f64 = 420.;
const TITLE_CHARS: usize = 44;
const LINE_CHARS: usize = 64;
const TITLE_ROWS: usize = 2;

pub(crate) fn wrap(text: &str, limit: usize, rows: usize) -> Vec<String> {
    let mut wrapped: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match wrapped.last_mut() {
            Some(row) if row.chars().count() + 1 + word.chars().count() <= limit => {
                row.push(' ');
                row.push_str(word);
            }
            _ => wrapped.push(word.to_owned()),
        }
    }
    if wrapped.len() > rows {
        let rest = wrapped.split_off(rows - 1).join(" ");
        wrapped.push(clip(&rest, limit));
    }
    wrapped
}

pub(crate) fn listed(change: &Change) -> String {
    format!("{} · {}", change.app, change.summary)
}

pub(crate) fn shown(change: &Change) -> Option<String> {
    match &change.target {
        Target::Cells { values, .. } => values.first().map(|cell| cell.value.clone()),
        Target::Text { fields } => fields.first().map(|field| field.value.clone()),
        Target::File { .. } => None,
    }
}

pub(crate) fn clip(text: &str, limit: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= limit {
        return flat;
    }
    let kept: String = flat.chars().take(limit - 1).collect();
    format!("{}…", kept.trim_end())
}

impl Card {
    pub(crate) fn offer(plan: &Plan) -> Self {
        let runs = match plan.runs {
            0 => None,
            1 => Some("matched 1 past run".to_owned()),
            n => Some(format!("matched {n} past runs")),
        };
        let mut lines = Vec::new();
        if !plan.reason.is_empty() {
            lines.push(plan.reason.clone());
        }
        lines.extend(runs);
        let mut keys = String::from("Esc dismiss");
        if let Some(alternative) = &plan.alternative {
            keys = format!("⌥⇥ {} instead · {keys}", alternative.title());
        }
        lines.push(keys);
        Self {
            title: plan.action.title(),
            items: plan.changes.iter().map(listed).collect(),
            lines,
            badge: "Tab ⇥".into(),
            tone: Tone::Offer,
        }
    }

    pub(crate) fn ask(question: &Question) -> Self {
        Self {
            title: question.question.clone(),
            items: Vec::new(),
            lines: question
                .options
                .iter()
                .enumerate()
                .map(|(i, option)| format!("{}  {option}", i + 1))
                .collect(),
            badge: "?".into(),
            tone: Tone::Ask,
        }
    }

    pub(crate) fn applied<E: std::fmt::Display>(
        changes: &[Change],
        applied: &[Applied<E>],
    ) -> Self {
        let receipt = receipt(changes, applied);
        Self {
            title: receipt.title,
            items: receipt.lines,
            lines: Vec::new(),
            badge: if receipt.verified { "✓" } else { "!" }.into(),
            tone: if receipt.verified {
                Tone::Done
            } else {
                Tone::Problem
            },
        }
    }

    pub(crate) fn receipt(message: &str, verified: bool) -> Self {
        Self {
            title: message.into(),
            items: Vec::new(),
            lines: Vec::new(),
            badge: if verified { "✓" } else { "!" }.into(),
            tone: if verified { Tone::Done } else { Tone::Problem },
        }
    }
}
