use crate::{Agent, Change, Cue, Decision, Observation, Surface};
use std::io;
use tokio::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct Watch {
    pending: Option<(Observation, Instant)>,
    settled: Option<Observation>,
    baseline: Option<Observation>,
    lesson: Vec<Change>,
    proposed: Vec<Change>,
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
            .is_some_and(|first| first.same_work(current))
        {
            Duration::from_millis(300)
        } else {
            Duration::from_millis(95)
        }
    }
}

impl Agent {
    pub fn next_read(&self) -> Option<Duration> {
        let (state, since) = self.watch.pending.as_ref()?;
        Some(self.watch.settle(state).saturating_sub(since.elapsed()))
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
        if watch.settled.as_ref() == Some(&now) {
            watch.pending = None;
            return Ok(None);
        }
        let Some((_, since)) = watch.pending.as_ref().filter(|(last, _)| last == &now) else {
            if watch
                .baseline
                .as_ref()
                .is_some_and(|first| first.same_work(&now))
            {
                watch.lesson.clear();
            }
            if let Some(first) = watch.baseline.as_ref()
                && let Some(commit) = surface.committed().filter(|o| first.same_work(o))
                && (!now.same_work(first) || *commit == now)
            {
                let edits = first.edits(commit);
                if first.permits(&edits) && edits.iter().all(|edit| !watch.proposed.contains(edit))
                {
                    watch.lesson = edits;
                }
            }
            watch.pending = Some((now, start));
            return Ok(None);
        };
        if since.elapsed() < watch.settle(&now) {
            return Ok(None);
        }
        let start = *since;
        watch.pending = None;
        let prior = watch.settled.replace(now.clone());
        if let Some(first) = watch
            .baseline
            .as_ref()
            .filter(|first| first.same_work(&now))
        {
            let changes = first.edits(&now);
            if first.permits(&changes)
                && changes
                    .iter()
                    .all(|edit| !watch.proposed.contains(edit) && surface.demonstrated(&edit.field))
            {
                watch.lesson = changes;
            }
            return Ok(None);
        }
        if prior.as_ref().is_some_and(|last| last.same_work(&now)) {
            return Ok(None);
        }
        if let Some(first) = watch.baseline.take()
            && !watch.lesson.is_empty()
            && first.item != now.item
            && first.scope == now.scope
        {
            self.memory
                .remember(&first.scope, &first.item, &first.facts, &watch.lesson)?;
        }
        watch.lesson.clear();
        watch.baseline = Some(now.clone());
        let decision = self.decide(surface, Cue::Focus, Ok(now), start).await;
        self.watch.proposed = match &decision {
            Decision::Offer(offer) => offer.changes().to_vec(),
            _ => Vec::new(),
        };
        Ok(Some(decision))
    }
}
