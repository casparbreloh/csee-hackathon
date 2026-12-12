use crate::changes::Edit;

use super::{Case, Step};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Table {
        app: String,
        table: String,
        columns: Vec<String>,
    },
    Form {
        app: String,
        labels: Vec<String>,
    },
    Folder {
        folder: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub item: Option<String>,
    pub place: Option<Place>,
    pub done: Vec<Edit>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Shape {
    Cell { table: String, column: String },
    Text { name: String },
    File { from: String, to: String },
}

fn shape(edit: &Edit) -> Shape {
    match edit {
        Edit::Cell { table, column, .. } => Shape::Cell {
            table: table.clone(),
            column: column.clone(),
        },
        Edit::Field { label, role, .. } => Shape::Text {
            name: label.clone().or_else(|| role.clone()).unwrap_or_default(),
        },
        Edit::FileMove {
            from_folder,
            to_folder,
            ..
        } => Shape::File {
            from: from_folder.clone(),
            to: to_folder.clone(),
        },
    }
}

fn value(edit: &Edit) -> &str {
    match edit {
        Edit::Cell { after, .. } | Edit::Field { after, .. } => after,
        Edit::FileMove { to_folder, .. } => to_folder,
    }
}

pub fn recall<'a>(cases: &'a [Case], query: &Query) -> Option<Vec<&'a Case>> {
    if query.place.is_none() && query.done.is_empty() {
        return None;
    }
    let done: Vec<(Shape, &str)> = query
        .done
        .iter()
        .map(|edit| (shape(edit), value(edit)))
        .collect();
    let fits: Vec<(&Case, usize)> = cases
        .iter()
        .filter(|case| query.item.as_deref() != Some(case.item.as_str()))
        .filter(|case| query.place.as_ref().is_none_or(|place| at(case, place)))
        .filter_map(|case| {
            if case.steps.len() < done.len() {
                return None;
            }
            let mut agree = 0;
            for (step, (expected, wanted)) in case.steps.iter().zip(&done) {
                if shape(&step.change) != *expected {
                    return None;
                }
                agree += usize::from(value(&step.change) == *wanted);
            }
            Some((case, agree))
        })
        .collect();
    let best = fits.iter().map(|(_, agree)| *agree).max()?;
    let kept: Vec<&Case> = fits
        .into_iter()
        .filter(|(_, agree)| *agree == best)
        .map(|(case, _)| case)
        .collect();
    let mut groups: Vec<(Vec<Shape>, Vec<&Case>)> = Vec::new();
    for case in &kept {
        let rest: Vec<Shape> = case.steps[done.len()..]
            .iter()
            .map(|step| shape(&step.change))
            .collect();
        match groups.iter_mut().find(|(shapes, _)| *shapes == rest) {
            Some((_, members)) => members.push(case),
            None => groups.push((rest, vec![case])),
        }
    }
    let (_, mut winners) = groups
        .into_iter()
        .max_by_key(|(_, members)| members.len())?;
    if winners.len() * 2 <= kept.len() {
        return None;
    }
    winners.sort_by_key(|case| std::cmp::Reverse(case.updated_at_ms));
    Some(winners)
}

fn at(case: &Case, place: &Place) -> bool {
    match place {
        Place::Table {
            app,
            table,
            columns,
        } => {
            let edited: Vec<&str> = case
                .steps
                .iter()
                .filter(|step| step.app.name == *app)
                .filter_map(|step| match &step.change {
                    Edit::Cell {
                        table: t, column, ..
                    } if t == table => Some(column.as_str()),
                    _ => None,
                })
                .collect();
            !edited.is_empty()
                && (columns.is_empty()
                    || edited
                        .iter()
                        .all(|column| columns.iter().any(|c| c == column)))
        }
        Place::Form { app, labels } => {
            let named: Vec<&str> = case
                .steps
                .iter()
                .filter(|step| step.app.name == *app)
                .filter_map(label)
                .collect();
            !named.is_empty()
                && named
                    .iter()
                    .all(|name| labels.iter().any(|label| label == name))
        }
        Place::Folder { folder } => case.steps.iter().any(|step| {
            matches!(&step.change, Edit::FileMove { from_folder, .. } if from_folder == folder)
        }),
    }
}

fn label(step: &Step) -> Option<&str> {
    match &step.change {
        Edit::Field {
            label: Some(label), ..
        } => Some(label),
        _ => None,
    }
}
