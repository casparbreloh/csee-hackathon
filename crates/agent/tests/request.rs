use axum::{Json, Router, http::StatusCode, routing::post};
use carry_agent::{
    Adapter, Applied, Change, Langfuse, Matcher, OfferExit, Outcome, Target, Trace,
    live::{Coordinator, Declined, Desk, Noticed, Offered},
    request::{Focus, Intent, Reads, Request, Said, hear, parse},
    table::{Edit, Sheet, Table},
    text::{Form, Slot, Text},
};
use carry_observation::changes::{ChangeApp, ChangeEvent, Edit as Captured};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;

const TABLE: &str = "Lantern requests";
const SESSION: &str = "talk-session-3";
const ROWS: [&str; 3] = ["L-501", "L-502", "L-503"];

#[derive(Default)]
struct Office {
    front: String,
    table: Vec<Vec<String>>,
    fields: Vec<(String, String)>,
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
    office.fields = vec![
        ("Owner".into(), String::new()),
        ("Note".into(), "Ask about wax".into()),
    ];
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
        office
            .fields
            .iter()
            .find(|(l, _)| l == label)
            .unwrap()
            .1
            .clone()
    }
}

impl Desk for Shared {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        self.0.borrow().front == app
    }

    fn table(&mut self, _app: &str, table: &str) -> Result<Vec<Vec<String>>, String> {
        let office = self.0.borrow();
        if office.unreadable || table != TABLE {
            return Err("unreadable".into());
        }
        Ok(office.table.clone())
    }

    fn fields(&mut self, _app: &str) -> Result<Vec<Slot>, String> {
        Ok(self
            .0
            .borrow()
            .fields
            .iter()
            .map(|(label, value)| Slot {
                label: label.clone(),
                value: value.clone(),
                secure: false,
            })
            .collect())
    }

    fn folder(&mut self, _app: &str, folder: &str) -> Result<Vec<String>, String> {
        self.0
            .borrow()
            .folders
            .get(folder)
            .cloned()
            .ok_or_else(|| format!("no folder {folder}"))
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
        office
            .fields
            .iter_mut()
            .find(|(name, _)| name == label)
            .ok_or("no field")?
            .1 = value.into();
        office.log.push(format!("fill {label}"));
        Ok(())
    }
}

struct Spoken<A>(A);

impl<A: Adapter> Adapter for Spoken<A>
where
    A::Error: ToString,
{
    type Error = String;

    fn current(&mut self, change: &Change) -> Result<bool, String> {
        self.0.current(change).map_err(|e| e.to_string())
    }

    fn apply(&mut self, change: &Change) -> Result<bool, String> {
        self.0.apply(change).map_err(|e| e.to_string())
    }

    fn holds(&mut self, change: &Change) -> Result<bool, String> {
        self.0.holds(change).map_err(|e| e.to_string())
    }
}

fn tab(
    coordinator: &mut Coordinator,
    offered: Offered,
    office: &mut Shared,
) -> (Result<Vec<Applied<String>>, Declined>, Trace) {
    let shared = office.clone();
    let (result, trace) = coordinator.accept(offered, office, 5_000, move |change| {
        Ok(match change.target {
            Target::Cells { .. } => {
                Box::new(Spoken(Table::new(Grid(shared.clone())))) as Box<dyn Adapter<Error = _>>
            }
            Target::Text { .. } => Box::new(Spoken(Text::new(Fields(shared.clone())))),
            Target::File { .. } => return Err("no file adapter".to_owned()),
        })
    });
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
    coordinator.settle(decided, office, at)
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

#[tokio::test]
async fn do_on_three_selected_rows_ghosts_three_changes_and_writes_nothing() {
    let mut office = office();
    let mut coordinator = Coordinator::default();
    let offered = ask(
        &mut coordinator,
        &mut office,
        request("Set these to vendor review.", selected(), 1_000),
        None,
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
    let offered = ask(
        &mut coordinator,
        &mut office,
        request("set queue to Vendor review", selected(), 1_000),
        None,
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
    let offered = ask(
        &mut coordinator,
        &mut office,
        request("set these to Vendor review", selected(), 1_000),
        None,
    )
    .await
    .unwrap();
    office.set("L-503", "Queue", "On hold");
    let (applied, _) = tab(&mut coordinator, offered, &mut office);
    assert_eq!(applied.unwrap_err(), Declined::Changed);
    assert!(office.log().is_empty());

    let offered = ask(
        &mut coordinator,
        &mut office,
        request("set these to Vendor review", selected(), 2_000),
        None,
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
        let offered = ask(
            &mut coordinator,
            &mut office,
            request(transcript, focus, 1_000 + at as u64),
            None,
        )
        .await;
        assert!(offered.is_none(), "{transcript} must stay quiet");
    }
    assert!(office.log().is_empty());
    assert!(!coordinator.request(request("set these to Vendor review", rows(&[]), 9)));
}

#[tokio::test]
async fn correct_replaces_the_ghost_value_and_tab_applies_it() {
    let mut office = office();
    let mut coordinator = Coordinator::default();
    let suggestion = ask(
        &mut coordinator,
        &mut office,
        request("set these to Vendor review", selected(), 1_000),
        None,
    )
    .await
    .unwrap();
    let focus = Focus::Suggestion {
        changes: suggestion.changes().to_vec(),
    };

    let unclear = ask(
        &mut coordinator,
        &mut office,
        request("hmm", focus.clone(), 1_500),
        None,
    )
    .await;
    assert!(unclear.is_none());

    let corrected = ask(
        &mut coordinator,
        &mut office,
        request("No, purchasing.", focus, 2_000),
        None,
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
    let (intent, trace) = hear(&request("no, purchasing", focus.clone(), 1), &reads, None).await;
    assert_eq!(
        intent,
        Intent::Correct {
            value: "Purchasing".into()
        }
    );
    assert!(!trace.model_called());

    let mut coordinator = Coordinator::default();
    let corrected = ask(
        &mut coordinator,
        &mut office,
        request("no, purchasing", focus, 2),
        None,
    )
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
    let offered = ask(
        &mut coordinator,
        &mut office,
        request("set owner to Wren Ashby", focus, 10),
        None,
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
    let http = RecordingHttpClient::new(
        completion(json!({"intent":{"kind":"do","target":"Queue","value":"vendor review"}}))
            .to_string(),
    );
    let client = OpenAIConfig::new("test").connect(http.clone());
    let model = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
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
    let heard = |answer: Value| {
        let reads = reads.clone();
        async move {
            let http = RecordingHttpClient::new(completion(json!({"intent": answer})).to_string());
            let client = OpenAIConfig::new("test").connect(http);
            let model = Matcher::Description {
                client: &client,
                model: "test-model",
                identity: &[],
            };
            hear(&request("anything", selected(), 1), &reads, Some(model))
                .await
                .0
        }
    };
    assert_eq!(heard(json!({"kind":"unclear"})).await, Intent::Unclear);
    assert_eq!(
        heard(json!({"kind":"do","target":"Owner","value":"Wren"})).await,
        Intent::Unclear,
        "a target outside the focus is never written"
    );
    assert_eq!(
        heard(json!({"kind":"do","target":"Request","value":"L-9"})).await,
        Intent::Unclear,
        "the key column is never written"
    );
    assert_eq!(
        heard(json!({"kind":"correct","value":"Purchasing"})).await,
        Intent::Unclear,
        "nothing to correct without a suggestion"
    );
    assert!(matches!(
        heard(json!({"kind":"do","target":"Category","value":"Renewal"})).await,
        Intent::Do { changes } if changes.len() == 2
    ));
    assert_eq!(
        heard(json!({"kind":"offer","source_id":"L-500"})).await,
        Intent::Unclear,
        "a malformed answer is not an intent"
    );
}

async fn langfuse_body(trace: &Trace) -> String {
    let bodies = Arc::new(Mutex::new(String::new()));
    let spans = Arc::clone(&bodies);
    let router = Router::new()
        .route(
            "/api/public/otel/v1/traces",
            post(move |Json(body): Json<Value>| async move {
                spans.lock().unwrap().push_str(&body.to_string());
                Json(json!({}))
            }),
        )
        .route(
            "/api/public/scores",
            post(|Json(_): Json<Value>| async { StatusCode::ACCEPTED }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Langfuse::new(&url, "pk".into(), "sk".into())
        .unwrap()
        .export(trace, None, &[])
        .await
        .unwrap();
    bodies.lock().unwrap().clone()
}

#[tokio::test]
async fn langfuse_gets_no_transcript_names_or_values() {
    let http = RecordingHttpClient::new(
        completion(json!({"intent":{"kind":"do","target":"Queue","value":"Vendor review"}}))
            .to_string(),
    );
    let client = OpenAIConfig::new("test").connect(http);
    let model = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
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
    let exported = langfuse_body(&trace).await;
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
    let suggestion = ask(
        &mut coordinator,
        &mut office,
        request("set these to Vendor review", rows(&["L-501"]), 1_000),
        None,
    )
    .await
    .unwrap();
    let focus = Focus::Suggestion {
        changes: suggestion.changes().to_vec(),
    };
    coordinator.end(suggestion, OfferExit::Dismissed);
    let corrected = ask(
        &mut coordinator,
        &mut office,
        request("no, purchasing", focus, 2_000),
        None,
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
