mod live;
mod permissions;
mod source;
mod status;
mod target;
mod wake;

use super::{Result, Settled, ui};
use carry_desktop::shell::{Recent, Shell, Status, Wake, Wakes, ago};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEventMask, NSScreen};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSPoint};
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

    fn note(&self) -> Option<String> {
        None
    }

    async fn offer(&mut self, due: Self::Due, mtm: MainThreadMarker) -> Result<Option<Settled>>;
}

fn pump(seconds: f64, mtm: MainThreadMarker) -> Option<Wake> {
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
        app.sendEvent(&event);
    }
    None
}

fn recent(settled: Settled) -> Recent {
    Recent {
        title: settled.receipt.title,
        summary: settled.offer,
        lines: settled.receipt.items,
        verified: settled.receipt.tone == ui::Tone::Done,
        at: Instant::now(),
    }
}

fn card(entry: &Recent, now: Instant) -> ui::Card {
    let mut card = ui::Card::receipt(entry.title.clone(), entry.verified);
    card.items.clone_from(&entry.lines);
    card.lines.push(ago(entry.at, now));
    card
}

pub(super) async fn scenarios(paths: &[String], mtm: MainThreadMarker) -> Result<()> {
    run(source::open(paths)?, mtm).await
}

pub(super) async fn live(config: &str, mtm: MainThreadMarker) -> Result<()> {
    run(live::open(config)?, mtm).await
}

async fn run(mut source: impl Watch, mtm: MainThreadMarker) -> Result<()> {
    wake::start();
    ui::warm(mtm);
    let target = target::Target::new(mtm);
    target.watch_activations();
    let mut wakes = Wakes::new(source.every());
    let mut bar = status::Bar::new(target.clone(), mtm);
    let mut window = permissions::Window::new(target.clone(), mtm);
    let mut shell = Shell::new(permissions::trusted());
    let mut checked = Instant::now();
    let mut placed = false;
    let mut noted = None;
    loop {
        let now = Instant::now();
        if let Some(status) = bar.render(&shell, now, mtm) {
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
        if let Some(woke) = pump(SLICE, mtm) {
            wake::mark(format_args!("shell woke · {woke:?}"));
            wakes.wake(woke);
        }
        let now = Instant::now();
        for action in target.drain() {
            match action {
                target::Action::Pause => {
                    shell.pause();
                    source.pause();
                }
                target::Action::PauseHour => {
                    shell.pause_for(now, HOUR);
                    source.pause();
                }
                target::Action::Resume => {
                    if shell.resume() {
                        source.rearm();
                    }
                }
                target::Action::Recent(index) => {
                    if let Some(entry) = shell.recent_at(index) {
                        println!("Showing receipt: {}", entry.title);
                        let anchor = below(&bar, mtm);
                        ui::show(anchor, &card(entry, now), 3., mtm);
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
                target::Action::Quit => {
                    target.unwatch();
                    window.close();
                    bar.remove();
                    println!("Quit");
                    return Ok(());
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
        if now.duration_since(checked) >= RECHECK {
            checked = now;
            shell.permit(permissions::trusted());
            if window.visible() {
                window.refresh(mtm);
            }
        }
        if wakes.due(&shell, now).is_none() {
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
        bar.render(&shell, Instant::now(), mtm);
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

fn below(bar: &status::Bar, mtm: MainThreadMarker) -> NSPoint {
    let width = NSScreen::screens(mtm).objectAtIndex(0).frame().size.width;
    bar.frame(mtm)
        .map_or(NSPoint::new(width - 240., 30.), |frame| {
            NSPoint::new(
                (frame.origin.x + frame.size.width / 2.).min(width - 220.),
                frame.origin.y + frame.size.height + 6.,
            )
        })
}
