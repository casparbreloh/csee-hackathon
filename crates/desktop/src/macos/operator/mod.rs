mod desk;
mod display;
mod textedit;

use self::{
    desk::{MacDesk, front_title},
    display::{Display, Looked, escape_watch, main_screen},
    textedit::TextEdit,
};
use super::{
    Result, demonstrations,
    finder::Finder,
    numbers::Numbers,
    offer::{self, Kind},
    ui::AgentCursor,
};
use carry_agent::operator::warm;
use carry_agent::{
    Adapter, Change, OpenAI, Step, Target,
    operator::{
        Act, Actuator, Demonstration, Detail, Edited, Expect, Failure, Handled, Hands, Limits,
        ModelPilot, Observation, Operator, Replay, Screen, Stop, Task, Tier, Turn,
    },
    receipt,
};
use carry_desktop::{
    actuate::Actuators,
    marks::{MAX_PIXELS, View},
};
use carry_observation::{
    changes::{ChangeConfig, Edit},
    demonstrations::{NoKeyframes, Recorder},
};
use objc2::MainThreadMarker;
use serde::Deserialize;
use serde_json::json;
use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

type Surface = Box<dyn Adapter<Error = Box<dyn Error>>>;

struct InWindow {
    inner: Box<dyn Kind>,
    app: String,
    window: String,
}

impl InWindow {
    fn front(&self) -> Result<()> {
        match front_title(&self.app) {
            Some(title) if title == self.window => Ok(()),
            Some(title) => {
                Err(format!("{} shows “{title}”, not “{}”", self.app, self.window).into())
            }
            None => Err(format!("{} has no window in front", self.app).into()),
        }
    }
}

impl Adapter for InWindow {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool> {
        self.front()?;
        self.inner.current(change)
    }

    fn apply(&mut self, change: &Change) -> Result<bool> {
        self.front()?;
        self.inner.apply(change)
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        Ok(self.front().is_ok() && self.inner.holds(change)?)
    }
}

fn surface(change: &Change, window: Option<&str>) -> Result<(Surface, bool)> {
    Ok(match (change.app.as_str(), &change.target, window) {
        ("Numbers", _, _) => (Box::new(Numbers::open()?), true),
        ("Finder", _, _) => (Box::new(Finder::alongside()?), true),
        ("TextEdit", _, _) => (Box::new(TextEdit::open()?), false),
        (app, Target::Text { .. }, Some(window)) => (
            Box::new(InWindow {
                inner: offer::adapter(change)?,
                app: app.to_owned(),
                window: window.to_owned(),
            }),
            true,
        ),
        (other, _, _) => {
            return Err(format!(
                "Operator mode needs a window title to read {other} back. Add \"window\" to the scenario"
            )
            .into());
        }
    })
}

#[derive(Default, Deserialize)]
struct Scenario {
    #[serde(default)]
    window: Option<String>,
    #[serde(default)]
    demonstration: Option<Shown>,
    #[serde(default)]
    demonstration_case: Option<String>,
}

#[derive(Deserialize)]
struct Shown {
    steps: Vec<String>,
    #[serde(default)]
    keyframes: Vec<PathBuf>,
    #[serde(default)]
    edits: Vec<Edited>,
}

fn recorded(case: &str) -> Result<Demonstration> {
    let recorder = Recorder::new(demonstrations::store()?, ChangeConfig::new(), NoKeyframes)?;
    let found = recorder
        .cases()
        .iter()
        .find(|found| found.id == case)
        .ok_or_else(|| format!("No recorded demonstration {case}"))?;
    let (steps, keyframes) = recorder.store().demonstration(found)?.operator_input();
    let edits = found.steps.iter().map(edited).collect();
    Ok(Demonstration {
        steps,
        keyframes,
        edits,
    })
}

fn edited(step: &carry_observation::demonstrations::Step) -> Edited {
    let (role, label) = match &step.change {
        Edit::Field { label, role, .. } => (role.clone(), label.clone()),
        Edit::Cell { column, .. } => (None, Some(column.clone())),
        Edit::FileMove { .. } => (None, None),
    };
    Edited {
        app: step.app.name.clone(),
        window: step.window.clone(),
        role,
        label,
    }
}

fn demonstration(shown: Shown, folder: &Path) -> Result<Demonstration> {
    Ok(Demonstration {
        steps: shown.steps,
        keyframes: shown
            .keyframes
            .iter()
            .map(|path| fs::read(folder.join(path)))
            .collect::<std::io::Result<_>>()?,
        edits: shown.edits,
    })
}

struct Mac {
    display: Display,
    hands: Actuators<MacDesk, AgentCursor>,
    apps: Option<Vec<String>>,
}

impl Screen for Mac {
    fn observe(&mut self) -> std::result::Result<Observation, Failure> {
        let start = Instant::now();
        let survey = self.hands.survey(MAX_PIXELS);
        let mut looked = Looked {
            survey: start.elapsed(),
            ..Looked::default()
        };
        if let Some(apps) = &self.apps
            && !apps.iter().any(|app| app.eq_ignore_ascii_case(&survey.app))
        {
            return Err(format!(
                "“{}” is in front, and this run may only look at {}",
                survey.app,
                apps.join(", ")
            )
            .into());
        }
        let view = survey
            .view
            .unwrap_or_else(|| View::screen(self.hands.screen, MAX_PIXELS));
        let image = self.display.shoot(&view, &survey.marks, &mut looked)?;
        self.display.timings.push(looked);
        Ok(Observation {
            image,
            width: view.pixels.0,
            height: view.pixels.1,
            app: survey.app,
            title: survey.title,
            marks: survey.marks,
        })
    }
}

impl Hands for Mac {
    fn perform(&mut self, act: &Act, frame: &Observation) -> std::result::Result<Handled, Failure> {
        self.hands.perform(act, frame)
    }

    fn check(
        &mut self,
        expect: &Expect,
        frame: &Observation,
    ) -> std::result::Result<Option<String>, Failure> {
        self.hands.check(expect, frame)
    }
}

fn via(turn: &Turn) -> &'static str {
    match (&turn.act, turn.by) {
        (_, Some(Actuator::Adapter)) => "adapter",
        (_, None) if turn.refused.is_some() => "refused",
        (Act::Done { .. }, _) => "done",
        (Act::Click { .. }, _) => "pixel",
        (Act::Type { .. } | Act::Key { .. }, _) => "keys",
        _ => "mark",
    }
}

fn ms(duration: Duration) -> f64 {
    (duration.as_secs_f64() * 10_000.).round() / 10.
}

fn setting<T: std::str::FromStr>(name: &str, default: T) -> T {
    env::var(name)
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(default)
}

fn load_scenario(path: &Path) -> Result<(Task, Option<String>, Option<Demonstration>)> {
    let text = fs::read_to_string(path)?;
    let task = serde_json::from_str(&text)?;
    let scenario: Scenario = serde_json::from_str(&text)?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let shown = match (scenario.demonstration, scenario.demonstration_case) {
        (Some(shown), _) => Some(demonstration(shown, folder)?),
        (None, Some(case)) => Some(recorded(&case)?),
        (None, None) => None,
    };
    Ok((task, scenario.window, shown))
}

pub(super) async fn run(
    path: &str,
    real_mouse: bool,
    client: OpenAI,
    model: String,
    mtm: MainThreadMarker,
) -> Result<()> {
    let path = PathBuf::from(path);
    let (task, window, shown) =
        tokio::task::spawn_blocking(move || load_scenario(&path).map_err(|err| err.to_string()))
            .await??;
    if let Some(shown) = &shown {
        println!(
            "Following a demonstration: {} steps, {} keyframes",
            shown.steps.len(),
            shown.keyframes.len()
        );
    }
    let writes = setting("CARRY_OPERATOR_WRITES", 1) != 0;
    let (mut surfaces, writable): (Vec<_>, Vec<_>) = task
        .changes
        .iter()
        .map(|change| surface(change, window.as_deref()))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .map(|(surface, can)| (surface, can && writes))
        .unzip();
    let warming = (setting("CARRY_OPERATOR_WARM", 1) != 0).then(|| warm(&client));
    tokio::time::sleep(Duration::from_secs(setting("CARRY_OPERATOR_SETTLE", 2))).await;
    let warmed = warming.map(|warming| warming.is_finished());
    let screen = main_screen(mtm);
    let limits = Limits {
        steps: setting("CARRY_OPERATOR_STEPS", Limits::default().steps),
        budget: Duration::from_secs(setting("CARRY_OPERATOR_SECONDS", 120)),
    };
    let model = env::var("CARRY_OPERATOR_MODEL").unwrap_or(model);
    let effort = Some(setting("CARRY_OPERATOR_EFFORT", "low".to_owned())).filter(|e| !e.is_empty());
    let replan = Some(setting("CARRY_OPERATOR_REPLAN_EFFORT", "medium".to_owned()))
        .filter(|e| !e.is_empty());
    let fallback = env::var("CARRY_OPERATOR_FALLBACK_MODEL")
        .ok()
        .filter(|fallback| !fallback.trim().is_empty() && *fallback != model);
    let detail = match setting("CARRY_OPERATOR_DETAIL", "high".to_owned()).as_str() {
        "low" => Detail::Low,
        "hidden" => Detail::Hidden,
        _ => Detail::High,
    };
    let replay = setting("CARRY_OPERATOR_REPLAY", 1) != 0;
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
        pilot: Replay::new(
            ModelPilot::new(client, &model, effort.clone())
                .replanning_at(replan)
                .falling_back_to(fallback.clone())
                .seeing(detail),
            window.clone().filter(|_| replay),
        ),
        desk: Mac {
            display: Display {
                shots: env::var_os("CARRY_OPERATOR_SHOTS").map(PathBuf::from),
                frames: 0,
                timings: Vec::new(),
            },
            hands: Actuators::new(MacDesk::new(), AgentCursor::new(mtm), screen, real_mouse),
            apps: env::var("CARRY_OPERATOR_APPS").ok().map(|apps| {
                apps.split(',')
                    .map(|app| app.trim().to_owned())
                    .filter(|app| !app.is_empty())
                    .collect()
            }),
        },
        limits,
        writable,
        demonstration: shown.map(|mut shown| {
            if !replay {
                shown.edits.clear();
            }
            shown
        }),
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
        let expect = turn
            .expect
            .as_ref()
            .map(|expect| format!(", expect {expect}"))
            .unwrap_or_default();
        let missed = turn
            .mismatch
            .as_ref()
            .map(|why| format!(" MISMATCH {why}"))
            .unwrap_or_default();
        println!(
            "step {} (call {}): {turn}{expect}{missed} ({}) think {} ms, act {} ms",
            shown + 1,
            turn.call,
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
        "fallback": fallback,
        "detail": format!("{detail:?}").to_lowercase(),
        "warmed": warmed,
        "replayed": operator.pilot.replayed,
        "effort": effort,
        "stop": format!("{:?}", report.stop),
        "verified": report.verified(),
        "steps": report.turns.len(),
        "calls": report.calls,
        "via": report.turns.iter().map(via).collect::<Vec<_>>(),
        "writes": writes,
        "elapsed_ms": report.elapsed.as_millis(),
        "think_ms": report.turns.iter().map(|turn| turn.think.as_millis()).collect::<Vec<_>>(),
        "act_ms": report.turns.iter().map(|turn| turn.took.as_millis()).collect::<Vec<_>>(),
        "observe_ms": operator.desk.display.timings.iter().map(|looked| (looked.survey + looked.capture + looked.encode).as_millis()).collect::<Vec<_>>(),
        "phases": {
            "precheck_ms": ms(report.precheck),
            "verify_ms": ms(report.verify),
            "observe": operator.desk.display.timings.iter().map(|looked| json!({
                "survey_ms": ms(looked.survey),
                "capture_ms": ms(looked.capture),
                "encode_ms": ms(looked.encode),
                "bytes": looked.bytes,
            })).collect::<Vec<_>>(),
            "model": operator.pilot.inner.timings().iter().map(|timing| json!({
                "tier": match timing.model {
                    Tier::Planning => "planning",
                    Tier::Fallback => "fallback",
                },
                "encode_ms": ms(timing.encode),
                "first_text_ms": timing.first_text.map(ms),
                "first_step_ms": timing.first_step.map(ms),
                "total_ms": ms(timing.total),
                "finished": timing.finished,
                "input_tokens": timing.input_tokens,
                "output_tokens": timing.output_tokens,
            })).collect::<Vec<_>>(),
            "turns": report.turns.iter().map(|turn| json!({
                "think_ms": ms(turn.think),
                "act_ms": ms(turn.acted),
                "check_ms": ms(turn.checked),
                "read_back_ms": ms(turn.read_back),
            })).collect::<Vec<_>>(),
        },
        "actions": report.turns.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "real_mouse": real_mouse,
        "means": operator.desk.hands.steps.iter().map(|step| step.means.map(|means| means.to_string())).collect::<Vec<_>>(),
        "tried": operator.desk.hands.steps.iter().map(|step| step.tried.clone()).collect::<Vec<_>>(),
        "cursor_moved": operator.desk.hands.steps.iter().map(|step| step.cursor_moved).collect::<Vec<_>>(),
        "mix": mix,
    });
    println!("OPERATOR {summary}");
    operator.desk.hands.pointer.settle(verified);
    Ok(())
}
