use carry_agent::request::Focus;
use std::path::{Component, Path};

pub const HOLD_MS: u64 = 250;
pub const KEY_SETTING: &str = "TalkKey";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Tap,
    Hold,
}

#[derive(Debug, Default)]
pub struct Press {
    since: Option<u64>,
    held: bool,
}

impl Press {
    pub fn down(&mut self, at_ms: u64) -> bool {
        if self.since.is_some() {
            return false;
        }
        self.since = Some(at_ms);
        self.held = false;
        true
    }

    pub fn pressed(&self) -> bool {
        self.since.is_some()
    }

    pub fn held(&mut self, now_ms: u64) -> bool {
        match self.since {
            Some(since) if !self.held && now_ms.saturating_sub(since) >= HOLD_MS => {
                self.held = true;
                true
            }
            _ => false,
        }
    }

    pub fn up(&mut self, at_ms: u64) -> Option<Key> {
        let since = self.since.take()?;
        let held = std::mem::take(&mut self.held) || at_ms.saturating_sub(since) >= HOLD_MS;
        Some(if held { Key::Hold } else { Key::Tap })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkKey {
    RightOption,
    RightCommand,
    RightControl,
    Function,
}

impl TalkKey {
    pub const ALL: [Self; 4] = [
        Self::RightOption,
        Self::RightCommand,
        Self::RightControl,
        Self::Function,
    ];

    pub fn setting(stored: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|key| stored.map(str::trim) == Some(key.name()))
            .unwrap_or(Self::RightOption)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::RightOption => "right-option",
            Self::RightCommand => "right-command",
            Self::RightControl => "right-control",
            Self::Function => "fn",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::RightOption => "right ⌥",
            Self::RightCommand => "right ⌘",
            Self::RightControl => "right ⌃",
            Self::Function => "fn",
        }
    }

    pub fn code(self) -> u16 {
        match self {
            Self::RightOption => 61,
            Self::RightCommand => 54,
            Self::RightControl => 62,
            Self::Function => 63,
        }
    }
}

pub trait Speech {
    type Error;
    fn start(&mut self) -> Result<(), Self::Error>;
    fn finish(&mut self) -> Result<Option<String>, Self::Error>;
    fn cancel(&mut self);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Transcript {
    Heard(String),
    Silence,
}

pub fn listen<S: Speech>(
    speech: &mut S,
    mut held: impl FnMut() -> bool,
) -> Result<Transcript, S::Error> {
    speech.start()?;
    while held() {}
    let heard = speech
        .finish()?
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|text| !text.is_empty());
    Ok(heard.map_or(Transcript::Silence, Transcript::Heard))
}

fn cell(name: &str) -> Option<(usize, usize)> {
    let letters = name.chars().take_while(char::is_ascii_uppercase).count();
    let (column, row) = name.split_at(letters);
    if letters == 0 || row.is_empty() || !row.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let column = column.chars().try_fold(0usize, |at, c| {
        Some(at * 26 + (c as usize - 'A' as usize + 1))
    })?;
    Some((column - 1, row.parse::<usize>().ok()?.checked_sub(1)?))
}

pub fn selection(grid: &[Vec<String>], range: &str) -> Option<(Vec<String>, Option<String>)> {
    let (start, end) = range.split_once(':').unwrap_or((range, range));
    let (left, top) = cell(start.trim())?;
    let (right, bottom) = cell(end.trim())?;
    let header = grid.first()?;
    if right < left || bottom < top || bottom >= grid.len() || right >= header.len() {
        return None;
    }
    let rows = (top.max(1)..=bottom)
        .map(|at| {
            grid[at]
                .first()
                .cloned()
                .filter(|key| !key.trim().is_empty())
        })
        .collect::<Option<Vec<_>>>()?;
    if rows.is_empty() {
        return None;
    }
    let column = (left == right).then(|| header[left].trim().to_owned());
    Some((rows, column))
}

pub fn files(root: &Path, picked: &[String]) -> Option<Focus> {
    let mut folder = None;
    let mut names = Vec::new();
    for path in picked {
        if path.ends_with('/') {
            return None;
        }
        let relative = Path::new(path).strip_prefix(root).ok()?;
        let mut parts = Vec::new();
        for component in relative.components() {
            let Component::Normal(part) = component else {
                return None;
            };
            parts.push(part.to_str()?.to_owned());
        }
        let name = parts.pop()?;
        let here = parts.join("/");
        if folder.get_or_insert_with(|| here.clone()) != &here || names.contains(&name) {
            return None;
        }
        names.push(name);
    }
    Some(Focus::Files {
        app: "Finder".into(),
        folder: folder?,
        names,
    })
}
