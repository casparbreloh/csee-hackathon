pub mod browser;
pub mod memory;
mod model;
pub use model::Model;
pub mod native;
mod observation;
pub mod trace;
use trace::{Decision as Choice, Outcome, Phase, Source, Trace};
mod text;
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::time::Instant;

use memory::{Memory, Plan};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub field: String,
    pub value: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct Observation {
    pub scope: String,
    pub item: String,
    pub revision: String,
    pub facts: BTreeMap<String, String>,
    pub fields: BTreeMap<String, String>,
}

#[derive(Default)]
struct Turn {
    dispatched: AtomicBool,
}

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
        turn.dispatched.store(true, Ordering::Relaxed);
        Ok(self.change)
    }
}

pub trait Surface {
    fn focused(&self) -> Option<&str> {
        None
    }
    fn can_present(&self, _changes: &[Change]) -> bool {
        true
    }
    fn committed(&self) -> Option<&Observation> {
        None
    }
    fn demonstrated(&self, _field: &str) -> bool {
        true
    }
    fn read(&mut self) -> io::Result<Observation>;
    fn write(&mut self, approved: Approved<'_>) -> io::Result<()>;
}

impl Observation {
    fn valid(&self) -> bool {
        let mut keys = BTreeSet::new();
        let unique = |s: &str| text::visible(s) && !s.chars().any(char::is_control);
        [&self.scope, &self.item, &self.revision]
            .into_iter()
            .all(|v| unique(v))
            && self
                .facts
                .iter()
                .all(|(k, v)| unique(k) && text::visible(v))
            && self.fields.keys().all(|label| {
                let key = text::visible_key(label).to_lowercase();
                let key = key.trim_end_matches(':').trim();
                unique(label) && !key.is_empty() && keys.insert(key.to_owned())
            })
    }

    fn permits(&self, changes: &[Change]) -> bool {
        let mut seen = BTreeSet::new();
        (1..=16).contains(&changes.len())
            && changes.iter().all(|edit| {
                seen.insert(&edit.field)
                    && text::visible(&edit.value)
                    && self.fields.get(&edit.field).is_some_and(String::is_empty)
            })
    }
}

pub enum Cue {
    Fill(Vec<Change>),
    Focus,
    Workflow,
}

pub enum Decision<S> {
    Quiet(Trace),
    Failed(Trace),
    Offer(Box<Review<S>>),
}

impl<S> Decision<S> {
    pub fn into_trace(self) -> Trace {
        match self {
            Self::Offer(review) => review.trace,
            Self::Quiet(trace) | Self::Failed(trace) => trace,
        }
    }
}

#[derive(Default)]
pub struct Agent {
    memory: Memory,
    model: Option<Model>,
    watch: observation::Watch,
    active: Arc<Turn>,
    recent: VecDeque<(u64, Choice)>,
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

impl<S> Review<S> {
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
}

impl Agent {
    pub fn new(memory: Memory) -> Self {
        Self {
            memory,
            ..Self::default()
        }
    }

    pub fn with_model(mut self, model: Model) -> Self {
        self.model = Some(model);
        self
    }

    pub fn remember(&mut self, receipt: &Receipt) -> io::Result<()> {
        if !receipt.verified() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let context = &receipt.context;
        self.memory.remember(
            &context.scope,
            &context.item,
            &context.facts,
            &receipt.changes,
        )?;
        self.recent.retain(|(_, choice)| *choice == Choice::Offer);
        Ok(())
    }

    pub fn forget(&mut self) -> io::Result<()> {
        self.active = Arc::default();
        self.memory.forget()?;
        self.recent.clear();
        self.watch = observation::Watch::default();
        Ok(())
    }

    pub async fn consider<S: Surface>(&mut self, mut surface: S, cue: Cue) -> Decision<S> {
        let start = Instant::now();
        let before = surface.read();
        self.decide(surface, cue, before, start).await
    }

    async fn decide<S: Surface>(
        &mut self,
        mut surface: S,
        cue: Cue,
        before: io::Result<Observation>,
        start: Instant,
    ) -> Decision<S> {
        self.active = Arc::default();
        let source = match cue {
            Cue::Fill(_) => Source::Explicit,
            Cue::Focus => Source::Focus,
            Cue::Workflow => Source::Workflow,
        };
        let report = |choice, count| Trace::new(source, choice, count, start.elapsed());
        let quiet = || Decision::Quiet(report(Choice::Wait, 0));
        let failed = || Decision::Failed(report(Choice::Error, 0));
        let Ok(before) = before else {
            return failed();
        };
        if !before.valid() {
            return quiet();
        }
        let mut measurement = None;
        let (mut changes, runs) = match cue {
            Cue::Fill(changes) => (changes, 0),
            Cue::Focus | Cue::Workflow => {
                let mut key = DefaultHasher::new();
                before.hash(&mut key);
                let key = key.finish();
                if self.recent.iter().any(|(seen, _)| *seen == key) {
                    return quiet();
                }
                if before.facts.is_empty() {
                    return quiet();
                }
                let label = self.model.as_ref().map(|m| m.fact.as_str());
                let Ok(plan) = self.memory.plan(&before, label) else {
                    return failed();
                };
                let mut record = |choice| {
                    self.recent.push_front((key, choice));
                    self.recent.truncate(64);
                };
                match plan {
                    Plan::Local(changes, runs) if surface.can_present(&changes) => {
                        record(Choice::Offer);
                        (changes, runs)
                    }
                    Plan::Select(mut options)
                        if let Some(model) = &self.model
                            && let Some(input) = before.facts.get(&model.fact) =>
                    {
                        for option in &mut options {
                            option.changes.take_if(|edits| !surface.can_present(edits));
                        }
                        if options.iter().all(|option| option.changes.is_none()) {
                            return quiet();
                        }
                        let begin = Instant::now();
                        let reply = model.select(&options, input).await;
                        let duration = begin.elapsed();
                        let measured = |mut trace: Trace| {
                            trace.model(duration, reply.input, reply.output);
                            trace
                        };
                        let Some(id) = reply.choice else {
                            return Decision::Failed(measured(report(Choice::Error, 0)));
                        };
                        if id == 0 {
                            record(Choice::Wait);
                            return Decision::Quiet(measured(report(Choice::Wait, 0)));
                        }
                        let winner = options.swap_remove(id - 1);
                        let Some(edits) = winner.changes else {
                            record(Choice::Wait);
                            return Decision::Quiet(measured(report(Choice::Wait, 0)));
                        };
                        if surface.read().as_ref().ok() != Some(&before)
                            || !surface.can_present(&edits)
                        {
                            let mut trace = measured(report(Choice::Wait, 0));
                            trace.finish(Outcome::Superseded);
                            return Decision::Quiet(trace);
                        }
                        record(Choice::Offer);
                        measurement = Some((duration, reply.input, reply.output));
                        (edits, winner.examples.len())
                    }
                    _ => return quiet(),
                }
            }
        };
        if !before.permits(&changes) || !surface.can_present(&changes) {
            return quiet();
        }
        if let Some(first) = surface.focused()
            && let Some(index) = changes.iter().position(|change| change.field == first)
        {
            changes.rotate_left(index);
        }
        let mut trace = report(Choice::Offer, changes.len());
        if let Some((elapsed, input, output)) = measurement {
            trace.model(elapsed, input, output)
        }
        Decision::Offer(Box::new(Review {
            focus: surface.focused().map(str::to_owned),
            surface,
            before,
            trace,
            changes,
            runs,
            active: Arc::downgrade(&self.active),
            deadline: Instant::now() + Duration::from_secs(30),
        }))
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

impl<S: Surface> Review<S> {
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
