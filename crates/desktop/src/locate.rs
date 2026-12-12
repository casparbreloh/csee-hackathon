use crate::{
    draw::{Element, Spot},
    marker::Rect,
};
use carry_agent::{Change, Target, table::place};
use std::collections::HashMap;

pub type Grid = Vec<Vec<String>>;
pub type Located<E> = Result<Vec<Option<Rect>>, LocateError<E>>;

const ZOOM: f64 = 1.25;
const MARGIN: f64 = 40.;
const CANVAS_TOP: f64 = 94.;

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub document: String,
    pub grid: Grid,
    pub origin: Option<(f64, f64)>,
    pub widths: Vec<f64>,
    pub heights: Vec<f64>,
    pub window: Option<Rect>,
}

pub trait Board {
    type Error;
    fn snapshot(&mut self, table: &str) -> Result<Snapshot, Self::Error>;
    fn survey(&mut self, table: &str) -> Result<Snapshot, Self::Error>;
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
    origins: HashMap<(String, String), (Rect, (f64, f64))>,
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
        Ok(cells(&snapshot, snapshot.origin, change))
    }

    pub fn locate_all<B: Board>(
        &mut self,
        board: &mut B,
        changes: &[Change],
    ) -> Vec<Located<B::Error>> {
        let mut seen: Option<(String, Snapshot)> = None;
        changes
            .iter()
            .map(|change| {
                let Target::Cells { table, .. } = &change.target else {
                    return Ok(Vec::new());
                };
                if let Some((read, snapshot)) = &seen
                    && read == table
                {
                    return Ok(cells(snapshot, snapshot.origin, change));
                }
                let snapshot = self.view(board, table)?;
                let placed = cells(&snapshot, snapshot.origin, change);
                seen = Some((table.clone(), snapshot));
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
            && let Some((seen, origin)) = self
                .origins
                .get(&(snapshot.document.clone(), table.to_owned()))
            && seen == window
            && board.window().ok().flatten().as_ref() == Some(window)
        {
            return Ok(Snapshot {
                origin: Some(*origin),
                ..snapshot.clone()
            });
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
        match (&snapshot.window, snapshot.origin) {
            (Some(window), Some(origin)) => {
                self.origins.insert(key, (*window, origin));
            }
            _ => {
                self.origins.remove(&key);
            }
        }
    }
}

fn area(snapshot: &Snapshot, (left, top): (f64, f64), row: usize, column: usize) -> Option<Rect> {
    let window = snapshot.window.as_ref()?;
    let Snapshot {
        widths, heights, ..
    } = snapshot;
    let x: f64 = widths.get(..column)?.iter().sum();
    let y: f64 = heights.get(..row)?.iter().sum();
    Some(Rect {
        x: window.x + MARGIN + ZOOM * (left + x),
        y: window.y + CANVAS_TOP + MARGIN + ZOOM * (top + y),
        width: ZOOM * widths.get(column)?,
        height: ZOOM * heights.get(row)?,
    })
}

pub fn layout(snapshot: &Snapshot) -> Vec<Spot> {
    let (Some(origin), Some(header)) = (snapshot.origin, snapshot.grid.first()) else {
        return Vec::new();
    };
    let mut spots = Vec::new();
    for (row, cells) in snapshot.grid.iter().enumerate().skip(1) {
        let Some(key) = cells
            .first()
            .map(|key| key.trim())
            .filter(|key| !key.is_empty())
        else {
            continue;
        };
        for (column, name) in header.iter().enumerate() {
            if let Some(rect) = area(snapshot, origin, row, column) {
                spots.push(Spot {
                    element: Element::Cell {
                        row: key.to_owned(),
                        column: name.trim().to_owned(),
                    },
                    rect,
                });
            }
        }
    }
    spots
}

fn cells(snapshot: &Snapshot, origin: Option<(f64, f64)>, change: &Change) -> Vec<Option<Rect>> {
    let Target::Cells { values, .. } = &change.target else {
        return Vec::new();
    };
    let (Some(origin), Ok(places)) = (origin, place::<()>(&snapshot.grid, change)) else {
        return vec![None; values.len()];
    };
    if snapshot.window.is_none() {
        return vec![None; values.len()];
    }
    places
        .iter()
        .map(|place| area(snapshot, origin, place.row, place.column))
        .collect()
}
