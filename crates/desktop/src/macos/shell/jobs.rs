use super::super::{
    Result,
    background::{self, Answer},
};
use carry_desktop::{
    background::{JobDir, Progress, Ready, Task, Work},
    shell::{Background, Recent},
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSModalResponseOK, NSOpenPanel};
use objc2_foundation::NSString;
use std::{path::PathBuf, thread::JoinHandle};

type Running = JoinHandle<std::result::Result<(), String>>;

#[derive(Default)]
pub(super) struct Jobs {
    running: Option<(JobDir, Running)>,
    ready: Option<Ready>,
    failed: Option<String>,
    offered: bool,
}

pub(super) fn choose(mtm: MainThreadMarker) -> Option<PathBuf> {
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(false);
    panel.setAllowsMultipleSelection(false);
    panel.setMessage(Some(&NSString::from_str(
        "Choose a Carry task to run in the background",
    )));
    NSApplication::sharedApplication(mtm).activate();
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    panel
        .URL()
        .and_then(|url| url.path())
        .map(|path| PathBuf::from(path.to_string()))
}

impl Jobs {
    pub(super) fn start(&mut self, task: PathBuf) -> Result<()> {
        if self.running.is_some() {
            return Err("A background job is already running".into());
        }
        self.spawn(background::start(&task)?);
        Ok(())
    }

    pub(super) fn operate(&mut self, goal: &str, folder: &std::path::Path) -> Result<()> {
        if self.running.is_some() {
            return Err("A background job is already running".into());
        }
        self.spawn(background::create(&Task::operate(goal, folder)?)?);
        Ok(())
    }

    pub(super) fn operating(&self) -> Option<Progress> {
        let (job, _) = self.running.as_ref()?;
        let operator = job
            .read()
            .is_ok_and(|task| matches!(task.work[..], [Work::Operator { .. }]));
        operator.then(|| job.latest()).flatten()
    }

    pub(super) fn question(&self) -> Option<String> {
        self.running.as_ref().and_then(|(job, _)| job.asked())
    }

    pub(super) fn answer(&self, go_on: bool) -> bool {
        self.running
            .as_ref()
            .is_some_and(|(job, _)| job.answer(go_on).is_ok())
    }

    pub(super) fn stop(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|(job, _)| job.stop().is_ok())
    }

    fn spawn(&mut self, job: JobDir) {
        println!("Background job {}", job.path().display());
        let worker = job.clone();
        let handle = std::thread::spawn(move || {
            background::execute(
                &worker,
                |progress| {
                    println!("{} · {}", progress.status().line(), progress.note);
                },
                |_| None,
            )
            .map(drop)
            .map_err(|error| error.to_string())
        });
        self.running = Some((job, handle));
        self.failed = None;
    }

    pub(super) fn status(&mut self) -> Option<Background> {
        if let Some((job, handle)) = &self.running {
            if !handle.is_finished() {
                return Some(
                    job.latest()
                        .map_or(Background::Running { step: 0, of: 0 }, |p| p.status()),
                );
            }
            let (job, handle) = self.running.take()?;
            let outcome = handle
                .join()
                .unwrap_or_else(|_| Err("the job panicked".into()));
            match (outcome, Ready::load(job.clone()).map_err(|e| e.to_string())) {
                (Ok(()), Ok(Some(ready))) => {
                    println!("Background: {}", ready.headline());
                    self.ready = Some(ready);
                    self.offered = false;
                }
                (Err(error), _) | (Ok(()), Err(error)) => {
                    eprintln!("Background job failed: {error}");
                    self.failed = Some(error);
                }
                (Ok(()), Ok(None)) => {
                    let reason = job
                        .report()
                        .ok()
                        .flatten()
                        .and_then(|report| report.error)
                        .unwrap_or_else(|| "nothing verified".into());
                    eprintln!("Background job not offered: {reason}");
                    self.failed = Some(reason);
                }
            }
        }
        if let Some(ready) = &self.ready {
            return Some(ready.status());
        }
        self.failed.clone().map(Background::Failed)
    }

    pub(super) fn due(&self) -> bool {
        self.ready.is_some() && !self.offered
    }

    pub(super) fn offer(&mut self, mtm: MainThreadMarker) -> Result<Option<Recent>> {
        let Some(ready) = self.ready.take() else {
            return Ok(None);
        };
        self.offered = true;
        match background::offer(ready, mtm)? {
            Answer::Applied(recent) => Ok(Some(recent)),
            Answer::Discarded => Ok(None),
            Answer::Kept(ready) => {
                self.ready = Some(*ready);
                Ok(None)
            }
        }
    }

    pub(super) fn apply(&mut self) -> Result<Option<Recent>> {
        let Some(ready) = self.ready.take() else {
            return Ok(None);
        };
        Ok(Some(background::accept(&ready)?))
    }

    pub(super) fn discard(&mut self) -> Result<()> {
        self.failed = None;
        if let Some(ready) = self.ready.take() {
            ready.discard()?;
            println!("Discarded the background result");
        }
        Ok(())
    }
}
