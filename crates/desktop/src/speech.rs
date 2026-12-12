use crate::talk::selection;
use rustix::process::{Pid, Signal, kill_process};
use std::{
    collections::HashSet,
    env,
    ffi::OsStr,
    fmt,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub const ENGINE_SETTING: &str = "SpeechEngine";
pub const HINTS: usize = 100;
pub const HINT_CHARS: usize = 40;
pub const HEX_WAIT: Duration = Duration::from_secs(15);

const STOP_WAIT: Duration = Duration::from_secs(1);
const APP: &str = "Applications/Hex.app/Contents/MacOS/hex";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Auto,
    Hex,
    Apple,
}

impl Choice {
    pub fn setting(stored: Option<&str>) -> Self {
        [Self::Hex, Self::Apple]
            .into_iter()
            .find(|choice| stored.map(str::trim) == Some(choice.name()))
            .unwrap_or(Self::Auto)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Hex => "hex",
            Self::Apple => "apple",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Miss {
    Missing(String),
    Failed(Option<i32>),
    NoSpeech,
    TimedOut,
    Empty,
    Unreadable,
}

impl fmt::Display for Miss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(reason) => write!(f, "Hex did not start: {reason}"),
            Self::Failed(Some(code)) => write!(f, "Hex exited with {code}"),
            Self::Failed(None) => write!(f, "Hex was stopped"),
            Self::NoSpeech => write!(f, "Hex heard no speech"),
            Self::TimedOut => write!(f, "Hex took too long"),
            Self::Empty => write!(f, "Hex heard nothing"),
            Self::Unreadable => write!(f, "Hex answered something else"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hex {
    program: PathBuf,
    wait: Duration,
}

impl Hex {
    pub fn candidates(home: Option<&Path>, path: Option<&OsStr>) -> Vec<PathBuf> {
        let apps = [Some(Path::new("/")), home].into_iter().flatten();
        let path = path.into_iter().flat_map(env::split_paths);
        apps.map(|root| root.join(APP))
            .chain(path.map(|dir| dir.join("hex")))
            .collect()
    }

    pub fn locate() -> Option<Self> {
        let home = env::var_os("HOME").map(PathBuf::from);
        Self::find(Self::candidates(
            home.as_deref(),
            env::var_os("PATH").as_deref(),
        ))
    }

    pub fn find(candidates: impl IntoIterator<Item = PathBuf>) -> Option<Self> {
        candidates.into_iter().find_map(|program| {
            let answer = Command::new(&program)
                .arg("--version")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok()?;
            let named = String::from_utf8_lossy(&answer.stdout).starts_with("hex ");
            (answer.status.success() && named).then_some(Self {
                program,
                wait: HEX_WAIT,
            })
        })
    }

    pub fn waiting(self, wait: Duration) -> Self {
        Self { wait, ..self }
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn transcribe(&self, file: &Path, mut tick: impl FnMut()) -> Result<String, Miss> {
        let mut child = Command::new(&self.program)
            .arg("transcribe")
            .arg("--json")
            .arg(file)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| Miss::Missing(error.to_string()))?;
        let read = reader(&mut child);
        let began = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if began.elapsed() < self.wait => {
                    tick();
                    thread::sleep(Duration::from_millis(2));
                }
                Ok(None) => {
                    stop(&mut child);
                    return Err(Miss::TimedOut);
                }
                Err(error) => return Err(Miss::Missing(error.to_string())),
            }
        };
        let stdout = read.recv_timeout(STOP_WAIT).unwrap_or_default();
        match status.code() {
            Some(0) => parse(&stdout),
            Some(4) => Err(Miss::NoSpeech),
            code => Err(Miss::Failed(code)),
        }
    }
}

fn reader(child: &mut Child) -> mpsc::Receiver<String> {
    let (sent, read) = mpsc::channel();
    if let Some(mut stdout) = child.stdout.take() {
        thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout.read_to_string(&mut text);
            let _ = sent.send(text);
        });
    }
    read
}

fn stop(child: &mut Child) {
    let _ = kill_process(Pid::from_child(child), Signal::INT);
    let began = Instant::now();
    while began.elapsed() < STOP_WAIT {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn parse(stdout: &str) -> Result<String, Miss> {
    if stdout.trim().is_empty() {
        return Err(Miss::Empty);
    }
    let reply: serde_json::Value = serde_json::from_str(stdout).map_err(|_| Miss::Unreadable)?;
    match (reply["status"].as_str(), reply["text"].as_str()) {
        (Some("transcript"), Some(text)) if text.trim().is_empty() => Err(Miss::Empty),
        (Some("transcript"), Some(text)) => Ok(text.trim().to_owned()),
        _ if reply["code"].as_str() == Some("no-speech") => Err(Miss::NoSpeech),
        _ => Err(Miss::Unreadable),
    }
}

pub fn choose(choice: Choice, found: impl FnOnce() -> Option<Hex>) -> Option<Hex> {
    match choice {
        Choice::Apple => None,
        Choice::Auto | Choice::Hex => found(),
    }
}

pub fn status(choice: Choice, hex: Option<&Hex>) -> String {
    match (choice, hex) {
        (_, Some(_)) => "Hex, Apple on-device fallback".into(),
        (Choice::Hex, None) => "Apple on-device · Hex not found".into(),
        _ => "Apple on-device".into(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Hex,
    Apple,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub text: Option<String>,
    pub by: By,
    pub missed: Option<Miss>,
}

pub fn recognize<E>(
    hex: Option<&Hex>,
    file: &Path,
    tick: impl FnMut(),
    apple: impl FnOnce(&Path, Option<&Miss>) -> Result<Option<String>, E>,
) -> Result<Heard, E> {
    let missed = match hex.map(|hex| hex.transcribe(file, tick)) {
        Some(Ok(text)) => {
            return Ok(Heard {
                text: Some(text),
                by: By::Hex,
                missed: None,
            });
        }
        Some(Err(miss)) => Some(miss),
        None => None,
    };
    Ok(Heard {
        text: apple(file, missed.as_ref())?,
        by: By::Apple,
        missed,
    })
}

pub fn hints<S: AsRef<str>>(strings: impl IntoIterator<Item = S>) -> Vec<String> {
    let mut seen = HashSet::new();
    strings
        .into_iter()
        .filter_map(|text| {
            let text = text.as_ref().trim();
            let short = text.chars().count() <= HINT_CHARS;
            let word = text.chars().any(char::is_alphabetic);
            (short && word && seen.insert(text.to_lowercase())).then(|| text.to_owned())
        })
        .take(HINTS)
        .collect()
}

pub fn table_hints(grid: &[Vec<String>], range: &str) -> Vec<String> {
    let Some(header) = grid.first() else {
        return Vec::new();
    };
    let (rows, column) = selection(grid, range).unwrap_or_default();
    let columns = match column.and_then(|name| header.iter().position(|h| h.trim() == name)) {
        Some(at) => vec![at],
        None if rows.is_empty() => Vec::new(),
        None => (1..header.len()).collect(),
    };
    let values = columns
        .into_iter()
        .flat_map(|at| grid[1..].iter().filter_map(move |row| row.get(at)));
    hints(header.iter().chain(values).chain(&rows))
}
