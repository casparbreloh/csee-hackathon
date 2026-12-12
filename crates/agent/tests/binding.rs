pub mod support;

use carry_agent::{Change, Matcher, Routine, Target};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};

fn draft() -> Value {
    json!({
        "examples": [{
            "item":"R1", "facts":{"Event":"Tour"}, "values":{"Guest":"Jules"},
            "changes":[{"app":"Notes","summary":"Private information from Jules",
                "target":{"kind":"text","fields":[{"label":"Name","value":"Jules"},
                    {"label":"Seat","value":"Lobby"}]}}]
        }],
        "current":{
            "item":"R2","session":"today","focused":"draft-2","complete":true,
            "facts":{"Event":"Tour"},"values":{"Guest":"Remy","Seat":""},
            "slots":[{"item":"R2","handle":"draft-2","app":"Notes",
                "target":{"kind":"text","focus":"Name","fields":[
                    {"label":"Name","observed":"","rule":{"current":"Guest"}},
                    {"label":"Seat","observed":" TBD ","replace":" TBD ",
                      "rule":{"fallback":{"fact":"Seat","allowed":["Lobby"]}}}
                ]}}]
        }
    })
}

fn routine(value: Value) -> Routine {
    serde_json::from_value(value).unwrap()
}

async fn preview(input: Value) -> Option<Vec<Change>> {
    let routine = routine(input);
    let result = routine.preview(Matcher::Identity).await;
    let offer = result.unwrap()?;
    assert_eq!(offer.source_id(), "R1");
    Some(offer.changes_at(&routine)?.to_vec())
}

#[tokio::test]
async fn fields_copy_current_evidence_keep_uncertainty_and_hide_content_in_summaries() {
    for name in ["Remy", " Jules ", "Jules"] {
        let mut input = draft();
        input["current"]["values"]["Guest"] = json!(name);
        let changes = preview(input).await.unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].summary, "Fill Name, Seat");
        let Target::Text { fields } = &changes[0].target else {
            panic!()
        };
        assert_eq!(fields[0].value, name);
        assert!(!fields[0].guessed);
        assert_eq!(fields[0].before.as_deref(), Some(""));
        assert_eq!(fields[1].value, "Lobby");
        assert!(fields[1].guessed);
        assert_eq!(fields[1].before.as_deref(), Some(" TBD "));
    }
}

#[tokio::test]
async fn a_new_draft_or_changed_evidence_is_never_silently_substituted() {
    let original = routine(draft());
    let result = original.preview(Matcher::Identity).await;
    let offer = result.unwrap().unwrap();
    for pointer in [
        "/current/item",
        "/current/session",
        "/examples/0/facts/Event",
        "/examples/0/changes/0/target/fields/0/value",
        "/current/values/Guest",
        "/current/facts/Event",
        "/current/slots/0/target/fields/0/observed",
        "/current/slots/0/target/focus",
    ] {
        let mut changed = draft();
        *changed.pointer_mut(pointer).unwrap() = json!("Other");
        assert!(offer.changes_at(&routine(changed)).is_none());
    }
    let mut switched = draft();
    switched["current"]["focused"] = json!("draft-3");
    switched["current"]["slots"][0]["handle"] = json!("draft-3");
    assert!(offer.changes_at(&routine(switched)).is_none());
}

#[tokio::test]
async fn an_unsafe_field_or_a_broken_citation_suppresses_the_whole_draft() {
    for (pointer, value) in [
        (
            "/examples/0/values",
            json!({"Guest":"Jules","Guest ":"Casey"}),
        ),
        (
            "/current/values",
            json!({"Guest":"Remy","Seat":"","Seat\u{200b}":"Garden"}),
        ),
        ("/current/slots/0/target/focus", json!("Seat")),
        ("/examples/0/item", json!("R2")),
        ("/examples/0/values/Guest", json!("Jules ext 123")),
        (
            "/examples/0/changes/0/target/fields/0/label",
            json!("Address"),
        ),
        ("/current/complete", json!(false)),
        ("/current/focused", json!("wrong")),
        ("/current/slots/0/item", json!("R3")),
        ("/current/values", json!({"Seat":""})),
        ("/current/values/Guest", json!("  ")),
        ("/current/values/Guest", json!("\u{200b}")),
        ("/current/values", json!({"Guest":"Remy"})),
        ("/current/values/Seat", json!("Garden")),
        (
            "/current/slots/0/target/fields/0/observed",
            json!("Occupied"),
        ),
        (
            "/current/slots/0/target/fields/1/rule/fallback/allowed",
            json!(["lobby"]),
        ),
    ] {
        let mut input = draft();
        *input.pointer_mut(pointer).unwrap() = value;
        assert!(preview(input).await.is_none(), "{pointer}");
    }
}

#[tokio::test]
async fn a_matching_but_invisible_source_value_cannot_justify_a_copy() {
    let mut input = draft();
    let blank = json!(" \u{200b}\u{2800}\t");
    input["examples"][0]["values"]["Guest"] = blank.clone();
    input["examples"][0]["changes"][0]["target"]["fields"][0]["value"] = blank;
    assert!(preview(input).await.is_none());
}

fn linked() -> Value {
    json!({
        "examples":[{"item":"R1","facts":{"Type":"Glass"},"changes":[
            {"app":"Grid","summary":"Old row","target":{"kind":"cells","row":"R1","table":"Orders","values":[{"column":"Lane","value":"Review"}]}},
            {"app":"Files","summary":"Old document","target":{"kind":"file","name":"R1.pdf","from":"Intake","to":"Review"}}
        ]}],
        "current":{"item":"R2","session":"day","focused":"row","complete":true,"facts":{"Type":"Glass"},"slots":[
            {"item":"R2","handle":"row","app":"Grid","target":{"kind":"cells","table":"Orders","row":"R2",
                "columns":[{"label":"Lane","observed":"New","replace":"New","rule":{"fixed":["Review","Archive"]}}]}},
            {"item":"R2","handle":"document","app":"Files","target":{"kind":"file","name":"R2.pdf","from":"Intake","available":["Review","Archive"]}}
        ]}
    })
}

#[tokio::test]
async fn a_demonstrated_change_updates_both_current_targets_in_order() {
    for destination in ["Review", "Archive"] {
        let mut input = linked();
        input["examples"][0]["changes"][0]["target"]["values"][0]["value"] = json!(destination);
        input["examples"][0]["changes"][1]["target"]["to"] = json!(destination);
        let output = preview(input).await.unwrap();
        assert_eq!(output.len(), 2);
        let Target::Cells { row, values, .. } = &output[0].target else {
            panic!()
        };
        assert_eq!(row, "R2");
        assert_eq!(values[0].before.as_deref(), Some("New"));
        assert_eq!(values[0].value, destination);
        assert!(!values[0].guessed);
        let Target::File { name, to, .. } = &output[1].target else {
            panic!()
        };
        assert_eq!(name, "R2.pdf");
        assert_eq!(to, destination);
    }
}

#[tokio::test]
async fn an_unavailable_or_mismatched_target_never_leaves_a_partial_offer() {
    for (pointer, value) in [
        (
            "/current/slots/1/target/available",
            json!(["Review", "Review\u{200b}"]),
        ),
        ("/current/slots/1/target/available", json!(["review"])),
        (
            "/current/slots/1/target/available",
            json!(["Review", "Review"]),
        ),
        ("/current/slots/1/target/name", json!("../R2.pdf")),
        ("/current/slots/1/target/from", json!("Elsewhere")),
        ("/current/slots/1/handle", json!("row")),
        ("/examples/0/changes/1/target/name", json!("R1.txt")),
        ("/examples/0/changes/0/target/row", json!("R3")),
        ("/current/slots/0/app", json!("Notes")),
        ("/current/slots/0/target/table", json!("Returns")),
        (
            "/current/slots/0/target/columns/0/observed",
            json!("In progress"),
        ),
        ("/current/slots/0/target/columns/0/label", json!("Owner")),
    ] {
        let mut input = linked();
        *input.pointer_mut(pointer).unwrap() = value;
        assert!(preview(input).await.is_none(), "{pointer}");
    }
    let mut input = linked();
    input["current"]["slots"].as_array_mut().unwrap().pop();
    assert!(preview(input).await.is_none());
}

#[test]
fn raw_conflicting_fields_do_not_silently_replace_current_values() {
    let source = draft()
        .to_string()
        .replace(r#""Guest":"Remy""#, r#""Guest":"Someone","Guest":"Remy""#);
    assert!(Routine::from_json(source.as_bytes()).is_err());
}

#[tokio::test]
async fn duplicate_drafts_and_identical_examples_are_ambiguous() {
    let mut input = draft();
    let mut other = input["current"]["slots"][0].clone();
    other["handle"] = json!("other-draft");
    input["current"]["slots"]
        .as_array_mut()
        .unwrap()
        .push(other);
    let change = input["examples"][0]["changes"][0].clone();
    input["examples"][0]["changes"]
        .as_array_mut()
        .unwrap()
        .push(change);
    assert!(preview(input).await.is_none());
}

#[tokio::test]
async fn descriptions_only_receive_matching_facts_and_preserve_the_filtered_source() {
    let mut input = draft();
    input["current"]["facts"]["Event"] = json!("Guided visit");
    input["current"]["facts"]["Code"] = json!("x");
    input["examples"][0]["facts"]["Code"] = json!("x");
    let mut other = input["examples"][0].clone();
    other["item"] = json!("R3");
    other["facts"]["Code"] = json!("X");
    input["examples"].as_array_mut().unwrap().push(other);
    for selection in [1, 0, 2] {
        let http = RecordingHttpClient::new(
            support::completion(json!({"selection":selection})).to_string(),
        );
        let client = OpenAIConfig::new("test").connect(http.clone());
        let routine = routine(input.clone());
        let matcher = Matcher::Description {
            client: &client,
            model: "test",
            identity: &["Code"],
        };
        let result = routine.preview(matcher).await;
        assert_eq!(
            result.unwrap().as_ref().map(|p| p.source_id()),
            (selection == 1).then_some("R1")
        );
        let requests = http.requests();
        assert_eq!(requests.len(), 1);
        let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
        let data: Value =
            serde_json::from_str(body["input"][0]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(
            data,
            json!({"current":{"Event":"Guided visit"},"examples":[{"facts":{"Event":"Tour"}}]})
        );
    }
}

#[tokio::test]
async fn repeated_categories_only_match_when_every_current_effect_agrees() {
    let mut input = linked();
    let mut second = input["examples"][0].clone();
    second["item"] = json!("R3");
    second["changes"][0]["target"]["row"] = json!("R3");
    second["changes"][1]["target"]["name"] = json!("R3.pdf");
    input["examples"].as_array_mut().unwrap().push(second);
    input["examples"].as_array_mut().unwrap().reverse();
    let repeated = routine(input.clone());
    let result = repeated.preview(Matcher::Identity).await;
    let offer = result.unwrap().unwrap();
    assert_eq!(offer.runs(), 2);
    assert_eq!(offer.source_id(), "R1");
    assert_eq!(offer.changes_at(&repeated).unwrap().len(), 2);
    for destination in ["Archive", "Unsupported"] {
        let mut conflict = input.clone();
        conflict["examples"][1]["changes"][1]["target"]["to"] = json!(destination);
        assert!(preview(conflict).await.is_none());
    }
}

#[test]
fn misspelled_uncertainty_never_becomes_a_certain_value() {
    let mut input = draft();
    input["examples"][0]["changes"][0]["target"]["fields"][0]["guess"] = json!(true);
    assert!(serde_json::from_value::<Routine>(input).is_err());
}

#[tokio::test]
async fn completion_folds_line_endings_but_permission_and_output_are_exact() {
    let mut input = draft();
    let field = &mut input["current"]["slots"][0]["target"]["fields"][0];
    field["observed"] = json!("Guest\nname");
    field["replace"] = json!("Guest\r\nname");
    assert!(preview(input.clone()).await.is_none());
    input["current"]["slots"][0]["target"]["fields"][0]["replace"] = json!("Guest\nname");
    for guest in ["Guest\rname", "Guest\r\nname"] {
        input["current"]["values"]["Guest"] = json!(guest);
        assert!(preview(input.clone()).await.is_none());
    }
    let text = "  می‌روم 👩‍🔧 ✈️\r\nBüro 9  ";
    input["current"]["values"]["Guest"] = json!(text);
    let output = preview(input).await.unwrap();
    let Target::Text { fields } = &output[0].target else {
        panic!()
    };
    assert_eq!(fields[0].before.as_deref(), Some("Guest\nname"));
    assert_eq!(fields[0].value, text);
}

#[tokio::test]
async fn control_sequences_cannot_hide_parts_of_an_edit() {
    for unsafe_text in ["A\0B", "A\u{202e}98\u{202c}", "A\u{2066}B", "A\u{200b}B"] {
        let mut input = draft();
        input["current"]["values"]["Guest"] = json!(unsafe_text);
        assert!(preview(input).await.is_none());
        let mut input = draft();
        let field = &mut input["current"]["slots"][0]["target"]["fields"][0];
        field["observed"] = json!(unsafe_text);
        field["replace"] = json!(unsafe_text);
        assert!(preview(input).await.is_none());
    }
    let mut input = linked();
    input["examples"][0]["changes"][1]["target"]["to"] = json!("Intake ");
    input["current"]["slots"][1]["target"]["available"] = json!(["Intake "]);
    assert!(preview(input).await.is_none());
}

#[tokio::test]
async fn label_aliases_are_specific_to_the_target() {
    for alias in ["name:", "NAME:\u{200d}"] {
        let mut input = draft();
        input["examples"][0]["changes"][0]["target"]["fields"][1]["label"] = json!(alias);
        input["current"]["slots"][0]["target"]["fields"][1]["label"] = json!(alias);
        assert!(preview(input).await.is_none());
    }
    for (column, accepted) in [(" LANE ", false), ("Lane:", true)] {
        let mut input = linked();
        input["examples"][0]["changes"][0]["target"]["values"]
            .as_array_mut()
            .unwrap()
            .push(json!({"column":column,"value":"A"}));
        input["current"]["slots"][0]["target"]["columns"]
            .as_array_mut()
            .unwrap()
            .push(json!({"label":column,"observed":"","rule":{"fixed":["A"]}}));
        assert_eq!(preview(input).await.is_some(), accepted);
    }
}

#[tokio::test]
async fn an_explicitly_unchanged_example_cannot_support_a_write() {
    let mut input = linked();
    input["examples"][0]["changes"][0]["target"]["values"][0]["before"] = json!("Review");
    assert!(preview(input).await.is_none());
    let mut input = draft();
    input["examples"][0]["changes"][0]["target"]["fields"][0]["before"] = json!("Jules");
    assert!(preview(input).await.is_none());
}

#[test]
fn routine_evidence_requires_named_fields_even_inside_a_target() {
    for (path, fields) in [
        ("", "examples current"),
        ("/examples/0", "item facts values changes"),
        (
            "/current",
            "item session focused complete facts values slots",
        ),
        ("/current/slots/0", "item handle app target"),
        (
            "/current/slots/0/target/fields/1",
            "label observed replace rule",
        ),
        (
            "/current/slots/0/target/fields/1/rule/fallback",
            "fact allowed",
        ),
        ("/examples/0/changes/0", "app summary target"),
        ("/examples/0/changes/0/target/fields/0", "label value"),
    ] {
        let mut input = draft();
        let object = input.pointer_mut(path).unwrap();
        *object = Value::Array(
            fields
                .split_whitespace()
                .map(|name| object[name].take())
                .collect(),
        );
        assert!(
            serde_json::from_value::<Routine>(input).is_err(),
            "{path:?}"
        );
    }
    let mut input = linked();
    input["examples"][0]["changes"][0]["target"]["values"][0] = json!(["Lane", "Review"]);
    assert!(serde_json::from_value::<Routine>(input).is_err());
}

fn competing_groups(kind: &str) -> Value {
    let mut input = linked();
    input["current"]["facts"] = json!({"Code":"b","Type":kind});
    input["examples"][0]["facts"]["Code"] = json!("B");
    let mut blocked = input["examples"][0].clone();
    blocked["item"] = json!("R3");
    blocked["facts"] = json!({"Code":"b","Type":"Clay"});
    blocked["changes"][0]["target"]["row"] = json!("R3");
    blocked["changes"][0]["target"]["values"][0]["guessed"] = json!(true);
    blocked["changes"][1]["target"]["name"] = json!("R3.pdf");
    input["examples"].as_array_mut().unwrap().push(blocked);
    input
}

async fn describe_groups(
    input: Value,
    identity: &[&str],
    selection: u32,
) -> (Option<String>, RecordingHttpClient) {
    let http =
        RecordingHttpClient::new(support::completion(json!({"selection":selection})).to_string());
    let client = OpenAIConfig::new("test").connect(http.clone());
    let routine = routine(input);
    let matcher = Matcher::Description {
        client: &client,
        model: "test",
        identity,
    };
    let result = routine.preview(matcher).await;
    (result.unwrap().map(|p| p.source_id().to_owned()), http)
}

#[tokio::test]
async fn a_blocked_identity_group_cannot_borrow_availability_from_another_code() {
    let (source, http) = describe_groups(competing_groups("Argile"), &["Code"], 1).await;
    assert_eq!(source, None);
    assert!(http.requests().is_empty());
}

#[tokio::test]
async fn a_blocked_literal_group_precludes_a_request_even_with_a_viable_alternative() {
    let (source, http) = describe_groups(competing_groups("Clay"), &[], 1).await;
    assert_eq!(source, None);
    assert!(http.requests().is_empty());
}

#[tokio::test]
async fn a_viable_group_still_competes_with_blocked_descriptions() {
    for kind in ["Verre", "Glass"] {
        let mut input = competing_groups(kind);
        let mut viable = input["examples"][0].clone();
        viable["item"] = json!("R4");
        viable["facts"]["Code"] = json!("b");
        viable["changes"][0]["target"]["row"] = json!("R4");
        viable["changes"][1]["target"]["name"] = json!("R4.pdf");
        input["examples"].as_array_mut().unwrap().push(viable);
        for selection in [1, 2] {
            let (source, http) = describe_groups(input.clone(), &["Code"], selection).await;
            let requests = http.requests();
            assert_eq!(requests.len(), 1);
            assert_eq!(source.as_deref(), (selection == 2).then_some("R4"));
            let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
            assert!(body.get("tools").is_none_or(|tools| tools == &json!([])));
            let data: Value =
                serde_json::from_str(body["input"][0]["content"][0]["text"].as_str().unwrap())
                    .unwrap();
            assert_eq!(
                data,
                json!({"current":{"Type":kind},"examples":[{"facts":{"Type":"Clay"}},{"facts":{"Type":"Glass"}}]})
            );
        }
    }
}

#[test]
fn demonstrations_and_current_slots_require_named_targets() {
    let source = include_str!("fixtures/routine-preview.json");
    let mut accepted = Vec::new();
    for (path, fields) in [
        ("/examples/0/changes/0/target", "kind table row values"),
        ("/examples/0/changes/1/target", "kind fields"),
        ("/examples/0/changes/2/target", "kind name from to"),
        ("/current/slots/0/target", "kind table row columns"),
        ("/current/slots/1/target", "kind focus fields"),
        ("/current/slots/2/target", "kind name from available"),
    ] {
        let mut input: Value = serde_json::from_str(source).unwrap();
        let target = input.pointer_mut(path).unwrap();
        *target = Value::Array(
            fields
                .split_whitespace()
                .map(|name| target[name].take())
                .collect(),
        );
        if Routine::from_json(&serde_json::to_vec(&input).unwrap()).is_ok() {
            accepted.push(path);
        }
    }
    assert!(accepted.is_empty(), "{accepted:?}");
    let duplicate = source.replace(r#""from":"Intake""#, r#""from":"Other","from":"Intake""#);
    assert!(Routine::from_json(duplicate.as_bytes()).is_err());
}

#[tokio::test]
async fn canonical_categories_share_support_without_hiding_conflicts() {
    let mut input = draft();
    input["current"]["facts"]["Event"] = json!("Café");
    input["examples"][0]["facts"]["Event"] = json!("Café");
    let mut other = input["examples"][0].clone();
    other["item"] = json!("R3");
    other["facts"]["Event"] = json!("Cafe\u{301}");
    input["examples"].as_array_mut().unwrap().push(other);
    for _ in 0..2 {
        let same = routine(input.clone());
        let decision = same.preview(Matcher::Identity).await;
        let preview = decision.unwrap().expect("Both examples agree");
        assert_eq!((preview.source_id(), preview.runs()), ("R1", 2));
        input["examples"].as_array_mut().unwrap().reverse();
    }
    input["current"]["slots"][0]["target"]["fields"][1]["rule"]["fallback"]["allowed"] =
        json!(["Lobby", "Garden"]);
    input["examples"][1]["changes"][0]["target"]["fields"][1]["value"] = json!("Garden");
    assert!(preview(input).await.is_none());
}

#[test]
fn each_demonstration_and_each_supported_edit_has_content() {
    for (mut input, path) in [
        (linked(), "/examples/0/changes"),
        (linked(), "/current/slots/0/target/columns"),
        (draft(), "/current/slots/0/target/fields"),
    ] {
        *input.pointer_mut(path).unwrap() = json!([]);
        assert!(
            Routine::from_json(&serde_json::to_vec(&input).unwrap()).is_err(),
            "{path}"
        );
    }
}

#[tokio::test]
async fn formatting_controls_cannot_hide_a_local_key_in_a_description() {
    for mark in ['\u{fff9}', '\u{fffa}', '\u{fffb}'] {
        let mut input = draft();
        for pointer in ["/current/facts", "/examples/0/facts"] {
            let facts = input.pointer_mut(pointer).unwrap();
            facts["Code"] = json!("local");
            facts[format!("Code{mark}")] = json!("private");
        }
        let (source, http) = describe_groups(input, &["Code"], 1).await;
        assert!(http.requests().is_empty());
        assert_eq!(source, None);
    }
}

#[tokio::test]
async fn invisible_annotations_cannot_create_support_or_justify_a_guess() {
    let mut input = draft();
    input["current"]["values"]["Seat\u{fff9}"] = json!("Garden");
    assert!(preview(input).await.is_none());
    let mut input = draft();
    input["examples"][0]["values"]["Guest"] = json!("\u{fffa}");
    input["examples"][0]["changes"][0]["target"]["fields"][0]["value"] = json!("\u{fffa}");
    assert!(preview(input).await.is_none());
    let mut input = draft();
    let mut duplicate = input["examples"][0].clone();
    duplicate["item"] = json!("R1\u{fffb}");
    input["examples"].as_array_mut().unwrap().push(duplicate);
    assert!(preview(input).await.is_none());
}

#[tokio::test]
async fn canonical_equivalence_does_not_count_as_work_or_as_a_demonstration() {
    let mut input = draft();
    input["examples"][0]["values"]["Guest"] = json!("Café");
    let edit = &mut input["examples"][0]["changes"][0]["target"]["fields"][0];
    edit["value"] = json!("Café");
    edit["before"] = json!("Cafe\u{301}");
    assert!(preview(input).await.is_none());
    let mut input = draft();
    input["current"]["values"]["Guest"] = json!("Café\r\nHall");
    let field = &mut input["current"]["slots"][0]["target"]["fields"][0];
    field["observed"] = json!("Cafe\u{301}\nHall");
    field["replace"] = field["observed"].clone();
    assert!(preview(input).await.is_none());
    let mut input = linked();
    input["examples"][0]["changes"][0]["target"]["values"][0]["value"] = json!("Café");
    let column = &mut input["current"]["slots"][0]["target"]["columns"][0];
    column["rule"]["fixed"] = json!(["Café"]);
    column["observed"] = json!("Cafe\u{301}");
    column["replace"] = column["observed"].clone();
    assert!(preview(input).await.is_none());
}

#[tokio::test]
async fn control_bearing_identifiers_are_unusable_even_without_a_duplicate() {
    let mut input = draft();
    input["current"]["values"] = json!({"Guest":"Remy", "Seat\u{fff9}":""});
    input["current"]["slots"][0]["target"]["fields"][1]["rule"]["fallback"]["fact"] =
        json!("Seat\u{fff9}");
    assert!(preview(input).await.is_none());
    let mut input = draft();
    input["current"]["focused"] = json!("draft\u{fffb}");
    input["current"]["slots"][0]["handle"] = json!("draft\u{fffb}");
    assert!(preview(input).await.is_none());
}

#[tokio::test]
async fn normalization_never_expands_permission_or_rewrites_an_edit() {
    let mut input = draft();
    input["current"]["values"]["Guest"] = json!("The\u{301}");
    let target = &mut input["current"]["slots"][0]["target"]["fields"][0];
    target["observed"] = json!("Cafe\u{301}");
    target["replace"] = json!("Café");
    assert!(preview(input.clone()).await.is_none());
    input["current"]["slots"][0]["target"]["fields"][0]["replace"] = json!("Cafe\u{301}");
    let edits = preview(input).await.unwrap();
    let Target::Text { fields } = &edits[0].target else {
        panic!()
    };
    assert_eq!(fields[0].before.as_deref(), Some("Cafe\u{301}"));
    assert_eq!(fields[0].value, "The\u{301}");
}

#[tokio::test]
async fn an_unrelated_example_still_constrains_identity_and_freshness() {
    let mut input = competing_groups("Glass");
    input["current"]["facts"]["Code"] = json!("B");
    let original = routine(input.clone());
    let offer = original.preview(Matcher::Identity).await.unwrap().unwrap();
    assert_eq!((offer.source_id(), offer.runs()), ("R1", 1));
    assert_eq!(offer.changes_at(&original).unwrap().len(), 2);
    input["examples"][1]["changes"][1]["target"]["to"] = json!("Archive");
    assert!(offer.changes_at(&routine(input.clone())).is_none());
    for facts in [
        json!({"Code":"b","Type":"Clay\u{200b}"}),
        json!({"Code":"b","Other":"Clay"}),
    ] {
        input["examples"][1]["facts"] = facts;
        assert!(preview(input.clone()).await.is_none());
    }
}

#[tokio::test]
async fn identical_facts_need_distinct_visible_names() {
    for facts in [
        json!({}),
        json!({"É":"A","E\u{301}":"B"}),
        json!({"Type\u{200b}":"Glass"}),
    ] {
        let mut input = linked();
        input["current"]["facts"] = facts.clone();
        input["examples"][0]["facts"] = facts;
        assert!(preview(input).await.is_none());
    }
}
