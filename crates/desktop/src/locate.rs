#[cfg(target_os = "macos")]
mod foreground;
#[cfg(target_os = "macos")]
pub use foreground::Foreground;
mod grid;
#[cfg(target_os = "macos")]
pub mod sheet_window;
use crate::marker::Rect;
use carry_agent::{Change, Target, table::place};
pub use grid::grid_frame;
use std::collections::HashMap;

pub type Grid = Vec<Vec<String>>;
pub type Located<E> = Result<Vec<Option<Rect>>, LocateError<E>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub document: String,
    pub grid: Grid,
    pub widths: Vec<f64>,
    pub heights: Vec<f64>,
    pub window: Option<Rect>,
}

impl Snapshot {
    pub fn positions(&self, frame: Rect, changes: &[Change]) -> Vec<Vec<Option<Rect>>> {
        changes
            .iter()
            .map(|change| cells(self, Some(frame), change))
            .collect()
    }
}

pub trait Board {
    type Error;
    fn snapshot(&mut self, table: &str) -> Result<Snapshot, Self::Error>;
    fn survey(&mut self, table: &str) -> Result<Snapshot, Self::Error>;
    fn visible_grid(&mut self, snapshot: &Snapshot) -> Option<Rect>;
    fn window(&mut self) -> Result<Option<Rect>, Self::Error>;
}

#[derive(Debug)]
pub enum LocateError<E> {
    Read(E),
    Changed,
}

#[derive(Default)]
pub struct Locator {
    kept: Option<(String, Snapshot)>,
    windows: HashMap<(String, String), Rect>,
}

impl Locator {
    pub fn prepare<B: Board>(&mut self, board: &mut B, table: &str) -> Result<Grid, B::Error> {
        self.kept = None;
        let snapshot = board.survey(table)?;
        self.remember(table, &snapshot);
        Ok(snapshot.grid)
    }

    pub fn read<B: Board>(&mut self, board: &mut B, table: &str) -> Result<Grid, B::Error> {
        self.kept = None;
        let snapshot = board.snapshot(table)?;
        let grid = snapshot.grid.clone();
        self.kept = Some((table.to_owned(), snapshot));
        Ok(grid)
    }

    pub fn locate<B: Board>(
        &mut self,
        board: &mut B,
        change: &Change,
    ) -> Result<Vec<Option<Rect>>, LocateError<B::Error>> {
        let Target::Cells { table, .. } = &change.target else {
            return Ok(Vec::new());
        };
        let snapshot = self.view(board, table)?;
        Ok(cells(&snapshot, board.visible_grid(&snapshot), change))
    }

    pub fn locate_all<B: Board>(
        &mut self,
        board: &mut B,
        changes: &[Change],
    ) -> Vec<Located<B::Error>> {
        let mut seen: Option<(String, Snapshot, Option<Rect>)> = None;
        changes
            .iter()
            .map(|change| {
                let Target::Cells { table, .. } = &change.target else {
                    return Ok(Vec::new());
                };
                if let Some((read, snapshot, frame)) = &seen
                    && read == table
                {
                    return Ok(cells(snapshot, *frame, change));
                }
                let snapshot = self.view(board, table)?;
                let frame = board.visible_grid(&snapshot);
                let placed = cells(&snapshot, frame, change);
                seen = Some((table.clone(), snapshot, frame));
                Ok(placed)
            })
            .collect()
    }

    fn view<B: Board>(
        &mut self,
        board: &mut B,
        table: &str,
    ) -> Result<Snapshot, LocateError<B::Error>> {
        let fresh = self.kept.take().filter(|(read, _)| read == table);
        if let Some((_, snapshot)) = &fresh
            && let Some(window) = &snapshot.window
            && let Some(seen) = self
                .windows
                .get(&(snapshot.document.clone(), table.to_owned()))
            && seen == window
            && board.window().ok().flatten().as_ref() == Some(window)
        {
            return Ok(snapshot.clone());
        }
        let snapshot = board.survey(table).map_err(LocateError::Read)?;
        if let Some((_, prior)) = fresh
            && (snapshot.document != prior.document || snapshot.grid != prior.grid)
        {
            return Err(LocateError::Changed);
        }
        self.remember(table, &snapshot);
        Ok(snapshot)
    }

    fn remember(&mut self, table: &str, snapshot: &Snapshot) {
        let key = (snapshot.document.clone(), table.to_owned());
        if let Some(window) = snapshot.window {
            self.windows.insert(key, window);
        } else {
            self.windows.remove(&key);
        }
    }
}

fn area(snapshot: &Snapshot, frame: Rect, row: usize, column: usize) -> Option<Rect> {
    let window = snapshot.window.as_ref()?;
    let Snapshot {
        widths, heights, ..
    } = snapshot;
    let x: f64 = widths.get(..column)?.iter().sum();
    let y: f64 = heights.get(..row)?.iter().sum();
    let sx = frame.width / widths.iter().sum::<f64>();
    let sy = frame.height / heights.iter().sum::<f64>();
    Some(Rect {
        x: window.x + frame.x + x * sx,
        y: window.y + frame.y + y * sy,
        width: sx * widths.get(column)?,
        height: sy * heights.get(row)?,
    })
}

fn cells(snapshot: &Snapshot, frame: Option<Rect>, change: &Change) -> Vec<Option<Rect>> {
    let Target::Cells { values, .. } = &change.target else {
        return Vec::new();
    };
    let (Some(frame), Ok(places)) = (frame, place::<()>(&snapshot.grid, change)) else {
        return vec![None; values.len()];
    };
    if snapshot.window.is_none() {
        return vec![None; values.len()];
    }
    places
        .iter()
        .map(|place| area(snapshot, frame, place.row, place.column))
        .collect()
}
