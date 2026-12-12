use carry_desktop::activity::{Feedback, Pause, Response, Targets};
use std::time::{Duration, Instant};

fn sheet() -> Vec<Vec<String>> {
    [
        ["Ref", "Source", "Team", "Shelf"],
        ["R-1", "Phone", "Desk", "Open"],
        ["R-2", "Phone", "", ""],
        ["R-3", "Phone", "", ""],
    ]
    .map(|r| r.map(str::to_owned).to_vec())
    .to_vec()
}

#[test]
fn one_decision_follows_a_quarter_second_of_quiet_after_the_last_input() {
    let now = Instant::now();
    let mut pause = Pause::default();
    let at = |ms| now + Duration::from_millis(ms);
    assert!(!pause.due(at(0), 100));
    assert!(!pause.due(at(249), 100));
    assert!(!pause.due(at(249), 101));
    assert!(!pause.due(at(498), 101));
    assert!(pause.due(at(499), 101));
    assert!(!pause.due(at(1500), 101));
    assert!(!pause.due(at(6500), 101));
    assert!(!pause.due(at(6501), 102));
    assert!(pause.due(at(6751), 102));
}

#[test]
fn switching_documents_invalidates_the_pending_pause() {
    let now = Instant::now();
    let mut pause = Pause::default();
    assert!(!pause.due(now, 0));
    pause.clear();
    assert!(!pause.due(now + Duration::from_secs(2), 0));
    assert!(pause.due(now + Duration::from_millis(2500), 0));
}

#[test]
fn a_selection_binds_all_and_only_the_empty_cells_in_reading_order() {
    let grid = sheet();
    let targets = Targets::read(&grid, "C3:D4").unwrap();
    assert_eq!(targets.rows, ["R-2", "R-3"]);
    assert_eq!(targets.columns, ["Team", "Shelf"]);
    assert_eq!(Targets::read(&grid, "C3").unwrap().columns, ["Team"]);
    for range in [
        "A1:D3",
        "B3:C4",
        "C2:C4",
        "C3:E3",
        "D4:C3",
        "C3:D5",
        "C3:D0",
        "Z9999999999999999999999",
        "ZZZZZZZZZZZZZZZZZZZZ99",
        "D3:D4:C3",
    ] {
        assert!(Targets::read(&grid, range).is_none(), "{range}");
    }
    let mut shorter = grid.clone();
    shorter[3].pop();
    assert!(Targets::read(&shorter, "C3:D4").is_none());
    let mut duplicate = grid;
    duplicate[2][0] = "R-3".into();
    assert!(Targets::read(&duplicate, "D3:D4").is_none());
}

#[test]
fn feedback_follows_a_column_not_a_row_or_unrelated_workbook() {
    let mut memory = Feedback::default();
    let columns = ["Shelf".to_owned()];
    let other = ["Team".to_owned()];
    let context = ("d1", "t1", columns.as_slice());
    memory.record(context, Response::Dismissed);
    memory.record(context, Response::Verified);
    memory.record(context, Response::Dismissed);
    assert_eq!(memory.signals(context), (1, 2));
    assert_eq!(memory.signals(("d1", "t1", &other)), (0, 0));
    assert_eq!(memory.signals(("d1", "t2", &columns)), (0, 0));
    assert_eq!(memory.signals(("d2", "t1", &columns)), (0, 0));
    for _ in 0..24 {
        memory.record(context, Response::Verified);
    }
    assert_eq!(memory.signals(context), (12, 0));
}
