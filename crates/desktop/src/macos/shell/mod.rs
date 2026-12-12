mod jobs;
mod live;
mod permissions;
mod sight;
mod source;
mod status;
mod talk;
mod target;
mod trace;
mod wake;

use super::{
    Result, Settled,
    completion::Driver,
    island::{self, Front, Input, Pressed, Shared, open_pane},
    ui,
};
use carry_desktop::{
    island::{Entry, JobAnswer, Pane, View, job_choice},
    marker::Colour,
    shell::{Background, Recent, Shell, Status, Wake, Wakes},
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEvent, NSEventMask};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode};
use std::time::{Duration, Instant};

const HOUR: Duration = Duration::from_secs(60 * 60);
const POLL: Duration = Duration::from_millis(800);
const SLICE: f64 = 0.2;
const RECHECK: Duration = Duration::from_secs(2);

pub(super) trait Watch {
    type Due;

    async fn due(&mut self) -> Result<Option<Self::Due>>;

    fn every(&self) -> Duration {
        POLL
    }

    fn rearm(&mut self);

    fn pause(&mut self) {}

    fn shutdown(&mut self) -> Result<()> {
        Ok(())
    }

    fn note(&self) -> Option<String> {
        None
    }

    async fn offer(&mut self, due: Self::Due, mtm: MainThreadMarker) -> Result<Option<Settled>>;

    fn key(&mut self, _mtm: MainThreadMarker) -> Result<()> {
        Ok(())
    }

    fn ask(&mut self, _text: &str) {}

    fn choose(&mut self, _option: &str) {}

    fn cancel(&mut self) {}

    fn occupied(&self) -> bool {
        self.asking()
    }

    fn asking(&self) -> bool {
        false
    }

    fn remembered(&self) -> Vec<String> {
        Vec::new()
    }

    fn forget(&mut self, _index: Option<usize>) {}
    fn recheck(&mut self) {}

    fn operate(&mut self) -> Option<(String, std::path::PathBuf)> {
        None
    }
}

fn island_woke() {
    wake::post(Wake::Island);
}

fn pump(seconds: f64, mtm: MainThreadMarker, mut seen: impl FnMut(&NSEvent)) -> Option<Wake> {
    let app = NSApplication::sharedApplication(mtm);
    let until = NSDate::dateWithTimeIntervalSinceNow(seconds);
    while let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
        NSEventMask::Any,
        Some(&until),
        unsafe { NSDefaultRunLoopMode },
        true,
    ) {
        if let Some(wake) = wake::decode(&event) {
            return Some(wake);
        }
        seen(&event);
        app.sendEvent(&event);
    }
    None
}

fn recent(settled: Settled) -> Recent {
    Recent {
        title: settled.receipt.title,
        summary: settled.offer,
        lines: settled.receipt.lines,
        verified: settled.receipt.verified,
        at: Instant::now(),
    }
}

pub(super) fn glance() -> Result<()> {
    sight::glance();
    Ok(())
}

pub(super) async fn scenarios(paths: &[String], mtm: MainThreadMarker) -> Result<()> {
    let front = Front::shared(true, mtm);
    run(source::open(paths)?, front, None, mtm).await
}

pub(super) async fn live(config: &str, activity: bool, mtm: MainThreadMarker) -> Result<()> {
    let front = Front::shared(true, mtm);
    let source = live::open(config, front.clone())?;
    let mut driver = if activity {
        match Driver::open("") {
            Ok(driver) => Some(driver),
            Err(error) => {
                eprintln!("Autocomplete unavailable: {error}");
                None
            }
        }
    } else {
        None
    };
    let result = run(source, front, driver.as_mut(), mtm).await;
    if let Some(driver) = driver {
        driver.stop();
    }
    result
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn handle(source: &mut impl Watch, front: &Shared, inputs: Vec<Input>, mtm: MainThreadMarker) {
    for input in inputs {
        let mut shown = front.borrow_mut();
        match input {
            Input::Send(text) => {
                if let Some(index) = shown.island.pick(&text) {
                    shown.panel.sent();
                    if let Some(option) = shown.island.choose(index) {
                        shown.show(mtm);
                        drop(shown);
                        source.choose(&option);
                    }
                } else if let Some(text) = shown.island.send(&text) {
                    shown.panel.sent();
                    shown.show(mtm);
                    drop(shown);
                    source.ask(&text);
                }
            }
            Input::Choose(index) => {
                if let Some(option) = shown.island.choose(index) {
                    shown.show(mtm);
                    drop(shown);
                    source.choose(&option);
                }
            }
            Input::Toggle => {
                let open = shown.island.toggle();
                shown.show(mtm);
                if open {
                    drop(shown);
                    source.cancel();
                }
            }
            Input::Clear => {
                shown.island.clear();
                println!("Chat cleared");
                shown.show(mtm);
            }
            Input::Settings(pane) => {
                println!("Open Settings · {pane:?}");
                open_pane(pane);
            }
            Input::Escape => {
                let open =
                    shown.island.chatting() || matches!(shown.island.view(), View::Question { .. });
                shown.island.escape();
                shown.show(mtm);
                if open {
                    drop(shown);
                    source.cancel();
                }
            }
        }
    }
}

async fn run(
    mut source: impl Watch,
    front: Shared,
    mut activity: Option<&mut Driver>,
    mtm: MainThreadMarker,
) -> Result<()> {
    wake::start();
    island::watch(island_woke);
    let target = target::Target::new(mtm);
    target.watch_activations();
    let mut wakes = Wakes::new(source.every());
    let mut bar = status::Bar::new(target.clone(), mtm);
    let mut window = permissions::Window::new(target.clone(), mtm);
    let mut shell = Shell::new(permissions::trusted());
    let mut checked = Instant::now();
    let mut placed = false;
    let mut noted = None;
    let mut jobs = jobs::Jobs::default();
    loop {
        let now = Instant::now();
        {
            let mut shown = front.borrow_mut();
            shown.island.activate(shell.active(now));
            if shown.island.tick(now_ms()) {
                println!("Island: collapsed");
            }
            shown.show(mtm);
        }
        let hint = front.borrow().island.hint();
        if let Some(status) = bar.render(&shell, &hint, source.remembered(), now, mtm) {
            println!("Status: {}", status::word(status));
        }
        if !placed
            && let Some(frame) = bar.frame(mtm)
            && frame.size.height > 0.
            && frame.origin.x > 0.
        {
            println!(
                "Status item at x {:.0}, y {:.0}, {:.0} × {:.0}",
                frame.origin.x, frame.origin.y, frame.size.width, frame.size.height
            );
            placed = true;
        }
        let mut inputs = Vec::new();
        let slice = if activity.is_some() { 0.045 } else { SLICE };
        let woke = pump(slice, mtm, |event| {
            let shown = front.borrow();
            if let Some(input) = shown.panel.click(event).or_else(|| shown.panel.key(event)) {
                inputs.push(input);
            }
        });
        if let Some(woke) = woke
            && woke != Wake::Island
        {
            wake::mark(format_args!("shell woke · {woke:?}"));
            wakes.wake(woke);
        }
        let keys = island::pressed();
        let mut escape = keys.contains(&Pressed::Escape)
            || inputs.iter().any(|input| matches!(input, Input::Escape));
        let mut answered = None;
        inputs.retain(|input| match input {
            Input::Choose(at) => match job_choice(front.borrow().island.view(), *at) {
                Some(answer) => {
                    answered = Some(answer);
                    false
                }
                None => true,
            },
            _ => true,
        });
        match answered {
            Some(JobAnswer::Approve) if !escape => {
                let mut shown = front.borrow_mut();
                if jobs.answer(true) {
                    println!("Gate: continue");
                    shown.island.working(0, "Continuing");
                    shown.show(mtm);
                }
            }
            Some(JobAnswer::Stop) => escape = true,
            _ => {}
        }
        for pressed in keys {
            match pressed {
                Pressed::Escape => inputs.push(Input::Escape),
                Pressed::Digit(digit) => {
                    let mut shown = front.borrow_mut();
                    let View::Question { options, .. } = shown.island.view() else {
                        continue;
                    };
                    let index = digit.to_digit(10).unwrap_or(0) as usize;
                    if index >= 1 && index <= options.len() {
                        inputs.push(Input::Choose(index - 1));
                    } else {
                        shown.show(mtm);
                    }
                }
            }
        }
        let working = matches!(
            front.borrow().island.view(),
            View::Working { .. } | View::Waiting { .. }
        );
        if working && escape && jobs.stop() {
            println!("Background: stop requested");
        }
        handle(&mut source, &front, inputs, mtm);
        if let Some((goal, folder)) = source.operate() {
            println!(
                "Operate: {} characters in {}",
                goal.chars().count(),
                folder.display()
            );
            let mut shown = front.borrow_mut();
            match jobs.operate(&goal, &folder) {
                Ok(()) => shown.island.working(0, "Starting in the background"),
                Err(error) => {
                    eprintln!("Operate: {error}");
                    shown.island.settled(&error.to_string(), false, now_ms());
                }
            }
            shown.show(mtm);
        }
        if let Some(question) = jobs.question() {
            let mut shown = front.borrow_mut();
            let waiting = View::Waiting {
                question: question.trim().to_owned(),
            };
            if *shown.island.view() != waiting {
                println!("Gate: waiting · {question}");
                shown.island.waiting(&question);
                shown.show(mtm);
            }
        } else if let Some(progress) = jobs.operating()
            && progress.step > 0
        {
            let mut shown = front.borrow_mut();
            let current = View::Working {
                step: progress.step,
                action: progress.note.trim().to_owned(),
            };
            if *shown.island.view() != current {
                shown.island.working(progress.step, &progress.note);
                shown.show(mtm);
            }
        }
        if let Err(error) = source.key(mtm) {
            eprintln!("{error}");
        }
        let now = Instant::now();
        for action in target.drain() {
            match action {
                target::Action::Active => {
                    if shell.toggle(now) {
                        println!("Carry active: on");
                        source.rearm();
                    } else {
                        println!("Carry active: off");
                        source.pause();
                    }
                }
                target::Action::PauseHour => {
                    shell.pause_for(now, HOUR);
                    source.pause();
                }
                target::Action::Forget(index) => source.forget(Some(index)),
                target::Action::ForgetAll => source.forget(None),
                target::Action::Chat => {
                    println!("Chat: from the menu");
                    let mut shown = front.borrow_mut();
                    shown.island.enter(Entry::Menu);
                    shown.show(mtm);
                }
                target::Action::Allow => open_pane(Pane::InputMonitoring),
                target::Action::Colour(index) => {
                    if let Some(&colour) = Colour::ALL.get(index) {
                        ui::set_cursor_colour(colour);
                        println!("Cursor colour: {}", colour.name());
                    }
                }
                target::Action::Permissions => {
                    window.show(mtm);
                    let frame = window.frame();
                    println!(
                        "Permissions window at x {:.0}, y {:.0}, {:.0} × {:.0}",
                        frame.origin.x, frame.origin.y, frame.size.width, frame.size.height
                    );
                }
                target::Action::Settings(index) => permissions::settings(index),
                target::Action::RunBackground => {
                    if let Some(task) = jobs::choose(mtm)
                        && let Err(error) = jobs.start(task)
                    {
                        eprintln!("{error}");
                        shell.fail(error.to_string());
                    }
                }
                target::Action::ApplyJob => match jobs.apply() {
                    Ok(Some(entry)) => {
                        println!("Recent: {} · {}", entry.title, entry.summary);
                        front
                            .borrow_mut()
                            .island
                            .settled(&entry.title, entry.verified, now_ms());
                        shell.record(entry);
                    }
                    Ok(None) => {}
                    Err(error) => shell.fail(error.to_string()),
                },
                target::Action::DiscardJob => {
                    if let Err(error) = jobs.discard() {
                        shell.fail(error.to_string());
                    }
                }
                target::Action::Quit => {
                    target.unwatch();
                    front.borrow().panel.close();
                    window.close();
                    bar.remove();
                    println!("Quit");
                    return source.shutdown();
                }
            }
        }
        if shell.tick(now) {
            source.rearm();
        }
        let note = source.note();
        if note != noted {
            if let Some(line) = &note {
                println!("Progress: {line}");
            }
            noted.clone_from(&note);
        }
        shell.note(note);
        let job = jobs.status();
        front.borrow_mut().island.background(match job {
            Some(Background::Running { step, of }) => Some((step, of)),
            _ => None,
        });
        if job != shell.job().cloned() {
            if let Some(job) = &job {
                println!("Background: {}", job.line());
                let mut shown = front.borrow_mut();
                let quiet = matches!(shown.island.view(), View::Compact | View::Working { .. });
                match job {
                    Background::Ready { title, .. } if quiet => {
                        shown.island.answer(vec![job.line(), title.clone()]);
                    }
                    Background::Failed(reason)
                        if matches!(shown.island.view(), View::Working { .. }) =>
                    {
                        shown.island.settled(reason, false, now_ms());
                    }
                    _ => {}
                }
                shown.show(mtm);
            }
            shell.background(job);
        }
        if jobs.due() && shell.may_offer(now) {
            if let Some(driver) = activity.as_deref_mut() {
                driver.reset();
            }
            shell.offering(true);
            bar.render(&shell, &hint, source.remembered(), Instant::now(), mtm);
            let offered = jobs.offer(mtm);
            shell.offering(false);
            match offered {
                Ok(Some(entry)) => {
                    println!("Recent: {} · {}", entry.title, entry.summary);
                    front
                        .borrow_mut()
                        .island
                        .settled(&entry.title, entry.verified, now_ms());
                    shell.record(entry);
                }
                Ok(None) => {}
                Err(error) => shell.fail(error.to_string()),
            }
            wakes.wake(Wake::Settled);
            continue;
        }
        if now.duration_since(checked) >= RECHECK {
            checked = now;
            source.recheck();
            shell.permit(permissions::trusted());
            if window.visible() {
                window.refresh(mtm);
            }
        }
        let explicit = source.asking() && shell.may_ask();
        let due = if wakes.due(&shell, now).is_some() || explicit {
            match source.due().await {
                Ok(due) => {
                    shell.healthy();
                    due
                }
                Err(error) => {
                    shell.fail(error.to_string());
                    None
                }
            }
        } else {
            None
        };
        if let Some(driver) = activity.as_deref_mut() {
            if due.is_some()
                || explicit
                || source.occupied()
                || window.visible()
                || !shell.may_complete(now, &front.borrow().island)
            {
                driver.reset();
            } else if let Err(error) = objc2::rc::autoreleasepool(|_| driver.advance("", mtm)) {
                driver.reset();
                eprintln!("Autocomplete interrupted: {error}");
            }
        }
        let Some(due) = due else {
            continue;
        };
        shell.offering(true);
        bar.render(&shell, &hint, source.remembered(), Instant::now(), mtm);
        println!("Status: {}", status::word(Status::Offering));
        let result = source.offer(due, mtm).await;
        shell.offering(false);
        wakes.wake(Wake::Settled);
        match result {
            Ok(Some(settled)) => {
                let entry = recent(settled);
                println!("Recent: {} · {}", entry.title, entry.summary);
                shell.record(entry);
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("{error}");
                shell.fail(error.to_string());
            }
        }
        println!("Back to watching");
    }
}
