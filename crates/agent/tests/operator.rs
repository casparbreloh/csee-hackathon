use carry_agent::{
    Adapter, Applied, Change, Outcome, Target,
    operator::{
        Act, Actuator, Batch, Bounds, Brief, Demonstration, Edited, Expect, Failure, Handled,
        Hands, Key, Limits, Mark, ModelPilot, Observation, Operator, Pilot, Pixel, Plan, Planned,
        Relocate, Replay, Report, Screen, Stop, Task, Turn,
    },
};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::{MockHttpResponse, PacedStreamingClient, SequencedHttpClient};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    time::Duration,
};

const SECRET: &str = "fictional-passphrase-7731";

#[derive(Default)]
struct Form {
    owner: String,
    queue: String,
    performed: Vec<Act>,
    stuck: Vec<u32>,
    written: Vec<Change>,
    reads: usize,
    admitted: Vec<String>,
    refuse: Option<Act>,
}

type World = Rc<RefCell<Form>>;

fn mark(id: u32, role: &str, label: &str, value: Option<&str>) -> Mark {
    Mark::new(
        id,
        role,
        label,
        value.map(str::to_owned),
        Bounds {
            x: 100,
            y: 40 * i64::from(id),
            width: 230,
            height: 24,
        },
    )
}

fn frame(world: &Form) -> Observation {
    Observation {
        image: b"\x89PNG\r\n\x1a\nfictional".to_vec(),
        width: 720,
        height: 260,
        app: "Requests".into(),
        title: "Request R-502".into(),
        marks: vec![
            mark(1, "AXTextField", "Owner", Some(&world.owner)),
            mark(2, "AXTextField", "Queue", Some(&world.queue)),
            mark(3, "AXButton", "Save", None),
            mark(4, "AXSecureTextField", "Passphrase", Some(SECRET)),
        ],
    }
}

struct Desk(World);

impl Screen for Desk {
    fn observe(&mut self) -> Result<Observation, Failure> {
        Ok(frame(&self.0.borrow()))
    }
}

impl Hands for Desk {
    fn perform(&mut self, act: &Act, _: &Observation) -> Result<Handled, Failure> {
        let mut form = self.0.borrow_mut();
        form.performed.push(act.clone());
        if let Act::Set { set, text } = act
            && !form.stuck.contains(set)
        {
            match set {
                1 => form.owner = text.clone(),
                2 => form.queue = text.clone(),
                _ => {}
            }
        }
        Ok(Handled::By(match act {
            Act::Click { .. } => Actuator::Pid,
            _ => Actuator::Ax,
        }))
    }

    fn admit(&mut self, act: &Act, _: &Observation, change: Option<&Change>) -> Result<(), String> {
        let mut form = self.0.borrow_mut();
        let seen = match change {
            Some(change) => format!("{act} · {}", change.summary),
            None => act.to_string(),
        };
        form.admitted.push(seen);
        if form.refuse.as_ref() == Some(act) {
            return Err("the user stopped the run at the safety gate".into());
        }
        Ok(())
    }

    fn check(&mut self, expect: &Expect, _: &Observation) -> Result<Option<String>, Failure> {
        let form = self.0.borrow();
        Ok(match expect {
            Expect::Value { id, value } => {
                let read = match id {
                    1 => &form.owner,
                    2 => &form.queue,
                    _ => return Ok(Some(format!("[{id}] has no value"))),
                };
                (read != value).then(|| format!("[{id}] reads “{read}”, expected “{value}”"))
            }
            Expect::Window { window } => {
                (window != "Request R-502").then(|| format!("front window is not {window}"))
            }
            Expect::App { app } => (app != "Requests").then(|| format!("{app} is not in front")),
        })
    }
}

struct Script {
    batches: VecDeque<Batch>,
    calls: Rc<Cell<usize>>,
    abort_on_call: Option<(usize, Rc<Cell<bool>>)>,
    mismatches: Rc<RefCell<Vec<Option<String>>>>,
}

impl Script {
    fn new(batches: impl IntoIterator<Item = Vec<Planned>>) -> Self {
        Self {
            batches: batches
                .into_iter()
                .map(|steps| Batch {
                    steps,
                    reason: "scripted".into(),
                })
                .collect(),
            calls: Rc::default(),
            abort_on_call: None,
            mismatches: Rc::default(),
        }
    }
}

impl Pilot for Script {
    type Plan = Batch;

    async fn plan(&mut self, brief: &Brief<'_>) -> Result<Batch, Failure> {
        self.calls.set(self.calls.get() + 1);
        self.mismatches
            .borrow_mut()
            .push(brief.mismatch.map(str::to_owned));
        if let Some((call, flag)) = &self.abort_on_call
            && *call == self.calls.get()
        {
            flag.set(true);
        }
        Ok(self.batches.pop_front().unwrap_or(Batch {
            steps: vec![step(Act::Press { press: 3 }, None)],
            reason: "scripted".into(),
        }))
    }
}

struct Fields {
    world: World,
    writes: bool,
}

impl Adapter for Fields {
    type Error = String;

    fn current(&mut self, change: &Change) -> Result<bool, String> {
        let form = self.world.borrow();
        Ok(fields(change)
            .iter()
            .all(|(label, _)| read(&form, label).is_empty()))
    }

    fn apply(&mut self, change: &Change) -> Result<bool, String> {
        if !self.writes {
            return Err("this adapter only reads".into());
        }
        let mut form = self.world.borrow_mut();
        form.written.push(change.clone());
        for (label, value) in fields(change) {
            match label.as_str() {
                "Owner" => form.owner = value,
                "Queue" => form.queue = value,
                _ => return Err(format!("no field {label}")),
            }
        }
        Ok(true)
    }

    fn holds(&mut self, change: &Change) -> Result<bool, String> {
        self.world.borrow_mut().reads += 1;
        let form = self.world.borrow();
        Ok(fields(change)
            .iter()
            .all(|(label, value)| read(&form, label) == value))
    }
}

fn read<'a>(form: &'a Form, label: &str) -> &'a str {
    match label {
        "Owner" => &form.owner,
        "Queue" => &form.queue,
        _ => "",
    }
}

fn fields(change: &Change) -> Vec<(String, String)> {
    match &change.target {
        Target::Text { fields } => fields
            .iter()
            .map(|field| (field.label.clone(), field.value.clone()))
            .collect(),
        _ => Vec::new(),
    }
}

fn task() -> Task {
    serde_json::from_value(json!({
        "goal": "In the Request R-502 window, set Owner to Sam Rivera and Queue to Vendor review",
        "changes": [{
            "app": "Requests",
            "summary": "Fill R-502",
            "target": {"kind": "text", "fields": [
                {"label": "Owner", "value": "Sam Rivera", "before": ""},
                {"label": "Queue", "value": "Vendor review", "before": ""}
            ]}
        }]
    }))
    .unwrap()
}

fn step(act: Act, expect: Option<Expect>) -> Planned {
    Planned { act, expect }
}

fn set(id: u32, text: &str) -> Planned {
    step(
        Act::Set {
            set: id,
            text: text.into(),
        },
        Some(Expect::Value {
            id,
            value: text.into(),
        }),
    )
}

fn fill() -> Vec<Planned> {
    vec![set(1, "Sam Rivera"), set(2, "Vendor review")]
}

struct Run {
    world: World,
    writes: bool,
    limits: Limits,
    demonstration: Option<Demonstration>,
}

impl Run {
    fn new() -> Self {
        Self {
            world: World::default(),
            writes: false,
            limits: Limits::default(),
            demonstration: None,
        }
    }

    async fn go(&self, pilot: Script, abort: &dyn Fn() -> bool) -> (Report<String>, Vec<String>) {
        self.go_with(pilot, abort).await
    }
}

fn never() -> bool {
    false
}

#[tokio::test]
async fn one_model_call_plans_a_batch_that_runs_in_order_and_finishes_on_the_read_back() {
    let run = Run::new();
    let pilot = Script::new([fill()]);
    let calls = pilot.calls.clone();
    let (report, shown) = run.go(pilot, &never).await;
    assert_eq!(report.stop, Stop::Done);
    assert!(report.verified());
    assert_eq!(calls.get(), 1);
    assert_eq!(report.calls, 1);
    assert_eq!(
        shown,
        [
            "Set [1] to “Sam Rivera” · ax",
            "Set [2] to “Vendor review” · ax"
        ]
    );
    assert!(run.world.borrow().written.is_empty());
}

#[tokio::test]
async fn a_met_expectation_inside_a_batch_skips_the_slow_adapter_read_back_until_the_batch_ends() {
    let run = Run::new();
    let (report, _) = run.go(Script::new([fill()]), &never).await;
    assert!(report.verified());
    assert_eq!(
        run.world.borrow().reads,
        2,
        "precheck, then one read after the last action that the final verification reuses"
    );
}

#[tokio::test]
async fn the_first_failed_expectation_stops_the_batch_and_replans_once_with_the_mismatch_noted() {
    let run = Run::new();
    run.world.borrow_mut().stuck = vec![1];
    let script = Script::new([fill(), fill()]);
    let mismatches = script.mismatches.clone();
    let calls = script.calls.clone();
    let fixed = run.world.clone();
    let pilot = Replanner {
        inner: script,
        on_replan: Box::new(move || fixed.borrow_mut().stuck.clear()),
    };
    let (report, _) = run.go_with(pilot, &never).await;
    let performed = run.world.borrow().performed.clone();
    assert_eq!(performed[0], set(1, "Sam Rivera").act);
    assert_eq!(performed[1], set(1, "Sam Rivera").act);
    assert_eq!(
        performed
            .iter()
            .filter(|act| matches!(act, Act::Set { set: 2, .. }))
            .count(),
        1,
        "the batch stopped before setting Queue the first time"
    );
    assert_eq!(calls.get(), 2);
    assert_eq!(mismatches.borrow()[0], None);
    let note = mismatches.borrow()[1].clone().unwrap();
    assert!(
        note.contains("[1] reads “”, expected “Sam Rivera”"),
        "{note}"
    );
    assert_eq!(report.turns[0].mismatch.as_deref(), Some(note.as_str()));
    assert_eq!(report.stop, Stop::Done);
    assert!(report.verified());
}

struct Replanner {
    inner: Script,
    on_replan: Box<dyn Fn()>,
}

impl Pilot for Replanner {
    type Plan = Batch;

    async fn plan(&mut self, brief: &Brief<'_>) -> Result<Batch, Failure> {
        if brief.mismatch.is_some() {
            (self.on_replan)();
        }
        self.inner.plan(brief).await
    }
}

impl Run {
    async fn go_with<P: Pilot>(
        &self,
        pilot: P,
        abort: &dyn Fn() -> bool,
    ) -> (Report<String>, Vec<String>) {
        let task = task();
        let mut adapter = Fields {
            world: self.world.clone(),
            writes: self.writes,
        };
        let mut operator = Operator {
            pilot,
            desk: Desk(self.world.clone()),
            limits: self.limits,
            writable: vec![self.writes],
            demonstration: self.demonstration.clone(),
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
                &mut |turn: &Turn| shown.push(turn.to_string()),
            )
            .await;
        (report, shown)
    }
}

#[tokio::test]
async fn a_second_mismatch_in_a_row_stops_the_run_and_claims_nothing() {
    let run = Run::new();
    run.world.borrow_mut().stuck = vec![1];
    let pilot = Script::new([fill(), fill(), fill()]);
    let calls = pilot.calls.clone();
    let (report, _) = run.go(pilot, &never).await;
    let Stop::Mismatch(why) = &report.stop else {
        panic!("expected a mismatch stop, got {:?}", report.stop);
    };
    assert!(why.contains("[1]"), "{why}");
    assert_eq!(calls.get(), 2);
    assert!(report.applied.is_empty());
    assert!(!report.verified());
    assert!(report.stop.to_string().contains("Nothing claimed"));
}

#[tokio::test]
async fn a_set_the_typed_adapter_can_express_is_written_through_the_shared_executor_not_typed() {
    let mut run = Run::new();
    run.writes = true;
    let pilot = Script::new([fill()]);
    let (report, shown) = run.go(pilot, &never).await;
    assert!(run.world.borrow().performed.is_empty());
    let written = run.world.borrow().written.clone();
    assert_eq!(written.len(), 2);
    assert_eq!(fields(&written[0]), [("Owner".into(), "Sam Rivera".into())]);
    assert_eq!(
        fields(&written[1]),
        [("Queue".into(), "Vendor review".into())]
    );
    assert_eq!(shown[0], "Set [1] to “Sam Rivera” · adapter");
    assert_eq!(report.turns[0].by, Some(Actuator::Adapter));
    assert!(report.verified());
}

#[tokio::test]
async fn a_set_that_differs_from_the_expected_value_goes_to_the_hands_even_when_writable() {
    let mut run = Run::new();
    run.writes = true;
    let pilot = Script::new([vec![set(1, "Sam R.")], fill()]);
    let (_, shown) = run.go(pilot, &never).await;
    assert_eq!(shown[0], "Set [1] to “Sam R.” · ax");
}

#[tokio::test]
async fn write_applies_an_expected_change_through_its_adapter_with_precheck_and_read_back() {
    let mut run = Run::new();
    run.writes = true;
    let pilot = Script::new([vec![step(Act::Write { write: 0 }, None)]]);
    let calls = pilot.calls.clone();
    let (report, shown) = run.go(pilot, &never).await;
    assert_eq!(shown, ["Write change 0 · adapter"]);
    assert_eq!(calls.get(), 1);
    assert!(report.verified());
    assert!(run.world.borrow().performed.is_empty());
}

#[tokio::test]
async fn a_verified_write_is_not_read_back_again_before_the_final_verification() {
    let mut run = Run::new();
    run.writes = true;
    let pilot = Script::new([vec![step(Act::Write { write: 0 }, None)]]);
    let (report, _) = run.go(pilot, &never).await;
    assert!(report.verified());
    assert_eq!(
        run.world.borrow().reads,
        2,
        "precheck, then the executor's own read-back, which the final verification reuses"
    );
}

#[tokio::test]
async fn an_empty_plan_is_a_mismatch_that_gets_one_replan() {
    let run = Run::new();
    let pilot = Script::new([Vec::new(), fill()]);
    let mismatches = pilot.mismatches.clone();
    let (report, _) = run.go(pilot, &never).await;
    assert!(report.verified());
    assert_eq!(
        mismatches.borrow()[1].as_deref(),
        Some("the plan had no action")
    );
}

#[tokio::test]
async fn write_is_refused_for_a_change_whose_adapter_only_reads() {
    let run = Run::new();
    let pilot = Script::new([vec![step(Act::Write { write: 0 }, None)], fill()]);
    let mismatches = pilot.mismatches.clone();
    let (report, shown) = run.go(pilot, &never).await;
    assert!(
        shown[0].starts_with("Write change 0 · refused"),
        "{}",
        shown[0]
    );
    assert!(mismatches.borrow()[1].is_some());
    assert!(run.world.borrow().written.is_empty());
    assert!(report.verified());
}

#[tokio::test]
async fn an_unknown_element_id_is_refused_before_the_hands_and_replanned() {
    let run = Run::new();
    let pilot = Script::new([
        vec![step(Act::Press { press: 99 }, None), set(1, "Sam Rivera")],
        fill(),
    ]);
    let mismatches = pilot.mismatches.clone();
    let (report, shown) = run.go(pilot, &never).await;
    assert_eq!(
        shown[0],
        "Press [99] · refused: no element [99] in this window"
    );
    assert_eq!(
        run.world.borrow().performed.first(),
        Some(&Act::Set {
            set: 1,
            text: "Sam Rivera".into()
        })
    );
    assert_eq!(
        mismatches.borrow()[1].as_deref(),
        Some("no element [99] in this window")
    );
    assert!(report.verified());
}

#[tokio::test]
async fn a_secure_field_is_never_typed_into_or_set() {
    let run = Run::new();
    let pilot = Script::new([vec![set(4, "anything")], fill()]);
    let (_, shown) = run.go(pilot, &never).await;
    assert_eq!(
        shown[0],
        "Set [4] to “anything” · refused: [4] is a secure field"
    );
    assert!(!run.world.borrow().performed.contains(&Act::Set {
        set: 4,
        text: "anything".into()
    }));
}

#[tokio::test]
async fn a_click_outside_the_window_is_refused_and_counts_as_a_mismatch() {
    let run = Run::new();
    let pilot = Script::new([
        vec![step(
            Act::Click {
                click: Pixel { x: 720, y: 10 },
            },
            None,
        )],
        fill(),
    ]);
    let (report, shown) = run.go(pilot, &never).await;
    assert_eq!(
        shown[0],
        "Click at 720, 10 · refused: outside the 720×260 window"
    );
    assert!(report.verified());
}

#[tokio::test]
async fn done_without_the_change_holding_is_not_verified() {
    let run = Run::new();
    let pilot = Script::new([vec![step(Act::Done { done: true }, None)]]);
    let (report, _) = run.go(pilot, &never).await;
    assert_eq!(report.stop, Stop::Done);
    assert_eq!(report.applied, [Applied::Outcome(Outcome::Unverified)]);
    assert!(!report.verified());
}

#[tokio::test]
async fn abort_between_two_actions_of_a_batch_stops_before_the_second() {
    let run = Run::new();
    let world = run.world.clone();
    let pressed_after_the_first_action = move || !world.borrow().performed.is_empty();
    let (report, shown) = run
        .go(Script::new([fill()]), &pressed_after_the_first_action)
        .await;
    assert_eq!(report.stop, Stop::Aborted);
    assert_eq!(shown.len(), 1);
    assert_eq!(run.world.borrow().queue, "");
    assert!(report.applied.is_empty());
}

#[tokio::test]
async fn abort_during_a_model_call_stops_before_any_action() {
    let run = Run::new();
    let aborted = Rc::new(Cell::new(false));
    let mut pilot = Script::new([fill()]);
    pilot.abort_on_call = Some((1, aborted.clone()));
    let flag = aborted.clone();
    let (report, shown) = run.go(pilot, &move || flag.get()).await;
    assert_eq!(report.stop, Stop::Aborted);
    assert!(shown.is_empty());
    assert!(run.world.borrow().performed.is_empty());
}

#[tokio::test]
async fn reaching_the_step_limit_stops_and_claims_nothing() {
    let mut run = Run::new();
    run.limits = Limits {
        steps: 3,
        ..Limits::default()
    };
    let presses = || vec![step(Act::Press { press: 3 }, None)];
    let (report, _) = run
        .go(
            Script::new([presses(), presses(), presses(), presses()]),
            &never,
        )
        .await;
    assert_eq!(report.stop, Stop::StepLimit);
    assert_eq!(run.world.borrow().performed.len(), 3);
    assert!(!report.verified());
}

#[tokio::test]
async fn a_batch_longer_than_the_limit_is_cut_to_four_actions() {
    let run = Run::new();
    let presses = vec![step(Act::Press { press: 3 }, None); 6];
    let pilot = Script::new([presses, fill()]);
    let (report, _) = run.go(pilot, &never).await;
    assert_eq!(report.turns.iter().filter(|turn| turn.call == 1).count(), 4);
    assert!(report.verified());
}

#[tokio::test]
async fn running_out_of_time_stops_before_looking_or_acting() {
    let mut run = Run::new();
    run.limits = Limits {
        budget: Duration::ZERO,
        ..Limits::default()
    };
    let pilot = Script::new([fill()]);
    let calls = pilot.calls.clone();
    let (report, _) = run.go(pilot, &never).await;
    assert_eq!(report.stop, Stop::OutOfTime);
    assert_eq!(calls.get(), 0);
}

#[tokio::test]
async fn a_change_that_already_holds_is_never_operated_or_claimed() {
    let run = Run::new();
    run.world.borrow_mut().owner = "Sam Rivera".into();
    run.world.borrow_mut().queue = "Vendor review".into();
    let pilot = Script::new([fill()]);
    let calls = pilot.calls.clone();
    let (report, _) = run.go(pilot, &never).await;
    assert_eq!(report.stop, Stop::AlreadyDone);
    assert_eq!(calls.get(), 1, "asked while the precheck ran");
    assert_eq!(report.calls, 0);
    assert!(report.turns.is_empty());
    assert!(run.world.borrow().performed.is_empty());
    assert!(report.applied.is_empty());
}

#[test]
fn the_model_answers_element_addressed_actions_and_invalid_shapes_are_rejected() {
    let batch: Batch = serde_json::from_value(json!({
        "steps": [
            {"act": {"press": 7}, "expect": {"window": "Request R-502"}},
            {"act": {"set": 7, "text": "Sam"}, "expect": {"id": 7, "value": "Sam"}},
            {"act": {"focus": 2}, "expect": null},
            {"act": {"select_row": 3}, "expect": null},
            {"act": {"scroll": 3, "down": -4}, "expect": null},
            {"act": {"open": "Numbers"}, "expect": {"app": "Numbers"}},
            {"act": {"type": "Vendor review"}, "expect": null},
            {"act": {"key": "return"}, "expect": null},
            {"act": {"click": {"x": 4, "y": 5}}, "expect": null},
            {"act": {"write": 0}, "expect": null},
            {"act": {"file": {"from": "Inbox/Scan-01.pdf", "to": "Invoices/INV-4101.pdf"}}, "expect": null},
            {"act": {"done": true}, "expect": null}
        ],
        "reason": "fill the form"
    }))
    .unwrap();
    assert_eq!(
        batch.steps.iter().map(|step| &step.act).collect::<Vec<_>>(),
        [
            &Act::Press { press: 7 },
            &Act::Set {
                set: 7,
                text: "Sam".into()
            },
            &Act::Focus { focus: 2 },
            &Act::SelectRow { select_row: 3 },
            &Act::Scroll {
                scroll: 3,
                down: -4
            },
            &Act::Open {
                open: "Numbers".into()
            },
            &Act::Type {
                r#type: "Vendor review".into()
            },
            &Act::Key { key: Key::Return },
            &Act::Click {
                click: Pixel { x: 4, y: 5 }
            },
            &Act::Write { write: 0 },
            &Act::File {
                file: Relocate {
                    from: "Inbox/Scan-01.pdf".into(),
                    to: "Invoices/INV-4101.pdf".into()
                }
            },
            &Act::Done { done: true },
        ]
    );
    assert_eq!(
        batch.steps[1].expect,
        Some(Expect::Value {
            id: 7,
            value: "Sam".into()
        })
    );
    assert_eq!(
        batch.steps[5].expect,
        Some(Expect::App {
            app: "Numbers".into()
        })
    );
    for invalid in [
        json!({"press": -1}),
        json!({"press": "seven"}),
        json!({"key": "escape"}),
        json!({"set": 7}),
        json!({"drag": 7}),
        json!({"file": {"from": "Inbox/Scan-01.pdf"}}),
        json!({"file": "Inbox/Scan-01.pdf"}),
        json!({"file": {"from": "a", "to": "b", "overwrite": true}}),
    ] {
        assert!(
            serde_json::from_value::<Act>(invalid.clone()).is_err(),
            "{invalid} should not parse"
        );
    }
}

fn streamed(text: &str, finished: bool) -> String {
    let message = json!({"type": "message", "id": "msg_test", "role": "assistant", "status": "completed",
        "content": [{"type": "output_text", "annotations": [], "logprobs": [], "text": text}]});
    let response = |status: &str, output: Value| {
        json!({"id": "resp_test", "object": "response", "created_at": 0, "status": status,
            "model": "gpt-5.4", "output": output, "tools": []})
    };
    let mut events = vec![
        json!({"type": "response.created", "sequence_number": 0, "response": response("in_progress", json!([]))}),
        json!({"type": "response.output_item.added", "output_index": 0, "sequence_number": 1,
            "item": {"type": "message", "id": "msg_test", "role": "assistant", "status": "in_progress", "content": []}}),
    ];
    let middle = (0..=text.len() / 2)
        .rev()
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or_default();
    for piece in [&text[..middle], &text[middle..]] {
        events.push(
            json!({"type": "response.output_text.delta", "item_id": "msg_test", "output_index": 0,
            "content_index": 0, "sequence_number": events.len(), "delta": piece}),
        );
    }
    if finished {
        events.push(
            json!({"type": "response.output_item.done", "output_index": 0,
            "sequence_number": events.len(), "item": message.clone()}),
        );
        events.push(
            json!({"type": "response.completed", "sequence_number": events.len(),
            "response": response("completed", json!([message]))}),
        );
    }
    events
        .iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect()
}

fn replies(batches: impl IntoIterator<Item = Value>) -> SequencedHttpClient {
    SequencedHttpClient::new(batches.into_iter().map(|batch| {
        MockHttpResponse::success_typed(streamed(&batch.to_string(), true), "text/event-stream")
    }))
}

async fn drain(plan: &mut impl Plan) -> Vec<Planned> {
    let mut steps = Vec::new();
    while let Some(step) = plan.next().await.unwrap() {
        steps.push(step);
    }
    steps
}

fn answer() -> Value {
    json!({
        "steps": [{"act": {"set": 1, "text": "Sam Rivera"}, "expect": {"id": 1, "value": "Sam Rivera"}}],
        "reason": "fill Owner",
    })
}

fn brief<'a>(
    task: &'a Task,
    frame: &'a Observation,
    mismatch: Option<&'a str>,
    writable: &'a [bool],
) -> Brief<'a> {
    Brief {
        task,
        turns: &[],
        frame,
        mismatch,
        demonstration: None,
        writable,
    }
}

#[tokio::test]
async fn the_model_pilot_sends_the_marked_window_and_elements_but_never_a_secure_value() {
    let http = replies([answer()]);
    let client = OpenAIConfig::new("test").connect(http.clone());
    let mut pilot = ModelPilot::new(client, "gpt-5.4", Some("low".into()));
    let observed = frame(&Form::default());
    let task = task();
    let mut plan = pilot
        .plan(&brief(&task, &observed, None, &[true]))
        .await
        .unwrap();
    assert_eq!(drain(&mut plan).await, [set(1, "Sam Rivera")]);
    assert_eq!(plan.reason(), "fill Owner");
    let sent: Value = serde_json::from_slice(&http.requests()[0].body).unwrap();
    let body = sent.to_string();
    assert_eq!(sent["stream"], true);
    assert!(
        body.find("Request R-502 window, set Owner").unwrap() < body.find("AXTextField").unwrap(),
        "the task comes before the window's elements"
    );
    assert!(body.contains("data:image/png;base64,iVBORw0KGgpmaWN0aW9uYWw="));
    assert!(
        body.contains(r#"[1] AXTextField \\\"Owner\\\" = \\\"\\\""#),
        "{body}"
    );
    assert!(body.contains("Request R-502"));
    assert!(!body.contains("Finder list view"));
    assert!(body.contains("Passphrase"));
    assert!(!body.contains(SECRET));
    assert_eq!(sent["reasoning"]["effort"], "low");
    assert_eq!(sent["text"]["format"]["type"], "json_schema");
    assert_eq!(
        http.requests()
            .iter()
            .map(|request| String::from_utf8_lossy(&request.body)
                .matches("input_image")
                .count())
            .sum::<usize>(),
        1
    );
}

#[tokio::test]
async fn renames_and_moves_go_through_the_file_action_not_finder_keys() {
    let http = replies([json!({
        "steps": [{"act": {"file": {"from": "Inbox/Scan-01.pdf", "to": "Invoices/INV-4101.pdf"}}, "expect": null}],
        "reason": "file the scan",
    })]);
    let client = OpenAIConfig::new("test").connect(http.clone());
    let mut pilot = ModelPilot::new(client, "gpt-5.4", None);
    let observed = Observation {
        app: "Finder".into(),
        title: "Paperwork".into(),
        marks: vec![mark(1, "AXRow", "Inbox", None)],
        ..frame(&Form::default())
    };
    let task = Task {
        goal: "Rename the scan in Inbox to its invoice number and move it to Invoices".into(),
        changes: vec![],
    };
    let mut plan = pilot
        .plan(&brief(&task, &observed, None, &[]))
        .await
        .unwrap();
    assert_eq!(
        drain(&mut plan).await[0].act,
        Act::File {
            file: Relocate {
                from: "Inbox/Scan-01.pdf".into(),
                to: "Invoices/INV-4101.pdf".into()
            }
        }
    );
    let body = String::from_utf8_lossy(&http.requests()[0].body).into_owned();
    assert!(body.contains("renames or moves one file inside the folder of copies"));
    assert!(body.contains("instead of Finder keys or dragging"));
    assert!(!body.contains("Finder list view"));
}

#[tokio::test]
async fn a_replan_names_the_mismatch_and_raises_the_reasoning_effort() {
    let http = replies([answer()]);
    let client = OpenAIConfig::new("test").connect(http.clone());
    let mut pilot = ModelPilot::new(client, "gpt-5.4", Some("low".into()));
    let observed = frame(&Form::default());
    let task = task();
    let mut plan = pilot
        .plan(&brief(
            &task,
            &observed,
            Some("[1] reads “”, expected “Sam Rivera”"),
            &[false],
        ))
        .await
        .unwrap();
    drain(&mut plan).await;
    let sent: Value = serde_json::from_slice(&http.requests()[0].body).unwrap();
    assert_eq!(sent["reasoning"]["effort"], "medium");
    assert!(sent.to_string().contains("expected “Sam Rivera”"));
}

#[tokio::test]
async fn a_demonstration_goes_into_the_prompt_as_steps_and_keyframes_before_the_screenshot() {
    let http = replies([answer()]);
    let client = OpenAIConfig::new("test").connect(http.clone());
    let mut pilot = ModelPilot::new(client, "gpt-5.4", Some("low".into()));
    let observed = frame(&Form::default());
    let task = task();
    let demonstration = Demonstration {
        steps: vec![
            "press [2] window \"Request R-501\"".into(),
            "set Owner to \"Alex Kim\"".into(),
        ],
        keyframes: vec![b"\xff\xd8\xff\xe0keyframe-one".to_vec()],
        ..Demonstration::default()
    };
    let mut plan = pilot
        .plan(&Brief {
            demonstration: Some(&demonstration),
            ..brief(&task, &observed, None, &[false])
        })
        .await
        .unwrap();
    drain(&mut plan).await;
    let body = String::from_utf8_lossy(&http.requests()[0].body).into_owned();
    assert!(body.contains("set Owner to \\\\\\\"Alex Kim\\\\\\\"") || body.contains("Alex Kim"));
    assert_eq!(body.matches("input_image").count(), 2);
    let keyframe = body.find("data:image/jpeg;base64,").unwrap();
    let screenshot = body.find("data:image/png;base64,").unwrap();
    assert!(keyframe < screenshot);
}

#[tokio::test]
async fn the_gate_sees_every_action_including_writes_and_open_before_it_runs() {
    let mut run = Run::new();
    run.writes = true;
    let pilot = Script::new([vec![
        step(
            Act::Open {
                open: "Requests".into(),
            },
            None,
        ),
        step(
            Act::Click {
                click: Pixel { x: 5, y: 5 },
            },
            None,
        ),
        step(Act::Write { write: 0 }, None),
    ]]);
    let (report, _) = run.go(pilot, &never).await;
    assert!(report.verified());
    assert_eq!(
        run.world.borrow().admitted,
        [
            "Open Requests",
            "Click at 5, 5",
            "Write change 0 · Fill R-502"
        ]
    );
}

#[tokio::test]
async fn an_action_the_gate_stops_never_reaches_the_hands_or_the_adapter() {
    let mut run = Run::new();
    run.writes = true;
    run.world.borrow_mut().refuse = Some(Act::Write { write: 0 });
    let pilot = Script::new([vec![step(Act::Write { write: 0 }, None)]]);
    let (report, shown) = run.go(pilot, &|| false).await;
    assert_eq!(
        shown[0],
        "Write change 0 · refused: the user stopped the run at the safety gate"
    );
    assert!(run.world.borrow().written.is_empty());
    assert!(!report.verified());
    let run = Run::new();
    run.world.borrow_mut().refuse = Some(Act::Press { press: 3 });
    let (_, shown) = run
        .go(
            Script::new([vec![step(Act::Press { press: 3 }, None)]]),
            &never,
        )
        .await;
    assert!(shown[0].contains("refused"), "{shown:?}");
    assert!(run.world.borrow().performed.is_empty());
}

async fn check_replan_budget(requested: usize, expected: usize) {
    let mut run = Run::new();
    run.limits.replans = requested;
    run.world.borrow_mut().stuck = vec![1];
    let stuck = || vec![set(1, "Sam Rivera")];
    let clean = || vec![step(Act::Press { press: 3 }, None)];
    let pilot = Script::new([
        stuck(),
        clean(),
        stuck(),
        clean(),
        stuck(),
        clean(),
        stuck(),
        clean(),
        stuck(),
        clean(),
    ]);
    let calls = pilot.calls.clone();
    let (report, _) = run.go(pilot, &never).await;
    assert_eq!(report.stop, Stop::Replans(expected));
    assert_eq!(calls.get(), 2 * expected + 1, "no call past the limit");
    assert_eq!(
        report.stop.to_string(),
        format!("Stopped after {expected} replans. Nothing claimed.")
    );
    assert!(report.applied.is_empty());
}

#[tokio::test]
async fn a_run_stops_after_four_replans_even_when_clean_batches_reset_the_mismatch() {
    check_replan_budget(Limits::default().replans, 4).await;
}

#[tokio::test]
async fn a_larger_budget_cannot_authorize_a_fifth_replan() {
    check_replan_budget(5, 4).await;
}

#[tokio::test]
async fn a_lower_replan_budget_is_respected() {
    check_replan_budget(2, 2).await;
}

#[tokio::test]
async fn a_streamed_step_runs_as_soon_as_it_parses_while_the_rest_of_the_reply_is_still_coming() {
    let text = r#"{"steps":[{"act":{"write":0},"expect":null},{"act":{"press":3},"exp"#;
    let http = PacedStreamingClient {
        chunks: vec![streamed(text, false).leak()],
        gap: Duration::from_millis(1),
    };
    let client = OpenAIConfig::new("test").connect(http);
    let world = World::default();
    let task = task();
    let mut adapter = Fields {
        world: world.clone(),
        writes: true,
    };
    let mut operator = Operator {
        pilot: ModelPilot::new(client, "gpt-5.4", Some("low".into())),
        desk: Desk(world.clone()),
        limits: Limits::default(),
        writable: vec![true],
        demonstration: None,
    };
    let report = tokio::time::timeout(
        Duration::from_secs(10),
        operator.run(
            &task,
            &mut [(
                &task.changes[0],
                &mut adapter as &mut dyn Adapter<Error = String>,
            )],
            &never,
            &mut |_| {},
        ),
    )
    .await
    .expect("the run must not wait for the rest of the reply");
    assert!(report.verified());
    assert_eq!(report.turns.len(), 1);
    assert_eq!(report.turns[0].by, Some(Actuator::Adapter));
    assert!(world.borrow().performed.is_empty());
    let timings = operator.pilot.timings();
    assert_eq!(timings.len(), 1);
    assert!(!timings[0].finished, "the reply never finished");
    assert!(timings[0].first_step.is_some());
}

#[tokio::test]
async fn a_hands_action_makes_every_earlier_read_stale_so_the_final_verification_reads_again() {
    let run = Run::new();
    let (report, _) = run
        .go(
            Script::new([vec![set(1, "Sam Rivera")], vec![set(2, "Vendor review")]]),
            &never,
        )
        .await;
    assert!(report.verified());
    assert_eq!(
        run.world.borrow().reads,
        3,
        "precheck, after the Owner batch, after the Queue batch; the final verification reuses the last read"
    );
}

fn shown(edits: &[(&str, &str)]) -> Demonstration {
    Demonstration {
        steps: vec!["Requests · Request R-501 · Owner = \"Alex Kim\"".into()],
        edits: edits
            .iter()
            .map(|(role, label)| Edited {
                app: "Requests".into(),
                window: None,
                role: Some((*role).into()),
                label: Some((*label).into()),
            })
            .collect(),
        ..Demonstration::default()
    }
}

#[tokio::test]
async fn a_matching_demonstration_is_replayed_by_label_and_role_with_the_task_values_and_no_model_call()
 {
    let mut run = Run::new();
    run.demonstration = Some(shown(&[("AXTextField", "Owner"), ("AXTextField", "Queue")]));
    let script = Script::new([fill()]);
    let calls = script.calls.clone();
    let (report, shown) = run.go_with(Replay::new(script, None), &never).await;
    assert!(report.verified());
    assert_eq!(calls.get(), 0);
    assert_eq!(
        shown,
        [
            "Set [1] to “Sam Rivera” · ax",
            "Set [2] to “Vendor review” · ax"
        ]
    );
    assert_eq!(report.turns[0].reason, "Replaying the demonstration");
}

#[tokio::test]
async fn a_replayed_step_that_mismatches_hands_the_rest_of_the_run_to_the_model() {
    let mut run = Run::new();
    run.demonstration = Some(shown(&[("AXTextField", "Owner"), ("AXTextField", "Queue")]));
    run.world.borrow_mut().stuck = vec![1];
    let world = run.world.clone();
    let script = Script::new([fill()]);
    let calls = script.calls.clone();
    let mismatches = script.mismatches.clone();
    let pilot = Replay::new(
        Replanner {
            inner: script,
            on_replan: Box::new(move || world.borrow_mut().stuck.clear()),
        },
        None,
    );
    let (report, _) = run.go_with(pilot, &never).await;
    assert!(report.verified());
    assert_eq!(calls.get(), 1);
    assert!(
        mismatches.borrow()[0]
            .as_deref()
            .is_some_and(|why| why.contains("[1]"))
    );
    assert_eq!(report.turns[0].reason, "Replaying the demonstration");
    assert_eq!(report.turns.last().unwrap().reason, "scripted");
}

#[tokio::test]
async fn a_demonstration_whose_element_role_differs_is_not_replayed() {
    let mut run = Run::new();
    run.demonstration = Some(shown(&[("AXTextArea", "Owner")]));
    let script = Script::new([fill()]);
    let calls = script.calls.clone();
    let (report, _) = run.go_with(Replay::new(script, None), &never).await;
    assert!(report.verified());
    assert_eq!(calls.get(), 1);
    assert!(report.turns.iter().all(|turn| turn.reason == "scripted"));
}

#[tokio::test]
async fn replay_never_acts_while_the_bound_window_is_not_in_front_or_listed() {
    let mut run = Run::new();
    run.demonstration = Some(shown(&[("AXTextField", "Owner"), ("AXTextField", "Queue")]));
    let script = Script::new([fill()]);
    let calls = script.calls.clone();
    let (report, _) = run
        .go_with(Replay::new(script, Some("Request R-999".into())), &never)
        .await;
    assert_eq!(calls.get(), 1);
    assert!(report.turns.iter().all(|turn| turn.reason == "scripted"));
}
