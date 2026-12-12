use carry_observation::live_source::{ProgressState, WorkflowProgress};
use std::{
    collections::VecDeque,
    panic::{self, AssertUnwindSafe},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant},
};

pub const RECENT: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Watching,
    Offering,
    Paused,
    NeedsPermission,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    pub title: String,
    pub summary: String,
    pub lines: Vec<String>,
    pub verified: bool,
    pub at: Instant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Background {
    Running { step: usize, of: usize },
    Ready { changes: usize, title: String },
    Failed(String),
}

impl Background {
    pub fn line(&self) -> String {
        match self {
            Self::Running { step: 0, .. } => "Background · starting".into(),
            Self::Running { step, of: 0 } => format!("Background · step {step}"),
            Self::Running { step, of } => format!("Background · step {step}/{of}"),
            Self::Ready { changes: 1, .. } => "1 change ready · ⇥ tab".into(),
            Self::Ready { changes, .. } => format!("{changes} changes ready · ⇥ tab"),
            Self::Failed(reason) => format!("Background job failed: {reason}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pause {
    Indefinite,
    Until(Instant),
}

#[derive(Debug)]
pub struct Shell {
    permitted: bool,
    offering: bool,
    pause: Option<Pause>,
    failure: Option<String>,
    note: Option<String>,
    background: Option<Background>,
    recent: VecDeque<Recent>,
}

impl Shell {
    pub fn new(permitted: bool) -> Self {
        Self {
            permitted,
            offering: false,
            pause: None,
            failure: None,
            note: None,
            background: None,
            recent: VecDeque::with_capacity(RECENT),
        }
    }

    pub fn paused(&self, now: Instant) -> bool {
        match self.pause {
            None => false,
            Some(Pause::Indefinite) => true,
            Some(Pause::Until(until)) => now < until,
        }
    }

    pub fn active(&self, now: Instant) -> bool {
        !self.paused(now)
    }

    pub fn toggle(&mut self, now: Instant) -> bool {
        if self.active(now) {
            self.pause();
        } else {
            self.resume();
        }
        self.active(now)
    }

    pub fn status(&self, now: Instant) -> Status {
        if !self.permitted {
            Status::NeedsPermission
        } else if self.offering {
            Status::Offering
        } else if self.paused(now) {
            Status::Paused
        } else if self.failure.is_some() {
            Status::Error
        } else {
            Status::Watching
        }
    }

    pub fn headline(&self, now: Instant) -> String {
        match self.status(now) {
            Status::Watching => {
                let parts = self
                    .note
                    .iter()
                    .cloned()
                    .chain(self.background.as_ref().map(Background::line))
                    .collect::<Vec<_>>();
                if parts.is_empty() {
                    "Watching for an offer".into()
                } else {
                    format!("Watching · {}", parts.join(" · "))
                }
            }
            Status::Offering => "Offer showing".into(),
            Status::Paused => match self.pause {
                Some(Pause::Until(until)) => {
                    let minutes = until.saturating_duration_since(now).as_secs().div_ceil(60);
                    format!("Paused · resumes in {minutes} min")
                }
                _ => "Paused".into(),
            },
            Status::NeedsPermission => "Needs permission".into(),
            Status::Error => format!("Error: {}", self.failure.as_deref().unwrap_or_default()),
        }
    }

    pub fn may_offer(&self, now: Instant) -> bool {
        self.permitted && !self.offering && !self.paused(now)
    }

    pub fn may_ask(&self) -> bool {
        self.permitted && !self.offering
    }

    pub fn offering(&mut self, offering: bool) {
        self.offering = offering;
    }

    pub fn permit(&mut self, permitted: bool) {
        self.permitted = permitted;
    }

    pub fn pause(&mut self) {
        self.pause = Some(Pause::Indefinite);
    }

    pub fn pause_for(&mut self, now: Instant, length: Duration) {
        self.pause = Some(Pause::Until(now + length));
    }

    pub fn resume(&mut self) -> bool {
        self.pause.take().is_some()
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        match self.pause {
            Some(Pause::Until(until)) if now >= until => self.resume(),
            _ => false,
        }
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        self.failure = Some(message.into());
    }

    pub fn healthy(&mut self) {
        self.failure = None;
    }

    pub fn note(&mut self, note: Option<String>) {
        self.note = note;
    }

    pub fn background(&mut self, status: Option<Background>) {
        self.background = status;
    }

    pub fn job(&self) -> Option<&Background> {
        self.background.as_ref()
    }

    pub fn record(&mut self, entry: Recent) {
        self.recent.push_front(entry);
        self.recent.truncate(RECENT);
    }

    pub fn recent(&self) -> impl Iterator<Item = &Recent> {
        self.recent.iter()
    }

    pub fn recent_at(&self, index: usize) -> Option<&Recent> {
        self.recent.get(index)
    }
}

pub fn progress(workflows: &[WorkflowProgress], waiting: Option<&str>) -> Option<String> {
    if let Some(app) = waiting {
        return Some(format!("Offer waits for {app}"));
    }
    let moving = workflows
        .iter()
        .filter(|workflow| workflow.state != ProgressState::Watching)
        .max_by_key(|workflow| workflow.sequence)?;
    let step = moving.steps.last()?;
    Some(format!("{}: {}", moving.title, step.label))
}

pub fn ago(then: Instant, now: Instant) -> String {
    let seconds = now.saturating_duration_since(then).as_secs();
    match seconds {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86400 => format!("{} h ago", seconds / 3600),
        _ => format!("{} d ago", seconds / 86400),
    }
}

#[derive(Debug)]
pub struct Trigger<C> {
    last: Option<C>,
}

impl<C> Default for Trigger<C> {
    fn default() -> Self {
        Self { last: None }
    }
}

impl<C: Clone + PartialEq> Trigger<C> {
    pub fn due(&mut self, seen: Option<C>) -> Option<C> {
        if seen == self.last {
            return None;
        }
        self.last.clone_from(&seen);
        seen
    }

    pub fn rearm(&mut self) {
        self.last = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    Trigger,
    Activated,
    Settled,
    Tick,
    Talk,
    Island,
}

#[derive(Debug)]
pub struct Wakes {
    every: Duration,
    checked: Option<Instant>,
    woken: Option<Wake>,
}

impl Wakes {
    pub fn new(every: Duration) -> Self {
        Self {
            every,
            checked: None,
            woken: None,
        }
    }

    pub fn wake(&mut self, wake: Wake) {
        self.woken.get_or_insert(wake);
    }

    pub fn due(&mut self, shell: &Shell, now: Instant) -> Option<Wake> {
        if !shell.may_offer(now) {
            return None;
        }
        let wake = self.woken.take().or_else(|| {
            self.checked
                .is_none_or(|at| now.duration_since(at) >= self.every)
                .then_some(Wake::Tick)
        })?;
        self.checked = Some(now);
        Some(wake)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer<T> {
    Current(T),
    Failed(String),
    Stale,
}

type Arrived<T> = (u64, Result<T, String>);

pub struct Answers<T> {
    sender: Sender<Arrived<T>>,
    receiver: Receiver<Arrived<T>>,
    asked: u64,
    awaited: Option<u64>,
}

impl<T> Default for Answers<T> {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self {
            sender,
            receiver,
            asked: 0,
            awaited: None,
        }
    }
}

impl<T: Send + 'static> Answers<T> {
    pub fn ask(
        &mut self,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
        arrived: impl FnOnce() + Send + 'static,
    ) {
        self.asked += 1;
        let ticket = self.asked;
        self.awaited = Some(ticket);
        let sender = self.sender.clone();
        thread::spawn(move || {
            let answer = panic::catch_unwind(AssertUnwindSafe(work))
                .unwrap_or_else(|_| Err("the model call panicked".to_owned()));
            if sender.send((ticket, answer)).is_ok() {
                arrived();
            }
        });
    }

    pub fn forget(&mut self) {
        self.awaited = None;
    }

    pub fn waiting(&self) -> bool {
        self.awaited.is_some()
    }

    pub fn take(&mut self) -> Option<Answer<T>> {
        let (ticket, answer) = self.receiver.try_recv().ok()?;
        if self.awaited != Some(ticket) {
            return Some(Answer::Stale);
        }
        self.awaited = None;
        Some(match answer {
            Ok(answer) => Answer::Current(answer),
            Err(kind) => Answer::Failed(kind),
        })
    }
}
