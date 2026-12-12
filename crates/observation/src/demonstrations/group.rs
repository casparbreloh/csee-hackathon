use std::collections::{HashMap, HashSet};

use crate::changes::{ChangeEvent, Edit, Spot};

use super::{Case, Entry, Limits, Step, plan, store};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Fate {
    Context,
    NoItem,
    Full,
    Reverted(String),
    Step {
        case: usize,
        step: usize,
        merged: bool,
    },
}

#[derive(Default)]
pub(super) struct Grouping {
    pub(super) cases: Vec<Case>,
    pub(super) sources: Vec<Vec<usize>>,
    pub(super) fates: Vec<Fate>,
}

struct Building {
    item: String,
    session_id: String,
    first_at_ms: u64,
    updated_at_ms: u64,
    steps: Vec<(Step, Vec<usize>)>,
}

impl Grouping {
    pub(super) fn of(entries: &[Entry], limits: &Limits, frames: &HashMap<String, u64>) -> Self {
        let mut building: Vec<Building> = Vec::new();
        let mut fates = Vec::with_capacity(entries.len());
        let mut focus: Option<(String, u64)> = None;
        for (index, entry) in entries.iter().enumerate() {
            let event = match entry {
                Entry::Presence(presence) => {
                    let item = match &presence.at {
                        Spot::Row { row_key, .. } => Some(row_key.clone()),
                        Spot::File { name, .. } => Some(plan::stem(name)),
                        Spot::Field { .. } => presence.window.as_deref().map(plan::stem),
                    };
                    if let Some(item) = item.filter(|item| !item.is_empty()) {
                        focus = Some((item, presence.at_ms));
                    }
                    fates.push(Fate::Context);
                    continue;
                }
                Entry::Change(event) => event,
            };
            let fate = place(&mut building, &mut focus, index, event, limits);
            fates.push(fate);
        }
        let mut remap = HashMap::new();
        let mut cases = Vec::new();
        let mut sources = Vec::new();
        for (old, case) in building.into_iter().enumerate() {
            if case.steps.is_empty() {
                continue;
            }
            remap.insert(old, cases.len());
            let started_at_ms = case.first_at_ms;
            sources.push(
                case.steps
                    .iter()
                    .flat_map(|(_, from)| from.clone())
                    .collect(),
            );
            cases.push(Case {
                id: format!("{started_at_ms}-{}", store::slug(&case.item)),
                item: case.item,
                session_id: case.session_id,
                started_at_ms,
                updated_at_ms: case.updated_at_ms,
                steps: case
                    .steps
                    .into_iter()
                    .map(|(mut step, from)| {
                        step.keyframe = from
                            .last()
                            .and_then(|&last| match &entries[last] {
                                Entry::Change(event) => {
                                    Some(store::frame_name(&event.session_id, event.sequence))
                                }
                                Entry::Presence(_) => None,
                            })
                            .filter(|name| frames.contains_key(name));
                        step
                    })
                    .collect(),
            });
        }
        let mut seen = HashMap::<String, usize>::new();
        for case in &mut cases {
            let count = seen.entry(case.id.clone()).or_default();
            *count += 1;
            if *count > 1 {
                case.id = format!("{}-{count}", case.id);
            }
        }
        let fates = fates
            .into_iter()
            .map(|fate| match fate {
                Fate::Step { case, step, merged } => match remap.get(&case) {
                    Some(&case) => Fate::Step { case, step, merged },
                    None => Fate::Context,
                },
                other => other,
            })
            .collect();
        Self {
            cases,
            sources,
            fates,
        }
    }

    pub(super) fn used(&self) -> HashSet<usize> {
        self.sources.iter().flatten().copied().collect()
    }
}

fn place(
    building: &mut Vec<Building>,
    focus: &mut Option<(String, u64)>,
    index: usize,
    event: &ChangeEvent,
    limits: &Limits,
) -> Fate {
    let own = match &event.change {
        Edit::Cell { row_key, .. } => Some(row_key.clone()),
        Edit::FileMove { name, .. } => Some(plan::stem(name)),
        Edit::Field { .. } => event.window.as_deref().map(plan::stem),
    }
    .filter(|item| !item.is_empty());
    let is_field = matches!(event.change, Edit::Field { .. });
    let fresh = focus
        .as_ref()
        .filter(|(_, at)| event.at_ms.abs_diff(*at) <= limits.focus_ms)
        .map(|(item, _)| item.clone());
    let open = |names: &dyn Fn(&str) -> bool| {
        building
            .iter()
            .enumerate()
            .filter(|(_, case)| event.at_ms.saturating_sub(case.updated_at_ms) <= limits.join_ms)
            .filter(|(_, case)| names(&case.item))
            .max_by_key(|(_, case)| case.updated_at_ms)
            .map(|(index, _)| index)
    };
    let found = own
        .as_deref()
        .and_then(|own| open(&|item| plan::names(own, item)))
        .or_else(|| {
            let focus = fresh.as_deref().filter(|_| is_field)?;
            open(&|item| item == focus)
        });
    let case = match found {
        Some(case) => case,
        None => {
            let item = if is_field { fresh.or(own) } else { own };
            let Some(item) = item else {
                return Fate::NoItem;
            };
            building.push(Building {
                item,
                session_id: event.session_id.clone(),
                first_at_ms: event.at_ms,
                updated_at_ms: event.at_ms,
                steps: Vec::new(),
            });
            building.len() - 1
        }
    };
    let current = &mut building[case];
    let last = current
        .steps
        .last()
        .filter(|(step, _)| step.app == event.app && same_target(&step.change, &event.change));
    let fate = match last.map(|(step, _)| merge(&step.change, &event.change)) {
        Some(None) => {
            current.steps.pop();
            Fate::Reverted(format!(
                "{}-{}",
                current.first_at_ms,
                store::slug(&current.item)
            ))
        }
        Some(Some(change)) => {
            if let Some((step, from)) = current.steps.last_mut() {
                step.at_ms = event.at_ms;
                step.window.clone_from(&event.window);
                step.change = change;
                from.push(index);
            }
            Fate::Step {
                case,
                step: current.steps.len() - 1,
                merged: true,
            }
        }
        None if current.steps.len() >= limits.max_steps => return Fate::Full,
        None => {
            current.steps.push((
                Step {
                    at_ms: event.at_ms,
                    app: event.app.clone(),
                    window: event.window.clone(),
                    change: event.change.clone(),
                    keyframe: None,
                },
                vec![index],
            ));
            Fate::Step {
                case,
                step: current.steps.len() - 1,
                merged: false,
            }
        }
    };
    current.updated_at_ms = event.at_ms;
    *focus = Some((current.item.clone(), event.at_ms));
    fate
}

fn same_target(old: &Edit, new: &Edit) -> bool {
    match (old, new) {
        (
            Edit::Cell {
                document,
                table,
                row_key,
                column,
                ..
            },
            Edit::Cell {
                document: d,
                table: t,
                row_key: r,
                column: c,
                ..
            },
        ) => document == d && table == t && row_key == r && column == c,
        (
            Edit::Field { label, role, .. },
            Edit::Field {
                label: l, role: r, ..
            },
        ) => label == l && role == r,
        (Edit::FileMove { name, .. }, Edit::FileMove { name: n, .. }) => name == n,
        _ => false,
    }
}

fn merge(old: &Edit, new: &Edit) -> Option<Edit> {
    let mut merged = new.clone();
    match (&mut merged, old) {
        (Edit::Cell { before, .. }, Edit::Cell { before: first, .. })
        | (Edit::Field { before, .. }, Edit::Field { before: first, .. })
        | (
            Edit::FileMove {
                from_folder: before,
                ..
            },
            Edit::FileMove {
                from_folder: first, ..
            },
        ) => before.clone_from(first),
        _ => {}
    }
    let unchanged = match &merged {
        Edit::Cell { before, after, .. } | Edit::Field { before, after, .. } => before == after,
        Edit::FileMove {
            from_folder,
            to_folder,
            ..
        } => from_folder == to_folder,
    };
    (!unchanged).then_some(merged)
}
