use crate::{marker::Rect, talk::Key};
use carry_agent::{
    Change, Target,
    memory::Rule,
    request::{Focus, Request, Said, parse},
};

pub const GAP: f64 = 6.;
pub const RADIUS: f64 = 14.;
pub const BACKGROUND: u32 = 0x111317;
pub const SECONDARY: u32 = 0x9aa0b2;
pub const DONE_MS: u64 = 2_400;
pub const UNCLEAR_MS: u64 = 1_800;
pub const CHOICES: usize = 9;
pub const FORGET_ALL: &str = "Forget all";
const FORGET: &str = "✕ ";
const RECALLS: [&str; 6] = [
    "what do you remember",
    "carry remembers",
    "show memory",
    "what have you remembered",
    "forget",
    "vergiss",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    pub frame: Rect,
    pub top_inset: f64,
    pub menu_bar: f64,
    pub notch: Option<(f64, f64)>,
}

pub fn place(display: &Display, width: f64, height: f64) -> Rect {
    let frame = display.frame;
    let (centre, width, top) = match display.notch {
        Some((left, right)) if display.top_inset > 0. && right > left => (
            (left + right) / 2.,
            width.max(right - left),
            display.top_inset,
        ),
        _ => (frame.x + frame.width / 2., width, display.menu_bar),
    };
    let width = width.min(frame.width);
    let x = (centre - width / 2.)
        .max(frame.x)
        .min(frame.x + frame.width - width);
    Rect {
        x,
        y: frame.y + top + GAP,
        width,
        height,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    Compact,
    Listening {
        partial: String,
    },
    Thinking {
        asked: String,
    },
    Answer {
        lines: Vec<String>,
    },
    Question {
        question: String,
        options: Vec<String>,
    },
    Unclear,
    Done {
        line: String,
        verified: bool,
    },
}

#[derive(Debug)]
pub struct Island {
    view: View,
    chat: bool,
    active: bool,
    drawing: bool,
    since_ms: u64,
}

impl Island {
    pub fn new(active: bool) -> Self {
        Self {
            view: View::Compact,
            chat: false,
            active,
            drawing: false,
            since_ms: 0,
        }
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn chatting(&self) -> bool {
        self.chat
    }

    pub fn drawing(&self) -> bool {
        self.drawing
    }

    pub fn expanded(&self) -> bool {
        self.chat || self.view != View::Compact
    }

    pub fn caption(&self) -> &'static str {
        if self.drawing {
            "Carry · drawing"
        } else if self.active {
            "Carry · watching"
        } else {
            "Carry · paused"
        }
    }

    pub fn activate(&mut self, active: bool) {
        self.active = active;
    }

    pub fn draw(&mut self, drawing: bool) {
        self.drawing = drawing;
    }

    pub fn tap(&mut self) {
        if self.expanded() {
            self.escape();
        } else {
            self.chat = true;
        }
    }

    pub fn press(&mut self, key: Key) {
        match key {
            Key::Tap => self.tap(),
            Key::Hold => self.listen(),
        }
    }

    pub fn listen(&mut self) {
        self.chat = false;
        self.view = View::Listening {
            partial: String::new(),
        };
    }

    pub fn partial(&mut self, text: &str) {
        if let View::Listening { partial } = &mut self.view {
            text.clone_into(partial);
        }
    }

    pub fn heard(&mut self, text: &str) {
        self.chat = false;
        self.view = View::Thinking {
            asked: text.trim().to_owned(),
        };
    }

    pub fn send(&mut self, text: &str) -> Option<String> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        self.heard(text);
        Some(text.to_owned())
    }

    pub fn answer(&mut self, lines: Vec<String>) {
        self.view = View::Answer { lines };
    }

    pub fn ask(&mut self, question: &str, mut options: Vec<String>) {
        options.truncate(CHOICES);
        self.chat = false;
        self.view = View::Question {
            question: question.to_owned(),
            options,
        };
    }

    pub fn choose(&mut self, index: usize) -> Option<String> {
        let View::Question { options, .. } = &self.view else {
            return None;
        };
        let chosen = options.get(index)?.clone();
        self.heard(&chosen);
        Some(chosen)
    }

    pub fn key(&mut self, typed: char) -> Option<String> {
        let digit = typed.to_digit(10).filter(|digit| *digit > 0)?;
        self.choose(digit as usize - 1)
    }

    pub fn unclear(&mut self, now_ms: u64) {
        self.chat = false;
        self.view = View::Unclear;
        self.since_ms = now_ms;
    }

    pub fn settled(&mut self, line: &str, verified: bool, now_ms: u64) {
        self.chat = false;
        self.view = View::Done {
            line: line.to_owned(),
            verified,
        };
        self.since_ms = now_ms;
    }

    pub fn dismissed(&mut self) {
        self.view = View::Compact;
    }

    pub fn escape(&mut self) {
        self.chat = false;
        self.view = View::Compact;
    }

    pub fn tick(&mut self, now_ms: u64) -> bool {
        let lasts = match self.view {
            View::Done { .. } => DONE_MS,
            View::Unclear => UNCLEAR_MS,
            _ => return false,
        };
        if now_ms.saturating_sub(self.since_ms) < lasts {
            return false;
        }
        self.view = View::Compact;
        true
    }
}

pub fn answer(changes: &[Change]) -> Vec<String> {
    let Some(first) = changes.first() else {
        return Vec::new();
    };
    let app = first.app.clone();
    let cells = changes
        .iter()
        .map(|change| match &change.target {
            Target::Cells { row, values, .. } if values.len() == 1 => {
                Some((row.as_str(), &values[0].column, &values[0].value))
            }
            _ => None,
        })
        .collect::<Option<Vec<_>>>();
    if let Some(cells) = cells
        && let [(row, column, value), rest @ ..] = &cells[..]
    {
        if rest.is_empty() {
            return vec![format!("Set {row}'s {column} to {value}"), app];
        }
        if rest.iter().all(|(_, c, v)| c == column && v == value) {
            return vec![
                format!("Set {} rows to {value}", cells.len()),
                format!("{column} · {app}"),
            ];
        }
    }
    let line = match &first.target {
        Target::Text { fields } => match &fields[..] {
            [field] => format!("Fill {} with {}", field.label, field.value),
            _ => format!("Fill {} fields", fields.len()),
        },
        Target::File { name, to, .. } => format!("Move {name} to {to}"),
        Target::Cells { .. } => first.summary.clone(),
    };
    if changes.len() == 1 {
        vec![line, app]
    } else {
        vec![format!("{line} and {} more", changes.len() - 1), app]
    }
}

pub fn remembered(rule: &Rule) -> Vec<String> {
    match rule {
        Rule::Cells {
            app,
            table,
            when,
            column,
            value,
        } => vec![
            format!("Remember {} → {value}", when.value),
            format!("{} → {column} · {table} · {app}", when.column),
        ],
        Rule::Never {
            app,
            table,
            column,
            value,
            ..
        } => vec![
            format!("Never suggest {value}"),
            format!("{column} · {table} · {app}"),
        ],
        Rule::Form { app, label, value } => {
            vec![format!("Remember {label} → {value}"), app.clone()]
        }
        Rule::File { app, from, to } => {
            vec![format!("Remember {from} → {to}"), format!("Files · {app}")]
        }
    }
}

pub fn recalls(text: &str) -> bool {
    let text = folded(text);
    let text = text.trim_end_matches(['?', '.', '!']);
    RECALLS.iter().any(|phrase| text.starts_with(phrase))
}

pub fn remembers(rules: &[String]) -> (String, Vec<String>) {
    if rules.is_empty() {
        return ("Carry remembers nothing yet".into(), Vec::new());
    }
    let mut options = rules
        .iter()
        .take(CHOICES - 1)
        .map(|rule| format!("{FORGET}{rule}"))
        .collect::<Vec<_>>();
    options.push(FORGET_ALL.into());
    ("Carry remembers · pick one to forget".into(), options)
}

pub fn forgotten(option: &str, rules: &[String]) -> Option<Option<usize>> {
    if option == FORGET_ALL {
        return Some(None);
    }
    let rule = option.strip_prefix(FORGET)?;
    rules.iter().position(|kept| kept == rule).map(Some)
}

pub fn ask(text: &str, focus: Focus, session: &str, at_ms: u64) -> Request {
    Request {
        transcript: text.trim().to_owned(),
        focus,
        session_id: session.to_owned(),
        at_ms,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Ready(Focus),
    Question {
        question: String,
        options: Vec<String>,
        focus: Focus,
    },
}

impl Asked {
    pub fn choose(focus: Focus, chosen: &str) -> Focus {
        match focus {
            Focus::Table {
                app,
                table,
                columns,
                rows,
                ..
            } => Focus::Table {
                app,
                table,
                columns,
                rows,
                column: Some(chosen.to_owned()),
            },
            other => other,
        }
    }
}

fn folded(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn names(target: &str, column: &str) -> bool {
    let column = folded(column);
    let words = folded(target);
    let words = words.split(' ').collect::<Vec<_>>();
    !column.is_empty()
        && words
            .windows(column.split(' ').count())
            .any(|run| run.join(" ") == column)
}

pub fn clarify(focus: Focus, transcript: &str, grid: Option<&[Vec<String>]>) -> Asked {
    let Focus::Table {
        columns,
        column: None,
        ..
    } = &focus
    else {
        return Asked::Ready(focus);
    };
    let Said::Set { target, value } = parse(transcript) else {
        return Asked::Ready(focus);
    };
    let named = columns.iter().skip(1);
    if target
        .as_deref()
        .is_some_and(|target| named.clone().any(|column| names(target, column)))
    {
        return Asked::Ready(focus);
    }
    let wanted = folded(&value);
    let holding = named
        .clone()
        .enumerate()
        .filter(|(at, _)| {
            grid.is_some_and(|grid| {
                grid.iter()
                    .skip(1)
                    .any(|cells| cells.get(at + 1).is_some_and(|cell| folded(cell) == wanted))
            })
        })
        .map(|(_, column)| column.trim().to_owned())
        .collect::<Vec<_>>();
    if let [only] = &holding[..] {
        let only = only.clone();
        return Asked::Ready(Asked::choose(focus, &only));
    }
    let mut options = if holding.is_empty() {
        named
            .map(|column| column.trim().to_owned())
            .filter(|column| !column.is_empty())
            .collect()
    } else {
        holding
    };
    options.truncate(CHOICES);
    Asked::Question {
        question: format!("Which column gets {value}?"),
        options,
        focus,
    }
}
