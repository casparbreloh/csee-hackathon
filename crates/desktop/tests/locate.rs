use carry_agent::{Cell, Change, Target};
use carry_desktop::{
    locate::{Board, LocateError, Locator, Snapshot},
    marker::Rect as Area,
};
use std::convert::Infallible;

const TABLE: &str = "Orders";

struct Fake {
    document: String,
    grid: Vec<Vec<String>>,
    origin: (f64, f64),
    widths: Vec<f64>,
    heights: Vec<f64>,
    window: Option<Area>,
    reads: Vec<String>,
    windows: usize,
}

impl Fake {
    fn shot(&mut self, kind: &str, table: &str, origin: Option<(f64, f64)>) -> Snapshot {
        self.reads.push(format!("{kind} {table}"));
        Snapshot {
            document: self.document.clone(),
            grid: self.grid.clone(),
            origin,
            widths: self.widths.clone(),
            heights: self.heights.clone(),
            window: self.window,
        }
    }
}

impl Board for Fake {
    type Error = Infallible;

    fn snapshot(&mut self, table: &str) -> Result<Snapshot, Infallible> {
        Ok(self.shot("snapshot", table, None))
    }

    fn survey(&mut self, table: &str) -> Result<Snapshot, Infallible> {
        let origin = Some(self.origin);
        Ok(self.shot("survey", table, origin))
    }

    fn window(&mut self) -> Result<Option<Area>, Infallible> {
        self.windows += 1;
        Ok(self.window)
    }
}

fn window(x: f64, y: f64) -> Area {
    Area {
        x,
        y,
        width: 1200.,
        height: 800.,
    }
}

fn board() -> Fake {
    Fake {
        document: "doc-1".into(),
        grid: [
            ["Order", "Customer", "Status"],
            ["O-1", "Lumen Co", "Open"],
            ["O-2", "Harbor Ltd", ""],
        ]
        .iter()
        .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
        .collect(),
        origin: (10., 20.),
        widths: vec![100., 160., 120.],
        heights: vec![30., 20., 20.],
        window: Some(window(100., 50.)),
        reads: Vec::new(),
        windows: 0,
    }
}

fn status(table: &str) -> Change {
    Change {
        app: "Numbers".into(),
        summary: "Set O-2's status to Shipped".into(),
        target: Target::Cells {
            table: table.into(),
            row: "O-2".into(),
            values: vec![Cell {
                column: "Status".into(),
                value: "Shipped".into(),
                before: Some(String::new()),
                guessed: false,
            }],
        },
    }
}

fn status_cell(window_x: f64, window_y: f64) -> Area {
    Area {
        x: window_x + 40. + 1.25 * (10. + 260.),
        y: window_y + 94. + 40. + 1.25 * (20. + 50.),
        width: 1.25 * 120.,
        height: 1.25 * 20.,
    }
}

fn prepared() -> (Fake, Locator) {
    let mut board = board();
    let mut locator = Locator::default();
    let grid = locator.prepare(&mut board, TABLE).unwrap();
    assert_eq!(grid, board.grid);
    (board, locator)
}

#[test]
fn a_locate_after_a_fresh_read_reuses_its_grid_and_sizes_with_the_prepared_origin() {
    let (mut board, mut locator) = prepared();
    board.widths[1] = 200.;
    let grid = locator.read(&mut board, TABLE).unwrap();
    assert_eq!(grid, board.grid);
    let areas = locator.locate(&mut board, &status(TABLE)).unwrap();
    let mut wider = status_cell(100., 50.);
    wider.x += 1.25 * 40.;
    assert_eq!(areas, vec![Some(wider)]);
    assert_eq!(board.reads, ["survey Orders", "snapshot Orders"]);
    assert_eq!(board.windows, 1);
}

#[test]
fn a_changed_fact_during_a_fallback_survey_cancels_the_marker_even_with_a_blank_target() {
    let (mut board, mut locator) = prepared();
    locator.read(&mut board, TABLE).unwrap();
    board.window = Some(window(300., 120.));
    board.grid[2][1] = "Juniper Co".into();
    assert!(matches!(
        locator.locate(&mut board, &status(TABLE)),
        Err(LocateError::Changed)
    ));
    assert_eq!(
        board.reads,
        ["survey Orders", "snapshot Orders", "survey Orders"]
    );
}

#[test]
fn a_fallback_survey_never_draws_over_a_cell_that_was_filled() {
    let (mut board, mut locator) = prepared();
    locator.read(&mut board, TABLE).unwrap();
    board.window = None;
    board.grid[2][2] = "Manual review".into();
    assert!(matches!(
        locator.locate(&mut board, &status(TABLE)),
        Err(LocateError::Changed)
    ));
    assert_eq!(board.grid[2][2], "Manual review");
}

#[test]
fn a_fallback_survey_in_another_document_rejects_even_identical_rows() {
    let mut board = board();
    let mut locator = Locator::default();
    locator.read(&mut board, TABLE).unwrap();
    board.document = "doc-2".into();
    assert!(matches!(
        locator.locate(&mut board, &status(TABLE)),
        Err(LocateError::Changed)
    ));
}

#[test]
fn a_window_moved_since_the_origin_was_read_surveys_again() {
    let (mut board, mut locator) = prepared();
    board.window = Some(window(300., 120.));
    locator.read(&mut board, TABLE).unwrap();
    let areas = locator.locate(&mut board, &status(TABLE)).unwrap();
    assert_eq!(areas, vec![Some(status_cell(300., 120.))]);
    assert_eq!(
        board.reads,
        ["survey Orders", "snapshot Orders", "survey Orders"]
    );
}

#[test]
fn a_window_moved_after_the_fresh_read_surveys_again() {
    let (mut board, mut locator) = prepared();
    locator.read(&mut board, TABLE).unwrap();
    board.window = Some(window(300., 120.));
    let areas = locator.locate(&mut board, &status(TABLE)).unwrap();
    assert_eq!(areas, vec![Some(status_cell(300., 120.))]);
    assert_eq!(board.reads.len(), 3);
}

#[test]
fn without_a_prepared_origin_or_a_kept_read_locate_surveys() {
    let mut board = board();
    let mut locator = Locator::default();
    locator.read(&mut board, TABLE).unwrap();
    let areas = locator.locate(&mut board, &status(TABLE)).unwrap();
    assert_eq!(areas, vec![Some(status_cell(100., 50.))]);
    assert_eq!(board.reads, ["snapshot Orders", "survey Orders"]);
    let (mut board, mut locator) = prepared();
    locator.locate(&mut board, &status(TABLE)).unwrap();
    assert_eq!(board.reads, ["survey Orders", "survey Orders"]);
    assert_eq!(board.windows, 0);
}

#[test]
fn a_fresh_read_is_used_for_one_locate_only() {
    let (mut board, mut locator) = prepared();
    locator.read(&mut board, TABLE).unwrap();
    locator.locate(&mut board, &status(TABLE)).unwrap();
    locator.locate(&mut board, &status(TABLE)).unwrap();
    assert_eq!(board.reads.len(), 3);
}

#[test]
fn another_table_or_document_never_borrows_the_origin() {
    let (mut board, mut locator) = prepared();
    locator.read(&mut board, "Invoices").unwrap();
    locator.locate(&mut board, &status("Invoices")).unwrap();
    assert_eq!(board.reads.last().unwrap(), "survey Invoices");
    let (mut board, mut locator) = prepared();
    board.document = "doc-2".into();
    locator.read(&mut board, TABLE).unwrap();
    locator.locate(&mut board, &status(TABLE)).unwrap();
    assert_eq!(board.reads.last().unwrap(), "survey Orders");
    assert_eq!(board.windows, 0);
}

#[test]
fn a_window_that_cannot_be_read_is_never_confirmed() {
    let mut board = board();
    board.window = None;
    let mut locator = Locator::default();
    locator.prepare(&mut board, TABLE).unwrap();
    locator.read(&mut board, TABLE).unwrap();
    let areas = locator.locate(&mut board, &status(TABLE)).unwrap();
    assert_eq!(areas, vec![None]);
    assert_eq!(board.reads.len(), 3);
}

#[test]
fn several_rows_share_one_fresh_read_and_one_window_check() {
    let (mut board, mut locator) = prepared();
    locator.read(&mut board, TABLE).unwrap();
    board.reads.clear();
    let mut first = status(TABLE);
    if let Target::Cells { row, .. } = &mut first.target {
        "O-1".clone_into(row);
    }
    let placed = locator.locate_all(&mut board, &[first, status(TABLE)]);
    assert!(board.reads.is_empty(), "{:?}", board.reads);
    assert_eq!(board.windows, 1);
    let second = placed[1].as_ref().unwrap();
    assert_eq!(second, &vec![Some(status_cell(100., 50.))]);
    let above = placed[0].as_ref().unwrap()[0].unwrap();
    assert_eq!(above.y + above.height, second[0].unwrap().y);

    board.window = Some(window(300., 50.));
    let placed = locator.locate_all(&mut board, &[status(TABLE), status(TABLE)]);
    assert_eq!(
        board.reads,
        ["survey Orders"],
        "a moved window surveys once"
    );
    assert_eq!(
        placed[1].as_ref().unwrap(),
        &vec![Some(status_cell(300., 50.))]
    );
}
