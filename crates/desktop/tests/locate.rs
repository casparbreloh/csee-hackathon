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
    zoom: f64,
    widths: Vec<f64>,
    heights: Vec<f64>,
    window: Option<Area>,
    reads: Vec<String>,
    windows: usize,
}

impl Fake {
    fn shot(&mut self, kind: &str, table: &str) -> Snapshot {
        self.reads.push(format!("{kind} {table}"));
        Snapshot {
            document: self.document.clone(),
            grid: self.grid.clone(),
            widths: self.widths.clone(),
            heights: self.heights.clone(),
            window: self.window,
        }
    }
}

impl Board for Fake {
    type Error = Infallible;

    fn snapshot(&mut self, table: &str) -> Result<Snapshot, Infallible> {
        Ok(self.shot("snapshot", table))
    }

    fn survey(&mut self, table: &str) -> Result<Snapshot, Infallible> {
        Ok(self.shot("survey", table))
    }

    fn visible_grid(&mut self, snapshot: &Snapshot) -> Option<Area> {
        snapshot.window?;
        Some(Area {
            x: self.origin.0,
            y: self.origin.1,
            width: self.zoom * snapshot.widths.iter().sum::<f64>(),
            height: self.zoom * snapshot.heights.iter().sum::<f64>(),
        })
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
        origin: (52.5, 159.),
        zoom: 1.25,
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
fn a_locate_after_a_fresh_read_reuses_its_grid_and_checks_the_prepared_window() {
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
fn a_window_moved_since_the_previous_read_surveys_again() {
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
fn without_a_prepared_window_or_a_kept_read_locate_surveys() {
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
fn another_table_or_document_never_borrows_the_window() {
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

#[test]
fn explicit_rows_share_one_board_read_and_passive_offers_place_only_the_primary() {
    let second = status(TABLE);
    let mut first = second.clone();
    if let Target::Cells { row, values, .. } = &mut first.target {
        *row = "O-1".into();
        values[0].before = Some("Open".into());
    }
    let changes = [first, second];
    for (explicit, count) in [(true, 2), (false, 1)] {
        let mut desk = board();
        let mut placed = carry_desktop::preview::Placement::<_, Area>::live(
            &changes,
            explicit,
            |app| Some(app.to_owned()),
            |c| Ok::<_, ()>(c.clone()),
            |_, _| panic!("use the fresh grid"),
            &mut Locator::default(),
            &mut desk,
        )
        .unwrap();
        assert_eq!(placed.app, "Numbers");
        assert_eq!(placed.areas.len(), count);
        assert_eq!(desk.reads, ["survey Orders"]);
        for c in &changes {
            assert_eq!(placed.targets.take(c).unwrap(), *c);
        }
        assert!(placed.targets.take(&changes[0]).is_err());
    }
}

#[test]
fn placement_and_execution_share_one_bound_file_even_when_a_companion_is_present() {
    let file = Change {
        app: "Finder".into(),
        summary: "File O-2".into(),
        target: Target::File {
            name: "O-2.pdf".into(),
            from: "Inbox".into(),
            to: "Filed".into(),
        },
    };
    let changes = [file, status(TABLE)];
    let mut desk = board();
    let mut next = 0;
    let mut placed = carry_desktop::preview::Placement::live(
        &changes,
        false,
        |app| Some(app.to_owned()),
        |_| {
            next += 1;
            Ok::<_, ()>((next, false))
        },
        |target, change| {
            assert_eq!(change, &changes[0]);
            target.1 = true;
            Ok(vec![Some(window(5., 8.))])
        },
        &mut Locator::default(),
        &mut desk,
    )
    .unwrap();
    assert_eq!(placed.areas, [vec![Some(window(5., 8.))]]);
    assert_eq!(placed.targets.take(&changes[0]).unwrap(), (1, true));
    assert_eq!(placed.targets.take(&changes[1]).unwrap(), (2, false));
    assert_eq!(next, 2);
    assert!(desk.reads.is_empty());
    let mut targets = carry_desktop::preview::Targets::bind(&changes, |_| Ok::<_, ()>(())).unwrap();
    assert_eq!(targets.locate::<Area, _>(|_, _| Err(())), None);
}

#[test]
fn an_unavailable_companion_blocks_placement_before_the_primary_is_located() {
    let changes = [status(TABLE), status("Unreachable")];
    let mut desk = board();
    let placed = carry_desktop::preview::Placement::<_, Area>::live(
        &changes,
        true,
        |app| Some(app.to_owned()),
        |c| if c == &changes[0] { Ok(()) } else { Err(()) },
        |_, _| panic!("unbound companion"),
        &mut Locator::default(),
        &mut desk,
    );
    assert!(placed.is_none());
    assert!(desk.reads.is_empty());
}

#[test]
fn unchanged_window_with_different_zoom_and_scrolling_uses_the_current_grid() {
    let (mut board, mut locator) = prepared();
    locator.read(&mut board, TABLE).unwrap();
    board.origin = (115., 91.);
    board.zoom = 0.8;
    let areas = locator.locate(&mut board, &status(TABLE)).unwrap();
    assert_eq!(
        areas,
        [Some(Area {
            x: 423.,
            y: 181.,
            width: 96.,
            height: 16.
        })]
    );
}

#[test]
fn a_prepared_frame_can_position_a_batch_after_inference_without_another_screen_read() {
    let mut desk = board();
    let snapshot = desk.survey(TABLE).unwrap();
    let frame = desk.visible_grid(&snapshot).unwrap();
    let window = snapshot.window.unwrap();
    let shown = snapshot.positions(frame, &[status(TABLE)]);
    assert_eq!(shown, vec![vec![Some(status_cell(window.x, window.y))]]);
    assert_eq!(desk.reads.len(), 1);
}
