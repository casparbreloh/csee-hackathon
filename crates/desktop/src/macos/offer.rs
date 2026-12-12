use super::{
    Result,
    text::Accessibility,
    ui::{self, Area, Card, Pick},
};
use carry_agent::{
    Adapter, Change, Plan, Proposal, Step, Target, Trace,
    text::{Text, fields},
};
use objc2::MainThreadMarker;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSPoint;
use std::{
    error::Error,
    thread,
    time::{Duration, Instant},
};

trait Kind: Adapter<Error = Box<dyn Error>> {
    fn locate(&mut self, change: &Change) -> Result<Vec<Option<Area>>>;
}

struct Fill(Text<Accessibility>);

impl Adapter for Fill {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool> {
        self.0.current(change).map_err(|e| e.to_string().into())
    }

    fn apply(&mut self, change: &Change) -> Result<bool> {
        self.0.apply(change).map_err(|e| e.to_string().into())
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        self.0.holds(change).map_err(|e| e.to_string().into())
    }
}

impl Kind for Fill {
    fn locate(&mut self, change: &Change) -> Result<Vec<Option<Area>>> {
        self.0.form().locate(change)
    }
}

fn adapter(change: &Change) -> Result<Box<dyn Kind>> {
    match &change.target {
        Target::Text { .. } => Ok(Box::new(Fill(Text::new(Accessibility::of(Some(
            &change.app,
        ))?)))),
        _ => Err(format!("No adapter fills this kind of change in {}", change.app).into()),
    }
}

fn bundle(app: &str) -> Option<String> {
    let running = NSWorkspace::sharedWorkspace().runningApplications();
    (0..running.count())
        .map(|i| running.objectAtIndex(i))
        .find(|running| {
            running
                .localizedName()
                .is_some_and(|name| name.to_string() == app)
                || running
                    .bundleIdentifier()
                    .is_some_and(|id| id.to_string() == app)
        })
        .and_then(|running| running.bundleIdentifier())
        .map(|id| id.to_string())
}

fn placed(kind: &mut dyn Kind, change: &Change, app: &str) -> Result<Vec<Option<Area>>> {
    println!("Focus {} to see the offer", change.app);
    let start = Instant::now();
    let mut skipped = None;
    loop {
        if ui::frontmost(app) {
            match kind.locate(change) {
                Ok(areas) if areas.iter().any(Option::is_some) => return Ok(areas),
                Ok(_) => {}
                Err(error) => {
                    let reason = error.to_string();
                    if skipped.as_ref() != Some(&reason) {
                        println!("Skipping {}: {reason}", change.app);
                        skipped = Some(reason);
                    }
                }
            }
        }
        if start.elapsed() >= Duration::from_secs(30) {
            return Err(format!("Could not place the offer in {}", change.app).into());
        }
        thread::sleep(Duration::from_millis(300));
    }
}

fn chip(plan: &Plan, shown: usize) -> Vec<String> {
    let mut chip = vec!["Tab accept · Esc dismiss".to_owned()];
    chip.extend(
        plan.changes
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != shown)
            .map(|(_, other)| format!("+ also: {} in {}", other.summary, other.app)),
    );
    match plan.runs {
        0 => {}
        1 => chip.push("like 1 past run".into()),
        n => chip.push(format!("like {n} past runs")),
    }
    chip
}

pub(super) async fn run(proposal: Proposal, mtm: MainThreadMarker) -> Result<()> {
    let Proposal::Offer(plan) = proposal else {
        return Err("The scenario does not offer anything".into());
    };
    let shown = plan
        .changes
        .iter()
        .position(|change| change.target.in_place())
        .ok_or("The scenario has no change to show in place")?;
    let mut kinds = plan
        .changes
        .iter()
        .map(adapter)
        .collect::<Result<Vec<_>>>()?;
    let change = &plan.changes[shown];
    let app = bundle(&change.app).ok_or_else(|| format!("Open {} first", change.app))?;
    let areas = placed(&mut *kinds[shown], change, &app)?;
    let mut panels = Vec::new();
    if let Target::Text { .. } = &change.target {
        let pairs = areas
            .iter()
            .zip(fields(change))
            .filter_map(|(area, field)| area.as_ref().map(|area| (area.clone(), field)))
            .collect::<Vec<_>>();
        for (area, field) in &pairs {
            println!(
                "Showing ghost text for {} at x {:.0}, y {:.0}, {:.0} × {:.0}",
                field.label, area.x, area.y, area.width, area.height
            );
        }
        panels.extend(ui::ghost_text(&pairs, mtm));
    }
    let first = areas
        .into_iter()
        .flatten()
        .next()
        .ok_or("Nothing to show")?;
    let top = Area {
        height: first.height.min(80.),
        ..first.clone()
    };
    panels.push(ui::note(&first, &chip(&plan, shown), mtm));
    let mut trace = Trace::scenario();
    let pick = ui::hold(&app, panels, false)?;
    if pick != Some(Pick::Primary) {
        println!("Dismissed");
        trace.dismiss();
    } else {
        let mut steps: Vec<Step<'_, Box<dyn Error>>> = plan
            .changes
            .iter()
            .zip(kinds.iter_mut())
            .map(|(change, kind)| (change, &mut **kind as &mut dyn Adapter<Error = _>))
            .collect();
        let applied = trace.accept_changes(&mut steps);
        for (change, result) in plan.changes.iter().zip(&applied) {
            println!("{}: {result:?}", change.app);
        }
        let receipt = Card::applied(&plan.changes, &applied);
        println!("{}", receipt.title);
        let anchor = NSPoint::new(top.x + top.width / 2., top.y + top.height + 6.);
        ui::show(anchor, &receipt, 3., mtm);
    }
    if let Err(error) = trace.export_if_configured().await {
        eprintln!("{error}");
    }
    Ok(())
}
