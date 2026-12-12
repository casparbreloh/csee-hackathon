mod activity;
mod model;
mod review;

pub use model::Model;
pub use review::{Approved, Key, Receipt, Review, Shown};

use crate::{
    Change, Observation, Surface,
    memory::{Memory, Plan},
    trace::{Choice, Outcome, Source, Trace},
};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    sync::{Arc, atomic::AtomicBool},
};
use tokio::time::Instant;

#[derive(Default)]
struct Turn {
    dispatched: AtomicBool,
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

impl<S: Surface> Decision<S> {
    pub fn into_trace(self) -> Trace {
        match self {
            Self::Offer(review) => review.into_trace(),
            Self::Quiet(trace) | Self::Failed(trace) => trace,
        }
    }
}

#[derive(Default)]
pub struct Agent {
    memory: Memory,
    model: Option<Model>,
    watch: activity::Watch,
    active: Arc<Turn>,
    recent: VecDeque<(u64, Choice)>,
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
        receipt.remember(&mut self.memory)?;
        self.recent.retain(|(_, choice)| *choice == Choice::Offer);
        Ok(())
    }

    pub fn forget(&mut self) -> io::Result<()> {
        self.active = Arc::default();
        self.memory.forget()?;
        self.recent.clear();
        self.watch = activity::Watch::default();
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
        Decision::Offer(Box::new(Review::new(
            surface,
            before,
            changes,
            runs,
            &self.active,
            trace,
        )))
    }
}
