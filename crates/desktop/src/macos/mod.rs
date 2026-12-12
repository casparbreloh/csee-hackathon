mod finder;
mod numbers;
mod suggestion;

use self::{
    finder::Finder,
    numbers::Numbers,
    suggestion::{Area, Card, Pick},
};
use carry_agent::{
    Change, Context, Decision, DecisionError, Demonstration, OfferExit, Proposal, PurchaseDesk,
    Request, Trace, model_name, openai_client,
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

trait Target: PurchaseDesk<Error = Box<dyn Error>> {
    fn change(&self, request: &Request, destination: &str) -> Change;
    fn follow_on(&self, destination: &str) -> String;
    fn ready(&self) -> Result<bool>;
    fn also(&self, destination: &str) -> String;
}

trait Demo<E = Context>: Target {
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

fn context(demonstrations: Vec<Demonstration>, recent: Activity) -> Context {
    Context {
        demonstrations,
        destinations: vec!["Vendor review".into()],
        selected: Some(Request {
            id: recent.item.clone(),
            queue: "Intake".into(),
        }),
        recent: vec![recent],
    }
}

enum Mode {
    Finder,
    Numbers { card: bool },
    Both { card: bool },
    ProbeD6,
    Preview(Proposal),
}

fn load_proposal(path: &str) -> Result<Proposal> {
    let mut scenario: serde_json::Value = serde_json::from_str(&fs::read_to_string(path)?)?;
    let proposal = match scenario.get_mut("expected") {
        Some(expected) => expected.take(),
        None => scenario,
    };
    Ok(serde_json::from_value(proposal)?)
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
        ["--preview", path] => Mode::Preview(load_proposal(path)?),
        _ => {
            return Err(
                "Usage: carry-desktop [--numbers [--card] | --both [--card] | --probe-d6 | --preview <scenario.json>]".into(),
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
            suggestion::preview(&proposal, mtm);
            Ok(())
        }
        Mode::ProbeD6 => probe_d6(mtm),
        Mode::Numbers { card } | Mode::Both { card } => {
            let mut more: Vec<Box<dyn Target>> = vec![];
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
            let client = openai_client()?;
            run_demo(Finder::open()?, vec![], true, mtm, async |context| {
                let model = model_name();
                println!("Checking selection with {model}");
                Some(Trace::decide(&client, &model, context).await)
            })
            .await
        }
    }
}

fn probe_d6(mtm: MainThreadMarker) -> Result<()> {
    let numbers = Numbers::open()?;
    println!("Click the Numbers sheet to focus it");
    let start = Instant::now();
    let (cell, method) = loop {
        if let Some(found) = numbers.d6()? {
            break found;
        }
        if start.elapsed() >= Duration::from_secs(30) {
            return Err("No focused Numbers window. Check Accessibility.".into());
        }
        thread::sleep(Duration::from_millis(300));
    };
    println!(
        "D6 via {method}: x {:.0}, y {:.0}, {:.0} × {:.0}",
        cell.x, cell.y, cell.width, cell.height
    );
    let chip = [
        "Tab accept · Esc dismiss".to_owned(),
        "+ also moves P-104.txt to Vendor review in Finder".to_owned(),
        "like 2 past runs".to_owned(),
    ];
    suggestion::linger(suggestion::ghost(&cell, "Vendor review", &chip, mtm), 10.);
    Ok(())
}

async fn run_demo<E: Eq, D: Demo<E>>(
    mut desk: D,
    mut more: Vec<Box<dyn Target>>,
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
    let Some((decision, mut trace)) = decide(&context).await else {
        return Ok(());
    };
    let result = decision.map_err(Into::into).and_then(|decision| {
        present(
            &mut desk, &mut more, card_only, &context, decision, &mut trace, mtm,
        )
    });
    if let Err(error) = trace.export_if_configured().await {
        eprintln!("{error}");
    }
    result
}

fn present<E: Eq, D: Demo<E>>(
    desk: &mut D,
    more: &mut [Box<dyn Target>],
    card_only: bool,
    context: &E,
    decision: Decision,
    trace: &mut Trace,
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
                suggestion::show(anchor, &Card::ask(&question), 6., mtm);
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
    println!("{} ({})", card.title, plan.reason);
    let pick = match cell.zip(plan.changes[0].value.as_deref()) {
        Some(((cell, method), value)) => {
            println!("Showing {value} in D6 (placed via {method})");
            let mut chip = vec!["Tab accept · Esc dismiss".to_owned()];
            chip.extend(more.iter().map(|target| target.also(destination)));
            match plan.runs {
                0 => {}
                1 => chip.push("like 1 past run".into()),
                n => chip.push(format!("like {n} past runs")),
            }
            anchor = NSPoint::new(cell.x + cell.width / 2., cell.y + cell.height + 6.);
            suggestion::hold(D::APP, suggestion::ghost(&cell, value, &chip, mtm), false)?
        }
        None => suggestion::accept(D::APP, anchor, &card, plan.alternative.is_some(), mtm)?,
    };
    let exit = match pick {
        Pick::Primary if refresh()?.is_some() => None,
        Pick::Primary => {
            let cancelled = Card::receipt("Something changed. Nothing was done.", false);
            suggestion::show(anchor, &cancelled, 2.5, mtm);
            Some(OfferExit::ContextChanged)
        }
        Pick::Dismissed => Some(OfferExit::Dismissed),
        Pick::TimedOut => Some(OfferExit::TimedOut),
        Pick::Interrupted | Pick::Alternative => return Ok(()),
    };
    if let Some(exit) = exit {
        trace.end_offer(exit);
        return Ok(());
    }
    let mut desks: Vec<&mut dyn PurchaseDesk<Error = Box<dyn Error>>> = vec![desk];
    desks.extend(
        more.iter_mut()
            .map(|target| &mut **target as &mut dyn PurchaseDesk<Error = Box<dyn Error>>),
    );
    let applied = trace.accept_each(offer, &mut desks);
    for (change, result) in plan.changes.iter().zip(&applied) {
        println!("{}: {result:?}", change.app);
    }
    let result = Card::applied(&plan.changes, &applied);
    println!("{}", result.title);
    suggestion::show(anchor, &result, 3., mtm);
    Ok(())
}
