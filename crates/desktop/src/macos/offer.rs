use super::{
    Result, Settled,
    finder::Finder,
    numbers::Numbers,
    text::Accessibility,
    ui::{self, Area, Card, Pick},
};
use carry_agent::{Adapter, Change, OfferExit, Plan, Proposal, Step, Target, Trace, text::Text};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSPanel, NSWorkspace};
use objc2_foundation::NSPoint;
use std::{
    error::Error,
    thread,
    time::{Duration, Instant},
};

pub(super) trait Kind: Adapter<Error = Box<dyn Error>> {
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

impl Kind for Finder {
    fn locate(&mut self, change: &Change) -> Result<Vec<Option<Area>>> {
        self.place(change)
    }
}

impl Kind for Numbers {
    fn locate(&mut self, change: &Change) -> Result<Vec<Option<Area>>> {
        self.cells_at(change)
    }
}

pub(super) fn adapter(change: &Change) -> Result<Box<dyn Kind>> {
    match &change.target {
        Target::Text { .. } => Ok(Box::new(Fill(Text::new(Accessibility::of(Some(
            &change.app,
        ))?)))),
        Target::Cells { .. } if change.app.eq_ignore_ascii_case("Numbers") => {
            Ok(Box::new(Numbers::front()))
        }
        Target::File { .. } if change.app.eq_ignore_ascii_case("Finder") => {
            Ok(Box::new(Finder::bind(change)?))
        }
        _ => Err(format!("No adapter fills this kind of change in {}", change.app).into()),
    }
}

pub(super) fn bundle(app: &str) -> Option<String> {
    if let Some(id) = ui::front_bundle(app) {
        return Some(id);
    }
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

fn chip(plan: &Plan, shown: usize, rows: &[usize]) -> Vec<String> {
    let mut chip = plan
        .changes
        .get(shown)
        .filter(|change| !change.target.in_place())
        .map(|change| vec![change.summary.clone()])
        .unwrap_or_default();
    chip.push(match rows.len() {
        1 => "Tab accept · Esc dismiss".to_owned(),
        n => format!("Tab first row · ⌘↵ all {n} rows · Esc dismiss"),
    });
    chip.extend(
        plan.changes
            .iter()
            .enumerate()
            .filter(|(i, _)| !rows.contains(i))
            .map(|(_, other)| format!("+ also: {} in {}", other.summary, other.app)),
    );
    match plan.runs {
        0 => {}
        1 => chip.push("like 1 past run".into()),
        n => chip.push(format!("like {n} past runs")),
    }
    chip
}

pub(super) fn preview(
    change: &Change,
    areas: &[Option<Area>],
    mtm: MainThreadMarker,
) -> Vec<Retained<NSPanel>> {
    match &change.target {
        Target::Text { fields } => {
            let pairs = areas
                .iter()
                .zip(fields)
                .filter_map(|(area, field)| area.clone().map(|area| (area, field)))
                .collect::<Vec<_>>();
            for (area, field) in &pairs {
                println!(
                    "Showing ghost text for {} at x {:.0}, y {:.0}, {:.0} × {:.0}",
                    field.label, area.x, area.y, area.width, area.height
                );
            }
            ui::ghost_text(&pairs, mtm)
        }
        Target::Cells { row, values, .. } => {
            let pairs = areas
                .iter()
                .zip(values)
                .filter_map(|(area, cell)| area.clone().map(|area| (area, cell)))
                .collect::<Vec<_>>();
            for (area, cell) in &pairs {
                println!(
                    "Showing ghost cell {row} · {}{} at x {:.0}, y {:.0}, {:.0} × {:.0}",
                    cell.column,
                    if cell.guessed { " (guessed)" } else { "" },
                    area.x,
                    area.y,
                    area.width,
                    area.height
                );
            }
            ui::ghost_cells(&pairs, mtm)
        }
        Target::File { name, from, to } => {
            for area in areas.iter().flatten() {
                println!(
                    "Showing file move {name} · {from} → {to} at x {:.0}, y {:.0}, {:.0} × {:.0}",
                    area.x, area.y, area.width, area.height
                );
            }
            Vec::new()
        }
    }
}

pub(super) struct Staged {
    plan: Plan,
    kinds: Vec<Box<dyn Kind>>,
    shown: usize,
    rows: Vec<usize>,
    app: String,
}

pub(super) fn offered(proposal: Proposal) -> Result<Plan> {
    match proposal {
        Proposal::Offer(plan) => Ok(plan),
        _ => Err("The scenario does not offer anything".into()),
    }
}

impl Staged {
    pub(super) fn new(plan: Plan) -> Result<Self> {
        if plan.changes.is_empty() {
            return Err("The scenario offers no change".into());
        }
        let shown = plan
            .changes
            .iter()
            .position(|change| change.target.in_place())
            .unwrap_or(0);
        let kinds = plan
            .changes
            .iter()
            .map(adapter)
            .collect::<Result<Vec<_>>>()?;
        let change = &plan.changes[shown];
        let rows = plan
            .changes
            .iter()
            .enumerate()
            .filter(|(_, other)| {
                other.app == change.app
                    && std::mem::discriminant(&other.target)
                        == std::mem::discriminant(&change.target)
            })
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let app = bundle(&change.app).ok_or_else(|| format!("Open {} first", change.app))?;
        Ok(Self {
            plan,
            kinds,
            shown,
            rows,
            app,
        })
    }

    pub(super) fn ready(&mut self) -> Result<Option<Vec<Option<Area>>>> {
        if !ui::frontmost(&self.app) {
            return Ok(None);
        }
        let change = &self.plan.changes[self.shown];
        let kind = &mut *self.kinds[self.shown];
        if !kind.current(change)? {
            return Ok(None);
        }
        let areas = kind.locate(change)?;
        Ok(areas.iter().any(Option::is_some).then_some(areas))
    }

    pub(super) async fn present(
        self,
        areas: Vec<Option<Area>>,
        mtm: MainThreadMarker,
    ) -> Result<Option<Settled>> {
        let Self {
            plan,
            mut kinds,
            shown,
            rows,
            app,
        } = self;
        let change = &plan.changes[shown];
        let mut panels = preview(change, &areas, mtm);
        let mut everywhere = areas.clone();
        for &row in rows.iter().filter(|&&row| row != shown) {
            let more = kinds[row].locate(&plan.changes[row]).unwrap_or_default();
            panels.extend(preview(&plan.changes[row], &more, mtm));
            everywhere.extend(more);
        }
        let first = areas
            .into_iter()
            .flatten()
            .next()
            .ok_or("Nothing to show")?;
        let bottom = everywhere
            .iter()
            .flatten()
            .map(|area| area.y + area.height)
            .fold(first.y + first.height, f64::max);
        let top = Area {
            height: first.height.min(80.),
            ..first.clone()
        };
        let last = Area {
            y: bottom - first.height,
            ..first.clone()
        };
        panels.push(ui::note(&last, &chip(&plan, shown, &rows), mtm));
        let (trace, approval) = Trace::scenario(&plan.changes);
        let pick = ui::hold_keys(&app, panels, false, rows.len() > 1)?;
        let chosen = match pick {
            Pick::Primary => (0..plan.changes.len())
                .filter(|i| *i == shown || !rows.contains(i))
                .collect::<Vec<_>>(),
            Pick::All => (0..plan.changes.len()).collect(),
            _ => Vec::new(),
        };
        let mut settled = None;
        match pick {
            Pick::Dismissed => {
                println!("Dismissed");
                approval.end(OfferExit::Dismissed);
            }
            Pick::TimedOut => {
                println!("Timed out");
                approval.end(OfferExit::TimedOut);
            }
            Pick::Interrupted | Pick::Alternative => println!("Interrupted"),
            Pick::Primary | Pick::All => {
                let changes = chosen
                    .iter()
                    .map(|&i| plan.changes[i].clone())
                    .collect::<Vec<_>>();
                let mut steps: Vec<Step<'_, Box<dyn Error>>> = kinds
                    .iter_mut()
                    .enumerate()
                    .filter(|(i, _)| chosen.contains(i))
                    .zip(&changes)
                    .map(|((_, kind), change)| (change, &mut **kind as &mut dyn Adapter<Error = _>))
                    .collect();
                let applied = if matches!(pick, Pick::Primary) {
                    approval.accept_primary(&mut steps)
                } else {
                    approval.accept_changes(&mut steps)
                };
                for (change, result) in changes.iter().zip(&applied) {
                    println!("{}: {} · {result:?}", change.app, change.summary);
                }
                let receipt = Card::applied(&changes, &applied);
                println!("{}", receipt.title);
                let below = match change.target {
                    Target::Cells { .. } => bottom,
                    _ => top.y + top.height,
                };
                let anchor = NSPoint::new(top.x + top.width / 2., below + 6.);
                ui::show(anchor, &receipt, 3., mtm);
                settled = Some(Settled {
                    offer: format!("{} · {}", change.app, change.summary),
                    receipt,
                });
            }
        }
        if let Err(error) = trace.export_if_configured().await {
            eprintln!("{error}");
        }
        Ok(settled)
    }
}

pub(super) async fn run(proposal: Proposal, mtm: MainThreadMarker) -> Result<()> {
    let mut staged = Staged::new(offered(proposal)?)?;
    let change = &staged.plan.changes[staged.shown];
    let areas = placed(&mut *staged.kinds[staged.shown], change, &staged.app)?;
    staged.present(areas, mtm).await.map(drop)
}
