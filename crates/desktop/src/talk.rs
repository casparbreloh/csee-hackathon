use carry_agent::request::Focus;
use std::{
    path::{Component, Path},
    task::Poll,
    time::{Duration, Instant},
};

#[cfg(target_os = "macos")]
pub mod form;

pub const HOLD_MS: u64 = 250;
pub const KEY_SETTING: &str = "TalkKey";
pub const MODEL_SETTING: &str = "CARRY_TALK_MODEL";

pub fn wants_model(setting: Option<&str>) -> bool {
    setting.is_none_or(|value| value.trim() != "0")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Tap,
    Hold,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shortcut {
    #[default]
    Idle,
    Pending(Instant),
    Blocked,
    Tapped,
    Listening,
    Released,
}

impl Shortcut {
    pub fn down(&mut self, now: Instant, alone: bool) -> bool {
        if !alone || !matches!(self, Self::Idle | Self::Released) {
            *self = Self::Blocked;
            return false;
        }
        *self = Self::Pending(now + Duration::from_millis(HOLD_MS));
        true
    }

    pub fn interrupt(&mut self) {
        match self {
            Self::Pending(_) | Self::Listening => *self = Self::Blocked,
            Self::Tapped => *self = Self::Idle,
            _ => {}
        }
    }

    pub fn up(&mut self, now: Instant) {
        *self = match *self {
            Self::Pending(until) if now < until => Self::Tapped,
            Self::Listening => Self::Released,
            _ => Self::Idle,
        };
    }

    pub fn poll(&mut self, now: Instant) -> Poll<Option<Key>> {
        match *self {
            Self::Pending(until) if now < until => Poll::Pending,
            Self::Pending(_) => {
                *self = Self::Listening;
                Poll::Ready(Some(Key::Hold))
            }
            Self::Tapped => {
                *self = Self::Idle;
                Poll::Ready(Some(Key::Tap))
            }
            _ => Poll::Ready(None),
        }
    }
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

    pub fn device_bit(self) -> u64 {
        match self {
            Self::RightOption => 0x40,
            Self::RightCommand => 0x10,
            Self::RightControl => 0x2000,
            Self::Function => 0x0080_0000,
        }
    }

    pub fn isolated(self, flags: u64, down: impl Fn(u16) -> bool) -> bool {
        let (modifier, aggregate) = match self {
            Self::RightOption => (0x0008_0000, Some(58)),
            Self::RightCommand => (0x0010_0000, Some(55)),
            Self::RightControl => (0x0004_0000, Some(59)),
            Self::Function => (0, None),
        };
        let bit = self.device_bit();
        flags & bit != 0
            && flags & !(bit | modifier) == 0
            && !(0..128).any(|code| code != self.code() && Some(code) != aggregate && down(code))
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
    transcribe(speech)
}

pub fn listen_shortcut<S: Speech>(
    speech: &mut S,
    mut state: impl FnMut() -> Shortcut,
) -> Result<Option<Transcript>, S::Error> {
    speech.start()?;
    loop {
        match state() {
            Shortcut::Listening => {}
            Shortcut::Released => return transcribe(speech).map(Some),
            _ => {
                speech.cancel();
                return Ok(None);
            }
        }
    }
}

fn transcribe<S: Speech>(speech: &mut S) -> Result<Transcript, S::Error> {
    let heard = speech
        .finish()?
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|text| !text.is_empty());
    Ok(heard.map_or(Transcript::Silence, Transcript::Heard))
}

pub(crate) fn cell(name: &str) -> Option<(usize, usize)> {
    let letters = name.chars().take_while(char::is_ascii_uppercase).count();
    let (column, row) = name.split_at(letters);
    if letters == 0 || row.is_empty() || !row.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let column = column.chars().try_fold(0usize, |at, c| {
        at.checked_mul(26)?
            .checked_add(c as usize - 'A' as usize + 1)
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
