use super::{
    Result,
    ui::{self, Area},
};
use agent_desktop_core::Rect;
use carry_agent::{
    Change, Field, Target,
    text::{Form, Slot, fields, same_label},
};
use carry_desktop::native;
use objc2::MainThreadMarker;
use std::{
    error::Error,
    thread,
    time::{Duration, Instant},
};

const SUBJECT: &str = "Re: Invoice INV-2041";
const BODY: &str = "Hi Dana,\n\nFollowing up on invoice INV-2041 for 1,240.00 EUR, due 3 December. Could you confirm when payment is scheduled?\n\nThanks,\nAlex";

fn area(rect: Rect) -> Option<Area> {
    (rect.width > 0. && rect.height > 0.).then_some(Area {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    })
}

pub(super) struct Accessibility(native::Accessibility);

impl Accessibility {
    pub(super) fn of(app: Option<&str>) -> Result<Self> {
        Ok(Self(native::Accessibility::of(app)))
    }

    pub(super) fn locate(&mut self, change: &Change) -> Result<Vec<Option<Area>>> {
        Ok(self
            .0
            .bounds(change)?
            .into_iter()
            .map(|rect| rect.and_then(area))
            .collect())
    }
}

impl Form for Accessibility {
    type Error = Box<dyn Error>;
    fn slots(&mut self) -> Result<Vec<Slot>> {
        self.0.slots()
    }

    fn write(&mut self, label: &str, value: &str) -> Result<()> {
        self.0.write(label, value)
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
    let mut surface = Accessibility::of(None)?;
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
    let shown = surface
        .locate(&change)?
        .into_iter()
        .zip(fields(&change))
        .filter_map(|(area, field)| area.map(|area| (area, field)))
        .collect::<Vec<_>>();
    for (area, field) in &shown {
        println!(
            "Ghost text for {} at x {:.0}, y {:.0}, {:.0} × {:.0}",
            field.label, area.x, area.y, area.width, area.height
        );
    }
    ui::linger(ui::ghost_text(&shown, mtm), 10.);
    Ok(())
}
