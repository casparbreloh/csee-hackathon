use carry_agent::{Context, MatchContext};
use serde_json::{Value, json};

#[test]
fn routing_requires_named_records_at_every_level() {
    let purchase = include_str!("fixtures/purchase.json");
    Context::from_reader(purchase.as_bytes()).unwrap();
    for (path, fields) in [
        ("", "demonstrations recent selected destinations"),
        ("/demonstrations/0", "events result"),
        ("/demonstrations/0/events/0", "time_ms app item activity"),
        ("/demonstrations/0/result", "id queue"),
        ("/recent/0", "time_ms app item activity"),
        ("/selected", "id queue"),
    ] {
        let mut input: Value = serde_json::from_str(purchase).unwrap();
        let record = input.pointer_mut(path).unwrap();
        *record = Value::Array(
            fields
                .split_whitespace()
                .map(|name| record[name].take())
                .collect(),
        );
        let result = Context::from_reader(input.to_string().as_bytes());
        assert!(result.is_err(), "accepted positional record at {path:?}");
    }
}

#[test]
fn matching_requires_named_records_and_allows_custom_fact_names() {
    let facts = json!({"Glass type":"frosted"});
    let example = json!({"facts":facts});
    let valid = json!({"current":facts,"examples":[example]});
    let context = MatchContext::from_reader(valid.to_string().as_bytes()).unwrap();
    assert_eq!(context.current["Glass type"], "frosted");
    for input in [
        json!([facts, [example]]),
        json!({"current":facts,"examples":[[facts]]}),
    ] {
        let result = MatchContext::from_reader(input.to_string().as_bytes());
        assert!(result.is_err(), "accepted {input}");
    }
}

#[test]
fn an_absent_or_null_selection_is_valid() {
    for input in [
        r#"{"demonstrations":[],"recent":[],"destinations":[]}"#,
        r#"{"demonstrations":[],"recent":[],"destinations":[],"selected":null}"#,
    ] {
        let context = Context::from_reader(input.as_bytes()).unwrap();
        assert_eq!(context.selected, None);
    }
}

#[test]
fn replay_errors_hide_invalid_fields_and_values() {
    let route = Context::from_reader(br#"{"recent":["private activity"]}"#.as_slice());
    let facts = MatchContext::from_reader(br#"{"private field":1}"#.as_slice());
    assert_eq!(route.unwrap_err(), "Invalid replay JSON");
    assert_eq!(facts.unwrap_err(), "Invalid replay JSON");
}

#[test]
fn replay_rejects_repeated_fields_and_trailing_documents() {
    for input in [
        r#"{"current":{"type":"tea","type":"coffee"},"examples":[]}"#,
        r#"{"current":{},"examples":[]} {}"#,
    ] {
        assert!(MatchContext::from_reader(input.as_bytes()).is_err());
    }
}
