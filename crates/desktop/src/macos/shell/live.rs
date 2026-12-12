use super::{
    super::{
        Result, Settled,
        numbers::Numbers,
        offer::{adapter, bundle, preview},
        ui::{self, Card, Pick, Tone},
    },
    Watch, wake,
};
use carry_agent::{
    Adapter, Change, OfferExit,
    live::{Coordinator, Declined, Desk, LiveConfig, Staged},
    table::Sheet,
    text::{Form, Slot},
};
use carry_desktop::{
    native::Accessibility,
    preview::{CHANGED, UNREAD, items},
    shell::{Wake, progress},
};
use carry_observation::live_source::{LiveSource, SourceStatus};
use objc2::MainThreadMarker;
use objc2_foundation::NSPoint;
use std::{
    env,
    error::Error,
    fs,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CARD_WIDTH: f64 = 420.;
const SAFETY: Duration = Duration::from_secs(3);

struct Native {
    root: PathBuf,
    stage: &'static str,
}

impl Native {
    fn read<T>(&self, kind: &str, app: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let stage = self.stage;
        wake::timed(format_args!("{stage} read {kind} · {app}"), work)
    }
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
        self.read("table", app, || Numbers::front().grid(table))
    }

    fn fields(&mut self, app: &str) -> Result<Vec<Slot>> {
        self.read("fields", app, || Accessibility::of(Some(app)).slots())
    }

    fn folder(&mut self, app: &str, folder: &str) -> Result<Vec<String>> {
        let root = self.root.clone();
        self.read("folder", app, || listed(root, app, folder))
    }
}

fn listed(root: PathBuf, app: &str, folder: &str) -> Result<Vec<String>> {
    if !app.eq_ignore_ascii_case("Finder") {
        return Err(format!("Carry reads folders only in Finder, not {app}").into());
    }
    let relative = Path::new(folder);
    let mut walked = root;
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

pub(super) struct Live {
    source: LiveSource,
    coordinator: Coordinator,
    desk: Native,
    prepared: bool,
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
    let watch = watch.on_trigger(|| {
        wake::mark("trigger queued");
        wake::post(Wake::Trigger);
    });
    Ok(Live {
        source: LiveSource::capture(watch, false)?,
        coordinator,
        desk: Native { root, stage: "" },
        prepared: false,
    })
}

fn sync(source: &LiveSource, coordinator: &mut Coordinator) -> u64 {
    while let Some(trigger) = source.try_recv() {
        let workflow = trigger.candidate.workflow_id.clone();
        let began = Instant::now();
        let kept = coordinator.observe(trigger);
        wake::took("observe", began.elapsed());
        if kept {
            println!("Trigger: {workflow}");
        }
    }
    now_ms()
}

fn title(changes: &[Change]) -> String {
    changes
        .iter()
        .map(|change| change.summary.as_str())
        .collect::<Vec<_>>()
        .join(" and ")
}

impl Watch for Live {
    type Due = Staged;

    fn every(&self) -> Duration {
        SAFETY
    }

    async fn due(&mut self) -> Result<Option<Staged>> {
        if let SourceStatus::Failed(reason) = self.source.status() {
            return Err(format!("Capture stopped: {reason}").into());
        }
        let now = sync(&self.source, &mut self.coordinator);
        self.desk.stage = "due";
        let began = Instant::now();
        let Some(ready) = self.coordinator.due(&mut self.desk, now) else {
            return Ok(None);
        };
        wake::took("due", began.elapsed());
        let began = Instant::now();
        let decided = Coordinator::decide(ready, None).await;
        wake::took("decide", began.elapsed());
        self.desk.stage = "fresh";
        let staged = wake::timed("settle", || {
            self.coordinator
                .settle(decided, &mut self.desk, |coordinator| {
                    sync(&self.source, coordinator)
                })
        });
        if staged.is_none() {
            if self.coordinator.prepared() {
                if !self.prepared {
                    wake::mark("prepared · waits for its app");
                }
            } else {
                println!("Carry stays quiet");
            }
        }
        self.prepared = self.coordinator.prepared();
        Ok(staged)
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

    async fn offer(&mut self, staged: Staged, mtm: MainThreadMarker) -> Result<Option<Settled>> {
        let first = &staged.changes()[0];
        let app = bundle(&first.app);
        let rows = items(staged.changes(), |row| {
            ui::fits(row, CARD_WIDTH - 56., 12., mtm)
        });
        let (Some(app), Some(rows)) = (app, rows) else {
            println!("Carry stays quiet");
            return Ok(None);
        };
        let mut anchor = ui::preview_anchor(mtm);
        let areas = if first.target.in_place()
            && let Ok(mut kind) = adapter(first)
        {
            wake::timed("locate", || kind.locate(first)).ok()
        } else {
            None
        };
        let Some(offered) = self
            .coordinator
            .present(staged, &mut self.desk, |coordinator| {
                sync(&self.source, coordinator)
            })
        else {
            return Ok(None);
        };
        let first = &offered.changes()[0];
        let mut panels = Vec::new();
        if let Some(areas) = areas {
            if let Some(area) = areas.iter().flatten().next() {
                anchor = NSPoint::new(area.x + area.width / 2., area.y + area.height + 8.);
            }
            panels.extend(preview(first, &areas, mtm));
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
        wake::mark("offer drawn");
        let summary = format!("{} · {}", first.app, first.summary);
        let (settled, trace) = match ui::hold_keys(&app, panels, false, false)? {
            Pick::Primary => {
                self.desk.stage = "tab";
                let built = |change: &Change| {
                    adapter(change).map(|kind| kind as Box<dyn Adapter<Error = Box<dyn Error>>>)
                };
                let (result, trace) = self.coordinator.accept(
                    offered,
                    &mut self.desk,
                    |coordinator| sync(&self.source, coordinator),
                    built,
                );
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
                (None, offered.end(OfferExit::Superseded))
            }
        };
        if let Err(error) = trace.export_if_configured().await {
            eprintln!("{error}");
        }
        Ok(settled)
    }
}
