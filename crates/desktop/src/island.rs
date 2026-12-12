use crate::{marker::Rect, talk::Key};
use carry_agent::{
    Change, Target,
    memory::Rule,
    request::{Focus, Request, Said, parse},
};
use std::collections::VecDeque;

pub const DONE_MS: u64 = 1_000;
pub const SAID_MS: u64 = 4_000;
pub const CHOICES: usize = 9;

#[derive(Default)]
pub struct ChatFocus {
    owner: Option<i32>,
    draft: String,
}

impl ChatFocus {
    pub fn open(&mut self, owner: Option<i32>) -> String {
        self.owner = owner;
        std::mem::take(&mut self.draft)
    }

    pub fn left(
        &mut self,
        current: Option<i32>,
        key: bool,
        outside_click: bool,
        draft: impl FnOnce() -> String,
    ) -> bool {
        self.owner = self.owner.or(current);
        let switched = current.is_some() && self.owner != current;
        if key && !outside_click && !switched {
            return false;
        }
        self.draft = draft();
        true
    }
}

pub struct QuestionKeys {
    owner: Option<i32>,
    choices: usize,
}

impl QuestionKeys {
    pub fn new(owner: Option<i32>, choices: usize) -> Self {
        Self { owner, choices }
    }

    pub fn press(&mut self, current: Option<i32>, key: Option<char>, plain: bool) -> Option<char> {
        let owner = self.owner.take()?;
        let key = key?;
        let offered = key == '\u{1b}'
            || key
                .to_digit(10)
                .is_some_and(|digit| (1..=self.choices.min(CHOICES)).contains(&(digit as usize)));
        (plain && current == Some(owner) && offered).then_some(key)
    }
}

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
pub const TURNS: usize = 6;
const PRIVACY: &str = "x-apple.systempreferences:com.apple.preference.security?";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    pub frame: Rect,
    pub top_inset: f64,
    pub menu_bar: f64,
    pub notch: Option<(f64, f64)>,
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Microphone,
    Dictation,
    InputMonitoring,
}

impl Pane {
    pub fn url(self) -> String {
        match self {
            Self::Microphone => format!("{PRIVACY}Privacy_Microphone"),
            Self::InputMonitoring => format!("{PRIVACY}Privacy_ListenEvent"),
            Self::Dictation => {
                "x-apple.systempreferences:com.apple.Keyboard-Settings.extension".into()
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Miss {
    Silence,
    Failed(String),
    Unknown(String),
    Unselected,
    Offline(String),
}

impl Miss {
    pub fn line(&self) -> String {
        match self {
            Self::Silence => "I didn’t hear anything — check Microphone, Speech Recognition and Dictation language".into(),
            Self::Failed(error) => error.clone(),
            Self::Unknown(heard) => format!(
                "I heard “{heard}” but don’t know what to do — try “set Queue to Vendor review”"
            ),
            Self::Unselected => "Select rows first".into(),
            Self::Offline(language) => format!("Download {language} under Keyboard → Dictation"),
        }
    }

    pub fn pane(&self) -> Option<Pane> {
        match self {
            Self::Silence => Some(Pane::Microphone),
            Self::Offline(_) => Some(Pane::Dictation),
            _ => None,
        }
    }

    pub fn word(&self) -> &'static str {
        match self {
            Self::Silence => "silence",
            Self::Failed(_) => "failed",
            Self::Unknown(_) => "not understood",
            Self::Unselected => "nothing selected",
            Self::Offline(_) => "offline speech missing",
        }
    }
}

pub fn language(locale: &str) -> String {
    match locale {
        "en-US" => "English (US)",
        "en-GB" => "English (UK)",
        "de-DE" => "German (Germany)",
        other => other,
    }
    .to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    You(String),
    Answer(Vec<String>),
    Question {
        question: String,
        options: Vec<String>,
    },
    Reply(String),
    Missed(Miss),
    Done {
        line: String,
        verified: bool,
    },
    Pending,
}

impl Turn {
    pub fn carry(&self) -> bool {
        !matches!(self, Self::You(_))
    }

    pub fn word(&self) -> &'static str {
        match self {
            Self::You(_) => "you",
            Self::Answer(_) => "answer",
            Self::Question { .. } => "question",
            Self::Reply(_) => "reply",
            Self::Missed(_) => "miss",
            Self::Done { .. } => "done",
            Self::Pending => "thinking",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    turns: VecDeque<Turn>,
}

impl History {
    pub fn push(&mut self, turn: Turn) {
        self.turns.push_back(turn);
        while self.turns.len() > TURNS {
            self.turns.pop_front();
        }
    }

    pub fn turns(&self) -> impl ExactSizeIterator<Item = &Turn> {
        self.turns.iter()
    }

    pub fn last(&self) -> Option<&Turn> {
        self.turns.back()
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    pub fn clear(&mut self) {
        self.turns.clear();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hint {
    Talk(String),
    Allow(String),
}

impl Hint {
    pub fn line(&self) -> &str {
        match self {
            Self::Talk(line) | Self::Allow(line) => line,
        }
    }

    pub fn pane(&self) -> Option<Pane> {
        match self {
            Self::Talk(_) => None,
            Self::Allow(_) => Some(Pane::InputMonitoring),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Tap,
    Menu,
    Click,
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
    Replied(String),
    Missed(Miss),
    Done {
        line: String,
        verified: bool,
    },
    Working {
        step: usize,
        action: String,
    },
    Waiting {
        question: String,
    },
}

pub fn working_line(step: usize, action: &str) -> String {
    match step {
        0 => action.trim().to_owned(),
        step => format!("Step {step} · {}", action.trim()),
    }
}

pub fn waiting_line(question: &str) -> String {
    format!("Waiting for you: {}", question.trim())
}

pub const APPROVE: &str = "Approve";
pub const STOP: &str = "Stop";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobAnswer {
    Approve,
    Stop,
}

pub fn job_options(view: &View) -> Vec<String> {
    match view {
        View::Waiting { .. } => vec![APPROVE.into(), STOP.into()],
        View::Working { .. } => vec![STOP.into()],
        _ => Vec::new(),
    }
}

pub fn job_choice(view: &View, choice: usize) -> Option<JobAnswer> {
    match job_options(view).get(choice).map(String::as_str) {
        Some(APPROVE) => Some(JobAnswer::Approve),
        Some(STOP) => Some(JobAnswer::Stop),
        _ => None,
    }
}

pub fn listened(view: &View, chatting: bool) -> usize {
    match view {
        View::Question { options, .. } if !chatting => options.len(),
        _ => 0,
    }
}

#[derive(Debug)]
pub struct Island {
    view: View,
    chat: bool,
    active: bool,
    since_ms: u64,
    history: History,
    key: &'static str,
    hears: bool,
    hovered: bool,
    progress: Option<(usize, usize)>,
}

impl Island {
    pub fn new(active: bool) -> Self {
        Self {
            view: View::Compact,
            chat: false,
            active,
            since_ms: 0,
            history: History::default(),
            key: "right ⌥",
            hears: true,
            hovered: false,
            progress: None,
        }
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn clear(&mut self) {
        self.history.clear();
    }

    pub fn hear_key(&mut self, hears: bool, key: &'static str) {
        self.hears = hears;
        self.key = key;
    }

    pub fn hint(&self) -> Hint {
        if self.hears {
            Hint::Talk(format!("hold {} to talk", self.key))
        } else {
            Hint::Allow(format!("Allow Input Monitoring to use {}", self.key))
        }
    }

    pub fn enter(&mut self, entry: Entry) {
        match entry {
            Entry::Tap => self.tap(),
            Entry::Menu | Entry::Click => self.open(),
        }
    }

    pub fn open(&mut self) {
        if !matches!(self.view, View::Listening { .. } | View::Thinking { .. }) {
            self.chat = true;
        }
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn chatting(&self) -> bool {
        self.chat
    }

    pub fn expanded(&self) -> bool {
        self.chat || self.view != View::Compact
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn hover(&mut self, over: bool) {
        self.hovered = over;
    }

    pub fn hovering(&self) -> bool {
        self.hovered && !self.chat && self.view == View::Compact
    }

    pub fn background(&mut self, progress: Option<(usize, usize)>) {
        self.progress = progress;
    }

    pub fn progress(&self) -> Option<(usize, usize)> {
        self.progress
    }

    pub fn activate(&mut self, active: bool) {
        self.active = active;
    }

    pub fn tap(&mut self) {
        let said = matches!(
            self.view,
            View::Compact | View::Replied(_) | View::Missed(_) | View::Done { .. }
        );
        if said && !self.chat {
            self.chat = true;
        } else {
            self.escape();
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
        let asked = text.trim().to_owned();
        self.history.push(Turn::You(asked.clone()));
        self.view = View::Thinking { asked };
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
        self.history.push(Turn::Answer(lines.clone()));
        self.view = View::Answer { lines };
    }

    pub fn ask(&mut self, question: &str, mut options: Vec<String>) {
        options.truncate(CHOICES);
        self.history.push(Turn::Question {
            question: question.to_owned(),
            options: options.clone(),
        });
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

    pub fn pick(&self, text: &str) -> Option<usize> {
        let View::Question { options, .. } = &self.view else {
            return None;
        };
        let text = text.trim();
        text.parse::<usize>()
            .ok()
            .filter(|number| (1..=options.len()).contains(number))
            .map(|number| number - 1)
            .or_else(|| {
                options
                    .iter()
                    .position(|option| option.eq_ignore_ascii_case(text))
            })
    }

    pub fn key(&mut self, typed: char) -> Option<String> {
        let digit = typed.to_digit(10).filter(|digit| *digit > 0)?;
        self.choose(digit as usize - 1)
    }

    pub fn miss(&mut self, miss: Miss, now_ms: u64) {
        self.history.push(Turn::Missed(miss.clone()));
        self.view = View::Missed(miss);
        self.since_ms = now_ms;
    }

    pub fn reply(&mut self, text: &str, now_ms: u64) {
        self.history.push(Turn::Reply(text.to_owned()));
        self.view = View::Replied(text.to_owned());
        self.since_ms = now_ms;
    }

    pub fn settled(&mut self, line: &str, verified: bool, now_ms: u64) {
        self.history.push(Turn::Done {
            line: line.to_owned(),
            verified,
        });
        self.view = View::Done {
            line: line.to_owned(),
            verified,
        };
        self.since_ms = now_ms;
    }

    pub fn working(&mut self, step: usize, action: &str) {
        self.chat = false;
        self.view = View::Working {
            step,
            action: action.trim().to_owned(),
        };
    }

    pub fn waiting(&mut self, question: &str) {
        let turn = Turn::Question {
            question: waiting_line(question),
            options: Vec::new(),
        };
        if self.history.last() != Some(&turn) {
            self.history.push(turn);
        }
        self.chat = false;
        self.view = View::Waiting {
            question: question.trim().to_owned(),
        };
    }

    pub fn dismissed(&mut self) {
        self.view = View::Compact;
    }

    pub fn escape(&mut self) {
        self.chat = false;
        self.view = View::Compact;
    }

    pub fn toggle(&mut self) -> bool {
        let busy = !self.chat
            && matches!(
                self.view,
                View::Listening { .. }
                    | View::Thinking { .. }
                    | View::Working { .. }
                    | View::Waiting { .. }
            );
        if busy {
            return false;
        }
        if self.expanded() {
            let open = self.chat || matches!(self.view, View::Question { .. });
            self.escape();
            return open;
        }
        self.open();
        false
    }

    pub fn tick(&mut self, now_ms: u64) -> bool {
        if self.chat {
            return false;
        }
        let lasts = match self.view {
            View::Done { .. } => DONE_MS,
            View::Missed(_) | View::Replied(_) => SAID_MS,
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
    let moves = changes
        .iter()
        .map(|change| match &change.target {
            Target::File { from, to, .. } => Some((from, to)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>();
    if let Some(moves) = moves
        && let [(from, to), rest @ ..] = &moves[..]
        && !rest.is_empty()
        && rest.iter().all(|(f, t)| f == from && t == to)
    {
        return vec![
            format!("Move {} files to {to}", moves.len()),
            format!("{from} · {app}"),
        ];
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
    let first = match rule {
        Rule::Never { .. } => "Never suggest this",
        _ => "Remember this rule",
    };
    vec![first.to_owned(), rule.describe()]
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
