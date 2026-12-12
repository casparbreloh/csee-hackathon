use crate::talk::selection;
use std::collections::HashSet;

pub const HINTS: usize = 100;
pub const HINT_CHARS: usize = 40;

pub fn hints<S: AsRef<str>>(strings: impl IntoIterator<Item = S>) -> Vec<String> {
    let mut seen = HashSet::new();
    strings
        .into_iter()
        .filter_map(|text| {
            let text = text.as_ref().trim();
            let short = text.chars().count() <= HINT_CHARS;
            let word = text.chars().any(char::is_alphabetic);
            (short && word && seen.insert(text.to_lowercase())).then(|| text.to_owned())
        })
        .take(HINTS)
        .collect()
}

pub fn table_hints(grid: &[Vec<String>], range: &str) -> Vec<String> {
    let Some(header) = grid.first() else {
        return Vec::new();
    };
    let (rows, column) = selection(grid, range).unwrap_or_default();
    let columns = match column.and_then(|name| header.iter().position(|h| h.trim() == name)) {
        Some(at) => vec![at],
        None if rows.is_empty() => Vec::new(),
        None => (1..header.len()).collect(),
    };
    let values = columns
        .into_iter()
        .flat_map(|at| grid[1..].iter().filter_map(move |row| row.get(at)));
    hints(header.iter().chain(values).chain(&rows))
}
