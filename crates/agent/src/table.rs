use crate::{Adapter, Cell, Change, Target, text::same_text};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Edit {
    pub row: usize,
    pub column: usize,
    pub key: String,
    pub before: String,
    pub value: String,
}

pub trait Sheet {
    type Error;
    fn grid(&mut self, table: &str) -> Result<Vec<Vec<String>>, Self::Error>;
    fn write(&mut self, table: &str, edits: &[Edit]) -> Result<bool, Self::Error>;
}

impl<S: Sheet + ?Sized> Sheet for &mut S {
    type Error = S::Error;

    fn grid(&mut self, table: &str) -> Result<Vec<Vec<String>>, Self::Error> {
        (**self).grid(table)
    }

    fn write(&mut self, table: &str, edits: &[Edit]) -> Result<bool, Self::Error> {
        (**self).write(table, edits)
    }
}

#[derive(Debug, Eq, PartialEq, thiserror::Error)]
pub enum TableError<E> {
    #[error("the table adapter only fills cells")]
    NotCells,
    #[error("no row is keyed {0}")]
    NoRow(String),
    #[error("more than one row is keyed {0}")]
    RowTwice(String),
    #[error("no column is named {0}")]
    NoColumn(String),
    #[error("column {0} is named more than once")]
    ColumnTwice(String),
    #[error("{0} is the key column and is never written")]
    KeyColumn(String),
    #[error("{0}")]
    Sheet(E),
}

pub struct Place<'c> {
    pub row: usize,
    pub column: usize,
    pub cell: &'c Cell,
    pub now: String,
}

fn header(name: &str) -> String {
    name.trim().to_lowercase()
}

pub fn place<'c, E>(
    grid: &[Vec<String>],
    change: &'c Change,
) -> Result<Vec<Place<'c>>, TableError<E>> {
    let Target::Cells { row, values, .. } = &change.target else {
        return Err(TableError::NotCells);
    };
    let headers = grid.first().map(Vec::as_slice).unwrap_or_default();
    let mut keyed = grid
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, cells)| cells.first() == Some(row));
    let index = match (keyed.next(), keyed.next()) {
        (Some((index, _)), None) => index,
        (None, _) => return Err(TableError::NoRow(row.clone())),
        _ => return Err(TableError::RowTwice(row.clone())),
    };
    values
        .iter()
        .enumerate()
        .map(|(n, cell)| {
            let wanted = header(&cell.column);
            if values[..n]
                .iter()
                .any(|earlier| header(&earlier.column) == wanted)
            {
                return Err(TableError::ColumnTwice(cell.column.clone()));
            }
            let mut named = headers
                .iter()
                .enumerate()
                .filter(|(_, name)| header(name) == wanted);
            let column = match (named.next(), named.next()) {
                (Some((column, _)), None) => column,
                (None, _) => return Err(TableError::NoColumn(cell.column.clone())),
                _ => return Err(TableError::ColumnTwice(cell.column.clone())),
            };
            if column == 0 {
                return Err(TableError::KeyColumn(cell.column.clone()));
            }
            Ok(Place {
                row: index,
                column,
                cell,
                now: grid[index].get(column).cloned().unwrap_or_default(),
            })
        })
        .collect()
}

fn expected(cell: &Cell) -> &str {
    cell.before.as_deref().unwrap_or("")
}

pub struct Table<S> {
    sheet: S,
}

impl<S: Sheet> Table<S> {
    pub fn new(sheet: S) -> Self {
        Self { sheet }
    }

    fn placed<'c>(&mut self, change: &'c Change) -> Result<Vec<Place<'c>>, TableError<S::Error>> {
        let Target::Cells { table, .. } = &change.target else {
            return Err(TableError::NotCells);
        };
        let grid = self.sheet.grid(table).map_err(TableError::Sheet)?;
        place(&grid, change)
    }
}

impl<S: Sheet> Adapter for Table<S> {
    type Error = TableError<S::Error>;

    fn current(&mut self, change: &Change) -> Result<bool, Self::Error> {
        Ok(self
            .placed(change)?
            .iter()
            .all(|place| same_text(&place.now, expected(place.cell))))
    }

    fn apply(&mut self, change: &Change) -> Result<bool, Self::Error> {
        self.apply_if(change, &mut || true)
    }

    fn apply_if(
        &mut self,
        change: &Change,
        current: &mut dyn FnMut() -> bool,
    ) -> Result<bool, Self::Error> {
        let Target::Cells { table, row, .. } = &change.target else {
            return Err(TableError::NotCells);
        };
        let placed = self.placed(change)?;
        if !placed
            .iter()
            .all(|place| same_text(&place.now, expected(place.cell)))
        {
            return Ok(false);
        }
        let edits = placed
            .into_iter()
            .map(|place| Edit {
                row: place.row,
                column: place.column,
                key: row.clone(),
                before: place.now,
                value: place.cell.value.clone(),
            })
            .collect::<Vec<_>>();
        if !current() {
            return Ok(false);
        }
        self.sheet.write(table, &edits).map_err(TableError::Sheet)
    }

    fn holds(&mut self, change: &Change) -> Result<bool, Self::Error> {
        Ok(self
            .placed(change)?
            .iter()
            .all(|place| same_text(&place.now, &place.cell.value)))
    }
}
