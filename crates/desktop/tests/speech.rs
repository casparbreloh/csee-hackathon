use carry_desktop::speech::{HINT_CHARS, HINTS, hints, table_hints};

fn grid() -> Vec<Vec<String>> {
    [
        ["Request", "Maker", "Category", "Queue", "Amount"],
        [
            "L-500",
            "Moth & Wick",
            "New vendor",
            "Vendor review",
            "1200",
        ],
        ["L-501", "Paper Heron", "New vendor", "", "80"],
        ["L-502", "Quill Lane", "Renewal", "Purchasing", "310"],
        ["L-503", "Fern Atelier", "renewal", "vendor review", "45"],
    ]
    .map(|row| row.map(String::from).to_vec())
    .to_vec()
}

#[test]
fn a_focused_column_hints_its_names_values_and_rows() {
    assert_eq!(
        table_hints(&grid(), "D3:D4"),
        [
            "Request",
            "Maker",
            "Category",
            "Queue",
            "Amount",
            "Vendor review",
            "Purchasing",
            "L-501",
            "L-502"
        ]
    );
}

#[test]
fn whole_rows_hint_the_values_of_every_other_column() {
    assert_eq!(
        table_hints(&grid(), "A2:E3"),
        [
            "Request",
            "Maker",
            "Category",
            "Queue",
            "Amount",
            "Moth & Wick",
            "Paper Heron",
            "Quill Lane",
            "Fern Atelier",
            "New vendor",
            "Renewal",
            "Vendor review",
            "Purchasing",
            "L-500",
            "L-501"
        ]
    );
    assert_eq!(
        table_hints(&grid(), "Z9"),
        ["Request", "Maker", "Category", "Queue", "Amount"],
        "a selection outside the table still hints its names"
    );
    assert!(table_hints(&[], "A1").is_empty());
}

#[test]
fn hints_are_short_unique_words_and_capped() {
    let long = "x".repeat(HINT_CHARS + 1);
    let exact = "y".repeat(HINT_CHARS);
    assert_eq!(
        hints([
            " Queue ",
            "queue",
            "",
            "  ",
            "1200",
            "2026-01-31",
            &long,
            &exact,
            "Vendor review"
        ]),
        ["Queue".to_owned(), exact, "Vendor review".into()]
    );
    let many = (0..HINTS + 20).map(|at| format!("Fictional {at}"));
    let capped = hints(many);
    assert_eq!(capped.len(), HINTS);
    assert_eq!(capped[0], "Fictional 0");
    assert_eq!(HINTS, 100);
}
