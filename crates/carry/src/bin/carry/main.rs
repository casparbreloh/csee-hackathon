mod keys;
mod overlay;
use carry::{
    Agent, Change, Decision, Key, Model, Observation, Surface,
    adapters::{Browser, Desktop},
    memory::Memory,
    trace::{Langfuse, Trace},
};
use std::{sync::mpsc, time::Duration};
use tokio::runtime::{Builder, Runtime};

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

fn runtime() -> Result<Runtime, &'static str> {
    Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot start Carry")
}

fn delivery() -> Result<mpsc::SyncSender<Trace>, &'static str> {
    let client = Langfuse::from_env()?;
    let runtime = runtime()?;
    let (sender, queue) = mpsc::sync_channel(32);
    std::thread::Builder::new()
        .name("langfuse".into())
        .spawn(move || {
            for trace in queue {
                if let Err(error) = runtime.block_on(client.export(&trace)) {
                    eprintln!("{error}");
                }
            }
        })
        .map_err(|_| "Cannot start Langfuse export")?;
    Ok(sender)
}

async fn watch<S: Surface>(
    mut agent: Agent,
    surface: &mut S,
    report: impl Fn(Trace),
    mut idle: impl FnMut(&mut S),
    mut hint: impl FnMut(&mut S, &Observation, &[Change], Duration) -> Key,
) {
    loop {
        let trace = match agent.observe(surface).await {
            Ok(Some(Decision::Offer(review))) => review.present(|s, o, c, t| hint(*s, o, c, t)),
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
        report(trace)
    }
}

fn run() -> Result<(), &'static str> {
    let opts = options()?;
    if opts.forget {
        if opts.app.is_some()
            || opts.browser.is_some()
            || opts.item.is_some()
            || !opts.facts.is_empty()
            || opts.trace
            || opts.export
        {
            return Err(USAGE);
        }
        return Memory::forget_file(opts.file.as_deref().ok_or(USAGE)?)
            .map_err(|_| "Could not clear private examples");
    }
    let start = || {
        let memory = opts
            .file
            .as_deref()
            .map(Memory::open)
            .transpose()
            .map(|m| m.unwrap_or_default())
            .map_err(|_| "Cannot read private examples")?;

        let mut agent = Agent::new(memory);
        if let Some(label) = &opts.infer {
            agent = agent.with_model(Model::from_env(label)?);
        }
        let sender = opts.export.then(delivery).transpose()?;
        let report = move |trace: Trace| {
            if opts.trace {
                println!("{}", trace.json())
            }
            if let Some(sender) = &sender
                && sender.try_send(trace).is_err()
            {
                eprintln!("Langfuse export unavailable, dropped one trace")
            }
        };
        Ok::<_, &'static str>((agent, report))
    };
    let runtime = runtime()?;
    match (&opts.browser, &opts.app) {
        (Some(session), None) => {
            let mut browser =
                Browser::new(session, opts.item.clone(), opts.facts.clone()).map_err(|_| USAGE)?;
            let (agent, report) = start()?;
            runtime.block_on(watch(
                agent,
                &mut browser,
                report,
                Browser::wait_for_change,
                |s, o, c, t| s.hint(o, c, t),
            ));
        }
        (None, Some(app)) => {
            let item = opts.item.as_deref().ok_or(USAGE)?;
            let mut desktop = Desktop::observe(app, item, &opts.facts).map_err(|_| USAGE)?;
            let (agent, report) = start()?;
            #[cfg(target_os = "macos")]
            objc2::rc::autoreleasepool(|_| agent_desktop_macos::ensure_cocoa_multithreaded())
                .map_err(|_| "Cannot start desktop observation")?;
            overlay::run(move |ui| {
                runtime.block_on(watch(
                    agent,
                    &mut desktop,
                    report,
                    |_| std::thread::sleep(Duration::from_millis(120)),
                    |s, o, c, t| {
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
