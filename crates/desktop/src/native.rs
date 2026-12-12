use agent_desktop_core::{
    AccessibilityNode, Action, ActionRequest, Deadline, ElementIdentifier, ObservationOps, Rect,
    RefEntry, TreeOptions, WindowFilter, WindowInfo, ref_action,
    refs::resolve_saved_ref::resolve_saved_ref, snapshot,
};
#[cfg(target_os = "linux")]
use agent_desktop_linux::LinuxAdapter as Platform;
#[cfg(target_os = "macos")]
use agent_desktop_macos::MacOSAdapter as Platform;
#[cfg(target_os = "windows")]
use agent_desktop_windows::WindowsAdapter as Platform;
use carry_agent::{
    Change,
    text::{Form, Slot, fields, label_key, same_label},
};
use std::{collections::HashMap, error::Error};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const SNAPSHOT_MS: u64 = 1500;
const READ_MS: u64 = 800;

#[derive(Clone)]
pub struct Window(WindowInfo);

fn usable(w: &WindowInfo) -> bool {
    !w.id.is_empty()
        && !w.app.trim().is_empty()
        && w.process_instance.as_ref().is_some_and(|id| !id.is_empty())
        && w.state.accessible
        && w.state.visible != Some(false)
        && w.state.minimized != Some(true)
}

impl Window {
    pub fn from_info(info: WindowInfo) -> Option<Self> {
        usable(&info).then_some(Self(info))
    }

    pub fn list() -> Result<Vec<Self>> {
        let desktop = Platform::new();
        Ok(desktop
            .list_windows(&WindowFilter::default(), Deadline::after(SNAPSHOT_MS)?)?
            .into_iter()
            .filter(|window| window.pid.get() != std::process::id())
            .filter_map(Self::from_info)
            .collect())
    }

    pub fn app(&self) -> &str {
        &self.0.app
    }

    pub fn title(&self) -> &str {
        &self.0.title
    }

    pub fn matches(&self, current: &WindowInfo) -> bool {
        usable(current)
            && self.0.pid == current.pid
            && self.0.process_instance == current.process_instance
            && self.0.id == current.id
            && self.0.app == current.app
            && self.0.title == current.title
    }

    pub fn fields(&self) -> Result<Vec<Input>> {
        let result = observe(&Platform::new(), None, Some(self))?;
        Ok(inputs(&result.tree))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Input {
    label: String,
    id: Option<ElementIdentifier>,
}

impl Input {
    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn matches(&self, tree: &AccessibilityNode) -> bool {
        let mut nodes = Vec::new();
        collect(tree, &mut nodes) && self.resolve(&nodes).is_some()
    }

    fn resolve<'a>(&self, nodes: &[&'a AccessibilityNode]) -> Option<&'a AccessibilityNode> {
        let mut matches = nodes
            .iter()
            .copied()
            .filter(|node| same_label(label(node), &self.label));
        let node = matches.next()?;
        (matches.next().is_none()
            && editable(node)
            && label(node) == self.label
            && node.identity.native_id == self.id)
            .then_some(node)
    }
}

fn label(node: &AccessibilityNode) -> &str {
    [
        &node.identity.name,
        &node.identity.description,
        &node.presentation.hint,
    ]
    .into_iter()
    .flatten()
    .map(|text| text.trim())
    .find(|text| !text.is_empty())
    .unwrap_or("Body")
}

fn collect<'a>(node: &'a AccessibilityNode, found: &mut Vec<&'a AccessibilityNode>) -> bool {
    if node.role == "textfield" {
        found.push(node);
    }
    !node.subtree_truncated && node.children.iter().all(|child| collect(child, found))
}

fn editable(node: &AccessibilityNode) -> bool {
    node.ref_id.is_some()
        && !node.identity.native_id_is_positional
        && !label(node).chars().any(char::is_control)
        && !node.presentation.states.iter().any(|s| {
            matches!(
                s.as_str(),
                "secure" | "readonly" | "disabled" | "hidden" | "offscreen" | "busy"
            )
        })
        && node
            .presentation
            .available_actions
            .iter()
            .any(|s| s == "SetValue")
}

pub fn inputs(tree: &AccessibilityNode) -> Vec<Input> {
    let mut found = Vec::new();
    if !collect(tree, &mut found) {
        return Vec::new();
    }
    let mut counts = HashMap::new();
    for node in &found {
        *counts.entry(label_key(label(node))).or_insert(0) += 1;
    }
    found
        .into_iter()
        .filter(|node| {
            editable(node)
                && node.identity.value.as_ref().is_none_or(String::is_empty)
                && counts[&label_key(label(node))] == 1
        })
        .map(|node| Input {
            label: label(node).into(),
            id: node.identity.native_id.clone(),
        })
        .collect()
}

fn observe(
    desktop: &Platform,
    app: Option<&str>,
    window: Option<&Window>,
) -> Result<snapshot::SnapshotResult> {
    let options = TreeOptions {
        include_bounds: true,
        interactive_only: true,
        max_depth: 40,
        ..TreeOptions::default()
    };
    let result = snapshot::build(
        desktop,
        &options,
        app,
        window.map(|w| w.0.id.as_str()),
        Deadline::after(SNAPSHOT_MS)?,
    )?;
    if !result.complete
        || window.is_some_and(|w| !result.owner.window().is_some_and(|read| w.matches(read)))
    {
        return Err("The selected window changed or could not be read completely".into());
    }
    Ok(result)
}

struct Found {
    slot: Slot,
    entry: RefEntry,
    bounds: Option<Rect>,
}

pub struct Accessibility {
    desktop: Platform,
    app: Option<String>,
    selected: Option<(Window, Input)>,
    found: Vec<Found>,
}

impl Accessibility {
    pub fn of(app: Option<&str>) -> Self {
        Self {
            desktop: Platform::new(),
            app: app.map(str::to_owned),
            selected: None,
            found: Vec::new(),
        }
    }

    pub fn selected(window: Window, input: Input) -> Self {
        Self {
            selected: Some((window, input)),
            ..Self::of(None)
        }
    }

    fn read(&mut self) -> Result<()> {
        self.found.clear();
        let result = observe(
            &self.desktop,
            self.app.as_deref(),
            self.selected.as_ref().map(|(w, _)| w),
        )?;
        let mut nodes = Vec::new();
        if !collect(&result.tree, &mut nodes) {
            return Err("Could not read the entire form".into());
        }
        if let Some((_, input)) = &self.selected {
            let node = input.resolve(&nodes).ok_or("The selected field changed")?;
            nodes.clear();
            nodes.push(node);
        }
        for node in nodes {
            let Some(entry) = node.ref_id.as_deref().and_then(|id| result.refmap.get(id)) else {
                continue;
            };
            let secure = node.presentation.states.iter().any(|s| s == "secure");
            let value = if secure {
                String::new()
            } else {
                let deadline = Deadline::after(READ_MS)?;
                let handle = resolve_saved_ref(&self.desktop, entry, deadline, None)?;
                let live = self.desktop.get_live_value(&handle, deadline)?;
                if self.selected.is_some() && live.is_none() {
                    return Err("Could not confirm the value of the field".into());
                }
                live.unwrap_or_default()
            };
            self.found.push(Found {
                slot: Slot {
                    label: label(node).into(),
                    value,
                    secure,
                },
                entry: entry.clone(),
                bounds: node.presentation.bounds,
            });
        }
        Ok(())
    }

    pub fn bounds(&mut self, change: &Change) -> Result<Vec<Option<Rect>>> {
        self.read()?;
        Ok(fields(change)
            .iter()
            .map(|field| {
                let mut matches = self
                    .found
                    .iter()
                    .filter(|entry| same_label(&entry.slot.label, &field.label));
                match (matches.next(), matches.next()) {
                    (Some(entry), None) => entry.bounds,
                    _ => None,
                }
            })
            .collect())
    }
}

impl Form for Accessibility {
    type Error = Box<dyn Error>;

    fn slots(&mut self) -> Result<Vec<Slot>> {
        self.read()?;
        Ok(self.found.iter().map(|entry| entry.slot.clone()).collect())
    }

    fn write(&mut self, label: &str, value: &str) -> Result<()> {
        let entry = self
            .found
            .iter()
            .find(|entry| entry.slot.label == label && !entry.slot.secure)
            .ok_or("The selected field is unavailable")?;
        let request = ActionRequest::headless(Action::SetValue(value.into()))
            .with_timeout_ms(Some(SNAPSHOT_MS));
        ref_action::execute_entry(&self.desktop, &entry.entry, request)?;
        Ok(())
    }
}
