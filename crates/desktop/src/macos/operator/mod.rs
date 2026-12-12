mod desk;
mod display;
mod textedit;

use self::{
    desk::MacDesk,
    display::{Display, Geometry, escape_watch},
    textedit::TextEdit,
};
use super::{
    Result,
    finder::Finder,
    numbers::Numbers,
    ui::{self, AgentCursor, Card, Tone},
};
use carry_agent::{
    Adapter, OpenAI, Step,
    operator::{Actuator, Limits, ModelPilot, Operator, Task, Turn},
};
use carry_desktop::actuate::Actuators;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::NSPanel;
use objc2_foundation::NSPoint;
use serde_json::json;
use std::{env, error::Error, fs, path::PathBuf, sync::atomic::Ordering, thread, time::Duration};

type Surface = Box<dyn Adapter<Error = Box<dyn Error>>>;

const SHOWN_STEPS: usize = 6;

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

fn progress(task: &Task, turns: &[String], limits: &Limits, real_mouse: bool) -> Card {
    let skipped = turns.len().saturating_sub(SHOWN_STEPS);
    Card {
        title: task.goal.clone(),
        items: turns
            .iter()
            .enumerate()
            .skip(skipped)
            .map(|(i, turn)| format!("{}. {turn}", i + 1))
            .collect(),
        lines: vec![format!(
            "Operator · step {} of {} · {} · Esc stops",
            turns.len() + 1,
            limits.steps,
            if real_mouse {
                "real mouse allowed"
            } else {
                "hands off your mouse"
            }
        )],
        badge: "⏵",
        tone: Tone::Offer,
    }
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
        "Operating with {model} (reasoning {effort:?}): {}",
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
    let anchor = NSPoint::new(geometry.points.0 - 250., geometry.points.1 - 330.);
    let mut panel: Retained<NSPanel> =
        ui::panel(anchor, &progress(&task, &[], &limits, real_mouse), mtm);
    ui::tick(0.05);
    let escape = escape_watch();
    let mut shown: Vec<String> = Vec::new();
    let mut steps: Vec<Step<'_, Box<dyn Error>>> = task
        .changes
        .iter()
        .zip(surfaces.iter_mut())
        .map(|(change, surface)| (change, &mut **surface as &mut dyn Adapter<Error = _>))
        .collect();
    let mut seen = |turn: &Turn| {
        println!(
            "step {}: {turn} ({}) think {} ms, act {} ms",
            shown.len() + 1,
            turn.reason,
            turn.think.as_millis(),
            turn.took.as_millis()
        );
        shown.push(turn.to_string());
        panel.orderOut(None);
        panel = ui::panel(anchor, &progress(&task, &shown, &limits, real_mouse), mtm);
        ui::tick(0.02);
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
    panel.orderOut(None);
    operator.hands.pointer.hide();
    let card = if report.stop == carry_agent::operator::Stop::Done {
        Card::applied(&task.changes, &report.applied)
    } else {
        Card::receipt(report.stop.to_string(), false)
    };
    println!("{}", card.title);
    for line in &card.items {
        println!("  {line}");
    }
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
    ui::show(anchor, &card, 3., mtm);
    Ok(())
}
