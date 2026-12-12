use carry_agent::{
    Matcher, OfferExit, Target,
    learn::{ItemKey, Landing, Place},
    live::{Coordinator, Desk, Situation},
    memory::{Memory, Origin, Rule, When},
    request::{Focus, Request, answers, asks},
    text::Slot,
};
use carry_observation::changes::{ChangeApp, ChangeEvent, Edit, Presence, Spot};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};

const APP: &str = "Numbers";
const TABLE: &str = "Kite orders";
const SESSION: &str = "why-session-1";
const ANSWER: &str = "K-210 and K-211 both went to Vendor review, so I offered the same for K-212.";

struct Office {
    grid: Vec<Vec<String>>,
}

impl Desk for Office {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        app == APP
    }

    fn table(&mut self, _: &str, _: &str) -> Result<Vec<Vec<String>>, String> {
        Ok(self.grid.clone())
    }

    fn fields(&mut self, _: &str) -> Result<Vec<Slot>, String> {
        Ok(Vec::new())
    }

    fn folder(&mut self, _: &str, folder: &str) -> Result<Vec<String>, String> {
        Err(folder.to_owned())
    }
}

fn office() -> Office {
    let rows = [
        ["Order", "Maker", "Category", "Queue"],
        ["K-210", "Paper Finch", "New maker", "Vendor review"],
        ["K-211", "Glass Owl", "New maker", "Vendor review"],
        ["K-212", "Cloud Wren", "New maker", ""],
        ["K-213", "Iron Gull", "Renewal", ""],
        ["K-214", "Salt Heron", "Renewal", ""],
        ["K-215", "Moss Lark", "Repair", ""],
    ];
    Office {
        grid: rows
            .iter()
            .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
            .collect(),
    }
}

fn edited(row: &str, at_ms: u64) -> ChangeEvent {
    ChangeEvent {
        session_id: SESSION.into(),
        sequence: at_ms,
        at_ms,
        app: ChangeApp {
            bundle_id: Some("com.example.numbers".into()),
            name: APP.into(),
        },
        window: Some("Kites".into()),
        change: Edit::Cell {
            document: "Kites".into(),
            table: TABLE.into(),
            row_key: row.into(),
            column: "Queue".into(),
            before: String::new(),
            after: "Vendor review".into(),
        },
    }
}

fn focus() -> Focus {
    Focus::Table {
        app: APP.into(),
        table: TABLE.into(),
        columns: ["Order", "Maker", "Category", "Queue"]
            .map(String::from)
            .to_vec(),
        rows: vec!["K-212".into()],
        column: Some("Queue".into()),
    }
}

fn question(text: &str, at_ms: u64) -> Request {
    Request {
        transcript: text.into(),
        focus: focus(),
        session_id: SESSION.into(),
        at_ms,
    }
}

fn app() -> ChangeApp {
    ChangeApp {
        bundle_id: Some("com.example.numbers".into()),
        name: APP.into(),
    }
}

async fn arrived(
    coordinator: &mut Coordinator,
    office: &mut Office,
    row: &str,
    at_ms: u64,
) -> Option<Vec<String>> {
    coordinator.arrive(
        &Presence {
            session_id: SESSION.into(),
            at_ms,
            app: app(),
            window: Some("Kites".into()),
            at: Spot::Row {
                document: "Kites".into(),
                table: TABLE.into(),
                row_key: row.into(),
            },
        },
        office,
    );
    let ready = coordinator.due(office, at_ms)?;
    let decided = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decided, office, |_| at_ms)?;
    let shown = coordinator.present(staged, office, |_| at_ms)?;
    let values = shown
        .changes()
        .iter()
        .flat_map(|change| match &change.target {
            Target::Cells { row, values, .. } => values
                .iter()
                .map(|cell| format!("{row} {} {}", cell.column, cell.value))
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    coordinator.end(shown, OfferExit::Dismissed);
    Some(values)
}

fn renewals() -> Memory {
    let dir = std::env::temp_dir().join(format!("carry-why-renewal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut memory = Memory::open(dir.join("memory.json")).unwrap();
    memory
        .remember(
            Rule::Cells {
                app: APP.into(),
                table: TABLE.into(),
                when: When {
                    column: "Category".into(),
                    value: "Renewal".into(),
                },
                column: "Queue".into(),
                value: "Purchasing".into(),
            },
            Origin::Correct,
            2_500,
        )
        .unwrap();
    memory
}

fn model() -> (RecordingHttpClient, carry_agent::OpenAI) {
    answering(json!({ "steps": [{"tool": "answer", "text": ANSWER}] }))
}

fn answering(answer: Value) -> (RecordingHttpClient, carry_agent::OpenAI) {
    let answer = answer.to_string();
    let http = RecordingHttpClient::new(
        json!({
            "id": "resp_why", "model": "test-model", "status": "completed",
            "output": [{"type":"message", "id":"msg_why", "role":"assistant", "status":"completed",
                "content":[{"type":"output_text","text":answer,"annotations":[]}]}],
            "usage": {"input_tokens": 80, "output_tokens": 20, "total_tokens": 100}
        })
        .to_string(),
    );
    let client = OpenAIConfig::new("test").connect(http.clone());
    (http, client)
}

async fn offered(coordinator: &mut Coordinator, office: &mut Office) {
    assert!(coordinator.land(Landing {
        app: APP.into(),
        place: Place::Table(TABLE.into()),
        item: ItemKey::new("K-212"),
        session_id: SESSION.into(),
        at_ms: 3_000,
        expires_at_ms: 60_000,
    }));
    let ready = coordinator.due(office, 3_100).unwrap();
    let decided = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decided, office, |_| 3_100).unwrap();
    assert!(coordinator.present(staged, office, |_| 3_100).is_some());
}

async fn asked(
    coordinator: &mut Coordinator,
    office: &mut Office,
    request: Request,
    model: Option<Matcher<'_>>,
) -> Option<String> {
    let at = request.at_ms;
    assert!(coordinator.request(request));
    let ready = coordinator.due(office, at).unwrap();
    assert!(ready.explicit());
    let decided = Coordinator::decide(ready, model).await;
    assert!(
        coordinator.settle(decided, office, |_| at).is_none(),
        "a question never becomes an offer"
    );
    coordinator.reply()
}

#[test]
fn questions_route_to_explain_and_requests_do_not() {
    for question in [
        "why?",
        "Why that",
        "why not Purchasing?",
        "why didn't you suggest anything",
        "how do you know",
        "what did you learn",
        "what are you doing",
        "Warum?",
        "wieso Vendor review",
        "is K-212 a new maker?",
    ] {
        assert!(asks(question), "{question}");
    }
    for request in [
        "set Queue to Vendor review",
        "set these to Purchasing?",
        "no, Purchasing",
        "never suggest Vendor review here",
        "remember new makers go to Vendor review",
        "can you hear me?",
        "what can you do?",
        "what was that",
        "",
    ] {
        assert!(!asks(request), "{request}");
    }
}

#[tokio::test]
async fn why_after_a_learned_offer_answers_from_the_offer_its_examples_and_memory() {
    let mut office = office();
    let rule = Rule::Never {
        app: APP.into(),
        table: TABLE.into(),
        when: Some(When {
            column: "Maker".into(),
            value: "Glass Owl".into(),
        }),
        column: "Queue".into(),
        value: "Purchasing".into(),
    };
    let dir = std::env::temp_dir().join(format!("carry-why-{}", std::process::id()));
    let mut memory = Memory::open(dir.join("memory.json")).unwrap();
    memory.remember(rule, Origin::Explicit, 500).unwrap();
    let mut coordinator = Coordinator::new(Vec::new()).with_memory(memory);
    coordinator.notice(&edited("K-210", 1_000));
    coordinator.notice(&edited("K-211", 2_000));
    offered(&mut coordinator, &mut office).await;

    let (http, client) = model();
    let model = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
    let reply = asked(
        &mut coordinator,
        &mut office,
        question("why?", 4_000),
        Some(model),
    )
    .await;
    let _ = std::fs::remove_dir_all(dir);

    assert_eq!(reply.as_deref(), Some(ANSWER));
    let requests = http.requests();
    assert_eq!(requests.len(), 1, "one model call");
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    let sent = body.to_string();
    for needed in [
        "why?",
        "offered",
        "K-212",
        "Vendor review",
        "K-210",
        "K-211",
        "learned routine",
        "Never Queue Purchasing for Maker Glass Owl",
        "you told me to remember",
        TABLE,
    ] {
        assert!(
            sent.contains(needed),
            "{needed} is missing from the context"
        );
    }
    assert!(sent.len() < 12_000, "the context stays compact");
}

#[tokio::test]
async fn a_question_leaves_the_visible_offer_standing() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    coordinator.notice(&edited("K-210", 1_000));
    coordinator.notice(&edited("K-211", 2_000));
    assert!(coordinator.land(Landing {
        app: APP.into(),
        place: Place::Table(TABLE.into()),
        item: ItemKey::new("K-212"),
        session_id: SESSION.into(),
        at_ms: 3_000,
        expires_at_ms: 60_000,
    }));
    let ready = coordinator.due(&mut office, 3_100).unwrap();
    let decided = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decided, &mut office, |_| 3_100).unwrap();
    let shown = coordinator.present(staged, &mut office, |_| 3_100).unwrap();

    let reply = asked(
        &mut coordinator,
        &mut office,
        question("why that?", 4_000),
        None,
    )
    .await;

    assert_eq!(reply.as_deref(), Some("I need the model for that."));
    assert!(
        coordinator.retirement(&shown, |_| 4_100).is_none(),
        "asking why does not retire the offer"
    );
}

#[tokio::test]
async fn without_a_model_carry_says_it_needs_one_and_calls_nothing() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    let (http, _client) = model();
    let reply = asked(
        &mut coordinator,
        &mut office,
        question("warum?", 1_000),
        Some(Matcher::Identity),
    )
    .await;
    assert_eq!(reply.as_deref(), Some("I need the model for that."));
    assert!(http.requests().is_empty());
    assert_eq!(coordinator.reply(), None, "a reply is handed out once");
}

#[tokio::test]
async fn a_rule_for_another_category_keeps_a_third_category_quiet_and_why_says_so() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new()).with_memory(renewals());
    coordinator.notice(&edited("K-210", 1_000));
    coordinator.notice(&edited("K-211", 2_000));

    assert_eq!(
        arrived(&mut coordinator, &mut office, "K-215", 3_000).await,
        None,
        "a Repair row matches neither the Renewal rule nor the New maker examples"
    );
    let (http, client) = model();
    let model = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
    let mut why = question("why not?", 3_500);
    why.focus = Focus::Table {
        app: APP.into(),
        table: TABLE.into(),
        columns: ["Order", "Maker", "Category", "Queue"]
            .map(String::from)
            .to_vec(),
        rows: vec!["K-215".into()],
        column: Some("Queue".into()),
    };
    asked(&mut coordinator, &mut office, why, Some(model)).await;
    let sent = String::from_utf8(http.requests()[0].body.to_vec()).unwrap();
    for needed in [
        "stayed quiet",
        "K-215",
        "Category Renewal → Queue Purchasing",
        "from your correction",
        "does not hold",
    ] {
        assert!(
            sent.contains(needed),
            "{needed} is missing from the context"
        );
    }

    assert_eq!(
        arrived(&mut coordinator, &mut office, "K-214", 4_000).await,
        Some(vec!["K-214 Queue Purchasing".to_owned()])
    );
    assert_eq!(
        arrived(&mut coordinator, &mut office, "K-212", 5_000).await,
        Some(vec!["K-212 Queue Vendor review".to_owned()])
    );
}

#[tokio::test]
async fn a_spoken_why_on_the_visible_suggestion_gets_the_same_context_as_a_typed_why() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    coordinator.notice(&edited("K-210", 1_000));
    coordinator.notice(&edited("K-211", 2_000));
    assert!(coordinator.land(Landing {
        app: APP.into(),
        place: Place::Table(TABLE.into()),
        item: ItemKey::new("K-212"),
        session_id: SESSION.into(),
        at_ms: 3_000,
        expires_at_ms: 60_000,
    }));
    let ready = coordinator.due(&mut office, 3_100).unwrap();
    let decided = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decided, &mut office, |_| 3_100).unwrap();
    let shown = coordinator.present(staged, &mut office, |_| 3_100).unwrap();

    let known = |http: &RecordingHttpClient| {
        let body: Value = serde_json::from_slice(&http.requests()[0].body).unwrap();
        let text = body.to_string();
        let focus = text.find("focus").unwrap();
        let rest = text.find("decisions").unwrap();
        (text[focus..rest].to_owned(), text[rest..].to_owned())
    };
    let (typed, client) = model();
    let matcher = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
    let reply = asked(
        &mut coordinator,
        &mut office,
        question("why?", 4_000),
        Some(matcher),
    )
    .await;
    assert_eq!(reply.as_deref(), Some(ANSWER));

    let (spoken, client) = model();
    let matcher = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
    let mut held = question("Why?", 5_000);
    held.focus = Focus::Suggestion {
        changes: shown.changes().to_vec(),
    };
    let reply = asked(&mut coordinator, &mut office, held, Some(matcher)).await;
    assert_eq!(reply.as_deref(), Some(ANSWER));

    let (typed_focus, typed_known) = known(&typed);
    let (spoken_focus, spoken_known) = known(&spoken);
    assert_eq!(
        typed_known, spoken_known,
        "both see the same decisions, rules and changes"
    );
    assert!(typed_focus.contains("rows K-212"));
    assert!(spoken_focus.contains("visible suggestion: set Queue to Vendor review"));
    assert!(coordinator.retirement(&shown, |_| 5_100).is_none());
}

#[tokio::test]
async fn a_spoken_request_gets_the_same_context_so_like_the_others_resolves() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    coordinator.notice(&edited("K-210", 1_000));
    coordinator.notice(&edited("K-211", 2_000));
    let (http, client) = answering(
        json!({"steps": [{"tool": "propose_changes", "changes": [{"target": "Queue", "value": "Vendor review"}]}]}),
    );
    let matcher = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
    let spoken = question("put this one in the same queue as the others", 3_000);
    assert!(!asks(&spoken.transcript));
    assert!(coordinator.request(spoken));
    let ready = coordinator.due(&mut office, 3_000).unwrap();
    let decided = Coordinator::decide(ready, Some(matcher)).await;
    let staged = coordinator.settle(decided, &mut office, |_| 3_000).unwrap();
    let shown = coordinator.present(staged, &mut office, |_| 3_000).unwrap();
    let Target::Cells { row, values, .. } = &shown.changes()[0].target else {
        panic!("a cells change");
    };
    assert_eq!(
        (row.as_str(), values[0].value.as_str()),
        ("K-212", "Vendor review")
    );
    let sent = String::from_utf8(http.requests()[0].body.to_vec()).unwrap();
    for needed in ["learned routine", "K-210", "K-211", "recent changes"] {
        assert!(
            sent.contains(needed),
            "{needed} is missing from the context"
        );
    }
}

#[tokio::test]
async fn free_text_that_is_no_command_gets_one_context_answer_from_the_model() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    coordinator.notice(&edited("K-210", 1_000));
    for text in [
        "summarise what I did today",
        "can you help with the invoices",
        "what's in this sheet",
    ] {
        assert!(!asks(text), "{text}");
        assert!(answers(text, true), "{text}");
        assert!(!answers(text, false), "{text}");
    }
    for command in [
        "set Queue to Vendor review",
        "no, Purchasing",
        "stop",
        "never suggest Vendor review here",
        "Carry, do file the invoices",
        "hey carry",
    ] {
        assert!(!answers(command, true), "{command}");
    }

    let (http, client) = model();
    let matcher = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
    assert!(coordinator.question("summarise what I did today", SESSION, 2_000));
    let ready = coordinator.due(&mut office, 2_000).unwrap();
    let decided = Coordinator::decide(ready, Some(matcher)).await;
    assert!(
        coordinator
            .settle(decided, &mut office, |_| 2_000)
            .is_none()
    );
    assert_eq!(coordinator.reply().as_deref(), Some(ANSWER));
    let requests = http.requests();
    assert_eq!(requests.len(), 1, "one model call");
    let sent = String::from_utf8(requests[0].body.to_vec()).unwrap();
    assert!(sent.contains("summarise what I did today"));
    assert!(sent.contains("K-210"));
}

#[tokio::test]
async fn a_clear_command_still_becomes_do_and_free_text_without_a_model_misses() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    assert!(coordinator.request(question("set Queue to Vendor review", 1_000)));
    let ready = coordinator.due(&mut office, 1_000).unwrap();
    let decided = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decided, &mut office, |_| 1_000).unwrap();
    let shown = coordinator.present(staged, &mut office, |_| 1_000).unwrap();
    let Target::Cells { row, values, .. } = &shown.changes()[0].target else {
        panic!("a cells change");
    };
    assert_eq!(
        (row.as_str(), values[0].value.as_str()),
        ("K-212", "Vendor review")
    );
    coordinator.end(shown, OfferExit::Dismissed);

    assert!(coordinator.request(question("can you help with the invoices", 2_000)));
    let ready = coordinator.due(&mut office, 2_000).unwrap();
    let decided = Coordinator::decide(ready, None).await;
    assert!(
        coordinator
            .settle(decided, &mut office, |_| 2_000)
            .is_none()
    );
    assert_eq!(coordinator.reply(), None, "no model keeps the old miss");
}

#[tokio::test]
async fn the_answer_sees_what_carry_is_its_status_and_the_recent_chat() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    coordinator.situate(Situation {
        model: "test-model-7".into(),
        learning: true,
        vm: "configured, starts on the first task".into(),
        active: true,
        chat: (1..=8).map(|turn| format!("you: turn {turn}")).collect(),
        screen: String::new(),
    });
    let (http, client) = model();
    let matcher = Matcher::Description {
        client: &client,
        model: "test-model",
        identity: &[],
    };
    assert!(coordinator.question("can you do computer use already", SESSION, 1_000));
    let ready = coordinator.due(&mut office, 1_000).unwrap();
    let decided = Coordinator::decide(ready, Some(matcher)).await;
    assert!(
        coordinator
            .settle(decided, &mut office, |_| 1_000)
            .is_none()
    );
    assert_eq!(coordinator.reply().as_deref(), Some(ANSWER));
    let sent = String::from_utf8(http.requests()[0].body.to_vec()).unwrap();
    for needed in [
        "about Carry",
        "After 2 matching examples",
        "Carry, do: …",
        "pauses for Approve before Send, Delete or Pay",
        "Hold right ⌥ to talk",
        "model: test-model-7",
        "learning: on",
        "background VM: configured, starts on the first task",
        "Carry is active",
        "memory rules: 0",
        "you: turn 3",
        "you: turn 8",
    ] {
        assert!(
            sent.contains(needed),
            "{needed} is missing from the context"
        );
    }
    assert!(!sent.contains("you: turn 2"), "only the last 6 chat turns");
}
