use super::{Act, BATCH, Batch, Brief, Expect, Failure, Observation, Pilot, Plan, Planned, Task};
use crate::{Target, text::same_label};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Edited {
    pub app: String,
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
}

pub struct Replay<P> {
    pub inner: P,
    window: Option<String>,
    cursor: usize,
    written: Vec<usize>,
    fallen: bool,
    pub replayed: usize,
}

pub enum Replayed<T> {
    Shown(Batch),
    Model(T),
}

impl<T: Plan> Plan for Replayed<T> {
    async fn next(&mut self) -> Result<Option<Planned>, Failure> {
        match self {
            Replayed::Shown(batch) => batch.next().await,
            Replayed::Model(plan) => plan.next().await,
        }
    }

    fn reason(&self) -> &str {
        match self {
            Replayed::Shown(batch) => batch.reason(),
            Replayed::Model(plan) => plan.reason(),
        }
    }
}

const REASON: &str = "Replaying the demonstration";

fn change_for(edit: &Edited, task: &Task) -> Option<(usize, Option<String>)> {
    task.changes
        .iter()
        .enumerate()
        .filter(|(_, change)| same_label(&change.app, &edit.app))
        .find_map(|(index, change)| match (&change.target, &edit.label) {
            (Target::Text { fields }, Some(label)) => fields
                .iter()
                .find(|field| same_label(&field.label, label))
                .map(|field| (index, Some(field.value.clone()))),
            (Target::Cells { values, .. }, Some(label)) => values
                .iter()
                .any(|cell| same_label(&cell.column, label))
                .then_some((index, None)),
            (Target::File { .. }, _) => Some((index, None)),
            _ => None,
        })
}

fn element(frame: &Observation, edit: &Edited) -> Option<u32> {
    let label = edit.label.as_deref()?;
    let mut found = frame.marks.iter().filter(|mark| {
        !mark.secure()
            && same_label(&mark.label, label)
            && edit.role.as_ref().is_none_or(|role| &mark.role == role)
    });
    match (found.next(), found.next()) {
        (Some(mark), None) => Some(mark.id),
        _ => None,
    }
}

impl<P> Replay<P> {
    pub fn new(inner: P, window: Option<String>) -> Self {
        Self {
            inner,
            window,
            cursor: 0,
            written: Vec::new(),
            fallen: false,
            replayed: 0,
        }
    }

    fn raise(&self, frame: &Observation) -> Result<Option<Planned>, ()> {
        let Some(window) = &self.window else {
            return Ok(None);
        };
        if same_label(&frame.title, window) {
            return Ok(None);
        }
        let mark = frame
            .marks
            .iter()
            .find(|mark| mark.role == "AXWindow" && same_label(&mark.label, window))
            .ok_or(())?;
        Ok(Some(Planned {
            act: Act::Press { press: mark.id },
            expect: Some(Expect::Window {
                window: window.clone(),
            }),
        }))
    }

    fn batch(&mut self, brief: &Brief<'_>) -> Option<Batch> {
        let edits = &brief.demonstration?.edits;
        let frame = brief.frame;
        let mut steps: Vec<Planned> = self.raise(frame).ok()?.into_iter().collect();
        let raised = !steps.is_empty();
        while let Some(edit) = edits.get(self.cursor)
            && steps.len() < BATCH
        {
            let elsewhere = self.window.is_none()
                && edit
                    .window
                    .as_ref()
                    .is_some_and(|window| !same_label(&frame.title, window));
            let Some((index, value)) = change_for(edit, brief.task).filter(|_| !elsewhere) else {
                return None;
            };
            if brief.writable.get(index).copied().unwrap_or(false) {
                if !self.written.contains(&index) {
                    self.written.push(index);
                    steps.push(Planned {
                        act: Act::Write { write: index },
                        expect: None,
                    });
                }
                self.cursor += 1;
                continue;
            }
            if raised {
                break;
            }
            let (Some(id), Some(text)) = (element(frame, edit), value) else {
                return None;
            };
            steps.push(Planned {
                act: Act::Set {
                    set: id,
                    text: text.clone(),
                },
                expect: Some(Expect::Value { id, value: text }),
            });
            self.cursor += 1;
        }
        (!steps.is_empty()).then(|| Batch {
            steps,
            reason: REASON.into(),
        })
    }
}

impl<P: Pilot> Pilot for Replay<P> {
    type Plan = Replayed<P::Plan>;

    async fn plan(&mut self, brief: &Brief<'_>) -> Result<Self::Plan, Failure> {
        if !self.fallen
            && brief.mismatch.is_none()
            && let Some(batch) = self.batch(brief)
        {
            self.replayed += 1;
            return Ok(Replayed::Shown(batch));
        }
        self.fallen = true;
        Ok(Replayed::Model(self.inner.plan(brief).await?))
    }
}
