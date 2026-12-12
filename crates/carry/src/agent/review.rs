use super::Turn;
use crate::{
    Change, Observation, Surface,
    memory::Memory,
    trace::{Outcome, Phase, Trace},
};
use serde::Deserialize;
use std::{
    io,
    sync::{Arc, Weak, atomic::Ordering},
    time::Duration,
};
use tokio::time::Instant;

pub struct Approved<'a> {
    before: &'a Observation,
    change: &'a Change,
    focus: Option<&'a str>,
    active: &'a Weak<Turn>,
    deadline: Instant,
}

impl<'a> Approved<'a> {
    pub fn before(&self) -> &'a Observation {
        self.before
    }
    pub fn focus(&self) -> Option<&'a str> {
        self.focus
    }
    pub fn field(&self) -> &str {
        &self.change.field
    }
    pub fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }
    pub fn authorize(self) -> io::Result<&'a Change> {
        let turn = self.active.upgrade().ok_or(io::ErrorKind::TimedOut)?;
        if self.remaining().is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if let Some(dispatched) = &turn.dispatched {
            dispatched.store(true, Ordering::Relaxed);
        }
        Ok(self.change)
    }
}

pub struct Review<S> {
    surface: S,
    focus: Option<String>,
    before: Observation,
    changes: Vec<Change>,
    active: Weak<Turn>,
    deadline: Instant,
    trace: Trace,
    runs: usize,
}

pub struct Shown<S>(Review<S>);

impl<S: Surface> Review<S> {
    pub(super) fn new(
        surface: S,
        before: Observation,
        changes: Vec<Change>,
        runs: usize,
        active: &Arc<Turn>,
        trace: Trace,
    ) -> Self {
        Self {
            focus: surface.focused().map(str::to_owned),
            surface,
            before,
            trace,
            changes,
            runs,
            active: Arc::downgrade(active),
            deadline: Instant::now() + Duration::from_secs(30),
        }
    }

    pub(super) fn into_trace(self) -> Trace {
        self.trace
    }

    pub fn item(&self) -> &str {
        &self.before.item
    }

    pub fn runs(&self) -> usize {
        self.runs
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    pub fn show(mut self) -> Shown<S> {
        self.trace.displayed();
        Shown(self)
    }

    pub fn present(
        mut self,
        hint: impl FnOnce(&mut S, &Observation, &[Change], Duration) -> Key,
    ) -> Trace {
        let time = self.deadline.saturating_duration_since(Instant::now());
        if time.is_zero() || self.active.strong_count() == 0 {
            return self.show().withdraw();
        }
        let key = hint(&mut self.surface, &self.before, &self.changes, time);
        if matches!(key, Key::Hidden) {
            self.trace.finish(Outcome::Superseded);
            return self.trace;
        }
        let shown = self.show();
        match key {
            Key::Tab(count) if count == shown.0.changes.len() => shown.accept().into_trace(),
            Key::Escape => shown.dismiss(),
            Key::Expired => {
                let mut trace = shown.0.trace;
                trace.finish(Outcome::Expired);
                trace
            }
            _ => shown.withdraw(),
        }
    }
}

pub struct Receipt {
    trace: Trace,
    context: Observation,
    verified: usize,
    attempted: usize,
    changes: Vec<Change>,
}

impl Receipt {
    pub(super) fn remember(&self, memory: &mut Memory) -> io::Result<()> {
        if !self.verified() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let context = &self.context;
        memory.remember(&context.scope, &context.item, &context.facts, &self.changes)
    }

    pub fn trace(&self) -> &Trace {
        &self.trace
    }
    pub fn into_trace(self) -> Trace {
        self.trace
    }
    pub fn blocked(&self) -> bool {
        self.attempted == 0
    }

    pub fn verified(&self) -> bool {
        self.verified == self.changes.len()
    }
}

impl<S: Surface> Shown<S> {
    pub fn current(&mut self) -> bool {
        self.0.active.strong_count() > 0
            && Instant::now() < self.0.deadline
            && self.0.surface.read().as_ref().ok() == Some(&self.0.before)
            && self.0.surface.focused() == self.0.focus.as_deref()
            && self.0.surface.can_present(&self.0.changes)
            && self.0.active.strong_count() > 0
            && Instant::now() < self.0.deadline
    }

    pub fn withdraw(mut self) -> Trace {
        self.0.trace.finish(if Instant::now() >= self.0.deadline {
            Outcome::Expired
        } else {
            Outcome::Superseded
        });
        self.0.trace
    }

    pub fn dismiss(mut self) -> Trace {
        self.0.trace.finish(Outcome::Dismissed);
        self.0.trace
    }

    pub fn accept(self) -> Receipt {
        let Review {
            mut surface,
            focus,
            before,
            changes,
            active,
            deadline,
            trace,
            ..
        } = self.0;
        let mut receipt = Receipt {
            trace,
            context: before,
            verified: 0,
            attempted: 0,
            changes,
        };
        if active.upgrade().is_none() || Instant::now() >= deadline {
            receipt.trace.finish(if active.strong_count() == 0 {
                Outcome::Superseded
            } else {
                Outcome::Expired
            });
            return receipt;
        }
        let trace = &mut receipt.trace;
        trace.approved();
        let before = &mut receipt.context;
        let start = Instant::now();
        let authorized = || active.strong_count() > 0 && Instant::now() < deadline;
        let current = surface.read().as_ref().ok() == Some(before)
            && surface.focused() == focus.as_deref()
            && surface.can_present(&receipt.changes)
            && authorized();
        trace.record(Phase::Preflight, start.elapsed(), current);
        if !current {
            trace.finish(Outcome::ContextChanged);
            return receipt;
        }
        for change in &receipt.changes {
            if !authorized() || surface.focused() != focus.as_deref() {
                trace.finish(Outcome::ContextChanged);
                return receipt;
            }
            receipt.attempted += 1;
            let start = Instant::now();
            let written = surface
                .write(Approved {
                    focus: focus.as_deref(),
                    before,
                    change,
                    active: &active,
                    deadline,
                })
                .is_ok();
            trace.record(Phase::Write, start.elapsed(), written);
            before
                .fields
                .insert(change.field.clone(), change.value.clone());
            let start = Instant::now();
            let verified = surface.read().as_ref().ok() == Some(before);
            trace.record(Phase::Verify, start.elapsed(), verified);
            if !verified || !written {
                trace.finish(Outcome::Failed);
                return receipt;
            }
            receipt.verified += 1;
        }
        trace.finish(Outcome::Verified);
        receipt
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Tab(usize),
    Escape,
    Moved,
    Expired,
    Hidden,
}
