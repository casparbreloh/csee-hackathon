mod group;
pub mod log;
mod plan;
mod recall;
mod store;

use std::{collections::HashSet, io};

use serde::{Deserialize, Serialize};

use crate::{
    capture::SECURE_TEXT_FIELD,
    changes::{ChangeApp, ChangeConfig, ChangeEvent, Edit, Presence},
};

use self::group::{Fate, Grouping};

pub use recall::{Place, Query, recall};
pub use store::{Demonstration, Keyframe, Store};

pub trait Keyframes {
    fn capture(&mut self, app: &ChangeApp, window: Option<&str>) -> Option<Vec<u8>>;
}

pub struct NoKeyframes;

impl Keyframes for NoKeyframes {
    fn capture(&mut self, _: &ChangeApp, _: Option<&str>) -> Option<Vec<u8>> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_cases: usize,
    pub max_steps: usize,
    pub max_case_bytes: u64,
    pub max_keyframe_bytes: u64,
    pub max_value_chars: usize,
    pub join_ms: u64,
    pub focus_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_cases: 50,
            max_steps: 24,
            max_case_bytes: 4 * 1024 * 1024,
            max_keyframe_bytes: 600 * 1024,
            max_value_chars: 400,
            join_ms: 30 * 60_000,
            focus_ms: 2 * 60_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Entry {
    Change(ChangeEvent),
    Presence(Presence),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub at_ms: u64,
    pub app: ChangeApp,
    pub window: Option<String>,
    pub change: Edit,
    pub keyframe: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Case {
    pub id: String,
    pub item: String,
    pub session_id: String,
    pub started_at_ms: u64,
    pub updated_at_ms: u64,
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recorded {
    Added { case: String, step: usize },
    Merged { case: String, step: usize },
    Reverted { case: String },
    Skipped(Skip),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    Private,
    NoItem,
    Full,
    Seen,
}

pub struct Recorder<K> {
    store: Store,
    config: ChangeConfig,
    keyframes: K,
    entries: Vec<Entry>,
    grouping: Grouping,
}

impl<K: Keyframes> Recorder<K> {
    pub fn new(store: Store, config: ChangeConfig, keyframes: K) -> io::Result<Self> {
        let entries = store.load()?;
        let mut recorder = Self {
            grouping: Grouping::default(),
            store,
            config,
            keyframes,
            entries,
        };
        recorder.regroup();
        recorder.settle()?;
        Ok(recorder)
    }

    pub fn cases(&self) -> &[Case] {
        &self.grouping.cases
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn recall(&self, query: &Query) -> Option<Vec<&Case>> {
        recall(self.cases(), query)
    }

    pub fn record(
        &mut self,
        changes: &[ChangeEvent],
        presences: &[Presence],
    ) -> io::Result<Vec<Recorded>> {
        let mut seen: Vec<(u64, Result<&ChangeEvent, &Presence>)> = presences
            .iter()
            .map(|presence| (presence.at_ms, Err(presence)))
            .chain(changes.iter().map(|change| (change.at_ms, Ok(change))))
            .collect();
        seen.sort_by_key(|(at_ms, _)| *at_ms);
        let mut recorded = Vec::new();
        for (_, event) in seen {
            match event {
                Ok(change) => recorded.push(self.change(change)?),
                Err(presence) => self.presence(presence)?,
            }
        }
        Ok(recorded)
    }

    pub fn presence(&mut self, presence: &Presence) -> io::Result<()> {
        if self.config.denies_bundle(presence.app.bundle_id.as_deref()) {
            return Ok(());
        }
        let entry = Entry::Presence(presence.clone());
        self.store.append(&entry)?;
        self.entries.push(entry);
        Ok(())
    }

    pub fn change(&mut self, event: &ChangeEvent) -> io::Result<Recorded> {
        if self.private(event) {
            return Ok(Recorded::Skipped(Skip::Private));
        }
        let duplicate = self.entries.iter().any(|entry| {
            matches!(entry, Entry::Change(seen) if seen.session_id == event.session_id && seen.sequence == event.sequence)
        });
        if duplicate {
            return Ok(Recorded::Skipped(Skip::Seen));
        }
        let index = self.entries.len();
        self.entries.push(Entry::Change(clipped(
            event,
            self.store.limits().max_value_chars,
        )));
        self.regroup();
        let outcome = match self.grouping.fates[index].clone() {
            Fate::Full => Recorded::Skipped(Skip::Full),
            Fate::NoItem | Fate::Context => Recorded::Skipped(Skip::NoItem),
            Fate::Reverted(case) => Recorded::Reverted { case },
            Fate::Step { case, step, merged } => {
                self.frame(case, step, event)?;
                let id = self.grouping.cases[case].id.clone();
                if merged {
                    Recorded::Merged { case: id, step }
                } else {
                    Recorded::Added { case: id, step }
                }
            }
        };
        match outcome {
            Recorded::Skipped(_) => {
                self.entries.pop();
                self.regroup();
            }
            _ => self.store.append(&self.entries[index])?,
        }
        self.settle()?;
        Ok(outcome)
    }

    fn private(&self, event: &ChangeEvent) -> bool {
        self.config.denies_bundle(event.app.bundle_id.as_deref())
            || matches!(&event.change, Edit::Field { role, .. } if role.as_deref() == Some(SECURE_TEXT_FIELD))
    }

    fn regroup(&mut self) {
        self.grouping = Grouping::of(&self.entries, self.store.limits(), self.store.frames());
    }

    fn frame(&mut self, case: usize, step: usize, event: &ChangeEvent) -> io::Result<()> {
        let limits = self.store.limits().clone();
        let Some(jpeg) = self.keyframes.capture(&event.app, event.window.as_deref()) else {
            return Ok(());
        };
        let size = jpeg.len() as u64;
        let used: u64 = self.grouping.cases[case]
            .steps
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != step)
            .filter_map(|(_, step)| step.keyframe.as_deref())
            .map(|name| self.store.frame_size(name))
            .sum();
        if size > limits.max_keyframe_bytes || used + size > limits.max_case_bytes {
            return Ok(());
        }
        let name = store::frame_name(&event.session_id, event.sequence);
        self.store.write_keyframe(&name, &jpeg)?;
        self.grouping.cases[case].steps[step].keyframe = Some(name);
        Ok(())
    }

    fn settle(&mut self) -> io::Result<()> {
        let limit = self.store.limits().max_cases.max(1);
        let mut evicted = false;
        while self.grouping.cases.len() > limit {
            let oldest = (0..self.grouping.cases.len())
                .min_by_key(|&case| self.grouping.cases[case].updated_at_ms)
                .unwrap_or(0);
            let gone: HashSet<usize> = self.grouping.sources[oldest].iter().copied().collect();
            self.entries = std::mem::take(&mut self.entries)
                .into_iter()
                .enumerate()
                .filter(|(index, _)| !gone.contains(index))
                .map(|(_, entry)| entry)
                .collect();
            self.regroup();
            evicted = true;
        }
        let used = self.grouping.used();
        let before = self.entries.len();
        let start = self
            .grouping
            .cases
            .iter()
            .map(|case| case.started_at_ms)
            .min()
            .unwrap_or(u64::MAX)
            .saturating_sub(self.store.limits().focus_ms);
        self.entries = std::mem::take(&mut self.entries)
            .into_iter()
            .enumerate()
            .filter(|(index, entry)| match entry {
                Entry::Change(_) => used.contains(index),
                Entry::Presence(presence) => presence.at_ms >= start,
            })
            .map(|(_, entry)| entry)
            .collect();
        if evicted || self.entries.len() != before {
            self.regroup();
            self.store.rewrite(&self.entries)?;
        }
        let kept: HashSet<String> = self
            .grouping
            .cases
            .iter()
            .flat_map(|case| &case.steps)
            .filter_map(|step| step.keyframe.clone())
            .collect();
        self.store.prune_frames(&kept)
    }
}

fn clipped(event: &ChangeEvent, limit: usize) -> ChangeEvent {
    let clip = |text: &mut String| {
        if text.chars().count() > limit {
            *text = text.chars().take(limit).collect();
        }
    };
    let mut event = event.clone();
    match &mut event.change {
        Edit::Cell { before, after, .. } | Edit::Field { before, after, .. } => {
            clip(before);
            clip(after);
        }
        Edit::FileMove { .. } => {}
    }
    event
}
