use super::{Demo, Result, Surface, ui::Area};
use agent_desktop_core::{
    AccessibilityNode, Deadline, ObservationOps, Rect, TreeOptions, WindowFilter,
};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{
    Adapter, Cell, Change, Decision, Request, Target, Trace,
    table::{Edit, Sheet, Table},
};
use carry_desktop::{
    locate::{Board, LocateError, Locator, Snapshot},
    marker::Rect as Bounds,
    sample::{self, Sample},
};
use core_foundation::{
    base::{CFType, TCFType},
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::CFString,
};
use core_graphics::{
    geometry::CGRect,
    window::{
        copy_window_info, kCGNullWindowID, kCGWindowListExcludeDesktopElements,
        kCGWindowListOptionOnScreenOnly,
    },
};
use objc2::{AnyThread, msg_send, rc::Retained, runtime::AnyObject};
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::{NSAppleEventDescriptor, NSAppleScript, NSDictionary, NSPoint, NSString};
use std::{cell::RefCell, collections::HashMap, error::Error};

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

fn source(operation: &str, id: &str, table: &str, settings: &[(&str, String)]) -> String {
    let assigned = settings
        .iter()
        .map(|(name, value)| format!("set {name} to {value}\n"))
        .collect::<String>();
    format!(
        "set operation to {}\nset bookID to {}\nset tableName to {}\nset edits to {{}}\nset tableShape to {{0, 0}}\n{assigned}{}",
        quoted(operation),
        quoted(id),
        quoted(table),
        include_str!("numbers.applescript")
    )
}

fn run(operation: &str, id: &str, table: &str, settings: &[(&str, String)]) -> Result<String> {
    let source = source(operation, id, table, settings);
    let reply = if settings.is_empty() {
        apple_script(&source)
    } else {
        compile(&source).and_then(|script| execute(&script))
    };
    reply.map_err(|message| format!("Numbers {operation} failed: {message}").into())
}

thread_local! {
    static COMPILED: RefCell<HashMap<String, Retained<NSAppleScript>>> = RefCell::new(HashMap::new());
}

const KEPT_SCRIPTS: usize = 32;

fn compile(source: &str) -> std::result::Result<Retained<NSAppleScript>, String> {
    let script = NSAppleScript::initWithSource(NSAppleScript::alloc(), &NSString::from_str(source))
        .ok_or("Could not load the script")?;
    let mut error: Option<Retained<NSDictionary<NSString, AnyObject>>> = None;
    let compiled: bool = unsafe { msg_send![&*script, compileAndReturnError: &mut error] };
    if compiled {
        Ok(script)
    } else {
        Err(message(error))
    }
}

fn message(error: Option<Retained<NSDictionary<NSString, AnyObject>>>) -> String {
    error
        .and_then(|error| error.objectForKey(&NSString::from_str("NSAppleScriptErrorMessage")))
        .and_then(|message| message.downcast::<NSString>().ok())
        .map_or_else(|| "unknown error".to_owned(), |message| message.to_string())
}

fn execute(script: &NSAppleScript) -> std::result::Result<String, String> {
    let mut error: Option<Retained<NSDictionary<NSString, AnyObject>>> = None;
    let reply: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![script, executeAndReturnError: &mut error] };
    reply
        .and_then(|r| r.stringValue())
        .map(|s| s.to_string())
        .ok_or_else(|| message(error))
}

fn kept(source: &str) -> std::result::Result<Retained<NSAppleScript>, String> {
    if let Some(script) = COMPILED.with_borrow(|compiled| compiled.get(source).cloned()) {
        return Ok(script);
    }
    let script = compile(source)?;
    COMPILED.with_borrow_mut(|compiled| {
        if compiled.len() >= KEPT_SCRIPTS {
            compiled.clear();
        }
        compiled.insert(source.to_owned(), script.clone());
    });
    Ok(script)
}

pub(super) fn apple_script(source: &str) -> std::result::Result<String, String> {
    kept(source).and_then(|script| execute(&script))
}

fn cells(across: &str, cells: std::str::Split<'_, char>) -> Result<Grid> {
    let across: usize = across.parse()?;
    let cells = cells.map(str::to_owned).collect::<Vec<_>>();
    if across == 0 {
        return Ok(Vec::new());
    }
    Ok(cells.chunks(across).map(<[String]>::to_vec).collect())
}

fn parsed(reply: &str, prefix: &str) -> Result<(String, Grid)> {
    let Some(data) = reply.strip_prefix(prefix) else {
        return Err(reply.trim_start_matches("error:").into());
    };
    let mut parts = data.split(SEPARATOR);
    let marker = parts.next().unwrap_or_default().to_owned();
    let across = parts.next().unwrap_or_default();
    Ok((marker, cells(across, parts)?))
}

fn sizes(text: &str, scale: f64) -> Result<Vec<f64>> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    text.split(',')
        .map(|size| Ok(size.trim().parse::<f64>()? / scale))
        .collect()
}

fn number(entry: &CFDictionary<CFString, CFType>, key: &'static str) -> Option<i64> {
    entry
        .find(CFString::from_static_string(key))?
        .downcast::<CFNumber>()?
        .to_i64()
}

fn front_window() -> Option<Bounds> {
    let numbers = NSRunningApplication::runningApplicationsWithBundleIdentifier(
        &NSString::from_str(Numbers::APP),
    );
    let app = numbers.firstObject()?;
    let pid: i32 = unsafe { msg_send![&*app, processIdentifier] };
    let pid = i64::from(pid);
    let windows = copy_window_info(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID,
    )?;
    windows.iter().find_map(|item| {
        let entry: CFDictionary<CFString, CFType> =
            unsafe { CFDictionary::wrap_under_get_rule(*item as CFDictionaryRef) };
        if number(&entry, "kCGWindowOwnerPID")? != pid || number(&entry, "kCGWindowLayer")? != 0 {
            return None;
        }
        let bounds = entry
            .find(CFString::from_static_string("kCGWindowBounds"))?
            .downcast::<CFDictionary>()?;
        let rect = CGRect::from_dict_representation(&bounds)?;
        Some(Bounds {
            x: rect.origin.x,
            y: rect.origin.y,
            width: rect.size.width,
            height: rect.size.height,
        })
    })
}

fn measured(reply: &str, operation: &str) -> Result<Snapshot> {
    let Some(data) = reply
        .strip_prefix(operation)
        .and_then(|data| data.strip_prefix(':'))
    else {
        return Err(reply.trim_start_matches("error:").into());
    };
    let mut parts = data.split(SEPARATOR);
    let mut next = || parts.next().unwrap_or_default();
    let (document, origin, widths, heights, window, across) =
        (next(), next(), next(), next(), next(), next());
    let origin = match sizes(origin, 100.)?[..] {
        [] => None,
        [left, top] => Some((left, top)),
        _ => return Err("Unexpected Numbers table position".into()),
    };
    Ok(Snapshot {
        document: document.to_owned(),
        origin,
        widths: sizes(widths, 100.)?,
        heights: sizes(heights, 100.)?,
        window: (window == "front").then(front_window).flatten(),
        grid: cells(across, parts)?,
    })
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

    pub(super) fn opened(path: &std::path::Path) -> Result<Self> {
        let script = format!(
            "tell application id \"com.apple.Numbers\"\nset book to open (POSIX file {})\nreturn id of book\nend tell",
            quoted(&path.to_string_lossy())
        );
        let id = compile(&script)
            .and_then(|script| execute(&script))
            .map_err(|message| format!("Numbers could not open {}: {message}", path.display()))?;
        if id.is_empty() {
            return Err(format!("Numbers did not open {}", path.display()).into());
        }
        Ok(Self { id, read: None })
    }

    pub(super) fn save_and_close(&mut self) -> Result<()> {
        let script = format!(
            "tell application id \"com.apple.Numbers\"\nsave document id {id}\nclose document id {id} saving no\nend tell\nreturn \"closed\"",
            id = quoted(&self.id)
        );
        compile(&script)
            .and_then(|script| execute(&script))
            .map(drop)
            .map_err(|message| format!("Numbers could not save the copy: {message}").into())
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

    pub(super) fn recount_grid(document: &str, table: &str, row_key: &str) -> Result<Grid> {
        let reply = run(
            "recount",
            document,
            table,
            &[("expectedRowKey", quoted(row_key))],
        )?;
        let (id, grid) = parsed(&reply, "recount:")?;
        if id != document {
            return Err("The recount document changed".into());
        }
        Ok(grid)
    }

    pub(super) fn in_document(document: &str) -> Self {
        Self {
            id: document.to_owned(),
            read: None,
        }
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

impl Numbers {
    fn measure(&mut self, operation: &str, table: &str) -> Result<Snapshot> {
        let snapshot = measured(&run(operation, &self.id, table, &[])?, operation)?;
        if self.id.is_empty() {
            self.id.clone_from(&snapshot.document);
        }
        self.read = Some((table.to_owned(), snapshot.grid.clone()));
        Ok(snapshot)
    }
}

impl Board for Numbers {
    type Error = Box<dyn Error>;

    fn snapshot(&mut self, table: &str) -> Result<Snapshot> {
        self.measure("snapshot", table)
    }

    fn survey(&mut self, table: &str) -> Result<Snapshot> {
        self.measure("survey", table)
    }

    fn window(&mut self) -> Result<Option<Bounds>> {
        Ok(front_window())
    }
}

impl Numbers {
    pub(super) fn warm(&self, table: &str) {
        front_window();
        if let Err(message) = kept(&source("snapshot", &self.id, table, &[])) {
            eprintln!("Numbers snapshot failed to compile: {message}");
        }
    }

    pub(super) fn cells_at(&mut self, change: &Change) -> Result<Vec<Option<Area>>> {
        let placed = Locator::default()
            .locate(self, change)
            .map_err(|error| match error {
                LocateError::Read(error) => error,
                LocateError::Changed => "The Numbers table changed".into(),
            })?;
        Ok(placed
            .into_iter()
            .map(|rect| rect.map(Area::from))
            .collect())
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
        let mut board = Self {
            id: self.id.clone(),
            read: None,
        };
        Ok(board
            .cells_at(&change)?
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

const FRONT_TABLE: &str = r#"tell application id "com.apple.Numbers"
    if (count of documents) is 0 then return ""
    tell active sheet of front document
        if (count of tables) is 0 then return ""
        return name of table 1
    end tell
end tell"#;

pub(super) fn front_table() -> Result<Option<(String, Snapshot)>> {
    let table = apple_script(FRONT_TABLE).map_err(|reason| format!("Numbers table: {reason}"))?;
    if table.is_empty() {
        return Ok(None);
    }
    let snapshot = Numbers::front().survey(&table)?;
    Ok(Some((table, snapshot)))
}
