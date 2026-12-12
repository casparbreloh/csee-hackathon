use super::{
    super::{
        Result, Settled,
        numbers::Numbers,
        offer::{adapter, bundle, locate, shown as ghosts, staged},
        text::Accessibility,
        ui::{self, Area, Offer, Pick},
    },
    Watch,
    talk::Talking,
    trace::{Field, Input, Read, TraceHost},
    wake,
};
use carry_agent::{
    Adapter, Change, OfferExit, Receipt, Target,
    live::{Coordinator, Declined, Desk, LiveConfig, Noticed, Staged},
    table::Sheet,
    text::{Form, Slot},
};
use carry_desktop::{
    locate::Locator,
    preview::{CHANGED, UNREAD, items},
    shell::{Wake, progress},
};
use carry_observation::{
    changes::{ChangeConfig, Edit, Presence},
    live_source::{LiveSource, SourceStatus},
};
use carry_trace::{Presentation, replay_inputs::InputSink};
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
    inputs: Option<InputSink<Input>>,
    locator: Locator,
    board: Numbers,
}

fn read<T>(stage: &str, kind: &str, app: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
    wake::timed(format_args!("{stage} read {kind} · {app}"), work)
}

impl Native {
    fn rows(&mut self, changes: &[Change]) -> Option<Vec<Vec<Option<Area>>>> {
        self.locator
            .locate_all(&mut self.board, changes)
            .into_iter()
            .map(|placed| {
                Some(
                    placed
                        .ok()?
                        .into_iter()
                        .map(|rect| rect.map(Area::from))
                        .collect(),
                )
            })
            .collect()
    }

    fn record(&self, app: &str, read: impl FnOnce() -> Read) {
        if let Some(inputs) = &self.inputs {
            inputs.record(Input::Desk {
                at_ms: now_ms(),
                stage: self.stage,
                app: app.into(),
                read: read(),
            });
        }
    }

    fn grid(&mut self, app: &str, table: &str) -> Result<Vec<Vec<String>>> {
        if !app.eq_ignore_ascii_case("Numbers") {
            return Err(format!("Carry reads tables only in Numbers, not {app}").into());
        }
        let stage = self.stage;
        if stage == "tab" {
            return read(stage, "table", app, || Numbers::front().grid(table));
        }
        self.board = Numbers::front();
        let (locator, board) = (&mut self.locator, &mut self.board);
        if stage == "fresh" {
            return read(stage, "table", app, || locator.read(board, table));
        }
        let grid = read(stage, "table", app, || locator.prepare(board, table));
        Numbers::front().warm(table);
        grid
    }

    fn locate(&mut self, change: &Change) -> Option<Vec<Option<Area>>> {
        match &change.target {
            Target::Cells { .. } if change.app.eq_ignore_ascii_case("Numbers") => {
                let placed = self.locator.locate(&mut self.board, change).ok()?;
                Some(
                    placed
                        .into_iter()
                        .map(|rect| rect.map(Area::from))
                        .collect(),
                )
            }
            Target::Cells { .. } => None,
            _ => Some(locate(change).unwrap_or_default()),
        }
    }
}

impl Desk for Native {
    type Error = Box<dyn Error>;

    fn frontmost(&mut self, app: &str) -> bool {
        let result = ui::in_front(app);
        self.record(app, || Read::Frontmost { result });
        result
    }

    fn table(&mut self, app: &str, table: &str) -> Result<Vec<Vec<String>>> {
        let grid = self.grid(app, table);
        self.record(app, || Read::Table {
            name: table.into(),
            rows: grid.as_ref().ok().cloned(),
        });
        grid
    }

    fn fields(&mut self, app: &str) -> Result<Vec<Slot>> {
        let fields = read(self.stage, "fields", app, || {
            Accessibility::of(Some(app))?.slots()
        });
        self.record(app, || Read::Fields {
            slots: fields.as_ref().ok().map(|slots| {
                slots
                    .iter()
                    .map(|slot| Field {
                        label: slot.label.clone(),
                        value: (!slot.secure).then(|| slot.value.clone()),
                        secure: slot.secure,
                    })
                    .collect()
            }),
        });
        fields
    }

    fn folder(&mut self, app: &str, folder: &str) -> Result<Vec<String>> {
        let root = self.root.clone();
        let entries = read(self.stage, "folder", app, || listed(root, app, folder));
        self.record(app, || Read::Folder {
            name: folder.into(),
            entries: entries.as_ref().ok().cloned(),
        });
        entries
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
    trace: TraceHost,
    source: LiveSource,
    deferred: Vec<Presence>,
    coordinator: Coordinator,
    desk: Native,
    prepared: bool,
    talk: Talking,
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
    let learns = config.learns();
    let (watch, coordinator) = config.into_parts();
    let root = env::var_os("CARRY_FILE_ROOT")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or("Set CARRY_FILE_ROOT to the folder that holds the workflow's files")?;
    let watch = if learns {
        println!("Learning from repeated edits");
        watch.with_changes(ChangeConfig::new().with_file_root(&root))
    } else {
        watch
    };
    let collector = carry_trace::Collector::new(2048);
    let watch = watch.with_trace(collector.producer()).on_trigger(|| {
        wake::mark("trigger queued");
        wake::post(Wake::Trigger);
    });
    let (trace, inputs) = TraceHost::open(collector)?;
    let watch = match inputs.clone() {
        Some(inputs) => watch.on_observation(move |event| {
            inputs.record(Input::Observation {
                event: Box::new(event.clone()),
            })
        }),
        None => watch,
    };
    Ok(Live {
        trace,
        source: LiveSource::capture(watch, false)?,
        deferred: Vec::new(),
        coordinator,
        desk: Native {
            root,
            stage: "",
            inputs,
            locator: Locator::default(),
            board: Numbers::front(),
        },
        prepared: false,
        talk: Talking::open()?,
    })
}

fn triggers(source: &LiveSource, coordinator: &mut Coordinator) {
    while let Some(trigger) = source.try_recv() {
        let workflow = trigger.candidate.workflow_id.clone();
        let began = Instant::now();
        let kept = coordinator.observe(trigger);
        wake::took("observe", began.elapsed());
        if kept {
            println!("Trigger: {workflow}");
        }
    }
}

fn sync(source: &LiveSource, deferred: &mut Vec<Presence>, coordinator: &mut Coordinator) -> u64 {
    triggers(source, coordinator);
    while let Some(presence) = source.try_recv_presence() {
        coordinator.check_presence(&presence);
        deferred.push(presence);
    }
    now_ms()
}

fn kind(edit: &Edit) -> &'static str {
    match edit {
        Edit::Cell { .. } => "cells",
        Edit::Field { .. } => "text",
        Edit::FileMove { .. } => "file",
    }
}

impl Live {
    fn drain(&mut self) {
        triggers(&self.source, &mut self.coordinator);
        while let Some(change) = self.source.try_recv_change() {
            let (app, kind) = (&change.app.name, kind(&change.change));
            match self.coordinator.notice(&change) {
                Noticed::Recorded => println!(
                    "Learn: recorded {kind} edit in {app} · {} in history",
                    self.coordinator.history().len()
                ),
                Noticed::Own => {
                    println!("Learn: Carry's own {kind} write in {app} is not an example")
                }
                Noticed::Rejected => println!("Learn: skipped a {kind} edit in {app}"),
            }
        }
        for presence in self
            .deferred
            .drain(..)
            .chain(std::iter::from_fn(|| self.source.try_recv_presence()))
        {
            self.desk.stage = "arrive";
            let began = Instant::now();
            let landed = self.coordinator.arrive(&presence, &mut self.desk);
            wake::took("arrive", began.elapsed());
            if landed {
                println!("Learn: landed on a new item in {}", presence.app.name);
            }
        }
    }
}

fn declined(title: &str) -> Receipt {
    Receipt {
        title: title.into(),
        lines: Vec::new(),
        verified: false,
    }
}

impl Live {
    async fn settled(&mut self) -> Option<Option<Staged>> {
        self.desk.stage = "due";
        let began = Instant::now();
        let ready = self.coordinator.due(&mut self.desk, now_ms())?;
        wake::took("due", began.elapsed());
        let began = Instant::now();
        let model = self.talk.model().filter(|_| ready.explicit());
        let decided = match &self.desk.inputs {
            Some(inputs) => {
                Coordinator::decide_recording(ready, model, |checkpoint| {
                    inputs.record(Input::Decision {
                        checkpoint: Box::new(checkpoint),
                    });
                })
                .await
            }
            None => Coordinator::decide(ready, model).await,
        };
        wake::took("decide", began.elapsed());
        self.drain();
        self.desk.stage = "fresh";
        Some(wake::timed("settle", || {
            self.coordinator
                .settle(decided, &mut self.desk, |coordinator| {
                    sync(&self.source, &mut self.deferred, coordinator)
                })
        }))
    }

    fn placed(&mut self, candidate: &Staged) -> Option<Vec<Vec<Option<Area>>>> {
        let changes = candidate.changes();
        let rows = candidate.explicit()
            && changes.len() > 1
            && changes.iter().all(|change| {
                matches!(change.target, Target::Cells { .. })
                    && change.app.eq_ignore_ascii_case("Numbers")
            });
        if rows {
            return wake::timed("locate rows", || self.desk.rows(changes));
        }
        let first = &changes[0];
        Some(vec![wake::timed("locate", || self.desk.locate(first))?])
    }
}

fn drawn(changes: &[Change], placed: &[Vec<Option<Area>>], mtm: MainThreadMarker) -> Offer {
    if placed.len() == 1 {
        return staged(&changes[0], &placed[0], mtm);
    }
    let mut shown = Vec::new();
    let mut stops = Vec::new();
    for (change, areas) in changes.iter().zip(placed) {
        let (more, at) = ghosts(change, areas, mtm);
        shown.extend(more);
        if stops.is_empty() {
            stops.extend(at);
        }
    }
    Offer::new(shown, stops, mtm).unwrap_or_else(|| ui::anchored(mtm))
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
        self.drain();
        self.talk.ask(&mut self.coordinator)?;
        let Some(staged) = self.settled().await else {
            self.talk.quiet();
            return Ok(None);
        };
        if staged.is_none() {
            self.talk.quiet();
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
        self.deferred.clear();
        while self.source.try_recv().is_some() {}
        while self.source.try_recv_change().is_some() {}
        while self.source.try_recv_presence().is_some() {}
        self.coordinator.interrupt();
        self.source.resume();
    }

    fn pause(&mut self) {
        self.source.pause();
        self.deferred.clear();
        self.coordinator.interrupt();
        self.coordinator.forget();
    }

    fn shutdown(&mut self) -> Result<()> {
        self.source.stop();
        self.coordinator.interrupt();
        let healthy = matches!(
            self.source.status(),
            SourceStatus::Stopped | SourceStatus::Finished
        );
        self.trace.finish(healthy)
    }

    fn note(&self) -> Option<String> {
        progress(&self.source.progress(), self.coordinator.waiting())
    }

    async fn offer(
        &mut self,
        mut candidate: Staged,
        mtm: MainThreadMarker,
    ) -> Result<Option<Settled>> {
        let mut released = None;
        let (offered, shown, summary, pick) = 'offer: loop {
            let Some(app) = bundle(&candidate.changes()[0].app) else {
                println!("Carry stays quiet");
                self.talk.quiet();
                return Ok(None);
            };
            let Some(placed) = self.placed(&candidate) else {
                println!("Carry stays quiet");
                self.talk.quiet();
                return Ok(None);
            };
            let Some(offered) =
                self.coordinator
                    .present(candidate, &mut self.desk, |coordinator| {
                        sync(&self.source, &mut self.deferred, coordinator)
                    })
            else {
                self.talk.quiet();
                return Ok(None);
            };
            let first = offered.changes()[0].clone();
            let mut shown = drawn(offered.changes(), &placed, mtm);
            shown.talking();
            for row in items(offered.changes(), |_| true).unwrap_or_default() {
                println!("Offer · {row}");
            }
            for change in offered.changes() {
                println!("Offer change: {}", serde_json::to_string(change)?);
            }
            println!("Offer shown: {} changes", offered.changes().len());
            wake::mark("offer drawn");
            self.talk.drawn();
            if let Some(at) = released.take() {
                self.talk.mark(at);
            }
            let summary = format!("{} · {}", first.app, first.summary);
            loop {
                let pick = shown.hold_while(&app, false, mtm, || {
                    self.coordinator.retirement(&offered, |coordinator| {
                        sync(&self.source, &mut self.deferred, coordinator)
                    })
                })?;
                if pick != Pick::Talk {
                    break 'offer (offered, shown, summary, pick);
                }
                let Some(at) = self
                    .talk
                    .correct(&mut shown, &offered, &mut self.coordinator, mtm)
                else {
                    shown.ready(mtm);
                    continue;
                };
                let Some(Some(next)) = self.settled().await else {
                    println!("Carry stays quiet");
                    shown.ready(mtm);
                    continue;
                };
                println!("Corrected");
                shown.close();
                let trace = self.coordinator.end(offered, OfferExit::Dismissed);
                if let Err(error) = trace.export_if_configured().await {
                    eprintln!("{error}");
                }
                candidate = next;
                released = Some(at);
                continue 'offer;
            }
        };
        let (settled, trace) = match pick {
            Pick::Primary => {
                offered.presentation(Presentation::Tab);
                self.drain();
                self.desk.stage = "tab";
                let built = |change: &Change| {
                    adapter(change).map(|kind| kind as Box<dyn Adapter<Error = Box<dyn Error>>>)
                };
                let (result, trace) = self.coordinator.accept(
                    offered,
                    &mut self.desk,
                    |coordinator| sync(&self.source, &mut self.deferred, coordinator),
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
                offered.presentation(Presentation::Esc);
                println!("Dismissed");
                shown.close();
                (None, self.coordinator.end(offered, OfferExit::Dismissed))
            }
            Pick::TimedOut => {
                offered.presentation(Presentation::Expired);
                println!("Timed out");
                shown.close();
                (None, self.coordinator.end(offered, OfferExit::TimedOut))
            }
            Pick::Interrupted | Pick::All | Pick::Talk => {
                offered.presentation(Presentation::Interrupted);
                println!("Interrupted");
                shown.close();
                (None, self.coordinator.end(offered, OfferExit::Superseded))
            }
        };
        if let Err(error) = trace.export_if_configured().await {
            eprintln!("{error}");
        }
        Ok(settled)
    }
}
