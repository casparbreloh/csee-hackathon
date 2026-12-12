use super::{Result, numbers::Numbers, operator, ui};
use carry_agent::{
    Adapter, Change,
    request::{Said, parse},
    table::Sheet,
};
use carry_desktop::{
    background::{
        self, Applied, Bench, Controls, JobDir, Layout, Operated, Progress, Ready, Task, Work,
        apply, describe, remove_tree,
        vm::{Lock, System, Vm},
    },
    island::waiting_line,
    shell::Recent,
};
use objc2::MainThreadMarker;
use objc2_app_kit::NSWorkspace;
use std::{
    error::Error,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LOCK_WAIT: Duration = Duration::from_secs(600);

#[derive(Default)]
struct Copy {
    numbers: Option<Numbers>,
}

impl Copy {
    fn numbers(&mut self) -> Result<&mut Numbers> {
        self.numbers
            .as_mut()
            .ok_or_else(|| "No document is open for this job".into())
    }
}

impl Adapter for Copy {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool> {
        self.numbers()?.current(change)
    }

    fn apply(&mut self, change: &Change) -> Result<bool> {
        self.numbers()?.apply(change)
    }

    fn apply_if(&mut self, change: &Change, current: &mut dyn FnMut() -> bool) -> Result<bool> {
        self.numbers()?.apply_if(change, current)
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        self.numbers()?.holds(change)
    }
}

impl Bench for Copy {
    fn open(&mut self, document: &Path) -> Result<()> {
        self.numbers = Some(Numbers::opened(document)?);
        Ok(())
    }

    fn table(&mut self, table: &str) -> Result<Vec<Vec<String>>> {
        self.numbers()?.grid(table)
    }

    fn close(&mut self) -> Result<()> {
        self.numbers()?.save_and_close()?;
        self.numbers = None;
        Ok(())
    }

    async fn operate(
        &mut self,
        goal: &str,
        places: &[PathBuf],
        controls: Controls<'_>,
    ) -> Result<Operated> {
        operator::goal(goal, places, controls).await
    }
}

pub(super) async fn guest(dir: &str) -> Result<()> {
    let job = JobDir::at(dir);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let local = std::env::temp_dir().join(format!("carry-job-{}-{stamp}", std::process::id()));
    let report = background::run(&job, &mut Copy::default(), &local, |progress| {
        println!(
            "Progress {}/{} · {}",
            progress.step, progress.of, progress.note
        );
    })
    .await;
    remove_tree(&local)?;
    let report = report?;
    println!(
        "Result: {} changes, {} left alone, verified {} in {} ms",
        report.done.len(),
        report.quiet.len(),
        report.verified(),
        report.millis
    );
    match report.error {
        Some(error) => Err(error.into()),
        None => Ok(()),
    }
}

fn lock_path() -> PathBuf {
    if let Some(path) = std::env::var_os("CARRY_VM_LOCK") {
        return PathBuf::from(path);
    }
    let common = std::env::current_exe().ok().and_then(|exe| {
        let output = Command::new("git")
            .arg("-C")
            .arg(exe.parent()?)
            .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim().to_owned()))
    });
    match common.as_deref().and_then(Path::parent) {
        Some(repo) => repo.join("target/vm.lock"),
        None => Layout::home()
            .map(|layout| layout.root().join("vm.lock"))
            .unwrap_or_else(|_| PathBuf::from("vm.lock")),
    }
}

pub(super) fn start(task: &Path) -> Result<JobDir> {
    create(&Task::load(task)?)
}

pub(super) fn create(task: &Task) -> Result<JobDir> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    let id = format!("{stamp}-{}", std::process::id());
    Ok(Layout::home()?.create(task, &id)?)
}

pub(super) fn goal(text: &str) -> Result<String> {
    match parse(text) {
        Said::Operate { goal } => Ok(goal),
        _ => Err("Start the request with \"do:\" or \"Carry, do …\"".into()),
    }
}

pub(super) fn vm_status() -> &'static str {
    let Ok(layout) = Layout::home() else {
        return "not configured";
    };
    match Vm::new(System, layout.root().to_owned(), lock_path()).running() {
        Ok(true) => "configured, running",
        Ok(false) => "configured, starts on the first task",
        Err(_) => "not configured",
    }
}

pub(super) struct Timing {
    pub(super) warm: Duration,
    pub(super) restarted: bool,
    pub(super) job: Duration,
}

pub(super) fn execute(
    job: &JobDir,
    mut seen: impl FnMut(&Progress),
    mut ask: impl FnMut(&str) -> Option<bool>,
) -> Result<Timing> {
    let layout = Layout::home()?;
    let mut vm = Vm::new(System, layout.root().to_owned(), lock_path());
    let warm = vm.ensure("carry-desktop --background", LOCK_WAIT)?;
    let lock = Lock::acquire(&vm.lock, "carry-desktop --background-job", LOCK_WAIT)?;
    let binary = layout.install(&std::env::current_exe()?)?;
    let args = [
        layout.guest(&binary)?,
        "--background-job".to_owned(),
        layout.guest(job.path())?,
    ];
    let started = Instant::now();
    let ip = warm.ip.clone();
    let operator = job
        .read()
        .is_ok_and(|task| matches!(task.work[..], [Work::Operator { .. }]));
    let env = if operator {
        carry_agent::forwarded()
    } else {
        Vec::new()
    };
    let running = thread::spawn(move || {
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        vm.guest_with(&ip, &args, &env)
    });
    let mut last = None;
    let mut asked = None;
    loop {
        let finished = running.is_finished();
        match job.asked() {
            Some(question) if asked.as_ref() != Some(&question) => {
                if let Some(go_on) = ask(&question) {
                    job.answer(go_on)?;
                }
                asked = Some(question);
            }
            Some(_) => {}
            None => asked = None,
        }
        if let Some(progress) = job.latest()
            && last.as_ref() != Some(&progress)
        {
            seen(&progress);
            last = Some(progress);
        }
        if finished {
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }
    let output = running.join().map_err(|_| "The guest run panicked")??;
    drop(lock);
    if job.report()?.is_none() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!("The guest wrote no result: {}", detail.trim()).into());
    }
    Ok(Timing {
        warm: warm.elapsed,
        restarted: warm.restarted,
        job: started.elapsed(),
    })
}

fn print_report(job: &JobDir) -> Result<()> {
    let report = job.report()?.ok_or("No result")?;
    for done in &report.done {
        println!(
            "  {:?} · {} · {}{}",
            done.check,
            done.change.app,
            describe(&done.change),
            done.error
                .as_deref()
                .map(|e| format!(" ({e})"))
                .unwrap_or_default()
        );
    }
    for item in &report.quiet {
        println!("  Left alone · {item}");
    }
    for delta in &report.diff {
        println!("  {}", delta.line());
    }
    if let Some(operated) = &report.operated {
        println!("  Operator · {} · {} steps", operated.stop, operated.steps);
    }
    if job.screen().is_file() {
        println!("  Final screenshot {}", job.screen().display());
    }
    if let Some(hash) = &report.document {
        println!("  Output document sha256 {hash}");
    }
    if let Some(hash) = &report.folder {
        println!("  Output folder sha256 {hash}");
    }
    if let Some(error) = &report.error {
        println!("  Error: {error}");
    }
    println!(
        "Result: {} changes, verified {}, guest {} ms",
        report.changes(),
        report.verified(),
        report.millis
    );
    Ok(())
}

pub(super) fn dry_run(task: &str) -> Result<()> {
    let job = run_job(task)?;
    println!(
        "Dry run: nothing offered or applied. Job kept at {}",
        job.path().display()
    );
    Ok(())
}

pub(super) fn ask(text: &str, folder: &str) -> Result<()> {
    let task = Task::operate(&goal(text)?, Path::new(folder))?;
    let job = run_created(create(&task)?)?;
    println!(
        "Not applied. Apply with --background-apply {} or discard with --background-discard",
        job.path().display()
    );
    Ok(())
}

fn run_job(task: &str) -> Result<JobDir> {
    run_created(start(Path::new(task))?)
}

fn run_created(job: JobDir) -> Result<JobDir> {
    let started = Instant::now();
    println!("Job {}", job.path().display());
    let timing = execute(
        &job,
        |progress| {
            println!("{} · {}", progress.status().line(), progress.note);
        },
        |question| {
            print!("{} [y/N] ", waiting_line(question));
            let _ = io::stdout().flush();
            let mut answer = String::new();
            let go_on = io::stdin().lock().read_line(&mut answer).is_ok()
                && answer.trim().eq_ignore_ascii_case("y");
            println!("Gate: {}", if go_on { "continue" } else { "stop" });
            Some(go_on)
        },
    )?;
    println!(
        "Timing · VM {} {} ms · job {} ms · total {} ms",
        if timing.restarted {
            "restarted with the share in"
        } else {
            "already warm, checked in"
        },
        timing.warm.as_millis(),
        timing.job.as_millis(),
        started.elapsed().as_millis()
    );
    print_report(&job)?;
    Ok(job)
}

fn settled(applied: &Applied) -> (bool, String) {
    match applied {
        Applied::Done(receipt) => {
            for line in &receipt.lines {
                println!("{line}");
            }
            (receipt.verified, receipt.title.clone())
        }
        Applied::Stale(reason) => (false, reason.clone()),
        Applied::Declined => (false, "Nothing was done.".into()),
    }
}

pub(super) fn confirm_in_terminal(dir: &str) -> Result<()> {
    let ready = Ready::load(JobDir::at(dir))?.ok_or("This job has no verified result to apply")?;
    let started = Instant::now();
    let applied = apply(&ready, |ready| {
        print!("{} · apply to the originals? [y/N] ", ready.headline());
        let _ = io::stdout().flush();
        let mut answer = String::new();
        io::stdin().lock().read_line(&mut answer).is_ok() && answer.trim().eq_ignore_ascii_case("y")
    })?;
    let (verified, title) = settled(&applied);
    println!("{title}");
    println!("Apply took {} ms", started.elapsed().as_millis());
    if verified {
        ready.discard()?;
        println!("Job removed");
    }
    Ok(())
}

pub(super) fn discard(dir: &str) -> Result<()> {
    JobDir::at(dir).discard()?;
    println!("Discarded {dir}");
    Ok(())
}

pub(super) enum Answer {
    Applied(Recent),
    Discarded,
    Kept(Box<Ready>),
}

fn front_app() -> Option<String> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.bundleIdentifier())
        .map(|id| id.to_string())
}

pub(super) fn accept(ready: &Ready) -> Result<Recent> {
    let started = Instant::now();
    let applied = apply(ready, |_| true)?;
    let (verified, title) = settled(&applied);
    println!("{title} · apply {} ms", started.elapsed().as_millis());
    if verified {
        ready.job().discard()?;
    }
    let lines = match applied {
        Applied::Done(receipt) => receipt.lines,
        _ => Vec::new(),
    };
    Ok(Recent {
        title,
        summary: format!("Background · {}", ready.task().title),
        lines,
        verified,
        at: Instant::now(),
    })
}

pub(super) fn offer(ready: Ready, mtm: MainThreadMarker) -> Result<Answer> {
    println!("{} · {}", ready.headline(), ready.task().title);
    let app = front_app().ok_or("No app is in front")?;
    let mut shown = ui::anchored(mtm);
    match shown.hold(&app, false, mtm)? {
        ui::Pick::Primary => {
            let recent = accept(&ready)?;
            shown.settle(recent.verified, ui::AfterTab::Stay, mtm);
            Ok(Answer::Applied(recent))
        }
        ui::Pick::Dismissed => {
            shown.close();
            ready.discard()?;
            println!("Discarded the background result");
            Ok(Answer::Discarded)
        }
        _ => {
            shown.close();
            Ok(Answer::Kept(Box::new(ready)))
        }
    }
}

pub(super) fn offer_once(task: &str, mtm: MainThreadMarker) -> Result<()> {
    let job = run_job(task)?;
    let Some(ready) = Ready::load(job)? else {
        println!("The background job did not verify, so nothing is offered");
        return Ok(());
    };
    if let Answer::Kept(_) = offer(ready, mtm)? {
        println!("Kept the result. Apply it later with --background-apply <job>");
    }
    Ok(())
}
