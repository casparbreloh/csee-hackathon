mod finder;
mod numbers;
mod suggestion;

use self::{
    finder::Finder,
    numbers::Numbers,
    suggestion::{Card, Pick},
};
use carry_agent::{
    Context, Decision, Demonstration, OpenAI, Outcome, Proposal, PurchaseDesk, Request, Trace,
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

trait Demo: PurchaseDesk<Error = Box<dyn Error>> {
    const APP: &'static str;
    const ACTION: &'static str;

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
    Numbers,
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
        ["--numbers"] => Mode::Numbers,
        ["--preview", path] => Mode::Preview(load_proposal(path)?),
        _ => return Err("Usage: carry-desktop [--numbers | --preview <scenario.json>]".into()),
    };
    objc2::rc::autoreleasepool(|_| agent_desktop_macos::ensure_cocoa_multithreaded())?;
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();
    let numbers = match mode {
        Mode::Preview(proposal) => {
            suggestion::preview(&proposal, mtm);
            return Ok(());
        }
        Mode::Numbers => true,
        Mode::Finder => false,
    };
    let client = openai_client()?;
    if numbers {
        run_demo(Numbers::open()?, client, mtm).await
    } else {
        run_demo(Finder::open()?, client, mtm).await
    }
}

async fn run_demo<D: Demo>(mut desk: D, client: OpenAI, mtm: MainThreadMarker) -> Result<()> {
    let start = Instant::now();
    let context = loop {
        if let Some((_, context)) = desk.observe()? {
            break context;
        }
        if start.elapsed() >= Duration::from_secs(90) {
            return Err("Selection timed out. Check Accessibility and the demo selection.".into());
        }
        thread::sleep(Duration::from_millis(300));
    };
    let model = model_name();
    println!("Checking selection with {model}");
    let (decision, mut trace) = Trace::decide(&client, &model, &context).await;
    let result = decision
        .map_err(Into::into)
        .and_then(|decision| present(&mut desk, mtm, decision, &mut trace));
    if let Err(error) = trace.export_if_configured().await {
        eprintln!("{error}");
    }
    result
}

fn present<D: Demo>(
    desk: &mut D,
    mtm: MainThreadMarker,
    decision: Decision,
    trace: &mut Trace,
) -> Result<()> {
    let offer = match decision {
        Decision::Wait => return Ok(()),
        Decision::Ask(question) => {
            println!("{}", question.question);
            for (i, option) in question.options.iter().enumerate() {
                println!("  {}. {option}", i + 1);
            }
            return Ok(());
        }
        Decision::Offer(offer) => offer,
    };
    let Some((anchor, _)) = desk.observe()?.filter(|(_, now)| {
        now.selected.as_ref() == Some(offer.request())
            && now.destinations.iter().any(|d| d == offer.destination())
    }) else {
        println!("Selection changed while deciding");
        return Ok(());
    };
    let plan = offer.plan();
    let mut card = Card::offer(&plan);
    card.title = format!("{} {}", D::ACTION, offer.destination());
    println!("{} ({})", card.title, plan.reason);
    let pick = suggestion::accept(D::APP, anchor, &card, plan.alternative.is_some(), mtm)?;
    if pick != Some(Pick::Primary) {
        trace.dismiss();
        return Ok(());
    }
    let verified = format!("Verified in {}", offer.destination());
    let outcome = trace.accept(offer, desk)?;
    println!("{outcome:?}");
    let message = match outcome {
        Outcome::Verified => verified.as_str(),
        Outcome::ContextChanged => "Selection changed. Cancelled.",
        Outcome::Unverified => "Check the result in the app",
    };
    let receipt = Card::receipt(message, outcome == Outcome::Verified);
    suggestion::show(anchor, &receipt, 2.5, mtm);
    Ok(())
}
