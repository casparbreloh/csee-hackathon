mod finder;
mod numbers;
mod offer;
mod shell;
mod text;
mod ui;

use self::{
    finder::Finder,
    numbers::Numbers,
    ui::{Area, Card, Pick},
};
use carry_agent::{
    Adapter, Change, Context, Decision, DecisionError, Demonstration, OfferExit, Proposal, Request,
    Step, Trace, openai,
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

trait Demo<E = Context>: Surface {
    const APP: &'static str;

    fn cell(&self, _: &E) -> Result<Option<(Area, &'static str)>> {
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
    Numbers { card: bool },
    Both { card: bool },
    ProbeD6,
    TextProbe,
    Preview(Proposal),
    Suggest(String),
    Offer(Proposal),
    Shell(Vec<String>),
    Live(String),
}

struct Settled {
    offer: String,
    receipt: Card,
}

fn proposal(path: &str) -> Result<Proposal> {
    Ok(Proposal::from_json(&fs::read(path)?).map_err(|_| "Invalid proposal JSON")?)
}

pub(super) async fn run() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mode = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => Mode::Finder,
        ["--numbers"] => Mode::Numbers { card: false },
        ["--numbers", "--card"] => Mode::Numbers { card: true },
        ["--both"] => Mode::Both { card: false },
        ["--both", "--card"] => Mode::Both { card: true },
        ["--probe-d6"] => Mode::ProbeD6,
        ["--text-probe"] => Mode::TextProbe,
        ["--preview", path] => Mode::Preview(proposal(path)?),
        ["--suggest", path] => Mode::Suggest(path.into()),
        ["--offer", path] => Mode::Offer(proposal(path)?),
        ["--shell", "--live", config] => Mode::Live(config.into()),
        ["--shell", ref paths @ ..] if !paths.is_empty() => {
            Mode::Shell(paths.iter().map(|path| (*path).to_owned()).collect())
        }
        _ => {
            return Err(
                "Usage: carry-desktop [--shell --live <config.json> | --shell <scenario.json | folder>... | --numbers [--card] | --both [--card] | --probe-d6 | --text-probe | --preview <scenario.json> | --suggest <routine.json> | --offer <scenario.json>]".into(),
            );
        }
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
        Mode::Offer(proposal) => offer::run(proposal, mtm).await,
        Mode::Shell(paths) => shell::scenarios(&paths, mtm).await,
        Mode::Live(config) => shell::live(&config, mtm).await,
        Mode::Numbers { card } | Mode::Both { card } => {
            let mut more: Vec<Box<dyn Surface>> = vec![];
            if matches!(mode, Mode::Both { .. }) {
                more.push(Box::new(Finder::alongside()?));
            }
            run_demo(Numbers::open()?, more, card, mtm, async |sheet| {
                let (decision, trace) = numbers::decide(sheet)?;
                Some((Ok(decision), trace))
            })
            .await
        }
        Mode::Finder => {
            let (client, model) = openai()?;
            run_demo(Finder::open()?, vec![], true, mtm, async |context| {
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
    let (cell, method) = loop {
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
    let chip = ["Preview · D6".to_owned()];
    let sample = carry_desktop::sample::p104();
    let value = sample.destinations.first().map_or("", String::as_str);
    ui::linger(ui::ghost(&cell, value, &chip, mtm), 10.);
    Ok(())
}

async fn run_demo<E: Eq, D: Demo<E>>(
    mut desk: D,
    mut more: Vec<Box<dyn Surface>>,
    card_only: bool,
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
        thread::sleep(Duration::from_millis(300));
    };
    let Some((decision, trace)) = decide(&context).await else {
        return Ok(());
    };
    let result = decision
        .map_err(Into::into)
        .and_then(|decision| present(&mut desk, &mut more, card_only, &context, decision, mtm));
    if let Err(error) = trace.export_if_configured().await {
        eprintln!("{error}");
    }
    result
}

fn present<E: Eq, D: Demo<E>>(
    desk: &mut D,
    more: &mut [Box<dyn Surface>],
    card_only: bool,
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
            if let Some(anchor) = refresh()? {
                println!("{}", question.question);
                for (i, option) in question.options.iter().enumerate() {
                    println!("  {}. {option}", i + 1);
                }
                ui::show(anchor, &Card::ask(&question), 6., mtm);
            }
            return Ok(());
        }
        Decision::Offer(offer) => offer,
    };
    let cell = if card_only { None } else { desk.cell(context)? };
    let Some(mut anchor) = refresh()? else {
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
    let mut card = Card::offer(&plan);
    card.title = more
        .iter()
        .map(|target| target.follow_on(destination))
        .fold(plan.changes[0].summary.clone(), |title, next| {
            format!("{title} and {next}")
        });
    let Some(approval) = offer.bind(&plan.changes) else {
        return Ok(());
    };
    println!("{} ({})", card.title, plan.reason);
    let pick = if let Some((cell, method)) = cell
        && let Some((target, chip)) = carry_desktop::preview::Ghost::Offer.cell(&plan)
    {
        println!("Showing {} in D6 (placed via {method})", target.value);
        anchor = NSPoint::new(cell.x + cell.width / 2., cell.y + cell.height + 6.);
        ui::hold(D::APP, ui::ghost(&cell, &target.value, &chip, mtm), false)?
    } else {
        ui::accept(D::APP, anchor, &card, plan.alternative.is_some(), mtm)?
    };
    let cancel = |message: &str| ui::show(anchor, &Card::receipt(message, false), 2.5, mtm);
    let exit = match pick {
        Pick::Primary => match refresh() {
            Ok(Some(_)) => None,
            Ok(None) => {
                cancel("Something changed. Nothing was done.");
                Some(OfferExit::ContextChanged)
            }
            Err(error) => {
                cancel("Couldn’t recheck the offer. Nothing was done.");
                approval.end(OfferExit::RefreshError);
                return Err(error);
            }
        },
        Pick::Dismissed => Some(OfferExit::Dismissed),
        Pick::TimedOut => Some(OfferExit::TimedOut),
        Pick::Interrupted | Pick::Alternative | Pick::All => return Ok(()),
    };
    if let Some(exit) = exit {
        approval.end(exit);
        return Ok(());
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
    let result = Card::applied(&plan.changes, &applied);
    println!("{}", result.title);
    ui::show(anchor, &result, 3., mtm);
    Ok(())
}
