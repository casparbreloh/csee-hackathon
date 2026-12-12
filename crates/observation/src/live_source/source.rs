use std::{
    io::{self, BufRead},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;

use crate::{
    capture::{CaptureOptions, CaptureStop, MacosCapture, Observation},
    changes::{ChangeEvent, Changes, Presence, Presences},
    event_workflow::SignalFrame,
    purchase_trigger::ReplayContext,
    request_profiles::RequestProfiles,
};

use super::{
    Trigger, Wake, Watch, WatchConfig, WorkflowProgress,
    signals::{FINDER_REQUEST, MAIL_REQUEST, NUMBERS_REQUEST},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceStatus {
    Running,
    Paused,
    Finished,
    Stopped,
    Failed(String),
}

pub struct LiveSource {
    control: Arc<Control>,
    triggers: mpsc::Receiver<Trigger>,
    changes: mpsc::Receiver<ChangeEvent>,
    presences: mpsc::Receiver<Presence>,
    progress: Arc<Mutex<Vec<WorkflowProgress>>>,
    clock: Clock,
    worker: Option<JoinHandle<()>>,
}

#[derive(Clone)]
enum Clock {
    Wall,
    Cursor(Arc<AtomicU64>),
}

struct Control {
    state: Mutex<ControlState>,
    changed: Condvar,
}

struct ControlState {
    status: SourceStatus,
    paused: bool,
    stopped: bool,
    epoch: u64,
    capture: Option<CaptureStop>,
}

struct Worker {
    control: Arc<Control>,
    watch: Watch,
    triggers: mpsc::Sender<Trigger>,
    changes: Option<(Changes, Presences)>,
    edits: mpsc::Sender<ChangeEvent>,
    places: mpsc::Sender<Presence>,
    wake: Option<Wake>,
    progress: Arc<Mutex<Vec<WorkflowProgress>>>,
    runtime: tokio::runtime::Runtime,
}

#[derive(Deserialize)]
struct RecordingHeader {
    #[serde(flatten)]
    context: ReplayContext,
    profiles: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Recorded {
    Change(ChangeEvent),
    Presence(Presence),
}

enum Replay {
    Observations,
    Signals,
    Changes,
}

impl LiveSource {
    pub fn capture(config: WatchConfig, request_permission: bool) -> io::Result<Self> {
        config.check_capturable()?;
        let mail_numbers = config.uses(MAIL_REQUEST);
        let options = CaptureOptions {
            request_permission,
            mail_numbers,
            purchase_selections: config.uses(FINDER_REQUEST)
                || (config.uses(NUMBERS_REQUEST) && !mail_numbers),
            request_profiles: config.profiles().clone(),
            changes: config.changes().cloned(),
            ..CaptureOptions::default()
        };
        let first = MacosCapture::start(options.clone())?;
        Self::spawn(config, Clock::Wall, move |worker| {
            worker.run_capture(first, options)
        })
    }

    pub fn replay_observations(
        config: WatchConfig,
        input: impl BufRead + Send + 'static,
        interval: Duration,
    ) -> Self {
        Self::replay(config, input, interval, Replay::Observations)
    }

    pub fn replay_signals(
        config: WatchConfig,
        input: impl BufRead + Send + 'static,
        interval: Duration,
    ) -> Self {
        Self::replay(config, input, interval, Replay::Signals)
    }

    pub fn replay_changes(
        config: WatchConfig,
        input: impl BufRead + Send + 'static,
        interval: Duration,
    ) -> Self {
        Self::replay(config, input, interval, Replay::Changes)
    }

    fn replay(
        config: WatchConfig,
        input: impl BufRead + Send + 'static,
        interval: Duration,
        mode: Replay,
    ) -> Self {
        let cursor = Arc::new(AtomicU64::new(0));
        let clock = Clock::Cursor(cursor.clone());
        Self::spawn(config, clock, move |worker| {
            worker.run_replay(input, interval, mode, &cursor)
        })
        .unwrap_or_else(|error| Self::failed(error.to_string()))
    }

    fn spawn(
        mut config: WatchConfig,
        clock: Clock,
        run: impl FnOnce(&mut Worker) -> Result<SourceStatus, String> + Send + 'static,
    ) -> io::Result<Self> {
        let control = Arc::new(Control::new(SourceStatus::Running));
        let wake = config.take_wake();
        let changes = config
            .changes()
            .cloned()
            .map(|changes| (Changes::new(changes.clone()), Presences::new(changes)));
        let watch = Watch::new(config);
        let progress = Arc::new(Mutex::new(watch.progress()));
        let (sender, triggers) = mpsc::channel();
        let (edits, changed) = mpsc::channel();
        let (places, presences) = mpsc::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let mut worker = Worker {
            control: control.clone(),
            watch,
            triggers: sender,
            changes,
            edits,
            places,
            wake,
            progress: progress.clone(),
            runtime,
        };
        let thread = std::thread::Builder::new()
            .name("carry-live-source".into())
            .spawn(move || {
                let status = run(&mut worker).unwrap_or_else(SourceStatus::Failed);
                worker.control.finish(status);
            })?;
        Ok(Self {
            control,
            triggers,
            changes: changed,
            presences,
            progress,
            clock,
            worker: Some(thread),
        })
    }

    fn failed(reason: String) -> Self {
        let (_, triggers) = mpsc::channel();
        let (_, changes) = mpsc::channel();
        let (_, presences) = mpsc::channel();
        Self {
            control: Arc::new(Control::new(SourceStatus::Failed(reason))),
            triggers,
            changes,
            presences,
            progress: Arc::default(),
            clock: Clock::Wall,
            worker: None,
        }
    }

    pub fn status(&self) -> SourceStatus {
        self.control.lock().status.clone()
    }

    pub fn wait(&self, timeout: Duration) -> SourceStatus {
        let deadline = Instant::now() + timeout;
        let mut state = self.control.lock();
        while matches!(state.status, SourceStatus::Running | SourceStatus::Paused) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            state = self
                .control
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        state.status.clone()
    }

    pub fn progress(&self) -> Vec<WorkflowProgress> {
        lock(&self.progress).clone()
    }

    pub fn pause(&self) {
        let mut state = self.control.lock();
        if state.stopped || state.status != SourceStatus::Running {
            return;
        }
        state.paused = true;
        state.epoch += 1;
        state.status = SourceStatus::Paused;
        if let Some(capture) = state.capture.take() {
            capture.stop();
        }
        self.control.changed.notify_all();
    }

    pub fn resume(&self) {
        let mut state = self.control.lock();
        if state.status != SourceStatus::Paused {
            return;
        }
        state.paused = false;
        state.status = SourceStatus::Running;
        self.control.changed.notify_all();
    }

    pub fn stop(&mut self) {
        {
            let mut state = self.control.lock();
            state.stopped = true;
            state.paused = false;
            state.epoch += 1;
            if let Some(capture) = state.capture.take() {
                capture.stop();
            }
            self.control.changed.notify_all();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    pub fn try_recv(&self) -> Option<Trigger> {
        while let Ok(trigger) = self.triggers.try_recv() {
            if !trigger.is_stale_at(self.clock.now_ms()) {
                return Some(trigger);
            }
        }
        None
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Option<Trigger> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let trigger = self.triggers.recv_timeout(remaining).ok()?;
            if !trigger.is_stale_at(self.clock.now_ms()) {
                return Some(trigger);
            }
        }
    }
}

impl LiveSource {
    pub fn try_recv_change(&self) -> Option<ChangeEvent> {
        self.changes.try_recv().ok()
    }

    pub fn recv_change_timeout(&self, timeout: Duration) -> Option<ChangeEvent> {
        self.changes.recv_timeout(timeout).ok()
    }

    pub fn try_recv_presence(&self) -> Option<Presence> {
        self.presences.try_recv().ok()
    }
}

impl Drop for LiveSource {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Clock {
    fn now_ms(&self) -> u64 {
        match self {
            Clock::Wall => unix_ms(),
            Clock::Cursor(cursor) => cursor.load(Ordering::Acquire),
        }
    }
}

impl Control {
    fn new(status: SourceStatus) -> Self {
        Self {
            state: Mutex::new(ControlState {
                status,
                paused: false,
                stopped: false,
                epoch: 0,
                capture: None,
            }),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ControlState> {
        lock(&self.state)
    }

    fn finish(&self, status: SourceStatus) {
        let mut state = self.lock();
        state.capture = None;
        state.status = if state.stopped {
            SourceStatus::Stopped
        } else {
            status
        };
        self.changed.notify_all();
    }

    fn wait_while_paused(&self) -> bool {
        let mut state = self.lock();
        while state.paused && !state.stopped {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        !state.stopped
    }

    fn sleep(&self, interval: Duration) -> bool {
        let deadline = Instant::now() + interval;
        let mut state = self.lock();
        while !state.stopped {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            state = self
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        !state.stopped
    }

    fn interrupted(&self, epoch: u64) -> bool {
        let state = self.lock();
        state.epoch != epoch || state.stopped
    }

    fn attach(&self, capture: CaptureStop) -> u64 {
        let mut state = self.lock();
        if state.paused || state.stopped {
            capture.stop();
        } else {
            state.capture = Some(capture);
        }
        state.epoch
    }
}

impl Worker {
    fn run_capture(
        &mut self,
        first: MacosCapture,
        options: CaptureOptions,
    ) -> Result<SourceStatus, String> {
        let mut next = Some(first);
        loop {
            let capture = match next.take() {
                Some(capture) => capture,
                None => {
                    if !self.control.wait_while_paused() {
                        return Ok(SourceStatus::Stopped);
                    }
                    MacosCapture::start(options.clone()).map_err(|error| error.to_string())?
                }
            };
            let epoch = self.control.attach(capture.stopper());
            for event in capture {
                if self.control.interrupted(epoch) {
                    break;
                }
                match event {
                    Ok(event) => self.observe(&event)?,
                    Err(_) if self.control.interrupted(epoch) => break,
                    Err(error) => return Err(error.to_string()),
                }
            }
            if !self.control.interrupted(epoch) {
                return Err("native capture ended".into());
            }
            self.interrupt();
        }
    }

    fn run_replay(
        &mut self,
        input: impl BufRead,
        interval: Duration,
        mode: Replay,
        cursor: &AtomicU64,
    ) -> Result<SourceStatus, String> {
        for (index, line) in input.lines().enumerate() {
            if !self.control.wait_while_paused()
                || (!interval.is_zero() && !self.control.sleep(interval))
            {
                return Ok(SourceStatus::Stopped);
            }
            let line = line.map_err(|error| error.to_string())?;
            let invalid = || format!("replay line {} is not a valid record", index + 1);
            match mode {
                Replay::Observations => {
                    if index == 0
                        && let Ok(header) = serde_json::from_str::<RecordingHeader>(&line)
                    {
                        let profiles = RequestProfiles::from_json(&header.profiles.to_string())
                            .map_err(|_| invalid())?;
                        if !self.watch.restore(header.context, profiles) {
                            return Err(invalid());
                        }
                        continue;
                    }
                    let event: Observation = serde_json::from_str(&line).map_err(|_| invalid())?;
                    cursor.store(event.observed_at_ms, Ordering::Release);
                    self.observe(&event)?;
                }
                Replay::Signals => {
                    let frame: SignalFrame = serde_json::from_str(&line).map_err(|_| invalid())?;
                    cursor.store(frame.event.observed_at_ms, Ordering::Release);
                    let triggers = self
                        .runtime
                        .block_on(self.watch.ingest(&frame))
                        .map_err(|error| error.to_string());
                    self.deliver(triggers)?;
                }
                Replay::Changes => match serde_json::from_str(&line).map_err(|_| invalid())? {
                    Recorded::Change(change) => {
                        cursor.store(change.at_ms, Ordering::Release);
                        self.deliver_changes(vec![change], None);
                    }
                    Recorded::Presence(presence) => {
                        cursor.store(presence.at_ms, Ordering::Release);
                        self.deliver_changes(Vec::new(), Some(presence));
                    }
                },
            }
        }
        Ok(SourceStatus::Finished)
    }

    fn observe(&mut self, event: &Observation) -> Result<(), String> {
        let triggers = self
            .runtime
            .block_on(self.watch.observe(event))
            .map_err(|error| error.to_string());
        let (changes, presence) = self
            .changes
            .as_mut()
            .map(|(changes, presences)| (changes.observe(event), presences.observe(event)))
            .unwrap_or_default();
        self.deliver_changes(changes, presence);
        self.deliver(triggers)
    }

    fn deliver_changes(&mut self, changes: Vec<ChangeEvent>, presence: Option<Presence>) {
        for change in changes {
            if self.edits.send(change).is_ok()
                && let Some(wake) = &self.wake
            {
                wake();
            }
        }
        if let Some(presence) = presence
            && self.places.send(presence).is_ok()
            && let Some(wake) = &self.wake
        {
            wake();
        }
    }

    fn deliver(&mut self, triggers: Result<Vec<Trigger>, String>) -> Result<(), String> {
        *lock(&self.progress) = self.watch.progress();
        for trigger in triggers? {
            if self.triggers.send(trigger).is_ok()
                && let Some(wake) = &self.wake
            {
                wake();
            }
        }
        Ok(())
    }

    fn interrupt(&mut self) {
        self.watch.interrupt(|_| {});
        if let Some((changes, presences)) = &mut self.changes {
            changes.interrupt();
            presences.interrupt();
        }
        *lock(&self.progress) = self.watch.progress();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
