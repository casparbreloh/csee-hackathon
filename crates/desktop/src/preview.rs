use carry_agent::{Change, Matcher, Routine, Target};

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

fn component(text: &str) -> String {
    if text.contains(['·', '→']) {
        format!("\"{}\"", visible(text))
    } else {
        visible(text)
    }
}

pub fn items(changes: &[Change], fits: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let mut rows = Vec::new();
    let mut push = |line: String| {
        let mut rest = line.as_str();
        while !rest.is_empty() {
            if rows.len() == PREVIEW_ROWS {
                return None;
            }
            let mut end = rest
                .char_indices()
                .nth(LINE_CHARS + 1)
                .map_or(rest.len(), |(i, _)| i);
            while rest[..end].chars().count() > LINE_CHARS || !fits(&rest[..end]) {
                end = rest[..end]
                    .trim_end()
                    .rmatch_indices(' ')
                    .find(|(i, _)| !rest[..*i].ends_with('?'))
                    .map_or_else(|| rest.floor_char_boundary(end / 2), |(i, _)| i + 1);
                if end == 0 {
                    return None;
                }
            }
            rows.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
        Some(())
    };
    let edit = |at: &str, label: &str, value: &str, guessed: bool| {
        let mark = if guessed { "? " } else { "" };
        format!("{at} · {} → {mark}\"{}\"", component(label), visible(value))
    };
    for change in changes {
        let app = component(&change.app);
        match &change.target {
            Target::Cells { table, row, values } if !values.is_empty() => {
                let at = format!("{app} · {} · row \"{}\"", component(table), visible(row));
                for cell in values {
                    push(edit(&at, &cell.column, &cell.value, cell.guessed))?;
                }
            }
            Target::Text { fields } if !fields.is_empty() => {
                for field in fields {
                    push(edit(&app, &field.label, &field.value, field.guessed))?;
                }
            }
            Target::File { name, from, to } => {
                push(format!(
                    "{app} · \"{}\" · \"{}\" → \"{}\"",
                    visible(name),
                    visible(from),
                    visible(to)
                ))?;
            }
            _ => push(format!("{app} · No edits"))?,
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
