use super::{Demo, Result, Target, suggestion::Area};
use agent_desktop_core::{
    AccessibilityNode, Deadline, ObservationOps, Rect, TreeOptions, WindowFilter,
};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{Change, Decision, PurchaseDesk, Request, Trace};
use objc2::{AnyThread, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleScript, NSDictionary, NSPoint, NSString};
use std::error::Error;

const DESTINATION: &str = "Vendor review";

pub(super) struct Numbers {
    id: String,
}

fn script(operation: &str, id: &str) -> Result<String> {
    let source = format!(
        "set operation to \"{operation}\"\nset bookID to \"{id}\"\n{}",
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
        .ok_or_else(|| format!("Numbers {operation} failed: {error:?}").into())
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

impl Target for Numbers {
    fn change(&self, request: &Request, destination: &str) -> Change {
        Change {
            app: "Numbers".into(),
            summary: format!("Set {}'s queue to {destination}", request.id),
            target: carry_agent::Target::Cells {
                table: "Purchase requests".into(),
                row: request.id.clone(),
                values: vec![carry_agent::Cell {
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

impl PurchaseDesk for Numbers {
    type Error = Box<dyn Error>;

    fn move_if_current(&mut self, expected: &Request, destination: &str) -> Result<bool> {
        Ok(expected.id == "P-104"
            && expected.queue == "Intake"
            && destination == DESTINATION
            && script("fill", &self.id)? == "filled")
    }

    fn read_request(&mut self, id: &str) -> Result<Option<Request>> {
        let queue = script("read", &self.id)?;
        Ok((id == "P-104" && !queue.is_empty()).then(|| Request {
            id: id.into(),
            queue,
        }))
    }
}
