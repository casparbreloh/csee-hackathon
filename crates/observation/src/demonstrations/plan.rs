use crate::changes::Edit;

use super::{Case, Step};

const SHORT: usize = 24;
const WORDS: usize = 20;

impl Case {
    pub fn plan(&self) -> Vec<String> {
        self.steps.iter().map(Step::line).collect()
    }
}

impl Step {
    pub fn line(&self) -> String {
        let app = &self.app.name;
        match &self.change {
            Edit::Cell {
                table,
                row_key,
                column,
                after,
                ..
            } if after.is_empty() => format!("{app} · {table} · row {row_key} · clear {column}"),
            Edit::Cell {
                table,
                row_key,
                column,
                after,
                ..
            } => format!("{app} · {table} · row {row_key} · set {column} = \"{after}\""),
            Edit::FileMove {
                name,
                from_folder,
                to_folder,
            } => format!(
                "{app} · move {name} from {} to {}",
                folder(from_folder),
                folder(to_folder)
            ),
            Edit::Field { label, after, .. } => {
                let place = self
                    .window
                    .as_deref()
                    .map(stem)
                    .filter(|window| !window.is_empty())
                    .map(|window| format!(" · {window}"))
                    .unwrap_or_default();
                let what = match label.as_deref().filter(|label| !label.trim().is_empty()) {
                    Some(label) if after.is_empty() => format!("clear {label}"),
                    Some(label) => format!("{label} = \"{}\"", short(after)),
                    None if after.is_empty() => "clear text".to_owned(),
                    None => format!("text \"{}\"", short(after)),
                };
                format!("{app}{place} · {what}")
            }
        }
    }
}

fn folder(path: &str) -> &str {
    if path.is_empty() {
        "the top folder"
    } else {
        path
    }
}

pub(super) fn short(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let joined = words.join(" ");
    if joined.chars().count() <= SHORT {
        return joined;
    }
    let mut kept = String::new();
    for word in &words {
        let next = if kept.is_empty() {
            word.to_string()
        } else {
            format!("{kept} {word}")
        };
        if next.chars().count() > WORDS {
            break;
        }
        kept = next;
    }
    if kept.is_empty() {
        kept = joined.chars().take(WORDS).collect();
    }
    format!("{kept} …")
}

pub(super) fn stem(title: &str) -> String {
    let title = title.split(" — ").next().unwrap_or(title).trim();
    let last = title.rsplit('/').next().unwrap_or(title);
    match last.rsplit_once('.') {
        Some((base, extension))
            if !base.is_empty()
                && (1..=5).contains(&extension.len())
                && extension.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            base.to_owned()
        }
        _ => last.to_owned(),
    }
}

pub(super) fn names(text: &str, item: &str) -> bool {
    if item.is_empty() {
        return false;
    }
    text.match_indices(item).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + item.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}
