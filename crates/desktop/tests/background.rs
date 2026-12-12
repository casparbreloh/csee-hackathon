#![cfg(any(target_os = "macos", target_os = "linux"))]

use carry_agent::{
    Adapter, Change,
    table::{Edit, Sheet, Table},
};
use carry_desktop::{
    background::{
        Applied, Bench, Check, JobDir, Layout, Progress, Ready, Task, apply, run,
        vm::{Lock, Run, Vm},
    },
    shell::{Background, Shell},
};
use std::{
    cell::RefCell,
    error::Error,
    fs, io,
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::{ExitStatus, Output},
    rc::Rc,
    time::{Duration, Instant},
};

type Result<T = (), E = Box<dyn Error>> = std::result::Result<T, E>;

const SHEET: &str = "Request\tCategory\tQueue
R-101\tSoftware\tVendor review
R-102\tHardware\tPurchasing
R-103\tSoftware\t
R-104\tHardware\t
R-105\tFurniture\t
";

const ROUTINE: &str = r#"{
  "schema_version": 1,
  "workflow_id": "fictional-requests",
  "history": { "app": "Numbers", "table": "Requests", "facts": ["Category"] },
  "slots": [
    { "kind": "cells", "app": "Numbers",
      "columns": [{ "column": "Queue", "rule": { "fixed": ["Vendor review", "Purchasing"] } }] }
  ]
}"#;

struct Tsv {
    path: Option<PathBuf>,
    grid: Vec<Vec<String>>,
}

impl Tsv {
    fn new() -> Self {
        Self {
            path: None,
            grid: Vec::new(),
        }
    }
}

fn parse(text: &str) -> Vec<Vec<String>> {
    text.lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

impl Sheet for Tsv {
    type Error = Box<dyn Error>;

    fn grid(&mut self, _: &str) -> Result<Vec<Vec<String>>> {
        Ok(self.grid.clone())
    }

    fn write(&mut self, _: &str, edits: &[Edit]) -> Result<bool> {
        for edit in edits {
            self.grid[edit.row][edit.column].clone_from(&edit.value);
        }
        Ok(true)
    }
}

impl Adapter for Tsv {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool> {
        Table::new(self)
            .current(change)
            .map_err(|e| e.to_string().into())
    }

    fn apply(&mut self, change: &Change) -> Result<bool> {
        Table::new(self)
            .apply(change)
            .map_err(|e| e.to_string().into())
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        Table::new(self)
            .holds(change)
            .map_err(|e| e.to_string().into())
    }
}

impl Bench for Tsv {
    fn open(&mut self, document: &Path) -> Result {
        self.grid = parse(&fs::read_to_string(document)?);
        self.path = Some(document.to_owned());
        Ok(())
    }

    fn table(&mut self, _: &str) -> Result<Vec<Vec<String>>> {
        Ok(self.grid.clone())
    }

    fn close(&mut self) -> Result {
        let text = self
            .grid
            .iter()
            .map(|row| row.join("\t") + "\n")
            .collect::<String>();
        fs::write(self.path.as_ref().ok_or("nothing open")?, text)?;
        Ok(())
    }
}

struct Desk {
    _dir: tempfile::TempDir,
    root: PathBuf,
    document: PathBuf,
    folder: PathBuf,
    task: PathBuf,
}

fn moves() -> serde_json::Value {
    let one = |name: &str, to: &str| {
        serde_json::json!({"app": "Finder", "summary": format!("File {name}"),
            "target": {"kind": "file", "name": name, "from": "Inbox", "to": to}})
    };
    serde_json::json!([
        one("Scan-01.pdf", "Invoices"),
        one("Scan-02.pdf", "Receipts")
    ])
}

fn desk() -> Result<Desk> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("CarryWork");
    let originals = dir.path().join("Documents");
    let folder = originals.join("Scans");
    for sub in ["Inbox", "Invoices", "Receipts"] {
        fs::create_dir_all(folder.join(sub))?;
    }
    fs::write(
        folder.join("Inbox/Scan-01.pdf"),
        b"Fictional invoice scan\n",
    )?;
    fs::write(
        folder.join("Inbox/Scan-02.pdf"),
        b"Fictional receipt scan\n",
    )?;
    fs::write(folder.join("Inbox/Scan-03.pdf"), b"Fictional letter scan\n")?;
    let document = originals.join("Requests.numbers");
    fs::write(&document, SHEET)?;
    fs::write(originals.join("requests.routine.json"), ROUTINE)?;
    let task = originals.join("task.json");
    fs::write(
        &task,
        serde_json::to_vec(&serde_json::json!({
            "title": "Route fictional requests and file scans",
            "document": document,
            "folder": folder,
            "work": [
                {"kind": "routine", "routine": "requests.routine.json"},
                {"kind": "changes", "changes": moves()},
            ],
        }))?,
    )?;
    Ok(Desk {
        _dir: dir,
        root,
        document,
        folder,
        task,
    })
}

fn create(desk: &Desk) -> Result<JobDir> {
    let task = Task::load(&desk.task)?;
    Ok(Layout::new(&desk.root).create(&task, "job-1")?)
}

async fn worked(desk: &Desk) -> Result<(JobDir, Vec<Progress>)> {
    let job = create(desk)?;
    let mut seen = Vec::new();
    let local = tempfile::tempdir()?;
    run(&job, &mut Tsv::new(), local.path(), |progress| {
        seen.push(progress.clone())
    })
    .await?;
    Ok((job, seen))
}

fn sheet(path: &Path) -> Result<Vec<Vec<String>>> {
    Ok(parse(&fs::read_to_string(path)?))
}

#[test]
fn a_task_named_by_a_relative_path_records_absolute_originals() -> Result {
    let desk = desk()?;
    let mut task = serde_json::from_slice::<serde_json::Value>(&fs::read(&desk.task)?)?;
    task["document"] = "Requests.numbers".into();
    task["folder"] = "Scans".into();
    fs::write(&desk.task, serde_json::to_vec(&task)?)?;
    let up = std::env::current_dir()?
        .components()
        .skip(1)
        .map(|_| "..")
        .collect::<PathBuf>();
    let relative = up.join(desk.task.strip_prefix("/")?);
    assert!(relative.is_relative());
    let job = Layout::new(&desk.root).create(&Task::load(&relative)?, "job-1")?;
    let read = job.read()?;
    let document = read.document.ok_or("no document")?;
    let folder = read.folder.ok_or("no folder")?;
    assert!(document.path.is_absolute(), "{}", document.path.display());
    assert!(folder.path.is_absolute(), "{}", folder.path.display());
    assert_eq!(
        (document.path.canonicalize()?, folder.path.canonicalize()?),
        (desk.document.canonicalize()?, desk.folder.canonicalize()?)
    );
    Ok(())
}

#[test]
fn a_job_is_laid_out_with_its_task_and_copies_of_the_originals() -> Result {
    let desk = desk()?;
    let job = create(&desk)?;
    assert_eq!(job.path(), desk.root.join("jobs/job-1"));
    for entry in ["task.json", "input", "output"] {
        assert!(job.path().join(entry).exists(), "{entry} is missing");
    }
    assert!(!job.progress().exists() && !job.result().exists());
    assert_eq!(
        fs::read(job.input().join("Requests.numbers"))?,
        SHEET.as_bytes()
    );
    assert!(job.input().join("Scans/Inbox/Scan-03.pdf").is_file());
    let read = job.read()?;
    assert_eq!(read.id, "job-1");
    let document = read.document.as_ref().ok_or("no document")?;
    assert_eq!(document.path, desk.document);
    assert_eq!(document.name, "Requests.numbers");
    assert_eq!(document.hash.len(), 64);
    let folder = read.folder.as_ref().ok_or("no folder")?;
    assert_eq!(
        (folder.path.as_path(), folder.name.as_str()),
        (desk.folder.as_path(), "Scans")
    );
    let task = serde_json::from_slice::<serde_json::Value>(&fs::read(job.task())?)?;
    assert_eq!(
        task["work"][0]["routine"]["workflow_id"],
        "fictional-requests"
    );
    assert_eq!(
        fs::read_to_string(&desk.document)?,
        SHEET,
        "the original is untouched"
    );
    Ok(())
}

#[test]
fn cell_changes_without_a_document_are_refused() -> Result {
    let dir = tempfile::tempdir()?;
    let task = dir.path().join("task.json");
    fs::write(
        &task,
        r#"{"title": "No sheet", "work": [{"kind": "changes", "changes": [
            {"app": "Numbers", "summary": "Fill", "target": {"kind": "cells", "table": "Requests",
             "row": "R-103", "values": [{"column": "Queue", "value": "Purchasing"}]}}]}]}"#,
    )?;
    assert!(Task::load(&task).is_err());
    Ok(())
}

#[test]
fn progress_reads_the_last_complete_line() {
    let text = concat!(
        r#"{"step":0,"of":4,"note":"Opening Requests.numbers"}"#,
        "\n",
        r#"{"step":3,"of":4,"note":"R-104"}"#,
        "\nnot json\n",
        r#"{"step":4,"of""#,
    );
    let last = Progress::last(text).unwrap();
    assert_eq!((last.step, last.of, last.note.as_str()), (3, 4, "R-104"));
    assert_eq!(last.status().line(), "Background · step 3/4");
    assert_eq!(Progress::last("").map(|p| p.step), None);
}

#[tokio::test]
async fn the_guest_fills_the_copies_and_streams_progress() -> Result {
    let desk = desk()?;
    let (job, seen) = worked(&desk).await?;
    let output = sheet(&job.output().join("Requests.numbers"))?;
    assert_eq!(output[3][2], "Vendor review");
    assert_eq!(output[4][2], "Purchasing");
    assert_eq!(
        output[5][2], "",
        "no example for Furniture, so it stays empty"
    );
    assert!(job.output().join("Scans/Invoices/Scan-01.pdf").is_file());
    assert!(job.output().join("Scans/Inbox/Scan-03.pdf").is_file());
    assert_eq!(
        fs::read_to_string(&desk.document)?,
        SHEET,
        "original untouched"
    );
    assert!(
        desk.folder.join("Inbox/Scan-01.pdf").is_file(),
        "original untouched"
    );
    let steps = seen.iter().map(|p| (p.step, p.of)).collect::<Vec<_>>();
    assert_eq!(steps.first(), Some(&(0, 5)));
    assert_eq!(steps.last(), Some(&(5, 5)));
    let written = Progress::last(&fs::read_to_string(job.progress())?).unwrap();
    assert_eq!((written.step, written.of), (5, 5));
    Ok(())
}

#[tokio::test]
async fn a_verified_result_becomes_an_offer() -> Result {
    let desk = desk()?;
    let (job, _) = worked(&desk).await?;
    let ready = Ready::load(job)?.ok_or("no offer")?;
    assert_eq!(ready.changes().len(), 4);
    assert!(
        ready
            .report()
            .done
            .iter()
            .all(|d| d.check == Check::Verified)
    );
    assert_eq!(ready.headline(), "4 changes ready · ⇥ tab");
    assert_eq!(
        ready.status(),
        Background::Ready {
            changes: 4,
            title: "Route fictional requests and file scans".into()
        }
    );
    Ok(())
}

#[tokio::test]
async fn a_failed_job_is_not_offered() -> Result {
    let desk = desk()?;
    let job = create(&desk)?;
    fs::remove_file(job.input().join("Requests.numbers"))?;
    let local = tempfile::tempdir()?;
    let report = run(&job, &mut Tsv::new(), local.path(), |_| {}).await?;
    assert!(report.error.is_some());
    assert!(Ready::load(job)?.is_none());
    Ok(())
}

#[tokio::test]
async fn the_first_change_that_fails_in_the_copy_stops_the_job() -> Result {
    let desk = desk()?;
    let one = |name: &str, to: &str| {
        serde_json::json!({"app": "Finder", "summary": format!("File {name}"),
            "target": {"kind": "file", "name": name, "from": "Inbox", "to": to}})
    };
    fs::write(
        &desk.task,
        serde_json::to_vec(&serde_json::json!({
            "title": "File fictional scans",
            "folder": desk.folder,
            "work": [{"kind": "changes", "changes": [
                one("Scan-01.pdf", "Invoices"),
                one("Scan-404.pdf", "Receipts"),
                one("Scan-02.pdf", "Receipts"),
            ]}],
        }))?,
    )?;
    let job = create(&desk)?;
    let local = tempfile::tempdir()?;
    let report = run(&job, &mut Tsv::new(), local.path(), |_| {}).await?;
    let checks = report
        .done
        .iter()
        .map(|done| done.check)
        .collect::<Vec<_>>();
    assert_eq!(checks.len(), 2, "{checks:?}");
    assert_eq!(checks[0], Check::Verified);
    assert_ne!(checks[1], Check::Verified);
    assert!(
        report
            .error
            .as_deref()
            .unwrap_or("")
            .contains("Scan-404.pdf")
    );
    assert!(
        !job.output().join("Scans").exists(),
        "a failed job writes no output"
    );
    assert!(Ready::load(job)?.is_none());
    assert!(desk.folder.join("Inbox/Scan-01.pdf").is_file());
    Ok(())
}

#[test]
fn a_build_is_installed_once_by_content_and_only_the_two_newest_stay() -> Result {
    let desk = desk()?;
    let layout = Layout::new(&desk.root);
    let builds = tempfile::tempdir()?;
    let mut installed = Vec::new();
    for (at, bytes) in [(1, "fictional build one"), (2, "fictional build two")] {
        let build = builds.path().join(format!("carry-desktop-{at}"));
        fs::write(&build, bytes)?;
        let target = layout.install(&build)?;
        fs::File::options()
            .write(true)
            .open(&target)?
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(at))?;
        installed.push(target);
    }
    let again = builds.path().join("carry-desktop-1");
    assert_eq!(
        layout.install(&again)?,
        installed[0],
        "the same bytes reuse their build"
    );
    let name = installed[0].file_name().ok_or("no name")?.to_string_lossy();
    assert_eq!(name.len(), "carry-desktop-".len() + 16, "{name}");
    assert_ne!(installed[0], installed[1]);
    let third = builds.path().join("carry-desktop-3");
    fs::write(&third, "fictional build three")?;
    let newest = layout.install(&third)?;
    let mut kept = fs::read_dir(layout.bin())?
        .map(|entry| Ok(entry?.path()))
        .collect::<io::Result<Vec<_>>>()?;
    kept.sort();
    let mut expected = vec![installed[1].clone(), newest];
    expected.sort();
    assert_eq!(kept, expected, "the oldest build is removed");
    Ok(())
}

#[test]
fn guest_paths_map_into_the_share_and_outside_paths_are_refused() -> Result {
    let desk = desk()?;
    let layout = Layout::new(&desk.root);
    let job = layout.job("job-7");
    assert_eq!(
        layout.guest(job.path())?,
        "/Volumes/My Shared Files/carry/jobs/job-7"
    );
    assert!(layout.guest(&desk.document).is_err());
    Ok(())
}

#[tokio::test]
async fn tab_applies_to_unchanged_originals_and_reads_back() -> Result {
    let desk = desk()?;
    let (job, _) = worked(&desk).await?;
    let output = fs::read(job.output().join("Requests.numbers"))?;
    let ready = Ready::load(job)?.ok_or("no offer")?;
    let mut asked = 0;
    let Applied::Done(receipt) = apply(&ready, |_| {
        asked += 1;
        true
    })?
    else {
        panic!("expected the changes to apply");
    };
    assert_eq!(asked, 1);
    assert!(receipt.verified, "{receipt:?}");
    assert_eq!(receipt.lines.len(), 4);
    assert_eq!(fs::read(&desk.document)?, output);
    assert_eq!(sheet(&desk.document)?[3][2], "Vendor review");
    assert!(desk.folder.join("Invoices/Scan-01.pdf").is_file());
    assert!(desk.folder.join("Receipts/Scan-02.pdf").is_file());
    assert!(!desk.folder.join("Inbox/Scan-01.pdf").exists());
    assert!(desk.folder.join("Inbox/Scan-03.pdf").is_file());
    let leftovers = fs::read_dir(desk.document.parent().unwrap())?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains("carry"))
        .count();
    assert_eq!(leftovers, 0, "the swap leaves no temporary file");
    Ok(())
}

#[tokio::test]
async fn an_edited_original_turns_amber_and_nothing_is_written() -> Result {
    let desk = desk()?;
    let (job, _) = worked(&desk).await?;
    let edited = SHEET.replace("R-105\tFurniture\t", "R-105\tFurniture\tPurchasing");
    fs::write(&desk.document, &edited)?;
    let ready = Ready::load(job)?.ok_or("no offer")?;
    let mut asked = false;
    let applied = apply(&ready, |_| {
        asked = true;
        true
    })?;
    assert!(matches!(applied, Applied::Stale(_)), "{applied:?}");
    assert!(!asked, "a stale offer never asks");
    assert_eq!(fs::read_to_string(&desk.document)?, edited);
    assert!(desk.folder.join("Inbox/Scan-01.pdf").is_file());
    Ok(())
}

#[tokio::test]
async fn a_replaced_original_with_the_same_bytes_is_stale_too() -> Result {
    let desk = desk()?;
    let (job, _) = worked(&desk).await?;
    let ready = Ready::load(job)?.ok_or("no offer")?;
    fs::remove_file(&desk.document)?;
    fs::write(&desk.document, SHEET)?;
    assert!(matches!(apply(&ready, |_| true)?, Applied::Stale(_)));
    assert_eq!(fs::read_to_string(&desk.document)?, SHEET);
    assert!(desk.folder.join("Inbox/Scan-02.pdf").is_file());
    Ok(())
}

#[tokio::test]
async fn a_moved_file_in_the_original_folder_is_stale() -> Result {
    let desk = desk()?;
    let (job, _) = worked(&desk).await?;
    let ready = Ready::load(job)?.ok_or("no offer")?;
    fs::rename(
        desk.folder.join("Inbox/Scan-03.pdf"),
        desk.folder.join("Receipts/Scan-03.pdf"),
    )?;
    assert!(matches!(apply(&ready, |_| true)?, Applied::Stale(_)));
    assert_eq!(fs::read_to_string(&desk.document)?, SHEET);
    assert!(desk.folder.join("Inbox/Scan-01.pdf").is_file());
    Ok(())
}

#[tokio::test]
async fn declining_writes_nothing_and_discard_cleans_up() -> Result {
    let desk = desk()?;
    let (job, _) = worked(&desk).await?;
    let path = job.path().to_owned();
    let ready = Ready::load(job)?.ok_or("no offer")?;
    assert!(matches!(apply(&ready, |_| false)?, Applied::Declined));
    assert_eq!(fs::read_to_string(&desk.document)?, SHEET);
    ready.discard()?;
    assert!(!path.exists());
    assert!(desk.root.join("jobs").is_dir());
    assert_eq!(fs::read_to_string(&desk.document)?, SHEET);
    assert!(desk.folder.join("Inbox/Scan-01.pdf").is_file());
    Ok(())
}

#[test]
fn the_shell_shows_background_progress_next_to_watching() {
    let mut shell = Shell::new(true);
    let now = Instant::now();
    shell.background(Some(Background::Running { step: 4, of: 12 }));
    assert_eq!(shell.headline(now), "Watching · Background · step 4/12");
    assert_eq!(shell.job(), Some(&Background::Running { step: 4, of: 12 }));
    shell.background(Some(Background::Ready {
        changes: 12,
        title: "Route requests".into(),
    }));
    assert_eq!(shell.headline(now), "Watching · 12 changes ready · ⇥ tab");
    shell.background(None);
    assert_eq!(shell.headline(now), "Watching for an offer");
}

#[derive(Default)]
struct World {
    running: bool,
    shared: bool,
    calls: Vec<String>,
    locked_during: Vec<(String, bool)>,
    fed: Vec<u8>,
}

struct Fake {
    world: Rc<RefCell<World>>,
    lock: PathBuf,
}

fn output(code: i32, stdout: &str) -> Output {
    Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: stdout.as_bytes().to_vec(),
        stderr: Vec::new(),
    }
}

impl Run for Fake {
    fn output(&mut self, program: &str, args: &[String]) -> io::Result<Output> {
        let mut world = self.world.borrow_mut();
        let line = format!("{program} {}", args.join(" "));
        world.calls.push(line.clone());
        let locked = self.lock.join("owner").is_file();
        Ok(match (program, args.first().map(String::as_str)) {
            ("tart", Some("list")) => output(
                0,
                &format!(
                    r#"[{{"Name":"carry-play","State":"{}","Running":{}}}]"#,
                    if world.running { "running" } else { "stopped" },
                    world.running
                ),
            ),
            ("tart", Some("stop")) => {
                world.locked_during.push(("stop".into(), locked));
                world.running = false;
                world.shared = false;
                output(0, "")
            }
            ("tart", Some("ip")) if world.running => output(0, "192.0.2.7\n"),
            ("tart", Some("ip")) => output(1, ""),
            ("ssh", _) => output(if world.shared { 0 } else { 1 }, ""),
            _ => output(1, ""),
        })
    }

    fn feed(&mut self, program: &str, args: &[String], input: &[u8]) -> io::Result<Output> {
        self.world.borrow_mut().fed.extend_from_slice(input);
        self.output(program, args)
    }

    fn detach(&mut self, program: &str, args: &[String], _: &Path) -> io::Result<()> {
        let mut world = self.world.borrow_mut();
        world.calls.push(format!("{program} {}", args.join(" ")));
        let locked = self.lock.join("owner").is_file();
        world.locked_during.push(("run".into(), locked));
        world.running = true;
        world.shared = true;
        Ok(())
    }
}

fn vm(dir: &Path, world: &Rc<RefCell<World>>) -> Vm<Fake> {
    let lock = dir.join("vm.lock");
    Vm::new(
        Fake {
            world: world.clone(),
            lock: lock.clone(),
        },
        dir.join("CarryWork"),
        lock,
    )
}

#[test]
fn a_vm_without_the_share_restarts_only_while_holding_the_lock() -> Result {
    let dir = tempfile::tempdir()?;
    let world = Rc::new(RefCell::new(World {
        running: true,
        ..World::default()
    }));
    let warm = vm(dir.path(), &world).ensure("test", Duration::from_secs(1))?;
    assert!(warm.restarted);
    let world = world.borrow();
    assert_eq!(
        world.locked_during,
        [("stop".to_owned(), true), ("run".to_owned(), true)]
    );
    let run = world
        .calls
        .iter()
        .find(|call| call.starts_with("tart run"))
        .unwrap();
    assert!(run.contains("--no-graphics"));
    assert!(run.contains(&format!(
        "--dir=carry:{}",
        dir.path().join("CarryWork").display()
    )));
    assert!(!dir.path().join("vm.lock").exists(), "the lock is released");
    Ok(())
}

#[test]
fn a_warm_vm_with_the_share_is_reused_without_the_lock() -> Result {
    let dir = tempfile::tempdir()?;
    let world = Rc::new(RefCell::new(World {
        running: true,
        shared: true,
        ..World::default()
    }));
    let other = Lock::acquire(&dir.path().join("vm.lock"), "island run", Duration::ZERO)?;
    let warm = vm(dir.path(), &world).ensure("test", Duration::ZERO)?;
    assert!(!warm.restarted);
    assert!(world.borrow().locked_during.is_empty());
    drop(other);
    Ok(())
}

#[test]
fn a_restart_waits_for_another_holder_and_never_runs_without_the_lock() -> Result {
    let dir = tempfile::tempdir()?;
    let world = Rc::new(RefCell::new(World {
        running: true,
        ..World::default()
    }));
    let other = Lock::acquire(&dir.path().join("vm.lock"), "island run", Duration::ZERO)?;
    let refused = vm(dir.path(), &world).ensure("test", Duration::from_millis(50));
    assert!(refused.is_err());
    assert!(world.borrow().locked_during.is_empty(), "nothing restarted");
    assert!(world.borrow().running);
    drop(other);
    assert!(!dir.path().join("vm.lock").exists());
    Ok(())
}

#[test]
fn guest_commands_run_as_the_gui_user_with_each_argument_quoted() -> Result {
    let dir = tempfile::tempdir()?;
    let world = Rc::new(RefCell::new(World {
        running: true,
        shared: true,
        ..World::default()
    }));
    let mut vm = vm(dir.path(), &world);
    let ran = vm.guest(
        "192.0.2.7",
        &[
            "/Volumes/My Shared Files/carry/bin/carry-desktop-0123",
            "--background-job",
            "/Volumes/My Shared Files/carry/jobs/Bob's job",
        ],
    )?;
    assert!(ran.status.success());
    let call = world.borrow().calls.last().cloned().ok_or("no call")?;
    assert!(call.starts_with("ssh "), "{call}");
    assert!(call.contains(" admin@192.0.2.7 "), "{call}");
    assert!(
        call.ends_with(
            "sudo -n launchctl asuser 501 sudo -n -u admin env HOME=/Users/admin \
             '/Volumes/My Shared Files/carry/bin/carry-desktop-0123' '--background-job' \
             '/Volumes/My Shared Files/carry/jobs/Bob'\\''s job'"
        ),
        "{call}"
    );
    Ok(())
}

#[test]
fn secrets_reach_the_guest_over_stdin_and_never_on_the_command_line() -> Result {
    let dir = tempfile::tempdir()?;
    let world = Rc::new(RefCell::new(World {
        running: true,
        shared: true,
        ..World::default()
    }));
    let mut vm = vm(dir.path(), &world);
    let key = "sk-fictional-0000";
    let ran = vm.guest_with(
        "192.0.2.7",
        &[
            "/Volumes/My Shared Files/carry/bin/carry-desktop-0123",
            "--background-job",
            "/j",
        ],
        &[
            ("OPENAI_API_KEY", key.to_owned()),
            ("CARRY_MODEL", "gpt-fictional".to_owned()),
        ],
    )?;
    assert!(ran.status.success());
    let world = world.borrow();
    let call = world.calls.last().cloned().ok_or("no call")?;
    assert!(!call.contains(key), "{call}");
    assert!(call.contains("read -r v0; read -r v1;"), "{call}");
    assert!(call.contains("OPENAI_API_KEY=\"$v0\""), "{call}");
    assert!(call.contains("CARRY_MODEL=\"$v1\""), "{call}");
    assert!(
        call.ends_with(
            "env HOME=/Users/admin \"$@\" '/Volumes/My Shared Files/carry/bin/carry-desktop-0123' \
             '--background-job' '/j'"
        ),
        "{call}"
    );
    assert_eq!(world.fed, format!("{key}\ngpt-fictional\n").into_bytes());
    Ok(())
}
