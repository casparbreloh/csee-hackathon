mod background;
mod completion;
mod demonstrations;
mod finder;
mod island;
mod keyframes;
mod numbers;
mod offer;
mod operator;
mod shell;
mod talk;
mod text;
mod ui;

use self::{
    finder::Finder,
    numbers::Numbers,
    ui::{Area, Offer, Pick},
};
use carry_agent::{
    Adapter, Change, Context, Decision, DecisionError, Demonstration, OfferExit, Proposal, Receipt,
    Request, Step, Trace, openai, receipt,
};
use carry_observation::Activity;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::NSPoint;
use std::{
    error::Error,
    fs, thread,
    time::{Duration, Instant},
};

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

trait Surface: Adapter<Error = Box<dyn Error>> {
    fn change(&self, request: &Request, destination: &str) -> Change;
    fn follow_on(&self, destination: &str) -> String;
    fn ready(&self) -> Result<bool>;
}

struct LocatedCell {
    area: Area,
    method: &'static str,
}

trait Demo<E = Context>: Surface {
    const APP: &'static str;

    fn cell(&self, _: &E) -> Result<Option<LocatedCell>> {
        Ok(None)
    }

    fn observe(&self) -> Result<Option<(NSPoint, E)>>;
}

fn observation(app: &str, item: &str, activity: impl Into<String>) -> Activity {
    Activity {
        time_ms: 0,
        app: app.into(),
        item: item.into(),
        activity: activity.into(),
    }
}

fn demonstration(event: Activity, queue: &str) -> Demonstration {
    Demonstration {
        result: Request {
            id: event.item.clone(),
            queue: queue.into(),
        },
        events: vec![event],
    }
}

fn context(
    demonstrations: Vec<Demonstration>,
    recent: Activity,
    queue: &str,
    destinations: &[String],
) -> Context {
    Context {
        demonstrations,
        destinations: destinations.to_vec(),
        selected: Some(Request {
            id: recent.item.clone(),
            queue: queue.into(),
        }),
        recent: vec![recent],
    }
}

enum Mode {
    Finder,
    Numbers,
    Both,
    ProbeD6,
    TextProbe,
    Activity(String),
    Preview(Proposal),
    Suggest(String),
    Offer(Proposal),
    Operator { path: String, real_mouse: bool },
    Shell(Vec<String>),
    Live { config: String, activity: bool },
    Background(String),
    Hear(String),
    NotchPreview(String),
    Record(u64),
    Demonstrations { log: bool },
}

struct Settled {
    offer: String,
    receipt: Receipt,
}

fn proposal(path: &str) -> Result<Proposal> {
    Ok(Proposal::from_json(&fs::read(path)?).map_err(|_| "Invalid proposal JSON")?)
}

const USAGE: &str = "Usage: carry-desktop [OPTION]
  --shell --live <config.json> [--activity]  Watch workflows with chat and optional autocomplete
  --shell <scenario.json | folder>... Watch for scenarios
  --numbers | --both                 Run a local purchase demo
  --finder                           Run the Finder demo with a model
  --probe-d6 | --text-probe          Check marker placement
  --activity [bundle-id]             Suggest completions after a pause (Luna)
  --activity --browser <session>     Suggest in a named Agent Browser session
  --hear <audio>                     Transcribe a recording with the talk engine
  --notch-preview <dir>              Render every island state with and without a notch to PNG
  --preview <scenario.json> | --suggest <routine.json> | --offer <scenario.json>
  --operator <scenario.json> [--real-mouse]  Operate an app without an adapter
  --background <task.json> [--dry-run] Run a task in the warm VM, then offer the result
  --background-apply <job dir>       Apply a verified result after a terminal confirmation
  --background-discard <job dir>     Delete a job and its output
  --background-job <job dir>         Run a job inside the VM (used by --background)
  --record-demonstrations <seconds>  Record your own steps with keyframes, locally
  --demonstrations [--log]           Print recorded cases as step plans or an event log
  --ask <request> <folder>           Run \"do: <goal>\" on copies of a folder in the VM and print the diff
  --glance                           Capture the front window as chat would, in memory, and print its size";

pub(super) async fn run() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mode = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] | ["--help"] => {
            println!("{USAGE}");
            return Ok(());
        }
        ["--finder"] => Mode::Finder,
        ["--numbers"] => Mode::Numbers,
        ["--both"] => Mode::Both,
        ["--probe-d6"] => Mode::ProbeD6,
        ["--text-probe"] => Mode::TextProbe,
        ["--activity"] => Mode::Activity(String::new()),
        ["--activity", app] => Mode::Activity(app.into()),
        ["--preview", path] => Mode::Preview(proposal(path)?),
        ["--suggest", path] => Mode::Suggest(path.into()),
        ["--offer", path] => Mode::Offer(proposal(path)?),
        ["--operator", path] => Mode::Operator {
            path: path.into(),
            real_mouse: false,
        },
        ["--operator", path, "--real-mouse"] => Mode::Operator {
            path: path.into(),
            real_mouse: true,
        },
        ["--shell", "--live", config] | ["--shell", "--live", config, "--activity"] => Mode::Live {
            config: config.into(),
            activity: args.len() == 4,
        },
        ["--shell", "--live", ..] => return Err(USAGE.into()),
        ["--background-job", dir] => return background::guest(dir).await,
        ["--background", task, "--dry-run"] => return background::dry_run(task),
        ["--background-apply", dir] => return background::confirm_in_terminal(dir),
        ["--background-discard", dir] => return background::discard(dir),
        ["--background", task] => Mode::Background(task.into()),
        ["--ask", text, folder] => return background::ask(text, folder),
        ["--glance"] => return shell::glance(),
        ["--hear", path] => Mode::Hear(path.into()),
        ["--notch-preview", dir] => Mode::NotchPreview(dir.into()),
        ["--record-demonstrations", seconds] => Mode::Record(seconds.parse().map_err(|_| USAGE)?),
        ["--demonstrations"] => Mode::Demonstrations { log: false },
        ["--demonstrations", "--log"] => Mode::Demonstrations { log: true },
        ["--shell", ref paths @ ..] if !paths.is_empty() => {
            Mode::Shell(paths.iter().map(|path| (*path).to_owned()).collect())
        }
        _ => return Err(USAGE.into()),
    };
    objc2::rc::autoreleasepool(|_| agent_desktop_macos::ensure_cocoa_multithreaded())?;
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();
    match mode {
        Mode::Preview(proposal) => {
            ui::preview(&proposal, mtm);
            Ok(())
        }
        Mode::Suggest(path) => ui::suggest(&path, mtm).await,
        Mode::ProbeD6 => probe_d6(mtm),
        Mode::TextProbe => text::probe(mtm),
        Mode::Activity(app) => completion::run(&app),
        Mode::Offer(proposal) => offer::run(proposal, mtm).await,
        Mode::Operator { path, real_mouse } => {
            let (client, model) = openai()?;
            operator::run(&path, real_mouse, client, model, mtm).await
        }
        Mode::Shell(paths) => shell::scenarios(&paths, mtm).await,
        Mode::Live { config, activity } => shell::live(&config, activity, mtm).await,
        Mode::Background(task) => background::offer_once(&task, mtm),
        Mode::Hear(path) => talk::hear(path.as_ref()),
        Mode::NotchPreview(dir) => island::preview(dir.as_ref(), mtm),
        Mode::Record(seconds) => demonstrations::record(seconds),
        Mode::Demonstrations { log } => demonstrations::show(log),
        Mode::Numbers | Mode::Both => {
            let mut more: Vec<Box<dyn Surface>> = vec![];
            if matches!(mode, Mode::Both) {
                more.push(Box::new(Finder::alongside()?));
            }
            run_demo(Numbers::open()?, more, mtm, async |sheet| {
                let (decision, trace) = numbers::decide(sheet)?;
                Some((Ok(decision), trace))
            })
            .await
        }
        Mode::Finder => {
            let (client, model) = openai()?;
            run_demo(Finder::open()?, vec![], mtm, async |context| {
                println!("Checking selection with {model}");
                Some(Trace::decide(&client, &model, context).await)
            })
            .await
        }
    }
}

fn probe_d6(mtm: MainThreadMarker) -> Result<()> {
    let numbers = Numbers::open()?;
    println!("Click the new Numbers sample to focus it");
    let start = Instant::now();
    let LocatedCell {
        area: cell, method, ..
    } = loop {
        if let Some(found) = numbers.probe()? {
            break found;
        }
        if start.elapsed() >= Duration::from_secs(30) {
            return Err("Couldn’t locate D6. Check the sample and Accessibility.".into());
        }
        thread::sleep(Duration::from_millis(300));
    };
    println!(
        "D6 via {method}: x {:.0}, y {:.0}, {:.0} × {:.0}",
        cell.x, cell.y, cell.width, cell.height
    );
    let sample = carry_desktop::sample::p104();
    let value = sample.destinations.first().cloned().unwrap_or_default();
    ghosted(&cell, value, mtm).linger(10.);
    Ok(())
}

async fn run_demo<E: Eq, D: Demo<E>>(
    mut desk: D,
    mut more: Vec<Box<dyn Surface>>,
    mtm: MainThreadMarker,
    decide: impl AsyncFnOnce(&E) -> Option<(Result<Decision, DecisionError>, Trace)>,
) -> Result<()> {
    let start = Instant::now();
    let (_, context) = loop {
        if let Some(observed) = desk.observe()? {
            break observed;
        }
        if start.elapsed() >= Duration::from_secs(90) {
            return Err("Selection timed out. Check Accessibility and the demo selection.".into());
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    };
    let Some((decision, trace)) = decide(&context).await else {
        return Ok(());
    };
    let result = decision
        .map_err(Into::into)
        .and_then(|decision| present(&mut desk, &mut more, &context, decision, mtm));
    if let Err(error) = trace.export_if_configured().await {
        eprintln!("{error}");
    }
    result
}

fn present<E: Eq, D: Demo<E>>(
    desk: &mut D,
    more: &mut [Box<dyn Surface>],
    context: &E,
    decision: Decision,
    mtm: MainThreadMarker,
) -> Result<()> {
    let refresh = || -> Result<Option<NSPoint>> {
        let Some((anchor, now)) = desk.observe()? else {
            return Ok(None);
        };
        if &now != context {
            return Ok(None);
        }
        for target in more.iter() {
            if !target.ready()? {
                return Ok(None);
            }
        }
        Ok(Some(anchor))
    };
    let offer = match decision {
        Decision::Wait => return Ok(()),
        Decision::Ask(question) => {
            if refresh()?.is_some() {
                island::question(&question, mtm);
            }
            return Ok(());
        }
        Decision::Offer(offer) => offer,
    };
    let cell = desk.cell(context)?;
    let Some(anchor) = refresh()? else {
        return Ok(());
    };
    let mut plan = offer.plan();
    let (request, destination) = (offer.request(), offer.destination());
    plan.changes = std::iter::once(desk.change(request, destination))
        .chain(
            more.iter()
                .map(|target| target.change(request, destination)),
        )
        .collect();
    let title = more
        .iter()
        .map(|target| target.follow_on(destination))
        .fold(plan.changes[0].summary.clone(), |title, next| {
            format!("{title} and {next}")
        });
    let Some(approval) = offer.bind(&plan.changes) else {
        return Ok(());
    };
    println!("{title} ({})", plan.reason);
    let mut shown = match (cell, carry_desktop::preview::ghost_cell(&plan)) {
        (Some(cell), Some(target)) => {
            println!(
                "Showing {} in D6 (placed via {})",
                target.value, cell.method
            );
            ghosted(&cell.area, target.value.clone(), mtm)
        }
        _ => ui::anchored_at(anchor.x, anchor.y, mtm),
    };
    let exit = match shown.hold(D::APP, false, mtm)? {
        Pick::Primary => match refresh() {
            Ok(Some(_)) => None,
            Ok(None) => {
                println!("Something changed. Nothing was done.");
                Some((OfferExit::ContextChanged, Ok(())))
            }
            Err(error) => {
                println!("Couldn’t recheck the offer. Nothing was done.");
                Some((OfferExit::RefreshError, Err(error)))
            }
        },
        Pick::Dismissed => Some((OfferExit::Dismissed, Ok(()))),
        Pick::TimedOut => Some((OfferExit::TimedOut, Ok(()))),
        Pick::Interrupted | Pick::All | Pick::Talk => {
            shown.close();
            return Ok(());
        }
    };
    if let Some((exit, result)) = exit {
        match exit {
            OfferExit::ContextChanged | OfferExit::RefreshError => shown.settle(false, mtm),
            _ => shown.close(),
        }
        approval.end(exit);
        return result;
    }
    let surfaces = std::iter::once(desk as &mut (dyn Surface + '_)).chain(
        more.iter_mut()
            .map(|surface| &mut **surface as &mut (dyn Surface + '_)),
    );
    let mut steps: Vec<Step<'_, Box<dyn Error>>> = plan
        .changes
        .iter()
        .zip(surfaces)
        .map(|(change, surface)| (change, surface as &mut dyn Adapter<Error = Box<dyn Error>>))
        .collect();
    let applied = approval.accept_changes(&mut steps);
    for (change, result) in plan.changes.iter().zip(&applied) {
        println!("{}: {result:?}", change.app);
    }
    let result = receipt(&plan.changes, &applied);
    println!("{}", result.title);
    shown.settle(result.verified, mtm);
    Ok(())
}

fn ghosted(cell: &Area, value: String, mtm: MainThreadMarker) -> Offer {
    let Some(ghost) = ui::cell(
        cell,
        &carry_agent::Cell {
            column: String::new(),
            value,
            before: None,
            guessed: false,
        },
        mtm,
    ) else {
        return ui::anchored(mtm);
    };
    Offer::new(vec![ghost], 0, mtm).unwrap_or_else(|| ui::anchored(mtm))
}
