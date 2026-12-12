pub mod shared;

use carry_agent::{
    Matcher, OfferExit,
    live::{Coordinator, Desk},
    request::{Focus, Intent, Reads, Request, Said, hear, parse},
    text::Slot,
};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};

const TABLE: &str = "Kiln bookings";
const SESSION: &str = "operate-session-7";

#[derive(Clone)]
struct Studio {
    front: String,
    table: Vec<Vec<String>>,
}

fn studio() -> Studio {
    Studio {
        front: "Numbers".into(),
        table: [
            ["Booking", "Potter", "Kiln"],
            ["K-201", "Ivy Marsh", "Raku"],
            ["K-202", "Tobin Reed", ""],
            ["K-203", "Nell Hart", ""],
        ]
        .iter()
        .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
        .collect(),
    }
}

impl Desk for Studio {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        self.front == app
    }

    fn table(&mut self, _: &str, table: &str) -> Result<Vec<Vec<String>>, String> {
        (table == TABLE)
            .then(|| self.table.clone())
            .ok_or_else(|| "unreadable".to_owned())
    }

    fn fields(&mut self, _: &str) -> Result<Vec<Slot>, String> {
        Ok(vec![Slot {
            label: "Glaze".into(),
            value: "Celadon".into(),
            secure: false,
        }])
    }

    fn folder(&mut self, _: &str, folder: &str) -> Result<Vec<String>, String> {
        Err(folder.to_owned())
    }
}

fn selected() -> Focus {
    Focus::Table {
        app: "Numbers".into(),
        table: TABLE.into(),
        columns: ["Booking", "Potter", "Kiln"].map(String::from).to_vec(),
        rows: vec!["K-202".into(), "K-203".into()],
        column: Some("Kiln".into()),
    }
}

fn request(transcript: &str, at_ms: u64) -> Request {
    Request {
        transcript: transcript.into(),
        focus: selected(),
        session_id: SESSION.into(),
        at_ms,
    }
}

fn completion(answer: Value) -> Value {
    json!({
        "id": "resp_operate", "model": "test-model", "status": "completed",
        "output": [{"type":"message", "id":"msg_operate", "role":"assistant", "status":"completed",
            "content":[{"type":"output_text","text":answer.to_string(),"annotations":[]}]}],
        "usage": {"input_tokens": 40, "output_tokens": 12, "total_tokens": 52}
    })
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

async fn routed(
    coordinator: &mut Coordinator,
    studio: &mut Studio,
    request: Request,
    model: Option<Matcher<'_>>,
) -> bool {
    assert!(coordinator.request(request.clone()));
    let at = request.at_ms;
    let ready = coordinator.due(studio, at).expect("the request is due");
    let decided = Coordinator::decide(ready, model).await;
    let staged = coordinator.settle(decided, studio, |_| at);
    match staged {
        Some(staged) => {
            let offered = coordinator.present(staged, studio, |_| at).unwrap();
            offered.end(OfferExit::Dismissed);
            true
        }
        None => false,
    }
}

fn operate(goal: &str) -> Said {
    Said::Operate { goal: goal.into() }
}

#[test]
fn only_an_explicit_prefix_routes_to_the_operator_without_a_model() {
    assert_eq!(
        parse("do: rename the three scans in Inbox"),
        operate("rename the three scans in Inbox")
    );
    assert_eq!(
        parse("Carry, do fill the form for R-301 from the note."),
        operate("fill the form for R-301 from the note")
    );
    assert_eq!(
        parse("carry do  move the scans to Invoices"),
        operate("move the scans to Invoices")
    );
    assert_eq!(parse("Do: file the receipts"), operate("file the receipts"));
    assert_eq!(
        parse("Mach: benenne die Scans um"),
        operate("benenne die Scans um")
    );
    assert_eq!(
        parse("Carry, mach die Ablage für März"),
        operate("die Ablage für März")
    );
    assert_eq!(
        parse("set these to Raku"),
        Said::Set {
            target: Some("these".into()),
            value: "Raku".into()
        },
        "typed changes keep their grammar"
    );
    for unclear in [
        "do",
        "do:",
        "carry, do",
        "do these to Raku",
        "what do you do",
        "carry, what is this",
        "doing: nothing",
    ] {
        assert_eq!(parse(unclear), Said::Unclear, "{unclear:?}");
    }
    let long = format!("do: {}", "glaze ".repeat(120));
    assert_eq!(parse(&long), Said::Unclear, "a goal is at most 500 chars");
}

const NOT_GOALS: [&str; 24] = [
    "Carry, do you hear me?",
    "Carry, do not archive the March scans",
    "Carry, mach das nicht",
    "do you know what this is?",
    "Carry, do I need to save first?",
    "Carry, do we have invoices from Heron Paper?",
    "Carry, do you want to file these?",
    "Carry, mach du das?",
    "Carry, do the scans go to Invoices?",
    "do: not now",
    "Carry, don't do that",
    "Carry, do not send it",
    "do: don't send the email",
    "Carry, mach das nie wieder",
    "Carry, mach keine Änderungen",
    "do: never mind",
    "do nothing",
    "Carry, mach nichts",
    "Carry, do stop",
    "do: cancel",
    "Carry, do cancel the job",
    "Carry, do abort",
    "Carry, mach stopp",
    "Carry, mach halt",
];

#[test]
fn questions_negations_stops_and_corrections_never_become_operator_goals() {
    for said in NOT_GOALS
        .iter()
        .chain(&["no, do Vendor review instead", "nein, mach das in Invoices"])
    {
        assert!(
            !matches!(parse(said), Said::Operate { .. }),
            "{said:?} must not start a job"
        );
    }
    for question in NOT_GOALS.iter().filter(|said| said.ends_with('?')) {
        assert!(
            matches!(parse(question), Said::Reply { .. } | Said::Unclear),
            "{question:?} is a question"
        );
    }
    assert!(matches!(
        parse("Carry, do you hear me?"),
        Said::Reply { .. }
    ));
}

#[tokio::test]
async fn the_model_cannot_turn_a_question_or_negation_into_a_job() {
    let mut studio = studio();
    let reads = Reads::take(&selected(), &mut studio).unwrap();
    for said in [
        "Carry, do not archive the March scans",
        "can you file these?",
        "please never rename my scans",
    ] {
        let (_, client) = model(json!([{"tool": "delegate", "goal": "Archive the March scans"}]));
        let heard = hear(&request(said, 1), &reads, Some(described(&client)))
            .await
            .0
            .intent;
        assert!(!matches!(heard, Intent::Operate { .. }), "{said:?}");
    }
}

#[tokio::test]
async fn a_prefixed_request_hands_its_goal_to_the_operator_and_offers_nothing() {
    let mut studio = studio();
    let mut coordinator = Coordinator::default();
    let offered = routed(
        &mut coordinator,
        &mut studio,
        request(
            "carry, do book the two open kilns in the studio calendar",
            1_000,
        ),
        None,
    )
    .await;
    assert!(!offered);
    assert_eq!(
        coordinator.operate().as_deref(),
        Some("book the two open kilns in the studio calendar")
    );
    assert_eq!(coordinator.operate(), None, "the goal is handed over once");
    assert_eq!(studio.table, self::studio().table);
}

#[tokio::test]
async fn typed_changes_still_win_and_unclear_stays_quiet() {
    let mut studio = studio();
    let mut coordinator = Coordinator::default();
    assert!(
        routed(
            &mut coordinator,
            &mut studio,
            request("set these to Raku", 1_000),
            None
        )
        .await
    );
    assert_eq!(coordinator.operate(), None);
    assert!(
        !routed(
            &mut coordinator,
            &mut studio,
            request("book the two open kilns", 2_000),
            None
        )
        .await
    );
    assert_eq!(
        coordinator.operate(),
        None,
        "no prefix and no model means unclear"
    );
}

#[tokio::test]
async fn the_model_routes_a_doable_task_to_the_operator_from_names_only() {
    let (http, client) = model(
        json!([{"tool": "delegate", "goal": "Book the two open kilns in the studio calendar"
        }]),
    );
    let mut studio = studio();
    let mut coordinator = Coordinator::default();
    let transcript = "could you put the open ones into the studio calendar";
    let offered = routed(
        &mut coordinator,
        &mut studio,
        request(transcript, 1_000),
        Some(described(&client)),
    )
    .await;
    assert!(!offered);
    assert_eq!(
        coordinator.operate().as_deref(),
        Some("Book the two open kilns in the studio calendar")
    );
    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    let prompt = serde_json::from_slice::<Value>(&requests[0].body)
        .unwrap()
        .to_string();
    for name in [transcript, TABLE, "K-202", "Kiln", "delegate"] {
        assert!(prompt.contains(name), "{name} is something the model needs");
    }
    for value in ["Ivy Marsh", "Tobin Reed", "Raku", "K-201"] {
        assert!(!prompt.contains(value), "{value} must not reach the model");
    }
}

#[tokio::test]
async fn rust_checks_the_operate_answer() {
    let mut studio = studio();
    let reads = Reads::take(&selected(), &mut studio).unwrap();
    let heard = |answer: Value| {
        let reads = reads.clone();
        async move {
            let (_, client) = model(answer);
            hear(&request("anything", 1), &reads, Some(described(&client)))
                .await
                .0
                .intent
        }
    };
    assert_eq!(
        heard(json!([{"tool": "delegate", "goal":"  File the receipts.  "}])).await,
        Intent::Operate {
            goal: "File the receipts".into()
        }
    );
    assert_eq!(
        heard(json!([{"tool": "delegate", "goal":"   "}])).await,
        Intent::Unclear,
        "a blank goal is unclear"
    );
    assert_eq!(
        heard(json!([{"tool": "delegate", "goal":"x".repeat(501)}])).await,
        Intent::Unclear,
        "a goal is at most 500 chars"
    );
    assert!(matches!(
        heard(json!([{"tool":"propose_changes","changes":[{"target":"Kiln","value":"Raku"}]}])).await,
        Intent::Do { changes } if changes.len() == 2
    ));
}

#[tokio::test]
async fn langfuse_sees_an_operate_decision_without_the_goal() {
    let (_, client) = model(
        json!([{"tool": "delegate", "goal": "Book the two open kilns in the studio calendar"
        }]),
    );
    let mut studio = studio();
    let reads = Reads::take(&selected(), &mut studio).unwrap();
    let transcript = "please book the open kilns";
    let (heard, trace) = hear(&request(transcript, 1), &reads, Some(described(&client))).await;
    assert!(matches!(heard.intent, Intent::Operate { .. }));
    assert!(trace.model_called());
    let exported = shared::langfuse_body(&trace).await;
    assert!(exported.contains("operate"));
    for secret in [
        transcript,
        "studio calendar",
        TABLE,
        "Kiln",
        "K-202",
        SESSION,
    ] {
        assert!(!exported.contains(secret), "{secret} reached Langfuse");
    }
}
