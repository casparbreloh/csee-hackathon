mod support;

use carry_agent::{Context, Decision, DecisionError, decide};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::json;
use support::{context, decision, response};

#[tokio::test]
async fn the_same_match_follows_the_demonstrated_routing_rule() {
    let mut input = context();
    for (destination, other) in [
        ("Vendor review", "Purchasing"),
        ("Purchasing", "Vendor review"),
    ] {
        input.demonstrations[0].result.queue = destination.into();
        input.demonstrations[1].result.queue = other.into();
        let reply = decision(&input, json!({"kind":"offer","source_id":"P-103"})).await;
        assert_eq!(
            serde_json::to_value(&reply).unwrap(),
            json!({
                "kind": "offer",
                "request": {"id": "P-104", "queue": "Intake"},
                "destination": destination,
                "reason": "P-103 · Read request for a new vendor",
                "runs": 1
            })
        );
        let carry_agent::Proposal::Offer(plan) = reply.proposal() else {
            panic!("expected an offer card");
        };
        assert_eq!(plan.action.title(), format!("Move P-104 to {destination}"));
        assert_eq!(plan.runs, 1);
        assert!(plan.alternative.is_none());
    }
}

#[tokio::test]
async fn unsupported_and_missing_examples_cannot_authorize_an_offer() {
    let mut input = context();
    input.destinations = vec!["Purchasing".into()];
    for id in ["P-103", "P-104", "P-999"] {
        assert!(matches!(
            decision(&input, json!({"kind":"offer","source_id":id})).await,
            Decision::Wait
        ));
    }
    input.recent[0].activity = "Finished reading a renewal".into();
    let Decision::Offer(offer) =
        decision(&input, json!({"kind":"offer","source_id":"P-102"})).await
    else {
        panic!("expected an offer")
    };
    assert_eq!(offer.destination(), "Purchasing");
}

#[tokio::test]
async fn malformed_and_incomplete_model_answers_are_errors() {
    for invalid in [
        json!({"kind":"ask","options":["Yes", "No"]}),
        json!({"kind":"offer"}),
        json!({"kind":"offer","source_id":-1}),
        json!({"kind":"offer","source_id":"P-103","id":"P-999","destination":"Approved"}),
    ] {
        let http = RecordingHttpClient::new(response(invalid).to_string());
        let client = OpenAIConfig::new("test").connect(http);
        assert!(matches!(
            decide(&client, "test", &context()).await,
            Err(DecisionError::Json(_))
        ));
    }
    let mut reply = response(json!({"kind":"offer","source_id":"P-103"}));
    reply["status"] = json!("incomplete");
    reply["incomplete_details"] = json!({"reason":"max_output_tokens"});
    let client = OpenAIConfig::new("test").connect(RecordingHttpClient::new(reply.to_string()));
    assert!(matches!(
        decide(&client, "test", &context()).await,
        Err(DecisionError::Incomplete)
    ));
}

#[tokio::test]
async fn ask_and_wait_are_distinct_ui_decisions() {
    let context = context();
    assert!(matches!(
        decision(&context, json!({"kind":"wait"})).await,
        Decision::Wait
    ));
    for (options, expected) in [
        (vec!["👩‍🔧", "✈️", "می‌روم"], vec!["👩‍🔧", "✈️", "می‌روم"]),
        (vec!["mW", "MW"], vec!["mW", "MW"]),
        (
            vec![" A.txt", "a.txt ", " New  file "],
            vec!["A.txt", "a.txt", "New  file"],
        ),
    ] {
        let ask = json!({"kind":"ask","question":" Which label? ","options":options});
        assert_eq!(
            serde_json::to_value(decision(&context, ask).await).unwrap(),
            json!({"kind":"ask","question":"Which label?","options":expected})
        );
    }
}

#[tokio::test]
async fn malformed_questions_do_not_interrupt() {
    let context = context();
    let question = "Is this a new vendor?";
    for (question, options) in [
        ("  ", vec!["Yes", "No"]),
        ("\u{200b}", vec!["Yes", "No"]),
        ("Ready\u{fff9}?", vec!["Yes", "No"]),
        (question, vec!["Yes", "N\u{fffb}o"]),
        (question, vec![]),
        (question, vec!["Yes"]),
        (question, vec!["Yes", " ", "No"]),
        (question, vec!["Yes", "\u{200d}\u{2060}\u{feff}"]),
        (question, vec!["Yes", "Yes"]),
        (question, vec!["Café", "Cafe\u{301}"]),
        (question, vec!["Yes", "Ye\u{200b}s"]),
        (question, vec!["Yes", "\u{2800}"]),
        (question, vec!["Yes", "No", " Yes "]),
        (question, vec!["New vendor", "New \t\u{a0}vendor"]),
        (question, vec!["Yes", "No", "Unsure", "Later"]),
    ] {
        let ask = json!({"kind":"ask","question":question,"options":options});
        let reply = decision(&context, ask).await;
        assert!(
            matches!(reply, Decision::Wait),
            "{question:?} {options:?} → {reply:?}"
        );
    }
}

#[tokio::test]
async fn incomplete_stale_or_already_routed_requests_skip_the_model() {
    let http = RecordingHttpClient::new("");
    let client = OpenAIConfig::new("test").connect(http.clone());
    let mutations: &[fn(&mut Context)] = &[
        |c| c.selected = None,
        |c| c.selected.as_mut().unwrap().queue.clear(),
        |c| {
            c.selected.as_mut().unwrap().queue = " vendor REVIEW ".into();
            c.destinations.remove(0);
        },
        |c| c.demonstrations[0].result.queue = "IntaKe".into(),
        |c| {
            c.selected.as_mut().unwrap().queue = "Cafe\u{301}".into();
            c.demonstrations[0].result.queue = "CAFE\u{301}".into();
        },
        |c| c.recent.clear(),
        |c| c.recent.reverse(),
        |c| c.recent.last_mut().unwrap().item = "P-105".into(),
        |c| c.destinations.clear(),
        |c| c.destinations = vec!["Approved".into()],
        |c| c.demonstrations.clear(),
        |c| c.demonstrations[0].events.clear(),
        |c| c.demonstrations[0].events.reverse(),
        |c| c.demonstrations[0].events[0].item = "P-102".into(),
        |c| c.demonstrations[0].result.queue.clear(),
        |c| c.demonstrations.push(c.demonstrations[0].clone()),
        |c| {
            c.selected.as_mut().unwrap().id = "P-103".into();
            c.recent.last_mut().unwrap().item = "P-103".into();
        },
    ];
    for mutate in mutations {
        let mut input = context();
        mutate(&mut input);
        assert!(
            matches!(
                decide(&client, "test", &input).await.unwrap(),
                Decision::Wait
            ),
            "{input:?}"
        );
    }
    assert!(http.requests().is_empty());
}

#[tokio::test]
async fn model_can_cite_an_example_but_cannot_supply_an_action_target() {
    let http = RecordingHttpClient::new(response(json!({"kind":"wait"})).to_string());
    let client = OpenAIConfig::new("test").connect(http.clone());
    decide(&client, "test", &context()).await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&http.requests()[0].body).unwrap();
    let format = &body["text"]["format"];
    assert_eq!(format["strict"], true);
    let choices = format["schema"]["$defs"]["Choice"]["anyOf"]
        .as_array()
        .unwrap();
    let offer = choices
        .iter()
        .find(|c| c["properties"]["kind"]["const"] == "offer")
        .unwrap();
    for choice in choices {
        assert_eq!(
            choice["required"][0], "kind",
            "the decision must precede branch-specific fields"
        );
    }
    assert_eq!(offer["additionalProperties"], false);
    assert_eq!(offer["properties"]["source_id"], json!({"type":"string"}));
    assert_eq!(offer["properties"].as_object().unwrap().len(), 2);
}
