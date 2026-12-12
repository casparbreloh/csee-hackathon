use carry_agent::{
    Adapter, Applied, Change, Outcome,
    operator::{
        Act, Actuator, Choice, Failure, Handled, Hands, Key, Limits, ModelPilot, Observation,
        Operator, Pilot, Report, Screen, Stop, Task, Turn,
    },
};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    time::Duration,
};

#[derive(Default)]
struct Sheet {
    selected: Option<(i64, i64)>,
    editing: String,
    queue: String,
    performed: Vec<Act>,
    hands_off_fails_at: Option<(i64, i64)>,
}

type World = Rc<RefCell<Sheet>>;

const QUEUE_CELL: (i64, i64) = (640, 300);

struct FakeScreen;

impl Screen for FakeScreen {
    fn observe(&mut self) -> Result<Observation, Failure> {
        Ok(Observation {
            image: b"\x89PNG\r\n\x1a\nfictional".to_vec(),
            width: 1280,
            height: 720,
            text: "cell \"P-104\" center 200, 300".into(),
        })
    }
}

struct FakeHands(World);

impl Hands for FakeHands {
    fn perform(&mut self, act: &Act, _: &Observation) -> Result<Handled, Failure> {
        let mut sheet = self.0.borrow_mut();
        if let Act::Click { x, y } = act
            && sheet.hands_off_fails_at == Some((*x, *y))
        {
            return Ok(Handled::Refused("no hands-off way to click there".into()));
        }
        sheet.performed.push(act.clone());
        match act {
            Act::Click { x, y } => sheet.selected = Some((*x, *y)),
            Act::Type { text } => sheet.editing.push_str(text),
            Act::Key { name: Key::Return } if sheet.selected == Some(QUEUE_CELL) => {
                sheet.queue = std::mem::take(&mut sheet.editing);
            }
            _ => {}
        }
        Ok(Handled::By(match act {
            Act::Click { .. } => Actuator::Pid,
            _ => Actuator::Ax,
        }))
    }
}

struct Script {
    acts: VecDeque<Act>,
    calls: Rc<Cell<usize>>,
    abort_on_call: Option<(usize, Rc<Cell<bool>>)>,
    seen: Rc<RefCell<Vec<Vec<Option<String>>>>>,
}

impl Script {
    fn new(acts: impl IntoIterator<Item = Act>) -> Self {
        Self {
            acts: acts.into_iter().collect(),
            calls: Rc::default(),
            abort_on_call: None,
            seen: Rc::default(),
        }
    }
}

impl Pilot for Script {
    async fn next(&mut self, _: &Task, turns: &[Turn], _: &Observation) -> Result<Choice, Failure> {
        self.calls.set(self.calls.get() + 1);
        self.seen
            .borrow_mut()
            .push(turns.iter().map(|turn| turn.refused.clone()).collect());
        if let Some((call, flag)) = &self.abort_on_call
            && *call == self.calls.get()
        {
            flag.set(true);
        }
        let action = self.acts.pop_front().unwrap_or(Act::Click {
            x: QUEUE_CELL.0,
            y: QUEUE_CELL.1,
        });
        Ok(Choice {
            action,
            reason: "scripted".into(),
        })
    }
}

struct Queue(World);

impl Adapter for Queue {
    type Error = String;

    fn current(&mut self, _: &Change) -> Result<bool, String> {
        Err("operator must not run the adapter's own precheck".into())
    }

    fn apply(&mut self, _: &Change) -> Result<bool, String> {
        Err("operator must never call the adapter's own write".into())
    }

    fn holds(&mut self, _: &Change) -> Result<bool, String> {
        Ok(self.0.borrow().queue == "Vendor review")
    }
}

fn task() -> Task {
    serde_json::from_value(json!({
        "goal": "Set P-104's queue to Vendor review in the Numbers sheet",
        "changes": [{
            "app": "Numbers",
            "summary": "Set P-104's queue to Vendor review",
            "target": {"kind": "cells", "table": "Purchase requests", "row": "P-104",
                "values": [{"column": "Queue", "value": "Vendor review", "before": ""}]}
        }]
    }))
    .unwrap()
}

fn fill() -> Vec<Act> {
    vec![
        Act::Click {
            x: QUEUE_CELL.0,
            y: QUEUE_CELL.1,
        },
        Act::Type {
            text: "Vendor review".into(),
        },
        Act::Key { name: Key::Return },
        Act::Done,
    ]
}

async fn operate(
    world: &World,
    pilot: Script,
    limits: Limits,
    abort: &dyn Fn() -> bool,
) -> (Report<String>, Vec<String>) {
    let task = task();
    let mut adapter = Queue(world.clone());
    let mut operator = Operator {
        pilot,
        screen: FakeScreen,
        hands: FakeHands(world.clone()),
        limits,
    };
    let mut shown = Vec::new();
    let report = operator
        .run(
            &task,
            &mut [(
                &task.changes[0],
                &mut adapter as &mut dyn Adapter<Error = String>,
            )],
            abort,
            &mut |turn| shown.push(turn.to_string()),
        )
        .await;
    (report, shown)
}

fn never() -> bool {
    false
}

#[tokio::test]
async fn a_scripted_run_finishes_as_soon_as_the_adapter_read_back_holds() {
    let world = World::default();
    let pilot = Script::new(fill());
    let calls = pilot.calls.clone();
    let (report, shown) = operate(&world, pilot, Limits::default(), &never).await;
    assert_eq!(report.stop, Stop::Done);
    assert_eq!(report.applied, [Applied::Outcome(Outcome::Verified)]);
    assert!(report.verified());
    assert_eq!(calls.get(), 3);
    assert_eq!(world.borrow().performed, fill()[..3]);
    assert_eq!(
        shown,
        [
            "Click at 640, 300 · pid",
            "Type “Vendor review” · ax",
            "Press Return · ax"
        ]
    );
    assert_eq!(
        report.turns.iter().map(|turn| turn.by).collect::<Vec<_>>(),
        [Some(Actuator::Pid), Some(Actuator::Ax), Some(Actuator::Ax)]
    );
}

#[tokio::test]
async fn an_action_the_hands_cannot_do_hands_off_is_refused_reported_and_the_run_goes_on() {
    let world = World::default();
    world.borrow_mut().hands_off_fails_at = Some((900, 40));
    let mut acts = vec![Act::Click { x: 900, y: 40 }];
    acts.extend(fill());
    let pilot = Script::new(acts);
    let seen = pilot.seen.clone();
    let (report, shown) = operate(&world, pilot, Limits::default(), &never).await;
    assert_eq!(world.borrow().performed, fill()[..3]);
    assert_eq!(
        shown[0],
        "Click at 900, 40 · refused: no hands-off way to click there"
    );
    assert_eq!(report.turns[0].by, None);
    assert_eq!(
        seen.borrow()[1],
        [Some("no hands-off way to click there".to_owned())]
    );
    assert!(report.verified());
}

#[tokio::test]
async fn done_without_the_change_holding_is_not_verified() {
    let world = World::default();
    let pilot = Script::new([
        Act::Click {
            x: QUEUE_CELL.0,
            y: QUEUE_CELL.1,
        },
        Act::Done,
    ]);
    let (report, _) = operate(&world, pilot, Limits::default(), &never).await;
    assert_eq!(report.stop, Stop::Done);
    assert_eq!(report.applied, [Applied::Outcome(Outcome::Unverified)]);
    assert!(!report.verified());
}

#[tokio::test]
async fn reaching_the_step_limit_stops_and_claims_nothing() {
    let world = World::default();
    let limits = Limits {
        steps: 3,
        ..Limits::default()
    };
    let (report, _) = operate(&world, Script::new([]), limits, &never).await;
    assert_eq!(report.stop, Stop::StepLimit);
    assert_eq!(world.borrow().performed.len(), 3);
    assert!(report.applied.is_empty());
    assert!(!report.verified());
}

#[tokio::test]
async fn running_out_of_time_stops_before_looking_or_acting() {
    let world = World::default();
    let pilot = Script::new(fill());
    let calls = pilot.calls.clone();
    let limits = Limits {
        budget: Duration::ZERO,
        ..Limits::default()
    };
    let (report, _) = operate(&world, pilot, limits, &never).await;
    assert_eq!(report.stop, Stop::OutOfTime);
    assert_eq!(calls.get(), 0);
    assert!(world.borrow().performed.is_empty());
    assert!(!report.verified());
}

#[tokio::test]
async fn abort_during_a_model_call_stops_before_the_next_action() {
    let world = World::default();
    let aborted = Rc::new(Cell::new(false));
    let mut pilot = Script::new(fill());
    pilot.abort_on_call = Some((2, aborted.clone()));
    let flag = aborted.clone();
    let (report, shown) = operate(&world, pilot, Limits::default(), &move || flag.get()).await;
    assert_eq!(report.stop, Stop::Aborted);
    assert_eq!(world.borrow().performed, fill()[..1]);
    assert_eq!(shown.len(), 1);
    assert!(report.applied.is_empty());
}

#[tokio::test]
async fn a_click_outside_the_screen_is_refused_and_reported_to_the_model() {
    let world = World::default();
    let mut acts = vec![Act::Click { x: 1280, y: 10 }, Act::Click { x: 5, y: -1 }];
    acts.extend(fill());
    let (report, shown) = operate(&world, Script::new(acts), Limits::default(), &never).await;
    assert_eq!(world.borrow().performed, fill()[..3]);
    assert_eq!(
        shown[..2],
        [
            "Click at 1280, 10 · refused: outside the 1280×720 screenshot",
            "Click at 5, -1 · refused: outside the 1280×720 screenshot",
        ]
    );
    assert!(report.verified());
}

#[tokio::test]
async fn a_change_that_already_holds_is_never_operated_or_claimed() {
    let world = World::default();
    world.borrow_mut().queue = "Vendor review".into();
    let pilot = Script::new(fill());
    let calls = pilot.calls.clone();
    let (report, _) = operate(&world, pilot, Limits::default(), &never).await;
    assert_eq!(report.stop, Stop::AlreadyDone);
    assert_eq!(calls.get(), 0);
    assert!(!report.verified());
}

fn reply(choice: Value) -> String {
    json!({
        "id": "resp_test", "model": "gpt-5.4", "status": "completed",
        "output": [{"type":"message", "id":"msg_test", "role":"assistant", "status":"completed",
            "content":[{"type":"output_text","text":choice.to_string(),"annotations":[]}]}]
    })
    .to_string()
}

#[tokio::test]
async fn the_model_pilot_sends_the_screenshot_and_reads_one_structured_action() {
    let http = RecordingHttpClient::new(reply(json!({
        "action": {"kind": "key", "name": "return"},
        "reason": "commit the cell",
    })));
    let client = OpenAIConfig::new("test").connect(http.clone());
    let mut pilot = ModelPilot::new(client, "gpt-5.4", Some("low".into()));
    let frame = FakeScreen.observe().unwrap();
    let choice = pilot.next(&task(), &[], &frame).await.unwrap();
    assert_eq!(choice.action, Act::Key { name: Key::Return });
    let sent: Value = serde_json::from_slice(&http.requests()[0].body).unwrap();
    let body = sent.to_string();
    assert!(body.contains("\"type\":\"input_image\""));
    assert!(body.contains("data:image/png;base64,iVBORw0KGgpmaWN0aW9uYWw="));
    assert!(body.contains("Vendor review"));
    assert_eq!(sent["reasoning"]["effort"], "low");
    assert_eq!(sent["text"]["format"]["type"], "json_schema");
}
