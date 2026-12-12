mod ax;
pub(super) mod caret;

pub(super) use ax::Active;
pub(super) type Caret = caret::Snapshot<Active>;

use super::{Result, ui::Area};
use agent_desktop_core::{
    CommandContext, Rect, TreeOptions,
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
use carry_desktop::talk::form::{FocusedField, FormSnapshot};
use objc2::MainThreadMarker;
use std::{
    error::Error,
    thread,
    time::{Duration, Instant},
};

const SESSION: &str = "carry-text";
const SNAPSHOT_MS: u64 = 1_500;
const READ_MS: u64 = 800;
const SUBJECT: &str = "Re: Invoice INV-2041";
const BODY: &str = "Hi Dana,\n\nFollowing up on invoice INV-2041 for 1,240.00 EUR, due 3 December. Could you confirm when payment is scheduled?\n\nThanks,\nAlex";

pub(super) struct Accessibility {
    desktop: MacOSAdapter,
    context: CommandContext,
    app: Option<String>,
    form: FormSnapshot,
    expected: Option<FocusedField>,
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
            form: FormSnapshot::default(),
            expected: None,
        })
    }

    pub(super) fn bound(app: &str, expected: FocusedField) -> Result<Self> {
        Ok(Self {
            expected: Some(expected),
            ..Self::of(Some(app))?
        })
    }

    pub(super) fn read(&mut self) -> Result<&FormSnapshot> {
        self.form = FormSnapshot::default();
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
        let mut form = FormSnapshot::read(&result);
        if let Some(expected) = &self.expected {
            form.retain(expected).ok_or("The focused field changed")?;
        }
        for entry in form.fields.iter_mut().filter(|entry| !entry.slot.secure) {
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
        self.form = form;
        Ok(&self.form)
    }

    pub(super) fn locate(&mut self, change: &Change) -> Result<Vec<Option<Area>>> {
        let form = self.read()?;
        Ok(fields(change)
            .iter()
            .map(|field| {
                let mut matches = form
                    .fields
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
        Ok(self
            .read()?
            .fields
            .iter()
            .map(|entry| entry.slot.clone())
            .collect())
    }

    fn write(&mut self, label: &str, value: &str) -> Result<()> {
        let entry = self
            .form
            .fields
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
    super::offer::staged(&change, &areas, mtm)
        .ok_or("Couldn’t place ghost text in the focused window")?
        .linger(10.);
    Ok(())
}
