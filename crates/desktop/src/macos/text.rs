use super::{
    Result,
    ui::{self, Area},
};
use agent_desktop_core::{
    AccessibilityNode, CommandContext, Rect, TreeOptions,
    commands::{
        get::{self, GetArgs, GetProperty},
        set_value::{self, SetValueArgs},
    },
    snapshot::{self, SnapshotTarget},
};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{
    Change, Field, Target,
    text::{Form, Slot, fields, same_label},
};
use carry_desktop::draw::{Element, Spot};
use objc2::MainThreadMarker;
use std::{
    error::Error,
    thread,
    time::{Duration, Instant},
};

const SESSION: &str = "carry-text";
const UNLABELLED: &str = "Body";
const SNAPSHOT_MS: u64 = 1_500;
const READ_MS: u64 = 800;
const SUBJECT: &str = "Re: Invoice INV-2041";
const BODY: &str = "Hi Dana,\n\nFollowing up on invoice INV-2041 for 1,240.00 EUR, due 3 December. Could you confirm when payment is scheduled?\n\nThanks,\nAlex";

struct Found {
    slot: Slot,
    reference: String,
    bounds: Option<Rect>,
}

pub(super) struct Accessibility {
    desktop: MacOSAdapter,
    context: CommandContext,
    app: Option<String>,
    found: Vec<Found>,
}

fn label(node: &AccessibilityNode) -> String {
    [
        &node.identity.name,
        &node.identity.description,
        &node.presentation.hint,
    ]
    .into_iter()
    .flatten()
    .map(|text| text.trim())
    .find(|text| !text.is_empty())
    .unwrap_or(UNLABELLED)
    .to_owned()
}

fn collect(node: &AccessibilityNode, found: &mut Vec<Found>) {
    if node.role == "textfield"
        && let Some(reference) = &node.ref_id
    {
        found.push(Found {
            slot: Slot {
                label: label(node),
                value: node.identity.value.clone().unwrap_or_default(),
                secure: node.presentation.states.iter().any(|s| s == "secure"),
            },
            reference: reference.clone(),
            bounds: node.presentation.bounds,
        });
    }
    for child in &node.children {
        collect(child, found);
    }
}

fn file_name(node: &AccessibilityNode) -> Option<String> {
    if node.role == "textfield" || node.role == "statictext" {
        let name = node
            .identity
            .value
            .as_deref()
            .or(node.identity.name.as_deref())
            .map(str::trim)
            .filter(|name| !name.is_empty());
        if let Some(name) = name {
            return Some(name.to_owned());
        }
    }
    node.children.iter().find_map(file_name)
}

fn rows(node: &AccessibilityNode, spots: &mut Vec<Spot>) {
    if matches!(node.role.as_str(), "row" | "treeitem")
        && let Some(rect) = node.presentation.bounds.and_then(area)
        && let Some(name) = file_name(node)
    {
        spots.push(Spot {
            element: Element::File { name },
            rect: rect.rect(),
        });
        return;
    }
    for child in &node.children {
        rows(child, spots);
    }
}

fn area(rect: Rect) -> Option<Area> {
    (rect.width > 0. && rect.height > 0.).then_some(Area {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    })
}

impl Accessibility {
    pub(super) fn focused() -> Result<Self> {
        Self::of(None)
    }

    pub(super) fn of(app: Option<&str>) -> Result<Self> {
        Ok(Self {
            desktop: MacOSAdapter::new(),
            context: CommandContext::new(Some(SESSION.into()), None, false)?,
            app: app.map(str::to_owned),
            found: Vec::new(),
        })
    }

    fn read(&mut self) -> Result<()> {
        self.found.clear();
        let options = TreeOptions {
            include_bounds: true,
            interactive_only: true,
            max_depth: 40,
            ..TreeOptions::default()
        };
        let target = SnapshotTarget {
            app_name: self.app.as_deref(),
            window_id: None,
        };
        let result = snapshot::run_with_context(
            &self.desktop,
            &options,
            &target,
            &self.context,
            SNAPSHOT_MS,
        )?;
        let mut found = Vec::new();
        collect(&result.tree, &mut found);
        for entry in found.iter_mut().filter(|entry| !entry.slot.secure) {
            let read = get::execute(
                GetArgs {
                    ref_id: entry.reference.clone(),
                    property: GetProperty::Value,
                    timeout_ms: Some(READ_MS),
                },
                &self.desktop,
                &self.context,
            )?;
            entry.slot.value = read["value"].as_str().unwrap_or_default().to_owned();
        }
        self.found = found;
        Ok(())
    }

    pub(super) fn spots(&mut self) -> Result<Vec<Spot>> {
        self.read()?;
        Ok(self
            .found
            .iter()
            .filter(|entry| !entry.slot.secure)
            .filter_map(|entry| {
                Some(Spot {
                    element: Element::Field {
                        label: entry.slot.label.clone(),
                    },
                    rect: entry.bounds.and_then(area)?.rect(),
                })
            })
            .collect())
    }

    pub(super) fn files(&mut self) -> Result<Vec<Spot>> {
        let options = TreeOptions {
            include_bounds: true,
            interactive_only: false,
            max_depth: 40,
            ..TreeOptions::default()
        };
        let target = SnapshotTarget {
            app_name: self.app.as_deref(),
            window_id: None,
        };
        let result = snapshot::run_with_context(
            &self.desktop,
            &options,
            &target,
            &self.context,
            SNAPSHOT_MS,
        )?;
        let mut spots = Vec::new();
        rows(&result.tree, &mut spots);
        Ok(spots)
    }

    pub(super) fn locate(&mut self, change: &Change) -> Result<Vec<Option<Area>>> {
        self.read()?;
        Ok(fields(change)
            .iter()
            .map(|field| {
                let mut matches = self
                    .found
                    .iter()
                    .filter(|entry| same_label(&entry.slot.label, &field.label));
                match (matches.next(), matches.next()) {
                    (Some(entry), None) => entry.bounds.and_then(area),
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
            .find(|entry| entry.slot.label == label)
            .ok_or_else(|| format!("{label} is no longer on screen"))?;
        if entry.slot.secure {
            return Err(format!("{label} is a secure field").into());
        }
        set_value::execute(
            SetValueArgs {
                ref_id: entry.reference.clone(),
                value: value.into(),
                timeout_ms: None,
            },
            &self.desktop,
            &self.context,
        )?;
        Ok(())
    }
}

fn draft(slots: &[Slot]) -> Option<Change> {
    let fields = slots
        .iter()
        .filter(|slot| !slot.secure && slot.value.trim().is_empty())
        .take(3)
        .map(|slot| Field {
            label: slot.label.clone(),
            value: if same_label(&slot.label, "Subject") {
                SUBJECT.into()
            } else {
                BODY.into()
            },
            before: Some(String::new()),
            guessed: !same_label(&slot.label, "Subject"),
        })
        .collect::<Vec<_>>();
    (!fields.is_empty()).then(|| Change {
        app: "Mail".into(),
        summary: "Draft the INV-2041 follow-up".into(),
        target: Target::Text { fields },
    })
}

pub(super) fn probe(mtm: MainThreadMarker) -> Result<()> {
    println!("Focus a window with empty text fields, such as a TextEdit document");
    let mut surface = Accessibility::focused()?;
    let start = Instant::now();
    let mut skipped = None;
    let change = loop {
        match surface.slots() {
            Ok(slots) => {
                if let Some(change) = draft(&slots) {
                    break change;
                }
            }
            Err(error) => {
                let reason = error.to_string();
                if skipped.as_ref() != Some(&reason) {
                    println!("Skipping the focused window: {reason}");
                    skipped = Some(reason);
                }
            }
        }
        if start.elapsed() >= Duration::from_secs(30) {
            return Err("No empty text field in the focused window. Check Accessibility.".into());
        }
        thread::sleep(Duration::from_millis(500));
    };
    let areas = surface.locate(&change)?;
    let (ghosts, stops) = super::offer::shown(&change, &areas, mtm);
    ui::Offer::new(ghosts, stops, mtm)
        .ok_or("Couldn’t place ghost text in the focused window")?
        .linger(10.);
    Ok(())
}
