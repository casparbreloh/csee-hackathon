use crate::marker::Rect;
use carry_agent::{Change, Target, table::place};
use std::collections::HashMap;

pub type Grid = Vec<Vec<String>>;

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
        let fresh = self.kept.take().filter(|(read, _)| read == table);
        if let Some((_, snapshot)) = &fresh
            && let Some(window) = &snapshot.window
            && let Some((seen, origin)) = self
                .origins
                .get(&(snapshot.document.clone(), table.clone()))
            && seen == window
            && board.window().ok().flatten().as_ref() == Some(window)
        {
            return Ok(cells(snapshot, Some(*origin), change));
        }
        let snapshot = board.survey(table).map_err(LocateError::Read)?;
        if let Some((_, prior)) = fresh
            && (snapshot.document != prior.document || snapshot.grid != prior.grid)
        {
            return Err(LocateError::Changed);
        }
        self.remember(table, &snapshot);
        Ok(cells(&snapshot, snapshot.origin, change))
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

fn cells(snapshot: &Snapshot, origin: Option<(f64, f64)>, change: &Change) -> Vec<Option<Rect>> {
    let Target::Cells { values, .. } = &change.target else {
        return Vec::new();
    };
    let (Some(window), Some((left, top)), Ok(places)) = (
        &snapshot.window,
        origin,
        place::<()>(&snapshot.grid, change),
    ) else {
        return vec![None; values.len()];
    };
    let Snapshot {
        widths, heights, ..
    } = snapshot;
    places
        .iter()
        .map(|place| {
            let x: f64 = widths.get(..place.column)?.iter().sum();
            let y: f64 = heights.get(..place.row)?.iter().sum();
            Some(Rect {
                x: window.x + MARGIN + ZOOM * (left + x),
                y: window.y + CANVAS_TOP + MARGIN + ZOOM * (top + y),
                width: ZOOM * widths.get(place.column)?,
                height: ZOOM * heights.get(place.row)?,
            })
        })
        .collect()
}
