use super::{Demo, Result, Surface, ui::Area};
use agent_desktop_core::{
    AccessibilityNode, Deadline, ObservationOps, Rect, TreeOptions, WindowFilter,
};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{
    Adapter, Cell, Change, Decision, Request, Target, Trace,
    table::{Edit, Sheet, Table, place},
};
use objc2::{AnyThread, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleScript, NSDictionary, NSPoint, NSString};
use std::error::Error;

const DESTINATION: &str = "Vendor review";

pub(super) struct Numbers {
    id: String,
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

fn script(operation: &str, id: &str) -> Result<String> {
    edit(operation, id, "", &[])
}

fn edit(operation: &str, id: &str, table: &str, edits: &[Edit]) -> Result<String> {
    let edits = edits
        .iter()
        .map(|edit| {
            format!(
                "{{{}, {}, {}, {}, {}}}",
                edit.row + 1,
                edit.column + 1,
                quoted(&edit.key),
                quoted(&edit.before),
                quoted(&edit.value)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let source = format!(
        "set operation to {}\nset bookID to {}\nset tableName to {}\nset edits to {{{edits}}}\n{}",
        quoted(operation),
        quoted(id),
        quoted(table),
        include_str!("numbers.applescript")
    );
    let script =
        NSAppleScript::initWithSource(NSAppleScript::alloc(), &NSString::from_str(&source))
            .ok_or("Could not load Numbers script")?;
    let mut error: Option<Retained<NSDictionary<NSString, AnyObject>>> = None;
    let reply: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![&*script, executeAndReturnError: &mut error] };
    reply
        .and_then(|r| r.stringValue())
        .map(|s| s.to_string())
        .ok_or_else(|| {
            let message = error
                .and_then(|error| {
                    error.objectForKey(&NSString::from_str("NSAppleScriptErrorMessage"))
                })
                .and_then(|message| message.downcast::<NSString>().ok())
                .map_or_else(|| "unknown error".to_owned(), |message| message.to_string());
            format!("Numbers {operation} failed: {message}").into()
        })
}

impl Numbers {
    pub(super) fn open() -> Result<Self> {
        let id = script("create", "")?;
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Err("Invalid Numbers document ID".into());
        }
        println!("Select C6 in the new Numbers sheet");
        Ok(Self { id })
    }

    pub(super) fn front() -> Self {
        Self { id: String::new() }
    }

    fn intact(&self, operation: &str) -> Result<bool> {
        Ok(self.id.is_empty() || !script(operation, &self.id)?.is_empty())
    }
}

impl Sheet for Numbers {
    type Error = Box<dyn Error>;

    fn grid(&mut self, table: &str) -> Result<Vec<Vec<String>>> {
        let reply = edit("grid", &self.id, table, &[])?;
        let Some(data) = reply.strip_prefix("grid:") else {
            return Err(reply.trim_start_matches("error:").into());
        };
        let mut parts = data.split('\u{1f}');
        let across: usize = parts.next().unwrap_or_default().parse()?;
        let cells = parts.map(str::to_owned).collect::<Vec<_>>();
        if across == 0 {
            return Ok(Vec::new());
        }
        Ok(cells.chunks(across).map(<[String]>::to_vec).collect())
    }

    fn write(&mut self, table: &str, edits: &[Edit]) -> Result<bool> {
        match edit("write", &self.id, table, edits)?.as_str() {
            "filled" => Ok(true),
            "changed" => Ok(false),
            reply => Err(reply.trim_start_matches("error:").into()),
        }
    }
}

pub(super) fn decide(data: &str) -> Option<(Decision, Trace)> {
    let cells: Vec<_> = data.split('\t').collect();
    let (rows, [id, _, category]) = cells.as_chunks::<4>() else {
        return None;
    };
    if *id != "P-104" || cells.iter().any(|cell| cell.trim().is_empty()) {
        return None;
    }
    let rows: &[_; 4] = rows.try_into().ok()?;
    let request = |id: &str, queue: &str| Request {
        id: id.into(),
        queue: queue.into(),
    };
    let history = rows.map(|[item, _, key, queue]| (key, request(item, queue)));
    Some(Trace::route_exact(
        &request(id, "Intake"),
        category,
        &history,
        &[DESTINATION],
    ))
}

impl Demo<String> for Numbers {
    const APP: &'static str = "com.apple.Numbers";

    fn cell(&self, evidence: &String) -> Result<Option<(Area, &'static str)>> {
        if script("check", &self.id)? != *evidence {
            return Ok(None);
        }
        self.d6()
    }

    fn observe(&self) -> Result<Option<(NSPoint, String)>> {
        let data = script("check", &self.id)?;
        if data.is_empty() {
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
        Ok(Some((anchor, data)))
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
        let reply = edit("layout", &self.id, table, &[])?;
        let Some(data) = reply.strip_prefix("layout:") else {
            return Err(reply.trim_start_matches("error:").into());
        };
        let parts = data.split('\u{1f}').collect::<Vec<_>>();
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

    pub(super) fn cells_at(&mut self, change: &Change) -> Result<Vec<Option<Area>>> {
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
        let grid = self.grid(table)?;
        let Ok(places) = place::<()>(&grid, change) else {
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
}

impl Numbers {
    pub(super) fn probe(&self) -> Result<Option<(Area, &'static str)>> {
        if script("probe", &self.id)? != "ready" {
            return Ok(None);
        }
        self.d6()
    }

    fn d6(&self) -> Result<Option<(Area, &'static str)>> {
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
            && let (Some(row), Some(column)) =
                (cell_with(&tree, "P-104"), cell_with(&tree, "Queue"))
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
        Ok(window.bounds.map(|bounds| {
            let cell = Area {
                x: bounds.x + 633.,
                y: bounds.y + 443.,
                width: 237.,
                height: 55.,
            };
            (cell, "layout estimate")
        }))
    }
}

impl Surface for Numbers {
    fn change(&self, request: &Request, destination: &str) -> Change {
        Change {
            app: "Numbers".into(),
            summary: format!("Set {}'s queue to {destination}", request.id),
            target: Target::Cells {
                table: "Purchase requests".into(),
                row: request.id.clone(),
                values: vec![Cell {
                    column: "Queue".into(),
                    value: destination.into(),
                    before: Some(String::new()),
                    guessed: false,
                }],
            },
        }
    }

    fn follow_on(&self, destination: &str) -> String {
        format!("set its queue to {destination} in Numbers")
    }

    fn ready(&self) -> Result<bool> {
        Ok(self.observe()?.is_some())
    }
}

impl Adapter for Numbers {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool> {
        if !self.intact("check")? {
            return Ok(false);
        }
        Table::new(self)
            .current(change)
            .map_err(|e| e.to_string().into())
    }

    fn apply(&mut self, change: &Change) -> Result<bool> {
        Table::new(self)
            .apply(change)
            .map_err(|e| e.to_string().into())
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        let held = Table::new(&mut *self)
            .holds(change)
            .map_err(|e| e.to_string())?;
        Ok(held && self.intact("read")?)
    }
}
