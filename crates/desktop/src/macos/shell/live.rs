use super::{
    super::{
        Result, Settled,
        numbers::Numbers,
        offer::{adapter, bundle, preview},
        ui::{self, Card, Pick, Tone},
    },
    Watch,
};
use carry_agent::{
    Adapter, Change, OfferExit,
    live::{Coordinator, Declined, Desk, LiveConfig, Ready},
    table::Sheet,
    text::{Form, Slot},
};
use carry_desktop::native::Accessibility;
use carry_desktop::{
    preview::{CHANGED, UNREAD, items},
    shell::progress,
};
use carry_observation::live_source::{LiveSource, SourceStatus};
use objc2::MainThreadMarker;
use objc2_foundation::NSPoint;
use std::{
    env,
    error::Error,
    fs,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const CARD_WIDTH: f64 = 420.;

struct Native {
    root: PathBuf,
}

impl Desk for Native {
    type Error = Box<dyn Error>;

    fn frontmost(&mut self, app: &str) -> bool {
        bundle(app).is_some_and(|id| ui::frontmost(&id))
    }

    fn table(&mut self, app: &str, table: &str) -> Result<Vec<Vec<String>>> {
        if !app.eq_ignore_ascii_case("Numbers") {
            return Err(format!("Carry reads tables only in Numbers, not {app}").into());
        }
        Numbers::front().grid(table)
    }

    fn fields(&mut self, app: &str) -> Result<Vec<Slot>> {
        Accessibility::of(Some(app)).slots()
    }

    fn folder(&mut self, app: &str, folder: &str) -> Result<Vec<String>> {
        if !app.eq_ignore_ascii_case("Finder") {
            return Err(format!("Carry reads folders only in Finder, not {app}").into());
        }
        let relative = Path::new(folder);
        let mut walked = self.root.clone();
        for component in relative.components() {
            let Component::Normal(part) = component else {
                return Err(format!("{folder} is not a plain folder path").into());
            };
            walked.push(part);
            if !fs::symlink_metadata(&walked)?.is_dir() {
                return Err(format!("{folder} is not a folder").into());
            }
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(&walked)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        Ok(names)
    }
}

pub(super) struct Live {
    source: LiveSource,
    coordinator: Coordinator,
    desk: Native,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

pub(super) fn open(config: &str) -> Result<Live> {
    let config = LiveConfig::load(Path::new(config))?;
    for id in config.workflow_ids() {
        println!("Watching workflow {id}");
    }
    let (watch, coordinator) = config.into_parts();
    let root = env::var_os("CARRY_FILE_ROOT")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or("Set CARRY_FILE_ROOT to the folder that holds the workflow's files")?;
    Ok(Live {
        source: LiveSource::capture(watch, false)?,
        coordinator,
        desk: Native { root },
    })
}

impl Live {
    fn drain(&mut self) {
        while let Some(trigger) = self.source.try_recv() {
            let workflow = trigger.candidate.workflow_id.clone();
            if self.coordinator.observe(trigger) {
                println!("Trigger: {workflow}");
            }
        }
    }
}

fn title(changes: &[Change]) -> String {
    changes
        .iter()
        .map(|change| change.summary.as_str())
        .collect::<Vec<_>>()
        .join(" and ")
}

impl Watch for Live {
    type Due = Ready;

    fn due(&mut self) -> Result<Option<Ready>> {
        if let SourceStatus::Failed(reason) = self.source.status() {
            return Err(format!("Capture stopped: {reason}").into());
        }
        self.drain();
        Ok(self.coordinator.due(&mut self.desk, now_ms()))
    }

    fn rearm(&mut self) {
        self.source.resume();
        while self.source.try_recv().is_some() {}
        self.coordinator.interrupt();
    }

    fn pause(&mut self) {
        self.source.pause();
        self.coordinator.interrupt();
    }

    fn note(&self) -> Option<String> {
        progress(&self.source.progress(), self.coordinator.waiting())
    }

    async fn offer(&mut self, ready: Ready, mtm: MainThreadMarker) -> Result<Option<Settled>> {
        let decided = Coordinator::decide(ready, &mut self.desk, None).await;
        self.drain();
        let Some(offered) = self.coordinator.settle(decided, &mut self.desk, now_ms()) else {
            println!("Carry stays quiet");
            return Ok(None);
        };
        let app = bundle(offered.app());
        let rows = items(offered.changes(), |row| {
            ui::fits(row, CARD_WIDTH - 56., 12., mtm)
        });
        let (Some(app), Some(rows)) = (app, rows) else {
            println!("Carry stays quiet");
            offered.end(OfferExit::ContextChanged);
            return Ok(None);
        };
        let first = offered.changes()[0].clone();
        let mut panels = Vec::new();
        let mut anchor = ui::preview_anchor(mtm);
        if first.target.in_place()
            && let Ok(mut kind) = adapter(&first)
            && let Ok(areas) = kind.locate(&first)
        {
            if let Some(area) = areas.iter().flatten().next() {
                anchor = NSPoint::new(area.x + area.width / 2., area.y + area.height + 8.);
            }
            panels.extend(preview(&first, &areas, mtm));
        }
        for row in &rows {
            println!("Offer · {row}");
        }
        for change in offered.changes() {
            println!("Offer change: {}", serde_json::to_string(change)?);
        }
        println!("Offer shown: {} changes", offered.changes().len());
        let mut card = Card::preview(title(offered.changes()), rows, "", offered.runs());
        card.badge = "Tab ⇥";
        card.tone = Tone::Offer;
        card.lines.push("Esc dismiss".into());
        panels.push(ui::panel(anchor, &card, mtm));
        let summary = format!("{} · {}", first.app, first.summary);
        let (settled, trace) = match ui::hold_keys(&app, panels, false, false)? {
            Pick::Primary => {
                self.drain();
                let built = |change: &Change| {
                    adapter(change).map(|kind| kind as Box<dyn Adapter<Error = Box<dyn Error>>>)
                };
                let (result, trace) = self.coordinator.accept(offered, &mut self.desk, built);
                let receipt = match result {
                    Ok(done) => {
                        for (change, result) in done.changes.iter().zip(&done.applied) {
                            println!("{}: {} · {result:?}", change.app, change.summary);
                        }
                        Card::applied(&done.changes, &done.applied)
                    }
                    Err(Declined::Changed) => Card::receipt(CHANGED, false),
                    Err(Declined::Unread) => Card::receipt(UNREAD, false),
                };
                println!("{}", receipt.title);
                ui::show(anchor, &receipt, 3., mtm);
                (
                    Some(Settled {
                        offer: summary,
                        receipt,
                    }),
                    trace,
                )
            }
            Pick::Dismissed => {
                println!("Dismissed");
                (None, offered.end(OfferExit::Dismissed))
            }
            Pick::TimedOut => {
                println!("Timed out");
                (None, offered.end(OfferExit::TimedOut))
            }
            Pick::Interrupted | Pick::Alternative | Pick::All => {
                println!("Interrupted");
                (None, offered.end(OfferExit::ContextChanged))
            }
        };
        if let Err(error) = trace.export_if_configured().await {
            eprintln!("{error}");
        }
        Ok(settled)
    }
}
