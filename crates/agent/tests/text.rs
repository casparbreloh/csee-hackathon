use carry_agent::{
    Adapter, Applied, Cell, Change, Field, Outcome, Proposal, Target, execute,
    text::{Form, Slot, Text, TextError},
};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Window {
    slots: Vec<Slot>,
    writes: Vec<String>,
    limit: Option<usize>,
    reads: usize,
    interruption: Option<(usize, String, String)>,
}

#[derive(Clone, Default)]
struct Compose(Rc<RefCell<Window>>);

impl Compose {
    fn with(fields: &[(&str, &str)]) -> Self {
        let compose = Self::default();
        compose.0.borrow_mut().slots = fields
            .iter()
            .map(|(label, value)| Slot {
                label: (*label).into(),
                value: (*value).into(),
                secure: false,
            })
            .collect();
        compose
    }

    fn secure(self, label: &str) -> Self {
        self.0.borrow_mut().slots.push(Slot {
            label: label.into(),
            value: String::new(),
            secure: true,
        });
        self
    }

    fn type_into(&self, label: &str, text: &str) {
        let mut window = self.0.borrow_mut();
        let slot = window.slots.iter_mut().find(|s| s.label == label).unwrap();
        slot.value.push_str(text);
    }

    fn type_on_read(&self, read: usize, label: &str, text: &str) {
        self.0.borrow_mut().interruption = Some((read, label.into(), text.into()));
    }

    fn value(&self, label: &str) -> String {
        let window = self.0.borrow();
        window
            .slots
            .iter()
            .find(|s| s.label == label)
            .unwrap()
            .value
            .clone()
    }

    fn writes(&self) -> Vec<String> {
        self.0.borrow().writes.clone()
    }
}

impl Form for Compose {
    type Error = String;

    fn slots(&mut self) -> Result<Vec<Slot>, String> {
        let pending = {
            let mut window = self.0.borrow_mut();
            window.reads += 1;
            let reads = window.reads;
            window.interruption.take_if(|(read, _, _)| *read == reads)
        };
        if let Some((_, label, text)) = pending {
            self.type_into(&label, &text);
        }
        Ok(self.0.borrow().slots.clone())
    }

    fn write(&mut self, label: &str, value: &str) -> Result<(), String> {
        let mut window = self.0.borrow_mut();
        let kept = window
            .limit
            .map_or(value.to_owned(), |n| value.chars().take(n).collect());
        window.writes.push(label.into());
        let slot = window
            .slots
            .iter_mut()
            .find(|s| s.label == label)
            .ok_or_else(|| format!("{label} vanished"))?;
        slot.value = kept;
        Ok(())
    }
}

fn field(label: &str, value: &str) -> Field {
    Field {
        label: label.into(),
        value: value.into(),
        before: Some(String::new()),
        guessed: false,
    }
}

fn reply(fields: Vec<Field>) -> Change {
    Change {
        app: "Mail".into(),
        summary: "Draft the INV-2041 follow-up".into(),
        target: Target::Text { fields },
    }
}

const BODY: &str = "Hi Dana,\n\nFollowing up on invoice INV-2041 for 1,240.00 EUR, due 3 December.\nCould you confirm when payment is scheduled?\n\nThanks,\nAlex";

fn mail() -> Compose {
    Compose::with(&[
        ("To:", "dana@northwind.example"),
        ("Subject:", ""),
        ("Message", ""),
    ])
}

fn follow_up() -> Change {
    reply(vec![
        field("Subject", "Re: Invoice INV-2041"),
        field("message", BODY),
    ])
}

fn run(compose: &Compose, change: &Change) -> Applied<TextError<String>> {
    let mut text = Text::new(compose.clone());
    execute(&mut [(change, &mut text as &mut dyn Adapter<Error = _>)])
        .pop()
        .unwrap()
}

#[test]
fn several_fields_are_applied_in_order_and_read_back() {
    let compose = mail();

    assert_eq!(
        run(&compose, &follow_up()),
        Applied::Outcome(Outcome::Verified)
    );
    assert_eq!(compose.writes(), ["Subject:", "Message"]);
    assert_eq!(compose.value("Subject:"), "Re: Invoice INV-2041");
    assert_eq!(compose.value("Message"), BODY);
    assert_eq!(compose.value("To:"), "dana@northwind.example");
}

#[test]
fn a_field_edited_after_the_offer_stops_before_writing() {
    let compose = mail();
    compose.type_into("Message", "Hi Dana, quick question");

    assert_eq!(
        run(&compose, &follow_up()),
        Applied::Outcome(Outcome::ContextChanged)
    );
    assert!(compose.writes().is_empty());
    assert_eq!(compose.value("Subject:"), "");
}

#[test]
fn a_field_edited_between_the_check_and_the_write_is_refused() {
    let compose = mail();
    compose.type_on_read(2, "Message", "Hi Dana");

    assert_eq!(
        run(&compose, &follow_up()),
        Applied::Outcome(Outcome::ContextChanged)
    );
    assert!(compose.writes().is_empty());
    assert_eq!(compose.value("Message"), "Hi Dana");
}

#[test]
fn losing_the_offer_during_the_final_field_read_leaves_the_form_untouched() {
    let compose = mail();
    let mut text = Text::new(compose.clone());
    let change = follow_up();
    assert!(text.current(&change).unwrap());
    let applied = text.apply_if(&change, &mut || compose.0.borrow().reads < 2);
    assert_eq!(applied, Ok(false));
    assert!(compose.writes().is_empty());
}

#[test]
fn a_switch_between_field_writes_stops_and_reports_the_partial_change() {
    let compose = mail();
    let mut text = Text::new(compose.clone());
    let applied = text.apply_if(&follow_up(), &mut || compose.writes().is_empty());
    assert_eq!(compose.writes(), ["Subject:"]);
    assert_eq!(applied, Err(TextError::Interrupted));
}

#[test]
fn the_stated_before_value_is_replaced_whole() {
    let compose = Compose::with(&[("Note", "Waiting on Dana")]);
    let mut note = field("Note", "Paid on 5 December");
    note.before = Some("Waiting on Dana".into());

    assert_eq!(
        run(&compose, &reply(vec![note])),
        Applied::Outcome(Outcome::Verified)
    );
    assert_eq!(compose.value("Note"), "Paid on 5 December");
}

#[test]
fn a_field_without_a_stated_before_value_must_be_empty() {
    let compose = Compose::with(&[("Note", "Waiting on Dana")]);
    let mut note = field("Note", "Paid on 5 December");
    note.before = None;

    assert_eq!(
        run(&compose, &reply(vec![note])),
        Applied::Outcome(Outcome::ContextChanged)
    );
    assert!(compose.writes().is_empty());
}

#[test]
fn line_endings_do_not_count_as_a_change() {
    let compose = Compose::with(&[("Note", "Line one\r\nLine two")]);
    let mut note = field("Note", "Line one\nLine two\nLine three");
    note.before = Some("Line one\nLine two".into());

    assert_eq!(
        run(&compose, &reply(vec![note])),
        Applied::Outcome(Outcome::Verified)
    );
}

#[test]
fn a_read_back_mismatch_is_not_verified() {
    let compose = mail();
    compose.0.borrow_mut().limit = Some(40);

    assert_eq!(
        run(&compose, &follow_up()),
        Applied::Outcome(Outcome::Unverified)
    );
}

#[test]
fn labels_that_match_no_field_are_refused() {
    let compose = mail();
    let change = reply(vec![
        field("Subject", "Re: Invoice INV-2041"),
        field("Cc", "ap@northwind.example"),
    ]);

    assert_eq!(
        run(&compose, &change),
        Applied::Failed(TextError::Unmatched("Cc".into()))
    );
    assert!(compose.writes().is_empty());
}

#[test]
fn a_label_shared_by_two_fields_is_refused() {
    let compose = Compose::with(&[("Note", ""), ("Note:", "")]);
    let change = reply(vec![field("Note", "Paid on 5 December")]);

    assert_eq!(
        run(&compose, &change),
        Applied::Failed(TextError::Ambiguous("Note".into()))
    );
    assert!(compose.writes().is_empty());
}

#[test]
fn a_label_listed_twice_is_refused() {
    let compose = mail();
    let change = reply(vec![
        field("Subject", "Re: Invoice INV-2041"),
        field("subject:", "Invoice INV-2041"),
    ]);

    assert_eq!(
        run(&compose, &change),
        Applied::Failed(TextError::Ambiguous("subject:".into()))
    );
    assert!(compose.writes().is_empty());
}

#[test]
fn secure_fields_are_never_written() {
    let compose = mail().secure("Password");
    let change = reply(vec![
        field("Subject", "Re: Invoice INV-2041"),
        field("Password", "hunter2"),
    ]);

    assert_eq!(
        run(&compose, &change),
        Applied::Failed(TextError::Secure("Password".into()))
    );
    assert!(compose.writes().is_empty());
}

#[test]
fn a_change_of_another_kind_is_refused() {
    let compose = mail();
    let change = Change {
        app: "Mail".into(),
        summary: "Set P-104's queue".into(),
        target: Target::Cells {
            table: "Purchase requests".into(),
            row: "P-104".into(),
            values: vec![Cell {
                column: "Queue".into(),
                value: "Vendor review".into(),
                before: None,
                guessed: false,
            }],
        },
    };

    assert_eq!(run(&compose, &change), Applied::Failed(TextError::NotText));
    assert!(compose.writes().is_empty());
}

fn offered(source: &str) -> Vec<Change> {
    let scenario: serde_json::Value = serde_json::from_str(source).unwrap();
    match serde_json::from_value(scenario["expected"].clone()).unwrap() {
        Proposal::Offer(plan) => plan.changes,
        other => panic!("expected an offer, got {other:?}"),
    }
}

#[test]
fn the_textedit_reminder_scenario_fills_the_empty_document() {
    let changes = offered(include_str!("fixtures/textedit-reminder.json"));
    let [change] = changes.as_slice() else {
        panic!("expected one change");
    };
    let compose = Compose::with(&[("Body", "")]);

    assert_eq!(change.app, "TextEdit");
    assert_eq!(run(&compose, change), Applied::Outcome(Outcome::Verified));
    assert!(compose.value("Body").contains("INV-2041"));
}

#[test]
fn the_find_and_replace_scenario_fills_two_fields_and_leaves_the_document() {
    let changes = offered(include_str!("fixtures/textedit-find-replace.json"));
    let [change] = changes.as_slice() else {
        panic!("expected one change");
    };
    let compose = Compose::with(&[("Body", "Invoice INV-2041"), ("Find", ""), ("Replace", "")]);

    assert_eq!(run(&compose, change), Applied::Outcome(Outcome::Verified));
    assert_eq!(compose.writes(), ["Find", "Replace"]);
    assert_eq!(compose.value("Body"), "Invoice INV-2041");
}

pub mod support;

use carry_agent::{OfferExit, Trace, text::fields};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};

#[tokio::test]
async fn a_local_draft_keeps_the_selected_form_and_needs_explicit_approval() {
    let form = Compose::with(&[("Note", ""), ("Reference", "Keep this")]);
    let prepare = || Trace::draft(form.clone(), "Ledger", "Note", "Two\nlines", None);
    let (result, trace) = prepare().await;
    assert!(!trace.model_called());
    let offer = result.unwrap().unwrap();
    assert!(form.writes().is_empty());
    assert_eq!(fields(offer.change())[0].value, "Two\nlines");
    offer.end(OfferExit::Dismissed);
    assert!(form.writes().is_empty());

    let (result, _) = prepare().await;
    let done = result.unwrap().unwrap().accept();
    assert!(done.receipt().verified);
    assert_eq!(form.value("Note"), "Two\nlines");
    assert_eq!(form.value("Reference"), "Keep this");
    assert_eq!(form.writes().len(), 1);
    assert!(prepare().await.0.unwrap().is_none());
}

#[tokio::test]
async fn an_unfamiliar_window_needs_no_history_and_only_the_typed_request_leaves_the_device() {
    let form = Compose::with(&[("Private field", ""), ("Other", "Private content")]);
    let http = RecordingHttpClient::new(
        support::completion(json!({"text":"Ready for pickup."})).to_string(),
    );
    let client = OpenAIConfig::new("test").connect(http.clone());
    let (result, trace) = Trace::draft(
        form.clone(),
        "Private window",
        "Private field",
        "Draft a pickup notice",
        Some((&client, "fictional")),
    )
    .await;
    let offer = result.unwrap().unwrap();
    assert!(trace.latency_ms().is_some());
    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert!(!body.to_string().contains("Private"));
    assert_eq!(
        body["input"][0]["content"][0]["text"],
        r#"{"request":"Draft a pickup notice"}"#
    );
    assert!(body.get("tools").is_none_or(|tools| tools == &json!([])));
    assert!(fields(offer.change())[0].guessed);
    assert_eq!(fields(offer.change())[0].value, "Ready for pickup.");
    assert!(form.writes().is_empty());
    form.type_into("Private field", "New user text");
    assert!(!offer.accept().receipt().verified);
    assert!(form.writes().is_empty());
}

#[tokio::test]
async fn ineligible_draft_targets_never_contact_a_model() {
    let http = RecordingHttpClient::new("");
    let client = OpenAIConfig::new("test").connect(http.clone());
    for form in [
        Compose::with(&[]),
        Compose::default().secure("Note"),
        Compose::with(&[("Note", "Existing text")]),
        Compose::with(&[("Note", ""), ("Note:", "")]),
    ] {
        let (result, trace) = Trace::draft(
            form,
            "Ledger",
            "Note",
            "Greet the user",
            Some((&client, "fixture")),
        )
        .await;
        assert!(result.unwrap().is_none());
        assert!(!trace.model_called());
    }
    assert!(http.requests().is_empty());
}

#[tokio::test]
async fn a_draft_never_expands_its_scope_or_survives_an_edit_during_inference() {
    for reply in [
        json!({"text":null}),
        json!({"text":"\u{200b}"}),
        json!({"text":"A".repeat(4097)}),
        json!({"text":"replace", "field":"Other"}),
        json!(["replace"]),
        json!({"text":"A valid answer"}),
    ] {
        let form = Compose::with(&[("Note", "")]);
        let changed = reply["text"] == "A valid answer";
        if changed {
            form.type_on_read(2, "Note", "User was typing");
        }
        let http = RecordingHttpClient::new(support::completion(reply).to_string());
        let client = OpenAIConfig::new("test").connect(http.clone());
        let (result, trace) = Trace::draft(
            form.clone(),
            "Ledger",
            "Note",
            "Draft a greeting",
            Some((&client, "fixture")),
        )
        .await;
        assert!(trace.model_called());
        assert!(!matches!(result, Ok(Some(_))));
        assert_eq!(trace.superseded(), changed);
        assert_eq!(http.requests().len(), 1);
        assert!(form.writes().is_empty());
    }
}
