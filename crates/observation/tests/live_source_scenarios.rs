use std::{io::Cursor, sync::mpsc, time::Duration};

use carry_observation::{
    capture::{AppIdentity, CaptureSession, Change, NativeEvent, Observation, Selection},
    decision_step::{DecisionProvider, DecisionRequest, ProviderReply},
    event_workflow::{DecisionMode, SignalValue, Workflow},
    live_source::{LiveSource, ProgressState, SourceStatus, Trigger, WatchConfig},
    request_profiles::RequestProfiles,
};

const DEADLINE: Duration = Duration::from_secs(5);
const MAIL_NUMBERS: &str = include_str!("../workflows/mail-numbers.json");
const INTERLEAVED: &str = include_str!("../workflows/mail-numbers-interleaved.json");
const INTERLEAVED_ID: &str = "mail-to-numbers-interleaved";
const NUMBERS_FINDER: &str = include_str!("../workflows/numbers-finder.json");
const AMBIGUOUS: &str = include_str!("../workflows/ambiguous-archive.json");
const STAGED: &str = include_str!("../workflows/staged-archive.json");
const PURCHASE_MATCH: &str = include_str!("fixtures/purchase/match.ndjson");
const HANDOFF_SIGNALS: &str = include_str!("fixtures/workflows/handoffs.ndjson");
const AMBIGUOUS_SIGNALS: &str = include_str!("fixtures/workflows/ambiguous-archive.ndjson");

struct Desk {
    capture: CaptureSession,
    foreground: Option<&'static str>,
    observations: Vec<Observation>,
    time_ms: u64,
}

impl Desk {
    fn start() -> Self {
        Self::start_session("desk")
    }

    fn start_session(session: &str) -> Self {
        let mut desk = Self {
            capture: CaptureSession::new(session),
            foreground: None,
            observations: Vec::new(),
            time_ms: 10_000,
        };
        desk.observe(Change::AccessibilityPermission { granted: true });
        desk
    }

    fn observe(&mut self, change: Change) {
        self.time_ms += 100;
        let event = self
            .capture
            .ingest(
                NativeEvent {
                    observed_at_ms: self.time_ms,
                    change,
                },
                self.time_ms + 1,
            )
            .expect("foreground observation");
        self.observations.push(event);
    }

    fn switch_to(&mut self, name: &'static str) {
        if self.foreground != Some(name) {
            self.foreground = Some(name);
            self.observe(Change::AppActivated { app: app(name) });
        }
    }

    fn open_mail(&mut self, subject: &str) {
        self.switch_to("Mail");
        self.observe(Change::WindowFocused {
            app: app("Mail"),
            title: Some(subject.into()),
        });
    }

    fn select_in_numbers(&mut self, value: &str) {
        self.switch_to("Numbers");
        self.observe(Change::SelectionChanged {
            app: app("Numbers"),
            window_title: Some("Carry Observation Requests".into()),
            selection: Selection::Selected(value.into()),
        });
    }

    fn select_in_finder(&mut self, filename: &str) {
        self.switch_to("Finder");
        self.observe(Change::SelectionChanged {
            app: app("Finder"),
            window_title: Some("Carry Observation Intake".into()),
            selection: Selection::Selected(filename.into()),
        });
    }

    fn wait(&mut self, ms: u64) {
        self.time_ms += ms;
    }

    fn last_event(&self) -> String {
        self.observations.last().unwrap().event_id.clone()
    }

    fn hand_off_mail_to_numbers_to_finder(&mut self) -> [String; 3] {
        self.open_mail("Carry Purchase Request P-104");
        let mail = self.last_event();
        self.select_in_numbers("P-104");
        let numbers = self.last_event();
        self.select_in_finder("P-105.txt");
        self.select_in_finder("P-104.txt");
        [mail, numbers, self.last_event()]
    }

    fn drop_observation(&mut self, event_id: &str) {
        self.observations.retain(|event| event.event_id != event_id);
    }

    fn ndjson(&self) -> String {
        self.observations
            .iter()
            .map(|event| serde_json::to_string(event).unwrap() + "\n")
            .collect()
    }
}

fn app(name: &str) -> AppIdentity {
    let (pid, bundle_id) = match name {
        "Mail" => (11, "com.apple.mail"),
        "Numbers" => (12, "com.apple.iWork.Numbers"),
        "Finder" => (13, "com.apple.finder"),
        _ => (14, "com.example.notes"),
    };
    AppIdentity {
        pid,
        bundle_id: Some(bundle_id.into()),
        name: name.into(),
    }
}

fn config(workflows: &[&str]) -> WatchConfig {
    workflows.iter().fold(
        WatchConfig::new(RequestProfiles::default()),
        |config, json| config.with_workflow(Workflow::from_json(json).unwrap()),
    )
}

struct Run {
    source: LiveSource,
    triggers: Vec<Trigger>,
}

impl Run {
    fn observations(config: WatchConfig, ndjson: String) -> Self {
        Self::drain(LiveSource::replay_observations(
            config,
            Cursor::new(ndjson),
            Duration::ZERO,
        ))
    }

    fn signals(config: WatchConfig, ndjson: &str) -> Self {
        Self::drain(LiveSource::replay_signals(
            config,
            Cursor::new(ndjson.to_owned()),
            Duration::ZERO,
        ))
    }

    fn drain(source: LiveSource) -> Self {
        assert_eq!(source.wait(DEADLINE), SourceStatus::Finished);
        let triggers = std::iter::from_fn(|| source.try_recv()).collect();
        Self { source, triggers }
    }

    #[track_caller]
    fn should_trigger(&self, expected: &[(&str, [&str; 2])]) {
        let actual: Vec<_> = self
            .triggers
            .iter()
            .map(|trigger| &trigger.candidate)
            .map(|candidate| {
                assert_eq!(candidate.schema_version, 1);
                assert_eq!(candidate.workflow_version, 1);
                assert_eq!(candidate.request_id, "P-104");
                (
                    candidate.workflow_id.as_str(),
                    candidate.evidence_event_ids.each_ref().map(String::as_str),
                )
            })
            .collect();
        assert_eq!(actual, expected);
    }

    #[track_caller]
    fn should_stay_quiet(&self) {
        assert_eq!(self.triggers, []);
    }

    #[track_caller]
    fn should_carry_facts(&self, workflow: &str, cursor: &str, expected: &[(&str, &str, &str)]) {
        let trigger = self
            .triggers
            .iter()
            .find(|trigger| {
                trigger.candidate.workflow_id == workflow
                    && format!("{}:{}", trigger.session_id, trigger.cursor) == cursor
            })
            .unwrap_or_else(|| panic!("missing {workflow} trigger at {cursor}"));
        let facts: Vec<_> = trigger
            .facts
            .iter()
            .map(|fact| {
                let Some(SignalValue::Text(value)) = &fact.value else {
                    panic!("fact without a text value");
                };
                (
                    fact.name.as_str(),
                    value.as_str(),
                    fact.observation_id.as_str(),
                )
            })
            .collect();
        assert_eq!(facts, expected);
    }

    #[track_caller]
    fn should_detect_mail_matches(&self, workflow: &str, expected: &[(&str, &str, &str)]) {
        let actual: Vec<_> = self
            .triggers
            .iter()
            .map(|trigger| {
                let candidate = &trigger.candidate;
                assert_eq!(candidate.workflow_id, workflow);
                let [mail, numbers] = candidate.evidence_event_ids.each_ref();
                (
                    candidate.request_id.as_str(),
                    mail.as_str(),
                    numbers.as_str(),
                )
            })
            .collect();
        assert_eq!(actual, expected);
        for (request, mail, numbers) in expected {
            self.should_carry_facts(
                workflow,
                numbers,
                &[
                    ("mail.request_id", request, mail),
                    ("numbers.request_id", request, numbers),
                ],
            );
        }
    }

    #[track_caller]
    fn should_be_at(&self, workflow: &str, state: ProgressState, step: &str) {
        let progress = self.source.progress();
        let progress = progress
            .iter()
            .find(|progress| progress.rule == workflow)
            .unwrap();
        assert_eq!(progress.state, state);
        assert_eq!(
            progress.steps.last().map(|step| step.diagnostic.as_str()),
            Some(step)
        );
    }
}

#[test]
fn trace_shows_two_pending_workflows_and_clears_only_the_one_that_matches() {
    let collector = carry_trace::Collector::new(32);
    let mut desk = Desk::start();
    let [mail, numbers, finder] = desk.hand_off_mail_to_numbers_to_finder();
    let parallel = NUMBERS_FINDER.replace("numbers-to-finder", "parallel-finder");
    let watched =
        config(&[MAIL_NUMBERS, NUMBERS_FINDER, &parallel]).with_trace(collector.producer());

    let run = Run::observations(watched, desk.ndjson());

    assert_eq!(run.triggers.len(), 3);
    let events: Vec<_> = collector
        .subscribe()
        .read()
        .into_iter()
        .map(|event| serde_json::to_value(event).unwrap())
        .collect();
    let mut active = std::collections::BTreeMap::new();
    let mut concurrent = false;
    for event in &events {
        let fact = &event["fact"];
        let key = fact["key"].as_str().unwrap_or_default();
        match fact["kind"].as_str().unwrap() {
            "watch" => {
                assert!(event["attempt_id"].is_null());
                assert_eq!(fact["source"], "workflow");
                active.insert(key, fact);
                concurrent |= active.len() > 1;
            }
            "watch_cleared" => {
                assert!(event["attempt_id"].is_null());
                assert!(active.remove(key).is_some());
                if key == "workflow:numbers-to-finder:1" {
                    assert!(active.contains_key("workflow:parallel-finder:1"));
                }
            }
            "matched" => {
                assert!(event["attempt_id"].is_number());
                assert!(
                    !active
                        .keys()
                        .any(|key| key.contains(fact["workflow"].as_str().unwrap()))
                );
            }
            _ => {}
        }
    }
    assert!(
        concurrent,
        "configured workflows with the same binding should be watched concurrently"
    );
    assert!(active.is_empty());
    let facts: Vec<_> = events.iter().map(|event| &event["fact"]).collect();
    assert!(
        facts
            .iter()
            .any(|fact| fact["kind"] == "watch" && fact["inputs"][0]["observation_id"] == mail)
    );
    assert!(facts.iter().any(|fact| fact["kind"] == "inputs"
        && fact["inputs"][0]["observation_id"] == numbers
        && fact["inputs"][1]["observation_id"] == finder));
    assert!(!serde_json::to_string(&events).unwrap().contains("P-104"));
}

#[tokio::test]
async fn a_mismatched_selection_does_not_replace_the_watch_and_focus_loss_clears_it() {
    use carry_trace::{Collector, Fact};

    let collector = Collector::new(16);
    let mut trace = collector.subscribe();
    let mut matcher = carry_observation::live_source::Watch::new(
        config(&[NUMBERS_FINDER]).with_trace(collector.producer()),
    );
    let mut desk = Desk::start();
    desk.select_in_numbers("P-104");
    desk.select_in_finder("P-105.txt");
    desk.select_in_finder("P-106.txt");
    for event in desk.observations.drain(..) {
        assert!(matcher.observe(&event).await.unwrap().is_empty());
    }
    let pending = trace.read();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].attempt_id, None);
    let Fact::Watch { watch } = &pending[0].fact else {
        panic!("pending workflow");
    };
    assert!(!watch.inputs[1].seen);

    desk.switch_to("Notes");
    desk.select_in_finder("P-104.txt");
    for event in desk.observations.drain(..) {
        assert!(matcher.observe(&event).await.unwrap().is_empty());
    }
    let cleared = trace.read();
    assert_eq!(cleared.len(), 1);
    assert_eq!(cleared[0].attempt_id, None);
    assert_eq!(
        cleared[0].fact,
        Fact::WatchCleared {
            key: watch.key.clone()
        }
    );
}

#[test]
fn one_capture_triggers_each_configured_workflow_once_with_its_own_evidence() {
    let mut desk = Desk::start();
    let [mail, numbers, finder] = desk.hand_off_mail_to_numbers_to_finder();

    let run = Run::observations(
        config(&[MAIL_NUMBERS, NUMBERS_FINDER, AMBIGUOUS]),
        desk.ndjson(),
    );

    run.should_trigger(&[
        ("mail-to-numbers", [&mail, &numbers]),
        ("numbers-to-finder", [&numbers, &finder]),
    ]);
    run.should_carry_facts(
        "numbers-to-finder",
        &finder,
        &[
            ("numbers.request_id", "P-104", &numbers),
            ("finder.request_id", "P-104", &finder),
        ],
    );
    run.should_carry_facts(
        "mail-to-numbers",
        &numbers,
        &[
            ("mail.request_id", "P-104", &mail),
            ("numbers.request_id", "P-104", &numbers),
        ],
    );
    run.should_be_at("mail-to-numbers", ProgressState::Candidate, "emit");
    run.should_be_at("numbers-to-finder", ProgressState::Candidate, "emit");
    assert!(
        run.source
            .progress()
            .iter()
            .any(|progress| progress.rule == "ambiguous-archive"
                && progress.state == ProgressState::Watching)
    );
}

#[test]
fn the_recorded_purchase_stays_quiet_before_the_match_and_waits_for_finder() {
    let prefix: String = PURCHASE_MATCH
        .lines()
        .take(5)
        .map(|line| line.to_owned() + "\n")
        .collect();

    let before = Run::observations(config(&[NUMBERS_FINDER, MAIL_NUMBERS]), prefix);
    before.should_stay_quiet();
    before.should_be_at(
        "numbers-to-finder",
        ProgressState::Pending,
        "finder.request_id",
    );

    let after = Run::observations(
        config(&[NUMBERS_FINDER, MAIL_NUMBERS]),
        PURCHASE_MATCH.to_owned(),
    );
    after.should_trigger(&[(
        "numbers-to-finder",
        ["purchase-match:3", "purchase-match:6"],
    )]);
}

#[test]
fn a_pair_outside_the_workflow_window_does_not_trigger() {
    let mut desk = Desk::start();
    desk.select_in_numbers("P-104");
    desk.select_in_finder("P-105.txt");
    desk.wait(30_001);
    desk.select_in_finder("P-104.txt");

    let run = Run::observations(config(&[NUMBERS_FINDER]), desk.ndjson());

    run.should_stay_quiet();
    run.should_be_at("numbers-to-finder", ProgressState::Held, "expire");
}

#[test]
fn a_repeated_evidence_pair_triggers_once() {
    let mut first = Desk::start_session("desk");
    let [_, numbers, finder] = first.hand_off_mail_to_numbers_to_finder();
    let mut other = Desk::start_session("other");
    other.switch_to("Notes");
    let ndjson = first.ndjson() + &other.ndjson() + &first.ndjson();

    let run = Run::observations(config(&[NUMBERS_FINDER]), ndjson);

    run.should_trigger(&[("numbers-to-finder", [&numbers, &finder])]);
}

#[test]
fn a_stream_gap_between_the_pair_clears_the_binding() {
    let mut desk = Desk::start();
    let [_, numbers, _] = desk.hand_off_mail_to_numbers_to_finder();
    let gap = format!("desk:{}", numbers[5..].parse::<u64>().unwrap() + 1);
    desk.drop_observation(&gap);

    let run = Run::observations(config(&[NUMBERS_FINDER]), desk.ndjson());

    run.should_stay_quiet();
}

#[test]
fn switching_to_an_app_the_workflow_does_not_wait_for_clears_the_binding() {
    let mut desk = Desk::start();
    desk.open_mail("Carry Purchase Request P-104");
    desk.switch_to("Notes");
    desk.select_in_numbers("P-104");
    desk.switch_to("Notes");
    desk.select_in_finder("P-105.txt");
    desk.select_in_finder("P-104.txt");

    let run = Run::observations(config(&[MAIL_NUMBERS, NUMBERS_FINDER]), desk.ndjson());

    run.should_stay_quiet();
}

#[test]
fn switching_items_mid_run_carries_only_the_new_items_facts() {
    let mut desk = Desk::start();
    desk.select_in_numbers("P-103");
    desk.select_in_finder("P-105.txt");
    desk.select_in_numbers("P-104");
    let numbers = desk.last_event();
    desk.select_in_finder("P-103.txt");
    desk.select_in_finder("P-105.txt");
    desk.select_in_finder("P-104.txt");
    let finder = desk.last_event();

    let run = Run::observations(config(&[NUMBERS_FINDER]), desk.ndjson());

    run.should_trigger(&[("numbers-to-finder", [&numbers, &finder])]);
    run.should_carry_facts(
        "numbers-to-finder",
        &finder,
        &[
            ("numbers.request_id", "P-104", &numbers),
            ("finder.request_id", "P-104", &finder),
        ],
    );
}

#[test]
fn interleaved_mail_requests_match_only_their_own_numbers_rows() {
    let mut desk = Desk::start();
    desk.open_mail("Carry Purchase Request P-104");
    let first_mail = desk.last_event();
    desk.open_mail("Carry Purchase Request P-105");
    let second_mail = desk.last_event();
    Run::observations(config(&[INTERLEAVED]), desk.ndjson()).should_stay_quiet();

    desk.select_in_numbers("P-104");
    let first_row = desk.last_event();
    Run::observations(config(&[INTERLEAVED]), desk.ndjson())
        .should_detect_mail_matches(INTERLEAVED_ID, &[("P-104", &first_mail, &first_row)]);

    desk.select_in_numbers("P-105");
    let second_row = desk.last_event();
    Run::observations(config(&[MAIL_NUMBERS]), desk.ndjson())
        .should_detect_mail_matches("mail-to-numbers", &[("P-105", &second_mail, &second_row)]);
    Run::observations(config(&[INTERLEAVED]), desk.ndjson()).should_detect_mail_matches(
        INTERLEAVED_ID,
        &[
            ("P-104", &first_mail, &first_row),
            ("P-105", &second_mail, &second_row),
        ],
    );
}

#[test]
fn a_numbers_row_without_mail_evidence_does_not_match_another_request() {
    let mut desk = Desk::start();
    desk.open_mail("Carry Purchase Request P-105");
    let mail = desk.last_event();

    desk.select_in_numbers("P-104");
    Run::observations(config(&[INTERLEAVED]), desk.ndjson()).should_stay_quiet();

    desk.select_in_numbers("P-105");
    let row = desk.last_event();
    Run::observations(config(&[INTERLEAVED]), desk.ndjson())
        .should_detect_mail_matches(INTERLEAVED_ID, &[("P-105", &mail, &row)]);
}

#[test]
fn expiring_one_mail_request_preserves_the_other_requests_original_deadline() {
    let mut desk = Desk::start();
    desk.open_mail("Carry Purchase Request P-104");
    desk.wait(500);
    desk.open_mail("Carry Purchase Request P-105");
    let mail = desk.last_event();
    desk.wait(29_500);

    desk.select_in_numbers("P-104");
    Run::observations(config(&[INTERLEAVED]), desk.ndjson()).should_stay_quiet();

    desk.select_in_numbers("P-105");
    let row = desk.last_event();
    desk.select_in_numbers("P-105");
    Run::observations(config(&[INTERLEAVED]), desk.ndjson())
        .should_detect_mail_matches(INTERLEAVED_ID, &[("P-105", &mail, &row)]);

    desk.wait(500);
    desk.select_in_numbers("P-105");
    Run::observations(config(&[INTERLEAVED]), desk.ndjson()).should_stay_quiet();
}

#[test]
fn an_unrelated_app_clears_all_pending_interleaved_requests() {
    let mut desk = Desk::start();
    desk.open_mail("Carry Purchase Request P-104");
    desk.open_mail("Carry Purchase Request P-105");

    desk.switch_to("Notes");
    desk.select_in_numbers("P-104");
    desk.select_in_numbers("P-105");

    Run::observations(config(&[INTERLEAVED]), desk.ndjson()).should_stay_quiet();
}

#[test]
fn a_candidate_that_expires_before_it_is_received_is_dropped() {
    let mut desk = Desk::start();
    desk.hand_off_mail_to_numbers_to_finder();
    desk.wait(31_000);
    desk.switch_to("Notes");

    let run = Run::observations(config(&[NUMBERS_FINDER]), desk.ndjson());

    run.should_stay_quiet();
}

#[test]
fn a_file_already_selected_when_finder_opens_is_not_a_new_selection() {
    let mut desk = Desk::start();
    desk.select_in_numbers("P-104");
    desk.select_in_finder("P-104.txt");

    let run = Run::observations(config(&[NUMBERS_FINDER]), desk.ndjson());

    run.should_stay_quiet();
}

#[test]
fn an_inspector_recording_resumes_from_its_capture_context() {
    let mut desk = Desk::start();
    let [_, numbers, finder] = desk.hand_off_mail_to_numbers_to_finder();
    let position: u64 = numbers[5..].parse().unwrap();
    let header = serde_json::json!({
        "kind": "purchase_replay_context",
        "schema_version": 1,
        "session_id": "desk",
        "sequence": position - 2,
        "last_event_id": format!("desk:{}", position - 2),
        "request": null,
        "granted": true,
        "app": app("Mail"),
        "finder_baseline": null,
        "profiles": serde_json::from_str::<serde_json::Value>(include_str!("../profiles/purchase.v1.json")).unwrap(),
    });
    let recording: String = std::iter::once(header.to_string() + "\n")
        .chain(
            desk.ndjson()
                .lines()
                .skip(position as usize - 2)
                .map(|line| line.to_owned() + "\n"),
        )
        .collect();

    let run = Run::observations(config(&[NUMBERS_FINDER]), recording);

    run.should_trigger(&[("numbers-to-finder", [&numbers, &finder])]);
}

#[test]
fn recorded_signal_frames_drive_several_workflows_through_the_same_source() {
    let run = Run::signals(config(&[MAIL_NUMBERS, NUMBERS_FINDER]), HANDOFF_SIGNALS);

    run.should_trigger(&[
        ("mail-to-numbers", ["selected-mail", "selected-numbers"]),
        ("numbers-to-finder", ["selected-numbers", "selected-finder"]),
    ]);
}

#[test]
fn an_ambiguous_workflow_without_a_decision_stays_quiet() {
    let run = Run::signals(config(&[AMBIGUOUS]), AMBIGUOUS_SIGNALS);

    run.should_stay_quiet();
    run.should_be_at("ambiguous-archive", ProgressState::Held, "reminders.note");
}

#[test]
fn live_capture_refuses_to_send_screen_data_to_a_model() {
    let config = WatchConfig::new(RequestProfiles::default()).with_decisions(
        Workflow::from_json(AMBIGUOUS).unwrap(),
        DecisionMode::Live(Box::new(Silent)),
    );

    let error = LiveSource::capture(config, false).err().unwrap();

    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn live_capture_refuses_workflows_it_cannot_observe() {
    let error = LiveSource::capture(config(&[STAGED]), false).err().unwrap();

    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
}

struct Silent;

impl DecisionProvider for Silent {
    fn decide<'a>(&'a self, _: &'a DecisionRequest) -> ProviderReply<'a> {
        Box::pin(std::future::pending())
    }
}

fn woken(workflows: &[&str]) -> (WatchConfig, mpsc::Receiver<()>) {
    let (wake, woke) = mpsc::channel();
    let config = config(workflows).on_trigger(move || {
        let _ = wake.send(());
    });
    (config, woke)
}

#[test]
fn a_queued_trigger_wakes_its_reader_and_is_ready_at_once() {
    let (config, woke) = woken(&[MAIL_NUMBERS, NUMBERS_FINDER]);
    let source = LiveSource::replay_signals(
        config,
        Cursor::new(HANDOFF_SIGNALS.to_owned()),
        Duration::ZERO,
    );

    woke.recv_timeout(DEADLINE).unwrap();
    let first = source.try_recv().unwrap();

    assert_eq!(first.candidate.workflow_id, "mail-to-numbers");
}

#[test]
fn each_delivered_trigger_wakes_once_and_a_quiet_stream_never_wakes() {
    let (config, woke) = woken(&[MAIL_NUMBERS, NUMBERS_FINDER]);
    let run = Run::signals(config, HANDOFF_SIGNALS);
    assert_eq!(run.triggers.len(), 2);
    assert_eq!(woke.try_iter().count(), 2);

    let (config, woke) = woken(&[AMBIGUOUS]);
    let run = Run::signals(config, AMBIGUOUS_SIGNALS);
    run.should_stay_quiet();
    assert_eq!(woke.try_iter().count(), 0);
}
