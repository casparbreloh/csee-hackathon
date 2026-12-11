mod finder;
mod numbers;
mod suggestion;

use self::{finder::Finder, numbers::Numbers};
use carry_agent::{
    Context, Decision, Demonstration, OpenAI, Outcome, PurchaseDesk, Request, Trace, model_name,
};
use carry_observation::Activity;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::NSPoint;
use std::{
    error::Error,
    thread,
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

pub(super) async fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let numbers = match (args.next().as_deref(), args.next()) {
        (None, None) => false,
        (Some("--numbers"), None) => true,
        _ => return Err("Usage: carry-desktop [--numbers]".into()),
    };
    objc2::rc::autoreleasepool(|_| agent_desktop_macos::ensure_cocoa_multithreaded())?;
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();
    let client = OpenAI::from_env()?;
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
        Decision::Ask { question } => {
            println!("{question}");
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
    let title = format!("{} {}", D::ACTION, offer.destination());
    println!("{title}");
    if !suggestion::accept(D::APP, anchor, &title, mtm)? {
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
    suggestion::receipt(anchor, message, outcome == Outcome::Verified, mtm);
    Ok(())
}
