use carry_agent::{
    Action, Context, Decision, Outcome, Plan, Proposal, PurchaseDesk, Request, decide,
};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::json;

struct Desk {
    selected: Request,
    readable: bool,
}

impl PurchaseDesk for Desk {
    type Error = &'static str;

    fn move_if_current(
        &mut self,
        expected: &Request,
        destination: &str,
    ) -> Result<bool, Self::Error> {
        if self.selected != *expected {
            return Ok(false);
        }
        self.selected.queue = destination.into();
        Ok(true)
    }

    fn read_request(&mut self, id: &str) -> Result<Option<Request>, Self::Error> {
        if !self.readable {
            return Err("destination unavailable");
        }
        Ok((id == self.selected.id).then(|| self.selected.clone()))
    }
}

fn context() -> Context {
    serde_json::from_str(include_str!("fixtures/purchase.json")).unwrap()
}

async fn decision(context: &Context, choice: serde_json::Value) -> Decision {
    let response = json!({
        "id": "resp_test", "model": "gpt-5.2", "status": "completed",
        "output": [{"type":"message", "id":"msg_test", "role":"assistant", "status":"completed",
            "content":[{"type":"output_text","text":json!({"decision":choice}).to_string(),"annotations":[]}]}]
    });
    let client = OpenAIConfig::new("test").connect(RecordingHttpClient::new(response.to_string()));
    decide(&client, "gpt-5.2", context).await.unwrap()
}

#[tokio::test]
async fn offer_uses_the_selected_request_and_the_workflow_destination() {
    let input = context();
    let reply = json!({"kind": "offer", "reason": " New vendor, like P-103 ", "destination": "Approved", "id": "P-999"});
    let offer = decision(&input, reply).await;
    assert_eq!(
        serde_json::to_value(&offer).unwrap(),
        json!({
            "kind": "offer",
            "request": {"id": "P-104", "queue": "Intake"},
            "destination": "Vendor review",
            "reason": "New vendor, like P-103",
            "runs": 1
        })
    );
    assert_eq!(
        offer.proposal(),
        Proposal::Offer(Plan {
            action: Action::Route {
                item: "P-104".into(),
                destination: "Vendor review".into(),
            },
            reason: "New vendor, like P-103".into(),
            runs: 1,
            alternative: None,
            changes: vec![],
        })
    );
}

#[tokio::test]
async fn accept_rechecks_the_selection_and_reads_back_the_move() {
    let context = context();
    for (id, queue, readable, expected) in [
        ("P-104", "Intake", true, Outcome::Verified),
        ("P-105", "Intake", true, Outcome::ContextChanged),
        ("P-104", "Approved", true, Outcome::ContextChanged),
        ("P-104", "Vendor review", true, Outcome::ContextChanged),
        ("P-104", "Intake", false, Outcome::Unverified),
    ] {
        let mut desk = Desk {
            selected: Request {
                queue: queue.into(),
                id: id.into(),
            },
            readable,
        };
        let Decision::Offer(offer) =
            decision(&context, json!({"kind":"offer","reason":"New vendor"})).await
        else {
            panic!("expected an offer")
        };
        assert_eq!(offer.accept(&mut desk).unwrap(), expected);
        let expected_queue = if expected == Outcome::ContextChanged {
            queue
        } else {
            "Vendor review"
        };
        assert_eq!(desk.selected.queue, expected_queue);
    }
}

#[tokio::test]
async fn ask_and_wait_are_distinct_ui_decisions() {
    let context = context();
    assert!(matches!(
        decision(&context, json!({"kind":"wait"})).await,
        Decision::Wait
    ));
    let ask = json!({"kind":"ask","question":" Is this a new vendor? ","options":["Yes", " ", "No", "Unsure", "Later"]});
    assert_eq!(
        serde_json::to_value(decision(&context, ask).await).unwrap(),
        json!({"kind":"ask","question":"Is this a new vendor?","options":["Yes", "No", "Unsure"]})
    );
    let bare = json!({"kind":"ask","question":"Is this a new vendor?","options":[]});
    assert_eq!(
        serde_json::to_value(decision(&context, bare).await).unwrap(),
        json!({"kind":"ask","question":"Is this a new vendor?"})
    );
    assert!(matches!(
        decision(
            &context,
            json!({"kind":"ask","question":"  ","options":["Yes"]})
        )
        .await,
        Decision::Wait
    ));
}

#[tokio::test]
async fn incomplete_or_already_routed_requests_skip_the_model() {
    let http = RecordingHttpClient::new("");
    let client = OpenAIConfig::new("test").connect(http.clone());
    let mut routed = context();
    routed.selected.as_mut().unwrap().queue = " vendor REVIEW ".into();
    for input in [
        routed,
        Context {
            selected: None,
            ..context()
        },
        Context {
            demonstration: vec![],
            ..context()
        },
        Context {
            recent: vec![],
            ..context()
        },
    ] {
        assert!(matches!(
            decide(&client, "test", &input).await.unwrap(),
            Decision::Wait
        ));
    }
    assert!(http.requests().is_empty());
}
