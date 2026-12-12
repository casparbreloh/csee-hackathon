use crate::marker::Rect;
use carry_agent::request::Focus;

pub type Point = (f64, f64);

pub const DRAW_KEY: &str = "CarryDraw";

pub fn enabled(stored: Option<&str>) -> bool {
    stored.is_some_and(|value| matches!(value.trim().to_lowercase().as_str(), "1" | "true" | "yes"))
}

const CLOSE_MIN: f64 = 30.;
const CLOSE_SHARE: f64 = 0.35;
const FLAT: f64 = 8.;
const STEP: f64 = 2.;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Element {
    Cell { row: String, column: String },
    Field { label: String },
    File { name: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub element: Element,
    pub rect: Rect,
}

fn bounds(stroke: &[Point]) -> (f64, f64) {
    let (mut left, mut top, mut right, mut bottom) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(x, y) in stroke {
        left = left.min(x);
        right = right.max(x);
        top = top.min(y);
        bottom = bottom.max(y);
    }
    (right - left, bottom - top)
}

pub fn closed(stroke: &[Point]) -> bool {
    let (Some(first), Some(last)) = (stroke.first(), stroke.last()) else {
        return false;
    };
    if stroke.len() < 3 {
        return false;
    }
    let (width, height) = bounds(stroke);
    if width < FLAT || height < FLAT {
        return false;
    }
    let gap = (first.0 - last.0).hypot(first.1 - last.1);
    gap <= CLOSE_MIN.max(CLOSE_SHARE * width.max(height))
}

fn inside(polygon: &[Point], (x, y): Point) -> bool {
    let mut within = false;
    let mut previous = polygon[polygon.len() - 1];
    for &point in polygon {
        let ((xi, yi), (xj, yj)) = (point, previous);
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            within = !within;
        }
        previous = point;
    }
    within
}

fn contains(rect: &Rect, (x, y): Point) -> bool {
    x >= rect.x && x <= rect.x + rect.width && y >= rect.y && y <= rect.y + rect.height
}

fn traced(stroke: &[Point]) -> Vec<Point> {
    let mut points = stroke.first().copied().into_iter().collect::<Vec<_>>();
    for pair in stroke.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        let steps = ((x1 - x0).hypot(y1 - y0) / STEP).ceil().max(1.);
        for step in 1..=steps as u32 {
            let t = f64::from(step) / steps;
            points.push((x0 + (x1 - x0) * t, y0 + (y1 - y0) * t));
        }
    }
    points
}

pub fn marked(stroke: &[Point], spots: &[Spot]) -> Vec<Element> {
    if stroke.is_empty() {
        return Vec::new();
    }
    let hit: Box<dyn Fn(&Rect) -> bool> = if closed(stroke) {
        Box::new(|rect: &Rect| {
            inside(
                stroke,
                (rect.x + rect.width / 2., rect.y + rect.height / 2.),
            )
        })
    } else {
        let points = traced(stroke);
        Box::new(move |rect: &Rect| points.iter().any(|&point| contains(rect, point)))
    };
    spots
        .iter()
        .filter(|spot| hit(&spot.rect))
        .map(|spot| spot.element.clone())
        .collect()
}

#[derive(Debug, Default)]
pub struct Drawing {
    marks: Vec<Element>,
    strokes: usize,
}

impl Drawing {
    pub fn add(&mut self, stroke: &[Point], spots: &[Spot]) -> usize {
        self.strokes += 1;
        let before = self.marks.len();
        for element in marked(stroke, spots) {
            if !self.marks.contains(&element) {
                self.marks.push(element);
            }
        }
        self.marks.len() - before
    }

    pub fn marks(&self) -> &[Element] {
        &self.marks
    }

    pub fn strokes(&self) -> usize {
        self.strokes
    }

    pub fn clear(&mut self) {
        self.marks.clear();
        self.strokes = 0;
    }

    pub fn rows(&self) -> Vec<String> {
        let mut rows = Vec::new();
        for element in &self.marks {
            if let Element::Cell { row, .. } = element
                && !rows.contains(row)
            {
                rows.push(row.clone());
            }
        }
        rows
    }

    pub fn column(&self) -> Option<String> {
        let mut columns = self.marks.iter().filter_map(|element| match element {
            Element::Cell { column, .. } => Some(column),
            _ => None,
        });
        let first = columns.next()?;
        columns.all(|column| column == first).then(|| first.clone())
    }

    pub fn labels(&self) -> Vec<String> {
        self.marks
            .iter()
            .filter_map(|element| match element {
                Element::Field { label } => Some(label.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn table(&self, app: &str, table: &str, columns: &[String]) -> Option<Focus> {
        let rows = self.rows();
        (!rows.is_empty()).then(|| Focus::Table {
            app: app.to_owned(),
            table: table.to_owned(),
            columns: columns.to_vec(),
            rows,
            column: self.column(),
        })
    }

    pub fn form(&self, app: &str, labels: &[String]) -> Option<Focus> {
        let field = self.labels().into_iter().next()?;
        Some(Focus::Form {
            app: app.to_owned(),
            labels: labels.to_vec(),
            field: Some(field),
        })
    }

    pub fn files(&self) -> Vec<String> {
        self.marks
            .iter()
            .filter_map(|element| match element {
                Element::File { name } => Some(name.clone()),
                _ => None,
            })
            .collect()
    }
}
