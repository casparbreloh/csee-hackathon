use super::{
    super::{
        Result, Settled,
        numbers::Numbers,
        offer::{adapter, bundle, locate, staged},
        ui::{self, Pick},
    },
    Watch, wake,
};
use carry_agent::{
    Adapter, Change, OfferExit, Receipt, Target,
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
use std::{
    env,
    error::Error,
    fs,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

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

fn declined(title: &str) -> Receipt {
    Receipt {
        title: title.into(),
        lines: Vec::new(),
        verified: false,
    }
}

fn placement(candidate: &Staged) -> Option<Vec<Option<ui::Area>>> {
    let first = &candidate.changes()[0];
    if matches!(first.target, Target::Cells { .. }) {
        if !first.app.eq_ignore_ascii_case("Numbers") {
            return None;
        }
        let mut numbers = Numbers::front();
        let grid = candidate.placement_grid(&mut numbers)?;
        return Some(numbers.areas(first, &grid).unwrap_or_default());
    }
    Some(locate(first).unwrap_or_default())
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

    async fn offer(&mut self, candidate: Staged, mtm: MainThreadMarker) -> Result<Option<Settled>> {
        let first = &candidate.changes()[0];
        let Some(app) = bundle(&first.app) else {
            println!("Carry stays quiet");
            return Ok(None);
        };
        let Some(areas) = wake::timed("locate", || placement(&candidate)) else {
            println!("Carry stays quiet");
            return Ok(None);
        };
        let Some(offered) = self
            .coordinator
            .present(candidate, &mut self.desk, |coordinator| {
                sync(&self.source, coordinator)
            })
        else {
            return Ok(None);
        };
        let first = &offered.changes()[0];
        let mut shown = staged(first, &areas, mtm);
        for row in items(offered.changes(), |_| true).unwrap_or_default() {
            println!("Offer · {row}");
        }
        for change in offered.changes() {
            println!("Offer change: {}", serde_json::to_string(change)?);
        }
        println!("Offer shown: {} changes", offered.changes().len());
        wake::mark("offer drawn");
        let summary = format!("{} · {}", first.app, first.summary);
        let pick = shown.hold_while(&app, false, mtm, || {
            self.coordinator
                .retirement(&offered, |coordinator| sync(&self.source, coordinator))
        })?;
        let (settled, trace) = match pick {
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
                        done.receipt()
                    }
                    Err(Declined::Changed) => declined(CHANGED),
                    Err(Declined::Unread) => declined(UNREAD),
                };
                println!("{}", receipt.title);
                shown.settle(receipt.verified, mtm);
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
                shown.close();
                (None, offered.end(OfferExit::Dismissed))
            }
            Pick::TimedOut => {
                println!("Timed out");
                shown.close();
                (None, offered.end(OfferExit::TimedOut))
            }
            Pick::Interrupted | Pick::All => {
                println!("Interrupted");
                shown.close();
                (None, offered.end(OfferExit::Superseded))
            }
        };
        if let Err(error) = trace.export_if_configured().await {
            eprintln!("{error}");
        }
        Ok(settled)
    }
}
