use crate::marker::{CURSOR, Rect};
use carry_agent::{
    Adapter, Cell, Change, Executed, Matcher, OfferExit, Plan, Routine, RoutineOffer, Target, Trace,
};
use std::{
    collections::{HashSet, VecDeque},
    io,
    ops::Range,
};
use unicode_segmentation::UnicodeSegmentation;

pub const LINE_CHARS: usize = 64;
const PREVIEW_ROWS: usize = 12;
const DETAIL_BYTES: usize = PREVIEW_ROWS * LINE_CHARS * char::MAX.len_utf8();

fn visible(text: &str) -> String {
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

pub fn ghost_cell(plan: &Plan) -> Option<&Cell> {
    let (change, also) = plan.in_place()?;
    let Target::Cells { values, .. } = &change.target else {
        return None;
    };
    let [cell] = values.as_slice() else {
        return None;
    };
    let files = also
        .iter()
        .all(|other| matches!(other.target, Target::File { .. }));
    (files && !cell.guessed && !cell.value.trim().is_empty()).then_some(cell)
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
    (text.len() <= DETAIL_BYTES).then(|| visible(text))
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
    limit: usize,
    prefer_words: bool,
) -> Option<usize> {
    let text = &line[start..];
    if text.chars().nth(limit).is_none() && fits(text) {
        return Some(text.len());
    }
    let mut ends = Vec::new();
    let mut count = 0;
    let mut end = 0;
    for unit in display_units(text) {
        count += unit.chars().count();
        if count > limit {
            break;
        }
        end += unit.len();
        if !keep.contains(&(start + end)) {
            ends.push(end);
        }
    }
    let (&max, shorter) = ends.split_last()?;
    let n = if max < text.len() && fits(&text[..max]) {
        ends.len()
    } else {
        shorter.partition_point(|&end| fits(&text[..end]))
    };
    let candidates = &ends[..n];
    let &last = candidates.last()?;
    if !prefer_words {
        return Some(last);
    }
    let space = candidates
        .iter()
        .rev()
        .copied()
        .find(|&end| text[..end].ends_with(' ') && !text[..end].trim().is_empty());
    Some(
        space
            .filter(|&end| end == last || fits(&text[..end]))
            .unwrap_or(last),
    )
}

pub fn items(changes: &[Change], fits: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    item_rows(changes, fits, LINE_CHARS)
}

fn item_rows(changes: &[Change], fits: impl Fn(&str) -> bool, limit: usize) -> Option<Vec<String>> {
    layout(changes, &fits, limit, true).or_else(|| layout(changes, &fits, limit, false))
}

pub struct Workflow {
    pub frame: Rect,
    pub rows: Vec<(Rect, String)>,
}

fn handoff(changes: &[Change]) -> bool {
    let Some((first, files)) = changes.split_first() else {
        return false;
    };
    let mut paths = HashSet::new();
    let valid = |value: &str| value.len() <= DETAIL_BYTES && !value.trim().is_empty();
    if files.is_empty() || changes.len() > PREVIEW_ROWS || !valid(&first.app) {
        return false;
    }
    let moves = match &first.target {
        Target::Cells { table, row, values } => {
            let mut columns = HashSet::new();
            if values.is_empty()
                || values.len() + files.len() > PREVIEW_ROWS
                || !valid(table)
                || !valid(row)
                || !values.iter().all(|cell| {
                    valid(&cell.column)
                        && valid(&cell.value)
                        && columns.insert(cell.column.trim().to_lowercase())
                })
            {
                return false;
            }
            files
        }
        Target::File { .. } => changes,
        Target::Text { .. } => return false,
    };
    moves.iter().all(|change| {
        let Target::File { name, from, to } = &change.target else {
            return false;
        };
        valid(&change.app)
            && valid(name)
            && [from, to].iter().all(|folder| {
                valid(folder)
                    && paths.insert((folder.trim().to_lowercase(), name.trim().to_lowercase()))
            })
    })
}

pub fn workflow(
    changes: &[Change],
    visible: Rect,
    key_width: f64,
    measure: impl Fn(&str) -> (f64, f64),
) -> Option<Workflow> {
    const PAD: f64 = 16.;
    const LINE: f64 = CURSOR + 2.;
    const MARGIN: f64 = 20.;
    if !handoff(changes)
        || ![
            visible.x,
            visible.y,
            visible.width,
            visible.height,
            key_width,
        ]
        .into_iter()
        .all(f64::is_finite)
        || key_width <= 0.
    {
        return None;
    }
    let reserve = CURSOR + key_width + 8.;
    let room = (visible.width - 2. * MARGIN).min(660.) - 2. * PAD - reserve;
    let fits =
        |(width, height): (f64, f64)| width > 0. && width <= room && height > 0. && height <= LINE;
    let lines = item_rows(changes, |text| fits(measure(text)), 96)?;
    let height = 2. * PAD + LINE * lines.len() as f64;
    if height + 2. * MARGIN > visible.height {
        return None;
    }
    let mut rows = Vec::with_capacity(lines.len());
    let mut widest = 0_f64;
    let mut y = visible.y + MARGIN + PAD;
    for line in lines {
        let size = measure(&line);
        if !fits(size) || line.trim().is_empty() {
            return None;
        }
        let width = size.0;
        widest = widest.max(width);
        rows.push((
            Rect {
                x: 0.,
                y,
                width,
                height: LINE,
            },
            line,
        ));
        y += LINE;
    }
    let width = (widest.max(rows.last()?.0.width + reserve) + 2. * PAD).ceil();
    let frame = Rect {
        x: (visible.x + (visible.width - width) / 2.).round(),
        y: visible.y + MARGIN,
        width,
        height,
    };
    for (row, _) in &mut rows {
        row.x = frame.x + PAD;
    }
    Some(Workflow { frame, rows })
}

fn layout(
    changes: &[Change],
    fits: &impl Fn(&str) -> bool,
    limit: usize,
    prefer_words: bool,
) -> Option<Vec<String>> {
    let mut rows = Vec::new();
    let mut push = |line: String, keep: Range<usize>| {
        if line
            .chars()
            .nth((PREVIEW_ROWS - rows.len()) * limit)
            .is_some()
        {
            return None;
        }
        let mut start = 0;
        while start < line.len() {
            if rows.len() == PREVIEW_ROWS {
                return None;
            }
            let end = start + row_end(&line, start, &keep, fits, limit, prefer_words)?;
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

pub struct Targets<A>(VecDeque<(Change, A)>);

impl<A> Targets<A> {
    pub fn bind<E>(
        changes: &[Change],
        mut build: impl FnMut(&Change) -> Result<A, E>,
    ) -> Result<Self, E> {
        let mut targets = VecDeque::with_capacity(changes.len());
        for change in changes {
            targets.push_back((change.clone(), build(change)?));
        }
        Ok(Self(targets))
    }

    pub fn locate<P, E>(
        &mut self,
        locate: impl FnOnce(&mut A, &Change) -> Result<Vec<Option<P>>, E>,
    ) -> Option<Vec<Option<P>>> {
        let (change, target) = self.0.front_mut()?;
        match locate(target, change) {
            Ok(areas) => Some(areas),
            Err(_) if matches!(change.target, Target::File { .. }) => None,
            Err(_) => Some(Vec::new()),
        }
    }

    pub fn take(&mut self, change: &Change) -> io::Result<A> {
        if let Some((expected, target)) = self.0.pop_front()
            && &expected == change
        {
            return Ok(target);
        }
        self.0.clear();
        Err(io::Error::other("No matching target was presented"))
    }
}

pub struct Placement<A, P> {
    pub app: String,
    pub targets: Targets<A>,
    pub areas: Vec<Vec<Option<P>>>,
}

impl<A, P: From<crate::marker::Rect>> Placement<A, P> {
    pub fn live<E>(
        changes: &[Change],
        explicit: bool,
        bundle: impl FnOnce(&str) -> Option<String>,
        build: impl FnMut(&Change) -> Result<A, E>,
        locate: impl FnOnce(&mut A, &Change) -> Result<Vec<Option<P>>, E>,
        locator: &mut crate::locate::Locator,
        board: &mut impl crate::locate::Board,
    ) -> Option<Self> {
        let first = changes.first()?;
        let app = bundle(&first.app)?;
        let mut targets = Targets::bind(changes, build).ok()?;
        let areas = if matches!(first.target, Target::Cells { .. }) {
            let rows = if explicit
                && changes.iter().all(|change| {
                    matches!(change.target, Target::Cells { .. })
                        && change.app.eq_ignore_ascii_case(&first.app)
                }) {
                changes
            } else {
                &changes[..1]
            };
            locator
                .locate_all(board, rows)
                .into_iter()
                .map(|placed| {
                    Some(
                        placed
                            .ok()?
                            .into_iter()
                            .map(|rect| rect.map(P::from))
                            .collect(),
                    )
                })
                .collect::<Option<_>>()?
        } else {
            vec![targets.locate(locate)?]
        };
        Some(Self {
            app,
            targets,
            areas,
        })
    }
}

pub struct Suggestion {
    pub items: Vec<String>,
    pub runs: usize,
    pub offer: RoutineOffer,
    pub trace: Trace,
}

fn parse(bytes: std::io::Result<Vec<u8>>) -> Option<Routine> {
    bytes.ok().and_then(|bytes| Routine::from_json(&bytes).ok())
}

pub async fn suggest(
    mut read: impl AsyncFnMut() -> std::io::Result<Vec<u8>>,
    fits: impl Fn(&str) -> bool,
) -> Result<Option<Suggestion>, Box<dyn std::error::Error>> {
    let routine = Routine::from_json(&read().await?).map_err(|_| "Invalid routine JSON")?;
    let (prepared, mut trace) = Trace::prepare_routine(Matcher::Identity, routine).await;
    let Some(prepared) = prepared? else {
        return Ok(None);
    };
    let Some(offer) = trace.confirm(prepared, parse(read().await)) else {
        return Ok(None);
    };
    Ok(items(offer.changes(), fits).map(|items| Suggestion {
        items,
        runs: offer.runs(),
        offer,
        trace,
    }))
}

pub async fn suggest_file(
    path: impl AsRef<std::path::Path>,
    fits: impl Fn(&str) -> bool,
) -> Result<Option<Suggestion>, Box<dyn std::error::Error>> {
    suggest(|| tokio::fs::read(path.as_ref()), fits).await
}

pub async fn accept_file<'s, E: 's>(
    offer: RoutineOffer,
    path: impl AsRef<std::path::Path>,
    adapter: impl FnMut(&Change) -> Result<Box<dyn Adapter<Error = E> + 's>, E>,
) -> Result<Executed<E>, &'static str> {
    let current = tokio::fs::read(path).await;
    accept(offer, || current, adapter)
}

pub const CHANGED: &str = "Something changed. Nothing was done.";
pub const UNREAD: &str = "Couldn’t recheck the offer. Nothing was done.";

pub fn accept<'s, E: 's>(
    offer: RoutineOffer,
    read: impl FnOnce() -> std::io::Result<Vec<u8>>,
    adapter: impl FnMut(&Change) -> Result<Box<dyn Adapter<Error = E> + 's>, E>,
) -> Result<Executed<E>, &'static str> {
    let Some(current) = parse(read()) else {
        offer.end(OfferExit::RefreshError);
        return Err(UNREAD);
    };
    offer.accept(&current, adapter).ok_or(CHANGED)
}
