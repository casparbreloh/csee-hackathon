use carry::trace::{Choice::*, Langfuse, Outcome::*, Phase::*, Source::*, Trace};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::timeout,
};

const MS: Duration = Duration::from_millis(1);

fn offer(planned: usize) -> Trace {
    Trace::new(Workflow, Offer, planned, MS * 8)
}

#[test]
fn quiet_decisions_have_reproducible_local_json_and_no_feedback() {
    let quiet = || Trace::new(Focus, Wait, 0, Duration::from_micros(1500));
    let mut trace = quiet();
    trace.displayed();
    trace.finish(Dismissed);
    assert_ne!(trace.id(), quiet().id());
    assert_eq!(trace.json(), quiet().json());
    assert!(!trace.model_called());
    assert_eq!(trace.latency_ms(), None);
    let zero = json!({"calls":0,"succeeded":0,"ms":0.0});
    assert_eq!(
        trace.json(),
        json!({
            "source":"focus","decision":"wait","outcome":"quiet","planned":0,"decision_ms":1.5,
            "preflight":zero,"write":zero,"verify":zero,"model":null,"scores":{}
        })
    );
}

#[test]
fn latency_is_only_for_valid_model_decisions_and_unknown_usage_is_distinct_from_zero() {
    let mut error = Trace::new(Workflow, Error, 0, MS * 20);
    error.model(MS * 17, Some(60), None);
    assert!(error.model_called());
    assert_eq!(error.latency_ms(), None);
    assert_eq!(error.json()["scores"], json!({}));
    assert_eq!(error.json()["model"], json!({"input":60}));
    assert_eq!(error.json()["outcome"], "failed");
    let mut valid = Trace::new(Explicit, Ask, 0, MS * 10);
    valid.model(Duration::from_micros(4500), Some(8), Some(0));
    assert_eq!(valid.latency_ms(), Some(4.5));
    assert_eq!(valid.json()["scores"], json!({"latency_ms":4.5}));
    assert_eq!(valid.json()["model"], json!({"input":8,"output":0}));
}

#[test]
fn offline_labels_do_not_manufacture_feedback() {
    let mut trace = Trace::new(Focus, Wait, 0, Duration::ZERO);
    trace.evaluate(true, false);
    let expected = json!({"decision_correct":1,"unwanted_interruption":0});
    assert_eq!(trace.json()["scores"], expected);
    assert_eq!(trace.json()["outcome"], "quiet");
    trace.evaluate(false, None);
    assert_eq!(trace.json()["scores"], json!({"decision_correct":0}));
}

#[test]
fn only_an_explicit_dismissal_of_a_displayed_offer_is_a_rejection() {
    for (shown, action, expected) in [
        (false, Dismissed, json!({})),
        (true, Dismissed, json!({"accepted":0})),
        (true, Expired, json!({})),
        (false, Superseded, json!({})),
    ] {
        let mut trace = offer(1);
        if shown {
            trace.displayed();
        }
        trace.finish(action);
        trace.approved();
        assert_eq!(trace.json()["scores"], expected);
        assert_eq!(
            trace.json()["outcome"],
            json!(if action == Dismissed && !shown {
                Quiet
            } else {
                action
            })
        );
    }
}

fn approved(planned: usize) -> Trace {
    let mut trace = offer(planned);
    trace.displayed();
    trace.approved();
    trace
}

#[test]
fn neither_hidden_nor_retroactively_approved_work_gets_verified() {
    let mut hidden = offer(1);
    hidden.approved();
    let mut late = offer(1);
    late.displayed();
    for mut trace in [hidden, late, approved(0)] {
        trace.record(Preflight, MS, true);
        trace.record(Write, MS, true);
        trace.approved();
        trace.record(Verify, MS, true);
        trace.finish(Verified);
        assert_eq!(trace.json()["scores"], json!({}));
        assert_ne!(trace.json()["outcome"], "verified");
    }
}

#[test]
fn only_ordered_successful_readbacks_of_every_approved_edit_count() {
    for (planned, phases, pass, expected) in [
        (1, &[Preflight, Verify, Write][..], true, 0),
        (2, &[Preflight, Write, Verify], true, 0),
        (1, &[Preflight, Write, Verify], false, 0),
        (1, &[Preflight, Write, Verify, Write], true, 0),
        (
            2,
            &[Preflight, Preflight, Write, Verify, Write, Verify],
            true,
            0,
        ),
        (2, &[Preflight, Write, Write, Verify, Verify], true, 0),
        (2, &[Preflight, Write, Verify, Write, Verify], true, 1),
    ] {
        let mut trace = approved(planned);
        for &phase in phases {
            trace.record(phase, MS, phase != Verify || pass);
        }
        trace.finish(Verified);
        let got = trace.json();
        let reads = phases.iter().filter(|&&p| p == Verify).count();
        let writes = phases.iter().filter(|&&p| p == Write).count();
        assert_eq!(got["outcome"] == "verified", expected == 1);
        assert_eq!(got["scores"]["accepted"], 1);
        assert_eq!(got["scores"]["verified_completion"], expected);
        assert_eq!(got["verify"]["calls"], reads);
        assert_eq!(got["verify"]["succeeded"], if pass { reads } else { 0 });
        assert_eq!(got["write"]["ms"], writes as f64);
        trace.record(Write, MS, true);
        assert_eq!(trace.json()["write"]["calls"], writes + 1);
        assert_eq!(trace.json()["scores"]["verified_completion"], 0);
    }
}

#[test]
fn a_stale_context_is_terminal_and_records_only_the_failed_preflight() {
    let mut trace = approved(1);
    trace.record(Preflight, Duration::from_micros(250), false);
    trace.finish(ContextChanged);
    trace.finish(Verified);
    let got = trace.json();
    assert_eq!(got["outcome"], "context_changed");
    assert_eq!(got["preflight"], json!({"calls":1,"succeeded":0,"ms":0.25}));
    assert_eq!(got["verify"]["calls"], 0);
    let scores = json!({"accepted":1,"verified_completion":0,"context_changed":1});
    assert_eq!(got["scores"], scores);
}

type Connect = fn(&str, &str, &str) -> Result<Langfuse, &'static str>;

async fn receive(listener: &TcpListener) -> (TcpStream, String, Value) {
    let (socket, _) = listener.accept().await.unwrap();
    let mut reader = BufReader::new(socket);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert!(reader.read_line(&mut headers).await.unwrap() > 0);
    }
    let len = headers
        .lines()
        .find_map(|s| s.strip_prefix("content-length: "))
        .unwrap();
    let mut bytes = vec![0; len.parse().unwrap()];
    reader.read_exact(&mut bytes).await.unwrap();
    (
        reader.into_inner(),
        headers,
        serde_json::from_slice(&bytes).unwrap(),
    )
}

async fn respond(mut socket: TcpStream, status: u16, body: &str) {
    let length = body.len();
    let reply = format!(
        "HTTP/1.1 {status} Fixture\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    );
    socket.write_all(reply.as_bytes()).await.unwrap();
}

async fn exchange(
    trace: &Trace,
    connect: Connect,
    replies: &[(u16, &str)],
) -> (Result<(), &'static str>, Vec<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/private-base/", listener.local_addr().unwrap());
    let client = connect(&base, "pk", "sk").unwrap();
    let collect = async move {
        let mut requests = vec![];
        for (status, body) in replies {
            let (socket, headers, payload) = receive(&listener).await;
            requests.push((headers, payload));
            respond(socket, *status, body).await;
        }
        requests
    };
    let join = async { tokio::join!(client.export(trace), collect) };
    timeout(MS * 3000, join).await.unwrap()
}

#[tokio::test]
async fn a_delayed_score_cannot_block_observation_or_reorder_queued_traces() {
    timeout(Duration::from_secs(4), async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let submit = Langfuse::new(&base, "pk", "sk").unwrap().live().unwrap();
        let mut first = offer(1);
        first.displayed();
        first.finish(Dismissed);
        let id = first.id().to_owned();
        submit(first).unwrap();
        let payload =
            |body: &Value| body["resourceSpans"][0]["scopeSpans"][0]["spans"][0]["traceId"].clone();
        let (trace, _, body) = receive(&listener).await;
        assert_eq!(payload(&body), id);
        respond(trace, 200, "{}").await;
        let (score, _, body) = receive(&listener).await;
        assert_eq!(body[0]["traceId"], id);
        let queued = tokio::task::spawn_blocking(move || {
            let mut ids = Vec::new();
            for _ in 0..32 {
                let t = Trace::new(Focus, Wait, 0, MS);
                ids.push(t.id().to_owned());
                submit(t).unwrap();
            }
            assert!(submit(offer(1)).is_err());
            ids
        });
        let ids = timeout(Duration::from_secs(1), queued)
            .await
            .unwrap()
            .unwrap();
        respond(score, 202, "").await;
        for id in ids {
            let (trace, _, body) = receive(&listener).await;
            assert_eq!(payload(&body), id);
            respond(trace, 200, "{}").await;
        }
    })
    .await
    .unwrap()
}

fn attr<'a>(span: &'a Value, name: &str) -> &'a str {
    let attrs = span["attributes"].as_array().unwrap();
    let attr = attrs
        .iter()
        .find(|a| a["key"] == format!("langfuse.{name}"))
        .unwrap();
    attr["value"]["stringValue"].as_str().unwrap()
}

#[tokio::test]
async fn exports_one_agent_with_linked_generation_tools_and_scores() {
    let mut trace = offer(1);
    trace.model(MS * 6, Some(18), Some(3));
    trace.displayed();
    trace.approved();
    for phase in [Preflight, Write, Verify] {
        trace.record(phase, MS, true);
    }
    trace.finish(Verified);
    trace.evaluate(true, None);
    let (result, bodies) = exchange(&trace, Langfuse::new, &[(200, "{}"), (202, "")]).await;
    result.unwrap();
    let [(otlp, body), (scores, batch)] = bodies.as_slice() else {
        panic!()
    };
    assert!(otlp.starts_with("POST /private-base/api/public/otel/v1/traces "));
    assert!(otlp.contains("x-langfuse-ingestion-version: 4\r\n"));
    assert!(scores.starts_with("POST /private-base/api/public/scores "));
    for (headers, data) in &bodies {
        assert!(headers.contains("authorization: Basic cGs6c2s=\r\n"));
        assert!(headers.contains("content-type: application/json\r\n"));
        for private in [
            "private-base",
            "127.0.0.1",
            "cGs6c2s=",
            "langfuse.user.id",
            "http:",
            "https:",
        ] {
            assert!(!data.to_string().contains(private));
        }
    }
    let spans = body.pointer("/resourceSpans/0/scopeSpans/0/spans").unwrap();
    let root = &spans[0];
    assert!(root.get("parentSpanId").is_none());
    assert_eq!(attr(root, "observation.metadata.source"), "workflow");
    let output: Value = serde_json::from_str(attr(root, "observation.output")).unwrap();
    assert_eq!(output, trace.json());
    let tokens = attr(&spans[1], "observation.usage_details");
    assert_eq!(tokens, r#"{"input":18,"output":3}"#);
    assert_eq!(trace.id().len(), 32);
    let mut ids = std::collections::BTreeSet::new();
    let kinds = ["agent", "generation", "tool", "tool", "tool"];
    assert_eq!(spans.as_array().unwrap().len(), kinds.len());
    for (index, kind) in kinds.into_iter().enumerate() {
        let span = &spans[index];
        assert_eq!(span["traceId"], trace.id());
        let id = span["spanId"].as_str().unwrap();
        assert_eq!(id.len(), 16);
        assert!(u64::from_str_radix(id, 16).unwrap() > 0 && ids.insert(id));
        assert_eq!(attr(span, "environment"), "evaluation");
        assert_eq!(attr(span, "observation.type"), kind);
        if index == 0 {
            continue;
        }
        assert_eq!(span["parentSpanId"], root["spanId"]);
        let nanos = |s: &Value, key: &str| s[key].as_str().unwrap().parse::<u64>().unwrap();
        let start = nanos(span, "startTimeUnixNano");
        let end = nanos(span, "endTimeUnixNano");
        assert!(start >= nanos(root, "startTimeUnixNano") && end <= nanos(root, "endTimeUnixNano"));
        assert_eq!(end - start, if index == 1 { 6000000 } else { 1000000 });
    }
    let batch = batch.as_array().unwrap();
    assert_eq!(batch.len(), 5);
    for score in batch {
        let name = score["name"].as_str().unwrap();
        assert_eq!(score["traceId"], trace.id());
        assert_eq!(score["environment"], "evaluation");
        assert_eq!(score["id"], format!("{}-{name}", trace.id()));
        assert_eq!(score["value"], output["scores"][name]);
        assert_eq!(score["dataType"], "NUMERIC");
    }
}

#[tokio::test]
async fn local_wait_exports_one_span_without_a_score_request() {
    let trace = Trace::new(Focus, Wait, 0, Duration::ZERO);
    let ok = r#"{"partialSuccess":{"rejectedSpans":"0"}}"#;
    let (result, requests) = exchange(&trace, Langfuse::project, &[(200, ok)]).await;
    result.unwrap();
    let [(headers, data)] = requests.as_slice() else {
        panic!()
    };
    assert!(headers.contains("authorization: Bearer sk\r\n"));
    assert!(headers.contains("langfuse-project-id: pk\r\n"));
    assert!(!data.to_string().contains("Bearer"));
    let spans = &data["resourceSpans"][0]["scopeSpans"][0]["spans"];
    assert_eq!(spans.as_array().unwrap().len(), 1);
    assert_eq!(attr(&spans[0], "environment"), "desktop");
}

#[tokio::test]
async fn partial_or_malformed_replies_stop_the_batch_without_echoing_content() {
    let mut trace = offer(1);
    trace.evaluate(false, true);
    let partial = r#"{"partialSuccess":{"rejectedSpans":"1","errorMessage":"private"}}"#;
    let oversized = " ".repeat(65_537);
    for replies in [
        &[(200, "{}"), (200, oversized.as_str())][..],
        &[(200, partial)],
        &[(200, r#"{"partialSuccess":{"rejectedSpans":2}}"#)],
        &[(200, r#"{"partialSuccess":"private"}"#)],
        &[(200, "private")],
        &[(200, "null")],
        &[(401, "private")],
        &[(200, "{}"), (207, "private")],
    ] {
        let (result, _) = exchange(&trace, Langfuse::project, replies).await;
        assert_eq!(result, Err("Langfuse rejected telemetry"));
    }
}

#[test]
fn rejects_partial_settings_and_remote_http_before_sending() {
    for base in [
        "http://example.invalid",
        "https://user@example.invalid",
        "https://example.invalid/?q=v",
        "https://example.invalid/#f",
        "file:///tmp/fixture",
    ] {
        assert!(Langfuse::new(base, "pk", "sk").is_err());
    }
    assert!(Langfuse::new("https://example.invalid", "pk", " ").is_err());
    assert!(Langfuse::new("https://example.invalid", "", "sk").is_err());
}

#[test]
fn an_unexecutable_offer_does_not_get_model_latency_or_approval() {
    let mut trace = offer(0);
    trace.model(MS * 3, None, None);
    trace.displayed();
    trace.approved();
    trace.finish(Verified);
    assert_eq!(trace.latency_ms(), None);
    assert_eq!(trace.json()["scores"], json!({}));
    assert_eq!(trace.json()["outcome"], "failed");
}

#[test]
fn a_dismissed_question_is_not_a_rejected_operation() {
    let mut trace = Trace::new(Explicit, Ask, 0, MS);
    trace.displayed();
    trace.finish(Dismissed);
    assert_eq!(trace.json()["outcome"], "dismissed");
    assert_eq!(trace.json()["scores"], json!({}));
}

#[tokio::test]
async fn retry_preserves_ids_and_failed_model_usage_without_latency_credit() {
    let mut trace = Trace::new(Explicit, Error, 0, MS * 7);
    trace.model(MS * 6, None, Some(12));
    trace.evaluate(false, true);
    let replies = [(200, "{}"), (202, "")];
    let (a, first) = exchange(&trace, Langfuse::project, &replies).await;
    let (b, second) = exchange(&trace, Langfuse::project, &replies).await;
    a.unwrap();
    b.unwrap();
    assert_eq!(first[0].1, second[0].1);
    assert_eq!(first[1].1, second[1].1);
    let spans = &first[0].1["resourceSpans"][0]["scopeSpans"][0]["spans"];
    for span in spans.as_array().unwrap() {
        assert_eq!(attr(span, "observation.level"), "ERROR");
    }
    let tokens = attr(&spans[1], "observation.usage_details");
    assert_eq!(tokens, r#"{"output":12}"#);
    let scores = first[1].1.as_array().unwrap();
    assert_eq!(scores.len(), 2);
    assert!(scores.iter().all(|s| s["name"] != "latency_ms"));
}
