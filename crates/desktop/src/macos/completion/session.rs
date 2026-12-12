use super::caret::{Editor, Snapshot};
use carry_agent::{Change, Field, Target, text::Slot};
use carry_observation::changes::{DENIED_APPS, NUMBERS_APPS};
use std::time::{Duration, Instant};

use carry_desktop::activity::QUIET;
const RECENT: Duration = Duration::from_secs(300);

pub fn target(app: &str) -> bool {
    app.contains('.')
        && app.split('.').all(|part| {
            part.as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
        && !DENIED_APPS
            .iter()
            .chain(NUMBERS_APPS)
            .any(|denied| app.eq_ignore_ascii_case(denied))
}

pub struct Prompt {
    pub current: Slot,
    pub examples: Vec<Slot>,
}

#[derive(Debug, PartialEq)]
pub enum Recovery {
    Activate,
    Retry,
    Stop,
}

pub struct Session<E> {
    pending_read: bool,
    attempted: bool,
    retry_until: Option<Instant>,
    last: Option<Snapshot<E>>,
    from_empty: bool,
    due: Option<Instant>,
    history: Vec<(Instant, Snapshot<E>)>,
}

fn slot<E: Editor>(snap: &Snapshot<E>) -> Slot {
    Slot {
        label: snap.label().into(),
        value: snap.prefix().into(),
        secure: false,
    }
}

impl<E: Editor> Session<E> {
    pub fn new() -> Self {
        Self {
            pending_read: true,
            attempted: false,
            retry_until: None,
            last: None,
            from_empty: false,
            due: None,
            history: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.pending_read = false;
        self.last = None;
        self.due = None;
        self.retry_until = None;
        self.from_empty = false;
    }

    pub fn waiting(&self, now: Instant) -> bool {
        self.due.is_some_and(|due| now < due)
    }

    pub fn focus(&mut self) {
        self.reset();
        self.pending_read = true;
    }

    pub fn take_read(&mut self, now: Instant) -> bool {
        !self.waiting(now) && std::mem::take(&mut self.pending_read)
    }

    pub fn edited(&mut self, now: Instant) {
        self.pending_read = true;
        self.due = Some(now + QUIET);
        self.retry_until = None;
    }

    pub fn recover(&mut self, now: Instant, hidden: bool) -> Recovery {
        if self.due.is_none() || self.waiting(now) {
            return Recovery::Stop;
        }
        let activate = hidden && !self.attempted;
        if activate {
            self.attempted = true;
            self.retry_until = Some(now + Duration::from_millis(650));
        } else if let Some(until) = self.retry_until {
            if now >= until {
                return Recovery::Stop;
            }
        } else {
            self.retry_until = Some(now);
        }
        self.pending_read = true;
        self.due = Some(now + Duration::from_millis(80));
        if activate {
            Recovery::Activate
        } else {
            Recovery::Retry
        }
    }

    pub fn observe(&mut self, now: Instant, snap: Option<Snapshot<E>>) -> Option<Prompt> {
        if self.waiting(now) {
            return None;
        }
        self.history
            .retain(|(at, _)| now.duration_since(*at) < RECENT);
        let Some(snap) = snap else {
            self.reset();
            return None;
        };
        let edited = self.due.take().is_some();
        let same = self
            .last
            .as_ref()
            .is_some_and(|last| last.same_field(&snap));
        let changed = !same
            || self
                .last
                .as_ref()
                .is_none_or(|last| last.prefix() != snap.prefix());
        self.from_empty =
            snap.prefix().is_empty() || (self.from_empty && same && (!changed || edited));
        self.last = Some(snap);
        let current = self.last.as_ref()?;
        if !edited || !changed || current.utf16() < 2 {
            return None;
        }
        let examples: Vec<_> = self
            .history
            .iter()
            .filter(|(_, past)| {
                current.same_field(past) && past.prefix().starts_with(current.prefix())
            })
            .map(|(_, past)| slot(past))
            .collect();
        if let Some(first) = examples.first() {
            if first.value == current.prefix() || examples.iter().any(|e| e.value != first.value) {
                return None;
            }
        } else if current.prefix().split_whitespace().count() < 2 {
            return None;
        }
        Some(Prompt {
            current: slot(current),
            examples,
        })
    }

    pub fn commit(&mut self, now: Instant) {
        if self.from_empty
            && self.due.is_none()
            && let Some(snap) = self.last.take()
            && !snap.prefix().is_empty()
            && snap.current()
        {
            self.history.insert(0, (now, snap));
            self.history.truncate(3);
        }
        self.focus();
    }
}

pub fn change<E: Editor>(
    app: &str,
    snap: &Snapshot<E>,
    suffix: &str,
    examples: &[Slot],
) -> Option<Change> {
    let value = format!("{}{suffix}", snap.prefix());
    if examples.is_empty() {
        if snap.prefix().split_whitespace().count() < 2
            || suffix.is_empty()
            || suffix.encode_utf16().count() > carry_agent::complete::MAX_SUFFIX_UNITS
        {
            return None;
        }
    } else if !examples
        .iter()
        .any(|e| !e.secure && e.label == snap.label() && e.value == value)
    {
        return None;
    }
    Some(Change {
        app: app.into(),
        summary: "Complete the focused field".into(),
        target: Target::Text {
            fields: vec![Field {
                label: snap.label().into(),
                value,
                before: Some(snap.prefix().into()),
                guessed: examples.is_empty(),
            }],
        },
    })
}
