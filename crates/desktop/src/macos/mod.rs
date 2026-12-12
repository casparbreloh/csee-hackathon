mod finder;
mod numbers;
mod offer;
mod text;
mod ui;

use self::{
    finder::Finder,
    numbers::Numbers,
    ui::{Area, Card, Pick},
};
use carry_agent::{
    Adapter, Change, Context, Decision, Demonstration, OpenAI, Proposal, Request, Step, Trace,
    model_name, openai_client,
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

type Result<T> = std::result::Result<T, Box<dyn Error>>;

trait Surface: Adapter<Error = Box<dyn Error>> {
    fn change(&self, request: &Request, destination: &str) -> Change;
    fn follow_on(&self, destination: &str) -> String;
    fn also(&self, destination: &str) -> String;

    fn locate(&self, _: &Change) -> Result<Option<(Area, &'static str)>> {
        Ok(None)
    }
}

trait Demo: Surface {
    const APP: &'static str;

    fn observe(&self) -> Result<Option<(NSPoint, Context)>>;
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
    TextProbe,
    Preview(Proposal),
    Offer(Proposal),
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
        ["--text-probe"] => Mode::TextProbe,
        ["--preview", path] => Mode::Preview(load_proposal(path)?),
        ["--offer", path] => Mode::Offer(load_proposal(path)?),
        _ => {
            return Err(
                "Usage: carry-desktop [--numbers [--card] | --both [--card] | --probe-d6 | --text-probe | --preview <scenario.json> | --offer <scenario.json>]".into(),
            );
        }
    };
    objc2::rc::autoreleasepool(|_| agent_desktop_macos::ensure_cocoa_multithreaded())?;
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();
    if let Mode::Preview(proposal) = &mode {
        ui::preview(proposal, mtm);
        return Ok(());
    }
    match mode {
        Mode::ProbeD6 => return probe_d6(mtm),
        Mode::TextProbe => return text::probe(mtm),
        Mode::Offer(proposal) => return offer::run(proposal, mtm).await,
        _ => {}
    }
    let client = openai_client()?;
    match mode {
        Mode::Numbers { card } => run_demo(Numbers::open()?, vec![], card, client, mtm).await,
        Mode::Both { card } => {
            let finder: Box<dyn Surface> = Box::new(Finder::alongside()?);
            run_demo(Numbers::open()?, vec![finder], card, client, mtm).await
        }
        _ => run_demo(Finder::open()?, vec![], true, client, mtm).await,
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
    ui::linger(ui::ghost(&cell, "Vendor review", &chip, mtm), 10.);
    Ok(())
}

async fn run_demo<D: Demo>(
    mut desk: D,
    mut more: Vec<Box<dyn Surface>>,
    card_only: bool,
    client: OpenAI,
    mtm: MainThreadMarker,
) -> Result<()> {
    let start = Instant::now();
    let (first_anchor, context) = loop {
        if let Some(observed) = desk.observe()? {
            break observed;
        }
        if start.elapsed() >= Duration::from_secs(90) {
            return Err("Selection timed out. Check Accessibility and the demo selection.".into());
        }
        thread::sleep(Duration::from_millis(300));
    };
    let model = model_name();
    println!("Checking selection with {model}");
    let (decision, mut trace) = Trace::decide(&client, &model, &context).await;
    let result = decision.map_err(Into::into).and_then(|decision| {
        present(
            &mut desk,
            &mut more,
            card_only,
            (first_anchor, &context),
            decision,
            &mut trace,
            mtm,
        )
    });
    if let Err(error) = trace.export_if_configured().await {
        eprintln!("{error}");
    }
    result
}

fn present<D: Demo>(
    desk: &mut D,
    more: &mut [Box<dyn Surface>],
    card_only: bool,
    (first_anchor, context): (NSPoint, &Context),
    decision: Decision,
    trace: &mut Trace,
    mtm: MainThreadMarker,
) -> Result<()> {
    let (offer, mut plan) = match (decision.proposal(), decision) {
        (Proposal::Offer(plan), Decision::Offer(offer)) => (offer, plan),
        (Proposal::Ask(question), _) => {
            println!("{}", question.question);
            for (i, option) in question.options.iter().enumerate() {
                println!("  {}. {option}", i + 1);
            }
            ui::show(first_anchor, &Card::ask(&question), 6., mtm);
            return Ok(());
        }
        _ => return Ok(()),
    };
    let Some((mut anchor, _)) = desk.observe()?.filter(|(_, now)| {
        now.selected.as_ref() == Some(offer.request())
            && now.destinations.iter().any(|d| d == offer.destination())
    }) else {
        println!("Selection changed while deciding");
        return Ok(());
    };
    let (request, destination) = (offer.request().clone(), offer.destination().to_owned());
    plan.runs = context.runs_to(&destination);
    plan.changes = std::iter::once(desk.change(&request, &destination))
        .chain(
            more.iter()
                .map(|target| target.change(&request, &destination)),
        )
        .collect();
    let mut card = Card::offer(&plan);
    card.title = more
        .iter()
        .map(|target| target.follow_on(&destination))
        .fold(plan.changes[0].summary.clone(), |title, next| {
            format!("{title} and {next}")
        });
    println!("{} ({})", card.title, plan.reason);
    let ghost = match (card_only, plan.in_place()) {
        (false, Some((change, _))) => desk
            .locate(change)?
            .zip(ui::shown(change))
            .map(|((cell, method), value)| (cell, method, value)),
        _ => None,
    };
    let pick = match ghost {
        Some((cell, method, value)) => {
            println!("Showing {value} in D6 (placed via {method})");
            let mut chip = vec!["Tab accept · Esc dismiss".to_owned()];
            chip.extend(more.iter().map(|target| target.also(&destination)));
            match plan.runs {
                0 => {}
                1 => chip.push("like 1 past run".into()),
                n => chip.push(format!("like {n} past runs")),
            }
            anchor = NSPoint::new(cell.x + cell.width / 2., cell.y + cell.height + 6.);
            ui::hold(D::APP, ui::ghost(&cell, &value, &chip, mtm), false)?
        }
        None => ui::accept(D::APP, anchor, &card, plan.alternative.is_some(), mtm)?,
    };
    if pick != Some(Pick::Primary) {
        trace.dismiss();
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
    let applied = trace.accept_changes(&mut steps);
    drop(offer);
    for (change, result) in plan.changes.iter().zip(&applied) {
        println!("{}: {result:?}", change.app);
    }
    let result = Card::applied(&plan.changes, &applied);
    println!("{}", result.title);
    ui::show(anchor, &result, 3., mtm);
    Ok(())
}
