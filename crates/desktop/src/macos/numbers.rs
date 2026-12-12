use super::{Demo, Result, Surface, context, demonstration, observation, ui::Area};
use agent_desktop_core::{
    AccessibilityNode, Deadline, ObservationOps, Rect, TreeOptions, WindowFilter,
};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{Adapter, Cell, Change, Context, Request, Target};
use objc2::{AnyThread, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleScript, NSDictionary, NSPoint, NSString};
use std::error::Error;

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

impl Demo for Numbers {
    const APP: &'static str = "com.apple.Numbers";

    fn observe(&self) -> Result<Option<(NSPoint, Context)>> {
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
        let cells = data.split('\t').collect::<Vec<_>>();
        let (examples, remaining) = cells.as_chunks::<4>();
        let [id, vendor, category] = remaining else {
            return Err("Unexpected Numbers row".into());
        };
        let demonstrations = examples
            .iter()
            .map(|[item, supplier, kind, queue]| {
                demonstration(
                    observation("Numbers", item, format!("{supplier}, {kind}")),
                    queue,
                )
            })
            .collect();
        let recent = observation(
            "Numbers",
            id,
            format!(
                "{vendor}, {category}. Selected the completed category in C6 on the Intake sheet. A blank Queue cell means the request is in Intake. D6 is blank."
            ),
        );
        Ok(Some((anchor, context(demonstrations, recent))))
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
    pub(super) fn d6(&self) -> Result<Option<(Area, &'static str)>> {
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

fn queue(change: &Change) -> Result<&str> {
    match &change.target {
        Target::Cells { row, values, .. } if row == "P-104" => match values.as_slice() {
            [Cell { column, value, .. }] if column == "Queue" && value == "Vendor review" => {
                Ok(value)
            }
            _ => Err("Numbers can only fill P-104's Queue with Vendor review".into()),
        },
        _ => Err("Numbers can only fill P-104's Queue with Vendor review".into()),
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

    fn also(&self, destination: &str) -> String {
        format!("+ also sets P-104's queue to {destination} in Numbers")
    }

    fn locate(&self, _: &Change) -> Result<Option<(Area, &'static str)>> {
        self.d6()
    }
}

impl Adapter for Numbers {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool> {
        queue(change)?;
        Ok(self.observe()?.is_some())
    }

    fn apply(&mut self, change: &Change) -> Result<bool> {
        queue(change)?;
        Ok(script("fill", &self.id)? == "filled")
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        Ok(script("read", &self.id)? == queue(change)?)
    }
}
