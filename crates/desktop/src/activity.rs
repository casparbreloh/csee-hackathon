use crate::talk::cell;
use std::{
    collections::{HashSet, VecDeque},
    time::{Duration, Instant},
};

pub const QUIET: Duration = Duration::from_millis(250);

pub struct Pause<T> {
    last: Option<T>,
    pending: Option<Instant>,
}

impl<T> Default for Pause<T> {
    fn default() -> Self {
        Self {
            last: None,
            pending: None,
        }
    }
}

impl<T: PartialEq> Pause<T> {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn due(&mut self, now: Instant, input: T) -> bool {
        if self.last.as_ref() != Some(&input) {
            self.last = Some(input);
            self.pending = Some(now + QUIET);
        }
        self.pending.take_if(|until| now >= *until).is_some()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Targets {
    pub rows: Vec<String>,
    pub columns: Vec<String>,
}

impl Targets {
    pub fn read(grid: &[Vec<String>], range: &str) -> Option<Self> {
        let (start, end) = range.split_once(':').unwrap_or((range, range));
        let (left, top) = cell(start.trim())?;
        let (right, bottom) = cell(end.trim())?;
        if left == 0
            || top == 0
            || left > right
            || top > bottom
            || bottom >= grid.len()
            || right >= grid.first()?.len()
            || (bottom - top + 1).checked_mul(right - left + 1)? > 32
        {
            return None;
        }
        let mut keys = HashSet::new();
        let unique = |names: &[String]| {
            let mut seen = HashSet::new();
            names
                .iter()
                .all(|n| !n.trim().is_empty() && seen.insert(n.trim().to_lowercase()))
        };
        let header = &grid[0];
        if !unique(header)
            || grid[1..].iter().any(|r| {
                r.len() != header.len() || (!r[0].is_empty() && !keys.insert(r[0].to_lowercase()))
            })
        {
            return None;
        }
        let mut rows = Vec::new();
        for row in &grid[top..=bottom] {
            if row[0].trim().is_empty() || row[left..=right].iter().any(|value| !value.is_empty()) {
                return None;
            }
            rows.push(row[0].clone());
        }
        Some(Self {
            rows,
            columns: header[left..=right].to_vec(),
        })
    }
}

type Scope<'a> = (&'a str, &'a str, &'a [String]);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Response {
    Verified,
    Dismissed,
}

#[derive(Default)]
pub struct Feedback(VecDeque<(String, String, Vec<String>, Response)>);

impl Feedback {
    pub fn record(&mut self, (document, table, columns): Scope<'_>, response: Response) {
        self.0
            .push_front((document.into(), table.into(), columns.to_vec(), response));
        self.0.truncate(12);
    }

    pub fn signals(&self, (document, table, columns): Scope<'_>) -> (u32, u32) {
        let mut yes = 0;
        let mut no = 0;
        for (d, t, c, answer) in &self.0 {
            if d == document && t == table && c == columns {
                match answer {
                    Response::Verified => yes += 1,
                    Response::Dismissed => no += 1,
                }
            }
        }
        (yes, no)
    }
}

pub fn still_selected(before: [u32; 7], current: [u32; 7]) -> bool {
    current[1..] == before[1..] && current[0].wrapping_sub(before[0]) <= 1
}
