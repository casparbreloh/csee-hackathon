mod browser;

use browser::{Browser, Outcome, Status};
use carry_agent::{
    complete::{MAX_SUFFIX_UNITS, after_pause},
    openai,
    text::Slot,
};
use carry_desktop::activity::{Feedback, Response};
use std::{error::Error, time::Duration};
use tokio::{runtime::Builder, signal, time};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const INVALID: &str = "The bound browser page changed or returned an invalid response";

pub(super) fn run(session: &str) -> Result<()> {
    if session.is_empty()
        || session == "default"
        || session.starts_with('-')
        || session.len() > 64
        || !session
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        return Err("Supply a named Agent Browser session other than default".into());
    }
    Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let browser = Browser::connect(session).await?;
            let result = tokio::select! {
                result = watch(&browser) => result,
                result = stop() => result,
            };
            result.and(browser.clear().await)
        })
}

async fn stop() -> Result<()> {
    #[cfg(unix)]
    {
        use signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result?,
            _ = term.recv() => (),
        }
    }
    #[cfg(not(unix))]
    signal::ctrl_c().await?;
    Ok(())
}

async fn watch(browser: &Browser<'_>) -> Result<()> {
    let (client, model) = openai()?;
    let mut feedback = Feedback::default();
    let mut shown: Option<(String, String)> = None;
    let mut previous = String::new();
    let mut ticks = time::interval(Duration::from_millis(80));
    ticks.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    println!("Browser activity ready. Tab accepts. Escape dismisses. Ctrl+C stops.");
    loop {
        ticks.tick().await;
        let page = browser.poll().await?;
        if let Some(Outcome { token, status }) = page.outcome {
            let (expected, label) = shown.take().ok_or(INVALID)?;
            if token != expected {
                return Err(INVALID.into());
            }
            let scope = (browser.origin.as_str(), label.as_str(), &[] as &[String]);
            match status {
                Status::Verified => {
                    feedback.record(scope, Response::Verified);
                    println!("Completion verified");
                }
                Status::Dismissed => {
                    feedback.record(scope, Response::Dismissed);
                    println!("Completion dismissed");
                }
                Status::Failed => println!("Completion not verified"),
                Status::Stale => (),
                Status::Shown | Status::Hidden => return Err(INVALID.into()),
            }
        }
        let Some(candidate) = page.candidate else {
            continue;
        };
        if shown.is_some() || candidate.token == previous || !candidate.fresh_token() {
            return Err(INVALID.into());
        }
        previous = candidate.token;
        let field = Slot {
            label: candidate.label,
            value: candidate.prefix,
            secure: false,
        };
        let signals = feedback.signals((&browser.origin, &field.label, &[]));
        let Some(suffix) = after_pause(&client, &model, &field, &[], signals).await else {
            continue;
        };
        if suffix.encode_utf16().count() > MAX_SUFFIX_UNITS || suffix.split_whitespace().count() > 8
        {
            continue;
        }
        if browser.show(&previous, &suffix).await? {
            shown = Some((previous.clone(), field.label));
            println!("Completion shown");
        }
    }
}
