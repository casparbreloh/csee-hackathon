use carry_observation::{
    capture::CaptureOptions,
    decision_step::OpenAiDecisionProvider,
    event_workflow::{DecisionMode, SignalFrame, Workflow},
    inspector::Inspector,
    request_profiles::RequestProfiles,
};
use std::{error::Error, fs, path::PathBuf, time::Duration};

#[derive(Default)]
struct ReplayOptions {
    signals: Option<PathBuf>,
    workflow: Option<PathBuf>,
    record: Option<PathBuf>,
    live: bool,
    interval: Option<u64>,
}

struct Replay {
    frames: Vec<SignalFrame>,
    workflow: Workflow,
    decisions: DecisionMode,
    interval: Duration,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let mut assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("inspector/dist");
    let mut port = 8787;
    let mut options = CaptureOptions::default();
    let mut profiles = None;
    let mut replay = ReplayOptions::default();
    while let Some(arg) = args.next() {
        match arg.to_str().ok_or("invalid option encoding")? {
            "--port" => {
                port = args
                    .next()
                    .ok_or("missing port")?
                    .to_str()
                    .ok_or("invalid port encoding")?
                    .parse()?
            }
            "--assets" => assets = args.next().ok_or("missing asset directory")?.into(),
            "--signals" => {
                replay.signals = Some(args.next().ok_or("missing signal trace path")?.into())
            }
            "--workflow" => {
                replay.workflow = Some(args.next().ok_or("missing workflow path")?.into())
            }
            "--decision-record" => {
                replay.record = Some(args.next().ok_or("missing decision record path")?.into())
            }
            "--live-decisions" => replay.live = true,
            "--replay-interval-ms" => {
                replay.interval = Some(
                    args.next()
                        .ok_or("missing replay interval")?
                        .to_str()
                        .ok_or("invalid interval encoding")?
                        .parse()?,
                )
            }
            "--request-permission" => options.request_permission = true,
            "--purchase-selections" => options.purchase_selections = true,
            "--profiles" => {
                if profiles.is_some() {
                    return Err("--profiles can only be supplied once".into());
                }
                profiles = Some(PathBuf::from(
                    args.next().ok_or("missing path for --profiles")?,
                ));
            }
            "--help" | "-h" => {
                println!(
                    "observation-inspector [--port N] [--assets DIRECTORY] [--request-permission] [--purchase-selections] [--profiles PATH]\n\
                     observation-inspector [--port N] [--assets DIRECTORY] --signals PATH --workflow PATH [--decision-record PATH | --live-decisions] [--replay-interval-ms N]"
                );
                return Ok(());
            }
            arg => return Err(format!("unknown argument: {arg}").into()),
        }
    }
    let replay = replay
        .load(options.purchase_selections || options.request_permission || profiles.is_some())?;
    if let Some(path) = profiles {
        options.request_profiles = RequestProfiles::load(&path)?;
        options.purchase_selections = true;
    }
    if !assets.join("index.html").is_file() {
        return Err(format!(
            "Inspector assets missing at {}; build the frontend first",
            assets.display()
        )
        .into());
    }
    let listener = Inspector::listen(port).await?;
    let address = listener.local_addr()?;
    let inspector = if replay.is_some() {
        Inspector::for_signal_replay()
    } else {
        Inspector::for_capture(&options)
    };
    let capture = replay.is_none().then_some(options);
    let router = inspector.router(address, assets, capture);
    println!("Observation inspector: http://{address}/");
    if let Some(replay) = replay {
        tokio::spawn(async move {
            if let Err(error) = inspector
                .run_signals(
                    replay.workflow,
                    replay.decisions,
                    replay.frames,
                    replay.interval,
                )
                .await
            {
                eprintln!("Workflow replay stopped: {error}");
            }
        });
    }
    axum::serve(listener, router).await?;
    Ok(())
}

impl ReplayOptions {
    fn load(self, capture: bool) -> Result<Option<Replay>, Box<dyn Error>> {
        let Self {
            signals,
            workflow,
            record,
            live,
            interval,
        } = self;
        let Some(signals) = signals else {
            if workflow.is_some() || record.is_some() || live || interval.is_some() {
                return Err("workflow replay options require --signals".into());
            }
            return Ok(None);
        };
        let path = workflow.ok_or("--signals requires --workflow")?;
        if capture || (live && record.is_some()) {
            return Err(
                "signal replay cannot use capture options or combine recorded and live decisions"
                    .into(),
            );
        }
        let workflow = Workflow::from_json(&fs::read_to_string(path)?)?;
        if !workflow.has_decisions() && (live || record.is_some()) {
            return Err("decision options require a workflow with a decide step".into());
        }
        let frames: Vec<_> = fs::read_to_string(signals)?
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?;
        let decisions = if let Some(record) = record {
            DecisionMode::Recorded(serde_json::from_reader(fs::File::open(record)?)?)
        } else if live {
            DecisionMode::Live(Box::new(OpenAiDecisionProvider::from_env()?))
        } else {
            DecisionMode::Disabled
        };
        Ok(Some(Replay {
            frames,
            workflow,
            decisions,
            interval: Duration::from_millis(interval.unwrap_or(1000)),
        }))
    }
}
