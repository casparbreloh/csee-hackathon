use super::{
    Result, Settled,
    finder::Finder,
    numbers::Numbers,
    text::Accessibility,
    ui::{self, Area, Offer, Pick},
};
use carry_agent::{
    Adapter, Change, OfferExit, Plan, Proposal, Step, Target, Trace, receipt, text::Text,
};
use carry_desktop::{
    marker::{active_marker, last_marker},
    preview::{Targets, items},
    talk::form::FocusedField,
};
use objc2::MainThreadMarker;
use objc2_app_kit::NSWorkspace;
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
        self.apply_if(change, &mut || true)
    }

    fn apply_if(&mut self, change: &Change, current: &mut dyn FnMut() -> bool) -> Result<bool> {
        self.0
            .apply_if(change, current)
            .map_err(|e| e.to_string().into())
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

pub(super) fn for_field(change: &Change, field: &FocusedField) -> Result<Box<dyn Kind>> {
    if !field.matches(change) {
        return Err("The requested field changed".into());
    }
    let form = Accessibility::bound(&change.app, field.clone())?;
    Ok(Box::new(Fill(Text::new(form))))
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
                Ok(areas) if active_marker(&change.target, &areas).is_some() => return Ok(areas),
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

pub(super) fn shown(
    change: &Change,
    areas: &[Option<Area>],
    mtm: MainThreadMarker,
) -> Option<(Vec<ui::Ghost>, usize)> {
    let active = active_marker(&change.target, areas)?;
    let mut ghosts = Vec::with_capacity(areas.len());
    match &change.target {
        Target::Text { fields } => {
            for (area, field) in areas.iter().zip(fields) {
                let area = area.as_ref()?;
                let ghost = ui::text(area, field, mtm)?;
                println!(
                    "Showing ghost text for {} at x {:.0}, y {:.0}, {:.0} × {:.0}",
                    field.label, area.x, area.y, area.width, area.height
                );
                ghosts.push(ghost);
            }
        }
        Target::Cells { row, values, .. } => {
            for (area, cell) in areas.iter().zip(values) {
                let area = area.as_ref()?;
                let ghost = ui::cell(area, cell, mtm)?;
                println!(
                    "Showing ghost cell {row} · {}{} at x {:.0}, y {:.0}, {:.0} × {:.0}",
                    cell.column,
                    if cell.guessed { " (guessed)" } else { "" },
                    area.x,
                    area.y,
                    area.width,
                    area.height
                );
                ghosts.push(ghost);
            }
        }
        Target::File { name, from, to } => {
            let area = areas.first()?.as_ref()?;
            let ghost = ui::file(area, name, to, mtm)?;
            println!(
                "Showing file move {name} · {from} → {to} at x {:.0}, y {:.0}, {:.0} × {:.0}",
                area.x, area.y, area.width, area.height
            );
            ghosts.push(ghost);
        }
    }
    Some((ghosts, active))
}

pub(super) fn drawn(
    changes: &[Change],
    placed: &[Vec<Option<Area>>],
    mtm: MainThreadMarker,
) -> Option<Offer> {
    if changes.len() > 1 && placed.len() == 1 {
        return Offer::new(vec![ui::workflow(changes, mtm)?], 0, mtm);
    }
    if changes.len() != placed.len() {
        return None;
    }
    let mut layers = Vec::new();
    for (change, areas) in changes.iter().zip(placed) {
        layers.extend(shown(change, areas, mtm)?.0);
    }
    let active = last_marker(placed.iter().flatten().flatten().copied())?;
    Offer::new(layers, active, mtm)
}

pub(super) fn retained(
    mut targets: Targets<Box<dyn Kind>>,
) -> impl FnMut(&Change) -> Result<Box<dyn Adapter<Error = Box<dyn Error>>>> {
    move |change| Ok(targets.take(change)?)
}

pub(super) fn staged(
    change: &Change,
    areas: &[Option<Area>],
    mtm: MainThreadMarker,
) -> Option<Offer> {
    let (ghosts, active) = shown(change, areas, mtm)?;
    Offer::new(ghosts, active, mtm)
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
        Ok(active_marker(&change.target, &areas).map(|_| areas))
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
        let Some((mut ghosts, active)) = self::shown(change, &areas, mtm) else {
            return Ok(None);
        };
        let mut all = rows.len() > 1;
        for &row in rows.iter().filter(|&&row| row != shown) {
            let more = kinds[row].locate(&plan.changes[row]).unwrap_or_default();
            if let Some((extra, _)) = self::shown(&plan.changes[row], &more, mtm) {
                ghosts.extend(extra);
            } else {
                all = false;
            }
        }
        if rows.len() < plan.changes.len() {
            let Some(preview) = items(&plan.changes, |_| true) else {
                return Ok(None);
            };
            for item in preview {
                println!("Offer · {item}");
            }
        }
        let mut offer = Offer::new(ghosts, active, mtm).ok_or("Nothing to show")?;
        let (trace, approval) = Trace::scenario(&plan.changes);
        let pick = offer.hold(&app, all, mtm)?;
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
                offer.close();
                approval.end(OfferExit::Dismissed);
            }
            Pick::TimedOut => {
                println!("Timed out");
                offer.close();
                approval.end(OfferExit::TimedOut);
            }
            Pick::Interrupted | Pick::Talk => {
                println!("Interrupted");
                offer.close();
            }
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
                let receipt = receipt(&changes, &applied);
                println!("{}", receipt.title);
                offer.settle(receipt.verified, mtm);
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
