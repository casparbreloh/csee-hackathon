#![cfg(any(target_os = "macos", target_os = "linux"))]

use carry_agent::{Adapter, Change};
use carry_desktop::{
    background::{
        Applied, Bench, Controls, Delta, JobDir, Layout, Operated, Progress, Ready, Task, apply,
        diff, digest, run,
    },
    island::{Island, Turn, View, waiting_line, working_line},
    shell::Background,
};
use std::{
    error::Error,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

type Result<T = (), E = Box<dyn Error>> = std::result::Result<T, E>;

const GOAL: &str =
    "rename the three scans in Inbox to their invoice numbers and move them to Invoices";
const SCANS: [(&str, &str, &str); 3] = [
    (
        "Scan-01.pdf",
        "INV-4101.pdf",
        "Fictional invoice INV-4101 from Heron Paper\n",
    ),
    (
        "Scan-02.pdf",
        "INV-4102.pdf",
        "Fictional invoice INV-4102 from Lark Inks\n",
    ),
    (
        "Scan-03.pdf",
        "INV-4103.pdf",
        "Fictional invoice INV-4103 from Moth Wax\n",
    ),
];

enum Script {
    File,
    Unfinished,
    Nothing,
    Form,
    Sheet,
    UntilStopped,
    Gate,
}

struct Guest {
    script: Script,
    goals: Vec<String>,
    places: Vec<PathBuf>,
}

impl Guest {
    fn new(script: Script) -> Self {
        Self {
            script,
            goals: Vec::new(),
            places: Vec::new(),
        }
    }
}

impl Adapter for Guest {
    type Error = Box<dyn Error>;

    fn current(&mut self, _: &Change) -> Result<bool> {
        Err("the operator guest has no adapter".into())
    }

    fn apply(&mut self, _: &Change) -> Result<bool> {
        Err("the operator guest has no adapter".into())
    }

    fn holds(&mut self, _: &Change) -> Result<bool> {
        Err("the operator guest has no adapter".into())
    }
}

fn tsv(path: &Path) -> Option<Vec<(String, Vec<Vec<String>>)>> {
    (path.extension()? == "tsv").then(|| {
        let text = fs::read_to_string(path).ok()?;
        Some(vec![(
            "Requests".to_owned(),
            text.lines()
                .map(|line| line.split('\t').map(str::to_owned).collect())
                .collect(),
        )])
    })?
}

impl Bench for Guest {
    fn open(&mut self, _: &Path) -> Result {
        Ok(())
    }

    fn table(&mut self, _: &str) -> Result<Vec<Vec<String>>> {
        Err("no table".into())
    }

    fn close(&mut self) -> Result {
        Ok(())
    }

    fn tables(&mut self, document: &Path) -> Result<Option<Vec<(String, Vec<Vec<String>>)>>> {
        Ok(tsv(document))
    }

    async fn operate(
        &mut self,
        goal: &str,
        places: &[PathBuf],
        controls: Controls<'_>,
    ) -> Result<Operated> {
        let Controls {
            seen,
            stop,
            mut ask,
        } = controls;
        self.goals.push(goal.to_owned());
        self.places = places.to_vec();
        let place = &places[0];
        let steps = std::cell::Cell::new(0);
        let mut step = |note: &str| {
            steps.set(steps.get() + 1);
            seen(note);
        };
        match self.script {
            Script::File => {
                for (scan, invoice, _) in SCANS {
                    fs::rename(
                        place.join("Inbox").join(scan),
                        place.join("Invoices").join(invoice),
                    )?;
                    step(&format!("rename {scan}"));
                }
                fs::write(place.join("Inbox/.DS_Store"), b"finder noise")?;
            }
            Script::Form => {
                let form = place.join("requests-form/R-301.json");
                let text = fs::read_to_string(&form)?
                    .replace("\"Supplier\": \"\"", "\"Supplier\": \"Heron Paper\"")
                    .replace("\"Category\": \"\"", "\"Category\": \"Stationery\"")
                    .replace("\"Owner\": \"\"", "\"Owner\": \"Wren Ashby\"");
                fs::write(form, text)?;
                step("set Supplier");
                step("press Save");
            }
            Script::Sheet => {
                let sheet = place.join("Requests.tsv");
                let text = fs::read_to_string(&sheet)?
                    .replace("R-302\tHardware\t", "R-302\tHardware\tPurchasing");
                fs::write(sheet, text)?;
                step("type Purchasing");
            }
            Script::Unfinished => {
                fs::remove_file(place.join("Inbox/Scan-01.pdf"))?;
                step("press Delete");
                return Ok(Operated {
                    finished: false,
                    stop: "Step limit reached. Nothing claimed.".into(),
                    steps: steps.get(),
                    screenshot: None,
                });
            }
            Script::Nothing => step("look"),
            Script::Gate => {
                let form = place.join("requests-form/R-301.json");
                if !ask("Send this email?") {
                    step("stopped at the gate");
                    return Ok(Operated {
                        finished: false,
                        stop: "Stopped. Nothing claimed.".into(),
                        steps: steps.get(),
                        screenshot: None,
                    });
                }
                let text =
                    fs::read_to_string(&form)?.replace("\"Owner\": \"\"", "\"Owner\": \"Sent\"");
                fs::write(form, text)?;
                step("press Send");
            }
            Script::UntilStopped => {
                while !stop() {
                    if steps.get() > 3 {
                        return Err("the stop request never arrived".into());
                    }
                    step("wait");
                }
                return Ok(Operated {
                    finished: false,
                    stop: "Stopped. Nothing claimed.".into(),
                    steps: steps.get(),
                    screenshot: None,
                });
            }
        }
        Ok(Operated {
            finished: true,
            stop: "Done".into(),
            steps: steps.get(),
            screenshot: Some(b"\xff\xd8fictional jpeg\xff\xd9".to_vec()),
        })
    }
}

struct Office {
    _dir: tempfile::TempDir,
    root: PathBuf,
    folder: PathBuf,
}

fn office() -> Result<Office> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("CarryWork");
    let folder = dir.path().join("Documents/Paperwork");
    for sub in ["Inbox", "Invoices", "requests-form"] {
        fs::create_dir_all(folder.join(sub))?;
    }
    for (scan, _, text) in SCANS {
        fs::write(folder.join("Inbox").join(scan), text)?;
    }
    fs::write(
        folder.join("Invoices/INV-4000.pdf"),
        "Fictional older invoice\n",
    )?;
    fs::write(
        folder.join("R-301.txt"),
        "R-301 · Supplier Heron Paper · Category Stationery · Owner Wren Ashby\n",
    )?;
    fs::write(
        folder.join("requests-form/R-301.json"),
        "{\n  \"Request\": \"R-301\",\n  \"Supplier\": \"\",\n  \"Category\": \"\",\n  \"Owner\": \"\"\n}\n",
    )?;
    fs::write(
        folder.join("Requests.tsv"),
        "Request\tCategory\tQueue\nR-301\tSoftware\tVendor review\nR-302\tHardware\t\n",
    )?;
    Ok(Office {
        _dir: dir,
        root,
        folder,
    })
}

async fn operated(office: &Office, script: Script) -> Result<(JobDir, Guest, Vec<Progress>)> {
    let task = Task::operate(GOAL, &office.folder)?;
    let job = Layout::new(&office.root).create(&task, "job-op")?;
    let mut guest = Guest::new(script);
    let local = tempfile::tempdir()?;
    let mut seen = Vec::new();
    run(&job, &mut guest, local.path(), |progress| {
        seen.push(progress.clone())
    })
    .await?;
    Ok((job, guest, seen))
}

fn lines(ready: &Ready) -> Vec<String> {
    ready.report().diff.iter().map(Delta::line).collect()
}

#[test]
fn an_operator_task_copies_the_folder_and_records_the_goal() -> Result {
    let office = office()?;
    let task = Task::operate(GOAL, &office.folder)?;
    assert_eq!(task.title, GOAL);
    let job = Layout::new(&office.root).create(&task, "job-op")?;
    let record: serde_json::Value = serde_json::from_slice(&fs::read(job.task())?)?;
    assert_eq!(
        record["work"],
        serde_json::json!([{"kind": "operator", "goal": GOAL}])
    );
    assert_eq!(
        record["folder"]["path"],
        office.folder.display().to_string()
    );
    assert_eq!(
        fs::read_to_string(job.input().join("Paperwork/Inbox/Scan-02.pdf"))?,
        SCANS[1].2
    );
    Ok(())
}

#[test]
fn an_operator_task_needs_a_goal_a_place_and_no_other_work() -> Result {
    let office = office()?;
    assert!(Task::operate("   ", &office.folder).is_err());
    assert!(Task::operate(&"x".repeat(501), &office.folder).is_err());
    assert!(Task::operate(GOAL, &office.folder.join("missing")).is_err());
    let write = |name: &str, value: serde_json::Value| -> Result<PathBuf> {
        let path = office.folder.join(name);
        fs::write(&path, serde_json::to_vec(&value)?)?;
        Ok(path)
    };
    let placeless = write(
        "placeless.json",
        serde_json::json!({"title": "t", "work": [{"kind": "operator", "goal": GOAL}]}),
    )?;
    assert!(Task::load(&placeless).is_err());
    let mixed = write(
        "mixed.json",
        serde_json::json!({"title": "t", "folder": ".", "work": [
            {"kind": "operator", "goal": GOAL},
            {"kind": "changes", "changes": []}
        ]}),
    )?;
    assert!(Task::load(&mixed).is_err());
    Ok(())
}

#[test]
fn a_huge_folder_is_refused_before_anything_is_copied() -> Result {
    let office = office()?;
    let crowd = office.folder.join("Crowd");
    fs::create_dir(&crowd)?;
    for index in 0..2_001 {
        fs::write(crowd.join(format!("note-{index}.txt")), "x")?;
    }
    let refused = Task::operate(GOAL, &office.folder)
        .err()
        .ok_or("accepted")?;
    assert!(refused.to_string().contains("too large"), "{refused}");
    Ok(())
}

#[tokio::test]
async fn the_guest_operates_on_copies_and_reports_a_diff_with_a_screenshot() -> Result {
    let office = office()?;
    let before = digest(&office.folder)?;
    let (job, guest, seen) = operated(&office, Script::File).await?;
    assert_eq!(guest.goals, [GOAL]);
    assert!(
        !guest.places[0].starts_with(job.path()),
        "the guest works on a local copy"
    );
    assert_eq!(digest(&office.folder)?, before, "the original is untouched");
    let steps = seen
        .iter()
        .filter(|progress| progress.step > 0)
        .map(|progress| (progress.step, progress.note.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        steps,
        [
            (1, "rename Scan-01.pdf"),
            (2, "rename Scan-02.pdf"),
            (3, "rename Scan-03.pdf")
        ]
    );
    assert_eq!(fs::read(job.screen())?, b"\xff\xd8fictional jpeg\xff\xd9");
    let ready = Ready::load(job.clone())?.ok_or("a finished run with changes is offered")?;
    assert_eq!(
        lines(&ready),
        [
            "Move Scan-01.pdf → Invoices/INV-4101.pdf",
            "Move Scan-02.pdf → Invoices/INV-4102.pdf",
            "Move Scan-03.pdf → Invoices/INV-4103.pdf",
        ]
    );
    assert_eq!(ready.headline(), "3 changes ready · ⇥ tab");
    assert_eq!(
        ready.report().diff[0],
        Delta::Moved {
            from: "Paperwork/Inbox/Scan-01.pdf".into(),
            to: "Paperwork/Invoices/INV-4101.pdf".into(),
        }
    );
    assert_eq!(
        Some(digest(&job.output().join("Paperwork"))?),
        ready.report().folder
    );
    Ok(())
}

#[tokio::test]
async fn edited_text_and_changed_cells_show_as_lines_and_cells() -> Result {
    let office = office()?;
    let (job, _, _) = operated(&office, Script::Form).await?;
    let ready = Ready::load(job)?.ok_or("offered")?;
    assert_eq!(
        ready.report().diff,
        [Delta::Edited {
            path: "Paperwork/requests-form/R-301.json".into(),
            removed: vec![
                "  \"Supplier\": \"\",".into(),
                "  \"Category\": \"\",".into(),
                "  \"Owner\": \"\"".into(),
            ],
            added: vec![
                "  \"Supplier\": \"Heron Paper\",".into(),
                "  \"Category\": \"Stationery\",".into(),
                "  \"Owner\": \"Wren Ashby\"".into(),
            ],
        }]
    );
    assert_eq!(ready.headline(), "3 changes ready · ⇥ tab");
    let office = self::office()?;
    let (job, _, _) = operated(&office, Script::Sheet).await?;
    let ready = Ready::load(job)?.ok_or("offered")?;
    assert_eq!(
        lines(&ready),
        ["Set R-302 · Queue → Purchasing in Requests.tsv"]
    );
    assert_eq!(ready.headline(), "1 change ready · ⇥ tab");
    Ok(())
}

#[test]
fn diff_pairs_moves_by_content_and_names_added_removed_and_folders() -> Result {
    let dir = tempfile::tempdir()?;
    let (before, after) = (
        dir.path().join("before/Desk"),
        dir.path().join("after/Desk"),
    );
    fs::create_dir_all(before.join("Old"))?;
    fs::create_dir_all(after.join("New"))?;
    fs::write(before.join("Old/a.txt"), "same bytes\n")?;
    fs::write(after.join("New/b.txt"), "same bytes\n")?;
    fs::write(before.join("gone.bin"), [0u8, 1, 2])?;
    fs::write(after.join("fresh.bin"), [9u8, 8, 7])?;
    fs::write(before.join("photo.jpg"), [0u8, 0, 1])?;
    fs::write(after.join("photo.jpg"), [0u8, 0, 2])?;
    let deltas = diff(
        &dir.path().join("before"),
        &dir.path().join("after"),
        &mut |_| None,
    )?;
    assert_eq!(
        deltas,
        [
            Delta::Moved {
                from: "Desk/Old/a.txt".into(),
                to: "Desk/New/b.txt".into()
            },
            Delta::Removed {
                path: "Desk/gone.bin".into()
            },
            Delta::Added {
                path: "Desk/fresh.bin".into()
            },
            Delta::Replaced {
                path: "Desk/photo.jpg".into()
            },
            Delta::Folder {
                path: "Desk/Old".into(),
                added: false
            },
            Delta::Folder {
                path: "Desk/New".into(),
                added: true
            },
        ]
    );
    Ok(())
}

#[tokio::test]
async fn an_unfinished_or_empty_run_is_not_offered() -> Result {
    let office = office()?;
    let (job, _, _) = operated(&office, Script::Unfinished).await?;
    assert!(Ready::load(job.clone())?.is_none());
    let report = job.report()?.ok_or("a report")?;
    assert_eq!(
        report.error.as_deref(),
        Some("Step limit reached. Nothing claimed.")
    );
    assert!(report.diff.is_empty(), "an unfinished run reports no diff");
    let office = self::office()?;
    let (job, _, _) = operated(&office, Script::Nothing).await?;
    assert!(Ready::load(job.clone())?.is_none(), "no changes, no offer");
    Ok(())
}

#[tokio::test]
async fn esc_on_the_host_stops_the_guest_operator() -> Result {
    let office = office()?;
    let task = Task::operate(GOAL, &office.folder)?;
    let job = Layout::new(&office.root).create(&task, "job-stop")?;
    assert!(!job.stopping());
    job.stop()?;
    assert!(job.stopping());
    let local = tempfile::tempdir()?;
    let report = run(
        &job,
        &mut Guest::new(Script::UntilStopped),
        local.path(),
        |_| {},
    )
    .await?;
    assert_eq!(report.error.as_deref(), Some("Stopped. Nothing claimed."));
    assert!(Ready::load(job)?.is_none());
    Ok(())
}

#[tokio::test]
async fn tab_replays_the_diff_in_place_and_reads_the_folder_back() -> Result {
    let office = office()?;
    let inode = fs::metadata(office.folder.join("Inbox/Scan-02.pdf"))?.ino();
    let folder = fs::metadata(&office.folder)?.ino();
    let (job, _, _) = operated(&office, Script::File).await?;
    let ready = Ready::load(job.clone())?.ok_or("offered")?;
    let Applied::Done(receipt) = apply(&ready, |_| true)? else {
        panic!("the originals were unchanged");
    };
    assert!(receipt.verified, "{receipt:?}");
    assert_eq!(receipt.title, "All 3 changes verified");
    assert_eq!(
        receipt.lines[0],
        "✓ Move Scan-01.pdf → Invoices/INV-4101.pdf"
    );
    assert_eq!(
        digest(&office.folder)?,
        ready.report().folder.clone().unwrap()
    );
    assert_eq!(
        fs::metadata(&office.folder)?.ino(),
        folder,
        "the folder stays the same folder"
    );
    assert_eq!(
        fs::metadata(office.folder.join("Invoices/INV-4102.pdf"))?.ino(),
        inode,
        "a moved file keeps its identity"
    );
    assert!(fs::read_dir(office.folder.join("Inbox"))?.next().is_none());
    assert!(
        fs::read_dir(&office.folder)?
            .filter_map(std::result::Result::ok)
            .all(|entry| !entry.file_name().to_string_lossy().starts_with(".carry")),
        "no staging is left behind"
    );
    Ok(())
}

#[tokio::test]
async fn tab_writes_an_edited_form_back_and_a_stale_original_writes_nothing() -> Result {
    let office = office()?;
    let (job, _, _) = operated(&office, Script::Form).await?;
    let ready = Ready::load(job)?.ok_or("offered")?;
    let Applied::Done(receipt) = apply(&ready, |_| true)? else {
        panic!("fresh");
    };
    assert!(receipt.verified);
    assert!(
        fs::read_to_string(office.folder.join("requests-form/R-301.json"))?.contains("Wren Ashby")
    );
    let office = self::office()?;
    let (job, _, _) = operated(&office, Script::File).await?;
    let ready = Ready::load(job)?.ok_or("offered")?;
    fs::write(
        office.folder.join("Inbox/Scan-04.pdf"),
        "A new fictional scan\n",
    )?;
    let edited = digest(&office.folder)?;
    assert!(matches!(apply(&ready, |_| true)?, Applied::Stale(_)));
    assert_eq!(digest(&office.folder)?, edited, "nothing was written");
    assert!(office.folder.join("Inbox/Scan-01.pdf").is_file());
    Ok(())
}

#[test]
fn the_island_shows_steps_the_gate_and_the_result() {
    assert_eq!(
        working_line(4, "press Save"),
        "Step 4 · press Save · Esc stops"
    );
    assert_eq!(working_line(0, "Starting"), "Starting · Esc stops");
    assert_eq!(
        waiting_line("Send this email?"),
        "Waiting for you: Send this email? ⇥ / Esc"
    );
    let mut island = Island::new(true);
    island.working(1, "rename Scan-01.pdf");
    assert_eq!(
        island.view(),
        &View::Working {
            step: 1,
            action: "rename Scan-01.pdf".into()
        }
    );
    assert!(island.expanded());
    island.waiting("Send this email?");
    assert_eq!(
        island.view(),
        &View::Waiting {
            question: "Send this email?".into()
        }
    );
    assert!(!island.tick(u64::MAX), "the gate waits for Tab or Esc");
    island.waiting("Send this email?");
    assert_eq!(
        island.history().turns().cloned().collect::<Vec<_>>(),
        [Turn::Question {
            question: "Waiting for you: Send this email? ⇥ / Esc".into(),
            options: Vec::new()
        }],
        "the gate question lands in the chat once; steps do not"
    );
    island.escape();
    assert_eq!(island.view(), &View::Compact);
    island.working(2, "press Save");
    island.answer(vec![
        Background::Ready {
            changes: 3,
            title: GOAL.into(),
        }
        .line(),
        GOAL.into(),
    ]);
    assert_eq!(
        island.view(),
        &View::Answer {
            lines: vec!["3 changes ready · ⇥ tab".into(), GOAL.into()]
        }
    );
    assert_eq!(
        Background::Running { step: 4, of: 0 }.line(),
        "Background · step 4"
    );
    assert_eq!(
        Background::Running { step: 4, of: 12 }.line(),
        "Background · step 4/12"
    );
}

async fn gated(answer: bool) -> Result<(JobDir, String, Office)> {
    let office = office()?;
    let task = Task::operate(GOAL, &office.folder)?;
    let job = Layout::new(&office.root).create(&task, "job-gate")?;
    let host = job.clone();
    let answering = std::thread::spawn(move || {
        let started = std::time::Instant::now();
        while started.elapsed() < std::time::Duration::from_secs(5) {
            if let Some(question) = host.asked() {
                host.answer(answer).map_err(|error| error.to_string())?;
                return Ok(question);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err("the guest never asked".to_owned())
    });
    let local = tempfile::tempdir()?;
    run(&job, &mut Guest::new(Script::Gate), local.path(), |_| {}).await?;
    let question = answering.join().map_err(|_| "the host panicked")??;
    assert!(
        job.asked().is_none(),
        "the question is cleared after the answer"
    );
    Ok((job, question, office))
}

#[tokio::test]
async fn the_gate_asks_the_host_through_the_job_folder_and_tab_continues() -> Result {
    let (job, question, _office) = gated(true).await?;
    assert_eq!(question, "Send this email?");
    let ready = Ready::load(job)?.ok_or("the run went on after Tab")?;
    assert_eq!(lines(&ready), ["Edit requests-form/R-301.json · 1 line"]);
    Ok(())
}

#[tokio::test]
async fn esc_at_the_gate_stops_the_guest_and_nothing_is_offered() -> Result {
    let (job, _, _office) = gated(false).await?;
    assert!(job.stopping(), "Esc also requests the stop");
    assert!(Ready::load(job.clone())?.is_none());
    assert_eq!(
        job.report()?.ok_or("a report")?.error.as_deref(),
        Some("Stopped. Nothing claimed.")
    );
    Ok(())
}

#[test]
fn a_late_tab_cannot_approve_a_job_after_escape() -> Result {
    let office = office()?;
    let task = Task::operate(GOAL, &office.folder)?;
    let job = Layout::new(&office.root).create(&task, "job-late-tab")?;
    job.stop()?;
    assert!(job.answer(true).is_err());
    assert!(job.stopping());
    Ok(())
}
