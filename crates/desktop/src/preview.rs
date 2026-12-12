use carry_agent::{Change, Matcher, Routine, Target};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub const LINE_CHARS: usize = 64;
const PREVIEW_ROWS: usize = 12;

pub fn visible(text: &str) -> String {
    let mut result = String::new();
    for c in text.chars() {
        if c.is_control()
            || matches!(c, '\\' | '"' | '\u{ad}' | '\u{61c}' | '\u{200b}'
            | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        {
            result.extend(c.escape_debug());
        } else {
            result.push(c);
        }
    }
    result
}

pub fn unambiguous_move(change: &Change) -> bool {
    let Target::File { name, to, .. } = &change.target else {
        return true;
    };
    !name.split_whitespace().any(|word| word == "to")
        && !to
            .split_whitespace()
            .any(|word| matches!(word, "to" | "in"))
        && !change.app.split_whitespace().any(|word| word == "in")
}

fn display_units(text: &str) -> impl Iterator<Item = &str> {
    let mut parts = text.graphemes(true);
    std::iter::from_fn(move || {
        let rest = parts.as_str();
        if parts.next()?.ends_with('\\') && parts.next()? == "u" {
            parts.by_ref().find(|part| part.starts_with('}'))?;
        }
        Some(&rest[..rest.len() - parts.as_str().len()])
    })
}

fn detail(text: &str) -> Option<String> {
    (text.len() <= PREVIEW_ROWS * LINE_CHARS * char::MAX.len_utf8()).then(|| visible(text))
}

fn component(text: &str) -> Option<String> {
    let text = detail(text)?;
    Some(if text.contains(['·', '→']) {
        format!("\"{text}\"")
    } else {
        text
    })
}

fn row_end(
    line: &str,
    start: usize,
    keep: &Range<usize>,
    fits: &impl Fn(&str) -> bool,
) -> Option<usize> {
    let text = &line[start..];
    if text.chars().nth(LINE_CHARS).is_none() && fits(text) {
        return Some(text.len());
    }
    let mut ends = Vec::new();
    let mut count = 0;
    let mut end = 0;
    for unit in display_units(text) {
        count += unit.chars().count();
        if count > LINE_CHARS {
            break;
        }
        end += unit.len();
        if !keep.contains(&(start + end)) {
            ends.push(end);
        }
    }
    let n = ends.partition_point(|&end| fits(&text[..end]));
    let candidates = &ends[..n];
    let &last = candidates.last()?;
    let space = candidates
        .iter()
        .rev()
        .copied()
        .find(|&end| text[..end].ends_with(' ') && !text[..end].trim().is_empty());
    Some(space.filter(|&end| fits(&text[..end])).unwrap_or(last))
}

pub fn items(changes: &[Change], fits: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let mut rows = Vec::new();
    let mut push = |line: String, keep: Range<usize>| {
        if line
            .chars()
            .nth((PREVIEW_ROWS - rows.len()) * LINE_CHARS)
            .is_some()
        {
            return None;
        }
        let mut start = 0;
        while start < line.len() {
            if rows.len() == PREVIEW_ROWS {
                return None;
            }
            let end = start + row_end(&line, start, &keep, &fits)?;
            rows.push(line[start..end].to_owned());
            start = end;
        }
        Some(())
    };
    for change in changes {
        let app = component(&change.app)?;
        let mut edit = |at: &str, label: &str, value: &str, guessed: bool| {
            let mut line = format!("{at} · {} → ", component(label)?);
            let start = line.len();
            line.push_str(if guessed { "? \"" } else { "\"" });
            let value = detail(value)?;
            let keep = if guessed {
                let first = display_units(&value).next().map_or(1, str::len);
                start + 1..line.len() + first
            } else {
                0..0
            };
            line.push_str(&value);
            line.push('"');
            push(line, keep)
        };
        match &change.target {
            Target::Cells { table, row, values } if !values.is_empty() => {
                let at = format!("{app} · {} · row \"{}\"", component(table)?, detail(row)?);
                for cell in values {
                    edit(&at, &cell.column, &cell.value, cell.guessed)?;
                }
            }
            Target::Text { fields } if !fields.is_empty() => {
                for field in fields {
                    edit(&app, &field.label, &field.value, field.guessed)?;
                }
            }
            Target::File { name, from, to } => {
                push(
                    format!(
                        "{app} · \"{}\" · \"{}\" → \"{}\"",
                        detail(name)?,
                        detail(from)?,
                        detail(to)?
                    ),
                    0..0,
                )?;
            }
            _ => push(format!("{app} · No edits"), 0..0)?,
        }
    }
    Some(rows)
}

pub struct Suggestion {
    pub items: Vec<String>,
    pub runs: usize,
}

pub async fn suggest(
    mut read: impl FnMut() -> std::io::Result<Vec<u8>>,
    fits: impl Fn(&str) -> bool,
) -> Result<Option<Suggestion>, Box<dyn std::error::Error>> {
    let routine = Routine::from_json(&read()?).map_err(|_| "Invalid routine JSON")?;
    let Some(preview) = routine.preview(Matcher::Identity).await? else {
        return Ok(None);
    };
    let Some(fresh) = read()
        .ok()
        .and_then(|bytes| Routine::from_json(&bytes).ok())
    else {
        return Ok(None);
    };
    Ok(preview
        .changes_at(&fresh)
        .and_then(|changes| items(changes, fits))
        .map(|items| Suggestion {
            items,
            runs: preview.runs(),
        }))
}
