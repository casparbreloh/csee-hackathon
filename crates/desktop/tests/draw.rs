use carry_desktop::{
    draw::{Drawing, Element, Point, Spot, closed, marked},
    locate::{Snapshot, layout},
    marker::Rect,
};

fn grid() -> Vec<Vec<String>> {
    [
        ["Request", "Supplier", "Category", "Queue"],
        ["R-1", "Fern Paper", "New vendor", "Vendor review"],
        ["R-2", "Moss Ink", "Renewal", ""],
        ["R-3", "Pine Lamps", "New vendor", ""],
        ["R-4", "Reed Tape", "Renewal", ""],
        ["", "", "", ""],
    ]
    .iter()
    .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
    .collect()
}

fn snapshot() -> Snapshot {
    Snapshot {
        document: "book-1".into(),
        grid: grid(),
        origin: Some((0., 0.)),
        widths: vec![80., 120., 100., 120.],
        heights: vec![40.; 6],
        window: Some(Rect {
            x: 100.,
            y: 50.,
            width: 900.,
            height: 600.,
        }),
    }
}

fn spots() -> Vec<Spot> {
    layout(&snapshot())
}

fn centre(spots: &[Spot], row: &str, column: &str) -> Point {
    let spot = spots
        .iter()
        .find(|spot| {
            spot.element
                == Element::Cell {
                    row: row.into(),
                    column: column.into(),
                }
        })
        .unwrap_or_else(|| panic!("no {row} {column}"));
    (
        spot.rect.x + spot.rect.width / 2.,
        spot.rect.y + spot.rect.height / 2.,
    )
}

fn ring(left: Point, right: Point, pad: f64) -> Vec<Point> {
    let (cx, cy) = ((left.0 + right.0) / 2., (left.1 + right.1) / 2.);
    let (rx, ry) = (
        (right.0 - left.0).abs() / 2. + pad,
        (right.1 - left.1).abs() / 2. + pad,
    );
    (0..=36)
        .map(|step| {
            let angle = f64::from(step) * std::f64::consts::TAU / 36.;
            (cx + rx * angle.cos(), cy + ry * angle.sin())
        })
        .collect()
}

fn cell(row: &str, column: &str) -> Element {
    Element::Cell {
        row: row.into(),
        column: column.into(),
    }
}

#[test]
fn the_layout_maps_every_keyed_body_cell_to_the_screen() {
    let spots = spots();
    assert_eq!(spots.len(), 16);
    let first = spots
        .iter()
        .find(|spot| spot.element == cell("R-1", "Request"))
        .unwrap();
    assert_eq!(first.rect.width, 100.);
    assert_eq!(first.rect.height, 50.);
    assert_eq!(first.rect.x, 140.);
    assert!(!spots.iter().any(|spot| matches!(
        &spot.element,
        Element::Cell { row, .. } if row == "Request" || row.is_empty()
    )));
}

#[test]
fn a_layout_without_a_window_maps_nothing() {
    let unseen = Snapshot {
        window: None,
        ..snapshot()
    };
    assert!(layout(&unseen).is_empty());
}

#[test]
fn a_ring_around_three_queue_cells_marks_those_cells() {
    let spots = spots();
    let stroke = ring(
        centre(&spots, "R-2", "Queue"),
        centre(&spots, "R-4", "Queue"),
        22.,
    );
    assert!(closed(&stroke));
    assert_eq!(
        marked(&stroke, &spots),
        vec![
            cell("R-2", "Queue"),
            cell("R-3", "Queue"),
            cell("R-4", "Queue")
        ]
    );
}

#[test]
fn a_ring_around_whole_rows_marks_rows_without_one_column() {
    let spots = spots();
    let stroke = ring(
        centre(&spots, "R-2", "Request"),
        centre(&spots, "R-3", "Queue"),
        20.,
    );
    let mut drawing = Drawing::default();
    drawing.add(&stroke, &spots);
    assert_eq!(drawing.rows(), vec!["R-2".to_owned(), "R-3".to_owned()]);
    assert_eq!(drawing.column(), None);
}

#[test]
fn rows_in_one_column_name_that_column() {
    let spots = spots();
    let stroke = ring(
        centre(&spots, "R-2", "Queue"),
        centre(&spots, "R-4", "Queue"),
        22.,
    );
    let mut drawing = Drawing::default();
    assert_eq!(drawing.add(&stroke, &spots), 3);
    assert_eq!(drawing.rows(), vec!["R-2", "R-3", "R-4"]);
    assert_eq!(drawing.column(), Some("Queue".to_owned()));
}

#[test]
fn an_open_stroke_marks_the_cells_it_crosses() {
    let spots = spots();
    let from = centre(&spots, "R-1", "Supplier");
    let to = centre(&spots, "R-1", "Queue");
    let stroke = vec![from, ((from.0 + to.0) / 2., from.1 + 3.), to];
    assert!(!closed(&stroke));
    assert_eq!(
        marked(&stroke, &spots),
        vec![
            cell("R-1", "Supplier"),
            cell("R-1", "Category"),
            cell("R-1", "Queue")
        ]
    );
}

#[test]
fn a_dot_marks_the_element_under_it() {
    let spots = spots();
    let at = centre(&spots, "R-3", "Category");
    assert_eq!(marked(&[at], &spots), vec![cell("R-3", "Category")]);
}

#[test]
fn a_stroke_over_empty_space_marks_nothing() {
    let spots = spots();
    let stroke = ring((900., 600.), (960., 640.), 4.);
    assert!(marked(&stroke, &spots).is_empty());
    assert!(marked(&[], &spots).is_empty());
}

#[test]
fn strokes_add_up_without_duplicates_and_clear_resets() {
    let spots = spots();
    let mut drawing = Drawing::default();
    drawing.add(&[centre(&spots, "R-2", "Queue")], &spots);
    assert_eq!(drawing.add(&[centre(&spots, "R-2", "Queue")], &spots), 0);
    drawing.add(&[centre(&spots, "R-4", "Queue")], &spots);
    assert_eq!(drawing.rows(), vec!["R-2", "R-4"]);
    assert_eq!(drawing.strokes(), 3);
    drawing.clear();
    assert!(drawing.marks().is_empty());
    assert_eq!(drawing.strokes(), 0);
}

fn form() -> Vec<Spot> {
    [("To", 100.), ("Subject", 140.), ("Body", 180.)]
        .into_iter()
        .map(|(label, y)| Spot {
            element: Element::Field {
                label: label.into(),
            },
            rect: Rect {
                x: 200.,
                y,
                width: 400.,
                height: 28.,
            },
        })
        .collect()
}

#[test]
fn a_ring_around_a_field_marks_that_field() {
    let spots = form();
    let stroke = ring((220., 154.), (580., 154.), 10.);
    let mut drawing = Drawing::default();
    drawing.add(&stroke, &spots);
    assert_eq!(drawing.labels(), vec!["Subject".to_owned()]);
    assert!(drawing.rows().is_empty());
}

#[test]
fn a_ring_around_finder_rows_marks_their_files() {
    let spots = ["R-2.txt", "R-3.txt", "R-4.txt"]
        .into_iter()
        .enumerate()
        .map(|(at, name)| Spot {
            element: Element::File { name: name.into() },
            rect: Rect {
                x: 300.,
                y: 200. + 22. * at as f64,
                width: 260.,
                height: 22.,
            },
        })
        .collect::<Vec<_>>();
    let stroke = ring((320., 211.), (540., 233.), 9.);
    let mut drawing = Drawing::default();
    drawing.add(&stroke, &spots);
    assert_eq!(drawing.files(), vec!["R-2.txt", "R-3.txt"]);
}
