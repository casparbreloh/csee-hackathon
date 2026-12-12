use crate::{Agent, Change, Cue, Decision, Observation, Surface};
use std::{collections::VecDeque, io};
use tokio::time::{Duration, Instant};

struct Sample {
    view: Observation,
    focus: Option<String>,
    started: Instant,
    sampled: Instant,
}

#[derive(Default)]
pub(crate) struct Watch {
    pending: Option<Sample>,
    settled: Option<Sample>,
    work: VecDeque<Work>,
}

struct Work {
    first: Observation,
    edits: Vec<Change>,
    dispatched: bool,
}

impl Observation {
    fn same_work(&self, other: &Self) -> bool {
        self.scope == other.scope
            && self.item == other.item
            && self.revision == other.revision
            && self.facts == other.facts
            && self.fields.keys().eq(other.fields.keys())
    }

    fn edits(&self, after: &Self) -> Vec<Change> {
        self.fields
            .iter()
            .filter(|(k, v)| *v != &after.fields[*k])
            .map(|(field, _)| Change {
                field: field.clone(),
                value: after.fields[field].clone(),
            })
            .collect()
    }
}

impl Watch {
    fn in_scope(&self, view: &Observation) -> Option<usize> {
        self.work.iter().position(|w| w.first.scope == view.scope)
    }

    fn settle(&self, current: &Observation) -> Duration {
        if self
            .in_scope(current)
            .map(|index| &self.work[index].first)
            .is_some_and(|first| first.same_work(current) && first != current)
        {
            Duration::from_millis(300)
        } else {
            Duration::from_millis(95)
        }
    }
}

impl Agent {
    pub fn next_read(&self) -> Option<Duration> {
        let sample = self.watch.pending.as_ref()?;
        Some(
            self.watch
                .settle(&sample.view)
                .saturating_sub(sample.sampled.elapsed()),
        )
    }

    pub async fn observe<'a, S: Surface + ?Sized>(
        &mut self,
        surface: &'a mut S,
    ) -> io::Result<Option<Decision<&'a mut S>>> {
        let start = Instant::now();
        let watch = &mut self.watch;
        if self
            .active
            .dispatched
            .load(std::sync::atomic::Ordering::Relaxed)
            && let Some(last) = watch.work.back_mut()
        {
            last.dispatched = true;
        }
        let now = match surface.read() {
            Ok(view) if view.valid() && !view.facts.is_empty() => view,
            result => {
                self.active = Default::default();
                watch.pending = None;
                watch.settled = None;
                watch
                    .work
                    .retain(|work| !work.dispatched && !work.edits.is_empty());
                return result.map(|_| None);
            }
        };
        let focused = surface.focused();
        let same = |last: &Sample| last.view == now && focused == last.focus.as_deref();
        if watch.settled.as_ref().is_some_and(same) {
            watch.pending = None;
            return Ok(None);
        }
        let index = watch.in_scope(&now);
        if !watch.pending.as_ref().is_some_and(same) {
            self.active = Default::default();
            if let Some(work) = index.map(|i| &mut watch.work[i]) {
                let first = &work.first;
                if first.same_work(&now)
                    && !work.edits.is_empty()
                    && first.edits(&now) != work.edits
                {
                    work.edits.clear();
                }
                if !work.dispatched
                    && let Some(commit) = surface.committed().filter(|o| first.same_work(o))
                    && (!now.same_work(first) || *commit == now)
                {
                    let edits = first.edits(commit);
                    if first.permits(&edits) {
                        work.edits = edits;
                    }
                }
            }
            watch.pending = Some(Sample {
                view: now,
                focus: focused.map(str::to_owned),
                started: start,
                sampled: Instant::now(),
            });
            return Ok(None);
        }
        let Some(pending) = watch.pending.take() else {
            return Ok(None);
        };
        if pending.sampled.elapsed() < watch.settle(&now) {
            watch.pending = Some(pending);
            return Ok(None);
        }
        let start = pending.started;
        watch.settled = Some(pending);
        if let Some(mut work) = index.and_then(|i| watch.work.remove(i)) {
            let first = &work.first;
            if first.same_work(&now) && first != &now {
                let changes = first.edits(&now);
                if !work.dispatched
                    && first.permits(&changes)
                    && changes.iter().all(|edit| surface.demonstrated(&edit.field))
                {
                    work.edits = changes;
                }
                watch.work.push_back(work);
                return Ok(None);
            }
            if !work.edits.is_empty() && first.item != now.item && !work.dispatched {
                self.memory
                    .remember(&first.scope, &first.item, &first.facts, &work.edits)?;
                self.recent
                    .retain(|(_, choice)| *choice == super::Choice::Offer);
            }
        }
        if watch.work.len() == 8 {
            watch.work.pop_front();
        }
        watch.work.push_back(Work {
            first: now.clone(),
            edits: vec![],
            dispatched: false,
        });
        Ok(Some(self.decide(surface, Cue::Focus, Ok(now), start).await))
    }
}
