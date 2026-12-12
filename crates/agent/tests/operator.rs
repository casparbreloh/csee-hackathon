use carry_agent::{
    Adapter, Applied, Change, Outcome, Target,
    operator::{
        Act, Actuator, Batch, Bounds, Brief, Demonstration, Expect, Failure, Handled, Hands, Key,
        Limits, Mark, ModelPilot, Observation, Operator, Pilot, Pixel, Planned, Relocate, Report,
        Screen, Stop, Task, Turn,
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
}

impl Run {
    fn new() -> Self {
        Self {
            world: World::default(),
            writes: false,
            limits: Limits::default(),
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
        3,
        "precheck, after the last action, final verification"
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
            demonstration: None,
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
        3,
        "precheck, the executor's own read-back, final verification"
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
    assert_eq!(calls.get(), 0);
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

fn reply(batch: Value) -> String {
    json!({
        "id": "resp_test", "model": "gpt-5.4", "status": "completed",
        "output": [{"type":"message", "id":"msg_test", "role":"assistant", "status":"completed",
            "content":[{"type":"output_text","text":batch.to_string(),"annotations":[]}]}]
    })
    .to_string()
}

fn answer() -> Value {
    json!({
        "steps": [{"act": {"set": 1, "text": "Sam Rivera"}, "expect": {"id": 1, "value": "Sam Rivera"}}],
        "reason": "fill Owner",
    })
}

#[tokio::test]
async fn the_model_pilot_sends_the_marked_window_and_elements_but_never_a_secure_value() {
    let http = RecordingHttpClient::new(reply(answer()));
    let client = OpenAIConfig::new("test").connect(http.clone());
    let mut pilot = ModelPilot::new(client, "gpt-5.4", Some("low".into()));
    let observed = frame(&Form::default());
    let task = task();
    let batch = pilot
        .plan(&Brief {
            task: &task,
            turns: &[],
            frame: &observed,
            mismatch: None,
            demonstration: None,
            writable: &[true],
        })
        .await
        .unwrap();
    assert_eq!(batch.steps, [set(1, "Sam Rivera")]);
    let sent: Value = serde_json::from_slice(&http.requests()[0].body).unwrap();
    let body = sent.to_string();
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
    let http = RecordingHttpClient::new(reply(json!({
        "steps": [{"act": {"file": {"from": "Inbox/Scan-01.pdf", "to": "Invoices/INV-4101.pdf"}}, "expect": null}],
        "reason": "file the scan",
    })));
    let client = OpenAIConfig::new("test").connect(http.clone());
    let mut pilot = ModelPilot::new(client, "gpt-5.4", None);
    let observed = Observation {
        app: "Finder".into(),
        title: "Paperwork".into(),
        marks: vec![mark(1, "AXRow", "Inbox", None)],
        ..frame(&Form::default())
    };
    let batch = pilot
        .plan(&Brief {
            task: &Task {
                goal: "Rename the scan in Inbox to its invoice number and move it to Invoices"
                    .into(),
                changes: vec![],
            },
            turns: &[],
            frame: &observed,
            mismatch: None,
            demonstration: None,
            writable: &[],
        })
        .await
        .unwrap();
    assert_eq!(
        batch.steps[0].act,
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
    let http = RecordingHttpClient::new(reply(answer()));
    let client = OpenAIConfig::new("test").connect(http.clone());
    let mut pilot = ModelPilot::new(client, "gpt-5.4", Some("low".into()));
    let observed = frame(&Form::default());
    let task = task();
    pilot
        .plan(&Brief {
            task: &task,
            turns: &[],
            frame: &observed,
            mismatch: Some("[1] reads “”, expected “Sam Rivera”"),
            demonstration: None,
            writable: &[false],
        })
        .await
        .unwrap();
    let sent: Value = serde_json::from_slice(&http.requests()[0].body).unwrap();
    assert_eq!(sent["reasoning"]["effort"], "medium");
    assert!(sent.to_string().contains("expected “Sam Rivera”"));
}

#[tokio::test]
async fn a_demonstration_goes_into_the_prompt_as_steps_and_keyframes_before_the_screenshot() {
    let http = RecordingHttpClient::new(reply(answer()));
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
    };
    pilot
        .plan(&Brief {
            task: &task,
            turns: &[],
            frame: &observed,
            mismatch: None,
            demonstration: Some(&demonstration),
            writable: &[false],
        })
        .await
        .unwrap();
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
