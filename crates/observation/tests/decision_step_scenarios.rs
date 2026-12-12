use std::{future::pending, sync::OnceLock};

use carry_observation::{
    app_profiles::SignalValue,
    decision_step::{
        DecisionOutcome, DecisionProvider, DecisionRecord, DecisionRequest, DecisionStep, Evidence,
        HoldReason, ProviderReply, ProviderUnavailable,
    },
};

const CONFIG: &str = r#"{
    "branches": ["vendor_review", "internal_review"],
    "required_signals": ["request_subject", "selected_row"],
    "timeout_ms": 1000
}"#;
const SELECT: &str =
    r#"{"kind":"select","branch":"vendor_review","evidence_ids":["session:1","session:2"]}"#;
const TRACE: &str = include_str!("fixtures/decision/ambiguous.ndjson");

#[tokio::test]
async fn an_ambiguous_request_takes_the_same_branch_when_replayed_offline() {
    let replay = DecisionReplay::at_decision();
    let provider = ScriptedProvider::new(SELECT);

    let original = replay.evaluate(Some(&provider)).await;
    let recording = provider.recording();
    let replayed = replay.replay(&recording);

    replay.should_select_vendor_review(original);
    replay.should_select_vendor_review(replayed);
}

#[tokio::test]
async fn a_recorded_branch_cannot_be_applied_to_changed_evidence_with_the_same_ids() {
    let mut replay = DecisionReplay::at_decision();
    let provider = ScriptedProvider::new(SELECT);
    replay.should_select_vendor_review(replay.evaluate(Some(&provider)).await);
    let recording = provider.recording();

    replay.evidence[1].value = Some(SignalValue::Text(
        "P-207 | Acme renewal | paid internally".into(),
    ));

    assert_eq!(
        replay.replay(&recording),
        DecisionOutcome::Hold(HoldReason::Unavailable)
    );
}

#[tokio::test]
async fn recorded_responses_are_validated_again() {
    let replay = DecisionReplay::at_decision();
    let provider = ScriptedProvider::new(
        r#"{"kind":"select","branch":"vendor_review","evidence_ids":["session:3"]}"#,
    );
    replay
        .should_hold(Some(&provider), HoldReason::InvalidResponse)
        .await;

    assert_eq!(
        replay.replay(&provider.recording()),
        DecisionOutcome::Hold(HoldReason::InvalidResponse)
    );
}

#[tokio::test]
async fn both_live_and_recorded_selections_require_named_fields() {
    let replay = DecisionReplay::at_decision();
    for reply in [
        r#"["select","vendor_review",["session:1"]]"#,
        r#"{"kind":0,"branch":"vendor_review","evidence_ids":["session:1"]}"#,
    ] {
        let provider = ScriptedProvider::new(reply);
        let live = replay.evaluate(Some(&provider)).await;
        let recorded = replay.replay(&provider.recording());
        assert_eq!(
            [live, recorded],
            [
                DecisionOutcome::Hold(HoldReason::InvalidResponse),
                DecisionOutcome::Hold(HoldReason::InvalidResponse)
            ]
        );
    }
}

#[tokio::test]
async fn omitted_provider_disables_the_step() {
    DecisionReplay::at_decision()
        .should_hold(None, HoldReason::Disabled)
        .await;
}

#[tokio::test]
async fn missing_or_blank_required_signals_do_not_call_the_provider() {
    let mut replay = DecisionReplay::at_decision();
    let provider = ScriptedProvider::new(SELECT);
    replay.evidence.pop();

    replay
        .should_hold(Some(&provider), HoldReason::MissingEvidence)
        .await;
    provider.should_not_be_called();

    let mut replay = DecisionReplay::at_decision();
    for value in [None, Some(SignalValue::Text(" ".into()))] {
        replay.evidence[1].value = value;
        replay
            .should_hold(Some(&provider), HoldReason::MissingEvidence)
            .await;
        provider.should_not_be_called();
    }
}

#[tokio::test]
async fn oversized_evidence_does_not_call_the_provider() {
    let mut replay = DecisionReplay::at_decision();
    let provider = ScriptedProvider::new(SELECT);
    replay.evidence[1].value = Some(SignalValue::Text("é".repeat(513)));

    replay
        .should_hold(Some(&provider), HoldReason::InvalidEvidence)
        .await;
    provider.should_not_be_called();
}

#[tokio::test]
async fn two_required_signals_from_one_observation_can_be_cited_together() {
    let mut replay = DecisionReplay::at_decision();
    replay.evidence[1].id = "session:1".into();
    replay.evidence[1].value = Some(SignalValue::Boolean(false));
    let provider = ScriptedProvider::new(
        r#"{"kind":"select","branch":"vendor_review","evidence_ids":["session:1"]}"#,
    );

    let outcome = replay.evaluate(Some(&provider)).await;

    assert_eq!(
        outcome,
        DecisionOutcome::Selected {
            branch: "vendor_review".into(),
            evidence_ids: vec!["session:1".into()]
        }
    );
    assert_eq!(provider.request.get().unwrap().evidence(), replay.evidence);
}

#[tokio::test]
async fn only_declared_signal_values_are_sent_to_the_provider() {
    let mut replay = DecisionReplay::at_decision();
    let provider = ScriptedProvider::new(SELECT);
    replay.evidence.push(Evidence {
        id: "session:0".into(),
        signal: "unrelated_note".into(),
        value: Some(SignalValue::Text("private fixture note".into())),
    });

    replay.should_select_vendor_review(replay.evaluate(Some(&provider)).await);

    let request = provider.request.get().unwrap();
    assert_eq!(request.branches(), ["vendor_review", "internal_review"]);
    assert_eq!(request.evidence(), &replay.evidence[..2]);
}

#[tokio::test]
async fn invalid_responses_never_select_a_branch() {
    let replay = DecisionReplay::at_decision();
    for response in [
        "not JSON",
        r#"{"kind":"select","branch":"archive","evidence_ids":["session:1"]}"#,
        r#"{"kind":"select","branch":"vendor_review","evidence_ids":["session:3"]}"#,
        r#"{"kind":"select","branch":"vendor_review","evidence_ids":[]}"#,
        r#"{"kind":"select","branch":"vendor_review","evidence_ids":["session:1"],"action":"move_file"}"#,
        r#"{"kind":"abstain","evidence_ids":["session:3"]}"#,
    ] {
        replay
            .should_hold(
                Some(&ScriptedProvider::new(response)),
                HoldReason::InvalidResponse,
            )
            .await;
    }
}

#[tokio::test]
async fn a_valid_abstention_holds() {
    let provider = ScriptedProvider::new(r#"{"kind":"abstain","evidence_ids":["session:1"]}"#);

    DecisionReplay::at_decision()
        .should_hold(Some(&provider), HoldReason::Abstained)
        .await;
}

#[tokio::test]
async fn an_unavailable_provider_holds() {
    DecisionReplay::at_decision()
        .should_hold(Some(&FailingProvider::Unavailable), HoldReason::Unavailable)
        .await;
}

#[tokio::test]
async fn a_provider_that_never_answers_times_out() {
    let mut replay = DecisionReplay::at_decision();
    replay.step = serde_json::from_str(&CONFIG.replace("1000", "10")).unwrap();

    replay
        .should_hold(Some(&FailingProvider::Pending), HoldReason::Timeout)
        .await;
}

#[test]
fn invalid_step_configuration_is_rejected_before_consulting_a_provider() {
    for config in [
        CONFIG.replace("\"internal_review\"", "\"vendor_review\""),
        CONFIG.replace("\"request_subject\", \"selected_row\"", ""),
        CONFIG.replace("1000", "0"),
        CONFIG.replace("1000", "5001"),
    ] {
        assert!(
            serde_json::from_str::<DecisionStep>(&config).is_err(),
            "{config}"
        );
    }
}

struct DecisionReplay {
    step: DecisionStep,
    evidence: Vec<Evidence>,
}

impl DecisionReplay {
    fn at_decision() -> Self {
        Self {
            step: serde_json::from_str(CONFIG).unwrap(),
            evidence: TRACE
                .lines()
                .take(2)
                .map(|line| serde_json::from_str(line).unwrap())
                .collect(),
        }
    }

    async fn evaluate(&self, provider: Option<&dyn DecisionProvider>) -> DecisionOutcome {
        self.step.evaluate(&self.evidence, provider).await
    }

    fn replay(&self, record: &DecisionRecord) -> DecisionOutcome {
        self.step.replay(&self.evidence, record)
    }

    async fn should_hold(&self, provider: Option<&dyn DecisionProvider>, reason: HoldReason) {
        assert_eq!(self.evaluate(provider).await, DecisionOutcome::Hold(reason));
    }

    fn should_select_vendor_review(&self, outcome: DecisionOutcome) {
        assert_eq!(
            outcome,
            DecisionOutcome::Selected {
                branch: "vendor_review".into(),
                evidence_ids: vec!["session:1".into(), "session:2".into()],
            }
        );
    }
}

struct ScriptedProvider {
    response: &'static str,
    request: OnceLock<DecisionRequest>,
}

impl ScriptedProvider {
    fn new(response: &'static str) -> Self {
        Self {
            response,
            request: OnceLock::new(),
        }
    }

    fn recording(&self) -> DecisionRecord {
        let record = DecisionRecord::new(self.request.get().unwrap().clone(), self.response.into());
        serde_json::from_str(&serde_json::to_string(&record).unwrap()).unwrap()
    }

    fn should_not_be_called(&self) {
        assert!(self.request.get().is_none());
    }
}

impl DecisionProvider for ScriptedProvider {
    fn decide<'a>(&'a self, request: &'a DecisionRequest) -> ProviderReply<'a> {
        self.request.set(request.clone()).unwrap();
        Box::pin(async { Ok(self.response.into()) })
    }
}

enum FailingProvider {
    Unavailable,
    Pending,
}

impl DecisionProvider for FailingProvider {
    fn decide<'a>(&'a self, _: &'a DecisionRequest) -> ProviderReply<'a> {
        Box::pin(async {
            match self {
                Self::Unavailable => Err(ProviderUnavailable),
                Self::Pending => pending().await,
            }
        })
    }
}
