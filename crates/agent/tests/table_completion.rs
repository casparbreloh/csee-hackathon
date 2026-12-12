use carry_agent::{
    Target,
    learn::{TableCompletion, complete_table},
    table::place,
};

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|s| (*s).into()).collect()
}

fn sheet() -> Vec<Vec<String>> {
    [
        ["Item", "Type", "Queue", "Stage", "Note"],
        ["P-100", "New vendor", "Vendor review", "Check", "A"],
        ["P-101", "Renewal", "Purchasing", "Ready", "B"],
        ["P-102", "Renewal", "Purchasing", "Ready", "C"],
        ["P-103", "New vendor", "Vendor review", "Check", "D"],
        ["P-104", "New vendor", "", "", "E"],
        ["P-105", "Renewal", "", "", "F"],
        ["P-106", "Renewal", "", "", "G"],
    ]
    .map(|row| strings(&row))
    .into()
}

fn suggest(grid: &[Vec<String>], rows: &[&str], columns: &[&str]) -> Option<TableCompletion> {
    complete_table("Numbers", "Work", grid, &strings(rows), &strings(columns))
}

#[test]
fn one_selection_binds_distinct_changes_with_proof_for_each_empty_cell() {
    let grid = sheet();
    let fill = suggest(&grid, &["P-104", "P-105"], &["Queue", "Stage"]).unwrap();
    assert_eq!(fill.runs, 2);
    assert_eq!(fill.changes.len(), 2);
    assert_eq!(fill.evidence.len(), 4);
    for (i, (key, kind, expected, examples)) in [
        (
            "P-104",
            "New vendor",
            ["Vendor review", "Check"],
            ["P-100", "P-103"],
        ),
        (
            "P-105",
            "Renewal",
            ["Purchasing", "Ready"],
            ["P-101", "P-102"],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let change = &fill.changes[i];
        assert_eq!(change.app, "Numbers");
        let Target::Cells { table, row, values } = &change.target else {
            panic!()
        };
        assert_eq!(table, "Work");
        assert_eq!(row, key);
        assert_eq!(values.len(), 2);
        for (j, bound) in place::<()>(&grid, change).unwrap().iter().enumerate() {
            assert_eq!((bound.row, bound.column), (i + 5, j + 2));
            assert_eq!(bound.cell.before.as_deref(), Some(""));
            assert_eq!(bound.cell.value, expected[j]);
            assert!(!bound.cell.guessed);
            let proof = &fill.evidence[i * 2 + j];
            assert_eq!(&proof.row, row);
            assert_eq!(proof.column, bound.cell.column);
            assert_eq!(proof.predictor, "Type");
            assert_eq!(proof.value, kind);
            assert_eq!(proof.examples, examples);
        }
    }
}

#[test]
fn a_single_known_attribute_can_complete_only_the_requested_blank() {
    let mut grid = sheet();
    grid[0] = strings(&["Ticket", "Part", "Tool", "Bin", "Code"]);
    for row in &mut grid[1..] {
        row[1] = "Gasket".into();
        if !row[2].is_empty() {
            row[2] = "Press".into();
        }
    }
    grid[5][3] = "Occupied".into();
    let fill = suggest(&grid, &["P-104"], &["Tool"]).unwrap();
    assert_eq!(fill.runs, 4);
    let places = place::<()>(&grid, &fill.changes[0]).unwrap();
    assert_eq!(places.len(), 1);
    assert_eq!(places[0].cell.value, "Press");
    assert_eq!(places[0].column, 2);
}

#[test]
fn a_selection_never_supplies_its_own_examples_or_overwrites_values() {
    let grid = sheet();
    assert!(suggest(&grid, &["P-100", "P-104"], &["Queue"]).is_none());
    assert!(suggest(&grid, &["P-100"], &["Queue"]).is_none());
    assert!(suggest(&grid, &["P-104"], &["Item"]).is_none());
}

#[test]
fn disagreement_or_insufficient_support_withdraws_the_whole_rectangle() {
    let mut grid = sheet();
    for invalid in ["Other", "", "=1+2", "  ", "\u{202e}unsafe"] {
        grid[4][3] = invalid.into();
        assert!(suggest(&grid, &["P-105", "P-104"], &["Queue", "Stage"]).is_none());
    }
}

#[test]
fn equally_supported_inputs_must_not_predict_different_values() {
    let mut grid = sheet();
    for row in [2, 3, 5] {
        grid[row][4] = "North".into();
    }
    assert!(suggest(&grid, &["P-104"], &["Queue"]).is_none());
}

#[test]
fn unsupported_literals_are_never_replayed_even_when_repeated() {
    let mut grid = sheet();
    for value in ["=1+2", " +1", "-1", "@A1", "a\tb", "a\nb", "\u{202e}x", " "] {
        for row in [1, 4] {
            grid[row][2] = value.into();
        }
        assert!(
            suggest(&grid, &["P-104"], &["Queue"]).is_none(),
            "{value:?}"
        );
    }
}

#[test]
fn missing_repeated_or_ambiguous_addresses_are_silent() {
    let mut grid = sheet();
    for (rows, columns) in [
        (&["P-104", "P-104"][..], &["Queue"][..]),
        (&["P-104"], &["Queue", "Queue"]),
        (&["P-104", "absent"], &["Queue"]),
        (&["P-104"], &["Queue", "absent"]),
        (&[], &["Queue"]),
        (&["P-104"], &[]),
    ] {
        assert!(suggest(&grid, rows, columns).is_none());
    }
    grid[0][4] = " queue ".into();
    assert!(suggest(&grid, &["P-104"], &["Queue"]).is_none());
    grid = sheet();
    grid[4][0] = "P-100".into();
    assert!(suggest(&grid, &["P-104"], &["Queue"]).is_none());
    grid = sheet();
    grid[5].truncate(2);
    assert!(suggest(&grid, &["P-104"], &["Queue"]).is_none());
}

#[test]
fn unused_rows_are_not_examples_but_a_record_without_a_key_is_unsafe() {
    let mut grid = sheet();
    grid.push(strings(&["", "", "", "", ""]));
    let fill = suggest(&grid, &["P-104"], &["Queue"]).unwrap();
    assert_eq!(fill.runs, 2);
    grid.last_mut().unwrap()[1] = "New vendor".into();
    assert!(suggest(&grid, &["P-104"], &["Queue"]).is_none());
}

#[test]
fn a_fresh_read_detects_replaced_examples_and_a_partly_filled_selection() {
    let mut grid = sheet();
    let read = |grid: &[Vec<String>]| suggest(grid, &["P-104", "P-105"], &["Queue"]);
    let shown = read(&grid).unwrap();
    grid[1][0] = "P-099".into();
    let next = read(&grid).unwrap();
    assert_eq!(next.changes, shown.changes);
    assert_ne!(next, shown);
    grid[6][2] = "Existing".into();
    assert!(read(&grid).is_none());
}

#[test]
fn only_filled_rows_before_the_selection_count_and_a_majority_cannot_hide_a_conflict() {
    let mut grid = sheet();
    grid.swap(4, 5);
    assert!(suggest(&grid, &["P-104"], &["Queue"]).is_none());
    grid.swap(4, 5);
    grid.insert(1, strings(&["P-099", "New vendor", "Other", "Check", "H"]));
    assert!(suggest(&grid, &["P-104"], &["Queue"]).is_none());
    grid[1][2] = "Vendor review".into();
    let fill = suggest(&grid, &["P-104", "P-105"], &["Queue"]).unwrap();
    assert_eq!(fill.evidence[0].examples.len(), 3);
    assert_eq!(fill.runs, 2);
}

struct Selection {
    data: Vec<Vec<String>>,
    calls: Vec<usize>,
    limit: usize,
}

impl carry_agent::table::Sheet for Selection {
    type Error = ();
    fn grid(&mut self, table: &str) -> Result<Vec<Vec<String>>, ()> {
        assert_eq!(table, "Work");
        Ok(self.data.clone())
    }
    fn write(&mut self, _: &str, edits: &[carry_agent::table::Edit]) -> Result<bool, ()> {
        if !self.calls.is_empty() {
            return Ok(false);
        }
        self.calls.push(edits.len());
        for edit in edits.iter().take(self.limit) {
            assert_eq!(self.data[edit.row][0], edit.key);
            assert_eq!(self.data[edit.row][edit.column], edit.before);
            self.data[edit.row][edit.column] = edit.value.clone();
        }
        Ok(true)
    }
}

fn accept(selection: &mut Selection, active: bool) -> bool {
    let grid = sheet();
    let fill = suggest(&grid, &["P-104", "P-105", "P-106"], &["Queue", "Stage"]).unwrap();
    let (_trace, approval) = carry_agent::Trace::scenario(&fill.changes);
    approval.accept_table(selection, &grid, || active)
}

#[test]
fn one_tab_submits_the_entire_rectangle_before_numbers_collapses_the_selection() {
    let mut selection = Selection {
        data: sheet(),
        calls: vec![],
        limit: 6,
    };
    assert!(accept(&mut selection, true));
    assert_eq!(selection.calls, [6]);
    assert_eq!(selection.data[5][2], "Vendor review");
    assert_eq!(selection.data[7][3], "Ready");
}

#[test]
fn a_new_value_in_the_last_cell_or_a_focus_change_prevents_even_the_first_edit() {
    let mut selection = Selection {
        data: sheet(),
        calls: vec![],
        limit: 6,
    };
    assert!(!accept(&mut selection, false));
    selection.data[7][3] = "Typed".into();
    assert!(!accept(&mut selection, true));
    assert!(selection.calls.is_empty());
}

#[test]
fn partial_native_acknowledgement_is_never_a_verified_batch() {
    let mut selection = Selection {
        data: sheet(),
        calls: vec![],
        limit: 1,
    };
    assert!(!accept(&mut selection, true));
    assert_eq!(selection.calls, [6]);
}
