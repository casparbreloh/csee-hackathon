use axum::{Json, Router, routing::post};
use carry::{Agent, Change, Cue, Decision, Model, Observation, Surface, memory::Memory};
use serde_json::{Value, json};
use std::io;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Page(Arc<Mutex<Observation>>);

impl Page {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Observation {
            scope: "Hidden site".into(),
            item: "Hidden request".into(),
            revision: "page-1".into(),
            facts: [
                ("Issue".into(), "Please reverse the second debit".into()),
                ("Region".into(), "Hidden region".into()),
            ]
            .into(),
            fields: [
                ("Queue".into(), String::new()),
                ("Internal".into(), "Hidden notes".into()),
            ]
            .into(),
        })))
    }
}

impl Surface for Page {
    fn read(&mut self) -> io::Result<Observation> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn write(&mut self, approved: carry::Approved<'_>) -> io::Result<()> {
        let before = approved.before();
        let change = approved.authorize()?;
        let mut page = self.0.lock().unwrap();
        assert_eq!(&*page, before);
        page.fields
            .insert(change.field.clone(), change.value.clone());
        Ok(())
    }
}

fn reply(body: &str) -> Value {
    json!({"status":"completed","output":[{"type":"reasoning","summary":[]},{"type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":body}]}],"usage":{"input_tokens":38,"output_tokens":16}})
}

async fn serve(body: Value, replace: Option<Page>) -> (Model, Arc<Mutex<Vec<Value>>>) {
    let calls = Arc::new(Mutex::new(vec![]));
    let seen = calls.clone();
    let app = Router::new().route(
        "/v1/responses",
        post(move |Json(input): Json<Value>| async move {
            seen.lock().unwrap().push(input);
            if let Some(page) = replace {
                page.0.lock().unwrap().revision = "page-2".into()
            }
            Json(body)
        }),
    );
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", socket.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    (Model::new(&url, "local-demo", "Issue").unwrap(), calls)
}

fn teach(memory: &mut Memory, item: &str, issue: &str, queue: &str) {
    memory
        .remember(
            "Hidden site",
            item,
            &[
                ("Issue".to_owned(), issue.into()),
                ("Region".to_owned(), "Hidden region".into()),
            ]
            .into(),
            &[Change {
                field: "Queue".into(),
                value: queue.into(),
            }],
        )
        .unwrap()
}

fn prior() -> Memory {
    let mut m = Memory::default();
    teach(
        &mut m,
        "Hidden 1",
        "Card was charged twice",
        "Hidden billing",
    );
    teach(
        &mut m,
        "Hidden 2",
        "Please refund a duplicate charge",
        "Hidden billing",
    );
    m
}

#[tokio::test]
async fn one_local_call_can_select_a_learned_edit_without_seeing_the_rest_of_the_page() {
    let (model, calls) = serve(reply(r#"{"choice":1}"#), None).await;
    let page = Page::new();
    assert!(matches!(
        Agent::new(prior()).consider(page.clone(), Cue::Focus).await,
        Decision::Quiet(_)
    ));
    let mut agent = Agent::new(prior()).with_model(model);
    let Decision::Offer(review) = agent.consider(page.clone(), Cue::Focus).await else {
        panic!()
    };
    assert_eq!(
        review.changes(),
        &[Change {
            field: "Queue".into(),
            value: "Hidden billing".into()
        }]
    );
    assert!(page.0.lock().unwrap().fields["Queue"].is_empty());
    let receipt = review.show().accept();
    assert!(receipt.verified());
    let data = receipt.trace().json();
    assert_eq!(data["model"], json!({"input":38,"output":16}));
    assert!(data["scores"]["latency_ms"].is_number());
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    let body = &calls[0];
    assert_eq!(body["store"], false);
    assert!(!body.to_string().contains("Hidden"));
    let input = body["input"].as_str().unwrap();
    assert!(input.contains("second debit") && input.contains("charged twice"));
}

#[tokio::test]
async fn the_model_selects_a_workflow_but_only_the_current_record_supplies_the_reference() {
    let (model, calls) = serve(reply(r#"{"choice":1}"#), None).await;
    let mut memory = Memory::default();
    for (id, issue) in [
        ("Hidden A", "Charged me twice"),
        ("Hidden B", "Cancel the duplicate debit"),
    ] {
        memory
            .remember(
                "Hidden site",
                id,
                &[
                    ("Region".into(), "Hidden region".into()),
                    ("Issue".into(), issue.into()),
                    ("Invoice".into(), id.into()),
                ]
                .into(),
                &[
                    Change {
                        field: "Queue".into(),
                        value: "Billing".into(),
                    },
                    Change {
                        field: "Reference".into(),
                        value: id.into(),
                    },
                ],
            )
            .unwrap();
    }
    let mut agent = Agent::new(memory).with_model(model);
    let page = Page::new();
    {
        let mut p = page.0.lock().unwrap();
        p.facts.insert("Invoice".into(), "Hidden C".into());
        p.fields.insert("Reference".into(), "".into());
    }
    let Decision::Offer(review) = agent.consider(page.clone(), Cue::Focus).await else {
        panic!()
    };
    assert_eq!(review.changes()[1].value, "Hidden C");
    let trace = review.present(|_, _, _, _| {
        assert_eq!(page.0.lock().unwrap().fields["Reference"], "");
        carry::Key::Tab(2)
    });
    assert_eq!(trace.json()["outcome"], "verified");
    assert_eq!(trace.json()["write"]["calls"], 2);
    assert!(trace.model_called());
    assert_eq!(page.0.lock().unwrap().fields["Reference"], "Hidden C");
    let bodies = calls.lock().unwrap();
    assert_eq!(bodies.len(), 1);
    assert!(!bodies[0].to_string().contains("Hidden"));
}

#[tokio::test]
async fn rejected_model_replies_preserve_usage_without_logging_content_or_scoring_latency() {
    let mut refusal = reply(r#"{"choice":1}"#);
    refusal["output"][1]["content"][0]["type"] = json!("refusal");
    let mut incomplete = reply(r#"{"choice":1}"#);
    incomplete["output"][0]["status"] = json!("in_progress");
    for body in [
        refusal,
        incomplete,
        reply("[1]"),
        reply(r#"{"choice":2}"#),
        reply(r#"{"choice":0,"choice":1}"#),
        reply(r#"{"choice":1,"Hidden":1}"#),
    ] {
        let (model, calls) = serve(body, None).await;
        let mut agent = Agent::new(prior()).with_model(model);
        let Decision::Failed(trace) = agent.consider(Page::new(), Cue::Focus).await else {
            panic!()
        };
        assert_eq!(trace.json()["model"]["input"], 38);
        assert!(trace.json()["scores"]["latency_ms"].is_null());
        assert!(!trace.json().to_string().contains("Hidden"));
        assert_eq!(calls.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn a_late_response_is_discarded_and_a_quiet_response_is_not_retried() {
    for replace in [true, false] {
        let page = Page::new();
        let body = reply(if replace {
            r#"{"choice":1}"#
        } else {
            r#"{"choice":0}"#
        });
        let (model, calls) = serve(body, replace.then(|| page.clone())).await;
        let mut agent = Agent::new(prior()).with_model(model);
        let Decision::Quiet(trace) = agent.consider(page.clone(), Cue::Focus).await else {
            panic!()
        };
        assert_eq!(
            trace.json()["outcome"],
            if replace { "superseded" } else { "quiet" }
        );
        assert!(trace.model_called());
        assert!(trace.json()["scores"]["accepted"].is_null());
        if !replace {
            assert!(
                !agent
                    .consider(page.clone(), Cue::Workflow)
                    .await
                    .into_trace()
                    .model_called()
            );
        }
        assert_eq!(calls.lock().unwrap().len(), 1);
        assert!(page.0.lock().unwrap().fields["Queue"].is_empty());
    }
}

#[test]
fn the_offline_model_cannot_send_examples_to_an_external_service() {
    for endpoint in [
        "https://example.net/v1",
        "http://localhost.example.net",
        "http://127.0.0.1@outside.example.net",
        "http://127.0.0.1/?q=1",
    ] {
        assert!(Model::new(endpoint, "local", "Issue").is_err())
    }
}

#[tokio::test]
async fn two_different_copies_rebind_locally_but_a_constant_never_turns_into_a_rule() {
    for (a, b, allow) in [("A", "B", true), ("A", "A", false)] {
        let mut memory = Memory::default();
        for (id, number) in [("one", a), ("two", b)] {
            memory
                .remember(
                    "Hidden site",
                    id,
                    &[
                        ("Invoice".into(), number.into()),
                        ("Issue".into(), "Paid".into()),
                    ]
                    .into(),
                    &[Change {
                        field: "Queue".into(),
                        value: number.into(),
                    }],
                )
                .unwrap()
        }
        let page = Page::new();
        page.0.lock().unwrap().facts = [
            ("Invoice".into(), "C".into()),
            ("Issue".into(), "Paid".into()),
        ]
        .into();
        let mut agent = Agent::new(memory);
        match agent.consider(page.clone(), Cue::Focus).await {
            Decision::Offer(review) if allow => {
                assert_eq!(review.changes()[0].value, "C");
                assert!(review.show().accept().verified())
            }
            Decision::Quiet(t) if !allow => assert!(!t.model_called()),
            _ => panic!(),
        }
    }
}

#[tokio::test]
async fn exact_conflict_seen_items_missing_authority_and_filled_targets_never_wake_inference() {
    let (model, calls) = serve(reply(r#"{"choice":1}"#), None).await;
    let mut m = prior();
    for (id, description, queue) in [
        ("Hidden 3", "Disputed", "Review"),
        ("Hidden 4", "Disputed", "Archive"),
        ("Hidden 5", "Already known", "Local"),
        ("Hidden 6", "Already known", "Local"),
    ] {
        teach(&mut m, id, description, queue)
    }
    let mut agent = Agent::new(m).with_model(model);
    for (id, word, filled) in [
        ("case1", "Disputed", false),
        ("Hidden 1", "Unfamiliar", false),
        ("case3", "Unfamiliar", true),
        ("case4", "Already known", false),
    ] {
        let page = Page::new();
        {
            let mut p = page.0.lock().unwrap();
            p.item = id.into();
            p.facts.insert("Issue".into(), word.into());
            if filled {
                p.fields.insert("Queue".into(), "Busy".into());
            }
        }
        let decision = agent.consider(page, Cue::Focus).await;
        assert_eq!(
            matches!(decision, Decision::Offer(_)),
            word == "Already known"
        );
        assert!(!decision.into_trace().model_called());
    }
    assert!(calls.lock().unwrap().is_empty())
}

#[tokio::test]
async fn unsupported_corrections_remain_visible_to_the_model_but_cannot_be_applied() {
    let (model, calls) = serve(reply(r#"{"choice":1}"#), None).await;
    let mut m = prior();
    teach(&mut m, "extra", "Reset a locked password", "Access");
    let mut agent = Agent::new(m).with_model(model);
    let page = Page::new();
    page.0
        .lock()
        .unwrap()
        .facts
        .insert("Issue".into(), "Cannot sign in".into());
    let result = agent.consider(page.clone(), Cue::Focus).await;
    assert!(matches!(result, Decision::Quiet(_)));
    assert!(
        calls.lock().unwrap()[0]["input"]
            .as_str()
            .unwrap()
            .contains("locked password")
    );
    assert!(page.0.lock().unwrap().fields["Queue"].is_empty());
}

#[tokio::test]
async fn identical_words_and_paraphrases_reuse_the_same_support_threshold() {
    let (model, calls) = serve(reply(r#"{"choice":1}"#), None).await;
    let page = Page::new();
    page.0
        .lock()
        .unwrap()
        .facts
        .insert("Issue".into(), "Card was charged twice".into());
    let mut agent = Agent::new(prior()).with_model(model);
    let Decision::Offer(offer) = agent.consider(page.clone(), Cue::Focus).await else {
        panic!()
    };
    assert_eq!(offer.runs(), 2);
    assert!(calls.lock().unwrap().is_empty())
}

#[tokio::test]
async fn disputed_evidence_blocks_its_own_choices_without_poisoning_unrelated_work() {
    let (model, calls) = serve(reply(r#"{"choice":1}"#), None).await;
    let mut m = prior();
    teach(&mut m, "A", "Order overdue", "Operations");
    teach(&mut m, "B", "Order overdue", "Support");
    let mut agent = Agent::new(m).with_model(model);
    let Decision::Offer(offer) = agent.consider(Page::new(), Cue::Focus).await else {
        panic!()
    };
    assert_eq!(offer.changes()[0].value, "Hidden billing");
    assert_eq!(calls.lock().unwrap().len(), 1)
}

#[tokio::test]
async fn recent_examples_are_selected_by_observation_order_without_using_item_names() {
    let (model, calls) = serve(reply(r#"{"choice":0}"#), None).await;
    let mut memory = Memory::default();
    for (id, description) in [
        ("Z1", "Earliest"),
        ("Y2", "Second"),
        ("X3", "Third"),
        ("A7", "Latest"),
    ] {
        teach(&mut memory, id, description, "Billing");
    }
    let trace = Agent::new(memory)
        .with_model(model)
        .consider(Page::new(), Cue::Focus)
        .await
        .into_trace();
    assert!(trace.model_called());
    let requests = calls.lock().unwrap();
    let data: Value = serde_json::from_str(requests[0]["input"].as_str().unwrap()).unwrap();
    assert_eq!(
        data["groups"][0]["examples"],
        json!(["Latest", "Third", "Second"])
    );
}

#[tokio::test]
async fn unavailable_suggestions_skip_the_model_and_can_be_reconsidered_when_focus_returns() {
    struct Pane(Page, bool);
    impl Surface for Pane {
        fn read(&mut self) -> io::Result<Observation> {
            self.0.read()
        }

        fn can_present(&self, changes: &[Change]) -> bool {
            self.1 && matches!(changes, [one] if one.field == "Queue")
        }

        fn write(&mut self, _: carry::Approved<'_>) -> io::Result<()> {
            panic!()
        }
    }
    let (model, calls) = serve(reply(r#"{"choice":1}"#), None).await;
    let mut agent = Agent::new(prior()).with_model(model);
    let mut pane = Pane(Page::new(), false);
    let silent = agent.consider(&mut pane, Cue::Focus).await.into_trace();
    assert!(!silent.model_called());
    assert!(calls.lock().unwrap().is_empty());
    pane.1 = true;
    assert!(matches!(
        agent.consider(&mut pane, Cue::Focus).await,
        Decision::Offer(_)
    ));
    assert_eq!(calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn repeated_values_that_equal_the_category_remain_local_only_for_that_category() {
    let mut m = Memory::default();
    for item in ["A", "B"] {
        teach(&mut m, item, "Receipt", "Hidden region");
    }
    let (model, calls) = serve(reply(r#"{"choice":1}"#), None).await;
    let page = Page::new();
    page.0
        .lock()
        .unwrap()
        .facts
        .insert("Issue".into(), "Receipt".into());
    let mut agent = Agent::new(m).with_model(model);
    let Decision::Offer(review) = agent.consider(page.clone(), Cue::Focus).await else {
        panic!("exact category lost")
    };
    assert_eq!(review.changes()[0].value, "Hidden region");
    assert!(!review.show().dismiss().model_called());
    page.0
        .lock()
        .unwrap()
        .facts
        .insert("Region".into(), "Different".into());
    assert!(matches!(
        agent.consider(page, Cue::Focus).await,
        Decision::Quiet(_)
    ));
    assert!(calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn fresh_teachings_make_an_earlier_abstention_eligible_for_local_recall() {
    let (model, calls) = serve(reply(r#"{"choice":0}"#), None).await;
    let mut agent = Agent::new(prior()).with_model(model);
    let query = Page::new();
    assert!(
        agent
            .consider(query.clone(), Cue::Focus)
            .await
            .into_trace()
            .model_called()
    );
    for id in ["A", "B"] {
        let lesson = Page::new();
        lesson.0.lock().unwrap().item = id.into();
        let change = Change {
            field: "Queue".into(),
            value: "Hidden billing".into(),
        };
        let Decision::Offer(review) = agent.consider(lesson, Cue::Fill(vec![change])).await else {
            panic!()
        };
        agent.remember(&review.show().accept()).unwrap();
    }
    let Decision::Offer(review) = agent.consider(query, Cue::Focus).await else {
        panic!("old abstention hid new evidence")
    };
    assert!(!review.show().dismiss().model_called());
    assert_eq!(calls.lock().unwrap().len(), 1);
}
