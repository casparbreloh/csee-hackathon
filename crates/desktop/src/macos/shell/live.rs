use super::{
    super::{
        Result, Settled,
        background::vm_status,
        demonstrations,
        island::Shared,
        keyframes::WindowShots,
        numbers::Numbers,
        offer::{Kind, adapter, bundle, for_field, retained, shown as ghosts},
        text::Accessibility,
        ui::{self, Area, Offer, Pick, tick},
    },
    Watch,
    sight::Screen,
    talk::{Talking, describe},
    trace::{Field, Input, Read, TraceHost},
    wake,
};
use carry_agent::{
    Change, Matcher, OfferExit, OpenAI, Receipt,
    live::{Coordinator, Decided, Declined, Desk, LiveConfig, Noticed, Ready, Situation, Staged},
    memory::Memory,
    request::{Focus, Said, answers, commands, parse},
    table::Sheet,
    text::{Form, Slot},
};
use carry_desktop::{
    island::{Asked, Miss, Turn, answer, clarify, forgotten, recalls, remembered, remembers},
    locate::Locator,
    marker::last_marker,
    preview::{CHANGED, Placement, UNREAD, items},
    shell::{Answer, Answers, Wake, progress},
    sight::{Glance, SETTING, Sight},
    talk::{Key, form::FocusedField},
};
use carry_observation::{
    changes::{ChangeConfig, ChangeEvent, Edit, Presence},
    demonstrations::Recorder,
    live_source::{Captured, LiveSource, SourceStatus},
};
use carry_trace::{Presentation, replay_inputs::InputSink};
use objc2::MainThreadMarker;
use std::{
    env,
    error::Error,
    fs,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::runtime::{Builder, Runtime};

const SAFETY: Duration = Duration::from_secs(3);
const CORRECTION: Duration = Duration::from_secs(30);
const ANSWER: Duration = Duration::from_secs(20);
const UNREACHED: &str = "I couldn't reach the model";

static THINKING: OnceLock<Option<Runtime>> = OnceLock::new();

fn thinking() -> Option<&'static Runtime> {
    THINKING
        .get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("carry-think")
                .enable_all()
                .build()
                .inspect_err(|error| eprintln!("Talk: no background runtime: {error}"))
                .ok()
        })
        .as_ref()
}

async fn decide(
    ready: Ready,
    model: Option<&(OpenAI, String)>,
    inputs: Option<&InputSink<Input>>,
) -> Decided {
    let model = model.map(|(client, model)| Matcher::Description {
        client,
        model,
        identity: &[],
    });
    match inputs {
        Some(inputs) => {
            Coordinator::decide_recording(ready, model, |checkpoint| {
                inputs.record(Input::Decision {
                    checkpoint: Box::new(checkpoint),
                });
            })
            .await
        }
        None => Coordinator::decide(ready, model).await,
    }
}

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

    fn recount_table(
        &mut self,
        document: &str,
        table: &str,
        item: &str,
    ) -> Option<Vec<Vec<String>>> {
        let grid = read(self.stage, "recount table", "Numbers", || {
            Numbers::recount_grid(document, table, item)
        })
        .ok();
        let grid = grid.filter(|grid| {
            if self.stage != "fresh" {
                return true;
            }
            self.board = Numbers::in_document(document);
            self.locator
                .read(&mut self.board, table)
                .is_ok_and(|layout| layout == *grid)
        });
        self.record("Numbers", || Read::Table {
            name: table.into(),
            rows: grid.clone(),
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
        let entries = read(self.stage, "folder", app, || {
            listed(root, app, folder, false)
        });
        self.record(app, || Read::Folder {
            name: folder.into(),
            entries: entries.as_ref().ok().cloned(),
        });
        entries
    }

    fn folders(&mut self, app: &str, folder: &str) -> Result<Vec<String>> {
        let root = self.root.clone();
        read(self.stage, "folders", app, || {
            listed(root, app, folder, true)
        })
    }
}

fn memory_path() -> Option<PathBuf> {
    env::var_os("CARRY_MEMORY").map(PathBuf::from).or_else(|| {
        env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library/Application Support/Carry")
                .join("memory.json")
        })
    })
}

fn listed(root: PathBuf, app: &str, folder: &str, folders: bool) -> Result<Vec<String>> {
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
        let kind = entry.file_type()?;
        let wanted = if folders {
            kind.is_dir()
        } else {
            kind.is_file()
        };
        if wanted && !(folders && entry.file_name().to_string_lossy().starts_with('.')) {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(names)
}

pub(super) struct Live {
    trace: TraceHost,
    source: LiveSource,
    deferred: Vec<Captured<Presence>>,
    coordinator: Coordinator,
    desk: Native,
    prepared: bool,
    talk: Talking,
    front: Shared,
    asking: bool,
    question: Option<(String, Focus)>,
    voice_field: Option<FocusedField>,
    forgetting: bool,
    recorder: Option<Recorder<WindowShots>>,
    operating: Option<String>,
    learns: bool,
    sight: Sight,
    answers: Answers<Decided>,
}

fn said(turn: &Turn) -> Option<String> {
    Some(match turn {
        Turn::You(text) => format!("you: {text}"),
        Turn::Answer(lines) => format!("carry: {}", lines.join(" ")),
        Turn::Question { question, .. } => format!("carry asked: {question}"),
        Turn::Reply(text) => format!("carry: {text}"),
        Turn::Missed(miss) => format!("carry missed: {}", miss.word()),
        Turn::Done { line, .. } => format!("carry: {line}"),
        Turn::Pending => return None,
    })
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

pub(super) fn open(config: &str, front: Shared) -> Result<Live> {
    let config = LiveConfig::load(Path::new(config))?;
    for id in config.workflow_ids() {
        println!("Watching workflow {id}");
    }
    let learns = config.learns();
    let (watch, coordinator) = config.into_parts();
    let path = memory_path().ok_or("Set CARRY_MEMORY or HOME for Carry's memory")?;
    let memory = Memory::open(&path).map_err(|error| {
        format!(
            "Carry's memory at {} is unreadable: {error}",
            path.display()
        )
    })?;
    println!("Memory: {} rules", memory.rules().len());
    let coordinator = coordinator.with_memory(memory);
    let root = env::var_os("CARRY_FILE_ROOT")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or("Set CARRY_FILE_ROOT to the folder that holds the workflow's files")?;
    let changes = ChangeConfig::new().with_file_root(&root);
    let recorder = demonstrations::enabled()
        .then(|| demonstrations::recorder(changes.clone()))
        .transpose()?;
    if learns {
        println!("Learning from repeated edits");
    }
    let watch = if learns || recorder.is_some() {
        watch.with_changes(changes)
    } else {
        watch
    };
    let collector = carry_trace::Collector::new(2048);
    let coordinator = coordinator.with_trace(collector.producer());
    let watch = watch.with_trace(collector.producer()).on_trigger(|| {
        wake::mark("trigger queued");
        wake::post(Wake::Trigger);
    });
    let (trace, inputs) = TraceHost::open(collector)?;
    let observations = trace.observations().cloned();
    let input_sink = inputs.clone();
    let watch = if observations.is_some() || input_sink.is_some() {
        watch.on_observation(move |event| {
            if let Some(inspector) = &observations {
                inspector.publish_captured(event);
            }
            if let Some(inputs) = &input_sink {
                inputs.record(Input::Observation {
                    event: Box::new(event.clone()),
                });
            }
        })
    } else {
        watch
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
        talk: Talking::open(front.clone())?,
        front,
        asking: false,
        question: None,
        voice_field: None,
        forgetting: false,
        recorder,
        operating: None,
        learns,
        sight: Sight::new(env::var(SETTING).ok().as_deref()),
        answers: Answers::default(),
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

fn sync(
    source: &LiveSource,
    deferred: &mut Vec<Captured<Presence>>,
    coordinator: &mut Coordinator,
) -> u64 {
    triggers(source, coordinator);
    while let Some(presence) = source.try_recv_captured_presence() {
        coordinator.check_presence(&presence.value);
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
        let mut own: Vec<ChangeEvent> = Vec::new();
        let mut seen: Vec<Presence> = Vec::new();
        while let Some(change) = self.source.try_recv_captured_change() {
            let (app, kind) = (&change.value.app.name, kind(&change.value.change));
            let noticed = self.coordinator.notice_captured(&change);
            if self.recorder.is_some() && !matches!(noticed, Noticed::Own) {
                own.push(change.value.clone());
            }
            match noticed {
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
        for presence in self.deferred.drain(..).chain(std::iter::from_fn(|| {
            self.source.try_recv_captured_presence()
        })) {
            if self.recorder.is_some() {
                seen.push(presence.value.clone());
            }
            self.desk.stage = "arrive";
            let began = Instant::now();
            let landed = self.coordinator.arrive_captured(&presence, &mut self.desk);
            wake::took("arrive", began.elapsed());
            if landed {
                println!("Learn: landed on a new item in {}", presence.value.app.name);
            }
        }
        if let Some(recorder) = &mut self.recorder
            && (!own.is_empty() || !seen.is_empty())
        {
            demonstrations::note(recorder, &own, &seen);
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
        let decided = match self.arrived() {
            Some(decided) => decided,
            None => {
                self.desk.stage = "due";
                let began = Instant::now();
                let ready = self.coordinator.due(&mut self.desk, now_ms())?;
                wake::took("due", began.elapsed());
                if ready.explicit()
                    && let Some(runtime) = thinking()
                {
                    self.think(ready, runtime);
                    return None;
                }
                let began = Instant::now();
                let decided = decide(ready, None, self.desk.inputs.as_ref()).await;
                wake::took("decide", began.elapsed());
                decided
            }
        };
        Some(self.settle(decided))
    }

    fn think(&mut self, ready: Ready, runtime: &'static Runtime) {
        let model = self.talk.client();
        let inputs = self.desk.inputs.clone();
        let began = Instant::now();
        wake::mark("decide · in the background");
        self.answers.ask(
            move || {
                let decided = runtime.block_on(async {
                    tokio::time::timeout(ANSWER, decide(ready, model.as_ref(), inputs.as_ref()))
                        .await
                });
                wake::took("decide", began.elapsed());
                decided.map_err(|_| format!("timed out after {} s", ANSWER.as_secs()))
            },
            || wake::post(Wake::Talk),
        );
    }

    fn arrived(&mut self) -> Option<Decided> {
        loop {
            match self.answers.take()? {
                Answer::Current(decided) => {
                    println!("Talk: answer arrived");
                    return Some(decided);
                }
                Answer::Failed(kind) => {
                    println!("Talk: answer failed · {kind}");
                    if let Some(mtm) = MainThreadMarker::new() {
                        self.talk.miss(Miss::Failed(UNREACHED.into()), mtm);
                    }
                }
                Answer::Stale => println!("Talk: dropped a stale answer"),
            }
        }
    }

    fn settle(&mut self, decided: Decided) -> Option<Staged> {
        self.drain();
        self.desk.stage = "fresh";
        wake::timed("settle", || {
            self.coordinator
                .settle(decided, &mut self.desk, |coordinator| {
                    sync(&self.source, &mut self.deferred, coordinator)
                })
        })
    }

    async fn corrected(&mut self) -> Option<Option<Staged>> {
        let began = Instant::now();
        let mut settled = self.settled().await;
        while settled.is_none() && self.answers.waiting() {
            if began.elapsed() >= CORRECTION {
                println!("Talk: the correction took too long");
                self.answers.forget();
                break;
            }
            tick(0.02);
            settled = self.arrived().map(|decided| self.settle(decided));
        }
        settled
    }

    fn placed(
        &mut self,
        candidate: &Staged,
        field: Option<&FocusedField>,
    ) -> Option<Placement<Box<dyn Kind>, Area>> {
        wake::timed("locate", || {
            let mut verified = field.is_none();
            let placement = Placement::live(
                candidate.changes(),
                candidate.explicit(),
                bundle,
                |change| match (field, candidate.recount_document()) {
                    (Some(field), _) => for_field(change, field),
                    (None, Some(document)) => {
                        Ok(Box::new(Numbers::in_document(document)) as Box<dyn Kind>)
                    }
                    (None, None) => adapter(change),
                },
                |target, change| {
                    let areas = target.locate(change)?;
                    verified = true;
                    Ok(areas)
                },
                &mut self.desk.locator,
                &mut self.desk.board,
            )?;
            verified.then_some(placement)
        })
    }
}

impl Live {
    fn hand_over(&mut self, goal: String, mtm: MainThreadMarker) {
        println!("Talk: operate · {} characters", goal.chars().count());
        self.operating = Some(goal);
        let mut front = self.front.borrow_mut();
        front.island.working(0, "Starting in the background");
        front.show(mtm);
    }

    fn rules(&self) -> Vec<String> {
        self.coordinator
            .memory()
            .rules()
            .iter()
            .map(|kept| kept.rule.describe())
            .collect()
    }

    fn list(&mut self, mtm: MainThreadMarker) {
        let (question, options) = remembers(&self.rules());
        println!(
            "Memory: list · {} rules",
            self.coordinator.memory().rules().len()
        );
        let mut front = self.front.borrow_mut();
        if options.is_empty() {
            front.island.settled(&question, true, now_ms());
        } else {
            front.island.ask(&question, options);
            self.forgetting = true;
        }
        front.show(mtm);
    }

    fn saved(&mut self) {
        if let Some(error) = self.coordinator.memory_mut().take_error() {
            eprintln!("Memory: not saved: {error}");
        }
    }

    fn glance(&mut self, text: &str) -> Glance {
        tick(0.02);
        let started = Instant::now();
        let glance = self
            .sight
            .glance(text, self.talk.model().is_some(), &mut Screen::new());
        if let Some(image) = &glance.image {
            println!(
                "Chat: front window {} KB in {} ms",
                image.len() / 1024,
                started.elapsed().as_millis()
            );
        }
        glance
    }

    fn situate(&mut self, screen: String) {
        let (active, chat) = {
            let front = self.front.borrow();
            (
                front.island.active(),
                front.island.history().turns().filter_map(said).collect(),
            )
        };
        self.coordinator.situate(Situation {
            model: self.talk.model_name().to_owned(),
            learning: self.learns,
            vm: vm_status().to_owned(),
            active,
            chat,
            screen,
        });
    }

    fn submit(&mut self, text: &str, initial: Option<FocusedField>, mtm: MainThreadMarker) {
        let glance = if commands(text) || recalls(text) {
            Glance::default()
        } else {
            self.glance(text)
        };
        if !commands(text) {
            self.situate(glance.screen);
        }
        self.coordinator.see(glance.image, glance.hint);
        self.question = None;
        self.forgetting = false;
        if let Said::Operate { goal } = parse(text) {
            self.hand_over(goal, mtm);
            return;
        }
        if recalls(text) {
            self.list(mtm);
            return;
        }
        let said = parse(text);
        let refers_to_focus = said.refers_to_focus();
        let field = initial.filter(|_| refers_to_focus);
        let Some(focus) = talk_focus(field.as_ref()) else {
            if let Said::Reply { text: reply } = said {
                self.talk.quiet_reply(Some(reply), mtm);
                return;
            }
            if answers(text, self.talk.model().is_some()) {
                self.asking |= self.talk.question(&mut self.coordinator, text);
                return;
            }
            println!("Talk: nothing is selected");
            self.talk.miss(Miss::Unselected, mtm);
            return;
        };
        if refers_to_focus && matches!(focus, Focus::Form { field: None, .. }) {
            self.talk.miss(Miss::Unknown(text.to_owned()), mtm);
            return;
        }
        let grid = match &focus {
            Focus::Table {
                app,
                table,
                column: None,
                ..
            } if app.eq_ignore_ascii_case("Numbers") => {
                wake::timed("talk · columns", || Numbers::front().grid(table)).ok()
            }
            _ => None,
        };
        match clarify(focus, text, grid.as_deref()) {
            Asked::Ready(focus) => {
                if self.talk.request(&mut self.coordinator, text, focus, mtm) {
                    self.voice_field = field;
                    self.asking = true;
                }
            }
            Asked::Question {
                question,
                options,
                focus,
            } => {
                println!("Talk: ask about {}", describe(&focus));
                println!("Question: {question} · {}", options.join(" | "));
                let mut front = self.front.borrow_mut();
                front.island.ask(&question, options);
                front.show(mtm);
                self.question = Some((text.to_owned(), focus));
            }
        }
    }

    fn answered(&mut self, staged: &Staged, mtm: MainThreadMarker) {
        if !staged.explicit() {
            return;
        }
        let lines = staged
            .rule()
            .map_or_else(|| answer(staged.changes()), remembered);
        let mut front = self.front.borrow_mut();
        front.island.answer(lines);
        front.show(mtm);
    }

    fn ended(&mut self, explicit: bool, receipt: Option<&Receipt>, mtm: MainThreadMarker) {
        if !explicit {
            return;
        }
        let mut front = self.front.borrow_mut();
        match receipt {
            Some(receipt) => front
                .island
                .settled(&receipt.title, receipt.verified, now_ms()),
            None => front.island.dismissed(),
        }
        front.show(mtm);
    }

    fn quiet(&mut self, mtm: MainThreadMarker) {
        let reply = self.coordinator.reply();
        self.talk.quiet_reply(reply, mtm);
        self.talk.quiet();
    }
}

impl Live {
    async fn remember(
        &mut self,
        candidate: Staged,
        mtm: MainThreadMarker,
    ) -> Result<Option<Settled>> {
        self.answered(&candidate, mtm);
        let Some(offered) = self
            .coordinator
            .present(candidate, &mut self.desk, |coordinator| {
                sync(&self.source, &mut self.deferred, coordinator)
            })
        else {
            self.quiet(mtm);
            return Ok(None);
        };
        let line = offered
            .rule()
            .map(|rule| rule.describe())
            .unwrap_or_default();
        let Some(app) = bundle(offered.app()) else {
            self.ended(true, None, mtm);
            let trace = self.coordinator.end(offered, OfferExit::ContextChanged);
            if let Err(error) = trace.export_if_configured().await {
                eprintln!("{error}");
            }
            return Ok(None);
        };
        println!("Remember shown: {line}");
        self.talk.drawn();
        let mut shown = ui::anchored(mtm);
        let pick = shown.hold_while(&app, false, mtm, || {
            self.coordinator.retirement(&offered, |coordinator| {
                sync(&self.source, &mut self.deferred, coordinator)
            })
        })?;
        if pick != Pick::Primary {
            println!("Dismissed");
            self.ended(true, None, mtm);
            shown.close();
            let trace = self.coordinator.end(offered, OfferExit::Dismissed);
            if let Err(error) = trace.export_if_configured().await {
                eprintln!("{error}");
            }
            return Ok(None);
        }
        let (kept, trace) = self.coordinator.confirm(offered, now_ms());
        let receipt = match kept {
            Ok(Some(rule)) => {
                println!("Remembered: {}", rule.describe());
                Receipt {
                    title: "Carry remembers".into(),
                    lines: vec![rule.describe()],
                    verified: true,
                }
            }
            Ok(None) => declined(CHANGED),
            Err(error) => {
                eprintln!("Memory: not saved: {error}");
                declined("Carry couldn't save that")
            }
        };
        println!("{}", receipt.title);
        self.ended(true, Some(&receipt), mtm);
        shown.settle(receipt.verified, ui::AfterTab::Stay, mtm);
        if let Err(error) = trace.export_if_configured().await {
            eprintln!("{error}");
        }
        Ok(Some(Settled {
            offer: format!("Remember · {line}"),
            receipt,
        }))
    }
}

fn talk_focus(field: Option<&FocusedField>) -> Option<Focus> {
    match wake::timed("talk · focus", || super::super::talk::focus(field)) {
        Ok(focus) => focus,
        Err(error) => {
            println!("Talk: {error}");
            None
        }
    }
}

fn drawn(changes: &[Change], placed: &[Vec<Option<Area>>], mtm: MainThreadMarker) -> Option<Offer> {
    if changes.len() != placed.len() {
        return None;
    }
    let mut shown = Vec::new();
    for (change, areas) in changes.iter().zip(placed) {
        shown.extend(ghosts(change, areas, mtm)?.0);
    }
    let active = last_marker(placed.iter().flatten().flatten().copied())?;
    Offer::new(shown, active, mtm)
}

impl Watch for Live {
    type Due = Staged;

    fn every(&self) -> Duration {
        SAFETY
    }

    async fn due(&mut self) -> Result<Option<Staged>> {
        if let SourceStatus::Failed(reason) = self.source.status() {
            if let Some(inspector) = self.trace.observations() {
                inspector.capture_failed(reason.clone());
            }
            return Err(format!("Capture stopped: {reason}").into());
        }
        self.drain();
        let mtm = MainThreadMarker::new().ok_or("The shell runs on the main thread")?;
        let asked = std::mem::take(&mut self.asking);
        let settled = self.settled().await;
        if let Some(goal) = self.coordinator.operate() {
            self.hand_over(goal, mtm);
        }
        let Some(staged) = settled else {
            if self.answers.waiting() {
                self.asking = true;
            } else if asked {
                self.quiet(mtm);
            }
            return Ok(None);
        };
        if let Some(found) = &staged
            && !found.explicit()
        {
            self.asking = asked;
        }
        if staged.is_none() {
            if asked {
                self.quiet(mtm);
            }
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
        self.coordinator.forget();
        let healthy = matches!(
            self.source.status(),
            SourceStatus::Stopped | SourceStatus::Finished
        );
        self.trace.finish(healthy)
    }

    fn note(&self) -> Option<String> {
        progress(&self.source.progress(), self.coordinator.waiting())
    }

    fn key(&mut self, mtm: MainThreadMarker) -> Result<()> {
        match self.talk.press() {
            None => {}
            Some(Key::Tap) => {
                println!("Talk: tap · island");
                let mut front = self.front.borrow_mut();
                front.island.press(Key::Tap);
                front.show(mtm);
            }
            Some(Key::Hold) => {
                if let Some((text, field)) = self.talk.listen(mtm) {
                    self.submit(&text, field, mtm);
                }
            }
        }
        Ok(())
    }

    fn ask(&mut self, text: &str) {
        if let Some(mtm) = MainThreadMarker::new() {
            println!("Chat: {} characters", text.chars().count());
            self.submit(text, None, mtm);
        }
    }

    fn remembered(&self) -> Vec<String> {
        self.rules()
    }

    fn forget(&mut self, index: Option<usize>) {
        let memory = self.coordinator.memory_mut();
        let result = match index {
            Some(index) => memory.forget(index).map(|_| ()),
            None => memory.forget_all(),
        };
        match result {
            Ok(()) => println!(
                "Memory: forgot · {} rules left",
                self.coordinator.memory().rules().len()
            ),
            Err(error) => eprintln!("Memory: not saved: {error}"),
        }
    }

    fn choose(&mut self, option: &str) {
        if std::mem::take(&mut self.forgetting) {
            if let Some(index) = forgotten(option, &self.rules()) {
                self.forget(index);
            }
            if let Some(mtm) = MainThreadMarker::new() {
                let mut front = self.front.borrow_mut();
                front.island.settled("Forgotten", true, now_ms());
                front.show(mtm);
            }
            return;
        }
        let (Some(mtm), Some((text, focus))) = (MainThreadMarker::new(), self.question.take())
        else {
            return;
        };
        println!("Chose: {option}");
        let focus = Asked::choose(focus, option);
        if self.talk.request(&mut self.coordinator, &text, focus, mtm) {
            self.voice_field = None;
            self.asking = true;
        }
    }

    fn clear(&mut self) {
        if self.answers.waiting() {
            println!("Talk: the chat was cleared, its answer is dropped");
        }
        self.answers.forget();
        self.asking = false;
    }

    fn cancel(&mut self) {
        self.forgetting = false;
        if self.question.take().is_some() {
            println!("Question dismissed");
        }
    }

    fn asking(&self) -> bool {
        self.asking
    }

    fn recheck(&mut self) {
        self.talk.retry();
    }

    fn operate(&mut self) -> Option<(String, PathBuf)> {
        let goal = self.operating.take()?;
        let folder = env::var_os("CARRY_OPERATE_FOLDER")
            .map_or_else(|| self.desk.root.clone(), PathBuf::from);
        Some((goal, folder))
    }

    async fn offer(
        &mut self,
        mut candidate: Staged,
        mtm: MainThreadMarker,
    ) -> Result<Option<Settled>> {
        if candidate.rule().is_some() {
            return self.remember(candidate, mtm).await;
        }
        let mut released = None;
        let explicit = candidate.explicit();
        let field = if explicit {
            self.voice_field.take()
        } else {
            None
        };
        let (offered, targets, shown, summary, pick) = 'offer: loop {
            let Some(Placement {
                app,
                targets,
                areas,
            }) = self.placed(&candidate, field.as_ref())
            else {
                candidate.unavailable();
                println!("Carry stays quiet");
                self.quiet(mtm);
                return Ok(None);
            };
            self.answered(&candidate, mtm);
            let Some(offered) =
                self.coordinator
                    .present(candidate, &mut self.desk, |coordinator| {
                        sync(&self.source, &mut self.deferred, coordinator)
                    })
            else {
                self.quiet(mtm);
                return Ok(None);
            };
            let first = offered.changes()[0].clone();
            let Some(mut shown) = drawn(offered.changes(), &areas, mtm) else {
                self.ended(explicit, None, mtm);
                let trace = self.coordinator.end(offered, OfferExit::ContextChanged);
                if let Err(error) = trace.export_if_configured().await {
                    eprintln!("{error}");
                }
                return Ok(None);
            };
            offered.presentation(Presentation::Shown);
            if offered.can_correct() {
                shown.talking();
            }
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
                });
                let pick = match pick {
                    Ok(pick) => pick,
                    Err(error) => {
                        offered.presentation(Presentation::Interrupted);
                        shown.close();
                        self.coordinator.end(offered, OfferExit::Superseded);
                        return Err(error);
                    }
                };
                if pick != Pick::Talk {
                    break 'offer (offered, targets, shown, summary, pick);
                }
                let Some(at) = self
                    .talk
                    .correct(&mut shown, &offered, &mut self.coordinator, mtm)
                else {
                    shown.ready(mtm);
                    continue;
                };
                let Some(Some(next)) = self.corrected().await else {
                    if let Some(reply) = self.coordinator.reply() {
                        self.talk.quiet_reply(Some(reply), mtm);
                    }
                    println!("Carry stays quiet");
                    shown.ready(mtm);
                    continue;
                };
                println!("Corrected");
                offered.presentation(Presentation::Interrupted);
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
                let known = self.coordinator.memory().rules().to_vec();
                let (result, trace) = self.coordinator.accept(
                    offered,
                    &mut self.desk,
                    |coordinator| sync(&self.source, &mut self.deferred, coordinator),
                    retained(targets),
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
                for kept in self
                    .coordinator
                    .memory()
                    .rules()
                    .iter()
                    .filter(|kept| !known.iter().any(|old| old.rule == kept.rule))
                {
                    println!(
                        "Memory: remembered {} · {:?}",
                        kept.rule.describe(),
                        kept.source
                    );
                }
                self.saved();
                self.ended(explicit, Some(&receipt), mtm);
                shown.settle(receipt.verified, ui::AfterTab::Follow, mtm);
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
                self.ended(explicit, None, mtm);
                shown.close();
                (None, self.coordinator.end(offered, OfferExit::Dismissed))
            }
            Pick::TimedOut => {
                offered.presentation(Presentation::Expired);
                println!("Timed out");
                self.ended(explicit, None, mtm);
                shown.close();
                (None, self.coordinator.end(offered, OfferExit::TimedOut))
            }
            Pick::Interrupted | Pick::All | Pick::Talk => {
                offered.presentation(Presentation::Interrupted);
                println!("Interrupted");
                self.ended(explicit, None, mtm);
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
