pub mod shared;

use carry_agent::{
    Adapter, Applied, Change, Matcher, OfferExit, Outcome, Target, Trace,
    live::{Coordinator, Declined, Desk, Noticed, Offered},
    request::{Focus, Heard, Intent, Reads, Request, Said, hear, parse},
    table::{Edit, Sheet, Table},
    text::{Form, Slot, Text},
};
use carry_observation::changes::{ChangeApp, ChangeEvent, Edit as Captured};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

const TABLE: &str = "Lantern requests";
const SESSION: &str = "talk-session-3";
const ROWS: [&str; 3] = ["L-501", "L-502", "L-503"];

#[derive(Default)]
struct Office {
    front: String,
    table: Vec<Vec<String>>,
    slots: Vec<Slot>,
    folders: BTreeMap<String, Vec<String>>,
    log: Vec<String>,
    unreadable: bool,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Office>>);

fn office() -> Shared {
    let rows = [
        ["Request", "Maker", "Category", "Queue"],
        ["L-500", "Moth & Wick", "New vendor", "Vendor review"],
        ["L-501", "Paper Heron", "New vendor", ""],
        ["L-502", "Quill Lane", "Renewal", "Purchasing"],
        ["L-503", "Tallow Bay", "New vendor", ""],
        ["L-504", "Ember Row", "Renewal", "Purchasing"],
    ];
    let mut office = Office {
        front: "Numbers".into(),
        table: rows
            .iter()
            .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
            .collect(),
        ..Office::default()
    };
    office.slots = [("Owner", ""), ("Note", "Ask about wax")]
        .map(|(label, value)| Slot {
            label: label.into(),
            value: value.into(),
            secure: false,
        })
        .to_vec();
    office
        .folders
        .insert("Intake".into(), vec!["L-501.txt".into()]);
    office.folders.insert("Vendor review".into(), Vec::new());
    office.folders.insert("Purchasing".into(), Vec::new());
    Shared(Rc::new(RefCell::new(office)))
}

impl Shared {
    fn cell(&self, row: &str, column: &str) -> String {
        let office = self.0.borrow();
        let at = office.table[0].iter().position(|c| c == column).unwrap();
        office.table.iter().find(|r| r[0] == row).unwrap()[at].clone()
    }

    fn set(&self, row: &str, column: &str, value: &str) {
        let mut office = self.0.borrow_mut();
        let at = office.table[0].iter().position(|c| c == column).unwrap();
        office.table.iter_mut().find(|r| r[0] == row).unwrap()[at] = value.into();
    }

    fn log(&self) -> Vec<String> {
        self.0.borrow().log.clone()
    }

    fn field(&self, label: &str) -> String {
        let office = self.0.borrow();
        let slot = office.slots.iter().find(|slot| slot.label == label);
        slot.unwrap().value.clone()
    }
}

impl Desk for Shared {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        self.0.borrow().front == app
    }

    fn table(&mut self, _: &str, table: &str) -> Result<Vec<Vec<String>>, String> {
        let office = self.0.borrow();
        (!office.unreadable && table == TABLE)
            .then(|| office.table.clone())
            .ok_or_else(|| "unreadable".to_owned())
    }

    fn fields(&mut self, _: &str) -> Result<Vec<Slot>, String> {
        Ok(self.0.borrow().slots.clone())
    }

    fn folder(&mut self, _: &str, folder: &str) -> Result<Vec<String>, String> {
        let office = self.0.borrow();
        office
            .folders
            .get(folder)
            .cloned()
            .ok_or_else(|| folder.to_owned())
    }
}

struct Grid(Shared);

impl Sheet for Grid {
    type Error = String;

    fn grid(&mut self, table: &str) -> Result<Vec<Vec<String>>, String> {
        Desk::table(&mut self.0, "Numbers", table)
    }

    fn write(&mut self, _table: &str, edits: &[Edit]) -> Result<bool, String> {
        let mut office = self.0.0.borrow_mut();
        if edits
            .iter()
            .any(|edit| office.table[edit.row][edit.column] != edit.before)
        {
            return Ok(false);
        }
        for edit in edits {
            office.table[edit.row][edit.column] = edit.value.clone();
        }
        office.log.push(format!("write {}", edits[0].key));
        Ok(true)
    }
}

struct Fields(Shared);

impl Form for Fields {
    type Error = String;

    fn slots(&mut self) -> Result<Vec<Slot>, String> {
        Desk::fields(&mut self.0, "Forms")
    }

    fn write(&mut self, label: &str, value: &str) -> Result<(), String> {
        let mut office = self.0.0.borrow_mut();
        let slot = office.slots.iter_mut().find(|slot| slot.label == label);
        slot.ok_or("no field")?.value = value.into();
        office.log.push(format!("fill {label}"));
        Ok(())
    }
}

fn tab(
    coordinator: &mut Coordinator,
    offered: Offered,
    office: &mut Shared,
) -> (Result<Vec<Applied<String>>, Declined>, Trace) {
    let desk = office.clone();
    let (result, trace) = coordinator.accept(
        offered,
        office,
        |_| 5_000,
        move |change| {
            Ok(match change.target {
                Target::Cells { .. } => Box::new(shared::Spoken(Table::new(Grid(desk.clone()))))
                    as Box<dyn Adapter<Error = _>>,
                Target::Text { .. } => Box::new(shared::Spoken(Text::new(Fields(desk.clone())))),
                Target::File { .. } => return Err("no file adapter".to_owned()),
            })
        },
    );
    (result.map(|done| done.applied), trace)
}

fn selected() -> Focus {
    rows(&ROWS)
}

fn rows(keys: &[&str]) -> Focus {
    Focus::Table {
        app: "Numbers".into(),
        table: TABLE.into(),
        columns: ["Request", "Maker", "Category", "Queue"]
            .map(String::from)
            .to_vec(),
        rows: keys.iter().map(|key| (*key).to_owned()).collect(),
        column: Some("Queue".into()),
    }
}

fn request(transcript: &str, focus: Focus, at_ms: u64) -> Request {
    Request {
        transcript: transcript.into(),
        focus,
        session_id: SESSION.into(),
        at_ms,
    }
}

async fn said(
    coordinator: &mut Coordinator,
    office: &mut Shared,
    words: &str,
    focus: Focus,
    at_ms: u64,
) -> Option<Offered> {
    ask(coordinator, office, request(words, focus, at_ms), None).await
}

fn model(answer: Value) -> (RecordingHttpClient, carry_agent::OpenAI) {
    let http = RecordingHttpClient::new(completion(json!({ "steps": answer })).to_string());
    let client = OpenAIConfig::new("test").connect(http.clone());
    (http, client)
}

fn described(client: &carry_agent::OpenAI) -> Matcher<'_> {
    Matcher::Description {
        client,
        model: "test-model",
        identity: &[],
    }
}

async fn ask(
    coordinator: &mut Coordinator,
    office: &mut Shared,
    request: Request,
    model: Option<Matcher<'_>>,
) -> Option<Offered> {
    assert!(coordinator.request(request.clone()));
    let at = request.at_ms;
    let ready = coordinator.due(office, at)?;
    assert!(ready.explicit());
    let decided = Coordinator::decide(ready, model).await;
    let staged = coordinator.settle(decided, office, |_| at)?;
    coordinator.present(staged, office, |_| at)
}

fn queue_values(offered: &Offered) -> Vec<(String, String, Option<String>)> {
    offered
        .changes()
        .iter()
        .map(|change| match &change.target {
            Target::Cells { row, values, .. } => (
                row.clone(),
                values[0].value.clone(),
                values[0].before.clone(),
            ),
            other => panic!("unexpected {other:?}"),
        })
        .collect()
}

fn verified(applied: &[Applied<String>]) -> bool {
    !applied.is_empty()
        && applied
            .iter()
            .all(|a| matches!(a, Applied::Outcome(Outcome::Verified)))
}

fn completion(answer: Value) -> Value {
    json!({
        "id": "resp_talk", "model": "test-model", "status": "completed",
        "output": [{"type":"message", "id":"msg_talk", "role":"assistant", "status":"completed",
            "content":[{"type":"output_text","text":answer.to_string(),"annotations":[]}]}],
        "usage": {"input_tokens": 50, "output_tokens": 9, "total_tokens": 59}
    })
}

#[test]
fn the_grammar_reads_set_and_no_in_english_and_german() {
    let set = |target: Option<&str>, value: &str| Said::Set {
        target: target.map(String::from),
        value: value.into(),
    };
    assert_eq!(
        parse("Set these to vendor review."),
        set(Some("these"), "vendor review")
    );
    assert_eq!(
        parse("set Queue to Vendor review"),
        set(Some("Queue"), "Vendor review")
    );
    assert_eq!(parse("make it Purchasing"), set(Some("it"), "Purchasing"));
    assert_eq!(
        parse("Setze Queue auf Einkauf"),
        set(Some("Queue"), "Einkauf")
    );
    for no in ["No, Purchasing.", "no purchasing", "Nope, it's Purchasing"] {
        assert_eq!(
            parse(no).clone(),
            Said::No {
                value: if no.starts_with("no p") {
                    "purchasing".into()
                } else {
                    "Purchasing".into()
                }
            },
            "{no}"
        );
    }
    assert_eq!(
        parse("Nein, Einkauf"),
        Said::No {
            value: "Einkauf".into()
        }
    );
    for unclear in ["", "um", "what is this", "set these", "no", "set to"] {
        assert_eq!(parse(unclear), Said::Unclear, "{unclear:?}");
    }
}

#[test]
fn the_grammar_replies_to_greetings_and_help() {
    let reply = |text: &str| Said::Reply { text: text.into() };
    for hello in [
        "Can you hear me?",
        "do you hear this, Carry?",
        "Hello",
        "hi Carry",
        "Are you there?",
    ] {
        assert_eq!(parse(hello), reply("Yes, I hear you."), "{hello}");
    }
    for help in ["help", "What can you do?"] {
        assert_eq!(
            parse(help),
            reply(
                "Select rows and say \u{201c}set Queue to Vendor review\u{201d}, or \u{201c}no, Purchasing\u{201d} on a suggestion."
            ),
            "{help}"
        );
    }
    assert!(matches!(
        parse("set these to Vendor review"),
        Said::Set { .. }
    ));
    assert_eq!(parse("what is this"), Said::Unclear);
}

#[tokio::test]
async fn a_reply_answers_without_an_offer_and_writes_nothing() {
    let mut office = office();
    let mut coordinator = Coordinator::default();
    let offered = said(
        &mut coordinator,
        &mut office,
        "Can you hear me?",
        selected(),
        1_000,
    )
    .await;
    assert!(offered.is_none(), "a reply is not an offer");
    assert_eq!(coordinator.reply().as_deref(), Some("Yes, I hear you."));
    assert_eq!(coordinator.reply(), None, "a reply is handed out once");
    assert!(office.log().is_empty());

    let offered = said(
        &mut coordinator,
        &mut office,
        "what was that",
        selected(),
        2_000,
    )
    .await;
    assert!(offered.is_none());
    assert_eq!(coordinator.reply(), None, "unclear speech has no reply");
}

#[tokio::test]
async fn do_on_three_selected_rows_ghosts_three_changes_and_writes_nothing() {
    let mut office = office();
    let mut coordinator = Coordinator::default();
    let offered = said(
        &mut coordinator,
        &mut office,
        "Set these to vendor review.",
        selected(),
        1_000,
    )
    .await
    .expect("a grammar request offers");
    assert_eq!(
        queue_values(&offered),
        vec![
            ("L-501".into(), "Vendor review".into(), Some(String::new())),
            (
                "L-502".into(),
                "Vendor review".into(),
                Some("Purchasing".into())
            ),
            ("L-503".into(), "Vendor review".into(), Some(String::new())),
        ],
        "the spoken value snaps to the column's spelling"
    );
    assert!(offered.explicit());
    assert_eq!(offered.app(), "Numbers");
    assert!(office.log().is_empty(), "nothing is applied without Tab");
    let trace = offered.end(OfferExit::Dismissed);
    assert!(!trace.model_called());
    assert!(office.log().is_empty(), "Esc writes nothing");
    assert_eq!(office.cell("L-501", "Queue"), "");
}

#[tokio::test]
async fn tab_applies_a_request_through_the_shared_executor() {
    let mut office = office();
    let mut coordinator = Coordinator::default();
    let offered = said(
        &mut coordinator,
        &mut office,
        "set queue to Vendor review",
        selected(),
        1_000,
    )
    .await
    .unwrap();
    let (applied, _) = tab(&mut coordinator, offered, &mut office);
    assert!(verified(&applied.unwrap()));
    for row in ROWS {
        assert_eq!(office.cell(row, "Queue"), "Vendor review");
    }
    assert_eq!(office.log(), ["write L-501", "write L-502", "write L-503"]);
}

#[tokio::test]
async fn a_stale_tab_writes_nothing() {
    let mut office = office();
    let mut coordinator = Coordinator::default();
    let offered = said(
        &mut coordinator,
        &mut office,
        "set these to Vendor review",
        selected(),
        1_000,
    )
    .await
    .unwrap();
    office.set("L-503", "Queue", "On hold");
    let (applied, _) = tab(&mut coordinator, offered, &mut office);
    assert_eq!(applied.unwrap_err(), Declined::Changed);
    assert!(office.log().is_empty());

    let offered = said(
        &mut coordinator,
        &mut office,
        "set these to Vendor review",
        selected(),
        2_000,
    )
    .await
    .unwrap();
    office.0.borrow_mut().unreadable = true;
    let (applied, _) = tab(&mut coordinator, offered, &mut office);
    assert_eq!(applied.unwrap_err(), Declined::Unread);
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn unclear_speech_stays_quiet() {
    let mut office = office();
    let mut coordinator = Coordinator::default();
    for (at, transcript) in [
        "what was that",
        "set the weather to sunny",
        "set Request to L-9",
        "no, Purchasing",
        "set these to vendor review",
    ]
    .into_iter()
    .enumerate()
    {
        let focus = if at == 4 {
            rows(&["L-500"])
        } else {
            selected()
        };
        let offered = said(
            &mut coordinator,
            &mut office,
            transcript,
            focus,
            1_000 + at as u64,
        )
        .await;
        assert!(offered.is_none(), "{transcript} must stay quiet");
    }
    assert!(office.log().is_empty());
    assert!(!coordinator.request(request("set these to Vendor review", rows(&[]), 9)));
}

#[tokio::test]
async fn spoken_cancellation_retires_the_suggestion_before_another_tab() {
    for transcript in [
        "No, cancel that.",
        "Nein, abbrechen!",
        "Stop.",
        "Stopp, vergiss das bitte.",
    ] {
        let mut office = office();
        let mut coordinator = Coordinator::default();
        let suggestion = said(
            &mut coordinator,
            &mut office,
            "set these to Vendor review",
            selected(),
            1_000,
        )
        .await
        .unwrap();
        let focus = Focus::Suggestion {
            changes: suggestion.changes().to_vec(),
        };
        coordinator.request(request(transcript, focus, 2_000));
        assert!(
            matches!(
                coordinator.retirement(&suggestion, |_| 2_001),
                Some(OfferExit::Superseded)
            ),
            "{transcript}"
        );
        assert!(coordinator.due(&mut office, 2_002).is_none());
        let (applied, _) = tab(&mut coordinator, suggestion, &mut office);
        assert_eq!(applied.unwrap_err(), Declined::Changed);
        assert!(office.log().is_empty());
    }
}

#[tokio::test]
async fn cancellation_drops_queued_and_in_flight_requests() {
    let mut office = office();
    let mut coordinator = Coordinator::default();
    assert!(coordinator.request(request("set these to Amber", selected(), 1)));
    let ready = coordinator.due(&mut office, 2).unwrap();
    coordinator.request(request("Cancel that.", selected(), 3));
    assert!(coordinator.waiting().is_none());
    let decided = Coordinator::decide(ready, None).await;
    assert!(coordinator.settle(decided, &mut office, |_| 4).is_none());
}

#[tokio::test]
async fn cancellation_cannot_be_interpreted_as_a_replacement() {
    let mut office = office();
    let mut coordinator = Coordinator::default();
    let offered = said(
        &mut coordinator,
        &mut office,
        "set these to Vendor review",
        selected(),
        1_000,
    )
    .await
    .unwrap();
    let focus = Focus::Suggestion {
        changes: offered.changes().to_vec(),
    };
    let reads = Reads::take(&focus, &mut office).unwrap();
    let (http, client) = model(json!([{"tool":"correct","value":"cancel that"}]));
    for text in [
        "No, cancel that.",
        "Nein, abbrechen.",
        "Stop. Forget what I just said.",
    ] {
        let req = request(text, focus.clone(), 2_000);
        for matcher in [Some(described(&client)), None] {
            let (heard, trace) = hear(&req, &reads, matcher).await;
            assert_eq!(heard.intent, Intent::Unclear, "{text}");
            assert!(!trace.model_called());
        }
        assert_eq!(parse(text), Said::Unclear);
    }
    assert!(http.requests().is_empty());
    assert_eq!(
        parse("No, Stop payment."),
        Said::No {
            value: "Stop payment".into()
        }
    );
}

#[tokio::test]
async fn correct_replaces_the_ghost_value_and_tab_applies_it() {
    let mut office = office();
    let mut coordinator = Coordinator::default();
    let suggestion = said(
        &mut coordinator,
        &mut office,
        "set these to Vendor review",
        selected(),
        1_000,
    )
    .await
    .unwrap();
    let focus = Focus::Suggestion {
        changes: suggestion.changes().to_vec(),
    };

    let unclear = said(&mut coordinator, &mut office, "hmm", focus.clone(), 1_500).await;
    assert!(unclear.is_none());

    let corrected = said(
        &mut coordinator,
        &mut office,
        "No, purchasing.",
        focus,
        2_000,
    )
    .await
    .expect("a correction offers the spoken value");
    assert_eq!(
        queue_values(&corrected),
        vec![
            ("L-501".into(), "Purchasing".into(), Some(String::new())),
            (
                "L-502".into(),
                "Purchasing".into(),
                Some("Purchasing".into())
            ),
            ("L-503".into(), "Purchasing".into(), Some(String::new())),
        ]
    );
    assert!(office.log().is_empty());

    let (applied, _) = tab(&mut coordinator, suggestion, &mut office);
    assert!(
        verified(&applied.unwrap()),
        "an unclear correction keeps the visible suggestion acceptable"
    );
    assert_eq!(office.cell("L-501", "Queue"), "Vendor review");
    let (applied, _) = tab(&mut coordinator, corrected, &mut office);
    assert_eq!(
        applied.unwrap_err(),
        Declined::Changed,
        "the correction was bound to the values before the first Tab"
    );
}

#[tokio::test]
async fn correct_on_a_suggestion_moves_the_companion_file_too() {
    let mut office = office();
    let changes = vec![
        Change {
            app: "Numbers".into(),
            summary: "Set Queue".into(),
            target: Target::Cells {
                table: TABLE.into(),
                row: "L-501".into(),
                values: vec![carry_agent::Cell {
                    column: "Queue".into(),
                    value: "Vendor review".into(),
                    before: Some(String::new()),
                    guessed: true,
                }],
            },
        },
        Change {
            app: "Finder".into(),
            summary: "Move file".into(),
            target: Target::File {
                name: "L-501.txt".into(),
                from: "Intake".into(),
                to: "Vendor review".into(),
            },
        },
    ];
    let focus = Focus::Suggestion { changes };
    let reads = Reads::take(&focus, &mut office).unwrap();
    let (heard, trace) = hear(&request("no, purchasing", focus.clone(), 1), &reads, None).await;
    assert_eq!(
        heard.intent,
        Intent::Correct {
            value: "Purchasing".into()
        }
    );
    assert!(!trace.model_called());

    let mut coordinator = Coordinator::default();
    let corrected = said(&mut coordinator, &mut office, "no, purchasing", focus, 2)
        .await
        .unwrap();
    assert!(matches!(
        &corrected.changes()[0].target,
        Target::Cells { values, .. } if values[0].value == "Purchasing" && !values[0].guessed
    ));
    assert!(matches!(
        &corrected.changes()[1].target,
        Target::File { to, .. } if to == "Purchasing"
    ));
}

#[tokio::test]
async fn do_fills_a_focused_form_field() {
    let mut office = office();
    office.0.borrow_mut().front = "Forms".into();
    let mut coordinator = Coordinator::default();
    let focus = Focus::Form {
        app: "Forms".into(),
        labels: vec!["Owner".into(), "Note".into()],
        field: Some("Owner".into()),
    };
    let offered = said(
        &mut coordinator,
        &mut office,
        "set owner to Wren Ashby",
        focus,
        10,
    )
    .await
    .unwrap();
    assert!(office.log().is_empty());
    let (applied, _) = tab(&mut coordinator, offered, &mut office);
    assert!(verified(&applied.unwrap()));
    assert_eq!(office.field("Owner"), "Wren Ashby");
}

#[tokio::test]
async fn the_model_answer_becomes_typed_changes_from_names_only() {
    let (http, client) = model(
        json!([{"tool":"propose_changes","changes":[{"target":"Queue","value":"vendor review"}]}]),
    );
    let model = described(&client);
    let mut office = office();
    let mut coordinator = Coordinator::default();
    let offered = ask(
        &mut coordinator,
        &mut office,
        request(
            "could you put all three into vendor review",
            selected(),
            1_000,
        ),
        Some(model),
    )
    .await
    .unwrap();
    assert_eq!(offered.changes().len(), 3);
    assert!(
        queue_values(&offered)
            .iter()
            .all(|(_, value, _)| value == "Vendor review")
    );
    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    let prompt: Value = serde_json::from_slice(&requests[0].body).unwrap();
    let text = prompt.to_string();
    for name in [
        "could you put all three into vendor review",
        TABLE,
        "L-501",
        "Queue",
        "Category",
    ] {
        assert!(text.contains(name), "{name} is a name the model needs");
    }
    for value in [
        "Moth & Wick",
        "Paper Heron",
        "New vendor",
        "Renewal",
        "Purchasing",
        "L-500",
        "L-504",
    ] {
        assert!(
            !text.contains(value),
            "{value} is a value and must not reach the model"
        );
    }
    let trace = offered.end(OfferExit::Dismissed);
    assert!(trace.model_called());
    assert!(office.log().is_empty());
}

#[tokio::test]
async fn model_answers_are_bound_by_rust() {
    let mut office = office();
    let reads = Reads::take(&selected(), &mut office).unwrap();
    let heard = |steps: Value| {
        let reads = reads.clone();
        async move {
            let (_, client) = model(steps);
            hear(
                &request("put Wren on these", selected(), 1),
                &reads,
                Some(described(&client)),
            )
            .await
            .0
        }
    };
    let quiet = Heard {
        reply: None,
        intent: Intent::Unclear,
    };
    assert_eq!(heard(json!([])).await, quiet, "no steps stay quiet");
    for (steps, why) in [
        (
            json!([{"tool":"propose_changes","changes":[{"target":"Owner","value":"Wren"}]}]),
            "a target outside the focus is never written",
        ),
        (
            json!([{"tool":"propose_changes","changes":[{"target":"Request","value":"L-9"}]}]),
            "the key column is never written",
        ),
        (
            json!([{"tool":"correct","value":"Purchasing"}]),
            "nothing to correct without a suggestion",
        ),
    ] {
        let explained = heard(steps).await;
        assert_eq!(explained.intent, Intent::Unclear, "{why}");
        assert!(explained.reply.is_some(), "{why}, and Carry says so");
    }
    assert!(matches!(
        heard(json!([{"tool":"propose_changes","changes":[{"target":"Category","value":"Renewal"}]}])).await.intent,
        Intent::Do { changes } if changes.len() == 2
    ));
    assert_eq!(
        heard(json!([{"tool":"answer","text":"I can set the Queue of these three rows."}])).await,
        Heard {
            reply: Some("I can set the Queue of these three rows.".into()),
            intent: Intent::Unclear,
        },
        "the model may answer in words"
    );
    assert_eq!(
        heard(json!([{"tool":"answer","text":"   "}])).await,
        quiet,
        "an empty answer says nothing"
    );
    assert_eq!(
        heard(json!([{"tool":"answer","text":"word ".repeat(120)}])).await,
        quiet,
        "an answer stays short"
    );
    assert_eq!(
        heard(json!([{"tool":"offer","source_id":"L-500"}])).await,
        quiet,
        "a malformed step is not an intent"
    );
}

#[tokio::test]
async fn langfuse_gets_no_transcript_names_or_values() {
    let (_, client) = model(
        json!([{"tool":"propose_changes","changes":[{"target":"Queue","value":"Vendor review"}]}]),
    );
    let model = described(&client);
    let mut office = office();
    let mut coordinator = Coordinator::default();
    let transcript = "please route these three lanterns";
    let offered = ask(
        &mut coordinator,
        &mut office,
        request(transcript, selected(), 1_000),
        Some(model),
    )
    .await
    .unwrap();
    let (applied, trace) = tab(&mut coordinator, offered, &mut office);
    assert!(verified(&applied.unwrap()));
    let exported = shared::langfuse_body(&trace).await;
    assert!(exported.contains("carry-request"));
    assert!(exported.contains("interpret-request"));
    for secret in [
        transcript,
        "lanterns",
        TABLE,
        "Queue",
        "Vendor review",
        "L-501",
        "L-503",
        SESSION,
    ] {
        assert!(!exported.contains(secret), "{secret} reached Langfuse");
    }
}

#[tokio::test]
async fn an_accepted_correction_counts_as_a_captured_example() {
    let mut office = office();
    let mut coordinator = Coordinator::default();
    let suggestion = said(
        &mut coordinator,
        &mut office,
        "set these to Vendor review",
        rows(&["L-501"]),
        1_000,
    )
    .await
    .unwrap();
    let focus = Focus::Suggestion {
        changes: suggestion.changes().to_vec(),
    };
    coordinator.end(suggestion, OfferExit::Dismissed);
    let corrected = said(
        &mut coordinator,
        &mut office,
        "no, purchasing",
        focus,
        2_000,
    )
    .await
    .unwrap();
    let (applied, _) = tab(&mut coordinator, corrected, &mut office);
    assert!(verified(&applied.unwrap()));
    let captured = ChangeEvent {
        session_id: SESSION.into(),
        sequence: 1,
        at_ms: 5_200,
        app: ChangeApp {
            bundle_id: Some("com.example.numbers".into()),
            name: "Numbers".into(),
        },
        window: Some("Lanterns".into()),
        change: Captured::Cell {
            document: "Lanterns".into(),
            table: TABLE.into(),
            row_key: "L-501".into(),
            column: "Queue".into(),
            before: String::new(),
            after: "Purchasing".into(),
        },
    };
    assert_eq!(coordinator.notice(&captured), Noticed::Recorded);
    assert_eq!(coordinator.history().len(), 1);
}
