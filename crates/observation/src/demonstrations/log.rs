use std::{
    collections::BTreeMap,
    io::{self, BufRead, Write},
};

use serde::{Deserialize, Serialize};

use crate::changes::Edit;

use super::{Case, plan};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogObject {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEvent {
    pub case: String,
    pub item: String,
    pub seq: usize,
    pub at: String,
    pub at_ms: u64,
    pub activity: String,
    pub app: String,
    pub objects: Vec<LogObject>,
    pub attributes: BTreeMap<String, String>,
}

pub fn events(cases: &[Case]) -> Vec<LogEvent> {
    cases
        .iter()
        .flat_map(|case| {
            case.steps.iter().enumerate().map(move |(index, step)| {
                let mut objects = vec![object("item", &case.item)];
                let mut attributes = BTreeMap::new();
                let activity = match &step.change {
                    Edit::Cell {
                        table,
                        row_key,
                        column,
                        after,
                        ..
                    } => {
                        objects.push(object("row", row_key));
                        objects.push(object("table", table));
                        attributes.insert(column.clone(), after.clone());
                        if after.is_empty() {
                            format!("{column} cleared")
                        } else {
                            format!("{column} set")
                        }
                    }
                    Edit::FileMove {
                        name,
                        from_folder,
                        to_folder,
                    } => {
                        objects.push(object("file", name));
                        objects.push(object("folder", from_folder));
                        objects.push(object("folder", to_folder));
                        attributes.insert("file".into(), name.clone());
                        attributes.insert("from".into(), from_folder.clone());
                        attributes.insert("to".into(), to_folder.clone());
                        "File moved".to_owned()
                    }
                    Edit::Field { label, after, .. } => {
                        if let Some(window) = step.window.as_deref().map(plan::stem) {
                            objects.push(object("document", &window));
                        }
                        let label = label.as_deref().filter(|label| !label.trim().is_empty());
                        if let Some(label) = label {
                            attributes.insert("label".into(), label.to_owned());
                        }
                        attributes.insert("chars".into(), after.chars().count().to_string());
                        format!("{} written", label.unwrap_or("Text"))
                    }
                };
                LogEvent {
                    case: case.id.clone(),
                    item: case.item.clone(),
                    seq: index + 1,
                    at: iso(step.at_ms),
                    at_ms: step.at_ms,
                    activity,
                    app: step.app.name.clone(),
                    objects,
                    attributes,
                }
            })
        })
        .collect()
}

pub fn write(cases: &[Case], mut out: impl Write) -> io::Result<()> {
    for event in events(cases) {
        serde_json::to_writer(&mut out, &event).map_err(io::Error::other)?;
        out.write_all(b"\n")?;
    }
    Ok(())
}

pub fn read(input: impl BufRead) -> io::Result<Vec<LogEvent>> {
    input
        .lines()
        .filter(|line| line.as_ref().map_or(true, |line| !line.trim().is_empty()))
        .map(|line| {
            serde_json::from_str(&line?)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        })
        .collect()
}

fn object(kind: &str, id: &str) -> LogObject {
    LogObject {
        kind: kind.into(),
        id: id.into(),
    }
}

fn iso(at_ms: u64) -> String {
    let seconds = at_ms / 1000;
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
        at_ms % 1000
    )
}
