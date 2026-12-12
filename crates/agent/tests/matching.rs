pub mod support;

use carry_agent::{DecisionError, ExampleFacts, Facts, MatchContext, Matcher, OpenAI};
use rig_core::providers::openai::OpenAIConfig;
use rig_http::test_utils::RecordingHttpClient;
use serde_json::{Value, json};

fn descriptions(client: &OpenAI) -> Matcher<'_> {
    Matcher::Description {
        client,
        model: "test",
    }
}

fn drink(value: &str) -> Facts {
    Facts::from([("drink".into(), value.into())])
}

fn context(current: Facts, examples: Vec<Facts>) -> MatchContext {
    MatchContext {
        current,
        examples: examples
            .into_iter()
            .map(|facts| ExampleFacts { facts })
            .collect(),
    }
}

fn paraphrase() -> MatchContext {
    context(drink("thé"), vec![drink("coffee"), drink("tea")])
}

#[tokio::test]
async fn only_a_unique_exact_match_selects_locally() {
    let http = RecordingHttpClient::new("");
    let client = OpenAIConfig::new("test").connect(http.clone());
    let tea = || drink("tea");
    let coffee = || drink("coffee");
    let blank_key = || Facts::from([(" ".into(), "tea".into())]);
    let aliased = Facts::from([
        ("café".into(), "tea".into()),
        ("cafe\u{301}".into(), "coffee".into()),
    ]);
    let exact = context(tea(), vec![coffee(), tea()]);
    assert_eq!(Matcher::Identity.select(&exact).await.unwrap(), Some(1));
    for input in [
        context(tea(), vec![]),
        context(Facts::new(), vec![Facts::new()]),
        context(tea(), vec![tea(), coffee(), coffee()]),
        context(drink("café"), vec![drink("café"), drink("cafe\u{301}")]),
        context(aliased.clone(), vec![aliased]),
        context(tea(), vec![tea(), drink("tea\u{200b}")]),
        context(
            drink("oat milk"),
            vec![drink("oat milk"), drink("oat  milk")],
        ),
        context(
            drink("oat milk"),
            vec![drink("oat milk"), drink("oat\tmilk")],
        ),
        context(tea(), vec![tea(), drink(" tea ")]),
        context(tea(), vec![Facts::from([("meal".into(), "tea".into())])]),
        context(tea(), vec![tea(), Facts::new()]),
        context(drink(" "), vec![tea()]),
        context(drink("\u{200b}"), vec![tea()]),
        context(tea(), vec![drink(""), tea()]),
        context(blank_key(), vec![blank_key()]),
    ] {
        assert_eq!(
            descriptions(&client).select(&input).await.unwrap(),
            None,
            "{input:?}"
        );
    }
    assert!(http.requests().is_empty());
}

#[tokio::test]
async fn equivalent_spellings_of_one_value_match_without_a_model() {
    let input = context(drink("cafe\u{301}"), vec![drink("tea"), drink("café")]);
    assert_eq!(Matcher::Identity.select(&input).await.unwrap(), Some(1));
}

#[test]
fn rejects_metadata_alongside_facts() {
    for path in ["", "/examples/0"] {
        let mut input = serde_json::to_value(paraphrase()).unwrap();
        input.pointer_mut(path).unwrap()["action"] = json!("move");
        assert!(serde_json::from_value::<MatchContext>(input).is_err());
    }
}

#[tokio::test]
async fn paraphrases_send_only_facts_once_and_select_by_position() {
    let input = paraphrase();
    for (selection, expected) in [(2, Some(1)), (0, None), (3, None)] {
        let http = RecordingHttpClient::new(
            support::completion(json!({"selection":selection})).to_string(),
        );
        let client = OpenAIConfig::new("test").connect(http.clone());
        assert_eq!(
            descriptions(&client).select(&input).await.unwrap(),
            expected
        );
        let requests = http.requests();
        assert_eq!(requests.len(), 1);
        let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert!(body.get("tools").is_none_or(|tools| tools == &json!([])));
        assert_eq!(
            body["input"][0]["content"][0]["text"],
            serde_json::to_string(&input).unwrap()
        );
        let format = &body["text"]["format"];
        assert_eq!(format["strict"], true);
        assert_eq!(format["schema"]["required"], json!(["selection"]));
        assert_eq!(format["schema"]["additionalProperties"], false);
    }
}

#[tokio::test]
async fn malformed_and_incomplete_selections_are_errors() {
    let mut incomplete = support::completion(json!({"selection":1}));
    incomplete["status"] = json!("incomplete");
    incomplete["incomplete_details"] = json!({"reason":"max_output_tokens"});
    for reply in [
        support::completion(json!({"selection":1,"action":"move"})),
        support::completion(json!({"selection":"1"})),
        support::completion(json!([1])),
        incomplete,
    ] {
        let http = RecordingHttpClient::new(reply.to_string());
        let client = OpenAIConfig::new("test").connect(http.clone());
        let error = descriptions(&client)
            .select(&paraphrase())
            .await
            .unwrap_err();
        if reply["status"] == "incomplete" {
            assert!(matches!(error, DecisionError::Incomplete));
        } else {
            assert!(matches!(error, DecisionError::Json(_)));
        }
        assert_eq!(http.requests().len(), 1);
    }
}

#[test]
fn conflicting_fact_keys_cannot_silently_replace_a_value() {
    for input in [
        r#"{"current":{"drink":"coffee","drink":"tea"},"examples":[{"facts":{"drink":"tea"}}]}"#,
        r#"{"current":{"drink":"tea"},"examples":[{"facts":{"drink":"coffee","drink":"tea"}}]}"#,
    ] {
        assert!(serde_json::from_str::<MatchContext>(input).is_err());
    }
}

#[tokio::test]
async fn an_unseen_code_cannot_be_authorized_by_a_similar_spelling() {
    let input = context(drink("MA"), vec![drink("mA"), drink("A")]);
    assert_eq!(Matcher::Identity.select(&input).await.unwrap(), None);
    let known = context(drink("mW"), vec![drink("MW"), drink("mW")]);
    assert_eq!(Matcher::Identity.select(&known).await.unwrap(), Some(1));
}

#[tokio::test]
async fn repeated_ambiguity_and_competing_synonyms_need_a_clear_answer() {
    let pending = || drink("tea or coffee, still deciding");
    for input in [
        context(pending(), vec![pending()]),
        context(drink("Tea"), vec![drink("Tea"), drink("Thé")]),
    ] {
        let http =
            RecordingHttpClient::new(support::completion(json!({"selection":0})).to_string());
        let client = OpenAIConfig::new("test").connect(http.clone());
        assert_eq!(descriptions(&client).select(&input).await.unwrap(), None);
        assert_eq!(http.requests().len(), 1);
    }
}

#[tokio::test]
async fn a_literal_description_needs_confirmation_of_the_same_example() {
    let input = context(drink("tea"), vec![drink("tea"), drink("coffee")]);
    for (selection, expected) in [(1, Some(0)), (2, None)] {
        let http = RecordingHttpClient::new(
            support::completion(json!({"selection":selection})).to_string(),
        );
        let client = OpenAIConfig::new("test").connect(http.clone());
        assert_eq!(
            descriptions(&client).select(&input).await.unwrap(),
            expected
        );
        assert_eq!(http.requests().len(), 1);
    }
}
