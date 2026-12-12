mod draw;
mod ghost;
mod keys;
mod preview;
mod text;

pub(crate) use self::draw::{fits, label, panel, rgb};
pub(crate) use self::{
    draw::{linger, show},
    ghost::{Area, ghost, ghost_cells, note, warm},
    keys::{accept, front_bundle, frontmost, hold, hold_keys, in_front},
    preview::{preview, preview_anchor, suggest},
    text::ghost_text,
};
use carry_agent::{Applied, Change, Plan, Question, Target, receipt};
use carry_desktop::preview::LINE_CHARS;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Tone {
    Offer,
    Preview,
    Ask,
    Done,
    Problem,
}

pub(crate) struct Card {
    pub(crate) title: String,
    pub(crate) items: Vec<String>,
    pub(crate) lines: Vec<String>,
    pub(crate) badge: &'static str,
    pub(crate) tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Pick {
    Primary,
    Alternative,
    All,
    Dismissed,
    TimedOut,
    Interrupted,
}

const WIDTH: f64 = 420.;
const TITLE_CHARS: usize = 44;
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
    let guessed = match &change.target {
        Target::Cells { values, .. } => values.iter().any(|cell| cell.guessed),
        Target::Text { fields } => fields.iter().any(|field| field.guessed),
        Target::File { .. } => false,
    };
    let mark = if guessed { "? " } else { "" };
    format!("{mark}{} · {}", change.app, change.summary)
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
        let mut card = Self::plan(plan, plan.changes.iter().map(listed).collect());
        card.badge = "Tab ⇥";
        card.tone = Tone::Offer;
        card.lines.push(match &plan.alternative {
            Some(action) => format!("⌥⇥ {} instead · Esc dismiss", action.title()),
            None => "Esc dismiss".into(),
        });
        card
    }

    pub(crate) fn plan(plan: &Plan, items: Vec<String>) -> Self {
        Self::preview(plan.action.title(), items, &plan.reason, plan.runs)
    }

    pub(crate) fn preview(title: String, items: Vec<String>, reason: &str, runs: usize) -> Self {
        let runs = match runs {
            0 => None,
            1 => Some("matched 1 past run".to_owned()),
            n => Some(format!("matched {n} past runs")),
        };
        let mut lines = Vec::new();
        if !reason.is_empty() {
            lines.push(reason.to_owned());
        }
        lines.extend(runs);
        Self {
            title,
            items,
            lines,
            badge: "Preview",
            tone: Tone::Preview,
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
            badge: "?",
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
            badge: if receipt.verified { "✓" } else { "!" },
            tone: if receipt.verified {
                Tone::Done
            } else {
                Tone::Problem
            },
        }
    }

    pub(crate) fn receipt(message: impl Into<String>, verified: bool) -> Self {
        Self {
            title: message.into(),
            items: Vec::new(),
            lines: Vec::new(),
            badge: if verified { "✓" } else { "!" },
            tone: if verified { Tone::Done } else { Tone::Problem },
        }
    }
}
