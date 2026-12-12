mod keys;
mod overlay;
use carry::native::Native;
use carry::{
    Agent, Change, Decision, Key, Model, Observation, Surface, browser::Browser, memory::Memory,
};
use std::time::Duration;

const USAGE: &str = "carry --browser SESSION [--item LABEL --match LABEL...] [--memory FILE] [--infer LABEL] [--trace] [--langfuse]\ncarry --app NAME --item LABEL --match LABEL... [--memory FILE] [--infer LABEL] [--trace] [--langfuse]\ncarry --memory FILE --forget";

#[derive(Default)]
struct Options {
    app: Option<String>,
    browser: Option<String>,
    item: Option<String>,
    facts: Vec<String>,
    file: Option<String>,
    infer: Option<String>,
    trace: bool,
    export: bool,
    forget: bool,
}

fn options() -> Result<Options, &'static str> {
    let mut args = std::env::args().skip(1);
    let mut opts = Options::default();
    while let Some(arg) = args.next() {
        let mut next = || {
            args.next()
                .filter(|v| !v.trim().is_empty() && !v.starts_with('-'))
                .ok_or(USAGE)
        };
        match arg.as_str() {
            "--app" if opts.app.is_none() => opts.app = Some(next()?),
            "--browser" if opts.browser.is_none() => opts.browser = Some(next()?),
            "--item" if opts.item.is_none() => opts.item = Some(next()?),
            "--match" => opts.facts.push(next()?),
            "--infer" if opts.infer.is_none() => opts.infer = Some(next()?),
            "--memory" if opts.file.is_none() => opts.file = Some(next()?),
            "--trace" => opts.trace = true,
            "--langfuse" => opts.export = true,
            "--forget" => opts.forget = true,
            _ => return Err(USAGE),
        }
    }
    if let Some(label) = &opts.infer {
        if opts.item.is_none() || opts.item.as_ref() == Some(label) || opts.forget {
            return Err(USAGE);
        }
        if !opts.facts.contains(label) {
            opts.facts.push(label.clone());
        }
    }
    Ok(opts)
}

async fn watch<S: Surface>(
    mut agent: Agent,
    surface: &mut S,
    opts: Options,
    mut idle: impl FnMut(&mut S),
    mut hint: impl FnMut(&mut S, &Observation, &[Change], usize, Duration) -> Key,
) {
    loop {
        let trace = match agent.observe(surface).await {
            Ok(Some(Decision::Offer(review))) => {
                review.present(|s, o, c, a, t| hint(*s, o, c, a, t))
            }
            Ok(Some(Decision::Quiet(t) | Decision::Failed(t))) => t,
            Ok(None) => {
                match agent.next_read() {
                    Some(delay) => tokio::time::sleep(delay).await,
                    None => idle(surface),
                }
                continue;
            }
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(650)).await;
                continue;
            }
        };
        if opts.trace {
            println!("{}", trace.json())
        }
        if opts.export
            && let Err(error) = trace.export_if_configured().await
        {
            eprintln!("{error}")
        }
    }
}

fn run() -> Result<(), &'static str> {
    let opts = options()?;
    let memory = || {
        opts.file
            .as_deref()
            .map(Memory::open)
            .transpose()
            .map(|m| m.unwrap_or_default())
            .map_err(|_| "Cannot read private examples")
    };
    if opts.forget {
        if opts.app.is_some()
            || opts.browser.is_some()
            || opts.item.is_some()
            || !opts.facts.is_empty()
            || opts.file.is_none()
            || opts.trace
            || opts.export
        {
            return Err(USAGE);
        }
        return memory()?
            .forget()
            .map_err(|_| "Could not clear private examples");
    }
    let agent = || {
        let mut agent = Agent::new(memory()?);
        if let Some(label) = &opts.infer {
            agent = agent.with_model(Model::from_env(label)?);
        }
        Ok::<_, &'static str>(agent)
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot start Carry")?;
    match (&opts.browser, &opts.app) {
        (Some(session), None) => {
            let mut browser =
                Browser::new(session, opts.item.clone(), opts.facts.clone()).map_err(|_| USAGE)?;
            runtime.block_on(watch(
                agent()?,
                &mut browser,
                opts,
                Browser::wait_for_change,
                |s, o, c, a, t| s.hint(o, c, a, t),
            ));
        }
        (None, Some(app)) if !opts.facts.is_empty() => {
            let app = app.clone();
            let item = opts.item.clone().ok_or(USAGE)?;
            let agent = agent()?;
            Native::observe(&app, &item, &opts.facts).map_err(|_| USAGE)?;
            #[cfg(target_os = "macos")]
            objc2::rc::autoreleasepool(|_| agent_desktop_macos::ensure_cocoa_multithreaded())
                .map_err(|_| "Cannot start desktop observation")?;
            overlay::run(move |ui| {
                let Ok(mut desktop) = Native::observe(&app, &item, &opts.facts) else {
                    return;
                };
                runtime.block_on(watch(
                    agent,
                    &mut desktop,
                    opts,
                    |_| std::thread::sleep(Duration::from_millis(120)),
                    |s, o, c, _, t| {
                        if let [single] = c {
                            keys::hint(&ui, s, o, single, t)
                        } else {
                            Key::Hidden
                        }
                    },
                ));
            });
        }
        _ => return Err(USAGE),
    }
    Ok(())
}

fn main() {
    if matches!(std::env::args().nth(1).as_deref(), Some("-h" | "--help")) {
        println!("{USAGE}");
    } else if let Err(message) = run() {
        eprintln!("{message}");
        std::process::exit(2)
    }
}
