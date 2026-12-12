mod diff;
pub mod vm;

pub use diff::{Cell, Delta, Grid, Tables, diff};

use crate::{filing::Root, shell::Background};
use carry_agent::{
    Adapter, Change, Matcher, Outcome, Proposal, Receipt, Target, execute,
    live::{Desk, RoutineTemplate},
    receipt,
    text::Slot,
};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fmt::Display,
    fs::{self, File, OpenOptions},
    future::Future,
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

pub const SHARE: &str = "carry";
pub const GUEST_ROOT: &str = "/Volumes/My Shared Files/carry";
const KEPT_BUILDS: usize = 2;
const LONGEST_GOAL: usize = 500;
const MOST_FILES: usize = 2_000;
const MOST_BYTES: u64 = 512 * 1024 * 1024;
const ANSWER_WAIT: Duration = Duration::from_secs(600);
const ANSWER_POLL: Duration = Duration::from_millis(100);

type Failure = Box<dyn Error>;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, message.into())
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Work {
    Changes {
        changes: Vec<Change>,
    },
    Routine {
        routine: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        items: Option<Vec<String>>,
    },
    Scenario {
        scenario: Value,
    },
    Operator {
        goal: String,
    },
}

fn goal(text: &str) -> io::Result<String> {
    let goal = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if goal.is_empty() || goal.chars().count() > LONGEST_GOAL {
        return Err(invalid(format!(
            "an operator goal needs 1 to {LONGEST_GOAL} characters"
        )));
    }
    Ok(goal)
}

fn measure(path: &Path, files: &mut usize, bytes: &mut u64) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            measure(&entry?.path(), files, bytes)?;
            if *files > MOST_FILES || *bytes > MOST_BYTES {
                return Ok(());
            }
        }
    } else {
        *files += 1;
        *bytes += meta.len();
    }
    Ok(())
}

fn small(path: &Path) -> io::Result<()> {
    let (mut files, mut bytes) = (0, 0);
    measure(path, &mut files, &mut bytes)?;
    if files > MOST_FILES || bytes > MOST_BYTES {
        return Err(invalid(format!(
            "{} is too large to copy for the operator (at most {MOST_FILES} files and {} MB)",
            path.display(),
            MOST_BYTES / 1024 / 1024
        )));
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    pub work: Vec<Work>,
}

fn inline(value: Value, base: &Path) -> io::Result<Value> {
    match value {
        Value::String(path) => {
            let path = base.join(path);
            serde_json::from_slice(&fs::read(&path)?)
                .map_err(|error| invalid(format!("{}: {error}", path.display())))
        }
        value => Ok(value),
    }
}

fn scenario_changes(scenario: &Value) -> io::Result<Vec<Change>> {
    match Proposal::from_json(scenario.to_string().as_bytes()) {
        Ok(Proposal::Offer(plan)) => Ok(plan.changes),
        _ => Err(invalid("the scenario offers no changes")),
    }
}

fn template(routine: &Value) -> io::Result<RoutineTemplate> {
    RoutineTemplate::from_json(routine.to_string().as_bytes())
        .map_err(|error| invalid(format!("routine template: {error}")))
}

impl Task {
    pub fn operate(goal_text: &str, folder: &Path) -> io::Result<Self> {
        let goal = goal(goal_text)?;
        let folder = std::path::absolute(folder)?;
        if !fs::symlink_metadata(&folder)?.is_dir() {
            return Err(invalid(format!("{} is not a folder", folder.display())));
        }
        small(&folder)?;
        let task = Self {
            title: goal.clone(),
            document: None,
            folder: Some(folder),
            work: vec![Work::Operator { goal }],
        };
        task.check()?;
        Ok(task)
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let path = &std::path::absolute(path)?;
        let base = path.parent().unwrap_or(Path::new("/"));
        let mut task: Self = serde_json::from_slice(&fs::read(path)?)
            .map_err(|error| invalid(format!("{}: {error}", path.display())))?;
        let absolute = |path: &mut Option<PathBuf>| {
            if let Some(found) = path.as_mut()
                && found.is_relative()
            {
                *found = base.join(&*found);
            }
        };
        absolute(&mut task.document);
        absolute(&mut task.folder);
        task.work = task
            .work
            .into_iter()
            .map(|work| {
                Ok(match work {
                    Work::Routine { routine, items } => Work::Routine {
                        routine: inline(routine, base)?,
                        items,
                    },
                    Work::Scenario { scenario } => Work::Changes {
                        changes: scenario_changes(&inline(scenario, base)?)?,
                    },
                    work => work,
                })
            })
            .collect::<io::Result<_>>()?;
        task.check()?;
        Ok(task)
    }

    fn check(&self) -> io::Result<()> {
        if self.work.is_empty() {
            return Err(invalid("the task has no work"));
        }
        let operators = self
            .work
            .iter()
            .filter(|work| matches!(work, Work::Operator { .. }))
            .count();
        if operators > 0 && self.work.len() > 1 {
            return Err(invalid("an operator goal runs alone"));
        }
        if operators > 0 && self.document.is_none() && self.folder.is_none() {
            return Err(invalid("an operator goal needs a document or a folder"));
        }
        for work in &self.work {
            match work {
                Work::Changes { changes } => {
                    for change in changes {
                        match &change.target {
                            Target::Cells { .. } if self.document.is_none() => {
                                return Err(invalid("cell changes need a document"));
                            }
                            Target::File { .. } if self.folder.is_none() => {
                                return Err(invalid("file moves need a folder"));
                            }
                            Target::Text { .. } => {
                                return Err(invalid("text fields cannot run in the background"));
                            }
                            _ => {}
                        }
                    }
                }
                Work::Routine { routine, .. } => {
                    template(routine)?;
                    if self.document.is_none() {
                        return Err(invalid("a routine reads its history from a document"));
                    }
                }
                Work::Scenario { scenario } => {
                    scenario_changes(scenario)?;
                }
                Work::Operator { goal: text } => {
                    goal(text)?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Identity {
    pub device: u64,
    pub inode: u64,
    #[serde(default)]
    pub born: Option<u128>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Original {
    pub path: PathBuf,
    pub name: String,
    pub identity: Identity,
    pub hash: String,
}

fn identity(path: &Path) -> io::Result<Identity> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(invalid(format!("{} is a symlink", path.display())));
    }
    Ok(Identity {
        device: meta.dev(),
        inode: meta.ino(),
        born: meta
            .created()
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|at| at.as_nanos()),
    })
}

fn ignored(name: &str) -> bool {
    name == ".DS_Store"
}

fn digest_into(hasher: &mut Sha256, root: &Path, relative: &Path) -> io::Result<()> {
    let path = if relative.as_os_str().is_empty() {
        root.to_owned()
    } else {
        root.join(relative)
    };
    let meta = fs::symlink_metadata(&path)?;
    let label = relative.to_string_lossy();
    if meta.file_type().is_symlink() {
        hasher.update(format!("l {label} {}\n", fs::read_link(&path)?.display()));
    } else if meta.is_dir() {
        hasher.update(format!("d {label}\n"));
        let mut names = fs::read_dir(&path)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        names.sort();
        for name in names {
            if !ignored(&name.to_string_lossy()) {
                digest_into(hasher, root, &relative.join(name))?;
            }
        }
    } else {
        hasher.update(format!("f {label} {}\n", meta.len()));
        feed(hasher, &path)?;
    }
    Ok(())
}

fn feed(hasher: &mut Sha256, path: &Path) -> io::Result<()> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        hasher.update(&buffer[..read]);
    }
}

pub fn digest(path: &Path) -> io::Result<String> {
    let mut hasher = Sha256::new();
    if fs::symlink_metadata(path)?.is_file() {
        feed(&mut hasher, path)?;
    } else {
        digest_into(&mut hasher, path, Path::new(""))?;
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

impl Original {
    pub fn of(path: &Path) -> io::Result<Self> {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .ok_or_else(|| invalid(format!("{} has no name", path.display())))?;
        Ok(Self {
            path: path.to_owned(),
            name,
            identity: identity(path)?,
            hash: digest(path)?,
        })
    }

    pub fn unchanged(&self) -> io::Result<bool> {
        match identity(&self.path) {
            Ok(now) if now == self.identity => Ok(digest(&self.path)? == self.hash),
            Ok(_) => Ok(false),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
}

pub fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(from)?, to)
    } else if meta.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            if !ignored(&entry.file_name().to_string_lossy()) {
                copy_tree(&entry.path(), &to.join(entry.file_name()))?;
            }
        }
        Ok(())
    } else {
        fs::copy(from, to).map(drop)
    }
}

pub fn remove_tree(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<Original>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<Original>,
    pub work: Vec<Work>,
}

pub struct Layout {
    root: PathBuf,
}

impl Layout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn home() -> io::Result<Self> {
        if let Some(root) = std::env::var_os("CARRY_WORK") {
            return Ok(Self::new(root));
        }
        let home = std::env::var_os("HOME").ok_or_else(|| invalid("HOME is not set"))?;
        Ok(Self::new(PathBuf::from(home).join("CarryWork")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn jobs(&self) -> PathBuf {
        self.root.join("jobs")
    }

    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn guest(&self, path: &Path) -> io::Result<String> {
        let inside = path
            .strip_prefix(&self.root)
            .map_err(|_| invalid(format!("{} is outside the shared folder", path.display())))?;
        Ok(Path::new(GUEST_ROOT)
            .join(inside)
            .to_string_lossy()
            .into_owned())
    }

    pub fn job(&self, id: &str) -> JobDir {
        JobDir {
            path: self.jobs().join(id),
        }
    }

    pub fn install(&self, binary: &Path) -> io::Result<PathBuf> {
        let hash = digest(binary)?;
        let bin = self.bin();
        let target = bin.join(format!("carry-desktop-{}", &hash[..16]));
        if target.is_file() && digest(&target)? == hash {
            return Ok(target);
        }
        fs::create_dir_all(&bin)?;
        let staged = target.with_extension("new");
        remove_tree(&staged)?;
        fs::copy(binary, &staged)?;
        fs::rename(&staged, &target)?;
        let mut older = fs::read_dir(&bin)?
            .filter_map(Result::ok)
            .filter(|entry| entry.path() != target)
            .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
            .collect::<Vec<_>>();
        older.sort();
        older.reverse();
        for (_, path) in older.into_iter().skip(KEPT_BUILDS - 1) {
            remove_tree(&path)?;
        }
        Ok(target)
    }

    pub fn create(&self, task: &Task, id: &str) -> io::Result<JobDir> {
        let job = self.job(id);
        fs::create_dir_all(self.jobs())?;
        fs::create_dir(&job.path)?;
        let made = (|| {
            fs::create_dir(job.input())?;
            fs::create_dir(job.output())?;
            let snapshot = |path: &Option<PathBuf>| -> io::Result<Option<Original>> {
                let Some(path) = path else {
                    return Ok(None);
                };
                let original = Original::of(path)?;
                let copy = job.input().join(&original.name);
                copy_tree(path, &copy)?;
                if digest(&copy)? != original.hash || !original.unchanged()? {
                    return Err(invalid(format!(
                        "{} changed while Carry copied it",
                        original.name
                    )));
                }
                Ok(Some(original))
            };
            let document = snapshot(&task.document)?;
            let folder = snapshot(&task.folder)?;
            if let (Some(document), Some(folder)) = (&document, &folder)
                && document.name == folder.name
            {
                return Err(invalid("the document and the folder need different names"));
            }
            let record = Job {
                id: id.to_owned(),
                title: task.title.clone(),
                document,
                folder,
                work: task.work.clone(),
            };
            write_json(&job.task(), &record)
        })();
        match made {
            Ok(()) => Ok(job),
            Err(error) => {
                remove_tree(&job.path)?;
                Err(error)
            }
        }
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let staged = path.with_extension("json.tmp");
    fs::write(
        &staged,
        serde_json::to_vec_pretty(value).map_err(io::Error::other)?,
    )?;
    fs::rename(staged, path)
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> io::Result<T> {
    serde_json::from_slice(&fs::read(path)?)
        .map_err(|error| invalid(format!("{}: {error}", path.display())))
}

#[derive(Clone, Debug)]
pub struct JobDir {
    path: PathBuf,
}

impl JobDir {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn task(&self) -> PathBuf {
        self.path.join("task.json")
    }

    pub fn input(&self) -> PathBuf {
        self.path.join("input")
    }

    pub fn output(&self) -> PathBuf {
        self.path.join("output")
    }

    pub fn progress(&self) -> PathBuf {
        self.path.join("progress.ndjson")
    }

    pub fn result(&self) -> PathBuf {
        self.path.join("result.json")
    }

    pub fn screen(&self) -> PathBuf {
        self.path.join("screen.jpg")
    }

    pub fn stop(&self) -> io::Result<()> {
        fs::write(self.path.join("stop"), b"")
    }

    pub fn stopping(&self) -> bool {
        self.path.join("stop").exists()
    }

    fn question(&self) -> PathBuf {
        self.path.join("ask.json")
    }

    fn reply(&self) -> PathBuf {
        self.path.join("answer")
    }

    pub fn asked(&self) -> Option<String> {
        if self.stopping() || self.reply().exists() {
            return None;
        }
        let asked: Asked = read_json(&self.question()).ok()?;
        Some(asked.question)
    }

    pub fn answer(&self, go_on: bool) -> io::Result<()> {
        if go_on && self.asked().is_none() {
            return Err(io::Error::other("No pending question to approve"));
        }
        if !go_on {
            self.stop()?;
        }
        fs::write(self.reply(), if go_on { "continue" } else { "stop" })
    }

    pub fn wait(&self, question: &str, patience: Duration) -> bool {
        let _ = fs::remove_file(self.reply());
        let asked = Asked {
            question: question.to_owned(),
        };
        if write_json(&self.question(), &asked).is_err() {
            return false;
        }
        let started = Instant::now();
        let answer = loop {
            if let Ok(text) = fs::read_to_string(self.reply()) {
                break !self.stopping() && text.trim() == "continue";
            }
            if self.stopping() {
                break false;
            }
            if started.elapsed() >= patience {
                let _ = self.stop();
                break false;
            }
            thread::sleep(ANSWER_POLL);
        };
        let _ = fs::remove_file(self.question());
        let _ = fs::remove_file(self.reply());
        answer
    }

    pub fn read(&self) -> io::Result<Job> {
        read_json(&self.task())
    }

    pub fn report(&self) -> io::Result<Option<Report>> {
        match read_json(&self.result()) {
            Ok(report) => Ok(Some(report)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn latest(&self) -> Option<Progress> {
        Progress::last(&fs::read_to_string(self.progress()).ok()?)
    }

    pub fn discard(&self) -> io::Result<()> {
        remove_tree(&self.path)
    }
}

#[derive(Deserialize, Serialize)]
struct Asked {
    question: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Progress {
    pub step: usize,
    pub of: usize,
    pub note: String,
}

impl Progress {
    pub fn last(text: &str) -> Option<Self> {
        text.lines()
            .rev()
            .find_map(|line| serde_json::from_str(line).ok())
    }

    pub fn status(&self) -> Background {
        Background::Running {
            step: self.step,
            of: self.of,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    Verified,
    Unverified,
    Changed,
    Failed,
    Skipped,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Done {
    pub change: Change,
    pub check: Check,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Report {
    pub id: String,
    pub title: String,
    pub done: Vec<Done>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quiet: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub millis: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diff: Vec<Delta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operated: Option<Operated>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Operated {
    pub finished: bool,
    pub stop: String,
    pub steps: usize,
    #[serde(skip)]
    pub screenshot: Option<Vec<u8>>,
}

impl Report {
    pub fn verified(&self) -> bool {
        if let Some(operated) = &self.operated {
            return self.error.is_none() && operated.finished && !self.diff.is_empty();
        }
        self.error.is_none()
            && !self.done.is_empty()
            && self.done.iter().all(|done| done.check == Check::Verified)
    }

    pub fn changes(&self) -> usize {
        if self.operated.is_some() {
            self.diff.iter().map(Delta::count).sum()
        } else {
            self.done.len()
        }
    }
}

pub struct Controls<'a> {
    pub seen: &'a mut dyn FnMut(&str),
    pub stop: &'a dyn Fn() -> bool,
    pub ask: Box<dyn FnMut(&str) -> bool>,
}

pub trait Bench: Adapter<Error = Failure> {
    fn open(&mut self, document: &Path) -> Result<(), Failure>;
    fn table(&mut self, table: &str) -> Result<Vec<Vec<String>>, Failure>;
    fn close(&mut self) -> Result<(), Failure>;

    fn tables(&mut self, _document: &Path) -> Result<Option<Tables>, Failure> {
        Ok(None)
    }

    fn operate(
        &mut self,
        _goal: &str,
        _places: &[PathBuf],
        _controls: Controls<'_>,
    ) -> impl Future<Output = Result<Operated, Failure>> {
        async { Err("this bench has no operator".into()) }
    }
}

struct Copies<'a, B> {
    bench: &'a mut B,
    folder: Option<PathBuf>,
}

impl<B: Bench> Desk for Copies<'_, B> {
    type Error = Failure;

    fn frontmost(&mut self, _: &str) -> bool {
        true
    }

    fn table(&mut self, _: &str, table: &str) -> Result<Vec<Vec<String>>, Failure> {
        self.bench.table(table)
    }

    fn fields(&mut self, app: &str) -> Result<Vec<Slot>, Failure> {
        Err(format!("{app} fields cannot be read in the background").into())
    }

    fn folder(&mut self, _: &str, folder: &str) -> Result<Vec<String>, Failure> {
        let root = self.folder.as_ref().ok_or("the job has no folder")?;
        let mut names = fs::read_dir(root.join(folder))?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect::<Result<Vec<_>, Failure>>()?;
        names.sort();
        Ok(names)
    }
}

fn once<E: Display>(change: &Change, adapter: &mut dyn Adapter<Error = E>) -> Done {
    let applied = execute(&mut [(change, adapter)]);
    let (check, error) = match applied.into_iter().next() {
        Some(carry_agent::Applied::Outcome(Outcome::Verified)) => (Check::Verified, None),
        Some(carry_agent::Applied::Outcome(Outcome::Unverified)) => (Check::Unverified, None),
        Some(carry_agent::Applied::Outcome(Outcome::ContextChanged)) => (Check::Changed, None),
        Some(carry_agent::Applied::Failed(error)) => (Check::Failed, Some(error.to_string())),
        Some(carry_agent::Applied::Skipped) | None => (Check::Skipped, None),
    };
    Done {
        change: change.clone(),
        check,
        error,
    }
}

fn perform<B: Bench>(bench: &mut B, folder: Option<&Path>, change: &Change) -> Done {
    match &change.target {
        Target::File { .. } => {
            let bound = folder
                .ok_or_else(|| invalid("the job has no folder"))
                .and_then(|folder| Root::open(folder)?.bind(change));
            match bound {
                Ok(mut moved) => once(change, &mut moved),
                Err(error) => Done {
                    change: change.clone(),
                    check: Check::Failed,
                    error: Some(error.to_string()),
                },
            }
        }
        _ => once(change, bench),
    }
}

struct Log<'a, F> {
    file: File,
    of: usize,
    step: usize,
    seen: &'a mut F,
}

impl<F: FnMut(&Progress)> Log<'_, F> {
    fn note(&mut self, note: impl Into<String>) {
        let progress = Progress {
            step: self.step,
            of: self.of,
            note: note.into(),
        };
        if let Ok(line) = serde_json::to_string(&progress) {
            let _ = writeln!(self.file, "{line}");
            let _ = self.file.flush();
        }
        (self.seen)(&progress);
    }

    fn next(&mut self, note: impl Into<String>) {
        self.step = (self.step + 1).min(self.of);
        self.note(note);
    }

    fn turn(&mut self, note: impl Into<String>) {
        self.step += 1;
        self.note(note);
    }
}

fn progress_file(job: &JobDir) -> io::Result<fs::File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(job.progress())
}

fn stage(job: &JobDir, task: &Job, local: &Path, copies: [&Option<PathBuf>; 2]) -> io::Result<()> {
    fs::create_dir_all(local)?;
    for (original, copy) in [&task.document, &task.folder].into_iter().zip(copies) {
        if let (Some(original), Some(copy)) = (original, copy) {
            remove_tree(copy)?;
            copy_tree(&job.input().join(&original.name), copy)?;
        }
    }
    Ok(())
}

pub async fn run<B: Bench>(
    job: &JobDir,
    bench: &mut B,
    local: &Path,
    mut seen: impl FnMut(&Progress),
) -> io::Result<Report> {
    let started = Instant::now();
    let task = job.read()?;
    let file = progress_file(job)?;
    let mut log = Log {
        file,
        of: 0,
        step: 0,
        seen: &mut seen,
    };
    let mut report = Report {
        id: task.id.clone(),
        title: task.title.clone(),
        done: Vec::new(),
        quiet: Vec::new(),
        document: None,
        folder: None,
        error: None,
        millis: 0,
        diff: Vec::new(),
        operated: None,
    };
    let done = match task.work.as_slice() {
        [Work::Operator { goal }] => {
            operate(job, &task, goal, bench, local, &mut log, &mut report).await
        }
        _ => work(job, &task, bench, local, &mut log, &mut report).await,
    };
    if let Err(error) = done {
        report.error = Some(error.to_string());
        log.note(format!("Failed: {error}"));
    }
    report.millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    write_json(&job.result(), &report)?;
    Ok(report)
}

async fn work<B: Bench, F: FnMut(&Progress)>(
    job: &JobDir,
    task: &Job,
    bench: &mut B,
    local: &Path,
    log: &mut Log<'_, F>,
    report: &mut Report,
) -> Result<(), Failure> {
    let at =
        |original: &Option<Original>| original.as_ref().map(|original| local.join(&original.name));
    let (document, folder) = (at(&task.document), at(&task.folder));
    stage(job, task, local, [&document, &folder])?;
    if let Some(document) = &document {
        bench.open(document)?;
    }
    let mut plan = Vec::new();
    for work in &task.work {
        match work {
            Work::Changes { changes } => plan.extend(changes.iter().cloned().map(Planned::Change)),
            Work::Scenario { scenario } => {
                plan.extend(scenario_changes(scenario)?.into_iter().map(Planned::Change));
            }
            Work::Routine { routine, items } => {
                let template = template(routine)?;
                let items = match items {
                    Some(items) => items.clone(),
                    None => template.pending(&mut Copies {
                        bench: &mut *bench,
                        folder: folder.clone(),
                    })?,
                };
                plan.extend(
                    items
                        .into_iter()
                        .map(|item| Planned::Item(template.clone(), item)),
                );
            }
            Work::Operator { .. } => return Err("an operator goal runs alone".into()),
        }
    }
    log.of = plan.len();
    log.note(format!("{} to do", plan.len()));
    let result = steps(bench, folder.as_deref(), plan, log, report).await;
    if document.is_some() {
        bench.close()?;
    }
    result?;
    let mut hashes = [None, None];
    for ((original, copy), hash) in [(&task.document, &document), (&task.folder, &folder)]
        .into_iter()
        .zip(&mut hashes)
    {
        if let (Some(original), Some(copy)) = (original, copy) {
            let output = job.output().join(&original.name);
            remove_tree(&output)?;
            copy_tree(copy, &output)?;
            *hash = Some(digest(&output)?);
        }
    }
    let [document, folder] = hashes;
    report.document = document;
    report.folder = folder;
    Ok(())
}

fn places(task: &Job, local: &Path) -> [Option<PathBuf>; 2] {
    [&task.document, &task.folder]
        .map(|original| original.as_ref().map(|original| local.join(&original.name)))
}

fn outputs(
    job: &JobDir,
    task: &Job,
    copies: &[Option<PathBuf>; 2],
) -> io::Result<[Option<String>; 2]> {
    let mut hashes = [None, None];
    for ((original, copy), hash) in [&task.document, &task.folder]
        .into_iter()
        .zip(copies)
        .zip(&mut hashes)
    {
        if let (Some(original), Some(copy)) = (original, copy) {
            let output = job.output().join(&original.name);
            remove_tree(&output)?;
            copy_tree(copy, &output)?;
            *hash = Some(digest(&output)?);
        }
    }
    Ok(hashes)
}

async fn operate<B: Bench, F: FnMut(&Progress)>(
    job: &JobDir,
    task: &Job,
    goal: &str,
    bench: &mut B,
    local: &Path,
    log: &mut Log<'_, F>,
    report: &mut Report,
) -> Result<(), Failure> {
    let copies = places(task, local);
    let [document, folder] = &copies;
    stage(job, task, local, [document, folder])?;
    log.note("Operator starting");
    let places = copies.iter().flatten().cloned().collect::<Vec<_>>();
    let controls = Controls {
        seen: &mut |note| log.turn(note),
        stop: &|| job.stopping(),
        ask: {
            let asking = job.clone();
            Box::new(move |question| asking.wait(question, ANSWER_WAIT))
        },
    };
    let operated = bench.operate(goal, &places, controls).await?;
    if let Some(image) = &operated.screenshot {
        fs::write(job.screen(), image)?;
    }
    let finished = operated.finished;
    let stop = operated.stop.clone();
    report.operated = Some(operated);
    if !finished {
        return Err(stop.into());
    }
    let mut read = |path: &Path| bench.tables(path).ok().flatten();
    report.diff = diff(&job.input(), local, &mut read)?;
    let [document, folder] = outputs(job, task, &copies)?;
    report.document = document;
    report.folder = folder;
    Ok(())
}

pub fn describe(change: &Change) -> String {
    match &change.target {
        Target::Cells { row, values, .. } => {
            let cells = values
                .iter()
                .map(|cell| format!("{} → {}", cell.column, cell.value))
                .collect::<Vec<_>>()
                .join(", ");
            format!("Set {row} · {cells}")
        }
        Target::File { name, from, to } => format!("Move {name} · {from} → {to}"),
        Target::Text { .. } => change.summary.clone(),
    }
}

enum Planned {
    Change(Change),
    Item(RoutineTemplate, String),
}

async fn steps<B: Bench, F: FnMut(&Progress)>(
    bench: &mut B,
    folder: Option<&Path>,
    plan: Vec<Planned>,
    log: &mut Log<'_, F>,
    report: &mut Report,
) -> Result<(), Failure> {
    for planned in plan {
        let changes = match planned {
            Planned::Change(change) => vec![change],
            Planned::Item(template, item) => {
                let routine = template.routine(
                    &item,
                    &mut Copies {
                        bench: &mut *bench,
                        folder: folder.map(Path::to_owned),
                    },
                );
                let changes = match &routine {
                    Some(routine) => routine
                        .preview(Matcher::Identity)
                        .await?
                        .and_then(|preview| preview.changes_at(routine).map(<[Change]>::to_vec))
                        .unwrap_or_default(),
                    None => Vec::new(),
                };
                let changes = changes
                    .into_iter()
                    .map(|mut change| {
                        change.summary = describe(&change);
                        change
                    })
                    .collect::<Vec<_>>();
                if changes.is_empty() {
                    report.quiet.push(item.clone());
                    log.next(format!("{item}: no matching example, left alone"));
                    continue;
                }
                changes
            }
        };
        let mut notes = Vec::new();
        for change in changes {
            let done = perform(bench, folder, &change);
            notes.push(format!("{} · {:?}", describe(&change), done.check));
            let stop = done.check != Check::Verified;
            report.done.push(done);
            if stop {
                log.next(notes.join("; "));
                return Err(format!("{} was not verified", change.summary).into());
            }
        }
        log.next(notes.join("; "));
    }
    Ok(())
}

pub struct Ready {
    job: JobDir,
    task: Job,
    report: Report,
}

#[derive(Debug)]
pub enum Applied {
    Done(Receipt),
    Stale(String),
    Declined,
}

impl Ready {
    pub fn load(job: JobDir) -> io::Result<Option<Self>> {
        let Some(report) = job.report()? else {
            return Ok(None);
        };
        if !report.verified() {
            return Ok(None);
        }
        let task = job.read()?;
        Ok(Some(Self { job, task, report }))
    }

    pub fn job(&self) -> &JobDir {
        &self.job
    }

    pub fn task(&self) -> &Job {
        &self.task
    }

    pub fn report(&self) -> &Report {
        &self.report
    }

    pub fn changes(&self) -> Vec<&Change> {
        self.report.done.iter().map(|done| &done.change).collect()
    }

    pub fn headline(&self) -> String {
        self.status().line()
    }

    pub fn status(&self) -> Background {
        Background::Ready {
            changes: self.report.changes(),
            title: self.task.title.clone(),
        }
    }

    pub fn discard(self) -> io::Result<()> {
        self.job.discard()
    }

    fn stale(&self) -> io::Result<Option<String>> {
        for original in [&self.task.document, &self.task.folder]
            .into_iter()
            .flatten()
        {
            if !original.unchanged()? {
                return Ok(Some(format!(
                    "{} changed since Carry copied it. Nothing was written.",
                    original.name
                )));
            }
        }
        for (original, hash) in [
            (&self.task.document, &self.report.document),
            (&self.task.folder, &self.report.folder),
        ] {
            if let Some(original) = original
                && Some(digest(&self.job.output().join(&original.name))?) != *hash
            {
                return Ok(Some(format!(
                    "The background copy of {} changed. Nothing was written.",
                    original.name
                )));
            }
        }
        Ok(None)
    }
}

fn swap(job: &Job, original: &Original, output: &Path) -> io::Result<bool> {
    let parent = original.path.parent().unwrap_or(Path::new("."));
    let staged = parent.join(format!(".{}.carry-{}", original.name, job.id));
    remove_tree(&staged)?;
    copy_tree(output, &staged)?;
    if !original.unchanged()? {
        remove_tree(&staged)?;
        return Ok(false);
    }
    let swapped = renameat_with(CWD, &staged, CWD, &original.path, RenameFlags::EXCHANGE);
    if let Err(error) = swapped {
        remove_tree(&staged)?;
        return Err(error.into());
    }
    remove_tree(&staged)?;
    Ok(true)
}

pub fn apply(ready: &Ready, confirm: impl FnOnce(&Ready) -> bool) -> io::Result<Applied> {
    if let Some(reason) = ready.stale()? {
        return Ok(Applied::Stale(reason));
    }
    if !confirm(ready) {
        return Ok(Applied::Declined);
    }
    if ready.report.operated.is_some() {
        return replayed(ready);
    }
    let task = &ready.task;
    let changes = ready
        .changes()
        .into_iter()
        .cloned()
        .collect::<Vec<Change>>();
    let mut applied = changes
        .iter()
        .map(|_| carry_agent::Applied::<String>::Skipped)
        .collect::<Vec<_>>();
    if let Some(document) = &task.document {
        let output = ready.job.output().join(&document.name);
        if !swap(task, document, &output)? {
            return Ok(Applied::Stale(format!(
                "{} changed just before the write. Nothing was written.",
                document.name
            )));
        }
        let held = Some(digest(&document.path)?) == ready.report.document;
        for (change, result) in changes.iter().zip(&mut applied) {
            if !matches!(change.target, Target::File { .. }) {
                *result = carry_agent::Applied::Outcome(if held {
                    Outcome::Verified
                } else {
                    Outcome::Unverified
                });
            }
        }
    }
    if let Some(folder) = &task.folder {
        let root = Root::open(&folder.path)?;
        let moves = changes
            .iter()
            .enumerate()
            .filter(|(_, change)| matches!(change.target, Target::File { .. }))
            .collect::<Vec<_>>();
        let mut bound = moves
            .iter()
            .map(|(_, change)| root.bind(change))
            .collect::<io::Result<Vec<_>>>()?;
        let mut steps = moves
            .iter()
            .zip(&mut bound)
            .map(|((_, change), moved)| (*change, moved as &mut dyn Adapter<Error = io::Error>))
            .collect::<Vec<_>>();
        let results = execute(&mut steps);
        let held = Some(digest(&folder.path)?) == ready.report.folder;
        for ((index, _), result) in moves.iter().zip(results) {
            applied[*index] = match result {
                carry_agent::Applied::Outcome(Outcome::Verified) if !held => {
                    carry_agent::Applied::Outcome(Outcome::Unverified)
                }
                carry_agent::Applied::Outcome(outcome) => carry_agent::Applied::Outcome(outcome),
                carry_agent::Applied::Failed(error) => {
                    carry_agent::Applied::Failed(error.to_string())
                }
                carry_agent::Applied::Skipped => carry_agent::Applied::Skipped,
            };
        }
    }
    Ok(Applied::Done(receipt(&changes, &applied)))
}

fn replayed(ready: &Ready) -> io::Result<Applied> {
    let task = &ready.task;
    let mut held = true;
    if let Some(document) = &task.document {
        let output = ready.job.output().join(&document.name);
        if !swap(task, document, &output)? {
            return Ok(Applied::Stale(format!(
                "{} changed just before the write. Nothing was written.",
                document.name
            )));
        }
        held &= Some(digest(&document.path)?) == ready.report.document;
    }
    if let Some(folder) = &task.folder {
        let output = ready.job.output().join(&folder.name);
        let inside = ready
            .report
            .diff
            .iter()
            .filter(|delta| delta.path().starts_with(&format!("{}/", folder.name)))
            .cloned()
            .collect::<Vec<_>>();
        diff::replay(&folder.path, &output, &folder.name, &inside, &task.id)?;
        held &= Some(digest(&folder.path)?) == ready.report.folder;
    }
    let deltas = &ready.report.diff;
    let mark = if held { "✓" } else { "!" };
    let title = match (held, deltas.len()) {
        (true, 1) => "Verified".to_owned(),
        (true, count) => format!("All {count} changes verified"),
        (false, _) => format!(
            "Check {}",
            [&task.document, &task.folder]
                .into_iter()
                .flatten()
                .map(|original| original.name.as_str())
                .collect::<Vec<_>>()
                .join(" and ")
        ),
    };
    Ok(Applied::Done(Receipt {
        title,
        lines: deltas
            .iter()
            .map(|delta| format!("{mark} {}", delta.line()))
            .collect(),
        verified: held,
    }))
}
