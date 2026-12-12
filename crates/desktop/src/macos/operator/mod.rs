mod desk;
mod display;
mod textedit;

use self::{
    desk::MacDesk,
    display::{Display, Geometry, escape_watch},
    textedit::TextEdit,
};
use super::{Result, finder::Finder, numbers::Numbers, ui::AgentCursor};
use carry_agent::{
    Adapter, OpenAI, Step,
    operator::{Actuator, Limits, ModelPilot, Operator, Screen, Stop, Task, Turn},
    receipt,
};
use carry_desktop::{
    actuate::{Actuators, Guard},
    background::{Controls, Operated},
};
use objc2::MainThreadMarker;
use serde_json::json;
use std::{
    env,
    error::Error,
    fs,
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    thread,
    time::Duration,
};

type Surface = Box<dyn Adapter<Error = Box<dyn Error>>>;

fn surface(app: &str) -> Result<Surface> {
    Ok(match app {
        "Numbers" => Box::new(Numbers::open()?),
        "Finder" => Box::new(Finder::alongside()?),
        "TextEdit" => Box::new(TextEdit::open()?),
        other => return Err(format!("Operator mode has no read-back for {other}").into()),
    })
}

fn setting<T: std::str::FromStr>(name: &str, default: T) -> T {
    env::var(name)
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(default)
}

pub(super) async fn run(
    path: &str,
    real_mouse: bool,
    client: OpenAI,
    model: String,
    mtm: MainThreadMarker,
) -> Result<()> {
    let task: Task = serde_json::from_str(&fs::read_to_string(path)?)?;
    let mut surfaces = task
        .changes
        .iter()
        .map(|change| surface(&change.app))
        .collect::<Result<Vec<_>>>()?;
    thread::sleep(Duration::from_secs(setting("CARRY_OPERATOR_SETTLE", 2)));
    let geometry = Geometry::main(mtm);
    let limits = Limits {
        steps: setting("CARRY_OPERATOR_STEPS", Limits::default().steps),
        budget: Duration::from_secs(setting("CARRY_OPERATOR_SECONDS", 120)),
    };
    let model = env::var("CARRY_OPERATOR_MODEL").unwrap_or(model);
    let effort = Some(setting("CARRY_OPERATOR_EFFORT", "low".to_owned())).filter(|e| !e.is_empty());
    println!(
        "Operating with {model} (reasoning {effort:?}, {}, Esc stops): {}",
        if real_mouse {
            "real mouse allowed"
        } else {
            "hands off your mouse"
        },
        task.goal
    );
    let mut operator = Operator {
        pilot: ModelPilot::new(client, &model, effort.clone()),
        screen: Display {
            geometry,
            shots: env::var_os("CARRY_OPERATOR_SHOTS").map(PathBuf::from),
            frames: 0,
            timings: Vec::new(),
        },
        hands: Actuators::new(
            MacDesk::new(),
            AgentCursor::new(mtm),
            geometry.points,
            real_mouse,
        ),
        limits,
    };
    let escape = escape_watch();
    let mut shown = 0;
    let mut steps: Vec<Step<'_, Box<dyn Error>>> = task
        .changes
        .iter()
        .zip(surfaces.iter_mut())
        .map(|(change, surface)| (change, &mut **surface as &mut dyn Adapter<Error = _>))
        .collect();
    let mut seen = |turn: &Turn| {
        println!(
            "step {}: {turn} ({}) think {} ms, act {} ms",
            shown + 1,
            turn.reason,
            turn.think.as_millis(),
            turn.took.as_millis()
        );
        shown += 1;
    };
    let report = operator
        .run(
            &task,
            &mut steps,
            &|| escape.load(Ordering::Relaxed),
            &mut seen,
        )
        .await;
    escape.store(true, Ordering::Relaxed);
    let verified = if report.stop == Stop::Done {
        let receipt = receipt(&task.changes, &report.applied);
        println!("{}", receipt.title);
        for line in &receipt.lines {
            println!("  {line}");
        }
        receipt.verified
    } else {
        println!("{}", report.stop);
        false
    };
    let mix: std::collections::BTreeMap<String, usize> =
        [Actuator::Ax, Actuator::Pid, Actuator::Hid]
            .into_iter()
            .map(|actuator| {
                let count = report
                    .turns
                    .iter()
                    .filter(|turn| turn.by == Some(actuator))
                    .count();
                (actuator.to_string(), count)
            })
            .collect();
    let summary = json!({
        "model": model,
        "effort": effort,
        "stop": format!("{:?}", report.stop),
        "verified": report.verified(),
        "steps": report.turns.len(),
        "elapsed_ms": report.elapsed.as_millis(),
        "think_ms": report.turns.iter().map(|turn| turn.think.as_millis()).collect::<Vec<_>>(),
        "act_ms": report.turns.iter().map(|turn| turn.took.as_millis()).collect::<Vec<_>>(),
        "observe_ms": operator.screen.timings.iter().map(Duration::as_millis).collect::<Vec<_>>(),
        "actions": report.turns.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "real_mouse": real_mouse,
        "means": operator.hands.steps.iter().map(|step| step.means.map(|means| means.to_string())).collect::<Vec<_>>(),
        "tried": operator.hands.steps.iter().map(|step| step.tried.clone()).collect::<Vec<_>>(),
        "cursor_moved": operator.hands.steps.iter().map(|step| step.cursor_moved).collect::<Vec<_>>(),
        "mix": mix,
    });
    println!("OPERATOR {summary}");
    operator.hands.pointer.settle(verified);
    Ok(())
}

fn appkit(mtm: MainThreadMarker) -> Result<()> {
    objc2::rc::autoreleasepool(|_| agent_desktop_macos::ensure_cocoa_multithreaded())?;
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();
    Ok(())
}

fn brief(goal: &str, places: &[PathBuf]) -> String {
    let places = places
        .iter()
        .map(|place| place.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "{goal}\nWork only on the files in {places}. They are copies, open in Finder. Save every change before you answer done."
    )
}

const OPENED: [&str; 6] = ["app", "txt", "pdf", "rtf", "md", "png"];
const MOST_OPENED: usize = 6;

fn tidy(places: &[PathBuf]) {
    for place in places {
        let mut prefixes = vec![place.display().to_string()];
        if let Ok(real) = fs::canonicalize(place) {
            prefixes.push(real.display().to_string());
        }
        for prefix in prefixes {
            let prefix = prefix.replace('"', "");
            let script = [
                "tell application \"Finder\"".to_owned(),
                "repeat with w in (get every Finder window)".to_owned(),
                "try".to_owned(),
                format!("if (POSIX path of (target of w as alias)) starts with \"{prefix}\" then close w"),
                "end try".to_owned(),
                "end repeat".to_owned(),
                "end tell".to_owned(),
                format!("if application \"TextEdit\" is running then tell application \"TextEdit\" to close (every document whose path starts with \"{prefix}\") saving no"),
                format!("if application \"Preview\" is running then tell application \"Preview\" to close (every document whose path starts with \"{prefix}\") saving no"),
            ];
            let mut osascript = std::process::Command::new("osascript");
            for line in script {
                osascript.arg("-e").arg(line);
            }
            let _ = osascript.output();
        }
    }
}

fn is_app(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|ext| ext == "app")
}

fn opened(places: &[PathBuf]) -> Vec<PathBuf> {
    let mut opened = places.to_vec();
    for place in places {
        let Ok(entries) = fs::read_dir(place) else {
            continue;
        };
        let mut found = entries
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| OPENED.contains(&ext.to_lowercase().as_str()))
            })
            .collect::<Vec<_>>();
        found.sort();
        opened.extend(found.into_iter().take(MOST_OPENED));
    }
    opened
}

pub(super) async fn goal(
    goal: &str,
    places: &[PathBuf],
    controls: Controls<'_>,
) -> Result<Operated> {
    let Controls { seen, stop, ask } = controls;
    let mtm = MainThreadMarker::new().ok_or("The operator runs on the main thread")?;
    appkit(mtm)?;
    let (client, model) = carry_agent::openai()?;
    let opened = opened(places);
    for place in &opened {
        let mut open = std::process::Command::new("open");
        if is_app(place) {
            open.arg("-n");
        }
        open.arg(place).status()?;
    }
    thread::sleep(Duration::from_secs(setting("CARRY_OPERATOR_SETTLE", 2)));
    let geometry = Geometry::main(mtm);
    let model = env::var("CARRY_OPERATOR_MODEL").unwrap_or(model);
    let effort = Some(setting("CARRY_OPERATOR_EFFORT", "low".to_owned())).filter(|e| !e.is_empty());
    let halted = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut operator = Operator {
        pilot: ModelPilot::new(client, &model, effort),
        screen: Display {
            geometry,
            shots: env::var_os("CARRY_OPERATOR_SHOTS").map(PathBuf::from),
            frames: 0,
            timings: Vec::new(),
        },
        hands: Actuators::new(
            MacDesk::new(),
            AgentCursor::new(mtm),
            geometry.points,
            false,
        )
        .guarded(Guard {
            allowed: None,
            asker: Box::new(ask),
            halted: halted.clone(),
        }),
        limits: Limits {
            steps: setting("CARRY_OPERATOR_STEPS", Limits::default().steps),
            budget: Duration::from_secs(setting("CARRY_OPERATOR_SECONDS", 120)),
        },
    };
    let task = Task {
        goal: brief(goal, places),
        changes: Vec::new(),
    };
    let escape = escape_watch();
    let mut none: Vec<Step<'_, Box<dyn Error>>> = Vec::new();
    let report = operator
        .run(
            &task,
            &mut none,
            &|| escape.load(Ordering::Relaxed) || stop() || halted.load(Ordering::Relaxed),
            &mut |turn: &Turn| seen(&turn.to_string()),
        )
        .await;
    escape.store(true, Ordering::Relaxed);
    let screenshot = operator.screen.observe().ok().map(|frame| frame.image);
    tidy(places);
    for app in opened.iter().filter(|place| is_app(place)) {
        let _ = std::process::Command::new("pkill")
            .arg("-f")
            .arg(app.join("Contents/MacOS"))
            .status();
    }
    operator.hands.pointer.settle(report.stop == Stop::Done);
    Ok(Operated {
        finished: report.stop == Stop::Done,
        stop: report.stop.to_string(),
        steps: report.turns.len(),
        screenshot,
    })
}
