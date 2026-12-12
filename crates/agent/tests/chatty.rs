use carry_agent::{
    Matcher, OfferExit, Target,
    live::{Coordinator, Desk, Offered, Situation},
    request::{Focus, Request},
    text::Slot,
};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};

const NUMBERS: &str = "Numbers";
const FINDER: &str = "Finder";
const TABLE: &str = "Kite orders";
const SESSION: &str = "chatty-session-1";

struct Office {
    grid: Vec<Vec<String>>,
    files: Vec<String>,
}

impl Desk for Office {
    type Error = String;

    fn frontmost(&mut self, _: &str) -> bool {
        true
    }

    fn table(&mut self, _: &str, _: &str) -> Result<Vec<Vec<String>>, String> {
        Ok(self.grid.clone())
    }

    fn fields(&mut self, _: &str) -> Result<Vec<Slot>, String> {
        Ok(Vec::new())
    }

    fn folder(&mut self, _: &str, folder: &str) -> Result<Vec<String>, String> {
        match folder {
            "Inbox" => Ok(self.files.clone()),
            "Archive" | "Vendor review" => Ok(Vec::new()),
            other => Err(other.to_owned()),
        }
    }

    fn folders(&mut self, _: &str, _: &str) -> Result<Vec<String>, String> {
        Ok(vec![
            "Inbox".into(),
            "Archive".into(),
            "Vendor review".into(),
        ])
    }
}

fn office() -> Office {
    let rows = [
        ["Order", "Maker", "Category", "Queue"],
        ["K-210", "Paper Finch", "New maker", "Vendor review"],
        ["K-212", "Cloud Wren", "New maker", ""],
        ["K-213", "Iron Gull", "Renewal", ""],
    ];
    Office {
        grid: rows
            .iter()
            .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
            .collect(),
        files: vec!["kite-212.pdf".into(), "kite-213.pdf".into()],
    }
}

fn rows(keys: &[&str]) -> Focus {
    Focus::Table {
        app: NUMBERS.into(),
        table: TABLE.into(),
        columns: ["Order", "Maker", "Category", "Queue"]
            .map(String::from)
            .to_vec(),
        rows: keys.iter().map(|key| (*key).to_owned()).collect(),
        column: Some("Queue".into()),
    }
}

fn files() -> Focus {
    Focus::Files {
        app: FINDER.into(),
        folder: "Inbox".into(),
        names: vec!["kite-212.pdf".into(), "kite-213.pdf".into()],
    }
}

fn said(text: &str, focus: Focus, at_ms: u64) -> Request {
    Request {
        transcript: text.into(),
        focus,
        session_id: SESSION.into(),
        at_ms,
    }
}

fn model(steps: Value) -> (RecordingHttpClient, carry_agent::OpenAI) {
    let text = json!({ "steps": steps }).to_string();
    let http = RecordingHttpClient::new(
        json!({
            "id": "resp_chatty", "model": "test-model", "status": "completed",
            "output": [{"type":"message", "id":"msg_chatty", "role":"assistant", "status":"completed",
                "content":[{"type":"output_text","text":text,"annotations":[]}]}],
            "usage": {"input_tokens": 90, "output_tokens": 30, "total_tokens": 120}
        })
        .to_string(),
    );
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

struct Turned {
    offered: Option<Offered>,
    reply: Option<String>,
    goal: Option<String>,
}

async fn turn(
    coordinator: &mut Coordinator,
    office: &mut Office,
    request: Request,
    model: Option<Matcher<'_>>,
) -> Turned {
    let at = request.at_ms;
    assert!(coordinator.request(request));
    let ready = coordinator.due(office, at).expect("the message is due");
    let decided = Coordinator::decide(ready, model).await;
    let offered = coordinator
        .settle(decided, office, |_| at)
        .and_then(|staged| coordinator.present(staged, office, |_| at));
    Turned {
        offered,
        reply: coordinator.reply(),
        goal: coordinator.operate(),
    }
}

fn cells(offered: &Offered) -> Vec<String> {
    offered
        .changes()
        .iter()
        .flat_map(|change| match &change.target {
            Target::Cells { row, values, .. } => values
                .iter()
                .map(|cell| format!("{row} {} {}", cell.column, cell.value))
                .collect(),
            Target::File { name, to, .. } => vec![format!("{name} → {to}")],
            Target::Text { .. } => Vec::new(),
        })
        .collect()
}

fn dismiss(coordinator: &mut Coordinator, turned: Turned) {
    if let Some(offered) = turned.offered {
        coordinator.end(offered, OfferExit::Dismissed);
    }
}

#[tokio::test]
async fn an_answer_alone_talks_and_offers_nothing() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    let (http, client) = model(json!([
        {"tool": "answer", "text": "K-212 is a new maker, like K-210, which went to Vendor review."}
    ]));
    let turned = turn(
        &mut coordinator,
        &mut office,
        said("tell me about this order", rows(&["K-212"]), 1_000),
        Some(described(&client)),
    )
    .await;
    assert!(turned.offered.is_none());
    assert_eq!(
        turned.reply.as_deref(),
        Some("K-212 is a new maker, like K-210, which went to Vendor review.")
    );
    assert_eq!(turned.goal, None);
    assert_eq!(http.requests().len(), 1, "one model call");
}

#[tokio::test]
async fn an_answer_with_proposed_changes_becomes_one_offer_and_a_reply() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    let (http, client) = model(json!([
        {"tool": "answer", "text": "Same as K-210; press Tab to apply."},
        {"tool": "propose_changes", "changes": [{"target": "Queue", "value": "vendor review"}]}
    ]));
    let turned = turn(
        &mut coordinator,
        &mut office,
        said(
            "this one goes where the last new maker went",
            rows(&["K-212"]),
            1_000,
        ),
        Some(described(&client)),
    )
    .await;
    let offered = turned.offered.as_ref().expect("an offer");
    assert_eq!(cells(offered), ["K-212 Queue Vendor review"]);
    assert_eq!(
        turned.reply.as_deref(),
        Some("Same as K-210; press Tab to apply.")
    );
    assert_eq!(http.requests().len(), 1);
    assert_eq!(office.grid[2][3], "", "nothing is written before Tab");
    dismiss(&mut coordinator, turned);
}

#[tokio::test]
async fn two_changes_in_one_message_are_validated_and_offered_together() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    let (_, client) = model(json!([
        {"tool": "propose_changes", "changes": [
            {"target": "Queue", "value": "Purchasing"},
            {"target": "Category", "value": "Renewal"}
        ]}
    ]));
    let turned = turn(
        &mut coordinator,
        &mut office,
        said(
            "queue it for purchasing and mark it a renewal",
            rows(&["K-212"]),
            1_000,
        ),
        Some(described(&client)),
    )
    .await;
    let offered = turned.offered.as_ref().expect("one offer");
    assert_eq!(
        cells(offered),
        ["K-212 Queue Purchasing", "K-212 Category Renewal"]
    );
    assert_eq!(turned.reply, None);
    dismiss(&mut coordinator, turned);

    let (_, client) = model(json!([
        {"tool": "propose_changes", "changes": [
            {"target": "Queue", "value": "Purchasing"},
            {"target": "Colour", "value": "Blue"}
        ]}
    ]));
    let turned = turn(
        &mut coordinator,
        &mut office,
        said("purchasing, and paint it blue", rows(&["K-212"]), 2_000),
        Some(described(&client)),
    )
    .await;
    let offered = turned.offered.as_ref().expect("the valid change stays");
    assert_eq!(cells(offered), ["K-212 Queue Purchasing"]);
    assert!(
        turned
            .reply
            .as_deref()
            .is_some_and(|reply| reply.contains("Colour")),
        "the invalid one is explained: {:?}",
        turned.reply
    );
    dismiss(&mut coordinator, turned);
}

#[tokio::test]
async fn an_invalid_target_becomes_an_explaining_answer() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    for (at, steps) in [
        json!([
            {"tool": "answer", "text": "Done, I set the colour."},
            {"tool": "propose_changes", "changes": [{"target": "Colour", "value": "Blue"}]}
        ]),
        json!([{"tool": "propose_changes", "changes": [{"target": "Order", "value": "K-999"}]}]),
        json!([{"tool": "move_files", "names": [], "to": "Archive"}]),
    ]
    .into_iter()
    .enumerate()
    {
        let (_, client) = model(steps);
        let turned = turn(
            &mut coordinator,
            &mut office,
            said("paint these blue", rows(&["K-212"]), 1_000 + at as u64),
            Some(described(&client)),
        )
        .await;
        assert!(turned.offered.is_none(), "{at}");
        let reply = turned.reply.expect("Carry explains");
        assert!(!reply.contains("Done"), "a rejected action drops the claim");
        assert!(
            reply.starts_with("I can't") || reply.starts_with("Select"),
            "{reply}"
        );
    }
    assert_eq!(office.grid, self::office().grid);
}

#[tokio::test]
async fn files_move_only_to_an_existing_folder() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    let (_, client) = model(json!([
        {"tool": "move_files", "names": ["kite-213.pdf"], "to": "archive"}
    ]));
    let turned = turn(
        &mut coordinator,
        &mut office,
        said("archive the renewal one", files(), 1_000),
        Some(described(&client)),
    )
    .await;
    assert_eq!(
        cells(turned.offered.as_ref().expect("a move")),
        ["kite-213.pdf → Archive"]
    );
    dismiss(&mut coordinator, turned);

    let (_, client) = model(json!([
        {"tool": "move_files", "names": ["kite-213.pdf"], "to": "Shredder"}
    ]));
    let turned = turn(
        &mut coordinator,
        &mut office,
        said("shred the renewal one", files(), 2_000),
        Some(described(&client)),
    )
    .await;
    assert!(turned.offered.is_none());
    assert!(
        turned
            .reply
            .is_some_and(|reply| reply.contains("no folder"))
    );
}

#[tokio::test]
async fn delegate_is_blocked_for_a_question_or_a_negation() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    for (at, text) in [
        "could you file the kite invoices for me?",
        "don't file the kite invoices",
        "please never rename my scans",
    ]
    .into_iter()
    .enumerate()
    {
        let (_, client) = model(json!([
            {"tool": "delegate", "goal": "File the kite invoices"}
        ]));
        let turned = turn(
            &mut coordinator,
            &mut office,
            said(text, rows(&["K-212"]), 1_000 + at as u64),
            Some(described(&client)),
        )
        .await;
        assert_eq!(turned.goal, None, "{text}");
        assert!(turned.offered.is_none());
        assert!(turned.reply.is_some(), "{text} gets an explanation");
    }

    let (_, client) = model(json!([
        {"tool": "answer", "text": "I'll do that in the background VM."},
        {"tool": "delegate", "goal": "File the kite invoices"}
    ]));
    let turned = turn(
        &mut coordinator,
        &mut office,
        said("file the kite invoices", rows(&["K-212"]), 5_000),
        Some(described(&client)),
    )
    .await;
    assert_eq!(turned.goal.as_deref(), Some("File the kite invoices"));
    assert!(turned.offered.is_none());
}

#[tokio::test]
async fn a_grammar_command_takes_the_fast_path_without_a_model_call() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    let (http, client) = model(json!([{"tool": "answer", "text": "unused"}]));
    let turned = turn(
        &mut coordinator,
        &mut office,
        said(
            "set Queue to Vendor review",
            rows(&["K-212", "K-213"]),
            1_000,
        ),
        Some(described(&client)),
    )
    .await;
    assert_eq!(
        cells(turned.offered.as_ref().expect("an offer")),
        ["K-212 Queue Vendor review", "K-213 Queue Vendor review"]
    );
    assert_eq!(turned.reply, None);
    dismiss(&mut coordinator, turned);
    assert!(!coordinator.request(said("stop", rows(&["K-212"]), 2_000)));
    assert!(http.requests().is_empty(), "no model call");
}

#[tokio::test]
async fn without_a_model_the_grammar_behaves_as_before() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    let turned = turn(
        &mut coordinator,
        &mut office,
        said("set these to Purchasing", rows(&["K-212"]), 1_000),
        None,
    )
    .await;
    assert_eq!(
        cells(turned.offered.as_ref().expect("an offer")),
        ["K-212 Queue Purchasing"]
    );
    dismiss(&mut coordinator, turned);

    let turned = turn(
        &mut coordinator,
        &mut office,
        said(
            "queue it for purchasing and mark it a renewal",
            rows(&["K-212"]),
            2_000,
        ),
        None,
    )
    .await;
    assert!(turned.offered.is_none());
    assert_eq!(turned.reply, None, "free text without a model stays a miss");

    let turned = turn(
        &mut coordinator,
        &mut office,
        said("hello", rows(&["K-212"]), 3_000),
        None,
    )
    .await;
    assert_eq!(turned.reply.as_deref(), Some("Yes, I hear you."));
}

#[tokio::test]
async fn a_follow_up_sees_the_previous_turn() {
    let mut office = office();
    let mut coordinator = Coordinator::new(Vec::new());
    coordinator.situate(Situation {
        model: "test-model".into(),
        learning: true,
        vm: "off".into(),
        screen: String::new(),
        active: true,
        chat: vec![
            "you: put K-212 in Purchasing".into(),
            "carry: Set K-212's Queue to Purchasing".into(),
        ],
    });
    let (http, client) = model(json!([
        {"tool": "propose_changes", "changes": [{"target": "Queue", "value": "Purchasing"}]}
    ]));
    let turned = turn(
        &mut coordinator,
        &mut office,
        said("same for this one", rows(&["K-213"]), 1_000),
        Some(described(&client)),
    )
    .await;
    assert_eq!(
        cells(turned.offered.as_ref().expect("an offer")),
        ["K-213 Queue Purchasing"]
    );
    let sent = String::from_utf8(http.requests()[0].body.to_vec()).unwrap();
    for needed in [
        "same for this one",
        "you: put K-212 in Purchasing",
        "carry: Set K-212's Queue to Purchasing",
        "propose_changes",
        "delegate",
    ] {
        assert!(sent.contains(needed), "{needed} is missing from the call");
    }
    dismiss(&mut coordinator, turned);
}
