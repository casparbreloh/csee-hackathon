mod jobs;
mod live;
mod permissions;
mod source;
mod status;
mod talk;
mod target;
mod trace;
mod wake;

use super::{
    Result, Settled,
    island::{self, Front, Input, Shared, open_pane},
    ui,
};
use carry_desktop::{
    island::{Caught, Entry, JobAnswer, Pane, View, job_choice},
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

pub(super) async fn scenarios(paths: &[String], mtm: MainThreadMarker) -> Result<()> {
    let front = Front::shared(true, mtm);
    run(source::open(paths)?, front, mtm).await
}

pub(super) async fn live(config: &str, mtm: MainThreadMarker) -> Result<()> {
    let front = Front::shared(true, mtm);
    run(live::open(config, front.clone())?, front, mtm).await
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
                if let Some(text) = shown.island.send(&text) {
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
            Input::Draw => {
                let on = shown.overlay.is_none();
                shown.draw(on, mtm);
            }
            Input::Open => {
                shown.island.enter(Entry::Click);
                shown.show(mtm);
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
                if open {
                    shown.island.escape();
                    shown.show(mtm);
                    drop(shown);
                    source.cancel();
                } else if shown.overlay.is_some() {
                    shown.draw(false, mtm);
                } else {
                    shown.island.escape();
                    shown.show(mtm);
                }
            }
        }
    }
}

async fn run(mut source: impl Watch, front: Shared, mtm: MainThreadMarker) -> Result<()> {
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
        let (drawing, hint) = {
            let shown = front.borrow();
            (shown.overlay.is_some(), shown.island.hint())
        };
        if let Some(status) = bar.render(&shell, drawing, &hint, source.remembered(), now, mtm) {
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
        let woke = pump(SLICE, mtm, |event| {
            let mut shown = front.borrow_mut();
            if let Some(input) = shown.panel.click(event).or_else(|| shown.panel.key(event)) {
                inputs.push(input);
            }
            if let Some(overlay) = shown.overlay.as_mut()
                && let Some(added) = overlay.event(event)
            {
                let marks = overlay.drawing().marks().len();
                println!("Draw: stroke marked {added} new · {marks} marked");
            }
        });
        if let Some(woke) = woke
            && woke != Wake::Island
        {
            wake::mark(format_args!("shell woke · {woke:?}"));
            wakes.wake(woke);
        }
        let keys = island::pressed();
        let mut escape = keys.contains(&Caught::Escape)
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
                Caught::Escape => inputs.push(Input::Escape),
                Caught::Digit(digit) => {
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
                target::Action::Draw => {
                    let mut shown = front.borrow_mut();
                    let on = shown.overlay.is_none();
                    shown.draw(on, mtm);
                }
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
                    let mut shown = front.borrow_mut();
                    shown.draw(false, mtm);
                    shown.panel.close();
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
            shell.offering(true);
            bar.render(
                &shell,
                drawing,
                &hint,
                source.remembered(),
                Instant::now(),
                mtm,
            );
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
        if wakes.due(&shell, now).is_none() && !explicit {
            continue;
        }
        let due = match source.due().await {
            Ok(due) => {
                shell.healthy();
                due
            }
            Err(error) => {
                shell.fail(error.to_string());
                continue;
            }
        };
        let Some(due) = due else {
            continue;
        };
        shell.offering(true);
        bar.render(
            &shell,
            drawing,
            &hint,
            source.remembered(),
            Instant::now(),
            mtm,
        );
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
