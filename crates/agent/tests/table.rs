use carry_agent::{
    Adapter, Applied, Cell, Change, Field, Outcome, Proposal, Target, execute,
    table::{Edit, Sheet, Table, TableError},
};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Book {
    tables: Vec<(String, Vec<Vec<String>>)>,
    writes: Vec<Edit>,
    limit: Option<usize>,
    reads: usize,
    interruption: Option<(usize, usize, usize, String)>,
}

#[derive(Clone, Default)]
struct Grid(Rc<RefCell<Book>>);

fn rows(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
        .collect()
}

impl Grid {
    fn with(name: &str, cells: &[&[&str]]) -> Self {
        let grid = Self::default();
        grid.0.borrow_mut().tables.push((name.into(), rows(cells)));
        grid
    }

    fn orders() -> Self {
        Self::with(
            "Orders",
            &[
                &["Order", "Customer", "Status", "Owner", "Carrier"],
                &["O-305", "Alder Studio", "Shipped", "Sam", "DHL"],
                &["O-311", "Fern Workshop", "Packed", "", "UPS"],
                &["O-312", "", "", "", ""],
            ],
        )
    }

    fn cell(&self, row: usize, column: usize) -> String {
        self.0.borrow().tables[0].1[row][column].clone()
    }

    fn set(&self, row: usize, column: usize, value: &str) {
        self.0.borrow_mut().tables[0].1[row][column] = value.into();
    }

    fn writes(&self) -> usize {
        self.0.borrow().writes.len()
    }
}

impl Sheet for Grid {
    type Error = String;

    fn grid(&mut self, table: &str) -> Result<Vec<Vec<String>>, String> {
        let pending = {
            let mut book = self.0.borrow_mut();
            book.reads += 1;
            let reads = book.reads;
            book.interruption.take_if(|(read, ..)| *read == reads)
        };
        if let Some((_, row, column, value)) = pending {
            self.set(row, column, &value);
        }
        let book = self.0.borrow();
        let mut found = book.tables.iter().filter(|(name, _)| name == table);
        match (found.next(), found.next()) {
            (Some((_, cells)), None) => Ok(cells.clone()),
            _ => Err(format!("no single table named {table}")),
        }
    }

    fn write(&mut self, table: &str, edits: &[Edit]) -> Result<bool, String> {
        let current = self.grid(table)?;
        let fresh = edits.iter().all(|edit| {
            current[edit.row][0] == edit.key && current[edit.row][edit.column] == edit.before
        });
        if !fresh {
            return Ok(false);
        }
        let mut book = self.0.borrow_mut();
        let limit = book.limit;
        for edit in edits {
            book.tables[0].1[edit.row][edit.column] =
                limit.map_or(edit.value.clone(), |n| edit.value.chars().take(n).collect());
            book.writes.push(edit.clone());
        }
        Ok(true)
    }
}

fn cell(column: &str, before: &str, value: &str) -> Cell {
    Cell {
        column: column.into(),
        value: value.into(),
        before: Some(before.into()),
        guessed: false,
    }
}

fn fill(row: &str, values: Vec<Cell>) -> Change {
    Change {
        app: "Numbers".into(),
        summary: format!("Update {row}"),
        target: Target::Cells {
            table: "Orders".into(),
            row: row.into(),
            values,
        },
    }
}

fn run(grid: &Grid, changes: &[Change]) -> Vec<Applied<TableError<String>>> {
    let mut tables: Vec<_> = changes.iter().map(|_| Table::new(grid.clone())).collect();
    let mut steps: Vec<_> = changes
        .iter()
        .zip(tables.iter_mut())
        .map(|(change, table)| (change, table as &mut dyn Adapter<Error = _>))
        .collect();
    execute(&mut steps)
}

fn ship() -> Change {
    fill(
        "O-311",
        vec![
            cell("Status", "Packed", "Shipped"),
            cell("Owner", "", "Sam"),
        ],
    )
}

#[test]
fn several_cells_in_a_row_are_filled_and_read_back() {
    let grid = Grid::orders();

    assert_eq!(run(&grid, &[ship()]), [Applied::Outcome(Outcome::Verified)]);
    assert_eq!(grid.cell(2, 2), "Shipped");
    assert_eq!(grid.cell(2, 3), "Sam");
    assert_eq!(grid.cell(2, 1), "Fern Workshop");
    assert_eq!(grid.cell(1, 2), "Shipped");
}

#[test]
fn headers_match_without_case_and_keys_only_in_the_first_column() {
    let grid = Grid::with(
        "Orders",
        &[
            &["Order", "Ref", "Status"],
            &["O-400", "O-311", ""],
            &["O-311", "", "Packed"],
        ],
    );
    let change = fill("O-311", vec![cell("status", "Packed", "Shipped")]);

    assert_eq!(run(&grid, &[change]), [Applied::Outcome(Outcome::Verified)]);
    assert_eq!(grid.cell(2, 2), "Shipped");
    assert_eq!(grid.cell(1, 2), "");
}

#[test]
fn a_cell_changed_after_the_offer_stops_before_writing() {
    let grid = Grid::orders();
    grid.set(2, 3, "Kim");

    assert_eq!(
        run(&grid, &[ship()]),
        [Applied::Outcome(Outcome::ContextChanged)]
    );
    assert_eq!(grid.writes(), 0);
    assert_eq!(grid.cell(2, 2), "Packed");
}

#[test]
fn a_cell_changed_between_the_check_and_the_write_is_refused() {
    let grid = Grid::orders();
    grid.0.borrow_mut().interruption = Some((2, 2, 2, "Returned".into()));

    assert_eq!(
        run(&grid, &[ship()]),
        [Applied::Outcome(Outcome::ContextChanged)]
    );
    assert_eq!(grid.writes(), 0);
    assert_eq!(grid.cell(2, 2), "Returned");
}

#[test]
fn a_cell_without_a_stated_before_value_must_be_empty() {
    let grid = Grid::orders();
    let mut status = cell("Status", "", "Shipped");
    status.before = None;

    assert_eq!(
        run(&grid, &[fill("O-311", vec![status])]),
        [Applied::Outcome(Outcome::ContextChanged)]
    );
    assert_eq!(grid.writes(), 0);
}

#[test]
fn a_read_back_mismatch_is_not_verified() {
    let grid = Grid::orders();
    grid.0.borrow_mut().limit = Some(3);

    assert_eq!(
        run(&grid, &[ship()]),
        [Applied::Outcome(Outcome::Unverified)]
    );
}

#[test]
fn a_row_key_that_matches_no_row_or_two_rows_is_refused() {
    let grid = Grid::orders();
    let missing = fill("O-999", vec![cell("Status", "", "Shipped")]);

    assert_eq!(
        run(&grid, &[missing]),
        [Applied::Failed(TableError::NoRow("O-999".into()))]
    );
    let twice = Grid::with(
        "Orders",
        &[&["Order", "Status"], &["O-311", ""], &["O-311", ""]],
    );
    let change = fill("O-311", vec![cell("Status", "", "Shipped")]);
    assert_eq!(
        run(&twice, &[change]),
        [Applied::Failed(TableError::RowTwice("O-311".into()))]
    );
    assert_eq!(grid.writes() + twice.writes(), 0);
}

#[test]
fn a_column_that_matches_no_header_or_is_listed_twice_is_refused() {
    let grid = Grid::orders();
    let unknown = fill("O-311", vec![cell("Tracking", "", "Z-1")]);
    let twice = fill(
        "O-311",
        vec![cell("Owner", "", "Sam"), cell("owner", "", "Kim")],
    );

    assert_eq!(
        run(&grid, &[unknown]),
        [Applied::Failed(TableError::NoColumn("Tracking".into()))]
    );
    assert_eq!(
        run(&grid, &[twice]),
        [Applied::Failed(TableError::ColumnTwice("owner".into()))]
    );
    assert_eq!(grid.writes(), 0);
}

#[test]
fn the_key_column_is_never_written() {
    let grid = Grid::orders();
    let change = fill("O-311", vec![cell("Order", "O-311", "O-399")]);

    assert_eq!(
        run(&grid, &[change]),
        [Applied::Failed(TableError::KeyColumn("Order".into()))]
    );
    assert_eq!(grid.writes(), 0);
}

#[test]
fn a_change_of_another_kind_is_refused() {
    let grid = Grid::orders();
    let change = Change {
        app: "Numbers".into(),
        summary: "Draft a note".into(),
        target: Target::Text {
            fields: vec![Field {
                label: "Body".into(),
                value: "Hi".into(),
                before: None,
                guessed: false,
            }],
        },
    };

    assert_eq!(
        run(&grid, &[change]),
        [Applied::Failed(TableError::NotCells)]
    );
}

fn offered(source: &str) -> Vec<Change> {
    let scenario: serde_json::Value = serde_json::from_str(source).unwrap();
    match serde_json::from_value(scenario["expected"].clone()).unwrap() {
        Proposal::Offer(plan) => plan.changes,
        other => panic!("expected an offer, got {other:?}"),
    }
}

#[test]
fn the_orders_scenario_fills_a_row_and_a_whole_row() {
    let grid = Grid::orders();
    let changes = offered(include_str!("fixtures/numbers-orders.json"));

    assert_eq!(
        run(&grid, &changes),
        [
            Applied::Outcome(Outcome::Verified),
            Applied::Outcome(Outcome::Verified)
        ]
    );
    assert_eq!(
        grid.0.borrow().tables[0].1[3],
        ["O-312", "Linden Books", "Shipped", "Sam", "DHL"]
    );
}

#[test]
fn the_p104_scenario_fills_the_queue_cell() {
    let grid = Grid::with(
        "Purchase requests",
        &[
            &["Request", "Supplier", "Category", "Queue"],
            &["P-103", "Beacon Labs", "New vendor", "Vendor review"],
            &["P-104", "Northstar Print", "New vendor", ""],
        ],
    );
    let changes = offered(include_str!("fixtures/p104-two-changes.json"));

    assert_eq!(
        run(&grid, &changes[..1]),
        [Applied::Outcome(Outcome::Verified)]
    );
    assert_eq!(grid.cell(2, 3), "Vendor review");
}
