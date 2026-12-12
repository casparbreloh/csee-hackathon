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
        json!(["wait"]),
        json!(["ask", "Category?", ["New", "Renewal"]]),
        json!(["offer", "P-103"]),
        json!({"kind":"wait","Private field":"P-103"}),
        json!({"kind":"ask","options":["Yes", "No"]}),
        json!({"kind":"offer"}),
        json!({"kind":"offer","source_id":-1}),
        json!({"kind":"offer","source_id":"P-103","id":"P-999","destination":"Approved"}),
    ] {
        let http = RecordingHttpClient::new(response(invalid).to_string());
        let client = OpenAIConfig::new("test").connect(http);
        let error = decide(&client, "test", &context()).await.unwrap_err();
        assert!(matches!(error, DecisionError::Json(_)));
        assert!(!format!("{error} {error:?}").contains("Private"));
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
async fn only_a_completed_assistant_answer_can_offer_a_route() {
    let mut offer = response(json!({"kind":"offer","source_id":"P-103"}));
    offer["error"] = json!(null);
    offer["incomplete_details"] = json!(null);
    offer["output"][0]["phase"] = json!("final_answer");
    let message = &offer["output"][0];
    let text = &message["content"][0]["text"];
    for (field, invalid) in [
        ("/status", json!(0)),
        ("/status", json!(null)),
        ("/error", json!({"message":"failed"})),
        ("/incomplete_details", json!({"reason":"max_output_tokens"})),
        ("/output/0/status", json!("incomplete")),
        ("/output/0/role", json!("user")),
        ("/output/0/phase", json!("commentary")),
        (
            "/output",
            json!([{"type":"reasoning","status":"incomplete","summary":[]},message]),
        ),
        (
            "/output",
            json!([{"type":"reasoning","status":"in_progress","summary":[]},message]),
        ),
        (
            "/output/0/content",
            json!([{"type":"refusal","refusal":text}]),
        ),
        (
            "/output/0/content",
            json!([{"type":"output_text","text":text},{"type":"refusal","refusal":""}]),
        ),
        (
            "/output",
            json!([{"type":"message","role":"assistant","status":"completed","content":[]},message]),
        ),
    ] {
        let mut reply = offer.clone();
        *reply.pointer_mut(field).unwrap() = invalid;
        let http = RecordingHttpClient::new(reply.to_string());
        let client = OpenAIConfig::new("test").connect(http.clone());
        assert!(
            matches!(
                decide(&client, "test", &context()).await,
                Err(DecisionError::Incomplete)
            ),
            "{field}"
        );
        assert_eq!(http.requests().len(), 1);
    }
    let mut reply = offer;
    reply["output"][0]["content"] = json!([
        {"type":"output_text","text":r#"{"decision":"#},
        {"type":"output_text","text":r#"{"kind":"offer","source_id":"P-103"}}"#}
    ]);
    reply["output"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"type":"reasoning","summary":[]}));
    for status in [None, Some(json!(null)), Some(json!("completed"))] {
        if let Some(value) = status {
            reply["output"][0]["status"] = value;
        }
        let client = OpenAIConfig::new("test").connect(RecordingHttpClient::new(reply.to_string()));
        assert!(matches!(
            decide(&client, "test", &context()).await,
            Ok(Decision::Offer(_))
        ));
    }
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

async fn assert_local_wait(input: &Context) {
    let http = RecordingHttpClient::new(response(json!({"kind":"wait"})).to_string());
    let client = OpenAIConfig::new("test").connect(http.clone());
    assert!(
        matches!(
            decide(&client, "test", input).await.unwrap(),
            Decision::Wait
        ),
        "{input:?}"
    );
    assert!(http.requests().is_empty(), "{input:?}");
}

fn interleaved(mut input: Context) -> Context {
    let mut other = input.recent[0].clone();
    other.item = "P-105".into();
    other.time_ms += 1;
    other.activity = "Read a renewal".into();
    input.recent.insert(1, other);
    input
}

#[tokio::test]
async fn opposing_outcomes_for_the_same_actions_cannot_authorize_either_queue() {
    let mut input = context();
    input.demonstrations[0].events[0].activity = "Café".into();
    input.demonstrations[1].events[0].activity = "Cafe\u{301}".into();
    input.demonstrations[1].events[1].time_ms += 500;
    assert_local_wait(&input).await;

    let mut renewal = context().demonstrations.remove(1);
    renewal.result.id = "P-101".into();
    for event in &mut renewal.events {
        event.item = renewal.result.id.clone();
    }
    input.demonstrations.push(renewal);
    input.recent[0].activity = "Finished reading a renewal".into();
    for id in ["P-103", "P-102"] {
        assert!(matches!(
            decision(&input, json!({"kind":"offer","source_id":id})).await,
            Decision::Wait
        ));
    }
    let cite = json!({"kind":"offer","source_id":"P-101"});
    assert!(matches!(
        decision(&input, cite.clone()).await,
        Decision::Offer(_)
    ));
    input.recent[0].activity = "Café".into();
    assert_local_wait(&input).await;
    assert_local_wait(&interleaved(input.clone())).await;
    input.recent[0].item = "P-105".into();
    assert!(matches!(decision(&input, cite).await, Decision::Offer(_)));
}

#[tokio::test]
async fn a_disputed_blank_category_can_still_be_clarified_but_cannot_be_routed() {
    let mut input = context();
    input.recent[0].activity = "New or renewal? Category blank".into();
    for (mut demo, id) in context().demonstrations.into_iter().zip(["P-101", "P-100"]) {
        demo.events[0].activity = input.recent[0].activity.clone();
        demo.result.id = id.into();
        for event in &mut demo.events {
            event.item = id.into();
        }
        input.demonstrations.push(demo);
    }
    let ask = json!({"kind":"ask","options":["New","Renewal"],"question":"Which category?"});
    let cite = json!({"kind":"offer","source_id":"P-103"});
    let mut unsupported = input.clone();
    unsupported.demonstrations.pop();
    unsupported.demonstrations[2].result.queue = "Unavailable".into();
    for input in [input, unsupported]
        .into_iter()
        .flat_map(|i| [interleaved(i.clone()), i])
    {
        assert!(matches!(
            decision(&input, ask.clone()).await,
            Decision::Ask(_)
        ));
        assert!(matches!(
            decision(&input, cite.clone()).await,
            Decision::Wait
        ));
    }
}

#[tokio::test]
async fn a_literal_history_binds_the_citation_but_does_not_force_an_offer() {
    let mut input = context();
    input.recent[0].activity = input.demonstrations[0].events[0].activity.clone();
    let cite = json!({"kind":"offer","source_id":"P-102"});
    assert!(matches!(
        decision(&input, cite.clone()).await,
        Decision::Wait
    ));
    assert!(matches!(
        decision(&input, json!({"kind":"wait"})).await,
        Decision::Wait
    ));
    let mut mixed = interleaved(input.clone());
    assert!(matches!(
        decision(&mixed, cite.clone()).await,
        Decision::Wait
    ));
    assert!(matches!(
        decision(&mixed, json!({"kind":"offer","source_id":"P-103"})).await,
        Decision::Offer(_)
    ));
    mixed.recent[1].item = "P-104".into();
    assert!(matches!(
        decision(&mixed, cite.clone()).await,
        Decision::Offer(_)
    ));
    input.demonstrations[1].events[0].activity = input.recent[0].activity.clone();
    input.destinations.pop();
    assert_local_wait(&input).await;
    input.demonstrations[1].result.queue = input.destinations[0].clone();
    assert!(matches!(decision(&input, cite).await, Decision::Offer(_)));
}

#[tokio::test]
async fn incomplete_stale_or_already_routed_requests_skip_the_model() {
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
        |c| {
            c.selected.as_mut().unwrap().id = "Café".into();
            c.recent[0].item = "Cafe\u{301}".into();
            c.recent[0].activity = "Withdrawn by the requester".into();
            c.recent[1].item = "Café".into();
        },
        |c| c.recent[0].item = "\u{2800}".into(),
        |c| c.recent[1].activity = " \u{200b}\t".into(),
        |c| c.demonstrations[0].events[0].app = "Ma\u{200b}il".into(),
        |c| c.demonstrations[1].events[0].activity = "\u{200d}\u{fe0f}".into(),
        |c| c.destinations.clear(),
        |c| c.destinations = vec!["Approved".into()],
        |c| c.destinations.push("\u{200b}".into()),
        |c| {
            c.selected.as_mut().unwrap().queue = "Café".into();
            c.destinations.push("Cafe\u{301}".into());
        },
        |c| c.destinations.extend(["Café".into(), "Cafe\u{301}".into()]),
        |c| c.selected.as_mut().unwrap().queue = "\u{fe0f}".into(),
        |c| c.demonstrations[0].result.queue = "\u{200b}".into(),
        |c| {
            c.destinations[0] = "\u{200b}".into();
            c.demonstrations[0].result.queue = c.destinations[0].clone();
        },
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
        assert_local_wait(&input).await;
    }
}

#[tokio::test]
async fn canonical_request_aliases_cannot_supply_independent_evidence() {
    for (selected, second) in [("Café", "P-102"), ("P-104", "Café")] {
        let mut input = context();
        input.selected.as_mut().unwrap().id = selected.into();
        input.recent.last_mut().unwrap().item = selected.into();
        for (demo, id) in input.demonstrations.iter_mut().zip(["Cafe\u{301}", second]) {
            demo.result.id = id.into();
            for event in &mut demo.events {
                event.item = id.into();
            }
        }
        assert_local_wait(&input).await;
    }
}

#[tokio::test]
async fn routing_preserves_raw_names_and_requires_exact_permission() {
    let mut input = context();
    let id = " می‌روم  ✈️ ";
    let queue = "Cafe\u{301}";
    input.selected.as_mut().unwrap().id = id.into();
    input.recent.last_mut().unwrap().item = id.into();
    input.recent[0].activity = "Read\u{200f} request".into();
    input.destinations = vec![queue.into(), "Purchasing".into(), "IntaKe".into()];
    input.demonstrations[0].result.queue = queue.into();
    input.demonstrations[1].result.queue = queue.into();
    let cite = json!({"kind":"offer","source_id":"P-103"});
    let Decision::Offer(offer) = decision(&input, cite.clone()).await else {
        panic!("expected an offer")
    };
    assert_eq!(offer.request().id, id);
    assert_eq!(offer.destination(), queue);
    input.destinations[0] = "Café".into();
    input.demonstrations[1].result.queue = "Purchasing".into();
    let http = RecordingHttpClient::new(response(cite).to_string());
    let client = OpenAIConfig::new("test").connect(http.clone());
    let result = decide(&client, "test", &input).await.unwrap();
    assert_eq!(http.requests().len(), 1);
    assert!(matches!(result, Decision::Wait));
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
