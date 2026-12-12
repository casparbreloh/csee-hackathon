use crate::{Agent, Change, Cue, Decision, Observation, Surface};
use std::io;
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
    baseline: Option<Observation>,
    lesson: Vec<Change>,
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

impl<T: Surface + ?Sized> Surface for &mut T {
    fn focused(&self) -> Option<&str> {
        (**self).focused()
    }
    fn can_present(&self, changes: &[Change]) -> bool {
        (**self).can_present(changes)
    }
    fn read(&mut self) -> io::Result<Observation> {
        (**self).read()
    }
    fn write(&mut self, approved: crate::Approved<'_>) -> io::Result<()> {
        (**self).write(approved)
    }
    fn committed(&self) -> Option<&Observation> {
        (**self).committed()
    }
    fn demonstrated(&self, field: &str) -> bool {
        (**self).demonstrated(field)
    }
}

impl Watch {
    fn settle(&self, current: &Observation) -> Duration {
        if self
            .baseline
            .as_ref()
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
        let now = surface
            .read()
            .inspect_err(|_| self.watch = Watch::default())?;
        let watch = &mut self.watch;
        if !now.valid() || now.facts.is_empty() {
            *watch = Watch::default();
            return Ok(None);
        }
        let focused = surface.focused();
        let same = |last: &Sample| {
            last.view == now
                && (focused == last.focus.as_deref() || watch.baseline.as_ref() != Some(&now))
        };
        if watch.settled.as_ref().is_some_and(same) {
            watch.pending = None;
            return Ok(None);
        }
        let manual = !self
            .active
            .dispatched
            .load(std::sync::atomic::Ordering::Relaxed);
        if !watch.pending.as_ref().is_some_and(same) {
            if let Some(first) = &watch.baseline {
                if first.same_work(&now) {
                    watch.lesson.clear();
                }
                if manual
                    && let Some(commit) = surface.committed().filter(|o| first.same_work(o))
                    && (!now.same_work(first) || *commit == now)
                {
                    let edits = first.edits(commit);
                    if first.permits(&edits) {
                        watch.lesson = edits;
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
        let Some(mut pending) = watch.pending.take() else {
            return Ok(None);
        };
        if pending.sampled.elapsed() < watch.settle(&now) {
            watch.pending = Some(pending);
            return Ok(None);
        }
        let start = pending.started;
        pending.focus = focused.map(str::to_owned);
        watch.settled = Some(pending);
        if let Some(first) = watch.baseline.as_ref()
            && first.same_work(&now)
            && first != &now
        {
            let changes = first.edits(&now);
            if manual
                && first.permits(&changes)
                && changes.iter().all(|edit| surface.demonstrated(&edit.field))
            {
                watch.lesson = changes;
            }
            return Ok(None);
        }
        if let Some(first) = &watch.baseline
            && !watch.lesson.is_empty()
            && first.item != now.item
            && first.scope == now.scope
        {
            self.memory
                .remember(&first.scope, &first.item, &first.facts, &watch.lesson)?;
            self.recent.clear();
        }
        watch.lesson.clear();
        watch.baseline = Some(now.clone());
        Ok(Some(self.decide(surface, Cue::Focus, Ok(now), start).await))
    }
}
