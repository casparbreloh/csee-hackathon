use carry_desktop::sample::Sample;

const STOCK: &str = r#"{
  "sheet": "Floor",
  "table": "Bins",
  "widths": [90, 120, 120],
  "rows": [["SKU", "Aisle", "Bin"], ["SKU-1", "North", "B2"], ["SKU-2", "North", ""], ["SKU-3", "South", "C4"]],
  "item": "SKU-2",
  "fact": "Aisle",
  "column": "Bin",
  "queue": "Unplaced",
  "destinations": ["B2", "C4"],
  "file": {"name": "SKU-2.txt", "content": "Fictional SKU"},
  "example": {"item": "SKU-1", "activity": "Placed a North item", "queue": "B2"}
}"#;

#[test]
fn the_demo_sample_is_a_fixture_with_its_trigger_cell_and_history() {
    let sample = carry_desktop::sample::p104();
    assert_eq!(sample.trigger().as_deref(), Some("C6"));
    assert_eq!(sample.target().as_deref(), Some("D6"));
    assert_eq!(sample.with(""), sample.rows);
    assert_eq!(sample.history().len(), 4);
}

#[test]
fn any_sample_names_its_own_cells_history_and_filled_row() {
    let sample = Sample::from_json(STOCK.as_bytes()).unwrap();
    assert_eq!(sample.trigger().as_deref(), Some("B3"));
    assert_eq!(sample.target().as_deref(), Some("C3"));
    assert_eq!(sample.with("B2")[2], ["SKU-2", "North", "B2"]);
    assert_eq!(sample.with("B2")[3], sample.rows[3]);
    let history = sample.history();
    assert_eq!(
        history
            .iter()
            .map(|(fact, request)| (fact.as_str(), request.id.as_str(), request.queue.as_str()))
            .collect::<Vec<_>>(),
        [("North", "SKU-1", "B2"), ("South", "SKU-3", "C4")]
    );
    assert_eq!(sample.fact_of(&sample.rows).as_deref(), Some("North"));
}

#[test]
fn a_sample_whose_item_or_columns_are_missing_names_no_cells() {
    let broken = STOCK.replace(r#""item": "SKU-2""#, r#""item": "SKU-9""#);
    let sample = Sample::from_json(broken.as_bytes()).unwrap();
    assert_eq!(sample.trigger(), None);
    assert_eq!(sample.target(), None);
    assert!(Sample::from_json(STOCK.replace("\"fact\"", "\"facts\"").as_bytes()).is_err());
}
