use super::{Demo, Result, Surface, ui::Area};
use agent_desktop_core::{
    AccessibilityNode, Deadline, ObservationOps, Rect, TreeOptions, WindowFilter,
};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{
    Adapter, Cell, Change, Decision, Request, Target, Trace,
    table::{Edit, Sheet, Table, place},
};
use carry_desktop::sample::{self, Sample};
use objc2::{AnyThread, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleScript, NSDictionary, NSPoint, NSString};
use std::error::Error;

const SEPARATOR: char = '\u{1f}';

type Grid = Vec<Vec<String>>;

pub(super) struct Numbers {
    id: String,
    read: Option<(String, Grid)>,
}

fn quoted(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    format!("\"{escaped}\"")
}

fn list(items: impl IntoIterator<Item = String>) -> String {
    format!("{{{}}}", items.into_iter().collect::<Vec<_>>().join(", "))
}

fn run(operation: &str, id: &str, table: &str, settings: &[(&str, String)]) -> Result<String> {
    let settings = settings
        .iter()
        .map(|(name, value)| format!("set {name} to {value}\n"))
        .collect::<String>();
    let source = format!(
        "set operation to {}\nset bookID to {}\nset tableName to {}\nset edits to {{}}\nset tableShape to {{0, 0}}\n{settings}{}",
        quoted(operation),
        quoted(id),
        quoted(table),
        include_str!("numbers.applescript")
    );
    apple_script(&source).map_err(|message| format!("Numbers {operation} failed: {message}").into())
}

pub(super) fn apple_script(source: &str) -> std::result::Result<String, String> {
    let script = NSAppleScript::initWithSource(NSAppleScript::alloc(), &NSString::from_str(source))
        .ok_or("Could not load the script")?;
    let mut error: Option<Retained<NSDictionary<NSString, AnyObject>>> = None;
    let reply: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![&*script, executeAndReturnError: &mut error] };
    reply
        .and_then(|r| r.stringValue())
        .map(|s| s.to_string())
        .ok_or_else(|| {
            error
                .and_then(|error| {
                    error.objectForKey(&NSString::from_str("NSAppleScriptErrorMessage"))
                })
                .and_then(|message| message.downcast::<NSString>().ok())
                .map_or_else(|| "unknown error".to_owned(), |message| message.to_string())
        })
}

fn parsed(reply: &str, prefix: &str) -> Result<(String, Grid)> {
    let Some(data) = reply.strip_prefix(prefix) else {
        return Err(reply.trim_start_matches("error:").into());
    };
    let mut parts = data.split(SEPARATOR);
    let marker = parts.next().unwrap_or_default().to_owned();
    let across: usize = parts.next().unwrap_or_default().parse()?;
    let cells = parts.map(str::to_owned).collect::<Vec<_>>();
    if across == 0 {
        return Ok((marker, Vec::new()));
    }
    Ok((
        marker,
        cells.chunks(across).map(<[String]>::to_vec).collect(),
    ))
}

impl Numbers {
    pub(super) fn open() -> Result<Self> {
        let sample = sample::p104();
        let rows = sample
            .rows
            .iter()
            .map(|row| list(row.iter().map(|cell| quoted(cell))));
        let id = run(
            "create",
            "",
            &sample.table,
            &[
                ("sheetName", quoted(&sample.sheet)),
                ("sample", list(rows)),
                ("widths", list(sample.widths.iter().map(u32::to_string))),
                ("selectCell", quoted("A1")),
            ],
        )?;
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Err("Invalid Numbers document ID".into());
        }
        if let Some(trigger) = sample.trigger() {
            println!("Select {trigger} in the new Numbers sheet");
        }
        Ok(Self { id, read: None })
    }

    pub(super) fn front() -> Self {
        Self {
            id: String::new(),
            read: None,
        }
    }

    fn fetch(&self, table: &str) -> Result<(String, Grid)> {
        parsed(&run("grid", &self.id, table, &[])?, "grid:")
    }

    fn focus(&self, table: &str) -> Result<Option<(String, Grid)>> {
        Ok(parsed(&run("focus", &self.id, table, &[])?, "focus:").ok())
    }
}

impl Sheet for Numbers {
    type Error = Box<dyn Error>;

    fn grid(&mut self, table: &str) -> Result<Grid> {
        let (id, grid) = self.fetch(table)?;
        if self.id.is_empty() {
            self.id = id;
        }
        self.read = Some((table.to_owned(), grid.clone()));
        Ok(grid)
    }

    fn write(&mut self, table: &str, edits: &[Edit]) -> Result<bool> {
        let Some((_, grid)) = self.read.as_ref().filter(|(read, _)| read == table) else {
            return Err(format!("Numbers writes only to the table {table} it just read").into());
        };
        let headers = grid.first().cloned().unwrap_or_default();
        let edits = edits.iter().map(|edit| {
            list([
                (edit.row + 1).to_string(),
                (edit.column + 1).to_string(),
                quoted(&edit.key),
                quoted(headers.get(edit.column).map_or("", String::as_str)),
                quoted(&edit.before),
                quoted(&edit.value),
            ])
        });
        let settings = [
            ("edits", list(edits)),
            (
                "tableShape",
                list([grid.len().to_string(), headers.len().to_string()]),
            ),
        ];
        match run("write", &self.id, table, &settings)?.as_str() {
            "filled" => Ok(true),
            "changed" => Ok(false),
            reply => Err(reply.trim_start_matches("error:").into()),
        }
    }
}

fn routed(sample: &Sample, grid: &[Vec<String>]) -> Option<(Decision, Trace)> {
    if grid != sample.with("") {
        return None;
    }
    let fact = sample.fact_of(grid)?;
    let history = sample.history();
    let history = history
        .iter()
        .map(|(fact, request)| (fact.as_str(), request.clone()))
        .collect::<Vec<_>>();
    let destinations = sample
        .destinations
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let request = Request {
        id: sample.item.clone(),
        queue: sample.queue.clone(),
    };
    Some(Trace::route_exact(&request, &fact, &history, &destinations))
}

pub(super) fn decide(grid: &[Vec<String>]) -> Option<(Decision, Trace)> {
    routed(sample::p104(), grid)
}

impl Demo<Grid> for Numbers {
    const APP: &'static str = "com.apple.Numbers";

    fn cell(&self, evidence: &Grid) -> Result<Option<(Area, &'static str)>> {
        let sample = sample::p104();
        match self.focus(&sample.table)? {
            Some((_, grid)) if grid == *evidence => self.target(sample),
            _ => Ok(None),
        }
    }

    fn observe(&self) -> Result<Option<(NSPoint, Grid)>> {
        let sample = sample::p104();
        let Some(trigger) = sample.trigger() else {
            return Ok(None);
        };
        let Some((selection, grid)) = self.focus(&sample.table)? else {
            return Ok(None);
        };
        if selection != format!("{trigger}:{trigger}") || grid != sample.with("") {
            return Ok(None);
        }
        let filter = WindowFilter {
            app: Some(Self::APP.into()),
            focused_only: true,
        };
        let windows = MacOSAdapter::new().list_windows(&filter, Deadline::standard()?)?;
        let Some(bounds) = windows.first().and_then(|w| w.bounds) else {
            return Ok(None);
        };
        let anchor = NSPoint::new(
            bounds.x + (bounds.width - 184.).min(724.),
            bounds.y + (bounds.height - 56.).min(515.),
        );
        Ok(Some((anchor, grid)))
    }
}

fn holds(node: &AccessibilityNode, text: &str) -> bool {
    let identity = &node.identity;
    [&identity.name, &identity.value, &identity.description]
        .into_iter()
        .any(|field| field.as_deref().map(str::trim) == Some(text))
        || node.children.iter().any(|child| holds(child, text))
}

fn cell_with(node: &AccessibilityNode, text: &str) -> Option<Rect> {
    if node.role == "cell" && holds(node, text) {
        return node.presentation.bounds;
    }
    node.children
        .iter()
        .find_map(|child| cell_with(child, text))
}

const ZOOM: f64 = 1.25;
const MARGIN: f64 = 40.;
const CANVAS_TOP: f64 = 94.;

fn sizes(text: &str) -> Result<Vec<f64>> {
    text.split(',')
        .map(|size| Ok(size.trim().parse::<f64>()? / 100.))
        .collect()
}

impl Numbers {
    fn layout(&self, table: &str) -> Result<(f64, f64, Vec<f64>, Vec<f64>)> {
        let reply = run("layout", &self.id, table, &[])?;
        let Some(data) = reply.strip_prefix("layout:") else {
            return Err(reply.trim_start_matches("error:").into());
        };
        let parts = data.split(SEPARATOR).collect::<Vec<_>>();
        let [x, y, widths, heights] = parts.as_slice() else {
            return Err("Unexpected Numbers layout".into());
        };
        Ok((
            x.parse::<f64>()? / 100.,
            y.parse::<f64>()? / 100.,
            sizes(widths)?,
            sizes(heights)?,
        ))
    }

    pub(super) fn areas(&self, change: &Change, grid: &[Vec<String>]) -> Result<Vec<Option<Area>>> {
        let Target::Cells { table, values, .. } = &change.target else {
            return Ok(Vec::new());
        };
        let filter = WindowFilter {
            app: Some(Self::APP.into()),
            focused_only: true,
        };
        let windows = MacOSAdapter::new().list_windows(&filter, Deadline::standard()?)?;
        let Some(window) = windows.first().and_then(|window| window.bounds) else {
            return Ok(vec![None; values.len()]);
        };
        let Ok(places) = place::<()>(grid, change) else {
            return Ok(vec![None; values.len()]);
        };
        let (x, y, widths, heights) = self.layout(table)?;
        Ok(places
            .iter()
            .map(|place| {
                let left: f64 = widths.get(..place.column)?.iter().sum();
                let top: f64 = heights.get(..place.row)?.iter().sum();
                Some(Area {
                    x: window.x + MARGIN + ZOOM * (x + left),
                    y: window.y + CANVAS_TOP + MARGIN + ZOOM * (y + top),
                    width: ZOOM * widths.get(place.column)?,
                    height: ZOOM * heights.get(place.row)?,
                })
            })
            .collect())
    }

    pub(super) fn cells_at(&mut self, change: &Change) -> Result<Vec<Option<Area>>> {
        let Target::Cells { table, .. } = &change.target else {
            return Ok(Vec::new());
        };
        let grid = self.grid(table)?;
        self.areas(change, &grid)
    }

    pub(super) fn probe(&self) -> Result<Option<(Area, &'static str)>> {
        let sample = sample::p104();
        match self.focus(&sample.table)? {
            Some((_, grid)) if grid == sample.with("") => self.target(sample),
            _ => Ok(None),
        }
    }

    fn proposed(&self, sample: &Sample, value: &str) -> Change {
        let request = Request {
            id: sample.item.clone(),
            queue: sample.queue.clone(),
        };
        self.change(&request, value)
    }

    fn target(&self, sample: &Sample) -> Result<Option<(Area, &'static str)>> {
        let filter = WindowFilter {
            app: Some(Self::APP.into()),
            focused_only: true,
        };
        let desktop = MacOSAdapter::new();
        let windows = desktop.list_windows(&filter, Deadline::standard()?)?;
        let Some(window) = windows.first() else {
            return Ok(None);
        };
        let options = TreeOptions {
            include_bounds: true,
            max_depth: 40,
            ..TreeOptions::default()
        };
        if let Ok(tree) = desktop.get_tree(window, &options, Deadline::standard()?)
            && let (Some(row), Some(column)) = (
                cell_with(&tree, &sample.item),
                cell_with(&tree, &sample.column),
            )
            && row.height > 0.
            && column.width > 0.
        {
            let cell = Area {
                x: column.x,
                y: row.y,
                width: column.width,
                height: row.height,
            };
            return Ok(Some((cell, "accessibility")));
        }
        let value = sample.destinations.first().map_or("", String::as_str);
        let change = self.proposed(sample, value);
        let (_, grid) = self.fetch(&sample.table)?;
        Ok(self
            .areas(&change, &grid)?
            .into_iter()
            .next()
            .flatten()
            .map(|cell| (cell, "table layout")))
    }
}

impl Surface for Numbers {
    fn change(&self, request: &Request, destination: &str) -> Change {
        let sample = sample::p104();
        let column = sample.column.to_lowercase();
        Change {
            app: "Numbers".into(),
            summary: format!("Set {}'s {column} to {destination}", request.id),
            target: Target::Cells {
                table: sample.table.clone(),
                row: request.id.clone(),
                values: vec![Cell {
                    column: sample.column.clone(),
                    value: destination.into(),
                    before: Some(String::new()),
                    guessed: false,
                }],
            },
        }
    }

    fn follow_on(&self, destination: &str) -> String {
        let column = sample::p104().column.to_lowercase();
        format!("set its {column} to {destination} in Numbers")
    }

    fn ready(&self) -> Result<bool> {
        Ok(self.observe()?.is_some())
    }
}

impl Adapter for Numbers {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool> {
        Table::new(self)
            .current(change)
            .map_err(|e| e.to_string().into())
    }

    fn apply(&mut self, change: &Change) -> Result<bool> {
        self.apply_if(change, &mut || true)
    }

    fn apply_if(&mut self, change: &Change, current: &mut dyn FnMut() -> bool) -> Result<bool> {
        Table::new(self)
            .apply_if(change, current)
            .map_err(|e| e.to_string().into())
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        Table::new(self)
            .holds(change)
            .map_err(|e| e.to_string().into())
    }
}
